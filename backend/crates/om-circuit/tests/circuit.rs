//! Port of `reference/tests/test_isa_cpu.py::TestCircuit` (spec 10):
//! segment layout, honest witnesses satisfying both relations on
//! programs covering ALU / loads / stores / shifts / branches / jumps /
//! HALT+padding, and rejection of corrupted witness bits per segment
//! class, wrong publics, ROM tampering, a non-halted trace end, and
//! JALR at every slot alignment.

mod common;

use std::collections::{BTreeMap, BTreeSet};

use common::*;
use om_circuit::circuit::{
    Cols, ST_EX, ST_HALT, ST_JF, ST_UPC, check, fl_pos, flag_pos, layout, num_w_cols,
    public_inputs, stats, violations, witness,
};
use om_circuit::{Params, PublicInputs};
use om_isa::bytecode::{Program, TraceRecord, VMResult, VirtualMachine, expand};

const A: u32 = 8;
const PAR: Params = Params {
    ram_log_words: A,
    log_cycles: 6,
};

fn with_halt(mut instrs: Vec<u32>) -> Vec<u32> {
    instrs.extend(halt());
    instrs
}

/// Python `make_trace`.
fn make_trace(instrs: &[u32]) -> (Program, VMResult) {
    let (code, entry) = program(instrs);
    let p = expand(&code, entry);
    let vm = VirtualMachine::new(p.clone(), &BTreeMap::new(), A)
        .run_padded_with_min(100_000, 64)
        .expect("vm");
    (p, vm)
}

/// Python `TestCircuit.prog_mix`.
fn prog_mix() -> Vec<u32> {
    let mut v = prologue_ram_base(1);
    v.extend(li32(2, 0x89AB_CDEF));
    v.extend(li32(3, 5));
    v.extend([
        sd(2, 1, 0),
        lb(4, 1, 3),
        lhu(5, 1, 2),
        lw(6, 1, 0),
        sb(3, 1, 9),
        sh(2, 1, 10),
        sw(2, 1, 12),
        sll(7, 2, 3),
        srlw(8, 2, 3),
        sraw(9, 2, 3),
        srai(11, 2, 4),
        sub(12, 3, 2),
        slt(13, 2, 3),
        sltu(14, 3, 2),
        subw(15, 3, 2),
        xor(16, 2, 3),
        or_(17, 2, 3),
        and_(18, 2, 3),
        beq(3, 3, 8),
        addi(31, 0, 1),
        bltu(3, 2, 8),
        addi(31, 0, 2),
        auipc(19, 0),
        jalr(20, 19, 12),
        addi(31, 0, 3),
        addi(10, 6, 0),
    ]);
    with_halt(v)
}

fn honest() -> (Program, VMResult, Vec<Vec<bool>>, PublicInputs) {
    let (p, vm) = make_trace(&prog_mix());
    let w = witness(&vm.trace, &PAR, None);
    let pub_ = public_inputs(&p, vm.exit_code);
    (p, vm, w, pub_)
}

#[test]
fn layout_aligned_disjoint() {
    let segs = layout(&PAR);
    assert_eq!(segs.len(), 41);
    let mut spans: Vec<(usize, usize)> = segs
        .iter()
        .map(|s| (s.offset, s.offset + (1 << s.log_size)))
        .collect();
    spans.sort();
    for w in spans.windows(2) {
        assert!(w[0].1 <= w[1].0, "segments overlap: {w:?}");
    }
    for s in &segs {
        assert_eq!(s.offset % (1 << s.log_size), 0, "{}", s.name);
    }
    assert!(spans.last().unwrap().1 <= num_w_cols(&PAR));
    let owners: BTreeSet<&str> = segs.iter().map(|s| s.owner.as_str()).collect();
    for want in [
        "mosaic",
        "twist-reg",
        "twist-ram",
        "shout-bytecode",
        "router-shift",
    ] {
        assert!(owners.contains(want), "owner {want} missing");
    }
}

#[test]
fn honest_accepted() {
    let (p, _vm, w, pub_) = honest();
    assert_eq!(violations(&w, &pub_, &PAR, Some(&p)), Vec::<String>::new());
    assert!(check(&w, &pub_, &PAR, Some(&p)));
}

#[test]
fn other_programs_accepted() {
    let progs: Vec<Vec<u32>> = vec![
        with_halt(vec![addi(10, 0, 9)]),
        with_halt(vec![
            addi(5, 0, 0),
            addi(6, 0, 1),
            addi(7, 0, 6),
            add(28, 5, 6),
            addi(5, 6, 0),
            addi(6, 28, 0),
            addi(7, 7, -1),
            bne(7, 0, -16),
            addi(10, 5, 0),
        ]),
    ];
    for prog in &progs {
        let (p, vm) = make_trace(prog);
        let w = witness(&vm.trace, &PAR, None);
        assert!(check(&w, &public_inputs(&p, vm.exit_code), &PAR, Some(&p)));
    }
}

#[test]
fn rejects_wrong_public() {
    let (p, _vm, w, pub_) = honest();
    assert!(!check(
        &w,
        &PublicInputs {
            exit_code: pub_.exit_code ^ 1,
            ..pub_
        },
        &PAR,
        Some(&p)
    ));
    assert!(!check(
        &w,
        &PublicInputs {
            entry_upc: pub_.entry_upc + 1,
            ..pub_
        },
        &PAR,
        Some(&p)
    ));
}

fn find(trace: &[TraceRecord], pred: impl Fn(&TraceRecord) -> bool) -> usize {
    trace.iter().position(pred).expect("no such cycle")
}

#[test]
fn rejects_corruptions() {
    let (p, vm, w, pub_) = honest();
    let cc = Cols::new(&PAR);
    let n = PAR.cycles();
    let tr = &vm.trace;
    let cyc: BTreeMap<&str, usize> = BTreeMap::from([
        (
            "add",
            find(tr, |r| r.rom.c_add && !r.rom.sh_imm && r.rom.bsel == 0),
        ),
        ("load", find(tr, |r| r.rom.ln != 0 && r.rom.fill != 0)),
        ("store", find(tr, |r| r.rom.st_w != 0 && r.rom.st_w != 8)),
        ("shift", find(tr, |r| r.rom.q_lo != 0 && r.rom.bsel != 0)),
        ("branch", find(tr, |r| r.rom.br)),
        ("jalr", find(tr, |r| r.rom.jalr)),
        ("slt", find(tr, |r| r.rom.g_slt)),
        ("or", find(tr, |r| r.rom.g && r.rom.e)),
    ]);
    let fl = |name: &str| fl_pos(name).unwrap();
    // (field, bit, cycle key)
    let tests: Vec<(&str, usize, &str)> = vec![
        ("cin", 5, "add"),
        ("T0", 3, "add"),
        ("rdv", 0, "add"),
        ("v1", 10, "add"),
        ("Bop", 20, "add"),
        ("AND", 2, "or"),
        ("T2", 7, "or"),
        ("x3", 3, "load"),
        ("m", 1, "load"),
        ("L", 40, "load"),
        ("rw", 5, "load"),
        ("fl", fl("tb"), "load"),
        ("stc", 70, "store"),
        ("stc", 3, "store"),
        ("ridx", 0, "store"),
        ("off", 1, "store"),
        ("Gs", 4, "shift"),
        ("fl", fl("cond"), "shift"),
        ("shsrc", 9, "shift"),
        ("Y", 12, "shift"),
        ("fl", fl("take"), "branch"),
        ("nw", 40, "branch"),
        ("dynu", 3, "jalr"),
        ("fl", fl("rdslt"), "slt"),
        ("fl", fl("cout"), "slt"),
        ("upc", 1, "add"), // micro-PC chain
        ("Dw", 0, "add"),
    ];
    // State-segment corruptions (X1/X2/X3 and the S_in/S_out ties).
    for (name, bit) in [
        ("S_in", ST_UPC + 2),
        ("S_out", ST_UPC + 1),
        ("S_out", ST_HALT),
        ("S_in", ST_EX + 3),
        ("S_out", ST_JF),
    ] {
        for j in [0, w.len() - 1] {
            let mut w2 = w.clone();
            let col = cc.c(name, bit, 0);
            w2[j][col] = !w2[j][col];
            assert!(
                !violations(&w2, &pub_, &PAR, Some(&p)).is_empty(),
                "({name}, {bit}, {j}) not rejected"
            );
        }
    }
    let mut kinds = BTreeSet::new();
    for (field, bit, key) in tests {
        let k = cyc[key];
        let (j, t) = (k / n, k % n);
        let col = cc.c(field, bit, t);
        let mut w2 = w.clone();
        w2[j][col] = !w2[j][col];
        let v = violations(&w2, &pub_, &PAR, Some(&p));
        assert!(!v.is_empty(), "({field}, {bit}, {key}) not rejected");
        kinds.insert(field);
    }
    assert!(kinds.len() >= 10);
}

#[test]
fn rejects_rom_tamper_and_trap() {
    let (p, _vm, w, pub_) = honest();
    let cc = Cols::new(&PAR);
    // A decoded field that disagrees with ROM[upc].
    let mut w2 = w.clone();
    let col = cc.c("imm", 0, 0);
    w2[0][col] = !w2[0][col];
    assert!(!check(&w2, &pub_, &PAR, Some(&p)));
    // The trap flag set in the witness is rejected by the relation itself.
    let mut w3 = w.clone();
    let col = cc.c("rf", flag_pos("trap").unwrap(), 0);
    w3[0][col] = !w3[0][col];
    assert!(!violations(&w3, &pub_, &PAR, None).is_empty());
}

#[test]
fn not_halted_at_end_rejected() {
    let mut prog = vec![addi(5, 0, 1); 6];
    prog.push(addi(10, 0, 1));
    let (p, vm) = make_trace(&with_halt(prog));
    let mut tr = vm.trace[..64].to_vec();
    tr[63] = vm.trace[0].clone();
    assert!(!tr.last().unwrap().rom.halted);
    let w = witness(&tr, &PAR, None);
    assert!(!check(&w, &public_inputs(&p, vm.exit_code), &PAR, Some(&p)));
}

#[test]
fn jalr_at_every_slot_alignment() {
    for pad in 0..4 {
        let mut prog = vec![fence(); pad];
        prog.extend([auipc(5, 0), jalr(1, 5, 13), addi(10, 0, 7), addi(10, 0, 5)]);
        let (p, vm) = make_trace(&with_halt(prog));
        let w = witness(&vm.trace, &PAR, None);
        let pub_ = public_inputs(&p, vm.exit_code);
        assert_eq!(vm.exit_code, 5);
        assert!(check(&w, &pub_, &PAR, Some(&p)), "pad {pad}");
        // A prover that jumps to a different row for the dynamic target
        // is rejected.
        let k = find(&vm.trace, |r| r.rom.jalr);
        let cc = Cols::new(&PAR);
        let (j, t) = (k / PAR.cycles(), k % PAR.cycles());
        let mut w2 = w.clone();
        let col = cc.c("dynu", 2, t);
        w2[j][col] = !w2[j][col];
        assert!(!check(&w2, &pub_, &PAR, Some(&p)), "pad {pad}");
    }
}

#[test]
fn relations_agree_with_checker() {
    // The keygen conversion: rho = 15, nu = 18 (production c=6), and the
    // om-spartan SIMD checker (n_x = 0) accepts exactly what `check` accepts.
    let (_p, _vm, w, _pub) = honest();
    let (s1, s2) = om_circuit::relations(&PAR);
    assert_eq!((s1.rho, s1.nu), (15, 18));
    assert_eq!((s2.rho, s2.nu), (15, 18));
    let x: Vec<Vec<om_field::K>> = vec![Vec::new(); w.len()];
    assert!(om_spartan::simd_satisfied(&[s1, s2], &w, &x));
}

#[test]
fn stats_counts() {
    let s = stats(&PAR);
    assert_eq!(s.direct_bits_per_cycle, 1228);
    assert_eq!(s.virtual_bits_per_cycle, 812);
    assert_eq!(s.nw, 131_072);
    assert_eq!(s.cycles_per_instance, 64);
}

#[test]
fn c6_layout_arithmetic() {
    use om_circuit::circuit::{FIELDS, Params, num_w_cols, stats};
    assert_eq!(Params::default().log_cycles, 6);
    assert_eq!(FIELDS.len(), 41);
    assert!(!FIELDS.iter().any(|f| f.name.starts_with("pw_x")), "probe field leaked into default");
    let par = Params { ram_log_words: A, log_cycles: 6 };
    let st = stats(&par);
    let pw: usize = FIELDS.iter().filter(|f| f.name.starts_with("pw")).map(|f| f.width).sum();
    let ordinary = st.direct_bits_per_cycle + st.virtual_bits_per_cycle - pw;
    assert_eq!(pw, 120);
    assert_eq!(ordinary, 1_920);
    assert_eq!(st.direct_bits_per_cycle + st.virtual_bits_per_cycle, 2_040);
    assert_eq!(st.direct_bits_per_instance_state, 512);
    assert_eq!(st.cycles_per_instance, 64);
    assert_eq!(st.nw, 131_072);
    assert_eq!(num_w_cols(&par), 131_072);
    assert_eq!(st.used_bits, 131_072);
    assert_eq!(st.nw - st.used_bits, 0);
    assert_eq!((ordinary + pw) * 64 + 512, 131_072);
    assert_eq!(st.nw / st.cycles_per_instance, 2_048);
    assert_eq!(pw * 64, 7_680);
    assert_eq!(st.s1_rows_per_cycle, 399);
    assert_eq!(st.s2_rows_per_cycle, 30);
}


#[test]
fn rv64m_macro_witness_honest_and_corruption_rejected() {
    let mut prog = vec![
        addi(5, 0, 123),
        addi(6, 0, 7),
        mul(7, 5, 6),
        divu(8, 7, 6),
        remw(9, 7, 6),
        addi(10, 8, 0),
    ];
    prog.extend(halt());
    let (p, vm) = make_trace(&prog);
    assert_eq!(vm.exit_code, 123);
    let w = witness(&vm.trace, &PAR, None);
    let pub_ = public_inputs(&p, vm.exit_code);
    assert!(check(&w, &pub_, &PAR, Some(&p)), "honest RV64M trace rejected");
    let cc = Cols::new(&PAR);
    let n = PAR.cycles();
    let kp = find(&vm.trace, |r| r.rom.pmul8);
    let (j, t) = (kp / n, kp % n);
    for field in ["pw64", "pw32", "pw16", "pw8"] {
        let mut w2 = w.clone();
        let col = cc.c(field, 0, t);
        w2[j][col] = !w2[j][col];
        assert!(!check(&w2, &pub_, &PAR, Some(&p)), "{field} corruption accepted");
    }
    // Corrupt the product output bit of a pmul8 row.
    let mut w3 = w.clone();
    let col = cc.c("rdv", 0, t);
    w3[j][col] = !w3[j][col];
    assert!(!check(&w3, &pub_, &PAR, Some(&p)), "pmul8 rdv corruption accepted");
    // Corrupt an architectural result written by the DIVU tail.
    let kr = find(&vm.trace, |r| r.rom.rd == 8);
    let (jr, tr) = (kr / n, kr % n);
    let mut w5 = w.clone();
    let col5 = cc.c("rdv", 0, tr);
    w5[jr][col5] = !w5[jr][col5];
    assert!(!check(&w5, &pub_, &PAR, Some(&p)), "DIVU rdv corruption accepted");
}


#[test]
fn f264_round2_prototype_witness_counts() {
    // Column-reduction prototype matching the Dadda carry accounting used by
    // `mul8_net`; returns (partial product bits, full/half-adder carry bits,
    // total new pw bits).
    fn count(partials: &[usize], linear: &[usize], max_col: usize) -> (usize, usize, usize) {
        let mut cols = vec![0usize; max_col + 200];
        for (c, &n) in partials.iter().enumerate() { cols[c] += n; }
        for (c, &n) in linear.iter().enumerate() { cols[c] += n; }
        let mut carries = vec![0usize; max_col + 200];
        let mut adders = 0usize;
        for k in 0..cols.len() - 180 {
            let mut n = cols[k] + carries[k];
            while n >= 3 {
                adders += 1;
                n -= 2;
                carries[k + 1] += 1;
            }
            if n == 2 {
                adders += 1;
                carries[k + 1] += 1;
            }
        }
        let p: usize = partials.iter().sum();
        (p, adders, p + adders)
    }
    let partial = |m: usize, n: usize| -> Vec<usize> {
        let mut out = vec![0usize; m + n + 4];
        for i in 0..m {
            for j in 0..n {
                out[i + j] += 1;
            }
        }
        out
    };
    // Baseline gadgets.
    let (p8, c8, t8) = count(&partial(8, 8), &[0; 16], 40);
    assert_eq!((p8, c8, t8), (64, 56, 120));
    let (p4, c4, t4) = count(&partial(4, 4), &[0; 8], 30);
    assert_eq!((p4, c4, t4), (16, 12, 28));
    // Candidate 1: 8x8 product added to a 19-bit diagonal accumulator
    // (max diagonal sum 8*255^2 = 520200 < 2^19): 64 partial + 75 carry
    // witness bits = 139 > 120.
    let mut acc = vec![0usize; 32];
    for b in 0..19 { acc[b] += 1; }
    let (_p, c_acc, t_acc) = count(&partial(8, 8), &acc, 60);
    assert_eq!((c_acc, t_acc), (75, 139));
    // Candidate 3: four independent 4x4 products side-by-side fit (4*28=112),
    // but summing them for one output needs 124 > 120.
    let (_p4x4, _c4x4, t4x4) = count(&partial(4, 4), &[0; 8], 30);
    assert_eq!(4 * t4x4, 112);
    let mut four = vec![0usize; 40];
    for _ in 0..4 {
        for (k, &v) in partial(4, 4).iter().enumerate() { four[k] += v; }
    }
    let (_p, c_sum, t_sum) = count(&four, &[0; 16], 50);
    assert_eq!(t_sum, 124);
    println!("witness counts: 4x4={t4}, 4packed={}, 4summed={t_sum}, 8x8={t8}, 8x8+19acc={t_acc} (carries {c_acc}, {c8}, {_c4x4}, {c_sum})", 4*t4x4);
}

#[test]
fn mulpair_precompile_witness_honest_and_corruption_rejected() {
    let mut prog = vec![
        addi(10, 0, 7),
        addi(11, 0, -3),
        addi(17, 0, 9), // mulpair signed x signed
        ecall(),
        addi(17, 0, 0),
        addi(12, 0, 55),
    ];
    prog.extend(halt());
    let (p, vm) = make_trace(&prog);
    // 7 * -3 = -21: low = ...ffeb, signed-high = -1.
    assert_eq!(vm.regs[10], (-21i64) as u64);
    assert_eq!(vm.regs[11], u64::MAX);
    assert_eq!(vm.regs[12], 55, "unrelated register preserved");
    let w = witness(&vm.trace, &PAR, None);
    let pub_ = public_inputs(&p, vm.exit_code);
    assert!(check(&w, &pub_, &PAR, Some(&p)), "honest mulpair trace rejected");
    let cc = Cols::new(&PAR);
    let n = PAR.cycles();
    let kp = find(&vm.trace, |r| r.rom.pmul8);
    let (j, t) = (kp / n, kp % n);
    for field in ["pw64", "pw32", "pw16", "pw8"] {
        let mut w2 = w.clone();
        let col = cc.c(field, 0, t);
        w2[j][col] = !w2[j][col];
        assert!(!check(&w2, &pub_, &PAR, Some(&p)), "{field} corruption accepted");
    }
    // Corrupt the final architectural low-half copy row (last rd=a0 row;
    // the earlier one is the setup addi a0, x0, 7).
    let kres = vm.trace.iter().rposition(|r| r.rom.rd == 10).expect("final a0 copy");
    let (jr, tr) = (kres / n, kres % n);
    let mut w3 = w.clone();
    let col = cc.c("rdv", 0, tr);
    w3[jr][col] = !w3[jr][col];
    assert!(!check(&w3, &pub_, &PAR, Some(&p)), "mulpair result rdv corruption accepted");
}

#[test]
fn divrempair_precompile_witness_honest_and_corruption_rejected() {
    let mut prog = vec![
        addi(10, 0, -7),
        addi(11, 0, 3),
        addi(17, 0, 11), // divrempair signed 64: q=-2, r=-1
        ecall(),
        addi(17, 0, 0),
        addi(12, 0, 55),
    ];
    prog.extend(halt());
    let (p, vm) = make_trace(&prog);
    assert_eq!(vm.regs[10], (-2i64) as u64);
    assert_eq!(vm.regs[11], (-1i64) as u64);
    assert_eq!(vm.regs[12], 55, "unrelated register preserved");
    let w = witness(&vm.trace, &PAR, None);
    let pub_ = public_inputs(&p, vm.exit_code);
    assert!(check(&w, &pub_, &PAR, Some(&p)), "honest divrempair trace rejected");
    let cc = Cols::new(&PAR);
    let n = PAR.cycles();
    // Corrupt the final quotient and remainder architectural copy rows.
    for (rd, name) in [(10u8, "quotient"), (11u8, "remainder")] {
        let k = vm.trace.iter().rposition(|r| r.rom.rd == rd).expect("final result row");
        let (j, t) = (k / n, k % n);
        let mut w2 = w.clone();
        let col = cc.c("rdv", 0, t);
        w2[j][col] = !w2[j][col];
        assert!(!check(&w2, &pub_, &PAR, Some(&p)), "{name} rdv corruption accepted");
    }
    // Corrupt an intermediate divider-core row's micro-PC chain field.
    let kcore = vm
        .trace
        .iter()
        .position(|r| r.rom.sh_imm)
        .expect("divider core shift row");
    let (jc, tc) = (kcore / n, kcore % n);
    let mut w3 = w.clone();
    let col = cc.c("upc", 0, tc);
    w3[jc][col] = !w3[jc][col];
    assert!(!check(&w3, &pub_, &PAR, Some(&p)), "divrempair core upc corruption accepted");
}
