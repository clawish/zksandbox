//! F-15 pinned in-runtime arbitrary-precision signed integer (`BigInt`)
//! arithmetic over canonical little-endian limb encodings.
//! No host bigint library, host FPU, or arithmetic approximation is used.
#![no_std]
extern crate alloc;

use alloc::vec;
use alloc::vec::Vec;
use core::cmp::Ordering;

const MAX_LIMBS: usize = 65_536;

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct BigInt {
    neg: bool,
    limbs: Vec<u64>,
}

impl BigInt {
    #[inline(never)]
    pub fn zero() -> Self { BigInt { neg: false, limbs: Vec::new() } }
    #[inline(never)]
    pub fn from_u64(v: u64) -> Self {
        let mut b = BigInt { neg: false, limbs: if v == 0 { Vec::new() } else { vec![v] } };
        b.trim();
        b
    }
    #[inline(never)]
    pub fn from_i64(v: i64) -> Self {
        if v == 0 { return BigInt::zero(); }
        let neg = v < 0;
        let mag = if neg { (v as i128).unsigned_abs() as u64 } else { v as u64 };
        let mut b = BigInt { neg, limbs: vec![mag] };
        b.trim();
        b
    }
    #[inline(never)]
    fn trim(&mut self) {
        while self.limbs.last() == Some(&0) { self.limbs.pop(); }
        if self.limbs.is_empty() { self.neg = false; }
    }
    #[inline(never)]
    pub fn is_zero(&self) -> bool { self.limbs.is_empty() }
    #[inline(never)]
    pub fn is_negative(&self) -> bool { self.neg && !self.is_zero() }
    #[inline(never)]
    pub fn limb_count(&self) -> usize { self.limbs.len() }
    #[inline(never)]
    pub fn bit_len(&self) -> usize {
        match self.limbs.last() {
            None => 0,
            Some(&top) => (self.limbs.len() - 1) * 64 + (64 - top.leading_zeros() as usize),
        }
    }
    #[inline(never)]
    fn bit(&self, i: usize) -> bool {
        let w = i / 64;
        if w >= self.limbs.len() { return false; }
        (self.limbs[w] >> (i % 64)) & 1 != 0
    }
    #[inline(never)]
    fn any_low_bits(&self, n: usize) -> bool {
        if n == 0 { return false; }
        let full = n / 64;
        for i in 0..full.min(self.limbs.len()) {
            if self.limbs[i] != 0 { return true; }
        }
        let rem = n % 64;
        if rem != 0 && full < self.limbs.len() {
            if self.limbs[full] & ((1u64 << rem) - 1) != 0 { return true; }
        }
        false
    }
    #[inline(never)]
    fn cmp_abs(&self, o: &BigInt) -> Ordering {
        if self.limbs.len() != o.limbs.len() { return self.limbs.len().cmp(&o.limbs.len()); }
        for i in (0..self.limbs.len()).rev() {
            if self.limbs[i] != o.limbs[i] { return self.limbs[i].cmp(&o.limbs[i]); }
        }
        Ordering::Equal
    }
    #[inline(never)]
    pub fn cmp_signed(&self, o: &BigInt) -> Ordering {
        if self.neg != o.neg {
            return if self.neg { Ordering::Less } else { Ordering::Greater };
        }
        let c = self.cmp_abs(o);
        if self.neg { c.reverse() } else { c }
    }
    #[inline(never)]
    pub fn negated(&self) -> BigInt {
        if self.is_zero() { return BigInt::zero(); }
        BigInt { neg: !self.neg, limbs: self.limbs.clone() }
    }
    #[inline(never)]
    fn abs(&self) -> BigInt { BigInt { neg: false, limbs: self.limbs.clone() } }

    #[inline(never)]
    fn add_abs(a: &[u64], b: &[u64]) -> Vec<u64> {
        let n = a.len().max(b.len());
        let mut out = Vec::with_capacity(n + 1);
        let mut carry = 0u64;
        for i in 0..n {
            let x = *a.get(i).unwrap_or(&0);
            let y = *b.get(i).unwrap_or(&0);
            let (s, c1) = x.overflowing_add(y);
            let (s2, c2) = s.overflowing_add(carry);
            out.push(s2);
            carry = u64::from(c1) + u64::from(c2);
        }
        if carry != 0 { out.push(carry); }
        out
    }
    /// a - b, caller ensures a >= b.
    #[inline(never)]
    fn sub_abs(a: &[u64], b: &[u64]) -> Vec<u64> {
        let mut out = vec![0u64; a.len()];
        let mut borrow = 0u64;
        for i in 0..a.len() {
            let y = *b.get(i).unwrap_or(&0);
            let (d1, b1) = a[i].overflowing_sub(y);
            let (d2, b2) = d1.overflowing_sub(borrow);
            out[i] = d2;
            borrow = u64::from(b1) + u64::from(b2);
        }
        while out.last() == Some(&0) { out.pop(); }
        out
    }
    #[inline(never)]
    fn mul_abs(a: &[u64], b: &[u64]) -> Vec<u64> {
        if a.is_empty() || b.is_empty() { return Vec::new(); }
        let mut out = vec![0u64; a.len() + b.len()];
        for (i, &x) in a.iter().enumerate() {
            let mut carry = 0u128;
            for (j, &y) in b.iter().enumerate() {
                let cur = out[i + j] as u128 + (x as u128) * (y as u128) + carry;
                out[i + j] = cur as u64;
                carry = cur >> 64;
            }
            let mut k = i + b.len();
            while carry != 0 {
                if k == out.len() { out.push(0); }
                let cur = out[k] as u128 + carry;
                out[k] = cur as u64;
                carry = cur >> 64;
                k += 1;
            }
        }
        while out.last() == Some(&0) { out.pop(); }
        out
    }
    #[inline(never)]
    pub fn add(&self, o: &BigInt) -> BigInt {
        if self.neg == o.neg {
            let mut r = BigInt { neg: self.neg, limbs: Self::add_abs(&self.limbs, &o.limbs) };
            r.trim(); r
        } else {
            match self.cmp_abs(o) {
                Ordering::Equal => BigInt::zero(),
                Ordering::Greater => {
                    let mut r = BigInt { neg: self.neg, limbs: Self::sub_abs(&self.limbs, &o.limbs) };
                    r.trim(); r
                }
                Ordering::Less => {
                    let mut r = BigInt { neg: o.neg, limbs: Self::sub_abs(&o.limbs, &self.limbs) };
                    r.trim(); r
                }
            }
        }
    }
    #[inline(never)]
    pub fn sub(&self, o: &BigInt) -> BigInt { self.add(&o.negated()) }
    #[inline(never)]
    pub fn mul(&self, o: &BigInt) -> Option<BigInt> {
        if self.is_zero() || o.is_zero() { return Some(BigInt::zero()); }
        if self.limbs.len() + o.limbs.len() > MAX_LIMBS { return None; }
        let mut r = BigInt { neg: self.neg != o.neg, limbs: Self::mul_abs(&self.limbs, &o.limbs) };
        r.trim(); Some(r)
    }
    #[inline(never)]
    fn shl_limbs(&self, bits: usize) -> Option<BigInt> {
        if self.is_zero() || bits == 0 { return Some(self.clone()); }
        let words = bits / 64;
        if self.limbs.len() + words + 1 > MAX_LIMBS { return None; }
        let bit = bits % 64;
        let mut out = vec![0u64; self.limbs.len() + words + if bit != 0 { 1 } else { 0 }];
        for (i, &v) in self.limbs.iter().enumerate() {
            let j = i + words;
            out[j] |= v << bit;
            if bit != 0 { out[j + 1] |= v >> (64 - bit); }
        }
        let mut r = BigInt { neg: self.neg, limbs: out };
        r.trim(); Some(r)
    }
    #[inline(never)]
    fn shr_mag(&self, bits: usize) -> Vec<u64> {
        if bits == 0 { return self.limbs.clone(); }
        let words = bits / 64;
        let bit = bits % 64;
        if words >= self.limbs.len() { return Vec::new(); }
        let mut out = Vec::with_capacity(self.limbs.len() - words);
        for i in words..self.limbs.len() {
            let lo = self.limbs[i] >> bit;
            let hi = if bit != 0 && i + 1 < self.limbs.len() { self.limbs[i + 1] << (64 - bit) } else { 0 };
            out.push(lo | hi);
        }
        while out.last() == Some(&0) { out.pop(); }
        out
    }
    #[inline(never)]
    fn shr_abs_trunc(&self, bits: usize) -> BigInt {
        let mut r = BigInt { neg: false, limbs: self.shr_mag(bits) };
        r.trim(); r
    }
    /// Arithmetic right shift (floor toward -infinity for negatives).
    #[inline(never)]
    pub fn shr_arithmetic(&self, bits: usize) -> BigInt {
        if bits == 0 { return self.clone(); }
        if !self.neg {
            let mut r = self.shr_abs_trunc(bits);
            return r;
        }
        let mut q = self.shr_abs_trunc(bits);
        if self.any_low_bits(bits) {
            q = q.add(&BigInt::from_u64(1));
        }
        q.negated()
    }
    #[inline(never)]
    pub fn shl(&self, bits: usize) -> Option<BigInt> { self.shl_limbs(bits) }
    #[inline(never)]
    pub fn shr(&self, bits: usize) -> BigInt { self.shr_arithmetic(bits) }
    #[inline(never)]
    pub fn div_rem(&self, o: &BigInt) -> Option<(BigInt, BigInt)> {
        if o.is_zero() { return None; }
        if self.is_zero() { return Some((BigInt::zero(), BigInt::zero())); }
        let (qm, rm) = Self::div_rem_abs(&self.limbs, &o.limbs);
        let mut q = BigInt { neg: self.neg != o.neg, limbs: qm };
        let mut r = BigInt { neg: self.neg, limbs: rm };
        q.trim(); r.trim();
        Some((q, r))
    }
    #[inline(never)]
    fn div_rem_abs(a: &[u64], b: &[u64]) -> (Vec<u64>, Vec<u64>) {
        let b_len = match b.last() {
            None => return (Vec::new(), a.to_vec()),
            Some(&t) => (b.len() - 1) * 64 + (64 - t.leading_zeros() as usize),
        };
        let a_bits = match a.last() {
            None => return (Vec::new(), Vec::new()),
            Some(&t) => (a.len() - 1) * 64 + (64 - t.leading_zeros() as usize),
        };
        if a_bits < b_len { return (Vec::new(), a.to_vec()); }
        let mut q = vec![0u64; a_bits];
        let mut r: Vec<u64> = Vec::new();
        let mut r_big = BigInt { neg: false, limbs: Vec::new() };
        // Binary long division over the dividend bits.
        for i in (0..a_bits).rev() {
            r_big = r_big.shl_limbs(1).unwrap_or_else(BigInt::zero);
            if ((a[i / 64] >> (i % 64)) & 1) != 0 {
                r_big = r_big.add(&BigInt::from_u64(1));
            }
            if r_big.cmp_abs(&BigInt { neg: false, limbs: b.to_vec() }) != Ordering::Less {
                r_big = r_big.sub(&BigInt { neg: false, limbs: b.to_vec() });
                q[i / 64] |= 1u64 << (i % 64);
            }
        }
        while q.last() == Some(&0) { q.pop(); }
        r = r_big.limbs;
        (q, r)
    }
    #[inline(never)]
    pub fn pow(&self, exp: &BigInt) -> Option<BigInt> {
        if exp.is_negative() { return None; }
        if exp.is_zero() { return Some(BigInt::from_u64(1)); }
        if self.is_zero() { return Some(BigInt::zero()); }
        let mut result = BigInt::from_u64(1);
        let mut base = self.clone();
        let mut e = exp.clone();
        let mut bit = 0usize;
        while !e.is_zero() {
            if e.bit(0) {
                result = result.mul(&base)?;
            }
            e = BigInt { neg: false, limbs: e.shr_mag(1) };
            e.trim();
            if !e.is_zero() {
                base = base.mul(&base)?;
            }
            bit += 1;
            if bit > 4_000_000 { return None; }
        }
        Some(result)
    }
    #[inline(never)]
    pub fn not(&self) -> BigInt { self.negated().sub(&BigInt::from_u64(1)) }
    #[inline(never)]
    fn to_twos(&self, words: usize) -> Vec<u64> {
        let mut out = vec![0u64; words];
        for i in 0..self.limbs.len().min(words) { out[i] = self.limbs[i]; }
        if self.neg {
            let mut carry = 1u64;
            for w in out.iter_mut() {
                let inv = !*w;
                let (s, c) = inv.overflowing_add(carry);
                *w = s; carry = u64::from(c);
            }
        }
        out
    }
    #[inline(never)]
    fn from_twos(mut words: Vec<u64>) -> BigInt {
        let neg = words.last().map_or(false, |&w| (w >> 63) != 0);
        if neg {
            let mut carry = 1u64;
            for w in words.iter_mut() {
                let inv = !*w;
                let (s, c) = inv.overflowing_add(carry);
                *w = s; carry = u64::from(c);
            }
        }
        let mut r = BigInt { neg, limbs: words };
        r.trim(); r
    }
    #[inline(never)]
    fn bitwise(&self, o: &BigInt, op: u8) -> BigInt {
        let words = self.limbs.len().max(o.limbs.len()) + 1;
        let mut a = self.to_twos(words);
        let b = o.to_twos(words);
        for i in 0..words {
            a[i] = match op {
                b'&' => a[i] & b[i],
                b'|' => a[i] | b[i],
                _ => a[i] ^ b[i],
            };
        }
        Self::from_twos(a)
    }
    #[inline(never)]
    pub fn bitand(&self, o: &BigInt) -> BigInt { self.bitwise(o, b'&') }
    #[inline(never)]
    pub fn bitor(&self, o: &BigInt) -> BigInt { self.bitwise(o, b'|') }
    #[inline(never)]
    pub fn bitxor(&self, o: &BigInt) -> BigInt { self.bitwise(o, b'^') }
    #[inline(never)]
    pub fn to_i64_clamped(&self) -> i64 {
        if self.is_zero() { return 0; }
        if self.limbs.len() > 1 { return if self.neg { i64::MIN + 1 } else { i64::MAX }; }
        let v = self.limbs[0];
        if self.neg {
            if v > i64::MAX as u64 { i64::MIN } else { -(v as i64) }
        } else if v > i64::MAX as u64 { i64::MAX } else { v as i64 }
    }
    #[inline(never)]
    pub fn shl_big(&self, shift: &BigInt) -> Option<BigInt> {
        let k = shift.to_i64_clamped();
        if k < 0 { return Some(self.shr((-k) as usize)); }
        self.shl(k as usize)
    }
    #[inline(never)]
    pub fn shr_big(&self, shift: &BigInt) -> Option<BigInt> {
        let k = shift.to_i64_clamped();
        if k < 0 {
            if k == i64::MIN { return None; }
            return self.shl((-k) as usize);
        }
        Some(self.shr(k as usize))
    }

    #[inline(never)]
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(1 + self.limbs.len() * 8);
        out.push(if self.is_negative() { 1 } else { 0 });
        for &w in &self.limbs {
            out.extend_from_slice(&w.to_le_bytes());
        }
        out
    }
    #[inline(never)]
    pub fn decode(bytes: &[u8]) -> BigInt {
        if bytes.is_empty() { return BigInt::zero(); }
        let neg = (bytes[0] & 1) != 0;
        let mut limbs = Vec::new();
        let mut i = 1usize;
        while i + 8 <= bytes.len() {
            limbs.push(u64::from_le_bytes([
                bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3],
                bytes[i + 4], bytes[i + 5], bytes[i + 6], bytes[i + 7],
            ]));
            i += 8;
        }
        let mut r = BigInt { neg, limbs };
        r.trim(); r
    }
    #[inline(never)]
    pub fn parse_decimal_bytes(bytes: &[u8]) -> Option<BigInt> {
        let mut s = bytes;
        while let Some(&c) = s.first() { if c.is_ascii_whitespace() { s = &s[1..]; } else { break; } }
        while let Some(&c) = s.last() { if c.is_ascii_whitespace() { s = &s[..s.len()-1]; } else { break; } }
        if s.is_empty() { return None; }
        let mut idx = 0usize;
        let mut neg = false;
        if s[0] == b'+' { idx = 1; } else if s[0] == b'-' { neg = true; idx = 1; }
        if idx >= s.len() { return None; }
        for &c in &s[idx..] { if !c.is_ascii_digit() { return None; } }
        let mut r = BigInt::zero();
        for &c in &s[idx..] {
            r = r.mul(&BigInt::from_u64(10))?;
            r = r.add(&BigInt::from_u64((c - b'0') as u64));
        }
        if neg { r = r.negated(); }
        Some(r)
    }
    #[inline(never)]
    pub fn to_string_radix(&self, radix: u32) -> alloc::string::String {
        if self.is_zero() { return alloc::string::String::from("0"); }
        let mut n = self.abs();
        let mut digits: Vec<u8> = Vec::new();
        while !n.is_zero() {
            let (q, rem) = n.div_rem(&BigInt::from_u64(radix as u64)).unwrap();
            let d = rem.limbs.first().copied().unwrap_or(0) as u8;
            digits.push(if d < 10 { b'0' + d } else { b'a' + (d - 10) });
            n = q;
        }
        if self.neg { digits.push(b'-'); }
        digits.reverse();
        alloc::string::String::from_utf8(digits).unwrap_or_else(|_| alloc::string::String::from("0"))
    }
    #[inline(never)]
    pub fn from_f64_bits(bits: u64) -> Option<BigInt> {
        let ex = ((bits >> 52) & 0x7FF) as i32;
        let frac = bits & 0x000F_FFFF_FFFF_FFFF;
        let neg = (bits >> 63) != 0;
        if ex == 0x7FF { return None; }
        if ex == 0 && frac == 0 { return Some(BigInt::zero()); }
        let (mut m, mut e) = if ex == 0 {
            (frac, -1074i64)
        } else {
            (frac | (1u64 << 52), ex as i64 - 1075)
        };
        if e < 0 {
            let sh = (-e) as u32;
            if sh >= 64 {
                if ex != 0 { return None; }
                return None;
            }
            let mask = (1u64 << sh) - 1;
            if (m & mask) != 0 { return None; }
            m >>= sh;
            e = 0;
        }
        let mut r = BigInt::from_u64(m);
        if e > 0 { r = r.shl(e as usize)?; }
        if neg { r = r.negated(); }
        Some(r)
    }

    /// Exact mathematical comparison with a binary64 number:
    /// -1 if self < x, 0 if equal, 1 if self > x, 2 if x is NaN.
    #[inline(never)]
    pub fn cmp_f64_bits(&self, bits: u64) -> i32 {
        let ex = ((bits >> 52) & 0x7FF) as i32;
        let frac = bits & 0x000F_FFFF_FFFF_FFFF;
        if ex == 0x7FF {
            if frac != 0 { return 2; }
            return if (bits >> 63) != 0 { 1 } else { -1 };
        }
        if ex == 0 && frac == 0 { return self.cmp_signed(&BigInt::zero()) as i32; }
        let neg = (bits >> 63) != 0;
        let (m, e) = if ex == 0 {
            (frac, -1074i64)
        } else {
            (frac | (1u64 << 52), ex as i64 - 1075)
        };
        // Compare |self| with m * 2^e exactly.
        let cmp_abs = if e >= 0 {
            let mut rhs = BigInt::from_u64(m);
            if let Some(v) = rhs.shl(e as usize) { rhs = v; } else { return if neg { 1 } else { -1 }; }
            let lhs = self.abs();
            if e > 64_000_000 { lhs.cmp_signed(&BigInt::zero()) as i32 } else { lhs.cmp_abs(&rhs) as i32 }
        } else {
            let shift = (-e) as usize;
            let lhs = self.abs();
            let lhs_scaled = match lhs.shl(shift) { Some(v) => v, None => BigInt::zero() };
            let rhs = BigInt::from_u64(m);
            if lhs_scaled.is_zero() && !lhs.is_zero() {
                // huge positive value (self) vs finite small rhs
                if self.neg { 1 } else { -1 }
            } else {
                lhs_scaled.cmp_abs(&rhs) as i32
            }
        };
        // cmp_abs is sign of |self| - |x| (-1/0/1 encoded as i32).
        let c = match cmp_abs {
            x if x < 0 => Ordering::Less,
            0 => Ordering::Equal,
            _ => Ordering::Greater,
        };
        let c = if neg { c.reverse() } else { c };
        match c { Ordering::Less => -1, Ordering::Equal => 0, Ordering::Greater => 1 }
    }

    #[inline(never)]
    pub fn to_f64_bits(&self) -> u64 {
        if self.is_zero() { return 0; }
        let sign = if self.neg { 1u64 << 63 } else { 0 };
        let l = self.bit_len();
        let (q, unbiased) = if l <= 53 {
            (self.limbs[0] << (53 - l), (l - 1) as i64)
        } else {
            let shift = l - 53;
            let mut q = 0u64;
            for i in 0..53usize {
                if self.bit(shift + i) { q |= 1u64 << i; }
            }
            let half = self.bit(shift - 1);
            let lower = self.any_low_bits(shift - 1);
            let mut e = (l - 1) as i64;
            if half && (lower || (q & 1) != 0) {
                q += 1;
                if q == (1u64 << 53) { q >>= 1; e += 1; }
            }
            (q, e)
        };
        let eb = unbiased + 1023;
        if eb >= 2047 { return sign | 0x7FF0_0000_0000_0000; }
        sign | ((eb as u64) << 52) | (q & ((1u64 << 52) - 1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ops_and_encoding() {
        let a = BigInt::from_u64(123456789).mul(&BigInt::from_u64(987654321)).unwrap();
        let (q, r) = a.div_rem(&BigInt::from_u64(97)).unwrap();
        assert_eq!(q.mul(&BigInt::from_u64(97)).unwrap().add(&r), a);
        let b = BigInt::decode(&a.encode());
        assert_eq!(a, b);
        assert_eq!(BigInt::from_u64(255).to_string_radix(16), "ff");
        assert_eq!(BigInt::from_u64(0).to_string_radix(2), "0");
        assert_eq!(BigInt::from_f64_bits((-42.0f64).to_bits()), Some(BigInt::from_i64(-42)));
        assert_eq!(BigInt::from_f64_bits(1.5f64.to_bits()), None);
        assert_eq!(BigInt::from_u64(1u64 << 53).to_f64_bits(), ((1u64 << 53) as f64).to_bits());
    }
    #[test]
    fn bitwise_negative() {
        let a = BigInt::from_i64(-5);
        let b = BigInt::from_i64(3);
        assert_eq!(a.bitand(&b).to_string_radix(10), "3");
        assert_eq!(a.not().to_string_radix(10), "4");
        assert_eq!(BigInt::from_i64(-8).shr(1).to_string_radix(10), "-4");
        assert_eq!(BigInt::from_i64(-7).shr(1).to_string_radix(10), "-4");
    }
}
