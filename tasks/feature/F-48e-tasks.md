# F-48e — hard `[memory] ram` cap with bounded paging workspace

**Status:** OPEN (owner 2026-12-24): `ram` must mean a real maximum resident-RAM
budget for a run, not just an anonymous-tier counter; scratch paging workspace
must be bounded, slower is acceptable, and refusal happens only when the logical
footprint exceeds total available capacity. **Owner chose Option C: explicit
managed paging / bounded cache + disk I/O in our own code** — not cgroup
dependence (A) and not madvise-as-contract (B); cgroup may remain optional.
**Type:** host memory manager + prover table storage + admission + docs/tests;
no proof/receipt/image/wire change.

## Problem

Current manager: allocations >=1 MiB get anonymous RAM up to `ram`, overflow is
file-backed `MAP_SHARED` scratch. But accessed scratch pages stay in Linux page
cache/RAM, not counted against `ram`; small (<1 MiB) allocations bypass the
manager; the manager does not enforce total RSS. The F-25/F-48 cgroup probes
worked because an external cgroup `MemoryMax` reclaimed page cache. On an
unconstrained 8 GB box, `ram=5g scratch=15g` for the default gc image
(T=8,388,608, ~7.78 GB logical) ran ~1.5 min then exited 137 (OOM/supervisor
kill); a user setting `ram` cannot predict or trust the limit.

## Required semantics (owner)

- `[memory] ram` = hard upper bound on the RAM a run may actually occupy
  (resident managed allocations + scratch paging/cache working set + process
  overhead under a small documented allowance). A run admitted with `ram=X`
  must stay near X and never be OOM-killed for lack of RAM.
- `scratch` = disk capacity for spilled data. Transfer/paging working memory
  must be bounded (fixed size or a fraction of `ram`; e.g. a `paging_workspace`
  allowance derived from `ram`) and must spill/evict rather than grow RAM.
- Admission refuses **only** when logical footprint exceeds `ram + scratch` /
  available disk (or host total capacity), with a clear message. Otherwise the
  run completes (slower is acceptable).
- No proof/receipt/T change; placement stays invisible; `run_memory_limit` is
  still the separate guest semantic limit.

## Work (Option C: explicit managed paging; prototype + benchmark first)

- Measure first: default gc (`T=8,388,608`) and pressure vector with
  `ram=512m/2g/3g`, `scratch=15g`, with and without an external cgroup cap;
  record RSS (`/proc/self/smaps_rollup`/`status`), VmHWM, cgroup peak, exit.
- Candidate mechanism (owner choice C): replace transparent mmap scratch for the
  large prover tables with an explicit paged store over ordinary file I/O
  (fixed-size blocks, bounded buffer cache whose size is the `ram` budget/derived
  paging allowance, pread/pwrite/seek, sequential/block streaming where phases
  allow). Prototype on the largest tables/passes first (trace, dense 2^A RAM/ROM
  witness/twist, component witness/commit/PCS tables; use P-03/P-04 profiles and
  F-40 compacted layouts), benchmark wall/RSS vs the cgroup reference
  (credit-transfer A=24/T=262,144: 41.17 s/2,374 MiB in-memory vs 64.41 s/448 MiB
  cgroup) and prove proof bytes stay identical before migrating all tables.
  cgroup remains optional hardening, not the enforcement mechanism; madvise
  trimming (Option B) is not the contract.
- Add a clear pre-proof admission/refusal rule and `doctor` reporting of
  `ram` as hard budget + paging workspace allowance; document honestly.
- Tests/acceptance:
  - bounded-RSS test (no external cgroup): pressure or default gc with
    `ram=512m scratch=15g` completes (proof verifies) with observed RSS near
    the `ram` budget (+small allowance), no exit 137; proof bytes identical to
    an unconstrained run.
  - logical > ram+scratch/disk refuses cleanly before proving.
  - unit tests for paging/eviction budget + existing hostmem tests green;
    CLI tests, vector runner 102/102, V-05 gate; update spec/notes/TASKS/PLAN.
