# F-48e — hard `[memory] ram` cap with bounded paging workspace

**Status:** OPEN (owner 2026-12-24): `ram` must mean a real maximum resident-RAM
budget for a run, not just an anonymous-tier counter; scratch paging workspace
must be bounded/swappable, slower is acceptable, and refusal happens only when
the logical footprint exceeds total available capacity. **Type:** host memory
manager + admission + docs/tests; no proof/receipt/image/wire change.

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

## Work (investigate, then implement the cleanest mechanism)

- Measure first: default gc (`T=8,388,608`) and pressure vector with
  `ram=512m/2g/3g`, `scratch=15g`, with and without an external cgroup cap;
  record RSS (`/proc/self/smaps_rollup`/`status`), VmHWM, cgroup peak, exit.
- Candidate mechanism: manager-enforced RSS cap — monitor resident pages of
  scratch mappings; `madvise(MADV_PAGEOUT)`/`DONTNEED` consumed ranges or run a
  bounded page-cache window; count <1 MiB process RSS via smaps against the
  budget so unmanaged allocations cannot silently exceed `ram`. Alternative:
  explicit bounded read/write buffers instead of unbounded mmap working set.
  Do not rely solely on an external cgroup unless owner accepts that contract.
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
