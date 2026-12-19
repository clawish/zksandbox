# F-09 — end-to-end artifact pipeline task split

Date: 2026-12-19. Source: `spec/zksandbox.md` §7 release-acceptance tests and
`TASKS.md` F-09 and later release-acceptance features F-11…F-14. This file
carries the agent-facing breakdown for the next open feature.

Non-negotiables for every F task:

- Exercise the **shipping components** (real lowering/bridge/prover/verifier),
  not hand-built receipts, fake seals, or runtime-library stubs.
- Keep a 12 GiB host viable: use the low-A integration image
  `images/js-v1-a20/` (A=20, its own `image_id`) for real proofs; no A=28.
- Deterministic, temp-dir clean, documented command; every slice pushed to
  `origin/develop` and ticked in `TASKS.md` with commit/evidence.
- Report a spec contradiction rather than silently changing a wire format.

## F-09 — end-to-end artifact pipeline (NEXT)

Goal: one automated, reproducible command that starts from a real JS script +
bound input + seed and produces a **verified canonical receipt** through the
real compile → artifact → ELF/runtime → prove → receipt → verify path.

**Current gap this task must close.** `images/js-v1-a20/build.sh` lowers a
script and builds the RV64I ELF/artifact/region, and `om prove` produces a real
seal — but `runtime_shim.c` currently emits only raw program output (`hello`)
into the backend's output region. Per `spec/zksandbox.md` §3.3 the backend's
public output MUST be the canonical ten-field claim tuple; the program output
bytes are separate bytes whose hash is the tuple's `output_hash`. The existing
receipt tests assemble from a host `Runtime` and use a fake seal (`c0ffee`).
There is therefore no end-to-end run yet connecting a real proof's claim tuple
to a receipt checked by the shipping verifier.

### F-09a — claim-emitting runtime (guest-side)

Make the actual RV64I runtime path used by `images/js-v1-a20/` emit the
canonical ten-field claim tuple as the backend public output, and keep the
program output separately available for `output_hash`/consumer output.

- The guest must compute the tuple from bytes it actually has: parse the bound
  input region (§3.5) for artifact/input/seed/limits; read `image_id` from the
  artifact meta; hash the artifact and `(input || seed)` with the §3.4 labels;
  hash the captured program output; take `status` from the exit-code map and
  `steps_used` from the in-guest runtime step counter; commit the outbound
  requests digest (at minimum the canonical empty array).
- Tuple fields and canonical key order (§3.3):
  `image_id, artifact_hash, input_hash, step_limit, run_memory_limit,
  max_cycles, output_hash, status, steps_used, outbound_requests` — where
  `outbound_requests` is the lowercase-hex SHA-384 digest of
  `canonical_json(outbound_requests)`. `v` is not part of the tuple.
- No host-side stitching of the claim after `om prove`: the proof's public
  instance output itself must be the claim tuple.
- Tests: known input/output/limits produce byte-exact canonical claim JSON;
  `output_hash` covers the program output only; changing input/seed/output
  changes the corresponding tuple field.

### F-09b — live pipeline harness

Build one harness that runs the real path without hardcoded hashes:

1. Choose a small script that consumes bound input and writes deterministic
   output; use non-empty input and a non-zero 32-byte seed (so `input_hash`
   is not exercised over empties).
2. Compile with the shipping path: `lower.mjs` → canonical WASM → bridge →
   RV64I ELF/runtime → pinned-profile keygen/manifest. Use
   `images/js-v1-a20/manifest.json` as the trusted manifest; assert a clean
   rebuild reproduces it (`image_id 25b0e4ff…`), and recompute
   `compiler_image`, `image_id`, `artifact_hash`, `input_hash`.
3. Package the §3.2 artifact and §3.5 bound input region from the built ELF +
   input + seed + limits; assert their commitments against the computed
   values.
4. Run/prove under `ligerito` / `provable-120` / `sha384` at A=20. Read the
   actual proof instance output; assert it equals the canonical claim tuple and
   derive the receipt fields from that actual instance/proof (real seal, real
   `steps_used`, real status/exit code). Use `zkvm-receipt` for canonical
   receipt assembly/validation; no constants copied from fixtures.
5. Verify the receipt with (a) `zkvm-backend::verify` or `om verify` and (b)
   the shipping F-08 `verifier/verifier.wasm` against the trusted manifest,
   artifact bytes, program output bytes and bound input region → `OK`.
6. Include at least one negative check: tampered program output must be
   rejected by the F-08 verifier with `VR-B6` (and the receipt output hash must
   not match).

### F-09c — command, gate, evidence

- Provide one documented command that runs F-09 end to end; clean temp dirs;
  deterministic outputs. If the necessary toolchain is available in CI (check
  `om`, `clang-20`, Rust/Node pins) wire it into a CI job; otherwise document
  the exact local acceptance command and the CI gap rather than adding a
  broken job.
- Record evidence in docs: script/input/seed, `image_id`, `artifact_hash`,
  `input_hash`, `output_hash`, claim tuple bytes/hash, status/`steps_used`,
  `T`, proof size, peak RSS/wall time, and exact commands.
- Update `TASKS.md` F-09 with slices/commits only after the acceptance command
  passes. Do not expand into F-11…F-14 in the same task except necessary glue.

**Acceptance for F-09:** the one command above runs clean from a fresh checkout
on this 12 GiB host, produces a real low-A proof and canonical receipt, and
both verifiers accept it; tampered output rejects with `VR-B6`.

## F-11 — vector-driven conformance gate (not started; formerly V-2)

Make the F-07 runner read every `vectors/*/case.json` and assert expected
input/output/status hashes against real executions; remove or derive
hand-copied runtime test expectations once wired.

## F-12 — independent oracle/differential (not started; formerly V-3)

Independent runtime semantics oracle/differential; extend Node/WASM
differential beyond bridge ops.

## F-13 — negative/edge fuzzing (not started; formerly V-4)

Malformed input region, truncated artifacts, huge lengths, boundary offsets,
NaN/softfloat edges, deep recursion/JSON, fault messages.

## F-14 — verifier/receipt layer tests (not started; formerly V-5)

Full `VR-B1…B8`, synthetic `INTERNAL_FAULT`, image reproducibility (F-05) and
release-process checks beyond the F-08 matrix.
