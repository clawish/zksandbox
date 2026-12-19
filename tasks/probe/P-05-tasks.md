# P-05 — dense 2^A witness vs trace witness isolation (probe, report only)

**Status:** in progress (Arche). **Type:** probe.

## Job

P-04 showed `om run` memory follows executed cycles (~0.4–0.6 KiB/cycle) and that
hello's 1.59 GiB floor is startup-driven; P-02 inferred an A-dependent dense
RAM/ROM witness of ≈1.68 GiB (A=24 vs A=20 at T=2^18, prove path). Isolate, with
measurements, how much of (a) `om run` and (b) `om prove` peak RSS is the dense
2^A table vs trace rows, and whether the dense table is addressable in blocks.

## Read first

- `spec/notes/p04-hello-memory.md`, `spec/notes/p02-sweep.md`, `spec/notes/p03-out-of-core.md`
- `backend/crates/om-prover/src/memtrace.rs` (OM_TRACE phase marks), `prove.rs`
- `probes/p02-sweep/run_sweep.py` (A/T sweep shape)

## Deliverables

- [ ] Measurements `spec/notes/p05-dense-vs-trace.md`:
      - A-variant experiments at fixed T (A=16/20/24) for `om run` and/or `prove`
        with a minimal ELF (or via the OM_TRACE heap peak per phase);
      - separate dense-RAM/ROM witness bytes from trace/permutation witness bytes
        (allocation phase inspection or targeted instrumentation);
      - report peak RSS and live-heap for each term at A=24.
- [ ] Answer whether dense is chunk-addressable (contiguous 2^A domain) and what
      block size would bound RSS; implications for P-03/F-06b.
- [ ] No production changes; report-only.

## Constraints

- No A=28 proofs; use the 8 GB box when local cap interferes; bound memory.
- Report-only; throwaway instrumentation allowed.

## Acceptance

Measured split of dense vs trace in `om run` and `prove`, with the dense block
size/chunkability answer and implications for P-03.
