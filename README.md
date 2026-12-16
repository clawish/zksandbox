# zksandbox

A self-contained provable execution unit — **zkVM + language engine** — that runs any compatible program and returns a receipt.

```
script ──> compile (publisher-side, deterministic) ──> artifact
artifact + input ──> zksandbox ──> output + seal = receipt
receipt ──> anyone verifies (~0.1–0.25 s, no re-execution)
```

## Feature highlights

1. **Language-based zkVM.** Runs *provable languages*: each language has a formal specification and a pinned interpreter image, and programs compile into its artifacts. The first language is **Provable JS** — a deterministic subset of JavaScript.
2. **Post-quantum security.** The proof stack is built from hashes and binary-field arithmetic only: no elliptic curves, no lattices, no Poseidon, and no Reed–Solomon proximity-gap conjecture. Every commitment uses SHA-384, targeting 120-bit security.
3. **Byte-exact determinism.** The same artifact, input, seed and limits produce identical output bytes on any machine, any year — the outcome is a pure function of the inputs, so anyone can recompute and compare it.
4. **Proves on ordinary computers.** Measured 2.9 s / 230 MiB to prove at T = 2¹⁷ on laptop-class hardware; verification takes ~0.1–0.25 s and ~25 MiB. No special hardware or server farm required.
5. **Swappable proof backend.** The proof backend is pluggable and pinned per image. Rotate to a better or audited backend later — old receipts keep verifying under their original image.
6. **Swappable languages.** A new language is a new spec plus a new image, not a fork of the sandbox; the manifest pins its profile (ECMAScript edition, Unicode version, float policy, tables).
7. **Standalone, no host trust.** Bytes in → receipt out; the embedding host sits outside the spec. No host functions, all I/O inside the interpreter, and run inputs (artifact, input bytes, seed, limits) in the bound input region.
8. **Provable step metering.** The interpreter counts its own steps and commits `steps_used` in the claim tuple; both limits are committed inputs; `memory_used` is never observed, so allocator strategy stays free.
9. **Every reachable outcome is defined.** Ten statuses with a catchable/terminal split, outcome documents on non-`OK`, a total injective `status ↔ exit_code` map, and `INTERNAL_FAULT` for interpreter-invariant violations.
10. **Pinned interpreter images.** `image_id` is the manifest hash, pinning backend key and profile, language profile, limits, slots, precompile menu, allocator, softfloat and tables — "what ran" is one unambiguous, retrievable object.
11. **Closed surfaces, explicit growth.** A fixed slot table and a closed, image-pinned precompile menu reached through one `ecall` + selector ABI; each entry ships its own KAT vectors and measured cycle cost and may not widen the per-cycle witness.
12. **Standard receipt format.** One fixed receipt shape with a nine-field claim inside the seal, ten defined statuses and pinned verify rules — consumers integrate once, and the implementation can evolve behind it.
13. **Two verification paths.** Verify by checking the seal (no re-execution, ~0.1–0.25 s), or verify by re-executing and comparing `output_hash`, `status` and `steps_used` — the determinism law makes the outcome reproducible either way.

## Status

Spec-first: the contract is written and reviewed; the builder implementation starts at F-00 (see `TASKS.md`). The contract itself is ~94 KB across `spec/`; product code is not written yet.

- **Proving is heavy; verification is light.** Measured at T = 2¹⁷ → 2.9 s / 230 MiB, T = 2²¹ → 44 s / 3.3 GiB, T = 2²² → 95 s / 6.4 GiB. Receipts are ≈86 KB at T = 2⁸ and ≈400–605 KB at T = 2¹⁷–2²², plus a 2.8 KB `vk` and the artifact.
- **Integrity, not confidentiality.** The proof attests what ran and what it produced; inputs are public. Privacy belongs to an application layer.
- **Unaudited backend.** The proof backend is a module fork of open-magnetar — research code, in hardening, not yet audited. Production reliance waits for the audit gate (`spec/zksandbox.md` §8).
- **CI** is a placeholder until product code lands.

## Layout

| Path | What |
|---|---|
| `spec/` | normative specs (PRD-form for the builder; law for the verifier) |
| `spec/language/` | language definitions — a language enters only via a spec here |
| `compiler/` | Rust workspace: subset validator, wasm→RV64I bridge, receipt assembly |
| `images/` | pinned interpreter images (image IDs, build recipes) — product |
| `probes/` | non-product instruments: F-VS micro-guest, differential-test guests, NOTES.md |
| `vectors/` | conformance vectors — the determinism gate |
| `verifier/` | seal-verification wasm for node/browser embedding |
| `docs/` | user-facing docs (quickstarts, spikes) — separate from specs |

## Work order

The build work order lives at [`spec/WORK-ORDER.md`](spec/WORK-ORDER.md) — features, test cases, deliverables, acceptance commands. `TASKS.md` is the tickable running view. Specs are the contract; implementations are replaceable.

## License

MIT. (open-magnetar lineage is dual MIT/Apache-2.0; we take the MIT arm.)
