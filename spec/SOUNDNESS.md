# SOUNDNESS.md — security claims / status register

**Status:** F-49e implemented 2027-01-02 (docs/evidence only; base `origin/develop`
`7854e7e`, branch `work/f49e-soundness`). No wire, code, receipt, circuit, layout,
manifest, image or verifier-semantics change; pinned `verifier/verifier.wasm`
`3e1f19c39e9ac46a062717cf55c58edb242bca53670e86077a32f18b0ebb54a3` (756,004 B)
unchanged. Feeds F-50.

**This is not an audit.** The proving backend is internally hardened, **not**
independently audited (`spec/zksandbox.md` §8, §9 OQ 5). In particular, a `tested`
row means a named test or vector fails if that specific check is broken — it is
never a proof of cryptographic soundness, absence of implementation bugs outside
the fixture, or production readiness. `README.md`'s "post-quantum security"
shorthand refers to the hash/binary-field design (no elliptic curves or lattices);
its actual security bounds are `assumed` rows S21–S23 below, not `tested` facts.

## 1. Terms (defined before any claim)

| Term | Definition | Does **not** mean |
|---|---|---|
| `tested` | A named test, vector, or CI gate exists and **fails if the claim is broken**; the failing fixture path/command is cited in the row. | Mathematical soundness, exhaustive bug freedom, or an independent audit. |
| `measured` | A recorded run with **host facts and command** (plus outputs/hashes) in a named note; used for performance, memory and build/reproducibility observations. | A proof of correctness beyond the recorded workload/host. |
| `assumed` | A named cryptographic, mathematical, hardware, or host-side assumption on which the claim rests; cited to the spec/note that states it. | Verified or tested; an assumption stays `assumed` until independently validated. |
| `trusted` | Component or authority **outside the verified boundary** (embedding host, OS, allocator, wasm/Node/browser runtime, image-registry admission, future external auditor) whose correct operation is presupposed. | In-scope for proof soundness or covered by the receipt. |
| `open` | No fixture/test establishes the claim, or a known gap/milestone remains unresolved; the row names the next step (F-49d vectors and/or F-50). | `tested` by implication, or closed by prose. |

## 2. Claim table

| # | Claim | Status | Rests on | Fixture / test covering (path, note, commit) |
|---|---|---|---|---|
| S01 | **Seal soundness / verifier rejects a tampered proof or out-of-range `log_t` (`VR-B1`)** | `tested` | `verifier/src/lib.rs::verify_seal_with_policy` + `zks-format`/`zks-verifier` strict seal check (`spec/zksandbox.md` §3.4) | `verifier/fixtures/f49d/corpus.json`: `vr-b1-late-eval`, `boundary-logt-5`, `boundary-logt-41`, `boundary-min-t-logt-5`; `compiler/tools/f49d-vector-matrix.mjs` (41/41 native+wasm+backend); `spec/notes/f49d-single-fault-vectors.md` §3, commit `7854e7e` |
| S02 | **Receipt binding to seal claim and derived bytes (`VR-B2`)** | `tested` | Canonical receipt parser + `statement`/`output_hash`/`artifact_hash`/`input_hash` derivation (`spec/zksandbox.md` §3.3–§3.4) | F-49d `vr-b2-artifact-hash`, `-input-hash`, `-outbound-digest`, `-supplied-artifact`, `-extra-field`, `-receipt-spacing`, `-receipt-key-order`, `vr-b4-v1-historical-shape`; planted fault P13 caught; note §3/§5, `7854e7e` |
| S03 | **Image binding: receipt `image_id` must be a trusted manifest hash (`VR-B3`, `IO-B7`)** | `tested` | `image_id = SHA-384("zksandbox/image/v1\0" \|\| manifest_bytes)` (`spec/zksandbox.md` §3.1) + registry lookup | F-49d `vr-b3-unknown-image`, `io-b7-unknown-image`; `images/official-images.json` pin `4004b3f9…e28a`; note §3, `7854e7e`; V-05b `54594194…` |
| S04 | **Receipt version discrimination `v = 2` (`VR-B4`)** | `tested` | Receipt `v` first field, not part of seal claim (`spec/zksandbox.md` §3.3, §8) | F-49d `vr-b4-v1`, `vr-b4-v3`, `vr-b4-v1-historical-shape`; note §3, `7854e7e` |
| S05 | **Canonical encodings: canonical receipt JSON and outbound JSON / `outbound_requests` digest (`VR-B5`)** | `tested` | `compiler/crates/zkvm-receipt/src/canonical.rs`, `validate_outbound_bytes`, domain-separated SHA-384 (`spec/zksandbox.md` §3.2–§3.4) | F-49d seven `vr-b5-outbound-*` vectors + boundary outbound 2/4/255/256/1024 B; planted faults P12, M04, M05 caught; note §3–§6, `7854e7e` |
| S06 | **Output hash binding (`VR-B6`)** | `tested` | `output_hash = SHA-384("zksandbox/output/v1\0" \|\| u64be(len) \|\| output_bytes)` (`spec/zksandbox.md` §3.4) | F-49d `vr-b6-output-appended`, `vr-b6-result-byte-flip`; planted fault P11 caught; note §3/§5, `7854e7e` |
| S07 | **Status / `exit_code` / outcome-document agreement (`VR-B7`)** | `tested` | Fixed status image and non-`OK` outcome check (`spec/zksandbox.md` §3.3) | F-49d `vr-b7-unknown-status`, `vr-b7-outcome-disagree`; planted fault P08 caught; note §3/§5, `7854e7e` |
| S08 | **Memory-limit binding between receipt and bound input region (`VR-B8`)** | `tested` | `InputRegion::parse` + region field 6 vs receipt `run_memory_limit` (`spec/zksandbox.md` §3.3–§3.5) | F-49d `vr-b8-receipt-limit-plus1`, `vr-b8-region-limit-flip`; planted fault P03 caught (19/31 rule mismatches); note §3/§5, `7854e7e` |
| S09 | **Attested output envelope well-formedness (`VR-B9`)** | `tested` | `parse_attested_output` length bound (`u64be(outbound_len) \|\| outbound_bytes \|\| result_bytes`, §3.3.1) | F-49d `vr-b9-truncated-header`, `vr-b9-length-overrun`, `vr-b9-length-overrun-1`; planted fault P14 and scripted mutant M03 caught; note §3/§5–§6, `7854e7e` |
| S10 | **Input / compile / run boundary rejects (`IO-B1` UTF-8, `IO-B2` 32-byte seed, `IO-B3` artifact header/version, `IO-B4` backend/language, `IO-B5` positive limit ≤ ceiling, `IO-B6` `max_input_bytes`, `IO-B7` image/script limits, `IO-B8` pinned profile, `IO-B10` memory64 bit `0x04`)** | `tested` | Production boundary components in `zks` CLI, `zkvm-registry`, `zkvm-backend::PinnedProfile`, `zkvm-wasm` (`spec/zksandbox.md` §1.2, §3.1) | F-49d 30 `boundary` vectors via `compiler/crates/zkvm-backend/examples/f49d_boundary.rs` + `compiler/tools/f49d-vector-matrix.mjs` (30/30), incl. exact/+1 rows, empty/1-byte input, 256-char profile, ceiling/ceiling+1/zero; mutants M09/M10 caught; note §3–§6, `7854e7e`. `IO-B9` retired 2026-12-18(e) — no vector fabricated. |
| S11 | **Cross-verifier agreement (native `host-verify`, pinned `verifier.wasm`, `zkvm-backend` adapter) on every F-49d vector and the V-05 matrix** | `tested` | Same verification law implemented in three consumers; backend classifies only `IO-B8`/out-of-model failures | `node compiler/tools/f49d-vector-matrix.mjs`: 41/41 verify-seal + 30/30 boundary; `node compiler/tools/v05-release-gate.mjs`: V-05a matrix 121 cases, mandatory 11/11; note §3/§7, `7854e7e`, `spec/notes/v05-evidence.md` |
| S12 | **Conformance vector gate (determinism, limits, runtime, verifier, compiler, packager, oracle classes)** | `tested` | `compiler/tools/vector-runner.mjs` strict gap-free runner; `vectors/README.md` | `node compiler/tools/vector-runner.mjs` → PASS 102/102; V-02 gate in `v05-release-gate.mjs`; commit `7854e7e` |
| S13 | **Receipt derivation law: every receipt field is derived natively from seal claim, attested output, supplied artifact/region and manifest under domain-separated SHA-384** | `tested` | `spec/zksandbox.md` §3.3/§3.4 formulas; `compiler/crates/zkvm-receipt/src/lib.rs` | F-49d `VR-B2`/`VR-B5`/`VR-B6`/`VR-B8` one-fault vectors and 30 boundary vectors; note §3, `7854e7e`. Cryptographic strength of SHA-384 itself is S21. |
| S14 | **F-45 build reproducibility: pinned `clang/lld 20.1.2` + `rustc/cargo 1.100.1` produce identical ELF/vk/manifest/artifact/image across declared hosts and clean checkouts** | `measured` | F-45 toolchain preflight + two-checkout clean-build recipe (`compiler/toolchain-versions.json`, `verifier/build.sh`) | Host: 12 GiB WSL2 x86_64 (Ubuntu clang/lld 20.1.2, rustc 1.100.1, Node 26.5.0) + 8 GiB box; `spec/notes/f45-build-determinism.md` (`eecb7857`, preflight `1cf59560`); V-05b `builds=2 clean_checkout=true image_id=54594194…`, commit `7854e7e` |
| S15 | **Verifier wasm pin `3e1f19c3…ebb54a3` (756,004 B) is byte-reproducible and unchanged by F-49/F-49d** | `tested` | `verifier/build.sh` deterministic rebuild; CI verifier job + V-05 `F-08-deterministic-verifier-build` | `sha256sum verifier/verifier.wasm` = `3e1f19c39e9ac46a062717cf55c58edb242bca53670e86077a32f18b0ebb54a3`; `node compiler/tools/v05-release-gate.mjs` → `PASS F-08-deterministic-verifier-build`; `spec/zksandbox.md` changelog 2026-12-24(c), commits `ffbd027c`, `7854e7e` |
| S16 | **Image pin: official `js-v1@0.1.1` (`image_id=4004b3f9…e28a`, manifest `1550d898…`, ELF `f9d799a1…`, vk `088de8c4…`) plus V-05b reproducible test image `54594194…`** | `tested` | `images/official-images.json`, `images/OFFICIAL_IMAGES.md`, F-46 toolchain preflight + F-05b CI record check (`spec/zksandbox.md` §8) | `c0fcb42c`, `6f4b2941`, V-05b `image_id=54594194588d…` (`v05-release-gate.mjs`), F-49d `vr-b3-unknown-image` (`7854e7e`) |
| S17 | **Determinism law: `output_bytes` is a pure function of `(artifact_hash, input_hash, run_memory_limit)` across every node, platform and year** (no wall-clock, host entropy or ambient authority) | `open` | Normative `spec/zksandbox.md` §4 and `spec/language/js.md`; enforced in-image, not by the host verifier alone | Partial evidence only: V-02 determinism vectors (`vector-runner.mjs` 102/102), F-49d one-fault verifier/boundary corpus (`verifier/fixtures/f49d/corpus.json`, `7854e7e`), declared-host F-45 reproducibility (`spec/notes/f45-build-determinism.md`). No universal cross-platform/year fixture exists; F-50 must assess. |
| S18 | **Host memory manager: proofs byte-identical across RAM/scratch budgets and paging strategies** | `measured` | `engine/crates/zks-prover/src/hostmem.rs` + bounded paging (`spec/zksandbox.md` §1, §9 OQ 12) | Host: 12 GiB WSL2 x86_64, pinned toolchain; recorded host + commands in `spec/notes/f25-host-memory-manager.md` (`6d56b55d`, `d7cd4095`), `f40-tenant-housekeeping.md` (`5bd56997`), `f44-large-example.md` (`7b32816d`), `f48-memory-config.md` (`3fae1e3f`); observed identical proof hashes `8cc3689c…4ff64d9`, `9d0871ad…0a41ba1c`, 569,142 B batch proof; current pins echo `f02980aa…`, CT `0e70358d…fe9985`, batch `6dab3860…38ea` unchanged through F-56/F-57/F-58 (`spec/notes/f56-speed-slice2-2026-12-31.md`, `f57-pcs-perf-2026-12-31.md`, `f58-slice4-2027-01-02.md`; commits `4c9d839`, `a31e0a9`); F-48e.6 8 GB box cap+identity `403e41be`, `cb5113b1` |
| S19 | **Host-side pool accounting and resident-cap enforcement (`[memory] ram` ≤ `ram + 32 MiB` allowance for A=24 CT/batch; scratch placement invisible to the proof)** | `assumed` | `CountingAlloc`/`hostmem` reservation + F-48e.6 runtime enforcement; host/OS correctness is outside the proof boundary | `spec/zksandbox.md` §1 ("Host proving configuration"), `spec/notes/f48-memory-config.md` (`3fae1e3f`), `spec/notes/f49-backend-hardening.md` threat model (`ffbd027c`), commits `ae3c6bd9`, `403e41be`, `cb5113b1`; host-side assumption, **not** a proof claim; edge gap F-48e.7 listed in S26 |
| S20 | **Embedding host, OS, file-backed scratch, image-registry admission, wasm/Node/browser runtime and the future F-50 external auditor** | `trusted` | `spec/zksandbox.md` §1, §2, §8.1; `spec/notes/f49-backend-hardening.md` §F-49a trust boundaries (`ffbd027c`) | Not a fixture: these are outside the verified boundary by design; the verifier trusts the supplied `image_id` registry (S03/S16) and executes the pinned wasm (S15) |
| S21 | **SHA-384 collision/preimage resistance, including post-quantum security margin** | `assumed` | Named hash assumption; `spec/zksandbox.md` §9 OQ 14 (SHA-256 BHT quantum bound rationale for choosing SHA-384) and §3.4 commitments | No cryptographic proof or audit fixture; `README.md` "post-quantum security" is shorthand for this assumption, **not** a `tested` claim |
| S22 | **`provable-120` parameter set soundness (120-bit provable bound; `test` ≈5-bit and `conjectured-100` unreachable)** | `assumed` | `spec/zksandbox.md` §3.1/§8 rulings ⑤⑥; `docs/zk-primer.md` (soundness in bits) | Profile-pinning enforcement is `tested` in S10 (`io-b8-bad-pcs-profile`, `io-b8-verify-pin-profile`, `7854e7e`); the underlying provable soundness bound is an assumption of the Ligerito/Magnetar analysis, not a fixture result |
| S23 | **Ligerito PCS + Magnetar RV64IM/c6 proof-system soundness and implementation correctness (vendored open-magnetar fork, IACR ePrint 2026/2423)** | `assumed` | `engine/PROVENANCE.md`; `spec/zksandbox.md` §5, §8; `spec/notes/f49-backend-hardening.md` (`ffbd027c`) | No independent proof/audit; performance/byte-identity evidence such as `spec/notes/f57-pcs-perf-2026-12-31.md` (`4c9d839`) shows proof-byte stability only, **not** soundness; F-49d vectors test rejection predicates, not the cryptographic reduction |
| S24 | **"Internally hardened, not independently audited" (F-49 hardening + F-49d single-fault coverage; F-50 pending)** | `open` | `spec/notes/f49-backend-hardening.md`, `spec/notes/f49-sbom.txt`, `spec/notes/f49d-single-fault-vectors.md` (`ffbd027c`, `7854e7e`); `spec/zksandbox.md` §8/§9 OQ 5; `tasks/feature/F-50-tasks.md` | Internal evidence exists (14 planted faults: 7/7 non-duplicate caught; 10 scripted mutants: 5 caught, 3 no-op, 2 surviving defense-in-depth), but **no independent audit report exists**. Stays `open` until F-50 completes; `README.md` and `docs/overview.md` state the same. |
| S25 | **Independent audit / validation milestone (F-50) closing OQ 5** | `open` | `tasks/feature/F-50-tasks.md` (ON HOLD, external); `spec/zksandbox.md` §9 OQ 5 | No fixture or report yet; F-49d corpus (`verifier/fixtures/f49d/corpus.json`, `7854e7e`) is prepared as F-50 input. Any future external auditor is `trusted` (S20). |
| S26 | **Host resident cap covers `zks run` in-process verifier pages (F-48e.7 Option 1)** | `measured` | `zks-paged::budget::{release_free_arena_pages, resident_snapshot, account_verifier_resident}` + `zks_sdk::hostmem` verify-boundary wrapper in `cmd_run`; same hard `ram + 32 MiB` cap as `zks prove` | `engine/crates/zks/tests/cli.rs::f48e7_run_cap_charges_in_process_verifier_pages` (v01 pinned `4dc1db4f…` at 256m/512m + debug over-budget) and `compiler/tools/f48e7-run-cap-gate.mjs` (8 GB box: CT prove 256m/512m pinned `0e70358d…fe9985`, CT `zks run` 256m/512m clean cap refusal, CT `zks run` 1g `verify: OK` + pinned seal, standalone verifier peak ~671 MiB RSS); `spec/zksandbox.md` §9.3. Filed in `11dc323d`, closed on this branch. |

**Open-row pointer.** Any `VR-B*` / `IO-B*` claim that lacks a one-fault fixture
must be marked `open` here and pointed at `verifier/fixtures/f49d/corpus.json`
(generated by `python3 verifier/fixtures/gen_f49d.py`) and
`spec/notes/f49d-single-fault-vectors.md` — F-49d is the single-fault fixture
source for F-50. `IO-B9` is retired (`spec/zksandbox.md` changelog
`2026-12-18(e)`), so no claim row asserts `IO-B9` semantics.

**Gated, not counted.** V-05's P-02 A/T sweep is `PENDING (counted_as_passed=false)`
in `node compiler/tools/v05-release-gate.mjs`; only low-A A=20 evidence is
accepted. It is not claimed as `tested` or `measured` production A/T coverage
(`spec/notes/p02-sweep.md`).

## 3. Reproduction (current base `7854e7e`)

```
sha256sum verifier/verifier.wasm
node compiler/tools/f49d-vector-matrix.mjs
cargo run --release --offline -p zkvm-backend --example f49d_boundary -- verifier/fixtures/f49d/corpus.json
node compiler/tools/vector-runner.mjs          # 102/102
node compiler/tools/v05-release-gate.mjs       # mandatory 11/11 (P-02 pending, not counted)
node compiler/tools/f16-gc-gate.mjs            # GC PASS
```
