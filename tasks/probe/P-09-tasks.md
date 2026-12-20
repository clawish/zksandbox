# P-09 — direct wide-row RV64IM M-instruction circuit probe (W=4,096 / 8,192)

**Status:** DONE 2026-12-20 — actual probe circuits/witnesses/proofs built and
verified. Report: [`../../spec/notes/p09-wide-row-m-circuit.md`](../../spec/notes/p09-wide-row-m-circuit.md).
**Verdicts:** c5@8,192 `mul`/`mulw` **`DIRECT_ROW_FITS`** (1 row each); c5@8,192
full Karatsuba `mul/mulw/mulhu/mulhsu/mulh` **`DIRECT_ROW_FITS`** (1 row each,
6,098 pw bits); c6@4,096 `DIAG8` **`MIN_ROWS_ONLY`** (actual rows
31/16/77/80/83); 64-bit divider direct row **`BLOCKED`** by 8,192-bit pw
capacity (macro baseline 784/772/786/774 retained). All 17 measured proof cells
(`om verify` OK) are recorded with T/bytes/wall/RSS/rho; production layout/
fields/constants are unchanged and probe code is opt-in feature-gated.
**Type:** probe (real constraint-circuit feasibility/measurement → report/gate;
probe-only code, no production layout/spec change).
**Read first:** `spec/zksandbox.md` §3.6, §3.1, §4.3; `spec/notes/rv64im-c7.md`;
`spec/notes/p07-width-layout-probe.md`; `spec/notes/p08-w8192-two-row-probe.md`;
`tasks/feature/F-26-tasks.md` (F-26.3 and F-26.4);
`backend/crates/om-isa/src/bytecode.rs` (`Row`, `expand_muldiv_m`);
`backend/crates/om-circuit/src/circuit.rs` (`FIELDS`, `Params`, `build`,
`witness_packed`, `flag_pos`, `pmul8`); `backend/crates/om-protocol/src/keygen.rs`;
`backend/crates/om-format/src/lib.rs`; `tasks/README.md`.
**Probe design proposal (non-normative, read before coding):**
`spec/notes/p09-wide-row-m-gadget-design.md` — row/flag interface, field-capacity splits, low64 Dadda network, high-multiply options, `DIAG8` shape, gating and proof evidence.

## Job

This is the **actual** circuit validation that P-07/P-08 did not do. Determine
whether a wider per-cycle witness can hold an **RV64IM M instruction directly**
(one trace row, or the minimum actual rows) instead of the current 93–180-row
multiply / ~772-row divide macro expansion. Build real `om-circuit`
constraints + witness + a real RV64IM guest/proof for each candidate and
measure it.

Terminology in this task:

- F-26.3 is an **instruction macro expansion**: `expand_muldiv_m` emits a
  sequence of trace rows. Each row uses per-row constraint subcircuits (the
  existing 120-bit `pmul8` tile etc.).
- A **direct wide-row M instruction** means real probe-only circuit
  constraints and witness that compute the architectural result from the two
  source registers + immediate/row fields in **one row** (or the measured
  minimum when one row provably cannot hold it), without the existing
  thousand-bit macro expansion.
- P-07/P-08's `pw`/row counts were only Python models or layout-only proof
  costs. **Do not report a Python count as an actual circuit test.** A result
  counts only after the constraints/witness exist in `om-circuit` and an
  actual proof has been generated and verified (or a concrete circuit blocker
  is demonstrated).

## Layout arithmetic for probe builds (probe-only, revert later)

`c = log2(cycles per instance)`; `W = NW / 2^c` committed bits/cycle; ordinary
fields = 1,920/cycle; state = 512 bits/instance = `512/2^c` bits/cycle.
`pw capacity/cycle = W − 1,920 − 512/2^c`.

| candidate | c | cycles | W | NW | field bits/cycle target (W − state) | existing fields total 2,040 → add |
|---|---:|---:|---:|---:|---:|---:|
| c6@4,096 | 6 | 64 | 4,096 | 262,144 | 4,088 | +2,048 = one 2,048-bit probe field |
| c5@4,096 | 5 | 32 | 4,096 | 131,072 | 4,080 | +2,040 = split power-of-two fields (1024+512+256+128+64+32+16+8; or any exact sum ≤4,088) |
| c7@4,096 | 7 | 128 | 4,096 | 524,288 | 4,092 | +2,048 (one 2,048 field) |
| c6@8,192 | 6 | 64 | 8,192 | 524,288 | 8,184 | +6,144 = 4,096 + 2,048 |
| c5@8,192 | 5 | 32 | 8,192 | 262,144 | 8,176 | +6,136 = 4,096+1,024+512+256+128+64+32+16+8 (9 fields; **do not overshoot**; 4,096+2,048 would total 8,200 > 8,192) |
| c7@8,192 | 7 | 128 | 8,192 | 1,048,576 | 8,188 | +6,144 (4,096+2,048; leaves 4 spare/cycle) |

`c5@2,048` is impossible: base fields already need 65,792 bits > 65,536
(rounds to NW 131,072 = c5@4,096 minimum). Do not try to build it.
All added fields are **probe-only**; use power-of-two segment widths and revert
all production FIELDS/constants before the final commit (probe code may be
committed under a probe path). Baseline constants:
`om-circuit::Params::default.log_cycles`, `om-protocol::keygen::LOG_CYCLES`,
`om-format::LOG_CYCLES`; FIELDS lives in `om-circuit/src/circuit.rs`.

## What to build and validate

First turn `spec/notes/p09-wide-row-m-gadget-design.md` into the concrete probe circuit plan (row mode/flags, field names, constraints and witness equations); record any deviation in the final report. A probe/model count alone is not acceptance.

### Step 1 — actual W=8,192 direct single-row multiply (highest priority)

Target: real probe-only circuit where `mul` and `mulw` execute in **one trace
row** at c5@8,192 or c6@8,192.

- The low64 byte-schoolbook network needs ~4,033 pw bits (2,080 partial +
  1,953 carries in the P-08 model) and low32 is smaller; 6,256/6,264 pw is
  available. `mul` returns low 64; `mulw` sign-extends low 32.
- Add a new probe flag/mode (e.g. a free `rf` bit or a probe-only row mode;
  prefer using existing fields and gates rather than new production columns —
  added pw fields are probe-only layout capacity). Implement the real
  constraints in `om-circuit::build` (gated by that flag) and witness
  generation (`cycle_fields`/`witness_packed`) for every partial/carry/result.
- Expand `mul`/`mulw` in the probe `bytecode` build to a **single row** with
  that mode (rd==0/alias preservation must still match RISC-V semantics).
- KAT: all edge values from the existing F-26.3 multiply KATs (0, 1, max,
  signed/W edges, alias, rd=0); verify output exactly equals RV64M semantics.
- Corruption: flipping any witness class (partial, carry, result) must make
  `om-circuit::check`/violations reject.
- Actual proof: run `om prove` + `om verify` on an RV64IM guest that executes
  the direct op, with `provable-120`/sha384 and a small T; record T, proof
  bytes, wall, RSS, `om-circuit` row count/rho.

### Step 2 — actual direct high-half multiply (`mulhu`, `mulhsu`, `mulh`)

The full byte-schoolbook network model needs 8,128 pw bits; one W=8,192 row
has only 6,256/6,264. Find out by **building the real circuit**, not by model:

- Try a one-row direct high/full network first (including Karatsuba/Toom or
  an optimized high-only network if it can fit the pw budget). P-08's
  8,128-count was a particular byte-schoolbook Dadda network, not a proof of
  every possible one-row circuit.
- If one row cannot fit, implement the **minimum real row circuit** you can
  build and report exact row count + interface: each row reads at most two
  64-bit registers and writes one 64-bit register; consecutive rows cross
  SIMD-instance boundaries (c5 = 32 slots, c6 = 64) and slot-local gadget
  templates cannot automatically share pw witnesses across instances. If a
  row passes an intermediate in a register, the next row has only one
  remaining register read (the P-08 blocker). Test any cross-slot/cross-row
  approach with real constraints; if it only works when aligned inside one
  instance, report the boundary failure explicitly.
- Signed semantics: `mulhsu`/`mulh` must match the existing F-26.3 edge KATs
  (sign correction can be part of the same row or additional rows; count it
  accurately).

### Step 3 — actual W=4,096 candidates

P-07 modeled an 8-lane `pmul8diag` gadget at W=4,096 with 1,016 pw/row and
row counts 31/16/77/80/83, but never put it in `om-circuit`. Build a real
probe circuit for the strongest feasible W=4,096 direct approach:

- Check actual one-row direct low/high network feasibility at 2,168/2,172 pw
  (the P-07 model's low64 4,033 pw and full 8,128 pw are over row capacity;
  an 8-lane diagonal gadget fits one diagonal per row).
- Implement the actual 8-lane diag constraints/witness (A/B byte-lane partial
  products, Dadda carries, diagonal index handling) and a real probe macro
  expansion; KAT/corrupt/proof smoke; measure actual `s1` rows/rho/proof
  bytes/RSS/T. Do not report P-07's Python row counts as measured.
- If the full 8-lane circuit is too large to finish in the timebox, at minimum
  implement and prove **one** representative direct row (e.g. a single
  diagonal or `mul` row) and report the exact measured constraint/rho cost
  plus what remains; label it partial evidence, not target success.

### Step 4 — all 13 RV64M ops / divider scope

- Multiply family: report per-op direct row count for `mul`, `mulw`, `mulhu`,
  `mulhsu`, `mulh`.
- Divide/remainder (`div/divu/rem/remu/divw/divuw/remw/remuw`): check whether
  a direct wide-row/combinational divider is feasible at W=8,192 under the pw
  budget and interface; if too large, do not fake it — report the capacity/
  constraint blocker and leave the existing ~772-row macro measured as the
  divider baseline.
- Preserve all-13 F-26.3 semantics; do not regress signed/W/zero-divisor
  behavior in any shared code.

### Step 5 — actual proof/workload comparison

For each **actually built** layout/gadget (not model-only), run production
`provable-120`/sha384 on the same workloads and record:
- padded `T`, proof bytes, wall seconds, peak RSS, `om verify` result;
- `s1` rows/cycle and padded rho;
- exact trace row counts per M op (from the VM/trace, not hand counts).

Compare against the existing measured baselines (same profile and same T):
current c7@2,048, c6@2,048, and P-07's layout-only c6@4,096/c5@8,192/c6@8,192.
Include the custom RV64IM C probes (`mul+mulhu`, `mul+divu`) and at least one
text/ALU case; note P-07's test-profile 33,590-B number must not be mixed with
production numbers. Use small-T proofs that fit the host memory budget; label
any unmeasured cell as host-limited.

## Acceptance / deliverables

- `spec/notes/p09-wide-row-m-circuit.md`: exact circuit overview, field/layout
  arithmetic, constraints and witness equations, per-op actual trace rows,
  KAT edge list/results, corrupted-witness rejection evidence, proof T/bytes/
  wall/RSS/rho table with `om verify` OK, relation to current macros, and
  verdict per layout/op: `DIRECT_ROW_FITS`, `MIN_ROWS_ONLY` (+ exact minimum),
  or `BLOCKED` (+ concrete blocker).
- Probe-only code/tests (clearly marked/revertible; no production layout/
  default change) and results JSON if useful.
- Update `tasks/probe/P-09-tasks.md` status and report final one-paragraph
  summary. No production image/spec/field change.
- A Python script/benchmark may be included as supporting model, but **a
  shipped/probe circuit result requires actual `om-circuit` constraints +
  actual proof**, not a count-only script.

## Constraints

- Probe-only: no production `Params::default`/`LOG_CYCLES`/FIELDS/spec/image
  pin changes in the final state; revert temporary layout edits. No `c8`, no
  legacy `mul64`/`divrem64` compatibility path, no metering change.
- Time-box and prioritize: actual W=8,192 `mul`/`mulw` single-row circuit →
  high multiply → W=4,096 diag circuit → divider. If a step is blocked,
  commit/report the exact circuit obstruction and what was built; do not
  replace missing work with model numbers or label a model as proof.
- Respect host memory; no A=26/A=28 proofs; use test-sized A=20/`provable-120`
  smoke unless a smaller safe setup is needed.
