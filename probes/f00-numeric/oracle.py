#!/usr/bin/env python3
"""Independent oracle + driver for the F-00 arithmetic spike.

The oracle implements the pinned laws directly from the spec (js.md annex A.2) over
Python's exact integers. Python floats are IEEE binary64 with correctly-rounded
arithmetic, so they are used ONLY for the operation result; nothing about formatting
is delegated. The guest's 8 raw result bytes must equal the oracle's, bit for bit.
"""
import struct, subprocess, sys, os, random

OM = "/home/ubuntu/om-fork/target/release/om"
ELF = sys.argv[1] if len(sys.argv) > 1 else "/tmp/f00_sf.elf"
A, I, O = 16, 12, 8
NAN = 0x7FF8000000000000

def f2b(x): return struct.unpack("<Q", struct.pack("<d", x))[0]
def b2f(b): return struct.unpack("<d", struct.pack("<Q", b))[0]

def run(op, a, b, max_cycles=5_000_000):
    inp = bytes([op]) + struct.pack("<QQ", a & (2**64-1), b & (2**64-1))
    open("/tmp/f00_in.bin", "wb").write(inp)
    r = subprocess.run([OM, "run", "--elf", ELF, "--input", "/tmp/f00_in.bin",
                        "--ram-log-words", str(A), "--input-log-words", str(I),
                        "--output-log-words", str(O), "--max-cycles", str(max_cycles)],
                       capture_output=True, text=True, timeout=120)
    if r.returncode != 0:
        return None, r.stdout + r.stderr
    if r.returncode != 0:
        return None, r.stdout + r.stderr
    out = ""
    for line in r.stdout.splitlines():
        if line.startswith("output: "):
            out = line[8:].strip()
    return bytes.fromhex(out), r.stdout

# ---- oracle: correctly-rounded binary64, canonical NaN (annex A.2) ----
def canon(x):
    """canonicalise NaN payloads, keep +-0 signs and everything else."""
    if x != x:
        return NAN
    return f2b(x)

def oracle_add(a, b):
    x, y = b2f(a), b2f(b)
    if x != x or y != y: return NAN
    return canon(x + y)

def oracle_sub(a, b):
    x, y = b2f(a), b2f(b)
    if x != x or y != y: return NAN
    return canon(x - y)

def oracle_mul(a, b):
    x, y = b2f(a), b2f(b)
    if x != x or y != y: return NAN
    return canon(x * y)

def oracle_div(a, b):
    x, y = b2f(a), b2f(b)
    if x != x or y != y: return NAN
    try:
        return canon(x / y)
    except ZeroDivisionError:
        if x == 0: return NAN
        s = (a ^ b) >> 63
        return (s << 63) | 0x7FF0000000000000

def oracle_sqrt(a):
    import math
    x = b2f(a)
    if x != x: return NAN
    if x == 0: return a                      # sqrt(+-0) = +-0, sign preserved
    if x < 0: return NAN
    if x == float("inf"): return a
    return canon(math.sqrt(x))

OPS = {1: oracle_add, 2: oracle_sub, 3: oracle_mul, 4: oracle_div, 5: oracle_sqrt}

# ---- the 20 float-edge cases (WORK-ORDER §4), operands as bit patterns ----
def bits(x): return f2b(x)
CASES = [
    ("0.1+0.2",              1, bits(0.1), bits(0.2)),
    ("-0 printed",           6, bits(-0.0), 0),
    ("1/-0",                 4, bits(1.0), bits(-0.0)),
    ("smallest denormal",    6, bits(5e-324), 0),
    ("largest denormal",     6, f2b(0x000FFFFFFFFFFFFF), 0),
    ("MAX_VALUE",            6, bits(1.7976931348623157e308), 0),
    ("MIN_VALUE",            6, bits(2.2250738585072014e-308), 0),
    ("2^53",                 6, bits(9007199254740992.0), 0),
    ("2^53+1 (literal)",     6, bits(9007199254740993.0), 0),
    ("2^53+2",               1, bits(9007199254740992.0), bits(2.0)),
    ("9007199254740993 lit", 6, bits(9007199254740993.0), 0),
    ("1e21",                 6, bits(1e21), 0),
    ("1e-7",                 6, bits(1e-7), 0),
    ("123456789012345680000",6, bits(123456789012345680000.0), 0),
    ("0.000001",             6, bits(0.000001), 0),
    ("5e-324",               6, bits(5e-324), 0),
    ("1.7976931348623157e308",6, bits(1.7976931348623157e308), 0),
    ("NaN",                  6, bits(float("nan")), 0),
    ("-Infinity",            6, bits(float("-inf")), 0),
    ("% on negative (div)",  4, bits(-7.0), bits(2.0)),
    ("1.5 * 2.25",           3, bits(1.5), bits(2.25)),
    ("MAX * MAX (overflow)", 3, bits(1.7976931348623157e308), bits(1.7976931348623157e308)),
    ("denormal * 0.5",       3, bits(5e-324), bits(0.5)),
    ("1e300 * 1e-300",       3, bits(1e300), bits(1e-300)),
    ("0.1 * 0.2",            3, bits(0.1), bits(0.2)),
    ("-3.5 * -2.5",          3, bits(-3.5), bits(-2.5)),
    ("sqrt(2)",              5, bits(2.0), 0),
    ("sqrt(MAX)",            5, bits(1.7976931348623157e308), 0),
    ("sqrt(denormal)",       5, bits(5e-324), 0),
    ("sqrt(-1) = NaN",       5, bits(-1.0), 0),
]

def check(name, op, a, b):
    out, log = run(op, a, b)
    if out is None:
        return name, "RUNFAIL", log.strip().splitlines()[:2]
    got = int.from_bytes(out[:8], "little")
    if op == 6:
        want = a
    elif op in OPS:
        want = OPS[op](a) if op == 5 else OPS[op](a, b)
    else:
        want = None
    ok = (got == want)
    ec = ""
    for line in log.splitlines():
        if line.startswith("exit_code:"):
            ec = line.split(":")[1].strip()
    return name, ("OK" if ok else "MISMATCH"), f"got={got:#018x} want={want:#018x}" + (f" [guest exit={ec}]" if ec != "0" else "")

def sweep(n=64, seed=20261214):
    rnd = random.Random(seed)
    pats = [0x0000000000000000, 0x8000000000000000, 0x0000000000000001,
            0x000FFFFFFFFFFFFF, 0x0010000000000000, 0x7FEFFFFFFFFFFFFF,
            0x3FF0000000000000, 0x7FF0000000000000, 0xFFF0000000000000,
            0x7FF8000000000000, 0x4000000000000000, 0xC000000000000000]
    while len(pats) < n:
        pats.append(rnd.getrandbits(64))
    bad = []
    total = 0
    for op in (1, 2, 3, 4, 5):
        for i in range(0, len(pats) - 1):
            a, b = pats[i], pats[i + 1]
            if op == 5:
                b = 0
            out, log = run(op, a, b)
            if out is None:
                bad.append((op, a, b, "RUNFAIL")); continue
            got = int.from_bytes(out[:8], "little")
            want = OPS[op](a) if op == 5 else OPS[op](a, b)
            total += 1
            if got != want:
                bad.append((op, a, b, f"got={got:#018x} want={want:#018x}"))
    return total, bad

if __name__ == "__main__":
    print("== named float-edge cases (raw result bits only; printing is part 2) ==")
    nok = 0
    for name, op, a, b in CASES:
        nm, verdict, detail = check(name, op, a, b)
        print(f"{verdict:9s} {nm:24s} {detail}")
        nok += verdict == "OK"
    print(f"\n{nok}/{len(CASES)} named cases match the oracle bit-for-bit\n")

    print("== property sweep: 64 pinned patterns x 5 ops ==")
    total, bad = sweep()
    print(f"{total - len(bad)}/{total} match")
    for op, a, b, d in bad[:10]:
        print(f"  MISMATCH op={op} a={a:#018x} b={b:#018x} {d}")
