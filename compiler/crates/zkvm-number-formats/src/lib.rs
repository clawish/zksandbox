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
    let ex = ((bits >> 52) & 0x7FF) as u64;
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

