# F-45 — cross-host build determinism (F-44 finding)

**Status:** DONE 2026-12-23. **Type:** build-recipe determinism fix; no wire,
receipt, circuit, layout, manifest-schema, proof-format, verifier or tracked-image
change.

## F-45a — diagnosis

### Observed cross-host diff (`examples/credit-transfer-batch/script.js`, same commit)

| item | 12 GiB WSL2 host (agent) | 8 GiB box | delta |
|---|---:|---:|---:|
| `clang-20 --version` | Ubuntu clang 20.1.2 (0ubuntu1~24.04.3) | clang-18 symlinked as `clang-20` | different codegen |
| `ld.lld --version` | Ubuntu LLD 20.1.2 | lld from the clang-18 install | different linker |
| bundle bytes | 20,139,175 | 20,139,527 | **+352** |
| `runtime.elf` bytes | 1,835,696 | 1,835,728 | +32 |
| `artifact.bin` bytes | 1,836,108 | 1,836,140 | +32 |
| `manifest.json` bytes | 10,978,481 | 10,978,673 | +192 (`verifying_key` hex grows 96 B) |
| `vk.bin` bytes | 5,488,798 | 5,488,894 | +96 (8 more 12-byte code-map entries) |
| `image_id` | `81d30536…b6983726` | `6d5e7e43…` | changes with manifest/vk |
| proof bytes / sha256 | 569,142 B `8cc3689c…4ff64d9` | 571,414 B `32e1d161…` | changes with vk/artifact |

The exact arithmetic `2*32 + 96 + 192 = 352` accounts for every bundle byte. The
same 352 B bundle delta appeared earlier for `echo` and `credit-transfer`, so it
is a fixed runtime-code difference, not a script-lowering difference.

### Candidate tests (all run on the agent host)

- **Toolchain version (root cause):** re-running the same recipe with a wrapper
  `/tmp/clang18wrap/clang-20` that invokes the host's `/home/tauora/clang+llvm-18.1.8.../clang-18`
  and its `ld.lld` produced bundle **20,139,527 B** and `vk.bin` **5,488,894 B** —
  exactly the box's sizes, with ELF `+32 B` / artifact `+32 B` / manifest `+192 B`
  / vk `+96 B`. Exact file hashes differ from the box only because this local
  clang-18 is upstream 18.1.8 while the box's distro clang-18 is a different
  build; the size/code-map phenotype and cause are identical. This matches the
  earlier P-04 environment note that the 8 GB box carries clang-18 symlinked as
  `clang-20`.
- **Node version:** `lower.mjs` on the example script produces byte-identical
  WASM under Node v22.22.0, v26.5.0 and the fnm Node v24.18.0
  (84,132 B sha256 `b608fc9a…dfdc197e3`); Node is not the cause.
- **Checkout path / environment:** `images/js-v1/build.sh` already remaps the
  Rust runtime source and sysroot paths to canonical strings; the remaining
  host-dependent input was the C compiler/linker selected by the unpinned
  `clang-20` name (not its version). Rust is pinned by `rust-toolchain.toml`
  (`rustc 1.100.1 (20ddd0171 2026-11-25)`), `compiler/Cargo.lock` and
  `compiler/tools/parser` (Acorn 8.19.0).
- **Root cause:** the recipe and CI invoked `clang-20`/`ld.lld` by name without
  verifying the actual tool version. A host where `clang-20` aliases clang-18
  silently produced a different runtime ELF, hence different `vk.bin`,
  `image_id` and proof bytes, while behavior (`T`, output, verify) stayed
  correct.

### Fix direction

Pin the exact image-build toolchain identity (`rustc`, `cargo`, `clang`, `lld`)
in `compiler/toolchain-versions.json` and enforce it before compiling in every
`images/*/build.sh` and in CI; allow `ZKVM_CLANG` override for a correctly
versioned compiler installed outside `PATH`; sanitize inherited Cargo/Rust
environment flags; and add two-checkout clean-build reproducibility script.
The box must point at a real clang/lld 20.1.2 (or let the preflight fail loudly)
rather than alias clang-18.

## F-45b — fix (committed)

- **Toolchain pin/preflight:** `compiler/toolchain-versions.json` pins exact
  `rustc 1.100.1 (20ddd0171 2026-11-25)`, `cargo 1.100.1 (3acc79c0c 2026-11-05)`,
  `Ubuntu clang version 20.1.2 (0ubuntu1~24.04.3)` and
  `Ubuntu LLD 20.1.2 (compatible with GNU linkers)`. `images/check-toolchain.sh`
  is sourced by every `images/*/build.sh` and run in CI `v01`/`v05` after the
  apt install steps; it resolves `ld.lld` through the selected clang
  (`-print-prog-name=ld.lld`), compares exact versions, and fails before
  compiling with a clear message. `ZKVM_CLANG=/path/to/clang-20` selects a
  correctly versioned compiler outside `PATH`. It also clears inherited Cargo
  rustflags/wrapper variables, sets `LC_ALL=C`, `TZ=UTC`, `CARGO_INCREMENTAL=0`.
  Running it against the clang-18 wrapper on this host refuses as intended:
  `clang required: Ubuntu clang version 20.1.2 ...; found ...: clang version 18.1.8`.
- **Checkout-path independence:** while testing two clean paths, a second
  determinism issue surfaced: Cargo hashes the `RUSTFLAGS` string and local
  path-package IDs into crate metadata. Passing the dynamic
  `--remap-path-prefix=$ROOT=...` in `RUSTFLAGS` made a different checkout path
  change the metadata hash and ELF code layout even with the same compiler.
  `images/js-v1/build.sh` now keeps the Cargo-visible `RUSTFLAGS` string fixed to
  the canonical self-remaps, uses `images/rustc-remap-wrapper.sh` to add the
  actual checkout/sysroot path remaps outside Cargo metadata and normalize the
  two local crates' `-C metadata` to the canonical pins in
  `compiler/toolchain-versions.json` (`zkvm_runtime=fb48d18919fe9536`,
  `zkvm_runtime_abi=091665ddabe2b31a`), preserving the tracked hello pin
  (`image_id 4004b3f9…`, runtime ELF `f9d799a1…`, vk `088de8c4…`).
- **Repro test:** `images/check-build-repro.sh` archives HEAD into two unrelated
  paths with fresh Cargo targets, different `TMPDIR`/`PWD`/`TZ`/hostile
  `RUSTFLAGS`, builds `zks`, compiles/proves/verifies a fixed example and checks
  the pinned hello ELF/manifest/vk/artifact/region. Echo run result:
  ```
  F45 REPRO PASS: example=echo proof=1
    bundle sha256=c7f4210f5ba7d9803b944013a4af58f443aed7c8930ed1cbb805fc3ae8e6ecbd bytes=138661
    vk     sha256=117e0a1404f9376aad92a71db6bde696fbe9c22c76277b9942de4187c64eb834 bytes=36814
    pinned runtime.elf sha256=f9d799a13586d3e6d0c1a668d8210eab052895c5bf878a86f1bd1a1fbc1517cc bytes=13680
    pinned manifest sha256=1550d89840480ce651c49af9f460c6ae0741b5b4f2fc9c0c216554bb45b06917
    proof  sha256=ebf66424f0e81b00043205f40ae4592c10c9b1bf7b434d807c020b44e1538549 bytes=246686
  ```
  Clean batch compile-only run (`images/check-build-repro.sh
  credit-transfer-batch --no-proof`): bundle `4765f61c…353566` 20,139,175 B,
  vk `9e1d3179…4102b2` 5,488,798 B, same pinned ELF/manifest.
- **Second host:** the 8 GB box's old build was the clang-18 alias; with the
  fixed recipe it will fail the preflight unless it points `clang-20` (or
  `ZKVM_CLANG`) at real clang/lld 20.1.2. The toolchain pin makes such a host
  fail loudly instead of emitting mixed hashes; F-05b remains gated on both-host
  CI reproducibility. This host's two clean paths reproduce exact bytes above.

## F-45c — evidence alignment (declared host)

Declared host for F-25/F-40/F-44 tables: 12 GiB WSL2 x86_64, Ubuntu clang/lld
20.1.2, rustc/cargo 1.100.1, Node 26.5.0 (lowering WASM byte-identical across
Node 22.22/24.18/26.5). Regenerated/labeled evidence:

| evidence | artifact | declared-host value |
|---|---|---:|
| F-25 echo (manager off/on, T=8,192) | proof 246,686 B | `ebf66424f0e81b00043205f40ae4592c10c9b1bf7b434d807c020b44e1538549` |
| F-25 credit-transfer (T=262,144) | proof 471,270 B | `9d0871ad5263aef7c1ce6d5b709a48e55521419d78cd84c8685b7ea90a41ba1c` |
| F-40 echo / credit-transfer | same declared-host proofs | unchanged evidence traces/stats; off-on byte-identical, verify OK |
| F-44 batch (T=1,048,576) | bundle 20,139,175 B / vk 5,488,798 B / proof 569,142 B | bundle `4765f61c…353566`, vk `9e1d3179…4102b2`, image `81d30536…83726`, proof `8cc3689c…4ff64d9` |

`spec/notes/f25-host-memory-manager.md`, `spec/notes/p03-out-of-core.md`
(production addendum), `spec/notes/f40-tenant-housekeeping.md`,
`spec/notes/f44-large-example.md`, `examples/README.md`,
`examples/credit-transfer-batch/README.md`, `TASKS.md` and `tasks/PLAN.md`
carry this one declared-host alignment; the old box values are labeled only in
this diagnosis history and are not mixed into the evidence tables.

Verification: `zks verify` OK for declared-host echo/credit-transfer/batch
proofs; `cargo test --release --offline -p zks --test cli`; vector runner
PASS 102/102; V-05 release gate PASS mandatory 10/10 with pinned verifier wasm
`3e1f19c3…`. No wire/receipt/circuit/layout/manifest-schema/verifier change;
no tracked image pin changed; F-05b remains gated.
