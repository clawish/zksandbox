//! P-09 probe tests: real W=8192/c5 direct one-row `mul`/`mulw` circuit.
#![cfg(feature = "p09_w8192")]

mod common;

use std::collections::BTreeMap;

use common::*;
use om_circuit::circuit::{
    Cols, Params, check, public_inputs, stats, violations, witness,
};
use om_isa::bytecode::{VirtualMachine, expand};
use om_isa::riscv::{Op, alu};

fn run_direct(instrs: &[u32], regs: &[(u32, u64)]) -> (om_isa::bytecode::Program, om_isa::bytecode::VMResult) {
    let par = Params::default();
    assert_eq!(par.log_cycles, 5);
    let (code, entry) = program(instrs);
    let p = expand(&code, entry);
    let mut vm = VirtualMachine::new(p.clone(), &BTreeMap::new(), 11);
    for &(r, v) in regs { vm.regs[r as usize] = v; }
    let r = vm.run_padded_with_min(10_000, par.cycles()).expect("vm");
    (p, r)
}

#[test]
fn p09_direct_low_row_kats_and_witness_check() {
    let par = Params::default();
    let vals = [0u64, 1, 2, 7, 0xff, 0x8000_0000, 0x7fff_ffff, 0xffff_ffff,
                u64::MAX, u64::MAX - 1, 0x8000_0000_0000_0000,
                0x7fff_ffff_ffff_ffff, 0x0123_4567_89ab_cdef, 0xfedc_ba98_7654_3210];
    for op in [Op::Mul, Op::Mulw] {
        for &a in &vals {
            for &b in &vals[..vals.len().min(6)] {
                let word = if op == Op::Mul { mul(10, 5, 6) } else { mulw(10, 5, 6) };
                let mut prog = vec![word];
                prog.extend(halt());
                // Now preset inputs via VM state after construction is simpler:
                let (code, entry) = program(&prog);
                let p = expand(&code, entry);
                let rows = p.cycles_of_pc[&entry];
                assert_eq!(rows, 1, "{op:?} direct row count");
                let mut vm = VirtualMachine::new(p.clone(), &BTreeMap::new(), 11);
                vm.regs[5] = a;
                vm.regs[6] = b;
                let r = vm.run_padded_with_min(1000, par.cycles()).expect("vm");
                assert_eq!(r.regs[10], alu(op, a, b), "{op:?} {a:#x} {b:#x}");
                assert_eq!(r.regs[5], a);
                assert_eq!(r.regs[6], b);
            }
        }
    }
    // Honest witness check + corruption rejection on one direct mul row.
    let mut prog = vec![mul(10, 5, 6)];
    prog.extend(halt());
    let (p, r) = run_direct(&prog, &[(5, 0x0123_4567_89ab_cdef), (6, 0xfedc_ba98_7654_3210)]);
    assert_eq!(r.regs[10], 0x0123_4567_89ab_cdefu64.wrapping_mul(0xfedc_ba98_7654_3210));
    let w = witness(&r.trace, &par, None);
    let pub_ = public_inputs(&p, r.exit_code);
    assert!(check(&w, &pub_, &par, Some(&p)), "honest direct mul rejected");
    let trace_idx = r.trace.iter().position(|rec| rec.rom.p09_mul_lo).expect("direct row");
    let cc = Cols::new(&par);
    let n = par.cycles();
    let (j, t) = (trace_idx / n, trace_idx % n);
    // Flip partial, carry, and result witness classes.
    for (field, bit) in [("pw_x4096", 0usize), ("pw_x4096", 2080), ("pw_x4096", 4032), ("rdv", 0)] {
        let mut w2 = w.clone();
        let col = cc.c(field, bit, t);
        w2[j][col] = !w2[j][col];
        let v = violations(&w2, &pub_, &par, Some(&p));
        assert!(!v.is_empty(), "corruption {field}[{bit}] not rejected");
    }
    // mulw sign-extension direct row check.
    let mut progw = vec![mulw(10, 5, 6)];
    progw.extend(halt());
    let (_pw, rw) = run_direct(&progw, &[(5, 0xffff_ffff_ffff_ffff), (6, 3)]);
    assert_eq!(rw.regs[10], 0xffff_ffff_ffff_fffd);
    // rd=0 NOP convention and source/destination aliases.
    for (op, enc) in [(Op::Mul, mul as fn(u32,u32,u32)->u32), (Op::Mulw, mulw)] {
        for &(a, b) in &[(0xffff_ffff_ffff_fff9u64, 7u64),
                         (0x0123_4567_89ab_cdef, 0xfedc_ba98_7654_3210),
                         (i64::MIN as u64, i64::MIN as u64)] {
            // rd = 0
            let mut p0 = vec![enc(0, 5, 6)]; p0.extend(halt());
            let (_, r0) = run_direct(&p0, &[(5, a), (6, b)]);
            assert_eq!(r0.regs[0], 0);
            // rd = rs1
            let mut p1 = vec![enc(5, 5, 6)]; p1.extend(halt());
            let (_, r1) = run_direct(&p1, &[(5, a), (6, b)]);
            assert_eq!(r1.regs[5], alu(op, a, b));
            // rd = rs2
            let mut p2 = vec![enc(6, 5, 6)]; p2.extend(halt());
            let (_, r2) = run_direct(&p2, &[(5, a), (6, b)]);
            assert_eq!(r2.regs[6], alu(op, a, b));
        }
    }
}
