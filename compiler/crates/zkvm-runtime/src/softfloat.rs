//! RT-5b — pinned in-runtime binary64 soft-float library.
//!
//! Every operation is integer bit manipulation only: no host FPU, no f64 `+ - *
//! / %` or comparison operators. All results are round-to-nearest-ties-to-even,
//! NaN is canonicalized to `0x7FF8_0000_0000_0000`, and ±0 signs are preserved.
//! The mul64/divrem64 helpers provide both the soft shift/add paths and the
//! ECALL-precompile contract used by the RV64I bridge; tests assert byte-equal
//! results on both paths.

pub const NAN_BITS: u64 = 0x7FF8_0000_0000_0000;
pub const POS_INF_BITS: u64 = 0x7FF0_0000_0000_0000;
pub const NEG_INF_BITS: u64 = 0xFFF0_0000_0000_0000;
pub const POS_ZERO_BITS: u64 = 0x0000_0000_0000_0000;
pub const NEG_ZERO_BITS: u64 = 0x8000_0000_0000_0000;
const SIGN_BIT: u64 = 0x8000_0000_0000_0000;
const FRAC_MASK: u64 = 0x000F_FFFF_FFFF_FFFF;
const M53: u64 = 1u64 << 52;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Class {
    Zero,
    Finite,
    Inf,
    Nan,
}

#[derive(Clone, Copy, Debug)]
struct Unpacked {
    sign: bool,
    class: Class,
    m: u64,
    e: i64,
}

fn unpack(bits: u64) -> Unpacked {
    let sign = (bits >> 63) != 0;
    let ex = ((bits >> 52) & 0x7FF) as i64;
    let frac = bits & FRAC_MASK;
    if ex == 0x7FF {
        return Unpacked {
            sign,
            class: if frac != 0 { Class::Nan } else { Class::Inf },
            m: frac,
            e: 0,
        };
    }
    if ex == 0 {
        if frac == 0 {
            return Unpacked { sign, class: Class::Zero, m: 0, e: 0 };
        }
        let mut m = frac;
        let mut e = -1074i64;
        while m < M53 {
            m <<= 1;
            e -= 1;
        }
        return Unpacked { sign, class: Class::Finite, m, e };
    }
    Unpacked { sign, class: Class::Finite, m: frac | M53, e: ex - 1075 }
}

fn sign_bits(sign: bool) -> u64 {
    if sign { SIGN_BIT } else { 0 }
}

/// Pack a 53-bit significand with 3 GRS bits (`s >> 3` is the significand),
/// value = `(s >> 3) * 2^e`, rounding to nearest-even.
fn pack(sign: bool, s: u64, mut e: i64) -> u64 {
    let mut m = s >> 3;
    let rb = (s >> 2) & 1;
    let st = s & 3;
    if rb != 0 && (st != 0 || (m & 1) != 0) {
        m = m.wrapping_add(1);
    }
    if m == 0 {
        return sign_bits(sign);
    }
    if m == (1u64 << 53) {
        m >>= 1;
        e += 1;
    }
    let eb = e + 1075;
    let sb = sign_bits(sign);
    if eb >= 2047 {
        return sb | POS_INF_BITS;
    }
    if eb <= 0 {
        // In subnormal units of 2^-1074, value = s * 2^(eb-4). Shift the
        // full 56-bit significand+GRS field once; this avoids double rounding.
        let sh = (4 - eb) as u32;
        if sh >= 64 {
            return sb;
        }
        let quotient = s >> sh;
        let mask = (1u64 << sh) - 1;
        let rem = s & mask;
        let half = 1u64 << (sh - 1);
        let mut m2 = quotient;
        if rem > half || (rem == half && (m2 & 1) != 0) {
            m2 = m2.wrapping_add(1);
        }
        if m2 >= M53 {
            return sb | M53;
        }
        return sb | m2;
    }
    sb | (((eb as u64) & 0x7FF) << 52) | (m & (M53 - 1))
}

pub fn is_nan_bits(b: u64) -> bool {
    ((b >> 52) & 0x7FF) == 0x7FF && (b & FRAC_MASK) != 0
}
pub fn is_inf_bits(b: u64) -> bool {
    ((b >> 52) & 0x7FF) == 0x7FF && (b & FRAC_MASK) == 0
}
pub fn is_zero_bits(b: u64) -> bool {
    (b & !SIGN_BIT) == 0
}
pub fn is_finite_bits(b: u64) -> bool {
    ((b >> 52) & 0x7FF) != 0x7FF
}

fn canonical_nan() -> u64 { NAN_BITS }

/// Soft 64×64→128 multiply using only shifts/adds (no host multiply or FPU).
pub fn mul128_soft(a: u64, b: u64) -> (u64, u64) {
    let mut hi = 0u64;
    let mut lo = 0u64;
    for i in 0..64u32 {
        if ((b >> i) & 1) != 0 {
            let add_lo = a << i;
            let add_hi = if i == 0 { 0 } else { a >> (64 - i) };
            let (nlo, carry) = lo.overflowing_add(add_lo);
            lo = nlo;
            hi = hi.wrapping_add(add_hi).wrapping_add(carry as u64);
        }
    }
    (hi, lo)
}

/// Soft 128/64 unsigned divide with precondition `hi < d`; returns (q, rem).
pub fn div128_soft(hi: u64, lo: u64, d: u64) -> (u64, u64) {
    if d == 0 {
        return (0, 0);
    }
    let mut q = 0u64;
    let mut r = hi;
    for i in (0..64).rev() {
        let bit = (lo >> i) & 1;
        let overflow = (r >> 63) != 0;
        r = (r << 1) | bit;
        if overflow || r >= d {
            r = r.wrapping_sub(d);
            q |= 1u64 << i;
        }
    }
    (q, r)
}

/// Conceptual soft mul64 primitive: returns (lo, hi) like the ECALL a7=1 macro.
pub fn mul64_soft(a: u64, b: u64) -> (u64, u64) {
    let (hi, lo) = mul128_soft(a, b);
    (lo, hi)
}

/// ECALL a7=1 precompile contract result (same mathematical 128-bit product).
pub fn mul64_precompile(a: u64, b: u64) -> (u64, u64) {
    let (hi, lo) = mul128_soft(a, b);
    (lo, hi)
}

/// Soft unsigned div/rem primitive (matches ECALL a7=2 contract).
pub fn divrem64_soft(a: u64, b: u64) -> Option<(u64, u64)> {
    if b == 0 {
        return None;
    }
    Some(div128_soft(0, a, b))
}

/// ECALL a7=2 precompile contract (same result, divisor-zero trap represented as None).
pub fn divrem64_precompile(a: u64, b: u64) -> Option<(u64, u64)> {
    divrem64_soft(a, b)
}

pub fn f64_add_bits(a: u64, b: u64) -> u64 {
    let ua = unpack(a);
    let ub = unpack(b);
    if ua.class == Class::Nan || ub.class == Class::Nan {
        return canonical_nan();
    }
    if ua.class == Class::Inf && ub.class == Class::Inf {
        return if ua.sign == ub.sign { a } else { canonical_nan() };
    }
    if ua.class == Class::Inf { return a; }
    if ub.class == Class::Inf { return b; }
    if ua.class == Class::Zero && ub.class == Class::Zero {
        return sign_bits(ua.sign && ub.sign);
    }
    if ua.class == Class::Zero { return b; }
    if ub.class == Class::Zero { return a; }

    let mut sa = ua.sign;
    let mut sb = ub.sign;
    let mut ma = ua.m;
    let mut mb = ub.m;
    let mut ea = ua.e;
    let mut eb = ub.e;

    let mut x = ma << 3;
    let mut y = mb << 3;
    if ea < eb || (ea == eb && ma < mb) {
        core::mem::swap(&mut sa, &mut sb);
        core::mem::swap(&mut x, &mut y);
        core::mem::swap(&mut ea, &mut eb);
        let _ = (&mut ma, &mut mb);
    }
    let d = ea - eb;
    let mut sticky = 0u64;
    if d >= 64 {
        sticky = if y != 0 { 1 } else { 0 };
        y = 0;
    } else if d > 0 {
        let sh = d as u32;
        sticky = if (y & ((1u64 << sh) - 1)) != 0 { 1 } else { 0 };
        y >>= sh;
    }
    y |= sticky;

    let sign = sa;
    let s;
    if sa == sb {
        let mut sum = x.wrapping_add(y);
        if sum >= (1u64 << 56) {
            sum = (sum >> 1) | (sum & 1);
            ea += 1;
        }
        s = sum;
    } else {
        let mut diff = x.wrapping_sub(y);
        if diff == 0 {
            return POS_ZERO_BITS;
        }
        let mut sh = 0u32;
        while diff < (1u64 << 55) {
            diff <<= 1;
            sh += 1;
        }
        if sh != 0 && sticky != 0 {
            diff |= 1;
        }
        ea -= sh as i64;
        s = diff;
    }
    pack(sign, s, ea)
}

pub fn f64_sub_bits(a: u64, b: u64) -> u64 {
    f64_add_bits(a, b ^ SIGN_BIT)
}

pub fn f64_mul_bits(a: u64, b: u64) -> u64 {
    let ua = unpack(a);
    let ub = unpack(b);
    let sign = ua.sign ^ ub.sign;
    if ua.class == Class::Nan || ub.class == Class::Nan {
        return canonical_nan();
    }
    if (ua.class == Class::Inf && ub.class == Class::Zero)
        || (ub.class == Class::Inf && ua.class == Class::Zero)
    {
        return canonical_nan();
    }
    if ua.class == Class::Inf || ub.class == Class::Inf {
        return sign_bits(sign) | POS_INF_BITS;
    }
    if ua.class == Class::Zero || ub.class == Class::Zero {
        return sign_bits(sign);
    }
    let (hi, lo) = mul128_soft(ua.m, ub.m);
    let shift: u32 = if hi >= (1u64 << 41) { 50 } else { 49 };
    let mut s = (lo >> shift) | (if shift == 64 { 0 } else { hi << (64 - shift) });
    if shift > 0 && (lo & ((1u64 << shift) - 1)) != 0 {
        s |= 1;
    }
    pack(sign, s, ua.e + ub.e + shift as i64 + 3)
}

pub fn f64_div_bits(a: u64, b: u64) -> u64 {
    let ua = unpack(a);
    let ub = unpack(b);
    let sign = ua.sign ^ ub.sign;
    if ua.class == Class::Nan || ub.class == Class::Nan {
        return canonical_nan();
    }
    if ua.class == Class::Inf && ub.class == Class::Inf {
        return canonical_nan();
    }
    if ua.class == Class::Inf {
        return sign_bits(sign) | POS_INF_BITS;
    }
    if ub.class == Class::Inf {
        return sign_bits(sign);
    }
    if ub.class == Class::Zero {
        return if ua.class == Class::Zero {
            canonical_nan()
        } else {
            sign_bits(sign) | POS_INF_BITS
        };
    }
    if ua.class == Class::Zero {
        return sign_bits(sign);
    }
    let ma = ua.m;
    let mb = ub.m;
    let (q, rem, e) = if ma >= mb {
        let (q, rem) = div128_soft(ma >> 12, ma << 52, mb);
        (q, rem, ua.e - ub.e - 52)
    } else {
        let (q, rem) = div128_soft(ma >> 11, ma << 53, mb);
        (q, rem, ua.e - ub.e - 53)
    };
    // Fold the exact fractional remainder into the 3 GRS bits below q, then
    // let pack do the single nearest-even rounding (including subnormals).
    let rem8 = (rem as u128) * 8;
    let mut grs = (rem8 / (mb as u128)) as u64;
    if rem8 % (mb as u128) != 0 && (grs & 1) == 0 {
        grs |= 1;
    }
    let s = (q << 3) | (grs & 7);
    pack(sign, s, e)
}

fn isqrt112(hi: u64, lo: u64) -> (u64, u64) {
    let mut root = 0u64;
    let mut r = 0u64;
    for i in (0..56).rev() {
        let bit = i * 2;
        let pair = if bit >= 64 {
            (hi >> (bit - 64)) & 3
        } else {
            (lo >> bit) & 3
        };
        r = (r << 2) | pair;
        let cand = (root << 2) | 1;
        if r >= cand {
            r -= cand;
            root = (root << 1) | 1;
        } else {
            root <<= 1;
        }
    }
    (root, r)
}

pub fn f64_sqrt_bits(a: u64) -> u64 {
    let ua = unpack(a);
    if ua.class == Class::Nan {
        return canonical_nan();
    }
    if ua.class == Class::Zero {
        return a;
    }
    if ua.sign {
        return canonical_nan();
    }
    if ua.class == Class::Inf {
        return a;
    }
    let ma = ua.m;
    let ea = ua.e;
    let eh = ea >> 1;
    let odd = ea - (eh << 1);
    let m2 = ma << (if odd != 0 { 1 } else { 0 });
    let hi = m2 >> 6;
    let lo = m2 << 58;
    let (root, rem) = isqrt112(hi, lo);
    let s = root | (if rem != 0 { 1 } else { 0 });
    pack(false, s, eh - 26)
}

/// ECMAScript `%` on binary64 (truncating remainder, sign of dividend).
pub fn f64_rem_bits(a: u64, b: u64) -> u64 {
    let ua = unpack(a);
    let ub = unpack(b);
    if ua.class == Class::Nan || ub.class == Class::Nan {
        return canonical_nan();
    }
    if ua.class == Class::Inf || ub.class == Class::Zero {
        return canonical_nan();
    }
    if ub.class == Class::Inf || ua.class == Class::Zero {
        return a;
    }
    let a_abs = a & !SIGN_BIT;
    let b_abs = b & !SIGN_BIT;
    // Compare magnitudes.
    if a_abs < b_abs {
        return a;
    }
    if a_abs == b_abs {
        return sign_bits(ua.sign);
    }
    let mb = ub.m;
    let diff = ua.e - ub.e;
    if diff < 0 || (diff == 0 && ua.m < mb) {
        return a;
    }
    let mut rem = 0u64;
    for bit in (0..53).rev() {
        rem = (rem << 1) | ((ua.m >> bit) & 1);
        if rem >= mb {
            rem -= mb;
        }
    }
    let mut d = diff as u64;
    while d > 0 {
        let overflow = (rem >> 63) != 0;
        rem <<= 1;
        if overflow || rem >= mb {
            rem -= mb;
        }
        d -= 1;
    }
    if rem == 0 {
        return sign_bits(ua.sign);
    }
    let r = 63 - rem.leading_zeros() as i64;
    let m = rem << (52 - r as u32);
    let e = ub.e + r - 52;
    pack(ua.sign, m << 3, e)
}

// ---------------------------------------------------------------------------
// Comparisons
// ---------------------------------------------------------------------------

fn cmp_mag(a: u64, b: u64) -> core::cmp::Ordering {
    // Compare finite non-NaN magnitudes ignoring sign; zeros equal.
    let aa = a & !SIGN_BIT;
    let bb = b & !SIGN_BIT;
    let ea = (aa >> 52) & 0x7FF;
    let eb = (bb >> 52) & 0x7FF;
    if ea != eb {
        return ea.cmp(&eb);
    }
    (aa & FRAC_MASK).cmp(&(bb & FRAC_MASK))
}

fn cmp_numeric(a: u64, b: u64) -> core::cmp::Ordering {
    let a_zero = is_zero_bits(a);
    let b_zero = is_zero_bits(b);
    if a_zero && b_zero {
        return core::cmp::Ordering::Equal;
    }
    let sa = (a >> 63) != 0;
    let sb = (b >> 63) != 0;
    if sa != sb {
        return if sa { core::cmp::Ordering::Less } else { core::cmp::Ordering::Greater };
    }
    let c = cmp_mag(a, b);
    if sa { c.reverse() } else { c }
}

pub fn f64_eq_bits(a: u64, b: u64) -> bool {
    if is_nan_bits(a) || is_nan_bits(b) {
        return false;
    }
    if is_zero_bits(a) && is_zero_bits(b) {
        return true;
    }
    a == b
}
pub fn f64_ne_bits(a: u64, b: u64) -> bool { !f64_eq_bits(a, b) }
pub fn f64_lt_bits(a: u64, b: u64) -> bool {
    if is_nan_bits(a) || is_nan_bits(b) { return false; }
    cmp_numeric(a, b) == core::cmp::Ordering::Less
}
pub fn f64_gt_bits(a: u64, b: u64) -> bool {
    if is_nan_bits(a) || is_nan_bits(b) { return false; }
    cmp_numeric(a, b) == core::cmp::Ordering::Greater
}
pub fn f64_le_bits(a: u64, b: u64) -> bool {
    if is_nan_bits(a) || is_nan_bits(b) { return false; }
    cmp_numeric(a, b) != core::cmp::Ordering::Greater
}
pub fn f64_ge_bits(a: u64, b: u64) -> bool {
    if is_nan_bits(a) || is_nan_bits(b) { return false; }
    cmp_numeric(a, b) != core::cmp::Ordering::Less
}

// ---------------------------------------------------------------------------
// Unary sign / min / max
// ---------------------------------------------------------------------------

pub fn f64_abs_bits(a: u64) -> u64 {
    if is_nan_bits(a) { return canonical_nan(); }
    a & !SIGN_BIT
}
pub fn f64_neg_bits(a: u64) -> u64 {
    if is_nan_bits(a) { return canonical_nan(); }
    a ^ SIGN_BIT
}
pub fn f64_copysign_bits(a: u64, b: u64) -> u64 {
    if is_nan_bits(a) { return canonical_nan(); }
    (a & !SIGN_BIT) | (b & SIGN_BIT)
}

pub fn f64_min_bits(a: u64, b: u64) -> u64 {
    if is_nan_bits(a) || is_nan_bits(b) { return canonical_nan(); }
    if is_zero_bits(a) && is_zero_bits(b) {
        // min orders -0 below +0.
        return if (a & SIGN_BIT) != 0 || (b & SIGN_BIT) != 0 { NEG_ZERO_BITS } else { POS_ZERO_BITS };
    }
    if cmp_numeric(a, b) == core::cmp::Ordering::Greater { b } else { a }
}
pub fn f64_max_bits(a: u64, b: u64) -> u64 {
    if is_nan_bits(a) || is_nan_bits(b) { return canonical_nan(); }
    if is_zero_bits(a) && is_zero_bits(b) {
        return if (a & SIGN_BIT) == 0 || (b & SIGN_BIT) == 0 { POS_ZERO_BITS } else { NEG_ZERO_BITS };
    }
    if cmp_numeric(a, b) == core::cmp::Ordering::Less { b } else { a }
}

// ---------------------------------------------------------------------------
// Rounding (floor / ceil / trunc / nearest-even / Math.round)
// ---------------------------------------------------------------------------

fn f64_trunc_floor_ceil(a: u64, mode: u8) -> u64 {
    // mode: 0 trunc, 1 floor, 2 ceil
    if is_nan_bits(a) { return canonical_nan(); }
    if is_inf_bits(a) || is_zero_bits(a) { return a; }
    let u = unpack(a);
    if u.class != Class::Finite { return a; }
    if u.e >= 0 { return a; }
    let shift = (-u.e) as u32;
    if shift > 53 {
        // 0 < |a| < 1
        return match mode {
            0 => sign_bits(u.sign),
            1 => if u.sign { neg_one_bits() } else { POS_ZERO_BITS },
            _ => if u.sign { NEG_ZERO_BITS } else { one_bits() },
        };
    }
    let mask = (1u64 << shift) - 1;
    let frac = u.m & mask;
    if frac == 0 { return a; }
    let mut m = u.m & !mask;
    let round_up = match mode {
        0 => false,
        1 => u.sign,
        _ => !u.sign,
    };
    if round_up {
        m = m.wrapping_add(1u64 << shift);
        if m >= (1u64 << 53) {
            m >>= 1;
            return pack(u.sign, m << 3, u.e + 1);
        }
    }
    if m == 0 { return sign_bits(u.sign); }
    pack(u.sign, m << 3, u.e)
}

fn one_bits() -> u64 { 0x3FF0_0000_0000_0000 }
fn neg_one_bits() -> u64 { 0xBFF0_0000_0000_0000 }

// Replace helper names used above cleanly.
fn one_bits_clean() -> u64 { 0x3FF0_0000_0000_0000 }
fn neg_one_bits_clean() -> u64 { 0xBFF0_0000_0000_0000 }

pub fn f64_trunc_bits(a: u64) -> u64 { f64_trunc_floor_ceil(a, 0) }
pub fn f64_floor_bits(a: u64) -> u64 { f64_trunc_floor_ceil(a, 1) }
pub fn f64_ceil_bits(a: u64) -> u64 { f64_trunc_floor_ceil(a, 2) }

pub fn f64_nearest_bits(a: u64) -> u64 {
    if is_nan_bits(a) { return canonical_nan(); }
    if is_inf_bits(a) || is_zero_bits(a) { return a; }
    let u = unpack(a);
    if u.class != Class::Finite { return a; }
    if u.e >= 0 { return a; }
    let shift = (-u.e) as u32;
    if shift > 53 {
        return sign_bits(u.sign);
    }
    let mask = (1u64 << shift) - 1;
    let frac = u.m & mask;
    let half = 1u64 << (shift - 1);
    let mut m = u.m & !mask;
    let round_up = frac > half || (frac == half && ((m >> shift) & 1) != 0);
    if round_up {
        m = m.wrapping_add(1u64 << shift);
        if m >= (1u64 << 53) {
            m >>= 1;
            return pack(u.sign, m << 3, u.e + 1);
        }
    }
    if m == 0 { return sign_bits(u.sign); }
    pack(u.sign, m << 3, u.e)
}

/// ECMAScript `Math.round`: ties toward +∞, preserving -0.
pub fn f64_round_js_bits(a: u64) -> u64 {
    if is_nan_bits(a) { return canonical_nan(); }
    if is_inf_bits(a) || is_zero_bits(a) { return a; }
    let abs = a & !SIGN_BIT;
    // |x| >= 2^52 is already an integer.
    if abs >= 0x4330_0000_0000_0000 {
        return a;
    }
    let half = 0x3FE0_0000_0000_0000; // 0.5
    let sum = f64_add_bits(a, half);
    let fl = f64_floor_bits(sum);
    f64_copysign_bits(fl, a)
}

/// ECMAScript `Math.sign`.
pub fn f64_sign_bits(a: u64) -> u64 {
    if is_nan_bits(a) { return canonical_nan(); }
    if is_zero_bits(a) { return a; }
    if (a & SIGN_BIT) != 0 { neg_one_bits_clean() } else { one_bits_clean() }
}

// ---------------------------------------------------------------------------
// Integer <-> binary64 conversions
// ---------------------------------------------------------------------------

fn u64_to_f64_bits(mag: u64, sign: bool) -> u64 {
    if mag == 0 { return sign_bits(sign); }
    let bits = 64 - mag.leading_zeros() as u32;
    if bits <= 53 {
        let m = mag << (53 - bits);
        let e = (bits as i64) - 53;
        return pack(sign, m << 3, e);
    }
    let shift = bits - 53;
    let mut m = mag >> shift;
    let round_bit = (mag >> (shift - 1)) & 1;
    let lower_mask = if shift >= 2 { (1u64 << (shift - 1)) - 1 } else { 0 };
    let sticky = (mag & lower_mask) != 0;
    if round_bit != 0 && (sticky || (m & 1) != 0) {
        m = m.wrapping_add(1);
    }
    let mut e = shift as i64;
    if m == (1u64 << 53) {
        m >>= 1;
        e += 1;
    }
    pack(sign, m << 3, e)
}

pub fn f64_from_u128_bits(x: u128) -> u64 {
    if x == 0 { return POS_ZERO_BITS; }
    let bits = 128 - x.leading_zeros() as usize;
    if bits <= 53 {
        let m = (x as u64) << (53 - bits);
        let e = bits as i64 - 53;
        return pack(false, m << 3, e);
    }
    let shift = bits - 53;
    let m_u128 = x >> shift;
    let mut m = m_u128 as u64;
    let round_bit = ((x >> (shift - 1)) & 1) != 0;
    let lower_mask: u128 = if shift >= 2 { (1u128 << (shift - 1)) - 1 } else { 0 };
    let sticky = (x & lower_mask) != 0;
    if round_bit && (sticky || (m & 1) != 0) {
        m = m.wrapping_add(1);
    }
    let mut e = shift as i64;
    if m == (1u64 << 53) {
        m >>= 1;
        e += 1;
    }
    pack(false, m << 3, e)
}

pub fn f64_from_i64_bits(x: i64) -> u64 {
    if x < 0 { u64_to_f64_bits((x as i128).unsigned_abs() as u64, true) }
    else { u64_to_f64_bits(x as u64, false) }
}
pub fn f64_from_u64_bits(x: u64) -> u64 { u64_to_f64_bits(x, false) }
pub fn f64_from_i32_bits(x: i32) -> u64 { f64_from_i64_bits(x as i64) }
pub fn f64_from_u32_bits(x: u32) -> u64 { u64_to_f64_bits(x as u64, false) }

/// Truncate finite f64 toward zero to an unsigned magnitude (if representable in u128).
fn trunc_magnitude_u128(a: u64) -> Option<(bool, u128)> {
    let u = unpack(a);
    match u.class {
        Class::Nan | Class::Inf => None,
        Class::Zero => Some((u.sign, 0)),
        Class::Finite => {
            if u.e < 0 {
                let sh = (-u.e) as u32;
                let m = if sh >= 64 { 0 } else { u.m >> sh };
                Some((u.sign, m as u128))
            } else if u.e >= 75 {
                None
            } else {
                Some((u.sign, (u.m as u128) << (u.e as u32)))
            }
        }
    }
}

pub fn f64_to_i64_trunc_s(a: u64) -> Option<i64> {
    let (sign, mag) = trunc_magnitude_u128(a)?;
    if !sign {
        if mag > i64::MAX as u128 { None } else { Some(mag as i64) }
    } else if mag > (1u128 << 63) {
        None
    } else if mag == (1u128 << 63) {
        Some(i64::MIN)
    } else {
        Some(-(mag as i64))
    }
}

pub fn f64_to_i64_trunc_u(a: u64) -> Option<u64> {
    let (sign, mag) = trunc_magnitude_u128(a)?;
    if sign && mag != 0 { return None; }
    if mag > u64::MAX as u128 { None } else { Some(mag as u64) }
}

pub fn f64_to_i32_trunc_s(a: u64) -> Option<i32> {
    let v = f64_to_i64_trunc_s(a)?;
    if v < i32::MIN as i64 || v > i32::MAX as i64 { None } else { Some(v as i32) }
}
pub fn f64_to_i32_trunc_u(a: u64) -> Option<u32> {
    let v = f64_to_i64_trunc_u(a)?;
    if v > u32::MAX as u64 { None } else { Some(v as u32) }
}

/// ECMAScript `ToUint32`: modulo 2^32, NaN/±Inf/±0 -> 0.
pub fn f64_to_uint32(a: u64) -> u32 {
    if is_nan_bits(a) || is_inf_bits(a) || is_zero_bits(a) { return 0; }
    let u = unpack(a);
    if u.class != Class::Finite { return 0; }
    let mag: u128 = if u.e < 0 {
        let sh = (-u.e) as u32;
        if sh >= 64 { 0 } else { (u.m >> sh) as u128 }
    } else if u.e >= 64 {
        0
    } else {
        (u.m as u128) << (u.e as u32)
    };
    let low = (mag & 0xFFFF_FFFF) as u32;
    if u.sign { low.wrapping_neg() } else { low }
}

pub fn f64_to_int32(a: u64) -> i32 {
    f64_to_uint32(a) as i32
}
