#!/usr/bin/env bash
# Local packaging gate: npm pack, clean-directory install of the tarball, and
# smoke `zks --help`, `verify`, bundle run, and (when external compile tools
# are present) packaged `zks compile` + `prerun`. Does not publish.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
PKG="$(cd "$HERE/.." && pwd)"
ROOT="$(cd "$PKG/../.." && pwd)"
TMP="$(mktemp -d "${TMPDIR:-/tmp}/zksandbox-cli-verify-XXXXXX")"
cleanup() { rm -rf "$TMP"; }
trap cleanup EXIT

if [ "${SKIP_COMPILE:-0}" != "1" ]; then
  if ! command -v cargo >/dev/null || ! command -v clang-20 >/dev/null || ! command -v python3 >/dev/null; then
    echo "verify-package: external compile tools missing; set SKIP_COMPILE=1 to skip packaged zks compile smoke" >&2
    exit 1
  fi
fi

(cd "$PKG" && npm pack --pack-destination "$TMP" >/dev/null)
TGZ="$(find "$TMP" -maxdepth 1 -name 'zksandbox-cli-*.tgz' -print -quit)"
[ -n "$TGZ" ] || { echo "verify-package: npm pack produced no tarball" >&2; exit 1; }
echo "packed: $(basename "$TGZ") sha256=$(sha256sum "$TGZ" | awk '{print $1}')"

# Guard tarball contents: only package files; no targets/probes/credentials tests.
if tar -tzf "$TGZ" | grep -Eq '(^|/)(target|probes|fixtures|credentials|__pycache__)(/|$)|\.pyc$|test_[^/]*\.py$'; then
  echo "verify-package: tarball contains forbidden paths" >&2
  tar -tzf "$TGZ" | grep -E '(^|/)(target|probes|fixtures|credentials|__pycache__)(/|$)|\.pyc$|test_[^/]*\.py$' >&2
  exit 1
fi

# Packaged compile needs the image-build helper scripts staged by prepare-package.
for f in assets/images/rustc-remap-wrapper.sh assets/images/check-toolchain.sh; do
  tar -tzf "$TGZ" | grep -qx "package/$f" || { echo "verify-package: tarball missing $f" >&2; exit 1; }
done

CLEAN="$TMP/clean"
mkdir -p "$CLEAN/fixtures"
(cd "$CLEAN" && npm init -y >/dev/null 2>&1 && npm install --offline --no-audit --no-fund "$TGZ" >/dev/null)
ZKS="$CLEAN/node_modules/.bin/zks"
[ -x "$ZKS" ] || { echo "verify-package: installed bin missing" >&2; exit 1; }

(cd "$CLEAN" && env -u ZKS_ROOT "$ZKS" --help >/dev/null)
cp "$ROOT/examples/echo/echo.vk" "$ROOT/examples/echo/echo.instance" "$ROOT/examples/echo/echo.proof" "$CLEAN/fixtures/"
VERIFY_OUT="$(cd "$CLEAN" && env -u ZKS_ROOT "$ZKS" verify --vk fixtures/echo.vk --instance fixtures/echo.instance --proof fixtures/echo.proof)"
[ "$VERIFY_OUT" = "OK" ] || { echo "verify-package: verify output $VERIFY_OUT" >&2; exit 1; }
echo "smoke: zks --help OK; verify OK"

if [ "${SKIP_COMPILE:-0}" != "1" ]; then
  printf 'const input = readInput(); __call("output.write", [input]);\n' > "$CLEAN/echo.js"
  (cd "$CLEAN" && env -u ZKS_ROOT CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-1}" "$ZKS" compile echo.js -o "$CLEAN/echo.zks" >/dev/null)
  (cd "$CLEAN" && env -u ZKS_ROOT "$ZKS" prerun "$CLEAN/echo.zks" --input "hello packaged" > "$CLEAN/prerun.txt")
  grep -q '^PRERUN / NO PROOF' "$CLEAN/prerun.txt"
  grep -q '^T: ' "$CLEAN/prerun.txt"
  grep -q '68656c6c6f207061636b61676564' "$CLEAN/prerun.txt"
  echo "smoke: packaged zks compile OK; bundle prerun OK"
fi
