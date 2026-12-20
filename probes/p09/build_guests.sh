#!/bin/sh
# P-09 probe guest build helper (RV64IM, no libc; matches report toolchain).
set -eu
cd "$(dirname "$0")/../.."
OUT=${1:-/tmp}
for src in probes/p09/guest_low.S probes/p09/guest_full.S \
           probes/p09/bench_mul.c probes/p09/bench_div.c probes/p09/bench_alu.c; do
  name=$(basename "$src" | sed 's/\.[^.]*$//')
  clang-20 --target=riscv64 -march=rv64im -mabi=lp64 -mcmodel=medany \
    -mno-relax -O2 -nostdlib -ffreestanding -fno-pic -fno-builtin \
    -fuse-ld=lld -static -Wl,--build-id=none \
    -Wl,-T,verifier/fixtures/guest_link.ld -Wl,-e,_start \
    verifier/fixtures/start.S "$src" -o "$OUT/p09_${name}.elf"
done
