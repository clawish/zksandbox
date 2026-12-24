# F-51 — `zks doctor` minimum host-pool warning (before 0.3.0 cut)

**Status:** OPEN (owner ruling 2026-12-24): doctor should **warn**, not fail, when
the configured `[memory] ram + scratch` pool is below the recommended minimum
for the active/default image; future smaller images may need a smaller pool.
**Type:** CLI diagnostic + docs/tests; no protocol/runtime/image change.

## Context

- `zks run`/`prove` already refuse correctly before proving when the pool cannot
  hold the admission footprint estimate (`host memory pool too small before
  proving: image A=24, padded T=65536, estimated footprint ~1.39 GB > pool ...`).
- But `zks doctor --ram 32m --scratch 0` currently prints
  `memory fit: PASS (host memory pool capacity 32.00 MiB is the admission pool; ...)`
  and overall PASS — it checks pool availability only, not requirement fit.
  This misleads users with a pool smaller than any real run needs.

## Required behaviour

- Compute a **recommended minimum pool** for the active/default image profile
  (default `js-v1`, A=24, smallest padded trace bound; use the existing
  `zkvm-receipt::prover_budget` footprint model, ~1.39 GB at T=65,536 — derive,
  do not hardcode a magic number; if profile is unknown, use the default image
  or skip with WARN).
- If `pool_capacity_bytes < recommended_min`: print a **WARN** line, e.g.
  `memory fit: WARN (pool 32.00 MiB is below the recommended minimum ~1.30 GiB
  for image js-v1 (A=24); runs may refuse before proving with 'host memory pool
  too small'; increase [memory] ram/scratch)`
  - This is a **warning, not a failure**: overall `zks doctor` may still exit 0,
    because future smaller images/profiles may legitimately run in smaller pools
    and the hard gate is the pre-proof admission refusal.
- If pool ≥ recommended min: keep `memory fit: PASS` and show the recommended
  minimum alongside the pool capacity.
- Do not change `zks run`/`prove` admission or any proof/receipt/wire/image
  behaviour. Keep scratch=0 pure-RAM, tmpfs FAIL, and other doctor checks as-is.

## Tests

- CLI test: `doctor --ram 32m --scratch 0` → warning text present (recommended
  minimum + "may refuse"), overall result not a hard failure (exit 0 expected);
  `doctor --ram 512m --scratch 1g` → warning present (below ~1.3 GB);
  default/1g+2g → `memory fit: PASS` with recommended min shown.
- Existing doctor tests stay green.

## Acceptance

`zks doctor` reports a derived recommended minimum, warns (non-fatal) when the
pool is below it, passes when above; docs (`docs/cli.md`, F-48 note) mention the
warning; no other behaviour changed; test suite and gates green.
