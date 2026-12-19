# Runtime image `js-v1-a20` — low-A claim-emitting integration image (A=20)

Distinct integration-test image allowed by the F-05a low-A exception
(`spec/zksandbox.md` §3.1), retained as V-01 low-A evidence. The **0.1.x
production default is now A=24** in [`../js-v1/`](../js-v1/README.md) per the
owner ruling after the P-02 sweep (F-11, `spec/notes/f11-a24-image.md`); this
A=20 image remains the real RV64I low-A integration path used by V-01a/b
(see `spec/notes/v01-evidence.md`).

## Pinned image

- Manifest: [`manifest.json`](manifest.json) (canonical JSON, no trailing newline)
- `image_id = SHA-384("zksandbox/image/v1\0" || manifest_bytes)`:
  `721817240212adf4e2ad230173a1a95d9268791d79f0aba2117ca589b84c93bf798a0bbb8fa69695756e9d65e976b200`
  (never `vk.digest()`).
- `backend.ram_log_words = 20` (8 MiB RAM), `backend.pcs = ligerito`,
  `pcs_profile = provable-120`, `hash_profile = sha384`.
- `compiler_image`:
  `60264144977b6c58182cb4f70164a9de0144407aed84c3b35b505aac534e12be3f10d6a91db608c6ad5c680d5fa0ad25`.
- `artifact_hash`:
  `ad8d33ea1e1a65c5cc83aa1d653645fce11a8e7d935862ae0756e9a74caa670c6983e51ad9b3a95c6b13b364940138d5`.
- `payload_len = 14656`, `payload_sha384 =
  8362781acbdd89a3fd56024ab756265ccae8f309d5b8b925b53779d494b0312bc77e4689a6e3a4c2185481831cbf9575`.
- Package defaults (`package.py`): `step_limit = 10_000_000`,
  `run_memory_limit = 4_194_304`, `max_cycles = 1_048_576`. The claim-emitting
  runtime needs ~1.008M cycles at this profile (SHA-384 dominates), so the
  padded backend trace is `T = 1_048_576`.
- **Metering scope:** this minimal shim's `steps_used` is a visible in-guest
  counter (entry + one per SHA-384 block; 122 for the hello image), **not** the
  §4.3 per-wasm-op runtime counter. `step_limit` is only checked at shim
  boundaries and `max_cycles` is not enforced over lowered script execution;
  real runtime metering/limits remain V-02/V-04 or a real-runtime image.

## Checked-in recipe

| File | Role |
|---|---|
| `build.sh` | Deterministic local build: hello vector (or `ZKVM_SCRIPT=<path>` for a temp script/manifest) → `lower.mjs` WASM → RV64I assembler (bridge) → ELF (A=20/I=12/O=8) → `om keygen` (pinned profile) → canonical manifest/image_id → package artifact/region. Default build verifies the tracked manifest. |
| `package.py` | Pure-Python §3.2 artifact and §3.5 bound input-region packager. |
| `runtime_shim.c` | Minimal claim-emitting runtime entry: reads the §3.5 bound region once, runs the AOT-lowered script, captures program output separately, hashes artifact/input+seed/output with §3.4 SHA-384 labels, takes `image_id` from §3.2 artifact meta, emits the canonical ten-field claim tuple (§3.3) to the backend output region with status exit code, and records a minimal visibly self-counted `steps_used` (entry + SHA blocks; **not** §4.3 metering; limits not fully enforced over script execution). |
| `link-a20.ld` | A=20 link layout: C runtime data/rodata/bss are placed above the bridge linear-memory arena (`0x807C0000`) and below the stack/IO window, so the lowered script's memory writes cannot corrupt runtime constants. |
| `manifest.json` | Canonical manifest for the pinned hello image. |
| `test_claim_runtime.py` | V-01a tests: clean build, real RV64I runs, byte-exact canonical claim tuple, deterministic repeat, input/seed/limit/output field sensitivity (alternate script through the same recipe). |

`build/` is generated and ignored by git.

## Commands

```bash
# V-01a claim-runtime tests (builds temp images; no tracked-manifest writes)
python3 images/js-v1-a20/test_claim_runtime.py

# V-01 full end-to-end artifact pipeline (A=20 only; real proof + receipt +
# om verify + zkvm-backend verify + F-08 verifier.wasm + VR-B6 tamper reject)
node verifier/v01-e2e.mjs

# Deterministic image rebuild / manifest/image_id reproduction
bash images/js-v1-a20/build.sh
```

The live pipeline requires `clang-20` (Ubuntu clang 20.1.2), Node per
`compiler/tool-versions.json`, Rust pinned by root `rust-toolchain.toml`, and
`backend/target/release/om` (`cargo build --locked --release -p om` in
`backend/`). Evidence is recorded in [`spec/notes/v01-evidence.md`](../../spec/notes/v01-evidence.md).
