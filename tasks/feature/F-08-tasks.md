# F-08 — verifier wasm task split / F-05c boundary notes

Date: 2026-12-19. **STATUS: F-05c, F-08a, F-08b, F-08c, F-08d DONE.**

## F-08 verifier wasm (split) — DONE

> **STATUS 2026-12-19 (reproducibility + dependency-boundary fix):**
> `verifier/verifier.wasm` (sha256 `b50c71f2ad451c80ccfa0ebe8604d4b797d6c02789a7ca20176db21b31be616a`)
> verifies real OK + synthetic `INTERNAL_FAULT` seals from checked-in fixtures;
> shared `test-cases.mjs` covers all `VR-B1…VR-B8` negatives + unknown
> `v`/status; `node-test.mjs` and `browser-test.mjs` both report **17/17 PASS**
> on the same wasm. `build.sh` stages the minimal source closure at a fixed
> canonical path so Cargo package IDs/metadata (and link ordering) are
> checkout-path independent; `check-deterministic.sh` cmp-checks clean repo
> default target + separate target dir + clean second checkout/fresh target and
> is the automated CI gate. Verifier-safe shared pieces (`Derived`, `common`,
> `params`) moved to `backend/crates/om-protocol`; `om-verifier` has no
> `om-prover` normal dependency. `dep-check.mjs` enforces the
> `zksandbox-verifier`/`om-verifier` `cargo tree --edges normal` boundary (no
> `om-prover`/`om-sdk`); `bundle-scan.mjs` confirms imports=0, only the minimal
> memory/ABI exports, and no prover-only WASM markers. CI `verifier` job runs
> deterministic checkout gate + dep-check + bundle scan + node + browser
> harnesses. See `verifier/README.md` for exact commands and fixture details.

Goal: a `verifier/` wasm build that verifies a seal in browser + node **without prover
code**, rejects every `VR-B1…VR-B8`, and accepts a synthetic `INTERNAL_FAULT` receipt.

- **F-08a (DONE) — verifier core + node harness.** Implement/compile the verifier core to wasm;
  verify a real receipt/seal from an image fixture using only receipt + artifact bytes +
  output bytes (no prover code in bundle). Node test harness + deterministic build.
- **F-08b (DONE) — VR-B1…B8 reject matrix.** Explicit negative fixtures for each reject rule:
  seal/image-key mismatch, artifact mismatch, image_id mismatch, receipt field outside
  claim, seal malformed, output hash mismatch, bad status/exit-code, bound-region limit
  disagreement. Each must be rejected with the exact VR code.
- **F-08c (DONE) — synthetic `INTERNAL_FAULT` receipt.** Build a verifier-side synthetic receipt
  under the ten-status image; must verify when seal/tuple/outcome agree and be rejected
  when status/outcome disagree (`VR-B7`). Also test unknown `v`/unknown status.
- **F-08d (DONE) — browser + node packaging/CI.** Same wasm in browser and node; no prover-only
  imports/symbols; dependency boundary (`om-verifier` → verifier-safe `om-protocol`, no `om-prover`/`om-sdk` normal tree); bundle scan test; checkout-path-independent deterministic build gate; CI job runs both plus dep-check/scan; document exact commands.
- **Acceptance:** all four slices green; browser+node verify real + synthetic receipts and
  reject all `VR-B1…VR-B8`; no prover code in verifier bundle.

## F-05c narrow backend boundary (split) — DONE

> **STATUS 2026-12-19:** F-05c-1 and F-05c-2 DONE in `compiler/crates/zkvm-backend/` (`src/lib.rs`, `tests/boundary.rs`, README). Boundary surface = four operations (`keygen`/`execute`/`prove`/`verify`); `ImageAbi` carries no profile/hash params; `IO-B8` rejects unsound manifest names/keys; `OutOfModelError` carries explicit failure log and no receipt/status; `UnsupportedReceiptBackend` is distinct. 4 tests green (small A=4/T=64 fixture only).

Goal: a wrapper over the vendored fork SDK exposing keygen/execute/prove/verify only,
with security profile pinned at the boundary.

- **F-05c-1 — boundary wrapper + profile pin.** Expose only the four operations; pin
  `pcs=ligerito`, `pcs_profile=provable-120`, `hash_profile=sha384`; reject unsound
  profiles (`test`, `conjectured-100`) and any caller-supplied prover params (`IO-B8`).
  Tests that unsound-profile keys are unreachable.
- **F-05c-2 — error taxonomy.** Map `SdkError`/backend failures to **out-of-model errors**
  (no status, no receipt) per §3.3; distinct error type for a receipt whose backend this
  build cannot run. Tests include refusal/no-receipt paths; no pass-through params.
- **Acceptance:** both slices green; boundary surface documented; profile pin enforced.
