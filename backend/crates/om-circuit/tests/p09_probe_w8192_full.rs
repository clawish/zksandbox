//! P-09 probe tests: real W=8192/c5 one-row Karatsuba multiply for all five
//! RV64M multiply instructions.
#![cfg(feature = "p09_w8192_full")]

mod common;

use std::collections::BTreeMap;

use common::*;
use om_circuit::circuit::{Cols, Params, check, public_inputs, violations, witness};
use om_isa::bytecode::{VirtualMachine, expand};
use om_isa::riscv::{Op, alu};

fn run(enc: fn(u32, u32, u32) -> u32, op: Op, a: u64, b: u64, rd: u32) -> (om_isa::bytecode::Program, om_isa::bytecode::VMResult, usize) {
    let par = Params::default();
    let mut prog = vec![enc(rd, 5, 6)];
    prog.extend(halt());
    let (code, entry) = program(&prog);
    let p = expand(&code, entry);
    let rows = p.cycles_of_pc[&entry];
    let mut vm = VirtualMachine::new(p.clone(), &BTreeMap::new(), 11);
    vm.regs[5] = a;
    vm.regs[6] = b;
    let r = vm.run_padded_with_min(100_000, par.cycles()).expect("vm");
    assert_eq!(r.regs[rd as usize], if rd == 0 { 0 } else { alu(op, a, b) },
        "{op:?} a={a:#x} b={b:#x} rd={rd}");
    if rd != 5 { assert_eq!(r.regs[5], a); }
    if rd != 6 { assert_eq!(r.regs[6], b); }
    (p, r, rows)
}

#[test]
fn p09_w8192_full_kats_witness_and_corruption() {
    let par = Params::default();
    assert_eq!(par.log_cycles, 5);
    let mut vals = vec![
        0u64, 1, 2, 7, 0xff, 0x8000_0000, 0x7fff_ffff, 0xffff_ffff,
        u64::MAX, u64::MAX - 1, 0x8000_0000_0000_0000,
        0x7fff_ffff_ffff_ffff, 0x0123_4567_89ab_cdef, 0xfedc_ba98_7654_3210,
        0xffff_ffff_ffff_fffe, 0x1234_5678_9abc_def0, 0xdead_beef_cafe_babe,
    ];
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    for _ in 0..6 {
        seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17;
        vals.push(seed);
    }
    let ops = [
        (Op::Mul, mul as fn(u32, u32, u32) -> u32, "p09_mul_lo"),
        (Op::Mulw, mulw, "p09_mulw"),
        (Op::Mulhu, mulhu, "p09_mulhu"),
        (Op::Mulhsu, mulhsu, "p09_mulhsu"),
        (Op::Mulh, mulh, "p09_mulh"),
    ];
    for &(op, enc, flag) in &ops {
        for &a in &vals {
            for &b in &vals[..6] {
                let (_, _, rows) = run(enc, op, a, b, 10);
                assert_eq!(rows, 1, "{op:?} direct row count");
            }
        }
        // rd=0 is the one-row NOP convention, semantics/handle preserved.
        let (_, r0, rows0) = run(enc, op, 0xdead_beef_cafe_babe, u64::MAX, 0);
        assert_eq!(rows0, 1);
        assert_eq!(r0.regs[0], 0);
        // rd aliases rs1 and rs2.
        let a = 0xffff_ffff_ffff_fff9u64;
        let b = 0x8000_0000_0000_0007u64;
        let (_, r1, _) = run(enc, op, a, b, 5);
        assert_eq!(r1.regs[5], alu(op, a, b));
        let (_, r2, _) = run(enc, op, 123, b, 6);
        assert_eq!(r2.regs[6], alu(op, 123, b));
        // Honest witness check for a low and a signed-high row; corruption
        // checks exercise shared network partial/carry bits and gated result.
        if op == Op::Mul || op == Op::Mulh {
            let a = 0x0123_4567_89ab_cdefu64;
            let b = 0xfedc_ba98_7654_3210u64;
            let (p, r, _) = run(enc, op, a, b, 10);
            let idx = r.trace.iter().position(|rec| rec.rom.flag(flag) == Some(true))
                .expect("direct high/low row");
            let w = witness(&r.trace, &par, None);
            let pub_ = public_inputs(&p, r.exit_code);
            assert!(check(&w, &pub_, &par, Some(&p)), "honest {flag} rejected");
            let cc = Cols::new(&par);
            let n = par.cycles();
            let (j, t) = (idx / n, idx % n);
            let flips: &[(&str, usize)] = if op == Op::Mul {
                &[("pw_x4096", 0), ("pw_x1024", 0), ("pw_x4096", 4095),
                  ("pw_x64", 0), ("rdv", 0)]
            } else {
                &[("rdv", 0)]
            };
            for &(field, bit) in flips {
                let mut w2 = w.clone();
                let col = cc.c(field, bit, t);
                w2[j][col] = !w2[j][col];
                assert!(!violations(&w2, &pub_, &par, Some(&p)).is_empty(),
                    "{flag} corruption {field}[{bit}] not rejected");
            }
        }
    }
    // Signed edge pairs explicitly match RV64M reference.
    for &(op, enc, _) in &ops {
        for &(a, b) in &[
            (0u64, 0u64), (1, 0), (0, 1), (u64::MAX, 0),
            (i64::MIN as u64, u64::MAX), (i64::MIN as u64, 1),
            (0x8000_0000u64, 0xffff_ffff), (i64::MIN as u64, i64::MIN as u64),
        ] {
            let (_, r, _) = run(enc, op, a, b, 10);
            assert_eq!(r.regs[10], alu(op, a, b));
        }
    }
}
