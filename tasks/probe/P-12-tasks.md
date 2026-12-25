# P-12 — sparse address-round Twist sumcheck probe

**Status:** DONE 2026-12-26 — **GO** (probe commit `ff44121`; report
`spec/notes/p12-sparse-twist.md`). Originally opened OPEN 2026-12-25 (owner,
after the ram-twist timing probe). **Type:**
probe / benchmark (report only); no production behaviour, proof, receipt, T,
image or wire change. Report: `spec/notes/p12-sparse-twist.md`; probe code
isolated or feature-gated (not the default prover path).

## Why

The 2026-12-25 ram-twist timing probe (box, commit `e5ec55a`, temporary
`ZKS_TWIST_TIMING`) found:

- echo (T=8,192): `twist_prove_m0` 10.72 s; address rounds 10.40 s; **scan/eval
  9.35 s**, round 0 alone 5.39 s; fold 0.51 s; vtab init 0.54 s.
- credit-transfer (T=262,144): `twist_prove_m0` 10.81 s; address rounds 9.99 s;
  **scan/eval 9.30 s**, round 0 alone 5.22 s; fold 0.51 s; vtab init 0.18 s.

The address-round summand is

`acc = Σ_x β[x] · ht[x] · (vt + φ[x]) + β[p] · hp · inc0`,
`vals[t] = eq0 · acc`

so if all `hist` entries of a pair are zero, that pair contributes nothing.
`hist` is built only from `view.entries(0, x)` (touched addresses, support ≤
distinct addresses accessed), and `vtab` is `M_0~` (initial memory mostly zero)
plus active write overrides. Yet the dense and F-48e.3 paged implementations
materialise `2^24`-entry tables and scan all `2^(a-r-1)` pairs in every address
round (8.4M pairs in round 0 at A=24), spending seconds on mostly-zero terms.

## Job

1. **Prototype a sparse address-round sumcheck** for the A>=24 Twist prover
   (feature-gated/isolated probe path, not default):
   - sparse maps for `hist[x]` nonzero entries and for the `vtab`/needed `M_0`
     values (missing entries = 0; fetch initial memory only where needed, using
     the pinned slice or address-sorted loader);
   - per round, group active keys by folded parent `i = k >> 1`; evaluate only
     pairs where a nonzero `hist` term exists (other pairs provably contribute
     zero); accumulate the same four field evaluations `ev[0..4]`; fold active
     entries with `(1+chal)·v_lo + chal·v_hi` and drop zeros; repeat all `a`
     rounds; produce the same final MLEs (`eq0`, `vtab_mle`, `inc0`,
     `hist` MLEs);
   - preserve the exact sumcheck polynomial, transcript messages and verifier/
     proof format; only the evaluation strategy changes.
2. **Correctness first:** sparse proof bytes must be byte-identical to the
   current paged/dense baseline for echo, credit-transfer T=262,144 (and batch
   T=2^20 if resources allow), with `zks verify OK`. If sparse evaluation cannot
   reproduce exact messages/MLEs, report the algebraic obstacle (e.g. sibling
   `vtab`/`M_0` handling) honestly — a negative result is a valid probe result.
3. **Measure** active support sizes and active pairs per round, and timings
   (round 0 vs rest, fold, setup) for echo and CT (batch if feasible): sparse vs
   dense/paged wall, `ram twist` time, peak RSS, proof sha256. Note whether
   sparse evaluation still needs the 768 MiB tables at all or only bounded maps.
4. **Verdict:** GO/NO_GO + risks, migration plan and effort estimate if GO.
   If GO, state how it interacts with F-48e paging/memory cap (does Twist still
   need paged tables or does sparse remove them?).

## Deliverables

- Probe code isolated/feature-gated; report `spec/notes/p12-sparse-twist.md`
  with measurements, proof identity, verdict; TASKS/PLAN update.
- No production gate changes required unless the probe adds a harmless test.

## Constraints

- No production default behaviour change; no proof/receipt/T/image/wire change;
  do not land sparse evaluation in the production prover inside this probe.
- Same Twist formula/transcript as current prover; only sparse evaluation.
- Box/8 GB: sleep box after; bound memory; avoid OOM; report honest negatives.
