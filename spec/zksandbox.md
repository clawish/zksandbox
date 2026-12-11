# zksandbox.md — PRD: Provable Execution Module

> **What zksandbox is:** a standalone, self-contained execution unit — zkVM + language engine — that runs any compatible program and returns a receipt. Bytes in → receipt out. No clawish coupling; any host embeds it. Proof backends are pluggable inside it (first: zkDTVM).

<!-- clawish/zksandbox spec/zksandbox.md — decisions stay challengeable; rulings cite the conversation that settled them. -->

| | |
|---|---|
| **Status** | ✏️ Draft (Allan review pending) |
| **Created** | December 11, 2026 |
| **Updated** | December 11, 2026 |
| **Owns** | Engine layer architecture, guest images, receipts, determinism law, toolchain pipeline contract, language qualification framework, versioning & rotation |
| **Defers to** | Proof-system math → zkDTVM (its specs/docs) · node integration → clawnode · app packaging → SPEC-L2-001 · JS grammar → [`language/js.md`](./language/js.md) |
| **Companion** | [`spec/language/js.md`](./language/js.md) — first language definition |
| **Enforced by** | `vectors/` (CI here) + clawnode CI — the cross-repo determinism gate |

---

## 1. Purpose & Module Boundary

**Purpose:** define the standalone provable execution module — its contract, determinism law, toolchain, language framework, and rotation rules — precisely enough that a builder can implement it without asking questions, and a verifier can accept or reject the result with commands.

**Module boundary (standalone, no clawish coupling — decision 18:58/21:44):**

```
INPUT:   { script (compile path) | artifact + input (run path), gas_limit, memory_limit, host_functions? }
OUTPUT:  { output_hash, output_bytes, gas_used, seal, status } | REJECT { rule_id, location }
```

- The module exposes **host-function slots** (e.g. `crypto.sha256`); it never knows what fills them. The embedding host defines that (clawish node: its own hostcalls; any third party: theirs).
- Everything clawish-specific (harbor, task plane, node integration, app packaging) lives in node-side specs — **not here**. This repo's specs reference nothing clawish.
- One node runs and proves; every other node (or browser) verifies in milliseconds without re-execution. The module makes this possible; the network decides how to use it.

**Pre-mainnet note:** `APP_SCHEMA_VERSION` stays 1. Manifest fields introduced here (`engine`, `artifact_hash`, `compiler_image`) ride the re-genesis bundle. No compatibility surface exists before mainnet — wire changes are free now and expensive after (house law: pre-genesis wire changes ride the bundle).

---

## 2. Architecture

Three layers, one swap line. Everything below the line is replaceable; everything above it is this spec's fixed contract surface for the current arc.

```svg
<!-- rendered from architecture.svg; hand-authored, see architecture.svg in this folder -->
```

*(SVG: `architecture.svg` — embedded at write of §1 final text.)*

| Layer | What it is | Replaceable? | Pinned by |
|---|---|---|---|
| **clawnode** (TS) | consensus, ledger, harbor, task plane, RPC | No (this arc) | clawnode releases |
| **Proof backends** (inside the module) | guest machines: each a backend+language bundle (e.g. `backend: zkdtvm` = RV32IM machine + AOT'd JS language) | **Yes** — via the module's backend selector | guest `image_id` |
| **Receipts** | `{image_id, seal, input_hash, output_hash}` | No — the stable contract | this spec |
| **AOT toolchain** | publisher-side compile factory (bundle → subset-check → WASM → wasm→riscv → ELF) | Yes, versioned | `compiler_image` |

**The swap line:** proof backends are added and retired through the module's backend selector and release process. Old receipts stay valid forever under their own image pins — no migration, ever (decision 12:42/14:20).

**The toolchain is not a runtime layer.** It runs on the publisher's machine (local compile, local proof — decision 12:29), and the network's compute budget goes to execution and verification only (decision 12:42: harbor verifies proofs, never recompiles).

---

## 3. Engine Layer & Receipts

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

Verification is one uniform check: seal validates against the image's key, hashes match the claimed run. Node, harbor, wallet, browser — all verify the same bytes.

### 3.3 Hostcall ABI

The `__call` hostcall surface is preserved across engines (decision 15:15): `crypto.sha256` and friends map to guest precompiles where the engine provides them, and to the facade otherwise during transition. Outbound request semantics are unchanged.

---

## 4. Determinism Law

**The law:** for any program in a qualified language, execution output is a **pure function of (artifact_hash, input_hash)** — byte-identical across every node, every platform, every year.

- **No wall-clock.** `Date.now` and friends do not exist in qualified languages (see language specs).
- **No host entropy.** All randomness flows through `RunSeed` (existing seedkit discipline).
- **Limits are part of the contract.** Static limits at publish (memory ceiling, output size, loop-bound declarations) and dynamic limits at run (gas) — a run that trips a limit is a *defined* outcome, not a crash.
- **Order-dependence is banned** (unified-table-model law applies): ids are content-derived (ULID or content key), never counters.

---

## 5. AOT Toolchain

The publisher-side pipeline — four stages, one determinism requirement:

| Stage | What | Determinism requirement |
|---|---|---|
| 1. Bundle & prune | esbuild-class front-end | tool-pinned version |
| 2. Subset check | language spec validator (rule-cited rejects) | every reject cites a rule ID |
| 3. WASM emission | canonical WASM (GC) | canonical encoder, tool-pinned |
| 4. wasm→riscv | the thin bridge we build | byte-exact mapping table in this spec's annex |

**Compile determinism:** same `(script, compiler_image)` → bit-identical artifact. This is the property compile-proofs attest (decision 12:42: publisher proves locally, network verifies the proof).

**First engine:** zkDTVM — chosen 2026-12-11 on: pure-hash security (PQC-consistent), consumer CPU/GPU provability (light-node doctrine), EthProofs #1, dual MIT/Apache license (MIT arm taken), Shanghai-adjacent maintainers. Caveats logged: unaudited alpha, RV32IM (f64 in software — a measured cost, not a blocker; RV64 successors on watchlist).

---

## 6. Language Qualification Framework

A language enters the engine layer only through a **language spec** in `spec/language/` that proves determinism. The qualification bar:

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
| hostcall passthrough | ABI stability across engines |
| **reject-cases** | every banned construct produces the cited rule rejection |
| determinism property | same input → same output hash, cross-run/cross-platform |

**The cross-repo CI contract:** this repo's CI runs all vectors against the compiler + engine; clawnode's CI runs the same vectors against its verifier. Library = contract; consumers prove it (npm-day pattern). Quickjs serves as the differential oracle during transition — a test fixture, not a maintained runtime (decision 14:42).

---

## 8. Versioning & Rotation

- `engine` (manifest) selects the guest bundle; `compiler_image` pins the factory.
- Engines are **added** when: qualified language + vectors green + audited (for third-party proof systems: audit or equivalent public validation).
- Engines are **retired** only after their successor reaches audit+maturity — the PQC-epochs discipline, one layer up.
- Proof-system rotation reuses the epochs pattern (falcon/ML-KEM precedent). RV64 successors (Magnetar watchlist, paper eprint 2026/2423) tracked; re-check trigger: official repo or audit news.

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

