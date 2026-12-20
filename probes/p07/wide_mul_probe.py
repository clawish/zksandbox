#!/usr/bin/env python3
"""P-07 probe model: wide pmul8diag gadget + row schedule counts.

This is a probe-level *reference scheduling and constraint check*, not
production circuit code.  It models a W=4096 per-cycle layout with one
8-lane 8x8 diagonal gadget ("pmul8diag") fed by A and a shifted
byte-reversed B.  For every diagonal k, lane i computes a_i * b_{k-i};
the gadget sums the eight 16-bit lane products and writes the 19-bit
diagonal sum through the normal rdv register write.

Checks:
  * Dadda reduction over 512 partial products + carry witnesses produces
    the exact integer diagonal sum for edge and random inputs (KAT);
  * every corrupible witness class is rejected by the gadget equations;
  * row counts for M ops under the proposed schedule.

Run: python3 probes/p07/wide_mul_probe.py [--json]
"""
from __future__ import annotations

import argparse
import json
import random

# ---------------------------------------------------------------------------
# Dadda reduction with linear forms over witness bit indices
# ---------------------------------------------------------------------------


def xor_forms(a: list[int], b: list[int]) -> list[int]:
    """Symmetric difference of two sorted linear-form supports."""
    out = []
    i = j = 0
    while i < len(a) and j < len(b):
        if a[i] < b[j]:
            out.append(a[i]); i += 1
        elif a[i] > b[j]:
            out.append(b[j]); j += 1
        else:
            i += 1; j += 1
    out.extend(a[i:]); out.extend(b[j:])
    return out


def xor3(a: list[int], b: list[int], c: list[int]) -> list[int]:
    return xor_forms(xor_forms(a, b), c)


class Mul8DiagNet:
    """8-lane diagonal sum network over one 8x8 product per lane."""
    LANES = 8
    PARTIAL_BITS = LANES * 8 * 8          # 512
    OUT_BITS = 19                         # 8 * 255 * 255 < 2^19

    def __init__(self) -> None:
        # Linear forms: initial partial bit indices 0..511.
        cols: list[list[list[int]]] = [[] for _ in range(24)]
        # partial index = (lane*8 + i)*8 + j
        for lane in range(self.LANES):
            for i in range(8):
                for j in range(8):
                    idx = (lane * 8 + i) * 8 + j
                    cols[i + j].append([idx])
        next_bit = self.PARTIAL_BITS
        adders: list[tuple] = []
        while True:
            maxc = max(len(c) for c in cols)
            if maxc <= 2:
                break
            newc: list[list[list[int]]] = [[] for _ in range(len(cols) + 2)]
            for k, forms in enumerate(cols):
                forms = list(forms)
                while len(forms) >= 3:
                    c = forms.pop(); b = forms.pop(); a = forms.pop()
                    carry = next_bit; next_bit += 1
                    s = xor3(a, b, c)
                    adders.append(("fa", a, b, c, s, carry))
                    newc[k].append(s)
                    newc[k + 1].append([carry])
                for f in forms:
                    newc[k].append(f)
            cols = newc
        # Final carry-propagate add across OUT_BITS columns.
        product: list[list[int]] = []
        carry: list[int] | None = None
        for k in range(self.OUT_BITS):
            inputs = list(cols[k]) if k < len(cols) else []
            if carry is not None:
                inputs.append(carry)
                carry = None
            if len(inputs) == 0:
                product.append([])
            elif len(inputs) == 1:
                product.append(inputs[0])
            elif len(inputs) == 2:
                a, b = inputs
                cv = next_bit; next_bit += 1
                adders.append(("ha", a, b, xor_forms(a, b), cv))
                product.append(xor_forms(a, b))
                carry = [cv]
            elif len(inputs) == 3:
                a, b, c = inputs
                cv = next_bit; next_bit += 1
                s = xor3(a, b, c)
                adders.append(("fa", a, b, c, s, cv))
                product.append(s)
                carry = [cv]
            else:
                raise AssertionError(f"bad reduced column {k}: {len(inputs)}")
        self.final_carry = carry
        self.adders = adders
        self.product = product
        self.pw_bits = next_bit
        assert self.pw_bits == 1016, self.pw_bits

    @staticmethod
    def partial_idx(lane: int, i: int, j: int) -> int:
        return (lane * 8 + i) * 8 + j

    def witness(self, a: int, v: int) -> tuple[list[int], int]:
        """Return witness bits in pw order and the 19-bit output sum."""
        bits = [0] * self.pw_bits
        # partial products for all 8 lanes from A and V bytes
        for lane in range(8):
            ab = (a >> (8 * lane)) & 0xFF
            bb = (v >> (8 * lane)) & 0xFF
            for i in range(8):
                for j in range(8):
                    idx = self.partial_idx(lane, i, j)
                    bits[idx] = ((ab >> i) & 1) & ((bb >> j) & 1)
        def ev(f: list[int]) -> int:
            x = 0
            for k in f:
                x ^= bits[k]
            return x
        for ad in self.adders:
            if ad[0] == "fa":
                _, fa, fb, fc, fsum, carry = ad
                x, y, z = ev(fa), ev(fb), ev(fc)
                s = x ^ y ^ z
                c = (x & y) | (x & z) | (y & z)
                # Verify the linear sum form and write the carry witness.
                assert s == ev(fsum), "FA sum equation"
                bits[carry] = c
            else:
                _, ha, hb, hsum, carry = ad
                x, y = ev(ha), ev(hb)
                assert (x ^ y) == ev(hsum), "HA sum equation"
                bits[carry] = x & y
        out = 0
        for i, f in enumerate(self.product):
            if ev(f):
                out |= 1 << i
        # top carry must be zero for hones witness
        if self.final_carry is not None:
            assert ev(self.final_carry) == 0, "final carry"
        return bits, out

    def check_witness(self, a: int, v: int, bits: list[int],
                      expect_top_zero: bool = True) -> bool:
        """Check all gadget equations over the bits (returns validity)."""
        for lane in range(8):
            ab = (a >> (8 * lane)) & 0xFF
            bb = (v >> (8 * lane)) & 0xFF
            for i in range(8):
                for j in range(8):
                    idx = self.partial_idx(lane, i, j)
                    if bits[idx] != (((ab >> i) & 1) & ((bb >> j) & 1)):
                        return False
        def ev(f: list[int]) -> int:
            x = 0
            for k in f:
                x ^= bits[k]
            return x
        for ad in self.adders:
            if ad[0] == "fa":
                _, fa, fb, fc, fsum, carry = ad
                x, y, z = ev(fa), ev(fb), ev(fc)
                if bits[carry] != ((x & y) | (x & z) | (y & z)):
                    return False
                if ev(fsum) != (x ^ y ^ z):
                    return False
            else:
                _, ha, hb, hsum, carry = ad
                x, y = ev(ha), ev(hb)
                if bits[carry] != (x & y) or ev(hsum) != (x ^ y):
                    return False
        if expect_top_zero and self.final_carry is not None and ev(self.final_carry):
            return False
        return True


def byte_reverse(x: int) -> int:
    return int.from_bytes(x.to_bytes(8, "little"), "big")


def diag_input(a: int, b: int, k: int) -> tuple[int, int]:
    """Return (A, V) where V byte lane i is b_{k-i} (0 if out of range)."""
    v = 0
    for i in range(8):
        j = k - i
        if 0 <= j < 8:
            bb = (b >> (8 * j)) & 0xFF
            v |= bb << (8 * i)
    return a, v


def diag_expected(a: int, b: int, k: int) -> int:
    return sum(((a >> (8 * i)) & 0xFF) * ((b >> (8 * j)) & 0xFF)
               for i in range(8) for j in range(8) if i + j == k)


# ---------------------------------------------------------------------------
# Row schedule model (wide W=4096)
# ---------------------------------------------------------------------------

def schedule_rows(wide: bool = True) -> dict[str, int]:
    if not wide:
        return {
            "mul": 93, "mulw": 29, "mulhu": 174, "mulhsu": 177, "mulh": 180,
            "combine": 46, "extract_or_prep": 14, "tile_rows": 64,
            "diag_rows": 0, "shifts": 14,
        }
    # Prep: 1 byte-swap row + 14 shift rows (7 right, 7 left) from R.
    # Diag rows: one fixed 8-lane pmul8diag per diagonal = 15 rows.
    # Combine: existing F-26.4 46-row combine (S_0..S_14 -> lo/hi).
    # Tails: mul=addi final, mulw=addiw; high tails from F-26.4:
    # mulhu 1, mulhsu 4, mulh 7 rows.
    return {
        "mul": 1 + 7 + 8 + 14 + 1,       # low: k=0..7, shifts right 7..1, 8 diag
        "mulw": 1 + 4 + 4 + 6 + 1,        # low32: k=0..3, 4 shifts, 4 diag
        "mulhu": 1 + 14 + 15 + 46 + 1,
        "mulhsu": 1 + 14 + 15 + 46 + 4,
        "mulh": 1 + 14 + 15 + 46 + 7,
        "combine": 46, "prep_bswap": 1, "shifts": 14, "diag_rows": 15,
        "max_pw_per_row": 1016,
        "gadget_constraint_rows": 512 + 504 + 19 + 45,
    }


def self_test() -> dict:
    net = Mul8DiagNet()
    rng = random.Random(0x5037)
    vals = [0, 1, 0xFF, 0x80, 0x7F, 0xFFFFFFFFFFFFFFFF, 0x0123456789ABCDEF]
    pairs = [(a, b) for a in vals for b in vals]
    for _ in range(64):
        pairs.append((rng.getrandbits(64), rng.getrandbits(64)))
    checks = []
    for k in range(15):
        for a, b in pairs:
            _, v = diag_input(a, b, k)
            bits, got = net.witness(a, v)
            want = diag_expected(a, b, k)
            assert got == want, (k, a, b, got, want)
            assert net.check_witness(a, v, bits)
            checks.append(1)
    # Corruption rejection: flip one bit of each class on a nonzero sample.
    k = 7
    a = 0xFEDCBA9876543210; b = 0x0123456789ABCDEF
    _, v = diag_input(a, b, k)
    bits, _ = net.witness(a, v)
    assert net.check_witness(a, v, bits)
    corrupt = {}
    for idx in [0, 1, 511, 512, 700, 1000, 1015]:
        w = bits.copy(); w[idx] ^= 1
        assert not net.check_witness(a, v, w), idx
        corrupt[str(idx)] = "rejected"
    return {
        "pw_bits": net.pw_bits,
        "partial_bits": net.PARTIAL_BITS,
        "carry_bits": net.pw_bits - net.PARTIAL_BITS,
        "out_bits": net.OUT_BITS,
        "final_carry": net.final_carry,
        "adders": len(net.adders),
        "kat_diagonals": 15,
        "kat_vectors": len(pairs),
        "kat_checks": len(checks),
        "corruption_checks": corrupt,
    }


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--json", action="store_true")
    args = ap.parse_args()
    res = {
        "schedule": schedule_rows(True),
        "narrow_schedule": schedule_rows(False),
        "self_test": self_test(),
    }
    if args.json:
        print(json.dumps(res, indent=2, sort_keys=True))
    else:
        print(json.dumps(res, indent=2, sort_keys=True))


if __name__ == "__main__":
    main()
