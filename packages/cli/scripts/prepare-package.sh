#!/usr/bin/env bash
# npm prepack hook: validate version linkage, stage runtime-image assets, and
# build the bundled native CLI binary. No network download happens at runtime;
# this runs at pack/publish time in the repository checkout/CI.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
node "$HERE/version.mjs" --check
bash "$HERE/stage-assets.sh"
bash "$HERE/build-binary.sh"
