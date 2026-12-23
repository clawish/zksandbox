#!/usr/bin/env bash
# F-45 rustc wrapper for the pinned runtime-ABI build. Adds host-specific path
# remaps that must stay out of Cargo's visible RUSTFLAGS (which is hashed into
# crate metadata), and normalizes local path-crate -C metadata to the canonical
# pins in compiler/toolchain-versions.json so code layout is checkout-path
# independent while keeping tracked image pins unchanged.
set -euo pipefail
rustc="$1"; shift
a=("$@")
crate=""
for ((i=0; i<${#a[@]}; i++)); do
  if [ "${a[$i]}" = "--crate-name" ] && [ $((i+1)) -lt ${#a[@]} ]; then
    crate="${a[$((i+1))]}"
  fi
done
out=()
for ((i=0; i<${#a[@]}; i++)); do
  if [ "${a[$i]}" = "-C" ] && [ $((i+1)) -lt ${#a[@]} ] && [[ "${a[$((i+1))]}" == metadata=* ]]; then
    meta="${a[$((i+1))]#metadata=}"
    case "$crate" in
      zkvm_runtime) meta="${F45_META_ZKVM_RUNTIME:-$meta}" ;;
      zkvm_runtime_abi) meta="${F45_META_ZKVM_RUNTIME_ABI:-$meta}" ;;
    esac
    out+=("-C" "metadata=$meta")
    i=$((i+1))
  else
    out+=("${a[$i]}")
  fi
done
extra=()
if [ -n "${F45_REMAP_FROM:-}" ]; then
  extra+=(--remap-path-prefix="${F45_REMAP_FROM}=${F45_REMAP_TO}")
fi
if [ -n "${F45_REMAP_SYSROOT:-}" ]; then
  extra+=(--remap-path-prefix="${F45_REMAP_SYSROOT}=${F45_REMAP_SYSROOT_TO}")
fi
exec "$rustc" "${extra[@]}" "${out[@]}"
