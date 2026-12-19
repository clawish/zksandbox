#!/usr/bin/env python3
"""V-01a tests for the claim-emitting js-v1-a20 runtime.

Builds the real A=20 RV64I image/ELF from the shipping recipe, runs it under the
vendored backend with varied bound input/seed/limits and an alternate real
script, and checks byte-exact canonical claim-tuple output + field sensitivity.
Note: steps_used here is the minimal shim counter (entry + one per SHA-384
block), not the §4.3 runtime step counter; V-01 only tests claim plumbing.
"""
import hashlib, json, os, struct, subprocess, sys, tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
IMG = Path(__file__).resolve().parent
OM = Path(os.environ.get("OM", ROOT / "backend/target/release/om"))
BASH = "bash"
A, I, O = 20, 12, 8


def sha384(*parts):
    h = hashlib.sha384()
    for p in parts:
        h.update(p)
    return h.digest()


def u64be(n):
    return struct.pack(">Q", n)


def sha_blocks(n):
    q, r = divmod(n, 128)
    return q + (1 if r <= 111 else 2)


def canonical_claim(*, image_id, artifact_hash, input_hash, limits, output_hash,
                    status, steps_used, outbound):
    return (
        '{"image_id":' + json.dumps(image_id) +
        ',"artifact_hash":' + json.dumps(artifact_hash) +
        ',"input_hash":' + json.dumps(input_hash) +
        ',"step_limit":' + str(limits[0]) +
        ',"run_memory_limit":' + str(limits[1]) +
        ',"max_cycles":' + str(limits[2]) +
        ',"output_hash":' + json.dumps(output_hash) +
        ',"status":' + json.dumps(status) +
        ',"steps_used":' + str(steps_used) +
        ',"outbound_requests":' + json.dumps(outbound) + '}'
    ).encode()


def run_guest(tmp, elf, artifact, manifest_bytes, *, input_bytes, seed, limits,
              program_output, run_cycles=1_048_576):
    assert len(seed) == 32
    image_id = sha384(b"zksandbox/image/v1\0", manifest_bytes).hex()
    artifact_hash = sha384(b"zksandbox/artifact/v1\0", artifact).hex()
    input_hash = sha384(b"zksandbox/input/v1\0", u64be(len(input_bytes)),
                        input_bytes, seed).hex()
    output_hash = sha384(b"zksandbox/output/v1\0", u64be(len(program_output)),
                         program_output).hex()
    outbound = sha384(b"[]").hex()
    steps = (1 + sha_blocks(22 + len(artifact))
             + sha_blocks(18 + 1 + 8 + len(input_bytes) + 32)
             + sha_blocks(19 + 1 + 8 + len(program_output))
             + sha_blocks(2))
    expected = canonical_claim(
        image_id=image_id, artifact_hash=artifact_hash, input_hash=input_hash,
        limits=limits, output_hash=output_hash, status="OK",
        steps_used=steps, outbound=outbound,
    )
    region = (u64be(len(artifact)) + artifact + u64be(len(input_bytes))
              + input_bytes + seed + u64be(limits[0]) + u64be(limits[1])
              + u64be(limits[2]))
    rp = tmp / f"region-{len(region)}-{hash(input_bytes) & 0xffff}.bin"
    rp.write_bytes(region)
    r = subprocess.run([
        str(OM), "run", "--elf", str(elf), "--input", str(rp),
        "--hash", "sha384", "--ram-log-words", str(A),
        "--input-log-words", str(I), "--output-log-words", str(O),
        "--max-cycles", str(run_cycles),
    ], check=True, capture_output=True, text=True)
    lines = r.stdout.splitlines()
    exit_code = int(next(l.split(":", 1)[1] for l in lines if l.startswith("exit_code:")))
    out_hex = next(l.split(":", 1)[1].strip() for l in lines if l.startswith("output:"))
    got = bytes.fromhex(out_hex)
    assert exit_code == 0, (exit_code, r.stdout, r.stderr)
    assert got == expected, f"claim tuple mismatch\n got={got!r}\nwant={expected!r}"
    return got, json.loads(got), expected


def image_inputs(outdir, manifest_path):
    manifest_bytes = Path(manifest_path).read_bytes()
    artifact = (Path(outdir) / "artifact.bin").read_bytes()
    elf = Path(outdir) / "runtime.elf"
    return elf, artifact, manifest_bytes


def main():
    with tempfile.TemporaryDirectory(prefix="zks-v01a-") as td:
        tmp = Path(td)
        base = tmp / "hello"
        subprocess.run([BASH, str(IMG / "build.sh"), str(base)],
                       check=True, stdout=subprocess.DEVNULL)
        elf, artifact, manifest_bytes = image_inputs(base, IMG / "manifest.json")
        limits = (10_000_000, 4_194_304, 1_048_576)
        base_in = b""
        base_seed = bytes(32)

        claim_bytes, claim, expected = run_guest(
            tmp, elf, artifact, manifest_bytes, input_bytes=base_in,
            seed=base_seed, limits=limits, program_output=b"hello")
        # Byte-exact canonical tuple + deterministic repeat.
        again, claim2, _ = run_guest(
            tmp, elf, artifact, manifest_bytes, input_bytes=base_in,
            seed=base_seed, limits=limits, program_output=b"hello")
        assert claim_bytes == again and claim == claim2
        assert claim["image_id"] == sha384(b"zksandbox/image/v1\0", manifest_bytes).hex()
        assert claim["output_hash"] == sha384(
            b"zksandbox/output/v1\0", u64be(5), b"hello").hex()
        assert claim["outbound_requests"] == sha384(b"[]").hex()
        # Program output is separate: backend output is the claim tuple, not "hello".
        assert b"hello" not in claim_bytes

        # Input bytes sensitivity.
        in_a = b"input-A"
        in_b = b"input-B"
        _, ca, _ = run_guest(tmp, elf, artifact, manifest_bytes, input_bytes=in_a,
                             seed=base_seed, limits=limits, program_output=b"hello")
        _, cb, _ = run_guest(tmp, elf, artifact, manifest_bytes, input_bytes=in_b,
                             seed=base_seed, limits=limits, program_output=b"hello")
        assert ca["input_hash"] != cb["input_hash"]
        assert ca["input_hash"] != claim["input_hash"]
        for k in ("image_id", "artifact_hash", "output_hash", "status", "steps_used"):
            assert ca[k] == cb[k], k

        # Seed sensitivity.
        _, cs1, _ = run_guest(tmp, elf, artifact, manifest_bytes, input_bytes=base_in,
                              seed=bytes([1]) * 32, limits=limits, program_output=b"hello")
        _, cs2, _ = run_guest(tmp, elf, artifact, manifest_bytes, input_bytes=base_in,
                              seed=bytes([2]) * 32, limits=limits, program_output=b"hello")
        assert cs1["input_hash"] != cs2["input_hash"]
        for k in ("image_id", "artifact_hash", "output_hash", "status", "steps_used"):
            assert cs1[k] == cs2[k], k

        # Run-limit fields sensitivity (all three committed directly in claim).
        lim2 = (9_999_999, 2_097_152, 1_500_000)
        _, cl, _ = run_guest(tmp, elf, artifact, manifest_bytes, input_bytes=base_in,
                             seed=base_seed, limits=lim2, program_output=b"hello")
        assert (cl["step_limit"], cl["run_memory_limit"], cl["max_cycles"]) == lim2
        for k in ("image_id", "artifact_hash", "input_hash", "output_hash"):
            assert cl[k] == claim[k], k

        # Output/script sensitivity: build a second real script through the same
        # lower -> bridge -> clang -> keygen -> manifest path.
        alt_script = tmp / "alt.js"
        alt_script.write_text('__call("output.write", ["world"]);\n')
        alt = tmp / "alt"
        env = dict(os.environ, ZKVM_SCRIPT=str(alt_script))
        subprocess.run([BASH, str(IMG / "build.sh"), str(alt)],
                       check=True, env=env, stdout=subprocess.DEVNULL)
        alt_elf, alt_artifact, alt_manifest = image_inputs(alt, alt / "manifest.json")
        # Alternate artifact has its own image_id/artifact_hash; output is "world".
        _, cw, _ = run_guest(tmp, alt_elf, alt_artifact, alt_manifest,
                             input_bytes=base_in, seed=base_seed, limits=limits,
                             program_output=b"world")
        assert cw["output_hash"] == sha384(
            b"zksandbox/output/v1\0", u64be(5), b"world").hex()
        assert cw["output_hash"] != claim["output_hash"]
        assert cw["image_id"] != claim["image_id"]
        assert cw["artifact_hash"] != claim["artifact_hash"]

    print("V-01a claim runtime tests PASS: byte-exact canonical tuple, deterministic, "
          "input/seed/limit/output field sensitivity")


if __name__ == "__main__":
    main()
