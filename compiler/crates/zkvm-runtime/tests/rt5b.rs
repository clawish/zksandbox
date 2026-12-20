use zkvm_runtime::softfloat::*;

fn canon(bits: u64) -> u64 {
    if is_nan_bits(bits) { NAN_BITS } else { bits }
}
fn xbits(x: f64) -> u64 { canon(x.to_bits()) }

#[test]
fn softfloat_arithmetic_matches_host_reference_edges_and_patterns() {
    let vals = [
        0.0f64, -0.0, 1.0, -1.0, 0.5, -0.5, 1.5, -2.5, 0.1, 0.2, 0.1 + 0.2,
        1.0 / 3.0, 7.0, -7.0, 2.0, -2.0, 1e20, 1e-20, 5e-324, -5e-324,
        f64::MIN_POSITIVE, f64::MAX, f64::MIN, f64::INFINITY, f64::NEG_INFINITY,
        f64::NAN, 123456789012345680000.0, 2.0f64.powi(52), 2.0f64.powi(53),
    ];
    for &a in &vals {
        let ab = a.to_bits();
        assert_eq!(f64_abs_bits(ab), xbits(a.abs()), "abs {a}");
        assert_eq!(f64_neg_bits(ab), xbits(-a), "neg {a}");
        assert_eq!(f64_floor_bits(ab), xbits(a.floor()), "floor {a}");
        assert_eq!(f64_ceil_bits(ab), xbits(a.ceil()), "ceil {a}");
        assert_eq!(f64_trunc_bits(ab), xbits(a.trunc()), "trunc {a}");
        // Rust round is ties away, JS round is ties toward +inf: implement reference.
        let rref = if a.is_nan() || a.is_infinite() || a == 0.0 { a }
            else if a.abs() >= 2.0f64.powi(52) { a }
            else { let r = (a + 0.5).floor(); if r == 0.0 && a < 0.0 { -0.0 } else { r.copysign(a) } };
        assert_eq!(f64_round_js_bits(ab), xbits(rref), "round {a}");
        if a.is_finite() && !a.is_nan() && a >= 0.0 {
            assert_eq!(f64_sqrt_bits(ab), xbits(a.sqrt()), "sqrt {a}");
        }
    }
    for &a in &vals {
        for &b in &vals {
            let ab = a.to_bits();
            let bb = b.to_bits();
            assert_eq!(f64_add_bits(ab, bb), xbits(a + b), "add {a} {b}");
            assert_eq!(f64_sub_bits(ab, bb), xbits(a - b), "sub {a} {b}");
            assert_eq!(f64_mul_bits(ab, bb), xbits(a * b), "mul {a} {b}");
            assert_eq!(f64_div_bits(ab, bb), xbits(a / b), "div {a} {b}");
            assert_eq!(f64_rem_bits(ab, bb), xbits(a % b), "rem {a} {b}");
            assert_eq!(f64_eq_bits(ab, bb), a == b, "eq {a} {b}");
            assert_eq!(f64_ne_bits(ab, bb), a != b, "ne {a} {b}");
            assert_eq!(f64_lt_bits(ab, bb), a < b, "lt {a} {b}");
            assert_eq!(f64_gt_bits(ab, bb), a > b, "gt {a} {b}");
            assert_eq!(f64_le_bits(ab, bb), a <= b, "le {a} {b}");
            assert_eq!(f64_ge_bits(ab, bb), a >= b, "ge {a} {b}");
        }
    }
    // deterministic bit-pattern sweep
    let mut state = 0x1234_5678_9ABC_DEF0u64;
    for _ in 0..200 {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let a = f64::from_bits(state);
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let b = f64::from_bits(state);
        let ab = a.to_bits();
        let bb = b.to_bits();
        assert_eq!(f64_add_bits(ab, bb), xbits(a + b));
        assert_eq!(f64_sub_bits(ab, bb), xbits(a - b));
        assert_eq!(f64_mul_bits(ab, bb), xbits(a * b));
        assert_eq!(f64_div_bits(ab, bb), xbits(a / b));
        assert_eq!(f64_rem_bits(ab, bb), xbits(a % b));
        assert_eq!(f64_floor_bits(ab), xbits(a.floor()));
        assert_eq!(f64_ceil_bits(ab), xbits(a.ceil()));
        assert_eq!(f64_trunc_bits(ab), xbits(a.trunc()));
    }
}

#[test]
fn canonical_nan_signed_zero_minmax_and_conversions() {
    assert_eq!(f64_add_bits(f64::INFINITY.to_bits(), f64::NEG_INFINITY.to_bits()), NAN_BITS);
    assert_eq!(f64_sqrt_bits((-1.0f64).to_bits()), NAN_BITS);
    assert_eq!(f64_rem_bits(1.0f64.to_bits(), 0.0f64.to_bits()), NAN_BITS);
    assert_eq!(f64_rem_bits(f64::INFINITY.to_bits(), 1.0f64.to_bits()), NAN_BITS);
    assert_eq!(f64_add_bits((-0.0f64).to_bits(), (-0.0f64).to_bits()), (-0.0f64).to_bits());
    assert_eq!(f64_add_bits((-0.0f64).to_bits(), 0.0f64.to_bits()), 0);
    assert_eq!(f64_min_bits(0.0f64.to_bits(), (-0.0f64).to_bits()), (-0.0f64).to_bits());
    assert_eq!(f64_max_bits((-0.0f64).to_bits(), 0.0f64.to_bits()), 0.0f64.to_bits());
    assert_eq!(f64_min_bits(1.0f64.to_bits(), f64::NAN.to_bits()), NAN_BITS);
    assert_eq!(f64_round_js_bits((-0.5f64).to_bits()), (-0.0f64).to_bits());
    assert_eq!(f64_round_js_bits((-1.5f64).to_bits()), (-1.0f64).to_bits());
    assert_eq!(f64_round_js_bits(2.5f64.to_bits()), 3.0f64.to_bits());

    // integer conversions
    assert_eq!(f64_from_i64_bits(-42), (-42.0f64).to_bits());
    assert_eq!(f64_from_i64_bits(i64::MIN), (i64::MIN as f64).to_bits());
    assert_eq!(f64_from_u64_bits(u64::MAX), (u64::MAX as f64).to_bits());
    assert_eq!(f64_from_i32_bits(i32::MIN), (i32::MIN as f64).to_bits());
    assert_eq!(f64_from_u32_bits(u32::MAX), (u32::MAX as f64).to_bits());
    assert_eq!(f64_to_i32_trunc_s(3.9f64.to_bits()), Some(3));
    assert_eq!(f64_to_i32_trunc_s((-3.9f64).to_bits()), Some(-3));
    assert_eq!(f64_to_i32_trunc_s(2147483648.0f64.to_bits()), None);
    assert_eq!(f64_to_i64_trunc_u((-1.0f64).to_bits()), None);
    assert_eq!(f64_to_i64_trunc_s((i64::MIN as f64).to_bits()), Some(i64::MIN));
    for x in [0.0f64, -0.0, 1.0, -1.0, 3.9, -3.9, 4294967295.0, 4294967296.0, 4294967297.0, 1e20, -1e20, f64::NAN, f64::INFINITY] {
        let u = f64_to_uint32(x.to_bits());
        let expected = if x.is_finite() {
            let t = x.trunc();
            let m = t.rem_euclid(4294967296.0);
            m as u32
        } else { 0 };
        assert_eq!(u, expected, "to_uint32 {x}");
        assert_eq!(f64_to_int32(x.to_bits()), u as i32);
    }
    assert_eq!(f64_to_uint32((-1.0f64).to_bits()), 0xFFFF_FFFF);
    assert_eq!(f64_to_uint32(4294967297.0f64.to_bits()), 1);
    assert_eq!(f64_to_uint32((-4294967297.0f64).to_bits()), 0xFFFF_FFFF);
    assert_eq!(f64_to_uint32(f64::NAN.to_bits()), 0);
}

#[test]
fn soft_mul128_div128_paths_cover_edges_and_randoms() {
    let mut cases = vec![
        (0u64, 0u64), (1, 1), (u64::MAX, u64::MAX), (u64::MAX, 1),
        (0x0123456789ABCDEF, 0xFEDCBA9876543210), (1 << 63, 1 << 63),
        (100, 7), (u64::MAX, 2),
    ];
    let mut state = 0x9E37_79B9_7F4A_7C15u64;
    for _ in 0..200 {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        cases.push((state, state.rotate_left(17)));
    }
    for (a, b) in cases {
        let (hi, lo) = mul128_soft(a, b);
        let prod = (hi as u128) << 64 | lo as u128;
        assert_eq!(prod, (a as u128) * (b as u128));
        if b != 0 {
            let (q, r) = div128_soft(0, a, b);
            assert_eq!(q, a / b);
            assert_eq!(r, a % b);
        } else {
            assert_eq!(div128_soft(0, a, b), (0, 0));
        }
    }
}

#[test]
fn div128_chunked_rv64m_path_matches_u128_reference() {
    // d <= 2^53 is the chunked `divu`/`remu` path; hi < d guarantees a 64-bit quotient.
    let ds = [
        1u64, 2, 3, 7, 1 << 52, (1 << 53) - 1, 1 << 53,
        0x001F_FFFF_FFFF_FFFF, 0x0012_3456_789A_BCDE,
    ];
    for d in ds {
        for (hi, lo) in [
            (0u64, 0u64), (0, 1), (d - 1, 0), (d - 1, u64::MAX),
            (d - 1, 0xFFFF_0000_0000_0001), (0, u64::MAX), (0, d - 1),
        ] {
            let n = ((hi as u128) << 64) | lo as u128;
            let want = ((n / d as u128) as u64, (n % d as u128) as u64);
            assert_eq!(div128_soft(hi, lo, d), want, "d={d:#x} hi={hi:#x} lo={lo:#x}");
        }
    }
    let mut state = 0xD1B5_4A32_D192_ED03u64;
    for _ in 0..400 {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let d = (state % ((1u64 << 53) - 1)) + 1;
        let hi = (state.rotate_left(23)) % d;
        let lo = state.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let n = ((hi as u128) << 64) | lo as u128;
        let want = ((n / d as u128) as u64, (n % d as u128) as u64);
        assert_eq!(div128_soft(hi, lo, d), want, "d={d:#x} hi={hi:#x} lo={lo:#x}");
    }
}
