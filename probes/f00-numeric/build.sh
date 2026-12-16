#!/usr/bin/env bash
# Build the F-00 spike guest for open-magnetar's RV64I-strict (no M) ABI.
#
# The memory map is derived exactly as guest/Makefile does it; M is max(I, O) and
# decides where the input region starts. Getting M wrong places __input_base at the
# wrong address and the guest reads zeros (it then exits 1 on its input-length guard).
set -euo pipefail

A=${A:-16}; I=${I:-12}; O=${O:-8}; STACK_SIZE=${STACK_SIZE:-65536}
GUEST=/home/ubuntu/om-fork/guest
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
OUT=${1:-/tmp/f00_sf.elf}

M=$(( I > O ? I : O ))
IN_BASE_WORD=$(( (1 << A) - (1 << (M + 1)) ))
OUT_BASE_WORD=$(( IN_BASE_WORD + (1 << M) ))
RAM_BASE=2147483648

# FMT_SRC=fmt.c links the annex-A.3 printer and enables the harness's print path.
CFLAGS_EXTRA=()
if [ -n "${FMT_SRC:-}" ]; then CFLAGS_EXTRA+=(-DHAVE_FMT); fi

CLANG=${CLANG:-clang-14}
if [ "$CLANG" = "clang-14" ]; then export PATH="/usr/lib/llvm-14/bin:$PATH"; fi
"$CLANG" "${CFLAGS_EXTRA[@]}" --target=riscv64 -march=rv64i -mabi=lp64 -mcmodel=medany -mno-relax -O2 \
  -nostdlib -ffreestanding -fno-pic -fno-builtin \
  -I"$GUEST" -I"$GUEST/rt" -I"$HERE" \
  -fuse-ld=lld -nostdlib -static \
  -Wl,-T,"$GUEST/link.ld" -Wl,-z,max-page-size=8 \
  -Wl,--defsym=__stack_top=$(( RAM_BASE + 8 * IN_BASE_WORD )) \
  -Wl,--defsym=__input_base=$(( RAM_BASE + 8 * IN_BASE_WORD )) \
  -Wl,--defsym=__output_base=$(( RAM_BASE + 8 * OUT_BASE_WORD )) \
  -Wl,--defsym=__stack_size=$STACK_SIZE \
  "$GUEST/rt/start.S" "$HERE/softint.S" "$HERE/sf.c" ${FMT_SRC:+"$FMT_SRC"} \
  -o "$OUT"

echo "built $OUT  (A=$A I=$I O=$O  M=$M  in_base_word=$IN_BASE_WORD  out_base_word=$OUT_BASE_WORD)"
