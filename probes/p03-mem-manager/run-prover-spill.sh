#!/usr/bin/env bash
# Run `zks prove` with the P-03 LD_PRELOAD spill allocator.
# Launch it under a cgroup v2 memory cap, e.g.:
#   systemd-run --user --scope -q -p MemoryMax=1G -- \
#     bash probes/p03-mem-manager/run-prover-spill.sh echo /tmp/p03/echo.zks examples/echo/input.txt
# Prereqs: engine/target/release/zks built; spill.so compiled from spill_malloc.c
# in this directory (gcc -shared -fPIC -O2 spill_malloc.c -o spill.so).
set -u
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
NAME=$1; BUNDLE=$2; INPUT=$3
SEED=000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f
OUT_DIR=${ZKS_OUT_DIR:-/tmp/p03}
mkdir -p "$OUT_DIR"
export ZKS_SPILL_DIR=${ZKS_SPILL_DIR:-$OUT_DIR/spill}
export RAYON_NUM_THREADS=1 MALLOC_ARENA_MAX=1
cd "$ROOT" || exit 99
/usr/bin/time -v env LD_PRELOAD="$ROOT/probes/p03-mem-manager/spill.so" \
  ZKS_SPILL_STATS=1 ZKS_TRACE=1 \
  ./engine/target/release/zks prove "$BUNDLE" --input-file "$INPUT" --seed-hex "$SEED" \
  --out "$OUT_DIR/$NAME.proof" --instance "$OUT_DIR/$NAME.instance"
rc=$?
echo "RC=$rc"
echo "cgroup_peak=$(cat /sys/fs/cgroup$(cut -d: -f3 /proc/self/cgroup)/memory.peak 2>/dev/null || echo n/a)"
exit $rc
