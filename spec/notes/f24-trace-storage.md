# F-24 evidence — bounded execution memory: compact trace records

Non-normative acceptance evidence for `tasks/feature/F-24-tasks.md` and
`spec/notes/p05-dense-vs-trace.md` / `spec/notes/p03-out-of-core.md`. Slices:
F-24a design/measurement, F-24b compact trace implementation, F-24c evidence
and gate refresh.

## F-24a — baseline measurement and design

`TraceRecord` (`backend/crates/om-isa/src/bytecode.rs`) is the per-executed-cycle
trace element kept by `VirtualMachine::run` and returned in `VMResult`/prover
`Execution`. Exact Rust sizes (probe on pinned toolchain):

| type | `size_of` |
|---|---:|
| `TraceRecord` | **392 B** |
| `Row` | **88 B** |
| `Datapath` | **192 B** |
| `Option<u8>` | 2 B |

Field contributions inside `TraceRecord`: `rom: Row` = 88 B; `dp: Datapath` =
192 B; scalar operand/output fields (`upc`, `rs1/rs2/rd`, `v1`, `v2`, `rd_old`,
`rd_val`, `ram_idx`, `ram_old`, `ram_new`, `inc`, `shift_*`, `store_*`, `take`,
`dynu`, `next_upc`) = remaining ~112 B. The trace vector is the dominant `om
run` memory (P-05: ≈420 B/cycle with Vec growth/capacity), so at 392 B/cycle
(full power-of-two padded traces: T=65,536 → ~25.7 MB, T=131,072 → ~51.4 MB,
T=1,048,576 → ~411 MB) it dominates execution RSS.

What later phases read: execution (`step`) needs the full datapath to update
registers/RAM/next-PC; witness generation (`om-circuit::cycle_fields` /
`witness_packed`), Twist/Shout/router builders in `om-prover::prove_execution`
read per-cycle `v1`, `v2`, `rd_val`, `ram_old`, `ram_idx`, `ram_new`, `upc`,
`dynu`, `next_upc`, `rom` columns, and the derived shift/store/route fields.
Every `Datapath` field is a pure function `datapath(row, v1, v2, ram_old)`:
the step already computes it from those exact inputs (the only override is
`rd_val` for `pmul8`, which is kept in the stored trace). The full `Row` is
`Program.rom[upc]` and can be shared by reference/`Arc` instead of copied per
cycle. `ram_new`/`inc`, shift/store route fields and `take` are derivable from
`row`, `v1`, `v2`, `ram_old`.

Design chosen: keep a **64-byte compact TraceRecord**:
`Arc<Row>` (shared row table via VM cache, no per-cycle row copy or per-cycle
row allocation), `v1`, `v2`, `rd_val`, `ram_old`, `upc`, `ram_idx`, `dynu`,
`next_upc`, `rs1/rs2/rd` (3 bytes), with `ram_new()`, `inc()`, datapath-derived
shift/store/take accessors, and `cycle_fields`/prover recomputing
`datapath(&rom, v1, v2, ram_old)` on demand. Expected trace size reduction:
392 → 64 B/cycle = **6.125×** (≈8–10× total RSS reduction including Vec growth
overhead), with identical row/operand values and therefore identical
`cycle_fields`, witnesses and proofs (recompute is the same pure function used
to fill `dp` during `step`).

Baseline `om run` peak RSS on the F-23 production A=24 image (host 12 GiB WSL,
`time -v`, `ulimit -v 7000000`):

| workload | cycles/padded T | baseline peak RSS |
|---|---:|---:|
| hello (`images/js-v1/build/`) | 39,171 / T=65,536 | 80,724 KiB (~78.8 MiB) |
| two-call outbound (temp image) | 78,246 / T=131,072 | 107,320 KiB (~104.8 MiB) |
| loop-heavy `for i=1..=500` sum (temp image, max_cycles 10M) | ~1.05M / T=1,048,576 | 457,324 KiB (~446.6 MiB) |

All baseline proofs/seals are F-23 evidence (`T=65,536` hello proof
385,774 B, V-01 A20 proof 192,886 B); F-24b will verify proof bytes stay
byte-identical.
