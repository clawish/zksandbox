# P-10 probe design note — W=4,096 direct multi-slot RV64M multiply

**Status:** non-normative probe design proposal (2026-12-20). This is the
follow-up to P-09's W=4,096 DIAG8 compromise. It does not change the production
spec.

## Target

At **c6@4,096** (`c=6`, 64 slots/SIMD instance, NW=262,144):

- ordinary fields: 1,920 bits/slot
- state amortised: 512/64 = 8 bits/slot
- pw capacity: **2,168 bits/slot**
- existing fields: 2,040/slot (1,920 ordinary + 120 old pw) → probe adds
  `pw_x2048` (2,048 bits/slot), FIELDS=42.

Question: can a genuine direct multiply circuit use **2–4 slots** rather than
P-09's 31/16/77–83-slot DIAG8 macro?

## Capacity floor (not a circuit proof)

From the P-08/P-09 network counts:

| network | pw bits | minimum slots by pw capacity alone |
|---|---:|---:|
| low64 (2,080 partial + 1,953 carry) | 4,033 | **2 slots** (2×2,168 = 4,336) |
| full Karatsuba (P-09 network) | 6,098 | **3 slots** (3×2,168 = 6,504) |
| full byte-schoolbook | 8,128 | **4 slots** (4×2,168 = 8,672) |

These are lower bounds only. They do not prove a legal 2–4-slot circuit under
the row interface.

## Interface options to try

### A. Register-relay multi-phase (preferred; boundary-safe)

Each slot reads at most two 64-bit registers and writes one 64-bit register.
A 2–4-slot instruction can compute pieces independently and combine them
through virtual registers:

- decompose operands algebraically (e.g. 32-bit halves/limbs, schoolbook
  `A0·B0`, `A0·B1`, `A1·B0`, `A1·B1` or Karatsuba terms);
- phase slots that read the original A/B can each write one 64-bit partial
  result to a virtual register;
- a later phase can read two prior partials and combine/write the final
  result (or the next intermediate).

This avoids cross-slot pw sharing and therefore works across SIMD-instance
boundaries because virtual registers persist. It is the first design to try.
Check the 2-register-read limit at every combine step; if a slice needs three
64-bit intermediates at once, split it further or report the exact blocker.

### B. Cross-slot pw sharing (only if needed)

Constraints can in principle reference pw bits from another slot of the same
R1CS instance (`h.pw(..., t)`); use this only if register relay cannot fit.
It must be tested explicitly:

- does `om-circuit::check` accept cross-slot constraints for adjacent slots?
- what happens when a 2–4-slot macro straddles an instance boundary (c6 has
  64 slots; c5 has 32; c7 has 128)? There is no shared column across two
  instances and no alignment/padding rule.
- if it only works inside one instance, report the exact boundary failure.

### Fixed constraint cost warning

Every active constraint template exists per slot/cycle in the fixed circuit,
whether or not the current instruction uses it (as P-09 measured: P-09 W=4096
DIAG8 adds 1,144 rows/cycle on top of base). Splitting a network across 2–4
phases does **not** automatically divide the fixed `s1` rows/cycle by the
number of slots: distinct phase templates all exist every slot. Measure actual
`s1` rows/cycle, padded rho, `s1` nnz and proof cost — do not assume 6,098
constraint rows becomes 1,525 per slot unless the built circuit actually does
that.

## Required coverage

- Real probe-only `om-circuit` constraints + witness, feature-gated (suggested
  feature name `p10_w4096_direct`), leaving default production c7 and P-09
  `p09_w4096`/`p09_w8192*` behaviour intact.
- Direct macro expansion for all five multiply ops: `mul`, `mulw`, `mulhu`,
  `mulhsu`, `mulh`; measure actual trace-slot counts per op from VM.
- Target: 2 slots for low64/low32 if feasible, 3–4 slots for high/full if
  feasible; if the actual minimum is >4, report the exact slot count and
  read/write/cross-slot blocker.
- Keep divide/remainder and all other RV64IM ops on existing macros; verify
  all 13 semantics unchanged.
- KATs: all P-09 edge values, random values, signed/W/zero edges, `rd=0`,
  `rd==rs1`, `rd==rs2`; corrupted-witness rejection per phase/partial/carry/
  result class.
- Actual proof smoke with production `provable-120`/sha384: `om prove` +
  `om verify` OK, with T, proof bytes, wall, RSS, `s1` rows/cycle and rho.
  Compare same-profile/same-T against P-09 c6@4096 DIAG8, c6@2,048 baseline,
  c7@2,048 production, and c5@8,192 full.
- Report per-op verdict: `TWO_TO_FOUR_SLOTS` (with measured slots),
  `MIN_ROWS_ONLY` (measured >4 + blocker), or `BLOCKED` (+ exact interface
  reason). Never label a Python/count-only model as circuit proof.

## Working files to inspect

- `backend/crates/om-circuit/src/circuit.rs` — P-09 `p09_kara`, `p09_diag`,
  `p09_low`, fields/flags, witness generation.
- `backend/crates/om-isa/src/bytecode.rs` — P-09 `expand_p09_*`,
  `Row` mode flags, VM cycles.
- `spec/notes/p09-wide-row-m-circuit.md` and `probes/p09/`.
- `spec/zksandbox.md` §3.6 layout/cells and `spec/notes/rv64im-c7.md`
  terminology (campaign uses **slot/cycle** and **SIMD instance**, not "row").
