# verifier/ — F-08 verifier wasm (browser + Node)

F-08 ships a self-contained `verifier/verifier.wasm` that verifies a real seal
and receipt using the trusted image manifest, artifact bytes, output bytes, and
the bound input region, with **no prover code in the bundle**. The same wasm,
shared JS wrapper, and shared test cases run in Node and in a browser.

## Inputs and verification flow

The verifier wasm export `zks_verify` takes five byte buffers:

| Buffer | Purpose |
|---|---|
| `manifest` | canonical runtime-image manifest; supplies the trusted `verifying_key` and pins `ligerito` / `provable-120` / `sha384` |
| `receipt.json` | canonical §3.3 receipt bytes including hex-encoded `seal` (`OMPF` proof blob) |
| `artifact.bin` | supplied artifact bytes |
| `output.bin` | supplied §3.3.1 minimal attested output envelope (`u64be(steps_used) || u64be(outbound_len) || outbound_bytes || result_bytes`) |
| `region.bin` | §3.5 bound input region (`artifact`, `input_bytes`, `seed`, limits) |

`verify_seal` (`src/lib.rs`):

1. parses the receipt strictly and checks `v == 1` (`VR-B4`), `outbound_requests`
   digest shape (`VR-B5`), unknown status (`VR-B7`), and schema shape (`VR-B2`);
2. checks `image_id == SHA-384("zksandbox/image/v1\0" || manifest)` (`VR-B3`) and
   decodes the trusted pinned-profile verifying key;
3. parses the bound region and checks limit agreement (`VR-B8`), artifact bytes
   vs bound region / `artifact_hash` / `input_hash` (`VR-B2`);
4. parses the supplied minimal attested output envelope (`VR-B9`), validates
   canonical outbound bytes (`VR-B5`), derives `outbound_requests` digest,
   `output_hash` over result bytes (`VR-B6`), `steps_used`, and non-`OK`
   outcome-document status (`VR-B7`) natively;
5. feeds the public instance `(T_from_seal_header, bound_input_region, attested
   output envelope, status.exit_code())` to the strict Open Magnetar verifier
   (`om_verifier::verify_bytes_strict`), rejects seal/key/proof failures as
   **`VR-B1`**, and re-runs the shared `zkvm_receipt::verify_receipt` rules.

`verifier.wasm` imports **nothing** and exports only `memory`, `zks_alloc`,
`zks_free`, `zks_verify`, `zks_result_ptr`, `zks_result_len`. The verifier
crate depends on `om-verifier`/`om-format`/`zkvm-receipt`; `om-verifier` now
depends on the verifier-safe `om-protocol` crate (`Derived`, shared `common`
helpers, `params` ledger) and has **no `om-prover` normal dependency**. The
dependency boundary is enforced by `dep-check.mjs` (`cargo tree --edges
normal` has no `om-prover`/`om-sdk`), and `bundle-scan.mjs` asserts no
prover-only WASM imports/exports/symbols/strings.

## Checked-in fixtures (real seals)

`fixtures/ok/` (status `OK`, exit 0) and `fixtures/internal_fault/` (synthetic
`INTERNAL_FAULT`, exit 9, outcome document
`{"status":"INTERNAL_FAULT","error":{"name":"Error","message":"runtime internal fault"}}`)
each contain `manifest.json`, `artifact.bin`, `receipt.json` (canonical receipt
whose `seal` is the hex `OMPF` proof blob), `output.bin`, `region.bin`,
`guest.elf`, and `meta.json`.

The fixture guest is a minimal RV64IM-target program (RV64I subset) emitting only the §3.3.1 minimal
binary attested output envelope (no guest hashing/claim work). The pinned
profile is `ligerito` / `provable-120` / `sha384`, `A=11,I=8,O=8`,
`step_limit=10_000_000`, `run_memory_limit=8192`, `max_cycles=4_194_304`,
`steps_used=42`, `outbound_requests` = SHA-384("[]") digest; `ok` has T=256 and
95,158 B proof, `internal_fault` T=1024 and 148,598 B proof (F-26.10 ECALL expansion
refresh; production c=6 layout). Fixture
regeneration is documented in `fixtures/gen_fixtures.py` (requires `clang-20`
and the backend release `om` CLI; fixtures are checked in so tests need neither
prover nor `clang`).

## Reproducible build (checkout-path independent)

`build.sh` stages the minimal verifier source closure at a fixed canonical path
(`/tmp/zksandbox-verifier-canonical-src`, serialized with `flock`) and builds
there. This is required because Cargo package IDs (and therefore per-crate
`-C metadata`/symbol ordering) embed absolute path-dependency paths:
`--remap-path-prefix` only remaps source paths, so an in-place build produced the
same function-size multiset in checkout-path-dependent order. Building from a
fixed path makes package IDs and link ordering identical across checkouts;
`CARGO_TARGET_DIR` is independent. `check-deterministic.sh` is the automated
gate and CI runs the same script.

## Build + local commands (standalone)

Prerequisites: Rust `1.100.1` per root `rust-toolchain.toml` with the
`wasm32-unknown-unknown` target, Node `26.12.1` per `compiler/tool-versions.json`,
and Chrome/Chromium for the browser harness (`CHROME=/path/to/chrome` override).

```bash
# one-time target install (pinned toolchain)
rustup target add wasm32-unknown-unknown --toolchain 1.100.1-x86_64-unknown-linux-gnu

# deterministic verifier wasm build (committed artifact)
(cd verifier && ./build.sh)
# expected: verifier/verifier.wasm sha256
#   4c4acb7dcf854f8959f8ea79d5f58383bc4bace4dc908daaeecf125100dbf445

# dependency boundary: no om-prover/om-sdk in the verifier normal tree
node verifier/dep-check.mjs

# bundle scan: no prover-only imports/symbols/markers
node verifier/bundle-scan.mjs verifier/verifier.wasm

# shared positive + VR-B1..B8 negative matrix in Node
node verifier/node-test.mjs

# same wasm + wrapper + cases in headless Chrome
node verifier/browser-test.mjs

# full deterministic gate: clean repo default target, separate target dir,
# clean second checkout path + fresh target dir, all cmp checked-in wasm
./verifier/check-deterministic.sh
```

Expected harness tail in both environments:
```text
RESULT [node]: PASS (20/20, all VR-B1..B9 covered)
RESULT [browser]: PASS (20/20, all VR-B1..B9 covered)
```

The Node and browser harnesses both import the same `verifier.mjs` wrapper and
`test-cases.mjs` matrix; the browser harness serves the checked-in
`verifier.wasm` and fixtures over localhost HTTP to headless Chrome (no network
dependency). Covered: real `OK` seal, synthetic `INTERNAL_FAULT` seal, malformed
seal, seal from a different image key, tampered proof byte, artifact mismatch,
receipt hash/field tampering, extra receipt field, image_id mismatch, unknown
`v`, malformed `outbound_requests`, output hash mismatch, unknown status,
status/outcome disagreement, malformed attested output (`VR-B9`), and bound-region limit disagreement.

CI: `.github/workflows/ci.yml` `verifier` job pins Rust `1.100.1` + Node
`26.12.1`, runs `check-deterministic.sh` (clean repo default target + separate
target dir + clean second checkout path/fresh target, all `cmp` equal to the
checked-in wasm), runs `dep-check.mjs`, `bundle-scan.mjs`, `node-test.mjs`, and
`browser-test.mjs`. It fails clearly if Chrome/Chromium is missing.
