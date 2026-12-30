# F-54 — 0.3.0 release cut

**Status:** OPEN (queued 2026-12-25, review-sweep ruling). **Type:**
release/process task; the cut itself changes no proof/receipt/wire/image bytes.

## Order

After F-48e .2–.5 and F-53 — or by owner ruling if F-48e slips past the cut
(then 0.3.0 ships with the documented **interim** `ram` wording and F-48e
continues on 0.3.x). Before F-49d/F-49e.

## Pre-flight (F-54a)

- develop green at the cut commit: V-05 release gate PASS (mandatory 11/11;
  only the P-02 A/T sweep stays pending/not counted), vector runner 102/102,
  `f16-gc-gate` PASS, engine + compiler workspace `cargo test --offline` green.
- Status sweep: no task-brief/TASKS/PLAN/README/docs contradictions (the
  2026-12-25 review fixed roadmap order, F-53 docs wording, F-05b closure,
  default gc-script deferral — do not reintroduce them).
- Owner decision: does the gc image (`js-v1-gc`, language spec 2.0.0) ship as
  an official image record in 0.3.0, or stay a local/dev image until after the
  cut? If shipping, publish its official record + release asset via the F-46
  flow (`images/official_images.py --write` + publish workflow) before tagging.

## Cut (F-54b)

- Version bump: CLI + engine crates 0.2.1 → 0.3.0; `zks --version` prints
  `zks 0.3.0`; changelog/release notes updated.
- Merge develop → main at the cut commit; tag `v0.3.0`; GitHub release with
  tarball (+ image records per the F-54a decision); npm publish via Trusted
  Publishing (`@zksandbox/cli@0.3.0`).
- Verify: npm shows `0.3.0` latest; clean-install smoke (`zks --version`,
  `zks --help`, `zks doctor`); V-05 gate PASS on the exact main commit; main
  CI green.

## Records (F-54c)

- README/docs status + 0.3.0 release notes: deterministic GC (F-16 family),
  `zks image` manager (F-47), F-52 real-image closure fix, V-02b lowering
  gate, doctor minimum-pool warning (F-51). `ram` stays documented interim
  unless F-48e.5 has landed.
- spec §10 changelog entry; TASKS/PLAN tick with evidence.

## Constraints

- The cut itself changes no proof/receipt/wire/image bytes; `verifier.wasm`
  sha256 `3e1f19c3…ebb54a3` unchanged.
- Do not present `ram` as a hard resident cap unless F-48e.5 and F-48e.6 close
  before the cut (spec §1.2 transitional note governs). F-48e.6 runtime
  enforcement is implementation-ready (local WSL2 clean-refusal evidence),
  awaiting Arche 8 GB-box confirmation before `WARN` -> `PASS` / DONE.
- The default gc-script proof (T=8,388,608) is an explicit F-48e.5 decision
  point, not a 0.3.0 blocker.
