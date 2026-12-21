# F-31 — public CLI (`zks compile` + full-flow `zks run`)

**Status:** DONE 2026-12-21 (slices F-31a/F-31b/F-31c). Implements spec §4.4
(owner ruling 2026-12-21(j)); no protocol/layout/circuit/manifest/receipt-v2/
image-ID/`backend.id` change. Raw backend verbs remain as escape hatches.
Evidence updated on `develop` after F-30/F-32 (current magics `ZKSV`/`ZKSI`/`ZKSP`,
current image/artifact pins).

## F-31a — `zks compile`

- `zks compile <script.js> -o <bundle.zks> [--image <profile>]` uses the existing
  image build pipeline (`images/<profile>/build.sh` with `ZKVM_SCRIPT`, which runs
  the pinned `lower.mjs` -> WASM -> RV64IM bridge -> runtime-ABI staticlib + clang-20
  ELF -> keygen -> manifest -> artifact packaging) and assembles a deterministic
  `.zks` bundle.
- Default profile is `js-v1` (A=24, RV64IM/c6). Current RV64IM profiles are
  selectable by directory name (`js-v1`, `js-v1-a20`, `js-v1-bigint`, `js-v1-libm`,
  `js-v1-map-set`, `js-v1-number-formats`); unknown profiles and historical RV64I
  pins (`js-v1-a28`) are rejected clearly. Extension rules are enforced by the
  selected profile's lowering/manifest recipe. Script size is checked against the
  image manifest `limits.max_script_bytes`.
- Bundle format (deterministic, no timestamps/host paths):
  `magic "ZKSBNDL\\x01" || u16be(4) || repeated [u16be(name_len)||name||u64be(len)||data]`
  in fixed order `runtime.elf`, `manifest.json`, `vk.bin`, `artifact.bin`.
  `zks` validates member magics, canonical manifest, pinned profile
  (`rv64im`, `ligerito`/`provable-120`/`sha384`), `vk.bin == manifest.verifying_key`,
  artifact meta/image_id/language/payload hash and `artifact.payload == runtime.elf`.
- Output suffix must be `.zks` or unknown (known mismatched suffix rejected).

## F-31b — full-flow `zks run` (default) and `--no-prove`

- `zks run <bundle.zks | script.js> [--input <text> | --input-file <path>]
  [--seed-hex <64hex>] [--image <profile>] [--no-prove|-n] [--out <receipt.json>]`.
  Exactly one source; both bundle and script (two positionals) is a usage error;
  scripts compile on demand via the F-31a pipeline.
- Public input semantics: `--input` is UTF-8 text for `readInput()`; `--input-file`
  reads raw bytes (any suffix); both mutually exclusive; `--seed-hex` is exactly
  64 hex chars (default 32 zero bytes). Bound region is built natively with the
  artifact, raw input, seed and manifest-derived `run_memory_limit = min(64 MiB,
  max_image_memory_bytes)`.
- Default path: load/validate bundle -> execute/trace -> prove -> `zks_sdk::verify`
  (strict proof verification) -> derive native receipt v2 via
  `zkvm_receipt::Receipt::from_attested` -> validate receipt with
  `zkvm_receipt::verify_receipt` -> print human-readable summary (image_id, status,
  exit_code, `T`, proof_bytes, `verify: OK`, output_len/hex, output_hash) and either
  write canonical `--out <receipt.json>` or print `receipt: <canonical JSON>`.
- `--no-prove`/`-n`: executes only, prints a clear
  `UNPROVEN / LOCAL-ONLY — no proof, seal, or receipt produced` banner plus exit code,
  output bytes/hex/len and status; never calls the prover, never writes proof/receipt.
  `--no-prove --out ...` is rejected before execution and leaves no file.
- `zks prove <bundle.zks | script.js> [public input options] --out <proof>
  [--instance <inst>]` provides the proof-only public path; raw `keygen`/`prove
  --vk --elf`/`verify`/`run --elf` remain unchanged escape hatches. Raw `run --elf`
  keeps the legacy `exit_code`/`output_len`/`output` hex output used by existing
  image integration scripts.

## F-31c — suffixes, help, docs, tests, CI

- Cosmetic suffix scheme implemented with magic sniffing (`bundle.rs`):
  `.elf` ELF, `.zks` bundle (`ZKSBNDL\x01`), `.vk` (`ZKSV\x01`), `.proof`
  (`ZKSP\x01`), `.instance` (`ZKSI\x01`), `.artifact` (`ZKSBART\x01`), `.region`
  bound region with embedded `ZKSBART`, `.json` manifest/receipt, `.js` text script.
  Known suffix/magic mismatches are rejected with a clear `suffix/magic mismatch`
  error; unknown/no suffix allowed where the command fixes the kind or for raw user
  input; known mismatched output suffixes rejected.
- Low-level verbs validate expected magic/suffixes (`keygen --elf`, `prove --vk/--elf`,
  `verify --vk/--instance/--proof`, raw `run --elf`), while raw `--input` user data
  keeps any suffix. `--help` rewritten for `zks`, `compile`, `run`, `prove`, `verify`,
  `keygen`.
- Docs added/updated: `docs/cli.md` (quickstart + full CLI reference + bundle format +
  suffix table + exit codes), `docs/README.md`, `docs/overview.md`, root `README.md`,
  `backend/README.md`. Spec §4.4 gained the bundle-format/magic paragraph and
  changelog 2026-12-21 (l). `.github/workflows/ci.yml` v01 job installs `rust-src` and
  runs the extended `zks` CLI test suite.
- Tests: `bundle.rs` unit tests (roundtrip/determinism/truncation/trailing/sniff/
  suffix errors) and `tests/cli.rs` public compile→deterministic bundle,
  `run --no-prove` bundle and compile-on-demand script, `--no-prove --out` refusal,
  both-sources error, invalid seed, suffix/magic mismatch errors; existing raw
  keygen/prove/verify/run and host-budget tests remain green.

## Demo evidence (exact commands)

Script: `vectors/determinism/determinism-readinput/script.js` (`__call("output.write",
[readInput()]);`); input `zks-f31-demo`; seed `000102...1f`.

```sh
(cd backend && cargo build --release -p zks)
./backend/target/release/zks compile vectors/determinism/determinism-readinput/script.js -o /tmp/f31-demo.zks
./backend/target/release/zks run /tmp/f31-demo.zks --no-prove --input 'zks-f31-demo'
./backend/target/release/zks run /tmp/f31-demo.zks --input 'zks-f31-demo' \
  --seed-hex 000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f \
  --out /tmp/f31-receipt.json
```

Observed:

- compile: `profile: js-v1`, `image_id=5299f32abe2e78e271b8f07ef4ac9973b4e7fb081f18655d551a51cd5413b847ec0e05939b2b769fc510232eabdf35bc`,
  `artifact_hash=7bd4d5c4f8c39b478410a5ef1fdd176f92c230c4a2791c278f3d395bcf1fd5cd5c7bdfc0c42df6788e644237f63670bc`,
  `bundle_bytes=137921`;
  bundle sha256 `b7c23a66c5c1b36309f53b0a8b72fc582e583d8a7596e0efbd845fa408be6ab8`,
  sha384 `0533978f912d92a1176238649e3e46af7fde76c300c3a647c0bf49712fdc6f7862c261a8bec33b2503197cb4ff858333`.
- `--no-prove`:
  `UNPROVEN / LOCAL-ONLY — no proof, seal, or receipt produced`,
  `status: OK`, `exit_code: 0`, `output_len: 12`, `output: 7a6b732d6633312d64656d6f`
  (`zks-f31-demo`).
- default prove: `status: OK`, `exit_code: 0`, **`T: 8192`**, **`proof_bytes: 249198`**,
  `verify: OK`, `output_len: 12`, `output_hash: d09a5ae79c96c89570916ac530e6571f0d8f4009661abaacbbcb71621f31438eb60a8c5aeb95bce4b1d3b1a83fe73bc5`;
  receipt file 499,024 B, sha256 `338766b3059c439e8faee5037599063ea087d53e42381547f910443045f77ae0`,
  sha384 `1bf9b0136188343e4cd3317584d364947189d244146080fbd3ac2b74ca4bc82643706cc69d53d9c8e31a5082d38b80da`;
  receipt v2 fields exactly as specified (9 fields).

## Verification

- `backend cargo test --workspace --release`: PASS (68 `test result: ok` groups,
  0 failures); `zks` CLI integration suite 4/4 PASS plus 2 bundle-format unit tests
  (including public compile/run --no-prove, deterministic bundle, error cases and
  raw verbs).
- `compiler cargo test --workspace`: PASS (62 groups, 0 failures).
- `node compiler/tools/vector-runner.mjs`: PASS **100/100** (76 runtime, 24 explicit
  gaps).
- Raw escape hatch preserved: `images/js-v1/test_runtime_integration.py` and
  `images/js-v1-a20/test_claim_runtime.py` PASS with `zks run --elf`.
- Final V-01 live pipeline and V-05 release gate rerun on the committed F-31 tree:
  **PASS mandatory 10/10** — V-01 live==evidence (A=20 low-A image `54594194…`,
  proof 195,830 B), V-02 strict runner 100/100, V-03 39/39 + 77/81 + 4 skips,
  V-04a 2,416 / V-04b 14,968, V-05a matrix PASS, V-05b clean rebuild PASS
  (`image_id=54594194…`, `artifact_hash=6ce24fcc…`), F-08 dependency/bundle PASS,
  Node/browser 20/20, deterministic verifier build PASS
  sha256 `e25b77445fe0da1fe862d8a702c6d4943cf89c12c3d0d713f24d77d074da4fc0`;
  `node --test compiler/tools/v05-release-gate.test.mjs` 3/3 PASS. Gated/pending
  items remain explicitly uncounted (F-05b CI reproducibility gated; P-02 sweep
  pending). No new A24 image pin/receipt/circuit/manifest/backend.id change; no
  npm publish or release tag.
- No receipt v2 fields, circuit/layout/witness, manifest schema, image IDs,
  proof/verify semantics or `backend.id` changed; no npm publish/release tag.
