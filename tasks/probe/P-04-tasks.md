# P-04 — hello-world memory cost breakdown and optimization levers (probe, report only)

**Status:** in progress (Arche) — report-only. **Type:** probe.

## Job

A hello-world production image currently costs ~1.7 GiB of host RAM just to execute
(`om run` at the required `max_cycles = 4,194,304`) and ~6.0 GiB when the F-12b test
raises the bound to 20,000,000; the real proof at T=2^22 peaks ~6.95 GiB. Measure where
that memory goes and rank concrete levers. This is a measurement/report probe, not an
implementation.

## Read first

- `spec/notes/f12-runtime-integration.md` (proof RSS 6,954.1 MiB at T=2^22; integration
  test numbers), `spec/notes/p02-sweep.md` (A-dependent dense witness, T scaling)
- `spec/zksandbox.md` §3.1 (A window, ceilings), §4.3 (metering/cycles), §9 Q12
- `images/js-v1/` (runtime ELF 61,144 B; init SHA-384 over artifact ≈ 3.82M RV64I cycles)
- `images/js-v1/test_runtime_integration.py` (`max_cycles` settings)
- `backend/crates/om-prover/src/prove.rs`, `om-mosaic`/circuit witness allocation

## Deliverables

- [ ] Report `spec/notes/p04-hello-memory.md`:
      (a) measured peak RSS vs `max_cycles` for `om run` of the production hello image
          (e.g. 4.19M / 6M / 8M / 20M) showing whether memory scales with the bound or
          with actual executed cycles, and whether `om run` preallocates to the bound;
      (b) split of that memory: backend dense RAM/ROM witness (2^A term) vs trace
          witness (T term) vs runtime-init cycles (SHA-384 over the 61 KB ELF) vs
          `om` harness overhead;
      (c) real proof peak RSS at T=2^22 split the same way (use P-02/F-12 data plus a
          targeted measurement if needed);
      (d) the minimum `max_cycles` the outbound/call-depth scripts actually need (why
          the test uses 20M vs the ~3.82M init + script cost).
- [ ] Ranked lever list with estimated savings and risk:
      1. runtime startup cycles — SHA-384 over the artifact (hash faster? smaller ELF?
         precomputed digest + in-guest verification trade-off), reduce 3.82M → smaller T;
      2. cycle-metering accuracy (conservative runtime counter headroom vs real cycles);
      3. test/tooling sizing — allocate to actual cycles, not the `max_cycles` bound;
      4. A/dense term — sparse/unused-address handling, layout changes, or lower A with a
         packed low-A ELF layout (cf. `images/js-v1-a20/`);
      5. prover scratch / out-of-core (P-03) for dense + trace terms.
- [ ] Clear recommendation of which task to do first, with expected RSS/time deltas and
      the files/areas each touches.

## Constraints

- Measurement-only; throwaway scripts allowed, no production code changes without a
  follow-up feature task.
- Bound memory/disk usage; if the host cannot run a point, record the limit rather than
  faking numbers.
- No A=26/A=28 proofs on a constrained host; use the A=24 production image and the 8 GB
  box when more RAM is needed.

## Acceptance

Report contains the RSS-vs-max_cycles measurements, the memory split, the minimal cycle
needs, and a ranked, quantified optimization list with a first recommendation.
