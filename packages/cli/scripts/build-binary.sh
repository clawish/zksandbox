#!/usr/bin/env bash
# Build the native `zks` host CLI and stage it into the package's platform
# directory. No runtime download: this package bundles the built binary.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
PKG="$(cd "$HERE/.." && pwd)"
ROOT="$(cd "$PKG/../.." && pwd)"

case "$(uname -s)-$(uname -m)" in
  Linux-x86_64) PLATFORM="linux-x64" ;;
  *)
    echo "build-binary: unsupported host $(uname -s)-$(uname -m); this release ships Linux x64" >&2
    exit 1
    ;;
esac

(cd "$ROOT/engine" && CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-1}" cargo build --locked --release -p zks)
DEST="$PKG/vendor/$PLATFORM"
mkdir -p "$DEST"
cp "$ROOT/engine/target/release/zks" "$DEST/zks"
chmod 0755 "$DEST/zks"
echo "built $DEST/zks ($(wc -c < "$DEST/zks") bytes)"
