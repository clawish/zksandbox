# F-22 — re-prove the refreshed production A=24 image

**Status:** DONE (2026-12-20) — smallest T=2^21 seal recorded; future image changes go through F-23. **Type:** feature / evidence refresh.
## Job

F-20 changed the production image (`images/js-v1/`): `image_id` moved
`9521af61…` → **`38b817de…`**, ELF 61,144 → 28,640 B. The only real A=24 seal on
record (F-12c: T=2^22, 6.95 GiB, 294 s) is for the old image. Produce a fresh
real proof + verification for the current production image and refresh the
release evidence so the shipped image has a current seal.

## Read first

- `spec/notes/f12-runtime-integration.md` (the old A=24 proof procedure)
- `spec/notes/f20-json-number-fastpath.md` (new image hashes, measurements)
- `spec/zksandbox.md` §3.1–§3.4, §7 (V-01 acceptance); `images/js-v1/README.md`
- `verifier/v01-e2e.mjs` (`V01_IMAGE_DIR=images/js-v1 V01_A=24`)

## Deliverables

- [x] Measure the new production hello image's actual cycle need and pick the
      smallest admissible padded T (it may be < 2^22 now: the ELF/startup are
      ~half). Record the chosen `max_cycles`/T and why.
- [x] Real A=24 `om prove` on `images/js-v1/` (new manifest): record
      image_id/artifact_hash/steps_used/proof size/peak RSS/wall; verify with
      `om verify`, `zkvm-backend::verify`, F-08 `verifier.wasm`; tampered output
      rejects `VR-B6`.
- [x] Update `spec/notes/v01-evidence.md` / `v05-evidence.md` where they name
      A=24 proof hashes; evidence note `spec/notes/f22-a24-reproof.md`;
      TASKS/PLAN/brief.
- [x] No wire changes; no A=26/A=28 proofs.

## Constraints

- Real proof from the shipping path (no hand-built receipt fields/fake seals).
- A=24 only; use the 8 GB box if local exec cap applies (peak likely much
  lower than the historical 6.95 GiB).
- Keep all strict gates green (V-02 102/102, V-03, V-04, V-05).

## Acceptance

The current production `image_id` has a real, verified A=24 seal recorded with
current hashes and procedure; evidence notes no longer point only at the old
image for the production proof.
