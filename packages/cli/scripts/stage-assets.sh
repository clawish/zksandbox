#!/usr/bin/env bash
# Stage the runtime-image compile assets needed by packaged `zks compile`/
# `zks prerun/run <script.js>` into packages/cli/assets. The normal CLI verbs
# (--help/verify/bundle prerun/run/prove/raw keygen) do not need these assets to
# run, but shipping them lets compile work after install when external build
# tools (Node, Python 3, Rust/cargo + rust-src, clang-20/lld-20) are present.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
PKG="$(cd "$HERE/.." && pwd)"
ROOT="$(cd "$PKG/../.." && pwd)"
ASSETS="$PKG/assets"

[ -f "$ROOT/compiler/tools/lower/lower.mjs" ] || { echo "stage-assets: missing compiler/tools/lower/lower.mjs; run from the zksandbox checkout" >&2; exit 1; }
[ -f "$ROOT/compiler/tools/parser/node_modules/acorn/dist/acorn.mjs" ] || {
  echo "stage-assets: compiler/tools/parser/node_modules/acorn is missing; run \`npm --prefix compiler/tools/parser ci\` first" >&2
  exit 1
}

rm -rf "$ASSETS"
mkdir -p "$ASSETS/compiler/tools/parser/node_modules" "$ASSETS/images" "$ASSETS/engine/guest"

# Compiler workspace sources needed by `cargo run -p zkvm-bridge --example emit_asm`
# and runtime-ABI cargo builds; omit tests/target/caches.
mkdir -p "$ASSETS/compiler/crates" "$ASSETS/compiler/tools/lower" "$ASSETS/compiler/tools/parser"
cp "$ROOT/compiler/Cargo.toml" "$ROOT/compiler/Cargo.lock" "$ROOT/compiler/tool-versions.json" "$ASSETS/compiler/"
tar -C "$ROOT/compiler/crates" \
  --exclude='target' --exclude='*/target' --exclude='tests' --exclude='*/tests' \
  --exclude='__pycache__' --exclude='*.pyc' -cf - . | tar -C "$ASSETS/compiler/crates" -xf -
cp "$ROOT/compiler/tools/lower/lower.mjs" "$ASSETS/compiler/tools/lower/lower.mjs"
cp "$ROOT/compiler/tools/parser/package.json" "$ROOT/compiler/tools/parser/package-lock.json" "$ASSETS/compiler/tools/parser/"
cp -R "$ROOT/compiler/tools/parser/node_modules/acorn" "$ASSETS/compiler/tools/parser/node_modules/acorn"

# Official image index + record (F-47 image manager defaults; local/offline).
cp "$ROOT/images/official-images.json" "$ASSETS/images/"
cp "$ROOT/images/OFFICIAL_IMAGES.md" "$ASSETS/images/"
# Image-build helper scripts sourced/invoked by the recipes (packaged compile):
# the remap wrapper is required by every js-v1* build; the toolchain preflight is
# required only for OFFICIAL_IMAGE_BUILD=1 but ships with the same helpers.
cp "$ROOT/images/check-toolchain.sh" "$ROOT/images/rustc-remap-wrapper.sh" "$ASSETS/images/"
chmod +x "$ASSETS/images/check-toolchain.sh" "$ASSETS/images/rustc-remap-wrapper.sh"

# All runtime-image recipes/assets (source only; no build output/tests/READMEs).
for img in "$ROOT"/images/*; do
  [ -f "$img/build.sh" ] || continue
  name="$(basename "$img")"
  mkdir -p "$ASSETS/images/$name"
  tar -C "$img" \
    --exclude='build' --exclude='target' --exclude='*/target' \
    --exclude='__pycache__' --exclude='*.pyc' \
    --exclude='README.md' --exclude='test_*.py' \
    -cf - . | tar -C "$ASSETS/images/$name" -xf -
done

# Engine workspace manifests/sources: compiler's zkvm-backend crate path-depends
# on engine/crates/zks-sdk, so Cargo needs the engine workspace metadata/source
# (not its build outputs or tests/examples).
mkdir -p "$ASSETS/engine/crates"
cp "$ROOT/engine/Cargo.toml" "$ROOT/engine/Cargo.lock" "$ASSETS/engine/"
tar -C "$ROOT/engine/crates" \
  --exclude='target' --exclude='*/target' --exclude='tests' --exclude='*/tests' \
  --exclude='examples' --exclude='*/examples' --exclude='__pycache__' --exclude='*.pyc' \
  -cf - . | tar -C "$ASSETS/engine/crates" -xf -

# Guest runtime-ABI headers/startup stub linked by image recipes.
tar -C "$ROOT" -cf - engine/guest/rt engine/guest/link.ld | tar -C "$ASSETS" -xf -

# Toolchain pin sits above compiler/ and images/*/runtime-abi/ in the staged root.
mkdir -p "$(dirname "$ASSETS/rust-toolchain.toml")"
cp "$ROOT/rust-toolchain.toml" "$ASSETS/rust-toolchain.toml"
