# zksandbox 0.3.0 — release notes

Released 2026-12-31.

## Highlights

- **Deterministic guest GC (F-16 family, F-16e cleanup).** AOT script-heap bridge and real
  `js-v1-gc` image (language spec 2.0.0, `zkvm-gc::RawGc`). The strict conformance gate
  (`compiler/tools/f16-gc-gate.mjs`) builds and runs real GC ELFs (no JS collector mirror):
  `conformance=5 ref_identity=4 pressure=1 reject=3 activation=ok runtime_gc=ok
  real_v1_closure=1 v1_corpus=unchanged`; pressure-vector GC proof verified on the 8 GB box.
  `js-v1-gc` ships as a local/dev image in 0.3.0 (not an official image record).
- **`zks image` manager + official image index (F-47).** `list/add/info/use/remove` over
  `images/official-images.json` with local fake-index override (`--index` / `ZKS_IMAGE_INDEX`),
  canonical `ZKSIMG01` bundle verification (manifest sha256, `image_id`, ELF, vk,
  `artifact_hash`, artifact meta/payload), local store `~/.zksandbox/images/<image>/<release>/`.
  The bundled `js-v1` offline default keeps `image_id=4004b3f9…e28a` (ELF `f9d799a1…`,
  vk `088de8c4…`); its human release label is refreshed to `js-v1@0.1.1` /
  tag `image-js-v1-0.1.1` for the current compiler artifact hash `06b6add0…`
- **F-52 real-image closure fix.** Closure/call handling fixed in the real `js-v1` image recipe,
  closing V-05's last gated step (V-05 release gate now **PASS mandatory 11/11**).
- **V-02b lowering golden gate.** `zkvm-subset` lowering suite including
  `golden_hash_corpus_and_deterministic_metadata` is now part of the release gate.
- **F-51 `zks doctor` minimum-pool warning.** Doctor derives the recommended minimum host pool
  for the active/default image from `zkvm-receipt::prover_budget` and prints a non-fatal
  `memory fit: WARN` when `ram + scratch` is below it; the pre-proof admission refusal remains
  the authoritative hard gate.
- **F-48e.6 runtime `[memory] ram` cap — F-48e closed.** `ram` is the **total process
  resident-memory cap** for A=24 CT/batch: peak RSS/VmHWM <= `ram` + 32 MiB documented fixed
  allowance, OS page cache for paged I/O outside `ram`, `scratch` is disk capacity, no cgroup
  required. Option C explicit paging over one bounded `zks-paged` cache, direct anonymous mmap
  for >=1 MiB, `ACCOUNTED` from process start, reserve-before-allocate, RSS/VmHWM sampled at
  phase marks and allocation checkpoints. On over-budget the process aborts with
  `out-of-model host failure: [memory] ram memory cap exceeded ...` naming `ram` and the
  budget, non-zero exit, no proof/instance/receipt.
- **F-55 sparse Twist address-round production migration (P-12 GO).** Density-guarded sparse
  address rounds for `a >= 24`, bounded paged/dense fallback, direct sparse `M_0` seeding,
  optimized linear pair merge + deterministic parallel active-pair evaluation; 768 MiB
  `hist`/`vtab` backing tables removed from the sparse default; single test-only dense A/B
  switch under `test-policy-switch` (`ZKS_FORCE_DENSE_ADDRESS_ROUNDS`). F-48e hard cap unchanged.
- **F-53 optional host wall-clock timeout.** `[run] timeout` (default **300s**, `"0"`/`0`
  disables; seconds or `s`/`m`/`h` suffix) and `--timeout <duration|0>` on `run`/`prove`/
  `prerun`; precedence `--timeout` > config > default. Added to `zks init` template and shown
  with source by `zks doctor`. On expiry: `error: host run timed out after <n>s; no proof and
  no receipt produced`, exit 124, no partial proof/instance/receipt, clean scratch; armed only
  around in-process execution/proving. `zks verify` has no timeout; `--max-t` remains the
  deterministic cost cap.
