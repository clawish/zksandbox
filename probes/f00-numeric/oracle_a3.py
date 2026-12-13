#!/usr/bin/env python3
"""Independent from-spec oracle for annex A.3 (Number::toString(x, 10)).

Implemented over Python's exact rationals, directly from the ten numbered steps of
js.md annex A.3. It shares NO logic with the C implementation: the C side searches
digit counts k with a rounding-interval test, this side derives (n, k, s) by brute
force over exact integers and then applies the same formatting steps.

The oracle is the reference for the printing path; nothing here is used by the
arithmetic half (oracle.py).
"""
import struct
from fractions import Fraction


def bits_to_exact(b):
    """-> (Fraction value, is_subnormal) for a finite non-zero double."""
    sign = b >> 63
    ex = (b >> 52) & 0x7FF
    fr = b & ((1 << 52) - 1)
    if ex == 0:
        m, e = fr, -1074
        sub = True
    else:
        m, e = fr | (1 << 52), ex - 1075
        sub = False
    v = Fraction(m) * (Fraction(2) ** e)
    return (-v if sign else v), sub


def prev_next(b):
    """the two doubles adjacent to b (b finite, non-zero), in value order."""
    s = b >> 63
    e = (b >> 52) & 0x7FF
    fr = b & ((1 << 52) - 1)
    mag = b & 0x7FFFFFFFFFFFFFFF
    if mag == 0:
        return None
    lo_mag = mag - 1
    hi_mag = mag + 1
    out = []
    for m in (lo_mag, hi_mag):
        if (m >> 52) & 0x7FF == 0x7FF:
            out.append(None)
        else:
            out.append(m | (s << 63))
    return out


def _bounds(b):
    """the exact rounding interval of the double b (RNE).

    Returns (x, lower, upper, top). `top` is True when b is the largest finite double:
    there is no upper neighbour, so the boundary is x + ulp/2 and it is EXCLUSIVE —
    a value at or above it overflows to infinity rather than rounding to b.
    """
    x, _ = bits_to_exact(b)
    nb = prev_next(b)
    lo = bits_to_exact(nb[0])[0] if nb[0] is not None else None
    if nb[1] is None:
        ex = (b >> 52) & 0x7FF
        ulp = Fraction(2) ** (ex - 1075)
        return x, ((lo + x) / 2 if lo is not None else None), x + ulp / 2, True
    hi = bits_to_exact(nb[1])[0]
    return x, ((lo + x) / 2 if lo is not None else None), (x + hi) / 2, False


def half_even_ok(v, b):
    """does the exact value v round to the double b under RNE?

    v must lie in b's rounding interval. At an exact midpoint only the even mantissa
    wins — except at the overflow boundary, where the midpoint goes to infinity.
    """
    x, lower, upper, top = _bounds(b)
    if lower is not None and v < lower:
        return False
    if top:
        return v < upper                      # ties overflow, so strict
    if v > upper:
        return False
    tie = (lower is not None and v == lower) or v == upper
    if tie:
        return (b & 1) == 0
    return True


def round_interval(b):
    """the exact rational interval of values that round to the double b (RNE)."""
    x, lower, upper, _top = _bounds(b)
    return x, lower, upper


def shortest(b):
    """annex A.3 step 5: smallest k, then the n closest to x, ties to the larger n.

    The candidates are found directly: for a given (n, k) the values that round to b
    are exactly the integers s with s * 10^(n-k) in the rounding interval, so s ranges
    over [ceil(L * 10^(k-n)), floor(U * 10^(k-n))] intersected with [10^(k-1), 10^k).
    Exact rationals throughout; no search heuristics.
    """
    x, lower, upper = round_interval(b)
    ax = -x if x < 0 else x
    n = 0
    if ax >= 1:
        while Fraction(10) ** n <= ax:
            n += 1
    else:
        while Fraction(10) ** (n - 1) > ax:
            n -= 1

    def hits(nn, k):
        scale = Fraction(10) ** (k - nn)
        lo = 10 ** (k - 1)
        hi = 10 ** k
        s_lo = lo if lower is None else max(lo, -((-lower * scale).__floor__()))
        s_hi = (hi - 1) if upper is None else min(hi - 1, (upper * scale).__floor__())
        out = []
        for s in range(int(s_lo), int(s_hi) + 1):
            v = Fraction(s) * (Fraction(10) ** (nn - k))
            if half_even_ok(v, b):
                out.append((abs(v - ax), nn, s))
        return out

    for k in range(1, 18):
        cands = hits(n, k) + hits(n - 1, k) + hits(n + 1, k)
        if cands:
            best = min(cands, key=lambda t: (t[0], -t[1]))
            return best[1], k, best[2]
    raise AssertionError("no (n,k,s) found")


def format_a3(b):
    """the full annex A.3 algorithm -> the decimal string."""
    ex = (b >> 52) & 0x7FF
    fr = b & ((1 << 52) - 1)
    if ex == 0x7FF:
        return "NaN" if fr else ("-Infinity" if (b >> 63) else "Infinity")
    if ex == 0 and fr == 0:
        return "0"
    neg = (b >> 63) == 1
    n, k, s = shortest(b & 0x7FFFFFFFFFFFFFFF)
    d = str(s)
    if len(d) < k:
        d = d + "0" * (k - len(d))            # s may carry fewer digits than k
    if k <= n <= 21:
        out = d + "0" * (n - k)
    elif 0 < n <= 21:
        out = d[:n] + "." + d[n:]
    elif -6 < n <= 0:
        out = "0." + "0" * (-n) + d
    elif k == 1:
        out = d + "e" + ("+" if n - 1 > 0 else "-") + str(abs(n - 1))
    else:
        out = d[0] + "." + d[1:] + "e" + ("+" if n - 1 > 0 else "-") + str(abs(n - 1))
    return ("-" + out) if neg else out


def f2b(x):
    return struct.unpack("<Q", struct.pack("<d", x))[0]


if __name__ == "__main__":
    # self-check against the values the spec's own steps make obvious
    checks = [
        (f2b(0.1) + f2b(0.2) if False else f2b(0.30000000000000004), "0.30000000000000004"),
        (f2b(1.0), "1"),
        (f2b(-0.0), "0"),
        (f2b(1e21), "1e+21"),
        (f2b(1e-7), "1e-7"),
        (f2b(5e-324), "5e-324"),
        (f2b(1.7976931348623157e308), "1.7976931348623157e+308"),
        (f2b(float("nan")), "NaN"),
        (f2b(float("-inf")), "-Infinity"),
        (f2b(123456789012345680000.0), "123456789012345680000"),
        (f2b(0.000001), "0.000001"),
        (f2b(9007199254740993.0), "9007199254740992"),
    ]
    bad = 0
    for b, want in checks:
        got = format_a3(b)
        ok = got == want
        bad += not ok
        print(f"{'OK ' if ok else 'BAD'} {b:#018x} -> {got!r}" + ("" if ok else f"  want {want!r}"))
    print(f"\n{len(checks)-bad}/{len(checks)} oracle self-checks pass")
