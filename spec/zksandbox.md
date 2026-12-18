# zksandbox.md — PRD: Provable Execution Module

> **What zksandbox is:** a standalone, self-contained execution unit — zkVM + language engine — that runs any compatible program and returns a receipt. Bytes in → receipt out. Any host embeds it. The proof backend is the module's own zkVM fork, pluggable behind the receipt (lineage: open-magnetar). **Nothing outside the proof contributes to the result — there are no host-supplied functions.**

| | |
|---|---|
| **Status** | ✏️ Draft |
| **Created** | December 11, 2026 |
| **Updated** | December 18, 2026 |
| **Owns** | Engine layer architecture, runtime images, artifacts, receipts, determinism law, toolchain pipeline contract, language qualification framework, versioning & rotation |
| **Defers to** | Proof-system math → the module's backend fork (open-magnetar lineage) · JS grammar, numeric law, status semantics → [`language/js.md`](./language/js.md) |
| **Companion** | [`spec/language/js.md`](./language/js.md) — first language definition · [`TERMS.md`](./TERMS.md) — normative vocabulary · [`WORK-ORDER.md`](./WORK-ORDER.md) — the build order |
| **Enforced by** | `vectors/` (CI here) + every embedding host's own CI running the same vectors |

---

## 1. Purpose & Module Boundary

**Purpose:** define the standalone provable execution module — its contract, determinism law, toolchain, and rotation rules — precisely enough that a builder can implement it without asking questions, and a verifier can accept or reject the result with commands.

**Module boundary (standalone — decision):**

```
COMPILE:  { script bytes, image_id, compiler_image? }      ──> { artifact bytes, artifact_hash } | REJECT { rule_id, location }
RUN:      { artifact bytes, input_bytes, seed, step_limit, run_memory_limit, max_cycles }
                                                          ──> { receipt } | REJECT { rule_id, location }
VERIFY:   { receipt, image registry }                       ──> ACCEPT | REJECT { rule_id }
```

The compile path has **no seed** — compilation is seed-independent by construction.

### 1.1 INPUT / OUTPUT fields

| Field | Direction | Law |
|---|---|---|
| `script` | compile in | raw program bytes; size ≤ the target image's `max_script_bytes` |
| `image_id` | compile in | **required** — the target runtime image. Supplies the backend selector, the language profile, and the publish-time limits the artifact is built against |
| `compiler_image` | compile in | optional; defaults to the module's pinned compiler. Pins the factory **including the Node runtime and the bundler version** (§5) |
| `artifact` | run in | artifact bytes (§3.2); size ≤ manifest `max_artifact_bytes` |
| `input_bytes` | run in | arbitrary bytes, MUST be well-formed UTF-8 (`IO-B1`); size ≤ manifest `max_input_bytes` (`IO-B6`) |
| `seed` | run in | **exactly 32 bytes**, required (`IO-B2`). The module's only entropy source (§4) |
| `step_limit` | run in | positive integer, **runtime steps** (§3.3; ruling ①, 2026-12-13). The runtime counts its own steps and halts at the limit. `steps_used` is a deterministic runtime result, not an economic meter. Renamed from `gas_limit` 2026-12-15 |
| `run_memory_limit` | run in | positive integer ≤ manifest `max_image_memory`; MAY lower the ceiling, MUST NOT raise it (`IO-B5`) |
| `max_cycles` | run in | positive integer prover-capacity ceiling for this run (backend cycles). Derived by the host from its configured prover memory budget (measured ≈1.6–1.85 KiB/padded cycle → largest power-of-two T that fits), not a language limit. The runtime self-counts and halts cleanly before exceeding it; it is bound in the input region and committed in the claim tuple so the outcome is reproducible (`IO-B5`) |
| `receipt` | run out | §3.3 — the stable contract, including `outbound_requests` and `status` |
| `rule_id`, `location` | reject out | every reject cites a rule ID and a location (`<stage>:<path>:<line>:<col>` or `<stage>:<field>`) |

### 1.2 Boundary rejects

The module rejects at its own boundary — before any runtime code runs — with these IDs.
A boundary reject produces no receipt and no seal.

| ID | Condition |
|---|---|
| `IO-B1` | `input_bytes` is not well-formed UTF-8 |
| `IO-B2` | `seed` missing, or not exactly 32 bytes |
| `IO-B3` | artifact header malformed, or `artifact_format_version` unsupported |
| `IO-B4` | artifact `backend` or `language` unknown to this module build |
| `IO-B5` | `step_limit`, `run_memory_limit`, or `max_cycles` not a positive integer, or `run_memory_limit` above the image ceiling |
| `IO-B6` | `input_bytes` size exceeds the manifest's `max_input_bytes` |
| `IO-B7` | `image_id` unknown to this module build (compile path), or `script` / artifact over the image's publish-time limit |
| `IO-B8` | artifact or image names a backend profile outside the pinned set (`ligerito` / `provable-120` / `sha384`), or the named profile disagrees with the verifying key (§3.1) |
| `IO-B9` | image manifest `wasm.address_width` is not `64` (v1 requires WASM memory64) |
| `IO-B10` | stage-3 validator rejects a module whose memory section limits flag lacks memory64 bit `0x04` (i.e. a memory32 module) |

Compile-stage rejects cite language rule IDs (`JS-Bn`, `language/js.md` §3) for anything
the subset validator decides, and `IO-Bn` for boundary conditions. Run-stage rejects
cite `IO-Bn`. Verify-stage rejects cite `VR-Bn` (§3.4).

---

## 2. Architecture

The module is one layer with two pluggable halves and one fixed contract. Everything marked ⧉ is replaceable; the receipt is the stable surface.

![zksandbox architecture](./architecture.svg)

| Component | What it is | Replaceable? | Pinned by |
|---|---|---|---|
| **Proof backends** (inside the module) | proof machines: each a backend + language bundle (the first is the module's own fork of open-magnetar — RV64I strict, no M — carrying the JS language) | **Yes** — via the artifact's backend selector | runtime `image_id` |
| **Receipt** | `{v, image_id, artifact_hash, seal, input_hash, step_limit, run_memory_limit, max_cycles, output_hash, steps_used, status, outbound_requests}` | No — the stable contract | this spec §3.3 |
| **AOT toolchain** | compile factory (bundle → subset-check → WASM → wasm→riscv → artifact) | Yes, versioned | `compiler_image` |

**The embedding host** (whatever runs zksandbox — a network node, a CLI, a browser) is *outside* this spec entirely: it loads the image, supplies the run inputs, runs the prover, and consumes receipts. It supplies **no value the proof depends on** — no host functions, no slot implementations, no float implementations (§3.5). zksandbox neither knows nor cares what the host is.

**Glossary (ruling 2026-12-13 — the module's terms, fixed):**

- **runtime** — the program the module proves: the artifact's compiled script together with the image's fixed runtime library (builtins, softfloat, slot implementations, the step counter), running on the backend. The product term for what the zkVM field generically calls the *guest*. The backend's own ABI documentation keeps the field's word (*guest ABI*, *guest ELF*); this spec uses **runtime** for the module's program.
- **host** — the unproven program outside the boundary that loads the image, supplies inputs, runs the prover, consumes receipts. Outside this spec entirely.
- **backend** — the swappable zkVM machinery (vCPU + prover + verifier) the runtime runs on. It is neither host nor runtime: the host *invokes* it, the runtime *runs on* it.
- **probe** — a non-product program used to measure or validate a backend (F-VS micro-program, differential-test guests, upstream workload ELFs). Probes are instruments, not the runtime; they live under `probes/`, never under the product image directory.

**The swap line:** proof backends are added and retired through the module's backend selector and release process. Old receipts stay valid forever under their own image pins — no migration, ever.

**The toolchain is not a runtime layer.** It is an off-module factory: whoever publishes an artifact runs it on their machine (decision — compile locally, prove locally), and hosts only execute and verify.

---

## 3. Runtime Images, Artifacts & Receipts

### 3.1 Runtime images

An runtime image is a **bundle**: one machine (ISA + proof system) and one language
definition (per `spec/language/`). The bundle is built once, pinned by hash
(`image_id`), and never mutated — a change is a new image.

**Manifest.** The bundle's manifest is canonical JSON; `image_id =
SHA-384("zksandbox/image/v1\0" || manifest_bytes)`.

> **`image_id` is the manifest hash, never the backend's `vk.digest()`** (review ruling
> 2026-12-13). The verifying key's digest binds the machine, the code and the proof-system
> parameters — it binds **neither the language profile, nor the limits, nor the tables**.
> `image_id` promises all of those, so it must stay the hash of the manifest that names
> them (the manifest in turn names the backend and its verifying key).

```
manifest = {
  "v": 1,
  "backend":   { "id": "<backend id>", "version": "<string>",
                 "verifying_key": "<hex>",   // the full vk blob (measured 2,818 B), not a digest
                 "pcs": "ligerito", "pcs_profile": "provable-120", "hash_profile": "sha384",
                 "ram_log_words": 28 },   // A: backend RAM = 2^A 8-byte words (2 GiB at A=28)
  "language":  { "id": "js", "spec_version": "<semver of spec/language/js.md>",
                 "ecma_edition": "<string>", "unicode_version": "<string>",
                 "floats": true },
  "wasm":      { "address_width": 64 },   // memory64 linear memory (v1 profile); pinned in image_id
  "limits":    { "max_image_memory": n, "max_frames": 1024, "max_output_bytes": n,
                 "max_script_bytes": n, "max_artifact_bytes": n, "max_input_bytes": n },
  "slots":     [ "output.write", "crypto.sha256", "outbound.request" ],
  "precompiles": [ "mul64", "divrem64" ],   // the image's precompile menu (§3.6)
  "allocator": { "id": "<string>" },
  "softfloat": { "id": "<string>", "hash": "<hex>" },
  "tables":    { "case_mapping": "<hex>" }
}
```

Every field is normative.

- `backend.pcs` / `backend.pcs_profile` / `backend.hash_profile` are **pinned at the module
  boundary** (rulings ⑤⑥, 2026-12-13). The only admissible values are `ligerito`,
  `provable-120` and `sha384`; the backend boundary MUST reject any other parameter set, and
  the values MUST match the verifying key's own parameters (`IO-B8`). In particular the
  backend's `test` profile (8 queries per level — about 5 bits of soundness) and
  `conjectured-100` (an unproven bound) are **unreachable**: a receipt's soundness claim is
  meaningful only under a provable parameter set.
- `slots` is the closed I/O slot table (§3.5). **Every slot is implemented inside the runtime**; there is no host-supplied variant, so the table is a pin, not an admission list. The runtime is the module's name for the program the zkVM field calls the *guest* (§2 glossary).
- `language.ecma_edition` and `language.unicode_version` are what make "where the spec
  is silent, ECMAScript applies" well-defined (`language/js.md` §1, annex C.1).
- **`backend.ram_log_words`** (`A`) is the backend circuit RAM capacity: `2^A` 8-byte
  words. The v1 backend bounds `3 ≤ A ≤ 28` because the circuit's RAM address window
  check is 32-bit (`RAM_BASE = 2^31`; valid byte addresses `[2^31, 2^31 + 8·2^A)`), so
  **A=28 gives 2 GiB total guest RAM** — the hard v1 circuit cap. Changing A is a
  backend-fork circuit change, new keygen/verifying key and new `image_id`.
- **`wasm.address_width`** pins the linear-memory address width. v1 images use **64**
  (WASM memory64: i64 addresses, 64 KiB pages, 64-bit size/grow operands), and the
  boundary MUST reject any other value (`IO-B9`). The theoretical address space is
  64-bit; the local Node/V8 reference harness caps memory64 at 262,144 pages = 16 GiB
  (2026-12-18), but the **product backend cap is the smaller of that and `2^(A+3)`
  bytes** — with the current A ≤ 28 circuit, 2 GiB. `limits.max_image_memory` is the
  image policy ceiling for the runtime's linear memory and MUST fit inside backend RAM
  after runtime code/stack/IO overhead; the reference v1 image sets
  `max_image_memory = 1073741824` (1 GiB) and default `run_memory_limit = 67108864`
  (64 MiB). This field changes `image_id`.
- **`limits.max_image_memory`** is the image ceiling for **runtime linear memory** (the
  PJS heap plus runtime state) for any run of this image — not artifact bytes and not
  backend/prover RAM. `run_memory_limit ≤ max_image_memory ≤ 2^(A+3)` (minus runtime
  overhead in practice).
- **`language.floats`** is the language profile switch. `true` = the image exposes f64
  arithmetic and annex A number-to-string conversion. `false` = the image's language profile bans every
  float operation, and the subset validator rejects them. This is how the F-00 outcome
  (b) lands **as a manifest change, not a spec fork** — the language spec does not fork,
  the image profile does. A program compiled against a `floats: false` image is a
  different artifact and produces receipts under a different `image_id`.
  **Ruling 2026-12-14: v1 ships `floats: true` — f64 stays.** Reason: keeping
  the language natural JS is worth more than the cycle saving, and a workload that genuinely
  wants integers belongs in a language that has them natively rather than in a restricted JS.
  This closes F-00's outcome question in favour of **(a)**: (b1) and (b2) are **not adopted**,
  and no integer type is added — `language/js.md` §2.1 keeps `number` as the one and only
  numeric type. `floats: false` remains a legal image profile, so an image that wants the
  restriction can still declare it, but it is not the v1 default and no v1 work targets it.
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
           { "backend": "<backend id>", "language": "js",
             "compiler_image": "<96 hex>", "image_id": "<96 hex>",
             "payload_len": n, "payload_sha384": "<96 hex>" }
payload  = the RV64I ELF produced by stage 4
artifact_hash = SHA-384( "zksandbox/artifact/v1\0" || artifact_bytes )
```

The payload MUST be deterministic: no timestamps, no build IDs, no absolute or
host-specific paths, no debug-name sections, no uninitialized padding bytes. The
artifact carries no input and no seed — those are run-time inputs (§1.1).

### 3.3 Receipts

Every execution that reaches the runtime produces a receipt, including runs that end in
a non-`OK` status — those are defined outcomes, not failures to produce a receipt.

> **Carve-out (ruling 2026-12-13):** a run that never reaches the runtime — a backend
> trap such as an exceeded cycle ceiling, or any boundary reject — is **outside the
> receipt model**. It produces no proof and therefore no receipt. It is not a receipt with
> a limit status. All limit statuses in the enum below are runtime-reachable by
> construction (the runtime self-enforces them and halts cleanly).

An **runtime-internal fault** (e.g. an access to reserved guest address 0) is **not**
a backend trap: the runtime detects the violation of its own invariant, halts cleanly,
and the run produces a receipt with `status = INTERNAL_FAULT` (`language/js.md` §4.2).

```
receipt = {
  v,                  // receipt format version, = 1. Listed first: creation order.
  image_id,           // which runtime image ran (pins machine + language profile + limits + tables)
  artifact_hash,      // which program ran  ← binds output to program
  seal,               // the proof-system's attestation (opaque, lowercase hex)
  input_hash,         // canonical input commitment (§3.4)
  step_limit,         // the run's step budget (§1.1) — committed in the bound claim tuple
  run_memory_limit,       // the run's memory ceiling (§1.1) — committed in the bound claim tuple
  max_cycles,         // the run's prover-capacity cycle ceiling (§1.1) — committed in the claim tuple
  output_hash,        // canonical output commitment (§3.4)
  steps_used,           // runtime steps, self-counted and committed in the bound claim tuple
  status,             // OK | ARRAY_BOUNDS | SHAPE_MISMATCH | STRING_BOUNDARY | UNCAUGHT
                      // | STEP_LIMIT | MEMORY_LIMIT | FRAME_LIMIT | OUTPUT_LIMIT
                      // | INTERNAL_FAULT
  outbound_requests   // declared external calls, in call order (canonical JSON array)
}
```

Field order in this listing is **creation order**. Canonical serialization still uses
the pinned key-order law (`language/js.md` annex B.3); `v` serializes first because it
is created first, not by special rule. The receipt contains no integer-like keys.

**What the seal covers.** The seal attests to the complete ten-field claim tuple:

```
( image_id, artifact_hash, input_hash, step_limit, run_memory_limit, max_cycles,
  output_hash, status, steps_used,
  SHA-384(canonical_json(outbound_requests)) )
```

`v` is a format discriminator and is **not** part of the claim. A backend whose seal
attests to a different tuple is **not conformant**. (The backend's own statement shape may
differ from this tuple — it must *attest to* these ten values, not necessarily carry them
in this layout.)

**How each field gets its authority** (the backend's statement binds exactly
`(vk digest, T, input, output, exit_code)`; everything else is committed by the
runtime into the bound output — review ruling 2026-12-13):

| Receipt field | Authority | Note |
|---|---|---|
| `image_id` | the manifest hash, **not** `vk.digest()` (§3.1) | the manifest names the verifying key, so the seal validates under it |
| `artifact_hash` | runtime commits; also recomputable from the bound `input` | the artifact bytes sit inside the bound input region |
| `input_hash` | recomputable from the bound `input` (+ `seed`) | the verifier hashes it itself (§3.4) |
| `step_limit` | run input; sits in the bound `input` region (§3.5), read from there; runtime commits it in the claim tuple | one of the four arguments of the determinism law (§4) — without it a receipt cannot reproduce its own run |
| `run_memory_limit` | run input; sits in the bound `input` region (§3.5), read from there; runtime commits it in the claim tuple | a ceiling, never an observation — see the `memory_used` rule below |
| `max_cycles` | run input; sits in the bound `input` region (§3.5), read from there; runtime commits it in the claim tuple | prover-capacity ceiling derived from host memory config; committed so a receipt reproduces its own halt point across provers |
| `output_hash` | **read out of** the bound claim tuple | the runtime's public output IS the canonical claim-tuple encoding, no extra bytes — so `output_hash` is a field inside `output`, not a hash of it |
| `status` | the `exit_code` channel (§3.5) | authoritative; the outcome document repeats it for the consumer |
| `steps_used` | runtime self-counts and commits (ruling ①) | the backend's `T` is a **ceiling, never a measurement** — it is never reported as `steps_used` |
| `outbound_requests` | digest committed in the bound claim tuple | append-only, in call order |

**`status` ↔ `exit_code` mapping (normative).** The map from the status enum to `exit_code`
MUST be **total and injective**, and `exit_code` is a free `u64` on the wire — so a prover
can claim any value. **v1 pins the ten values** (`language/js.md` §4.2; no manifest field
carries them — every conforming build uses this one map, so receipts are portable):
`OK = 0` · `ARRAY_BOUNDS = 1` · `SHAPE_MISMATCH = 2` · `STRING_BOUNDARY = 3` ·
`UNCAUGHT = 4` · `STEP_LIMIT = 5` · `MEMORY_LIMIT = 6` · `FRAME_LIMIT = 7` ·
`OUTPUT_LIMIT = 8` · `INTERNAL_FAULT = 9`. The map is fixed per receipt format `v`: any
change to it MUST bump `v` (so old receipts are never reinterpreted; a verifier rejects
an unsupported `v` with `VR-B4`). A verifier MUST therefore reject an `exit_code` outside
the status image (`VR-B7`), and MUST reject a non-`OK` receipt whose outcome document's
`status` disagrees with it (`language/js.md` §4.3). Backend-level limit statuses do not
exist: a backend trap yields no proof and is outside the receipt model (§3.3 carve-out).

**Why `artifact_hash` is in the receipt.** Without it, a receipt proves only that *some*
program in image X produced output Z for input Y — a verifier cannot check *which*
program. It costs 48 bytes. Note (ruling 2026-12-13): the backend's statement binds the
artifact bytes as part of the run input, so a verifier needs the artifact bytes anyway to
re-check the proof; `artifact_hash` is therefore a **redundancy check and a stable program
identifier**, not an enabler of artifact-free verification. The receipt is verified as
`receipt + artifact bytes + output bytes` (both inline; a pointer variant is rejected).
The artifact bytes must sit inside the bound input region for the proof to cover them;
the verifier hashes the supplied output bytes and compares the result against
`output_hash` (`VR-B6`).

**Why `steps_used` and `status` are in the receipt, and `memory_used` is not.** This is a
deliberately coupled pair of decisions:

- `steps_used` + `status` make the **step** contract verifiable: a verifier can check
  that a run stayed within `step_limit`, or ended in a defined limit status, without
  re-execution. The memory ceiling is an input only — with `memory_used` absent (§4.1),
  nobody can check memory usage from the receipt.
- `steps_used` is **provable** (ruling ①, 2026-12-13): the runtime counts its own steps
  and commits the count into the bound claim tuple, so the seal covers it. The backend's
  own cycle count `T` is a **ceiling, not a measurement**, and is never reported as `steps_used`.
  The counter costs ≈2 cycles per runtime step (measured ≈5–10% on a bytecode
  dispatch); it is also the mechanism that would freeze block boundaries if chunked
  proving is ever adopted.
- `memory_used` is **deliberately absent**, because including it would make the
  allocator's internal strategy observable in the receipt and therefore pinned. Keeping
  it out is what buys the allocator freedom in §4.1. **Do not re-add `memory_used` to the
  receipt** — it would silently convert an implementation freedom into a determinism
  obligation.
- `step_limit` and `run_memory_limit` are **inputs, not observations** (ruling 2026-12-16). §4 makes `output_bytes` a function of `(artifact_hash, input_hash, step_limit,
  run_memory_limit)`; without both limits in the claim tuple the receipt commits only two of
  the four arguments and two runs differing only in a limit are indistinguishable.
  Committing the memory *ceiling* does not pin the allocator — `memory_used` stays out.

**No unproven dependencies (ruling 2026-12-13).** The receipt carries **no flag naming an
outside implementation**: with host-supplied functions retired (§3.5), the seal attests to
the complete computation. A verifier needs only the image's verifying key and the artifact
bytes — nothing the host supplied.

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
- **Hashes are SHA-384 over the canonical serialization** (ruling 2026-12-13: *all*
  commitments use SHA-384), each prefixed with a distinct ASCII label and `0x00` so no two
  commitment types can collide. Every digest below is **48 bytes / 96 lowercase hex**. The
  labels keep their `v1` — they name the commitment scheme, not the hash function, and no
  artifact or receipt has ever been produced under these labels (the pipeline is unbuilt), so
  there is no earlier `v1` to be incompatible with. The **seed is not a commitment**: it stays
  32 bytes of entropy.

```
input_hash    = SHA-384( "zksandbox/input/v1\0"    || u64be(len(input_bytes)) || input_bytes || seed )
output_hash   = SHA-384( "zksandbox/output/v1\0"   || u64be(len(output_bytes)) || output_bytes )
artifact_hash = SHA-384( "zksandbox/artifact/v1\0" || artifact_bytes )
image_id      = SHA-384( "zksandbox/image/v1\0"    || manifest_bytes )
```

`input_hash` commits to **both** `input_bytes` and `seed`, because both are inputs to
the output function (§4). The receipt therefore needs no separate seed hash.

**Verification is one uniform check:** the seal validates against the image's verifying
key, the seal's public claim equals the receipt fields, and the receipt's `image_id` is
one the verifier trusts. Any verifier checks the same bytes.

**Verify-stage rejects:** `VR-B1` seal does not validate against the image's verifying
key · `VR-B2` seal claim disagrees with a receipt field · `VR-B3` unknown or untrusted
`image_id` · `VR-B4` unsupported receipt `v` · `VR-B5` malformed canonical JSON in
`outbound_requests` · `VR-B6` supplied output bytes do not hash to `output_hash` (the
supplied bytes are the program's output, or the outcome document when `status ≠ OK`) ·
`VR-B7` `exit_code` outside the status image, or a non-`OK` receipt whose outcome document
`status` disagrees with it (§3.3) · `VR-B8` the claim tuple's `step_limit` or
`run_memory_limit` disagrees with the corresponding `u64be` field of the bound input region
(§3.5).

### 3.5 I/O slot ABI — all inside the runtime

**Ruling 2026-12-13 (supersedes the 12-12 hostcall design):** the module has **no
host-supplied functions**. A user's script is general — the module cannot know what it
will do — so every value the result depends on must come from inside the proof. A
host-supplied implementation is a value the seal cannot attest to; it is therefore not
admissible at all. The backend's guest ABI — upstream's term, kept for readability — is pure
memory-mapped I/O (input region,
append-only output region, exit code at halt), which is sufficient for the entire v1
surface. The host's whole job is: load the image, hand over the input bytes, run the
prover, read the output.

The I/O surface is **closed and statically known**. The v1 slot table lives in
`language/js.md` §2.5; this section defines the classes and where each one lives.

- **Named slots only.** The artifact selects a slot with `__call(name, args)`, `name` a
  **string literal** from the slot table; the runtime issues the call. A non-literal or
  unlisted name is a compile reject (`JS-B19`). There is no dynamic dispatch and no slot
  discovery in v1.
- **The seed is not a slot.** `__seed()` is a language builtin (`language/js.md` §2.5):
  it returns the run's 32-byte seed as 64 lowercase hex characters, raw and idempotent,
  with no hidden state. The seed words are read from the input region inside the runtime.
  There is no `rng.*` slot in v1.
- **Run inputs are inside the bound input region.** The boundary places the artifact bytes,
  `input_bytes`, the 32-byte `seed`, and the run limits (`step_limit`, `run_memory_limit`,
  `max_cycles`) in the input region before the run — the backend's statement binds that region as `input`.
  The runtime reads the limits from there and commits the same values into the claim
  tuple. A limit committed in the tuple that disagrees with the bound input is rejected
  (`VR-B8`).

  **Input-region layout (normative).** The bound `input` is one byte string, exactly:

  | # | Bytes | Content |
  |---|---|---:|
  | 1 | 8 | `len(artifact_bytes)` as `u64be` |
  | 2 | `len(artifact_bytes)` | artifact bytes (§3.2) |
  | 3 | 8 | `len(input_bytes)` as `u64be` |
  | 4 | `len(input_bytes)` | `input_bytes` |
  | 5 | 32 | `seed` |
  | 6 | 8 | `step_limit` as `u64be` |
  | 7 | 8 | `run_memory_limit` as `u64be` |
  | 8 | 8 | `max_cycles` as `u64be` |

  No padding, no other bytes; total length = `8 + len(artifact) + 8 + len(input) + 32 + 8 + 8 + 8`.
  The verifier locates every field by these lengths. `input_hash` remains the §3.4 formula
  over fields 4–5 only (it does not hash this layout); the verifier recomputes it from the
  bound input, and compares the claim tuple's `step_limit`/`run_memory_limit`/`max_cycles` with fields 6–8
  (`VR-B8`). Re-execution rebuilds the same region from the same values. **The layout is
  fixed per receipt format `v`: any change to it MUST bump `v`.**
- **Every slot is implemented inside the runtime.** `readInput`, `__seed`, and every slot
  below read and write runtime memory only. There is no host-supplied variant of any slot,
  so there is no admission step, no `IO-B6`, and no `host_float_impl` flag.
- **pure slots** — the result is a pure function of the arguments, computed in the runtime
  (`crypto.sha256` is the in-runtime RV64I implementation, or a backend **precompile** where
  the module's backend provides one — a precompile is *in the circuit*, hence proven, and
  is not a host call).
- **commit slots** — return no value; the runtime appends bytes to the output region
  (`output.write`).
- **declaration slots** — return no value; the runtime records a declared external
  call in `receipt.outbound_requests` (`outbound.request`) by appending to the output
  region. **Declarations are one-way: no response value ever re-enters the runtime in
  v1.** This is what makes `outbound_requests` a pure function of the program, and
  therefore safe to commit inside the seal.
- **Floats are always in the runtime.** F-00 outcome (b) (host-side floats) is retired: float
  operations run through the manifest-pinned softfloat library inside the runtime. This is
  why `host_float_impl` is gone from the receipt.
- **Cost consequence, accepted.** Expensive primitives are runtime cycles until the module's
  backend fork grows precompiles for them. In particular, asymmetric cryptography in the runtime
  (e.g. an Ed25519 verify ≈ 10M cycles under soft-multiply) is beyond the monolithic
  cycle ceiling; a script that needs it depends on a backend precompile. This is recorded
  as an open design item, not a host call.
- **64×64 multiply and divide are precompiles, not an ISA extension** (ruling 2026-12-13).
  The runtime target stays **RV64I strict (no M)**: the multiplication check
  (`a × b = lo:hi`) is a gadget inside the backend circuit, so a multiply-light script pays
  nothing and a multiply-heavy one pays per call instead of ≈522 cycles each. The M
  extension was the alternative and is **not planned**. `docs/oq13-gadget-decode.md`
  established that a selector needs no new column because the packed ROM flag word `rf`
  already has **16 free bits (48..63)**.
  **RULED 2026-12-17 (layout c=6):** the backend fork's SIMD instance is widened to
  **64 cycles (`c=6`), `NW = 131,072` bits**. Per-cycle fields are `1,920×64 = 122,880` +
  the fixed 512-bit instance state = `123,392` used, leaving **7,680 bits/instance (120
  bits/cycle)** reserved for precompile gadget witness. Committed bits per cycle is
  unchanged (`131,072/64 = 2,048 = 8,192/4`), so this costs **no memory** versus the old
  4-cycle layout; `S_in`/`S_out` stay 256 bits each (162 used, ~94 spare each). **Both Tier-1
  precompiles (`mul64`, `divrem64`) are mandatory v1 requirements.** See §3.6 and F-04p.
  Division is the multiply check plus a range check on the remainder.
- Side-channel outputs are part of the receipt and opaque to the backend.

### 3.6 Precompiles — the module's own set

**Ruling 2026-12-14: we build our own, and only what our language needs.** A
precompile is a gadget *inside the backend circuit*: the proof covers it, it costs far less
than the same operation as runtime instructions, and it is not a host call (§3.5). The
fork has **no precompile surface today** (`ECALL` with `a7 ≠ 0` is unprovable), so this is
fork work — feature **F-04p**. The list below is the module's menu; everything outside it
does not exist, and scripts must not be able to reach anything else.

**Design rules (apply to every entry).**

1. **One invocation mechanism.** `ecall` with the selector in a register, arguments in
   `a0`/`a1`, result where the selector was — the shape zkDTVM's `syscalls.rs` already
   uses, so the design is a known-good reference rather than an invention.
2. **Precompiles use the reserved precompile witness pool, paid per use — no unbounded
   per-cycle widening.** **RULED 2026-12-17 (layout c=6):** a SIMD instance covers **64
   cycles** (`c=6`) with **`NW = 131,072` bits**; per-cycle fields are `1,920×64 = 122,880`
   plus the 512-bit instance state (`123,392` used), leaving **7,680 bits/instance (120
   bits/cycle)** reserved for precompile gadget witness. Committed bits per cycle stays
   **2,048** (`131,072/64 = 8,192/4`), so the re-layout costs **no memory** versus the
   old 4-cycle instance; `S_in`/`S_out` remain 256 bits each. The reserve is partitioned
   into new witness fields of power-of-two widths per cycle summing to ≤120 bits. A
   precompile may not exceed this reserve; if a gadget needs more, re-layout by raising
   `c` (NW doubles with `c`, bits/cycle stays 2,048) or accept a wider witness with its
   memory cost measured. Decode selectors live in the 16 free bits of `rf` (48..63).
3. **Each one is a separately-accepted feature** with its own KAT vectors and its own
   measured cycle cost. A precompile is never bundled in silently.
4. **The menu is closed and image-pinned.** It is listed in the manifest next to `slots`;
   a script can call a precompile only if its image has it, exactly like a slot.

**Tier 1 — required for the runtime to be usable at all.**

| Precompile | Why | Reference |
|---|---|---|
| `mul64` — 64×64 → 128-bit product | the runtime's multiply today is a soft libcall at ≈522 cycles per multiply (measured). This is the single biggest cycle saver in the runtime, and the reason the M extension is not planned. **RULED 2026-12-17: `mul64` is a mandatory v1 requirement** — the v1 budget is baseline T = 2^18 (262,144 cycles, ~473 MiB prover RSS) with a <1 GiB ceiling at T = 2^19; `numberToString` at soft-multiply cost needs T = 2^20–2^22 (1.8–6.4 GiB), and conversion is 99.5% multiply | zkDTVM's 32-bit `alu/mul.rs` chip (row layout), not portable as-is |
| `divrem64` — 64-bit quotient + remainder | division is the multiply check plus a range check on the remainder; without it, `%` and `/` stay ≈500+ cycles. **RULED 2026-12-17: mandatory v1 precompile** (both Tier-1 entries are mandatory) | zkDTVM's `alu/divrem.rs` |

**RULED 2026-12-17: higher tiers compose from the Tier-1 leaves.** 256-bit arithmetic,
field towers and curve operations are ordinary proven library code over `mul64`/`divrem64`
(the proof covers the whole execution), not separate gadgets; a new precompile is added
only for a hot primitive that cannot be composed efficiently. SHA-256/Keccak are the
exception — their work is 32-bit add/XOR/rotate with no multiply — so their worthwhile
precompiles are block-level (`sha256_compress`/`sha256_extend`, `keccak_permute` on
demand), consuming the Tier-2 format.

**Tier 2 — cheap wins on the module's own hot paths.**

| Precompile | Why |
|---|---|
| `sha256_compress` — one 64-word block | `crypto.sha256` is a slot the module's own apps lean on; in-runtime it is byte-oriented code at ≈66k cycles for four hashes (measured F-VS floor). The compression function is the primitive; padding and length encoding stay in the runtime |
| `sha256_extend` — message-schedule expansion | same reason; the pair is what makes a hash cost a hash instead of a program |
| `keccak_permute` — one 24-round permutation | only if a script needs Keccak (Ethereum-adjacent data). Deferred until a real script asks |

**Tier 3 — deferred until a script demonstrates need.** Asymmetric cryptography
(Ed25519/secp256k1 verify ≈ 10M cycles in-runtime, past the monolithic ceiling), 256-bit
modular arithmetic, field-tower operations. zkDTVM ships these as precompiles; we do not
port them speculatively — each is a circuit component someone must justify with a workload.

**Explicitly excluded.** Private-input channels (zkDTVM's `HINT_*`) — they are unproven
inputs, the exact thing the no-hostcall ruling removed. Debug channels. Ethereum-specific
helpers (jumpdest scan, RLP branch scan, …). A general-purpose runtime has no use for
them. The 2026-12-17(b) c=6 / `NW = 131,072` ruling gives precompile witness headroom (7,680 bits/instance); the old "zero-headroom" constraint applies only to the fixed c=2 layout it replaced.

### 3.7 Verification paths

Two ways exist to check a result, and they do not need the same artifacts:

1. **Verify by proof.** Check the `seal` against the public instance under the §3.4 verify
   rules. No re-execution.
2. **Verify by re-execution.** Re-run the artifact on the same `input_bytes` and `seed`
   with the same limits, and compare `output_hash`, `status` and `steps_used`. The §4
   determinism law makes the outcome a pure function of the inputs, so this path needs
   no seal.

The seal is recomputable: the prover is deterministic (Fiat–Shamir challenges, no
randomness), so a rerun on the same run inputs reproduces the same statement and seal.
Old images stay pinned and retrievable (§2), which is what keeps a rerun possible.

---

## 4. Determinism Law

**The law:** for any program in a qualified language, `output_bytes` is a **pure function
of `(artifact_hash, input_hash, step_limit, run_memory_limit, max_cycles)`** — byte-identical across every
node, every platform, every year. Limits are *inputs* to the function, not environment:
two runs with different limits MAY produce different `output_bytes` (a limit trip is a
defined outcome), and both are correct.

- **No wall-clock.** `Date.now` and friends do not exist in qualified languages (see
  language specs).
- **No host entropy.** All randomness flows through the 32-byte `seed` supplied at the
  I/O boundary, read via `__seed()`. `input_hash` commits to the seed.
- **No ambient authority.** No globals, no environment, no locale, no timezone, no
  filesystem, no process state, no host-provided values at all. The I/O slot table is the
  whole outside surface, and every slot in it runs inside the runtime (§3.5).
- **Float discipline.** IEEE-754 binary64, round-to-nearest-ties-to-even, correctly
  rounded operations only, NaN canonicalized, `±0` preserved, no FMA contraction, no
  extended precision, no fast-math, no host libm (`language/js.md` annex A.2). Applies
  only to images whose profile has `floats: true`.
- **Limits are part of the contract.** Static limits at publish (script size, artifact
  size) and dynamic limits at run (steps, memory, frames, output size) — a run that trips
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
Guest address 0 is **reserved** and is never valid scratch; an access to it is an
runtime-internal invariant fault (`INTERNAL_FAULT`, `language/js.md` §4.2), not a
limit status and not a backend trap. Linear memory is **memory64** (`wasm.address_width:
64`): pointers and memory operands are i64, pages remain 64 KiB, and the 4 GiB memory32
wall is gone at the wasm layer. The product backend's current circuit caps guest RAM at
`2^A` words (A=28 → 2 GiB; the Node/V8 16 GiB hook is only the local reference-harness
cap). `limits.max_image_memory` MUST fit inside backend RAM minus runtime overhead, and
`run_memory_limit` MUST be ≤ the manifest ceiling.

**GC.** None in v1. Records, arrays and strings live for the whole run; freeing is the
allocator's business and is unobservable. Rationale: GC timing is a classic
nondeterminism source, and v1 has no long-running programs where it matters. A pinned
deterministic collector is a v2 item (§9.6).

**Ceiling.** The module fails **deterministically** at the memory limit: `status =
MEMORY_LIMIT`, with the same failure shape across every host — a defined outcome with a
committed outcome document, never a crash, never a hang, never a host-dependent
allocation failure. `run_memory_limit` MAY lower the manifest ceiling and MUST NOT raise it
(`IO-B5`).

### 4.2 State discipline — four rules (review 2026-12-13, Q5)

The step counter (§3.3) is what would freeze clean boundaries if chunked proving is ever
adopted, but it is **necessary, not sufficient**. The binding constraint is that the
runtime must be able to snapshot its complete state at an arbitrary step boundary and
resume from it exactly. Four rules follow. All four are free to honour in Phase 1 — each
describes code v1 writes anyway — and violating any one of them forces a rewrite later.

1. **All mutable state lives in runtime memory.** No host-side shadow state, and no
   allocator bookkeeping outside the runtime's own RAM. §4.1's allocator freedom is
   freedom of *strategy*, not freedom to keep state outside the boundary.
2. **A slot call is atomic with respect to a step boundary.** A boundary must never fall
   inside a slot-call sequence, or pending slot state becomes part of the snapshot. The v1
   ABI makes this free — declarations are one-way and no response re-enters the runtime
   (§3.5). **Keep it that way:** a v2 slot that returns a value into the runtime would
   break this rule.
3. **The artifact is read into RAM once, at step 0, and never re-read from `input`.**
   Otherwise every block's input would have to carry the full artifact, making per-block
   instances O(artifact) and a chain's public data O(N × artifact).
4. **The snapshot is a fixed-size commitment** — registers + RAM commitment + step counter
   + pending state. Uniform blocks require a uniform snapshot shape; a variable-size
   snapshot would force a heterogeneous chain.

### 4.3 Execution and metering model (ruling 2026-12-15)

How one run actually happens — the mechanics the rest of the spec assumes:

1. **Compile (publisher side, once per script).** Stage 4 emits the artifact (§3.2): the
   script's own RV64I code plus the image's runtime library (F-RT — builtins, softfloat,
   slot implementations, the step counter). Nothing is translated or linked at run time.
2. **Run.** The backend's vCPU executes the artifact's RV64I instructions against the
   input region. One virtual cycle = **one trace row**; an instruction is one cycle
   except register-amount shifts (5–6). The trace is then padded with `HALTED` rows to
   `T`, the next power of two above the real length (the padding rows are not zero
   rows). The exact count — the trace length before padding — is held by the prover
   only. The vCPU counts nothing and has no limit logic; it executes.
3. **Steps.** The runtime in the artifact keeps its own counter: `addi` (increment) +
   `bgeu` (compare with `step_limit`) at each wasm-instruction boundary. One step is
   whatever stage 4 emits for one wasm op — many RV64I instructions, not one. Reaching
   the limit halts the guest cleanly and reports `status = STEP_LIMIT`.
4. **No cycle counter in the guest.** RV64I strict has no CSR and no `rdcycle` (opcode
   `0x73` accepts ECALL and EBREAK only). The exact cycle count is the trace length,
   known to the prover once the trace exists; the statement binds only `T`, the padded
   trace size (§3.3). The only cycle ceiling is the backend's own budget
   (`--max-cycles`), which traps outside the receipt model.
5. **Prove.** Once the trace exists the prover builds the witness, commits the rows,
   opens the PCS, and produces the seal. The statement binds
   `(vk digest, T, input, output, exit_code)`; `steps_used` and `status` ride inside the
   committed output (the claim tuple), so the seal covers them.

Consequence: **`step_limit` is the receipt-level limit** — the only one the guest can
enforce, and therefore the only one that yields a `STEP_LIMIT` outcome. Cycles are the
prover's unit: `T`, chunk boundaries, out-of-core row storage.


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

**Stage 1 normalization.** The bundle MUST contain no comments except canonical
`// shape:` annotations (language syntax, `language/js.md` §2.10 — they MUST survive
bundling), no source maps, no absolute or host-specific paths, no timestamps, no build
IDs, no hash salts, and its module order MUST be a deterministic function of the
canonical module IDs (sorted, not resolution order).

**Stage 1 fallback (defined alternative, not a casual note).** If the bundler cannot be
made byte-stable at its pinned version, moving the bundle stage into the Rust binary is a
**defined F-02 alternative** (parser + emitter in-crate), **to be decided before starting, not assumed**. This is a project-scale decision, not an implementation
detail.

**Stage 3 closed WASM feature set.** Core WebAssembly 1.0 (MVP) **plus memory64**
(64-bit linear memory addressing; `wasm.address_width: 64` in the image manifest). No
other post-MVP feature: no GC, no SIMD, no threads, no tail calls, no reference types,
no multi-memory, no exception handling, no bulk memory.
- **Widths (memory64):** addresses and memory operands (`load`/`store` address,
  `memory.size`/`memory.grow` operands, `memarg` effective addresses) are **i64**;
  lengths, capacities, and array/string indices stay **i32**; branch/control conditions
  (`if`, `br_if`, `br_table`, `select`) and all other core ops stay **i32** — memory64
  does not subsume i32.
- **Memory encoding:** the canonical encoder emits a memory64 memory section only; a
  module whose memory limits flag lacks bit `0x04` is rejected (`IO-B10`). `memarg`
  offsets are **u64 minimal unsigned LEB128**; active data-segment offset expressions
  MUST be **i64**; the validator MUST inspect data segments and the memory section
  (not only the code section). The canonical encoder MUST emit sections in the fixed spec order, minimal
LEB128 encodings, no padding, no custom sections except a single deterministic
`.zksandbox` metadata section, function and type indices assigned in source order, and no
debug-name sections.

**Stage 4 mapping table.** The wasm→RV64I mapping is **data**, not code, at
`compiler/crates/zkvm-bridge/mapping.toml`. It MUST be a total function over the stage-3
instruction set, and the emitter MUST satisfy these invariants:

- no undefined behaviour: integer overflow wraps, division by zero and `i32.div_s` of
  `INT_MIN / -1` map to **defined** trap semantics, never host traps;
- all f64 operations route through the pinned soft-float library (`softfloat.hash` in
  the manifest) — no host FPU, no compiler-intrinsic float ops;
- no FMA contraction, no extended-precision intermediates, NaN canonicalized on every
  NaN-producing path;
- memory is one memory64 linear region (i64 addresses); `memory.grow` maps to the arena ceiling and fails as a
  defined outcome (`MEMORY_LIMIT`) at the ceiling, never as an unbounded allocation;
- the slot-call trap mechanism is a single, versioned ABI (v1) — no per-backend variants;
- no instruction whose result depends on host state, uninitialized memory, or
  alignment-padding bytes.

**Compile determinism:** same `(script, compiler_image)` → bit-identical artifact. This
is the property compile-proofs attest (decision: compile and prove locally, hosts
verify the proof).

**First backend:** the module's own fork of open-magnetar (pinned commit + `harden`
branch) — ruled 2026-12-13. Lineage: open-magnetar measured provable on ordinary
machines (2^17 → 230 MiB, 2^22 → 6.4 GiB) and its verifier is the enforcement point;
the fork is the product, not a dependency — hardening, precompiles, and the hash/field
profile are module decisions made in-tree. zkDTVM's design contributions (precompile/syscall
ABI, reproducible guest build with emitted manifest — upstream's term) are harvested into the fork; the
zkDTVM implementation itself is not in the product path. Caveat on the record: open-magnetar
is unaudited research code, so the backend-admission rule in §8 governs what must be true
before it counts as admitted. The backend is **swappable by design**; the receipt is the
stable surface (WORK-ORDER §2).

---

## 6. Language Qualification Framework

A language enters the module only through a **language spec** in `spec/language/` that
proves determinism. The qualification bar:

1. **Grammar** — a **closed whitelist** (what exists), with an explicit catch-all reject
   rule for "not listed". Blacklists are not acceptable.
2. **Laws** — numeric semantics, string semantics, canonical number-to-string conversion, canonical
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

A new language is a **new file** in `spec/language/` — never an edit to this spec.

---

## 7. Conformance & Vectors

Vector classes (each program: input → expected output, byte-exact):

| Class | Proves |
|---|---|
| float-edge | numeric law (incl. canonical number-to-string conversion) |
| string | string law (byte length, UTF-8 boundaries, canonical JSON) |
| control | grammar completeness (closures, ordering, pinned `sort`) |
| slot | I/O slot ABI stability; in-runtime pure-slot equivalence |
| reject-cases | every banned construct produces the cited rule rejection |
| determinism | same input → same output hash, cross-run / cross-platform / cross-OS bundle |
| limits | every limit and every runtime fault produces its defined, committed status |

**The embedding contract:** this repo's CI runs all vectors against the compiler +
backend; every embedding host's CI runs the same vectors against its verifier. The
vectors are the shared truth. The differential oracle is an **independent vector
generator**, not a JS runtime — a throwaway reference implementation of the pinned laws
(for annex A.3, any correctly-rounded shortest-roundtrip `numberToString`) that produces
`expected_output_hash` values. Its scope is decided **per vector** by the `oracle` flag
(`vectors/README.md` §3).

**Reject-vector discipline:** adding a rule to a language spec REQUIRES adding its reject
vector in the same commit; adding a runtime error or a status value REQUIRES adding its
`limits` vector in the same commit. A rule without a vector is not enforced.
A status value that no script can reach (`INTERNAL_FAULT`) is covered by a verifier-side
synthetic receipt instead — the `exit_code` map carries its pinned entry (§3.3) and
`VR-B7` still checks it.

---

## 8. Versioning & Rotation

- The **backend selector** is the artifact's `meta.backend` field; `compiler_image` pins
  the factory (including the Node runtime and bundler version); `image_id` pins the runtime
  image.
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
| 1 | f64 canonical number-to-string conversion under RV64I soft-float — cost | **CLOSED 2026-12-14 (ruling): v1 ships `floats: true`; outcome (a).** (b1) and (b2) are **not adopted** — no integer type is added and `number` stays the one and only numeric type. Cost is measured, not gating: arithmetic 107–1,688 cycles/op (oracle-verified 30/30 + 315/315), and an anchored conversion design fits at ~0.14× the 2²² ceiling (`docs/spike-numeric.md` §5). The (b2) column was measured too (~10k cycles for a scaled-integer conversion, ~60× cheaper, §5b) and was **declined on language grounds, not cost grounds**: natural JS is worth more than the saving. A working f64 `numberToString` is still required (F-00's acceptance) — the cost no longer decides the outcome, but the implementation is still owed |
| 2 | RegExp scope: RE2-safe class vs total ban | **closed: total ban in v1** (`language/js.md` JS-B5) |
| 3 | BigInt / `Map` / `Set` | deferred to v2 (JS-B9) |
| 4 | Async / slot-call cancellation semantics | **closed for v1**: no async, no responses, no cancellation |
| 5 | Backend fork hardening + audit milestone | own work item (was: zkDTVM audit timeline, external). F-05 is staged (a: local proof, b: CI-reproducible build gated on the hardening milestone) |
| 6 | Deterministic GC | v1 has none (§4.1); a pinned collector is a v2 item |
| 7 | Correctly-rounded transcendental libm | v2 path for `language/js.md` JS-B17 |
| 8 | `ecma_edition` / `unicode_version` values for the first image | must be chosen and recorded in the manifest before the first runtime build |
| 9 | Whether the backend's seal can attest to the full claim tuple | **closed by F-VS + the 12-13 review**: it attests `(vk digest, T, input, output, exit_code)`; the receipt fields are mapped onto that statement, with `image_id` kept as the manifest hash (§3.1) — **not** `vk.digest()`, which binds neither language profile nor limits nor tables |
| 10 | Seal size for a trivial program | **closed by F-VS**: 85,862 B at T=2^8, growing **logarithmically** with T (~40–60 KB per doubling; 605 KB at T=2^22). Prover *memory* is the only linear dimension (≈1.6–1.85 KiB/cycle) |
| 11 | Stage-1 bundler byte-stability at its pinned version | open — if it fails, the Rust in-crate bundle stage is a defined alternative, decided before starting (§5) |
| 12 | Out-of-core proving (disk-backed witness/commit/opening) | open — the prover today is fully in-memory; peak RSS ∝ T is the binding constraint for long runs. Question: can the witness/commit/PCS-open phases run disk-backed, at what peak-RAM reduction and what wall-clock penalty? Decides whether chunked proving (F-06b) is needed at all |
| 13 | Backend precompiles — the menu and its rules are now §3.6 (ruling 2026-12-14) | **menu decided; implementation open.** Tier 1 `mul64` + `divrem64`, Tier 2 `sha256_compress` / `sha256_extend` (+ `keccak_permute` on demand), Tier 3 deferred until a workload asks, private-input and EVM helpers excluded. **Decode question closed by 2026-12-17(b):** c=6 / `NW = 131,072` with 7,680 bits/instance (120 bits/cycle) reserved for precompile witness; the old NW=8192 / zero-headroom statement is superseded. Division = multiply check + remainder range check |
| 14 | Hash profile at the backend boundary: SHA-256 vs SHA-384 | **closed: SHA-384** (ruling ⑥, 2026-12-13). Measured at T=2^19: +19.3% proof bytes, +3.7% prover peak, no measurable time; SHA-256's ~2^85 quantum (BHT) collision cost sits below the 120-bit bar the rest of the system is built to. One-time: the profile feeds `program_digest`/`vk_digest`, so it cannot be re-pinned later |
| 15 | Module-level commitment hashes: SHA-256 → SHA-384? | **closed: SHA-384 everywhere** (ruling 2026-12-13, "all use sha384"). §3.1 `image_id`, §3.2 artifact meta + `artifact_hash`, §3.3 claim tuple's `outbound_requests` digest, §3.4 all four commitments, `vectors/README.md` `expected_output_hash`. Digests are 48 bytes / 96 hex; labels keep `v1` (they name the scheme, not the hash — and nothing has been produced under them). The seed stays 32 bytes: it is entropy, not a commitment. `crypto.sha256` keeps its name and algorithm — it is a script-visible builtin, not a module commitment |

---

## 10. Revision Log

| Date | Change |
|---|---|
| 2026-12-11 | Initial draft: module boundary, architecture, guest images, receipts, determinism law, toolchain, language framework, conformance, versioning. |
| 2026-12-12 (a) | Added INPUT/OUTPUT fields and boundary rejects `IO-B1…B7`; guest manifest schema; artifact byte format and `artifact_hash`; canonical encodings and hash domain separation; verify rejects `VR-B1…B5`; closed hostcall ABI; determinism law extended to include limits; stage-1/3/4 pinning; 9-item language qualification bar; `limits` vector class; `architecture.svg`. |
| 2026-12-12 (b) | Review directives 1–10 + rulings applied. Receipt finalized as `{v, image_id, artifact_hash, seal, input_hash, output_hash, gas_used, status, outbound_requests, host_float_impl?}` with the **seven-field seal claim** and `v` as a non-claimed format discriminator. Recorded the **`gas_used`/`status` in, `memory_used` out** coupling verbatim, including the "do not re-add `memory_used`" warning. Added §4.1 memory model (allocation unobservable / no GC / deterministic `MEMORY_LIMIT`). Added `language.floats` as the per-image profile switch so F-00 outcome (b) is a manifest change, not a spec fork. Added `host_float_impl` with the rule that host floats are admitted only after passing `float-edge`, and that float printing never moves host-side unpinned. Added **absent ≠ null** for module-level canonical structures, distinct from language-level optional fields. Renamed the run input to `seed`; compile path declared seed-free. Removed `rng.*` from the v1 slot table (seed is read via `__seed()`, raw and idempotent). Added the full status enum with catchability split. Added `VR-B6` for `host_float_impl` consistency. Stage 1 now pins Node + bundler in `compiler/tool-versions.json`, runs twice on two runners, and names the Rust in-crate fallback as a decision to take. Vector oracle re-scoped to an independent generator with a per-vector `oracle` flag. Open questions 9–11 added (seal claim tuple, seal size, bundler stability). |
| 2026-12-13 | **No host-supplied functions**. The user-facing script is general — the module cannot know what it will do — so every value the result depends on must come from inside the proof. §3.5 rewritten as the I/O slot ABI with every slot in-guest; `host_functions` removed from the RUN input; `IO-B6` and `VR-B6` retired (IDs not reused); `host_float_impl` removed from the receipt — **the seal now attests to the complete computation, with no unproven-dependency flag**. F-00 outcome (b) (host-side floats) retired; floats are always in-guest softfloat. `outbound.request` appends to the output region inside the guest. **Backend:** the module's own fork of open-magnetar (RV64I strict, no M) replaces zkDTVM as the product path; zkDTVM's design contributions (precompile/syscall ABI, reproducible guest build) are harvested, its implementation is not in the product path. `image_id` pinned as the manifest hash, **never** `vk.digest()` (which binds neither language profile, limits, nor tables). Receipt carve-out: a run that never reaches the interpreter (backend trap) is outside the receipt model, not a limit status. `artifact_hash` rationale corrected — the verifier needs the artifact bytes (they sit in the bound input), so it is a redundancy check and program identifier, not an enabler of artifact-free verification; receipts verify as `receipt + artifact bytes` inline. Seal claim reworded "attests to" (the backend's statement shape may differ). `gas_limit`: the sandbox's native unit is the cycle count; `gas` is the host/chain economic wrapper — name stays until a rename pass. §7 `hostcall` class renamed `slot`. Open questions 10 closed (seal size logarithmic in T), 12–14 added (out-of-core proving, backend precompiles, hash-profile pin). |
| 2026-12-13 (b) | **Terminology: guest → interpreter**. The module's program is one fixed thing, so the generic zkVM word is retired as a product term: §3 "Interpreter Images", §3.1 "Interpreter images", `image_id` comments, §3.5 heading, §5.2, §6 item 6, §7 slot class, §8 all reworded. Added the §2 **glossary** (interpreter / host / backend / probe) — *interpreter* is the module's word; *guest ABI* / *guest ELF* / *guest build* stay only where they quote or describe the backend's own documentation. **Directory split:** `guests/` → `probes/` (F-VS, difftest, NOTES.md — all non-product instruments); product interpreter images land in `images/<image>/` (F-05). No wire change: `image_id`, the manifest tag `zksandbox/image/v1\0`, and every receipt field keep their names. |
| 2026-12-13 (c) | **Ruling ①: `gas_used` is provable**. The interpreter counts its own steps and commits the count into the bound claim tuple; the backend's `T` is a ceiling and is never reported as gas. §1.1 `gas_limit` row, §3.3 comment and rationale updated; js.md §4.1 gas row + §4.3 outcome-document note; WORK-ORDER F-RT gains the step counter as runtime scope. |
| 2026-12-13 (d) | **Rulings ⑤⑥: backend profile pinned at the boundary**. Manifest `backend` gains `pcs` / `pcs_profile` / `hash_profile`, admissible values `ligerito` / `provable-120` / `sha384` only; new boundary reject `IO-B8` for any other profile or a profile that disagrees with the verifying key. The backend's `test` profile (8 queries per level ≈ 5 bits) and `conjectured-100` are unreachable. Hash profile = SHA-384 (ruling ⑥): SHA-256's ~2^85 quantum collision cost sits below the 120-bit bar the rest of the system is built to; measured +19.3% proof bytes, +3.7% prover peak, no time cost; one-time because the profile feeds `program_digest`/`vk_digest`. Open question 14 closed; 15 added — the module's *own* commitment hashes (§3.4) are still SHA-256 and are a separate wire decision. |
| 2026-12-13 (e) | **Ruling: all commitments use SHA-384**. `image_id`, artifact meta + `artifact_hash`, the claim tuple's `outbound_requests` digest, and all four §3.4 commitments move 32 → 48 bytes (96 hex); labels keep `v1`. Seed unchanged at 32 bytes (entropy, not a commitment). `crypto.sha256` unchanged (script-visible builtin, not a module commitment). `vectors/README.md` `expected_output_hash` follows. **Ruling: 64×64 multiply and divide become precompiles; the M extension is not planned.** §3.5 gains the gadget paragraph (per-use component vs M's per-cycle datapath on a zero-headroom circuit); open question 13 reframed around the blocking decode question — one new per-cycle bit is itself a 2× step; F-00's multiply-share report now sizes the gadget's value, not an M gate. |
| 2026-12-13 (f) | **Ruling: we build our own precompiles, and only what the language needs**. New **§3.6**: the menu (Tier 1 `mul64` + `divrem64`; Tier 2 `sha256_compress` / `sha256_extend`, `keccak_permute` on demand; Tier 3 asymmetric crypto / 256-bit arith deferred until a workload asks), four design rules (one `ecall`/selector invocation mechanism modelled on zkDTVM's; **no per-cycle widening** — the zero-headroom gate; one separately-accepted feature each with KATs; closed, image-pinned menu), and explicit exclusions (private-input `HINT_*`, debug, EVM helpers). Manifest gains `precompiles` next to `slots`. Open question 13 points at §3.6; the blocking decode question is unchanged. |
| 2026-12-13 (g) | **Review items closed** (code agent's 12-13 review, Q1/Q5/Q6). §3.3 gains the field→authority table (which receipt field is bound by the backend statement, which the interpreter commits, which the verifier recomputes) and the normative `status` ↔ `exit_code` mapping — total and injective, with new reject **`VR-B7`** for an out-of-image exit code or an outcome document that disagrees. New **§4.2 State discipline**: the four snapshot rules (all state in interpreter memory · slot calls atomic vs step boundaries · artifact read once at step 0 · fixed-size snapshot) — free in Phase 1, each one a rewrite if violated later. Manifest names the verifying key as the full vk blob, not a digest. WORK-ORDER: F-RT and F-04 acceptance name the rules; F-05b's reproduction procedure requires `memtrace` (the only instrument that makes the residency claims checkable); **F-06b** and **Q10** registered as v2/out-of-scope rows. |
| 2026-12-14 (a) | **Terminology: printing → number-to-string conversion**. Nothing is printed — no screen, no stream — so the word named something the module never does. `printing` / `printer` / `the printing law` → **`numberToString`** and "number-to-string conversion"; annex A.3's heading keeps the ECMAScript identity (`Number::toString(x, 10)`) with an explicit note that no output occurs. Applied across zksandbox.md §3.1, §6, §3.2 vector table, §9 open-question 1; js.md §1 profile switch, §2.9 heading, float-edge row, §6 oracle scope, annex A.3 heading + step 2 + vector list; WORK-ORDER F-00 and its vector list. **Wire unchanged** — no field, ID or vector name moves; this is prose only. `docs/spike-numeric.md` keeps the old word in its body as the historical measurement record, with a terminology note at the top. Rejected: `numConvert` (names a family, not this function — parsing is the opposite direction and is annex A.1), bare `toString` (collides with the script-visible method, which is what made the old name read as an output call). |
| 2026-12-14 (b) | **Ruling: v1 ships `floats: true` — f64 stays**. Closes F-00's outcome question in favour of **(a)**; **(b1) and (b2) are NOT adopted** and no integer type is added — `language/js.md` §2.1 keeps `number` as "IEEE-754 binary64, one and only one numeric type". Rationale is **language, not cost**: natural JS is worth more than the cycle saving, and a workload that genuinely wants integers belongs in a language that has them natively rather than a restricted JS. The cost question was settled by measurement first — arithmetic 107–1,688 cycles/op (oracle-verified), anchored conversion ~0.14× the 2²² ceiling, and the measured (b2) alternative at ~10k cycles (~60× cheaper, `docs/spike-numeric.md` §5b) — so the decision was made with both columns on the table. `floats: false` stays a **legal** image profile (receipts must verify forever, and it is inside the manifest hash), but it is not the v1 default and no v1 work targets it. §3.1 and both open-question-1 rows updated. **Still owed:** a working f64 `numberToString` — the cost no longer decides the outcome, but F-00's acceptance still requires the implementation. |
| 2026-12-15 | **Ruling: rename `gas_limit` → `step_limit`, `gas_used` → `steps_used`, `GAS_LIMIT` → `STEP_LIMIT`**. `gas` survives only as the host/chain's economic wrapper — a price, never a receipt field. Swept normative text in zksandbox.md, js.md, WORK-ORDER (incl. `--steps` on the CLI examples), vectors/README.md and architecture.svg; historical rows keep the names in force at their dates. Added **§4.3 Execution and metering model** — the compile/run/prove pipeline, where the step counter sits, why the guest has no cycle counter, and what the seal covers. Glossary `interpreter` corrected to match the AOT pipeline: the artifact's compiled script plus the image's runtime library, not a fixed program that executes artifact bytes. |
| 2026-12-16 | **§3.7 Verification paths and evidence retention** (from the 2026-12-15/16 review). Two ways to check a result: *verify by proof* (seal + public instance, no re-execution — for a verifier who will not or cannot re-run) and *verify by re-execution* (rerun and compare `output_hash`/`status`/`steps_used`, no seal). The seal is recomputable (deterministic prover, Fiat–Shamir, no RNG). New `docs/zk-primer.md`: plain-language primer on trace → columns → polynomials → commitments → opening proof → folding → the two verification paths (built from the 2026-12-15/16 questions). |
| 2026-12-16 (b) | **Ruling: claim tuple 7 → 9 fields — `step_limit` and `memory_limit` join the claim.** §4 makes `output_bytes` a function of `(artifact_hash, input_hash, step_limit, memory_limit)`; without both limits the receipt committed only 2 of the 4 arguments (the A3 review finding). Added to the receipt listing, the claim-tuple block (`image_id, artifact_hash, input_hash, step_limit, memory_limit, output_hash, status, steps_used, outbound SHA-384`), the field-authority table, and the §3.3 rationale (`memory_limit` is a ceiling, not an observation — `memory_used` stays out). §2 receipt shape line, WORK-ORDER F-06 / F-VS tuple, architecture.svg updated. |
| 2026-12-16 (c) | **Verify-stage reject `VR-B6` reused for the output-bytes check; verify inputs become `receipt + artifact bytes + output bytes`**. The 12-13 `VR-B6` (`host_float_impl` consistency) is gone with host floats, and nothing implements or cites the ID yet — so the slot is filled with the new rule rather than left retired with a hole: `VR-B6` = supplied output bytes do not hash to `output_hash` (program output, or the outcome document for non-`OK`). §3.3 verify sentence updated to name both extra payloads inline; verifier hashes the supplied output and compares against the tuple's `output_hash`. The "IDs are not reused" convention now holds only **after** an ID is implemented — the historical rows keep the retirement record at its date. | 
| 2026-12-16 (d) | **Ruling: add the 10th status `INTERNAL_FAULT`.** The status enum is ours, not the circuit's — the backend only sees a `u64` exit code and the claim tuple, bridged by the total injective map (§3.3). `INTERNAL_FAULT` is the interpreter's own-invariant status (e.g. an access to reserved guest address 0): terminal, never catchable, self-detected and halted cleanly so the run still produces a receipt — it is **not** the 12-13 backend-trap carve-out (§3.3). Added to the receipt listing, the enum comment and the §7 vector-discipline note (covered by a verifier-side synthetic receipt, since no script can reach it). `language/js.md` §4.2/§4.3 and WORK-ORDER F-06/F-08 updated. |
| 2026-12-16 (e) | **Two review clarifications.** (1) §3.3 limits sentence narrowed: `steps_used` + `status` verify the **step** contract only — `memory_limit` is an input, and with `memory_used` absent nobody can check memory usage from the receipt. (2) §4.1 Allocation gains the reserved-address rule: guest address 0 is never valid scratch; an access is an interpreter-internal invariant fault (`INTERNAL_FAULT`), not a limit status and not a backend trap. |
| 2026-12-16 (f) | **Review response (code agent's review round): four spec fixes.** (1) §3.3 **pins the ten `exit_code` values**: `OK=0, ARRAY_BOUNDS=1, SHAPE_MISMATCH=2, STRING_BOUNDARY=3, UNCAUGHT=4, STEP_LIMIT=5, MEMORY_LIMIT=6, FRAME_LIMIT=7, OUTPUT_LIMIT=8, INTERNAL_FAULT=9` — no manifest field; one map for all builds (VR-B7 implementable, receipts portable). §7 "owes it an entry" → carries it. (2) §3.3 authority rows for `step_limit`/`memory_limit` + new §3.5 bullet: both limits are placed in the **bound `input` region** by the boundary and read from there before being committed to the claim tuple. (3) §1.1 pricing wording: `steps_used` is a deterministic result, not an economic meter; `gas` prices on `T` (§4.3). (4) §3.7 evidence retention corrected: a discarded seal cannot be re-verified, only re-proved — retain the seal wherever verify-by-proof must stay available. | 
| 2026-12-16 (g) | **Scope ruling: seal retention and gas pricing are caller/host concerns, not sandbox protocol.** §3.7 reworded: keeping a seal is the caller's decision (the fact that a discarded seal can only be re-proved stays as a note); no normative "must retain". §1.1 `step_limit` row drops the gas-pricing clause — `steps_used` is a deterministic interpreter result, not an economic meter; gas/pricing, if a host has one, is outside this spec. §4.3 cost-basis paragraph relabelled a host pricing note (outside the protocol); sandbox mints no price and carries no gas field. |
| 2026-12-16 (h) | **Standalone-doc cleanup:** person attributions, chat quotes, clock stamps and conversation references removed across the spec files; §3.7 trimmed to the two verification paths (retention/ledger/evidence material removed), §4.3 host pricing note removed, §1.1 gas clause removed, verifier examples trimmed. |
| 2026-12-16 (i) | **Third review fixes.** (1) §3.5 pins the **input-region byte layout**: `u64be(len(artifact)) ⧺ artifact ⧺ u64be(len(input)) ⧺ input ⧺ seed(32) ⧺ u64be(step_limit) ⧺ u64be(memory_limit)`, no padding; `input_hash` stays the §3.4 formula over input+seed only. (2) New verify reject `VR-B8`: tuple `step_limit`/`memory_limit` disagrees with the bound input region. (3) §3.3: the `status`↔`exit_code` map is fixed per receipt format `v`; changing it MUST bump `v`. (4) `Updated` date. |
| 2026-12-16 (j) | **Fourth review fixes.** (1) §3.5 input-region layout is fixed per receipt format `v`; any change MUST bump `v`. (2) New manifest limit **`max_input_bytes`** (run in); `input_bytes` over it is boundary reject **`IO-B6`** (slot reused — nothing implemented; the 12-13 hostcall retirement stays in history). The input region is materialized before the run, so `memory_limit` cannot be its bound; the boundary limit covers it. |
| 2026-12-17 | **Ruling: v1 prover-memory budget — baseline T = 2^18 (262,144 cycles, ~473 MiB peak RSS), <1 GiB ceiling T = 2^19 (524,288 cycles, ~858 MiB); `mul64` is a mandatory v1 precompile.** Prover memory is set by padded trace length (`T`, the next power of two above the real cycle count), measured ≈1.6–1.85 KiB/cycle (2^17 → 230 MiB, 2^19 → 858 MiB, 2^22 → 6.39 GiB). The F-00 soft-multiply `numberToString` needs T = 2^20–2^22 (typical 649k–748k cycles; MAX 2.51M), over the budget; because conversion is 99.5% multiply, `mul64` (Tier 1, §3.6) moves from planned to required and must bring typical conversions within the ceiling. No wire change — budget is a module/backend target, not a receipt field. |

| 2026-12-17 (b) | **Ruling: backend layout `c=6` (64 cycles/SIMD instance), `NW=131,072`; 7,680 bits/instance (120 bits/cycle) reserved for precompile witness; `mul64` and `divrem64` both mandatory v1; higher tiers compose from Tier-1 leaves.** Per-cycle fields `1,920×64 = 122,880` + 512-bit instance state = `123,392` used; committed bits/cycle stays `2,048` (`131,072/64 = 8,192/4`), so the re-layout is memory-neutral. `S_in`/`S_out` remain 256 bits each (162 used, ~94 spare each). Supersedes the "NW=8192 zero headroom, any per-cycle bit = 2× memory" constraint as a fixed-layout statement: widening is allowed through `c`, with the reserve used only by precompile gadgets. Adds the composition rule (§3.6): 256-bit/field/curve work runs as ordinary code over `mul64`/`divrem64`; SHA-256/Keccak are the non-composable exceptions (block-level Tier-2 gadgets or multi-instance). |

| 2026-12-17 (c) | **Clarification: bundle keeps canonical `// shape:` annotations.** §5 stage-1 normalization said "the bundle MUST contain no comments" while `language/js.md` §2.10 defines `// shape:` annotations as line comments that stage 2 must read. Wording now reads "no comments except canonical `// shape:` annotations"; ADR 0002 records the same reading. |

| 2026-12-18 | **No-receipt class ruling (feedback Q2/Q4/Q5).** Added run-input `max_cycles`: a prover-capacity ceiling derived by the host from its configured prover memory budget (not a language limit and not baked into the image), bound in the input region and committed in the receipt/claim tuple (now ten fields). Guest self-counts backend cycles and halts cleanly with `STEP_LIMIT` + explicit outcome message before exceeding it; unchecked allocation-size overflow in lowering is fixed to report `MEMORY_LIMIT` with an explicit reason instead of corrupting the bump heap. All non-OK outcomes carry a visible reason (in-band outcome document); pre-receipt/backend failures use an out-of-band host failure log. Also records trim exact-UTF-8 fix and string vectors (Q1/Q3). |

| 2026-12-18 (b) | **Ruling: use WASM memory64 (wasm64) from the start.** Added manifest field `wasm.address_width: 64` (pinned in `image_id`); stage-3 closed set is now Core MVP **plus memory64**; linear memory/pointers/memory ops are i64, pages remain 64 KiB. The theoretical address space is 64-bit; the reference Node/V8 cap was measured at 262,144 pages = 16 GiB, and `limits.max_memory_bytes` must fit both runtime and manifest ceilings. `memory_limit` remains a per-run input ≤ the manifest ceiling, so one image can serve small and large runs without 4g/16g/64g image editions. |

| 2026-12-18 (c) | **Terminology + memory64 review rulings.** Added `spec/TERMS.md` (normative glossary); renamed product term **interpreter → runtime** (runtime image/runtime library/runtime memory) and run input/receipt `memory_limit` → `run_memory_limit`; manifest `limits.max_memory_bytes` → `limits.max_image_memory`, added `backend.ram_log_words` (A=28 → 2 GiB circuit RAM cap), reference v1 image `max_image_memory` = 1 GiB and default run limit 64 MiB. Encoded agent review: lengths/capacities/indices stay i32 while addresses/memory operands are i64; memory64 only; `IO-B9` rejects non-64 address_width; `IO-B10` rejects memory32 memory-section flag; `memarg` offset u64 minimal LEB and data-segment offsets i64 with validator checks; i32 branch conditions retained. |
