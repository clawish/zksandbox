# P-03 — out-of-core proving feasibility (probe in progress)

Report-only probe (`tasks/probe/P-03-tasks.md`). Status: **in progress** — phase
profile captured; spilling experiments pending.

## Phase profile (OM_TRACE=1) — A=20 image, T=2^20

Command: `OM_TRACE=1 om prove --vk <v01 vk> --elf <v01 runtime.elf> --input <v01 region> --out /tmp/p.bin --max-cycles 1048576`
(V-01 fixture; host VPS, slow but usable). Verifier: `om verify` path unchanged.

| Phase | elapsed (s) | RSS peak (MiB) | heap peak (MiB) |
|---|---|---|---|
| execute | 1.2 | 444 | 407 |
| witness | 140.3 | 701 | 663 |
| component witnesses | 140.8 | 777 | 739 |
| build G | 141.0 | 777 | 619 |
| commit | 145.3 | 1,172 | 1,211 |
| spartan + register/ram twist + routers + shout + mosaic | 180–187 | 1,172 | (≤ 861 each) |
| **pcs open** | 191.9 | **1,818** | 1,610 |
| final process peak | 192 | **1,818** (~1.78 GiB) | |

So the resident-memory profile is dominated by three things:
1. **pcs open** — adds ~+646 MiB over the plateau (1818 vs 1172);
2. **commit** — takes 777 → 1,172 MiB (+395 MiB);
3. **witness** — builds ~660 MiB live heap early (140 s in this slow run).
`execute` is comparatively small (444 MiB).

For the production A=24 / T=2^22 image (F-12c), total peak is 6,954 MiB — the same
phase shape scaled by T (4×) and dense A (16× vs A=20), consistent with dense
witness dominating the fixed part.

## What this means for out-of-core (prover scratch)

The candidates for disk-backed storage are already phase-local:
- `commit` output/table materialisation (~+395 MiB) — written once, read later;
- `pcs open` tables (~+646 MiB) — the largest single transient, derived from the
  committed data;
- `witness` rows (~663 MiB) — needed again by later phases (FS openings).

A viable P-03 design must stream at least pcs-open and commit through an explicit
file-backed store (`prover scratch`, `spec/TERMS.md`), with bounded working set;
witness rows need either scratch read-back or deterministic re-execution.

## Open items

- Spilling experiment: replace the `commit`/`pcs open` tables with file-backed
  storage (mmap or explicit write/read) and measure peak RSS + wall.
- Measure the A-dependent dense term vs T-term inside `witness` at A=24 (P-05).
- Verdict against the 5× RSS / 2× wall rule; decide whether chunked proving
  (F-06b) is needed.
