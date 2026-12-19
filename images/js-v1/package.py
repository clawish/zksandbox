#!/usr/bin/env python3
"""Package a compiled runtime ELF into the §3.2 artifact and build the §3.5
bound input region for a run. Deterministic pure-Python (no timestamps)."""
import hashlib, json, os, struct, sys

def sha384(b): return hashlib.sha384(b).hexdigest()

def main():
    if len(sys.argv) < 4:
        print("usage: package.py <runtime.elf> <manifest.json> <outdir> [input_bytes_file] [seed_hex]", file=sys.stderr)
        sys.exit(2)
    elf_path, manifest_path, outdir = sys.argv[1], sys.argv[2], sys.argv[3]
    input_path = sys.argv[4] if len(sys.argv) > 4 else None
    seed_hex = sys.argv[5] if len(sys.argv) > 5 else "00" * 32
    root = os.path.abspath(os.path.join(os.path.dirname(__file__), "../.."))
    os.makedirs(outdir, exist_ok=True)
    payload = open(elf_path, "rb").read()
    manifest = json.load(open(manifest_path))
    manifest_bytes = open(manifest_path, "rb").read()
    image_id = sha384(b"zksandbox/image/v1\0" + manifest_bytes)
    tv = open(os.path.join(root, "compiler/tool-versions.json"), "rb").read()
    lower = open(os.path.join(root, "compiler/tools/lower/lower.mjs"), "rb").read()
    compiler_image = sha384(b"zksandbox/compiler/v1\0" + tv + lower)
    meta_obj = {
        "backend": manifest["backend"]["id"],
        "language": manifest["language"]["id"],
        "compiler_image": compiler_image,
        "image_id": image_id,
        "payload_len": len(payload),
        "payload_sha384": sha384(payload),
    }
    meta = json.dumps(meta_obj, separators=(",", ":"), ensure_ascii=False).encode("utf-8")
    artifact = b"ZKSBART\x01" + struct.pack(">HH", 1, len(meta)) + meta + payload
    artifact_hash = sha384(b"zksandbox/artifact/v1\0" + artifact)
    input_bytes = open(input_path, "rb").read() if input_path else b""
    seed = bytes.fromhex(seed_hex)
    if len(seed) != 32:
        raise SystemExit("seed must be 32 bytes (64 hex)")
    step_limit = 10_000_000
    run_memory_limit = min(67_108_864, int(manifest["limits"]["max_image_memory_bytes"]))
    # Smallest admissible padded backend T for the F-23 production image:
    # hello needs 39,171 cycles and the two-call outbound script needs 78,246
    # cycles (no guest SHA-384; script-sized execution), so T=2^17 (131,072)
    # fits both; max_cycles is a host-derived prover ceiling, not a manifest pin.
    max_cycles = 131_072
    region = (struct.pack(">Q", len(artifact)) + artifact
              + struct.pack(">Q", len(input_bytes)) + input_bytes
              + seed
              + struct.pack(">Q", step_limit)
              + struct.pack(">Q", run_memory_limit)
              + struct.pack(">Q", max_cycles))
    open(os.path.join(outdir, "artifact.bin"), "wb").write(artifact)
    open(os.path.join(outdir, "meta.json"), "wb").write(meta)
    open(os.path.join(outdir, "region.bin"), "wb").write(region)
    open(os.path.join(outdir, "hashes.json"), "w").write(json.dumps({
        "image_id": image_id,
        "compiler_image": compiler_image,
        "artifact_hash": artifact_hash,
        "payload_sha384": sha384(payload),
        "payload_len": len(payload),
        "input_hash": sha384(b"zksandbox/input/v1\0" + struct.pack(">Q", len(input_bytes)) + input_bytes + seed),
        "step_limit": step_limit,
        "run_memory_limit": run_memory_limit,
        "max_cycles": max_cycles,
    }, indent=2, sort_keys=True) + "\n")
    print("image_id:", image_id)
    print("artifact_hash:", artifact_hash)
    print("artifact_bytes:", len(artifact))
    print("region_bytes:", len(region))

if __name__ == "__main__":
    main()
