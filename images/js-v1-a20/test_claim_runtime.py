#!/usr/bin/env python3
"""V-01a tests for the minimal attested-output js-v1-a20 runtime.

Builds the real A=20 RV64I image/ELF from the shipping recipe, runs it under the
vendored backend and checks the §3.3.1 minimal binary attested output
(`steps_used || outbound_len || outbound_bytes || result_bytes`), deterministic
repeat, alternate real script result, and that no module hashing/claim work is
done in the guest. Native host/verifier derivation is exercised by
`verifier/v01-e2e.mjs`.
"""
import hashlib, json, os, struct, subprocess, sys, tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
IMG = Path(__file__).resolve().parent
OM = Path(os.environ.get("OM", ROOT / "backend/target/release/om"))
BASH = "bash"
A, I, O = 20, 12, 8


def u64be(n):
    return struct.pack(">Q", n)


def region_bytes(artifact, input_bytes, seed, limits):
    assert len(seed) == 32
    return (u64be(len(artifact)) + artifact + u64be(len(input_bytes))
            + input_bytes + seed + u64be(limits[0]) + u64be(limits[1])
            + u64be(limits[2]))


def run_guest(tmp, elf, artifact, manifest_bytes, *, input_bytes, seed, limits,
              result, run_cycles=1_048_576):
    region = region_bytes(artifact, input_bytes, seed, limits)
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
    expected = u64be(1) + u64be(2) + b"[]" + result
    assert exit_code == 0, (exit_code, r.stdout, r.stderr)
    assert got == expected, f"attested output mismatch\n got={got!r}\nwant={expected!r}"
    # No guest-side module claims/commitments in the attested bytes.
    assert manifest_bytes[:16] not in got
    assert b"artifact_hash" not in got and b"image_id" not in got
    assert hashlib.sha384(result).hexdigest().encode() not in got
    return got, expected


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

        out1, exp1 = run_guest(tmp, elf, artifact, manifest_bytes,
                               input_bytes=base_in, seed=base_seed, limits=limits,
                               result=b"hello")
        out2, _ = run_guest(tmp, elf, artifact, manifest_bytes,
                            input_bytes=base_in, seed=base_seed, limits=limits,
                            result=b"hello")
        assert out1 == out2 == exp1

        # Different input/seed/limits do not change the script-only envelope
        # (the guest does not hash public bytes; host derives commitments).
        outi, _ = run_guest(tmp, elf, artifact, manifest_bytes,
                            input_bytes=b"input-A", seed=bytes([1]) * 32,
                            limits=(9_999_999, 2_097_152, 1_500_000),
                            result=b"hello")
        assert outi == out1

        # Output/script sensitivity: build a second real script through the same
        # lower -> bridge -> clang -> keygen -> manifest path.
        alt_script = tmp / "alt.js"
        alt_script.write_text('__call("output.write", ["world"]);\n')
        alt = tmp / "alt"
        env = dict(os.environ, ZKVM_SCRIPT=str(alt_script))
        subprocess.run([BASH, str(IMG / "build.sh"), str(alt)],
                       check=True, env=env, stdout=subprocess.DEVNULL)
        alt_elf, alt_artifact, alt_manifest = image_inputs(alt, alt / "manifest.json")
        outw, expw = run_guest(tmp, alt_elf, alt_artifact, alt_manifest,
                               input_bytes=base_in, seed=base_seed, limits=limits,
                               result=b"world")
        assert outw == expw and outw != out1
        assert outw.endswith(b"world")

    print("V-01a minimal attested runtime tests PASS: exact envelope, deterministic, "
          "alternate-script result, no guest claims/hashes")


if __name__ == "__main__":
    main()
