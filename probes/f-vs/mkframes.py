#!/usr/bin/env python3
"""Create the F-VS input frames and the independently computed expected public output."""
import pathlib
import subprocess
import sys

base = pathlib.Path(sys.argv[1] if len(sys.argv) > 1 else ".")
frames = base / "frames"
out = base / "out"
frames.mkdir(parents=True, exist_ok=True)
out.mkdir(parents=True, exist_ok=True)

(frames / "artifact.bin").write_bytes(b"zksandbox-fvs-artifact-v0\n" + bytes(range(48)))
(frames / "input.bin").write_bytes(b"hello zksandbox")
(frames / "input_fail.bin").write_bytes(b"\xff" + b"hello zksandbox")
seed = bytes((i * 7 + 3) & 0xFF for i in range(32))
(frames / "seed.bin").write_bytes(seed)

here = pathlib.Path(__file__).parent
for tag, inp in (("ok", "input.bin"), ("fail", "input_fail.bin")):
    res = subprocess.run(
        [
            sys.executable,
            str(here / "expected.py"),
            str(frames / "artifact.bin"),
            str(frames / inp),
            seed.hex(),
            str(out / f"expected_{tag}.bin"),
        ],
        check=True,
        capture_output=True,
        text=True,
    )
    print(f"[{tag}] {res.stdout.strip()}")

for p in sorted(frames.iterdir()) + sorted(out.iterdir()):
    print(f"{p.relative_to(base)}: {p.stat().st_size} bytes")
