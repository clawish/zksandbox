#!/usr/bin/env python3
"""F-12b end-to-end tests for the production A=24 runtime image.

Builds the shipping `images/js-v1/` recipe (real `zkvm-runtime` staticlib +
runtime-ABI lowering) for several real scripts and checks, through the
vendored backend:

  - input/seed/output/crypto.sha256/outbound.request execute real runtime
    slots with no adapter literal pre-binding and the guest emits the §3.3.1
    minimal binary attested output (no guest hashing/claim tuple);
  - `steps_used` is the runtime's §4.3 wasm-boundary count (deterministic,
    script-dependent, never the backend cycle ceiling);
  - `step_limit`, `max_cycles`, `run_memory_limit`, call-depth and output
    limits halt cleanly with the pinned status codes/outcome documents.

This is a fast `om run` integration test; real proof verification on A=24 is
covered separately in `spec/notes/f12-runtime-integration.md` (F-12c).
"""
import hashlib
import json
import os
import struct
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
IMG = Path(__file__).resolve().parent
OM = Path(os.environ.get("OM", ROOT / "backend/target/release/om"))
A, I, O = 24, 18, 8


def sha384(*parts):
    h = hashlib.sha384()
    for p in parts:
        h.update(p)
    return h.digest()


def u64be(n):
    return struct.pack(">Q", n)


def out_hash(data: bytes) -> str:
    return sha384(b"zksandbox/output/v1\0", u64be(len(data)), data).hex()


def outcome_doc(status: str, message: str) -> bytes:
    return json.dumps(
        {"status": status, "error": {"name": "Error", "message": message}},
        separators=(",", ":"),
    ).encode()


def build(tmp: Path, tag: str, script_text: str, extra_env=None):
    script = tmp / f"{tag}.js"
    script.write_text(script_text)
    out = tmp / f"img-{tag}"
    env = dict(os.environ, ZKVM_SCRIPT=str(script), **(extra_env or {}))
    r = subprocess.run(
        ["bash", str(IMG / "build.sh"), str(out)],
        env=env,
        capture_output=True,
        text=True,
    )
    if r.returncode != 0:
        raise AssertionError(f"build failed for {tag}:\n{r.stdout}\n{r.stderr}")
    artifact = (out / "artifact.bin").read_bytes()
    manifest = (out / "manifest.json").read_bytes()
    return out / "runtime.elf", artifact, manifest


def region_for(artifact: bytes, *, input_bytes=b"", seed=bytes(32),
               step_limit=10_000_000, run_memory_limit=67_108_864,
               max_cycles=4_194_304):
    assert len(seed) == 32
    return (
        u64be(len(artifact)) + artifact
        + u64be(len(input_bytes)) + input_bytes + seed
        + u64be(step_limit) + u64be(run_memory_limit) + u64be(max_cycles)
    )


def decode_attested(raw: bytes):
    assert len(raw) >= 16, f"attested output too short: {len(raw)}"
    steps = struct.unpack(">Q", raw[:8])[0]
    ob_len = struct.unpack(">Q", raw[8:16])[0]
    assert 16 + ob_len <= len(raw), (16, ob_len, len(raw))
    outbound = raw[16:16 + ob_len]
    result = raw[16 + ob_len:]
    return {"steps_used": steps, "outbound_bytes": outbound, "result_bytes": result,
            "outbound_requests": hashlib.sha384(outbound).hexdigest(),
            "output_hash": out_hash(result)}


def run_guest(tmp: Path, elf: Path, region: bytes, max_cycles: int):
    rp = tmp / f"region-{hash(region) & 0xffffffff:08x}.bin"
    rp.write_bytes(region)
    r = subprocess.run(
        [
            str(OM), "run", "--elf", str(elf), "--input", str(rp),
            "--hash", "sha384", "--ram-log-words", str(A),
            "--input-log-words", str(I), "--output-log-words", str(O),
            "--max-cycles", str(max_cycles),
        ],
        capture_output=True,
        text=True,
    )
    if r.returncode != 0:
        raise AssertionError(f"om run failed: {r.stdout}\n{r.stderr}")
    lines = r.stdout.splitlines()
    exit_code = int(next(l.split(":", 1)[1] for l in lines if l.startswith("exit_code:")))
    out_hex = next(l.split(":", 1)[1].strip() for l in lines if l.startswith("output:"))
    raw = bytes.fromhex(out_hex)
    return exit_code, decode_attested(raw), raw


def assert_fault(tmp, elf, region, max_cycles, *, status, message, code, steps):
    ec, a, raw = run_guest(tmp, elf, region, max_cycles)
    assert ec == code, (ec, code, a)
    assert a["result_bytes"] == outcome_doc(status, message), a["result_bytes"]
    assert a["steps_used"] == steps, (a["steps_used"], steps)
    assert a["output_hash"] == out_hash(outcome_doc(status, message)), a["output_hash"]
    assert a["outbound_bytes"] == b"[]"
    assert a["outbound_requests"] == sha384(b"[]").hex()
    return a


def main():
    with tempfile.TemporaryDirectory(prefix="zks-f12b-") as td:
        tmp = Path(td)

        # 1. Real input/seed/output/sha256 script.
        script = (
            'let s = readInput(); let d = __seed(); '
            'let h = __call("crypto.sha256", [s]); '
            '__call("output.write", [s]); __call("output.write", ["|"]); '
            '__call("output.write", [d]); __call("output.write", ["|"]); '
            '__call("output.write", [h]);\n'
        )
        elf, artifact, manifest = build(tmp, "main", script)
        inp = b"runtime-input"
        seed = bytes(range(32))
        expected_out = (
            inp + b"|" + seed.hex().encode() + b"|"
            + hashlib.sha256(inp).hexdigest().encode()
        )
        ec, c1, raw1 = run_guest(tmp, elf, region_for(artifact, input_bytes=inp, seed=seed), 4_194_304)
        assert ec == 0
        assert c1["result_bytes"] == expected_out
        assert c1["output_hash"] == out_hash(expected_out)
        assert c1["outbound_bytes"] == b"[]"
        assert c1["outbound_requests"] == sha384(b"[]").hex()
        # Minimal attested envelope: steps || outbound_len || "[]" || result.
        assert raw1 == (u64be(c1["steps_used"]) + u64be(2) + b"[]" + expected_out)
        assert b"image_id" not in raw1 and b"artifact_hash" not in raw1
        # Deterministic runtime step count, script-dependent, not backend T.
        _, c1b, raw1b = run_guest(tmp, elf, region_for(artifact, input_bytes=inp, seed=seed), 4_194_304)
        assert c1 == c1b and raw1 == raw1b
        assert 0 < c1["steps_used"] < 10_000
        assert c1["steps_used"] not in (4_194_304, 2_097_152, 1_048_576)
        # Different bound input/seed feed the runtime; result bytes change while
        # the guest test count stays the same (no guest-side public hashing).
        _, ci, _ = run_guest(tmp, elf, region_for(artifact, input_bytes=b"other-input", seed=seed), 4_194_304)
        assert ci["result_bytes"] != expected_out
        assert ci["steps_used"] == c1["steps_used"]
        _, cs, _ = run_guest(tmp, elf, region_for(artifact, input_bytes=inp, seed=bytes([1]) * 32), 4_194_304)
        assert cs["result_bytes"] != expected_out
        assert cs["steps_used"] == c1["steps_used"]

        # 2. outbound.request real slot (call order + canonical JSON digest).
        ob_script = '__call("outbound.request", [{"b": 2, "a": 1}]); __call("output.write", ["ok"]);\n'
        ob_elf, ob_art, _ = build(tmp, "outbound", ob_script)
        ec, cob, _ = run_guest(tmp, ob_elf, region_for(ob_art, max_cycles=20_000_000), 20_000_000)
        assert ec == 0
        assert cob["result_bytes"] == b"ok"
        assert cob["output_hash"] == out_hash(b"ok")
        assert cob["outbound_bytes"] == b'[{"b":2,"a":1}]'
        assert cob["outbound_requests"] == hashlib.sha384(b'[{"b":2,"a":1}]').hexdigest()
        assert 0 < cob["steps_used"] < 10_000

        # 3. Real limit faults: step, cycle budget, memory, call depth, output.
        assert_fault(
            tmp, elf, region_for(artifact, input_bytes=inp, seed=seed, step_limit=10),
            4_194_304, status="STEP_LIMIT", message="step limit exceeded", code=5, steps=10,
        )
        assert_fault(
            tmp, elf, region_for(artifact, input_bytes=inp, seed=seed, max_cycles=30),
            4_194_304, status="STEP_LIMIT", message="cycle budget exhausted", code=5, steps=1,
        )
        assert_fault(
            tmp, elf, region_for(artifact, input_bytes=inp, seed=seed, run_memory_limit=1028),
            4_194_304, status="MEMORY_LIMIT", message="memory limit exceeded", code=6, steps=1,
        )
        cd_script = 'function f(n) { return f(n + 1); } __call("output.write", [String(f(0))]);\n'
        cd_elf, cd_art, _ = build(tmp, "depth", cd_script)
        assert_fault(
            tmp, cd_elf, region_for(cd_art, max_cycles=20_000_000), 20_000_000,
            status="CALL_DEPTH_LIMIT", message="call depth limit exceeded", code=7, steps=4098,
        )
        ol_script = '__call("output.write", ["abcdef"]);\n'
        ol_elf, ol_art, ol_manifest = build(tmp, "outlimit", ol_script, {"ZKVM_MAX_OUTPUT_BYTES": "5"})
        assert json.loads(ol_manifest)["limits"]["max_output_bytes"] == 5
        assert_fault(
            tmp, ol_elf, region_for(ol_art), 4_194_304,
            status="OUTPUT_LIMIT", message="output limit exceeded", code=8, steps=41,
        )

        # 4. Closed slot table: an unlisted slot is a compile-stage reject.
        bad = tmp / "bad.js"
        bad.write_text('__call("host.evil", ["x"]);\n')
        bad_out = tmp / "bad.wasm"
        r = subprocess.run(
            ["node", str(ROOT / "compiler/tools/lower/lower.mjs"), str(bad), str(bad_out)],
            env=dict(os.environ, ZKVM_RUNTIME_ABI="1"),
            capture_output=True,
            text=True,
        )
        assert r.returncode != 0 and "unknown slot" in (r.stdout + r.stderr)

    print("F-12b runtime integration tests PASS: real input/seed/slot/output, "
          "runtime steps, and step/cycle/memory/call-depth/output limit faults")


if __name__ == "__main__":
    main()
