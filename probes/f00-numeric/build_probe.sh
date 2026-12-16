#!/usr/bin/env bash
# Build an arbitrary extra guest source against the same RV64I-strict memory map as build.sh.
set -euo pipefail
SRC=${1:?source}; OUT=${2:-/tmp/probe.elf}
if [ "$#" -ge 2 ]; then shift 2; else shift 1; fi
EXTRA=("$@")
A=${A:-16}; I=${I:-12}; O=${O:-8}; STACK_SIZE=${STACK_SIZE:-65536}
GUEST=/home/ubuntu/om-fork/guest
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
M=$(( I > O ? I : O ))
IN_BASE_WORD=$(( (1 << A) - (1 << (M + 1)) ))
OUT_BASE_WORD=$(( IN_BASE_WORD + (1 << M) ))
RAM_BASE=2147483648
CLANG=${CLANG:-clang-14}
if [ "$CLANG" = "clang-14" ]; then export PATH="/usr/lib/llvm-14/bin:$PATH"; fi
"$CLANG" --target=riscv64 -march=rv64i -mabi=lp64 -mcmodel=medany -mno-relax -O2 \
  -nostdlib -ffreestanding -fno-pic -fno-builtin \
  -I"$GUEST" -I"$GUEST/rt" -I"$HERE" \
  -fuse-ld=lld -nostdlib -static \
  -Wl,-T,"$GUEST/link.ld" -Wl,-z,max-page-size=8 \
  -Wl,--defsym=__stack_top=$(( RAM_BASE + 8 * IN_BASE_WORD )) \
  -Wl,--defsym=__input_base=$(( RAM_BASE + 8 * IN_BASE_WORD )) \
  -Wl,--defsym=__output_base=$(( RAM_BASE + 8 * OUT_BASE_WORD )) \
  -Wl,--defsym=__stack_size=$STACK_SIZE \
  "$GUEST/rt/start.S" "$HERE/softint.S" "$SRC" ${EXTRA[@]+"${EXTRA[@]}"} -o "$OUT"
echo "built $OUT from $SRC"
