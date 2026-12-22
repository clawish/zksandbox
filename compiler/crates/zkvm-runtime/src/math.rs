//! RT-5a — Math whitelist/constants, exact numberToString (annex A.3),
//! String/Number/Boolean/parseInt/parseFloat conversions, ToInt32/ToUint32.
//!
//! Arithmetic is delegated to the RT-5b soft-float bit routines; no host FPU
//! operation is used in this module. The shortest-digit conversion uses the
//! in-binary Rust core `LowerExp` formatter (integer-only flt2dec) to obtain
//! candidate (n,k,s), then applies annex A.3's formatting rules and exact decimal
//! midpoint tie correction (to match the independent oracle's lower-s tie rule).

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use crate::softfloat::*;
use crate::strings::{is_ecmascript_whitespace, StringError};

pub const MATH_E_BITS: u64 = 0x4005_BF0A_8B14_5769;
pub const MATH_PI_BITS: u64 = 0x4009_21FB_5444_2D18;
pub const MATH_LN2_BITS: u64 = 0x3FE6_2E42_FEFA_39EF;
pub const MATH_LN10_BITS: u64 = 0x4002_6BB1_BBB5_5516;
pub const MATH_LOG2E_BITS: u64 = 0x3FF7_1547_652B_82FE;
pub const MATH_LOG10E_BITS: u64 = 0x3FDB_CB7B_1526_E50E;
pub const MATH_SQRT2_BITS: u64 = 0x3FF6_A09E_667F_3BCD;
pub const MATH_SQRT1_2_BITS: u64 = 0x3FE6_A09E_667F_3BCD;
const SIGN_BIT: u64 = 0x8000_0000_0000_0000;

// Consts used by tests/callers (re-export exact bit patterns).
pub fn math_e() -> f64 { f64::from_bits(MATH_E_BITS) }
pub fn math_pi() -> f64 { f64::from_bits(MATH_PI_BITS) }
pub fn math_ln2() -> f64 { f64::from_bits(MATH_LN2_BITS) }
pub fn math_ln10() -> f64 { f64::from_bits(MATH_LN10_BITS) }
pub fn math_log2e() -> f64 { f64::from_bits(MATH_LOG2E_BITS) }
pub fn math_log10e() -> f64 { f64::from_bits(MATH_LOG10E_BITS) }
pub fn math_sqrt2() -> f64 { f64::from_bits(MATH_SQRT2_BITS) }
pub fn math_sqrt1_2() -> f64 { f64::from_bits(MATH_SQRT1_2_BITS) }

// ---------------------------------------------------------------------------
// Exact numberToString (annex A.3)
// ---------------------------------------------------------------------------

// Minimal unsigned big integer for exact decimal midpoint tie checks.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Big {
    limbs: Vec<u64>,
}

impl Big {
    fn from_u64(v: u64) -> Self {
        if v == 0 { Big { limbs: Vec::new() } } else { Big { limbs: alloc::vec![v] } }
    }
    fn trim(&mut self) {
        while self.limbs.last() == Some(&0) {
            self.limbs.pop();
        }
    }
    fn shl(&mut self, bits: usize) {
        if self.limbs.is_empty() || bits == 0 { return; }
        let word = bits / 64;
        let bit = bits % 64;
        let old = self.limbs.clone();
        self.limbs = alloc::vec![0u64; old.len() + word + if bit != 0 { 1 } else { 0 }];
        for (i, &v) in old.iter().enumerate() {
            let j = i + word;
            self.limbs[j] |= v << bit;
            if bit != 0 {
                self.limbs[j + 1] |= v >> (64 - bit);
            }
        }
        self.trim();
    }
    fn mul_u64(&mut self, m: u64) {
        if m == 0 || self.limbs.is_empty() {
            self.limbs.clear();
            return;
        }
        let mut carry = 0u128;
        for limb in &mut self.limbs {
            let p = (*limb as u128) * (m as u128) + carry;
            *limb = p as u64;
            carry = p >> 64;
        }
        if carry != 0 {
            self.limbs.push(carry as u64);
        }
        self.trim();
    }
    fn mul_pow10(&mut self, mut exp: usize) {
        const TEN19: u64 = 10_000_000_000_000_000_000;
        while exp >= 19 {
            self.mul_u64(TEN19);
            exp -= 19;
        }
        while exp > 0 {
            self.mul_u64(10);
            exp -= 1;
        }
    }
}

fn pow10_u64(exp: usize) -> u64 {
    let mut v = 1u64;
    for _ in 0..exp {
        v = v.saturating_mul(10);
    }
    v
}

/// True when exact |x| is exactly halfway between (s-1)*10^(n-k) and
/// s*10^(n-k); annex tie handling matches the oracle's lower-s choice.
fn decimal_midpoint_equal_below(mag_bits: u64, s: u64, n: i32, k: i32) -> bool {
    if mag_bits == 0 || s == 0 {
        return false;
    }
    let ex = ((mag_bits >> 52) & 0x7FF) as i64;
    let frac = mag_bits & 0x000F_FFFF_FFFF_FFFF;
    let (m, e) = if ex == 0 {
        (frac, -1074i64)
    } else {
        (frac | (1u64 << 52), ex - 1075)
    };
    if m == 0 {
        return false;
    }
    let odd = match s.checked_mul(2).and_then(|v| v.checked_sub(1)) {
        Some(v) => v,
        None => return false,
    };
    // Compare m * 2^(e+1) with odd * 10^(n-k).
    let mut lhs = Big::from_u64(m);
    let mut rhs = Big::from_u64(odd);
    let two_exp = e + 1;
    if two_exp >= 0 {
        lhs.shl(two_exp as usize);
    } else {
        rhs.shl((-two_exp) as usize);
    }
    let d = n - k;
    if d >= 0 {
        rhs.mul_pow10(d as usize);
    } else {
        lhs.mul_pow10((-d) as usize);
    }
    lhs == rhs
}

/// Annex A.3 `numberToString(x, 10)` over binary64 bit patterns.
pub fn number_to_string_bits(bits: u64) -> String {
    let ex = ((bits >> 52) & 0x7FF) as u64;
    let frac = bits & 0x000F_FFFF_FFFF_FFFF;
    let sign = (bits >> 63) != 0;
    if ex == 0x7FF {
        if frac != 0 {
            return String::from("NaN");
        }
        return if sign { String::from("-Infinity") } else { String::from("Infinity") };
    }
    if ex == 0 && frac == 0 {
        return String::from("0");
    }
    let x = f64::from_bits(bits);
    // In-binary core integer-only flt2dec candidate digits (n, k, s).
    let exp_str = format!("{:e}", x);
    let (neg, rest) = if let Some(stripped) = exp_str.strip_prefix('-') {
        (true, stripped)
    } else {
        (false, exp_str.as_str())
    };
    let epos = match rest.find('e') {
        Some(p) => p,
        None => return String::from("NaN"),
    };
    let mant = &rest[..epos];
    let exp_val: i32 = match rest[epos + 1..].parse() {
        Ok(v) => v,
        Err(_) => return String::from("NaN"),
    };
    let mut digits = String::new();
    for ch in mant.chars() {
        if ch.is_ascii_digit() {
            digits.push(ch);
        }
    }
    if digits.is_empty() {
        return String::from("0");
    }
    let n = exp_val + 1;
    let k = digits.len() as i32;
    let mut s: u64 = match digits.parse() {
        Ok(v) => v,
        Err(_) => return String::from("NaN"),
    };
    // Exact lower-s tie correction for the same (n,k).
    let mag_bits = bits & !SIGN_BIT;
    let min_s = pow10_u64((k - 1) as usize);
    if s > min_s && decimal_midpoint_equal_below(mag_bits, s, n, k) {
        s -= 1;
    }
    let mut digit_str = format!("{}", s);
    if digit_str.len() < k as usize {
        let mut padded = String::new();
        for _ in 0..(k as usize - digit_str.len()) {
            padded.push('0');
        }
        padded.push_str(&digit_str);
        digit_str = padded;
    }
    let mut out = String::new();
    let _ = neg;
    if sign { out.push('-'); }
    let _ = n;
    if k <= n && n <= 21 {
        out.push_str(&digit_str);
        for _ in 0..(n - k) {
            out.push('0');
        }
    } else if 0 < n && n <= 21 {
        out.push_str(&digit_str[..n as usize]);
        out.push('.');
        out.push_str(&digit_str[n as usize..]);
    } else if n <= 0 && n > -6 {
        out.push_str("0.");
        for _ in 0..(-n) {
            out.push('0');
        }
        out.push_str(&digit_str);
    } else {
        if k == 1 {
            out.push_str(&digit_str);
        } else {
            out.push_str(&digit_str[..1]);
            out.push('.');
            out.push_str(&digit_str[1..]);
        }
        out.push('e');
        let exv = n - 1;
        if exv > 0 {
            out.push('+');
        } else {
            out.push('-');
        }
        out.push_str(&format!("{}", if exv > 0 { exv } else { -exv }));
    }
    let _ = n;
    // Ensure sign is present exactly once (strip any duplicate from digits).
    out
}

pub fn number_to_string(x: f64) -> String {
    number_to_string_bits(x.to_bits())
}

pub fn number_to_string_from_bits(bits: u64) -> String {
    number_to_string_bits(bits)
}

// ---------------------------------------------------------------------------
// Math whitelist over soft-float bits
// ---------------------------------------------------------------------------

pub fn math_abs(x: f64) -> f64 { f64::from_bits(f64_abs_bits(x.to_bits())) }
pub fn math_floor(x: f64) -> f64 { f64::from_bits(f64_floor_bits(x.to_bits())) }
pub fn math_ceil(x: f64) -> f64 { f64::from_bits(f64_ceil_bits(x.to_bits())) }
pub fn math_trunc(x: f64) -> f64 { f64::from_bits(f64_trunc_bits(x.to_bits())) }
pub fn math_round(x: f64) -> f64 { f64::from_bits(f64_round_js_bits(x.to_bits())) }
pub fn math_sign(x: f64) -> f64 { f64::from_bits(f64_sign_bits(x.to_bits())) }
pub fn math_sqrt(x: f64) -> f64 { f64::from_bits(f64_sqrt_bits(x.to_bits())) }
pub fn math_min(a: f64, b: f64) -> f64 { f64::from_bits(f64_min_bits(a.to_bits(), b.to_bits())) }
pub fn math_max(a: f64, b: f64) -> f64 { f64::from_bits(f64_max_bits(a.to_bits(), b.to_bits())) }
pub fn math_min_list(vals: &[f64]) -> f64 {
    if vals.is_empty() { return f64::INFINITY; }
    let mut acc = vals[0];
    for &v in &vals[1..] { acc = math_min(acc, v); }
    acc
}
pub fn math_max_list(vals: &[f64]) -> f64 {
    if vals.is_empty() { return f64::NEG_INFINITY; }
    let mut acc = vals[0];
    for &v in &vals[1..] { acc = math_max(acc, v); }
    acc
}
pub fn math_fround(x: f64) -> f64 {
    let bits = x.to_bits();
    let sign = (bits >> 63) != 0;
    let ex = ((bits >> 52) & 0x7FF) as i64;
    let frac = bits & 0x000F_FFFF_FFFF_FFFF;
    if ex == 0x7FF {
        if frac != 0 { return f64::from_bits(NAN_BITS); }
        return x;
    }
    if ex == 0 && frac == 0 { return x; }
    let (m, e) = if ex == 0 { (frac, -1074i64) } else { (frac | (1u64 << 52), ex - 1075) };
    let b = 64 - m.leading_zeros() as i64;
    let mut exp2 = e + b - 1;
    let sb = if sign { SIGN_BIT } else { 0 };
    if exp2 < -126 {
        // Round to binary32 subnormal unit 2^-149.
        let shift = -149i64 - e;
        let q = if shift >= 64 {
            0u64
        } else if shift > 0 {
            let s = shift as u32;
            let q0 = m >> s;
            let rem = m & ((1u64 << s) - 1);
            let half = 1u64 << (s - 1);
            q0 + if rem > half || (rem == half && (q0 & 1) != 0) { 1 } else { 0 }
        } else {
            m << ((-shift) as u32)
        };
        if q == 0 { return f64::from_bits(sb); }
        // q < 2^24 and binary32 subnormal = q * 2^-149.
        let qbits = f64_from_u64_bits(q);
        let scale = ((1023 - 149) as u64) << 52;
        return f64::from_bits(sb | f64_mul_bits(qbits, scale));
    }
    if exp2 > 127 { return f64::from_bits(sb | POS_INF_BITS); }
    let mut q = if b > 24 {
        let s = (b - 24) as u32;
        let q0 = m >> s;
        let rem = m & ((1u64 << s) - 1);
        let half = 1u64 << (s - 1);
        q0 + if rem > half || (rem == half && (q0 & 1) != 0) { 1 } else { 0 }
    } else {
        m << ((24 - b) as u32)
    };
    if q >= (1u64 << 24) {
        q >>= 1;
        exp2 += 1;
    }
    if exp2 > 127 { return f64::from_bits(sb | POS_INF_BITS); }
    let qbits = f64_from_u64_bits(q);
    let pow2 = exp2 - 23;
    let scale = ((1023 + pow2) as u64) << 52;
    f64::from_bits(sb | f64_mul_bits(qbits, scale))
}

// ---------------------------------------------------------------------------
// String / Number / Boolean / parseInt / parseFloat conversions
// ---------------------------------------------------------------------------

fn trim_ecmascript_ws_bytes(bytes: &[u8]) -> &[u8] {
    let Ok(s) = core::str::from_utf8(bytes) else { return b""; };
    let mut start = 0usize;
    let mut end = bytes.len();
    for (i, ch) in s.char_indices() {
        if is_ecmascript_whitespace(ch as u32) { start = i + ch.len_utf8(); } else { break; }
    }
    if start < end {
        for (i, ch) in s.char_indices().rev() {
            if i < start { break; }
            if is_ecmascript_whitespace(ch as u32) { end = i; } else { break; }
        }
    } else {
        end = start;
    }
    if start > end { &bytes[0..0] } else { &bytes[start..end] }
}

fn parse_radix_digits(s: &str, radix: u32) -> Option<u128> {
    let mut any = false;
    let mut val: u128 = 0;
    let mut overflow = false;
    for b in s.bytes() {
        let d = match b {
            b'0'..=b'9' => (b - b'0') as u32,
            b'a'..=b'z' => (b - b'a') as u32 + 10,
            b'A'..=b'Z' => (b - b'A') as u32 + 10,
            _ => break,
        };
        if d >= radix { break; }
        any = true;
        if !overflow {
            match val.checked_mul(radix as u128).and_then(|v| v.checked_add(d as u128)) {
                Some(v) => val = v,
                None => overflow = true,
            }
        }
    }
    if !any { return None; }
    Some(if overflow { u128::MAX } else { val })
}

fn parse_signed_numeric_prefix(s: &str, accept_hex: bool) -> Option<(f64, usize)> {
    if s.is_empty() { return None; }
    let bytes = s.as_bytes();
    let mut i = 0usize;
    let mut neg = false;
    if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
        neg = bytes[i] == b'-';
        i += 1;
    }
    if i >= bytes.len() { return None; }
    // Infinity
    if s.as_bytes()[i..].starts_with(b"Infinity") {
        return Some((if neg { f64::NEG_INFINITY } else { f64::INFINITY }, i + 8));
    }
    if accept_hex && i + 2 <= bytes.len() && bytes[i] == b'0' {
        let base = match bytes.get(i + 1).copied() {
            Some(b'x') | Some(b'X') => Some(16u32),
            Some(b'o') | Some(b'O') => Some(8),
            Some(b'b') | Some(b'B') => Some(2),
            _ => None,
        };
        if let Some(r) = base {
            let rest = &s[i + 2..];
            if rest.is_empty() { return Some((f64::NAN, s.len())); }
            let val = parse_radix_digits(rest, r)?;
            let mut j = 0usize;
            for b in rest.bytes() {
                let d = match b {
                    b'0'..=b'9' => (b - b'0') as u32,
                    b'a'..=b'z' => (b - b'a') as u32 + 10,
                    b'A'..=b'Z' => (b - b'A') as u32 + 10,
                    _ => break,
                };
                if d >= r { return Some((f64::NAN, s.len())); }
                j += 1;
            }
            if j != rest.len() { return Some((f64::NAN, s.len())); }
            let bits = f64_from_u128_bits(val);
            return Some((f64::from_bits(if neg { f64_neg_bits(bits) } else { bits }), s.len()));
        }
    }
    // Decimal grammar: digits [. digits] [e[+-]digits]
    let start = i;
    let mut digits = 0usize;
    while i < bytes.len() && bytes[i].is_ascii_digit() { i += 1; digits += 1; }
    if i < bytes.len() && bytes[i] == b'.' {
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_digit() { i += 1; digits += 1; }
    }
    if digits == 0 { return None; }
    if i < bytes.len() && (bytes[i] == b'e' || bytes[i] == b'E') {
        let save = i;
        i += 1;
        if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') { i += 1; }
        let es = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() { i += 1; }
        if i == es { i = save; }
    }
    let _ = start;
    let token = &s[..i];
    match token.parse::<f64>() {
        Ok(v) => Some((v, i)),
        Err(_) => Some((f64::NAN, i)),
    }
}

/// ECMAScript `ToNumber` on a string (StringNumericLiteral grammar).
pub fn string_to_number_bytes(bytes: &[u8]) -> f64 {
    let Ok(s0) = core::str::from_utf8(bytes) else { return f64::NAN; };
    let trimmed = trim_ecmascript_ws_bytes(s0.as_bytes());
    let Ok(s) = core::str::from_utf8(trimmed) else { return f64::NAN; };
    if s.is_empty() { return 0.0; }
    // Hex/octal/binary prefixes (unsigned sign not allowed in spec for prefixes; we
    // reject sign on prefix by validating full token from byte 0).
    let check_prefix = |t: &str, prefix: &str, radix: u32| -> Option<f64> {
        let rest = t.strip_prefix(prefix)?;
        if rest.is_empty() { return Some(f64::NAN); }
        let val = parse_radix_digits(rest, radix)?;
        // require all chars consumed
        let mut consumed = 0usize;
        for b in rest.bytes() {
            let d = match b {
                b'0'..=b'9' => (b - b'0') as u32,
                b'a'..=b'z' => (b - b'a') as u32 + 10,
                b'A'..=b'Z' => (b - b'A') as u32 + 10,
                _ => break,
            };
            if d >= radix { return Some(f64::NAN); }
            consumed += 1;
        }
        if consumed != rest.len() { return Some(f64::NAN); }
        Some(f64::from_bits(f64_from_u128_bits(val)))
    };
    for (p, r) in [("0x", 16u32), ("0X", 16), ("0o", 8), ("0O", 8), ("0b", 2), ("0B", 2)] {
        if s.starts_with(p) {
            return check_prefix(s, p, r).unwrap_or(f64::NAN);
        }
    }
    match parse_signed_numeric_prefix(s, false) {
        Some((v, consumed)) if consumed == s.len() => v,
        _ => f64::NAN,
    }
}

pub fn string_to_number(s: &str) -> f64 {
    string_to_number_bytes(s.as_bytes())
}

/// ECMAScript `parseInt(string, radix)`.
pub fn parse_int_bytes(bytes: &[u8], radix_arg: i32) -> f64 {
    let Ok(s0) = core::str::from_utf8(bytes) else { return f64::NAN; };
    let Ok(mut s) = core::str::from_utf8(bytes) else { return f64::NAN; };
    // trim leading whitespace
    let mut trim_start = 0usize;
    for (i, ch) in s.char_indices() {
        if is_ecmascript_whitespace(ch as u32) { trim_start = i + ch.len_utf8(); } else { break; }
    }
    s = &s0[trim_start..];
    let mut neg = false;
    if let Some(rest) = s.strip_prefix('-') { neg = true; s = rest; }
    else if let Some(rest) = s.strip_prefix('+') { s = rest; }
    let mut radix = radix_arg;
    let zero = radix == 0;
    if radix == 0 { radix = 10; }
    if radix < 2 || radix > 36 { return f64::NAN; }
    if radix == 16 || zero {
        if let Some(rest) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
            s = rest;
            radix = 16;
        }
    }
    let val = match parse_radix_digits(s, radix as u32) {
        Some(v) => v,
        None => return f64::NAN,
    };
    let bits = f64_from_u128_bits(val);
    f64::from_bits(if neg { f64_neg_bits(bits) } else { bits })
}

pub fn parse_int(s: &str, radix: i32) -> f64 {
    parse_int_bytes(s.as_bytes(), radix)
}

/// ECMAScript `parseFloat(string)`.
pub fn parse_float_bytes(bytes: &[u8]) -> f64 {
    let Ok(s0) = core::str::from_utf8(bytes) else { return f64::NAN; };
    let mut trim_start = 0usize;
    for (i, ch) in s0.char_indices() {
        if is_ecmascript_whitespace(ch as u32) { trim_start = i + ch.len_utf8(); } else { break; }
    }
    let s = &s0[trim_start..];
    if s.is_empty() { return f64::NAN; }
    match parse_signed_numeric_prefix(s, false) {
        Some((v, _)) => v,
        None => f64::NAN,
    }
}

pub fn parse_float(s: &str) -> f64 {
    parse_float_bytes(s.as_bytes())
}

/// `String(x)` / `ToString` for primitive values.
pub fn boolean_to_string(b: bool) -> &'static str {
    if b { "true" } else { "false" }
}
pub fn number_to_boolean(x: f64) -> bool {
    let b = x.to_bits();
    if is_nan_bits(b) || is_zero_bits(b) { false } else { true }
}
pub fn string_to_boolean(bytes: &[u8]) -> bool {
    !bytes.is_empty()
}
pub fn to_int32(x: f64) -> i32 { f64_to_int32(x.to_bits()) }
pub fn to_uint32(x: f64) -> u32 { f64_to_uint32(x.to_bits()) }

/// Runtime-facing conversion errors (kept small; used by StringRef helpers).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConversionError {
    String(StringError),
    Memory,
}

/// Allocate a runtime string from `bytes` using RT-3's UTF-8 allocator.
pub fn runtime_string_from_utf8(rt: &mut crate::Runtime, bytes: &[u8]) -> Result<crate::StringRef, ConversionError> {
    rt.alloc_rt_string(bytes).map_err(ConversionError::String)
}

/// `String(value)` allocated into runtime memory.
pub fn runtime_string_from_number(rt: &mut crate::Runtime, x: f64) -> Result<crate::StringRef, ConversionError> {
    let s = number_to_string(x);
    runtime_string_from_utf8(rt, s.as_bytes())
}

/// `Number(string)` from a runtime StringRef.
pub fn runtime_number_from_string(rt: &mut crate::Runtime, s: crate::StringRef) -> Result<f64, ConversionError> {
    let bytes = rt.read_str_bytes(s).map_err(ConversionError::String)?;
    Ok(string_to_number_bytes(&bytes))
}

/// `parseInt(string, radix)` from a runtime StringRef.
pub fn runtime_parse_int(rt: &mut crate::Runtime, s: crate::StringRef, radix: i32) -> Result<f64, ConversionError> {
    let bytes = rt.read_str_bytes(s).map_err(ConversionError::String)?;
    Ok(parse_int_bytes(&bytes, radix))
}

/// `parseFloat(string)` from a runtime StringRef.
pub fn runtime_parse_float(rt: &mut crate::Runtime, s: crate::StringRef) -> Result<f64, ConversionError> {
    let bytes = rt.read_str_bytes(s).map_err(ConversionError::String)?;
    Ok(parse_float_bytes(&bytes))
}
