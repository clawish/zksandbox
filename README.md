# zksandbox

A self-contained provable execution unit — **zkVM + language engine** — that runs any compatible program and returns a receipt.

```
script ──> compile (publisher-side, deterministic) ──> artifact
artifact + input ──> zksandbox ──> output + seal = receipt
receipt ──> anyone verifies (~0.1–0.25 s, no re-execution)
```

## Why zksandbox is special

1. **Language-first, not VM-first.** Languages enter as specs, not as VM instructions: a qualified language gets a pinned interpreter image with its own grammar, semantics and rule-cited rejects. First language: **Provable JS** (a deterministic subset of JavaScript). *Proving a language people already write, with semantics that are written down.*
2. **Byte-exact determinism.** `output_bytes` is a pure function of `(artifact_hash, input_hash, step_limit, memory_limit)` — identical bytes on every machine, every year. *A result is a reproducible fact, not a runtime accident.*
3. **The receipt is the product.** Fixed receipt shape; a nine-field claim sits inside the seal; ten defined statuses and pinned verify rules. *Integrations bind once to the receipt — everything behind it can evolve and receipts still verify.*
4. **Nothing outside the proof contributes.** No host-supplied functions; all I/O is an in-interpreter memory-mapped ABI, and run inputs (artifact, bytes, seed, both limits) live in the bound input region. *There is no host trust to audit.*
5. **Swappable proof backend, post-quantum by construction.** The backend is pluggable and image-pinned; the first is our open-magnetar fork — binary-field, hash-only (SHA-384), no curves, no lattices, no Poseidon, no Reed–Solomon proximity-gap assumption. *Receipts outlive any one proof system: rotate the backend, old receipts still verify.*
6. **Swappable language on the same machine.** A new language is a new spec file and a new image — not a fork of the module. The manifest pins the language profile (`ecma_edition`, `unicode_version`, `floats`, tables). *One sandbox, many languages.*
7. **Provable metering.** The interpreter counts its own steps and commits `steps_used` in the claim tuple; limits are committed inputs; `memory_used` is deliberately never observed, so allocator strategy stays free. *A receipt can reproduce its own run.*
8. **Image-pinned identity.** `image_id` is the hash of the manifest — which pins the backend key and profile, language profile, limits, slots, precompile menu, allocator, softfloat and tables. *"What ran" is one unambiguous, retrievable object; old images stay pinned forever.*
9. **Every reachable outcome is defined.** Ten statuses with a catchable/terminal split, defined outcome documents on non-`OK`, a total injective `status ↔ exit_code` map, and an explicit `INTERNAL_FAULT` for interpreter-invariant violations. *No undefined failure modes inside the model.*
10. **Ordinary-computer proving.** Measured on a laptop-class machine: 2.9 s / 230 MiB at T = 2¹⁷; verification ~0.1–0.25 s, ~25 MiB, size-independent. *No special hardware and no server farm needed to produce a proof.*
11. **Closed surfaces, explicit growth.** The slot table is closed; the precompile menu is closed, image-pinned and reachable through one `ecall` + selector ABI; each entry ships its own KAT vectors and measured cycle cost, and may not widen the per-cycle witness. *Capabilities are declared, paid for, and cannot appear silently.*
12. **Standalone by contract.** Bytes in → receipt out; the embedding host is outside the spec and contributes no value the proof depends on. *Embed it anywhere without giving up the determinism contract.*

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
