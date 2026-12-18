use zkvm_wasm::*;

#[test]
fn tiny_fixture_matches_expected_bytes() {
    let bytes = tiny_fixture();
    let expected: Vec<u8> = vec![
        0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00,
        0x01, 0x05, 0x01, 0x60, 0x00, 0x01, 0x7f,
        0x03, 0x02, 0x01, 0x00,
        0x07, 0x05, 0x01, 0x01, 0x66, 0x00, 0x00,
        0x0a, 0x06, 0x01, 0x04, 0x00, 0x41, 0x2a, 0x0b,
    ];
    assert_eq!(bytes, expected);
    assert_eq!(validate(&bytes), Ok(()));
}

#[test]
fn encoder_sorts_sections_canonically_and_rejects_duplicates() {
    let a = encode_module(&[(1, vec![1, 0x60, 0, 0]), (3, vec![1, 0])]).unwrap();
    let b = encode_module(&[(3, vec![1, 0]), (1, vec![1, 0x60, 0, 0])]).unwrap();
    assert_eq!(a, b);
    assert!(matches!(encode_module(&[(1, vec![]), (1, vec![])]), Err(WasmError::DuplicateSection(1))));
    assert!(matches!(encode_module(&[(12, vec![])]), Err(WasmError::UnknownSection(12))));
}

#[test]
fn zksandbox_custom_section_is_last_and_unique() {
    let bytes = encode_module(&[(1, vec![1, 0x60, 0, 0]), (0, vec![1, 2, 3])]).unwrap();
    assert_eq!(validate(&bytes), Ok(()));
    let secs = parse_sections(&bytes).unwrap();
    let (last_id, last_payload) = secs.last().unwrap();
    assert_eq!(*last_id, 0);
    assert!(last_payload.starts_with(&[10, b'.', b'z', b'k', b's', b'a', b'n', b'd', b'b', b'o', b'x']));
    let bad = encode_module(&[(0, vec![1]), (0, vec![1])]).unwrap_err();
    assert_eq!(bad, WasmError::BadCustomSection);
}

#[test]
fn parse_and_reencode_is_byte_identical() {
    let bytes = tiny_fixture();
    let secs = parse_sections(&bytes).unwrap();
    let again = encode_module(&secs).unwrap();
    assert_eq!(again, bytes);
}

#[test]
fn validator_rejects_nonminimal_leb_and_bad_order() {
    let bad = vec![0, 0x61, 0x73, 0x6d, 1, 0, 0, 0, 1, 0x81, 0x00, 0x00];
    assert_eq!(validate(&bad), Err(WasmError::NonMinimalLeb));
    // out of canonical order: function(3) before type(1)
    let mut wrong = Vec::new();
    wrong.extend_from_slice(&MAGIC);
    wrong.extend_from_slice(&VERSION);
    wrong.extend_from_slice(&[3, 2, 1, 0]);
    wrong.extend_from_slice(&[1, 4, 1, 0x60, 0, 0]);
    assert_eq!(validate(&wrong), Err(WasmError::BadSectionOrder(1)));
}

#[test]
fn leb_roundtrip_minimal() {
    for v in [0u32, 1, 127, 128, 16384, u32::MAX] {
        let enc = encode_u32_leb(v);
        let mut pos = 0;
        assert_eq!(decode_u32_leb(&enc, &mut pos).unwrap(), v);
        assert_eq!(pos, enc.len());
    }
    for v in [0i64, -1, 63, -64, 12345, -12345] {
        let enc = encode_i64_leb(v);
        assert!(!enc.is_empty());
        assert_eq!(enc.last().unwrap() & 0x80, 0);
    }
}

#[test]
fn memory64_section_encoding_and_validation() {
    let ty = vec![1, 0x60, 0, 1, 0x7f];
    let func = vec![1, 0];
    let exp = vec![1, 1, b'f', 0, 0];
    let body = vec![0, 0x41, 0x2a, 0x0b];
    let mut code = vec![1, body.len() as u8];
    code.extend_from_slice(&body);
    let mem = encode_memory_section(16, None);
    assert_eq!(mem, vec![1, 0x04, 16]);
    let bytes = encode_module(&[
        (1, ty.clone()),
        (3, func.clone()),
        (5, mem),
        (7, exp.clone()),
        (10, code.clone()),
    ]).unwrap();
    assert_eq!(validate(&bytes), Ok(()));

    let mem_max = encode_memory_section(1, Some(4));
    assert_eq!(mem_max, vec![1, 0x05, 1, 4]);
    let bytes = encode_module(&[
        (1, ty.clone()),
        (3, func.clone()),
        (5, mem_max),
        (7, exp.clone()),
        (10, code.clone()),
    ]).unwrap();
    assert_eq!(validate(&bytes), Ok(()));

    // u64 LEB for min > 2^32
    let huge = 1u64 << 40;
    let mem_huge = encode_memory_section(huge, None);
    let bytes = encode_module(&[
        (1, ty.clone()), (3, func.clone()), (5, mem_huge),
        (7, exp.clone()), (10, code.clone()),
    ]).unwrap();
    assert_eq!(validate(&bytes), Ok(()));
}

#[test]
fn validator_rejects_memory32_io_b10_and_bad_memory() {
    let ty = vec![1, 0x60, 0, 1, 0x7f];
    let func = vec![1, 0];
    let exp = vec![1, 1, b'f', 0, 0];
    let body = vec![0, 0x41, 0x2a, 0x0b];
    let mut code = vec![1, body.len() as u8];
    code.extend_from_slice(&body);
    // flag 0x00 = memory32 without max; 0x01 = memory32 with max.
    for mem in [vec![1, 0x00, 16], vec![1, 0x01, 1, 16]] {
        let bytes = encode_module(&[
            (1, ty.clone()), (3, func.clone()), (5, mem),
            (7, exp.clone()), (10, code.clone()),
        ]).unwrap();
        assert_eq!(validate(&bytes), Err(WasmError::Memory32));
    }
    // max < min
    let bytes = encode_module(&[
        (1, ty.clone()), (3, func.clone()), (5, vec![1, 0x05, 16, 1]),
        (7, exp.clone()), (10, code.clone()),
    ]).unwrap();
    assert_eq!(validate(&bytes), Err(WasmError::BadMemorySection));
    // shared flag 0x06 has memory64 bit but is outside closed set
    let bytes = encode_module(&[
        (1, ty.clone()), (3, func.clone()), (5, vec![1, 0x06, 1]),
        (7, exp.clone()), (10, code.clone()),
    ]).unwrap();
    assert_eq!(validate(&bytes), Err(WasmError::BadMemorySection));
}

#[test]
fn validator_checks_data_segment_i64_offset_and_memarg_u64() {
    let ty = vec![1, 0x60, 0, 1, 0x7f];
    let func = vec![1, 0];
    let exp = vec![1, 1, b'f', 0, 0];
    let body = vec![0, 0x41, 0x2a, 0x0b];
    let mut code = vec![1, body.len() as u8];
    code.extend_from_slice(&body);
    let mem = encode_memory_section(16, None);
    // valid active data segment: offset i64.const 0 end, bytes "hi"
    let good_data = vec![1, 0x00, 0x42, 0x00, 0x0b, 2, b'h', b'i'];
    let bytes = encode_module(&[
        (1, ty.clone()), (3, func.clone()), (5, mem.clone()),
        (7, exp.clone()), (10, code.clone()), (11, good_data),
    ]).unwrap();
    assert_eq!(validate(&bytes), Ok(()));
    // i32.const offset is invalid in memory64
    let bad_data = vec![1, 0x00, 0x41, 0x00, 0x0b, 0];
    let bytes = encode_module(&[
        (1, ty.clone()), (3, func.clone()), (5, mem.clone()),
        (7, exp.clone()), (10, code.clone()), (11, bad_data),
    ]).unwrap();
    assert_eq!(validate(&bytes), Err(WasmError::BadDataSegment));

    // valid i64.load memarg with u64 offset > 2^32
    let leak_body = {
        let mut b = vec![0];
        b.extend_from_slice(&[0x42]);
        b.extend_from_slice(&encode_i64_leb(0));
        b.extend_from_slice(&[0x29]); // i64.load
        b.extend_from_slice(&encode_memarg(3, 5_000_000_000));
        b.extend_from_slice(&[0x1a, 0x41, 0x2a, 0x0b]);
        b
    };
    let mut code2 = vec![1, leak_body.len() as u8];
    code2.extend_from_slice(&leak_body);
    let bytes = encode_module(&[
        (1, ty.clone()), (3, func.clone()), (5, mem.clone()),
        (7, exp.clone()), (10, code2),
    ]).unwrap();
    assert_eq!(validate(&bytes), Ok(()));

    // non-minimal memarg offset (0x80 0x00) rejected
    let bad_memarg = vec![0, 0x42, 0, 0x29, 0x03, 0x80, 0x00, 0x1a, 0x0b];
    let mut code3 = vec![1, bad_memarg.len() as u8];
    code3.extend_from_slice(&bad_memarg);
    let bytes = encode_module(&[
        (1, ty.clone()), (3, func.clone()), (5, mem),
        (7, exp), (10, code3),
    ]).unwrap();
    assert_eq!(validate(&bytes), Err(WasmError::BadMemarg));
}
