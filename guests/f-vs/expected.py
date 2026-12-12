#!/usr/bin/env python3
"""Independent reference for the F-VS guest's public output.

Mirrors fvs-program/src/main.rs byte for byte, so the seal can be checked against an
implementation that shares no code with the guest. Usage:

    expected.py ARTIFACT_FILE INPUT_FILE SEED_HEX OUT_FILE
"""
import hashlib
import sys


def sha256(*parts: bytes) -> bytes:
    h = hashlib.sha256()
    for p in parts:
        h.update(p)
    return h.digest()


def main() -> None:
    artifact_path, input_path, seed_hex, out_path = sys.argv[1:5]
    artifact = open(artifact_path, "rb").read()
    inp = open(input_path, "rb").read()
    seed = bytes.fromhex(seed_hex)

    acc = 0x12345678
    for b in inp:
        acc = (acc * 31 + b) & 0xFFFFFFFF
    out = f"zksandbox-fvs:{acc}".encode()

    artifact_hash = sha256(artifact)
    input_hash = sha256(inp, seed)
    output_hash = sha256(out)
    outbound_hash = sha256(b"")

    status = 7 if inp[:1] == b"\xff" else 0
    gas_used = 0  # not observable in-guest; see guests/NOTES.md

    claim = (
        '{"artifact_hash":"%s","gas_used":%d,"image_id":"%s","input_hash":"%s",'
        '"outbound_requests":"%s","output_hash":"%s","status":%d}'
        % (
            artifact_hash.hex(),
            gas_used,
            "0" * 64,
            input_hash.hex(),
            outbound_hash.hex(),
            output_hash.hex(),
            status,
        )
    ).encode()

    with open(out_path, "wb") as f:
        f.write(claim)
        f.write(out)

    print(f"acc={acc} status={status} claim_bytes={len(claim)} out={out.decode()}")


if __name__ == "__main__":
    main()
