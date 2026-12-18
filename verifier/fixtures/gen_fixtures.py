#!/usr/bin/env python3
"""Generate the F-08 real-seal verifier fixtures (run once; checked in).

Uses clang-20 + backend/target/release/om to build two minimal guest ELFs under
the pinned provable-120/sha384/ligerito profile (A=11,I=8,O=8), keygen, construct
canonical manifest/artifact/bound-region, prove, and write:
  verifier/fixtures/<name>/{manifest.json,artifact.bin,receipt.json,output.bin,region.bin,guest.elf}
where <name> is `ok` (status OK, exit 0) or `internal_fault` (synthetic
INTERNAL_FAULT, exit 9).
"""
import hashlib, json, os, struct, subprocess, sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
HERE = Path(__file__).resolve().parent
OM = Path(os.environ.get("OM", ROOT / "backend/target/release/om"))
CLANG = os.environ.get("CLANG", str(Path.home() / ".local/bin/clang-20"))
A, I, O = 11, 8, 8
STEP_LIMIT = 10_000_000
RUN_MEMORY_LIMIT = 8192
MAX_CYCLES = 4_194_304
SEED = bytes(range(0x10, 0x30))
STEPS_USED = 42

def sha384(parts):
    h = hashlib.sha384()
    for p in parts:
        h.update(p)
    return h.digest()

def h(label: bytes, *rest):
    return sha384([label, *rest])

def u64be(n):
    return struct.pack(">Q", n)

def build_elf(name, status_name, exit_code, outcome_mode):
    out = HERE / name
    out.mkdir(parents=True, exist_ok=True)
    elf = out / "guest.elf"
    cmd = [
        CLANG, "--target=riscv64", "-march=rv64i", "-mabi=lp64",
        "-mcmodel=medany", "-mno-relax", "-O2", "-nostdlib", "-ffreestanding",
        "-fno-pic", "-fno-builtin", "-fno-stack-protector",
        "-fno-asynchronous-unwind-tables", "-fno-unwind-tables",
        "-fuse-ld=lld", "-static", "-Wl,--build-id=none",
        f"-Wl,-T,{HERE / 'guest_link.ld'}", "-Wl,-e,_start",
        f'-DSTATUS_NAME="{status_name}"', f"-DEXIT_CODE={exit_code}",
        f"-DOUTCOME_MODE={outcome_mode}",
        str(HERE / "start.S"), str(HERE / "guest.c"), "-o", str(elf),
    ]
    subprocess.run(cmd, check=True)
    return elf

def make_fixture(name, status_name, exit_code, outcome_mode, output_bytes):
    out = HERE / name
    elf = build_elf(name, status_name, exit_code, outcome_mode)
    vk = out / "vk.bin"
    subprocess.run([
        str(OM), "keygen", "--elf", str(elf), "--out", str(vk),
        "--pcs", "ligerito", "--profile", "provable-120", "--hash", "sha384",
        "--ram-log-words", str(A), "--input-log-words", str(I),
        "--output-log-words", str(O), "--max-code-words", "1048576",
    ], check=True, stdout=subprocess.DEVNULL)
    vk_hex = vk.read_bytes().hex()
    manifest = {
        "v": 1,
        "backend": {
            "id": "rv64i", "version": "0.1.0", "verifying_key": vk_hex,
            "pcs": "ligerito", "pcs_profile": "provable-120",
            "hash_profile": "sha384", "ram_log_words": A,
        },
        "language": {
            "id": "js", "spec_version": "1.0.0",
            "ecma_edition": "ECMA-262-2024", "unicode_version": "15.0.0",
            "floats": True,
        },
        "limits": {
            "max_image_memory_bytes": 8192, "max_call_depth": 1024,
            "max_output_bytes": 2048, "max_script_bytes": 1048576,
            "max_artifact_bytes": 1048576, "max_input_bytes": 1048576,
        },
        "slots": ["output.write", "crypto.sha256", "outbound.request"],
        "precompiles": ["mul64", "divrem64"],
        "allocator": {"id": "fixture-v1"},
        "softfloat": {"id": "fixture", "hash": "00" * 48},
        "tables": {"case_mapping": "00" * 48},
    }
    manifest_bytes = json.dumps(manifest, separators=(",", ":"), ensure_ascii=False).encode()
    (out / "manifest.json").write_bytes(manifest_bytes)
    image_id = h(b"zksandbox/image/v1\0", manifest_bytes).hex()
    assert image_id == sha384([b"zksandbox/image/v1\0", manifest_bytes])[:48].hex()
    # canonical artifact envelope (tiny fixture payload; artifact_hash covers these bytes)
    payload = b"fixture-payload"
    meta = {
        "backend": "rv64i", "language": "js",
        "compiler_image": "00" * 48, "image_id": image_id,
        "payload_len": len(payload),
        "payload_sha384": sha384([b"zksandbox/payload/v1\0", payload]).hex(),
    }
    meta_bytes = json.dumps(meta, separators=(",", ":"), ensure_ascii=False).encode()
    artifact = b"ZKSBART\x01" + struct.pack(">HH", 1, len(meta_bytes)) + meta_bytes + payload
    (out / "artifact.bin").write_bytes(artifact)
    artifact_hash = h(b"zksandbox/artifact/v1\0", artifact)
    input_bytes = image_id.encode()  # 96 lowercase hex bytes = fixture input_bytes
    input_hash = h(b"zksandbox/input/v1\0", u64be(len(input_bytes)), input_bytes, SEED)
    region = (u64be(len(artifact)) + artifact + u64be(len(input_bytes)) + input_bytes +
              SEED + u64be(STEP_LIMIT) + u64be(RUN_MEMORY_LIMIT) + u64be(MAX_CYCLES))
    (out / "region.bin").write_bytes(region)
    proof = out / "proof.bin"
    inst = out / "instance.bin"
    subprocess.run([
        str(OM), "prove", "--vk", str(vk), "--elf", str(elf),
        "--input", str(out / "region.bin"), "--out", str(proof),
        "--instance", str(inst), "--max-cycles", str(MAX_CYCLES),
    ], check=True)
    # Decode instance and confirm the guest produced our expected claim tuple.
    ib = inst.read_bytes()
    assert ib[:5] == b"OMIN\x01"
    p = 5
    t, = struct.unpack_from("<Q", ib, p); p += 8
    n_in, = struct.unpack_from("<Q", ib, p); p += 8
    got_in = ib[p:p+n_in]; p += n_in
    n_out, = struct.unpack_from("<Q", ib, p); p += 8
    got_out = ib[p:p+n_out]; p += n_out
    got_exit, = struct.unpack_from("<Q", ib, p); p += 8
    assert got_exit == exit_code, (got_exit, exit_code)
    output_hash = h(b"zksandbox/output/v1\0", u64be(len(output_bytes)), output_bytes)
    outbound_digest = sha384([b"[]"])
    expected_claim = (
        '{"image_id":' + json.dumps(image_id) +
        ',"artifact_hash":' + json.dumps(artifact_hash.hex()) +
        ',"input_hash":' + json.dumps(input_hash.hex()) +
        ',"step_limit":' + str(STEP_LIMIT) +
        ',"run_memory_limit":' + str(RUN_MEMORY_LIMIT) +
        ',"max_cycles":' + str(MAX_CYCLES) +
        ',"output_hash":' + json.dumps(output_hash.hex()) +
        ',"status":' + json.dumps(status_name) +
        ',"steps_used":' + str(STEPS_USED) +
        ',"outbound_requests":' + json.dumps(outbound_digest.hex()) + '}'
    ).encode()
    assert got_out == expected_claim, (got_out[:200], expected_claim[:200])
    receipt = (
        '{"v":1,"image_id":' + json.dumps(image_id) +
        ',"artifact_hash":' + json.dumps(artifact_hash.hex()) +
        ',"seal":' + json.dumps(proof.read_bytes().hex()) +
        ',"input_hash":' + json.dumps(input_hash.hex()) +
        ',"step_limit":' + str(STEP_LIMIT) +
        ',"run_memory_limit":' + str(RUN_MEMORY_LIMIT) +
        ',"max_cycles":' + str(MAX_CYCLES) +
        ',"output_hash":' + json.dumps(output_hash.hex()) +
        ',"steps_used":' + str(STEPS_USED) +
        ',"status":' + json.dumps(status_name) +
        ',"outbound_requests":[]}'
    ).encode()
    (out / "receipt.json").write_bytes(receipt)
    (out / "output.bin").write_bytes(output_bytes)
    proof_size = proof.stat().st_size
    (out / "meta.json").write_text(json.dumps({
        "t": t, "proof_bytes": proof_size,
        "receipt_bytes": len(receipt), "status": status_name, "exit_code": exit_code,
    }, indent=2) + "\n")
    # Remove intermediate proof/instance? keep proof/instance ignored? we can remove.
    proof.unlink(); inst.unlink(); vk.unlink()
    print(f"{name}: T={t} proof_bytes={proof_size} receipt_bytes={len(receipt)}")

def main():
    make_fixture("ok", "OK", 0, 0, b"fixture-output")
    fault_output = b'{"status":"INTERNAL_FAULT","error":{"name":"Error","message":"runtime internal fault"}}'
    make_fixture("internal_fault", "INTERNAL_FAULT", 9, 1, fault_output)

if __name__ == "__main__":
    main()
