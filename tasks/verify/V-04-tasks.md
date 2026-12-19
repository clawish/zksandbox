# V-04 — negative and edge-case fuzzing

**Status:** DONE. **Type:** verify. **Slices:** V-04a, V-04b, V-04c.

## Job

Add a deterministic seeded negative/edge fuzz suite over the public boundary
inputs and runtime semantics: malformed regions/artifacts, huge lengths,
boundary offsets, float/softfloat edges, recursion/JSON limits, and exact fault
messages must reject or halt cleanly and reproducibly — never panic, hang, or
silently pass.

## Read first

- `spec/zksandbox.md` §7 **V-04** — authoritative acceptance; §3.2–§3.5
  (artifact, receipt/claim, region), §4 (runtime/limits)
- `spec/language/js.md` §4 and annex C; `spec/TERMS.md`
- `compiler/crates/zkvm-receipt/src/`, `compiler/crates/zkvm-runtime/src/`,
  existing tests/fuzz suites (`backend/crates/om-verifier/tests/fuzz.rs`,
  `zkvm-receipt/tests`, `zkvm-runtime/tests`)
- `tasks/verify/V-02-tasks.md`, `V-03-tasks.md` — prior verification layers

## Deliverables

- [x] **V-04a** — boundary fuzz suite: bound input region + artifact bytes/metadata (truncation, trailing, huge/overflow lengths, boundary offsets, invalid UTF-8, malformed fields, limit bounds).
- [x] **V-04b** — runtime semantic edge fuzz suite: NaN/±Inf/±0/subnormal/rounding, integer/division boundaries, UTF-8 boundaries, arrays/shapes/JSON depth/cycles, limits and byte-exact fault messages.
- [x] **V-04c** — one deterministic gate command, CI wiring, evidence record, `TASKS.md` update.
- [x] One commit per slice, each pushed to `origin/develop`.

## Do

- [x] **V-04a.** Build a seeded mutation/edge-case harness for the public
  boundary parsers/loaders (input region, artifact, manifest/receipt-facing
  byte shapes) that covers every listed class; on failure, print the minimal
  reproducer (seed + bytes/hex); assert deterministic reject/error without
  panics, OOM, or hangs.
- [x] **V-04b.** Exercise runtime semantic edges: softfloat/number edges,
  i64/division boundaries, UTF-8 1–4-byte/codepoint limits, arrays/shapes,
  canonical JSON depth 64/65 + cycles + bad offsets, step/cycle/memory/
  call-depth/output limits, and every reachable fault message byte-exactly
  against annex C.2. Compare against independent spec/expected statuses, not
  the runtime itself.
- [x] **V-04c.** Provide one deterministic gate command; wire CI if feasible
  within a bounded time budget; record counts, seeds, coverage categories, and
  explicit skips in `spec/notes/`; update `TASKS.md` only after passes.

## Constraints

- Deterministic seeds only (no wall-clock/host RNG); bounded iterations,
  memory, and time; failing cases reduced/reported reproducibly.
- Every skipped category is explicit and never counted as passed; do not
  weaken V-02/V-03 gates.
- Use low-A/A=20 only if real proving is needed; no A=28.
- If a bug in the spec/implementation is found, report it with a minimal
  reproducer rather than changing a wire format or silently excluding it.

## Acceptance

The V-04 normative acceptance in `spec/zksandbox.md` §7 holds: deterministic seeded
boundary fuzzing (input region, artifact/manifest bytes) and runtime semantic-edge
fuzzing (softfloat/NaN, UTF-8, JSON depth/cycles, limits, byte-exact fault messages)
run from fixed seeds, print minimal seed+reproducer on failure, list explicit skips,
and the strict gate passes. Evidence is in `spec/notes/v04-evidence.md`.
