# zksandbox 0.3.0 — release notes

> **Released 2026-12-31.** `develop` → `main` fast-forward at `224c478`; tag `v0.3.0`;
> `@zksandbox/cli@0.3.0` published to npm (Trusted Publishing); GitHub release `v0.3.0`
> with the CLI tarball; official image `js-v1@0.1.1` (`image-js-v1-0.1.1`) released.
> No proof / receipt / wire / image / verifier byte change. `js-v1-gc` remains a local/dev
> image (excluded from the official record).

## Highlights

- **Deterministic guest GC (F-16 family, F-16e cleanup).** AOT script-heap bridge and real
  `js-v1-gc` image (language spec 2.0.0, `zkvm-gc::RawGc`). The strict conformance gate
  (`compiler/tools/f16-gc-gate.mjs`) builds and runs real GC ELFs (no JS collector mirror):
  `conformance=5 ref_identity=4 pressure=1 reject=3 activation=ok runtime_gc=ok
  real_v1_closure=1 v1_corpus=unchanged`; pressure-vector GC proof verified on the 8 GB box.
  `js-v1-gc` stays a **local/dev image** in 0.3.0 — see "Pending owner decision" below.
- **`zks image` manager + official image index (F-47).** `list/add/info/use/remove` over
  `images/official-images.json` with local fake-index override (`--index` / `ZKS_IMAGE_INDEX`),
  canonical `ZKSIMG01` bundle verification (manifest sha256, `image_id`, ELF, vk,
  `artifact_hash`, artifact meta/payload), local store `~/.zksandbox/images/<image>/<release>/`.
  The bundled `js-v1` offline default keeps `image_id=4004b3f9…e28a` (ELF `f9d799a1…`,
  vk `088de8c4…`); its human release label is refreshed to `js-v1@0.1.1` /
  tag `image-js-v1-0.1.1` for the current compiler artifact hash `06b6add0…`
  (see "Official record drift resolved" below).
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

## Proof identity and verifier

- Pinned proofs unchanged: echo `f02980aaca0952f51a87820eacd479b5face24e34040b136a921a2fc532d3a54` (247,342 B),
  CT `0e70358d43a15e77786b6b6a8e209e89bd5de8c46c8ac616922ed134fcbe9985` (467,670 B),
  batch `6dab38600420dd16766d9eb59fce3f5ccd91aacd24b81f0da3fbb998844f38ea` (569,414 B);
  standalone `zks verify OK` and `zks run` receipt seal == proof hash.
- `verifier.wasm` sha256 unchanged: `3e1f19c39e9ac46a062717cf55c58edb242bca53670e86077a32f18b0ebb54a3`.
- V-05 release gate **PASS mandatory 11/11**; only P-02 A/T sweep stays PENDING/not counted.
- Vector conformance **102/102** (78 runtime, 24 explicit gaps); CLI **17/17**.

## Honest residuals

- **F-48e.7 (OPEN, separate follow-up):** `zks run` on CT at `--ram 256m`/`512m` exceeds
  `ram + 32 MiB` by ~0.5–1.2 MiB from in-process verifier resident pages after proving
  (reproduced on base `403e41b` and F-55; `zks prove` <= 165 MiB, `zks run --ram 1g` OK).
  F-54a does not fold it into the cut; decision on documented `run` headroom vs charging
  verifier pages + deterministic test remains a follow-up.
- **Default gc-script proof (T=8,388,608) clean-refusal:** under F-48e.6 on the 8 GB box it
  ends in `clean_refusal`, status 1, gate 4/4, explicit `[memory] ram memory cap exceeded`,
  no proof/instance, scratch empty, at `512m/10g` (195.52 s, RSS 521.2 MiB,
  `accounted=572072675`, `budget=570425344`, `requested=33554432`) and `1g/10g` (189.65 s,
  RSS 935.1 MiB, `accounted=1107299578`, `budget=1107296256`, `requested=262144`). Dense
  prover temporaries (mosaic split tables, sorted write-log/compact-witness tables) exceed
  the cap; the warning/refusal is accepted and a separate owner decision on the default
  script's RAM requirement is not a 0.3.0 blocker.
- **F-48e residuals:** OS page cache for paged I/O outside `ram` (RSS bounded by sampling),
  untracked resident pages bounded by RSS/peak-RSS sampling at phase marks and 8 MiB
  allocation checkpoints, informational performance overhead (no wall-time acceptance limit),
  Windows file-ext left to F-42.
- **F-55 residuals:** density worst case (large `hist` support or uniform dense `M_0` above
  `SPARSE_VTAB_MAX_ENTRIES`) falls back to bounded dense/paged address rounds; in-memory RSS
  variance, no fixed in-memory RSS multiplier claimed.
- **P-02 A/T sweep** remains pending and explicitly not counted in the V-05 gate.
- **Official record drift resolved (PR #22 review, no image byte change):**
  `OFFICIAL_IMAGE_BUILD=1 bash images/js-v1/build.sh` reproduces the recorded
  `image_id=4004b3f9…`, ELF sha256 `f9d799a1…` and vk sha256 `088de8c4…`, but the
  current `compiler_image=28230771…` yields `artifact_hash=06b6add0…` whereas
  `js-v1@0.1.0` recorded `dcd0d6c3…` (older `compiler_image=573e6a9a…`). The
  human release label was bumped to `js-v1@0.1.1` / tag `image-js-v1-0.1.1` via
  `python3 images/official_images.py --write --version js-v1@0.1.1`, and
  `python3 images/official_images.py --check` now PASSes on the PR head (publish
  workflow's `--check` step unblocked). `js-v1@0.1.0` stays the immutable 0.2.1
  release label; no manifest/image/ELF/vk/proof/wire/verifier byte changed.

## Pending owner decision: does `js-v1-gc` ship as an official image record in 0.3.0?

Not shipped / excluded from `images/official-images.json` for now; `js-v1-gc` remains a local
build (`images/js-v1-gc/build.sh`, language spec 2.0.0). If the owner rules **ship**, before
tagging `v0.3.0` we must run the F-46 flow on the cut commit:

1. Add the `js-v1-gc` official record to `images/official-images.json` and
   `images/OFFICIAL_IMAGES.md` via `python3 images/official_images.py --write` (then `--check`).
2. Build the deterministic `ZKSIMG01` asset with
   `python3 images/image_bundle.py --image js-v1-gc --output images/js-v1-gc/build/<TAG>.zksimg`.
3. Extend `.github/workflows/publish.yml`'s official-image release step (currently hardcodes
   `images/js-v1/build.sh`, `images[0]`, and `images/js-v1/build/*` assets) to build and
   attach the `js-v1-gc` `manifest.json`/`vk.bin`/`runtime.elf`/`artifact.bin`/`<TAG>.zksimg`
   assets and verify non-drift. `packages/cli/scripts/stage-assets.sh` already stages every
   image recipe's sources, and the image index copy picks up the new record automatically.
4. Re-run V-05 image reproducibility (`V-05b`) and `python3 images/official_images.py --check`.

## Final cut (F-54b — DONE 2026-12-31)

`develop` → `main` fast-forward at `224c478`; tag `v0.3.0`; GitHub release `v0.3.0` with
`zksandbox-cli-0.3.0.tgz` (npm-published tarball, sha1 `2f8fb56a3b115c9ea015841e0cb12313280c09a7`,
sha256 `061a035b3cdb2ccd73e876fa483ea245f4fc057ae67a0c451afabf922a5447b8`, 244 files, 3.5 MB);
publish workflow run `52882409949` green: `@zksandbox/cli@0.3.0` on npm (latest, published
2026-12-31T02:02:17Z) and official image release `image-js-v1-0.1.1` (record, manifest, ELF,
vk, artifact, `.zksimg`); `python3 images/official_images.py --check` PASS for `js-v1@0.1.1`;
main CI run `52882409891` green at `224c478`; clean-install smoke (`zks --version` = `zks 0.3.0`,
`zks --help`, `zks verify` OK) PASS.
