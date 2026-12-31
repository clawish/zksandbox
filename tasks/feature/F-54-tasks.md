# F-54 — 0.3.0 release cut

**Status:** F-54a PREP DONE 2026-12-30; **F-54b/c CUT DONE 2026-12-31** — `main` `224c478`, tag `v0.3.0`, npm `@zksandbox/cli@0.3.0`, GitHub release + tarball, official image `image-js-v1-0.1.1`; `js-v1-gc` stayed excluded (local/dev image).
Originally queued 2026-12-25 (review-sweep ruling). **Type:** release/process task;
the cut itself changes no proof/receipt/wire/image bytes.

## F-54a evidence (2026-12-30, `work/f54-release-0.3.0` off `origin/develop c17e450`)

- **Pre-flight gates (base `c17e450`):** V-05 release gate PASS mandatory 11/11
  (P-02 A/T sweep explicitly pending/not counted); `vector-runner.mjs` PASS 102/102
  (78 runtime, 24 explicit gaps); `f16-gc-gate.mjs` PASS
  (`conformance=5 ref_identity=4 pressure=1 reject=3 activation=ok runtime_gc=ok
  real_v1_closure=1 v1_corpus=unchanged`); `engine` + `compiler`
  `cargo test --offline` green; `verifier.wasm` sha256 unchanged
  `3e1f19c39e9ac46a062717cf55c58edb242bca53670e86077a32f18b0ebb54a3`.
  Two local pre-flight blockers fixed in the prep branch: a test-only `RomRows`
  conversion in `zks-circuit::pmul8_program` (`vec![...].into()`), and
  `npm --prefix compiler/tools/bundler ci --offline` for `esbuild` required by
  `zkvm-subset::bundle_stage` (CI installs the same toolchain).
- **Status sweep:** TASKS/PLAN/briefs/README/docs/spec reconciled — F-55/F-53 DONE,
  F-48e closed, F-48e.7 OPEN (not folded in), F-54 current; `docs/overview.md`
  roadmap "next: F-53" corrected.
- **Version bump:** `engine/crates/zks/Cargo.toml`, `engine/Cargo.lock`,
  `packages/cli/package.json` 0.2.1 → 0.3.0 (`node packages/cli/scripts/version.mjs --check`
  passes), `zks --version` and `zks --help` print `zks 0.3.0`; `docs/cli.md` updated.
- **Release notes/changelog:** `RELEASE_NOTES_0.3.0.md` prepared (all requested
  features + honest residuals + pending `js-v1-gc` decision); README status,
  spec §10, TASKS/PLAN updated.
- **Tarball prep:** `SKIP_COMPILE=1 bash packages/cli/scripts/verify-package.sh`
  PASS on the prep commit (version linkage, `npm pack`, clean-install smoke):
  `zksandbox-cli-0.3.0.tgz` sha256
  `ed99ec3a7366f32eda04e4e0425b1304e566df9a6e520bc436176ab33d60634c`
  (244 files, 3.5 MB), `smoke: zks --help OK; verify OK`.
- **Official-record drift resolved in PR #22 review:** `OFFICIAL_IMAGE_BUILD=1
  bash images/js-v1/build.sh` reproduces recorded `image_id=4004b3f9…`, ELF
  `f9d799a1…`, vk `088de8c4…`, but current `compiler_image=28230771…` gives
  `artifact_hash=06b6add0…` vs `js-v1@0.1.0`'s `dcd0d6c3…` (older compiler image
  `573e6a9a…`). Rebuilt with `OFFICIAL_IMAGE_BUILD=1`, wrote `js-v1@0.1.1` /
  `image-js-v1-0.1.1` (same `image_id`; metadata-only bump), updated
  docs/README/spec/init template/workflow comment/release notes;
  `python3 images/official_images.py --check` PASS on the PR head.
- **PR #22 review status-sweep follow-up:** `tasks/feature/F-56-tasks.md` updated
  to reflect F-48e/F-55 DONE, sparse Twist production (~0.022 s CT / ~0.052 s
  batch address rounds; remaining ram twist cycle rounds / WriteLog 0.73 / 3.21 s),
  F-56 as the next speed backlog after the 0.3.0 cut (F-57 PCS, P-13/F-58 Spartan);
  F-56/F-57/F-58 kept OPEN.
- **PR #22 CI:** all 10 checks PASS (bundle-compare, bundle-hash a/b, rust, v01,
  v03, v04, v05, vectors, verifier); V-05 mandatory 11/11, vectors 102/102,
  verifier `3e1f19c3…` unchanged.
- **Not performed:** no merge to `main`, no `v0.3.0` tag, no npm publish, no GitHub release.
  `js-v1-gc` stays out of `images/official-images.json`; exact files/workflow to ship
  it are flagged in `RELEASE_NOTES_0.3.0.md`.


## F-54b/c evidence (2026-12-31, main `224c478`)

- `main` fast-forward `71555fa` → `224c478` (tree identical to approved PR head `8a31a1f`);
  tag `v0.3.0`; GitHub release `v0.3.0` with `zksandbox-cli-0.3.0.tgz`
  (published npm tarball; sha1 `2f8fb56a3b115c9ea015841e0cb12313280c09a7`,
  sha256 `061a035b3cdb2ccd73e876fa483ea245f4fc057ae67a0c451afabf922a5447b8`, 244 files).
- Publish workflow run `52882409949` green: `@zksandbox/cli@0.3.0` on npm (latest, time
  `2026-12-31T02:02:17Z`, provenance published) and official image release
  `image-js-v1-0.1.1` (record, manifest, OFFICIAL_IMAGES.md, ELF, vk, artifact, `.zksimg`).
- Verified: `python3 images/official_images.py --check` PASS for `js-v1@0.1.1` (after local
  pinned rebuild: compiler_image `28230771`, artifact_hash `06b6add0`); clean-install smoke
  `zks --version` = `zks 0.3.0`, `zks --help`, `zks verify` OK; main CI run `52882409891`
  green at `224c478`; main `publish` run `52882409949` green.
- `js-v1-gc`: owner decision deferred; stays a local/dev image, excluded from
  `images/official-images.json`.
- F-48e.7 remains OPEN; P-02 A/T sweep remains pending/not counted; F-49d/F-49e next.

## Order

After F-55 and F-53 (F-48e .1–.6 DONE 2026-12-30; `ram` is the documented total
process resident-memory cap for A=24 CT/batch, enforced at runtime by F-48e.6).
Before F-49d/F-49e.

## Pre-flight (F-54a — DONE 2026-12-30; see evidence above)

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
  gate, doctor minimum-pool warning (F-51). `ram` is the total process resident-memory cap
  for A=24 CT/batch (F-48e.6 landed 2026-12-30; runtime enforcement aborts an
  over-budget run with the explicit memory-cap error and no proof).
- spec §10 changelog entry; TASKS/PLAN tick with evidence.

## Constraints

- The cut itself changes no proof/receipt/wire/image bytes; `verifier.wasm`
  sha256 `3e1f19c3…ebb54a3` unchanged.
- `ram` is the total process resident-memory cap for A=24 CT/batch (F-48e.6
  closed 2026-12-30; spec §1.2 governs); keep the honest residuals (OS page
  cache for paged I/O outside `ram`, untracked resident pages bounded by
  RSS/peak-RSS sampling at phase marks and allocation checkpoints,
  informational performance overhead, Windows file-ext left to F-42).
- The default gc-script proof (T=8,388,608) decision point: under F-48e.6 it
  clean-refuses at `512m/10g` (195.52 s, RSS 521.2 MiB,
  `accounted=572072675`, `budget=570425344`, `requested=33554432`) and
  `1g/10g` (189.65 s, RSS 935.1 MiB, `accounted=1107299578`,
  `budget=1107296256`, `requested=262144`) on the 8 GB box, status 1,
  gate 4/4, with the explicit memory-cap error, no proof/instance, scratch
  empty (dense prover temporaries exceed the cap; warning/refusal accepted);
  a separate owner decision on the default script's RAM requirement, not a
  0.3.0 blocker.
