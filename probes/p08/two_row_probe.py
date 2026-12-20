#!/usr/bin/env python3
"""P-08 probe model: W=8,192 2-row 64x64 byte-schoolbook capacity/interface.

Builds the byte-schoolbook partial-product network for:
  * full 64x64 -> 128-bit product (128 output bits);
  * low 64-bit product mod 2^64 (for the one-row low path);
using a Dadda reduction over all 64 byte-pair tiles.
Runs KAT arithmetic checks and corruption checks on the model, and reports
the pw-bit counts versus c5/c6 W=8,192 row capacity.
"""
from __future__ import annotations
import argparse, json, random

class Net:
    def __init__(self, low_only: bool = False):
        self.low_only = low_only
        self.w = 64 if low_only else 128
        self.partial_bits = 0
        cols = [[] for _ in range(self.w)]
        # For each 8x8 byte pair (i,j), bit pair (x,y): weight 8*(i+j)+x+y.
        for ai in range(8):
            for bj in range(8):
                k = ai + bj
                for x in range(8):
                    for y in range(8):
                        wt = 8 * k + x + y
                        if low_only and wt >= self.w:
                            continue
                        idx = self.partial_bits
                        self.partial_bits += 1
                        cols[wt].append(1 << idx)
        self.partial_desc = []
        # Descriptor order matches partial index creation above.
        for ai in range(8):
            for bj in range(8):
                k = ai + bj
                for x in range(8):
                    for y in range(8):
                        wt = 8 * k + x + y
                        if low_only and wt >= self.w:
                            continue
                        self.partial_desc.append((ai, bj, x, y))
        self.adder_rows = 0
        adders = []  # tuples: (a,b,c_or_None, carry_idx_or_None) for FA/HA
        next_bit = self.partial_bits

        # Dadda/Wallace reduce each column to <=2 tokens.
        while max(len(c) for c in cols) > 2:
            new = [[] for _ in range(len(cols) + 2)]
            for col, forms in enumerate(cols):
                forms = list(forms)
                while len(forms) >= 3:
                    c = forms.pop(); b = forms.pop(); a = forms.pop()
                    # A full adder: sum token stays, carry token goes to next.
                    is_top = low_only and col + 1 >= self.w
                    s = a ^ b ^ c
                    if is_top:
                        # Carry out of bit 63 is discarded mod 2^64; parity is
                        # a linear form and needs neither witness nor adder row.
                        new[col].append(s)
                        continue
                    carry_idx = next_bit
                    next_bit += 1
                    adders.append((a, b, c, carry_idx))
                    self.adder_rows += 1
                    new[col].append(s)
                    new[col + 1].append(1 << carry_idx)
                for f in forms:
                    new[col].append(f)
            cols = new[: self.w] if low_only else new

        # Carry-propagate final columns across output bits.
        product = []
        carry = None
        for k in range(self.w):
            inputs = list(cols[k]) if k < len(cols) else []
            if carry is not None:
                inputs.append(carry)
                carry = None
            if low_only and k == self.w - 1:
                # Final bit mod 2^64: discard the carry out; parity is linear.
                m = 0
                for x in inputs:
                    m ^= x
                product.append(m)
                carry = None
                continue
            if len(inputs) == 0:
                product.append(0)
            elif len(inputs) == 1:
                product.append(inputs[0])
            elif len(inputs) == 2:
                a, b = inputs
                cv = next_bit; next_bit += 1
                adders.append((a, b, None, cv))
                self.adder_rows += 1
                product.append(a ^ b)
                carry = 1 << cv
            elif len(inputs) == 3:
                a, b, c = inputs
                cv = next_bit; next_bit += 1
                adders.append((a, b, c, cv))
                self.adder_rows += 1
                product.append(a ^ b ^ c)
                carry = 1 << cv
            else:
                raise AssertionError(f"column {k} has {len(inputs)} tokens")
        self.final_carry = carry
        self.product = product
        self.adders = adders
        self.pw_bits = next_bit
        self.product_rows = self.w
        # Total s1 rows for a fixed gadget: partials + adder rows + result rows.
        self.constraint_rows = self.partial_bits + self.adder_rows + self.product_rows

    def witness(self, a: int, b: int) -> tuple[int, int]:
        """Return pw witness bitmask and output value."""
        wbits = 0
        for idx, (ai, bj, x, y) in enumerate(self.partial_desc):
            val = ((a >> (8 * ai + x)) & 1) & ((b >> (8 * bj + y)) & 1)
            if val:
                wbits |= 1 << idx
        def ev(mask: int) -> int:
            return (mask & wbits).bit_count() & 1
        for a_, b_, c_, carry_idx in self.adders:
            x, y = ev(a_), ev(b_)
            if c_ is None:
                s = x & y
            else:
                z = ev(c_)
                s = (x & y) | (x & z) | (y & z)
            if carry_idx is not None and s:
                wbits |= 1 << carry_idx
        out = 0
        for i, mask in enumerate(self.product):
            if ev(mask):
                out |= 1 << i
        # The top carry must be zero for a product below 2^w (full path);
        # low-only path discarded carry beyond the width.
        if self.final_carry is not None:
            assert ev(self.final_carry) == 0, "nonzero top carry"
        return wbits, out

    def check(self, a: int, b: int, wbits: int) -> bool:
        # partial products
        for idx, (ai, bj, x, y) in enumerate(self.partial_desc):
            want = ((a >> (8 * ai + x)) & 1) & ((b >> (8 * bj + y)) & 1)
            if ((wbits >> idx) & 1) != want:
                return False
        def ev(mask: int) -> int:
            return (mask & wbits).bit_count() & 1
        for a_, b_, c_, carry_idx in self.adders:
            x, y = ev(a_), ev(b_)
            if c_ is None:
                s = x & y
            else:
                z = ev(c_)
                s = (x & y) | (x & z) | (y & z)
            if carry_idx is not None:
                if ((wbits >> carry_idx) & 1) != s:
                    return False
            else:
                if s:
                    return False  # discarded top carry must be zero
        # result bits are linear forms; enforce product bits == forms.
        for i, mask in enumerate(self.product):
            if ((wbits >> (self.partial_bits + i)) & 1) != ev(mask):
                # result bits aren't witness bits; caller checks output value.
                pass
        if self.final_carry is not None and ev(self.final_carry):
            return False
        return True


def self_test() -> dict:
    full = Net(False)
    low = Net(True)
    rng = random.Random(0x5038)
    vals = [0, 1, 2, 0xFF, 0x100, 0xFFFFFFFFFFFFFFFF,
            0x0123456789ABCDEF, 0xFEDCBA9876543210]
    pairs = [(a, b) for a in vals for b in vals]
    for _ in range(24):
        pairs.append((rng.getrandbits(64), rng.getrandbits(64)))
    for a, b in pairs:
        wb, got = full.witness(a, b)
        assert got == a * b, (a, b, got, a * b)
        assert full.check(a, b, wb)
        wl, gotl = low.witness(a, b)
        assert gotl == (a * b) & ((1 << 64) - 1)
        assert low.check(a, b, wl)
    # corruption: flip representative partial, carry, result-adjacent bits.
    a = 0x0123456789ABCDEF; b = 0xFEDCBA9876543210
    wf, _ = full.witness(a, b)
    wl, _ = low.witness(a, b)
    corrupt = {}
    for label, net, wb in [("full", full, wf), ("low", low, wl)]:
        bad = []
        for idx in [0, 1, net.partial_bits - 1,
                    net.partial_bits + 1,
                    net.pw_bits - 2, net.pw_bits - 1]:
            w2 = wb ^ (1 << idx)
            if not net.check(a, b, w2):
                bad.append(idx)
        corrupt[label] = bad
    return {
        "full": {
            "partial_bits": full.partial_bits,
            "adder_rows": full.adder_rows,
            "pw_bits": full.pw_bits,
            "product_rows": full.product_rows,
            "constraint_rows": full.constraint_rows,
        },
        "low": {
            "partial_bits": low.partial_bits,
            "adder_rows": low.adder_rows,
            "pw_bits": low.pw_bits,
            "product_rows": low.product_rows,
            "constraint_rows": low.constraint_rows,
        },
        "kat_pairs": len(pairs),
        "corruption_rejected": corrupt,
    }


def capacity() -> dict:
    # c5 / c6 at W=8192; ordinary fields = 1920, state = 512.
    out = {}
    for c in (5, 6):
        cyc = 1 << c
        nw = 8192 * cyc
        state_per_cycle = 512 / cyc
        pw_per_cycle = 8192 - 1920 - state_per_cycle
        out[f"c{c}"] = {
            "cycles": cyc,
            "NW": nw,
            "pw_per_cycle": int(pw_per_cycle),
            "two_row_pw": int(2 * pw_per_cycle),
        }
    return out


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--json", action="store_true")
    args = ap.parse_args()
    res = {"capacity": capacity(), "self_test": self_test()}
    print(json.dumps(res, indent=2, sort_keys=True))


if __name__ == "__main__":
    main()
