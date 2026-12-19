> **SUPERSEDED (2026-12-17(b)):** this analysis uses the old c=2 / `NW = 8192` fixed layout. The current ruling is c=6 / `NW = 131,072`, with 7,680 bits/instance reserved for precompile witness; keep this document as historical rationale only.

# OQ 13 — can a precompile decode with NO new per-cycle column?

**Question (zksandbox.md §3.6 design rule 2, F-04p "blocking answer first"):** the circuit
sits at exactly `NW = 8192` with 0% padding, so one added per-cycle bit is a 2× memory step
for every run. Can a custom opcode be decoded within the existing width?

**Answer: YES for the decode — and the reason is not a guess, it is the layout arithmetic.**
There are **16 free bits** in the ROM flag word. The *gadget's arithmetic* is the part that
is not yet costed, and it is the real remaining question.

## Measured / derived from source (om-fork, branch `harden`, `ed123f2`)

`crates/om-circuit/src/circuit.rs` — `FIELDS` (37 fields), `layout_full` (buddy allocation:
sort by descending size then name, place consecutively), `rom_fields` (rf packing).

Reproduced the layout exactly and it matches the fork's own test assertions
(`crates/om-circuit/tests/circuit.rs::stats_counts`: `direct_bits_per_cycle == 1108`,
`nw == 8192`):

| | value |
|---|---:|
| used_bits | **8192** |
| NW (next power of two) | **8192** |
| headroom in `w` | **0 bits** |
| direct bits per cycle | 1108 |

So the "zero padding" claim is exact: `used_bits == NW` to the bit. **Any** per-cycle bit
added anywhere pushes used to 8193 → NW 16384 → 2× memory for every run. Verified for
+1/+2/+4/+8/+16/+32/+64/+128 bits per cycle: all land on NW 16384. The threshold is not
"a lot of bits" — it is **one bit**.

## Where the room actually is: 16 free bits in `rf`

`rf` is the packed ROM flag word, a **Virtual** `ShoutBytecode` segment, width 64 bits per
cycle — already in `w`, already paid for, already constrained by the ROM lookup.

- bits 0–25: the 26 named flags (`FLAG_NAMES`)
- bits 26–31: `bsel0..5` (6 bits)
- bits 32–39: `ln0..7` (8 bits)
- bits 40–47: `fill0..7` (8 bits)
- **bits 48–63: FREE — 16 bits**

A new one-bit selector flag (e.g. `mul_pre`) costs **zero new columns**: it is a decode
input the circuit already carries, and `rom_fields` is a one-line change. 16 spare bits =
room for 16 precompile selectors.

**This is the mechanism zksandbox.md §3.6 rule 1 already assumed** (`ecall` + selector in a
register, args in `a0`/`a1`): the selector needs no per-cycle column because `rf` has the
room. The spec's design rule 2 is satisfied for decode.

## What is NOT answered — the real remaining work

1. **The gadget's arithmetic cost.** A 64×64→128 multiply check needs `lo:hi` committed and
   `a × b = lo:hi` enforced. `lo` is `rdv` (exists, 64 bits, Virtual). **`hi` is 64 bits with
   no home** — `stc` is 128 but is the store path, and `fl` is only 16 single-bit witnesses.
   Whether the product's high half can be expressed in existing columns (e.g. a second ALU
   row over 2 cycles, which costs cycles not columns) is the actual open question.
2. **`Op` enum has no spare variant.** `Op::Ecall` exists and `Trap::UnsupportedEcall` fires
   on `a7 != 0` (`riscv.rs:593`) — so the hook is there, but a selector-bearing precompile
   needs an `Op`/ROM-row extension, not just a flag. That is a real fork change.
3. **Cycle cost per call** — unmeasured. The whole point is that it must beat ~600–786
   cycles of soft multiply (P-01, measured), and a 2-cycle gadget is the obvious target.

## Verdict for F-04p

The blocking decode question is **answered YES**: no new per-cycle column is needed for the
selector, so a precompile does not cost the 2× memory step the spec feared. The remaining
blocker is not decode width — it is **where the 128-bit product lives**, and that is a
design question, not a width question.

**Recommendation: F-04p is unblocked at the gate and should proceed to a costed design
proposal** (product representation + measured cycles/call), before any circuit code. Phase 1
does not wait on it — the soft path is always-correct and the precompile is an
optimisation with a differential-vector contract (F-RT: two implementations that must agree
byte-for-byte).
