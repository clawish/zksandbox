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
