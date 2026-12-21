# F-29 — npm packaging (`@zksandbox/cli`)

**Status:** PREPARED 2026-12-22 — F-29a package skeleton/local pack done;
F-29c publish workflow prepared but **not published** (owner GO + merge/push to
`main` required); F-29b `@zksandbox/verifier` remains later. No protocol,
layout, wire, image-id, `backend.id`, or receipt change.

## Package

- Location: [`packages/cli/`](../../packages/cli/) — `name: @zksandbox/cli`,
  `version: 0.1.0`, `license: MIT`, `publishConfig.access: public`,
  `bin.zks: bin/zks.js`, `engines.node >=26`, `os: ["linux"]`, `cpu: ["x64"]`,
  `files: ["bin","vendor","assets","README.md","LICENSE","NOTICE"]`, repo URL
  and metadata standalone/neutral (no Clawish branding; provenance/lineage only
  in `NOTICE`).
- Version linkage: `packages/cli/scripts/version.mjs --check` asserts
  `package.json` version equals `engine/crates/zks/Cargo.toml` (0.1.0), and
  fails if an `engine/Cargo.toml` `workspace.package.version` disagrees; `--sync`
  updates package.json from the engine source. `prepack` runs `--check`.
- Delivery design: **bundled prebuilt Linux x64 native binary + packaged compile
  assets** inside the CLI package. No per-platform optional packages and no
  network/download fallback at runtime.
  - `bin/zks.js` is a Node launcher: it picks
    `vendor/<platform>-<arch>/zks` (currently `vendor/linux-x64/zks`), sets
    `ZKS_ROOT` to the packaged `assets/` unless the user supplied one, and
    passes stdio/args/exit code through. Missing platform binaries fail clearly.
  - `scripts/build-binary.sh` builds `cargo build --locked --release -p zks`
    from `engine/` and stages the binary into `vendor/linux-x64/zks`; it runs at
    pack/publish time (also used by `prepack`), not at runtime.
  - `scripts/stage-assets.sh` stages the compile assets under `assets/`:
    compiler workspace sources (`Cargo.toml/Cargo.lock`, crates without
    tests/examples or build output), `compiler/tools/lower/lower.mjs` with the
    pinned `acorn` parser, runtime-image recipes/manifests/runtime-ABI sources
    (no build outputs, tests, or READMEs), engine workspace manifests/sources
    required by compiler Cargo metadata, `engine/guest/rt`+`link.ld`, and
    `rust-toolchain.toml`.
  - `engine/crates/zks/src/main.rs`'s `compile_script` now runs the image build
    script with `current_dir(root)` so `rustc`/Cargo find the staged
    `rust-toolchain.toml` even when `zks compile` is invoked from outside the
    package directory; relative user paths are canonicalized before the child
    runs and outputs still resolve against the caller's cwd. No CLI surface or
    protocol change.
- External requirements:
  - `zks --help`, `zks verify`, bundle/script `.zks` run/prove, and raw
    `keygen`/`prove`/`verify`/`run --elf`: **Node.js >= 26** plus the bundled
    binary/assets; no Rust/cargo and no repo checkout.
  - `zks compile`, `zks run <script.js>`, `zks prove <script.js>`: additionally
    **Python 3**, **Rust 1.100.1 with `rust-src` and Cargo** (cached crates or
    crates.io access when uncached), and **clang-20/lld-20**; the installed
    package asset directory must be writable for Cargo build caches. Missing
    tools fail with the recipe's error; `zks doctor` reports the toolchain.

## Publish workflow

`.github/workflows/publish.yml` remains the only publish path: push/merge to
`main` (or manual workflow_dispatch), version-skip if the version is already on
npm, `NPM_TOKEN` secret for first publish or Trusted Publishing OIDC when the
secret is removed, and `npm publish --provenance --access public`. Updated for
F-29: install Rust `1.100.1`, run `npm --prefix compiler/tools/parser ci`,
`npm --prefix packages/cli run prepare-package` to build the bundled binary
and stage assets, then `(cd packages/cli && npm pack --dry-run)` and publish
from `packages/cli`. No secret/token changes; nothing was merged to `main` or
published by this task.

## Verification (2026-12-22)

- `node packages/cli/scripts/version.mjs --check`:
  `version: @zksandbox/cli@0.1.0 matches engine/crates/zks 0.1.0`.
- `(cd packages/cli && npm pack --dry-run)`: PASS, only intended files (212 files,
  no `target/`, `probes/`, fixtures, credentials, `__pycache__`/`.pyc`, or
  tests). Package size **2.6 MB**, unpacked **9.2 MB**.
- `CARGO_BUILD_JOBS=1 npm --prefix packages/cli run verify-package`: PASS
  (packs tarball, rejects forbidden paths, installs offline in a clean temp
  dir, `zks --help`, `zks verify` -> `OK`, packaged `zks compile`, bundle
  `zks run --no-prove` output hex
  `68656c6c6f207061636b61676564` = `hello packaged`).
  Tarball `zksandbox-cli-0.1.0.tgz`: shasum
  `e6386b718d7f06c6f7ce0fd6f18fb06512ae1105`, sha256
  `19489463e14809d8a98f66c6a1c6fafc41fe38d41afb5bcdceb3b0789cd93f03`,
  integrity `sha512-/hhgKJtJV8KRm...iiNBeiR+ksLxQ==`.
- Manual clean-dir install smoke outside the repo (`/tmp/f29-clean`, no
  `ZKS_ROOT`):
  - `zks --help` OK.
  - `zks verify` against copied `examples/echo` vk/instance/proof -> `OK`.
  - Packaged `zks compile echo.js -o echo.zks` (with external build tools):
    `image_id=e7cfe70f…`, `artifact_hash=2cd8c6af…`, bundle 138,661 B;
    `zks run echo.zks --input 'hello packaged' --no-prove` -> status `OK`,
    exit 0, output_len 14, hex `68656c6c6f207061636b61676564`.
  - Compile-on-demand `zks run echo.js --input 'hello on demand' --no-prove` ->
    status `OK`, exit 0, output_len 15, hex
    `68656c6c6f206f6e2064656d616e64`.
  - Raw `zks keygen --elf ok/guest.elf ... --pcs ligerito --profile
    provable-120 --hash sha384 --ram-log-words 11 --input-log-words 8
    --output-log-words 8` -> vk 370 B digest `4429cea0…`; raw `zks prove`
    against fixture region -> `T: 64`, output_len 24, proof 54,910 B; raw
    `zks verify` -> `OK`.
- `cargo test --manifest-path engine/Cargo.toml --release -p zks`: PASS (2 unit
  + 4 CLI integration tests, including compile/run and keygen/prove/verify).
- **Not done per instructions:** no `npm publish`, no registry entry, no merge
  to `main`, no release tag; F-29b verifier package remains later.
