# zksandbox

A self-contained provable execution unit — **zkVM + language engine** — that runs any compatible program and returns a receipt.

```
script ──> compile (publisher-side, deterministic) ──> artifact
artifact + input ──> zksandbox ──> output + seal = receipt
receipt ──> anyone verifies (no re-execution)
```

## Feature highlights

1. **Provable-language sandbox.** Runs JavaScript and other language subsets, returning output with a cryptographic proof. *Why special: you prove programs in a language you already write, with semantics fixed by a spec — not raw instructions.*
2. **Post-quantum security.** Proofs are based on SHA-384 hashes and binary-field arithmetic, with no elliptic curves, lattices, or unproven assumptions.
3. **Deterministic execution.** Same input always produces the same output on any machine, anywhere.
4. **Low resource requirements.** Runs on ordinary computer CPU with modest memory, no GPU required.
5. **Swappable proof engine.** Prover and verifier module is replaceable; every proof receipt stays pinned to its original image and remains verifiable.
6. **Multi-language support.** Provable JavaScript runtime ready, with WASM, Rust, Python and other languages supportable as subset interpreters for coding in familiar syntax.
7. **Host-agnostic execution.** Standalone package can be embedded into any host system such as server, browser, wallet, CLI and more.
8. **Public cost bound.** Each proof's cost is its public padded trace length `T`; there is no guest cycle meter. The host admits `(A,T)` against its prover memory budget before proving, and verifiers can enforce a `policy_max_T` from the proof itself.

## Status

Spec-first implementation is underway across the compiler/runtime, verifier and proof backend; see [`TASKS.md`](TASKS.md) and [`tasks/PLAN.md`](tasks/PLAN.md) for current state. User-facing guides are in [`docs/`](docs/) (start with [`docs/overview.md`](docs/overview.md)).

- **Proving is heavy; verification is light.** Receipts and proofs are bounded by the public padded trace length `T`; measured A=24 production evidence is recorded in `spec/notes/`.
- **Integrity, not confidentiality.** The proof attests what ran and what it produced; inputs are public. Privacy belongs to an application layer.
- **Unaudited backend.** The proof backend is research code, in hardening, not yet audited. Production reliance waits for the audit gate (`spec/zksandbox.md` §8); lineage/attribution is recorded in [`engine/PROVENANCE.md`](engine/PROVENANCE.md).
- **CI** workflows cover the compiler/verifier, V-01/V-05 release gates, and vector gates.

## Layout

| Path | What |
|---|---|
| `spec/` | normative specs (PRD-form for the builder; law for the verifier) |
| `spec/language/` | language definitions — a language enters only via a spec here |
| `engine/` | Rust engine workspace `zks-*` + host CLI `zks` (RV64IM/c6) |
| `drafts/` | dated design reviews and working notes (kept at repo root; non-normative) |
| `compiler/` | Rust workspace: subset validator, wasm→RV64IM bridge, runtime and receipt assembly |
| `images/` | pinned runtime images (image IDs, build recipes) — product |
| `examples/` | runnable sample scripts + [`examples/README.md`](examples/README.md) |
| `probes/` | non-product instruments: historical probes, differential-test guests, NOTES.md |
| `vectors/` | conformance vectors — the determinism gate |
| `verifier/` | seal-verification wasm for node/browser embedding |
| `docs/` | user-facing guides (start with [`docs/README.md`](docs/README.md) and the primer) — separate from specs |
| `spec/notes/` | non-normative technical notes: ADRs, design notes, measurements |

## Host CLI (`zks`) — quickstart

Build the host CLI from `engine/` and use the public compile/run flow
(full reference: [`docs/cli.md`](docs/cli.md)):

```sh
(cd engine && cargo build --release -p zks)
export PATH="$PWD/engine/target/release:$PATH"

zks compile script.js -o hello.zks          # JS -> reusable .zks bundle (default js-v1)
zks run hello.zks --no-prove                # local-only, clearly marked unproven; no receipt
zks run hello.zks --out hello.receipt.json  # execute -> prove -> verify -> receipt (default)
zks run script.js --input "text"            # compile on demand + full proof flow
```

`zks run` accepts exactly one source (`.zks` bundle or `.js` script) and proves/verifies
by default; `--no-prove`/`-n` never produces a proof or fake receipt. Inputs: `--input
<text>` (UTF-8), `--input-file <path>` (raw bytes), `--seed-hex <64hex>`. The raw backend
verbs (`zks keygen`, `zks prove --vk ... --elf ...`, `zks verify`, `zks run --elf ...`)
remain as an escape hatch. The production runtime images in `images/` use this `zks`
binary; legacy `om` names are retired.

## Plan

The developer plan lives at [`tasks/PLAN.md`](tasks/PLAN.md) — major phases and task references. `TASKS.md` is the tickable running view; technical detail lives in `spec/`. Specs are the contract; implementations are replaceable.

## License

MIT. Backend provenance/licensing details are recorded in [`engine/PROVENANCE.md`](engine/PROVENANCE.md) and `engine/LICENSE-*`.
