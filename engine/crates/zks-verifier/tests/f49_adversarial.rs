//! F-49b adversarial verifier/prover input tests: deterministic seeded fuzz,
//! mutation and boundary checks, panic-free guarantees. No verifier semantics
//! are weakened; valid proofs/receipts still accept.

mod common;

use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};

use common::*;
use zks_elf::Params;
use zks_field::K;
use zks_format::{
    PcsMode, PcsProfile, Proof, PublicInstance, decode_instance, decode_proof, decode_vk,
    encode_instance, encode_proof, encode_vk,
};
use zks_prover::{Derived, keygen, prove_instance};
use zks_transcript::Hasher;
use zks_verifier::{verify, verify_bytes_strict, verify_strict};

struct Rng(u64);

impl Rng {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn range(&mut self, n: usize) -> usize {
        (self.next_u64() as usize) % n
    }
    fn byte(&mut self) -> u8 {
        self.next_u64() as u8
    }
    fn bytes(&mut self, len: usize) -> Vec<u8> {
        (0..len).map(|_| self.byte()).collect()
    }
}

fn ap() -> Params {
    Params {
        ram_log_words: 4,
        input_log_words: 1,
        output_log_words: 1,
        max_code_words: 256,
        hash_profile: Hasher::Sha256,
    }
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

fn fixture() -> (zks_format::VerifyingKey, PublicInstance, Proof) {
    let (code, entry) = program(&fib_program());
    let vk = keygen(
        code,
        entry,
        BTreeMap::new(),
        ap(),
        PcsMode::Ligerito,
        PcsProfile::Test,
        2,
        8,
    )
    .expect("keygen");
    let (inst, proof) = prove_instance(&vk, b"", None).expect("prove");
    (vk, inst, proof)
}

#[test]
fn f49_verifier_proof_bytes_mutations_and_boundaries_are_deterministic_rejects() {
    let (vk, inst, proof) = fixture();
    let valid = encode_proof(&vk, &proof);
    let derived = Derived::new(&vk);
    let di = derived.instance(inst.t).unwrap();
    let shape = derived.proof_shape(&di);
    assert!(verify(&vk, &inst, valid.as_slice().into()));
    assert!(verify_strict(&vk, &inst, &proof).is_ok());
    assert!(verify_bytes_strict(&vk, &inst, &valid).is_ok());

    let mut rng = Rng(0xF49B_0001);

    // Dense truncations/oversized extensions at boundaries never panic and always reject.
    let mut lens = vec![0, 1, 4, 5, 6, 7, 63, 64, 91, 92, 93, valid.len() - 1, valid.len()];
    for _ in 0..16 {
        lens.push(rng.range(valid.len().max(1)));
    }
    for len in lens {
        if len == valid.len() {
            continue;
        }
        let mut b = valid.clone();
        b.truncate(len);
        let r = catch_unwind(AssertUnwindSafe(|| decode_proof(&vk, &b, inst.t, &shape)));
        assert!(r.expect("truncated proof decode must not panic").is_err(), "truncated proof accepted at len {len}");
    }
    for len in [0usize, 7, 91, 93, valid.len() - 1] {
        let mut b = valid.clone();
        b.truncate(len);
        let r = catch_unwind(AssertUnwindSafe(|| {
            (verify(&vk, &inst, b.as_slice().into()), verify_bytes_strict(&vk, &inst, &b).is_ok())
        }))
        .expect("truncated proof verify must not panic");
        assert!(!r.0 && !r.1, "truncated proof verify accepted at len {len}");
    }
    for extra in [1usize, 2, 8, 64, 4096] {
        let mut b = valid.clone();
        b.extend(std::iter::repeat_n(0u8, extra));
        assert!(decode_proof(&vk, &b, inst.t, &shape).is_err(), "oversized proof decoded +{extra}");
    }
    let mut extra = valid.clone();
    extra.extend_from_slice(&[0u8; 8]);
    assert!(!verify(&vk, &inst, extra.as_slice().into()), "oversized proof accepted");
    assert!(verify_bytes_strict(&vk, &inst, &extra).is_err());

    // Every proof header log_t byte value is handled without panic by the
    // decoder; a small boundary set exercises the full verifier and
    // verify/strict agreement. Only the original log_t can be accepted.
    let orig_log_t = valid[5];
    for lt in 0u8..=255 {
        let mut b = valid.clone();
        b[5] = lt;
        let r = catch_unwind(AssertUnwindSafe(|| decode_proof(&vk, &b, inst.t, &shape)));
        let decoded = r.expect("log_t decode must not panic");
        if lt != orig_log_t {
            assert!(decoded.is_err(), "decoded mutated log_t={lt}");
        }
    }
    for lt in [0u8, 5, 7, 40] {
        if lt == orig_log_t {
            continue;
        }
        let mut b = valid.clone();
        b[5] = lt;
        let r = catch_unwind(AssertUnwindSafe(|| {
            (verify(&vk, &inst, b.as_slice().into()), verify_bytes_strict(&vk, &inst, &b).is_ok())
        }))
        .expect("log_t boundary verify must not panic");
        assert!(!r.0 && !r.1, "mutated log_t={lt} accepted");
    }

    // Valid-proof bit flips/corruptions: deterministic reject and
    // verify/verify_bytes_strict agreement across bounded seeded trials.
    for trial in 0..10 {
        let mut b = valid.clone();
        if trial % 2 == 0 {
            let pos = rng.range(b.len());
            b[pos] ^= 1u8 << (rng.range(8) as u32);
        } else {
            let flips = 2 + rng.range(4);
            for _ in 0..flips {
                let pos = rng.range(b.len());
                b[pos] ^= 1u8 << (rng.range(8) as u32);
            }
        }
        let ok = verify(&vk, &inst, b.as_slice().into());
        let strict = verify_bytes_strict(&vk, &inst, &b).is_ok();
        assert_eq!(ok, strict, "verify/strict mismatch on trial {trial}");
        assert!(!ok, "mutated proof accepted on trial {trial}");
    }

    // Random garbage blobs: decoder rejects without panic; bounded verifier
    // subset rejects too.
    for i in 0..120 {
        let len = rng.range(512);
        let garbage = rng.bytes(len);
        let r = catch_unwind(AssertUnwindSafe(|| decode_proof(&vk, &garbage, inst.t, &shape)));
        assert!(r.expect("garbage decode panicked").is_err());
        if i < 6 {
            assert!(!verify(&vk, &inst, garbage.as_slice().into()));
            assert!(verify_bytes_strict(&vk, &inst, &garbage).is_err());
        }
    }
}

#[test]
fn f49_verifier_in_memory_malformed_proofs_never_panic_in_strict_or_bool_apis() {
    let (vk, inst, base) = fixture();
    let cases: Vec<(&str, Box<dyn Fn(&mut Proof)>)> = vec![
        ("empty_root", Box::new(|p| p.root.clear())),
        ("short_root", Box::new(|p| p.root.truncate(1))),
        ("bad_log_t", Box::new(|p| p.log_t = 255)),
        ("outer_msgs_empty", Box::new(|p| p.spartan.outer_msgs[0].clear())),
        ("outer_finals_short", Box::new(|p| p.spartan.outer_finals[0].truncate(1))),
        ("inner_rounds_empty", Box::new(|p| p.spartan.inner.round_msgs.clear())),
        ("seg_vals_empty", Box::new(|p| p.spartan.seg_vals.clear())),
        ("xs_proof_none", Box::new(|p| p.spartan.xs_proof = None)),
        ("xs_vals_empty", Box::new(|p| p.spartan.xs_vals = Some(Vec::new()))),
        ("reg_bits_empty", Box::new(|p| p.reg_bits.clear())),
        ("reg_rw_evals_empty", Box::new(|p| p.reg.rw_evals.clear())),
        ("reg_val_evals_empty", Box::new(|p| p.reg.val_evals.clear())),
        ("reg_onehot_empty", Box::new(|p| p.reg.onehot.evals.clear())),
        ("ram_bits_empty", Box::new(|p| p.ram_bits.clear())),
        ("ram_fin_none", Box::new(|p| p.ram.fin = None)),
        ("ram_fin_evals_empty", Box::new(|p| p.ram.fin_evals = Some(Vec::new()))),
        ("ram_onehot_short", Box::new(|p| p.ram.onehot.evals[0].clear())),
        ("shift_evals_empty", Box::new(|p| p.shift.evals.clear())),
        ("store_evals_empty", Box::new(|p| p.store.evals.clear())),
        ("shout_ra_evals_empty", Box::new(|p| p.shout.ra_evals.clear())),
        ("shout_onehot_empty", Box::new(|p| p.shout.onehot.evals.clear())),
        ("mosaic_sumcheck_empty", Box::new(|p| p.mosaic.sumcheck.round_msgs.clear())),
        ("pcs_rs_s_empty", Box::new(|p| {
            if let zks_format::PcsProof::Ligerito(rs, _) = &mut p.pcs_proof {
                rs.s.clear();
            }
        })),
        ("pcs_lp_final_empty", Box::new(|p| {
            if let zks_format::PcsProof::Ligerito(_, lp) = &mut p.pcs_proof {
                lp.final_poly.clear();
            }
        })),
        ("pcs_lp_roots_extra", Box::new(|p| {
            if let zks_format::PcsProof::Ligerito(_, lp) = &mut p.pcs_proof {
                lp.roots.push(vec![0u8; 32]);
            }
        })),
        ("pcs_lp_sumchecks_empty", Box::new(|p| {
            if let zks_format::PcsProof::Ligerito(_, lp) = &mut p.pcs_proof {
                lp.sumchecks.clear();
            }
        })),
        ("pcs_lp_openings_empty", Box::new(|p| {
            if let zks_format::PcsProof::Ligerito(_, lp) = &mut p.pcs_proof {
                lp.openings.clear();
            }
        })),
        ("pcs_variant_mismatch", Box::new(|p| {
            p.pcs_proof = zks_format::PcsProof::Transparent(vec![false; 8]);
        })),
        ("reg_field_perturbed", Box::new(|p| p.reg.val_evals[0] += K::ONE)),
        ("ram_addr_bits_perturbed", Box::new(|p| p.ram_bits[0] += K::ONE)),
        ("mosaic_vg_perturbed", Box::new(|p| p.mosaic.v_g += K::ONE)),
        ("spartan_vw_perturbed", Box::new(|p| p.spartan.v_w += K::ONE)),
    ];
    for (name, mutate) in cases {
        let mut p = base.clone();
        mutate(&mut p);
        let r = catch_unwind(AssertUnwindSafe(|| {
            (
                verify(&vk, &inst, (&p).into()),
                verify_strict(&vk, &inst, &p),
            )
        }));
        let (ok, strict) = r.unwrap_or_else(|_| panic!("panic on malformed in-memory proof case {name}"));
        assert!(!ok, "malformed case {name} accepted by verify");
        assert!(strict.is_err(), "malformed case {name} accepted by verify_strict");
    }
}

#[test]
fn f49_verifier_vk_instance_elf_parser_mutations_never_panic() {
    let (vk, inst, _proof) = fixture();
    let valid_vk = encode_vk(&vk);
    let valid_inst = encode_instance(&inst);
    let elf = make_elf(&fib_program());
    let mut rng = Rng(0xF49B_0002);

    // Random bounded blobs into all byte decoders/loaders.
    for _ in 0..120 {
        let len = rng.range(1024);
        let buf = rng.bytes(len);
        let r = catch_unwind(AssertUnwindSafe(|| {
            let _ = decode_vk(&buf);
            let _ = decode_instance(&buf);
            let _ = zks_elf::load(&buf, &ap());
        }));
        assert!(r.is_ok(), "byte decoder panicked on random input len {len}");
    }

    // Truncated and extended valid encodings reject cleanly.
    for len in (0..valid_vk.len()).step_by((valid_vk.len() / 37).max(1)) {
        assert!(decode_vk(&valid_vk[..len]).is_err(), "truncated vk {len} accepted");
    }
    let mut extra_vk = valid_vk.clone();
    extra_vk.extend_from_slice(b"junk");
    assert!(decode_vk(&extra_vk).is_err());

    for len in (0..valid_inst.len()).step_by((valid_inst.len() / 13).max(1)) {
        assert!(decode_instance(&valid_inst[..len]).is_err(), "truncated instance {len} accepted");
    }
    let mut long_inst = valid_inst.clone();
    long_inst.extend_from_slice(&[0; 8]);
    assert!(decode_instance(&long_inst).is_err());

    // Instance length-field boundary values: u64::MAX / huge lengths reject
    // without allocation panic. Header is magic4+ver1+t8 = 13 bytes.
    for off in [13usize, 21] {
        let mut m = valid_inst.clone();
        m[off..off + 8].copy_from_slice(&u64::MAX.to_le_bytes());
        assert!(decode_instance(&m).is_err());
    }

    // Mutated valid vk/ELF: any decode success yields a different digest or
    // is rejected; no panic. Random mutations target bytes across the blob.
    for _ in 0..60 {
        let mut m = valid_vk.clone();
        let pos = rng.range(m.len());
        m[pos] ^= 1 << rng.range(8);
        let r = catch_unwind(AssertUnwindSafe(|| decode_vk(&m)));
        match r {
            Ok(Ok(vk2)) => assert_ne!(vk2.digest(), vk.digest(), "vk mutation kept digest"),
            Ok(Err(_)) => {}
            Err(_) => panic!("decode_vk panicked on mutation at {pos}"),
        }
    }
    for _ in 0..60 {
        let mut e = elf.clone();
        let pos = rng.range(e.len());
        e[pos] ^= 1 << rng.range(8);
        let r = catch_unwind(AssertUnwindSafe(|| zks_elf::load(&e, &ap())));
        assert!(r.is_ok(), "zks_elf::load panicked on mutation at {pos}");
    }
}
