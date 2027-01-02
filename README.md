# zksandbox

**Run code, get provable results.**

zksandbox is a provable execution environment for multiple programming languages: it runs a
program and returns the output with a post-quantum cryptographic proof anyone can verify.
The receipt binds the exact runtime image, compiled artifact, input, output, and execution
status, so verification needs no re-execution. Execution is deterministic and host-agnostic;
the proof is hash-based (SHA-384 commitments and binary-field arithmetic).

<img src="docs/workflow.svg" alt="zksandbox workflow: script compiles to artifact; artifact plus input runs and proves to a receipt; anyone verifies the receipt without re-execution" width="900">

## Feature highlights

- 🧩 **Provable-language sandbox.** Runs JavaScript and other language subsets, returning output with a cryptographic proof.
- 🔐 **Post-quantum security.** Proofs are based on SHA-384 hashes and binary-field arithmetic, with no elliptic curves, lattices, or unproven assumptions.
- 🎯 **Deterministic execution.** Same input always produces the same output on any machine, anywhere.
- 💾 **Low-memory proofs.** Runs on ordinary CPU with no GPU; the host admits runs against `[memory] ram`/`scratch` budgets and uses explicit bounded paging plus direct anonymous mappings, and proofs can run on machines with as little as 512 MiB RAM. For A=24 credit-transfer/batch runs, `[memory] ram` is the total process resident-memory cap: peak RSS/VmHWM stays <= `ram` + 32 MiB documented fixed allowance, OS page cache is outside `ram`, `scratch` is disk capacity, and no cgroup is required. The cap is enforced at runtime: an over-budget run aborts with an explicit memory-cap error naming `ram` and the budget, exits non-zero, and writes no proof/instance/receipt. `zks run` charges/accounts the in-process verifier's resident pages at its verify boundary under the same hard cap (so `zks run` needs enough `ram` for proving plus in-process verification, while `zks prove` + standalone `zks verify` fit at 256 MiB).
- 🔄 **Swappable proof engine.** Prover and verifier module is replaceable; every proof receipt stays pinned to its original image and remains verifiable.
- 🌐 **Multi-language support.** Provable JavaScript runtime ready, with WASM, Rust, Python and other languages supportable as subset interpreters for coding in familiar syntax.
- 🔌 **Host-agnostic execution.** Standalone package can be embedded into any host system such as server, browser, wallet, CLI and more.
- 📏 **Provable cost with cap.** Each run's cost is counted and known before proving. The budget can be capped before proof and verified afterward.

## Quick start

### 1. Install

```sh
npm install -g @zksandbox/cli
zks --help
zks --version
```

Or build from source (Rust toolchain pinned by `rust-toolchain.toml`):

```sh
(cd engine && cargo build --release -p zks)
export PATH="$PWD/engine/target/release:$PATH"
```

Upgrade with `npm install -g @zksandbox/cli@latest`; remove with `npm uninstall -g @zksandbox/cli`.

The release ships a bundled Linux x64 binary; `zks verify`, `.zks` bundle runs, and the raw engine verbs need only Node.js >= 20. `zks compile` and compiling script runs additionally need Python 3, Rust with `rust-src`, and a C compiler/linker (`clang-20`, or `clang`, plus LLD) — see [`packages/cli/README.md`](packages/cli/README.md) for the exact list. A custom build with your local toolchain is a valid image with its own `image_id`, `vk` and proof bytes; the official reference image (`images/OFFICIAL_IMAGES.md`) uses the exact pinned toolchain in `compiler/toolchain-versions.json`.

### 2. Compile

Start with `echo.js`, a program that returns its input unchanged:

```js
const input = readInput();
__call("output.write", [input]);
```

Compile it to a deterministic `.zks` bundle (the same script and image with the same toolchain produce the same bytes; a different compiler/linker is a valid custom image with its own `image_id`/`vk`/proof):

```sh
zks compile echo.js -o echo.zks
```

### Official image reference

The official `js-v1` image identity is published as a versioned record in
[`images/OFFICIAL_IMAGES.md`](images/OFFICIAL_IMAGES.md) (machine-readable:
[`images/official-images.json`](images/official-images.json)). Current entry:
`js-v1@0.1.1` / tag `image-js-v1-0.1.1`, `image_id`
`4004b3f9…e28a`, with manifest/ELF/vk/artifact hashes and source commit. Compare
the `image_id` printed by `zks compile` or the `receipt.image_id` of a run
against that table: a match identifies the official image. A build with another
local toolchain is a legitimate custom image — compare/verify it with the `vk`
generated with your own bundle. Official reference builds pin the exact
toolchain in `compiler/toolchain-versions.json` (`OFFICIAL_IMAGE_BUILD=1`); see
[`spec/notes/f46-official-image.md`](spec/notes/f46-official-image.md).

Official images can also be managed with the host CLI (`zks image`): `zks image list` shows
the official index (bundled `js-v1` remains the offline default), `zks image add js-v1@0.1.1`
downloads and hash-verifies the release image bundle into `~/.zksandbox/images/`, and
`zks image use js-v1@0.1.1` selects it as the default for subsequent script compiles/proves
(`--image name@release` overrides per run). `zks image info` inspects an entry and
`zks image remove` removes it and clears the selection. No other command needs the network
and custom/local builds are never forced through the registry. See [`docs/cli.md`](docs/cli.md).

### 3. Run

Check the host first — `zks doctor` reports host memory, the effective `[memory]` config (`ram`/`scratch`/`scratch_dir` and source), the effective `[run] timeout` (default `300s`, `0` disables) and source, pool capacity, the `ram` budget partition and `hard resident cap: PASS` status, and live anonymous-mmap counters, the `js-v1` image, and compile tools:

```sh
zks doctor
zks run echo.zks --input "hello world" --out echo.receipt.json
```

`zks run` executes the bundle, generates the proof, verifies it, and derives the canonical v2 receipt. The summary reports `image_id`, `status`, cost (cycles), proof size, `verify: OK`, and the output. The receipt is written to `echo.receipt.json`; omit `--out` to print it instead. A `.js` script can also be passed directly (`zks run echo.js ...`) and compiled on demand.

To run it locally without waiting for a proof, use `zks prerun`: it executes and traces the script and prints the result plus the exact cost in cycles, with no proof, seal, or receipt:

```sh
zks prerun echo.zks --input "hello world"
```

`zks run --max-t <n>` caps the proof cost: after tracing, a run whose cost in cycles exceeds `n` is refused before proving (no proof or receipt).

`zks run` accepts exactly one source (a `.zks` bundle or a `.js` script) and proves/verifies by default; `zks prerun` takes the same source/input options and stops after execution/tracing. Inputs: `--input <text>` (UTF-8), `--input-file <path>` (raw bytes), `--seed-hex <64hex>`. The host memory manager is always part of the host and reads two budgets from an optional `.zksandbox/config.toml` (or `~/.zksandbox/config.toml`) for admission and explicit paging backing: `[memory] ram` (default `1g`; total process resident-memory cap for A=24 CT/batch: peak RSS/VmHWM <= `ram` + 32 MiB documented fixed allowance, OS page cache outside `ram`, no cgroup required) and `scratch` (default `2g`; `0` = pure RAM; disk capacity for explicit paging backing), with `scratch_dir` default `~/.zksandbox/tmp`, plus `[run] timeout` (host wall-clock guard for `run`/`prove`/`prerun`, default `300s`, `"0"` disables; out-of-model `error: host run timed out after <n>s; no proof and no receipt produced`, exit 124, clean scratch; not applied to `zks verify`). Override per run with `--ram`/`--scratch`/`--timeout <duration|0>` or `--config <path>` (`--timeout` > config > 300s), and optionally write a template with `zks init`. Zero config works. `--max-t <n>` caps the deterministic cycle cost accepted for proving; `--timeout` is wall-clock only. The raw engine verbs (`zks keygen`, `zks prove --vk ... --elf ...`, `zks run --elf ...`) remain as a development escape hatch (`zks verify` is the single verify form for either flow). Full reference: [`docs/cli.md`](docs/cli.md).

### 4. Verify

`zks run` already verifies the proof it produces, and anyone can verify a proof independently without re-executing the program. The committed echo example ships its verifying key, public instance, and proof:

```sh
zks verify \
  --vk examples/echo/echo.vk \
  --instance examples/echo/echo.instance \
  --proof examples/echo/echo.proof
```

A valid check reports status `OK` and exit code 0. The public instance binds `(cost, input, output, exit_code)`, and the receipt's `seal` is the hex encoding of the `.proof` file.

### More examples

| Example | What it shows |
|---|---|
| [`echo`](examples/echo) | read input, write it back (this quick start) |
| [`sha256`](examples/sha256) | SHA-256 in the runtime |
| [`json-greeting`](examples/json-greeting) | JSON parse/stringify and records |
| [`seed`](examples/seed) | deterministic seed handling |
| [`credit-transfer`](examples/credit-transfer) | ledger transfer + outbound request |
| [`credit-transfer-batch`](examples/credit-transfer-batch) | larger `T=2^20` batch ledger showcase |

Each folder holds the script, input, verifying key, proof, instance, and receipt where applicable. See [`examples/README.md`](examples/README.md) for results and reproduction commands.

## Performance

Measured on an 8 GB, 4-vCPU Linux x64 machine with the production `js-v1` image (A=24, RV64IM/c6), single-threaded proving. Cost is the public padded trace length in cycles; execute time is `zks prerun` (execute + trace, before proof); proof sizes are from the timed run.

| Example | Result (abridged) | Cost (cycles) | Execute time | Prove time | Verify time | Proof | Receipt JSON | Ledger digest |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| [`echo`](examples/echo) | `hello world` | 8,192 | 0.2 s | 15.0 s | 0.20 s | 247.4 KB | 495.4 KB | 48 B |
| [`sha256`](examples/sha256) | `b9cd27b9… hello world` | 65,536 | 0.25 s | 18.8 s | 0.21 s | 386.3 KB | 773.2 KB | 48 B |
| [`json-greeting`](examples/json-greeting) | `hello John, visit #3` | 65,536 | 0.25 s | 20.4 s | 0.74 s | 387.6 KB | 775.9 KB | 48 B |
| [`seed`](examples/seed) | `000102…1e1f` | 16,384 | 0.15 s | 13.9 s | 0.20 s | 288.3 KB | 577.3 KB | 48 B |
| [`credit-transfer`](examples/credit-transfer) | `[alice 75, bob 65, carol 7]` + outbound request | 262,144 | 0.6 s | 40.5 s | 1.3 s | 473.8 KB | 948.2 KB | 48 B |
| [`credit-transfer-batch`](examples/credit-transfer-batch) | 8 accounts / 8 transfers + batch outbound summary | 1,048,576 | 1.31 s | 141.17 s† | 1.89 s | 569.1 KB | 1,138.9 KB (not committed) | 48 B |

† `credit-transfer-batch` timing from the 12 GiB/12-vCPU WSL host used for F-44
(see [`spec/notes/f44-large-example.md`](spec/notes/f44-large-example.md));
F-48e.5 Option C box numbers are in the table below.

### Full memory vs bounded paging (Option C)

Measured on the 8 GB / 4-vCPU box, single-threaded, fixed seed, with **swap 0 B**,
no cgroup, on develop `de3dcce` binaries (F-48e.5). `in-memory` disables paging
only on the test-policy-switch build; Option C is the plain release binary. The
proof is byte-identical across arms in each row and verifies `OK`; the scratch
directory is empty after each run.

| Transfer case | Mode | Peak RSS | Wall (informational) | Proof |
|---|---|---:|---:|---|
| `credit-transfer` (T=2^18) | in-memory | 1,015.3 MiB | 16.20 s | `0e70358d…fe9985` |
| `credit-transfer` (T=2^18) | Option C `ram=256m` | 178.0 MiB | 32.28 s | `0e70358d…fe9985` |
| `credit-transfer` (T=2^18) | Option C `ram=448m` | 374.2 MiB | 31.27 s | `0e70358d…fe9985` |
| `credit-transfer` (T=2^18) | Option C `ram=512m` | 434.1 MiB | 30.93 s | `0e70358d…fe9985` |
| `credit-transfer-batch` (T=2^20) | in-memory | 1,558.6 MiB | 37.54 s | `6dab3860…38ea` |
| `credit-transfer-batch` (T=2^20) | Option C `ram=256m` | 241.3 MiB | 94.36 s | `6dab3860…38ea` |
| `credit-transfer-batch` (T=2^20) | Option C `ram=448m` | 433.8 MiB | 85.15 s | `6dab3860…38ea` |
| `credit-transfer-batch` (T=2^20) | Option C `ram=512m` | 494.8 MiB | 88.54 s | `6dab3860…38ea` |

For A=24 CT/batch, `[memory] ram` is the total process resident-memory cap:
Option C peak RSS/VmHWM stays ≤ `ram` + 32 MiB documented fixed allowance at all
three points, with no cgroup and no swap. OS page cache for paged I/O is
outside `ram`; `scratch` is disk capacity. The cap is enforced at runtime
(F-48e.6): every tracked allocation is reserved against `ram + 32 MiB` before
allocating and paged cache buffers are charged, actual RSS/VmHWM is sampled
at phase marks and allocation checkpoints, and an over-budget run aborts
with an explicit memory-cap error
naming `ram` and the budget, exits non-zero, and writes no proof/instance/
receipt. On the 8 GB box, the default gc-script proof (T=2^23) still exceeds
the cap at `ram=512m/scratch=10g` and `ram=1g/scratch=10g`; it ends in a clean
refusal (`clean_refusal`, exit 1, RSS 521.2 / 935.1 MiB, explicit memory-cap
error, no proof/instance, scratch empty, gate 4/4 at both settings) — the
accepted outcome, with the default script's RAM requirement left as a separate
owner decision. The gc pressure workload clean-refuses at 2g scratch and its
in-memory reference OOMs at 5g/10g. Wall time and wall ratios are
informational only (no wall-time acceptance limit; optimization deferred to
F-56/F-57). See [`spec/notes/p11-explicit-paging.md`](spec/notes/p11-explicit-paging.md)
and [`tasks/feature/F-48e-tasks.md`](tasks/feature/F-48e-tasks.md). Historical
F-25/F-40 cgroup/mmap reference numbers live in notes only (the legacy path is
retired).

The full canonical v2 receipt JSON carries `seal` as lowercase hex proof bytes, so its file size is about 2× the proof plus ~0.6 KB of fields. For a ledger, store the small part — a receipt digest (48 B SHA-384) or the receipt fields without the seal — and keep the seal in evidence storage (see [`docs/zk-primer.md`](docs/zk-primer.md) §6). Proving is the heavy step; anyone can verify a proof without re-executing the program. Use `zks prerun` (or `zks run --max-t <n>`) to see and cap the cost in cycles before proving. See [`examples/README.md`](examples/README.md) for outputs and reproduction commands.

## Documentation

- [`docs/README.md`](docs/README.md) — guide index
- [`docs/overview.md`](docs/overview.md) — concepts and guarantees
- [`docs/cli.md`](docs/cli.md) — CLI reference
- [`docs/receipts-and-verification.md`](docs/receipts-and-verification.md) — receipt fields and verification rules
- [`docs/javascript-subset.md`](docs/javascript-subset.md) — the supported language subset
- [`spec/zksandbox.md`](spec/zksandbox.md) — normative contract
- [`spec/SOUNDNESS.md`](spec/SOUNDNESS.md) — security claim/status register (not an audit)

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

## Status

**0.3.1 (prepared, not yet cut)** — release preparation on `origin/develop a31e0a9`.
Version linkage `zks` 0.3.1 / `@zksandbox/cli` 0.3.1; see
[`RELEASE_NOTES_0.3.1.md`](RELEASE_NOTES_0.3.1.md) for the prover performance
work (F-56 Twist/virt/onehot, F-57 PCS commit/open, F-58 Spartan slices 1–4) and
the CLI packaging fix. Proofs, receipts, image identities and `verifier.wasm
3e1f19c3…` are unchanged.

**0.3.0 (released 2026-12-31)** — cut at `224c478` on `main`; tag `v0.3.0`;
`@zksandbox/cli@0.3.0` published to npm (Trusted Publishing); GitHub release
`v0.3.0` with the CLI tarball; official image `js-v1@0.1.1` (`image-js-v1-0.1.1`)
released. Version linkage `zks` 0.3.0 / `@zksandbox/cli` 0.3.0; see
[`RELEASE_NOTES_0.3.0.md`](RELEASE_NOTES_0.3.0.md) for the full 0.3.0 changelog
(deterministic GC F-16 family, `zks image` manager F-47, F-52 closure fix, V-02b
lowering golden gate, F-51 doctor minimum-pool WARN, F-48e.6 runtime `[memory] ram`
cap, F-55 sparse Twist, F-53 wall-clock timeout), pre-flight gates, honest residuals
(F-48e.7 OPEN; default gc-script clean-refusal under F-48e.6; P-02 A/T sweep pending),
and the pending owner decision on whether `js-v1-gc` ships as an official image record
(excluded from `images/official-images.json` for now). The official `js-v1`
release label is refreshed to `js-v1@0.1.1` / `image-js-v1-0.1.1` for the current
compiler artifact hash (same `image_id=4004b3f9…`; `images/official_images.py --check`
PASS). Pinned proofs (`f02980aa…`, `0e70358d…fe9985`, `6dab3860…38ea`) and
`verifier.wasm 3e1f19c3…` are unchanged.

**0.2.1** — memory and release-hardening release (patch: image version-label docs + release-workflow token fallback). The CLI (`@zksandbox/cli`), `js-v1` production image (A=24, RV64IM/c6, receipt `v=2`, official record `js-v1@0.1.0`), deterministic verifier wasm, and 102-case conformance corpus are implemented. 0.2 adds the host memory manager (host `[memory] ram`/`scratch` budgets, defaults 1g/2g; A=24 proofs in a few hundred MiB via RAM+disk scratch, proofs byte-identical), prover tenant housekeeping (smaller spill volume/wall), the `credit-transfer-batch` large example (T=2^20 at a 512 MiB cap), reproducible image-build toolchain pinning + two-checkout check, and the versioned official image record/release; F-48e (closed 2026-12-30) makes `[memory] ram` the total process resident-memory cap for A=24 CT/batch via explicit bounded paging; see [`TASKS.md`](TASKS.md) and [`tasks/PLAN.md`](tasks/PLAN.md).

- **Proving is heavy; verification is light.** Receipts and proofs are bounded by the public padded trace length (cost in cycles); measured A=24 production evidence is recorded in `spec/notes/`.
- **Integrity, not confidentiality.** The proof attests what ran and what it produced; inputs are public. Privacy belongs to an application layer.
- **Unaudited proof engine.** The proving code is research code: internally hardened (F-49, 2026-12-24) but **not independently audited**. Production reliance waits for the audit gate (`spec/zksandbox.md` §8); lineage/attribution is recorded in [`engine/PROVENANCE.md`](engine/PROVENANCE.md). The explicit claim/status register — what is `tested`, `measured`, `assumed`, `trusted` or `open` — is [`spec/SOUNDNESS.md`](spec/SOUNDNESS.md).
- **CI** workflows cover the compiler/verifier, V-01/V-05 release gates, and vector gates.
- **Roadmap.** **0.3.0 feature scope DONE 2026-12-24:** guest deterministic GC (F-16, AOT script-heap bridge + real gc image; pressure-vector gc proof verified on 8 GB box; default-script proof at 512m/10g now clean-refuses with the explicit memory-cap error under F-48e.6, no proof) and `zks image` manager + official image index (F-47). F-49 internal backend hardening **DONE 2026-12-24** (not an audit); **F-52 real-image closure bug DONE 2026-12-25 (V-05 gate now 11/11); P-12 sparse Twist probe GO 2026-12-26; F-48e .1–.6 DONE 2026-12-30; F-55 sparse Twist production migration DONE 2026-12-30 (density-guarded `a>=24` sparse address rounds, bounded paged/dense fallback, sparse `M_0` seeding, test-only A/B under `test-policy-switch`, 768 MiB `hist`/`vtab` tables removed from sparse default, F-48e hard cap unchanged, proof hashes byte-identical)** (explicit bounded paging; `[memory] ram` is the total process resident-memory cap for A=24 CT/batch: peak RSS/VmHWM ≤ `ram` + 32 MiB fixed allowance, OS page cache outside `ram`, `scratch` is disk capacity, no cgroup required; 8 GB box A/B proofs byte-identical + verify OK; runtime enforcement stops an over-budget run with an explicit memory-cap error, non-zero exit and no proof; acceptance = memory cap + proof identity only, wall time informational, optimization deferred to F-56/F-57); **F-53 optional host wall-clock timeout DONE 2026-12-30 (`[run] timeout`, default 300s, `--timeout` on run/prove/prerun, exit 124 out-of-model failure with no proof/receipt, verify unaffected, proof hashes unchanged; F-48e.7 remains OPEN separately)**; **0.3.0 release cut (F-54) DONE 2026-12-31** (`main` `224c478`, tag `v0.3.0`, `@zksandbox/cli@0.3.0` on npm, GitHub release, official image `js-v1@0.1.1`); **next:** F-49d single-fault vectors + F-49e `SOUNDNESS.md` claims register, before F-50. F-56 (prover speed follow-ups: CPU parallelism, 128-bit field math, Shout/Spartan/witness profiling) and F-57 (dedicated PCS/Ligerito commit/open performance; working note `spec/notes/prover-speed-levers-2026-12-26.md`) are queued as backlog after F-55/cut. 0.4.0: WASM source image (F-41). On hold / later: independent audit (F-50), Windows native (F-42), GPU prover acceleration (F-43), Rust image, private mode (F-36); F-13 parked. F-05b done (F-45/F-46).

## References

- **Magnetar paper** — Srinath Setty, *Magnetar: High-speed post-quantum RV64 zkVM from standard hashes*, [IACR ePrint 2026/2423](https://eprint.iacr.org/2026/2423).
- **[open-magnetar](https://github.com/Lulzx/open-magnetar)** — independent open-source implementation of Magnetar; zksandbox's engine is a vendored fork (see [`engine/PROVENANCE.md`](engine/PROVENANCE.md)).
- **[zkDTVM](https://github.com/AntChainOpenLabs/zkDTVM)** — RISC-V zkVM for real-time proving on a single consumer GPU.

## License

MIT — see [`LICENSE`](LICENSE).
