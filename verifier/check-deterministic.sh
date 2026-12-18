#!/usr/bin/env bash
# F-08d reproducibility gate: a clean default-target rebuild, a fresh separate
# target-dir rebuild, and a clean second-checkout-path rebuild (fresh target dir)
# must all be byte-identical to the committed verifier/verifier.wasm.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
REPO="$(cd "$HERE/.." && pwd)"
TMP="$(mktemp -d)"
cleanup() {
  # Restore the tracked artifact even if a comparison fails.
  cp "$TMP/committed.wasm" "$HERE/verifier.wasm" 2>/dev/null || true
  rm -rf "$TMP"
}
trap cleanup EXIT
cp "$HERE/verifier.wasm" "$TMP/committed.wasm"

echo "== clean rebuild (repo path, default target) =="
rm -rf "$HERE/target"
(cd "$HERE" && ./build.sh)
cmp "$TMP/committed.wasm" "$HERE/verifier.wasm"

echo "== clean rebuild (repo path, separate target dir) =="
(cd "$HERE" && CARGO_TARGET_DIR="$TMP/target-repo" ./build.sh)
cmp "$TMP/committed.wasm" "$HERE/verifier.wasm"

echo "== clean rebuild (second checkout path, fresh target dir) =="
mkdir -p "$TMP/checkout2"
git -C "$REPO" archive HEAD | tar -x -C "$TMP/checkout2"
(cd "$TMP/checkout2/verifier" && CARGO_TARGET_DIR="$TMP/target-checkout2" ./build.sh)
cmp "$TMP/committed.wasm" "$TMP/checkout2/verifier/verifier.wasm"

echo "DETERMINISTIC BUILD PASS: $(sha256sum "$TMP/committed.wasm" | awk '{print $1}')"
