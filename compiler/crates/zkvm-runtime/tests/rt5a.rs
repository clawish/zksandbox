mod support;

use zkvm_runtime::math::*;
use zkvm_runtime::softfloat::*;
use zkvm_runtime::Status;

fn canon(b: u64) -> u64 { if is_nan_bits(b) { NAN_BITS } else { b } }

#[test]
fn number_to_string_covers_all_float_edge_vectors() {
    let vectors = support::vectors_in_class("float-edge");
    assert_eq!(vectors.len(), 37);
    for v in vectors {
        let value = support::eval_float_vector(v);
        assert_eq!(Status::Ok.name(), v.expected_status, "status {}", v.name);
        let out = number_to_string(value);
        support::assert_output_hash(v, out.as_bytes());
    }
}

#[test]
fn number_to_string_midpoint_api_only() {
    // Exact midpoint tie from the F-00 oracle sweep (not a vector): oracle picks lower s.
    let tie = f64::from_bits(0xc31410b6f15158ab);
    assert_eq!(number_to_string(tie), "-1411969363236394.7");
}

#[test]
fn math_whitelist_constants_and_operations() {
    assert_eq!(math_e().to_bits(), std::f64::consts::E.to_bits());
    assert_eq!(math_pi().to_bits(), std::f64::consts::PI.to_bits());
    assert_eq!(math_ln2().to_bits(), std::f64::consts::LN_2.to_bits());
    assert_eq!(math_ln10().to_bits(), std::f64::consts::LN_10.to_bits());
    assert_eq!(math_log2e().to_bits(), std::f64::consts::LOG2_E.to_bits());
    assert_eq!(math_log10e().to_bits(), std::f64::consts::LOG10_E.to_bits());
    assert_eq!(math_sqrt2().to_bits(), std::f64::consts::SQRT_2.to_bits());
    assert_eq!(math_sqrt1_2().to_bits(), std::f64::consts::FRAC_1_SQRT_2.to_bits());

    let vals = [0.0f64, -0.0, 1.0, -1.0, 0.5, -0.5, 2.5, -2.5, 1.5, -1.5, 3.9, -3.9, f64::NAN, f64::INFINITY, f64::NEG_INFINITY];
    for x in vals {
        assert_eq!(canon(math_abs(x).to_bits()), canon(x.abs().to_bits()), "abs {x}");
        assert_eq!(canon(math_floor(x).to_bits()), canon(x.floor().to_bits()), "floor {x}");
        assert_eq!(canon(math_ceil(x).to_bits()), canon(x.ceil().to_bits()), "ceil {x}");
        assert_eq!(canon(math_trunc(x).to_bits()), canon(x.trunc().to_bits()), "trunc {x}");
        let round_ref = if x.is_nan() || x.is_infinite() || x == 0.0 { x }
            else if x.abs() >= 2.0f64.powi(52) { x }
            else { let r = (x + 0.5).floor(); if r == 0.0 && x < 0.0 { -0.0 } else { r.copysign(x) } };
        assert_eq!(canon(math_round(x).to_bits()), canon(round_ref.to_bits()), "round {x}");
        let sign_ref = if x.is_nan() { f64::NAN } else if x == 0.0 { x } else if x > 0.0 { 1.0 } else { -1.0 };
        assert_eq!(canon(math_sign(x).to_bits()), canon(sign_ref.to_bits()), "sign {x}");
        if x >= 0.0 || x.is_nan() {
            assert_eq!(canon(math_sqrt(x).to_bits()), canon(x.sqrt().to_bits()), "sqrt {x}");
        }
    }
    assert_eq!(math_round(-0.5).to_bits(), (-0.0f64).to_bits());
    assert_eq!(math_min(0.0, -0.0).to_bits(), (-0.0f64).to_bits());
    assert_eq!(math_max(-0.0, 0.0).to_bits(), 0.0f64.to_bits());
    assert!(math_min(1.0, f64::NAN).is_nan());
    assert_eq!(math_min_list(&[3.0, -2.0, 5.0]), -2.0);
    assert_eq!(math_max_list(&[3.0, -2.0, 5.0]), 5.0);

    // Math.fround exact binary64 -> binary32 -> binary64.
    for x in [0.0f64, -0.0, 1.0, -1.5, 0.1, 1.0/3.0, f64::MAX, f64::MIN_POSITIVE, 5e-324, f64::INFINITY, f64::NAN, 16777217.0, 16777216.0] {
        assert_eq!(canon(math_fround(x).to_bits()), canon((x as f32 as f64).to_bits()), "fround {x}");
    }
}

#[test]
fn string_number_boolean_parse_and_int32_conversions() {
    assert_eq!(string_to_number("   "), 0.0);
    assert_eq!(string_to_number(""), 0.0);
    assert_eq!(string_to_number("42"), 42.0);
    assert_eq!(string_to_number(" -3.5 "), -3.5);
    assert_eq!(string_to_number("1e3"), 1000.0);
    assert_eq!(string_to_number("0x10"), 16.0);
    assert_eq!(string_to_number("0b101"), 5.0);
    assert_eq!(string_to_number("0o17"), 15.0);
    assert_eq!(string_to_number("Infinity"), f64::INFINITY);
    assert_eq!(string_to_number("-Infinity"), f64::NEG_INFINITY);
    assert!(string_to_number("abc").is_nan());
    assert!(string_to_number("1x").is_nan());
    assert!(string_to_number("0x").is_nan());

    assert_eq!(parse_int("123", 10), 123.0);
    assert_eq!(parse_int("  -0x1f", 16), -31.0);
    assert_eq!(parse_int("ff", 16), 255.0);
    assert_eq!(parse_int("0x10", 0), 16.0);
    assert_eq!(parse_int("101", 2), 5.0);
    assert_eq!(parse_int("zz", 36), 1295.0);
    assert_eq!(parse_int("12abc", 10), 12.0);
    assert!(parse_int("", 10).is_nan());
    assert!(parse_int("10", 1).is_nan());
    assert!(parse_int("10", 37).is_nan());

    assert_eq!(parse_float("3.25xyz"), 3.25);
    assert_eq!(parse_float("  -1.5e2rest"), -150.0);
    assert_eq!(parse_float(".5"), 0.5);
    assert_eq!(parse_float("Infinityxx"), f64::INFINITY);
    assert!(parse_float("abc").is_nan());
    assert!(parse_float("").is_nan());

    assert_eq!(boolean_to_string(true), "true");
    assert_eq!(boolean_to_string(false), "false");
    assert!(!number_to_boolean(0.0));
    assert!(!number_to_boolean(-0.0));
    assert!(!number_to_boolean(f64::NAN));
    assert!(number_to_boolean(1.0));
    assert!(!string_to_boolean(b""));
    assert!(string_to_boolean(b"0"));

    // ToInt32 / ToUint32 exact modulo semantics.
    assert_eq!(to_uint32(0.0), 0);
    assert_eq!(to_uint32(-0.0), 0);
    assert_eq!(to_uint32(f64::NAN), 0);
    assert_eq!(to_uint32(f64::INFINITY), 0);
    assert_eq!(to_uint32(-1.0), 0xFFFF_FFFF);
    assert_eq!(to_uint32(4294967297.0), 1);
    assert_eq!(to_uint32(-4294967297.0), 0xFFFF_FFFF);
    assert_eq!(to_int32(2147483648.0), i32::MIN);
    assert_eq!(to_int32(-2147483649.0), i32::MAX);
    assert_eq!(to_int32(1e20), 1661992960);
}
