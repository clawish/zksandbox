# spec/notes/ — non-normative technical notes

Developer/reference material that supports the contract but is **not** the
contract: design notes, decisions (ADRs), measurements, and test evidence.

Normative law lives one level up in [`../zksandbox.md`](../zksandbox.md) and
[`../language/js.md`](../language/js.md). If a note and a spec disagree, the
spec wins.

| Item | What |
|---|---|
| [`adr/`](./adr/) | architecture decision records (pinned parser, bundler, etc.) |
| [`mul64-design.md`](./mul64-design.md) | `mul64`/`divrem64` precompile design note (F-04p) |
| [`p06-c6-mul-fit.md`](./p06-c6-mul-fit.md) | P-06 c=6 64-cycle multiply-fit probe (INCONCLUSIVE; no ≤64 construction found) |
| [`oq13-gadget-decode.md`](./oq13-gadget-decode.md) | historical gadget-decode analysis (not current layout) |
| [`runtime-costs.md`](./runtime-costs.md) | startup/cycles-per-step measurements (F-04.4) |
| [`differential.md`](./differential.md) | differential-test report (F-04.3) |
| [`spike-numeric.md`](./spike-numeric.md) | numeric-law spike measurement report (P-01) |
| [`v01-evidence.md`](./v01-evidence.md) | V-01 end-to-end artifact pipeline acceptance evidence (low-A A=20) |
| [`v02-evidence.md`](./v02-evidence.md) | V-02 vector-driven conformance gate evidence |
| [`v03-evidence.md`](./v03-evidence.md) | V-03 independent oracle + semantic differential evidence |
| [`v04-evidence.md`](./v04-evidence.md) | V-04 negative/edge fuzzing evidence |
| [`v05-evidence.md`](./v05-evidence.md) | V-05 verifier/receipt layer + release acceptance evidence |
| [`p02-sweep.md`](./p02-sweep.md) | P-02 host-limited A/T prover-memory sweep evidence |
| [`f11-a24-image.md`](./f11-a24-image.md) | F-11 production A=24 runtime image + seal evidence |
| [`f12-runtime-integration.md`](./f12-runtime-integration.md) | F-12 real `zkvm-runtime` integration, §4.3 metering/limits and A=24 proof/verification evidence |
| [`f19-image-registry.md`](./f19-image-registry.md) | F-19 immutable image registry, per-run dispatch/hot switch and evidence |
| [`f14-map-set.md`](./f14-map-set.md) | F-14 Annex D.1 `map-set` extension, 2.0.0 manifest/image and registry dispatch evidence |
| [`f18-number-formats.md`](./f18-number-formats.md) | F-18 Annex D.4 `number-formats` exact conversions, 2.0.0 image and registry dispatch evidence |
| [`f17-libm.md`](./f17-libm.md) | F-17 Annex D.3 `libm` pinned subset (`cbrt`/`hypot`), 2.0.0 image and registry dispatch evidence |
| [`f15-bigint.md`](./f15-bigint.md) | F-15 Annex D.2 `bigint` literals/operators/conversions, 2.0.0 image and registry dispatch evidence |
| [`f20-json-number-fastpath.md`](./f20-json-number-fastpath.md) | F-20 canonical JSON number fast path, constant outbound lowering and refreshed production image measurements |
| [`f22-a24-reproof.md`](./f22-a24-reproof.md) | F-22 cycle measurement and fresh verified A=24 seal for the refreshed production image |
| [`f21-runtime-startup.md`](./f21-runtime-startup.md) | F-21 optimized RV64I SHA-384, LTO/size ELF reduction, precompile study and fresh A=24 seal |
| [`f23-minimal-attested-output.md`](./f23-minimal-attested-output.md) | F-23 minimal binary attested output, native receipt derivation, VR-B9, new production image and A=24 seal (T=2^16) |
| [`f24-trace-storage.md`](./f24-trace-storage.md) | F-24 compact 64-byte TraceRecord, shared ROM rows and before/after execution RSS evidence |
| [`rv64im-c7.md`](./rv64im-c7.md) | F-26.1 c=7 layout/fixtures/measurements, F-26.2 RV64IM decoder/emitter/target/identity, F-26.3 functional M macro baseline and F-26.4 round-2 multiply-row prototypes/blockers evidence |
| [`rv64im-c6.md`](./rv64im-c6.md) | **F-26 close evidence** — RV64IM M ops/KATs/row costs, production c6 layout arithmetic, `mulpair`/`divrempair`, F-27 receipt-v2 state, new A24/A20 images, real proofs, heavy JS workload, and final gate results |
| [`f26.5-glue-mul.md`](./f26.5-glue-mul.md) | F-26.5 fresh fused multiply-pair precompile (`mulpair`, originally `glue_mul`) ABI, implementation, peephole, tests and measurements |
| [`f26.9-f26.10-pairs.md`](./f26.9-f26.10-pairs.md) | F-26.9 legacy precompile cleanup + `mulpair` rename and F-26.10 fused `divrempair` precompile, peephole, tests and measurements |
| [`t-cost-metering-removal.md`](./t-cost-metering-removal.md) | F-27 guest-metering removal, receipt `v=2` contract, host `T` admission/verifier policy, vectors/fixtures and before/after measurements |
| [`f26.11-probe-extraction.md`](./f26.11-probe-extraction.md) | F-26.11 extraction of P-09/P-10 probe features/code/tests/examples from production into `probes/` archive with reproduction notes |
| [`f26.6-rv64im-image.md`](./f26.6-rv64im-image.md) | F-26.6 RV64IM M softfloat/softint integration, rebuilt A=24/A=20 images, real A=24 hello and heavy JS proof evidence, gates |
| [`f28-naming-cleanup.md`](./f28-naming-cleanup.md) | F-28 `om-*`→`zks-*` / `om`→`zks` backend rename, RV64IM/c6 surface docs/help truth, unchanged image/proof identities, refreshed deterministic verifier wasm, kept protocol/historical lineage, gates |
| [`f31-public-cli.md`](./f31-public-cli.md) | F-31 public CLI `zks compile` deterministic `.zks` bundle + full-flow `zks run`, `--no-prove`, suffix/magic scheme, docs/help/CI/tests and demo/gate evidence |
| [`f33-credit-transfer-demo.md`](./f33-credit-transfer-demo.md) | F-33 array-of JSON shape lowering, range-safe large-script `js-v1` branches/trampolines + fault bridge, new A24 pin/refreshed A20 evidence, full ledger credit-transfer example and demo/gates |
| [`f35-engine-rename.md`](./f35-engine-rename.md) | F-35 top-level `backend/`→`engine/` workspace rename, active-path/CI/verifier/compiler/docs sweep, unchanged protocol identifiers/history and refreshed verifier wasm pin/gates |
| [`f29-npm-packages.md`](./f29-npm-packages.md) | F-29 `@zksandbox/cli` npm package skeleton, bundled binary/compile-asset delivery design, version linkage, publish workflow readiness and clean-install smoke evidence (prepared, not published) |

User-facing guides are in [`../../docs/`](../../docs/); task instructions are in
[`../../tasks/`](../../tasks/).
