#!/usr/bin/env python3
"""RT-6a exact cycle threshold measurement via `om run --max-cycles` bisection."""
import subprocess, sys
OM = sys.argv[1] if len(sys.argv) > 1 else "backend/target/release/om"
ELF = sys.argv[2]
def ok(budget):
    p = subprocess.run([OM, "run", "--elf", ELF,
        "--ram-log-words", "16", "--input-log-words", "12", "--output-log-words", "8",
        "--max-cycles", str(budget)], capture_output=True, text=True)
    return p.returncode == 0
lo, hi = 0, 1
while not ok(hi):
    hi *= 2
while lo + 1 < hi:
    mid = (lo + hi) // 2
    if ok(mid):
        hi = mid
    else:
        lo = mid
print(hi)
