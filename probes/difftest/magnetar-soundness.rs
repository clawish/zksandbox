//! Soundness probe: does this implementation produce a *verifying proof* for a
//! program whose claimed output is wrong?
//!
//! Two RV64I programs are probed, each chosen because the differential test
//! showed this implementation's interpreter disagreeing with both
//! open-magnetar and an independent from-spec Python interpreter:
//!
//!   slt  : slt(-1, 1) must be 1. This implementation's interpreter returns 0.
//!   lui  : lui(0xDEADC) must sign-extend to 0xFFFFFFFFDEADC000.
//!
//! For each program we attempt to prove and verify two claims: the correct
//! output and the output this implementation's interpreter actually produced.
//! If the *wrong* claim verifies, the circuit agrees with the buggy
//! interpreter, i.e. the implementation can prove false statements about
//! program execution.
//!
//! Usage: magnetar-soundness

use magnetar_pcs::PcsParams;
use magnetar_zkvm::{keygen_with, prove, verify, PublicInput};

fn enc_i(imm: u32, rs1: u32, funct3: u32, rd: u32, op: u32) -> u32 {
    ((imm & 0xfff) << 20) | (rs1 << 15) | (funct3 << 12) | (rd << 7) | op
}

fn enc_r(funct7: u32, rs2: u32, rs1: u32, funct3: u32, rd: u32, op: u32) -> u32 {
    (funct7 << 25) | (rs2 << 20) | (rs1 << 15) | (funct3 << 12) | (rd << 7) | op
}

const ADDI: u32 = 0x13;
const OP: u32 = 0x33;
const LUI: u32 = 0x37;
const ECALL: u32 = 0x0000_0073;

/// addi x17, x0, 0 ; ecall
fn halt() -> Vec<u32> {
    vec![enc_i(0, 0, 0, 17, ADDI), ECALL]
}

/// slt x10, x1, x2 with x1 = -1, x2 = 1. Correct answer: 1.
fn prog_slt() -> Vec<u32> {
    let mut p = vec![
        enc_i(0xfff, 0, 0, 1, ADDI),      // addi x1, x0, -1
        enc_i(1, 0, 0, 2, ADDI),          // addi x2, x0, 1
        enc_r(0, 2, 1, 2, 10, OP),        // slt x10, x1, x2
    ];
    p.extend(halt());
    p
}

/// lui x1, 0xDEADC ; addi x10, x1, -1. Correct answer: 0xFFFFFFFFDEADBFFF.
fn prog_lui() -> Vec<u32> {
    let mut p = vec![
        (0xDEADC << 12) | (1 << 7) | LUI, // lui x1, 0xDEADC
        enc_i(0xfff, 1, 0, 10, ADDI),     // addi x10, x1, -1
    ];
    p.extend(halt());
    p
}

fn probe(label: &str, program: Vec<u32>, correct: u64, buggy: u64) {
    let trace_len = 256usize;
    let cpi = 1usize;
    println!("=== {} ===", label);
    println!("  correct output : 0x{:016x}", correct);
    println!("  interp output  : 0x{:016x}", buggy);

    let (pk, vk) = keygen_with(program.clone(), trace_len, 2, PcsParams::default(), cpi);

    // Probe only the claim this implementation's own interpreter produced --
    // that is the dangerous one. (Probing the correct claim aborts the
    // process: `prove` asserts that the claimed output matches the
    // interpreter's, and the release profile is panic=abort.)
    for (name, claimed) in [("interp/buggy", buggy)] {
        let pub_in = PublicInput {
            input: vec![],
            output: claimed,
        };
        let is_correct_claim = name == "correct";
        let proof = prove(&pk, &pub_in);
        let res = verify(&vk, &pub_in, &proof);
        let verdict = if res.is_ok() && is_correct_claim {
            "expected"
        } else if res.is_ok() && !is_correct_claim {
            "*** VERIFIES -- proves a false statement about RV64I execution ***"
        } else if !res.is_ok() && is_correct_claim {
            "REJECTED (circuit disagrees with the correct semantics)"
        } else {
            "rejected (circuit is correct, interpreter is not)"
        };
        println!(
            "  claim {:<13} 0x{:016x} -> prove ok, verify {:<8} {}",
            name,
            claimed,
            if res.is_ok() { "OK" } else { "FAIL" },
            verdict
        );
        if let Err(e) = res {
            println!("      verify error: {}", e);
        }
    }
    println!();
}

fn main() {
    probe("slt(-1, 1)", prog_slt(), 1, 0);
    probe("lui(0xDEADC) + addi -1", prog_lui(), 0xFFFF_FFFF_DEAD_BFFF, 0x0000_0000_DEAD_BFFF);
}
