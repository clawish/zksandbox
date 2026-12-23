# F-06b — chained receipts / recursive backend (CLOSED)

**Status:** **CLOSED 2026-12-24** — owner ruling: host memory management solves the long-run memory problem; a chain/recursive mode would change the whole proof/verifier/wire process. Not planned. **Type:** feature.

## Job

Only when the owner opens 0.2.x: design (and if approved implement) chained
receipts / recursive backend for long runs. Until then this brief records the
gates and expected deliverable; do not start implementation from an unrelated
task.

## Read first

- `spec/zksandbox.md` §3.3 (receipts/claim), §4.3 (metering/step boundaries),
  §8 (versioning/rotation)
- `TASKS.md` F-06b, `tasks/PLAN.md` Later / parked
- Prior P-03 report if available (out-of-core may make this unnecessary)

## Deliverables

- [ ] A design/decision brief covering chain shape, block snapshot commitment,
      master tree, receipt/wire amendments, and new verifier rules.
- [ ] Explicit answers to the gates: recursion circuit in the fork; prove-trace
      API; chain-shaped receipt wire format; evidence size (N × ~600 KB).
- [ ] If approved, implementation slices with tests; if not, recorded decision
      and no code changes.

## Constraints

- Not scheduled: do not start implementation without explicit owner approval.
- No silent wire-format changes; any chain receipt change requires a spec
  amendment/ruling and new `VR-*` rules.
- Preserve existing single-run receipt correctness and strict gates.

## Acceptance

Decision brief is complete, gates are explicitly addressed, and owner approval
is recorded before implementation begins.
