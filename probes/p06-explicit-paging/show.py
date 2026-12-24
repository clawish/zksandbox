#!/usr/bin/env python3
"""Print key lines and proof hash for a P-06 benchmark case."""
import hashlib
import subprocess
import sys
from pathlib import Path

REPO = Path.home() / "zksandbox-wsl"
RES = REPO / "probes/p06-explicit-paging/results"

for name in sys.argv[1:]:
    log = RES / f"{name}.log"
    proof = RES / f"{name}.proof"
    inst = RES / f"{name}.instance"
    print(f"=== {name} ===")
    if log.exists():
        for line in log.read_text(errors="replace").splitlines():
            if any(k in line for k in ("[p06-", "Elapsed", "Maximum resident", "[host-memory]", "error:", "panic")):
                print(line)
    if proof.exists():
        print("proof_sha256:", hashlib.sha256(proof.read_bytes()).hexdigest(), "bytes:", proof.stat().st_size)
        vk = "/tmp/p06-ct.vk" if name.startswith("ct") else "/tmp/p06-batch.vk"
        v = subprocess.run(
            [str(REPO / "engine/target/release/zks"), "verify", "--vk", vk,
             "--instance", str(inst), "--proof", str(proof)],
            capture_output=True, text=True,
        )
        print("verify:", (v.stdout or v.stderr).strip()[:200])
