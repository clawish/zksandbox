# P-05 — dense 2^A vs trace witness (report)

Probe: `tasks/probe/P-05-tasks.md`. Sources: `om run` RSS curves (P-04),
`OM_TRACE=1 om prove` phase profile at A=20 / T=2^20 (P-03 note), and the
backend code (`om-sdk::execute`, `om-prover::execute`, `om-isa::TraceRecord`).

## Finding 1 — `om run` memory is the trace vector, not the dense witness

`om-sdk::execute` → `om_prover::execute` → `VirtualMachine::run_padded_with_min`
returns `Execution { trace: Vec<TraceRecord>, ... }`; the prover's dense RAM/ROM
witness is built later in the **witness** phase of `prove`, not in `execute`.
`TraceRecord` embeds a full `Row` plus ~20 fields (operands, RAM before/after,
datapath intermediates, …) — hundreds of bytes per executed cycle.

Measured consistency:
- A=20 prove `OM_TRACE`: execute peak 444.2 MiB at T=1,048,576 rows →
  **~444 B/row** (includes other exec state).
- A=24 `om run` hello: 1.59 GiB for ≈3.82M executed cycles → **~430 B/row**.
- Same curve explains all P-04 numbers: outbound 11M cycles → 6.49 GiB (flat
  after completion because the vector stops growing).

So the P-04 "hello floor" is **Htrace = cycles × ~420 B**, dominated by startup
cycles (3.82M → 1.59 GiB), not by A. This corrects the P-04 guess that dense
was the likely dominant term for `om run`.

## Finding 2 — dense 2^A appears in the prove path's witness phase

`OM_TRACE` A=20 T=2^20: execute 444 → **witness 701 MiB (+257)** →
component witnesses 777 → commit 1,172 → **pcs open 1,818**.

P-02's A-sweep (same T) showed A=24 vs A=20 adds **≈1.68 GiB**, i.e. the dense
term is ≈1.7 GiB at A=24 vs ≈0.1 GiB at A=20 (16×, matching 2^A). So on the
prove path at A=24 the picture is roughly: trace-heavy execute ≈ Htrace(T),
witness adds dense(2^A) + component witnesses, commit and pcs-open add their
tables (largest single transient at A=20 is pcs-open +646 MiB).

## Finding 3 — addressability (can the dense table be chunked?)

The dense RAM/ROM witness is per-address over `2^A` slots (`ram_idx` is a plain
index in trace records; the circuit RAM window is contiguous `RAM_BASE +
8·ram_idx`). It is therefore block-addressable: an implementation can process
`[x, x+B)` chunks with a chained running product/sum. That makes chunking /
disk-backed scratch (P-03) structurally plausible, but it is a prover/circuit
change — not a flag on today's code.

## Levers this isolates

1. **Cut executed cycles** (F-21 startup: 3.82M → <1M) → trace drops
   1.59 GiB → <0.4 GiB on `om run`, plus the same saves padded T and proof time.
2. **Shrink `TraceRecord`** (hundreds of bytes/cycle! the single largest
   per-cycle constant) — e.g. compact/bit-pack fields, derive v2/rd_old, split
   into SoA columns. Even 2× smaller halves all execution and witness-phase
   memory.
3. **Dense term at A=24 (~1.7 GiB in witness phase)** — chunk / stream via
   prover scratch (P-03), or sparse/unused handling (needs backend design).
4. `pcs open` and `commit` phase tables (P-03) are the main *prove* transients.

## Open question (for P-03)

Whether the backend's witness vectors for RAM/ROM are already column-arrays that
can be written directly to scratch per address block, or are interleaved structs
that require a layout change.
