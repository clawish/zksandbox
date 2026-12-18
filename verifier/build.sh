#!/usr/bin/env bash
# F-08 deterministic wasm build for the zksandbox verifier core.
# Requires Node only for the harnesses; wasm build uses Rust pinned by the root
# rust-toolchain.toml with the wasm32-unknown-unknown rust-std target installed.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
REPO="$(cd "$HERE/.." && pwd)"
CARGO_HOME_DIR="${CARGO_HOME:-$HOME/.cargo}"
export RUSTFLAGS="${RUSTFLAGS:-} --remap-path-prefix=$REPO=/zkroot --remap-path-prefix=$REPO/backend/crates/om-prover=/zkroot/backend/shared-layout --remap-path-prefix=$CARGO_HOME_DIR=/cargo"
cd "$HERE"
cargo build --release --locked --target wasm32-unknown-unknown
TARGET_DIR="${CARGO_TARGET_DIR:-$HERE/target}"
SRC="$TARGET_DIR/wasm32-unknown-unknown/release/zksandbox_verifier.wasm"
cp "$SRC" "$HERE/verifier.wasm"
chmod 0644 "$HERE/verifier.wasm"
echo "built $HERE/verifier.wasm ($(wc -c < "$HERE/verifier.wasm") bytes)"
sha256sum "$HERE/verifier.wasm"
