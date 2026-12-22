#!/usr/bin/env bash
# Rebuild + run the P-03 memory-manager probe under a cgroup memory cap.
set -euo pipefail
cd "$(dirname "$0")"
rustc -O probe.rs -o probe
LIMIT="${1:-256M}"
echo "running under MemoryMax=$LIMIT"
systemd-run --user --scope -q -p "MemoryMax=$LIMIT" -- ./probe
