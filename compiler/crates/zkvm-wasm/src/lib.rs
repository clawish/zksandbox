//! F-03.1: canonical WebAssembly (MVP + memory64) encoder + validator.
//!
//! Canonical rules (zksandbox.md §5 stage 3):
//! - magic `\0asm`, version 1;
//! - sections in fixed spec order: type(1) … data(11); no duplicates;
//! - minimal LEB128 (unsigned and signed) everywhere; no padding;
//! - custom sections: at most one, named `.zksandbox`, emitted last;
//! - function/type indices assigned in source order by the caller;
//! - linear memory is memory64-only: memory limits flag bit `0x04` is required
//!   (IO-B10), min/max and memarg offsets are u64 minimal LEB128, and active
//!   data-segment offsets are i64 expressions.

use std::fmt;

pub const MAGIC: [u8; 4] = [0x00, 0x61, 0x73, 0x6d];
pub const VERSION: [u8; 4] = [1, 0, 0, 0];
pub const SECTION_ORDER: [u8; 11] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
pub const CUSTOM_SECTION: u8 = 0;
pub const ZKSANDBOX_CUSTOM_NAME: &str = ".zksandbox";
pub const MEMORY64_FLAG: u8 = 0x04;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WasmError {
    Truncated,
    BadMagic,
    BadVersion,
    BadSectionOrder(u8),
    DuplicateSection(u8),
    UnknownSection(u8),
    NonMinimalLeb,
    SectionTooLarge,
    BadCustomSection,
    BadCodeBody,
    BadMemorySection,
    /// IO-B10: a memory section whose limits flag lacks the memory64 bit 0x04.
    Memory32,
    BadDataSegment,
    BadMemarg,
    TrailingBytes,
}

impl fmt::Display for WasmError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WasmError::Truncated => f.write_str("truncated wasm"),
            WasmError::BadMagic => f.write_str("bad wasm magic"),
            WasmError::BadVersion => f.write_str("bad wasm version"),
            WasmError::BadSectionOrder(id) => write!(f, "section {id} out of canonical order"),
            WasmError::DuplicateSection(id) => write!(f, "duplicate section {id}"),
            WasmError::UnknownSection(id) => write!(f, "unknown/non-MVP section {id}"),
            WasmError::NonMinimalLeb => f.write_str("non-minimal LEB128"),
            WasmError::SectionTooLarge => f.write_str("section size exceeds input"),
            WasmError::BadCustomSection => f.write_str("non-canonical/duplicate custom section"),
            WasmError::BadCodeBody => f.write_str("malformed code body"),
            WasmError::BadMemorySection => f.write_str("malformed memory section"),
            WasmError::Memory32 => f.write_str("IO-B10: memory64 limits flag bit 0x04 required (memory32 rejected)"),
            WasmError::BadDataSegment => f.write_str("malformed or non-memory64 data segment"),
            WasmError::BadMemarg => f.write_str("malformed memarg (u64 offset required)"),
            WasmError::TrailingBytes => f.write_str("trailing bytes"),
        }
    }
}

impl std::error::Error for WasmError {}

/// Minimal unsigned LEB128 encoding (u32).
pub fn encode_u32_leb(mut v: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity(5);
    loop {
        let mut b = (v & 0x7f) as u8;
        v >>= 7;
        if v != 0 {
            b |= 0x80;
        }
        out.push(b);
        if v == 0 {
            break;
        }
    }
    out
}

/// Minimal unsigned LEB128 encoding (u64).
pub fn encode_u64_leb(mut v: u64) -> Vec<u8> {
    let mut out = Vec::with_capacity(10);
    loop {
        let mut b = (v & 0x7f) as u8;
        v >>= 7;
        if v != 0 {
            b |= 0x80;
        }
        out.push(b);
        if v == 0 {
            break;
        }
    }
    out
}

/// Minimal signed LEB128 encoding (i32/i64; pass i64).
pub fn encode_i64_leb(mut v: i64) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        let byte = (v & 0x7f) as u8;
        v >>= 7;
        let sign = byte & 0x40 != 0;
        let done = (v == 0 && !sign) || (v == -1 && sign);
        out.push(if done { byte } else { byte | 0x80 });
        if done {
            break;
        }
    }
    out
}

/// Decode an unsigned LEB128 u32, rejecting non-minimal encodings.
pub fn decode_u32_leb(buf: &[u8], pos: &mut usize) -> Result<u32, WasmError> {
    let start = *pos;
    let mut result: u32 = 0;
    let mut shift = 0u32;
    loop {
        if *pos >= buf.len() {
            return Err(WasmError::Truncated);
        }
        let b = buf[*pos];
        *pos += 1;
        if shift >= 35 {
            return Err(WasmError::NonMinimalLeb);
        }
        result |= u32::from(b & 0x7f) << shift;
        if b & 0x80 == 0 {
            break;
        }
        shift += 7;
    }
    // minimal: re-encode must equal the bytes consumed
    if encode_u32_leb(result) != buf[start..*pos] {
        return Err(WasmError::NonMinimalLeb);
    }
    Ok(result)
}

/// Decode an unsigned LEB128 u64, rejecting non-minimal or overlong encodings.
pub fn decode_u64_leb(buf: &[u8], pos: &mut usize) -> Result<u64, WasmError> {
    let start = *pos;
    let mut result: u128 = 0;
    let mut shift = 0u32;
    loop {
        if *pos >= buf.len() {
            return Err(WasmError::Truncated);
        }
        let b = buf[*pos];
        *pos += 1;
        if shift >= 70 {
            return Err(WasmError::NonMinimalLeb);
        }
        result |= u128::from(b & 0x7f) << shift;
        if result > u128::from(u64::MAX) {
            return Err(WasmError::NonMinimalLeb);
        }
        if b & 0x80 == 0 {
            break;
        }
        shift += 7;
    }
    let result = result as u64;
    if encode_u64_leb(result) != buf[start..*pos] {
        return Err(WasmError::NonMinimalLeb);
    }
    Ok(result)
}

/// Decode a signed LEB128 i64, rejecting non-minimal encodings.
pub fn decode_i64_leb(buf: &[u8], pos: &mut usize) -> Result<i64, WasmError> {
    let start = *pos;
    let mut result: i128 = 0;
    let mut shift = 0u32;
    loop {
        if *pos >= buf.len() {
            return Err(WasmError::Truncated);
        }
        let b = buf[*pos];
        *pos += 1;
        if shift >= 70 {
            return Err(WasmError::NonMinimalLeb);
        }
        result |= i128::from(b & 0x7f) << shift;
        shift += 7;
        if b & 0x80 == 0 {
            if shift < 128 && (b & 0x40) != 0 {
                result |= !0i128 << shift;
            }
            break;
        }
    }
    if result < i128::from(i64::MIN) || result > i128::from(i64::MAX) {
        return Err(WasmError::NonMinimalLeb);
    }
    let result = result as i64;
    if encode_i64_leb(result) != buf[start..*pos] {
        return Err(WasmError::NonMinimalLeb);
    }
    Ok(result)
}

/// Build the canonical memory64 memory-section payload.
/// `initial`/`maximum` are in 64 KiB pages, encoded as u64 minimal LEB128.
/// The limits flag is `0x04` (no max) or `0x05` (max present).
pub fn encode_memory_section(initial: u64, maximum: Option<u64>) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&encode_u32_leb(1)); // one memory
    match maximum {
        None => out.push(MEMORY64_FLAG),
        Some(_) => out.push(MEMORY64_FLAG | 0x01),
    }
    out.extend_from_slice(&encode_u64_leb(initial));
    if let Some(max) = maximum {
        out.extend_from_slice(&encode_u64_leb(max));
    }
    out
}

/// Build a canonical memarg (`align`, `offset`) with a u64 offset.
pub fn encode_memarg(align: u32, offset: u64) -> Vec<u8> {
    let mut out = encode_u32_leb(align);
    out.extend_from_slice(&encode_u64_leb(offset));
    out
}

/// Build a section payload (id + size + payload) using minimal LEB.
fn section_bytes(id: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(1 + 5 + payload.len());
    out.push(id);
    out.extend_from_slice(&encode_u32_leb(payload.len() as u32));
    out.extend_from_slice(payload);
    out
}

/// Encode a canonical MVP+memory64 module from `(section_id, payload)` pairs.
/// The encoder orders known sections canonically; duplicate sections are an error.
/// Custom sections are accepted only as a single `.zksandbox` payload (id 0), emitted last.
pub fn encode_module(sections: &[(u8, Vec<u8>)]) -> Result<Vec<u8>, WasmError> {
    let mut by_id: [Option<&[u8]>; 12] = [None; 12];
    let mut custom: Option<&[u8]> = None;
    for (id, payload) in sections {
        if *id == CUSTOM_SECTION {
            if custom.is_some() {
                return Err(WasmError::BadCustomSection);
            }
            custom = Some(payload);
        } else if (1..=11).contains(id) {
            if by_id[*id as usize].is_some() {
                return Err(WasmError::DuplicateSection(*id));
            }
            by_id[*id as usize] = Some(payload);
        } else {
            return Err(WasmError::UnknownSection(*id));
        }
    }
    let mut out = Vec::new();
    out.extend_from_slice(&MAGIC);
    out.extend_from_slice(&VERSION);
    for id in SECTION_ORDER {
        if let Some(p) = by_id[id as usize] {
            out.extend_from_slice(&section_bytes(id, p));
        }
    }
    if let Some(payload) = custom {
        // payload = name (u32 len + bytes) + content
        let mut p = Vec::new();
        let name = ZKSANDBOX_CUSTOM_NAME.as_bytes();
        p.extend_from_slice(&encode_u32_leb(name.len() as u32));
        p.extend_from_slice(name);
        p.extend_from_slice(payload);
        out.extend_from_slice(&section_bytes(CUSTOM_SECTION, &p));
    }
    Ok(out)
}

/// Parse a module's sections (non-validating beyond framing/LEB minimality).
/// Returns `(section_id, payload_slice)` pairs; custom section payload includes the name.
pub fn parse_sections(bytes: &[u8]) -> Result<Vec<(u8, Vec<u8>)>, WasmError> {
    if bytes.len() < 8 {
        return Err(WasmError::Truncated);
    }
    if bytes[0..4] != MAGIC {
        return Err(WasmError::BadMagic);
    }
    if bytes[4..8] != VERSION {
        return Err(WasmError::BadVersion);
    }
    let mut pos = 8usize;
    let mut out = Vec::new();
    while pos < bytes.len() {
        let id = bytes[pos];
        pos += 1;
        let len = decode_u32_leb(bytes, &mut pos)? as usize;
        if pos + len > bytes.len() {
            return Err(WasmError::SectionTooLarge);
        }
        out.push((id, bytes[pos..pos + len].to_vec()));
        pos += len;
    }
    Ok(out)
}

/// Validate a canonical MVP+memory64 module.
pub fn validate(bytes: &[u8]) -> Result<(), WasmError> {
    let sections = parse_sections(bytes)?;
    let mut last_order: u8 = 0;
    let mut seen = [false; 13];
    let mut custom_seen = false;
    for (id, payload) in &sections {
        if *id == CUSTOM_SECTION {
            if custom_seen {
                return Err(WasmError::BadCustomSection);
            }
            custom_seen = true;
            let mut pos = 0usize;
            let nlen = decode_u32_leb(payload, &mut pos)? as usize;
            if pos + nlen > payload.len() {
                return Err(WasmError::BadCustomSection);
            }
            if &payload[pos..pos + nlen] != ZKSANDBOX_CUSTOM_NAME.as_bytes() {
                return Err(WasmError::BadCustomSection);
            }
            continue;
        }
        if *id == 0 || !(1..=11).contains(id) {
            return Err(WasmError::UnknownSection(*id));
        }
        if seen[*id as usize] {
            return Err(WasmError::DuplicateSection(*id));
        }
        seen[*id as usize] = true;
        if *id <= last_order {
            return Err(WasmError::BadSectionOrder(*id));
        }
        last_order = *id;
        match *id {
            5 => validate_memory_section(payload)?,
            10 => validate_code_section(payload)?,
            11 => validate_data_section(payload)?,
            _ => {}
        }
    }
    // custom section must be last if present
    if let Some(&(id, _)) = sections.last() {
        if custom_seen && id != CUSTOM_SECTION {
            return Err(WasmError::BadCustomSection);
        }
    }
    Ok(())
}

fn validate_memory_section(payload: &[u8]) -> Result<(), WasmError> {
    let mut pos = 0usize;
    let count = decode_u32_leb(payload, &mut pos)?;
    if count > 1 {
        // The stage-3 closed feature set is single-memory (no multi-memory).
        return Err(WasmError::BadMemorySection);
    }
    for _ in 0..count {
        if pos >= payload.len() {
            return Err(WasmError::BadMemorySection);
        }
        let flag = payload[pos];
        pos += 1;
        if flag & MEMORY64_FLAG == 0 {
            return Err(WasmError::Memory32);
        }
        // Only plain memory64 (0x04) or memory64 with maximum (0x05) are valid;
        // shared memories and unknown flag bits are outside the closed feature set.
        if flag != MEMORY64_FLAG && flag != MEMORY64_FLAG | 0x01 {
            return Err(WasmError::BadMemorySection);
        }
        let min = decode_u64_leb(payload, &mut pos)?;
        if flag & 0x01 != 0 {
            let max = decode_u64_leb(payload, &mut pos)?;
            if max < min {
                return Err(WasmError::BadMemorySection);
            }
        }
    }
    if pos != payload.len() {
        return Err(WasmError::BadMemorySection);
    }
    Ok(())
}

fn validate_data_section(payload: &[u8]) -> Result<(), WasmError> {
    let mut pos = 0usize;
    let count = decode_u32_leb(payload, &mut pos)?;
    for _ in 0..count {
        let flags = decode_u32_leb(payload, &mut pos)?;
        // Only active segment for memory 0 is in the closed MVP+memory64 set
        // (no passive segments / bulk memory).
        if flags != 0 {
            return Err(WasmError::BadDataSegment);
        }
        if pos >= payload.len() {
            return Err(WasmError::BadDataSegment);
        }
        // memory64 active segment offset expression MUST be i64.const <sleb64> end.
        if payload[pos] != 0x42 {
            return Err(WasmError::BadDataSegment);
        }
        pos += 1;
        decode_i64_leb(payload, &mut pos)?;
        if pos >= payload.len() || payload[pos] != 0x0b {
            return Err(WasmError::BadDataSegment);
        }
        pos += 1;
        let len = decode_u32_leb(payload, &mut pos)? as usize;
        if pos + len > payload.len() {
            return Err(WasmError::BadDataSegment);
        }
        pos += len;
    }
    if pos != payload.len() {
        return Err(WasmError::BadDataSegment);
    }
    Ok(())
}

fn validate_code_section(payload: &[u8]) -> Result<(), WasmError> {
    let mut pos = 0usize;
    let count = decode_u32_leb(payload, &mut pos)?;
    for _ in 0..count {
        let size = decode_u32_leb(payload, &mut pos)? as usize;
        if size == 0 || pos + size > payload.len() {
            return Err(WasmError::BadCodeBody);
        }
        let body = &payload[pos..pos + size];
        validate_code_body(body)?;
        pos += size;
    }
    if pos != payload.len() {
        return Err(WasmError::BadCodeBody);
    }
    Ok(())
}

fn skip_blocktype(body: &[u8], pos: &mut usize) -> Result<(), WasmError> {
    if *pos >= body.len() {
        return Err(WasmError::BadCodeBody);
    }
    match body[*pos] {
        0x40 | 0x7f | 0x7e | 0x7d | 0x7c => {
            *pos += 1;
            Ok(())
        }
        _ => {
            // s33 type index; non-negative.
            let v = decode_i64_leb(body, pos)?;
            if v < 0 {
                return Err(WasmError::BadCodeBody);
            }
            Ok(())
        }
    }
}

fn validate_code_body(body: &[u8]) -> Result<(), WasmError> {
    let mut pos = 0usize;
    let nloc = decode_u32_leb(body, &mut pos)?;
    for _ in 0..nloc {
        let _count = decode_u32_leb(body, &mut pos)?;
        if pos >= body.len() {
            return Err(WasmError::BadCodeBody);
        }
        // valtype must be one of the closed numeric/vector-free set.
        match body[pos] {
            0x7f | 0x7e | 0x7d | 0x7c => pos += 1,
            _ => return Err(WasmError::BadCodeBody),
        }
    }
    // Walk instructions until the function-closing 0x0b. Track block nesting
    // so nested `end`s are not mistaken for the function end.
    let mut depth = 1usize;
    while pos < body.len() {
        let op = body[pos];
        pos += 1;
        match op {
            0x00 | 0x01 | 0x05 | 0x0f | 0x1a | 0x1b => {}
            0x02 | 0x03 | 0x04 => {
                skip_blocktype(body, &mut pos)?;
                depth += 1;
            }
            0x0b => {
                depth -= 1;
                if depth == 0 {
                    return if pos == body.len() {
                        Ok(())
                    } else {
                        Err(WasmError::BadCodeBody)
                    };
                }
            }
            0x0c | 0x0d | 0x10 => {
                decode_u32_leb(body, &mut pos)?;
            }
            0x0e => {
                let n = decode_u32_leb(body, &mut pos)?;
                for _ in 0..=n {
                    decode_u32_leb(body, &mut pos)?;
                }
            }
            0x11 => {
                decode_u32_leb(body, &mut pos)?;
                let tbl = decode_u32_leb(body, &mut pos)?;
                if tbl != 0 {
                    return Err(WasmError::BadCodeBody);
                }
            }
            0x20..=0x24 => {
                decode_u32_leb(body, &mut pos)?;
            }
            0x28..=0x3e => {
                // memarg: align (u32) + offset (u64 minimal LEB in memory64).
                decode_u32_leb(body, &mut pos).map_err(|e| match e {
                    WasmError::Truncated => WasmError::BadMemarg,
                    other => other,
                })?;
                decode_u64_leb(body, &mut pos).map_err(|e| match e {
                    WasmError::Truncated | WasmError::NonMinimalLeb => WasmError::BadMemarg,
                    other => other,
                })?;
            }
            0x3f | 0x40 => {
                // memory.size / memory.grow: immediate is memory index (0).
                let idx = decode_u32_leb(body, &mut pos)?;
                if idx != 0 {
                    return Err(WasmError::BadCodeBody);
                }
            }
            0x41 => {
                decode_i64_leb(body, &mut pos)?;
            }
            0x42 => {
                decode_i64_leb(body, &mut pos)?;
            }
            0x43 => {
                if pos + 4 > body.len() {
                    return Err(WasmError::Truncated);
                }
                pos += 4;
            }
            0x44 => {
                if pos + 8 > body.len() {
                    return Err(WasmError::Truncated);
                }
                pos += 8;
            }
            0x45..=0xbf => {}
            _ => return Err(WasmError::BadCodeBody),
        }
    }
    Err(WasmError::BadCodeBody)
}

/// Convenience: encode the canonical tiny fixture module used in tests:
/// `(module (func (export "f") (result i32) i32.const 42))`.
pub fn tiny_fixture() -> Vec<u8> {
    let mut ty = Vec::new();
    ty.extend_from_slice(&encode_u32_leb(1));
    ty.push(0x60);
    ty.extend_from_slice(&encode_u32_leb(0));
    ty.extend_from_slice(&encode_u32_leb(1));
    ty.push(0x7f);
    let mut func = Vec::new();
    func.extend_from_slice(&encode_u32_leb(1));
    func.extend_from_slice(&encode_u32_leb(0));
    let mut exp = Vec::new();
    exp.extend_from_slice(&encode_u32_leb(1));
    exp.extend_from_slice(&encode_u32_leb(1));
    exp.push(b'f');
    exp.push(0x00);
    exp.extend_from_slice(&encode_u32_leb(0));
    let mut body = vec![0x00, 0x41, 0x2a, 0x0b];
    let mut code = Vec::new();
    code.extend_from_slice(&encode_u32_leb(1));
    code.extend_from_slice(&encode_u32_leb(body.len() as u32));
    code.append(&mut body);
    encode_module(&[
        (1, ty),
        (3, func),
        (7, exp),
        (10, code),
    ])
    .expect("fixture canonical")
}
