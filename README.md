# zksandbox

**Run code, get provable results.**

zksandbox is a provable execution environment for multiple programming languages: it runs a
program and returns the output with a post-quantum cryptographic proof anyone can verify.
The receipt binds the exact runtime image, compiled artifact, input, output, and execution
status, so verification needs no re-execution. Execution is deterministic and host-agnostic;
the proof is hash-based (SHA-384 commitments and binary-field arithmetic).

<img src="docs/workflow.svg" alt="zksandbox workflow: script compiles to artifact; artifact plus input runs and proves to a receipt; anyone verifies the receipt without re-execution" width="900">

## Feature highlights

1. **Provable-language sandbox.** Runs JavaScript and other language subsets, returning output with a cryptographic proof. *Why special: you prove programs in a language you already write, with semantics fixed by a spec — not raw instructions.*
2. **Post-quantum security.** Proofs are based on SHA-384 hashes and binary-field arithmetic, with no elliptic curves, lattices, or unproven assumptions.
3. **Deterministic execution.** Same input always produces the same output on any machine, anywhere.
4. **Low resource requirements.** Runs on ordinary computer CPU with modest memory, no GPU required.
5. **Swappable proof engine.** Prover and verifier module is replaceable; every proof receipt stays pinned to its original image and remains verifiable.
6. **Multi-language support.** Provable JavaScript runtime ready, with WASM, Rust, Python and other languages supportable as subset interpreters for coding in familiar syntax.
7. **Host-agnostic execution.** Standalone package can be embedded into any host system such as server, browser, wallet, CLI and more.
8. **Public cost bound.** Each proof's cost is its public padded trace length `T`; there is no guest cycle meter. The host admits `(A,T)` against its prover memory budget before proving, and verifiers can enforce a `policy_max_T` from the proof itself.

## Quick start

Install the CLI (published on merge to `main`):

```sh
npm install -g @zksandbox/cli
zks --help
```

Or build from source (Rust toolchain pinned by `rust-toolchain.toml`):

```sh
(cd engine && cargo build --release -p zks)
export PATH="$PWD/engine/target/release:$PATH"
```

Check the host before a full proving run — `zks doctor` reports host memory, the required prover budget (default 5 GiB), the `js-v1` image, and compile tools:

```sh
zks doctor
```

Then compile and run:

```sh
zks compile script.js -o hello.zks
zks run hello.zks --out hello.receipt.json
zks run hello.zks --no-prove
```

`zks run` accepts exactly one source (a `.zks` bundle or a `.js` script) and proves/verifies by default; `--no-prove`/`-n` never produces a proof or receipt. Inputs: `--input <text>` (UTF-8), `--input-file <path>` (raw bytes), `--seed-hex <64hex>`. `--max-memory-bytes <n>` sets the required host memory budget checked before work starts. The raw engine verbs (`zks keygen`, `zks prove --vk ... --elf ...`, `zks verify`, `zks run --elf ...`) remain as an escape hatch. Full reference: [`docs/cli.md`](docs/cli.md).

## Tutorial

Start with the echo example: a program that returns its input unchanged. Write `echo.js`:

```js
const input = readInput();
__call("output.write", [input]);
```

Compile it to a deterministic `.zks` bundle and run the full flow with an input:

```sh
zks compile echo.js -o echo.zks
zks run echo.zks --input "hello world" --out echo.receipt.json
```

`zks run` executes the bundle, generates the proof, verifies it, and derives the canonical v2 receipt. The summary reports `image_id`, `status`, padded `T`, proof size, `verify: OK`, and the output. The receipt is written to `echo.receipt.json`; omit `--out` to print it instead.

To iterate locally without waiting for a proof, add `--no-prove` (marked `UNPROVEN / LOCAL-ONLY`; no proof, seal, or receipt is produced):

```sh
zks run echo.zks --input "hello world" --no-prove
```

### Verify

`zks run` already verifies the proof it produces, and anyone can verify a proof independently without re-executing the program. The committed echo example ships its verifying key, public instance, and proof:

```sh
zks verify \
  --vk examples/echo/echo.vk \
  --instance examples/echo/echo.instance \
  --proof examples/echo/echo.proof
```

A valid check reports status `OK` and exit code 0. The public instance binds `(T, input, output, exit_code)`, and the receipt's `seal` is the hex encoding of the `.proof` file.

### More examples

| Example | What it shows |
|---|---|
| [`echo`](examples/echo) | read input, write it back (this tutorial) |
| [`sha256`](examples/sha256) | SHA-256 in the runtime |
| [`json-greeting`](examples/json-greeting) | JSON parse/stringify and records |
| [`seed`](examples/seed) | deterministic seed handling |
| [`credit-transfer`](examples/credit-transfer) | ledger transfer + outbound request |

Each folder holds the script, input, verifying key, proof, instance, and receipt where applicable. See [`examples/README.md`](examples/README.md) for results and reproduction commands.

## Workflow

1. **Compile** — a script becomes a deterministic artifact (a `.zks` bundle); the same source and image always produce the same bytes.
2. **Run** — the host executes the artifact on the public input inside a pinned runtime image, proves the execution, verifies the proof, and derives the canonical receipt.
3. **Verify** — anyone checks the receipt's proof against the image's verifying key and public instance, without re-executing the program.

The receipt binds the image, artifact, input, output, and status. Verification is cheap; proving is the heavy side.

## Status

Pre-release: first public tag `v0.1.0` is not cut yet (`develop` integrates, `main` releases; see [`docs/versioning.md`](docs/versioning.md)). The CLI, `js-v1` production image (A=24, RV64IM/c6, receipt `v=2`), deterministic verifier wasm, and 102-case conformance corpus are implemented; see [`TASKS.md`](TASKS.md) and [`tasks/PLAN.md`](tasks/PLAN.md).

- **Proving is heavy; verification is light.** Receipts and proofs are bounded by the public padded trace length `T`; measured A=24 production evidence is recorded in `spec/notes/`.
- **Integrity, not confidentiality.** The proof attests what ran and what it produced; inputs are public. Privacy belongs to an application layer.
- **Unaudited proof engine.** The proving code is research code, in hardening, not yet audited. Production reliance waits for the audit gate (`spec/zksandbox.md` §8); lineage/attribution is recorded in [`engine/PROVENANCE.md`](engine/PROVENANCE.md).
- **CI** workflows cover the compiler/verifier, V-01/V-05 release gates, and vector gates.

## Documentation

- [`docs/README.md`](docs/README.md) — guide index
- [`docs/overview.md`](docs/overview.md) — concepts and guarantees
- [`docs/cli.md`](docs/cli.md) — CLI reference
- [`docs/receipts-and-verification.md`](docs/receipts-and-verification.md) — receipt fields and verification rules
- [`docs/javascript-subset.md`](docs/javascript-subset.md) — the supported language subset
- [`spec/zksandbox.md`](spec/zksandbox.md) — normative contract

## Layout

| Path | What |
|---|---|
| `spec/` | normative specs (PRD-form for the builder; law for the verifier) |
| `spec/language/` | language definitions — a language enters only via a spec here |
| `engine/` | Rust engine workspace `zks-*` + host CLI `zks` (RV64IM/c6) |
| `compiler/` | Rust workspace: subset validator, wasm→RV64IM bridge, runtime and receipt assembly |
| `images/` | pinned runtime images (image IDs, build recipes) — product |
| `examples/` | runnable sample scripts + [`examples/README.md`](examples/README.md) |
| `probes/` | non-product instruments: historical probes, differential-test guests, NOTES.md |
| `vectors/` | conformance vectors — the determinism gate |
| `verifier/` | seal-verification wasm for node/browser embedding |
| `docs/` | user-facing guides (start with [`docs/README.md`](docs/README.md) and the primer) — separate from specs |
| `spec/notes/` | non-normative technical notes: ADRs, design notes, measurements |
| `drafts/` | dated historical discussion drafts (superseded; kept for the record) |
| `tasks/` | plans and task briefs; `TASKS.md` is the tickable running view |

## Development and testing

Rust toolchain is pinned by `rust-toolchain.toml`; Node 26 runs the compiler tools and vector runner; image rebuilds need `clang-20`/`lld-20`.

```sh
(cd engine && cargo test)
(cd compiler && cargo test)
node compiler/tools/vector-runner.mjs      # conformance corpus: 102/102
./verifier/check-deterministic.sh          # deterministic verifier build
```

CI covers the compiler/verifier tests, V-01/V-05 release gates, and vector gates.

## License

MIT.
