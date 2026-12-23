# F-05b — CI-reproducible runtime image build (DONE)

**Status:** **DONE 2026-12-24** — delivered via F-45 (pinned toolchain + two-checkout repro) and F-46 (official-image build/record check in the publish workflow); see `spec/notes/f45-build-determinism.md`, `spec/notes/f46-official-image.md`. Backend hardening/audit remains OQ 5. **Type:** feature.

## Job

Once the gate is open, make the runtime image build CI-reproducible: a clean CI
job/container builds the image ELF, verifying key, manifest/`image_id`, and
package from the pinned recipe and proves byte identity against the tracked
artifacts.

## Read first

- `spec/zksandbox.md` §3.1, §3.2, §8 (admission/rotation)
- `images/js-v1-a20/README.md`, `images/js-v1/README.md`
- `spec/notes/v01-evidence.md` (current low-A reproducibility evidence)
- `tasks/feature/F-05a` recipe files (`build.sh`, `package.py`, manifests)

## Deliverables

- [ ] Deterministic CI job building the chosen image from a clean checkout with
      pinned toolchains; it verifies/reproduces ELF, vk, manifest bytes and
      `image_id`.
- [ ] Clear failure output when a pinned tool is missing (no silent skip).
- [ ] Evidence note + `TASKS.md`/PLAN update; image README updated with exact
      CI/standalone reproduction commands.

## Constraints

- Gated: do not run/claim completion before the hardening milestone is cleared;
  if encountered early, report gated status and do not weaken checks.
- Do not change the image profile, keys, or spec hashes as a convenience for CI.
- Keep low-A A=20 vs production A=24/A=28 scope explicit; no A=28 proof on a
  constrained host.

## Acceptance

From a clean checkout, the CI/offline build reproduces the tracked manifest
(`image_id`) and artifact/vk bytes exactly, with no untracked inputs; all
existing strict gates remain green.
