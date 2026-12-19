#!/usr/bin/env python3
"""P-02 deterministic A/T prover-memory sweep harness.

Builds the minimal RT-6a hello ELFs for selected iterations N (targeting padded
T = 2^15, 2^18, 2^19, 2^20), keygens per (A,T) ELF, and proves under
`om prove` with:
  - prover-budget model report (conservative host gate),
  - a strict OS RSS watchdog (default 7 GiB) + wall timeout,
  - per-child wait4 rusage peak RSS, proof bytes, instance T, raw logs.
A=28 is never attempted on this constrained 12 GiB host (existing OOM posture).
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
import platform
import shutil
import signal
import struct
import subprocess
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
OM = Path(os.environ.get("OM", ROOT / "backend/target/release/om"))
HELLO = ROOT / "compiler/crates/zkvm-runtime/hello/build_hello.sh"
GATE_EXAMPLE = ROOT / "compiler/crates/zkvm-receipt/examples/prover_gate.rs"
N_FOR_T = {32768: 100, 262144: 800, 524288: 1600, 1048576: 3600}
TARGET_T = [32768, 262144, 524288, 1048576]
AS = [16, 20, 24, 26]
A28_NOTE = (
    "NOT ATTEMPTED: host is the constrained ~12 GiB WSL host (11.68 GiB RAM + 8 GiB swap); "
    "documented prior A=28 hello `om prove` OOM-kill at ~10.7 GiB anon RSS (images/js-v1-a28/README.md). "
    "No silent A=28 attempt; recorded as unmeasurable on this host."
)
GATE_BUDGET = 7 * 1024 * 1024 * 1024  # 7 GiB conservative sweep gate budget


def sha256_file(p: Path) -> str:
    h = hashlib.sha256()
    with open(p, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def meminfo() -> dict:
    d = {}
    with open("/proc/meminfo") as f:
        for line in f:
            k, v = line.split(":", 1)
            d[k] = v.strip()
    return d


def hardware() -> dict:
    mi = meminfo()
    model = platform.processor()
    try:
        for line in open("/proc/cpuinfo"):
            if line.startswith("model name"):
                model = line.split(":", 1)[1].strip()
                break
    except OSError:
        pass
    return {
        "platform": platform.platform(),
        "kernel": platform.release(),
        "machine_model": model,
        "nproc": os.cpu_count(),
        "mem_total_kib": int(mi.get("MemTotal", "0").split()[0]),
        "mem_available_kib_at_start": int(mi.get("MemAvailable", "0").split()[0]),
        "swap_total_kib": int(mi.get("SwapTotal", "0").split()[0]),
        "swap_free_kib_at_start": int(mi.get("SwapFree", "0").split()[0]),
        "om_path": str(OM),
        "om_sha256": sha256_file(OM),
    }


def model_estimate(a: int, t: int) -> int:
    # Same conservative formula as zkvm_receipt::prover_budget.
    return 64 * 1024 * 1024 + 256 * (1 << a) + 2048 * t


def parse_omin_t(path: Path) -> int:
    b = path.read_bytes()
    if len(b) < 13 or b[:5] != b"OMIN\x01":
        raise ValueError("not OMIN v1")
    return struct.unpack_from("<Q", b, 5)[0]


def run_prove(cmd: list[str], out_path: Path, max_rss_kib: int, timeout_s: int) -> dict:
    stdout_p = out_path.with_suffix(".stdout")
    stderr_p = out_path.with_suffix(".stderr")
    start = time.monotonic()
    peak_sample_kib = 0
    with open(stdout_p, "wb") as so, open(stderr_p, "wb") as se:
        proc = subprocess.Popen(cmd, stdout=so, stderr=se, start_new_session=True)
        status = None
        rusage = None
        killed_reason = None
        while True:
            pid, st, ru = os.wait4(proc.pid, os.WNOHANG)
            if pid != 0:
                status = st
                rusage = ru
                break
            # Sample process RSS from /proc and enforce memory/time safety guard.
            rss_kib = 0
            try:
                with open(f"/proc/{proc.pid}/status") as f:
                    for line in f:
                        if line.startswith("VmRSS:"):
                            rss_kib = int(line.split()[1])
                            break
            except OSError:
                pass
            peak_sample_kib = max(peak_sample_kib, rss_kib)
            elapsed = time.monotonic() - start
            if rss_kib > max_rss_kib:
                killed_reason = f"RSS_GUARD_EXCEEDED {rss_kib} KiB > {max_rss_kib} KiB"
                break
            if elapsed > timeout_s:
                killed_reason = f"WALL_TIMEOUT > {timeout_s}s"
                break
            # Abort if host free memory gets dangerously low.
            mi = meminfo()
            avail = int(mi.get("MemAvailable", "0").split()[0])
            if avail < 768 * 1024:
                killed_reason = f"HOST_MEM_AVAILABLE_LOW {avail} KiB"
                break
            time.sleep(0.05)
        if killed_reason:
            try:
                os.killpg(proc.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            _pid, status, rusage = os.wait4(proc.pid, 0)
    wall = time.monotonic() - start
    stdout = stdout_p.read_text(errors="replace")
    stderr = stderr_p.read_text(errors="replace")
    exit_code = os.waitstatus_to_exitcode(status) if status is not None else None
    ru_maxrss_kib = int(rusage.ru_maxrss) if rusage is not None else None
    return {
        "exit_code": exit_code,
        "wall_seconds": round(wall, 3),
        "ru_maxrss_kib": ru_maxrss_kib,
        "ru_maxrss_mib": round(ru_maxrss_kib / 1024.0, 1) if ru_maxrss_kib else None,
        "ru_maxrss_gib": round(ru_maxrss_kib / 1048576.0, 3) if ru_maxrss_kib else None,
        "sampled_peak_kib": peak_sample_kib,
        "killed_reason": killed_reason,
        "stdout": stdout.strip(),
        "stderr": stderr.strip()[-4000:],
    }


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", default=str(ROOT / "probes/p02-sweep/results.json"))
    ap.add_argument("--max-rss-kib", type=int, default=7 * 1024 * 1024, help="OS RSS watchdog threshold in KiB (default 7 GiB)")
    ap.add_argument("--timeout", type=int, default=300, help="per-proof wall timeout seconds")
    ap.add_argument("--keep", action="store_true")
    args = ap.parse_args()
    if not OM.exists():
        print(f"missing om binary: {OM}", file=sys.stderr)
        return 2
    out_path = Path(args.out)
    out_path.parent.mkdir(parents=True, exist_ok=True)
    tmp = Path(tempfile.mkdtemp(prefix="zkvm-p02-sweep-"))
    report = {
        "generated_by": "probes/p02-sweep/run_sweep.py",
        "git_head": subprocess.run(["git", "-C", str(ROOT), "rev-parse", "HEAD"], capture_output=True, text=True).stdout.strip(),
        "hardware": hardware(),
        "settings": {
            "targets_T": TARGET_T,
            "N_for_T": {str(k): v for k, v in N_FOR_T.items()},
            "A_attempted": AS,
            "A_not_attempted": [28],
            "rss_watchdog_kib": args.max_rss_kib,
            "prove_timeout_s": args.timeout,
            "conservative_gate_budget_bytes": GATE_BUDGET,
            "om_prove_cmd_template": "om prove --vk <vk> --elf <elf> --input <empty> --out <proof> --instance <inst> --max-cycles <T>",
        },
        "elfs": {},
        "rows": [],
        "a28_posture": A28_NOTE,
    }

    # Build one ELF per target T / N.
    for T in TARGET_T:
        n = N_FOR_T[T]
        prefix = tmp / f"hello_n{n}"
        r = subprocess.run(["bash", str(HELLO), str(n), str(prefix)], cwd=ROOT,
                           capture_output=True, text=True, timeout=180)
        if r.returncode != 0:
            raise SystemExit(f"hello build failed N={n}: {r.stderr or r.stdout}")
        elf = prefix.with_suffix(".elf")
        report["elfs"][str(T)] = {"N": n, "elf": str(elf), "elf_sha256": sha256_file(elf)}
    empty_input = tmp / "empty.bin"
    empty_input.write_bytes(b"")
    # Build the prover budget gate CLI once for its recorded admission estimate.
    gate = subprocess.run(["cargo", "build", "--quiet", "-p", "zkvm-receipt", "--example", "prover_gate"],
                          cwd=ROOT / "compiler", capture_output=True, text=True)
    if gate.returncode != 0:
        raise SystemExit(f"prover_gate build failed: {gate.stderr or gate.stdout}")
    gate_bin = ROOT / "compiler/target/debug/examples/prover_gate"

    def save():
        out_path.write_text(json.dumps(report, indent=2) + "\n")

    for A in AS:
        for T in TARGET_T:
            n = N_FOR_T[T]
            elf = tmp / f"hello_n{n}.elf"
            gate_r = subprocess.run([str(gate_bin), "--a", str(A), "--t", str(T),
                                     "--max-memory-bytes", str(GATE_BUDGET)],
                                    capture_output=True, text=True)
            gate_admitted = gate_r.returncode == 0
            gate_log = (gate_r.stdout or gate_r.stderr).strip()
            row = {
                "A": A,
                "T": T,
                "N": n,
                "t_hex": hex(T),
                "model_estimate_bytes": model_estimate(A, T),
                "model_estimate_gib": round(model_estimate(A, T) / 1073741824.0, 3),
                "prover_gate_7gib": "ADMITTED" if gate_admitted else "REFUSED",
                "prover_gate_log": gate_log,
                "outcome": None,
                "proof_bytes": None,
                "instance_T": None,
                "wall_seconds": None,
                "peak_rss_kib": None,
                "peak_rss_mib": None,
                "peak_rss_gib": None,
                "proof_sha256": None,
            }
            kr = tmp / f"keygen-a{A}-t{T}.bin"
            kg = subprocess.run([str(OM), "keygen", "--elf", str(elf), "--out", str(kr),
                                 "--hash", "sha384", "--ram-log-words", str(A),
                                 "--input-log-words", "12", "--output-log-words", "8",
                                 "--pcs", "ligerito", "--profile", "provable-120"],
                                capture_output=True, text=True, timeout=180)
            if kg.returncode != 0:
                row["outcome"] = "KEYGEN_FAILED"
                row["stderr_tail"] = (kg.stderr or kg.stdout)[-1000:]
                report["rows"].append(row); save()
                print(f"ROW A={A} T={T} KEYGEN_FAILED", flush=True)
                continue
            # Check host memory right before proving.
            avail = int(meminfo().get("MemAvailable", "0").split()[0])
            if avail < 2 * 1024 * 1024:
                row["outcome"] = "REFUSED_LOW_HOST_MEMORY"
                row["prover_gate_log"] += f"; MemAvailable={avail} KiB < 2 GiB"
                report["rows"].append(row); save()
                print(f"ROW A={A} T={T} REFUSED_LOW_HOST_MEMORY avail={avail}KiB", flush=True)
                continue
            proof = tmp / f"proof-a{A}-t{T}.bin"
            inst = tmp / f"inst-a{A}-t{T}.bin"
            cmd = [str(OM), "prove", "--vk", str(kr), "--elf", str(elf),
                   "--input", str(empty_input), "--out", str(proof),
                   "--instance", str(inst), "--max-cycles", str(T)]
            res = run_prove(cmd, tmp / f"prove-a{A}-t{T}", args.max_rss_kib, args.timeout)
            row["wall_seconds"] = res["wall_seconds"]
            row["peak_rss_kib"] = res["ru_maxrss_kib"]
            row["peak_rss_mib"] = res["ru_maxrss_mib"]
            row["peak_rss_gib"] = res["ru_maxrss_gib"]
            row["sampled_peak_kib"] = res["sampled_peak_kib"]
            row["prove_stdout"] = res["stdout"]
            if res["killed_reason"]:
                row["outcome"] = "ABORTED_" + res["killed_reason"].split()[0]
                row["killed_reason"] = res["killed_reason"]
            elif res["exit_code"] != 0:
                row["outcome"] = "FAILED"
                row["exit_code"] = res["exit_code"]
                row["stderr_tail"] = res["stderr"]
            elif not proof.exists() or proof.stat().st_size == 0:
                row["outcome"] = "FAILED_NO_PROOF"
                row["stderr_tail"] = res["stderr"]
            else:
                row["outcome"] = "SUCCESS"
                row["proof_bytes"] = proof.stat().st_size
                row["proof_sha256"] = sha256_file(proof)
                row["instance_T"] = parse_omin_t(inst) if inst.exists() else None
                if row["instance_T"] != T:
                    row["outcome"] = f"T_MISMATCH(expected={T},got={row['instance_T']})"
            report["rows"].append(row)
            save()
            print(
                f"ROW A={A} T={T} gate={row['prover_gate_7gib']} outcome={row['outcome']} "
                f"rss_mib={row['peak_rss_mib']} wall_s={row['wall_seconds']} proof_bytes={row['proof_bytes']}",
                flush=True,
            )
    # A=28 explicit rows: never attempted on constrained host.
    for T in TARGET_T:
        report["rows"].append({
            "A": 28, "T": T, "N": N_FOR_T[T], "t_hex": hex(T),
            "model_estimate_bytes": model_estimate(28, T),
            "model_estimate_gib": round(model_estimate(28, T) / 1073741824.0, 3),
            "prover_gate_7gib": "REFUSED",
            "prover_gate_log": A28_NOTE,
            "outcome": "NOT_ATTEMPTED_CONSTRAINED_HOST",
            "proof_bytes": None, "instance_T": None, "wall_seconds": None,
            "peak_rss_kib": None, "peak_rss_mib": None, "peak_rss_gib": None,
            "proof_sha256": None,
        })
    save()
    if not args.keep:
        shutil.rmtree(tmp, ignore_errors=True)
    else:
        print(f"kept temp dir: {tmp}")
    print(f"wrote {out_path}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
