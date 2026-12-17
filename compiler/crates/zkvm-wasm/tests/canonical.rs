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
