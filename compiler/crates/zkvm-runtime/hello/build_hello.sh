#!/usr/bin/env bash
# Reproducible RT-6a hello artifact build:
#   JS -> lower.mjs -> canonical WASM -> zkvm-bridge generic -> RV64IM asm
#   -> clang-20/lld + backend/guest/rt/start.S + runtime_shim.c -> ELF
set -euo pipefail
N=${1:?usage: build_hello.sh <iterations> <out_prefix>}
PREFIX=${2:?usage: build_hello.sh <iterations> <out_prefix>}
ROOT="$(cd "$(dirname "$0")/../../../.." && pwd)"
HERE="$ROOT/compiler/crates/zkvm-runtime/hello"
OUTDIR="$(dirname "$PREFIX")"
mkdir -p "$OUTDIR"
SRC="$PREFIX.js"
WASM="$PREFIX.wasm"
ASM="$PREFIX.s"
ELF="$PREFIX.elf"
cat > "$SRC" <<JS
function hello_main() {
  let s = 0;
  let i = 0;
  while (i < $N) {
    s = s + i;
    i = i + 1;
  }
  return 0;
}
JS
node "$ROOT/compiler/tools/lower/lower.mjs" "$SRC" "$WASM"
(cd "$ROOT/compiler" && cargo run -q -p zkvm-bridge --example emit_asm -- "$WASM" "$ASM")
RAM_BASE=2147483648
INW=57344
OUTW=61440
clang-20 --target=riscv64 -march=rv64im -mabi=lp64 -mcmodel=medany -mno-relax -O2 \
  -nostdlib -ffreestanding -fno-pic -fno-builtin -I"$ROOT/backend/guest/rt" \
  -fuse-ld=lld -static \
  -Wl,-T,"$ROOT/backend/guest/link.ld" -Wl,-e,_start \
  -Wl,--defsym=__stack_top=$((RAM_BASE + 8*INW)) \
  -Wl,--defsym=__input_base=$((RAM_BASE + 8*INW)) \
  -Wl,--defsym=__output_base=$((RAM_BASE + 8*OUTW)) \
  -Wl,--defsym=__stack_size=65536 \
  "$ROOT/backend/guest/rt/start.S" "$HERE/runtime_shim.c" \
  "$ROOT/compiler/crates/zkvm-bridge/runtime/softint.S" \
  "$ROOT/compiler/crates/zkvm-bridge/runtime/softfloat.c" \
  "$ROOT/compiler/crates/zkvm-bridge/runtime/softfloat_wrappers.c" \
  "$ROOT/compiler/crates/zkvm-bridge/runtime/softfloat_symbols.S" \
  "$ASM" -o "$ELF"
echo "built $ELF"
