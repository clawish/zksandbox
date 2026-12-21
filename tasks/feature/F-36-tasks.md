# F-36 — private mode: zero-knowledge masking + hiding input/output statement

**Status:** PARKED — future roadmap (owner 2026-12-22). Feasible, deliberately delayed;
not scheduled, no work started. **Type:** proof-system privacy feature (ZK masking +
private statement/receipt); v2/v3-class protocol arc.

**Owner decision (2026-12-22):** the `zksandbox` name stays (`zk` = zkVM/validity-proof
category); a genuine private mode is desirable for some use cases but can wait. Record
as a future task/roadmap item.

## What "private mode" means

Same interpreter/runtime/framework, different **input mode** and proof layer: the prover
supplies a secret input (witness); the verifier sees the program/image/statement and the
result (e.g. pass/fail bool, or a chosen public output), but learns nothing about the
secret input beyond the statement.

Two shapes to define:
- **private input → public output** (first/simplest): output bytes stay public, input hidden.
- **private input → private (committed) output**: receipt carries a hiding commitment to
  the output; selective opening later.

## Required work (not started)

1. **Engine: zero-knowledge masking.** Implement witness hiding: mask the Spartan proof and
   the PCS (Ligerito / ring switching) openings; hiding commitments; random blinding.
   New proof format version, new vk/verifier pin, randomized proofs (seal no longer
   byte-reproducible; execution result stays deterministic). Prover cost/memory grows —
   re-measure and revisit the `zks run` 5 GiB preflight.
2. **Statement / receipt.** Replace the plain `input_hash`/`output_hash` with hiding
   commitments (salted/blinded) where hidden; define the public relation ("output matches
   the committed computation on the committed input"); new receipt version + verifier
   rules; pinned as a separate image/profile (`backend`/engine identity) so today's
   public mode and historical receipts stay unchanged.
3. **CLI.** Private-input option (secret input as witness), no input/output echo by
   default in private mode, fresh randomness per run, explicit output-visibility choice.
4. **Security spec + audit.** Update `engine/docs/spec/13-security.md` §13.8 ("Not
   zero-knowledge" → masking design and proof), security analysis, audit gate, new
   vectors/fixtures/evidence.
5. **Feasibility spike first (report-only).** Read `engine/` Spartan + Ligerito / Mosaic /
   Twist-Shout code; list exactly which commitments/openings leak; minimal masking design;
   proof-size/prover-cost delta; go/no-go. Literature starting points: Ligero (CCS 2017)
   ZK masking rows, Aurora (EUROCRYPT 2019), Libra (CRYPTO 2019), Virgo, Spartan
   (ePrint 2019/550), Magnetar (ePrint 2026/2423; paper itself has no private mode),
   zkDTVM (witness hiding planned, not implemented). See `engine/papers/README.md`.

## Non-goals / boundaries

- Not hiding the input from the prover/host running the computation (that needs TEEs/MPC).
- No rename of `zksandbox`; no change to the language subset/interpreter semantics;
  input/output visibility is a statement choice, not automatic.
- No public claim of "zero-knowledge" until masking is implemented, audited, and defaulted
  only in its own image/profile.

## Constraints

- No protocol/wire/image-id/`backend.id`/receipt change to the existing public mode.
- All work behind a new proof/image version; old receipts verify under historical pins.
