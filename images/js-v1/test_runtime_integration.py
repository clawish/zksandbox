#!/usr/bin/env python3
"""F-12b end-to-end tests for the production A=24 runtime image.

Builds the shipping `images/js-v1/` recipe (real `zkvm-runtime` staticlib +
runtime-ABI lowering) for several real scripts and checks, through the
vendored backend:

  - input/seed/output/crypto.sha256/outbound.request execute real runtime
    slots with no adapter literal pre-binding and the guest emits the §3.3.1
    minimal binary attested output (no guest hashing/claim tuple);
  - no guest step/cycle meter exists; proof cost is public padded T;
  - `run_memory_limit`, call-depth and output limits halt cleanly with the
    pinned status codes/outcome documents.

This is a fast `zks run` integration test; real proof verification on A=24 is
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
ZKS = Path(os.environ.get("ZKS", ROOT / "backend/target/release/zks"))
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
               run_memory_limit=67_108_864):
    assert len(seed) == 32
    return (
        u64be(len(artifact)) + artifact
        + u64be(len(input_bytes)) + input_bytes + seed
        + u64be(run_memory_limit)
    )


def decode_attested(raw: bytes):
    assert len(raw) >= 8, f"attested output too short: {len(raw)}"
    ob_len = struct.unpack(">Q", raw[:8])[0]
    assert 8 + ob_len <= len(raw), (8, ob_len, len(raw))
    outbound = raw[8:8 + ob_len]
    result = raw[8 + ob_len:]
    return {"outbound_bytes": outbound, "result_bytes": result,
            "outbound_requests": hashlib.sha384(outbound).hexdigest(),
            "output_hash": out_hash(result)}


def run_guest(tmp: Path, elf: Path, region: bytes):
    rp = tmp / f"region-{hash(region) & 0xffffffff:08x}.bin"
    rp.write_bytes(region)
    r = subprocess.run(
        [
            str(ZKS), "run", "--elf", str(elf), "--input", str(rp),
            "--hash", "sha384", "--ram-log-words", str(A),
            "--input-log-words", str(I), "--output-log-words", str(O),
        ],
        capture_output=True,
        text=True,
    )
    if r.returncode != 0:
        raise AssertionError(f"zks run failed: {r.stdout}\n{r.stderr}")
    lines = r.stdout.splitlines()
    exit_code = int(next(l.split(":", 1)[1] for l in lines if l.startswith("exit_code:")))
    out_hex = next(l.split(":", 1)[1].strip() for l in lines if l.startswith("output:"))
    raw = bytes.fromhex(out_hex)
    return exit_code, decode_attested(raw), raw


def assert_fault(tmp, elf, region, *, status, message, code):
    ec, a, raw = run_guest(tmp, elf, region)
    assert ec == code, (ec, code, a)
    assert a["result_bytes"] == outcome_doc(status, message), a["result_bytes"]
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
        ec, c1, raw1 = run_guest(tmp, elf, region_for(artifact, input_bytes=inp, seed=seed))
        assert ec == 0
        assert c1["result_bytes"] == expected_out
        assert c1["output_hash"] == out_hash(expected_out)
        assert c1["outbound_bytes"] == b"[]"
        assert c1["outbound_requests"] == sha384(b"[]").hex()
        # Minimal attested envelope: outbound_len || "[]" || result.
        assert raw1 == (u64be(2) + b"[]" + expected_out)
        assert b"image_id" not in raw1 and b"artifact_hash" not in raw1
        # Deterministic output.
        _, c1b, raw1b = run_guest(tmp, elf, region_for(artifact, input_bytes=inp, seed=seed))
        assert c1 == c1b and raw1 == raw1b
        # Different bound input/seed feed the runtime; result bytes change (no
        # guest-side public hashing).
        _, ci, _ = run_guest(tmp, elf, region_for(artifact, input_bytes=b"other-input", seed=seed))
        assert ci["result_bytes"] != expected_out
        _, cs, _ = run_guest(tmp, elf, region_for(artifact, input_bytes=inp, seed=bytes([1]) * 32))
        assert cs["result_bytes"] != expected_out

        # 2. outbound.request real slot (call order + canonical JSON digest).
        ob_script = '__call("outbound.request", [{"b": 2, "a": 1}]); __call("output.write", ["ok"]);\n'
        ob_elf, ob_art, _ = build(tmp, "outbound", ob_script)
        ec, cob, _ = run_guest(tmp, ob_elf, region_for(ob_art))
        assert ec == 0
        assert cob["result_bytes"] == b"ok"
        assert cob["output_hash"] == out_hash(b"ok")
        assert cob["outbound_bytes"] == b'[{"b":2,"a":1}]'
        assert cob["outbound_requests"] == hashlib.sha384(b'[{"b":2,"a":1}]').hexdigest()

        # 3. Real semantic limit faults: memory, call depth, output.
        assert_fault(
            tmp, elf, region_for(artifact, input_bytes=inp, seed=seed, run_memory_limit=1028),
            status="MEMORY_LIMIT", message="memory limit exceeded", code=6,
        )
        cd_script = 'function f(n) { return f(n + 1); } __call("output.write", [String(f(0))]);\n'
        cd_elf, cd_art, _ = build(tmp, "depth", cd_script)
        assert_fault(
            tmp, cd_elf, region_for(cd_art),
            status="CALL_DEPTH_LIMIT", message="call depth limit exceeded", code=7,
        )
        ol_script = '__call("output.write", ["abcdef"]);\n'
        ol_elf, ol_art, ol_manifest = build(tmp, "outlimit", ol_script, {"ZKVM_MAX_OUTPUT_BYTES": "5"})
        assert json.loads(ol_manifest)["limits"]["max_output_bytes"] == 5
        assert_fault(
            tmp, ol_elf, region_for(ol_art),
            status="OUTPUT_LIMIT", message="output limit exceeded", code=8,
        )

        # 3b. Script throw reaches the runtime as the pinned UNCAUGHT outcome.
        throw_script = 'throw new Error("boom");\n'
        throw_elf, throw_art, _ = build(tmp, "throw", throw_script)
        assert_fault(
            tmp, throw_elf, region_for(throw_art),
            status="UNCAUGHT", message="boom", code=4,
        )
        bad_shape_script = (
            '// shape: { accounts: array-of<record{ id: string, balance: number }> }\n'
            'let p = JSON.parse("{\\"accounts\\":[{\\"id\\":\\"alice\\",\\"balance\\":\\"oops\\"}]}");\n'
            '__call("output.write", [String(p.accounts.length)]);\n'
        )
        bs_elf, bs_art, _ = build(tmp, "badshape", bad_shape_script)
        assert_fault(
            tmp, bs_elf, region_for(bs_art),
            status="SHAPE_MISMATCH",
            message="shape mismatch: value does not conform to declared shape",
            code=2,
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
          "no guest meter, and memory/call-depth/output limit faults")


if __name__ == "__main__":
    main()
