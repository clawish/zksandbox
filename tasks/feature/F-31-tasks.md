# F-31 — public CLI surface: `compile` + full-flow `run`

**Status:** DONE 2026-12-21 — owner ruling 2026-12-21(j) implemented; evidence `spec/notes/f31-public-cli.md`. (F-29 npm packaging is adjacent; F-31 is the CLI behaviour itself.)
**Type:** feature / CLI UX; no proof-layout, circuit or receipt-format change.
**Read first:** `spec/zksandbox.md` §4.4, §3.4, §3.5; `tasks/feature/F-29-tasks.md`; `images/js-v1/README.md`; `compiler/tools/lower/`.

**Done summary:** implemented `zks compile` + deterministic `.zks` bundle (`ZKSBNDL\x01`), full-flow `zks run` default prove/verify/canonical receipt, `--no-prove` unproven/local-only mode, `--input`/`--input-file`/`--seed-hex`/`--image`/`--out`, magic+suffix validation, public `zks prove` proof-only path, preserved raw escape-hatch verbs, docs `docs/cli.md`/README/help/CI/tests; no protocol/receipt/image/backend-id change; demo and gates in `spec/notes/f31-public-cli.md`.

## Owner ruling (2026-12-21)

- Add **`zks compile <script.js> -o <bundle.zks>`**: compile a JS script into a
  reusable bundle (`runtime.elf`, `manifest.json`, verifying key, artifact),
  default image profile `js-v1`, `--image` selects another profile.
- Make **`zks run`** the user-facing full process: accept exactly one source
  (`.zks` bundle or `.js` script — compile on demand), then execute → prove →
  verify → receipt. `--no-prove` (alias `-n`) performs local execution only,
  prints exit code + output bytes, and clearly marks the result as
  **unproven/local-only**; no proof and no receipt.
- Inputs: `--input "<text>"` for UTF-8 text, `--input-file <path>` for raw
  bytes, `--seed-hex <64hex>`. `--out <receipt.json>` writes the canonical
  receipt. Supplying both script and bundle is an error.
- Suffixes are cosmetic (magic sniffing still decides): `.elf` guest executable,
  `.zks` bundle, `.vk` verifying key, `.proof` proof/seal, `.instance` public
  instance, `.artifact` artifact, `.region` bound region, `.json` manifest/receipt.
  Raw user input keeps any suffix.
- The low-level backend verbs (`zks keygen`, raw proof/verify, `--elf` mode)
  stay as an escape hatch and must not be confused with the new `run` default.

## Slices

- **F-31a — `compile`.** Implement JS → bundle using the existing image build
  pipeline + runtime assets; emit the bundle layout with deterministic names;
  include `--image` profile selection; validate script/extension manifest rules.
- **F-31b — `run` default + `--no-prove`.** One-source rule; compile-if-script;
  bound-region packaging; prove + verify + receipt emission; `--no-prove` output
  label and no receipt; human-readable summary (image_id, T, proof bytes,
  verify result, output hash/status).
- **F-31c — suffixes, docs, help, tests.** Implement the suffix scheme and
  magic-based sniffing/errors; update `zks --help`, README/docs quickstart (also
  the deferred quickstart/CLI reference), tests/CI, and examples. Coordinate
  with F-29 packaging so the published `@zksandbox/cli` exposes the same surface.

## Constraints

- No change to receipt v2 fields, projection semantics, circuit/layout, or image
  manifests (bundle naming only). Real proof path must remain the default.
- No silent network calls; no fake "receipt" from `--no-prove`.
- Update `TASKS.md`/`tasks/PLAN.md` with evidence when a slice lands.
