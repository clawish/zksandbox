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


## F-24b — compact trace implementation

- `TraceRecord` is now **64 bytes** (asserted by
  `om-isa/tests/isa.rs::trace_record_is_compact_64_bytes`):
  `Arc<Row>` + `v1/v2/rd_val/ram_old` (four `u64`) + `upc/ram_idx/dynu/next_upc`
  (four `u32`) + `rs1/rs2/rd` (three `u8`). `row_arcs` in `VirtualMachine`
  lazily caches one `Arc<Row>` per executed `upc`, so ROM rows are shared and
  never copied per cycle (no per-cycle allocation).
- Removed per-cycle `Row` copy, full `Datapath` (`dp`), `rd_old`, `ram_new`,
  `inc`, `shift_kind/amt/src/out`, `store_width/off/src`, `take` fields.
  Accessors recompute the exact pure function
  `datapath(row, v1, v2, ram_old)` (and `ram_new` via `store_apply`,
  `inc = ram_old ^ ram_new`); `om-circuit::cycle_fields` and
  `om-prover::prove_execution` consume the same values as before; `rd_val`
  (including the `pmul8` override) is stored in the trace.
- No change to instruction semantics, step counter, `T`/padding rules, witness
  bits, proof statement or wire/receipt format. Cheating-prover tests were
  adapted only where they mutated removed derived storage (`dp.y` -> mutate
  `v1`; shift accessors).

### Proof/receipt identity

- V-01 A=20 live proof after F-24b: `proof_bytes=192886`,
  `proof_sha384=763abc102c12d544e974d658fafdccc5e40bc881b5aa82fc8a6380c1011beceaee960cacbec5256e5d4c5cecef557d56`,
  `instance_sha384=f39d6f934af07dbbc849933c2ddf94477a94323390bf8b29702f50abb7fe116d394f28e75c727e2dd164445256dce2bd`,
  `receipt_sha384=31111faa003b1df2e2a69e00cff2034b9edc67dbf3797884ee7a1e23b2f7dc81637fb8cf4fa796a1dbbf666f94c51186`
  — byte-identical to the F-23c evidence/fixtures; `om verify`,
  `zkvm-backend::verify` and F-08 wasm all OK, tamper `VR-B6`.
- Production A=24 live proof (`images/js-v1/`, T=65,536) after F-24b has
  identical `proof_bytes=385774`, `proof_sha384=746559e35761107b896ea60b4a3eb16eb1a94f75e0236641ee95c18527f58c6298e8a7f24876dabe37b470b96e2b867b`,
  `instance_sha384=7958862422617ec0694d993c7a565cf90bb04168d5bb9df33721045196482bd18e7d078cdb158cd29d81b31e3fa3a74f`,
  `receipt_sha384=9ed1c60975ba33026f4fe84444f7cab384df702072fcc15ca0cb9f0df2c2a678a8b0902518d92f274f6e0722654fd8b5`
  and all verifier results/tamper `VR-B6`; proof RSS 2,152.8 MiB, wall 13.3 s
  vs 2,157.8 MiB / 12.7 s baseline (proof RSS dominated by dense/witness, not
  the execution trace).

## F-24c — measurements and gates

`om run` peak RSS on the same F-23 production image/regions before vs after F-24b
(A=24, host 12 GiB WSL, `/usr/bin/time -v`, `ulimit -v 7000000`):

| workload | padded T | before | after | reduction |
|---|---:|---:|---:|---:|
| hello | 65,536 | 80,724 KiB (~78.8 MiB) | **63,552 KiB (~62.1 MiB)** | 1.27× (-17,172 KiB) |
| two-call outbound | 131,072 | 107,320 KiB (~104.8 MiB) | **66,008 KiB (~64.5 MiB)** | 1.63× (-41,312 KiB) |
| loop-heavy `for i=1..=500` (max_cycles 10M) | 1,048,576 | 457,324 KiB (~446.6 MiB) | **121,856 KiB (~119.0 MiB)** | **3.75× (-335,468 KiB)** |

Per-cycle trace storage itself drops **392 B → 64 B = 6.125×** (acceptance
target ≥5×); padded trace vectors e.g. T=1,048,576 go from ~411 MB to ~67 MB.
The `om run` peak includes ~45–55 MiB fixed process/binary/witness overhead,
which bounds the whole-process RSS ratio for small traces; the large trace
reduction is visible at the loop workload (RSS 446.6 → 119.0 MiB).

- Tests: `cargo test -p om-isa` (including size assertion) 8+22 passed;
  `cargo test -p om-circuit -p om-prover` passed in the combined run before the
  long om-verifier fuzz suite (om-verifier `protocol` 19/19 passed; existing
  fuzz suite was not counted here). V-01 A20 and production A24 proofs verify
  byte-identically across all three verifier paths.
- Strict gates: F-12b runtime suite, A20 test, v1 vector runner **102/102**,
  F-20 gate, V-02…V-05 release gate **10/10** after rebuilding the deterministic
  `verifier.wasm` (sha256 `d0f6ede8…a484`, semantics unchanged) and refreshing
  the verifier-README/V-05 hash references. No A=26/A=28 proofs; no wire or
  receipt changes.
