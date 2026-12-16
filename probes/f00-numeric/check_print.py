#!/usr/bin/env python3
"""Cross-check the guest's annex-A.3 printer against the independent oracle.

Runs the guest with the 0x80 flag set so it emits the decimal string after the 8 raw
result bytes, and compares that string to oracle_a3.format_a3 on the same bits.
"""
import struct, subprocess, sys, os, math
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import oracle
import oracle_a3

ELF = sys.argv[1] if len(sys.argv) > 1 else "/tmp/f00_fmt.elf"
A, I, O = 16, 12, 8
PRINT = 0x80


def guest_print(b):
    """-> (decimal string or None, raw log)."""
    inp = bytes([6 | PRINT]) + struct.pack("<QQ", b & (2**64 - 1), 0)
    open("/tmp/f00_in.bin", "wb").write(inp)
    r = subprocess.run([oracle.OM, "run", "--elf", ELF, "--input", "/tmp/f00_in.bin",
                        "--ram-log-words", str(A), "--input-log-words", str(I),
                        "--output-log-words", str(O), "--max-cycles", "20000000"],
                       capture_output=True, text=True, timeout=300)
    out = ""
    ec = None
    for line in r.stdout.splitlines():
        if line.startswith("output: "):
            out = line[8:].strip()
        if line.startswith("exit_code:"):
            ec = line.split(":")[1].strip()
    if ec != "0":
        return None, f"exit={ec} {r.stdout[-200:]}"
    raw = bytes.fromhex(out)
    # layout: [0:8] result bits, [8:] the decimal string
    return raw[8:].decode("ascii", "replace"), raw[:8].hex()


def f(x):
    return struct.unpack("<Q", struct.pack("<d", x))[0]



def roundtrip_ok(b, s):
    """A.6 round-trip: Number(String(x)) === x for finite x (numeric equality)."""
    x = struct.unpack("<d", struct.pack("<Q", b))[0]
    if not math.isfinite(x):
        return True
    try:
        return float(s) == x
    except Exception:
        return False

NAMED = [
    ("0.1+0.2 result", f(0.30000000000000004)),
    ("1", f(1.0)), ("-0", f(-0.0)), ("0", f(0.0)),
    ("1e21", f(1e21)), ("1e-7", f(1e-7)), ("1e20", f(1e20)), ("1e22", f(1e22)),
    ("5e-324", f(5e-324)), ("MAX", f(1.7976931348623157e308)),
    ("MIN normal", f(2.2250738585072014e-308)), ("largest denormal", 0x000FFFFFFFFFFFFF),
    ("NaN", f(float("nan"))), ("-Infinity", f(float("-inf"))), ("Infinity", f(float("inf"))),
    ("123456789012345680000", f(123456789012345680000.0)),
    ("0.000001", f(0.000001)), ("2^53", f(9007199254740992.0)),
    ("2^53+1 as double", f(9007199254740993.0)),
    ("1.5", f(1.5)), ("-2.5", f(-2.5)), ("100", f(100.0)), ("0.5", f(0.5)),
    ("1e-6", f(1e-6)), ("1e-5", f(1e-5)), ("9.999999999999999e22", f(9.999999999999999e22)),
    ("smallest normal", 0x0010000000000000), ("2^52", f(4503599627370496.0)),
    ("0.1", f(0.1)), ("0.2", f(0.2)), ("1/3", f(1.0 / 3.0)),
]


def sweep(n=64, seed=20261214):
    import random
    rnd = random.Random(seed)
    pats = [0x0000000000000000, 0x8000000000000000, 0x0000000000000001,
            0x000FFFFFFFFFFFFF, 0x0010000000000000, 0x7FEFFFFFFFFFFFFF,
            0x3FF0000000000000, 0x7FF0000000000000, 0xFFF0000000000000,
            0x7FF8000000000000, 0x4000000000000000, 0xC000000000000000,
            0x3FEFFFFFFFFFFFFF, 0x0020000000000000]
    while len(pats) < n:
        pats.append(rnd.getrandbits(64))
    return pats


if __name__ == "__main__":
    nok = nbad = 0
    nrt = 0
    print("== named printing cases ==")
    for name, b in NAMED:
        got, log = guest_print(b)
        want = oracle_a3.format_a3(b)
        if got is None:
            print(f"RUNFAIL   {name:26s} {log[:90]}"); nbad += 1; continue
        ok = got == want
        nok += ok; nbad += not ok
        rt = roundtrip_ok(b, got) if got is not None else False
        nrt += rt
        print(f"{'OK ' if ok else 'BAD'}       {name:26s} guest={got!r} rt={'ok' if rt else 'FAIL'}" +
              ("" if ok else f"  oracle={want!r}"))

    print(f"\n{nok}/{nok+nbad} named printing cases match; round-trip {nrt}/{nok+nbad}\n")

    print("== property sweep ==")
    pats = sweep()
    sok = sbad = srt = 0
    shown = 0
    for b in pats:
        got, log = guest_print(b)
        want = oracle_a3.format_a3(b)
        if got is None:
            sbad += 1
            if shown < 8: print(f"  RUNFAIL {b:#018x} {log[:70]}"); shown += 1
            continue
        if got == want:
            sok += 1
        else:
            sbad += 1
            if shown < 8:
                print(f"  BAD {b:#018x} guest={got!r} oracle={want!r}"); shown += 1
        if roundtrip_ok(b, got):
            srt += 1
        else:
            srt += 0
            if shown < 8:
                print(f"  RTFAIL {b:#018x} guest={got!r}"); shown += 1
    print(f"{sok}/{sok+sbad} sweep printing cases match; round-trip {srt}/{sok+sbad}")
