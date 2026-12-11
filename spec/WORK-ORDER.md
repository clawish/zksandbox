# zksandbox — WORK ORDER

> **For the builder.** This is the PRD: what to build, what to hand in, how it gets accepted.
> The law you must satisfy: [`zksandbox.md`](./zksandbox.md) (module contract) + [`language/js.md`](./language/js.md) (first language).
> Specs are the contract. You do not edit spec files — you satisfy them.

## 1. What you are building

A standalone provable execution module, two paths:

```
COMPILE PATH (publisher-side, deterministic):
  script bytes ──> [1] bundle ──> [2] subset check ──> [3] WASM emit ──> [4] wasm→RV32IM ──> artifact ELF
  each stage deterministic; stage-2 rejects cite rule IDs (language/js.md §3)

RUN PATH (any host):
  {artifact ELF, input bytes, gas_limit, memory_limit, host_functions?}
  ──> proof backend (zkDTVM first) ──>
  {output_hash, output_bytes, gas_used, seal, status}   ← the receipt (zksandbox.md §3.2)

VERIFY PATH (anyone):
  receipt ──> seal validates against image key + hashes match ──> accept/reject (ms, no re-execution)
```

## 2. Features (build in this order; each exits green before next opens)

| ID | Feature | Acceptance |
|---|---|---|
| F-01 | Subset validator (stage 2) | all reject-vectors in `vectors/reject/` fail compile citing exact rule IDs JS-B1…B10; clean corpus passes |
| F-02 | Bundle stage (stage 1) | deterministic: same script → bit-identical bundle bytes, two machines |
| F-03 | WASM emission (stage 3) | canonical WASM; byte-identical across runs; maps 1:1 to pipeline grammar |
| F-04 | wasm→RV32IM bridge (stage 4) | bridge ELF behaves identically to WASM on reference interpreter — differential test green in CI |
| F-05 | zkDTVM backend integration | one compiled artifact runs in zkDTVM guest; seal produced on CPU; verified by zkDTVM CLI verifier AND our wasm verifier |
| F-06 | Receipt assembly | receipt matches zksandbox.md §3.2 shape exactly; hashes canonical (SHA-256) |
| F-07 | Vector runner | runs all six classes in `vectors/`; one command; exit code = pass/fail; runs standalone AND in CI |
| F-08 | Verify wasm | `verifier/` wasm verifies a seal in browser + node without prover code |

## 3. File structure (you create these; never move spec files)

```
compiler/
  crates/zkvm-subset/     # F-01: reject engine (rule table; AST walk)
  crates/zkvm-bridge/     # F-04: wasm→RV32IM mapping table as data + emitter
  crates/zkvm-receipt/    # F-06: receipt canonical assembly
  crates/zkvm-cli/        # CLI: `zksandbox check|compile|run|verify` (you create this crate)
guests/                   # F-05: zkDTVM guest image build recipe + pinned image ID
verifier/                 # F-08: wasm verifier build
vectors/                  # F-07: cases per vectors/README.md contract
```

**Fixed by spec (do not touch):** `spec/**`, `vectors/README.md` (harness contract), `rust-toolchain.toml`, CI files (extend only).

## 4. Test cases (the determinism gate)

Enumerated in `vectors/README.md` + `language/js.md` §5. Minimum set to hand in:

- **float-edge** ≥ 20 cases: `0.1+0.2`, `-0`, `2**53±1`, denormals, NaN/Infinity canonical forms, shortest-roundtrip printing extremes
- **string** ≥ 15: UTF-8 boundaries, surrogate pairs, canonical JSON key order, byte-length law
- **control/closure** ≥ 15: closures over loop vars, try/finally order, rest/spread bounds
- **hostcall** ≥ 8: `crypto.sha256` passthrough, outbound request emission order
- **reject** = exactly one per rule JS-B1…B10 (10 cases), each proving the cited reject fires
- **determinism** ≥ 10: same input → same output hash across quickjs oracle / compiled artifact / repeated runs

Every case: `case.json` { name, rule?, script, input, expected_output_hash } + `script.js` — hash is the truth (vectors/README.md).

## 5. Deliverables (what you hand in)

1. Working CLI: `zksandbox check script.js` → pass | `REJECT JS-Bn: <reason>`; `zksandbox compile script.js` → artifact ELF + artifact_hash; `zksandbox run artifact --input` → receipt JSON; `zksandbox verify receipt` → accept/reject
2. Guest image + pinned image ID + build recipe (F-05)
3. Full vector suite (§4) green via one command
4. `verifier/` wasm build (F-08)
5. CI green: `cargo build && cargo test && cargo clippy -D warnings` + vector runner
6. **docs/** (user-facing, separate from specs): quickstart for each CLI verb

## 6. Acceptance (how this gets verified)

The verifier runs exactly these commands on a clean clone:

```bash
cargo build --locked && cargo test --locked && cargo clippy -- -D warnings   # in compiler/
zksandbox vectors run                          # all six classes green
zksandbox check vectors/reject/JS-B1/script.js # expect: REJECT JS-B1
zksandbox compile examples/hello.js            # expect: artifact + hash, two-run byte-identity
zksandbox run <artifact> --input examples/input.json   # expect: receipt with seal
zksandbox verify <receipt>                     # expect: accept
```

Acceptance = all commands exit green on the first try after your final push. Partial passes return the work order with the failing feature ID.
