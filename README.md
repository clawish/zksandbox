# zksandbox

A self-contained provable execution unit — **zkVM + language engine** — that runs any compatible program and returns a receipt.

```
script ──> compile (publisher-side, deterministic) ──> artifact
artifact + input ──> zksandbox ──> output + seal = receipt
receipt ──> anyone verifies (~0.1–0.25 s, no re-execution)
```

## Feature highlights

1. **Language-based zkVM.** Runs *provable languages*: each language has a formal spec and a pinned interpreter image, and programs are compiled into its artifacts. First language: **Provable JS** — a deterministic subset of JavaScript.
2. **Byte-exact determinism.** The same artifact, input, seed and limits produce identical output bytes on every machine, every year — the outcome is a pure function of the inputs, not a runtime accident.
3. **The receipt is the product.** The receipt has a fixed shape, a nine-field claim inside the seal, ten defined statuses and pinned verify rules — integrations bind to the receipt while the implementation evolves behind it.
4. **Nothing outside the proof contributes.** No host-supplied functions; all I/O runs inside the interpreter, and the run inputs (artifact, input bytes, seed, both limits) sit in the bound input region — there is no host trust to audit.
5. **Swappable proof backend, post-quantum.** The backend is pluggable and pinned per image; the first is our open-magnetar fork — binary-field, hash-only (SHA-384), no curves, no lattices, no Poseidon, no Reed–Solomon proximity-gap assumption. Rotate the backend and old receipts still verify.
6. **Swappable language on the same machine.** A new language is a new spec plus a new image, not a fork of the sandbox; the manifest pins its profile (ECMAScript edition, Unicode version, float policy, tables).
7. **Provable metering.** The interpreter counts its own steps and commits `steps_used` in the claim tuple; the limits are committed inputs; `memory_used` is never observed, so allocator strategy stays free.
8. **Image-pinned identity.** `image_id` is the manifest hash, pinning backend key and profile, language profile, limits, slots, precompile menu, allocator, softfloat and tables — "what ran" is one unambiguous, retrievable object.
9. **Every reachable outcome is defined.** Ten statuses with a catchable/terminal split, outcome documents on non-`OK`, a total injective `status ↔ exit_code` map, and `INTERNAL_FAULT` for interpreter-invariant violations — no undefined failure mode inside the model.
10. **Runs on ordinary computers.** Measured 2.9 s / 230 MiB to prove at T = 2¹⁷; verification ~0.1–0.25 s and ~25 MiB, size-independent — no special hardware needed.
11. **Closed surfaces, explicit growth.** A fixed slot table and a closed, image-pinned precompile menu reached through one `ecall` + selector ABI; each entry ships with its own KAT vectors and measured cycle cost and may not widen the per-cycle witness.
12. **Standalone by contract.** Bytes in → receipt out; the embedding host sits outside the spec and contributes no value the proof depends on.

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
