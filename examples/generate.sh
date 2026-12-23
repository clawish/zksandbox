#!/usr/bin/env bash
# Rebuild committed example artifacts (vk, proof, instance, receipt) for one or
# more example folders. Usage: examples/generate.sh [example ...] (default: all).
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
ZKS="$ROOT/engine/target/release/zks"
SEED="000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f"
export RAYON_NUM_THREADS="${RAYON_NUM_THREADS:-1}"
export MALLOC_ARENA_MAX="${MALLOC_ARENA_MAX:-1}"
TMP="${TMPDIR:-/tmp}/zks-examples-gen"
mkdir -p "$TMP"

names=("$@")
if [ "${#names[@]}" -eq 0 ]; then
  names=(echo sha256 json-greeting seed credit-transfer credit-transfer-batch)
fi

for name in "${names[@]}"; do
  d="examples/$name"
  [ -f "$d/script.js" ] || { echo "missing $d/script.js" >&2; exit 1; }
  bundle="$TMP/$name.zks"
  echo "=== $name"
  "$ZKS" compile "$d/script.js" -o "$bundle"
  python3 - "$bundle" "$d/$name.vk" <<'PY'
import struct, sys
b = open(sys.argv[1], 'rb').read()
assert b[:8] == b'ZKSBNDL\x01'
off = 10
for _ in range(struct.unpack('>H', b[8:10])[0]):
    ln = struct.unpack('>H', b[off:off+2])[0]; off += 2
    nm = b[off:off+ln].decode(); off += ln
    sz = struct.unpack('>Q', b[off:off+8])[0]; off += 8
    data = b[off:off+sz]; off += sz
    if nm == 'vk.bin':
        open(sys.argv[2], 'wb').write(data)
PY
  if [ "${EXAMPLES_VK_ONLY:-0}" = "1" ]; then
    continue
  fi
  input=()
  if [ -f "$d/input.txt" ]; then input=(--input-file "$d/input.txt"); fi
  if [ -f "$d/input.json" ]; then input=(--input-file "$d/input.json"); fi
  "$ZKS" prove "$bundle" "${input[@]}" --seed-hex "$SEED" \
    --out "$d/$name.proof" --instance "$d/$name.instance"
  "$ZKS" run "$bundle" "${input[@]}" --seed-hex "$SEED" \
    --out "$d/$name.receipt.json"
  "$ZKS" verify --vk "$d/$name.vk" --instance "$d/$name.instance" --proof "$d/$name.proof"
done
