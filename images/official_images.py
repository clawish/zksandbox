#!/usr/bin/env python3
"""Generate or check the official runtime-image release record (F-46b).

The intrinsic image identity is SHA-384("zksandbox/image/v1\\0" || manifest.json)
(stored as image_id); a human version/tag (e.g. js-v1@0.1.0) is recorded beside
it in images/official-images.json and generated images/OFFICIAL_IMAGES.md.
The manifest itself is never modified: MUTABLE version fields stay out of the
signed image bytes.

Usage:
  python3 images/official_images.py --check [--build-dir DIR]
  python3 images/official_images.py --write [--version js-v1@X.Y.Z]
      [--source-commit SHA] [--date YYYY-MM-DD] [--build-dir DIR]

--write rebuilds the record from images/js-v1/manifest.json and the official
image build outputs (images/js-v1/build/{runtime.elf,vk.bin,artifact.bin}).
If the intrinsic image_id changes, a new --version is required (bump the
human version/tag; the old release/tag stays immutable). --check verifies all
recorded hashes, the generated Markdown, the version/tag shape, and the source
commit format without requiring a local git object.
"""
from __future__ import annotations

import argparse
import datetime
import hashlib
import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
RECORD = ROOT / "images/official-images.json"
DOC = ROOT / "images/OFFICIAL_IMAGES.md"
IMAGE = "js-v1"
MANIFEST = ROOT / "images/js-v1/manifest.json"
DEFAULT_BUILD = ROOT / "images/js-v1/build"
SCHEMA = 1
HEX64 = re.compile(r"^[0-9a-f]{64}$")
HEX96 = re.compile(r"^[0-9a-f]{96}$")


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def sha384(data: bytes) -> str:
    return hashlib.sha384(data).hexdigest()


def image_identity(manifest_bytes: bytes) -> str:
    return sha384(b"zksandbox/image/v1\0" + manifest_bytes)


def computed(build_dir: Path) -> dict:
    manifest_bytes = MANIFEST.read_bytes()
    manifest = json.loads(manifest_bytes)
    required = ["runtime.elf", "vk.bin", "artifact.bin"]
    missing = [n for n in required if not (build_dir / n).is_file()]
    if missing:
        raise SystemExit(
            f"official record: missing build outputs {missing} in {build_dir}; "
            f"run `OFFICIAL_IMAGE_BUILD=1 bash images/js-v1/build.sh` first"
        )
    elf = (build_dir / "runtime.elf").read_bytes()
    vk = (build_dir / "vk.bin").read_bytes()
    artifact = (build_dir / "artifact.bin").read_bytes()
    manifest_vk = bytes.fromhex(manifest["backend"]["verifying_key"])
    if vk != manifest_vk:
        raise SystemExit("official record: build/vk.bin does not match manifest.backend.verifying_key")
    artifact_hash = sha384(b"zksandbox/artifact/v1\0" + artifact)
    hashes_path = build_dir / "hashes.json"
    if hashes_path.is_file():
        hashes = json.loads(hashes_path.read_text())
        if hashes.get("image_id") != image_identity(manifest_bytes):
            raise SystemExit("official record: hashes.json image_id does not match manifest")
        if hashes.get("artifact_hash") != artifact_hash:
            raise SystemExit("official record: hashes.json artifact_hash does not match artifact.bin")
        if hashes.get("payload_len") != len(elf) or hashes.get("payload_sha384") != sha384(elf):
            raise SystemExit("official record: hashes.json payload does not match runtime.elf")
    return {
        "image": IMAGE,
        "image_id": image_identity(manifest_bytes),
        "manifest_sha256": sha256(manifest_bytes),
        "elf_sha256": sha256(elf),
        "vk_sha256": sha256(vk),
        "artifact_hash": artifact_hash,
    }


def render_md(record: dict) -> str:
    lines = [
        "# Official runtime images",
        "",
        "This file is generated from `images/official-images.json` by",
        "`python3 images/official_images.py --write`; do not edit it by hand.",
        "The official **image_id** is the intrinsic SHA-384 content identity of",
        "the manifest bytes. The human **version/tag** is a release label; it is",
        "not embedded in the image and is bumped when the official image changes.",
        "Official builds require the pinned toolchain in",
        "`compiler/toolchain-versions.json` (`OFFICIAL_IMAGE_BUILD=1`).",
        "",
        "## Version axes",
        "",
        "- `js-v1` — language **image profile** name: `js` = language, `v1` = profile generation.",
        "- `v: 1` in `manifest.json` — **manifest format** version (also the `zksandbox/image/v1` hash-domain label), not a release version.",
        "- `js-v1@0.1.0` / tag `image-js-v1-0.1.0` — human **official release** label for one published `image_id`; bump it whenever the image bytes change.",
        "",
        "Only `image_id` is the identity (SHA-384 of the manifest bytes); the others are labels for the profile, format and release.",
        "",
        "| image | version | tag | image_id | manifest sha256 | ELF sha256 | vk sha256 | artifact_hash | source commit | date |",
        "|---|---|---|---|---|---|---|---|---|---|",
    ]
    for e in record["images"]:
        lines.append(
            f"| `{e['image']}` | `{e['version']}` | `{e['tag']}` | `{e['image_id']}` | "
            f"`{e['manifest_sha256']}` | `{e['elf_sha256']}` | `{e['vk_sha256']}` | "
            f"`{e['artifact_hash']}` | `{e['source_commit']}` | {e['date']} |"
        )
    lines += [
        "",
        "## Custom builds vs the official reference",
        "",
        "A local `zks compile` / `images/*/build.sh` with another compiler or linker",
        "is a **custom image**: it builds normally, is a valid image for that run, and",
        "is verified with the `vk` generated with its own bundle, but its `image_id`,",
        "`vk` and proof bytes can differ from the official reference. No toolchain",
        "warning or refusal is emitted for a custom build. Compare your compile output",
        "or receipt `image_id` with the table above: a match identifies the official",
        "image; otherwise keep/verify with your own generated `vk`.",
        "",
        "Reproduce the official image and check this record:",
        "",
        "```sh",
        "OFFICIAL_IMAGE_BUILD=1 bash images/js-v1/build.sh",
        "python3 images/official_images.py --check",
        "```",
        "",
        "The official release workflow publishes the record, manifest, `vk.bin`, ELF",
        "and artifact attached to the `image-js-v1-<version>` GitHub release/tag when",
        "the record changes; bump the record version via `--write --version` when the",
        "image changes.",
        "",
    ]
    return "\n".join(lines)


def load_record() -> dict:
    if not RECORD.is_file():
        raise SystemExit(f"official record: missing {RECORD}; run `python3 images/official_images.py --write`")
    data = json.loads(RECORD.read_text())
    if data.get("schema") != SCHEMA or not isinstance(data.get("images"), list):
        raise SystemExit("official record: unsupported schema")
    return data


def entry_for(data: dict, image: str = IMAGE) -> dict:
    matches = [e for e in data["images"] if e.get("image") == image]
    if len(matches) != 1:
        raise SystemExit(f"official record: expected exactly one entry for {image}")
    return matches[0]


def validate_entry(e: dict, calc: dict) -> list[str]:
    errs = []
    for field in ("image", "version", "tag", "image_id", "manifest_sha256", "elf_sha256", "vk_sha256", "artifact_hash", "source_commit", "date"):
        if not isinstance(e.get(field), str) or not e[field]:
            errs.append(f"missing/invalid field {field}")
    if errs:
        return errs
    for field in ("image_id", "manifest_sha256", "elf_sha256", "vk_sha256", "artifact_hash"):
        v = e[field]
        if field in ("image_id", "artifact_hash"):
            if not HEX96.match(v):
                errs.append(f"{field} is not 96 lowercase hex")
        elif not HEX64.match(v):
            errs.append(f"{field} is not 64 lowercase hex")
    for field in ("image", "image_id", "manifest_sha256", "elf_sha256", "vk_sha256", "artifact_hash"):
        if e[field] != calc[field]:
            errs.append(f"{field}: record={e[field]} computed={calc[field]}")
    if e["image"] != IMAGE:
        errs.append(f"image must be {IMAGE}")
    if e["version"] != f"{IMAGE}@{e['version'].split('@', 1)[-1]}" or not re.match(r"^[a-z0-9.-]+@\d+\.\d+\.\d+(?:[-+][0-9A-Za-z.-]+)?$", e["version"]):
        errs.append("version must look like js-v1@MAJOR.MINOR.PATCH")
    if e["tag"] != "image-" + e["version"].replace("@", "-"):
        errs.append("tag must be image-<image>-<version> without @")
    if not re.match(r"^(?:[0-9a-f]{40}|[0-9a-f]{64})$", e["source_commit"]):
        errs.append("source_commit must be a 40- or 64-hex commit id")
    if not re.match(r"^\d{4}-\d{2}-\d{2}$", e["date"]):
        errs.append("date must be YYYY-MM-DD")
    return errs


def write_record(version: str | None, source_commit: str | None, date: str | None, build_dir: Path) -> None:
    calc = computed(build_dir)
    existing = None
    if RECORD.is_file():
        existing = entry_for(load_record())
    same = existing is not None and existing.get("image_id") == calc["image_id"] and all(
        existing.get(k) == calc[k] for k in ("manifest_sha256", "elf_sha256", "vk_sha256", "artifact_hash")
    )
    if same and existing is not None:
        entry = dict(existing)
        if version and version != entry["version"]:
            entry["version"] = version
            entry["tag"] = "image-" + version.replace("@", "-")
        if source_commit:
            entry["source_commit"] = source_commit
        if date:
            entry["date"] = date
    else:
        if not version:
            raise SystemExit(
                "official record: image hashes are new/changed; pass --version js-v1@X.Y.Z "
                "(bump the human version/tag when the image changes)"
            )
        if source_commit is None:
            source_commit = subprocess.check_output(["git", "-C", str(ROOT), "rev-parse", "HEAD"], text=True).strip()
        if date is None:
            date = datetime.date.today().isoformat()
        entry = {**calc, "version": version, "tag": "image-" + version.replace("@", "-"), "source_commit": source_commit, "date": date}
        # reject accidental reuse of an old version for a changed image
        if existing is not None and existing.get("version") == version:
            raise SystemExit(
                f"official record: image_id changed but version {version} was not bumped; use a new version"
            )
    errs = validate_entry(entry, calc)
    if errs:
        raise SystemExit("official record: invalid generated entry: " + "; ".join(errs))
    record = {"schema": SCHEMA, "images": [entry]}
    # deterministic key order in the file
    ordered = {
        "schema": SCHEMA,
        "images": [
            {
                "image": entry["image"],
                "version": entry["version"],
                "tag": entry["tag"],
                "image_id": entry["image_id"],
                "manifest_sha256": entry["manifest_sha256"],
                "elf_sha256": entry["elf_sha256"],
                "vk_sha256": entry["vk_sha256"],
                "artifact_hash": entry["artifact_hash"],
                "source_commit": entry["source_commit"],
                "date": entry["date"],
            }
        ],
    }
    RECORD.write_text(json.dumps(ordered, indent=2) + "\n")
    DOC.write_text(render_md(ordered))
    print(f"official record written: {entry['version']} ({entry['image_id'][:16]}…) -> {RECORD.relative_to(ROOT)}")


def check_record(build_dir: Path) -> None:
    calc = computed(build_dir)
    record = load_record()
    entry = entry_for(record)
    errs = validate_entry(entry, calc)
    md_expected = render_md(record)
    if not DOC.is_file():
        errs.append(f"missing generated {DOC.relative_to(ROOT)}")
    elif DOC.read_text() != md_expected:
        errs.append(f"{DOC.relative_to(ROOT)} is stale; run --write")
    if errs:
        raise SystemExit("official record check FAIL: " + "; ".join(errs))
    print(
        f"official record check PASS: {entry['version']} image_id={entry['image_id']} "
        f"tag={entry['tag']} source_commit={entry['source_commit']}"
    )


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    mode = ap.add_mutually_exclusive_group(required=True)
    mode.add_argument("--check", action="store_true", help="verify record + generated markdown against build outputs")
    mode.add_argument("--write", action="store_true", help="generate/update record + markdown from build outputs")
    ap.add_argument("--build-dir", type=Path, default=DEFAULT_BUILD)
    ap.add_argument("--version", default=None, help="human version, e.g. js-v1@0.1.0 (required for new/changed image)")
    ap.add_argument("--source-commit", default=None)
    ap.add_argument("--date", default=None)
    args = ap.parse_args()
    if args.check:
        check_record(args.build_dir)
    else:
        write_record(args.version, args.source_commit, args.date, args.build_dir)


if __name__ == "__main__":
    main()
