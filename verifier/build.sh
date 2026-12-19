#!/usr/bin/env bash
# F-08 deterministic wasm build for the zksandbox verifier core.
#
# Cargo's package IDs (and therefore per-crate -C metadata/symbol ordering) embed
# the absolute checkout path of path dependencies; --remap-path-prefix only
# remaps source paths, so building in-place made function ordering checkout-path
# dependent. We therefore stage the minimal source closure at a fixed absolute
# path, build there with path remapping, and copy the resulting wasm back.
# rustc also embeds its toolchain sysroot path in panic/source metadata, so the
# sysroot is remapped as well; otherwise bytes depend on $HOME / RUSTUP_HOME.
# CARGO_TARGET_DIR is honored independently and does not affect output bytes.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
REPO="$(cd "$HERE/.." && pwd)"
CARGO_HOME_DIR="${CARGO_HOME:-$HOME/.cargo}"

# Resolve a relative CARGO_TARGET_DIR against the verifier directory (the
# directory from which cargo would normally be invoked).
if [ -n "${CARGO_TARGET_DIR:-}" ]; then
  case "$CARGO_TARGET_DIR" in
    /*) TARGET_DIR="$CARGO_TARGET_DIR" ;;
    *) TARGET_DIR="$HERE/$CARGO_TARGET_DIR" ;;
  esac
else
  TARGET_DIR="$HERE/target"
fi

# Fixed canonical build path: identical across checkouts and machines. Serialize
# concurrent invocations so two builds cannot corrupt the staging tree.
STAGE="/tmp/zksandbox-verifier-canonical-src"
LOCK="/tmp/zksandbox-verifier-canonical-src.lock"
exec 9>"$LOCK"
flock 9
rm -rf "$STAGE"
mkdir -p "$STAGE/backend" "$STAGE/compiler" "$STAGE/verifier"

# Minimal source closure required by verifier/Cargo.toml path dependencies.
cp "$REPO/rust-toolchain.toml" "$STAGE/rust-toolchain.toml"
cp "$REPO/verifier/Cargo.toml" "$REPO/verifier/Cargo.lock" "$STAGE/verifier/"
cp -R "$REPO/verifier/src" "$STAGE/verifier/src"
cp "$REPO/backend/Cargo.toml" "$STAGE/backend/"
[ -f "$REPO/backend/Cargo.lock" ] && cp "$REPO/backend/Cargo.lock" "$STAGE/backend/"
cp -R "$REPO/backend/crates" "$STAGE/backend/crates"
cp "$REPO/compiler/Cargo.toml" "$STAGE/compiler/"
[ -f "$REPO/compiler/Cargo.lock" ] && cp "$REPO/compiler/Cargo.lock" "$STAGE/compiler/"
cp -R "$REPO/compiler/crates" "$STAGE/compiler/crates"

# This build sets its own RUSTFLAGS so external flags cannot alter output bytes.
RUST_SYSROOT="$(rustc --print sysroot)"
export RUSTFLAGS="--remap-path-prefix=$STAGE=/zkroot --remap-path-prefix=$CARGO_HOME_DIR=/cargo --remap-path-prefix=$RUST_SYSROOT=/rustsys"
export CARGO_TARGET_DIR="$TARGET_DIR"
cd "$STAGE/verifier"
cargo build --release --locked --target wasm32-unknown-unknown

SRC="$TARGET_DIR/wasm32-unknown-unknown/release/zksandbox_verifier.wasm"
cp "$SRC" "$HERE/verifier.wasm"
chmod 0644 "$HERE/verifier.wasm"
echo "built $HERE/verifier.wasm ($(wc -c < "$HERE/verifier.wasm") bytes)"
sha256sum "$HERE/verifier.wasm"
