#!/usr/bin/env python3
"""V-03a — independent from-spec oracle for oracle:true vectors.

This file is intentionally standalone: it contains no zkvm-runtime, lowering,
adapter, or vector expected-output logic.  It reads the loaded corpus through the
shared vector loader (`vector-loader.mjs --json`), derives output bytes from the
pinned laws (annex A.3 exact-rational Number::toString + literal UTF-8 output),
and only then compares the derived SHA-384 hash with `expected_output_hash`.

`oracle: false` vectors are reported as out of scope and never counted as
oracle passes.  `oracle_output` is documentation and is never read as input.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import math
import os
import struct
import subprocess
import sys
from fractions import Fraction

REPO_ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
LOADER = os.path.join(os.path.dirname(__file__), "vector-loader.mjs")
SIGN_BIT = 1 << 63
NAN_BITS = 0x7FF8000000000000


def f2b(x: float) -> int:
    return struct.unpack("<Q", struct.pack("<d", x))[0]


def b2f(b: int) -> float:
    return struct.unpack("<d", struct.pack("<Q", b))[0]


# ---------------------------------------------------------------------------
# Annex A.3 Number::toString(x, 10), exact rationals only (no host float fmt)
# ---------------------------------------------------------------------------

def bits_to_exact(b: int) -> tuple[Fraction, bool]:
    sign = b >> 63
    ex = (b >> 52) & 0x7FF
    fr = b & ((1 << 52) - 1)
    if ex == 0:
        m, e, sub = fr, -1074, True
    else:
        m, e, sub = fr | (1 << 52), ex - 1075, False
    v = Fraction(m) * (Fraction(2) ** e)
    return (-v if sign else v), sub


def adjacent_bits(b: int) -> tuple[int | None, int | None]:
    sign = b >> 63
    mag = b & 0x7FFFFFFFFFFFFFFF
    if mag == 0:
        return None, None
    out = []
    for m in (mag - 1, mag + 1):
        if (m >> 52) & 0x7FF == 0x7FF:
            out.append(None)
        else:
            out.append(m | (sign << 63))
    return out[0], out[1]


def rounding_interval(b: int) -> tuple[Fraction, Fraction | None, Fraction, bool]:
    x, _ = bits_to_exact(b)
    lo_b, hi_b = adjacent_bits(b)
    lo = bits_to_exact(lo_b)[0] if lo_b is not None else None
    if hi_b is None:
        ex = (b >> 52) & 0x7FF
        ulp = Fraction(2) ** (ex - 1075)
        return x, ((lo + x) / 2 if lo is not None else None), x + ulp / 2, True
    hi = bits_to_exact(hi_b)[0]
    return x, ((lo + x) / 2 if lo is not None else None), (x + hi) / 2, False


def half_even_ok(v: Fraction, b: int) -> bool:
    _x, lower, upper, top = rounding_interval(b)
    if lower is not None and v < lower:
        return False
    if top:
        return v < upper
    if v > upper:
        return False
    if (lower is not None and v == lower) or v == upper:
        return (b & 1) == 0
    return True


def shortest_decimal(b: int) -> tuple[int, int, int]:
    x, lower, upper, _ = rounding_interval(b)
    ax = -x if x < 0 else x
    n = 0
    if ax >= 1:
        while Fraction(10) ** n <= ax:
            n += 1
    else:
        while Fraction(10) ** (n - 1) > ax:
            n -= 1

    def hits(nn: int, k: int):
        scale = Fraction(10) ** (k - nn)
        lo_i, hi_i = 10 ** (k - 1), 10 ** k
        s_lo = lo_i if lower is None else max(lo_i, -((-lower * scale).__floor__()))
        s_hi = (hi_i - 1) if upper is None else min(hi_i - 1, (upper * scale).__floor__())
        out = []
        for s in range(int(s_lo), int(s_hi) + 1):
            v = Fraction(s) * (Fraction(10) ** (nn - k))
            if half_even_ok(v, b):
                out.append((abs(v - ax), nn, s))
        return out

    for k in range(1, 18):
        cands = hits(n, k) + hits(n - 1, k) + hits(n + 1, k)
        if cands:
            # smallest k; then n closest to x (ties to larger n)
            best = min(cands, key=lambda t: (t[0], -t[1]))
            return best[1], k, best[2]
    raise AssertionError("annex A.3: no (n,k,s) found")


def format_a3(bits: int) -> str:
    ex = (bits >> 52) & 0x7FF
    fr = bits & ((1 << 52) - 1)
    if ex == 0x7FF:
        return "NaN" if fr else ("-Infinity" if (bits >> 63) else "Infinity")
    if ex == 0 and fr == 0:
        return "0"
    neg = (bits >> 63) == 1
    n, k, s = shortest_decimal(bits & 0x7FFFFFFFFFFFFFFF)
    d = str(s)
    if len(d) < k:
        d = d + "0" * (k - len(d))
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


# ---------------------------------------------------------------------------
# Independent binary64 operation result (Python floats only for IEEE ops)
# ---------------------------------------------------------------------------

def canonical_bits(x: float) -> int:
    if x != x:
        return NAN_BITS
    return f2b(x)


def op_add(a: float, b: float) -> float:
    return a + b


def op_sub(a: float, b: float) -> float:
    return a - b


def op_mul(a: float, b: float) -> float:
    return a * b


def op_div(a: float, b: float) -> float:
    if math.isnan(a) or math.isnan(b):
        return float("nan")
    if b == 0.0:
        if a == 0.0 or math.isnan(a):
            return float("nan")
        neg = (f2b(a) >> 63) ^ (f2b(b) >> 63)
        return -math.inf if neg else math.inf
    try:
        return a / b
    except OverflowError:
        neg = (f2b(a) >> 63) ^ (f2b(b) >> 63)
        return -math.inf if neg else math.inf


def op_rem(a: float, b: float) -> float:
    if math.isnan(a) or math.isnan(b) or math.isinf(a) or b == 0.0:
        return float("nan")
    if math.isinf(b):
        return a
    # ECMAScript % is truncating remainder, sign of dividend.
    return math.fmod(a, b)


BINOPS = {"+": op_add, "-": op_sub, "*": op_mul, "/": op_div, "%": op_rem}


class ExprParser:
    def __init__(self, text: str):
        self.tokens = self.tokenize(text)
        self.i = 0

    @staticmethod
    def tokenize(text: str):
        toks, i = [], 0
        while i < len(text):
            c = text[i]
            if c.isspace():
                i += 1
            elif c in "+-*/%()":
                toks.append(c)
                i += 1
            elif c.isdigit() or (c == "." and i + 1 < len(text) and text[i + 1].isdigit()):
                j = i
                while j < len(text) and (text[j].isdigit() or text[j] == "." or text[j] in "eE"):
                    j += 1
                    if text[j - 1] in "eE" and j < len(text) and text[j] in "+-":
                        j += 1
                toks.append(("num", text[i:j]))
                i = j
            elif c.isalpha():
                j = i
                while j < len(text) and (text[j].isalnum() or text[j] == "_"):
                    j += 1
                toks.append(("id", text[i:j]))
                i = j
            else:
                raise ValueError(f"unexpected character {c!r} in {text!r}")
        return toks

    def peek(self):
        return self.tokens[self.i] if self.i < len(self.tokens) else None

    def take(self):
        t = self.peek()
        self.i += 1
        return t

    def parse(self) -> float:
        v = self.expr()
        if self.peek() is not None:
            raise ValueError(f"trailing tokens: {self.tokens[self.i:]}")
        return v

    def expr(self) -> float:
        lhs = self.term()
        while self.peek() in ("+", "-"):
            op = self.take()
            lhs = BINOPS[op](lhs, self.term())
        return lhs

    def term(self) -> float:
        lhs = self.unary()
        while self.peek() in ("*", "/", "%"):
            op = self.take()
            lhs = BINOPS[op](lhs, self.unary())
        return lhs

    def unary(self) -> float:
        if self.peek() in ("+", "-"):
            op = self.take()
            v = self.unary()
            return -v if op == "-" else v
        return self.primary()

    def primary(self) -> float:
        t = self.take()
        if t == "(":
            v = self.expr()
            if self.take() != ")":
                raise ValueError("expected )")
            return v
        if isinstance(t, tuple) and t[0] == "num":
            return float(t[1])
        if isinstance(t, tuple) and t[0] == "id":
            if t[1] == "Infinity":
                return math.inf
            if t[1] == "NaN":
                return math.nan
            raise ValueError(f"unsupported identifier {t[1]}")
        raise ValueError(f"unexpected token {t!r}")


def extract_float_expression(script: str) -> str:
    src = script.strip()
    prefix = '__call("output.write", '
    if not src.startswith(prefix):
        raise ValueError("unsupported float script")
    rest = src[len(prefix):].lstrip()
    if not rest.startswith("["):
        raise ValueError("unsupported float script argument")
    rest = rest[1:].lstrip()
    if rest.endswith("]);"):
        rest = rest[:-3].rstrip()
    if rest.startswith("String(") and rest.endswith(")"):
        return rest[len("String("):-1].strip()
    if rest.endswith(".toString()"):
        x = rest[:-len(".toString()")].strip()
        if x.startswith("(") and x.endswith(")"):
            x = x[1:-1].strip()
        return x
    raise ValueError(f"unsupported float output expression {rest!r}")


def eval_float_script(script: str) -> bytes:
    value = ExprParser(extract_float_expression(script)).parse()
    return format_a3(canonical_bits(value)).encode("utf-8")


# ---------------------------------------------------------------------------
# Tiny JS string-literal decoder for the oracle-true literal string cases
# ---------------------------------------------------------------------------

def decode_js_string(raw: str, start: int) -> tuple[str, int]:
    if raw[start] not in "\"'":
        raise ValueError("expected string literal")
    quote = raw[start]
    i = start + 1
    out = []
    while i < len(raw):
        ch = raw[i]
        if ch == quote:
            return "".join(out), i + 1
        if ch != "\\":
            out.append(ch)
            i += 1
            continue
        i += 1
        esc = raw[i]
        i += 1
        simple = {"n": "\n", "r": "\r", "t": "\t", "b": "\b", "f": "\f",
                  "v": "\v", "0": "\0", "\\": "\\", '"': '"', "'": "'", "/": "/"}
        if esc in simple:
            out.append(simple[esc])
        elif esc == "x":
            out.append(chr(int(raw[i:i + 2], 16))); i += 2
        elif esc == "u":
            if raw[i] == "{":
                end = raw.index("}", i)
                out.append(chr(int(raw[i + 1:end], 16))); i = end + 1
            else:
                cp = int(raw[i:i + 4], 16); i += 4
                if 0xD800 <= cp <= 0xDBFF and raw[i:i + 2] == "\\u":
                    lo = int(raw[i + 2:i + 6], 16)
                    if 0xDC00 <= lo <= 0xDFFF:
                        cp = 0x10000 + ((cp - 0xD800) << 10) + (lo - 0xDC00)
                        i += 6
                out.append(chr(cp))
        else:
            out.append(esc)
    raise ValueError("unterminated string literal")


def eval_string_script(script: str) -> bytes:
    prefix = '__call("output.write", ['
    idx = script.find(prefix)
    if idx < 0:
        raise ValueError("unsupported string script")
    pos = idx + len(prefix)
    while pos < len(script) and script[pos].isspace():
        pos += 1
    lit, end = decode_js_string(script, pos)
    tail = script[end:].strip()
    if not tail.startswith("]);"):
        raise ValueError("unsupported string script tail")
    return lit.encode("utf-8")


def output_hash(data: bytes) -> str:
    h = hashlib.sha384()
    h.update(b"zksandbox/output/v1\0")
    h.update(len(data).to_bytes(8, "big"))
    h.update(data)
    return h.hexdigest()


def load_corpus(vectors_root: str) -> dict:
    env = dict(os.environ)
    proc = subprocess.run(
        ["node", LOADER, "--json", "--vectors", os.path.abspath(vectors_root)],
        capture_output=True, text=True, env=env,
    )
    try:
        loaded = json.loads(proc.stdout)
    except Exception as exc:
        raise RuntimeError(f"shared vector loader failed: {proc.stderr or proc.stdout}") from exc
    if proc.returncode != 0 or loaded.get("errors"):
        raise RuntimeError(f"shared vector loader errors: {loaded.get('errors')}")
    return loaded


def compute_case(case: dict) -> tuple[bytes, str]:
    cls = case["class"]
    script = case["scriptText"]
    if cls == "float-edge":
        return eval_float_script(script), "float-annex-A.3"
    if cls == "string":
        return eval_string_script(script), "string-literal-utf8"
    raise NotImplementedError(f"oracle:true family not implemented: class={cls} name={case['name']}")


def run(vectors_root: str) -> dict:
    corpus = load_corpus(vectors_root)
    results, out_of_scope, gaps = [], [], []
    passed = failed = 0
    for case in corpus["cases"]:
        if not case.get("oracle"):
            out_of_scope.append({"class": case["class"], "name": case["name"]})
            continue
        if case.get("expectedOutputHash") is None:
            gaps.append({"class": case["class"], "name": case["name"], "reason": "oracle:true case has no expected hash"})
            continue
        try:
            data, family = compute_case(case)
        except NotImplementedError as exc:
            gaps.append({"class": case["class"], "name": case["name"], "reason": str(exc)})
            continue
        got = output_hash(data)
        want = case["expectedOutputHash"]
        ok = got == want
        if ok:
            passed += 1
        else:
            failed += 1
        results.append({
            "class": case["class"],
            "name": case["name"],
            "family": family,
            "status": "pass" if ok else "fail",
            "output_hex": data.hex(),
            "computed_hash": got,
            "expected_hash": want,
        })
    return {
        "oracle_true": passed + failed + len(gaps),
        "passed": passed,
        "failed": failed,
        "gaps": gaps,
        "out_of_scope_count": len(out_of_scope),
        "out_of_scope": out_of_scope,
        "results": results,
    }


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(description="independent from-spec vector oracle (V-03a)")
    ap.add_argument("--vectors", default=os.path.join(REPO_ROOT, "vectors"))
    ap.add_argument("--json", action="store_true")
    ap.add_argument("--format-bits-file", default=None,
                    help="batch mode for V-04b: file with one 16-hex binary64 bit pattern per line; prints annex A.3 strings")
    args = ap.parse_args(argv)
    if args.format_bits_file:
        with open(args.format_bits_file, "r", encoding="utf-8") as fh:
            bits = [int(line.strip(), 16) for line in fh if line.strip()]
        sys.stdout.write("\n".join(format_a3(b) for b in bits))
        if bits:
            sys.stdout.write("\n")
        return 0
    report = run(args.vectors)
    if args.json:
        print(json.dumps(report, indent=2))
    else:
        for r in report["results"]:
            if r["status"] != "pass":
                print(f"FAIL {r['name']} [{r['class']}] computed={r['computed_hash']} expected={r['expected_hash']}")
        print(f"ORACLE: oracle_true={report['oracle_true']} pass={report['passed']} fail={report['failed']} gaps={len(report['gaps'])} out_of_scope={report['out_of_scope_count']}")
    return 0 if report["failed"] == 0 and not report["gaps"] else 1


if __name__ == "__main__":
    sys.exit(main())
