# V-01 — end-to-end artifact pipeline

**Status:** open. **Type:** verification. **Slices:** V-01a, V-01b, V-01c.

**Authoritative technical detail:** `spec/zksandbox.md` §3.2–§3.5 and §7
(“V-01 — end-to-end artifact pipeline”). If this instruction and the spec
disagree, the spec wins; report the contradiction rather than improvising.

## Goal

Implement and demonstrate one reproducible command that takes a real script +
bound input + seed through the shipping compile/prove path and produces a
receipt accepted by the F-08 verifier and the direct backend verifier.

## Current code gap

`images/js-v1-a20/` builds a real ELF/artifact/region and `om prove` makes a
real seal, but its runtime shim emits only raw program output, while the
backend public output must be the canonical ten-field claim tuple. Existing
receipt tests use the host `Runtime` and a fake seal, so no test yet joins a
real proof to a receipt checked by the shipping verifier.

## Do

- [ ] **V-01a — claim-emitting runtime.** Make the real RV64I runtime path
  used by `images/js-v1-a20/` emit the canonical claim tuple as the backend
  public output, with program output kept separate for `output_hash`. All
  tuple values must be computed in-guest from the bound region/artifact/actual
  run per spec §7; add tests for byte-exact canonical output and field
  sensitivity.
- [ ] **V-01b — live pipeline harness.** Build the full
  script → lower → WASM → RV64I ELF → artifact/region → prove → receipt →
  verify harness using real values only (no copied fixture constants). Verify
  with both `zkvm-backend`/`om verify` and the F-08 `verifier.wasm`; include
  the tampered-output rejection required by spec §7.
- [ ] **V-01c — command, gate, evidence.** Provide one documented command,
  decide/wire CI feasibility, record required evidence in docs, and update
  `TASKS.md` only when acceptance passes.

## Constraints

- Use low-A `images/js-v1-a20/` only (A=20); no A=28.
- Do not hand-build receipt fields, fake seals, or fixture guests.
- One slice per commit; push each slice to `origin/develop`; keep temp dirs
  clean and the run deterministic.
- Stay in V-01 scope; do not start V-02…V-06.
