# V-02 — vector-driven conformance gate

**Status:** DONE. **Type:** verify. **Slices:** V-02a, V-02b, V-02c.

## Job

Make the vector corpus the single source of truth for runtime conformance: the
F-07 gate and runtime tests consume the same `vectors/*/case.json` inputs and
expectations, every case is accounted for, and hand-copied expectations are
removed or derived from vectors.

## Read first

- `spec/zksandbox.md` §7 — vector runner + **V-02** acceptance
- `spec/language/js.md` §5, §5.1 — vector classes and case format
- `vectors/README.md` — case schema/harness contract (single source for schema)
- `tasks/feature/F-07-tasks.md`, `tasks/feature/F-RT-tasks.md` — what is already wired
- `compiler/tools/vector-runner.mjs`, `compiler/tools/vector-adapter.mjs`
- `compiler/crates/zkvm-runtime/tests/` — current hand-copied expectations

## Deliverables

- [x] **V-02a** — shared vector loader + exhaustiveness/coverage gate over every `vectors/*/*/case.json`.
- [x] **V-02b** — runtime conformance tests drive expectations from vector files; hand-copied vector expectations removed/derived; uncovered runtime paths listed as explicit gaps.
- [x] **V-02c** — F-07 runner enforces the gate (positive + negative coverage), CI wiring, evidence record, `TASKS.md` update.
- [x] One commit per slice, each pushed to `origin/develop`.

## Do

- [x] **V-02a.** Enumerate all seven classes and every `case.json`; fail on a
  missing, malformed, unread, duplicate or unaccounted case. Load input bytes,
  seed, limits, `expected_status`, `expected_output_hash` (and reject
  `rule`/location) through one shared loader used by the runner and tests.
- [x] **V-02b.** Replace hand-copied vector expectations in
  `zkvm-runtime/tests` with values loaded from the vector case files or a shared
  helper (assert the same hash/status through the actual runtime path). Keep
  API-only unit tests where no vector exists, and explicitly list any vector or
  runtime path not exercised — do not count literals or adapter substitution as
  runtime coverage (`readInput()`/`__seed()` literal rewrites must be disclosed
  or wired).
- [x] **V-02c.** Make the F-07 runner enforce exhaustiveness/coverage; add
  negative tests (unread/missing vector, stale hash, missing mapping, duplicate
  case) and keep the strict 102/102 path green. Wire CI, record evidence in
  `spec/notes/`, and update `TASKS.md` only after acceptance passes.

## Constraints

- Vectors remain the schema/hash truth; do not add a second expected-value format
  or invent undocumented `case.json` fields without a spec ruling.
- Do not weaken the F-07 strict runner (no `--allow-gaps` in acceptance).
- Use low-A/A=20 only if real proving is needed; no A=28.
- If a vector cannot yet be executed through the real runtime path, report the
  gap explicitly rather than asserting a copied expected value.

## Acceptance

The V-02 normative acceptance in `spec/zksandbox.md` §7 holds: the shared loader reads
every `vectors/*/*/case.json` exhaustively and fails missing/malformed/duplicate/
unaccounted cases; runtime conformance is driven from loaded inputs and expectations
(no hand copies); every uncovered case is explicitly listed as a gap and not counted;
the strict F-07 runner stays 102/102 gap-free exit 0 with its negative tests green.
Evidence is in `spec/notes/v02-evidence.md`.
