#!/usr/bin/env python3
"""Build a deterministic `.zksimg` bundle for an official runtime image (F-47).

Bundle format (canonical ZKSIMG01 archive, sorted entry names):
  magic = b"ZKSIMG01" (8 bytes)
  u32be entry_count
  repeated: u16be name_len || name_utf8 || u64be data_len || data

Contents: manifest.json, vk.bin, runtime.elf, artifact.bin and recipe/<path>
for the image profile recipe (sources/scripts excluding build/, target/,
README.md, test_*.py, __pycache__, .gitignore). The component hashes are
checked against images/official-images.json so an official bundle cannot drift.

Usage:
  python3 images/image_bundle.py --image js-v1 --output PATH [--build-dir DIR]
"""
from __future__ import annotations

import argparse
import hashlib
import json
import struct
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
RECORD = ROOT / "images/official-images.json"
MAGIC = b"ZKSIMG01"
EXCLUDE_DIRS = {"build", "target", "__pycache__"}
EXCLUDE_FILES = {"README.md", ".gitignore"}


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def sha384(data: bytes) -> str:
    return hashlib.sha384(data).hexdigest()


def image_id(manifest: bytes) -> str:
    return sha384(b"zksandbox/image/v1\0" + manifest)


def artifact_hash(artifact: bytes) -> str:
    return sha384(b"zksandbox/artifact/v1\0" + artifact)


def recipe_files(img: Path) -> list[tuple[str, bytes]]:
    out = []
    for p in sorted(img.rglob("*")):
        if not p.is_file():
            continue
        rel = p.relative_to(img).as_posix()
        parts = rel.split("/")
        if any(part in EXCLUDE_DIRS for part in parts):
            continue
        name = p.name
        if name in EXCLUDE_FILES or (name.startswith("test_") and name.endswith(".py")):
            continue
        out.append((rel, p.read_bytes()))
    return out


def encode_entries(entries: list[tuple[str, bytes]]) -> bytes:
    entries = sorted(entries, key=lambda kv: kv[0].encode())
    out = bytearray(MAGIC)
    out += struct.pack(">I", len(entries))
    for name, data in entries:
        nb = name.encode("utf-8")
        out += struct.pack(">H", len(nb)) + nb + struct.pack(">Q", len(data)) + data
    return bytes(out)


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--image", default="js-v1")
    ap.add_argument("--output", required=True, type=Path)
    ap.add_argument("--build-dir", type=Path, default=None)
    args = ap.parse_args()
    img = ROOT / "images" / args.image
    build = args.build_dir or (img / "build")
    manifest_path = img / "manifest.json"
    if not manifest_path.is_file():
        raise SystemExit(f"image bundle: missing {manifest_path}")
    manifest = manifest_path.read_bytes()
    manifest_json = json.loads(manifest)
    required = ["runtime.elf", "vk.bin", "artifact.bin"]
    missing = [n for n in required if not (build / n).is_file()]
    if missing:
        raise SystemExit(
            f"image bundle: missing build outputs {missing} in {build}; "
            f"run OFFICIAL_IMAGE_BUILD=1 bash {img}/build.sh first"
        )
    elf = (build / "runtime.elf").read_bytes()
    vk = (build / "vk.bin").read_bytes()
    artifact = (build / "artifact.bin").read_bytes()
    vk_manifest = bytes.fromhex(manifest_json["backend"]["verifying_key"])
    if vk != vk_manifest:
        raise SystemExit("image bundle: build/vk.bin does not match manifest.backend.verifying_key")
    record = json.loads(RECORD.read_text())
    entry = next((e for e in record["images"] if e["image"] == args.image), None)
    if entry is not None:
        calc = {
            "image_id": image_id(manifest),
            "manifest_sha256": sha256(manifest),
            "elf_sha256": sha256(elf),
            "vk_sha256": sha256(vk),
            "artifact_hash": artifact_hash(artifact),
        }
        for k, v in calc.items():
            if entry.get(k) != v:
                raise SystemExit(f"image bundle: official record mismatch for {k}: record={entry.get(k)} computed={v}")
    entries = [
        ("manifest.json", manifest),
        ("vk.bin", vk),
        ("runtime.elf", elf),
        ("artifact.bin", artifact),
    ]
    for rel, data in recipe_files(img):
        entries.append((f"recipe/{rel}", data))
    bundle = encode_entries(entries)
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_bytes(bundle)
    print(f"image bundle: {args.image} {len(bundle)} bytes sha256={sha256(bundle)} entries={len(entries)} -> {args.output}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
