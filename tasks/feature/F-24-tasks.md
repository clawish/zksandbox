# F-24 — bounded execution memory: compact trace records / trace storage

**Status:** parked (system-level optimization). **Type:** feature.

## Job

`om run` / prover `execute` keeps one `TraceRecord` per executed cycle; measured
≈420 B/cycle (P-05) — 4.19M cycles ≈ 1.7 GiB, 100M cycles ≈ 42 GiB. Lines of
code don't matter; cycles do. Shrink or bound the per-cycle storage so normal
scripts fit comfortably and long scripts don't blow up:
target ≥5× fewer bytes/cycle (≥2 GiB/Gcycle → ≤0.4 GiB/Gcycle) without changing
execution semantics, witness generation or proof statements.

## Read first

- `spec/notes/p05-dense-vs-trace.md` (trace vector = om run memory; ~420 B/cycle)
- `spec/notes/p04-hello-memory.md` (§1 curves), `spec/notes/p03-out-of-core.md`
- `backend/crates/om-isa/src/bytecode.rs` (`TraceRecord`, `Row`),
  `backend/crates/om-prover/src/prove.rs` (`execute`, witness generation),
  `backend/crates/om-prover/src/memtrace.rs` (`OM_TRACE`)
- `spec/zksandbox.md` §4.1–§4.3 (determinism, metering)

## Deliverables (slices F-24a/b/c, one commit each)

- [ ] **F-24a — measure & design.** Exact `size_of::<TraceRecord>()`/field
      contributions; what later phases actually read (`witness`, component
      witnesses, twists) vs what is derivable; pick a compact representation
      (bit-pack/derive/drop redundancies; SoA columns; per-cycle op+operand
      stream) or bounded storage (stream trace to scratch, consume once).
- [ ] **F-24b — implement.** Apply the representation; keep witness derivation
      and proof statements identical (same proof/receipt bytes for identical
      runs, verified against pre-change fixtures where possible). No change to
      `steps_used`/`T` semantics.
- [ ] **F-24c — evidence.** Measure bytes/cycle and peak RSS before/after on
      hello, outbound and a loop-heavy script (A=24); confirm proofs still
      verify (om verify / backend / F-08 wasm) and all strict gates stay
      green; evidence `spec/notes/f24-trace-storage.md`; TASKS/PLAN updates.

## Constraints

- No change to wire statement/wire/receipt semantics; no change to T/padding
  rules; no host-side substitutes for attested runtime state.
- Preserve exact witness/proof behavior (proof bytes should not change unless
  a spec ruling allows it); if representation change would alter proof bytes,
  stop and report.
- Measure on the 8 GB box when the local exec cap interferes; no A=26/28 proofs.

## Acceptance

Measured ≥5× reduction in bytes per executed cycle (or bounded/streamed
storage) with identical proofs and receipts; evidence recorded; gates green.
