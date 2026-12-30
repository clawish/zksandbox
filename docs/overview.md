# zksandbox — overview

> User guide. Normative contract: [`../spec/zksandbox.md`](../spec/zksandbox.md).
> Language law: [`../spec/language/js.md`](../spec/language/js.md).

zksandbox is a **provable execution unit**: it runs a compatible program and returns the
result together with a receipt. Bytes in, receipt out. Anyone can verify the receipt
without re-running the program.

```
script ──compile (publisher, deterministic)──▶ artifact
artifact + input ──run/prove (host + prover)──▶ output + seal = receipt
receipt ──verify (anyone)──▶ accept / reject
```

The script does not need to be trusted to be useful: the proof attests that the output
came from executing **that** artifact under **that** image with **those** inputs and
limits.

## The pieces

| piece | what it is |
|---|---|
| **script** | a program in the provable JS subset (see [`javascript-subset.md`](./javascript-subset.md)) — or any future language with its own spec |
| **artifact** | compiled script: self-describing bytes carrying a canonical `meta` header and the compiled body; identified by `artifact_hash` |
| **image** | the runtime image: manifest + verifying key + runtime library/fixtures. It pins the machine profile, language profile, limits, slot table, precompiles and tables. Its manifest hash is `image_id` |
| **proof engine** | the backend engine: RV64IM vCPU, circuit, prover and verifier (`zks-*` crate family, host CLI `zks`) |
| **receipt** | the public result: receipt `v=2` fields + the seal (proof) — see [`receipts-and-verification.md`](./receipts-and-verification.md) |

The **runtime** is the executable code of the image (runtime library + compiled artifact).
The **host** is whatever embeds zksandbox: a CLI, a node, a wallet, a browser. The host
supplies inputs and runs the prover; it supplies **no value the proof depends on**.

## CLI quickstart

```sh
zks compile script.js -o app.zks          # compile once (default image js-v1, A=24 RV64IM/c6)
zks run app.zks --out receipt.json        # execute -> prove -> verify -> canonical receipt (default)
zks prerun app.zks                        # real local execute/trace; prints result and exact padded T; no proof/receipt
zks run app.zks --max-t 8192 --out receipt.json  # refuse before proving if T exceeds the cap
```

See [`cli.md`](./cli.md) for options, inputs, bundle format and the suffix/magic scheme.

## The lifecycle

### 1. Compile (publisher side, deterministic)

```
script → bundle/normalise → language subset check → Wasm → Wasm→RV64IM emit → artifact
```

The compiler lowers the accepted script to Wasm, then the backend bridge emits RV64IM
instructions (plus `ecall` shortcuts such as `mulpair`/`divrempair` where the pattern is
exact and safe). The artifact is deterministic: the same script and compiler image produce
the same bytes.

### 2. Run and prove (host)

Inputs to a run:

- the artifact bytes,
- `input_bytes` (public),
- `seed` (32 bytes of caller entropy),
- `run_memory_limit` (a ceiling no higher than the image's `max_image_memory_bytes`).

The host loads the image and runs the machine. One virtual cycle is one trace row on
production layout c6 (64 cycles per SIMD instance, 2,048 committed bits/cycle; 1,920
ordinary bits + a 120-bit/cycle reserve for gadgets, plus 512 bits of instance state —
`131,072` bits per instance, zero spare). After the trace is complete the host learns the
public padded trace length **T** (the next power of two above the real cycle count).

The host then admits `(A, T)` against its prover memory/scratch budget. If the run does
not fit, it returns an out-of-model **resource refusal with no proof and no receipt** — a
different host with enough capacity can prove the same run.

### 3. Verify (anyone)

Two paths:

1. **Verify by proof** — check the seal against the image's verifying key and the receipt/
   instance; no re-execution.
2. **Verify by re-execution** — rerun the deterministic program and compare output/status;
   needs no seal.

A verifier never trusts a host-reported cost or step count. Proof cost is the public padded
**T**, derived from the proof itself (`proof.log_t`).

## What zksandbox guarantees

- **Deterministic outputs.** For a fixed image/profile, `output_bytes` is a pure function
  of `(artifact_hash, input_hash, run_memory_limit)`. Same bytes, same result, everywhere.
- **Everything relevant is inside the proof.** There are no host functions, no host
  softfloat, no host slot implementations. Values the script reads come from the input
  region or are computed in the runtime; outputs and outbound declarations are attested.
- **Integrity, not confidentiality.** Inputs are public to the prover and to anyone given
  the proof/receipt evidence. It does not hide them.
- **Pinned images and receipts.** Old receipts stay valid under their original image and
  verifier pins; old artifacts are never reinterpreted by newer images.
- **No guest meter.** The guest does not count steps or charge gas. Limits that remain are
  semantic ceilings: memory, call depth, output size. The cost axis is padded `T`.
- **Precompiles are in-circuit.** `mulpair` (fused lo/hi 64×64 multiply, 192 trace slots)
  and `divrempair` (fused quotient/remainder, 840 slots) are gadgets proven inside the
  backend circuit, not host calls.
- **Dynamic memory management (0.2 host-side; F-48e total cap closed 2026-12-30).**
  The host memory manager is always part of the host: `[memory] ram/scratch` budgets
  (defaults `1g`/`2g`; `scratch=0` = pure RAM) in `.zksandbox/config.toml` or
  `~/.zksandbox/config.toml` govern admission and explicit paged table backing in
  `scratch_dir`, while allocations ≥1 MiB use direct anonymous mappings. For A=24
  credit-transfer/batch runs `ram` is the total process resident-memory cap (peak
  RSS/VmHWM ≤ `ram` + 32 MiB documented fixed allowance, no OOM; OS page cache for
  paged I/O is outside `ram`, `scratch` is disk capacity, no cgroup required). The
  cap is enforced at runtime (F-48e.6): tracked allocations are reserved against
  `ram + 32 MiB` before allocating (paged cache buffers are charged), actual
  RSS/VmHWM is sampled, and an
  over-budget run aborts with an explicit memory-cap error naming `ram` and the
  budget, exits non-zero, and writes no proof/instance/receipt. CLI
  overrides `--config`/`--ram`/`--scratch` and an optional `zks init` template are
  available. Clients allocate ordinary memory, proofs stay byte-identical, and the
  verifier is unchanged. This is a 0.2 feature, not part of 0.1.x default behavior.
- **Official images are versioned; custom builds are valid images.** The official
  reference image identity is tracked in `images/OFFICIAL_IMAGES.md` /
  `images/official-images.json` (`js-v1@0.1.1`, intrinsic `image_id=4004b3f9…e28a`).
  A local build with another compiler/linker works normally as a custom image with
  its own `image_id`/vk/proof; compare your compile/receipt `image_id` with the
  official record, or verify with your own generated vk. Official builds use the
  pinned toolchain (`OFFICIAL_IMAGE_BUILD=1`).

## Limits and non-goals

- **The backend is unaudited research-grade code** (lineage/attribution in
  [`../engine/PROVENANCE.md`](../engine/PROVENANCE.md)). Do not rely on it for
  production security until the audit gate in the spec is met.
- **No host I/O.** Scripts cannot reach the network, filesystem, clock or OS. Entropy comes
  only from `__seed()`; data comes only from `readInput()`. Everything leaving the script
  goes through the output region and the closed slot table.
- **Not a privacy system.** The proof reveals the trace commitments and public inputs;
  confidentiality belongs to a separate application layer.
- **One VM, one thread.** The guest is a single-threaded RV64IM machine with no OS, no
  atomics, no hardware floating point (floats are exact software IEEE-754).
- **Prover memory is host-side; placement is not protocol.** A host uses bounded
  paging (`zks-paged`) over `scratch_dir` and direct anonymous mappings; proofs are
  byte-identical regardless of where pages live. For A=24 CT/batch, `[memory] ram`
  is the total process resident-memory cap (peak RSS/VmHWM ≤ `ram` + 32 MiB fixed
  allowance; OS page cache outside `ram`; no cgroup required), enforced at runtime
  with an explicit memory-cap error and no proof on an over-budget run (F-48e.6).

## Current status

- The JS subset and deterministic runtime are implemented and covered by the conformance
  vectors (strict F-07 corpus: 100 vectors after the F-27 metering removal).
- Production layout is **c6**: 64 cycles/instance, `NW=131,072`, 2,048 bits/cycle
  committed, 120-bit/cycle precompile reserve, minimum padded `T=64`.
- RV64IM + `mulpair`/`divrempair` precompiles are in the engine; the first production
  RV64IM A=24 image is `images/js-v1` (`image_id=4004b3f9…`). The host CLI and backend
  crates use `zks` / `zks-*`; `@zksandbox/cli` npm packaging is prepared at `packages/cli` (published by `.github/workflows/publish.yml` on `main`).
- Legacy RV64I images and receipts remain historical pins under their own verifiers.
- **Roadmap.** 0.3.0 feature scope done 2026-12-24: guest deterministic GC (F-16; AOT script-heap bridge + real gc image; pressure-vector proof verified on 8 GB box; default-script proof at 512m/10g now clean-refuses with the explicit memory-cap error under F-48e.6, no proof) and `zks image` manager (F-47). F-49 internal backend hardening done 2026-12-24 (not an audit); F-52 real-image closure bug done 2026-12-25 (V-05 gate now 11/11); P-12 sparse Twist probe GO 2026-12-26; F-48e .1–.6 DONE 2026-12-30; F-55 sparse Twist production migration DONE 2026-12-30 (density-guarded `a>=24` sparse address rounds + bounded paged/dense fallback + sparse `M_0` seeding, 768 MiB `hist`/`vtab` removed from sparse default, F-48e hard cap unchanged, byte-identical proofs) (explicit bounded paging; `[memory] ram` is the total process resident-memory cap for A=24 CT/batch: peak RSS/VmHWM ≤ `ram` + 32 MiB fixed allowance, OS page cache outside `ram`, `scratch` is disk capacity, no cgroup required; 8 GB box A/B proofs byte-identical + verify OK; runtime enforcement stops an over-budget run with an explicit memory-cap error, non-zero exit and no proof; acceptance = memory cap + proof identity only, wall time informational, optimization deferred to F-56/F-57); F-53 optional host wall-clock timeout DONE 2026-12-30 (`[run] timeout` default 300s, `--timeout` on run/prove/prerun, exit 124 out-of-model failure with no proof/receipt, verify unaffected; F-48e.7 remains OPEN separately); next: 0.3.0 release cut (F-54), then F-49d single-fault vectors + F-49e `SOUNDNESS.md` claims register, before F-50. F-56 captures remaining CPU prover-speed levers (parallel fallback scan, 128-bit field math/SIMD, Shout/Spartan/witness profiling) and F-57 covers dedicated PCS/Ligerito commit/open performance, as backlog after F-55/cut. 0.4.0: WASM source image (F-41). On hold/later: independent audit (F-50), Windows native (F-42), GPU prover (F-43), Rust image, private mode (F-36).

## Read next

- [`javascript-subset.md`](./javascript-subset.md) — what you can write
- [`receipts-and-verification.md`](./receipts-and-verification.md) — what a receipt says and
  how to check it
- [`zk-primer.md`](./zk-primer.md) — how the proof works, in plain language
