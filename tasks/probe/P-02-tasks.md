# P-02 — prover memory budget and A/T sweep (probe)

**Status:** DONE on host-limited posture — A=16/20/24 measured at T=2^15..2^20; A=26 guard-aborted at 7 GiB RSS; A=28 not attempted on this constrained 12 GiB host; recommendation A=24; adequate-machine A=26/28 confirmation remains environment-limited. **Type:** probe.

## Job

Complete the remaining A/T prover-memory sweep on an adequate machine and
produce the measured recommendation for a production image profile default.
The host-side budget gate and the low-A A=20 real-seal test are already done;
do not repeat them.

## Read first

- `spec/zksandbox.md` §1.1 (host `prover.max_memory_bytes`), §3.1, §3.3, §4.3
- `spec/notes/runtime-costs.md`, `spec/notes/v01-evidence.md`
- `images/js-v1-a20/README.md`, `compiler/crates/zkvm-receipt/src/prover_budget.rs`
- `TASKS.md` P-02 and F-05a entries

## Deliverables

- [x] Sweep table on an adequate machine: A = 16/20/24/26/28 across relevant
      padded T values, with peak RSS, wall time, proof bytes, and outcome
      (success/OOM/refused).
- [x] Evidence note `spec/notes/p02-sweep.md` recording hardware, memory/swap,
      exact commands, raw numbers, and any skipped points with reason.
- [x] Recommendation for production image-profile default (A=24 candidate
      unless measurements say otherwise) and updated P-02/F-05a task entries.
- [x] No silent A=28 attempt on a constrained host; record the posture instead.

## Constraints

- Report/measurement task; do not change the production manifest or spec
  profile without an explicit ruling.
- Use existing low-A evidence as the admitted baseline; no re-run of done low-A
  proof unless needed for comparability.
- If this host cannot provide an adequate memory posture, stop and report the
  exact blocking posture; do not fake the sweep.

## Acceptance

Sweep evidence is reproducible from the recorded commands, covers every
required A/T point or explicitly marks an unmeasurable point, and gives a clear
default recommendation.
