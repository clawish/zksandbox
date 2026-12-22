//! F-18 (Annex D.4) — exact `Number` conversions over binary64 bit patterns:
//! `toFixed`, `toPrecision`, `toExponential`, and non-10 radix `toString`.
//! No host FPU or host formatting is used; all decimal/radix work is exact
//! integer Big arithmetic on the binary64 significand/exponent.
//! This crate is separate from the v1 runtime crate so v1 images stay byte-identical.
#![no_std]
extern crate alloc;

use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::cmp::Ordering;

use zkvm_runtime::math::number_to_string_bits;

/// Non-canonical NaN bit pattern passed by lowering only for an `undefined`
/// digits/radix argument (JS ToIntegerOrInfinity cannot observe NaN payloads).
pub const UNDEF_SENTINEL: u64 = 0x7FF8_0000_0000_0001;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NumFormatError {
    RadixOutOfRange,      // R-10
    PrecisionOutOfRange,  // R-11
    ToFixedOutOfRange,    // R-19
}

impl NumFormatError {
    pub fn message(self) -> &'static str {
        match self {
            NumFormatError::RadixOutOfRange => "radix out of range",
            NumFormatError::PrecisionOutOfRange => "precision out of range",
            NumFormatError::ToFixedOutOfRange => "toFixed digits out of range",
        }
    }
    pub fn code(self) -> i32 {
        match self {
            NumFormatError::RadixOutOfRange => 1,
            NumFormatError::PrecisionOutOfRange => 2,
            NumFormatError::ToFixedOutOfRange => 3,
        }
    }
}

/// Fixed scale 2^Q used to compare binary64 rounding-interval bounds exactly.
/// Every finite positive binary64 value and every midpoint is an integer
/// multiple of 2^-1075, so Q=1076 gives exact integer bounds.
const SCALE_Q: usize = 1076;

/// Unsigned arbitrary-precision integer, little-endian 64-bit limbs.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
struct Big {
    limbs: Vec<u64>,
}

impl Big {
    fn from_u64(v: u64) -> Self {
        if v == 0 { Big { limbs: Vec::new() } } else { Big { limbs: vec![v] } }
    }
    fn from_u128(v: u128) -> Self {
        if v == 0 {
            Big::default()
        } else if v <= u64::MAX as u128 {
            Big::from_u64(v as u64)
        } else {
            Big { limbs: vec![v as u64, (v >> 64) as u64] }
        }
    }
    fn trim(&mut self) {
        while self.limbs.last() == Some(&0) { self.limbs.pop(); }
    }
    fn is_zero(&self) -> bool { self.limbs.is_empty() }
    fn cmp_big(&self, other: &Big) -> Ordering {
        if self.limbs.len() != other.limbs.len() {
            return self.limbs.len().cmp(&other.limbs.len());
        }
        for i in (0..self.limbs.len()).rev() {
            match self.limbs[i].cmp(&other.limbs[i]) {
                Ordering::Equal => continue,
                o => return o,
            }
        }
        Ordering::Equal
    }
    fn add_assign_small(&mut self, mut v: u64) {
        let mut i = 0;
        while v != 0 {
            if i == self.limbs.len() { self.limbs.push(0); }
            let (s, c) = self.limbs[i].overflowing_add(v);
            self.limbs[i] = s;
            v = u64::from(c);
            i += 1;
        }
    }
    fn add_assign(&mut self, other: &Big) {
        if self.limbs.len() < other.limbs.len() { self.limbs.resize(other.limbs.len(), 0); }
        let mut carry = 0u64;
        for i in 0..self.limbs.len() {
            let b = *other.limbs.get(i).unwrap_or(&0);
            let (s, c1) = self.limbs[i].overflowing_add(b);
            let (s2, c2) = s.overflowing_add(carry);
            self.limbs[i] = s2;
            carry = u64::from(c1) + u64::from(c2);
        }
        if carry != 0 { self.limbs.push(carry); }
    }
    /// self -= other; caller ensures self >= other.
    fn sub_assign(&mut self, other: &Big) {
        let mut borrow = 0u64;
        for i in 0..self.limbs.len() {
            let b = *other.limbs.get(i).unwrap_or(&0);
            let (d1, b1) = self.limbs[i].overflowing_sub(b);
            let (d2, b2) = d1.overflowing_sub(borrow);
            self.limbs[i] = d2;
            borrow = u64::from(b1) + u64::from(b2);
        }
        self.trim();
    }
    fn mul_u64(&mut self, m: u64) {
        if m == 0 || self.limbs.is_empty() { self.limbs.clear(); return; }
        let mut carry = 0u128;
        for limb in &mut self.limbs {
            let p = (*limb as u128) * (m as u128) + carry;
            *limb = p as u64;
            carry = p >> 64;
        }
        if carry != 0 { self.limbs.push(carry as u64); }
    }
    fn mul_big(&self, other: &Big) -> Big {
        if self.is_zero() || other.is_zero() { return Big::default(); }
        let mut out = vec![0u64; self.limbs.len() + other.limbs.len()];
        for (i, &a) in self.limbs.iter().enumerate() {
            let mut carry = 0u128;
            for (j, &b) in other.limbs.iter().enumerate() {
                let cur = out[i + j] as u128 + (a as u128) * (b as u128) + carry;
                out[i + j] = cur as u64;
                carry = cur >> 64;
            }
            let mut k = i + other.limbs.len();
            let mut c = carry;
            while c != 0 {
                if k == out.len() { out.push(0); }
                let cur = out[k] as u128 + c;
                out[k] = cur as u64;
                c = cur >> 64;
                k += 1;
            }
        }
        let mut r = Big { limbs: out };
        r.trim();
        r
    }
    fn mul_pow10(&mut self, mut exp: usize) {
        const TEN19: u64 = 10_000_000_000_000_000_000;
        while exp >= 19 { self.mul_u64(TEN19); exp -= 19; }
        while exp > 0 { self.mul_u64(10); exp -= 1; }
    }
    fn mul_pow_small(&mut self, base: u64, exp: usize) {
        for _ in 0..exp { self.mul_u64(base); }
    }
    fn shl(&mut self, bits: usize) {
        if self.limbs.is_empty() || bits == 0 { return; }
        let word = bits / 64;
        let bit = bits % 64;
        let old = self.limbs.clone();
        self.limbs = vec![0u64; old.len() + word + if bit != 0 { 1 } else { 0 }];
        for (i, &v) in old.iter().enumerate() {
            let j = i + word;
            self.limbs[j] |= v << bit;
            if bit != 0 { self.limbs[j + 1] |= v >> (64 - bit); }
        }
        self.trim();
    }
    fn shl1(&mut self) {
        if self.limbs.is_empty() { return; }
        let mut carry = 0u64;
        for limb in &mut self.limbs {
            let next = *limb >> 63;
            *limb = (*limb << 1) | carry;
            carry = next;
        }
        if carry != 0 { self.limbs.push(carry); }
    }
    fn shr_bits(&mut self, bits: usize) {
        if self.limbs.is_empty() || bits == 0 { return; }
        let word = bits / 64;
        let bit = bits % 64;
        if word >= self.limbs.len() { self.limbs.clear(); return; }
        let mut out = Vec::with_capacity(self.limbs.len() - word);
        for i in word..self.limbs.len() {
            let lo = self.limbs[i] >> bit;
            let hi = if bit != 0 && i + 1 < self.limbs.len() { self.limbs[i + 1] << (64 - bit) } else { 0 };
            out.push(lo | hi);
        }
        self.limbs = out;
        self.trim();
    }
    fn get_bit(&self, bit: usize) -> bool {
        let w = bit / 64;
        if w >= self.limbs.len() { return false; }
        (self.limbs[w] >> (bit % 64)) & 1 != 0
    }
    fn set_bit(&mut self, bit: usize) {
        let w = bit / 64;
        while self.limbs.len() <= w { self.limbs.push(0); }
        self.limbs[w] |= 1u64 << (bit % 64);
    }
    fn add_pow2(&mut self, bit: usize) {
        let w = bit / 64;
        let off = bit % 64;
        while self.limbs.len() <= w { self.limbs.push(0); }
        let mut carry = 1u64 << off;
        let mut i = w;
        while carry != 0 {
            if i == self.limbs.len() { self.limbs.push(0); }
            let (s, c) = self.limbs[i].overflowing_add(carry);
            self.limbs[i] = s;
            carry = u64::from(c);
            i += 1;
        }
    }
    fn bit_len(&self) -> usize {
        match self.limbs.last() {
            None => 0,
            Some(&top) => (self.limbs.len() - 1) * 64 + (64 - top.leading_zeros() as usize),
        }
    }
    fn div_rem_u64(&mut self, d: u64) -> u64 {
        let mut rem = 0u128;
        for i in (0..self.limbs.len()).rev() {
            let cur = (rem << 64) | self.limbs[i] as u128;
            self.limbs[i] = (cur / d as u128) as u64;
            rem = cur % d as u128;
        }
        self.trim();
        rem as u64
    }
    /// Exact unsigned long division (binary long division, no allocation per bit).
    fn div_rem(&self, d: &Big) -> (Big, Big) {
        debug_assert!(!d.is_zero());
        if self.cmp_big(d) == Ordering::Less {
            return (Big::default(), self.clone());
        }
        let mut q = Big::default();
        let mut r = Big::default();
        for i in (0..self.bit_len()).rev() {
            r.shl1();
            if self.get_bit(i) { r.add_assign_small(1); }
            if r.cmp_big(d) != Ordering::Less {
                r.sub_assign(d);
                q.set_bit(i);
            }
        }
        q.trim();
        (q, r)
    }
    fn to_dec_string(&self) -> String {
        if self.is_zero() { return String::from("0"); }
        let mut x = self.clone();
        let mut chunks: Vec<u32> = Vec::new();
        const BASE: u64 = 1_000_000_000;
        while !x.is_zero() {
            let r = x.div_rem_u64(BASE) as u32;
            chunks.push(r);
        }
        let mut s = String::new();
        if let Some(last) = chunks.pop() {
            s.push_str(&format!("{}", last));
        }
        while let Some(c) = chunks.pop() {
            s.push_str(&format!("{:09}", c));
        }
        s
    }
}

fn pow_u64(base: u64, mut exp: usize) -> Big {
    let mut result = Big::from_u64(1);
    let mut b = Big::from_u64(base);
    while exp > 0 {
        if exp & 1 != 0 { result = result.mul_big(&b); }
        exp >>= 1;
        if exp > 0 { b = b.mul_big(&b); }
    }
    result
}

#[derive(Clone, Copy)]
struct Parts { neg: bool, mant: u64, exp2: i64 }

fn parts(bits: u64) -> Option<Parts> {
    let ex = ((bits >> 52) & 0x7FF) as i32;
    let frac = bits & 0x000F_FFFF_FFFF_FFFF;
    if ex == 0x7FF { return None; }
    let neg = (bits >> 63) != 0;
    let (mant, exp2) = if ex == 0 {
        (frac, -1074i64)
    } else {
        (frac | (1u64 << 52), ex as i64 - 1075)
    };
    Some(Parts { neg, mant, exp2 })
}

fn is_zero_bits(bits: u64) -> bool {
    ((bits >> 52) & 0x7FF) == 0 && (bits & 0x000F_FFFF_FFFF_FFFF) == 0
}

fn special_string(bits: u64) -> Option<String> {
    let ex = (bits >> 52) & 0x7FF;
    let frac = bits & 0x000F_FFFF_FFFF_FFFF;
    if ex != 0x7FF { return None; }
    Some(if frac != 0 {
        String::from("NaN")
    } else if (bits >> 63) != 0 {
        String::from("-Infinity")
    } else {
        String::from("Infinity")
    })
}

fn cmp_mag_pow10(p: Parts, d: i32) -> Ordering {
    let mut lhs = Big::from_u64(p.mant);
    let mut rhs = Big::from_u64(1);
    if p.exp2 >= 0 { lhs.shl(p.exp2 as usize); } else { rhs.shl((-p.exp2) as usize); }
    if d >= 0 { rhs.mul_pow10(d as usize); } else { lhs.mul_pow10((-d) as usize); }
    lhs.cmp_big(&rhs)
}

fn floor_log10(p: Parts) -> i32 {
    let mut lo = -324i32;
    let mut hi = 309i32;
    while lo + 1 < hi {
        let mid = (lo + hi) / 2;
        if cmp_mag_pow10(p, mid) != Ordering::Less { lo = mid; } else { hi = mid; }
    }
    lo
}

/// Round the positive finite magnitude `p * 10^scale` to an integer, ties away
/// from zero (larger magnitude integer), exactly from the binary64 value.
fn round_scaled(p: Parts, scale: i32) -> Big {
    let mut n = Big::from_u64(p.mant);
    let mut d = Big::from_u64(1);
    if p.exp2 >= 0 { n.shl(p.exp2 as usize); } else { d.shl((-p.exp2) as usize); }
    if scale >= 0 {
        n.shl(scale as usize);
        n.mul_pow_small(5, scale as usize);
    } else {
        let a = (-scale) as usize;
        d.shl(a);
        d.mul_pow_small(5, a);
    }
    let (mut q, mut r) = n.div_rem(&d);
    r.shl1();
    if r.cmp_big(&d) != Ordering::Less {
        q.add_assign_small(1);
    }
    q
}

/// ToIntegerOrInfinity for an f64 argument represented by bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ArgInt { NegInf, PosInf, Int(i64) }

fn arg_int(bits: u64) -> ArgInt {
    if bits == UNDEF_SENTINEL { return ArgInt::Int(0); }
    let ex = ((bits >> 52) & 0x7FF) as i32;
    let frac = bits & 0x000F_FFFF_FFFF_FFFF;
    let neg = (bits >> 63) != 0;
    if ex == 0x7FF {
        if frac != 0 { return ArgInt::Int(0); }
        return if neg { ArgInt::NegInf } else { ArgInt::PosInf };
    }
    let e = ex - 1023;
    if e < 0 { return ArgInt::Int(0); }
    let mant = frac | (1u64 << 52);
    if e >= 20 { return ArgInt::Int(if neg { -(1i64 << 60) } else { 1i64 << 60 }); }
    let v = if e >= 52 { mant << (e - 52) } else { mant >> (52 - e) };
    let v = v as i64;
    ArgInt::Int(if neg { -v } else { v })
}

fn zero_fixed(f: usize) -> String {
    let mut s = String::from("0");
    if f > 0 {
        s.push('.');
        for _ in 0..f { s.push('0'); }
    }
    s
}

fn zero_exp(f: usize) -> String {
    let mut s = String::from("0");
    if f > 0 {
        s.push('.');
        for _ in 0..f { s.push('0'); }
    }
    s.push_str("e+0");
    s
}

/// Annex D.4 + A.4 exact `Number.prototype.toFixed(f)` over binary64 bits.
pub fn to_fixed_bits(bits: u64, arg_bits: u64) -> Result<String, NumFormatError> {
    let f = match arg_int(arg_bits) {
        ArgInt::Int(v) if (0..=100).contains(&v) => v as usize,
        _ => return Err(NumFormatError::ToFixedOutOfRange),
    };
    if let Some(s) = special_string(bits) { return Ok(s); }
    if is_zero_bits(bits) { return Ok(zero_fixed(f)); }
    let p = parts(bits).unwrap();
    if cmp_mag_pow10(p, 21) != Ordering::Less {
        return Ok(number_to_string_bits(bits));
    }
    let n = round_scaled(p, f as i32);
    let mut digits = n.to_dec_string();
    if f > 0 {
        if digits.len() <= f {
            let mut padded = String::new();
            for _ in 0..(f + 1 - digits.len()) { padded.push('0'); }
            padded.push_str(&digits);
            digits = padded;
        }
        let split = digits.len() - f;
        let mut out = String::new();
        if p.neg { out.push('-'); }
        out.push_str(&digits[..split]);
        out.push('.');
        out.push_str(&digits[split..]);
        Ok(out)
    } else if p.neg {
        Ok(format!("-{}", digits))
    } else {
        Ok(digits)
    }
}

/// Annex D.4 `Number.prototype.toExponential(fractionDigits)`.
pub fn to_exponential_bits(bits: u64, arg_bits: u64) -> Result<String, NumFormatError> {
    if let Some(s) = special_string(bits) { return Ok(s); }
    let f = match arg_int(arg_bits) {
        ArgInt::Int(v) if (0..=100).contains(&v) => v as usize,
        _ => return Err(NumFormatError::PrecisionOutOfRange),
    };
    if is_zero_bits(bits) { return Ok(zero_exp(f)); }
    let p = parts(bits).unwrap();
    let mut e = floor_log10(p);
    let n = round_scaled(p, f as i32 - e);
    let mut digits = n.to_dec_string();
    if digits.len() > f + 1 {
        // Rounding carried to 10^(f+1): normalize to 1 followed by f zeros.
        e += 1;
        digits = String::from("1");
        for _ in 0..f { digits.push('0'); }
    } else if digits.len() < f + 1 {
        let mut padded = String::new();
        for _ in 0..(f + 1 - digits.len()) { padded.push('0'); }
        padded.push_str(&digits);
        digits = padded;
    }
    let mut out = String::new();
    if p.neg { out.push('-'); }
    out.push(digits.as_bytes()[0] as char);
    if f > 0 {
        out.push('.');
        out.push_str(&digits[1..]);
    }
    out.push('e');
    if e >= 0 { out.push('+'); } else { out.push('-'); }
    let ae = if e >= 0 { e } else { -e };
    out.push_str(&format!("{}", ae));
    Ok(out)
}

/// Annex D.4 `Number.prototype.toPrecision(precision)`; the sentinel argument
/// means `undefined` and yields the shortest A.3 representation.
pub fn to_precision_bits(bits: u64, arg_bits: u64) -> Result<String, NumFormatError> {
    if arg_bits == UNDEF_SENTINEL {
        return Ok(number_to_string_bits(bits));
    }
    if let Some(s) = special_string(bits) { return Ok(s); }
    let p = match arg_int(arg_bits) {
        ArgInt::Int(v) if (1..=100).contains(&v) => v as usize,
        _ => return Err(NumFormatError::PrecisionOutOfRange),
    };
    if is_zero_bits(bits) {
        let mut out = String::from("0");
        if p > 1 {
            out.push('.');
            for _ in 1..p { out.push('0'); }
        }
        return Ok(out);
    }
    let parts_v = parts(bits).unwrap();
    let mut e = floor_log10(parts_v);
    let n = round_scaled(parts_v, p as i32 - 1 - e);
    let mut digits = n.to_dec_string();
    if digits.len() > p {
        // Carry to next exponent: truncate the trailing zero (n = 10^p).
        digits.truncate(p);
        e += 1;
    } else if digits.len() < p {
        let mut padded = String::new();
        for _ in 0..(p - digits.len()) { padded.push('0'); }
        padded.push_str(&digits);
        digits = padded;
    }
    let mut out = String::new();
    if parts_v.neg { out.push('-'); }
    if e < -6 || e >= p as i32 {
        out.push(digits.as_bytes()[0] as char);
        if p > 1 {
            out.push('.');
            out.push_str(&digits[1..]);
        }
        out.push('e');
        if e >= 0 { out.push('+'); } else { out.push('-'); }
        let ae = if e >= 0 { e } else { -e };
        out.push_str(&format!("{}", ae));
    } else if e == p as i32 - 1 {
        out.push_str(&digits);
    } else if e >= 0 {
        let split = (e + 1) as usize;
        out.push_str(&digits[..split]);
        out.push('.');
        out.push_str(&digits[split..]);
    } else {
        out.push_str("0.");
        for _ in 0..(-e - 1) { out.push('0'); }
        out.push_str(&digits);
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Exact shortest radix representation (ECMAScript Number::toString(x, radix))
// ---------------------------------------------------------------------------

fn scaled_value(mag_bits: u64) -> Big {
    let ex = ((mag_bits >> 52) & 0x7FF) as i64;
    let frac = mag_bits & 0x000F_FFFF_FFFF_FFFF;
    let (mant, e) = if ex == 0 {
        (frac, -1074i64)
    } else {
        (frac | (1u64 << 52), ex - 1075)
    };
    let mut b = Big::from_u64(mant);
    b.shl((e + SCALE_Q as i64) as usize);
    b
}

fn div2(mut v: Big) -> Big {
    v.shr_bits(1);
    v
}

/// Exact rounding interval for a positive finite magnitude `mag_bits`.
/// Bounds are scaled by 2^SCALE_Q; ties are accepted iff `mag_bits` is even.
fn rounding_interval(mag_bits: u64) -> (Big, Big, bool) {
    let x = scaled_value(mag_bits);
    let prev = if mag_bits == 1 { Big::default() } else { scaled_value(mag_bits - 1) };
    let mut lo_sum = x.clone();
    lo_sum.add_assign(&prev);
    let lower = div2(lo_sum);
    let next_mag = mag_bits + 1;
    let next_ex = (next_mag >> 52) & 0x7FF;
    let upper = if next_ex == 0x7FF {
        // Max finite: upper overflow midpoint x + ulp/2, strict boundary.
        let ex = ((mag_bits >> 52) & 0x7FF) as i64;
        let mut u = x;
        let bit = (ex - 1075 + SCALE_Q as i64 - 1) as usize;
        u.add_pow2(bit);
        u
    } else {
        let next = scaled_value(next_mag);
        let mut hi_sum = x;
        hi_sum.add_assign(&next);
        div2(hi_sum)
    };
    let even = (mag_bits & 1) == 0;
    (lower, upper, even)
}

fn cmp_x_pow_r(p: Parts, r: u64, pw: i64) -> Ordering {
    let mant = Big::from_u64(p.mant);
    if p.exp2 >= 0 {
        if pw < 0 { return Ordering::Greater; }
        let mut lhs = mant;
        lhs.shl(p.exp2 as usize);
        let rhs = pow_u64(r, pw as usize);
        lhs.cmp_big(&rhs)
    } else {
        let e = (-p.exp2) as usize;
        if pw >= 0 {
            let mut rhs = pow_u64(r, pw as usize);
            rhs.shl(e);
            mant.cmp_big(&rhs)
        } else {
            let mut lhs = mant;
            let ra = pow_u64(r, (-pw) as usize);
            lhs = lhs.mul_big(&ra);
            let mut rhs = Big::from_u64(1);
            rhs.shl(e);
            lhs.cmp_big(&rhs)
        }
    }
}

fn n_radix(p: Parts, radix: u64) -> i64 {
    const LOG2_Q8: [i64; 35] = [
        256, 406, 512, 594, 662, 719, 768, 812, 850, 886, 918, 947, 975,
        1000, 1024, 1046, 1068, 1087, 1106, 1124, 1142, 1158, 1174, 1189,
        1203, 1217, 1231, 1244, 1256, 1268, 1280, 1291, 1302, 1313, 1324,
    ];
    let bits = 64 - p.mant.leading_zeros() as i64;
    let e2 = p.exp2 + bits - 1;
    let l2 = LOG2_Q8[(radix - 2) as usize];
    let mut n = (e2 * 256).div_euclid(l2) + 1;
    while cmp_x_pow_r(p, radix, n - 1) == Ordering::Less { n -= 1; }
    while cmp_x_pow_r(p, radix, n) != Ordering::Less { n += 1; }
    n
}

fn in_interval(s: u128, p_exp: i64, pow_pos: Option<&Big>, pow_neg: Option<&Big>,
               lower: &Big, upper: &Big, even: bool) -> bool {
    let sb = Big::from_u128(s);
    let (cl, cu) = if p_exp >= 0 {
        let mut v = sb.mul_big(pow_pos.unwrap());
        v.shl(SCALE_Q);
        (v.cmp_big(lower), v.cmp_big(upper))
    } else {
        let mut lhs = sb;
        lhs.shl(SCALE_Q);
        let pn = pow_neg.unwrap();
        let mut rl = lower.clone();
        rl = rl.mul_big(pn);
        let mut ru = upper.clone();
        ru = ru.mul_big(pn);
        (lhs.cmp_big(&rl), lhs.cmp_big(&ru))
    };
    let lo_ok = if even { cl != Ordering::Less } else { cl == Ordering::Greater };
    let hi_ok = if even { cu != Ordering::Greater } else { cu == Ordering::Less };
    lo_ok && hi_ok
}

fn digit_char(d: u64) -> u8 {
    if d < 10 { b'0' + d as u8 } else { b'a' + (d - 10) as u8 }
}

fn format_digits_u128(mut v: u128, radix: u128, k: usize) -> Vec<u8> {
    let mut buf = vec![b'0'; k];
    for i in (0..k).rev() {
        buf[i] = digit_char((v % radix) as u64);
        v /= radix;
    }
    buf
}

fn format_radix_magnitude(mag_bits: u64, p: Parts, radix: u64) -> String {
    let n = n_radix(p, radix);
    let (lower, upper, even) = rounding_interval(mag_bits);
    // y = x * radix^(1-n) in [1, radix), represented exactly as y_num/y_den.
    let mut y_num = Big::from_u64(p.mant);
    let mut y_den = Big::from_u64(1);
    if p.exp2 >= 0 { y_num.shl(p.exp2 as usize); } else { y_den.shl((-p.exp2) as usize); }
    if n <= 0 {
        let pr = pow_u64(radix, (1 - n) as usize);
        y_num = y_num.mul_big(&pr);
    } else {
        let pr = pow_u64(radix, (n - 1) as usize);
        y_den = y_den.mul_big(&pr);
    }
    // Leading base-radix digit (1..radix-1) and exact fractional remainder.
    let mut rem = y_num;
    let mut d0 = 0u64;
    while rem.cmp_big(&y_den) != Ordering::Less {
        rem.sub_assign(&y_den);
        d0 += 1;
    }
    let mut s: u128 = d0 as u128;
    let mut rem_frac = rem;
    let r128 = radix as u128;
    let mut rpow_k: u128 = r128; // radix^k at current k
    // The exact scaled candidate value is s * radix^(n-k).
    let mut p_exp: i64 = n - 1;
    let mut pow_pos = if p_exp >= 0 { Some(pow_u64(radix, p_exp as usize)) } else { None };
    let mut pow_neg = if p_exp < 0 { Some(pow_u64(radix, (-p_exp) as usize)) } else { None };
    let max_k = 128usize;
    let mut k = 1usize;
    loop {
        let valid_s = in_interval(s, p_exp, pow_pos.as_ref(), pow_neg.as_ref(), &lower, &upper, even);
        let can_inc = s + 1 < rpow_k;
        let valid_inc = if can_inc {
            in_interval(s + 1, p_exp, pow_pos.as_ref(), pow_neg.as_ref(), &lower, &upper, even)
        } else { false };
        let chosen: Option<u128> = if valid_s && valid_inc {
            let mut twice = rem_frac.clone();
            twice.shl1();
            match twice.cmp_big(&y_den) {
                Ordering::Less => Some(s),
                Ordering::Greater => Some(s + 1),
                Ordering::Equal => if s.is_multiple_of(2) { Some(s) } else { Some(s + 1) },
            }
        } else if valid_s {
            Some(s)
        } else if valid_inc {
            Some(s + 1)
        } else {
            None
        };
        if let Some(chosen) = chosen {
            let digits = format_digits_u128(chosen, r128, k);
            let mut out = Vec::<u8>::new();
            if n <= 0 {
                out.extend_from_slice(b"0.");
                out.resize(out.len() + (-n) as usize, b'0');
                out.extend_from_slice(&digits);
            } else if n >= k as i64 {
                out.extend_from_slice(&digits);
                out.resize(out.len() + (n - k as i64) as usize, b'0');
            } else {
                let split = n as usize;
                out.extend_from_slice(&digits[..split]);
                out.push(b'.');
                out.extend_from_slice(&digits[split..]);
            }
            return String::from_utf8(out).unwrap_or_else(|_| String::from("0"));
        }
        if k >= max_k { break; }
        // Next base-radix digit of y.
        rem_frac.mul_u64(radix);
        let mut d = 0u64;
        while rem_frac.cmp_big(&y_den) != Ordering::Less {
            rem_frac.sub_assign(&y_den);
            d += 1;
        }
        s = s * r128 + d as u128;
        k += 1;
        rpow_k = match rpow_k.checked_mul(r128) { Some(v) => v, None => break };
        p_exp -= 1;
        if p_exp == 0 {
            pow_pos = Some(Big::from_u64(1));
            pow_neg = None;
        } else if p_exp > 0 {
            if let Some(ref mut pp) = pow_pos { let _ = pp.div_rem_u64(radix); }
            else { pow_pos = Some(pow_u64(radix, p_exp as usize)); }
            pow_neg = None;
        } else {
            if let Some(ref mut pn) = pow_neg { pn.mul_u64(radix); }
            else { pow_neg = Some(Big::from_u64(radix)); }
            pow_pos = None;
        }
    }
    // Unreachable for finite binary64 with max_k=128; deterministic fallback.
    String::from("0")
}

/// Annex D.4 `Number.prototype.toString(radix)` for radix 2..36.
pub fn to_radix_bits(bits: u64, radix_bits: u64) -> Result<String, NumFormatError> {
    let radix = if radix_bits == UNDEF_SENTINEL {
        10u64
    } else {
        match arg_int(radix_bits) {
            ArgInt::Int(v) if (2..=36).contains(&v) => v as u64,
            _ => return Err(NumFormatError::RadixOutOfRange),
        }
    };
    if radix == 10 {
        return Ok(number_to_string_bits(bits));
    }
    if let Some(s) = special_string(bits) { return Ok(s); }
    if is_zero_bits(bits) { return Ok(String::from("0")); }
    let p = parts(bits).unwrap();
    let mag_bits = bits & 0x7FFF_FFFF_FFFF_FFFF;
    let body = format_radix_magnitude(mag_bits, p, radix);
    Ok(if p.neg { format!("-{}", body) } else { body })
}
