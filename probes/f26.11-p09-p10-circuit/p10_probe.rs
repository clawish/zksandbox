//! P-10 probe tests: real c6@4096 direct multi-slot RV64M multiply circuit.
#![cfg(feature = "p10_w4096_direct")]

mod common;

use std::collections::BTreeMap;

use common::*;
use om_circuit::circuit::{Cols, Params, check, public_inputs, violations, witness};
use om_isa::bytecode::{VirtualMachine, expand};
use om_isa::riscv::{Op, alu};

fn run(enc: fn(u32, u32, u32) -> u32, op: Op, a: u64, b: u64, rd: u32) -> (om_isa::bytecode::Program, om_isa::bytecode::VMResult, usize) {
    let par = Params::default();
    assert_eq!(par.log_cycles, 6);
    let mut prog = vec![enc(rd, 5, 6)];
    prog.extend(halt());
    let (code, entry) = program(&prog);
    let p = expand(&code, entry);
    let rows = p.cycles_of_pc[&entry];
    let mut vm = VirtualMachine::new(p.clone(), &BTreeMap::new(), 11);
    vm.regs[5] = a;
    vm.regs[6] = b;
    let r = vm.run_padded_with_min(100_000, par.cycles()).expect("vm");
    assert_eq!(r.regs[rd as usize], if rd == 0 { 0 } else { alu(op, a, b) });
    if rd != 5 { assert_eq!(r.regs[5], a); }
    if rd != 6 { assert_eq!(r.regs[6], b); }
    (p, r, rows)
}

#[test]
fn p10_direct_multislot_kats_and_witness() {
    let par = Params::default();
    let mut vals = vec![
        0u64, 1, 2, 7, 0xff, 0x8000_0000, 0x7fff_ffff, 0xffff_ffff,
        u64::MAX, u64::MAX - 1, 0x8000_0000_0000_0000,
        0x7fff_ffff_ffff_ffff, 0x0123_4567_89ab_cdef, 0xfedc_ba98_7654_3210,
        0xffff_ffff_ffff_fffe, 0x1234_5678_9abc_def0, 0xdead_beef_cafe_babe,
    ];
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    for _ in 0..8 {
        seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17;
        vals.push(seed);
    }
    let ops = [
        (Op::Mul, mul as fn(u32, u32, u32) -> u32, 4usize),
        (Op::Mulw, mulw, 1),
        (Op::Mulhu, mulhu, 14),
        (Op::Mulhsu, mulhsu, 17),
        (Op::Mulh, mulh, 20),
    ];
    for &(op, enc, want_rows) in &ops {
        for &a in &vals {
            for &b in &vals[..7] {
                let (_, _, rows) = run(enc, op, a, b, 10);
                assert_eq!(rows, want_rows, "{op:?} direct slot count");
            }
        }
        // rd=0 NOP convention.
        let (_, r0, rows0) = run(enc, op, 0xdead_beef_cafe_babe, u64::MAX, 0);
        assert_eq!(rows0, 1);
        assert_eq!(r0.regs[0], 0);
        // aliases rd=rs1, rd=rs2.
        let a = 0xffff_ffff_ffff_fff9u64;
        let b = 0x8000_0000_0000_0007u64;
        let (_, r1, _) = run(enc, op, a, b, 5);
        assert_eq!(r1.regs[5], alu(op, a, b));
        let (_, r2, _) = run(enc, op, 123, b, 6);
        assert_eq!(r2.regs[6], alu(op, 123, b));
    }
    // Explicit signed/W edges.
    for &(op, enc, _) in &ops {
        for &(a, b) in &[
            (0u64, 0u64), (1, 0), (0, 1), (u64::MAX, 0),
            (i64::MIN as u64, u64::MAX), (i64::MIN as u64, 1),
            (0x8000_0000u64, 0xffff_ffff), (i64::MIN as u64, i64::MIN as u64),
            (0x7fff_ffffu64, 0x8000_0000), (0xffff_ffff_ffff_ffff, 0xffff_ffff),
        ] {
            let (_, r, _) = run(enc, op, a, b, 10);
            assert_eq!(r.regs[10], alu(op, a, b));
        }
    }
    // Honest witness and corruption checks: low direct macro phases.
    let a = 0x0123_4567_89ab_cdefu64;
    let b = 0xfedc_ba98_7654_3210u64;
    let (p, r, _) = run(mul, Op::Mul, a, b, 10);
    let w = witness(&r.trace, &par, None);
    let pub_ = public_inputs(&p, r.exit_code);
    assert!(check(&w, &pub_, &par, Some(&p)), "honest p10 mul rejected");
    let cc = Cols::new(&par);
    let n = par.cycles();
    let mrows: Vec<usize> = r.trace.iter().enumerate()
        .filter(|(_, rec)| rec.rom.p10_prod || rec.rom.p10_mulw
            || rec.rom.p10_low_lh_pack || rec.rom.p10_low_hl_sum)
        .map(|(i, _)| i).collect();
    assert_eq!(mrows.len(), 3, "mul has three probe gadget phases");
    let (j0, t0) = (mrows[0] / n, mrows[0] % n);
    for (field, bit) in [("pw_x2048", 0usize), ("pw_x2048", 32), ("pw_x2048", 64),
                         ("pw_x2048", 512), ("pw_x2048", 1500)] {
        let mut w2 = w.clone();
        let col = cc.c(field, bit, t0);
        w2[j0][col] = !w2[j0][col];
        assert!(!violations(&w2, &pub_, &par, Some(&p)).is_empty(),
            "p10 corruption {field}[{bit}] not rejected");
    }
    // Corrupt each phase result (Row1 product, Row2 pack, Row3 sum) and final
    // ordinary add row (the architectural rd write).
    let mut phase_rows = mrows.clone();
    let final_idx = r.trace.iter().enumerate()
        .find(|(_, rec)| rec.rom.rd == 10 && !rec.rom.p10_prod && !rec.rom.p10_mulw
            && !rec.rom.p10_low_lh_pack && !rec.rom.p10_low_hl_sum)
        .map(|(i, _)| i).expect("final mul add row");
    phase_rows.push(final_idx);
    for idx in phase_rows {
        let (j, t) = (idx / n, idx % n);
        let mut w2 = w.clone();
        let col = cc.c("rdv", 0, t);
        w2[j][col] = !w2[j][col];
        assert!(!violations(&w2, &pub_, &par, Some(&p)).is_empty(),
            "p10 rdv corruption at trace row {idx} not rejected");
    }
    // Honest signed-high witness check and final rdv corruption.
    let (ph, rh, _) = run(mulh, Op::Mulh, a, b, 10);
    let wh = witness(&rh.trace, &par, None);
    let pubh = public_inputs(&ph, rh.exit_code);
    assert!(check(&wh, &pubh, &par, Some(&ph)), "honest p10 mulh rejected");
    let hidx = rh.trace.iter().enumerate()
        .rev().find(|(_, rec)| rec.rom.rd == 10).map(|(i, _)| i).expect("mulh rd row");
    let mut wh2 = wh.clone();
    let colh = cc.c("rdv", 0, hidx % n);
    wh2[hidx / n][colh] = !wh2[hidx / n][colh];
    assert!(!violations(&wh2, &pubh, &par, Some(&ph)).is_empty(),
        "p10 mulh final rdv corruption not rejected");
    // Corrupt the first product phase and a combine intermediate in mulh.
    let pidx = rh.trace.iter().enumerate()
        .find(|(_, rec)| rec.rom.p10_prod).map(|(i, _)| i).expect("mulh product row");
    let cidx = rh.trace.iter().enumerate()
        .find(|(_, rec)| !rec.rom.p10_prod && rec.rom.rd >= 32)
        .map(|(i, _)| i).expect("mulh combine intermediate");
    for idx in [pidx, cidx] {
        let (j, t) = (idx / n, idx % n);
        let mut w2 = wh.clone();
        let col = cc.c("rdv", 0, t);
        w2[j][col] = !w2[j][col];
        assert!(!violations(&w2, &pubh, &par, Some(&ph)).is_empty(),
            "p10 high intermediate rdv corruption at {idx} not rejected");
    }
    // Boundary test: register-relay macro crossing c6@4096 slot 63->0.
    // Find a prefix that places the first product phase in slot 63.
    let mut found = None;
    for prepend in 0..70usize {
        let mut prog: Vec<u32> = vec![addi(0, 0, 0); prepend];
        prog.push(mul(10, 5, 6));
        prog.extend(halt());
        let (code, entry) = program(&prog);
        let pp = expand(&code, entry);
        let mut vm = VirtualMachine::new(pp.clone(), &BTreeMap::new(), 11);
        vm.regs[5] = a; vm.regs[6] = b;
        let rr = vm.run_padded_with_min(100_000, par.cycles()).expect("vm");
        if let Some(idx) = rr.trace.iter().position(|rec| rec.rom.p10_prod) {
            if idx % par.cycles() == par.cycles() - 1 {
                assert_eq!(rr.regs[10], a.wrapping_mul(b));
                let wb = witness(&rr.trace, &par, None);
                let pubb = public_inputs(&pp, rr.exit_code);
                assert!(check(&wb, &pubb, &par, Some(&pp)), "cross-boundary mul rejected");
                found = Some((prepend, idx));
                break;
            }
        }
    }
    assert!(found.is_some(), "could not place p10 mul across slot 63->0 boundary");
}
