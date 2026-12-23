#!/usr/bin/env bash
# F-45 cross-checkout/clean-target build determinism check.
# Archives HEAD into two unrelated checkout paths with fresh Cargo targets,
# builds the pinned runtime image + zks from each, compiles a fixed example
# bundle, and (by default) proves + verifies it. Everything must be byte-equal.
# Usage: images/check-build-repro.sh [example] [--no-proof]
# Env:   F45_EXAMPLE (default: echo), F45_PROVE=0 to skip the proof step.
set -euo pipefail
export OFFICIAL_IMAGE_BUILD=1
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
EXAMPLE="${1:-${F45_EXAMPLE:-echo}}"
if [ "${2:-}" = "--no-proof" ]; then F45_PROVE=0; fi
PROVE="${F45_PROVE:-1}"
SEED=000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f
TMP="$(mktemp -d "${TMPDIR:-/tmp}/zks-f45-repro-XXXXXX")"
cleanup() { rm -rf "$TMP"; }
trap cleanup EXIT

# Verify the host toolchain first (same preflight every build.sh sources).
bash "$ROOT/images/check-toolchain.sh"

# Two unrelated checkout paths with different lengths and an extra nested dir.
DIRS=("$TMP/a" "$TMP/second-checkout-path/nested/b")
for i in 0 1; do
  d="${DIRS[$i]}"
  mkdir -p "$d"
  git -C "$ROOT" archive HEAD | tar -x -C "$d"
  # The pinned Acorn parser is an ignored npm install; provide it read-only.
  rm -rf "$d/compiler/tools/parser/node_modules"
  ln -s "$ROOT/compiler/tools/parser/node_modules" "$d/compiler/tools/parser/node_modules"
  # Fresh Cargo target in each checkout.
  (cd "$d/engine" && cargo build --locked --release -p zks >/tmp/f45-zks-build-$$-$i.log 2>&1) || {
    cat /tmp/f45-zks-build-$$-$i.log >&2; rm -f /tmp/f45-zks-build-$$-$i.log; exit 1; }
  rm -f /tmp/f45-zks-build-$$-$i.log
  out="$TMP/out-$i"
  mkdir -p "$out" "$TMP/tmp-$i"
  # Varied TMPDIR/PWD and hostile inherited Rust flags: build recipes must
  # sanitize these and emit identical bytes.
  (
    cd "$d"
    mkdir -p "$TMP/tmp-$i"
    env TMPDIR="$TMP/tmp-$i" LC_ALL=C.UTF-8 TZ=Asia/Tokyo RUSTFLAGS="-Cdebuginfo=2" \
      ZKS_ROOT="$d" "$d/engine/target/release/zks" compile "examples/$EXAMPLE/script.js" \
      -o "$out/bundle.zks" > "$out/compile.log"
    (bash images/js-v1/build.sh "$out/pinned" > "$out/pinned.log" 2>&1) || {
      cat "$out/pinned.log" >&2; exit 1;
    }
    cp "$d/images/js-v1/manifest.json" "$out/pinned.manifest.json"
    python3 - "$out/bundle.zks" "$out/vk.bin" <<'PY'
import struct, sys
b = open(sys.argv[1], 'rb').read()
assert b[:8] == b'ZKSBNDL\x01'
off = 10
for _ in range(struct.unpack('>H', b[8:10])[0]):
    ln = struct.unpack('>H', b[off:off+2])[0]; off += 2
    nm = b[off:off+ln].decode(); off += ln
    sz = struct.unpack('>Q', b[off:off+8])[0]; off += 8
    d = b[off:off+sz]; off += sz
    if nm == 'vk.bin':
        open(sys.argv[2], 'wb').write(d)
        break
else:
    raise SystemExit('bundle has no vk.bin')
PY
    if [ "$PROVE" = 1 ]; then
      input_args=()
      if [ -f "examples/$EXAMPLE/input.json" ]; then
        input_args=(--input-file "examples/$EXAMPLE/input.json")
      elif [ -f "examples/$EXAMPLE/input.txt" ]; then
        input_args=(--input-file "examples/$EXAMPLE/input.txt")
      fi
      "$d/engine/target/release/zks" prove "$out/bundle.zks" "${input_args[@]}" \
        --seed-hex "$SEED" --out "$out/proof.bin" --instance "$out/instance.bin" > "$out/prove.log"
      "$d/engine/target/release/zks" verify --vk "$out/vk.bin" \
        --instance "$out/instance.bin" --proof "$out/proof.bin" > "$out/verify.log"
    fi
  )
done

A="$TMP/out-0"; B="$TMP/out-1"
cmp "$A/bundle.zks" "$B/bundle.zks"
cmp "$A/vk.bin" "$B/vk.bin"
cmp "$A/pinned/runtime.elf" "$B/pinned/runtime.elf"
cmp "$A/pinned.manifest.json" "$B/pinned.manifest.json"
cmp "$A/pinned/vk.bin" "$B/pinned/vk.bin"
cmp "$A/pinned/artifact.bin" "$B/pinned/artifact.bin"
cmp "$A/pinned/region.bin" "$B/pinned/region.bin"
if [ "$PROVE" = 1 ]; then
  cmp "$A/proof.bin" "$B/proof.bin"
  cmp "$A/instance.bin" "$B/instance.bin"
  test "$(cat "$A/verify.log")" = "OK"
  test "$(cat "$B/verify.log")" = "OK"
fi
python3 "$ROOT/images/official_images.py" --check --build-dir "$A/pinned"
echo "F45 REPRO PASS: example=$EXAMPLE proof=$PROVE"
echo "  bundle sha256=$(sha256sum "$A/bundle.zks" | cut -d' ' -f1) bytes=$(stat -c%s "$A/bundle.zks")"
echo "  vk     sha256=$(sha256sum "$A/vk.bin" | cut -d' ' -f1) bytes=$(stat -c%s "$A/vk.bin")"
echo "  pinned runtime.elf sha256=$(sha256sum "$A/pinned/runtime.elf" | cut -d' ' -f1) bytes=$(stat -c%s "$A/pinned/runtime.elf")"
echo "  pinned manifest sha256=$(sha256sum "$A/pinned.manifest.json" | cut -d' ' -f1)"
if [ "$PROVE" = 1 ]; then
  echo "  proof  sha256=$(sha256sum "$A/proof.bin" | cut -d' ' -f1) bytes=$(stat -c%s "$A/proof.bin")"
fi
