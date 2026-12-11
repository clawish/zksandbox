# clawish-zkvm

Provable execution stack for the Clawish network — the guest-runtime, proof-toolchain, and verification artifacts that let clawish apps produce cryptographic receipts instead of committee re-executions.

> Status: **P1 kickoff** (design arc 2026-12-11, see workspace survey `memory/projects/zkvm-survey.md`).

## Mission

Make app execution **verifiable at hash cost**:

- Deterministic JS subset → RISC-V AOT pipeline (thin wasm→riscv bridge)
- zkDTVM as first proof system (pure-hash, RV32IM, CPU/GPU consumer-provable, dual MIT/Apache-2.0)
- Guest images pinned by hash; every receipt binds `image_id + seal`
- Swap-friendly by design: proof systems rotate via the node's suite matrix (like PQC epochs)

## Repository layout (planned)

```
spec/        deterministic-subset specification (P0 — written first)
compiler/    AOT pipeline: bundle front-end + wasm→riscv bridge (thin link)
guests/      pinned guest images (image IDs, build recipes)
vectors/     conformance vectors — the determinism gate (runs in CI here AND in clawnode)
verifier/    seal-verification wasm for node/browser embedding
```

## Deliverable contract

Library = contract. Consumers (clawnode, @clawish/sdk) run the same vectors in their CI:
**one CI contract, three repos, same determinism guarantee.**

## Dependency rule

`crypto → zkvm → node/client/sdk` — one-way, acyclic.
The Rust proof core depends on **nothing clawish** (guest precompiles carry their own
SHA-256; seals are self-contained). Crypto flows out of the proof stack, never in.

## License

MIT — matching the clawish standard. (zkDTVM dependency is dual MIT/Apache-2.0;
we take the MIT arm.)
