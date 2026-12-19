# V-01 — end-to-end artifact pipeline

**Status:** open. **Type:** verify. **Slices:** V-01a, V-01b, V-01c.

## Job

Build and demonstrate one reproducible end-to-end path that takes a real
script + bound input + seed through the shipping compile/prove pipeline and
produces a canonical receipt accepted by both verifiers.

## Read first

- `spec/zksandbox.md` §3.2–§3.5 — artifact, receipt/claim tuple, hashing, bound region
- `spec/zksandbox.md` §7 **V-01** — authoritative acceptance for this task
- `tasks/README.md` and `spec/task.naming.md` — task conventions

## Deliverables

- [ ] **V-01a** — claim-emitting runtime in the real RV64I path (`images/js-v1-a20/`) with tests.
- [ ] **V-01b** — live pipeline harness producing a real proof + canonical receipt, verified by both verifiers, including the required tamper rejection.
- [ ] **V-01c** — one documented command, CI decision/wiring, evidence record, and updated `TASKS.md`.
- [ ] One commit per slice, each pushed to `origin/develop`.

## Do

- [ ] **V-01a — claim-emitting runtime.** Make the real runtime emit the
  canonical claim tuple as the backend public output; keep program output
  separate. Add tests for byte-exact tuple output and field sensitivity.
- [ ] **V-01b — live pipeline harness.** Implement the full
  script → lower → WASM → RV64I ELF → artifact/region → prove → receipt →
  verify harness with real values only; verify via `zkvm-backend`/`om verify`
  and F-08 `verifier.wasm`; include the spec-required negative case.
- [ ] **V-01c — command, gate, evidence.** Document one deterministic command,
  decide/wire CI feasibility, record required evidence in docs, update
  `TASKS.md` only when acceptance passes.

## Constraints

- Use low-A `images/js-v1-a20/` only (A=20); no A=28.
- No hand-built receipt fields, fake seals, or fixture guests.
- Clean temp dirs; deterministic results; stay within V-01 (do not start
  V-02…V-06).
- If spec and implementation disagree, report the contradiction rather than
  improvising.
