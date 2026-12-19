# F-12 — runtime-library image integration and real metering

**Status:** open. **Type:** feature.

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

- [ ] **F-12a** — image/runtime linkage: real `zkvm-runtime` library executes the
      lowered script/artifact, binds §3.5 input/seed/output/slots with no
      adapter literal substitution, and keeps program output separate.
- [ ] **F-12b** — real metering/limits: §4.3 step counter at wasm-op boundaries
      and conservative cycle counter, clean `STEP_LIMIT`/`MEMORY_LIMIT`/
      `CALL_DEPTH_LIMIT`/`OUTPUT_LIMIT` outcomes, canonical claim tuple.
- [ ] **F-12c** — real image proof/verification evidence on A=24 (no A=28):
      `om verify`, `zkvm-backend`, F-08 wasm, tamper rejection, vector checks.
- [ ] Evidence note (`spec/notes/f12-runtime-integration.md`), docs/PLAN/TASKS update; one commit per slice.

## Do

- [ ] Replace the minimal shim path with the real runtime linkage for the
      production image; keep the low-A fixture path only as explicitly
      non-production integration evidence.
- [ ] Implement/verify real step/cycle counting and limit enforcement; assert
      `steps_used` is the §4.3 runtime count (never backend T) and that
      `step_limit`/`max_cycles` actually halt. Prove a real limit fault and a
      normal run through the image.
- [ ] Add end-to-end tests for input/seed/output/slot paths and at least one
      real proof+receipt verified by the shipping verifier paths.
- [ ] Record hardware/RSS/wall proof evidence; no hand-built receipt fields.

## Constraints

- No fake/shim counters counted as §4.3 metering; no host-side claim stitching.
- A=24 production profile, low-A allowed only if a host cannot prove A=24;
  never A=28 on a constrained host.
- Preserve all V/F gates and wire formats unless a spec ruling changes them.

## Acceptance

A real script runs through the integrated runtime image with genuine
input/seed/slot behavior and enforced step/cycle limits; its proof's public
output is the canonical claim tuple and verifies through the shipping verifiers.
