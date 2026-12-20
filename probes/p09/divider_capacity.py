#!/usr/bin/env python3
"""P-09 supporting capacity model for an unrolled combinational divider.

This is NOT an om-circuit proof or built gadget. It counts the rank-1 witness
bits for one straightforward row-local restoring-divider construction:
for each of n quotient bits, a 64-bit subtract/compare stage needs n borrow
witnesses for the ripple subtractor plus n AND witnesses for the conditional
(ge ? diff : shifted_remainder) selection, while quotient/remainder result
bits themselves are linear.  The 64-bit divisor/word forms are checked against
the c5@8,192 probe pw capacity (6,136 added bits; 6,256 total including the
120 existing pw bits).
"""
from __future__ import annotations
import json


def unrolled_stage_bits(n: int) -> dict:
    borrow = n * n
    cond_and = n * n
    # quotient bits are linear (not-new witness bits in this construction)
    quotient_linear = n
    return {
        "width": n,
        "stages": n,
        "borrow_witness_bits": borrow,
        "conditional_and_witness_bits": cond_and,
        "total_pw_witness_bits": borrow + cond_and,
        "quotient_bits_linear": quotient_linear,
    }


def main() -> None:
    c5_added = 6136
    c5_total_pw = 6256
    out = {
        "note": "supporting capacity model only; no divider circuit/proof built",
        "c5_w8192_added_pw_bits": c5_added,
        "c5_w8192_total_pw_bits": c5_total_pw,
        "div64": unrolled_stage_bits(64),
        "div32_wform": unrolled_stage_bits(32),
    }
    d64 = out["div64"]
    d64["over_added_by"] = d64["total_pw_witness_bits"] - c5_added
    d64["over_total_by"] = d64["total_pw_witness_bits"] - c5_total_pw
    print(json.dumps(out, indent=2, sort_keys=True))


if __name__ == "__main__":
    main()
