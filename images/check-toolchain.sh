#!/usr/bin/env bash
# F-45 image-build toolchain preflight. Sourced by every images/*/build.sh and
# runnable directly (CI). Byte-identical image/vk/proof builds require the exact
# compiler/linker/rustc versions pinned in compiler/toolchain-versions.json;
# a differently-named compiler symlink (e.g. clang-18 installed as clang-20)
# must fail loudly instead of silently producing different ELF/vk/proof bytes.
set -euo pipefail
_ROOTA="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
_PINS="$_ROOTA/compiler/toolchain-versions.json"
if [ ! -f "$_PINS" ]; then
  echo "image build toolchain error: missing $_PINS" >&2
  exit 1
fi
if [ -z "${PYTHON:-}" ]; then PYTHON=python3; fi
eval "$("$PYTHON" - "$_PINS" <<'PY'
import json, shlex, sys
d = json.load(open(sys.argv[1]))
for key in ("rustc", "cargo", "clang", "lld"):
    print(f"F45_EXPECTED_{key.upper()}={shlex.quote(d[key])}")
for key, val in d.get("abi_crate_metadata", {}).items():
    print(f"export F45_META_{key.upper()}={shlex.quote(val)}")
PY
)"

_clang_req="${ZKVM_CLANG:-clang-20}"
_clang_bin="$(command -v "$_clang_req" 2>/dev/null || true)"
_fail() {
  echo "image build toolchain mismatch (F-45):" >&2
  echo "  $1" >&2
  echo "  required pinned versions are in compiler/toolchain-versions.json" >&2
  echo "  set ZKVM_CLANG=/path/to/clang-20 to select a different clang binary" >&2
  exit 1
}
if [ -z "$_clang_bin" ] || [ ! -x "$_clang_bin" ]; then
  _fail "clang command '$_clang_req' not found or not executable"
fi
_got_clang="$("$_clang_bin" --version | head -n 1)"
if [ "$_got_clang" != "$F45_EXPECTED_CLANG" ]; then
  _fail "clang required: $F45_EXPECTED_CLANG; found ($_clang_bin): $_got_clang"
fi
_got_rustc="$(rustc --version)"
if [ "$_got_rustc" != "$F45_EXPECTED_RUSTC" ]; then
  _fail "rustc required: $F45_EXPECTED_RUSTC; found: $_got_rustc"
fi
_got_cargo="$(cargo --version)"
if [ "$_got_cargo" != "$F45_EXPECTED_CARGO" ]; then
  _fail "cargo required: $F45_EXPECTED_CARGO; found: $_got_cargo"
fi
_lld_prog="$("$_clang_bin" -print-prog-name=ld.lld 2>/dev/null || true)"
if [ -z "$_lld_prog" ]; then
  _fail "clang ($_clang_bin) cannot resolve ld.lld (-print-prog-name=ld.lld)"
fi
case "$_lld_prog" in
  /*) _lld_bin="$_lld_prog" ;;
  *) _lld_bin="$(command -v "$_lld_prog" 2>/dev/null || true)" ;;
esac
if [ -z "$_lld_bin" ] || [ ! -x "$_lld_bin" ]; then
  _fail "ld.lld '$_lld_prog' not found or not executable"
fi
_got_lld="$("$_lld_bin" --version | head -n 1)"
if [ "$_got_lld" != "$F45_EXPECTED_LLD" ]; then
  _fail "lld required: $F45_EXPECTED_LLD; found ($_lld_bin): $_got_lld"
fi
IMAGE_CLANG="$_clang_bin"
export IMAGE_CLANG
# Keep image builds independent of caller Cargo/compiler environment.
unset RUSTFLAGS CARGO_ENCODED_RUSTFLAGS CARGO_BUILD_RUSTFLAGS RUSTC_WRAPPER RUSTC_WORKSPACE_WRAPPER || true
export LC_ALL=C TZ=UTC CARGO_INCREMENTAL=0
if [ "${BASH_SOURCE[0]}" = "$0" ]; then
  echo "image build toolchain OK: $_got_clang; $_got_lld; $_got_rustc"
fi
