# `mul64` precompile — design note (F-04p)

Status: **implemented in vendored `backend/` (mul64 230 cycles, pmul8, divrem64 a7=2 779 cycles; Tier-2 SHA backlog) — 2026-12-18**.

Production ABI summary: `a7=0` HALT, `a7=1` mul64 (`a0*a1 -> a0=lo, a1=hi`), `a7=2` divrem64 (`a0/a1 -> a0=q, a1=r`), unknown selector traps. The manifest `precompiles` list is closed and image-pinned.

> **Workspace note (2026-12-18):** vendored fork at `zksandbox/backend/` now carries `divrem64` (`a7=2`, unsigned 64-bit, divisor-zero trap) implemented as a 773-row branchless restoring-division macro (779 cycles including dispatch), plus regenerated c=6 vectors. `F-04p.7` uses Rust generators under `backend/crates/*/examples/` because the Python reference remains a c=2 historical model.
**Decision 2026-12-17: go `c=6`, `NW=131,072` — 64 cycles/instance, 7,680 free bits/instance
(120 bits/cycle) for precompile witness, committed bits/cycle unchanged at 2,048 (memory
neutral). `mul64` and `divrem64` are mandatory v1; higher tiers compose from them as
library code. The widened-layout free-pool route is the chosen implementation path; the
committed-call-component route in §4 is kept as the memory-optimal analysis.** This note fixes the
interface questions that F-04p's acceptance names: the ABI (where the 128-bit product's
high half lives), the `Op`/ROM-row extension, and the shape of the in-circuit gadget.

## Constraints this design must satisfy

From `spec/zksandbox.md` §3.6 and the 2026-12-17 budget ruling:

1. One invocation mechanism: `ecall` + selector register, arguments in `a0`/`a1`.
2. **No per-cycle witness widening at fixed `c=2`.** `used_bits = 8192 = NW` when a
   SIMD instance covers 4 cycles: at fixed `c`, any new per-cycle bit doubles `NW` and
   every run's witness. Decode room exists in the 16 free bits of the ROM flag word
   `rf` (bits 48..63); re-layout room is discussed in §9 (not a hard wall).
3. Each entry ships its own KAT vectors and a measured cycles-per-call figure.
4. The menu is closed and image-pinned (manifest `precompiles`).
5. v1 budget: baseline **T = 2^18 (262,144 cycles, ~473 MiB peak prover RSS)**, hard
   ceiling **<1 GiB at T = 2^19 (524,288 cycles, ~858 MiB)**. `mul64` is mandatory:
   soft-multiply `numberToString` reaches T = 2^20–2^22, and conversion is 99.5% multiply.

## 1. ABI: two result registers, two write rows

`mul64` takes `a0 · a1 → (lo, hi)` as an unsigned 64×64 → 128-bit product. One CPU row
writes one register (`rdv`), so a call is a **fixed two-row sequence**:

| row | rs1 | rs2 | rd | meaning |
|---|---|---|---|---|
| `pmul 0` | 10 (`a0`) | 11 (`a1`) | 10 (`a0`) | `rdv = lo` |
| `pmul 1` | 10 (`a0`) | 11 (`a1`) | 11 (`a1`) | `rdv = hi` |

Both rows have `rs1 = 10`, `rs2 = 11`, so the register Twist reads the same operands on
both rows; each row's `rdv` is committed by the ordinary register-write claim. There is
no new virtual field: **the high half lives in the second row's `rdv`** (the field that
already exists for every register write).

`a0 = lo, a1 = hi` replaces §3.6 rule 1's "result in the selector register" for the
128-bit case (one 64-bit register cannot carry the product; the selector `a7` is left
unchanged and the return convention is two registers). This is a spec wording edit, not
a wire change.

## 2. Dispatch and the ROM-row extension

`ECALL` must keep working as HALT for `a7 = 0`, and select `mul64` for `a7 = 1`. Since
the selector is a register value, the expansion of `ECALL` becomes a **static dispatch
micro-sequence**, using only ordinary BRANCH/CONST rows:

1. load `1` into the virtual temp (`CONST`);
2. branch `a7 == 0` → the existing `HALT` row;
3. branch `a7 == 1` → the two `pmul` rows;
4. branch `a7 == 2` → ... (future Tier-1/Tier-2 entries);
5. fallthrough → `TRAP` row (unknown selector is unprovable, like today's `a7 != 0`).

The target rows inside one instruction's expansion need **local labels**; today
`expand_instr_inner` only resolves targets through `upc_of_pc` (RV64I PCs). The
extension: let an expansion return symbolic row targets, and resolve them in `expand`
after the instruction's row count is known (`upc_of_pc` assignment is unchanged).
`Op::Ecall` stays the decoded opcode — no custom instruction encoding — so RV64I strict
is preserved.

The gadget rows carry a new **`pmul` flag** in `rf` bits 48..63 (the 16 free bits; no
new column). Bit 48 = `pmul`, bit 49 = `pmul_hi` phase (or phase inferred from `rd` =
10 vs 11; keeping an explicit phase bit makes the pairing check local).

## 3. Constraint integration: free `rdv` on gadget rows

Today the K-relation write-back row forces
`rdv = T2 + Gs + L + rdslt + kc` (10.5 row 7). On a `pmul` row `rdv` must be the product
witness, not an ALU result. The edit is one gated row:

```
(1 + pmul) · (P(rdv) + P(T2) + P(Gs) + P(L) + rdslt + kc) = 0
```

When `pmul = 0` it is the old identity; when `pmul = 1` the row is vacuous and `rdv`
is free, owned by the new gadget. The expansion sets all ordinary ALU result gates to
zero on `pmul` rows (so `T2 = Gs = L = rdslt = kc = 0` remain forced by their own
rows). This is a single R1CS row change, no column change.

## 4. The gadget itself: committed call component, not per-cycle bits

A 64×64→128 integer multiply cannot be expressed as one field product in
`GF(2^128)` (the field sums bits by XOR, without carries). The gadget therefore lives
in a **new committed component whose witness is per call, not per cycle** — the §3.6
"new component in the committed table, paid per use" shape:

- CPU `pmul` rows expose `(a, b, lo, hi) = (v1, v2, rdv row 0, rdv row 1)`;
- a multiset/lookup argument binds the flagged pairs to the component's call records
  (soundness from the transcript challenge, as Twist/Shout do for their tables);
- the component proves each record satisfies `a · b = lo | hi << 64`.

Two candidate encodings for the component arithmetic were evaluated:

| option | per-call witness | per-call constraints | assessment |
|---|---|---|---|
| bit-level schoolbook multiplier (AND/adder gates) | ~4,000–8,000 bits | ~4,000–8,000 R1CS rows | simple to state, but per-call constraint count is large; likely too slow for ~1,200 calls per conversion |
| 8×8 limb lookup table (new Shout instance, table 2^16 × 16-bit values) + byte-carry constraints | 64 lookup rows ≈ ~2,000 bits | ~64 lookups + ~300 carry bits | **recommended**; table commitment is one-time (65,536 entries), lookups are paid per call |

The 8-bit table is feasible because a 16-bit index (`x || y`) has 65,536 rows — a
Shout-scale table, not an exponential blow-up. The CPU side is unchanged either way.

**What remains before code:** wire the new component through keygen (table id/params),
prover (witness placement in the Mosaic `G` layout), verifier (claims), proof format,
and the K relation's gated row; then KATs and a measured call cost. This is the large
part of F-04p and is scheduled as the next code slice.

## 5. Cost target and measurement plan

- Target: 2 cycles of CPU overhead per call plus component cost (`mul64` returns both
  halves in one call). Two `pmul` rows replace the ~522–786-cycle soft multiply.
- After the gadget proves: rebuild the P-01 `fmt2.c` guest with `__muldi3`/`mul128`
  lowered to `ecall a7=1`, re-run the 31 NAMED + 64 sweep gate, and re-measure the
  20-case table with padded `T`/RSS columns. Success = typical conversion at
  **T ≤ 2^18** (baseline) and MAX at **T ≤ 2^19** (<1 GiB ceiling).

## 6. Open items (to close while implementing)

- Exact Shout-table column layout for the 8×8 product table and its component id.
- How the flagged-row ↔ component-record argument shares random points with the
  existing Virtual Spartan claims without a new per-cycle segment.
- Selector-number allocation (`a7 = 1` = `mul64`; `a7 = 2` = `divrem64`; keep 0 = HALT).

## 7. Rejected alternative: ROM-expanded multiply microcode

Before committing to the component, a multi-cycle RV64I expansion (no new witness
columns, proved by existing rows) was costed and **rejected**: a bit-serial shift-add
needs 3 common rows/bit (branch, shift multiplier, shift multiplicand) plus conditional
adds; a 64-bit × 64-bit → 128-bit loop is ~7.5 rows/bit (~480 cycles) and a 32-bit
limb split is 4 × 32 × 3.5 ≈ 448 cycles — no better than the 522-cycle soft libcall.
The standard 64×64→128 algorithm needs a 128-bit accumulator shift (4 rows/iteration),
so unrolling cannot rescue it. Cycle target requires the committed component, not more
ROM rows.

## 8. Implementation checklist (source-verified)

Layer files for the component slice:

| area | file | change |
|---|---|---|
| ROM flags | `crates/om-isa/src/bytecode.rs` | `pmul`/`pmul_hi` bits 48/49 — **done** (`7f783e7`) |
| row flags decode | `crates/om-circuit/src/circuit.rs` | `flag_pos("pmul"|"pmul_hi")` — **done** |
| expansion | `crates/om-isa/src/bytecode.rs` | local-label targets inside one instruction's rows; `ECALL` dispatch sequence (`a7=0` HALT, `1` → pmul 0/1, else TRAP) |
| reference VM | `crates/om-isa/src/bytecode.rs` `step`/datapath | pmul rows return `v1*v2` low / high by `pmul_hi`; no change to ordinary rows |
| circuit K relation | `crates/om-circuit/src/circuit.rs` `build` | gate write-back row `(1+pmul)·(rdv+T2+Gs+L+rdslt+kc)=0` |
| component config | `crates/om-prover/src/keygen.rs` `Derived::instance`, `proof_shape` | register the `mul64` component in `comps` + layout ids |
| prover | `crates/om-prover/src/prove.rs` | prove the component; place its witness in `G`; bind flagged rows |
| proof format | `crates/om-format/src/lib.rs` (`Proof`, encode/decode, `ProofShape`) | add the component's proof fields (v1 shape bump) |
| verifier | `crates/om-verifier/src/lib.rs` | verify the component claims and the flagged-row link |
| KATs | `vectors/precomp/` + `om-isa` tests | multiply edge cases (0, 1, max, carry shapes) + pair-row equality |

The load-bearing open item remains the **flagged-row ↔ component-record argument**: the
CPU witnesses `v1`, `v2`, `rdv` are already owned by register Twist, so the new component
cannot claim them directly. The candidate is a multiset-fingerprint argument over the
two-row `pmul` pairs (`sum H(a,b,lo,hi)` over flagged rows equals the sum over component
records), which needs its own challenge in the transcript and a `G`-placed witness.
No per-cycle segment is added.


## 9. Re-layout correction: `NW` is not immovable (2026-12-17)

The earlier "one extra bit doubles every run" holds only with cycles-per-instance fixed
at `c = 2` (4 cycles). The layout scales by-cycle fields by `n = 2^c` and keeps the
512-bit instance state (`S_in`/`S_out`) fixed per instance, so widening `NW` and raising
`c` leaves bits committed per cycle — and total `G` bits — unchanged:

| | `c=2`, 4 cycles | `c=3`, 8 cycles |
|---|---:|---:|
| per-cycle fields | 1,920 × 4 | 1,920 × 8 |
| instance state | 512 | 512 |
| used_bits | 8,192 | 15,872 |
| NW | 8,192 | **16,384** |
| bits committed per cycle | 2,048 | 2,048 |
| spare | 0 | **512 / instance (64 / cycle)** |

So widening `NW` to 16,384 with 8 cycles is **not** a memory step: instances halve
(`T/8` vs `T/4`) and total `G` bits are identical. The state amortization frees 64
bits/cycle of genuinely new witness capacity at zero memory cost (useful for precompile
flags, a 64-bit intermediate, or routing the product high half).

For a **single-row** 64×64 multiplier gadget, a Karatsuba-class witness is ~1k–2k bits;
that needs 2,048 new bits/cycle, achieved at `c=2` with `NW=16384` (used_bits =
8,192 + 2,048×4 = 16,384 exactly). This doubles `G`'s witness bytes/cycle (256→512
B/cycle); because PCS opening scales with `G`, estimated peak RSS rises from ~473 MiB to
**~0.9 GiB at T=2^18** (still < 1 GiB) and ~1.8 GiB at T=2^19 (over the ceiling).
Bigger `c` (e.g. 64 cycles/instance) amortizes state further but does not raise the
bits/cycle above 2,048 without another `NW` step.

**Implication and decision (2026-12-17):** the committed call component (§4) is the
memory-optimal route (keeps `NW=8192`), while a free witness pool obtained by scaling `c`
keeps memory neutral and is simpler to wire. **Decided: go `c=6`, `NW=131,072`, 64
cycles/instance — 7,680 free bits/instance (120 bits/cycle), used_bits 123,392, committed
bits/cycle 2,048 (unchanged).** `S_in`/`S_out` stay 256 bits. Higher tiers compose from
`mul64`/`divrem64`; only non-composable block primitives (SHA-256/Keccak) get later
gadgets. Both routes need the same KATs and the same re-measured table.

## 10. Working design for the gadget witness: per-row 8×8 tiles (2026-12-17)

The reserve is 7,680 bits **per 64-slot instance** (120 bits/cycle), while R1CS
constraints are per slot and a call can start at any cycle. Rather than depend on
cross-slot pool allocation, make the precompile a **fixed multi-row macro** whose
rows are simple and self-contained at slot level:

- Each macro row carries at most **120 bits of new witness** (the `pw` fields at that
  row). It is a small gadget row (`pmul8`): operands in `a0`/`a1` (low 8 bits), result
  `a0 = a·b` (16 bits), checked with a 64×64-bit-AND + carry tree over the row's own
  120-bit reserve. 64 partial-product bits + ~48 full-adder carry bits = ~112 ≤ 120.
  The result bits are the linear combination of the partials/carries written to `rdv`.
  Exact Dadda count for 8×8: **64 partial-product bits + 48 full-adder + 8 half-adder
  carry bits = 120 bits** — exactly the per-row reserve (`pw64+pw32+pw16+pw8`). Sum bits
  are XOR-linear forms (no witness); only carries need witness bits.
- A 64×64→128 multiply is 64 `8×8` limb pairs (`a_i · b_j`, i,j = 0..7). Accumulate each
  product into one of 15 column accumulators held in virtual registers (each column sum
  ≤ 8·255² < 2¹⁹, fits a 64-bit register). One gadget row + one ordinary `add` row per
  pair: **~128 rows** plus ~30 setup/shift/extract/combine rows ≈ **~160 cycles** per
  64×64→128 multiply.
- Cost estimate against P-01: soft multiply ≈700 cycles/call, ~1,030 calls dominate the
  724k-cycle conversion; 160-cycle calls → **724k × 160/700 ≈ 165k cycles**, inside
  **T = 2^18 (262,144)** with margin. `divrem64` composes from it (q·b + r check).
- Properties: no cross-slot pool dependence — multiple calls in one instance are fine;
  no new columns beyond the 120 bits/cycle already reserved; every row's gadget
  constraint is local; ordinary ALU rows do the accumulation. `rdv` is freed on `pmul8`
  rows by the gated write-back K row.

Next implementation slices: (1) `pmul8` flag bit + local constraint rows for the 8×8
product check; (2) fixed macro expansion (extract limb, gadget row, add to column
accumulator, final combine) with local labels; (3) VM reference semantics + KATs;
(4) rebuild P-01 guest calling the macro and re-measure the 20-case table.
