# F-49d — single-fault verifier vectors + planted-fault scoring (0.3.x/0.4.x; before F-50)

**Status:** OPEN (owner GO 2026-12-24) — follows F-49's internal hardening;
target 0.3.x/0.4.x, **before F-50** independent audit. **Type:** tests/evidence;
no wire/receipt/circuit/manifest/image/verifier-semantics change (pinned wasm
`3e1f19c3…ebb54a3` stays unchanged).

Source: `memory/research/f49d-single-fault-vectors-proposal.md` (workspace) —
method from Anthropic `crypto-notes` 000011 ch. 14 (`faults.py` / one-fault
vectors).

## Why

F-49b's `engine/crates/zks-verifier/tests/f49_adversarial.rs` is **seeded
mutation/fuzz**: truncate/extend/bit-flip a valid proof, all 256 `log_t`,
garbage, malformed in-memory structs. It proves "never panic + deterministic
reject". It does **not** prove each individual verifier rule is tested — a
mutated input is usually rejected by the first check it hits, so removing a
later check can still pass the suite. (Their result: spec tests caught 11 of 34
hand-broken verifiers; one-fault vectors caught 34/34.)

## Deliverables (slices; one commit each, pushed to origin/develop)

- [ ] **F-49d-a — one-fault vectors** per rule, each input satisfies **every**
      verifier rule except one, so only that rule can reject:
      - `VR-B1` seal: corrupt one late proof component (final PCS/opening
        evaluation) keeping valid structure.
      - `VR-B2` one derived receipt field at a time (`artifact_hash`,
        `input_hash`, `output_hash`, `outbound_requests` digest, `image_id`,
        status), other binding bytes consistent.
      - `VR-B3` unknown `image_id` (valid shape, wrong digest).
      - `VR-B4` receipt `v` ≠ 2, and v=1 historical shape.
      - `VR-B5` non-canonical JSON in `outbound_bytes` / `outbound_requests`
        (duplicate keys, spacing, non-UTF8, wrong order) — one defect each.
      - `VR-B6` supplied output bytes stop matching `output_hash` while receipt
        otherwise valid.
      - `VR-B7` `exit_code` outside status image; non-OK outcome doc with
        disagreeing `status`.
      - `VR-B8` `run_memory_limit` disagrees with region field 6 only.
      - `VR-B9` malformed attested envelope: each length/ordering/truncation
        fault alone.
      - `IO-B1/B2/B3/B4/B5/B6/B7/B8/B10`: one bad field each, other fields valid.
- [ ] **F-49d-b — boundary rows**: `log_t = 6` and `= 40` accept, `5` and `41`
      reject; proof/seal, outbound and region lengths at u16/u32 edges; `T`
      exactly minimum; `max_input_bytes` exact/±1; memory limit = ceiling accept
      / ceiling+1 reject; empty vs 1-byte inputs; max-name profile string.
- [ ] **F-49d-c — planted hand faults**: in a copy of the verifier/receipt
      rules, disable one check at a time (skip VR-B6 compare, skip canonical-JSON
      validation, widen `log_t` bound, …). Run (a) existing tests, (b) F-49b
      seeded suite, (c) new vectors. Expected: seeds catch only early checks;
      vectors catch every planted fault. Record table in a note
      (`spec/notes/f49d-single-fault-vectors.md`).
- [ ] **F-49d-d — automatic mutants**: `cargo-mutants` (or small scripted
      source edits) on `zks-verifier`, `zkvm-receipt`, `zkvm-backend` registry;
      classify each surviving mutant caught / no-op (explain) / real gap; kill
      survivors with vectors or explain. Bounded offline/CI run.
- [ ] **F-49d-e — cross-verifier agreement**: every vector runs through native
      verifier, pinned wasm verifier (`verifier/test-cases.mjs` harness) and
      backend adapter (`zkvm-backend`); all agree on accept/reject and rule id
      (`VR-*`/`IO-*`).
- [ ] **F-49d-f — fixtures**: vectors kept deterministically in `vectors/` or
      `engine/.../tests/f49d_*.rs`, `comment` = the single rule broken; runner +
      V-05 gate updated if new vector class is added.

## Constraints

- No wire/receipt/circuit/layout/manifest/image/verifier-semantics change;
  report spec ambiguities instead of coding around them.
- Pinned wasm verifier bytes unchanged unless a vector exposes a real gap
  (then stop and report; do not silently change semantics).
- Heavy cargo builds/tests run on the 8 GB box or with `cargo test --release
  --offline`, never an unbounded memory run; box slept after.

## Acceptance

Every `VR-B*`/`IO-B*` rule has at least one failing vector where only that rule
can reject; planted-fault table shows vectors catch what seeded fuzz missed;
`cargo-mutants` survivors classified; native/wasm/backend agree on all vectors;
gates green (vector runner 102/102, V-05 10/10); note written; TASKS/PLAN
updated.
