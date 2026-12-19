# F-12 — runtime-library image integration and real metering

**Status:** DONE (F-12a `29957f8`, F-12b `96f92cf`, F-12c commit adding `spec/notes/f12-runtime-integration.md`). **Type:** feature.

## Job

Integrate the real `zkvm-runtime` implementation into the production runtime
image path and replace the minimal hello/claim shim. Scripts must run with real
runtime semantics (input/seed/slots/limits) and §4.3 in-guest step/cycle
metering, emitting the canonical claim tuple with genuine `steps_used` and
enforced limits.

## Read first

- `spec/zksandbox.md` §3.3–§3.5, §3.8, §4.3; `spec/language/js.md` §2, §4, annexes B/C
- `tasks/feature/F-RT-tasks.md`, `spec/notes/v01-evidence.md`, `spec/notes/p02-sweep.md`
- `compiler/crates/zkvm-runtime/`, `images/js-v1-a20/`, `images/js-v1/`

## Deliverables

- [x] **F-12a** — image/runtime linkage: real `zkvm-runtime` library executes the
      lowered script/artifact, binds §3.5 input/seed/output/slots with no
      adapter literal substitution, and keeps program output separate.
- [x] **F-12b** — real metering/limits: §4.3 step counter at wasm-op boundaries
      and conservative cycle counter, clean `STEP_LIMIT`/`MEMORY_LIMIT`/
      `CALL_DEPTH_LIMIT`/`OUTPUT_LIMIT` outcomes, canonical claim tuple.
- [x] **F-12c** — real image proof/verification evidence on A=24 (no A=28):
      `om verify`, `zkvm-backend`, F-08 wasm, tamper rejection, vector checks.
- [x] Evidence note (`spec/notes/f12-runtime-integration.md`), docs/PLAN/TASKS update; one commit per slice.

## Do

- [x] Replace the minimal shim path with the real runtime linkage for the
      production image; keep the low-A fixture path only as explicitly
      non-production integration evidence.
- [x] Implement/verify real step/cycle counting and limit enforcement; assert
      `steps_used` is the §4.3 runtime count (never backend T) and that
      `step_limit`/`max_cycles` actually halt. Prove a real limit fault and a
      normal run through the image.
- [x] Add end-to-end tests for input/seed/output/slot paths and at least one
      real proof+receipt verified by the shipping verifier paths.
- [x] Record hardware/RSS/wall proof evidence; no hand-built receipt fields.

## Constraints

- No fake/shim counters counted as §4.3 metering; no host-side claim stitching.
- A=24 production profile, low-A allowed only if a host cannot prove A=24;
  never A=28 on a constrained host.
- Preserve all V/F gates and wire formats unless a spec ruling changes them.

## Acceptance

A real script runs through the integrated runtime image with genuine
input/seed/slot behavior and enforced step/cycle limits; its proof's public
output is the canonical claim tuple and verifies through the shipping verifiers.

## Completion summary

- **F-12a (`29957f8`):** `images/js-v1/runtime-abi/` staticlib over real
  `zkvm-runtime` (RV64I-strict, external Memory64 on bridge arena); runtime-ABI
  lowering imports for all closed slots/builtins; shim builds canonical claim
  from runtime state with program output separate.
- **F-12b (`96f92cf`):** wasm-boundary §4.3 step + pinned conservative cycle
  cost, call-depth/memory/output/step/cycle limits; `images/js-v1/test_runtime_integration.py`
  passes real input/seed/sha256/outbound and clean limit faults
  (`STEP_LIMIT`/`MEMORY_LIMIT`/`CALL_DEPTH_LIMIT`/`OUTPUT_LIMIT`).
- **F-12c:** real A=24 proof `T=4,194,304`, proof 704,278 B, peak RSS
  6,954.1 MiB, wall 294.1 s, verified by `om verify`, `zkvm-backend::verify`,
  F-08 `verifier.wasm`, tamper `VR-B6`; `steps_used=40` ≠ T. Fixed wasm32
  layout offset overflow for T=2^22 and refreshed stale verifier/V-05 evidence;
  details and exact commands in `spec/notes/f12-runtime-integration.md`.
