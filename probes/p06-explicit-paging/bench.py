#!/usr/bin/env python3
"""P-06 probe benchmark driver (isolated probe code, not production)."""
import argparse
import hashlib
import os
import re
import subprocess
import sys
import time
from pathlib import Path

REPO = Path.home() / "zksandbox-wsl"
P06 = REPO / "probes/p06-explicit-paging"
RES = P06 / "results"
RES.mkdir(parents=True, exist_ok=True)
ZKS_BASE = REPO / "engine/target/release/zks"
ZKS_P06 = P06 / "target/release/zks"
SEED = "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f"
TSV = RES / "matrix.tsv"

COLUMNS = [
    "name", "workload", "bin", "T", "cache_mib", "block_kib", "prefetch", "policy",
    "ram_flag", "wall_s", "vmhwm_kib", "vmhwm_mib", "ram_peak_live_bytes",
    "bytes_read", "bytes_written", "hits", "misses", "prefetch_hits", "hit_rate",
    "evictions", "dirty_writebacks", "prefetch_issues", "proof_sha256", "proof_bytes",
    "verify", "log",
]

CASES = {
    "ct-inmem": ("ct", ZKS_BASE, 0, 0, 0, "none", "1536m", 262144),
    "batch-inmem": ("batch", ZKS_BASE, 0, 0, 0, "none", "2560m", 1048576),
    "ct-p16-b256-p2": ("ct", ZKS_P06, 16, 256, 2, "clock", "1536m", 262144),
    "ct-p64-b256-p2": ("ct", ZKS_P06, 64, 256, 2, "clock", "1536m", 262144),
    "ct-p256-b256-p2": ("ct", ZKS_P06, 256, 256, 2, "clock", "1536m", 262144),
    "ct-p448-b256-p2": ("ct", ZKS_P06, 448, 256, 2, "clock", "1536m", 262144),
    "ct-p512-b256-p2": ("ct", ZKS_P06, 512, 256, 2, "clock", "1536m", 262144),
    "ct-p256-b64-p2": ("ct", ZKS_P06, 256, 64, 2, "clock", "1536m", 262144),
    "ct-p256-b1024-p2": ("ct", ZKS_P06, 256, 1024, 2, "clock", "1536m", 262144),
    "ct-p256-b256-p0": ("ct", ZKS_P06, 256, 256, 0, "clock", "1536m", 262144),
    "ct-p256-b256-lru-p2": ("ct", ZKS_P06, 256, 256, 2, "lru", "1536m", 262144),
    "batch-p256-b256-p2": ("batch", ZKS_P06, 256, 256, 2, "clock", "2560m", 1048576),
    "batch-p512-b256-p2": ("batch", ZKS_P06, 512, 256, 2, "clock", "2560m", 1048576),
}

WORKLOADS = {
    "ct": ("/tmp/f25-fresh/ct.zks", REPO / "examples/credit-transfer/input.json", "/tmp/p06-ct.vk"),
    "batch": ("/tmp/f45-check.zks", REPO / "examples/credit-transfer-batch/input.json", "/tmp/p06-batch.vk"),
}


def field(log: str, key: str) -> str:
    m = re.search(rf"{re.escape(key)}=([0-9.]+)", log)
    return m.group(1) if m else "0"


def run_case(name: str) -> dict:
    workload, binary, cache_mib, block_kib, prefetch, policy, ram_flag, T = CASES[name]
    bundle, inp, vk = WORKLOADS[workload]
    proof = RES / f"{name}.proof"
    inst = RES / f"{name}.instance"
    logp = RES / f"{name}.log"
    env = os.environ.copy()
    env.update({
        "RAYON_NUM_THREADS": "1", "MALLOC_ARENA_MAX": "1",
        "ZKS_P06_RAM": str(cache_mib << 20),
        "ZKS_P06_BLOCK": str(block_kib << 10),
        "ZKS_P06_PREFETCH": str(prefetch),
        "ZKS_P06_POLICY": policy,
        "ZKS_P06_DIR": str(Path.home() / ".zksandbox/tmp/p06"),
        "ZKS_P06_STATS": "1",
    })
    cmd = [
        "/usr/bin/time", "-v", str(binary), "prove", bundle,
        "--input-file", str(inp), "--seed-hex", SEED,
        "--ram", ram_flag, "--scratch", "0",
        "--out", str(proof), "--instance", str(inst), "--memory-stats",
    ]
    t0 = time.monotonic()
    proc = subprocess.run(cmd, env=env, capture_output=True, text=True)
    wall = time.monotonic() - t0
    log = proc.stdout + proc.stderr
    logp.write_text(log, encoding="utf-8", newline="\n")
    if proc.returncode != 0:
        print(f"{name}: PROVE FAILED rc={proc.returncode}\n{log[-2000:]}", file=sys.stderr)
        raise SystemExit(1)
    el = re.search(r"Elapsed \(wall clock\) time \(h:mm:ss or m:ss\): (\S+)", log)
    if el:
        parts = [float(x) for x in el.group(1).split(":")]
        wall_s = sum(p * 60 ** (len(parts) - 1 - i) for i, p in enumerate(parts))
    else:
        wall_s = wall
    rss_kib = int(re.search(r"Maximum resident set size \(kbytes\): (\d+)", log).group(1))
    p06_line = [l for l in log.splitlines() if l.startswith("[p06-blockstore]")]
    p06 = p06_line[-1] if p06_line else ""
    verify = subprocess.run(
        [str(ZKS_BASE), "verify", "--vk", vk, "--instance", str(inst), "--proof", str(proof)],
        capture_output=True, text=True,
    )
    v = verify.stdout.strip().splitlines()[0] if verify.stdout.strip() else verify.stderr.strip()[:40]
    row = {
        "name": name, "workload": workload, "bin": binary.name, "T": T,
        "cache_mib": cache_mib, "block_kib": block_kib, "prefetch": prefetch,
        "policy": policy, "ram_flag": ram_flag,
        "wall_s": f"{wall_s:.2f}", "vmhwm_kib": rss_kib,
        "vmhwm_mib": f"{rss_kib / 1024:.1f}",
        "ram_peak_live_bytes": field(log, "ram_peak_live_bytes"),
        "bytes_read": field(p06, "bytes_read"),
        "bytes_written": field(p06, "bytes_written"),
        "hits": field(p06, "hits"), "misses": field(p06, "misses"),
        "prefetch_hits": field(p06, "prefetch_hits"),
        "hit_rate": field(p06, "hit_rate"),
        "evictions": field(p06, "evictions"),
        "dirty_writebacks": field(p06, "dirty_writebacks"),
        "prefetch_issues": field(p06, "prefetch_issues"),
        "proof_sha256": hashlib.sha256(proof.read_bytes()).hexdigest(),
        "proof_bytes": proof.stat().st_size,
        "verify": v, "log": str(logp.relative_to(REPO)),
    }
    if not TSV.exists():
        TSV.write_text("\t".join(COLUMNS) + "\n", encoding="utf-8", newline="\n")
    with TSV.open("a", encoding="utf-8", newline="\n") as f:
        f.write("\t".join(str(row[c]) for c in COLUMNS) + "\n")
    print(
        f"{name:22s} wall={row['wall_s']:>6}s rss={row['vmhwm_mib']:>7}MiB "
        f"verify={v:>3} sha={row['proof_sha256'][:16]} "
        f"io={row['bytes_read']}/{row['bytes_written']} hit={row['hit_rate']}",
        flush=True,
    )
    return row


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--reset", action="store_true", help="truncate matrix.tsv before running")
    ap.add_argument("cases", nargs="*", help="case names (default: all)")
    args = ap.parse_args()
    if args.reset:
        TSV.write_text("\t".join(COLUMNS) + "\n", encoding="utf-8", newline="\n")
    names = args.cases or list(CASES)
    for name in names:
        if name not in CASES:
            raise SystemExit(f"unknown case: {name}")
        run_case(name)


if __name__ == "__main__":
    main()
