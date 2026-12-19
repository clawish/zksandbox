# zksandbox — WORK ORDER

> **For the builder.** This is the PRD: what to build, what to hand in, how it gets accepted.
> The law you must satisfy: [`zksandbox.md`](./zksandbox.md) (module contract) + [`language/js.md`](./language/js.md) (first language).
> Specs are the contract. You do not edit spec files — you satisfy them.

## 1. What you are building

A standalone provable execution module, three paths:

```
COMPILE PATH (publisher-side, deterministic, seed-free):
  { script bytes, image_id, compiler_image? }
  ──> [1] bundle ──> [2] subset check ──> [3] WASM emit ──> [4] wasm→RV64I ──> artifact
  each stage deterministic; stage-2 rejects cite rule IDs + locations (language/js.md §3)

RUN PATH (any host):
  { artifact, input_bytes, seed, step_limit, run_memory_limit, max_cycles }
  ──> boundary checks (IO-B1…B5, IO-B7, IO-B8) ──> proof backend (the module's open-magnetar fork) ──>
  { receipt }   ← zksandbox.md §3.3; produced for EVERY status the runtime can reach

VERIFY PATH (anyone):
  receipt ──> seal validates against image key + seal claim equals receipt fields + trusted image_id
  ──> ACCEPT / REJECT (ms, no re-execution)
```

## 2. Features

**Phase 0 runs first, in parallel. Nothing else opens until both exit green.**

| ID | Feature | Acceptance |
|---|---|---|
| **F-00** ✅ **DONE** | **Numeric-law spike (gating).** Implement `numberToString(x,10)` per `language/js.md` annex A.3 with exact integer arithmetic, plus a correctly-rounded soft-float `+ - * / sqrt` with NaN canonicalization, and measure both under RV64I soft-float (no M). | A working `fmt_f64` implementation **+ a table of cycle costs for 20 float-edge cases** + a written **go/no-go recommendation** in `docs/spike-numeric.md`. Two accepted outcomes, both pre-approved — **no re-consultation needed, but do NOT silently pick (b); the report must show the measurement**: **(a)** f64 printing proven feasible → annex A stands as written, vectors land. **(b)** proved impractical → that image bans float operations via manifest `language.floats: false` — a profile change, **not** a spec fork. *Scope note:* this describes **(b1)** only. (b1) restricts the existing `number` type; it does not introduce an integer type. **(b2)** — a genuine integer type — is a **language change**, not a profile change: `language/js.md` §2.1 pins `number` as "IEEE-754 binary64, one and only one numeric type", so (b2) would have to amend the value law, literal and operator rules, JSON number encoding, annex A and the vector suite. The two columns are not interchangeable and a ruling must name which one it means.. **RULED 2026-12-14: outcome (a) — v1 ships `floats: true`; (b1) and (b2) are NOT adopted.** Cost was measured first, so the ruling was made with both columns on the table: arithmetic 107–1,688 cycles/op, anchored conversion ~0.14× ceiling, measured (b2) ~10k cycles (~60× cheaper, `docs/spike-numeric.md` §5b). Declined on **language** grounds, not cost — natural JS is worth more than the saving. **Still owed:** a working f64 `numberToString`; the cost no longer decides the outcome, but the implementation is still F-00's acceptance. **PROGRESS 2026-12-14:** an anchored implementation now exists as an UNCOMMITTED draft at `probes/f00-numeric/fmt2.c` — it builds and runs, passes 6/14 named oracle cases, and its passing cases cost **108k–228k cycles** (the §5 analytic ~0.60M was ~2.6–5.6× pessimistic). Open defects, measurements and the build command are in `probes/f00-numeric/README.md` under "Status of the numberToString half". It is deliberately uncommitted: 8/14 named cases still fail. The (b) columns below are retained as the record of what was measured and declined. Outcome (b) MUST be measured as **two separate go/no-go columns**, not one blurry result: **(b1)** f64 storage with integer-only values (still pays soft-float; saves only printing) and **(b2)** a genuine integer type (much bigger savings, much bigger language change). **Floats are always in the runtime** (ruling 2026-12-13): the softfloat library runs inside it, pinned by `softfloat.hash` in the manifest. The F-00 report must also state the **multiply-cycle share** of the measured workloads — it sizes the multiply precompile's value (ruling: multiply/divide become precompiles, the M extension is not planned). |
| **F-VS** | **Vertical slice (gating) — ✅ DONE (Phase 0, historical record; do not re-run).** A hand-written micro-program (**≤12 ops: arithmetic + a string return**) compiled **straight to RV32IM**, run in a zkDTVM guest, one seal produced and verified end-to-end. **No subset validator, no bundler, no WASM stage — the program is hand-compiled.** Purpose: surface zkDTVM's real ABI and constraints before any compiler investment. *Post-pivot note (2026-12-13): zkDTVM is not in the product path; its measured constraints live in `probes/NOTES.md`, which remains binding input for F-04's mapping table.* | (a) **Seal-claim compatibility, tested against the FULL claim tuple** `(image_id, artifact_hash, input_hash, step_limit, run_memory_limit, max_cycles, output_hash, status, steps_used, hash(outbound_requests))` — testing only four fields could false-positive "compatible". If zkDTVM's seal commits to a fixed shape that cannot express the full tuple, **the receipt adapts before any compiler work**. (b) **Fixed proving overhead** for the trivial program measured (the floor number). (c) **Seal size** for the trivial program measured (determines whether receipts are small enough to embed). (d) All learnings written to `probes/NOTES.md`, which is **binding input for F-04's mapping table**. |

**Phase 1 — the compiler.**

| ID | Feature | Acceptance |
|---|---|---|
| F-01 | Subset validator (stage 2) — rule table, AST walk, **plus the static shape checker** | all reject-vectors in `vectors/reject/` fail compile citing exact rule IDs **JS-B1…JS-B19** and a location; clean corpus passes; shape annotations are enforced (undeclared key read → compile error; `JSON.parse` without a declared shape → reject) |
| F-02 | Bundle stage (stage 1) | deterministic: same script → bit-identical bundle bytes. Bundler pinned in `compiler/tool-versions.json`; **no lockfile-less builds**; CI runs the bundle stage **twice on two runners** and compares hashes. **Defined fallback:** if the bundler cannot be made byte-stable at its pinned version, moving the bundle stage into the Rust binary (parser + emitter in-crate) is a defined F-02 alternative — **to be decided before starting, not assumed**. `compiler_image` pins the **Node runtime and the bundler version both** |
| F-03 | WASM emission (stage 3) | canonical WASM within the closed feature set (zksandbox.md §5); byte-identical across runs; maps 1:1 to the pipeline grammar |
| F-04 | wasm→RV64I bridge (stage 4) | mapping shipped as data at `compiler/crates/zkvm-bridge/mapping.toml`; **stage-3 input is MVP+memory64 only (i64 linear-memory addresses/operands, i32 lengths/indices/conditions; no memory32);** all stage-4 invariants (zksandbox.md §5) hold; `probes/NOTES.md` from F-VS is honoured; bridge ELF behaves identically to the WASM on a reference runtime — differential test green in CI. **Also report:** runtime startup cycles and cycles-per-runtime-step for a hello-world artifact — these two numbers set every capacity estimate. The emitted code MUST NOT re-read the artifact from `input` after step 0 (zksandbox.md §4.2 rule 3) |

**Phase 2 — the runtime and the module.**

| ID | Feature | Acceptance |
|---|---|---|
| F-RT | **Runtime library** — split in **`tasks/feature/F-RT-tasks.md`** (RT-1…RT-6). The deterministic runtime compiled into the runtime: string methods over UTF-8 bytes, `JSON.parse`/`stringify` with the pinned canonical form, array methods, pinned stable merge sort (annex B.2), `crypto.sha256`, `__seed()`, the pinned case-mapping tables (annex B.4), the softfloat library, the fault table (annex C.2), and the **self-counting step counter** (ruling ①: the runtime counts its own steps, commits the count in the bound claim tuple, and halts at `step_limit`; ≈2 cycles/step), and the arithmetic builtins with **two implementations each**: the soft path (plain RV64I, always correct, used when the image has no precompile) and the precompile path (`ecall` into `mul64` / `divrem64` / `sha256_compress` when the manifest lists them, §3.6). The two MUST agree byte-for-byte on every input — that is what the differential vectors check. Written in Rust, cross-compiled to RV64I. **Every I/O builtin is implemented here** — there is no host-supplied fallback for any slot (zksandbox.md §3.5), so an incomplete runtime is an incomplete module, not a degraded one. | every builtin in `language/js.md` §2.4 has an implementation; the `string`, `control`, `slot` and `limits` vectors pass against it; fault messages match annex C.2 byte-exactly. **The four state-discipline rules of zksandbox.md §4.2 hold** — all mutable state in runtime memory, slot calls atomic with respect to a step boundary, artifact read into RAM once at step 0, snapshot is a fixed-size commitment. They cost nothing here and each one is a rewrite if violated later. **This is real scope — do not discover it late.** |
| F-05 | Backend-fork integration + runtime image manifest — **staged** | **F-05a:** integration proven locally by the builder — pinned `image_id`, one seal, and verifier output **pasted into the PR**, **plus the runtime build recipe checked in and a documented local reproduction procedure** (pasted output alone is not acceptance). **F-05b:** CI-reproducible runtime build, **gated on the backend fork's hardening milestone** (the fork is the module's own; hardening and audit are module work items, zksandbox.md §8). `images/<image>/manifest.json` complete and `image_id` matches `SHA-384("zksandbox/image/v1\0" ‖ manifest_bytes)`; **seal determinism**: two runs on the same vk and input produce byte-identical seals |
| F-05c | **Narrow backend boundary.** A wrapper over the fork's SDK exposing keygen/execute/prove/verify only, with the security profile **pinned at the boundary** (rulings ⑤⑥: `pcs = ligerito`, `pcs_profile = provable-120`, `hash_profile = sha384` — no caller-supplied prover params pass through, and the `test` / `conjectured-100` profiles are unreachable), `SdkError` mapped to **out-of-model errors (no receipt)** per zksandbox §3.3 — a boundary/backend failure never emits a status or receipt — and a distinct error type for a receipt whose backend this build cannot run (kept separate). | boundary surface documented + tested; profile pin enforced (unsound profiles unreachable — a test-profile key is rejected, `IO-B8`); no pass-through params |
| F-04p | **Precompiles (backend fork).** Build the module's precompile menu from zksandbox.md §3.6: Tier 1 `mul64` (64×64→128) and `divrem64`; Tier 2 `sha256_compress` / `sha256_extend`. **RULED 2026-12-17: `mul64` and `divrem64` are both mandatory v1 requirements** — v1 budget is baseline T = 2^18 (262,144 cycles, ~473 MiB RSS) with a <1 GiB ceiling at T = 2^19; soft-multiply `numberToString` needs T = 2^20–2^22, and conversion is 99.5% multiply. One invocation mechanism for all of them (`ecall` + selector register, arguments in `a0`/`a1`, result in the selector register — zkDTVM's `syscalls.rs` shape). **Layout ruling (design rule 2, 2026-12-17):** SIMD instance is 64 cycles (`c=6`), `NW=131,072`; committed bits/cycle stays 2,048 (`131,072/64 = 8,192/4`), leaving **7,680 bits/instance (120 bits/cycle)** reserved for precompile witness; `S_in`/`S_out` stay 256 bits. No speculative widening beyond the reserve — if a gadget needs more, raise `c` (memory-neutral) or cost it explicitly. Higher-tier algorithms (256-bit, field towers, curves) compose as ordinary code over `mul64`/`divrem64`; only non-composable hot primitives get their own Tier-2 gadget. Each entry ships as its own commit with KAT vectors and a measured cycle cost. | **Blocking answer first: ✅ ANSWERED 2026-12-14 (`docs/oq13-gadget-decode.md`) — yes, a selector needs no new per-cycle column** (headroom is exactly zero, but `rf` has 16 free bits at 48..63). **Next blocker is design, not width:** where the product's high half lives, and the `Op`/ROM-row extension a selector-bearing precompile needs. Then, per entry: KAT vectors green, measured cycles per call vs the in-runtime cost it replaces (e.g. `mul64` vs the measured 600–786 soft multiply — the spec's ≈522 is a tighter loop, see `docs/spike-numeric.md` §5), and the manifest's `precompiles` list matches what the circuit actually provides |
| F-06 | Receipt assembly | receipt matches zksandbox.md §3.3 **exactly** — `{v, image_id, artifact_hash, seal, input_hash, step_limit, run_memory_limit, max_cycles, output_hash, steps_used, status, outbound_requests}`; hashes use the §3.4 domain separation; **every runtime-reachable status produces a receipt**, with the outcome document for non-`OK` and its `status` equal to the receipt's; `image_id` is the manifest hash, never `vk.digest()`; **each field's authority follows the §3.3 table** (bound by the backend statement / committed by the runtime / recomputed by the verifier), `status` travels on the `exit_code` channel under the total, injective map, and the verifier rejects `VR-B7` (exit code outside the status image, or an outcome document that disagrees); the `exit_code` map is total and injective over all ten status values, `INTERNAL_FAULT` included; limits are read from the bound input region and disagreement with the tuple is `VR-B8` |
| F-07 | Vector runner | runs all **seven** classes in `vectors/`; one command; exit code = pass/fail; runs standalone AND in CI; asserts `expected_output_hash` **and** `expected_status` |
| F-08 | Verify wasm | `verifier/` wasm verifies a seal in browser + node without prover code; rejects `VR-B1…VR-B8` correctly, and accepts a synthetic `INTERNAL_FAULT` receipt under the status image |
| F-06b | **Chained receipts / recursive backend — v2, explicitly OUT of Phase 1.** Prove a long run as a chain of block proofs, each consuming the previous block's final-state commitment, bound by a master tree over sub-roots. Bounds memory but multiplies evidence bytes (N × ~600 KB), so it is the fallback for runs that do not fit, not the default. | **Not scheduled.** Gates: (a) a recursion circuit in the fork, (b) a "prove this trace" API in the SDK (today `prove()` re-executes), (c) a wire-format amendment for chain-shaped receipts + new VR rules. Recorded so it enters the roadmap as a design, not as drift |
| F-10 | **Q10 — out-of-core proving feasibility (measurement, not a feature).** Can the witness → build-G → commit → pcs-open phases run disk-backed (mmap or explicit spill) on the fork as it stands? The prover is fully in-memory today (`om-prover/src/prove.rs` collects columns into `Vec<>`s; no mmap/spill path in `om-prover` or `om-pcs`). If yes, one proof with disk-bounded RAM beats chunked proving for v1. | **Report only:** (a) which phase blocks it, if any; (b) peak RSS as a function of T with spilling (today 6.39 GiB at T=2^22); (c) wall clock vs the 94.7 s in-memory baseline; (d) peak scratch size and whether an ordinary computer can be assumed to have it. Verdict rule: ≥5× RAM reduction for <2× wall clock ⇒ out-of-core beats F-06b for v1 |
| F-09 | **End-to-end artifact pipeline (release-acceptance; formerly V-1).** Real script + input + seed → shipping lowering/bridge → RV64I ELF/runtime → pinned low-A image/artifact/bound region → real proof → canonical receipt → verified. | Split in **`tasks/verify/F-09-tasks.md`** (F-09a guest-side canonical claim-tuple emission, F-09b live pipeline harness, F-09c command/CI/evidence); normative acceptance in `spec/zksandbox.md` §7; low-A `images/js-v1-a20/` only, no A=28; tampered output must reject `VR-B6` |
| F-11 | **Vector-driven conformance gate (release-acceptance; formerly V-2).** | F-07 runner reads every `vectors/*/case.json`, asserts expected input/output/status hashes; remove/derive hand-copied runtime test expectations once wired |
| F-12 | **Independent runtime oracle/differential (release-acceptance; formerly V-3).** | Independent semantics oracle plus extended Node/WASM differential beyond bridge ops |
| F-13 | **Negative/edge fuzzing (release-acceptance; formerly V-4).** | Malformed input region, truncated artifacts, huge lengths, boundary offsets, NaN/softfloat edges, deep recursion/JSON, fault messages |
| F-14 | **Verifier/receipt layer tests (release-acceptance; formerly V-5).** | Full `VR-B1…B8`, synthetic `INTERNAL_FAULT`, image reproducibility (F-05) and release-process checks beyond the F-08 matrix |
| F-15 | **Close RT-6b adapter gaps (DONE; formerly V-6).** | Full 102/102 adapter pass and F-07 runner/CI packaging (see `TASKS.md`) |

## 3. File structure (you create these; never move spec files)

```
compiler/
  tool-versions.json      # F-02: pinned Node runtime + bundler version
  crates/zkvm-subset/     # F-01: reject engine (rule table; AST walk) + static shape checker
  crates/zkvm-bridge/     # F-04: wasm→RV64I mapping.toml (data) + emitter
  crates/zkvm-receipt/    # F-06: receipt canonical assembly
  crates/zkvm-runtime/    # F-RT: deterministic runtime library
  crates/zksandbox-cli/   # CLI: `zksandbox check|compile|run|verify|vectors|image`
                          #      crate name zksandbox-cli, [[bin]] name = "zksandbox"
backend/                  # F-05c/F-04p: vendored open-magnetar fork (fork source; upstream provenance in backend/PROVENANCE.md)
images/<image>/           # F-05: runtime build recipe + manifest.json + pinned image ID
probes/                   # non-product instruments: F-VS micro-guest, difftest guests, NOTES.md
verifier/                 # F-08: wasm verifier build
vectors/                  # F-07: cases per vectors/README.md contract (v0.3)
docs/                     # user-facing docs, separate from specs
```

**Fixed by spec (do not touch):** `spec/**`, `vectors/README.md` (harness contract),
`rust-toolchain.toml`, CI files (extend only — adding `setup-node 22` at an exact
version and the two-runner bundle-hash job is expected, not optional).

## 4. Test cases (the determinism gate)

**`vectors/README.md` is the single source of truth for the case schema.** This section
states minimums only; it does not restate the schema.

- **float-edge** ≥ 20 cases: the annex A.6 mandatory list — `0.1+0.2`, `-0` and its
  conversion, `1/-0`, smallest/largest denormals, `MAX_VALUE`, `MIN_VALUE`, `2^53` and
  `2^53+1` **as literals**, `2^53+2`, `9007199254740993` as a literal, `1e21`, `1e-7`,
  `123456789012345680000`, `0.000001`, `5e-324`, `1.7976931348623157e308`, `NaN`,
  `-Infinity`, `%` on negative operands — **plus** the generated property test over a
  pinned bit-pattern sequence. `**` is banned: write powers as literals or `*`.
- **string** ≥ 15: **byte** `length`, byte indexing, multibyte boundaries, byte length
  of 2/3/4-byte codepoints, `slice` alignment (constant misaligned → reject; dynamic →
  `STRING_BOUNDARY`), empty-separator `split`, `split`/`replace` `$` patterns, case
  mapping incl. `ß`→`SS` and Final_Sigma, canonical JSON key order **with integer-like
  keys**, optional fields serializing as `null`
- **control** ≥ 15: closures over loop vars, `switch` fallthrough, `try`/`finally` order,
  rest/spread bounds, `sort` stability and pinned comparison order, unlabeled
  `break`/`continue`
- **slot** ≥ 8: `crypto.sha256` known-answer, `__seed()` known-answer against a
  fixed seed **plus idempotence** (same value on repeated calls), `output.write`
  ordering, `outbound.request` ordering and its receipt field — all against the
  in-runtime implementations
- **reject** = exactly one per rule **JS-B1…JS-B19** (19 cases), each proving the cited
  reject fires
- **determinism** ≥ 10: same input → same `output_hash` across the independent vector
  generator / compiled artifact / repeated runs; plus bundle-hash identity across the CI
  OS matrix
- **limits** ≥ 14: step trip, memory trip, frame trip, output cap; each catchable fault
  (`ARRAY_BOUNDS`, `SHAPE_MISMATCH`, `STRING_BOUNDARY`) **caught and uncaught**;
  `UNCAUGHT` for a program `throw`; and one case per remaining reachable fault (R-08,
  R-09, R-17, R-21)

Every case: `case.json` per `vectors/README.md` §2 + `script.js` — the hash is the truth.
**Adding a rule to a language spec REQUIRES adding its reject vector in the same commit;
adding a runtime fault or a status value REQUIRES adding its `limits` vector in the same
commit.** `INTERNAL_FAULT` is not script-reachable, so its check is the verifier-side
synthetic receipt in F-08 instead of a `limits` vector.

## 5. Deliverables (what you hand in)

1. Working CLI: `zksandbox check script.js` → pass | `REJECT JS-Bn: <reason> at
   <location>`; `zksandbox compile script.js --image <image_id>` → artifact +
   `artifact_hash`; `zksandbox run <artifact> --input <file> --seed <hex> --steps <n>
   --memory <n>` → receipt JSON; `zksandbox verify <receipt>` → accept/reject citing
   `VR-Bn`; `zksandbox vectors run`; `zksandbox image info` → pinned `image_id` +
   manifest hash
2. `docs/spike-numeric.md` from F-00 (measurement table + go/no-go, both (b1) and (b2)
   columns) and `probes/NOTES.md` from F-VS
3. Runtime image + `manifest.json` + pinned `image_id` + checked-in build recipe +
   documented local reproduction procedure (F-05)
4. `compiler/tool-versions.json` with the pinned Node runtime and bundler version (F-02)
5. Full vector suite (§4) green via one command
6. `verifier/` wasm build (F-08)
7. CI green: `cargo build && cargo test && cargo clippy -D warnings` + vector runner,
   on a two-OS matrix, with the two-runner bundle-hash job
8. **docs/** (user-facing, separate from specs): quickstart for each CLI verb

## 6. Acceptance (how this gets verified)

**Install** (required so the acceptance commands are reproducible on a clean clone):

```bash
cargo install --locked --path compiler/crates/zksandbox-cli
```

**Clean-clone acceptance — everything except F-05b.** The runtime image build requires the
backend fork's toolchain at the version pinned in `images/<image>/`; pin it, make the recipe
reproducible, and do not assume network access at verify time.

```bash
cd compiler
cargo build --locked && cargo test --locked && cargo clippy --locked -- -D warnings
cargo install --locked --path crates/zksandbox-cli --root ../.zkbin     # installs `zksandbox`
cd ..
export PATH="$PWD/.zkbin/bin:$PATH"

zksandbox vectors run                                   # all seven classes green
zksandbox check vectors/reject/JS-B1/script.js           # expect: REJECT JS-B1 at <location>
zksandbox check vectors/reject/JS-B19/script.js          # expect: REJECT JS-B19 at <location>
zksandbox compile examples/hello.js --image <image_id>   # expect: artifact + artifact_hash
                                                        #         two runs byte-identical
zksandbox run <artifact> --input examples/input.json \
                         --seed examples/seed.hex \
                         --steps 100000000 --memory 16777216
                                                        # expect: receipt with seal, status "OK"
zksandbox verify <receipt>                              # expect: accept
zksandbox image info                                    # expect: pinned image_id + manifest hash
```

**F-05b acceptance — separately gated** on the backend fork's hardening milestone: the
runtime build runs in
CI and reproduces the pinned `image_id`. The reproduction procedure MUST include the
prover's own phase tracer (`OM_TRACE=1`) — it is the only instrument that makes the
residency claims checkable, it is already built in, and it costs nothing to require
(review Q6c). Until then, F-05a (local proof + checked-in
recipe + documented reproduction procedure) is the accepted form, and acceptance of
everything else proceeds on a clean clone.

Acceptance = all clean-clone commands exit green on the first try after your final push.
Partial passes return the work order with the failing feature ID.
