#!/usr/bin/env bash
# F-16c 2.0.0 Annex D `gc` A=24 runtime image recipe.
# Builds a Map/Set script through the AOT pipeline + real zkvm-runtime ABI
# staticlib, keygens under the pinned backend profile, and verifies/emits the
# canonical 2.0.0 manifest (language.spec_version=2.0.0,
# language.extensions=["gc"]) + new image_id. The v1 images/js-v1 recipe
# is untouched.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
# F-46: custom/local builds use any available compiler/linker and are simply a
# different image (verified with its own vk). Only the official reproducible
# reference path enforces the exact pinned toolchain.
if [ "${OFFICIAL_IMAGE_BUILD:-0}" = "1" ]; then
  # shellcheck source=../check-toolchain.sh
  source "$ROOT/images/check-toolchain.sh"
else
  _clang_req="${ZKVM_CLANG:-}"
  if [ -z "$_clang_req" ]; then
    if command -v clang-20 >/dev/null 2>&1; then _clang_req=clang-20; else _clang_req=clang; fi
  fi
  IMAGE_CLANG="$_clang_req"
  export IMAGE_CLANG
fi
IMG="$ROOT/images/js-v1-gc"
ASSETS="$ROOT/images/js-v1"
OUT="${1:-$IMG/build}"
WRITE_MANIFEST=0
if [ "${1:-}" = "--write-manifest" ]; then OUT="$IMG/build"; WRITE_MANIFEST=1; fi
mkdir -p "$OUT"
MANIFEST_PATH="$IMG/manifest.json"
if [ -n "${ZKVM_SCRIPT:-}" ]; then
  # Temp/publish pipeline use: compile an alternate real script and emit its
  # script-specific manifest under OUT without touching the pinned hello image.
  SCRIPT="$ZKVM_SCRIPT"
  MANIFEST_PATH="$OUT/manifest.json"
  WRITE_MANIFEST=1
else
  SCRIPT="$IMG/script.js"
fi

# Pinned ABI/profile parameters (spec §3.1).
A=24; I=18; O=8
MAX_OUTPUT_BYTES="${ZKVM_MAX_OUTPUT_BYTES:-16777216}"
MAX_CALL_DEPTH="${ZKVM_MAX_CALL_DEPTH:-1024}"
RAM_BASE=2147483648
M=$(( I > O ? I : O ))
IN_WORD=$(( (1 << A) - (1 << (M + 1)) ))
OUT_WORD=$(( IN_WORD + (1 << M) ))

WASM="$OUT/hello.wasm"
ASM="$OUT/hello.s"
ELF="$OUT/runtime.elf"
ZKVM_RUNTIME_ABI=1 ZKVM_LANGUAGE_EXTENSIONS=gc node "$ROOT/compiler/tools/lower/lower.mjs" "$SCRIPT" "$WASM"
(cd "$ROOT/compiler" && cargo run -q -p zkvm-bridge --example emit_asm -- "$WASM" "$ASM")

# Resolve the lowered _start export's bridge symbol (zf_f<idx>).
ENTRY_SYM=$(python3 - "$WASM" <<'PY'
import sys
def main():
    b=open(sys.argv[1],'rb').read(); p=8
    def uleb():
        nonlocal p
        r=s=0
        while True:
            x=b[p]; p+=1; r|=(x&0x7f)<<s
            if not x&0x80: return r
            s+=7
    nimports=0; start_idx=None
    while p<len(b):
        sid=b[p]; p+=1; ln=uleb(); sec=b[p:p+ln]; p+=ln
        if sid==2:
            q=0
            def u2():
                nonlocal q
                r=s=0
                while True:
                    x=sec[q]; q+=1; r|=(x&0x7f)<<s
                    if not x&0x80: return r
                    s+=7
            n=u2()
            for _ in range(n):
                ml=u2(); q+=ml; nl=u2(); q+=nl; kind=sec[q]; q+=1
                if kind==0: u2(); nimports+=1
        if sid==7:
            q=0
            def u2():
                nonlocal q
                r=s=0
                while True:
                    x=sec[q]; q+=1; r|=(x&0x7f)<<s
                    if not x&0x80: return r
                    s+=7
            n=u2()
            for _ in range(n):
                nl=u2(); name=sec[q:q+nl].decode(); q+=nl
                kind=sec[q]; q+=1; idx=u2()
                if name=='_start' and kind==0:
                    start_idx=idx
    if start_idx is None: raise SystemExit('no _start export')
    print(f'zf_f{start_idx - nimports}')
main()
PY
)

# Build the real zkvm-runtime ABI staticlib for RV64IM (custom target
# riscv64-none.json: +m, no A/F/D/C extensions, lp64 ABI, build-std core+alloc).
ABI_DIR="$ASSETS/runtime-abi"
if [ ! -d "$(rustc --print sysroot)/lib/rustlib/src/rust/library" ]; then
  echo "missing Rust rust-src component; run: rustup component add rust-src --toolchain 1.100.1" >&2
  exit 1
fi
# Canonical path remapping for the Rust staticlib: panic-location strings in
# zkvm-runtime/core/alloc otherwise embed the checkout and rustup sysroot
# absolute paths, making the ELF (and its sha384 -> vk/image/artifact/proof)
# path-dependent. The canonical strings are the pinned image's build-location
# paths so clean checkouts reproduce the pinned ELF byte-for-byte.
RUST_SYSROOT="$(rustc --print sysroot)"
CANONICAL_SRC_PATH="/home/tauora/zksandbox-wsl"
CANONICAL_RUST_SYSROOT="/home/tauora/.rustup/toolchains/1.100.1-x86_64-unknown-linux-gnu"
ABI_RUSTFLAGS="--remap-path-prefix=$ROOT=$CANONICAL_SRC_PATH --remap-path-prefix=$RUST_SYSROOT=$CANONICAL_RUST_SYSROOT"
(cd "$ABI_DIR" && RUSTFLAGS="$ABI_RUSTFLAGS" RUSTC_BOOTSTRAP=1 cargo build --quiet --locked --release --target "$ABI_DIR/riscv64-none.json" -Z json-target-spec -Z build-std=core,alloc)
ABI_LIB="$ABI_DIR/target/riscv64-none/release/libzkvm_runtime_abi.a"

# F-16d: separate GC bridge staticlib (linked only into the gc image) so v1
# runtime-abi/ELF/vk bytes remain unchanged.
GC_ABI_DIR="$IMG/gc-abi"
GC_ABI_RUSTFLAGS="--remap-path-prefix=$ROOT=$CANONICAL_SRC_PATH --remap-path-prefix=$RUST_SYSROOT=$CANONICAL_RUST_SYSROOT -C opt-level=z -C lto=fat -C embed-bitcode=yes -C codegen-units=1 -C panic=abort"
(cd "$GC_ABI_DIR" && F45_REMAP_FROM="$ROOT" F45_REMAP_TO="$CANONICAL_SRC_PATH" \
  F45_REMAP_SYSROOT="$RUST_SYSROOT" F45_REMAP_SYSROOT_TO="$CANONICAL_RUST_SYSROOT" \
  RUSTC_WRAPPER="$ROOT/images/rustc-remap-wrapper.sh" \
  RUSTFLAGS="$GC_ABI_RUSTFLAGS" RUSTC_BOOTSTRAP=1 cargo build --offline --quiet --locked --release --target "$GC_ABI_DIR/riscv64-none.json" -Z json-target-spec -Z build-std=core,alloc)
GC_ABI_LIB="$GC_ABI_DIR/target/riscv64-none/release/libzkvm_gc_abi.a"

"$IMAGE_CLANG" --target=riscv64 -march=rv64im -mabi=lp64 -mcmodel=medany -mno-relax -Os \
  -nostdlib -ffreestanding -fno-pic -fno-builtin -I"$ROOT/engine/guest/rt" \
  -DZKVM_ENTRY="$ENTRY_SYM" \
  -DMANIFEST_MAX_OUTPUT_BYTES="${MAX_OUTPUT_BYTES}ULL" -DMANIFEST_MAX_CALL_DEPTH="${MAX_CALL_DEPTH}ULL" \
  -DMANIFEST_GC_THRESHOLD_BYTES=262144ULL -DMANIFEST_MAX_IMAGE_MEMORY_BYTES=100663296ULL \
  -fuse-ld=lld -static -Wl,--gc-sections -Wl,-s -Wl,--build-id=none -Wl,-z,max-page-size=8 \
  -Wl,-T,"$ASSETS/link-a24.ld" -Wl,-e,_start \
  -Wl,--defsym=__stack_top=$((RAM_BASE + 8*IN_WORD)) \
  -Wl,--defsym=__input_base=$((RAM_BASE + 8*IN_WORD)) \
  -Wl,--defsym=__output_base=$((RAM_BASE + 8*OUT_WORD)) \
  -Wl,--defsym=__stack_size=65536 \
  "$ROOT/engine/guest/rt/start.S" "$ASSETS/runtime_shim.c" \
  "$ROOT/compiler/crates/zkvm-bridge/runtime/softint.S" \
  "$ROOT/compiler/crates/zkvm-bridge/runtime/softfloat.c" \
  "$ROOT/compiler/crates/zkvm-bridge/runtime/softfloat_wrappers.c" \
  "$ROOT/compiler/crates/zkvm-bridge/runtime/softfloat_symbols.S" \
  "$IMG/softfloat_symbols.S" \
  -Wl,--allow-multiple-definition "$ASM" "$GC_ABI_LIB" "$ABI_LIB" -o "$ELF"

ZKS="${ZKS:-$ROOT/engine/target/release/zks}"
VK="$OUT/vk.bin"
"$ZKS" keygen --elf "$ELF" --out "$VK" --hash sha384 \
  --ram-log-words "$A" --input-log-words "$I" --output-log-words "$O" \
  --pcs ligerito --profile provable-120 >/dev/null
VK_HEX="$OUT/vk.hex"
python3 - "$VK" "$VK_HEX" <<'PY'
import sys
open(sys.argv[2],'w').write(open(sys.argv[1],'rb').read().hex()+'\n')
PY

python3 - "$ROOT" "$OUT" "$VK_HEX" "$WRITE_MANIFEST" "$MANIFEST_PATH" <<'PY'
import hashlib, json, os, sys
root, out, vk_hex_path, write_manifest, manifest_path = sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4] == '1', sys.argv[5]
vk_hex = open(vk_hex_path).read().strip()
sf = json.load(open(os.path.join(root,'compiler/crates/zkvm-runtime/tables/manifest.softfloat.json')))
un = json.load(open(os.path.join(root,'compiler/crates/zkvm-runtime/tables/manifest.unicode.json')))
manifest = {
  "v": 1,
  "backend": {
    "id": "rv64im",
    "version": "0.2.0",
    "verifying_key": vk_hex,
    "pcs": "ligerito",
    "pcs_profile": "provable-120",
    "hash_profile": "sha384",
    "ram_log_words": 24
  },
  "language": {
    "id": "js",
    "spec_version": "2.0.0",
    "ecma_edition": "ECMA-262-2024",
    "unicode_version": un["language"]["unicode_version"],
    "floats": True,
    "extensions": ["gc"]
  },
  "limits": {
    "max_image_memory_bytes": 100663296,
    "max_call_depth": int(os.environ.get("ZKVM_MAX_CALL_DEPTH", "1024")),
    "max_output_bytes": int(os.environ.get("ZKVM_MAX_OUTPUT_BYTES", "16777216")),
    "max_script_bytes": 1048576,
    "max_artifact_bytes": 16777216,
    "max_input_bytes": 16777216
  },
  "slots": ["output.write", "crypto.sha256", "outbound.request"],
  "precompiles": [],
  "allocator": {"id": "zkvm-runtime-memory64-bump-v1", "gc": "zkvm-runtime-ms-v1", "gc_threshold_bytes": 262144},
  "softfloat": {"id": sf["softfloat"]["id"], "hash": sf["softfloat"]["hash"]},
  "tables": {"case_mapping": un["tables"]["case_mapping"]}
}
manifest_bytes = json.dumps(manifest, separators=(',', ':'), ensure_ascii=False).encode('utf-8')
image_id = hashlib.sha384(b'zksandbox/image/v1\0' + manifest_bytes).hexdigest()
mpath = manifest_path
if write_manifest:
    open(mpath, 'wb').write(manifest_bytes)
else:
    existing = open(mpath, 'rb').read()
    if existing != manifest_bytes:
        print('manifest mismatch: run build.sh --write-manifest', file=sys.stderr)
        raise SystemExit(1)
open(os.path.join(out, 'image_id.txt'), 'w').write(image_id + '\n')
print('image_id:', image_id)
print('vk_digest_sha384:', hashlib.sha384(open(os.path.join(out,'vk.bin'),'rb').read()).hexdigest())
PY
# Package the hello runtime payload into the §3.2 artifact and the §3.5 bound
# input region (deterministic pure-Python; no timestamps).
python3 "$ASSETS/package.py" "$ELF" "$MANIFEST_PATH" "$OUT"
echo "built $ELF and $VK (A=$A I=$I O=$O)"
