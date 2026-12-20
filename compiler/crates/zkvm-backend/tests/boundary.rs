//! F-05c boundary tests: pinned profile, unsound-profile IO-B8 rejection,
//! out-of-model error taxonomy (no receipt/status), and distinct
//! unsupported-receipt-backend error.

use zks_sdk::{
    AbiParams, Hasher, PcsMode, PcsProfile, SdkParams, encode_vk, keygen_from_elf,
};
use zkvm_backend::{
    BACKEND_ID, BACKEND_VERSION, BoundaryError, ImageAbi, OutOfModelCategory,
    PINNED_HASH_PROFILE, PINNED_PCS, PINNED_PCS_PROFILE, PINNED_PCS_R, PINNED_PCS_T,
    PinnedProfile, UnsupportedReceiptBackend, check_receipt_backend, execute, keygen, prove,
    verify,
};

fn r(f7: u32, rs2: u32, rs1: u32, f3: u32, rd: u32, opc: u32) -> u32 {
    (f7 << 25) | (rs2 << 20) | (rs1 << 15) | (f3 << 12) | (rd << 7) | opc
}
fn i(imm: i64, rs1: u32, f3: u32, rd: u32, opc: u32) -> u32 {
    (((imm as u32) & 0xFFF) << 20) | (rs1 << 15) | (f3 << 12) | (rd << 7) | opc
}
fn s(imm: i64, rs2: u32, rs1: u32, f3: u32) -> u32 {
    let imm = (imm as u32) & 0xFFF;
    ((imm >> 5) << 25) | (rs2 << 20) | (rs1 << 15) | (f3 << 12) | ((imm & 31) << 7) | 0x23
}
fn b(imm: i64, rs2: u32, rs1: u32, f3: u32) -> u32 {
    let imm = (imm as u32) & 0x1FFF;
    (((imm >> 12) & 1) << 31)
        | (((imm >> 5) & 0x3F) << 25)
        | (rs2 << 20)
        | (rs1 << 15)
        | (f3 << 12)
        | (((imm >> 1) & 0xF) << 8)
        | (((imm >> 11) & 1) << 7)
        | 0x63
}
fn addi(rd: u32, rs1: u32, imm: i64) -> u32 {
    i(imm, rs1, 0, rd, 0x13)
}
fn slli(rd: u32, rs1: u32, sh: i64) -> u32 {
    i(sh, rs1, 1, rd, 0x13)
}
fn add(rd: u32, rs1: u32, rs2: u32) -> u32 {
    r(0, rs2, rs1, 0, rd, 0x33)
}
fn bne(rs1: u32, rs2: u32, off: i64) -> u32 {
    b(off, rs2, rs1, 1)
}
fn sd(rs2: u32, rs1: u32, imm: i64) -> u32 {
    s(imm, rs2, rs1, 3)
}
fn halt() -> Vec<u32> {
    vec![addi(17, 0, 0), 0x73]
}

fn fib_program() -> Vec<u32> {
    let mut p = vec![
        addi(1, 0, 1),
        slli(1, 1, 31),
        addi(3, 0, 1),
        addi(4, 0, 3),
        add(2, 2, 3),
        add(3, 3, 2),
        addi(4, 4, -1),
        bne(4, 0, -12),
        addi(5, 0, 8),
        sd(5, 1, 112),
        sd(3, 1, 120),
        addi(10, 0, 0),
    ];
    p.extend(halt());
    p
}

const TEXT: u64 = 0x1000_0000;

fn make_elf(instrs: &[u32]) -> Vec<u8> {
    let data: Vec<u8> = instrs.iter().flat_map(|w| w.to_le_bytes()).collect();
    let (ehsize, phsize) = (64u64, 56u64);
    let off = ehsize + phsize;
    let mut e = b"\x7fELF".to_vec();
    e.extend_from_slice(&[2, 1, 1, 0]);
    e.extend_from_slice(&[0u8; 8]);
    e.extend_from_slice(&2u16.to_le_bytes());
    e.extend_from_slice(&243u16.to_le_bytes());
    e.extend_from_slice(&1u32.to_le_bytes());
    e.extend_from_slice(&TEXT.to_le_bytes());
    e.extend_from_slice(&ehsize.to_le_bytes());
    e.extend_from_slice(&0u64.to_le_bytes());
    e.extend_from_slice(&0u32.to_le_bytes());
    e.extend_from_slice(&64u16.to_le_bytes());
    e.extend_from_slice(&56u16.to_le_bytes());
    e.extend_from_slice(&1u16.to_le_bytes());
    e.extend_from_slice(&64u16.to_le_bytes());
    e.extend_from_slice(&0u16.to_le_bytes());
    e.extend_from_slice(&0u16.to_le_bytes());
    e.extend_from_slice(&1u32.to_le_bytes());
    e.extend_from_slice(&5u32.to_le_bytes());
    e.extend_from_slice(&off.to_le_bytes());
    e.extend_from_slice(&TEXT.to_le_bytes());
    e.extend_from_slice(&TEXT.to_le_bytes());
    e.extend_from_slice(&(data.len() as u64).to_le_bytes());
    e.extend_from_slice(&(data.len() as u64).to_le_bytes());
    e.extend_from_slice(&8u64.to_le_bytes());
    e.extend_from_slice(&data);
    e
}

fn test_image_abi() -> ImageAbi {
    ImageAbi::new(4, 1, 1, 256)
}

fn sdk_abi() -> AbiParams {
    AbiParams {
        ram_log_words: 4,
        input_log_words: 1,
        output_log_words: 1,
        max_code_words: 256,
        hash_profile: Hasher::Sha384,
    }
}

#[test]
fn keygen_pins_profile_and_four_operations_roundtrip() {
    let elf = make_elf(&fib_program());
    let vk_blob = keygen(&elf, test_image_abi()).expect("pinned keygen");
    let vk = zks_sdk::decode_vk(&vk_blob).expect("decode pinned vk");
    assert_eq!(vk.pcs, PcsMode::Ligerito);
    assert_eq!(vk.pcs_profile, PcsProfile::Provable120);
    assert_eq!(vk.abi.hash_profile, Hasher::Sha384);
    assert_eq!(vk.pcs_r, PINNED_PCS_R);
    assert_eq!(vk.pcs_t, PINNED_PCS_T);
    assert_eq!(PINNED_PCS, "ligerito");
    assert_eq!(PINNED_PCS_PROFILE, "provable-120");
    assert_eq!(PINNED_HASH_PROFILE, "sha384");

    let exec = execute(&vk_blob, &elf, b"").expect("execute");
    assert_eq!(exec.exit_code, 0);
    assert_eq!(u64::from_le_bytes(exec.output[..8].try_into().unwrap()), 13);

    let proved = prove(&vk_blob, &elf, b"").expect("prove");
    assert_eq!(proved.exit_code, 0);
    assert_eq!(proved.t, 64);
    assert_eq!(proved.output, exec.output);
    let verified = verify(&vk_blob, &proved.instance_blob, &proved.proof_blob)
        .expect("verify accepts");
    assert_eq!(verified.input, b"");
    assert_eq!(verified.output, proved.output);
    assert_eq!(verified.exit_code, 0);

    // Tampered proof is a boundary failure, not a receipt/status.
    let mut bad_proof = proved.proof_blob.clone();
    let last = bad_proof.len() - 1;
    bad_proof[last] ^= 1;
    let err = verify(&vk_blob, &proved.instance_blob, &bad_proof).unwrap_err();
    assert!(err.is_out_of_model(), "{err}");
    assert_eq!(err.rule_id(), None);
    assert!(err.receipt().is_none());
    assert!(err.status().is_none());
    assert!(err.failure_log().starts_with("out-of-model backend failure"));
    assert!(err.failure_log().contains("no proof and no receipt produced"));
    match err {
        BoundaryError::OutOfModel(e) => {
            assert_eq!(e.category, OutOfModelCategory::Verification);
            assert_eq!(e.status(), None);
            assert_eq!(e.receipt(), None);
        }
        other => panic!("expected out-of-model, got {other:?}"),
    }
}

#[test]
fn unsound_profiles_and_keys_are_rejected_with_io_b8() {
    let profile = PinnedProfile;
    assert_eq!(profile.pcs(), "ligerito");
    assert_eq!(profile.pcs_profile(), "provable-120");
    assert_eq!(profile.hash_profile(), "sha384");
    assert!(profile.validate_names("ligerito", "provable-120", "sha384").is_ok());

    for (pcs, pcs_profile, hash, field) in [
        ("mock", "provable-120", "sha384", "backend.pcs"),
        ("ligerito", "test", "sha384", "backend.pcs_profile"),
        ("ligerito", "conjectured-100", "sha384", "backend.pcs_profile"),
        ("ligerito", "provable-120", "sha256", "backend.hash_profile"),
    ] {
        let err = profile
            .validate_names(pcs, pcs_profile, hash)
            .expect_err("unsound profile must reject");
        assert_eq!(err.rule_id(), "IO-B8");
        assert_eq!(err.field, field);
        let wrapped: BoundaryError = err.into();
        assert_eq!(wrapped.rule_id(), Some("IO-B8"));
        assert!(!wrapped.is_out_of_model());
        assert!(wrapped.receipt().is_none());
        assert!(wrapped.status().is_none());
    }

    let elf = make_elf(&fib_program());

    // A key generated by the SDK's unsound `test` profile (even with SHA-384)
    // is rejected at the boundary before execute/prove/verify do any work.
    let test_params = SdkParams::test_profile().with_abi(sdk_abi());
    let test_vk = keygen_from_elf(&elf, &test_params).expect("SDK test keygen");
    let test_blob = encode_vk(&test_vk);
    for result in [
        execute(&test_blob, &elf, b"").map(|_| ()),
        prove(&test_blob, &elf, b"").map(|_| ()),
        verify(&test_blob, b"garbage", b"garbage").map(|_| ()),
    ] {
        let err = result.expect_err("test-profile key must be unreachable");
        assert_eq!(err.rule_id(), Some("IO-B8"), "{err}");
        assert!(err.receipt().is_none());
        assert!(err.status().is_none());
        match err {
            BoundaryError::IoB8(e) => assert_eq!(e.expected, "provable-120"),
            other => panic!("expected IO-B8, got {other:?}"),
        }
    }

    // Wrong hash profile key (SDK default SHA-256) also IO-B8, even if the
    // PCS/profile names are otherwise pinned.
    let mut abi = sdk_abi();
    abi.hash_profile = Hasher::Sha256;
    let sha256_params = SdkParams::default().with_abi(abi);
    let sha256_vk = keygen_from_elf(&elf, &sha256_params).expect("SDK sha256 keygen");
    let err = execute(&encode_vk(&sha256_vk), &elf, b"").unwrap_err();
    assert_eq!(err.rule_id(), Some("IO-B8"));
    match err {
        BoundaryError::IoB8(e) => assert_eq!(e.expected, "sha384"),
        other => panic!("expected IO-B8, got {other:?}"),
    }

    // Transparent mock PCS key is likewise unreachable (IB8, not pass-through).
    let mock_params = SdkParams {
        abi: sdk_abi(),
        pcs: PcsMode::Transparent,
        pcs_profile: PcsProfile::Provable120,
        pcs_r: 2,
        pcs_t: 0,
    };
    if let Ok(mock_vk) = keygen_from_elf(&elf, &mock_params) {
        let err = execute(&encode_vk(&mock_vk), &elf, b"").unwrap_err();
        assert_eq!(err.rule_id(), Some("IO-B8"));
        match err {
            BoundaryError::IoB8(e) => assert_eq!(e.expected, "ligerito"),
            other => panic!("expected IO-B8, got {other:?}"),
        }
    }
}

#[test]
fn sdk_errors_map_to_out_of_model_with_explicit_log_and_no_receipt() {
    // Malformed key blob.
    let err = execute(b"not a vk", b"elf", b"").unwrap_err();
    assert!(err.is_out_of_model(), "{err}");
    assert_eq!(err.receipt(), None);
    assert_eq!(err.status(), None);
    assert!(err.failure_log().contains("out-of-model backend failure"));
    assert!(err.failure_log().contains("no proof and no receipt produced"));

    // Pinned key + wrong ELF for the key: SDK ProgramMismatch maps out-of-model.
    let elf = make_elf(&fib_program());
    let other_elf = make_elf(&halt());
    let vk_blob = keygen(&elf, test_image_abi()).unwrap();
    for err in [
        execute(&vk_blob, &other_elf, b"").unwrap_err(),
        prove(&vk_blob, &other_elf, b"").unwrap_err(),
    ] {
        assert!(err.is_out_of_model(), "{err}");
        assert_eq!(err.rule_id(), None);
        assert_eq!(err.receipt(), None);
        assert_eq!(err.status(), None);
        match err {
            BoundaryError::OutOfModel(e) => {
                assert_eq!(e.category, OutOfModelCategory::ProgramMismatch);
                assert!(e.failure_log().contains("no proof and no receipt produced"));
            }
            other => panic!("expected out-of-model, got {other:?}"),
        }
    }

    // Host memory refusal happens after tracing and before proving: out-of-model
    // resource category with no receipt/status.
    let err = zkvm_backend::prove_with_budget(&vk_blob, &elf, b"", 1).unwrap_err();
    assert!(err.is_out_of_model(), "{err}");
    assert_eq!(err.receipt(), None);
    assert_eq!(err.status(), None);
    assert!(err.failure_log().contains("no proof and no receipt produced"));
    match err {
        BoundaryError::OutOfModel(e) => assert_eq!(e.category, OutOfModelCategory::Resource),
        other => panic!("expected out-of-model resource refusal, got {other:?}"),
    }

    // Valid decode instance but mismatched proof -> Verification category.
    let proved = prove(&vk_blob, &elf, b"").unwrap();
    let mut bad_proof = proved.proof_blob.clone();
    bad_proof[0] ^= 1;
    let err = verify(&vk_blob, &proved.instance_blob, &bad_proof).unwrap_err();
    assert!(err.is_out_of_model(), "{err}");
    assert_eq!(err.receipt(), None);
    assert_eq!(err.status(), None);
}

#[test]
fn unsupported_receipt_backend_is_a_separate_error_type() {
    assert_eq!(BACKEND_ID, "rv64im");
    assert_eq!(BACKEND_VERSION, "0.2.0");
    check_receipt_backend(BACKEND_ID, BACKEND_VERSION).expect("current backend admitted");
    let err: UnsupportedReceiptBackend = check_receipt_backend("rv64i", "0.1.0")
        .expect_err("historical legacy backend id must be a distinct error");
    assert_eq!(err.backend_id, "rv64i");
    assert_eq!(err.backend_version, "0.1.0");
    assert!(err.to_string().contains("unsupported receipt backend"));

    let err2: UnsupportedReceiptBackend =
        check_receipt_backend(BACKEND_ID, "9.9.9").expect_err("unknown version must be distinct error");
    assert!(err2.reason.contains("cannot run"));
}
