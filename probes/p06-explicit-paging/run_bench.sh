#!/usr/bin/env bash
# P-06 probe benchmark harness (not production).
# Usage: bash run_bench.sh [run-name ...]
# Without arguments runs the full matrix in results/matrix.tsv.
set -euo pipefail

REPO="${REPO:-$HOME/zksandbox-wsl}"
P06="$REPO/probes/p06-explicit-paging"
RES="$P06/results"
mkdir -p "$RES"
ZKS_BASE="$REPO/engine/target/release/zks"
ZKS_P06="$P06/target/release/zks"
SEED="000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f"
TSV="$RES/matrix.tsv"

if [ ! -f "$TSV" ]; then
  printf 'name\tworkload\tbin\tT\tcache_mib\tblock_kib\tprefetch\tpolicy\tram_flag\twall_s\tvmhwm_kib\tvmhwm_mib\tram_peak_live_bytes\tbytes_read\tbytes_written\thits\tmisses\tprefetch_hits\thit_rate\tevictions\tdirty_writebacks\tprefetch_issues\tproof_sha256\tproof_bytes\tverify\tlog\n' > "$TSV"
fi

run_case() {
  local name="$1" workload="$2" bin="$3" cache_mib="$4" block_kib="$5" prefetch="$6" policy="$7" ram_flag="$8" T="$9"
  local bundle input vk
  if [ "$workload" = "ct" ]; then
    bundle="/tmp/f25-fresh/ct.zks"
    input="$REPO/examples/credit-transfer/input.json"
    vk="/tmp/p06-ct.vk"
  else
    bundle="/tmp/f45-check.zks"
    input="$REPO/examples/credit-transfer-batch/input.json"
    vk="/tmp/p06-batch.vk"
  fi
  local proof="$RES/$name.proof" inst="$RES/$name.instance" log="$RES/$name.log"
  python3 "$P06/extract_vk.py" "$bundle" "$vk"
  local t0 t1 wall wall_s rss_kib rss_mib sha proof_bytes verify
  t0=$(date +%s.%N)
  set +e
  /usr/bin/time -v env \
    RAYON_NUM_THREADS=1 MALLOC_ARENA_MAX=1 \
    ZKS_P06_RAM="$((cache_mib << 20))" \
    ZKS_P06_BLOCK="$((block_kib << 10))" \
    ZKS_P06_PREFETCH="$prefetch" \
    ZKS_P06_POLICY="$policy" \
    ZKS_P06_DIR="$HOME/.zksandbox/tmp/p06" \
    ZKS_P06_STATS=1 \
    "$bin" prove "$bundle" --input-file "$input" --seed-hex "$SEED" \
      --ram "$ram_flag" --scratch 0 \
      --out "$proof" --instance "$inst" --memory-stats > "$log" 2>&1
  local rc=$?
  set -e
  t1=$(date +%s.%N)
  wall=$(awk -v a="$t0" -v b="$t1" 'BEGIN{printf "%.2f", b-a}')
  local el
  el=$(grep 'Elapsed (wall clock)' "$log" | sed 's/.*): //')
  wall_s=$(awk -v e="$el" 'BEGIN{n=split(e,a,":"); if(n==3) printf "%.2f", a[1]*3600+a[2]*60+a[3]; else printf "%.2f", a[1]*60+a[2]}')
  rss_kib=$(awk '/Maximum resident set size/{print $6}' "$log")
  rss_mib=$(awk -v k="${rss_kib:-0}" 'BEGIN{printf "%.1f", k/1024}')
  sha=$(sha256sum "$proof" | awk '{print $1}')
  proof_bytes=$(wc -c < "$proof")
  verify=$( "$ZKS_BASE" verify --vk "$vk" --instance "$inst" --proof "$proof" 2>&1 | head -1 )
  local ram_peak br bw hits misses phit hrate evict dwrite pissue p06_line
  ram_peak=$(grep -o 'ram_peak_live_bytes=[0-9]*' "$log" | head -1 | cut -d= -f2 || true)
  p06_line=$(grep '^\[p06-blockstore\]' "$log" | tail -1 || true)
  val() { sed -n "s/.*$1=\([0-9.]*\).*/\1/p" <<< "$p06_line" | head -1; }
  br=$(val bytes_read); bw=$(val bytes_written)
  hits=$(val hits); misses=$(val misses); phit=$(val prefetch_hits)
  hrate=$(val hit_rate); evict=$(val evictions); dwrite=$(val dirty_writebacks)
  pissue=$(val prefetch_issues)
  printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\n' \
    "$name" "$workload" "$(basename "$bin")" "$T" "$cache_mib" "$block_kib" "$prefetch" "$policy" "$ram_flag" \
    "${wall_s:-NA}" "$rss_kib" "$rss_mib" "${ram_peak:-0}" "${br:-0}" "${bw:-0}" "${hits:-0}" "${misses:-0}" \
    "${phit:-0}" "${hrate:-0}" "${evict:-0}" "${dwrite:-0}" "${pissue:-0}" "$sha" "$proof_bytes" "$verify" "$log" >> "$TSV"
  printf '%-28s wall=%ss rss=%sMiB prove_rc=%d verify=%s sha=%s io=%s/%s hit=%s\n' \
    "$name" "${wall_s:-NA}" "$rss_mib" "$rc" "$verify" "${sha:0:16}" "${br:-0}" "${bw:-0}" "${hrate:-0}"
}

# If specific case names are given, run only those via a case registry below.
if [ "$#" -gt 0 ]; then
  for want in "$@"; do
    case "$want" in
      ct-inmem) run_case ct-inmem ct "$ZKS_BASE" 0 0 0 none 1536m 262144 ;;
      batch-inmem) run_case batch-inmem batch "$ZKS_BASE" 0 0 0 none 2560m 1048576 ;;
      ct-p256-b256-p2) run_case ct-p256-b256-p2 ct "$ZKS_P06" 256 256 2 clock 1536m 262144 ;;
      ct-p448-b256-p2) run_case ct-p448-b256-p2 ct "$ZKS_P06" 448 256 2 clock 1536m 262144 ;;
      ct-p512-b256-p2) run_case ct-p512-b256-p2 ct "$ZKS_P06" 512 256 2 clock 1536m 262144 ;;
      ct-p256-b64-p2) run_case ct-p256-b64-p2 ct "$ZKS_P06" 256 64 2 clock 1536m 262144 ;;
      ct-p256-b1024-p2) run_case ct-p256-b1024-p2 ct "$ZKS_P06" 256 1024 2 clock 1536m 262144 ;;
      ct-p256-b256-p0) run_case ct-p256-b256-p0 ct "$ZKS_P06" 256 256 0 clock 1536m 262144 ;;
      ct-p256-b256-lru-p2) run_case ct-p256-b256-lru-p2 ct "$ZKS_P06" 256 256 2 lru 1536m 262144 ;;
      batch-p256-b256-p2) run_case batch-p256-b256-p2 batch "$ZKS_P06" 256 256 2 clock 2560m 1048576 ;;
      batch-p512-b256-p2) run_case batch-p512-b256-p2 batch "$ZKS_P06" 512 256 2 clock 2560m 1048576 ;;
      *) echo "unknown case: $want" >&2; exit 2 ;;
    esac
  done
  exit 0
fi

for c in ct-inmem ct-p256-b256-p2 ct-p448-b256-p2 ct-p512-b256-p2 \
         ct-p256-b64-p2 ct-p256-b1024-p2 ct-p256-b256-p0 ct-p256-b256-lru-p2 \
         batch-inmem batch-p256-b256-p2 batch-p512-b256-p2; do
  "$0" "$c"
done
