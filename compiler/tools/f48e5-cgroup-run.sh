#!/usr/bin/env bash
# F-48e.5 slice-1 — cgroup v2 wrapper for the legacy mmap+cgroup A/B arm.
#
# Run as root (e.g. via `sudo` in --cgroup-prefix):
#   sudo compiler/tools/f48e5-cgroup-run.sh <cgroup-abs-path> <ram-mib> <cmd> [args...]
#
# Enables the `memory` controller in the cgroup parent's subtree_control,
# creates <cgroup-abs-path>, sets memory.max to <ram-mib> MiB, resets
# memory.peak, moves this PID into cgroup.procs, verifies membership, then
# execs <cmd> (normally `/usr/bin/time -f 'WALL=%e RSSKB=%M' zks prove ...`).
# Because exec keeps the same PID, both /usr/bin/time and zks are accounted
# in the same cgroup whose memory.peak the harness reads via --cgroup-peak-file.
set -euo pipefail

if [[ $# -lt 3 ]]; then
  echo "usage: $0 <cgroup-abs-path> <ram-mib> <cmd> [args...]" >&2
  exit 2
fi
CG="$1"
RAM_MIB="$2"
shift 2

[[ "$CG" == /sys/fs/cgroup/* ]] || { echo "cgroup path must start with /sys/fs/cgroup/: $CG" >&2; exit 2; }
[[ "$RAM_MIB" =~ ^[0-9]+$ ]] || { echo "ram-mib must be an integer: $RAM_MIB" >&2; exit 2; }
grep -qw memory /sys/fs/cgroup/cgroup.controllers || {
  echo "cgroup v2 memory controller unavailable (/sys/fs/cgroup/cgroup.controllers)" >&2
  exit 2
}

PARENT="$(dirname "$CG")"
if ! grep -qw memory "$PARENT/cgroup.subtree_control"; then
  echo +memory > "$PARENT/cgroup.subtree_control"
fi
mkdir -p "$CG"
echo "$((RAM_MIB * 1048576))" > "$CG/memory.max"
echo reset > "$CG/memory.peak"
echo "f48e5-cgroup: cg=$CG memory.max=$(cat "$CG/memory.max")" >&2

echo $$ > "$CG/cgroup.procs"
REL="${CG#/sys/fs/cgroup}" # already starts with "/" (e.g. /f48e5-ct-256)
awk -F: -v want="$REL" '$3 == want { found = 1 } END { exit !found }' /proc/self/cgroup || {
  echo "f48e5-cgroup: failed to enter $CG (see /proc/self/cgroup)" >&2
  exit 2
}

exec "$@"
