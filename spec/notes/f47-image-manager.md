# F-47 — `zks image` manager + official image index (0.3.0)

**Status:** DONE 2026-12-24. **Type:** host CLI/tooling + packaging/evidence;
no protocol, receipt, proof, circuit/layout, manifest-schema, image-byte or
verifier change. The bundled `js-v1` profile remains the offline default.

## Design (ADR-style summary)

- **Index:** `images/official-images.json` (schema 1) is the official image
  index. Entries retain F-46's `image`, `version`, `tag`, `image_id`,
  `manifest_sha256`, `elf_sha256`, `vk_sha256`, `artifact_hash`,
  `source_commit`, `date`, with optional host-manager fields `language`
  (default derived from image name), `bundle_url`, `bundle_sha256`,
  `bundle_bytes`. `bundle_url` may be relative to the index file, a local path,
  `file://`, or http(s); when omitted the GitHub release asset
  `<tag>/<tag>.zksimg` is derived (base overridable with `ZKS_IMAGE_BASE_URL`
  for mirrors). The tracked F-46 record was not changed.
- **Bundle:** deterministic canonical `ZKSIMG01`:
  `magic(8) || u32be(count) || repeated sorted entries [u16be(name_len) ||
  name_utf8 || u64be(data_len) || data]`. Required top entries are
  `manifest.json`, `vk.bin`, `runtime.elf`, `artifact.bin`; `recipe/...`
  carries the profile build recipe (including `recipe/build.sh`). Entry names
  must be sorted/unique/relative-safe and bundles are bounded by size/entry
  limits. `images/image_bundle.py --image <image> --output <path>` builds the
  deterministic official bundle from recipe + build outputs and rejects drift
  against `images/official-images.json`; the official publish workflow builds
  and attaches `<tag>.zksimg` (and uploads it to an existing release if absent).
- **Integrity:** `zks image add` verifies optional `bundle_sha256`/`bundle_bytes`,
  then manifest sha256, `SHA-384("zksandbox/image/v1\0" || manifest) ==
  image_id`, ELF sha256, vk sha256, `artifact_hash` (`zksandbox/artifact/v1`),
  canonical manifest/schema + pinned profile/vk ABI checks, manifest
  `verifying_key == vk.bin`, and artifact meta (`image_id`, backend, language,
  payload == runtime.elf, payload_len, payload_sha384). Recipe
  `manifest.json` must equal top-level `manifest.json`. Any mismatch refuses
  installation with no cache write; install is temp-dir + rename.
- **Store:** `~/.zksandbox/images/<image>/<release>/` contains the four image
  files, `recipe/` (staged profile recipe), and `image.json` metadata (entry
  fields + per-recipe-file sha256). Reads verify all top hashes plus every
  recipe file hash; corrupt caches are reported by `info`/`list`
  (`installed=corrupt`) and fail `use`/compile, `add` repairs by reinstalling,
  and `remove` removes even a corrupt directory. Empty parent dirs are pruned.
- **Selection/config:** `[image] default = "<image>@<release>"` is accepted in
  the existing host config files alongside `[memory]` (precedence `--config` >
  project `.zksandbox/config.toml` > user `~/.zksandbox/config.toml` > none).
  `zks image use` verifies an installed image and writes/updates the user
  config's `[image] default` atomically (preserving other lines/comments);
  `zks image remove` clears it when it matches. Script compilation
  (`compile`, and compile-on-demand in `run`/`prove`/`prerun`) resolves
  `--image <profile|name@release>` > `[image] default` > bundled `js-v1`.
  Installed recipes are staged into a temp root with symlinks to the bundled
  `compiler`/`engine`/`vectors`/toolchain files and run like bundled recipes.
  Bundles carry their own image/vk/artifact and are unaffected. Raw
  `verify --vk` is unchanged and verifies proofs from any selected image.
- **Offline/errors:** list/info/use/remove and default bundled compilation make
  no network calls. `--offline` or `ZKS_IMAGE_OFFLINE=1` refuses http(s) fetches
  of bundles; local `file://`/path bundles still work (used by fake-index CI
  tests). Network fetches shell out to `curl` and report clear errors on
  failure/missing tool. Unknown image/version, bad hash/format, corrupt cache,
  trim/extra/traversal bundle entries, and missing recipe all reject clearly
  with nonzero exit and no partial install/proof/receipt.

## CLI commands

- `zks image list [--index <path>] [--offline]` — index entries with image,
  version, `image_id`, language, size, `installed=yes|no|corrupt`,
  `default=yes|no`; prints `default: bundled js-v1` or selected spec.
- `zks image info <name[@version]>` — index/hash/bundle/install/default fields;
  verifies installed cache and fails on corruption.
- `zks image add <name[@version]>` — fetch local/HTTP bundle, verify, install
  atomically (idempotent for a valid installed entry; repairs corrupt cache).
- `zks image use <name[@version]>` — validate installed image, set user
  `[image] default`.
- `zks image remove <name[@version]>` — remove installed image/cache and clear
  matching user default.

`--index` or `ZKS_IMAGE_INDEX` selects a local fake index for tests; no network
is used by the test suite.

## Verification (2026-12-24, declared 12 GiB WSL2 host)

- `cargo test --release --offline -p zks --bin zks` — config/image unit tests
  (index parse/find, canonical bundle roundtrip/tamper rejects, store install /
  verify / corrupt / list / remove) PASS.
- `cargo test --release --offline -p zks --test cli` — 11 tests PASS including:
  - `f47_image_commands_list_add_info_use_remove_fake_index`: fake local index
    list offline, add hash verification/store layout, info, use writes
    `[image] default`, list status, unknown version, bad bundle sha256 refuses
    without install, offline HTTP refusal while local list works, corrupt cache
    info/list/remove behavior, removing absent image fails.
  - `f47_fake_index_e2e_add_use_compile_prove_verify_remove`: local fake
    `.zksimg` bundle (v01 A=20 fixture + fake recipe) add → use →
    `compile hello.js` (default installed image, explicit `--image
    js-v1@0.1.0` byte-identical bundle) → `prove` → `verify --vk
    <installed>/vk.bin ...` OK → `run hello.js` on-demand receipt with
    `verify: OK` → corrupt cache blocks compile → `image add` repairs →
    `image remove` clears config default and store.
- Real official artifact-path check: `python3
  images/official_images.py --check` PASS for `js-v1@0.1.0`
  (`image_id=4004b3f9…e28a`); `python3 images/image_bundle.py --image js-v1
  --output /tmp/f47-official.zksimg` → 252,735 B bundle (14 entries, sha256
  `ce23da75…992a4f`); importing it with a temporary local index verified all
  component hashes, installed under a temporary HOME, `image info` reported
  `installed: yes`, `use`/`remove` worked. No tracked image/build outputs were
  changed.
- Existing gates: `cargo test --release --offline -p zks-prover` (25), `-p
  zks-sdk --test sdk` (9), `-p zks --test cli` (11), compiler suites
  (`zkvm-receipt`, `zkvm-registry`, `zkvm-backend`) PASS; `node
  compiler/tools/vector-runner.mjs` PASS 102/102; `node
  compiler/tools/v05-release-gate.mjs` PASS mandatory 10/10 (F-05b/P-02 remain
  explicitly gated/pending and not counted); pinned `verifier/verifier.wasm`
  sha256 `3e1f19c39e9ac46a062717cf55c58edb242bca53670e86077a32f18b0ebb54a3`
  unchanged (756,004 B).
- No protocol/receipt/proof/circuit/layout/manifest-schema/image-byte/verifier
  change; custom/local builds are not registry-checked; F-05b stays gated.

**Current (0.3.0 / F-54a):** the official record was refreshed to
`js-v1@0.1.1` / `image-js-v1-0.1.1` (`artifact_hash=06b6add0…`, same
`image_id=4004b3f9…e28a`, ELF `f9d799a1…`, vk `088de8c4…`);
`python3 images/official_images.py --check` PASS. The `js-v1@0.1.0` strings
above are F-46/F-47 historical evidence and test fixture labels.
