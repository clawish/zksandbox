# Phase 1 — compiler: task breakdown (agent briefs)

Status: 2026-12-17. Phase 0 gates are green (F-VS historical, F-00 complete; F-04p
precompile mechanism proven — see `tasks/feature/F-04p-tasks.md` and `spec/notes/mul64-design.md`).
This file splits Phase 1 (tasks/PLAN.md F-01…F-04) into small, independently reviewable
tasks. One task = one commit (or a small PR) with its tests.

**Before any task:** read `tasks/PLAN.md` (F-01…F-04 acceptance),
`spec/zksandbox.md` §5 (stages/normalization/invariants), `spec/language/js.md`
(§2 whitelist, §3 rule table JS-B1…JS-B19, §2.10 static shapes), and
`vectors/README.md` (case schema/harness contract). The compiler workspace lives at
`compiler/` (`zkvm-subset`, `zkvm-bridge`, `zkvm-receipt` crates — currently skeletons).
**Do not silently choose** a parser/bundler/fallback: every tool decision gets a short
ADR note in `spec/notes/adr/` + pinned version + lockfile, and is reported in the commit.

General review rules:
- Never weaken a spec rule to pass a test; if a spec ambiguity blocks you, report it
  instead of picking a behaviour silently.
- Every reject cites exact rule ID + source location (line:col, file) on stderr/stdout
  JSON; exit code nonzero.
- Commit includes the test command(s) run and their result; no ignored/newly failing
  tests without a written reason.
- Stay within the task's files; do not touch `om-fork` (backend) from Phase 1 tasks.

---

## F-01 — subset validator + static shape checker

### F-01.1 — Parser + AST with locations (decision + skeleton)
**Goal.** Parse a single JS script (stage 2 input) into an AST with byte-accurate
line/column spans for every node, using a pinned parser.
**Do:** write `spec/notes/adr/0001-stage2-parser.md` choosing the parser (options: a pinned
Rust parser crate in `compiler/Cargo.lock`, or the pinned stage-1 JS toolchain via a
documented JSON AST bridge). Requirement: exact versions committed, no floating
resolves, works offline after install.
**Files:** `compiler/crates/zkvm-subset/src/{lib.rs,parse.rs,diagnostic.rs}`.
**Acceptance:** `parse(script)` returns AST or a syntax diagnostic with location;
tests on a clean fixture and malformed JS; no network at test time after lockfile.

### F-01.2 — Rule registry + diagnostic format (JS-B1…JS-B19)
**Goal.** Typed `RuleId` enum for JS-B1…JS-B19, `Diagnostic { rule, file, line, col,
message }`, JSON + human output, and a rule-table test asserting all 19 IDs exist.
**Files:** `diagnostic.rs`, new `rules.rs`; CLI wiring in F-01.7.
**Acceptance:** deterministic diagnostic ordering (file, line, col, rule); unit tests.

### F-01.3 — Rule checks (non-shape rules)
**Goal.** Implement all static checks for JS-B1…JS-B3, B5…B19 (B4 shape rules land in
F-01.4). Each rule cites the exact ID; catch-all JS-B18 fires for anything not in the
§2 whitelist. Key categories (verify exact wording from js.md §3 table):
- B1 entropy/clock (`Math.random`, `Date`, `performance.now`, `crypto.getRandomValues`);
- B2 dynamic code (`eval`, `new Function`, dynamic `import`, `bind/call/apply`);
- B3 async/generators/Promise/timers/microtasks;
- B5 RegExp; B6 ambient globals/host bindings; B7 built-in prototype mutation;
- B8 accessors/coercion hooks (`get`/`set`, `toJSON`, `valueOf`, `toString` keys);
- B9 Symbol/BigInt/Map/Set/WeakMap/WeakSet/typed arrays/ArrayBuffer/DataView;
- B10 `this` anywhere, `thisArg`, `arguments`, `new.target`, `super`;
- B11 labeled break/continue; B12 `for..in`; B13 comma operator;
- B14 `instanceof`; B15 `__proto__`/`constructor`/`prototype` property reads;
- B16 constant sparse-array write proven out of range; dynamic stays runtime trap;
- B17 approximated numerics + `**`/`**=` + `toPrecision/toExponential/toFixed` +
  non-decimal `Number#toString`; B18 catch-all; B19 `__call` non-literal or unknown slot.
**Files:** `rules.rs` (or `rules/` modules); tests per rule with positive + negative
snippets.
**Acceptance:** every rule whose construct is testable has a unit test; clean corpus
(§2 features) yields no diagnostics.

### F-01.4 — Static shape checker (`// shape:` annotations + object literals)
**Goal.** Implement js.md §2.10:
- Parse `// shape: { ... }` annotations (type grammar incl. `null`, optional fields
  reading as `null`, `array-of<...>`, nested `record{...}`) into shape types;
- Infer record shape from object literals (fixed key set), enforce property
  reads/writes only on declared/inferred keys (other keys → JS-B4); computed keys,
  spread, `length` assignment, non-index writes on arrays, `delete`, `Object.assign`
  outside statically-known shapes, `Object.defineProperty/create/fromEntries/
  setPrototypeOf/freeze`, `__proto__`, `Proxy`/`Reflect` → JS-B4;
- `JSON.parse` requires a declared shape at the call site → otherwise JS-B4;
- `val` operations `in` only on statically known shapes.
**Files:** `compiler/crates/zkvm-subset/src/shape.rs`, `annotations.rs`; tests.
**Acceptance:** shape tests: undeclared read rejects JS-B4 with location; `JSON.parse`
without shape rejects; valid annotated shapes parse; optional/null/nested cases; no
false rejects on clean shape fixtures.

### F-01.5 — Reject vectors `vectors/reject/` (one per JS-B1…JS-B19)
**Goal.** Create 19+ vector directories following `vectors/README.md` schema:
`{ name, class:"reject", rule:"JS-Bx", script:"script.js", expected_status:"reject" }`
(no output hash). One minimal script per rule (B18 gets at least one unlisted-construct
case). The script must be *otherwise clean* so the cited rule is unambiguous.
**Files:** `vectors/reject/<rule-slug>/{case.json,script.js}`.
**Acceptance:** a test/harness runs the validator over every reject vector and asserts
compile fails with `rule == case.rule` **and** a location; all 19 IDs covered; clean
snippets pass.

### F-01.6 — Minimal CLI `zksandbox check` / `compile` + vector-runner scaffolding
**Goal.** A binary (in `compiler/` workspace) with:
- `zksandbox check <script.js>` → exit 0 if valid, else diagnostics on stdout/stderr
  with exact rule ID + line:col + file, nonzero exit;
- `zksandbox compile <script.js> --out <path>` → runs stage 2; until later stages
  exist it may stop with a clear "stage 3 not implemented" error on valid input, but
  the command/option shape is final and used by tests;
- `zksandbox check-vectors --class reject` runner reading `vectors/reject/` (the
  scaffolding F-07 will grow into the full seven-class runner).
**Files:** `compiler/crates/zkvm-subset/src/bin/` or workspace bin; tests.
**Acceptance:** `check`/`compile` help/usage; reject-vector runner green; clean corpus
passes; CLI test spawns the built binary (like om-cli).

---

## F-02 — bundle stage (stage 1) determinism

### F-02.0 — Decision record: bundler/fallback (must land before F-02 code)
Write `spec/notes/adr/0002-bundle-stage.md`: choose the pinned front-end (Node runtime exact
version + bundler exact version + lockfile), and state whether it is byte-stable on
the fixture; if not, explicitly invoke the **defined Rust in-crate fallback** from
zksandbox §5 (parser + emitter in-crate). No silent switch later.
**Acceptance:** ADR approved; decision reported.

### F-02.1 — Pinning + tool-versions.json + CI install
`compiler/tool-versions.json` with exact Node version + bundler version (+ lockfile
path/hash); CI uses exact setup-node version, installs from lockfile only (fail if
lockfile missing); local `make`/script reproduces.
**Acceptance:** malformed/missing lockfile fails; pinned versions printed; tests.

### F-02.2 — Bundle stage implementation + normalization
Produces normalized bundle bytes (no comments, no source maps, no absolute/host paths,
no timestamps/build IDs/salts; module order deterministic by sorted canonical module
IDs; stable whitespace). Entry path selectable.
**Acceptance:** fixture bundle matches golden hash; building from two different
working dirs yields identical bytes; module import order test.

### F-02.3 — Two-runner determinism test/CI
CI job runs bundle stage twice on two runners (matrix) and compares SHA-256 hashes;
local test simulates path/order variations; failure message prints both hashes.
**Acceptance:** green CI job on fixtures; a deliberate timestamp/path change is caught
by the test; documented command to reproduce locally.

---

## F-03 — WASM emission (stage 3)

### F-03.1 — Canonical WASM encoder + fixture
Encoder that writes WASM in fixed section order, minimal LEB128, no padding, no custom
sections except one deterministic `.zksandbox` metadata section, function/type indices
in source order, no debug-name section. Unit tests + golden bytes for a tiny script.
**Files:** `compiler/crates/zkvm-subset` or a new `zkvm-wasm` crate per ADR; tests.
**Acceptance:** re-encoding a fixture is byte-identical; malformed/non-minimal LEB
rejected by validator; section order test.

### F-03.2 — Closed feature lowering (AST/IR → WASM MVP+memory64 subset)
Lower the §2 language whitelist to WASM core 1.0 MVP plus memory64 (i64 linear-memory
addresses; no GC/SIMD/threads/tail calls/ref types/multi-memory/EH/bulk-memory). Define and document the interface to the
bridge: memory layout, softfloat call symbols, slot-call ABI, runtime entry; reject
unlowerable constructs with a clear diagnostic/rule.
**Acceptance:** corpus programs compile; output is valid MVP+memory64 WASM (parse/validate with
pinned tool); no forbidden opcodes/sections; determinism (two runs same bytes).

### F-03.3 — Determinism tests + golden fixtures
Golden hashes for several fixtures; two-run byte identity; changing source order of
functions changes bytes deterministically per spec; metadata `.zksandbox` stable.
**Acceptance:** CI test green; no environment-dependent bytes.

---

## F-04 — wasm→RV64I bridge (stage 4)

### F-04.1 — `mapping.toml` data table + totality checker
Ship the op→instruction/sequence mapping as data at
`compiler/crates/zkvm-bridge/mapping.toml`; a test asserts the table is a total
function over the stage-3 closed op set (no missing/extra ops); document register
convention, memory layout, trap ABI, softfloat symbols, v1 slot-call ABI.
**Acceptance:** totality test green; reviewer can read mapping independently of code.

### F-04.2 — Bridge emitter + invariants
Emit RV64I strict (it must not rely on M; softfloat/arith calls per mapping):
- integer overflow wraps; division by zero and `INT_MIN / -1` map to defined trap
  semantics (never a host trap);
- all f64 ops call the pinned soft-float library (`softfloat.hash` in manifest), no
  host FPU/compiler float intrinsics; no FMA contraction; NaN canonicalized;
- one linear memory region; `memory.grow` maps to the arena ceiling and fails as
  defined `MEMORY_LIMIT`;
- single versioned slot-call trap ABI (v1);
- no result depending on host state/uninitialized memory/alignment padding bytes;
- **artifact is read from `input` once at step 0 only** (zksandbox §4.2 rule 3).
**Acceptance:** invariant tests (AST/ELF inspection: no M/FPU opcodes; softfloat calls
present; trap cases); ELF builds and `om run` executes simple programs.

### F-04.3 — Differential test vs WASM reference runtime
Choose/pin a WASM reference runtime (e.g. wasmi/wasm3 pinned in lockfile) and a
test harness running the same WASM and bridge ELF on fixtures (i32/i64/f32/f64 ops,
memory, traps, slots) comparing outputs/trap status; CI job.
**Acceptance:** differential suite green; document any runtime-only limitation.

### F-04.4 — Startup / cycles-per-step measurement report
Measure with `om run` on a hello-world runtime artifact: (a) startup cycles before
first script step, (b) cycles per runtime step; write `spec/notes/runtime-costs.md`
with method, command, raw numbers; update TASKS/tasks/PLAN.md remark.
**Acceptance:** reproducible commands + numbers recorded; reviewer can rerun.

---

## Dependencies / order

F-01.1 → F-01.2 → F-01.3/F-01.4 → F-01.5/F-01.6.
F-02.0 decision first; F-02.1 → F-02.2 → F-02.3 (can run parallel with F-01).
F-03 depends on F-01 parser/IR and F-02 bundle input; F-04 depends on F-03 output +
F-04.1 mapping.
CI/vector-runner scaffolding from F-01.6 grows to all seven vector classes in F-07
(Phase 2) — do not build a separate runner later.
