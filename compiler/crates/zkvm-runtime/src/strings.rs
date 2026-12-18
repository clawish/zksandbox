//! RT-3 — complete UTF-8 string primitives and String/String.prototype helpers.
//!
//! The runtime string representation is a contiguous UTF-8 byte sequence whose
//! `length` and all explicit offsets are **byte** offsets (language/js.md §2.1).
//! Codepoint-boundary enforcement is applied at `slice`, `substring`, `split`,
//! `at`, `codePointAt`, and at output commit; misalignment is the R-03
//! `STRING_BOUNDARY` fault.

use alloc::string::String;
use alloc::vec::Vec;

use crate::case_tables::{
    CASED_RANGES, CASE_IGNORABLE_RANGES, CASE_TABLES_BIN, CASE_TABLES_SHA384, UNICODE_VERSION,
};

/// Errors produced by the UTF-8 string layer. Runtime wrappers map these onto
/// the pinned statuses/messages; the pure primitives expose them to callers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StringError {
    StringBoundary,
    InvalidUtf8,
    InvalidCodePoint,
    InvalidCount,
    AllocationOverflow,
    MemoryLimit,
    InternalFault,
}

pub type StrResult<T> = Result<T, StringError>;

// ---------------------------------------------------------------------------
// UTF-8 primitives
// ---------------------------------------------------------------------------

/// True when `offset` is a codepoint boundary in a valid UTF-8 byte sequence.
/// `offset == len` is a boundary; continuation bytes are not.
pub fn is_char_boundary(bytes: &[u8], offset: usize) -> bool {
    if offset > bytes.len() {
        return false;
    }
    offset == bytes.len() || (bytes[offset] & 0xC0) != 0x80
}

fn valid_utf8(bytes: &[u8]) -> StrResult<&str> {
    core::str::from_utf8(bytes).map_err(|_| StringError::InvalidUtf8)
}

/// Decode the scalar value at a codepoint-aligned byte offset.
pub fn decode_char_at(bytes: &[u8], offset: usize) -> StrResult<Option<(char, usize)>> {
    let s = valid_utf8(bytes)?;
    if offset >= bytes.len() {
        return Ok(None);
    }
    if !is_char_boundary(bytes, offset) {
        return Err(StringError::StringBoundary);
    }
    let ch = s[offset..].chars().next().ok_or(StringError::InternalFault)?;
    Ok(Some((ch, ch.len_utf8())))
}

/// Number of bytes in a UTF-8 string (the language-level `length`).
pub fn byte_len(bytes: &[u8]) -> usize {
    bytes.len()
}

/// Byte indexing is free of alignment checks (language/js.md §2.1). Returns
/// the raw byte value at `index`, or `None` when out of range.
pub fn byte_at(bytes: &[u8], index: i64) -> Option<u8> {
    if index < 0 || (index as u128) >= bytes.len() as u128 {
        return None;
    }
    Some(bytes[index as usize])
}

/// Encode one Unicode scalar value as UTF-8.
pub fn encode_code_point(cp: i64) -> StrResult<Vec<u8>> {
    if cp < 0 || cp > 0x10_FFFF || (0xD800..=0xDFFF).contains(&cp) {
        return Err(StringError::InvalidCodePoint);
    }
    let ch = char::from_u32(cp as u32).ok_or(StringError::InvalidCodePoint)?;
    let mut buf = [0u8; 4];
    Ok(ch.encode_utf8(&mut buf).as_bytes().to_vec())
}

/// `String.fromCodePoint(...codePoints)`.
pub fn from_code_points(cps: &[i64]) -> StrResult<Vec<u8>> {
    let mut out = Vec::new();
    for &cp in cps {
        out.extend_from_slice(&encode_code_point(cp)?);
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Offset normalization (ECMAScript ToIntegerOrInfinity/clamp semantics)
// ---------------------------------------------------------------------------

fn clamp_index(idx: i64, len: usize) -> usize {
    if idx < 0 {
        0
    } else {
        let i = idx as u128;
        if i >= len as u128 { len } else { i as usize }
    }
}

fn relative_index(idx: i64, len: usize) -> usize {
    if idx < 0 {
        let v = len as i128 + idx as i128;
        if v <= 0 { 0 } else if v >= len as i128 { len } else { v as usize }
    } else {
        let v = idx as i128;
        if v >= len as i128 { len } else { v as usize }
    }
}

fn at_index(idx: i64, len: usize) -> Option<usize> {
    let v = if idx < 0 {
        len as i128 + idx as i128
    } else {
        idx as i128
    };
    if v < 0 || v >= len as i128 {
        None
    } else {
        Some(v as usize)
    }
}

// ---------------------------------------------------------------------------
// slice / substring
// ---------------------------------------------------------------------------

fn check_boundary(bytes: &[u8], offset: usize) -> StrResult<()> {
    if !is_char_boundary(bytes, offset) {
        return Err(StringError::StringBoundary);
    }
    Ok(())
}

/// `String.prototype.slice(start, end)` over UTF-8 byte offsets.
pub fn slice_bytes(bytes: &[u8], start: i64, end: Option<i64>) -> StrResult<Vec<u8>> {
    valid_utf8(bytes)?;
    let len = bytes.len();
    let s = relative_index(start, len);
    let e = match end {
        Some(v) => relative_index(v, len),
        None => len,
    };
    check_boundary(bytes, s)?;
    check_boundary(bytes, e)?;
    if s >= e {
        return Ok(Vec::new());
    }
    Ok(bytes[s..e].to_vec())
}

/// `String.prototype.substring(start, end)` over UTF-8 byte offsets.
pub fn substring_bytes(bytes: &[u8], start: i64, end: Option<i64>) -> StrResult<Vec<u8>> {
    valid_utf8(bytes)?;
    let len = bytes.len();
    let mut s = clamp_index(start, len);
    let mut e = match end {
        Some(v) => clamp_index(v, len),
        None => len,
    };
    if s > e {
        core::mem::swap(&mut s, &mut e);
    }
    check_boundary(bytes, s)?;
    check_boundary(bytes, e)?;
    if s == e {
        return Ok(Vec::new());
    }
    Ok(bytes[s..e].to_vec())
}

/// Alias matching the JS method name.
pub fn slice(bytes: &[u8], start: i64, end: Option<i64>) -> StrResult<Vec<u8>> {
    slice_bytes(bytes, start, end)
}

/// Alias matching the JS method name.
pub fn substring(bytes: &[u8], start: i64, end: Option<i64>) -> StrResult<Vec<u8>> {
    substring_bytes(bytes, start, end)
}

// ---------------------------------------------------------------------------
// split
// ---------------------------------------------------------------------------

/// `String.prototype.split(separator)` with a non-empty string separator.
/// A dynamic empty separator is the R-03 string-boundary fault (the constant
/// empty form is a compile reject in lowering).
pub fn split_bytes(bytes: &[u8], separator: &[u8]) -> StrResult<Vec<Vec<u8>>> {
    valid_utf8(bytes)?;
    valid_utf8(separator)?;
    if separator.is_empty() {
        return Err(StringError::StringBoundary);
    }
    let mut out = Vec::new();
    let mut start = 0usize;
    let mut i = 0usize;
    while i + separator.len() <= bytes.len() {
        if &bytes[i..i + separator.len()] == separator {
            out.push(bytes[start..i].to_vec());
            i += separator.len();
            start = i;
        } else {
            i += 1;
        }
    }
    out.push(bytes[start..].to_vec());
    Ok(out)
}

/// Alias matching the JS method name.
pub fn split(s: &[u8], separator: &[u8]) -> StrResult<Vec<Vec<u8>>> {
    split_bytes(s, separator)
}

// ---------------------------------------------------------------------------
// replace / replaceAll (string pattern, string replacement, `$` patterns)
// ---------------------------------------------------------------------------

fn expand_replacement(
    out: &mut Vec<u8>,
    replacement: &[u8],
    input: &[u8],
    match_start: usize,
    match_end: usize,
) {
    let mut i = 0usize;
    while i < replacement.len() {
        if replacement[i] == b'$' && i + 1 < replacement.len() {
            match replacement[i + 1] {
                b'$' => {
                    out.push(b'$');
                    i += 2;
                }
                b'&' => {
                    out.extend_from_slice(&input[match_start..match_end]);
                    i += 2;
                }
                b'`' => {
                    out.extend_from_slice(&input[..match_start]);
                    i += 2;
                }
                b'\'' => {
                    out.extend_from_slice(&input[match_end..]);
                    i += 2;
                }
                _ => {
                    // With a string search pattern there are no capture groups;
                    // `$n`/`$<name>` and other `$x` sequences stay literal.
                    out.push(b'$');
                    i += 1;
                }
            }
        } else {
            out.push(replacement[i]);
            i += 1;
        }
    }
}

fn find_from(haystack: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    if needle.is_empty() {
        return Some(from);
    }
    if from > haystack.len() || needle.len() > haystack.len() - from {
        return None;
    }
    let last = haystack.len() - needle.len();
    let mut i = from;
    while i <= last {
        if &haystack[i..i + needle.len()] == needle {
            return Some(i);
        }
        i += 1;
    }
    None
}

fn replace_impl(
    bytes: &[u8],
    pattern: &[u8],
    replacement: &[u8],
    all: bool,
) -> StrResult<Vec<u8>> {
    valid_utf8(bytes)?;
    valid_utf8(pattern)?;
    valid_utf8(replacement)?;
    let len = bytes.len();
    if pattern.is_empty() {
        let mut out = Vec::new();
        if !all {
            expand_replacement(&mut out, replacement, bytes, 0, 0);
            out.extend_from_slice(bytes);
            return Ok(out);
        }
        // Empty matches at every codepoint boundary, never inside a codepoint.
        let mut pos = 0usize;
        loop {
            expand_replacement(&mut out, replacement, bytes, pos, pos);
            if pos == len {
                break;
            }
            let (_, ch_len) = decode_char_at(bytes, pos)?.ok_or(StringError::InternalFault)?;
            out.extend_from_slice(&bytes[pos..pos + ch_len]);
            pos += ch_len;
        }
        return Ok(out);
    }

    let mut out = Vec::new();
    let mut search = 0usize;
    let mut last = 0usize;
    loop {
        let Some(pos) = find_from(bytes, pattern, search) else {
            break;
        };
        out.extend_from_slice(&bytes[last..pos]);
        expand_replacement(&mut out, replacement, bytes, pos, pos + pattern.len());
        last = pos + pattern.len();
        if !all {
            break;
        }
        search = last;
        if search > len {
            break;
        }
    }
    out.extend_from_slice(&bytes[last..]);
    Ok(out)
}

/// `String.prototype.replace(pattern, replacement)`.
pub fn replace_bytes(bytes: &[u8], pattern: &[u8], replacement: &[u8]) -> StrResult<Vec<u8>> {
    replace_impl(bytes, pattern, replacement, false)
}

/// `String.prototype.replaceAll(pattern, replacement)`.
pub fn replace_all_bytes(bytes: &[u8], pattern: &[u8], replacement: &[u8]) -> StrResult<Vec<u8>> {
    replace_impl(bytes, pattern, replacement, true)
}

/// Alias matching the JS method name.
pub fn replace(s: &[u8], pattern: &[u8], replacement: &[u8]) -> StrResult<Vec<u8>> {
    replace_bytes(s, pattern, replacement)
}

/// Alias matching the JS method name.
pub fn replace_all(s: &[u8], pattern: &[u8], replacement: &[u8]) -> StrResult<Vec<u8>> {
    replace_all_bytes(s, pattern, replacement)
}

// ---------------------------------------------------------------------------
// trim / trimStart / trimEnd (exact ECMAScript WhiteSpace + LineTerminator)
// ---------------------------------------------------------------------------

/// ECMAScript `WhiteSpace` + `LineTerminator` codepoints.
pub fn is_ecmascript_whitespace(cp: u32) -> bool {
    matches!(
        cp,
        0x0009 | 0x000A | 0x000B | 0x000C | 0x000D | 0x0020 | 0x00A0 | 0x1680
            | 0x2000..=0x200A
            | 0x2028
            | 0x2029
            | 0x202F
            | 0x205F
            | 0x3000
            | 0xFEFF
    )
}

fn trim_range(bytes: &[u8], start_trim: bool, end_trim: bool) -> StrResult<Vec<u8>> {
    let s = valid_utf8(bytes)?;
    let mut start = 0usize;
    let mut end = bytes.len();
    if start_trim {
        for (i, ch) in s.char_indices() {
            if is_ecmascript_whitespace(ch as u32) {
                start = i + ch.len_utf8();
            } else {
                break;
            }
        }
    }
    if end_trim {
        for (i, ch) in s.char_indices().rev() {
            if is_ecmascript_whitespace(ch as u32) {
                end = i;
            } else {
                break;
            }
        }
    }
    if start > end {
        return Ok(Vec::new());
    }
    Ok(bytes[start..end].to_vec())
}

pub fn trim_bytes(bytes: &[u8]) -> StrResult<Vec<u8>> {
    trim_range(bytes, true, true)
}

pub fn trim_start_bytes(bytes: &[u8]) -> StrResult<Vec<u8>> {
    trim_range(bytes, true, false)
}

pub fn trim_end_bytes(bytes: &[u8]) -> StrResult<Vec<u8>> {
    trim_range(bytes, false, true)
}

pub fn trim(s: &[u8]) -> StrResult<Vec<u8>> { trim_bytes(s) }
pub fn trim_start(s: &[u8]) -> StrResult<Vec<u8>> { trim_start_bytes(s) }
pub fn trim_end(s: &[u8]) -> StrResult<Vec<u8>> { trim_end_bytes(s) }

// ---------------------------------------------------------------------------
// repeat / padStart / padEnd
// ---------------------------------------------------------------------------

/// `String.prototype.repeat(count)`.
pub fn repeat_bytes(bytes: &[u8], count: i64) -> StrResult<Vec<u8>> {
    valid_utf8(bytes)?;
    if count < 0 {
        return Err(StringError::InvalidCount);
    }
    let count = count as u64;
    if count == 0 || bytes.is_empty() {
        return Ok(Vec::new());
    }
    let total_u64 = (bytes.len() as u64)
        .checked_mul(count)
        .ok_or(StringError::AllocationOverflow)?;
    let total = usize::try_from(total_u64).map_err(|_| StringError::AllocationOverflow)?;
    let mut out = Vec::new();
    out.try_reserve_exact(total).map_err(|_| StringError::AllocationOverflow)?;
    for _ in 0..count {
        out.extend_from_slice(bytes);
    }
    Ok(out)
}

pub fn repeat(s: &[u8], count: i64) -> StrResult<Vec<u8>> {
    repeat_bytes(s, count)
}

fn pad_impl(
    bytes: &[u8],
    target_length: i64,
    pad: &[u8],
    at_start: bool,
) -> StrResult<Vec<u8>> {
    valid_utf8(bytes)?;
    let pad_str = valid_utf8(pad)?;
    if target_length <= 0 {
        return Ok(bytes.to_vec());
    }
    let len = bytes.len() as i128;
    let target = target_length as i128;
    if target <= len {
        return Ok(bytes.to_vec());
    }
    if pad.is_empty() {
        return Ok(bytes.to_vec());
    }
    let need_u64 = u64::try_from(target - len).map_err(|_| StringError::AllocationOverflow)?;
    let need = usize::try_from(need_u64).map_err(|_| StringError::AllocationOverflow)?;
    let mut fill = Vec::new();
    let mut stop = false;
    while fill.len() < need && !stop {
        let mut any = false;
        for (i, ch) in pad_str.char_indices() {
            let n = ch.len_utf8();
            if fill.len() + n > need {
                stop = true;
                break;
            }
            fill.extend_from_slice(&pad[i..i + n]);
            any = true;
        }
        if !any {
            break;
        }
    }
    let total = fill
        .len()
        .checked_add(bytes.len())
        .ok_or(StringError::AllocationOverflow)?;
    let mut out = Vec::new();
    out.try_reserve_exact(total).map_err(|_| StringError::AllocationOverflow)?;
    if at_start {
        out.extend_from_slice(&fill);
        out.extend_from_slice(bytes);
    } else {
        out.extend_from_slice(bytes);
        out.extend_from_slice(&fill);
    }
    Ok(out)
}

pub fn pad_start_bytes(bytes: &[u8], target_length: i64, pad: &[u8]) -> StrResult<Vec<u8>> {
    pad_impl(bytes, target_length, pad, true)
}

pub fn pad_end_bytes(bytes: &[u8], target_length: i64, pad: &[u8]) -> StrResult<Vec<u8>> {
    pad_impl(bytes, target_length, pad, false)
}

pub fn pad_start(s: &[u8], target_length: i64, pad: &[u8]) -> StrResult<Vec<u8>> {
    pad_start_bytes(s, target_length, pad)
}

pub fn pad_end(s: &[u8], target_length: i64, pad: &[u8]) -> StrResult<Vec<u8>> {
    pad_end_bytes(s, target_length, pad)
}

// ---------------------------------------------------------------------------
// at / codePointAt
// ---------------------------------------------------------------------------

/// `String.prototype.at(offset)` in byte offsets. Negative offsets count from
/// the end; the selected offset must be at a codepoint boundary.
pub fn at_bytes(bytes: &[u8], index: i64) -> StrResult<Option<u8>> {
    valid_utf8(bytes)?;
    let Some(pos) = at_index(index, bytes.len()) else {
        return Ok(None);
    };
    check_boundary(bytes, pos)?;
    Ok(Some(bytes[pos]))
}

pub fn at(s: &[u8], index: i64) -> StrResult<Option<u8>> {
    at_bytes(s, index)
}

/// `String.prototype.codePointAt(offset)` over byte offsets; the offset must
/// be codepoint-aligned. Out-of-range returns `None` (JS `undefined`).
pub fn code_point_at_bytes(bytes: &[u8], index: i64) -> StrResult<Option<u32>> {
    valid_utf8(bytes)?;
    if index < 0 || (index as u128) >= bytes.len() as u128 {
        return Ok(None);
    }
    let pos = index as usize;
    check_boundary(bytes, pos)?;
    let (ch, _) = decode_char_at(bytes, pos)?.ok_or(StringError::InternalFault)?;
    Ok(Some(ch as u32))
}

pub fn code_point_at(s: &[u8], index: i64) -> StrResult<Option<u32>> {
    code_point_at_bytes(s, index)
}

// ---------------------------------------------------------------------------
// includes / indexOf / lastIndexOf / startsWith / endsWith
// ---------------------------------------------------------------------------

pub fn index_of_bytes(bytes: &[u8], needle: &[u8], position: i64) -> StrResult<i64> {
    valid_utf8(bytes)?;
    valid_utf8(needle)?;
    let pos = clamp_index(position, bytes.len());
    if needle.is_empty() {
        return Ok(pos as i64);
    }
    match find_from(bytes, needle, pos) {
        Some(i) => Ok(i as i64),
        None => Ok(-1),
    }
}

pub fn includes_bytes(bytes: &[u8], needle: &[u8], position: i64) -> StrResult<bool> {
    Ok(index_of_bytes(bytes, needle, position)? >= 0)
}

pub fn last_index_of_bytes(bytes: &[u8], needle: &[u8], position: i64) -> StrResult<i64> {
    valid_utf8(bytes)?;
    valid_utf8(needle)?;
    let len = bytes.len();
    let pos = clamp_index(position, len);
    if needle.is_empty() {
        return Ok(pos as i64);
    }
    if needle.len() > len {
        return Ok(-1);
    }
    let max_start = core::cmp::min(pos, len - needle.len());
    let mut i = max_start as isize;
    while i >= 0 {
        let k = i as usize;
        if &bytes[k..k + needle.len()] == needle {
            return Ok(k as i64);
        }
        i -= 1;
    }
    Ok(-1)
}

pub fn starts_with_bytes(bytes: &[u8], needle: &[u8], position: Option<i64>) -> StrResult<bool> {
    valid_utf8(bytes)?;
    valid_utf8(needle)?;
    let pos = clamp_index(position.unwrap_or(0), bytes.len());
    if needle.len() > bytes.len() - pos {
        return Ok(false);
    }
    Ok(&bytes[pos..pos + needle.len()] == needle)
}

pub fn ends_with_bytes(bytes: &[u8], needle: &[u8], end_position: Option<i64>) -> StrResult<bool> {
    valid_utf8(bytes)?;
    valid_utf8(needle)?;
    let end = match end_position {
        Some(v) => clamp_index(v, bytes.len()),
        None => bytes.len(),
    };
    if needle.len() > end {
        return Ok(false);
    }
    Ok(&bytes[end - needle.len()..end] == needle)
}

pub fn index_of(s: &[u8], needle: &[u8], position: i64) -> StrResult<i64> {
    index_of_bytes(s, needle, position)
}
pub fn includes(s: &[u8], needle: &[u8], position: i64) -> StrResult<bool> {
    includes_bytes(s, needle, position)
}
pub fn last_index_of(s: &[u8], needle: &[u8], position: i64) -> StrResult<i64> {
    last_index_of_bytes(s, needle, position)
}
pub fn starts_with(s: &[u8], needle: &[u8], position: Option<i64>) -> StrResult<bool> {
    starts_with_bytes(s, needle, position)
}
pub fn ends_with(s: &[u8], needle: &[u8], end_position: Option<i64>) -> StrResult<bool> {
    ends_with_bytes(s, needle, end_position)
}

// ---------------------------------------------------------------------------
// concat / toString / valueOf
// ---------------------------------------------------------------------------

/// `String.prototype.concat(...args)` / `+` concatenation.
pub fn concat_bytes(parts: &[&[u8]]) -> StrResult<Vec<u8>> {
    let mut total = 0usize;
    for p in parts {
        valid_utf8(p)?;
        total = total.checked_add(p.len()).ok_or(StringError::AllocationOverflow)?;
    }
    let mut out = Vec::new();
    out.try_reserve_exact(total).map_err(|_| StringError::AllocationOverflow)?;
    for p in parts {
        out.extend_from_slice(p);
    }
    Ok(out)
}

/// `String.prototype.toString()` / `valueOf()` — identity on the UTF-8 bytes.
pub fn to_string_bytes(bytes: &[u8]) -> StrResult<Vec<u8>> {
    valid_utf8(bytes)?;
    Ok(bytes.to_vec())
}

pub fn value_of_bytes(bytes: &[u8]) -> StrResult<Vec<u8>> {
    to_string_bytes(bytes)
}

// ---------------------------------------------------------------------------
// Pinned Unicode case mapping (annex B.4)
// ---------------------------------------------------------------------------

/// Unicode version of the embedded case-mapping tables.
pub const CASE_UNICODE_VERSION: &str = UNICODE_VERSION;
/// SHA-384 pin of `tables/case_mappings.bin` (also recorded in the manifest).
pub const CASE_MAPPING_HASH: &str = CASE_TABLES_SHA384;

fn read_table(b: &'static [u8], mut pos: usize) -> (&'static [u8], usize) {
    if pos + 4 > b.len() {
        return (&[], b.len());
    }
    let start = pos;
    let count = u32::from_le_bytes([b[pos], b[pos + 1], b[pos + 2], b[pos + 3]]) as usize;
    pos += 4;
    for _ in 0..count {
        if pos + 5 > b.len() {
            return (&[], b.len());
        }
        pos += 4;
        let n = b[pos] as usize;
        pos += 1;
        if pos + n > b.len() {
            return (&[], b.len());
        }
        pos += n;
    }
    (&b[start..pos], pos)
}

fn case_table_slices() -> (&'static [u8], &'static [u8]) {
    let b: &'static [u8] = CASE_TABLES_BIN;
    if b.len() < 8 || &b[..7] != b"ZKCASE1" {
        return (&[], &[]);
    }
    let ver_len = b[7] as usize;
    let mut pos = 8usize.saturating_add(ver_len);
    if pos > b.len() {
        return (&[], &[]);
    }
    let (upper, next) = read_table(b, pos);
    pos = next;
    let (lower, _) = read_table(b, pos);
    (upper, lower)
}

fn lookup_case(table: &'static [u8], cp: u32) -> Option<&'static [u8]> {
    if table.len() < 4 {
        return None;
    }
    let count = u32::from_le_bytes([table[0], table[1], table[2], table[3]]) as usize;
    let mut pos = 4usize;
    for _ in 0..count {
        if pos + 5 > table.len() {
            break;
        }
        let c = u32::from_le_bytes([
            table[pos],
            table[pos + 1],
            table[pos + 2],
            table[pos + 3],
        ]);
        let n = table[pos + 4] as usize;
        let data_start = pos + 5;
        if data_start + n > table.len() {
            break;
        }
        if c == cp {
            return Some(&table[data_start..data_start + n]);
        }
        if c > cp {
            break;
        }
        pos = data_start + n;
    }
    None
}

fn in_sorted_ranges(cp: u32, ranges: &[(u32, u32)]) -> bool {
    let mut lo = 0usize;
    let mut hi = ranges.len();
    while lo < hi {
        let mid = (lo + hi) / 2;
        let (a, b) = ranges[mid];
        if cp < a {
            hi = mid;
        } else if cp > b {
            lo = mid + 1;
        } else {
            return true;
        }
    }
    false
}

pub fn is_cased(cp: u32) -> bool {
    in_sorted_ranges(cp, CASED_RANGES)
}

pub fn is_case_ignorable(cp: u32) -> bool {
    in_sorted_ranges(cp, CASE_IGNORABLE_RANGES)
}

fn final_sigma(chars: &[char], idx: usize) -> bool {
    let mut i = idx;
    let mut before_cased = false;
    while i > 0 {
        i -= 1;
        let cp = chars[i] as u32;
        if is_case_ignorable(cp) {
            continue;
        }
        before_cased = is_cased(cp);
        break;
    }
    if !before_cased {
        return false;
    }
    let mut j = idx + 1;
    while j < chars.len() {
        let cp = chars[j] as u32;
        if is_case_ignorable(cp) {
            j += 1;
            continue;
        }
        if is_cased(cp) {
            return false;
        }
        break;
    }
    true
}

/// Locale-independent full `toUpperCase` using the embedded pinned tables.
pub fn to_upper_bytes(bytes: &[u8]) -> StrResult<Vec<u8>> {
    let s = valid_utf8(bytes)?;
    let (upper, _) = case_table_slices();
    let mut out = Vec::with_capacity(bytes.len());
    for ch in s.chars() {
        let cp = ch as u32;
        if let Some(mapped) = lookup_case(upper, cp) {
            out.extend_from_slice(mapped);
        } else {
            let mut buf = [0u8; 4];
            out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
        }
    }
    Ok(out)
}

/// Locale-independent full `toLowerCase` with the Unicode Final_Sigma context
/// condition and the embedded pinned tables.
pub fn to_lower_bytes(bytes: &[u8]) -> StrResult<Vec<u8>> {
    let s = valid_utf8(bytes)?;
    let chars: Vec<char> = s.chars().collect();
    let (_, lower) = case_table_slices();
    let mut out = Vec::with_capacity(bytes.len());
    for (i, &ch) in chars.iter().enumerate() {
        let cp = ch as u32;
        if cp == 0x03A3 && final_sigma(&chars, i) {
            out.extend_from_slice("\u{03C2}".as_bytes()); // ς
            continue;
        }
        if let Some(mapped) = lookup_case(lower, cp) {
            out.extend_from_slice(mapped);
        } else {
            let mut buf = [0u8; 4];
            out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
        }
    }
    Ok(out)
}

pub fn to_upper(s: &str) -> StrResult<String> {
    let b = to_upper_bytes(s.as_bytes())?;
    Ok(String::from_utf8_lossy(&b).into_owned())
}

pub fn to_lower(s: &str) -> StrResult<String> {
    let b = to_lower_bytes(s.as_bytes())?;
    Ok(String::from_utf8_lossy(&b).into_owned())
}

// ---------------------------------------------------------------------------
// Runtime memory64 wrappers (StringRef <-> [u32 LE len][UTF-8 bytes])
// ---------------------------------------------------------------------------

use crate::{Runtime, Status, StringRef, MSG_ALLOC_SIZE_OVERFLOW, MSG_INTERNAL_FAULT, MSG_MEMORY_LIMIT, MSG_STRING_BOUNDARY};

impl Runtime {
    pub(crate) fn string_fault<T>(&mut self, err: StringError) -> Result<T, StringError> {
        match err {
            StringError::StringBoundary => self.halt(Status::StringBoundary, MSG_STRING_BOUNDARY),
            StringError::AllocationOverflow => self.halt(Status::MemoryLimit, MSG_ALLOC_SIZE_OVERFLOW),
            StringError::MemoryLimit => self.halt(Status::MemoryLimit, MSG_MEMORY_LIMIT),
            StringError::InvalidUtf8 | StringError::InternalFault => {
                self.halt(Status::InternalFault, MSG_INTERNAL_FAULT)
            }
            StringError::InvalidCodePoint => self.halt(Status::Uncaught, "invalid code point"),
            StringError::InvalidCount => self.halt(Status::Uncaught, "invalid count value"),
        }
        Err(err)
    }

    pub(crate) fn read_str_bytes(&mut self, s: StringRef) -> Result<Vec<u8>, StringError> {
        match self.read_string(s) {
            Ok(b) => Ok(b),
            Err(_) => self.string_fault(StringError::InternalFault),
        }
    }

    pub(crate) fn check_string_alloc(&mut self, len: usize) -> Result<(), StringError> {
        if len > u32::MAX as usize {
            return self.string_fault(StringError::AllocationOverflow);
        }
        let size = 4u64 + len as u64;
        let heap = self.memory().heap_ptr();
        let aligned = match heap.checked_add(7) {
            Some(v) => v & !7,
            None => return self.string_fault(StringError::AllocationOverflow),
        };
        let end = match aligned.checked_add(size) {
            Some(v) => v,
            None => return self.string_fault(StringError::AllocationOverflow),
        };
        if end > self.memory().limit() {
            return self.string_fault(StringError::MemoryLimit);
        }
        if usize::try_from(end).is_err() {
            return self.string_fault(StringError::AllocationOverflow);
        }
        Ok(())
    }

    pub(crate) fn alloc_rt_string(&mut self, bytes: &[u8]) -> Result<StringRef, StringError> {
        valid_utf8(bytes)?;
        self.check_string_alloc(bytes.len())?;
        match self.alloc_string(bytes) {
            Ok(r) => Ok(r),
            Err(_) => {
                if !self.is_halted() {
                    self.halt(Status::InternalFault, MSG_INTERNAL_FAULT);
                }
                Err(StringError::InternalFault)
            }
        }
    }

    /// `string.length` — UTF-8 byte length.
    pub fn str_len(&mut self, s: StringRef) -> Result<usize, StringError> {
        Ok(self.read_str_bytes(s)?.len())
    }

    /// Byte indexing `s[i]` (free of alignment checks), `None` out of range.
    pub fn str_byte_at(&mut self, s: StringRef, index: i64) -> Result<Option<u8>, StringError> {
        let b = self.read_str_bytes(s)?;
        Ok(byte_at(&b, index))
    }

    /// `s.slice(start[, end])`.
    pub fn str_slice(
        &mut self,
        s: StringRef,
        start: i64,
        end: Option<i64>,
    ) -> Result<StringRef, StringError> {
        let b = self.read_str_bytes(s)?;
        let out = match slice_bytes(&b, start, end) {
            Ok(v) => v,
            Err(e) => return self.string_fault(e),
        };
        self.alloc_rt_string(&out)
    }

    /// `s.substring(start[, end])`.
    pub fn str_substring(
        &mut self,
        s: StringRef,
        start: i64,
        end: Option<i64>,
    ) -> Result<StringRef, StringError> {
        let b = self.read_str_bytes(s)?;
        let out = match substring_bytes(&b, start, end) {
            Ok(v) => v,
            Err(e) => return self.string_fault(e),
        };
        self.alloc_rt_string(&out)
    }

    /// `s.split(separator)` — returns runtime-memory strings; empty separator
    /// is the R-03 `STRING_BOUNDARY` fault.
    pub fn str_split(
        &mut self,
        s: StringRef,
        separator: StringRef,
    ) -> Result<Vec<StringRef>, StringError> {
        let b = self.read_str_bytes(s)?;
        let sep = self.read_str_bytes(separator)?;
        let parts = match split_bytes(&b, &sep) {
            Ok(v) => v,
            Err(e) => return self.string_fault(e),
        };
        let mut out = Vec::with_capacity(parts.len());
        for p in parts {
            out.push(self.alloc_rt_string(&p)?);
        }
        Ok(out)
    }

    /// `s.replace(pattern, replacement)`.
    pub fn str_replace(
        &mut self,
        s: StringRef,
        pattern: StringRef,
        replacement: StringRef,
    ) -> Result<StringRef, StringError> {
        let b = self.read_str_bytes(s)?;
        let p = self.read_str_bytes(pattern)?;
        let r = self.read_str_bytes(replacement)?;
        let out = match replace_bytes(&b, &p, &r) {
            Ok(v) => v,
            Err(e) => return self.string_fault(e),
        };
        self.alloc_rt_string(&out)
    }

    /// `s.replaceAll(pattern, replacement)`.
    pub fn str_replace_all(
        &mut self,
        s: StringRef,
        pattern: StringRef,
        replacement: StringRef,
    ) -> Result<StringRef, StringError> {
        let b = self.read_str_bytes(s)?;
        let p = self.read_str_bytes(pattern)?;
        let r = self.read_str_bytes(replacement)?;
        let out = match replace_all_bytes(&b, &p, &r) {
            Ok(v) => v,
            Err(e) => return self.string_fault(e),
        };
        self.alloc_rt_string(&out)
    }

    /// `s.trim()`.
    pub fn str_trim(&mut self, s: StringRef) -> Result<StringRef, StringError> {
        let b = self.read_str_bytes(s)?;
        let out = match trim_bytes(&b) {
            Ok(v) => v,
            Err(e) => return self.string_fault(e),
        };
        self.alloc_rt_string(&out)
    }

    /// `s.trimStart()`.
    pub fn str_trim_start(&mut self, s: StringRef) -> Result<StringRef, StringError> {
        let b = self.read_str_bytes(s)?;
        let out = match trim_start_bytes(&b) {
            Ok(v) => v,
            Err(e) => return self.string_fault(e),
        };
        self.alloc_rt_string(&out)
    }

    /// `s.trimEnd()`.
    pub fn str_trim_end(&mut self, s: StringRef) -> Result<StringRef, StringError> {
        let b = self.read_str_bytes(s)?;
        let out = match trim_end_bytes(&b) {
            Ok(v) => v,
            Err(e) => return self.string_fault(e),
        };
        self.alloc_rt_string(&out)
    }

    /// `s.repeat(count)`.
    pub fn str_repeat(&mut self, s: StringRef, count: i64) -> Result<StringRef, StringError> {
        let b = self.read_str_bytes(s)?;
        if count < 0 {
            return self.string_fault(StringError::InvalidCount);
        }
        let total = if count == 0 || b.is_empty() {
            0usize
        } else {
            let n = (b.len() as u64)
                .checked_mul(count as u64)
                .ok_or(StringError::AllocationOverflow);
            let n = match n {
                Ok(v) => v,
                Err(e) => return self.string_fault(e),
            };
            match usize::try_from(n) {
                Ok(v) => v,
                Err(_) => return self.string_fault(StringError::AllocationOverflow),
            }
        };
        self.check_string_alloc(total)?;
        let out = match repeat_bytes(&b, count) {
            Ok(v) => v,
            Err(e) => return self.string_fault(e),
        };
        self.alloc_rt_string(&out)
    }

    /// `s.padStart(targetLength[, padString])`.
    pub fn str_pad_start(
        &mut self,
        s: StringRef,
        target_length: i64,
        pad: Option<StringRef>,
    ) -> Result<StringRef, StringError> {
        let b = self.read_str_bytes(s)?;
        let pad_bytes = match pad {
            Some(p) => self.read_str_bytes(p)?,
            None => b" ".to_vec(),
        };
        let want = if target_length > b.len() as i64 {
            match usize::try_from(target_length) {
                Ok(v) => v,
                Err(_) => return self.string_fault(StringError::AllocationOverflow),
            }
        } else {
            b.len()
        };
        self.check_string_alloc(want)?;
        let out = match pad_start_bytes(&b, target_length, &pad_bytes) {
            Ok(v) => v,
            Err(e) => return self.string_fault(e),
        };
        self.alloc_rt_string(&out)
    }

    /// `s.padEnd(targetLength[, padString])`.
    pub fn str_pad_end(
        &mut self,
        s: StringRef,
        target_length: i64,
        pad: Option<StringRef>,
    ) -> Result<StringRef, StringError> {
        let b = self.read_str_bytes(s)?;
        let pad_bytes = match pad {
            Some(p) => self.read_str_bytes(p)?,
            None => b" ".to_vec(),
        };
        let want = if target_length > b.len() as i64 {
            match usize::try_from(target_length) {
                Ok(v) => v,
                Err(_) => return self.string_fault(StringError::AllocationOverflow),
            }
        } else {
            b.len()
        };
        self.check_string_alloc(want)?;
        let out = match pad_end_bytes(&b, target_length, &pad_bytes) {
            Ok(v) => v,
            Err(e) => return self.string_fault(e),
        };
        self.alloc_rt_string(&out)
    }

    /// `s.at(index)` (byte offset; negative counts from end).
    pub fn str_at(&mut self, s: StringRef, index: i64) -> Result<Option<u8>, StringError> {
        let b = self.read_str_bytes(s)?;
        match at_bytes(&b, index) {
            Ok(v) => Ok(v),
            Err(e) => self.string_fault(e),
        }
    }

    /// `s.codePointAt(offset)` (offset must be codepoint-aligned).
    pub fn str_code_point_at(
        &mut self,
        s: StringRef,
        offset: i64,
    ) -> Result<Option<u32>, StringError> {
        let b = self.read_str_bytes(s)?;
        match code_point_at_bytes(&b, offset) {
            Ok(v) => Ok(v),
            Err(e) => self.string_fault(e),
        }
    }

    pub fn str_includes(
        &mut self,
        s: StringRef,
        needle: StringRef,
        position: Option<i64>,
    ) -> Result<bool, StringError> {
        let b = self.read_str_bytes(s)?;
        let n = self.read_str_bytes(needle)?;
        match includes_bytes(&b, &n, position.unwrap_or(0)) {
            Ok(v) => Ok(v),
            Err(e) => self.string_fault(e),
        }
    }

    pub fn str_index_of(
        &mut self,
        s: StringRef,
        needle: StringRef,
        position: Option<i64>,
    ) -> Result<i64, StringError> {
        let b = self.read_str_bytes(s)?;
        let n = self.read_str_bytes(needle)?;
        match index_of_bytes(&b, &n, position.unwrap_or(0)) {
            Ok(v) => Ok(v),
            Err(e) => self.string_fault(e),
        }
    }

    pub fn str_last_index_of(
        &mut self,
        s: StringRef,
        needle: StringRef,
        position: Option<i64>,
    ) -> Result<i64, StringError> {
        let b = self.read_str_bytes(s)?;
        let n = self.read_str_bytes(needle)?;
        let pos = position.unwrap_or(b.len() as i64);
        match last_index_of_bytes(&b, &n, pos) {
            Ok(v) => Ok(v),
            Err(e) => self.string_fault(e),
        }
    }

    pub fn str_starts_with(
        &mut self,
        s: StringRef,
        needle: StringRef,
        position: Option<i64>,
    ) -> Result<bool, StringError> {
        let b = self.read_str_bytes(s)?;
        let n = self.read_str_bytes(needle)?;
        match starts_with_bytes(&b, &n, position) {
            Ok(v) => Ok(v),
            Err(e) => self.string_fault(e),
        }
    }

    pub fn str_ends_with(
        &mut self,
        s: StringRef,
        needle: StringRef,
        end_position: Option<i64>,
    ) -> Result<bool, StringError> {
        let b = self.read_str_bytes(s)?;
        let n = self.read_str_bytes(needle)?;
        match ends_with_bytes(&b, &n, end_position) {
            Ok(v) => Ok(v),
            Err(e) => self.string_fault(e),
        }
    }

    /// `s.concat(...args)` / string `+` concatenation.
    pub fn str_concat(
        &mut self,
        s: StringRef,
        args: &[StringRef],
    ) -> Result<StringRef, StringError> {
        let first = self.read_str_bytes(s)?;
        let mut pieces: Vec<Vec<u8>> = Vec::with_capacity(1 + args.len());
        let mut total = first.len();
        pieces.push(first);
        for &a in args {
            let b = self.read_str_bytes(a)?;
            total = match total.checked_add(b.len()) {
                Some(v) => v,
                None => return self.string_fault(StringError::AllocationOverflow),
            };
            pieces.push(b);
        }
        self.check_string_alloc(total)?;
        let refs: Vec<&[u8]> = pieces.iter().map(|p| p.as_slice()).collect();
        let out = match concat_bytes(&refs) {
            Ok(v) => v,
            Err(e) => return self.string_fault(e),
        };
        self.alloc_rt_string(&out)
    }

    /// `s.toString()`.
    pub fn str_to_string(&mut self, s: StringRef) -> Result<StringRef, StringError> {
        let b = self.read_str_bytes(s)?;
        let out = match to_string_bytes(&b) {
            Ok(v) => v,
            Err(e) => return self.string_fault(e),
        };
        self.alloc_rt_string(&out)
    }

    /// `s.valueOf()`.
    pub fn str_value_of(&mut self, s: StringRef) -> Result<StringRef, StringError> {
        let b = self.read_str_bytes(s)?;
        let out = match value_of_bytes(&b) {
            Ok(v) => v,
            Err(e) => return self.string_fault(e),
        };
        self.alloc_rt_string(&out)
    }

    /// `s.toUpperCase()` using the pinned Unicode tables.
    pub fn str_to_upper(&mut self, s: StringRef) -> Result<StringRef, StringError> {
        let b = self.read_str_bytes(s)?;
        let out = match to_upper_bytes(&b) {
            Ok(v) => v,
            Err(e) => return self.string_fault(e),
        };
        self.alloc_rt_string(&out)
    }

    /// `s.toLowerCase()` using the pinned Unicode tables (Final_Sigma aware).
    pub fn str_to_lower(&mut self, s: StringRef) -> Result<StringRef, StringError> {
        let b = self.read_str_bytes(s)?;
        let out = match to_lower_bytes(&b) {
            Ok(v) => v,
            Err(e) => return self.string_fault(e),
        };
        self.alloc_rt_string(&out)
    }

    /// `String.fromCodePoint(cp)`.
    pub fn string_from_code_point(&mut self, cp: i64) -> Result<StringRef, StringError> {
        let out = match encode_code_point(cp) {
            Ok(v) => v,
            Err(e) => return self.string_fault(e),
        };
        self.alloc_rt_string(&out)
    }

    /// `String.fromCodePoint(...cps)`.
    pub fn string_from_code_points(&mut self, cps: &[i64]) -> Result<StringRef, StringError> {
        let out = match from_code_points(cps) {
            Ok(v) => v,
            Err(e) => return self.string_fault(e),
        };
        self.alloc_rt_string(&out)
    }
}

