# P-04 evidence — hello-world memory cost and optimization levers

Report-only probe (`tasks/probe/P-04-tasks.md`). Measurements on the production
A=24 image (`images/js-v1/`, hello) and a two-call outbound script, `om run`
(execute + trace, no proof). Hosts: VPS (exec latency) and the 8 GB Simular box
(`main`, 7,922 MiB, 4 cores); RSS from `/usr/bin/time -v` (max child).

## 1. Measured: `om run` RSS vs executed cycles

Hello image (runtime init SHA-384 over the 61,144 B ELF + hello):

| `max_cycles` | result | peak RSS |
|---|---|---|
| 4,194,304 | OK (program ends) | **1.59 GiB** (1,665,996 KiB) |
| 6,000,000 | OK | 1.59 GiB (1,665,868 KiB) |

Outbound script (`__call("outbound.request", [{b:2,a:1}]); __call("output.write", ["ok"])`):

| `max_cycles` | result | peak RSS |
|---|---|---|
| 4,194,304 | `max_cycles exceeded` | 1.68 GiB (1,677,872 KiB) |
| 6,000,000 | exceeded | 2.37 GiB (2,369,072 KiB) |
| 8,000,000 | exceeded | 3.14 GiB (3,134,772 KiB) |
| 9,000,000 | exceeded | 3.52 GiB (3,517,360 KiB) |
| 10,000,000 | exceeded | 3.90 GiB (3,900,240 KiB) |
| **11,000,000** | **OK** | **6.49 GiB (6,492,596 KiB)** |
| 12,000,000 | OK | 6.49 GiB (6,491,956 KiB) |
| 20,000,000 | OK | 6.49 GiB (6,491,952 KiB) |

Findings:

1. **Memory follows actual executed cycles, not the `max_cycles` bound.**
   Hello at 4.19M and 6M is identical; outbound at 12M and 20M is identical (6.49 GiB).
2. **Hello's floor is ~1.59 GiB and is almost all startup**: the runtime init
   executes ≈3.82M RV64I cycles (dominated by SHA-384 over the 61 KB ELF), then
   the hello script adds ~40 steps.
3. **The two-call outbound script needs ≈10.5M cycles** (fails at 10M, passes at
   11M) — about **2.6× hello** — for a script with two calls and a 12-byte JSON
   argument. This is the single largest anomaly found.
4. **F-12b suite peak = 6.49 GiB** (6,491,992 KiB measured with time -v on the
   box) is the outbound case's actual execution, not the 20M setting.
5. **A jump of ~2.6 GiB happens between the 10M failure (3.90 GiB) and the 11M
   success (6.49 GiB)** — something allocates heavily near completion/success
   (candidate: runtime outbound digest / JSON path or backend finalization).
   Not isolated yet.
6. `max_cycles` does not preallocate proportionally; the earlier local kills at
   20M were simply the outbound script executing ~10-11M cycles (6.5 GiB) under
   a ~2.2 GiB exec sandbox cap.

## 2. Dense vs trace split (partial, from P-02 and scaling)

Direct isolation in `om run` was not possible (changing A requires a rebuilt
ELF/layout: A<24 rejects "data segment outside RAM", A=25 changes the §3.5
region addresses). From the P-02 sweep (prove path, same backend layout):

- A=24 vs A=20 at T=2^18: **2,335.1 MiB vs 654.3 MiB → ≈1.68 GiB A-dependent
  dense RAM/ROM witness** (fixed at A=24 regardless of script).
- Trace/witness scales with T (≈1.6–1.85 KiB/padded cycle on the prove path);
  hello's ≈3.8M startup cycles put T=2^22 (padded) for any useful script.
- F-12c real proof at T=2^22: 6,954.1 MiB peak (superset of the om-run memory:
  adds commitment/opening structures).

So for hello's 1.59 GiB in `om run`: the A=24 dense term is the likely dominant
fixed part (~1.5 GiB scale), while trace rows at ~3.8M cycles account for the
rest (≈400 KiB/M-cycle slope observed in the outbound curve). Exact split for
`om run` is still to be measured (blocked on instrumentation or an A-variant ELF).

## 3. Why the outbound script costs 10.5M cycles

Not yet attributed. Candidates (to isolate by ablation on a copy of the script):
the runtime's canonical JSON serialization of the argument + `outbound_requests`
SHA-384 digest, the runtime slot dispatch path, or the backend's execution of
those shared runtime routines. A script with only `output.write` vs only
`outbound.request` will split it. If the JSON/hash path is responsible, that is
an easy 5–6M-cycle (→~4 GiB) saving for every real program that touches slots.

## 4. Ranked levers

1. **Fix the outbound/JSON runtime path.** Two calls costing >10M cycles is
   implausible for the semantic work; expected saving several million cycles and
   (at ~400 KiB/M-cycle) multiple GiB of execution RSS and a smaller padded T for
   proving. Needs cycle attribution first.
2. **Cut startup cycles (currently ~3.82M, i.e. nearly all of hello's T).**
   Optimize SHA-384 (speed), shrink the 61 KB runtime ELF / hash work, or avoid
   paying a full-ELF hash in the hot path if the spec allows an alternative
   commitment (design change; spec-ruled). Each ~1M cycles ≈ 0.4+ GiB execution
   RSS and ~0.25·2^x padding.
3. **A=24 dense witness (~1.68 GiB+ fixed).** P-03 out-of-core/prover scratch,
   chunking the 2^A table (address blocks with chained consistency), or a
   packed low-A layout for small images. This is the "hello has a GB floor"
   cause on both `om run` and prove paths.
4. **Isolate the 3.9→6.5 GiB jump at completion.** May be a single oversized
   allocation (outbound digest / trace finalize); potentially a quick win.
5. Test tooling: not a memory lever (`max_cycles` does not allocate); keep
   bounds tight (e.g. 12M for outbound) only for clarity/time.

## 5. Environment notes

- Box build of the pinned hello manifest did not reproduce byte-identically
  because the box carries clang-18 (symlinked as `clang-20`) vs the VPS clang-20;
  same source, different ELF. Cross-toolchain reproduction belongs to F-05b;
  for probes use `ZKVM_SCRIPT` temp images (write manifest per-out).
- The box was woken for these measurements and slept afterwards.

## Open items for a follow-up

- Cycle attribution for the outbound script (output.write-only vs
  outbound.request-only vs arg-size sweep).
- Exact `om run` dense-vs-trace split (instrument allocation phases or an
  A-variant ELF).
- Identify the allocation behind the 3.9→6.5 GiB completion jump.

## Addendum (attribution, 22:3x)

Ablation on the box (A=24, hello runtime, `om run`):
- `output.write("ok")` only: passes at 4,194,304, 1.67 GiB (same as hello).
- `outbound.request({"a":1})` + `output.write`: fails at 6M, passes at 11M, 3.28 GiB (at 11M).
- `outbound.request({"b":2,"a":1})` + `output.write`: fails at 10M, passes at 11M, 6.49 GiB.

Cause: for an `outbound.request` argument the lowering inlines `compileJsonStringify`,
and for every numeric field it calls the full exact `compileNumberToString`
(annex A.3 shortest-roundtrip). Two small numbers push the run from ~4.2M to
>10.5M cycles; memory follows executed cycles. A fast path for integer-valued
numbers in canonical JSON (and/or emitting canonical JSON for a constant record
literal directly) should collapse this to near hello cost. Follow-up: F-20.

## Addendum 2 — where hello's 4.19M cycles go

Hello's only script work is ~40 steps; the ~3.82M cycles are runtime startup,
dominated by the guest SHA-384 commitments (`images/js-v1/runtime_shim.c`):
61,144 B / 128 B = **478 blocks**, scalar C SHA-384 compiled `-Os` on RV64I
(no rotate instruction, 80-word schedule on stack) ≈ **~8k instructions/block**
→ ≈ 3.8M cycles. Levers: optimised SHA-384 (unroll + 16-word rolling schedule +
shift/or rotates → ~8–10×), smaller ELF, a SHA-384/512 compress precompile, or a
spec-ruled change to how the artifact is bound. Follow-up: F-21. Reducing startup
also lowers padded T (T=2^22 → 2^20 when startup drops under ~1M), cutting proof
cost from ~6.95 GiB / 294 s to ~2.85 GiB / 66 s.

## Correction from P-05

The guess above that "A=24 dense is the likely dominant part of hello's 1.59 GiB"
was wrong for `om run`: the dense RAM/ROM witness is built only in the prove
path's witness phase. `om run` memory is the trace vector (`Vec<TraceRecord>`,
~420–440 B/executed cycle). See `spec/notes/p05-dense-vs-trace.md`.


## Addendum 3 — F-21 outcome (optimized SHA-384 + ELF size)

The F-20 production image baseline was ELF 28,640 B / artifact 29,049 B
(230 SHA blocks), hello `om run` threshold **1,835,420 cycles** (~7,980
cycles/block avg), padded T=2^21, F-22 proof 3.60 GiB / 105.9 s. F-21 replaced
the scalar C SHA-384 block with RV64I assembly (16-word register rolling
schedule, 80 rounds in five 16-round macro blocks, shift/or rotates) and then
shrank the ELF with Rust fat-LTO/`opt-level=z`/`codegen-units=1`, clang `-Oz`
and lld `--icf=all`: ELF **24,168 B**, artifact **24,577 B** (196 SHA blocks),
hello threshold **1,279,220 cycles** (~6,527 avg; marginal 6,198 cycles per
128-byte artifact block measured by padding), a **1.435×** overall drop.
Threshold is still above 2^20, so padded T remains 2^21; a fresh A=24 seal for
the F-21 image (`7d551e91…a1a8`) verified at 3.60 GiB / 95.3 s. Pure RV64I
software cannot reach the 5× target (SHA-512 compression instruction floor
~3.8–4.4k instructions/block without a rotate instruction); F-21c recommends a
spec-ruled Tier-2 SHA-384/512 compress precompile on a 2.0.x image as the
realistic route to ≥5× and T=2^19/2^20. Full evidence:
[`f21-runtime-startup.md`](./f21-runtime-startup.md).


## Addendum 4 — F-23 outcome (minimal attested output)

The 2026-12-20 ruling (§3.3.1) moved module commitments out of the guest
entirely: the runtime emits only `u64be(steps_used) || u64be(outbound_len) ||
outbound_bytes || result_bytes`, and the host/verifier derive all SHA-384
commitments/claim fields natively. On the refreshed A=24 image
(`e0d715b5…f0c4`), hello needs **39,171 cycles** (fail 39,170) and ~79 MiB
`om run` RSS; the two-call outbound script needs **78,246 cycles** (fail
78,245) and ~105 MiB RSS. Padded hello proof T=65,536 (2^16), proof 385,774 B,
2.11 GiB, 12.7 s. See [`f23-minimal-attested-output.md`](./f23-minimal-attested-output.md).
