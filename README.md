# zksandbox

A self-contained provable execution unit — **zkVM + language engine** — that runs any compatible program and returns a receipt.

```
script ──> compile (publisher-side, deterministic) ──> artifact
artifact + input ──> zksandbox (proof backend) ──> output + seal = receipt
receipt ──> anyone verifies (milliseconds, no re-execution)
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
