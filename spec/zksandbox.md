# zksandbox.md — PRD: Provable Execution Module

> **What zksandbox is:** a standalone, self-contained execution unit — zkVM + language engine — that runs any compatible program and returns a receipt. Bytes in → receipt out. Any host embeds it. Proof backends are pluggable inside it (first: zkDTVM).

<!-- zksandbox spec/zksandbox.md — decisions stay challengeable; rulings cite the conversation that settled them. -->

| | |
|---|---|
| **Status** | ✏️ Draft (Allan review pending) |
| **Created** | December 11, 2026 |
| **Updated** | December 12, 2026 |
| **Owns** | Engine layer architecture, guest images, artifacts, receipts, determinism law, toolchain pipeline contract, language qualification framework, versioning & rotation |
| **Defers to** | Proof-system math → the chosen backend (e.g. zkDTVM docs) · JS grammar, numeric law, status semantics → [`language/js.md`](./language/js.md) |
| **Companion** | [`spec/language/js.md`](./language/js.md) — first language definition · [`WORK-ORDER.md`](./WORK-ORDER.md) — the build order |
| **Enforced by** | `vectors/` (CI here) + every embedding host's own CI running the same vectors |

---

## 1. Purpose & Module Boundary

**Purpose:** define the standalone provable execution module — its contract, determinism law, toolchain, and rotation rules — precisely enough that a builder can implement it without asking questions, and a verifier can accept or reject the result with commands.

**Module boundary (standalone — decision 18:58/21:44):**

```
COMPILE:  { script bytes, image_id, compiler_image? }      ──> { artifact bytes, artifact_hash } | REJECT { rule_id, location }
RUN:      { artifact bytes, input_bytes, seed, gas_limit, memory_limit, host_functions? }
                                                          ──> { receipt } | REJECT { rule_id, location }
VERIFY:   { receipt, image registry }                       ──> ACCEPT | REJECT { rule_id }
```

The compile path has **no seed** — compilation is seed-independent by construction.

### 1.1 INPUT / OUTPUT fields

| Field | Direction | Law |
|---|---|---|
| `script` | compile in | raw program bytes; size ≤ the target image's `max_script_bytes` |
| `image_id` | compile in | **required** — the target guest image. Supplies the backend selector, the language profile, and the publish-time limits the artifact is built against |
| `compiler_image` | compile in | optional; defaults to the module's pinned compiler. Pins the factory **including the Node runtime and the bundler version** (§5) |
| `artifact` | run in | artifact bytes (§3.2); size ≤ manifest `max_artifact_bytes` |
| `input_bytes` | run in | arbitrary bytes, MUST be well-formed UTF-8 (`IO-B1`) |
| `seed` | run in | **exactly 32 bytes**, required (`IO-B2`). The module's only entropy source (§4) |
| `gas_limit` | run in | positive integer, guest instructions (§3.3) |
| `memory_limit` | run in | positive integer ≤ manifest `max_memory_bytes`; MAY lower the ceiling, MUST NOT raise it (`IO-B5`) |
| `host_functions` | run in | optional; fills slot implementations the module does not provide (§3.5) |
| `receipt` | run out | §3.3 — the stable contract, including `outbound_requests` and `status` |
| `rule_id`, `location` | reject out | every reject cites a rule ID and a location (`<stage>:<path>:<line>:<col>` or `<stage>:<field>`) |

### 1.2 Boundary rejects

The module rejects at its own boundary — before any guest code runs — with these IDs.
A boundary reject produces no receipt and no seal.

| ID | Condition |
|---|---|
| `IO-B1` | `input_bytes` is not well-formed UTF-8 |
| `IO-B2` | `seed` missing, or not exactly 32 bytes |
| `IO-B3` | artifact header malformed, or `artifact_format_version` unsupported |
| `IO-B4` | artifact `backend` or `language` unknown to this module build |
| `IO-B5` | `gas_limit` or `memory_limit` not a positive integer, or `memory_limit` above the image ceiling |
| `IO-B6` | the host has not admitted the full v1 slot table (§3.5) for the requested backend |
| `IO-B7` | `image_id` unknown to this module build (compile path), or `script` / artifact over the image's publish-time limit |

Compile-stage rejects cite language rule IDs (`JS-Bn`, `language/js.md` §3) for anything
the subset validator decides, and `IO-Bn` for boundary conditions. Run-stage rejects
cite `IO-Bn`. Verify-stage rejects cite `VR-Bn` (§3.4).

---

## 2. Architecture

The module is one layer with two pluggable halves and one fixed contract. Everything marked ⧉ is replaceable; the receipt is the stable surface.

![zksandbox architecture](./architecture.svg)

| Component | What it is | Replaceable? | Pinned by |
|---|---|---|---|
| **Proof backends** (inside the module) | guest machines: each a backend+language bundle (e.g. `backend: zkdtvm` = RV32IM machine + AOT'd JS language) | **Yes** — via the artifact's backend selector | guest `image_id` |
| **Receipt** | `{v, image_id, artifact_hash, seal, input_hash, output_hash, gas_used, status, outbound_requests, host_float_impl?}` | No — the stable contract | this spec §3.3 |
| **AOT toolchain** | compile factory (bundle → subset-check → WASM → wasm→riscv → artifact) | Yes, versioned | `compiler_image` |

**The embedding host** (whatever runs zksandbox — a network node, a CLI, a browser) is *outside* this spec entirely: it fills the host-function slots, supplies inputs, and consumes receipts. zksandbox neither knows nor cares what the host is.

**The swap line:** proof backends are added and retired through the module's backend selector and release process. Old receipts stay valid forever under their own image pins — no migration, ever (decision 12:42/14:20).

**The toolchain is not a runtime layer.** It is an off-module factory: whoever publishes an artifact runs it on their machine (decision 12:29 — compile locally, prove locally), and hosts only execute and verify.

---

## 3. Guest Images, Artifacts & Receipts

### 3.1 Guest images

A guest image is a **bundle**: one machine (ISA + proof system) and one language
definition (per `spec/language/`). The bundle is built once, pinned by hash
(`image_id`), and never mutated — a change is a new image.

**Manifest.** The bundle's manifest is canonical JSON; `image_id =
SHA-256("zksandbox/image/v1\0" || manifest_bytes)`.

```
manifest = {
  "v": 1,
  "backend":   { "id": "zkdtvm", "version": "<string>", "verifying_key": "<hex>" },
  "language":  { "id": "js", "spec_version": "<semver of spec/language/js.md>",
                 "ecma_edition": "<string>", "unicode_version": "<string>",
                 "floats": true },
  "limits":    { "max_memory_bytes": n, "max_frames": 1024, "max_output_bytes": n,
                 "max_script_bytes": n, "max_artifact_bytes": n },
  "slots":     [ "output.write", "crypto.sha256", "outbound.request" ],
  "allocator": { "id": "<string>" },
  "softfloat": { "id": "<string>", "hash": "<hex>" },
  "tables":    { "case_mapping": "<hex>" }
}
```

Every field is normative.

- `language.ecma_edition` and `language.unicode_version` are what make "where the spec
  is silent, ECMAScript applies" well-defined (`language/js.md` §1, annex C.1).
- **`language.floats`** is the language profile switch. `true` = the image exposes f64
  arithmetic and annex A printing. `false` = the image's language profile bans every
  float operation, and the subset validator rejects them. This is how the F-00 outcome
  (b) lands **as a manifest change, not a spec fork** — the language spec does not fork,
  the image profile does. A program compiled against a `floats: false` image is a
  different artifact and produces receipts under a different `image_id`.
- `allocator` is identified but **not hash-pinned**: allocation is unobservable by
  contract (§4.1), so the strategy is an implementation freedom.
- `softfloat` IS hash-pinned, because every f64 result depends on it (annex A.2).
- `tables.case_mapping` is hash-pinned (annex B.4).

### 3.2 Artifacts

An artifact is a self-describing, immutable byte string:

```
artifact := magic(8) || u16be(format_version = 1) || u16be(meta_len) || meta(meta_len) || payload

magic    = "ZKSBART\x01"
meta     = canonical JSON:
           { "backend": "zkdtvm", "language": "js",
             "compiler_image": "<64 hex>", "image_id": "<64 hex>",
             "payload_len": n, "payload_sha256": "<64 hex>" }
payload  = the RV32IM ELF produced by stage 4
artifact_hash = SHA-256( "zksandbox/artifact/v1\0" || artifact_bytes )
```

The payload MUST be deterministic: no timestamps, no build IDs, no absolute or
host-specific paths, no debug-name sections, no uninitialized padding bytes. The
artifact carries no input and no seed — those are run-time inputs (§1.1).

### 3.3 Receipts

Every execution that reaches the guest produces a receipt, including runs that end in
a non-`OK` status — those are defined outcomes, not failures to produce a receipt.

```
receipt = {
  v,                  // receipt format version, = 1. Listed first: creation order.
  image_id,           // which guest bundle ran (pins machine + language profile + limits + tables)
  artifact_hash,      // which program ran  ← binds output to program
  seal,               // the proof-system's attestation (opaque, lowercase hex)
  input_hash,         // canonical input commitment (§3.4)
  output_hash,        // canonical output commitment (§3.4)
  gas_used,           // retired guest instructions
  status,             // OK | ARRAY_BOUNDS | SHAPE_MISMATCH | STRING_BOUNDARY | UNCAUGHT
                      // | GAS_LIMIT | MEMORY_LIMIT | FRAME_LIMIT | OUTPUT_LIMIT
  outbound_requests,  // declared external calls, in call order (canonical JSON array)
  host_float_impl     // OPTIONAL — present only when float ops are host-side (§3.5)
}
```

Field order in this listing is **creation order**. Canonical serialization still uses
the pinned key-order law (`language/js.md` annex B.3); `v` serializes first because it
is created first, not by special rule. The receipt contains no integer-like keys.

**What the seal covers.** The seal attests to the complete seven-field claim tuple:

```
( image_id, artifact_hash, input_hash, output_hash, status, gas_used,
  SHA-256(canonical_json(outbound_requests)) )
```

`v` is a format discriminator and is **not** part of the claim. A backend whose seal
commits to a different tuple is **not conformant**.

**Why `artifact_hash` is in the receipt.** Without it, a receipt proves only that *some*
program in image X produced output Z for input Y — a verifier cannot check *which*
program, and would have to be shipped the artifact to do so, defeating self-contained
millisecond verification. It costs 32 bytes.

**Why `gas_used` and `status` are in the receipt, and `memory_used` is not.** This is a
deliberately coupled pair of decisions:

- `gas_used` + `status` make the limits contract **verifiable**: a verifier can check
  that a run stayed within its limits, or ended in a defined limit status, without
  re-execution.
- `memory_used` is **deliberately absent**, because including it would make the
  allocator's internal strategy observable in the receipt and therefore pinned. Keeping
  it out is what buys the allocator freedom in §4.1. **Do not re-add `memory_used` to the
  receipt** — it would silently convert an implementation freedom into a determinism
  obligation.

**Verification is one uniform check:** the seal validates against the image's verifying
key, the seal's public claim equals the receipt fields, and the receipt's `image_id` is
one the verifier trusts. Any verifier — node, wallet, browser — checks the same bytes.

### 3.4 Canonical encodings & hash domain separation

- **Canonical JSON** — defined once in `language/js.md` §2.8 and used everywhere in this
  spec: no whitespace, `OwnPropertyKeys` key order, pinned escaping, pinned number form,
  depth ≤ 64.
- **Absent ≠ null.** In **module-level canonical structures** (the receipt, the outcome
  document, `outbound_requests`), an absent field is **omitted** — it is never emitted
  as `null`. An optional field that is not applicable is therefore absent from the
  serialization, and its absence is part of what the hash commits to. This is distinct
  from language-level record values, where a shape-declared optional field **always**
  serializes its key (as `null` when unset) so that JSON round-trips
  (`language/js.md` §2.1, §2.8).
- **UTF-8** — well-formed. The language cannot construct a lone surrogate
  (`language/js.md` §2.1), so UTF-8 output is well-formed by construction.
- **Hashes are SHA-256 over the canonical serialization**, each prefixed with a distinct
  ASCII label and `0x00` so no two commitment types can collide:

```
input_hash    = SHA-256( "zksandbox/input/v1\0"    || u64be(len(input_bytes)) || input_bytes || seed )
output_hash   = SHA-256( "zksandbox/output/v1\0"   || u64be(len(output_bytes)) || output_bytes )
artifact_hash = SHA-256( "zksandbox/artifact/v1\0" || artifact_bytes )
image_id      = SHA-256( "zksandbox/image/v1\0"    || manifest_bytes )
```

`input_hash` commits to **both** `input_bytes` and `seed`, because both are inputs to
the output function (§4). The receipt therefore needs no separate seed hash.

**Verify-stage rejects:** `VR-B1` seal does not validate against the image's verifying
key · `VR-B2` seal claim disagrees with a receipt field · `VR-B3` unknown or untrusted
`image_id` · `VR-B4` unsupported receipt `v` · `VR-B5` malformed canonical JSON in
`outbound_requests` · `VR-B6` `host_float_impl` present on a receipt whose image has
`floats: true` with guest-side floats, or absent when the image requires it.

### 3.5 Hostcall ABI

The hostcall surface is **closed and statically known** (decision 15:15, extended
2026-12-12). The v1 slot table lives in `language/js.md` §2.5; this section defines the
classes and the admission rule.

- **Named slots only.** A guest calls `__call(name, args)` with `name` a **string
  literal** from the slot table. A non-literal or unlisted name is a compile reject
  (`JS-B19`). There is no dynamic dispatch, no slot discovery, no host-defined slot
  names in v1.
- **The seed is not a slot.** `__seed()` is a language builtin (`language/js.md` §2.5),
  not a hostcall: it returns the run's 32-byte seed as 64 lowercase hex characters, raw
  and idempotent, with no hidden state. Programs derive their own stream from it. There
  is no `rng.*` slot in v1.
- **pure slots** — the result is a pure function of the arguments. They map to guest
  precompiles where the backend provides them, and to host-supplied functions
  otherwise; **the results MUST be identical either way**. A host-supplied pure slot is
  admitted only after the `hostcall` vectors pass against that implementation.
- **commit slots** — return no value; the guest commits bytes into `output_bytes`
  (`output.write`).
- **declaration slots** — return no value; the guest records a declared external call in
  `receipt.outbound_requests` (`outbound.request`). **Declarations are one-way: no
  response value re-enters the guest in v1.** This is what makes `outbound_requests` a
  pure function of the program, and therefore safe to commit inside the seal.
- **Admission.** A host MUST admit the full v1 slot table before a run; otherwise the
  boundary rejects with `IO-B6`. A call to a slot that is not admitted at run time is a
  defined outcome, never a crash.
- **Host-side floats (F-00 outcome (b) only).** If an image's language profile routes
  float operations to host-supplied implementations, those implementations are
  admissible **only after passing the `float-edge` vector suite**, and the receipt MUST
  carry `host_float_impl` naming the admitted implementation. Float printing NEVER moves
  host-side unpinned — an unpinned host float implementation would make `output_hash`
  host-dependent and silently break the determinism law (§4). When floats are guest-side
  (the v1 default), `host_float_impl` is **omitted** from the receipt.
- Side-channel outputs are part of the receipt and opaque to the backend.

---

## 4. Determinism Law

**The law:** for any program in a qualified language, `output_bytes` is a **pure function
of `(artifact_hash, input_hash, gas_limit, memory_limit)`** — byte-identical across every
node, every platform, every year. Limits are *inputs* to the function, not environment:
two runs with different limits MAY produce different `output_bytes` (a limit trip is a
defined outcome), and both are correct.

- **No wall-clock.** `Date.now` and friends do not exist in qualified languages (see
  language specs).
- **No host entropy.** All randomness flows through the 32-byte `seed` supplied at the
  I/O boundary, read via `__seed()`. `input_hash` commits to the seed.
- **No ambient authority.** No globals, no environment, no locale, no timezone, no
  filesystem, no process state, no host-provided values that are not in the slot table.
- **Float discipline.** IEEE-754 binary64, round-to-nearest-ties-to-even, correctly
  rounded operations only, NaN canonicalized, `±0` preserved, no FMA contraction, no
  extended precision, no fast-math, no host libm (`language/js.md` annex A.2). Applies
  only to images whose profile has `floats: true`.
- **Limits are part of the contract.** Static limits at publish (script size, artifact
  size) and dynamic limits at run (gas, memory, frames, output size) — a run that trips
  a limit is a *defined* outcome with a committed outcome document, not a crash.
- **No identity-derived observables.** Identifiers are content-derived, never counters;
  nothing observable may be derived from an address, an allocation count, or an object
  identity beyond reference equality.

### 4.1 Memory model

Three normative paragraphs, no more.

**Allocation.** Memory is one linear region with a **deterministic bump allocator**. The
allocation *pattern* is not observable in `output_bytes`: implementations MAY vary
allocator strategy — including capacity growth policy — as long as outputs match. The
execution trace differs between implementations, but only the receipt binds, and the
seal binds the backend's own trace convention. This is why `memory_used` is absent from
the receipt (§3.3) and why `allocator` is identified but not hash-pinned in the manifest
(§3.1). Capacity is bounded by the memory ceiling; growth policy (e.g. amortized
doubling) is an implementation freedom because it is not observable in output.

**GC.** None in v1. Records, arrays and strings live for the whole run; freeing is the
allocator's business and is unobservable. Rationale: GC timing is a classic
nondeterminism source, and v1 has no long-running programs where it matters. A pinned
deterministic collector is a v2 item (§9.6).

**Ceiling.** The module fails **deterministically** at the memory limit: `status =
MEMORY_LIMIT`, with the same failure shape across every host — a defined outcome with a
committed outcome document, never a crash, never a hang, never a host-dependent
allocation failure. `memory_limit` MAY lower the manifest ceiling and MUST NOT raise it
(`IO-B5`).

---

## 5. AOT Toolchain

The publisher-side pipeline — four stages, one determinism requirement:

| Stage | What | Determinism requirement |
|---|---|---|
| 1. Bundle & prune | pinned front-end | exact version pinned in `compiler/tool-versions.json`; no lockfile-less builds; output normalized (below) |
| 2. Subset check | language spec validator (rule-cited rejects + static shape check) | every reject cites a rule ID and a location |
| 3. WASM emission | canonical WASM, closed feature set (below) | canonical encoder, tool-pinned |
| 4. wasm→riscv | the thin bridge we build | mapping table shipped **as data** + invariants (below) |

**Stage 1 pinning.** The bundler version is pinned in `compiler/tool-versions.json`, and
`compiler_image` pins **both the Node runtime and the bundler version** — a Node
dependency is part of the compile factory, so it is part of the pin. CI installs with
`setup-node 22` at an exact version and never resolves floating versions. CI runs the
bundle stage **twice, on two runners**, and compares bundle hashes; a single-runner
determinism claim is not a claim, it is an assumption.

**Stage 1 normalization.** The bundle MUST contain no comments, no source maps, no
absolute or host-specific paths, no timestamps, no build IDs, no hash salts, and its
module order MUST be a deterministic function of the canonical module IDs (sorted, not
resolution order).

**Stage 1 fallback (defined alternative, not a casual note).** If the bundler cannot be
made byte-stable at its pinned version, moving the bundle stage into the Rust binary is a
**defined F-02 alternative** (parser + emitter in-crate), **to be decided with Allan
before starting, not assumed**. This is a project-scale decision, not an implementation
detail.

**Stage 3 closed WASM feature set.** Core WebAssembly 1.0 (MVP) **only**. No GC, no SIMD,
no threads, no tail calls, no reference types, no multi-memory, no exception handling, no
bulk memory. The canonical encoder MUST emit sections in the fixed spec order, minimal
LEB128 encodings, no padding, no custom sections except a single deterministic
`.zksandbox` metadata section, function and type indices assigned in source order, and no
debug-name sections.

**Stage 4 mapping table.** The wasm→RV32IM mapping is **data**, not code, at
`compiler/crates/zkvm-bridge/mapping.toml`. It MUST be a total function over the stage-3
instruction set, and the emitter MUST satisfy these invariants:

- no undefined behaviour: integer overflow wraps, division by zero and `i32.div_s` of
  `INT_MIN / -1` map to **defined** trap semantics, never host traps;
- all f64 operations route through the pinned soft-float library (`softfloat.hash` in
  the manifest) — no host FPU, no compiler-intrinsic float ops;
- no FMA contraction, no extended-precision intermediates, NaN canonicalized on every
  NaN-producing path;
- memory is one linear region; `memory.grow` maps to the arena ceiling and fails as a
  defined outcome (`MEMORY_LIMIT`) at the ceiling, never as an unbounded allocation;
- the hostcall trap mechanism is a single, versioned ABI (v1) — no per-backend variants;
- no instruction whose result depends on host state, uninitialized memory, or
  alignment-padding bytes.

**Compile determinism:** same `(script, compiler_image)` → bit-identical artifact. This
is the property compile-proofs attest (decision 12:42: compile and prove locally, hosts
verify the proof).

**First backend:** zkDTVM — chosen 2026-12-11 on: pure-hash security (PQC-consistent),
consumer CPU/GPU provability, EthProofs #1, dual MIT/Apache license (MIT arm taken),
reachable maintainers. Caveats logged: unaudited alpha, RV32IM (f64 in software — a
measured cost, not a blocker; RV64 successors on watchlist). The backend is **swappable
by design**; F-VS exists to verify that swappability is real before compiler investment
(WORK-ORDER §2).

---

## 6. Language Qualification Framework

A language enters the module only through a **language spec** in `spec/language/` that
proves determinism. The qualification bar:

1. **Grammar** — a **closed whitelist** (what exists), with an explicit catch-all reject
   rule for "not listed". Blacklists are not acceptable.
2. **Laws** — numeric semantics, string semantics, canonical printing, canonical
   encodings: all pinned byte-exact, in normative annexes.
3. **Banned constructs with rule IDs** — every rejection is citeable, and every rule is
   **statically decidable** (no rule may depend on a property that cannot be decided at
   compile time; where a property is undecidable, the rule bans the whole category, or
   splits into a compile reject for the constant case and a defined run-time trap for the
   dynamic case).
4. **Runtime error table** — engine-raised errors carry pinned `name`/`message` strings;
   host- or engine-worded messages are a determinism violation.
5. **Memory model** — allocation strategy, unobservability, ceilings, and the ban on
   identity-derived observables.
6. **Host surface** — a closed slot table with slot classes (pure / commit / declaration),
   an admission rule, and the seed channel.
7. **Limits and status** — every limit has a value, an enforcement point, and a defined
   status; the status enum is pinned, with catchability split per value.
8. **Vectors** — conformance suite + reject-cases (every ban has a vector proving the
   reject) + a limits class proving the defined outcomes.
9. **Differential oracle** — an independent reference for cross-checking, with an
   explicit **oracle scope** decided per vector by an `oracle` flag.

A new language is a **new file** in `spec/language/` — never an edit to this spec
(decision 16:58).

---

## 7. Conformance & Vectors

Vector classes (each program: input → expected output, byte-exact):

| Class | Proves |
|---|---|
| float-edge | numeric law (incl. canonical printing) |
| string | string law (byte length, UTF-8 boundaries, canonical JSON) |
| control | grammar completeness (closures, ordering, pinned `sort`) |
| hostcall | ABI stability across backends; pure-slot equivalence |
| reject-cases | every banned construct produces the cited rule rejection |
| determinism | same input → same output hash, cross-run / cross-platform / cross-OS bundle |
| limits | every limit and every runtime fault produces its defined, committed status |

**The embedding contract:** this repo's CI runs all vectors against the compiler +
backend; every embedding host's CI runs the same vectors against its verifier. The
vectors are the shared truth. The differential oracle is an **independent vector
generator**, not a JS runtime — a throwaway reference implementation of the pinned laws
(for annex A.3, any correctly-rounded shortest-roundtrip printer) that produces
`expected_output_hash` values. Its scope is decided **per vector** by the `oracle` flag
(`vectors/README.md` §3).

**Reject-vector discipline:** adding a rule to a language spec REQUIRES adding its reject
vector in the same commit; adding a runtime error or a status value REQUIRES adding its
`limits` vector in the same commit. A rule without a vector is not enforced.

---

## 8. Versioning & Rotation

- The **backend selector** is the artifact's `meta.backend` field; `compiler_image` pins
  the factory (including the Node runtime and bundler version); `image_id` pins the guest
  bundle.
- The receipt carries `v` as its first field; a verifier MUST reject an unsupported `v`
  (`VR-B4`). `v` is a format discriminator and is not part of the seal claim (§3.3).
- Backends are **added** when: qualified language + vectors green + audited (for
  third-party proof systems: audit or equivalent public validation).
- Backends are **retired** only after their successor reaches audit+maturity — the
  epochs discipline (new backend ships, old one sunsets on a schedule).
- Proof-system rotation follows the epochs pattern: suites enter and retire on a
  schedule, receipts stay valid under their original pins. RV64 successors (Magnetar,
  eprint 2026/2423) tracked; re-check trigger: official repo or audit news.
- A change to any hash-pinned component (`softfloat`, `tables.case_mapping`,
  `ecma_edition`, `unicode_version`, `language.floats`) is a **new image**, never a
  rebuild.

---

## 9. Open Questions

| # | Question | Status |
|---|---|---|
| 1 | f64 canonical printing under RV32 soft-float — cost | **law closed** (`language/js.md` annex A); **cost open** — measured in F-00, with (b1) f64 storage + integer-only values and (b2) a genuine integer type as two separate go/no-go columns |
| 2 | RegExp scope: RE2-safe class vs total ban | **closed: total ban in v1** (`language/js.md` JS-B5) |
| 3 | BigInt / `Map` / `Set` | deferred to v2 (JS-B9) |
| 4 | Async / hostcall cancellation semantics | **closed for v1**: no async, no responses, no cancellation |
| 5 | zkDTVM audit timeline | external; watched. F-05 is staged (a: local proof, b: CI-reproducible gated on v1.0/audit) |
| 6 | Deterministic GC | v1 has none (§4.1); a pinned collector is a v2 item |
| 7 | Correctly-rounded transcendental libm | v2 path for `language/js.md` JS-B17 |
| 8 | `ecma_edition` / `unicode_version` values for the first image | must be chosen and recorded in the manifest before the first guest build |
| 9 | Whether zkDTVM's seal can commit to the full seven-field claim tuple | **open, and gating** — F-VS answers it before any compiler work (WORK-ORDER §2) |
| 10 | Seal size for a trivial program | open — measured in F-VS; determines whether receipts are small enough to embed |
| 11 | Stage-1 bundler byte-stability at its pinned version | open — if it fails, the Rust in-crate bundle stage is a defined alternative decided with Allan before starting (§5) |

---

## 10. Revision Log

| Date | Change |
|---|---|
| 2026-12-11 | Initial draft: module boundary, architecture, guest images, receipts, determinism law, toolchain, language framework, conformance, versioning. |
| 2026-12-12 (a) | Added INPUT/OUTPUT fields and boundary rejects `IO-B1…B7`; guest manifest schema; artifact byte format and `artifact_hash`; canonical encodings and hash domain separation; verify rejects `VR-B1…B5`; closed hostcall ABI; determinism law extended to include limits; stage-1/3/4 pinning; 9-item language qualification bar; `limits` vector class; `architecture.svg`. |
| 2026-12-12 (b) | Writer directives 1–10 + rulings applied. Receipt finalized as `{v, image_id, artifact_hash, seal, input_hash, output_hash, gas_used, status, outbound_requests, host_float_impl?}` with the **seven-field seal claim** and `v` as a non-claimed format discriminator. Recorded the **`gas_used`/`status` in, `memory_used` out** coupling verbatim, including the "do not re-add `memory_used`" warning. Added §4.1 memory model (allocation unobservable / no GC / deterministic `MEMORY_LIMIT`). Added `language.floats` as the per-image profile switch so F-00 outcome (b) is a manifest change, not a spec fork. Added `host_float_impl` with the rule that host floats are admitted only after passing `float-edge`, and that float printing never moves host-side unpinned. Added **absent ≠ null** for module-level canonical structures, distinct from language-level optional fields. Renamed the run input to `seed`; compile path declared seed-free. Removed `rng.*` from the v1 slot table (seed is read via `__seed()`, raw and idempotent). Added the full status enum with catchability split. Added `VR-B6` for `host_float_impl` consistency. Stage 1 now pins Node + bundler in `compiler/tool-versions.json`, runs twice on two runners, and names the Rust in-crate fallback as a decision to take with Allan. Vector oracle re-scoped to an independent generator with a per-vector `oracle` flag. Open questions 9–11 added (seal claim tuple, seal size, bundler stability). |
