# P-09 probe design note — direct wide-row M multiply gadget

**Status:** non-normative probe design proposal (2026-12-20). Does not change
`spec/zksandbox.md`; it exists so an agent can implement and actually test
P-09's circuit rather than re-deriving the row-level design from row counts.
The implementing agent may improve the design; the report must state any
departure and give measured results.

## 1. Interface shape

Reuse the existing trace row shape: each row reads two 64-bit source registers
(`v1`, `v2`), writes one 64-bit `rdv`, and is gated by a probe-only mode flag
in unused `rf` bits (bits 51+; `pmul`=48, `pmul_hi`=49, `pmul8`=50 today).
Suggested probe modes: `MUL_LO64`, `MUL_LO32`, `MUL_HU`, `MUL_HSU`, `MUL_H`,
plus `DIAG8` for the W=4,096 diagonal row.

- Follow the existing `pmul8` pattern: partial-product and carry constraints
  are fixed circuit rows; the result-to-`rdv` constraint is gated by the
  selected M mode flag so ordinary rows are unaffected.
- Every row has only two register reads and one register write. A one-row
  gadget must compute its entire result from `v1`/`v2`; a multi-row probe must
  return any intermediate through a 64-bit virtual register (or explicitly
  demonstrate why cross-slot pw sharing is/is not legal at instance
  boundaries).
- `rd == 0` and source-equals-destination cases must leave architectural
  registers unchanged exactly as the F-26.3 KATs require.

## 2. Probe-only field capacity

Do not add production fields. For probe layouts, add direct Mosaic-owned
per-cycle fields (power-of-two widths; use `FIELDS`/layout arithmetic in
P-09). Suggested split sums:

| layout | target fields/cycle | add to existing 2,040 fields | field split |
|---|---:|---:|---|
| c6@4,096 | 4,088 | +2,048 | `pw_x2048` |
| c5@4,096 | 4,080 | +2,040 | 1024+512+256+128+64+32+16+8 |
| c7@4,096 | 4,092 | +2,048 | `pw_x2048` (4 spare) |
| c6@8,192 | 8,184 | +6,144 | 4,096+2,048 |
| c5@8,192 | 8,176 | +6,136 | 4,096+1,024+512+256+128+64+32+16+8 |
| c7@8,192 | 8,188 | +6,144 | 4,096+2,048 (4 spare) |

All field sizes are *per-cycle* widths; the segment size is width × cycles.
Keep names distinct from the existing `pw64/pw32/pw16/pw8` and use
`Cols::offset`/bit addressing like the existing pw fields. Revert production
FIELDS/constants before the final commit; probe code may be committed in a
probe path only.

## 3. One-row direct low multiply at W=8,192 (`mul`, `mulw`)

This is the first circuit to build because P-08's byte-schoolbook model puts
it inside one row's capacity:

- partial bits: 2,080 for low64 (only weights 0..63; 4,096−2,016 higher
  product bits dropped); Dadda carries: 1,953; **4,033 pw bits** total.
- output bits: 64; fixed gadget rows ~**4,097 s1 rows/cycle** (2,080 partial
  +1,953 carry +64 result).
- Each partial witness is the AND of one bit of `v1` and one bit of `v2`,
  enforced with one s1 row like `pmul8-partial`.
- Reduce with Dadda/Wallace to <=2 tokens per column and a carry-propagate
  chain over bits 0..63. Reuse the existing `pmul8` full/half-adder R1CS
  identities (`(a+c)(b+c)=carry+c` form) or an equivalent verified Boolean
  identity; every carry witness must be constrained.
- Enforce result bits as linear XOR forms of the network's final tokens,
  gated by the `MUL_LO64` mode, into `rdv[0..63]`. For `MUL_LO32`, compute
  low32 and sign-extend bit31 into `rdv[32..63]`.
- `mul`/`mulw` trace expansion should emit exactly one row with that mode for
  the probe.

## 4. High multiply at W=8,192

The full byte-schoolbook network (4,096 partial + 4,032 carry = 8,128 pw
bits) exceeds a single row's 6,256/6,264 pw. The probe must establish what is
actually buildable:

1. Try a one-row reduced network (Karatsuba/Toom or high-only optimised
   network) if it genuinely fits; count and constrain every witness bit.
2. Otherwise build the minimum real multi-row circuit. A two-row split needs
   the lower row's carry/shared tokens in the upper row. Register passing
   needs a third read (row1 must also read A and B); cross-slot pw sharing
   must be checked for same-instance access and instance-boundary failure.
3. The row-local fixed gadget rule means any new constraint template is paid
   on every cycle (in `s1` rows and rho), not only when the M flag is set.
   Record actual `s1` rows/cycle and padded rho.

Do not report P-08's capacity arithmetic as an impossibility proof; build
what is feasible and report the exact circuit blocker for the rest.

## 5. W=4,096 diagonal row (`DIAG8`)

P-07 modeled one fixed 8-lane, 8×8 diagonal row (1,016 pw bits; max Dadda
512 partial +504 carries), one per byte diagonal, with the existing 46-row
combine. For an actual circuit:

- lane i computes the 8×8 partials of one byte of `v1` against one byte of
  `v2`; all eight lanes share the same Dadda reduction and sum to a 19-bit
  diagonal value (`rdv` low19 bits, high bits zero/gated);
- 1,016 pw bits fit a 4,096 row's 2,168/2,172 capacity;
- a real macro schedule needs byte alignment/permutation of B (P-07's model
  assumed a one-row byte-reverse gadget plus 14 existing ALU shift rows; a
  direct row-level bit selector or another legal alignment scheme is also
  acceptable if actually built);
- count the real trace rows for each M op from the VM and the real `s1`
  rows/rho from `build`; do not copy P-07's 31/16/77/80/83 counts as measured
  until the circuit actually emits them.

## 6. Acceptance evidence

Each claimed circuit result needs:
- `om-circuit::check`/violations acceptance on honest witnesses and rejection
  when corrupting at least one partial, one carry, and one result witness;
- KATs covering 0, 1, max, signed/W edges, rd=0 and alias;
- an actual `om prove` + `om verify` at `provable-120` with reported T, proof
  bytes, wall, RSS, `s1` rows/cycle and rho;
- exact per-op trace rows measured from the probe VM (not counts from a
  Python script).
