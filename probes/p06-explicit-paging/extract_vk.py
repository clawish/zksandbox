#!/usr/bin/env python3
"""Extract vk.bin from a .zks bundle for `zks verify`."""
import struct
import sys
from pathlib import Path

ENTRY_NAMES = ("runtime.elf", "manifest.json", "vk.bin", "artifact.bin")


def main() -> None:
    if len(sys.argv) != 3:
        raise SystemExit("usage: extract_vk.py <bundle.zks> <out.vk>")
    data = Path(sys.argv[1]).read_bytes()
    assert data[:8] == b"ZKSBNDL\x01", "bad bundle magic"
    (count,) = struct.unpack_from(">H", data, 8)
    assert count == len(ENTRY_NAMES)
    pos = 10
    payload = {}
    for name in ENTRY_NAMES:
        (nlen,) = struct.unpack_from(">H", data, pos)
        pos += 2
        got = data[pos : pos + nlen].decode()
        pos += nlen
        assert got == name, (got, name)
        (dlen,) = struct.unpack_from(">Q", data, pos)
        pos += 8
        payload[name] = data[pos : pos + dlen]
        pos += dlen
    assert pos == len(data), "trailing bytes"
    Path(sys.argv[2]).write_bytes(payload["vk.bin"])


if __name__ == "__main__":
    main()
