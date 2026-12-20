//! P-09 probe tests: real W=4096/c6 DIAG8 direct multiply schedule.
#![cfg(feature = "p09_w4096")]

mod common;

use std::collections::BTreeMap;

use common::*;
use om_circuit::circuit::{Cols, Params, check, public_inputs, violations, witness};
use om_isa::bytecode::{VirtualMachine, expand};
use om_isa::riscv::{Op, alu};

#[test]
fn p09_w4096_diag8_kats_rows_and_corruption() {
    let par = Params::default();
    assert_eq!(par.log_cycles, 6);
    let vals = [0u64, 1, 2, 7, 0xff, 0x8000_0000, 0x7fff_ffff, 0xffff_ffff,
                u64::MAX, u64::MAX - 1, 0x8000_0000_0000_0000,
                0x7fff_ffff_ffff_ffff, 0x0123_4567_89ab_cdef, 0xfedc_ba98_7654_3210];
    let ops = [
        (Op::Mul, mul as fn(u32,u32,u32)->u32, 31usize),
        (Op::Mulw, mulw as fn(u32,u32,u32)->u32, 16),
        (Op::Mulhu, mulhu, 77),
        (Op::Mulhsu, mulhsu, 80),
        (Op::Mulh, mulh, 83),
    ];
    for (op, enc, want_rows) in ops {
        for &a in &vals {
            for &b in &vals[..vals.len().min(5)] {
                let mut prog = vec![enc(10, 5, 6)];
                prog.extend(halt());
                let (code, entry) = program(&prog);
                let p = expand(&code, entry);
                assert_eq!(p.cycles_of_pc[&entry], want_rows, "{op:?} rows");
                let mut vm = VirtualMachine::new(p.clone(), &BTreeMap::new(), 11);
                vm.regs[5] = a;
                vm.regs[6] = b;
                let r = vm.run_padded_with_min(100_000, par.cycles()).expect("vm");
                assert_eq!(r.regs[10], alu(op, a, b), "{op:?} {a:#x} {b:#x}");
                assert_eq!(r.regs[5], a);
                assert_eq!(r.regs[6], b);
            }
        }
    }
    // rd=0 NOP convention and source/destination aliases for all five ops.
    for &(op, enc, _) in &ops {
        let mut p0 = vec![enc(0, 5, 6)]; p0.extend(halt());
        let (code0, entry0) = program(&p0);
        let pr0 = expand(&code0, entry0);
        assert_eq!(pr0.cycles_of_pc[&entry0], 1, "{op:?} rd=0 NOP row");
        let mut vm0 = VirtualMachine::new(pr0, &BTreeMap::new(), 11);
        vm0.regs[5] = 0xdead_beef_cafe_babe; vm0.regs[6] = u64::MAX;
        let r0 = vm0.run_padded_with_min(100_000, par.cycles()).expect("vm");
        assert_eq!(r0.regs[0], 0);
        let a = 0xffff_ffff_ffff_fff9u64;
        let b = 0x8000_0000_0000_0007u64;
        for &(rd, check_reg) in &[(5u32, 5usize), (6u32, 6usize)] {
            let mut pa = vec![enc(rd, 5, 6)]; pa.extend(halt());
            let (ca, ea) = program(&pa);
            let pra = expand(&ca, ea);
            let mut vma = VirtualMachine::new(pra, &BTreeMap::new(), 11);
            vma.regs[5] = a; vma.regs[6] = b;
            let ra = vma.run_padded_with_min(100_000, par.cycles()).expect("vm");
            assert_eq!(ra.regs[check_reg], alu(op, a, b), "{op:?} alias rd={rd}");
        }
    }
    // Honest DIAG8 witness check + corruption rejection.
    let mut prog = vec![mul(10, 5, 6)];
    prog.extend(halt());
    let (code, entry) = program(&prog);
    let p = expand(&code, entry);
    let mut vm = VirtualMachine::new(p.clone(), &BTreeMap::new(), 11);
    let a = 0x0123_4567_89ab_cdefu64;
    let b = 0xfedc_ba98_7654_3210u64;
    vm.regs[5] = a; vm.regs[6] = b;
    let r = vm.run_padded_with_min(100_000, par.cycles()).expect("vm");
    assert_eq!(r.regs[10], a.wrapping_mul(b));
    let w = witness(&r.trace, &par, None);
    let pub_ = public_inputs(&p, r.exit_code);
    assert!(check(&w, &pub_, &par, Some(&p)), "honest DIAG8 mul rejected");
    let trace_idx = r.trace.iter().position(|rec| rec.rom.p09_diag8).expect("diag row");
    let cc = Cols::new(&par);
    let n = par.cycles();
    let (j, t) = (trace_idx / n, trace_idx % n);
    for (field, bit) in [("pw_x2048", 0usize), ("pw_x2048", 512), ("pw_x2048", 1015), ("rdv", 0)] {
        let mut w2 = w.clone();
        let col = cc.c(field, bit, t);
        w2[j][col] = !w2[j][col];
        assert!(!violations(&w2, &pub_, &par, Some(&p)).is_empty(),
            "corruption {field}[{bit}] not rejected");
    }
    // bswap row corruption rejection too.
    let bidx = r.trace.iter().position(|rec| rec.rom.p09_bswap).expect("bswap row");
    let (jb, tb) = (bidx / n, bidx % n);
    let mut wb = w.clone();
    let col = cc.c("rdv", 0, tb);
    wb[jb][col] = !wb[jb][col];
    assert!(!violations(&wb, &pub_, &par, Some(&p)).is_empty(), "bswap corruption accepted");
}
