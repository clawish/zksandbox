# zksandbox.md — PRD: Provable Execution Module

> **What zksandbox is:** a standalone, self-contained execution unit — zkVM + language engine — that runs any compatible program and returns a receipt. Bytes in → receipt out. Any host embeds it. Proof backends are pluggable inside it (first: zkDTVM).

<!-- zksandbox spec/zksandbox.md — decisions stay challengeable; rulings cite the conversation that settled them. -->

| | |
|---|---|
| **Status** | ✏️ Draft (Allan review pending) |
| **Created** | December 11, 2026 |
| **Updated** | December 11, 2026 |
| **Owns** | Engine layer architecture, guest images, receipts, determinism law, toolchain pipeline contract, language qualification framework, versioning & rotation |
| **Defers to** | Proof-system math → the chosen backend (e.g. zkDTVM docs) · JS grammar → [`language/js.md`](./language/js.md) |
| **Companion** | [`spec/language/js.md`](./language/js.md) — first language definition |
| **Enforced by** | `vectors/` (CI here) + every embedding host's own CI running the same vectors |

---

## 1. Purpose & Module Boundary

**Purpose:** define the standalone provable execution module — its contract, determinism law, toolchain, language framework, and rotation rules — precisely enough that a builder can implement it without asking questions, and a verifier can accept or reject the result with commands.

**Module boundary (standalone — decision 18:58/21:44):**

```
INPUT:   { script (compile path) | artifact + input (run path), gas_limit, memory_limit, host_functions? }
OUTPUT:  { output_hash, output_bytes, gas_used, seal, status } | REJECT { rule_id, location }
```

- The module exposes **host-function slots** (e.g. `crypto.sha256`); it never knows what fills them. The embedding host defines that.
- Everything host-specific lives in the host's specs — **not here**. This spec references nothing about the host beyond the slots and the I/O boundary above.
- One party runs and proves; anyone (another host, a browser) verifies in milliseconds without re-execution. The module makes this possible; hosts decide how to use it.

---

## 2. Architecture

The module is one layer with two pluggable halves and one fixed contract. Everything marked ⧉ is replaceable; the receipt is the stable surface.

```svg
<!-- rendered from architecture.svg; hand-authored, see architecture.svg in this folder -->
```

*(SVG: `architecture.svg` — embedded at write of §1 final text.)*

| Component | What it is | Replaceable? | Pinned by |
|---|---|---|---|
| **Proof backends** (inside the module) | guest machines: each a backend+language bundle (e.g. `backend: zkdtvm` = RV32IM machine + AOT'd JS language) | **Yes** — via the module's backend selector | guest `image_id` |
| **Receipt** | `{image_id, seal, input_hash, output_hash}` | No — the stable contract | this spec |
| **AOT toolchain** | compile factory (bundle → subset-check → WASM → wasm→riscv → ELF) | Yes, versioned | `compiler_image` |

**The embedding host** (whatever runs zksandbox — a network node, a CLI, a browser) is *outside* this spec entirely: it fills the host-function slots, supplies inputs, and consumes receipts. zksandbox neither knows nor cares what the host is.

**The swap line:** proof backends are added and retired through the module's backend selector and release process. Old receipts stay valid forever under their own image pins — no migration, ever (decision 12:42/14:20).

**The toolchain is not a runtime layer.** It is an off-module factory: whoever publishes an artifact runs it on their machine (decision 12:29 — compile locally, prove locally), and hosts only execute and verify.

---

## 3. Guest Images & Receipts

### 3.1 Guest images

A guest image is a **bundle**: one machine (ISA + proof system) and one language definition (per `spec/language/`). The bundle is built once, pinned by hash (`image_id`), and never mutated — a change is a new image.

### 3.2 Receipts

Every execution may produce a receipt:

```
receipt = {
  image_id,        // which guest bundle ran (pins machine + language)
  seal,            // the proof-system's attestation (e.g. zkDTVM Seal)
  input_hash,      // canonical input commitment (mirrors canonicalInputHash)
  output_hash,     // canonical output commitment (mirrors canonicalOutputHash)
  outbound_requests // declared external calls (mirrors outboundRequestsOf)
}
```

Verification is one uniform check: seal validates against the image's key, hashes match the claimed run. Any verifier — node, wallet, browser — checks the same bytes.

### 3.3 Hostcall ABI

The hostcall surface (`__call`) is stable across backends (decision 15:15): named slots like `crypto.sha256` map to guest precompiles where the backend provides them, and to host-supplied functions otherwise. Side-channel outputs (e.g. outbound requests) are part of the receipt, opaque to the backend.

---

## 4. Determinism Law

**The law:** for any program in a qualified language, execution output is a **pure function of (artifact_hash, input_hash)** — byte-identical across every node, every platform, every year.

- **No wall-clock.** `Date.now` and friends do not exist in qualified languages (see language specs).
- **No host entropy.** All randomness flows through the run seed supplied at the I/O boundary.
- **Limits are part of the contract.** Static limits at publish (memory ceiling, output size, loop-bound declarations) and dynamic limits at run (gas) — a run that trips a limit is a *defined* outcome, not a crash.
- **Order-dependence is banned:** identifiers are content-derived, never counters.

---

## 5. AOT Toolchain

The publisher-side pipeline — four stages, one determinism requirement:

| Stage | What | Determinism requirement |
|---|---|---|
| 1. Bundle & prune | esbuild-class front-end | tool-pinned version |
| 2. Subset check | language spec validator (rule-cited rejects) | every reject cites a rule ID |
| 3. WASM emission | canonical WASM (GC) | canonical encoder, tool-pinned |
| 4. wasm→riscv | the thin bridge we build | byte-exact mapping table in this spec's annex |

**Compile determinism:** same `(script, compiler_image)` → bit-identical artifact. This is the property compile-proofs attest (decision 12:42: compile and prove locally, hosts verify the proof).

**First backend:** zkDTVM — chosen 2026-12-11 on: pure-hash security (PQC-consistent), consumer CPU/GPU provability, EthProofs #1, dual MIT/Apache license (MIT arm taken), reachable maintainers. Caveats logged: unaudited alpha, RV32IM (f64 in software — a measured cost, not a blocker; RV64 successors on watchlist).

---

## 6. Language Qualification Framework

A language enters the module only through a **language spec** in `spec/language/` that proves determinism. The qualification bar:

1. **Grammar** — complete whitelist (what exists), not blacklist (what's missing)
2. **Laws** — numeric semantics, string semantics, canonical printing: all pinned byte-exact
3. **Banned constructs with rule IDs** — every rejection is citeable
4. **Vectors** — conformance suite + reject-cases (every ban has a vector proving the reject)
5. **Differential oracle** — a reference implementation for cross-checking (JS: quickjs)

A new language is a **new file** in `spec/language/` — never an edit to this spec (decision 16:58).

---

## 7. Conformance & Vectors

Vector classes (each program: input → expected output, byte-exact):

| Class | Proves |
|---|---|
| arithmetic / float-edge | numeric law (incl. canonical printing) |
| string / UTF-8 | string law |
| closure / control-flow | grammar completeness |
| hostcall passthrough | ABI stability across backends |
| **reject-cases** | every banned construct produces the cited rule rejection |
| determinism property | same input → same output hash, cross-run/cross-platform |

**The embedding contract:** this repo's CI runs all vectors against the compiler + backend; every embedding host's CI runs the same vectors against its verifier. The vectors are the shared truth. Quickjs serves as the differential oracle during transition — a test fixture, not a maintained runtime (decision 14:42).

---

## 8. Versioning & Rotation

- The **backend selector** (a module-level field, e.g. in the artifact header) selects the guest bundle; `compiler_image` pins the factory.
- Backends are **added** when: qualified language + vectors green + audited (for third-party proof systems: audit or equivalent public validation).
- Backends are **retired** only after their successor reaches audit+maturity — the epochs discipline (new backend ships, old one sunsets on a schedule).
- Proof-system rotation follows the epochs pattern: suites enter and retire on a schedule, receipts stay valid under their original pins. RV64 successors (Magnetar, eprint 2026/2423) tracked; re-check trigger: official repo or audit news.

---

## 9. Open Questions

| # | Question | Status |
|---|---|---|
| 1 | f64 canonical printing under RV32 soft-float — bit-exactness cost | open; measured in P1 spike |
| 2 | RegExp scope: RE2-safe class vs total ban | open; decided in `language/js.md` |
| 3 | BigInt deferral to v2 | leaning defer; confirm with vector cost |
| 4 | Async/hostcall cancellation semantics | open; leans "no cancellation in v1" |
| 5 | zkDTVM audit timeline | external; watched |

---

