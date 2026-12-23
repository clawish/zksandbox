//! SDK integration tests on the zks-prover test Fibonacci program
//! (assembled with the same `common` helper), wrapped once as a code
//! image and once as a minimal in-test ELF (the `zks-elf` test
//! builder pattern).

mod common;

use std::collections::BTreeMap;

use common::*;
use zks_sdk::{
    AbiParams, Hasher, SdkError, SdkParams, encode_instance, encode_vk, execute, execute_input,
    execute_traced, from_statement_instance, keygen_from_code, keygen_from_elf, prove,
    prove_input, prove_with_max_t, to_statement_instance, verify, verify_bytes,
};

/// Tiny ABI of the reference protocol tests: 16 RAM words, 2-word
/// input/output regions (output words 14/15 = byte offsets 112/120).
fn ap() -> AbiParams {
    AbiParams {
        ram_log_words: 4,
        input_log_words: 1,
        output_log_words: 1,
        max_code_words: 256,
        hash_profile: Hasher::Sha256,
    }
}

fn test_params() -> SdkParams {
    SdkParams::test_profile().with_abi(ap())
}

/// Fibonacci by pairs (Python `fib_program`); output 13, exit 0.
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

/// Minimal ELF64 with one R|X PT_LOAD code segment at `TEXT`
/// (simplified from the `zks-elf` tests' `make_elf`).
fn make_elf(instrs: &[u32]) -> Vec<u8> {
    let data: Vec<u8> = instrs.iter().flat_map(|w| w.to_le_bytes()).collect();
    let (ehsize, phsize) = (64u64, 56u64);
    let off = ehsize + phsize;
    let mut e = b"\x7fELF".to_vec();
    e.extend_from_slice(&[2, 1, 1, 0]); // 64-bit, LE, current, SysV
    e.extend_from_slice(&[0u8; 8]);
    e.extend_from_slice(&2u16.to_le_bytes()); // ET_EXEC
    e.extend_from_slice(&243u16.to_le_bytes()); // EM_RISCV
    e.extend_from_slice(&1u32.to_le_bytes());
    e.extend_from_slice(&TEXT.to_le_bytes()); // entry
    e.extend_from_slice(&ehsize.to_le_bytes()); // phoff
    e.extend_from_slice(&0u64.to_le_bytes()); // shoff
    e.extend_from_slice(&0u32.to_le_bytes()); // flags
    e.extend_from_slice(&64u16.to_le_bytes());
    e.extend_from_slice(&56u16.to_le_bytes());
    e.extend_from_slice(&1u16.to_le_bytes()); // phnum
    e.extend_from_slice(&64u16.to_le_bytes());
    e.extend_from_slice(&0u16.to_le_bytes());
    e.extend_from_slice(&0u16.to_le_bytes());
    // One PT_LOAD program header (R|X = 5).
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

#[test]
fn keygen_from_code_prove_verify() {
    let (code, entry) = program(&fib_program());
    let vk = keygen_from_code(&code, entry, &BTreeMap::new(), &test_params()).expect("keygen");

    let (output, exit_code) = execute_input(&vk, b"").expect("execute");
    assert_eq!(exit_code, 0);
    assert_eq!(u64::from_le_bytes(output[..8].try_into().unwrap()), 13);

    let (instance, proof_blob) = prove_input(&vk, b"").expect("prove");
    assert_eq!(instance.t, 64);
    assert_eq!(instance.output, output);
    verify(&vk, &instance, &proof_blob).expect("verify accepts");
    verify_bytes(&encode_vk(&vk), &encode_instance(&instance), &proof_blob)
        .expect("verify_bytes accepts");

    // The section-14.3 statement form is the same claim with the
    // program digest in place of T, and round-trips.
    let statement = to_statement_instance(&vk, &instance);
    assert_eq!(statement.program_digest, vk.program_digest);
    assert_eq!(from_statement_instance(&statement, instance.t), instance);
}

#[test]
fn keygen_from_elf_flow_and_rejections() {
    let elf = make_elf(&fib_program());
    let vk = keygen_from_elf(&elf, &test_params()).expect("keygen");

    let (output, exit_code) = execute(&vk, &elf, b"").expect("execute");
    assert_eq!(exit_code, 0);
    assert_eq!(u64::from_le_bytes(output[..8].try_into().unwrap()), 13);

    let (instance, proof_blob) = prove(&vk, &elf, b"").expect("prove");
    verify(&vk, &instance, &proof_blob).expect("verify accepts");

    // Wrong output rejects.
    let mut bad = instance.clone();
    bad.output[0] ^= 1;
    assert!(
        verify(&vk, &bad, &proof_blob).is_err(),
        "tampered output must reject"
    );
    // Wrong input rejects (the input is part of the statement).
    let mut bad = instance.clone();
    bad.input = vec![1];
    assert!(
        verify(&vk, &bad, &proof_blob).is_err(),
        "tampered input must reject"
    );
    // A flipped proof byte rejects.
    let mut bad_proof = proof_blob.clone();
    let n = bad_proof.len();
    bad_proof[n - 1] ^= 1;
    assert!(
        verify(&vk, &instance, &bad_proof).is_err(),
        "tampered proof must reject"
    );

    // Proving a different ELF against this vk is a clean error.
    let other = make_elf(&halt());
    assert!(matches!(
        prove(&vk, &other, b""),
        Err(SdkError::ProgramMismatch)
    ));
    assert!(matches!(
        execute(&vk, &other, b""),
        Err(SdkError::ProgramMismatch)
    ));
}

#[test]
fn execute_traced_reports_padded_t() {
    let elf = make_elf(&fib_program());
    let vk = keygen_from_elf(&elf, &test_params()).expect("keygen");
    let (output, exit_code, t) = execute_traced(&vk, &elf, b"").expect("execute_traced");
    assert_eq!(exit_code, 0);
    assert_eq!(u64::from_le_bytes(output[..8].try_into().unwrap()), 13);
    assert_eq!(t, 64);
    let (instance, _proof) = prove(&vk, &elf, b"").expect("prove");
    assert_eq!(t, instance.t);
    assert_eq!(output, instance.output);
}

#[test]
fn prove_with_max_t_refuses_above_t_and_proves_at_cap() {
    let elf = make_elf(&fib_program());
    let vk = keygen_from_elf(&elf, &test_params()).expect("keygen");
    assert!(matches!(
        prove_with_max_t(&vk, &elf, b"", 63),
        Err(SdkError::CostCap { t: 64, max_t: 63 })
    ));
    let (instance, proof_blob) =
        prove_with_max_t(&vk, &elf, b"", 64).expect("cap at actual T proves");
    assert_eq!(instance.t, 64);
    verify(&vk, &instance, &proof_blob).expect("verify accepts");
}

#[test]
fn malformed_inputs_are_errors_not_panics() {
    assert!(keygen_from_elf(b"not an elf", &test_params()).is_err());
    assert!(keygen_from_elf(&[], &test_params()).is_err());
    assert!(verify_bytes(b"", b"", b"").is_err());
    assert!(verify_bytes(b"ZKSV", b"ZKSI", b"ZKSP").is_err());
    // A test profile with pcs_t = 0 is a key error, not a panic.
    let mut bad = test_params();
    bad.pcs_t = 0;
    let (code, entry) = program(&fib_program());
    assert!(keygen_from_code(&code, entry, &BTreeMap::new(), &bad).is_err());
}

#[test]
fn provable120_prove_verify() {
    let params = SdkParams::default().with_abi(ap());
    let (code, entry) = program(&fib_program());
    let vk = keygen_from_code(&code, entry, &BTreeMap::new(), &params).expect("keygen");
    let (instance, proof_blob) = prove_input(&vk, b"").expect("prove");
    verify(&vk, &instance, &proof_blob).expect("verify accepts");
}

#[test]
fn hash_profiles_sha384_and_sha3_256_prove_verify() {
    let (code, entry) = program(&fib_program());
    for hash_profile in [Hasher::Sha384, Hasher::Sha3_256] {
        let mut abi = ap();
        abi.hash_profile = hash_profile;
        let params = SdkParams::test_profile().with_abi(abi);
        let vk = keygen_from_code(&code, entry, &BTreeMap::new(), &params).expect("keygen");
        let (instance, proof_blob) = prove_input(&vk, b"").expect("prove");
        verify(&vk, &instance, &proof_blob).expect("verify accepts");
        verify_bytes(&encode_vk(&vk), &encode_instance(&instance), &proof_blob)
            .expect("verify_bytes accepts");
    }
}


#[test]
fn host_memory_pool_admission_uses_configured_ram_plus_scratch() {
    let dir = std::env::temp_dir().join(format!("zks-sdk-hostmem-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    zks_sdk::hostmem::init(zks_sdk::hostmem::MemoryConfig {
        ram_bytes: 1 << 30,
        scratch_bytes: 2 << 30,
        scratch_dir: dir.clone(),
    });
    // Defaults 1g + 2g admit the production A=24 T=2^20 batch estimate (2 GiB).
    zks_sdk::preflight_memory_pool(24, 1 << 20).expect("1g+2g admits T=2^20");
    // A 4 GiB estimate (T=2^22) exceeds the 3 GiB default pool: clean refusal.
    let err = zks_sdk::preflight_memory_pool(24, 1 << 22).unwrap_err();
    match err {
        SdkError::Resource(msg) => {
            assert!(msg.contains("out-of-model host failure"), "{msg}");
            assert!(msg.contains("host memory pool too small"), "{msg}");
            assert!(msg.contains("no proof and no receipt produced"), "{msg}");
        }
        other => panic!("expected Resource refusal, got {other:?}"),
    }
    let _ = std::fs::remove_dir_all(&dir);
}

struct F49Rng(u64);
impl F49Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() as usize) % n
    }
    fn byte(&mut self) -> u8 {
        self.next() as u8
    }
}

#[test]
fn f49_sdk_malformed_prover_inputs_are_errors_not_panics() {
    use zks_sdk::{PublicInstance, verify_bytes};
    let elf = make_elf(&fib_program());
    let vk = keygen_from_elf(&elf, &test_params()).expect("keygen");
    let (instance, proof) = prove(&vk, &elf, b"").expect("prove");
    let vk_blob = encode_vk(&vk);
    let inst_blob = encode_instance(&PublicInstance {
        t: instance.t,
        input: instance.input.clone(),
        output: instance.output.clone(),
        exit_code: instance.exit_code,
    });
    let vk_blob_for_verify = encode_vk(&vk);
    assert!(verify_bytes(&vk_blob_for_verify, &inst_blob, &proof).is_ok());

    // ELF truncations and header corruptions reject deterministically at the
    // SDK boundary (no panic, no proof/receipt).
    let mut rng = F49Rng(0xF49B_1001);
    for len in [0usize, 1, 4, 15, 63, 64, 100, 119, elf.len() - 1] {
        let cut = &elf[..len.min(elf.len())];
        assert!(keygen_from_elf(cut, &test_params()).is_err(), "truncated ELF keygen {len}");
        assert!(execute(&vk, cut, b"").is_err(), "truncated ELF execute {len}");
        assert!(prove(&vk, cut, b"").is_err(), "truncated ELF prove {len}");
    }
    // Trailing bytes after ELF segment data are ignored by the loader (spec
    // §14.2); ensure that path remains panic-free and does not alter the image.
    let mut extra_elf = elf.clone();
    extra_elf.extend_from_slice(b"trailing");
    let _ = keygen_from_elf(&extra_elf, &test_params());

    // Random garbage buffers into ELF/key/proof entry points: deterministic
    // errors (display + category stable on retry), never a panic.
    for trial in 0..40 {
        let len = rng.below(512);
        let mut buf: Vec<u8> = (0..len).map(|_| rng.byte()).collect();
        if trial % 2 == 0 {
            buf.extend_from_slice(&vk_blob);
        }
        let e1 = keygen_from_elf(&buf, &test_params()).unwrap_err().to_string();
        let e2 = keygen_from_elf(&buf, &test_params()).unwrap_err().to_string();
        assert_eq!(e1, e2, "nondeterministic keygen error trial {trial}");
        let _ = execute(&vk, &buf, b"");
        let _ = prove(&vk, &buf, b"");
        let _ = verify_bytes(&buf, &inst_blob, &proof);
        assert!(verify_bytes(&vk_blob, &buf, &proof).is_err());
        assert!(verify_bytes(&vk_blob, &inst_blob, &buf).is_err());
    }

    // Valid vk/instance/proof blob truncations, extensions, length overflows
    // and bit flips reject cleanly.
    for len in [0usize, 1, 4, 5, vk_blob.len() - 1] {
        assert!(verify_bytes(&vk_blob[..len], &inst_blob, &proof).is_err());
    }
    let mut vk_extra = vk_blob.clone();
    vk_extra.extend_from_slice(b"x");
    assert!(verify_bytes(&vk_extra, &inst_blob, &proof).is_err());
    for len in [0usize, 1, 4, 5, 12, 13, inst_blob.len() - 1] {
        assert!(verify_bytes(&vk_blob, &inst_blob[..len.min(inst_blob.len())], &proof).is_err());
    }
    let mut inst_extra = inst_blob.clone();
    inst_extra.push(0);
    assert!(verify_bytes(&vk_blob, &inst_extra, &proof).is_err());
    for off in [13usize, 13 + 8 + instance.input.len()] {
        if off + 8 <= inst_blob.len() {
            let mut b = inst_blob.clone();
            b[off..off + 8].copy_from_slice(&u64::MAX.to_le_bytes());
            assert!(verify_bytes(&vk_blob, &b, &proof).is_err());
        }
    }
    for len in [0usize, 1, 4, 5, 6, 91, proof.len() - 1] {
        assert!(verify_bytes(&vk_blob, &inst_blob, &proof[..len.min(proof.len())]).is_err());
    }
    let mut proof_extra = proof.clone();
    proof_extra.extend_from_slice(&[0u8; 8]);
    assert!(verify_bytes(&vk_blob, &inst_blob, &proof_extra).is_err());

    // Seeded bit flips across vk/instance/proof: deterministic reject; no panic.
    for trial in 0..24 {
        let mut vk_m = vk_blob.clone();
        let p = rng.below(vk_m.len());
        vk_m[p] ^= 1 << rng.below(8);
        assert!(verify_bytes(&vk_m, &inst_blob, &proof).is_err(), "vk flip trial {trial}");

        let mut inst_m = inst_blob.clone();
        let p = rng.below(inst_m.len());
        inst_m[p] ^= 1 << rng.below(8);
        assert!(verify_bytes(&vk_blob, &inst_m, &proof).is_err(), "instance flip trial {trial}");

        let mut proof_m = proof.clone();
        let p = rng.below(proof_m.len());
        proof_m[p] ^= 1 << rng.below(8);
        assert!(verify_bytes(&vk_blob, &inst_blob, &proof_m).is_err(), "proof flip trial {trial}");
    }
}
