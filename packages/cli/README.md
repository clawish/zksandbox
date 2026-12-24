# @zksandbox/cli

Standalone host CLI for [zksandbox](https://github.com/clawish/zksandbox): compile, run,
prove, and verify provable programs, and return canonical receipts.

This package installs the `zks` command. It is an independent zksandbox package under the
`@zksandbox` scope.

## Install

```sh
npm install -g @zksandbox/cli
zks --help
zks --version
```

The release currently ships a **bundled Linux x64 native binary** (`vendor/linux-x64/zks`)
and the matching compile assets, including the official image index
(`assets/images/official-images.json`). It does not download a binary or touch the network
at runtime, except an explicit `zks image add` of an http(s) image bundle (local bundles and
all other commands are offline). Normal CLI operations (`--help`, `verify`, running/proving
`.zks` bundles, raw `keygen`/`prove --vk --elf`/`run --elf`) need only **Node.js >= 20** and
the bundled binary.

### Compile requirements

`zks compile` and compile-on-demand script runs (`zks run <script.js>`, `zks prove
<script.js>`) execute the packaged runtime-image build recipes from `assets/`. The package
ships the scripts, Node lowerer/parser, compiler bridge sources, guest runtime headers, and
image profiles, but the external build tools are not bundled:

- **Node.js >= 20** (packaged `acorn` parser is included)
- **Python 3**
- **Rust** with the `rust-src` component and Cargo (the pinned
  `rust-toolchain.toml` is included; an uncached Cargo environment may need access to
  crates.io for the build dependencies)
- a C compiler/linker for the RV64IM guest ELF: `clang-20` (preferred), falling back to
  `clang`, with LLD (e.g. `/usr/bin/ld.lld-20` or the toolchain's `ld.lld`)
- write access to the installed package assets for Cargo build caches during compilation

A custom build with whatever toolchain is available works normally and is verified with
the `vk` generated with its own bundle; its `image_id` and proof bytes may differ from the
official reference. The official image record (`images/OFFICIAL_IMAGES.md`) pins exact
Ubuntu clang/lld 20.1.2 + rustc 1.100.1 (`compiler/toolchain-versions.json`,
`OFFICIAL_IMAGE_BUILD=1`). Missing tools fail with the build script's error; there is no
hidden download fallback.
`zks doctor` reports host memory, the image profile, the compile toolchain, and the
always-on host memory manager's effective `[memory] ram/scratch/scratch_dir` config
(with source), scratch free space, pool capacity and live/peak accounting. Configure
the pool in `.zksandbox/config.toml`/`~/.zksandbox/config.toml` or with
`--config`/`--ram`/`--scratch` (zero config uses defaults `ram=1g`, `scratch=2g`;
`zks init` writes an optional template).

### Official image manager (`zks image`, 0.3)

The bundled `js-v1` profile is the offline default. The package also ships the official
image index; `zks image list` shows official entries (`image_id`, language, size,
installed/default), `zks image add js-v1@0.1.0` downloads and hash-verifies the release
image bundle (or a local `file://`/path bundle via `--index`), installing under
`~/.zksandbox/images/<image>/<release>/`. `zks image use js-v1@0.1.0` writes
`[image] default` in `~/.zksandbox/config.toml` so `zks compile`/`run`/`prove`/`prerun`
use the installed image unless `--image <profile|name@release>` overrides; `zks image
info` inspects installed/index state and `zks image remove` removes it and clears the
selection. `--offline` (or `ZKS_IMAGE_OFFLINE=1`) refuses network fetches while local
bundles/indexes still work. Custom/local builds are neither checked against nor forced
through the official image registry. See [`docs/cli.md`](https://github.com/clawish/zksandbox/blob/develop/docs/cli.md).

## Updating and uninstalling

```sh
npm install -g @zksandbox/cli@latest   # upgrade to the latest release
zks --version
npm uninstall -g @zksandbox/cli        # remove
```

There is no built-in self-update; each release is installed through npm.

## Usage

```sh
zks doctor
zks compile script.js -o hello.zks
zks prerun hello.zks --input "hello"             # real execute/trace; prints T; no proof/receipt
zks run hello.zks --input "hello" --out hello.receipt.json
zks prove hello.zks --out hello.proof --instance hello.instance
zks verify --vk hello.vk --instance hello.instance --proof hello.proof
```

`zks run` executes, proves, verifies, and derives the canonical v2 receipt by default;
`zks prerun` executes and traces locally, prints the result and exact padded `T`, and
produces no proof or receipt; `zks run --max-t <n>` refuses before proving when `T` exceeds
the cap. Raw escape-hatch verbs (`keygen`, `prove --vk --elf`, `run --elf`) are
kept. See the [CLI reference](https://github.com/clawish/zksandbox/blob/develop/docs/cli.md)
for every option, bundle format, and suffix rule.

## Package contents

- `bin/zks.js` — Node launcher that locates the bundled binary and sets `ZKS_ROOT` to the
  packaged assets (override with `ZKS_ROOT` if desired)
- `vendor/linux-x64/zks` — prebuilt host CLI binary
- `assets/` — runtime-image recipes, official image index (`assets/images/official-images.json`), and the encoder/compiler/guest assets used by compile
- `LICENSE`, `NOTICE`, this README

## Versioning and publishing

The package version is linked to the engine workspace version by
`scripts/version.mjs --check`; `npm pack`/`prepack` validates the linkage, stages assets,
and builds the bundled binary from `engine/`. Publishing is automated only on pushes/merges
to `main` by `.github/workflows/publish.yml` (skips an already-published version; uses the
`NPM_TOKEN` secret or npm Trusted Publishing OIDC with `--provenance --access public`).
Local `npm pack` is a dry-run/packaging check and does not publish.

MIT licensed; provenance/lineage attribution is in `NOTICE`.
