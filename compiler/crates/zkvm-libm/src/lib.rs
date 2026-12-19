//! F-17 pinned in-runtime libm subset: exact correctly-rounded algebraic
//! `Math.cbrt` and `Math.hypot` over binary64 bit patterns.
//!
//! No host libm, host FPU, floating-point operator, or host formatting is
//! used.  The exact sum of squares / cube root relation is compared with
//! dyadic binary64 rounding boundaries using arbitrary-precision unsigned
//! integer arithmetic, then the exact bin is selected by monotone binary
//! search over the positive binary64 magnitude encoding (ties to even).
#![no_std]
extern crate alloc;

use alloc::vec::Vec;
use core::cmp::Ordering;

pub const NAN_BITS: u64 = 0x7FF8_0000_0000_0000;
pub const POS_INF_BITS: u64 = 0x7FF0_0000_0000_0000;
const SIGN_BIT: u64 = 0x8000_0000_0000_0000;
const INF_MAG: u64 = 0x7FF0_0000_0000_0000;
const FRAC_MASK: u64 = 0x000F_FFFF_FFFF_FFFF;

#[derive(Clone, Debug, PartialEq, Eq, Default)]
struct Big {
    limbs: Vec<u64>,
}

impl Big {
    fn from_u64(v: u64) -> Self {
        if v == 0 { Big { limbs: Vec::new() } } else { Big { limbs: alloc::vec![v] } }
    }
    fn from_u128(v: u128) -> Self {
        if v == 0 {
            Big::default()
        } else if v <= u64::MAX as u128 {
            Big::from_u64(v as u64)
        } else {
            Big { limbs: alloc::vec![v as u64, (v >> 64) as u64] }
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
    fn mul_big(&self, other: &Big) -> Big {
        if self.is_zero() || other.is_zero() { return Big::default(); }
        let mut out = alloc::vec![0u64; self.limbs.len() + other.limbs.len()];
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
    fn shl(&mut self, bits: usize) {
        if self.limbs.is_empty() || bits == 0 { return; }
        let word = bits / 64;
        let bit = bits % 64;
        let old = self.limbs.clone();
        self.limbs = alloc::vec![0u64; old.len() + word + if bit != 0 { 1 } else { 0 }];
        for (i, &v) in old.iter().enumerate() {
            let j = i + word;
            self.limbs[j] |= v << bit;
            if bit != 0 { self.limbs[j + 1] |= v >> (64 - bit); }
        }
        self.trim();
    }
}

fn is_nan_bits(bits: u64) -> bool {
    ((bits >> 52) & 0x7FF) == 0x7FF && (bits & FRAC_MASK) != 0
}
fn is_inf_bits(bits: u64) -> bool {
    ((bits >> 52) & 0x7FF) == 0x7FF && (bits & FRAC_MASK) == 0
}
fn is_zero_bits(bits: u64) -> bool { (bits & !SIGN_BIT) == 0 }

fn decode_magnitude(mag: u64) -> (u64, i64) {
    let ex = ((mag >> 52) & 0x7FF) as i64;
    let frac = mag & FRAC_MASK;
    if ex == 0 {
        (frac, -1074)
    } else {
        (frac | (1u64 << 52), ex - 1075)
    }
}

/// Compare exact `x * 2^x_exp` with `(m * 2^e)^power`.
fn cmp_x_vs_dyadic_pow(x: &Big, x_exp: i64, m: u64, e: i64, power: u32) -> Ordering {
    if m == 0 && x_exp >= 0 && x.is_zero() { return Ordering::Equal; }
    if m == 0 { return Ordering::Greater; }
    let mb = Big::from_u64(m);
    let mut rhs = mb.clone();
    for _ in 1..power { rhs = rhs.mul_big(&mb); }
    let rhs_exp = e * power as i64;
    let diff = x_exp - rhs_exp;
    let mut lhs = x.clone();
    if diff >= 0 { lhs.shl(diff as usize); } else { rhs.shl((-diff) as usize); }
    lhs.cmp_big(&rhs)
}

/// Midpoint numerator/exponent between positive finite magnitudes `lo < hi`;
/// `lo == 0` represents +0. Returns value = num * 2^exp.
fn midpoint_num_exp(lo: u64, hi: u64) -> (u64, i64) {
    let (mh, eh) = decode_magnitude(hi);
    if lo == 0 {
        return (mh, eh - 1);
    }
    let (ml, el) = decode_magnitude(lo);
    let base = if el < eh { el } else { eh };
    let a = (ml as u128) << ((el - base) as u32);
    let b = (mh as u128) << ((eh - base) as u32);
    ((a + b) as u64, base - 1)
}

fn cmp_root_le_value(x: &Big, x_exp: i64, c_mag: u64, power: u32) -> bool {
    if c_mag == INF_MAG { return true; }
    if c_mag == 0 { return false; }
    let (m, e) = decode_magnitude(c_mag);
    cmp_x_vs_dyadic_pow(x, x_exp, m, e, power) != Ordering::Greater
}

/// Correctly round the positive root `(x * 2^x_exp)^(1/power)` to a positive
/// binary64 magnitude bit pattern (`0..=INF_MAG`, ties to even).
fn root_round_magnitude(x: &Big, x_exp: i64, power: u32) -> u64 {
    debug_assert!(!x.is_zero());
    let mut lo = 0u64;
    let mut hi = INF_MAG;
    // First c with root <= value(c). Magnitude encodings are monotone.
    while lo + 1 < hi {
        let mid = lo + (hi - lo) / 2;
        if cmp_root_le_value(x, x_exp, mid, power) {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    // Decide between the bracketing adjacent magnitudes lo and hi.
    let cmp = if hi == INF_MAG {
        // Overflow threshold: max finite + ulp/2 = (2^54 - 1) * 2^970.
        cmp_x_vs_dyadic_pow(x, x_exp, (1u64 << 54) - 1, 970, power)
    } else {
        let (mn, me) = midpoint_num_exp(lo, hi);
        cmp_x_vs_dyadic_pow(x, x_exp, mn, me, power)
    };
    match cmp {
        Ordering::Less => lo,
        Ordering::Greater => hi,
        Ordering::Equal => {
            // Binary64 ties-to-even: magnitude LSB is the significand LSB.
            if (lo & 1) == 0 { lo } else { hi }
        }
    }
}

/// ECMAScript `Math.cbrt(x)` over binary64 bits (correctly rounded).
pub fn cbrt_bits(bits: u64) -> u64 {
    if is_nan_bits(bits) { return NAN_BITS; }
    if is_inf_bits(bits) { return bits; }
    if is_zero_bits(bits) { return bits; }
    let sign = bits & SIGN_BIT;
    let mag = bits & !SIGN_BIT;
    let (m, e) = decode_magnitude(mag);
    let x = Big::from_u64(m);
    let out = root_round_magnitude(&x, e, 3);
    if sign != 0 && out != 0 { out | SIGN_BIT } else { out }
}

/// ECMAScript `Math.hypot(...args)` over binary64 bits (single rounding of
/// the exact sum of squares, with no intermediate overflow/underflow).
pub fn hypot_bits(args: &[u64]) -> u64 {
    let mut has_inf = false;
    let mut has_nan = false;
    let mut min_two_e = i64::MAX;
    let mut parts: Vec<(u64, i64)> = Vec::new();
    for &bits in args {
        if is_inf_bits(bits) { has_inf = true; continue; }
        if is_nan_bits(bits) { has_nan = true; continue; }
        if is_zero_bits(bits) { continue; }
        let mag = bits & !SIGN_BIT;
        let (m, e) = decode_magnitude(mag);
        let two_e = 2 * e;
        if two_e < min_two_e { min_two_e = two_e; }
        parts.push((m, two_e));
    }
    if has_inf { return POS_INF_BITS; }
    if has_nan { return NAN_BITS; }
    if parts.is_empty() { return 0; }
    let e0 = min_two_e;
    let mut sum = Big::default();
    for (m, two_e) in parts {
        let sq = (m as u128) * (m as u128);
        let mut term = Big::from_u128(sq);
        term.shl((two_e - e0) as usize);
        sum.add_assign(&term);
    }
    root_round_magnitude(&sum, e0, 2)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn f(bits: u64) -> f64 { f64::from_bits(bits) }
    fn b(x: f64) -> u64 { x.to_bits() }
    #[test]
    fn cbrt_basic_exact() {
        assert_eq!(cbrt_bits(b(27.0)), b(3.0));
        assert_eq!(cbrt_bits(b(-8.0)), b(-2.0));
        assert_eq!(cbrt_bits(b(0.125)), b(0.5));
        assert_eq!(cbrt_bits(0), 0);
        assert_eq!(cbrt_bits(SIGN_BIT), SIGN_BIT);
        assert_eq!(cbrt_bits(POS_INF_BITS), POS_INF_BITS);
        assert_eq!(cbrt_bits(SIGN_BIT | POS_INF_BITS), SIGN_BIT | POS_INF_BITS);
        assert_eq!(cbrt_bits(0x7FF8_0000_0000_0001), NAN_BITS);
    }
    #[test]
    fn hypot_basic_and_specials() {
        assert_eq!(hypot_bits(&[b(3.0), b(4.0)]), b(5.0));
        assert_eq!(hypot_bits(&[b(3.0), b(4.0), b(12.0)]), b(13.0));
        assert_eq!(hypot_bits(&[]), 0);
        assert_eq!(hypot_bits(&[SIGN_BIT, SIGN_BIT]), 0);
        assert_eq!(hypot_bits(&[POS_INF_BITS, NAN_BITS]), POS_INF_BITS);
        assert_eq!(hypot_bits(&[NAN_BITS]), NAN_BITS);
        let one = f(hypot_bits(&[b(1e308), b(1e308)]));
        assert!(one.is_finite() && one > 1.4e308);
    }
}
