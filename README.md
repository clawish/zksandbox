# zksandbox

A self-contained provable execution unit — **zkVM + language engine** — that runs any compatible program and returns a receipt.

```
script ──> compile (publisher-side, deterministic) ──> artifact
artifact + input ──> zksandbox (proof backend) ──> output + seal = receipt
receipt ──> anyone verifies (milliseconds, no re-execution)
```

- **Standalone package**: bytes in → receipt out; any host can embed it.
- **Proof backends are pluggable**: first backend = zkDTVM (pure-hash, RV32IM, CPU/GPU-provable). The module does not care which backend proves — receipts bind to guest image IDs, not to vendors.
- **Language engine**: programs are defined by language specs (`spec/language/`); first language = provable JS.

## Layout

| Path | What |
|---|---|
| `spec/` | normative specs (PRD-form for the builder; law for the verifier) |
| `spec/language/` | language definitions — a language enters only via a spec here |
| `compiler/` | Rust workspace: subset validator, wasm→riscv bridge, receipt assembly |
| `guests/` | pinned guest images (image IDs, build recipes) |
| `vectors/` | conformance vectors — the determinism gate |
| `verifier/` | seal-verification wasm for node/browser embedding |
| `docs/` | user-facing docs (quickstarts, spikes) — separate from specs |

## Work order

The build work order lives at [`spec/WORK-ORDER.md`](spec/WORK-ORDER.md) — features, test cases, deliverables, acceptance commands. Specs are the contract; implementations are replaceable.

## License

MIT. (zkDTVM dependency dual MIT/Apache-2.0; we take the MIT arm.)
