# zksandbox

A self-contained provable execution unit — **zkVM + language engine** — that runs any compatible program and returns a receipt.

```
script ──> compile (publisher-side, deterministic) ──> artifact
artifact + input ──> zksandbox (proof backend) ──> output + seal = receipt
receipt ──> anyone verifies (~0.1–0.25 s, no re-execution)
```

- **Standalone package**: bytes in → receipt out; any host can embed it.
- **Proof backend is pluggable**: the first is the module's own fork of open-magnetar (RV64I strict, no M). The module does not care which backend proves — receipts bind to interpreter image IDs, not to vendors. **No host-supplied functions**: every value the result depends on comes from inside the proof.
- **Language engine**: programs are defined by language specs (`spec/language/`); first language = provable JS.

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

The build work order lives at [`spec/WORK-ORDER.md`](spec/WORK-ORDER.md) — features, test cases, deliverables, acceptance commands. Specs are the contract; implementations are replaceable.

## License

MIT. (open-magnetar lineage is dual MIT/Apache-2.0; we take the MIT arm.)

## Measured reality (v0, honest limits)

- **Proving is heavy.** Measured on the fork: T = 2¹⁷ → 2.9 s / 230 MiB; T = 2²¹ → 44 s / 3.3 GiB; T = 2²² → 95 s / 6.4 GiB. Verification is light: ~0.1–0.25 s, ~25 MiB, size-independent.
- **Receipts are big.** Seal ≈86 KB at T = 2^8, ≈400–605 KB at T = 2^17–2^22, plus a 2.8 KB `vk` and the artifact. This is not an L1/wallet-sized object; the verifier path is in-process wasm.
- **Integrity, not confidentiality.** The proof attests to what ran and what it produced; the backend has no private input, so inputs are public. Privacy, if wanted, belongs to an application layer.
- **Unaudited backend.** The proof backend is a module fork of open-magnetar — research code, in hardening, not yet audited. No production reliance before the audit gate (`spec/zksandbox.md` §8).
- **Status.** Spec-first: the contract is written and reviewed; the builder implementation starts at F-00 (see `TASKS.md`). CI is a placeholder until product code lands.
