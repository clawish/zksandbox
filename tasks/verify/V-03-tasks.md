# V-03 — independent oracle and semantic differential

**Status:** DONE. **Type:** verify. **Slices:** V-03a, V-03b, V-03c.

## Job

Prove runtime semantics against sources independent of the runtime and lowering:
add an independent oracle for oracle-flagged vectors, and extend differential
testing beyond the F-04.3 bridge-only fixtures to runtime semantics.

## Read first

- `spec/zksandbox.md` §7 **V-03** — authoritative acceptance
- `spec/language/js.md` §5.2 (oracle scope), §5.1 (case format), annexes A/B/C
- `vectors/README.md` §3 (oracle scope) and `compiler/tools/vector-loader.mjs`
- `spec/notes/differential.md`, `tasks/feature/F-04p-tasks.md` / `F-RT-tasks.md`
- `probes/f00-numeric/oracle.py` (existing P-01 independent oracle pattern)

## Deliverables

- [x] **V-03a** — independent oracle implementation over all `oracle: true` vectors, matching `expected_output_hash`; non-oracle cases listed as explicit gaps.
- [x] **V-03b** — extended Node/V8-vs-runtime semantic differential (beyond bridge ops) with covered families and explicit skips.
- [x] **V-03c** — one documented gate command, CI wiring, evidence record, `TASKS.md` update.
- [x] One commit per slice, each pushed to `origin/develop`.

## Do

- [x] **V-03a.** Implement a standalone oracle of the pinned laws (no JS engine,
  no zkvm-runtime/lowering code, no reuse of vector expected values as input)
  that reads the loaded vector corpus and derives output hashes. Require exact
  match for every `oracle: true` case (currently 37 float-edge + 2 string);
  report `oracle: false` vectors as out-of-scope, not passing. Add mismatch
  negative test.
- [x] **V-03b.** Extend differential tests beyond raw bridge operations to
  runtime semantics (at least softfloat/float edges, UTF-8 strings, arrays/
  shapes/canonical JSON, slot/seed/output paths, fault/limit status mapping).
  Use an independent reference — Node/V8 WASM for standard-intersection
  programs, spec oracle for pinned-law cases — never the runtime itself as the
  expectation. Record exact covered fixture families and any skipped host-
  dependent cases; skipped cases must not count as passed.
- [x] **V-03c.** Provide one command (gate) for V-03a/V-03b, wire CI where
  feasible, record evidence in `spec/notes/`, update `TASKS.md` and PLAN only
  after passes.

## Constraints

- `oracle: true` is the sole oracle scope; do not claim JS-engine output as the
  vector oracle (spec §5.2).
- Differential tests must compare actual runtime/artifact behavior, not copy
  hand expected outputs.
- Use low-A/A=20 only if real proving is needed; no A=28.
- Clean temp dirs, deterministic results, no `--allow-gaps` in acceptance.

## Acceptance

The V-03 normative acceptance in `spec/zksandbox.md` §7 holds: an independent from-spec
oracle covers every `oracle: true` vector without using expected hashes as input, the
semantic differential compares actual lowered-artifact behavior to independent
references beyond bridge ops, explicit skips are listed and not counted, and the strict
gate passes with no `--allow-gaps`. Evidence is in `spec/notes/v03-evidence.md`.
