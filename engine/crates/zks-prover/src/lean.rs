//! F-48e.4 lean keygen/execution path (prover-only).
//!
//! [`Derived::new`] and [`crate::prove::execute_with_derived`] call the
//! verifier-shared `zks_isa::bytecode::expand` and `VirtualMachine::run_padded`,
//! which build transient `instrs`/`counts`/`code.clone()` BTreeMaps and clone
//! the entire final RAM map to return `VMResult`. Those duplicates dominate
//! pre-prover RSS on large images. This module reproduces the **exact same**
//! ROM, `upc_of_pc`, trace, instance and exit code with one ROM allocation and
//! no full RAM clone, using only public APIs (zero edits to verifier-shared
//! crates). Selected by `zks-sdk` on the prover path; the dense
//! `Derived::new` / `execute_with_derived` path is unchanged.

use std::collections::BTreeMap;
use std::sync::Arc;

use zks_circuit::circuit as cpu;
use zks_elf::{extract_output, memory_map};
use zks_format::{PublicInstance, VerifyingKey};
use zks_isa::bytecode::{
    HALTED_UPC, LOCAL_TGT_BASE, Program, Row, TRAP_UPC, TraceRecord, VirtualMachine, expand_instr,
};
use zks_isa::riscv::decode;
use zks_router::{shift_entries, store_entries};
use zks_spartan::r1cs::RelationField;
use zks_spartan::spartan::Segment as SpartanSegment;

use crate::common::m0_words;
use crate::keygen::{Derived, LOG_CYCLES, WORD_BITS};
use crate::prove::{Execution, ProverError, StagedExecution};

/// Host-side trace storage guard; mirrors .
const TRACE_STORAGE_GUARD: usize = 1 << 26;

/// Build the exact `expand(code, entry_pc)` ROM and `upc_of_pc` without the
/// transient `instrs`/`counts`/`code.clone()`/`cycles_of_pc` BTreeMaps.
/// `Program.code`/`cycles_of_pc` are left empty: `VirtualMachine::step` reads
/// only `program.upc_of_pc` and `program.rom`.
pub fn lean_program(code: &BTreeMap<u64, u32>, entry_pc: u64) -> Program {
    let mut upc_of_pc: BTreeMap<u64, u32> = BTreeMap::new();
    let mut nxt: u32 = 2;
    for (&pc, &w) in code {
        // Row count is independent of `tgt_upc` (expand_instr_inner's counts).
        let count = expand_instr(&decode(w), pc, &|_| TRAP_UPC).len();
        upc_of_pc.insert(pc, nxt);
        nxt += count as u32;
    }
    let tgt_upc = |p: u64| -> u32 {
        if p.is_multiple_of(4) {
            upc_of_pc.get(&p).copied().unwrap_or(TRAP_UPC)
        } else {
            TRAP_UPC
        }
    };
    let mut rom: Vec<Row> = Vec::with_capacity(nxt as usize);
    rom.push(Row {
        upc: HALTED_UPC,
        halted: true,
        rs1: 10,
        seq: HALTED_UPC,
        ..Row::default()
    });
    rom.push(Row {
        upc: TRAP_UPC,
        trap: true,
        seq: TRAP_UPC,
        ..Row::default()
    });
    for (&pc, &w) in code {
        let base = rom.len() as u32;
        let rows = expand_instr(&decode(w), pc, &tgt_upc);
        let n = rows.len();
        for (k, mut r) in rows.into_iter().enumerate() {
            let u = rom.len() as u32;
            r.upc = u;
            r.rpc = pc;
            r.head = k == 0;
            // `expand_instr` writes `Some(s)` into `r.seq`; `None` leaves 0.
            // `Some(0)` occurs only on the `jalr` row and the HALT ecall row
            // (expand_ecall's `Some(HALTED_UPC)`); other `Some(s)` values are
            // >= 1 and never carry LOCAL_TGT_BASE here.
            let sq = if r.jalr || r.ecall {
                Some(0)
            } else if r.seq == 0 {
                None
            } else {
                Some(r.seq)
            };
            r.seq = match sq {
                Some(s) => s,
                None if k + 1 < n => u + 1,
                None => tgt_upc(pc.wrapping_add(4)),
            };
            if r.tgt & LOCAL_TGT_BASE != 0 {
                r.tgt = base + (r.tgt & !LOCAL_TGT_BASE);
            }
            if r.seq & LOCAL_TGT_BASE != 0 {
                r.seq = base + (r.seq & !LOCAL_TGT_BASE);
            }
            rom.push(r);
        }
    }
    assert_eq!(rom.len() as u32, nxt);
    let &entry_upc = upc_of_pc.get(&entry_pc).expect("entry pc not in code");
    Program {
        rom: Arc::new(rom),
        upc_of_pc,
        entry_pc,
        entry_upc,
        // The prover VM reads only `program.rom` and `program.upc_of_pc`
        // (`VirtualMachine::step` / `lean_vm_run`); the dense `expand` code
        // map and `cycles_of_pc` counts are never read on the prover path
        // (verified by grepping `zks-prover`, `zks-sdk` and `zks-isa::bytecode`:
        // only `expand` writes them; the only reads are in bytecode tests).
        // Leaving them empty
        // avoids cloning the entire VK code map once per proof.
        code: BTreeMap::new(),
        cycles_of_pc: BTreeMap::new(),
    }
}

/// Replicate `zks_protocol::keygen::Derived::new` using a single shared ROM
/// allocation and the lean `expand` above.
fn derived_from_lean_parts(vk: &VerifyingKey, program: Program) -> Derived {
    let rom = program.rom.clone();
    let n_rom = rom.len();
    let (rom_a, rom_d) =
        zks_format::choose_ad(2.max((usize::BITS - (n_rom - 1).leading_zeros()) as usize));
    let (ram_a, ram_d) = vk.ram_ad();
    let cpu_params = cpu::Params {
        ram_log_words: vk.abi.ram_log_words,
        log_cycles: LOG_CYCLES,
    };
    let segments = cpu::layout(&cpu_params);
    let seg_names: Vec<&'static str> = segments.iter().map(|sg| sg.name).collect();
    let seg_id: BTreeMap<&'static str, i64> = segments
        .iter()
        .enumerate()
        .map(|(i, sg)| (sg.name, i as i64))
        .collect();
    let built = cpu::build(&cpu_params);
    let nu = (2 * cpu::num_w_cols(&cpu_params)).ilog2() as usize;
    let max_rows = built.s1.len().max(built.s2.len());
    let rho = if max_rows <= 1 {
        0
    } else {
        (usize::BITS - (max_rows - 1).leading_zeros()) as usize
    };
    let rels = vec![
        built.s1.to_r1cs(RelationField::B, rho, nu),
        built.s2.to_r1cs(RelationField::K, rho, nu),
    ];
    let spartan_segments = segments
        .iter()
        .enumerate()
        .map(|(i, sg)| SpartanSegment {
            seg_id: i as i64,
            kind: sg.kind,
            log_cols: sg.log_size,
            block: sg.offset >> sg.log_size,
        })
        .collect();
    let mm = memory_map(&vk.abi).expect("vk ABI parameters validated at construction");
    let rom_fields = rom.iter().map(cpu::rom_fields).collect();
    Derived {
        vk: vk.clone(),
        cpu_params,
        program,
        rom,
        n_rom,
        rom_a,
        rom_d,
        ram_a,
        ram_d,
        segments,
        seg_names,
        seg_id,
        nu,
        rho,
        rels,
        spartan_segments,
        r_sh: shift_entries(WORD_BITS),
        r_st: store_entries(WORD_BITS),
        mm,
        rom_fields,
    }
}

/// Run `program` exactly like `VirtualMachine::run_padded_with_min`, but read
/// the final RAM directly from `vm.ram` (no `VMResult.ram` clone) and return
/// the `Program` (with its unique `upc_of_pc` map) for reuse in `Derived`.
fn lean_vm_run(
    vk: &VerifyingKey,
    program: Program,
    m0: &BTreeMap<usize, u64>,
    public_input: &[u8],
) -> Result<(Execution, Program), ProverError> {
    let mut vm = VirtualMachine::new(program, m0, vk.abi.ram_log_words);
    let mut trace: Vec<TraceRecord> = Vec::new();
    loop {
        let row = vm.program.rom[vm.upc as usize];
        if row.halted {
            break;
        }
        if trace.len() >= TRACE_STORAGE_GUARD {
            return Err(zks_isa::riscv::Trap::MaxCyclesExceeded.into());
        }
        trace.push(vm.step(&row)?);
    }
    let min_t = (1usize << LOG_CYCLES).max(4);
    let mut t = min_t;
    while t < trace.len() + 1 {
        t *= 2;
    }
    while trace.len() < t {
        let halted = vm.program.rom[HALTED_UPC as usize];
        trace.push(vm.step(&halted)?);
    }
    let output = extract_output(&vm.ram, &vk.abi)?;
    let exit_code = vm.regs[10];
    // `VirtualMachine` has no `Drop`; move `program` out so `upc_of_pc` and
    // the `Arc<Vec<Row>>` ROM are reused without cloning. Remaining VM fields
    // (including `ram` and `row_arcs`) drop at scope exit.
    let program = vm.program;
    Ok((
        Execution {
            instance: PublicInstance {
                t: trace.len() as u64,
                input: public_input.to_vec(),
                output,
                exit_code,
            },
            trace,
            exit_code,
            m0: m0.clone(),
        },
        program,
    ))
}

/// Run `program` with packed trace records streamed straight into the proof's
/// single shared `BlockStore` (no dense `Vec<TraceRecord>`, no per-record
/// `Arc<Row>`). Returns the exact `PublicInstance` and `Program` produced by
/// [`lean_vm_run`].
fn lean_vm_run_staged(
    vk: &VerifyingKey,
    program: Program,
    m0: &BTreeMap<usize, u64>,
    public_input: &[u8],
    builder: &mut crate::paged_trace::PagedTraceBuilder,
) -> Result<(PublicInstance, Program), ProverError> {
    let mut vm = VirtualMachine::new(program, m0, vk.abi.ram_log_words);
    loop {
        let row = vm.program.rom[vm.upc as usize];
        if row.halted {
            break;
        }
        if builder.len() >= TRACE_STORAGE_GUARD {
            return Err(zks_isa::riscv::Trap::MaxCyclesExceeded.into());
        }
        builder.push(vm.step_packed(&row)?);
    }
    let min_t = (1usize << LOG_CYCLES).max(4);
    let mut t = min_t;
    while t < builder.len() + 1 {
        t *= 2;
    }
    while builder.len() < t {
        let halted = vm.program.rom[HALTED_UPC as usize];
        builder.push(vm.step_packed(&halted)?);
    }
    let output = extract_output(&vm.ram, &vk.abi)?;
    let exit_code = vm.regs[10];
    let program = vm.program;
    Ok((
        PublicInstance {
            t: builder.len() as u64,
            input: public_input.to_vec(),
            output,
            exit_code,
        },
        program,
    ))
}

/// Build lean `Derived` + a staged execution. When the proof has an explicit
/// `PagingPlan`, the VM emits 7-u64 packed trace records directly into the
/// proof's shared `BlockStore`, and `Derived.rom`/`Derived.rels` are staged in
/// the same store immediately (no dense O(T) trace or 38 MiB ROM Arc coexists
/// with `vm.ram`). When no plan is active (A<24 / test-disable), the dense
/// fallback is unchanged.
pub fn derive_and_stage_execution(
    vk: &VerifyingKey,
    public_input: &[u8],
) -> Result<(Derived, StagedExecution), ProverError> {
    let paging = zks_memcheck::paged::plan(vk.ram_ad().0 as u32);
    let Some(plan) = paging.as_deref() else {
        let (derived, ex) = derived_and_execute_lean(vk, public_input)?;
        return Ok((derived, StagedExecution::from_execution(ex)));
    };
    let m0 = m0_words(vk, public_input)?;
    let program = lean_program(&vk.code, vk.entry_pc);
    let mut builder = crate::paged_trace::PagedTraceBuilder::new(&plan.store, TRACE_STORAGE_GUARD);
    let (instance, program) = lean_vm_run_staged(vk, program, &m0, public_input, &mut builder)?;
    let paged_trace = builder.finish();
    let mut derived = derived_from_lean_parts(vk, program);
    // `rom_fields` is recomputed at the Shout plan builder (slice-3g), so
    // never hold the dense 26.8 MiB copy on the paged path.
    drop(std::mem::take(&mut derived.rom_fields));
    let paged_rom = crate::paged_rom::PagedRom::from_rows(&plan.store, &derived.rom);
    drop(std::mem::take(&mut derived.rom));
    drop(std::mem::take(&mut derived.program.rom));
    let paged_rels = crate::paged_rels::PagedRels::from_rels(&plan.store, &derived.rels);
    drop(std::mem::take(&mut derived.rels));
    Ok((
        derived,
        StagedExecution {
            exit_code: instance.exit_code,
            m0,
            instance,
            dense_trace: None,
            paged_trace: Some(paged_trace),
            paged_rom: Some(paged_rom),
            paged_rels: Some(paged_rels),
        },
    ))
}

/// Build lean `Derived` + `Execution` in one pass with no duplicate ROM,
/// instruction maps or RAM clone. The dense `Derived::new` +
/// `execute_with_derived` path stays available for small/test profiles.
pub fn derived_and_execute_lean(
    vk: &VerifyingKey,
    public_input: &[u8],
) -> Result<(Derived, Execution), ProverError> {
    let m0 = m0_words(vk, public_input)?;
    let program = lean_program(&vk.code, vk.entry_pc);
    let (ex, program) = lean_vm_run(vk, program, &m0, public_input)?;
    drop(m0);
    let derived = derived_from_lean_parts(vk, program);
    Ok((derived, ex))
}

#[cfg(test)]
mod tests {
    use super::*;
    use zks_isa::bytecode::expand;

    #[test]
    fn lean_program_matches_expand_rom_and_upc() {
        // Covers add/addi/sub, lui, auipc, jal, jalr, branches, loads/stores,
        // shifts and zero-rd rows (the Some(0) vs None seq distinction).
        let enc_r = |f7: u32, rs2: u32, rs1: u32, f3: u32, rd: u32, op: u32| -> u32 {
            (f7 << 25) | (rs2 << 20) | (rs1 << 15) | (f3 << 12) | (rd << 7) | op
        };
        let enc_i = |imm: u32, rs1: u32, f3: u32, rd: u32, op: u32| -> u32 {
            (imm << 20) | (rs1 << 15) | (f3 << 12) | (rd << 7) | op
        };
        let enc_s = |imm: u32, rs2: u32, rs1: u32, f3: u32, op: u32| -> u32 {
            (imm << 25) | (rs2 << 20) | (rs1 << 15) | (f3 << 12) | op
        };
        let mut code = BTreeMap::new();
        code.insert(0u64, enc_r(0, 2, 1, 0, 3, 0x33)); // add x3,x1,x2
        code.insert(4, enc_i(7, 1, 0, 4, 0x13)); // addi x4,x1,7
        code.insert(8, enc_i(0, 1, 0, 0, 0x67)); // jalr x0,0(x1)
        code.insert(12, enc_i(8, 1, 0, 5, 0x67)); // jalr x5,8(x1)
        code.insert(16, enc_i((-8i32 as u32) & 0xfff, 0, 0, 1, 0x6f)); // jal x1,-8
        code.insert(20, enc_s(0, 2, 1, 2, 0x23)); // sw x2,0(x1)
        code.insert(24, enc_i(0, 1, 2, 6, 0x03)); // lw x6,0(x1)
        code.insert(28, enc_i(0x12345, 0, 0, 7, 0x37)); // lui x7
        code.insert(32, enc_i(4, 0, 0, 8, 0x17)); // auipc x8
        code.insert(36, 0xfe208ee3); // beq x1,x2,-24
        code.insert(40, enc_r(0, 1, 1, 1, 9, 0x3b)); // sllw x9,x1,x1
        code.insert(44, enc_i(0, 1, 0, 0, 0x13)); // addi x0,x1,0
        code.insert(48, 0x00000073); // ecall (HALT path, Some(0))
        let expected = expand(&code, 0);
        let got = lean_program(&code, 0);
        assert_eq!(got.rom, expected.rom, "ROM rows must match expand exactly");
        assert_eq!(got.upc_of_pc, expected.upc_of_pc);
        assert_eq!(got.entry_upc, expected.entry_upc);
        assert_eq!(got.entry_pc, expected.entry_pc);
    }

    /// Embedded `ZKSV` verifying keys from the real program suites under
    /// `examples/*/*.vk` (sha384 profile, A=24). Parsed with `decode_vk` so
    /// the differential covers real code images, not synthetic encodings.
    const SUITE_VKS: &[(&str, &[u8])] = &[
        (
            "credit-transfer",
            include_bytes!("../../../../examples/credit-transfer/credit-transfer.vk"),
        ),
        (
            "credit-transfer-batch",
            include_bytes!("../../../../examples/credit-transfer-batch/credit-transfer-batch.vk"),
        ),
        ("echo", include_bytes!("../../../../examples/echo/echo.vk")),
        (
            "json-greeting",
            include_bytes!("../../../../examples/json-greeting/json-greeting.vk"),
        ),
        ("seed", include_bytes!("../../../../examples/seed/seed.vk")),
        ("sha256", include_bytes!("../../../../examples/sha256/sha256.vk")),
    ];

    #[test]
    fn lean_matches_expand_and_derived_on_real_program_vks() {
        for &(name, bytes) in SUITE_VKS {
            let vk = zks_format::decode_vk(bytes)
                .unwrap_or_else(|e| panic!("{name}: decode_vk failed: {e}"));
            let expected = expand(&vk.code, vk.entry_pc);
            let got = lean_program(&vk.code, vk.entry_pc);
            assert_eq!(got.rom, expected.rom, "{name}: lean_program rom != expand rom");
            assert_eq!(got.upc_of_pc, expected.upc_of_pc, "{name}: upc_of_pc mismatch");
            assert_eq!(got.entry_upc, expected.entry_upc, "{name}: entry_upc mismatch");
            assert_eq!(got.entry_pc, expected.entry_pc, "{name}: entry_pc mismatch");
            drop(expected);

            let dense = Derived::new(&vk);
            let lean = derived_from_lean_parts(&vk, got);
            assert_eq!(lean.rom, dense.rom, "{name}: Derived.rom mismatch");
            assert_eq!(lean.rom_fields, dense.rom_fields, "{name}: Derived.rom_fields mismatch");
            assert_eq!(lean.segments, dense.segments, "{name}: Derived.segments mismatch");
            assert_eq!(lean.rho, dense.rho, "{name}: Derived.rho mismatch");
            assert_eq!(lean.nu, dense.nu, "{name}: Derived.nu mismatch");
            assert_eq!(lean.rels, dense.rels, "{name}: Derived.rels mismatch");
            assert_eq!(
                lean.spartan_segments, dense.spartan_segments,
                "{name}: Derived.spartan_segments mismatch"
            );
        }
    }
}
