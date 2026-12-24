# P-11 — explicit bounded paging/cache probe (Option C for host memory)

**Status:** DONE 2026-12-24 — verdict `GO_WITH_CONDITIONS` for F-48e migration.
Report: [`../../spec/notes/p11-explicit-paging.md`](../../spec/notes/p11-explicit-paging.md);
probe: [`../../probes/p11-explicit-paging/`](../../probes/p11-explicit-paging/).
**Type:** probe / benchmark report only;
no production behaviour change, no proof/receipt/image/wire change.

## Job

Prototype and benchmark an **explicit managed paging/cache** for the prover's
largest tables, replacing reliance on transparent mmap + OS/cgroup page-cache
reclaim. Goal: a user-set `[memory] ram` budget that the prover truly controls
(bounded buffer cache over ordinary file I/O), with acceptable performance and
byte-identical proofs. This is the first step of F-48e (owner chose Option C).

## Why

Current host manager caps only its >=1 MiB anonymous-RAM tier; overflow is
mmap file-backed scratch whose pages live in OS page cache and are only bounded
by an external cgroup `MemoryMax`. A plain user setting `ram` gets no enforced
cap (8 GB box OOM-killed default gc at `ram=5g scratch=15g`; cgroup probes
worked only with external enforcement). Explicit block I/O gives us control and
portability (std file I/O, no OS memory-limit feature).

## Scope (probe, not full migration)

- Pick the largest prover tables/phases from P-03/P-04 profiles and F-40
  compacted layouts: execution trace, dense `2^A` RAM/ROM witness/twist tables,
  component witness/commit/PCS tables (at A=24, T=262,144 and/or T=2^20).
- Implement a **prototype bounded block store** over ordinary files
  (fixed-size blocks, read/write/seek, small LRU/clock cache sized by a `ram`
  budget, sequential prefetch where scans are linear). Use in a probe copy or
  feature-gated path — do not alter production proof path by default.
- Measure on the declared host/box (8 GB box acceptable; record exact host):
  - baseline in-memory (no manager) and current mmap+cgroup reference numbers
    from P-03/F-25/F-44 (`credit-transfer T=262,144`: 41.17 s / 2,374 MiB
    in-memory vs 64.41 s / 448 MiB cgroup; `credit-transfer-batch T=2^20`:
    141.17 s / 2,002 MiB vs 228.13 s / 512 MiB);
  - prototype with bounded cache (e.g. 256 MiB / 448 MiB / 512 MiB) — wall,
    peak RSS (must stay ≤ budget + small fixed overhead), disk bytes read/
    written, proof sha256 and `zks verify` (must be byte-identical to baseline).
- Characterise I/O: sequential vs random access per table/phase, ideal block
  size, cache hit rate, page-cache influence (note pread/pwrite still passes
  through OS page cache; bounded process buffers are what we control).
- Report difficulty/risks and a concrete migration plan + effort estimate for
  all tables; recommend cache fraction formula (fixed vs % of ram).

## Deliverables

- Probe code (under `probes/p11-explicit-paging/` or clearly isolated) — not
  wired into production.
- Report `spec/notes/p11-explicit-paging.md`: measurements table, proof
  identity evidence, access-pattern findings, recommendation, migration plan.
- Brief summary in TASKS/PLAN; no production gate changes required unless
  probe adds a harmless test.

## Constraints

- No proof bytes/receipts/T change; no production default behavior change; do
  not replace hostmem manager yet.
- Heavy runs on the 8 GB box/VPS as appropriate; sleep box after. Avoid OOM:
  bound cache explicitly and monitor RSS.
- Report honestly if a table's access pattern makes explicit paging much slower
  than the cgroup reference (>2× wall) or requires algorithmic chunking.
