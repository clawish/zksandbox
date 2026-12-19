# V-05 — verifier/receipt layer and release acceptance

**Status:** DONE. **Type:** verify. **Slices:** V-05a, V-05b, V-05c.

## Job

Close the verifier/receipt and release-acceptance layer: show that the shipping
verifiers agree on valid and mutated receipts across every `VR-B1…B8` rule and
synthetic `INTERNAL_FAULT`, prove the low-A image/manifest is reproducible from
a clean rebuild, and provide a release gate/checklist that records every
mandatory gate without counting gated items as passed.

## Read first

- `spec/zksandbox.md` §7 **V-05**, §3.3–§3.5, §4, §8
- `spec/notes/v01-evidence.md`, `v02-evidence.md`, `v03-evidence.md`, `v04-evidence.md`
- `verifier/` (`verifier.mjs`, `test-cases.mjs`, `check-deterministic.sh`, `README.md`)
- `compiler/crates/zkvm-receipt/`, `compiler/crates/zkvm-backend/`, `images/js-v1-a20/`

## Deliverables

- [x] **V-05a** — cross-verifier receipt/verifier mutation suite: F-08 wasm + host `zkvm-receipt` + `zkvm-backend`/`om verify`; exact `VR-B1…B8` and synthetic `INTERNAL_FAULT`; deterministic malformed-input/fuzz checks.
- [x] **V-05b** — image reproducibility for the current low-A image (`js-v1-a20`): clean independent rebuilds reproduce manifest/`image_id`/vk/ELF; evidence hashes current; no stale refs.
- [x] **V-05c** — release gate/checklist command: records all mandatory gates/evidence, fails on missing/stale, explicitly marks gated/pending items (F-05b, A/T sweep) not counted as passed; CI + `spec/notes/v05-evidence.md` + `TASKS.md`.
- [x] One commit per slice, each pushed to `origin/develop`.

## Do

- [x] **V-05a.** Build the receipt/verifier matrix and mutation/fuzz tests over
  real fixtures (including a V-01 receipt/seal): all `VR-B1…B8` negatives and
  synthetic `INTERNAL_FAULT` positive must agree across the shipping F-08 wasm
  and host/backend verifier paths; malformed JSON/hex/field lengths/types/
  overflow/canonicality must reject deterministically (no panic/OOM/hang), with
  minimal reproducers and deterministic seeds.
- [x] **V-05b.** From a clean checkout, independently rebuild the current
  `images/js-v1-a20/` manifest/ELF/vk/manifest hash twice (different target
  dirs/worktrees) and compare byte-for-byte to the tracked manifest and
  `V-01` evidence; fail on any stale hash/image_id/artifact reference.
- [x] **V-05c.** Add a store/release readiness gate/checklist that runs the
  mandatory gates and checks their recorded evidence/commands; missing or stale
  evidence fails. Explicitly mark unavailable/gated items (F-05b CI image,
  production A/T sweep) and never count them as passed. Wire CI where feasible,
  record evidence, update TASKS/PLAN only after passes.

## Constraints

- No hand-written seals or copied expected hashes; use real proof/fixture paths.
- Existing V-01–V-04 and F-08 gates must remain green and strict.
- Gated/pending release items are reported, not silently passed or removed.
- Use low-A/A=20 only; no A=28. Clean temp dirs and deterministic outputs.

## Acceptance

The V-05 normative acceptance in `spec/zksandbox.md` §7 holds: cross-verifier agreement
over real + synthetic fixtures and malformed/mutated receipts (`VR-B1…B8`, synthetic
`INTERNAL_FAULT`), clean byte-identical `js-v1-a20` image reproducibility, and one
strict release gate that reports gated/pending items (`F-05b`, P-02 A/T sweep) as not
counted. Evidence is in `spec/notes/v05-evidence.md`.
