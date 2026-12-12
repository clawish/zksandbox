#!/usr/bin/env bash
# F-VS harness for zksandbox.
#
# Installs the hand-written micro-guest into a zkDTVM checkout, builds it, derives both
# SealKeys, executes it in the RV32 interpreter, cross-checks the public output against an
# independent Python reference, and then (if the host has enough RAM) proves and verifies.
#
#   bash guests/f-vs/run.sh [path-to-zkDTVM-checkout]
#
# Needs: Linux x86-64, zkdtvm on PATH, Clang 14 (or ZKDTVM_GUEST_CLANG), cmake >= 3.28,
# gcc/g++, python3, and >= 32 GiB RAM for the proving step (the build/execute/key steps
# need far less). A GPU is NOT required: this runs `prove --cpu`.
set -euo pipefail

ZK="${1:-./zkDTVM}"
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
EX="$ZK/examples/fvs"
WORK="${WORK:-$EX}"

say() { printf '\n=== %s ===\n' "$1"; }

say "environment"
echo "zkdtvm:   $(command -v zkdtvm || echo MISSING)"
echo "clang:    ${ZKDTVM_GUEST_CLANG:-$(command -v clang-14 || command -v clang || echo MISSING)}"
echo "cmake:    $(command -v cmake || echo MISSING)"
echo "python3:  $(command -v python3 || echo MISSING)"
echo "threads:  $(nproc)"
free -g | sed -n '1,2p'
if [ -d "$ZK/.git" ]; then
  echo "zkDTVM:   $(git -C "$ZK" rev-parse HEAD)"
fi

say "install harness into the checkout"
mkdir -p "$EX/program/src"
cp "$HERE/program/Cargo.toml" "$EX/program/Cargo.toml"
cp "$HERE/program/src/main.rs" "$EX/program/src/main.rs"
cp "$HERE/expected.py" "$EX/expected.py"
cp "$HERE/mkframes.py" "$EX/mkframes.py"
if [ ! -f "$EX/program/Cargo.lock" ]; then
  (cd "$EX/program" && cargo generate-lockfile)
fi

say "build guest ELF"
(cd "$EX/program" && zkdtvm build --elf-name fvs.elf --output-directory ../elf)
ELF="$EX/elf/fvs.elf"
ls -l "$ELF"
sha256sum "$ELF"

say "frames and independent reference"
python3 "$EX/mkframes.py" "$WORK"

say "SealKeys (output-hash tag must change the key)"
mkdir -p "$WORK/out"
zkdtvm key --elf "$ELF" --uri | tee "$WORK/out/fvs.sha256.key"
zkdtvm key --elf "$ELF" --output-hash blake3 --uri | tee "$WORK/out/fvs.blake3.key"

say "execute in the RV32 interpreter"
zkdtvm execute --elf "$ELF" \
  --frame "$WORK/frames/artifact.bin" \
  --frame "$WORK/frames/input.bin" \
  --frame "$WORK/frames/seed.bin" \
  --public-out "$WORK/out/exec_ok.bin"

say "cross-check against the Python reference"
cmp "$WORK/out/exec_ok.bin" "$WORK/out/expected_ok.bin"
echo "OK: interpreter public output is byte-identical to the reference"

say "non-zero exit code (expected to be refused)"
zkdtvm execute --elf "$ELF" \
  --frame "$WORK/frames/artifact.bin" \
  --frame "$WORK/frames/input_fail.bin" \
  --frame "$WORK/frames/seed.bin" \
  --public-out "$WORK/out/exec_fail.bin" || echo "refused, as expected: a non-zero exit is not provable"

say "prove --cpu (needs >= 32 GiB RAM)"
START=$(date +%s)
if command -v /usr/bin/time >/dev/null 2>&1; then
  /usr/bin/time -v zkdtvm prove --cpu --elf "$ELF" \
    --frame "$WORK/frames/artifact.bin" \
    --frame "$WORK/frames/input.bin" \
    --frame "$WORK/frames/seed.bin" \
    -o "$WORK/out/fvs_ok.seal" \
    --receipt "$WORK/out/fvs_ok.receipt" \
    --public-out "$WORK/out/prove_ok.public" 2>&1 | tail -25 || true
else
  zkdtvm prove --cpu --elf "$ELF" \
    --frame "$WORK/frames/artifact.bin" \
    --frame "$WORK/frames/input.bin" \
    --frame "$WORK/frames/seed.bin" \
    -o "$WORK/out/fvs_ok.seal" \
    --receipt "$WORK/out/fvs_ok.receipt" \
    --public-out "$WORK/out/prove_ok.public" || true
fi
echo "prove wall seconds: $(( $(date +%s) - START ))"

if [ ! -f "$WORK/out/fvs_ok.seal" ]; then
  echo
  echo "NO SEAL PRODUCED — record the error above in guests/NOTES.md and stop here."
  echo "Everything above this line (key model, cycle count, reference cross-check) is valid."
  exit 0
fi

say "seal and receipt sizes"
ls -l "$WORK/out/fvs_ok.seal" "$WORK/out/fvs_ok.receipt"
echo "seal bytes:    $(stat -c%s "$WORK/out/fvs_ok.seal")"
echo "receipt bytes: $(stat -c%s "$WORK/out/fvs_ok.receipt")"
head -c 8 "$WORK/out/fvs_ok.seal" | xxd | head -1

say "verify: correct key + correct public output"
zkdtvm verify --key "$WORK/out/fvs.sha256.key" --seal "$WORK/out/fvs_ok.seal" \
  --public "$WORK/out/expected_ok.bin"

say "verify: no public bytes (digest-only path)"
zkdtvm verify --key "$WORK/out/fvs.sha256.key" --seal "$WORK/out/fvs_ok.seal" --json

say "verify: wrong public output (must reject)"
zkdtvm verify --key "$WORK/out/fvs.sha256.key" --seal "$WORK/out/fvs_ok.seal" \
  --public "$WORK/out/expected_fail.bin" || echo "rejected, as expected"

say "verify: blake3 key against a sha256 seal (must reject)"
zkdtvm verify --key "$WORK/out/fvs.blake3.key" --seal "$WORK/out/fvs_ok.seal" || echo "rejected, as expected"

say "verification latency (hot)"
zkdtvm verify --key "$WORK/out/fvs.sha256.key" --seal "$WORK/out/fvs_ok.seal" --repeat 20 --json

say "gas limit: prove with --max-cycles below the guest's needs"
zkdtvm prove --cpu --elf "$ELF" --max-cycles 1000 \
  --frame "$WORK/frames/artifact.bin" \
  --frame "$WORK/frames/input.bin" \
  --frame "$WORK/frames/seed.bin" \
  -o "$WORK/out/fvs_gas.seal" || echo "no seal for a gas-tripped run (decides consequence 5 in NOTES.md)"

say "done — fold the numbers into guests/NOTES.md"
