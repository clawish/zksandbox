# F-49d — single-fault verifier vectors + planted-fault scoring (0.3.x/0.4.x; before F-50)

**Status:** DONE (implementation + evidence; base `origin/develop 0869c6e`,
branch `work/f49d-single-fault`, PR to `develop`). **Type:** tests/evidence;
no wire/receipt/circuit/manifest/image/verifier-semantics change (pinned wasm
`3e1f19c3…ebb54a3` stays unchanged).

Source: `memory/research/f49d-single-fault-vectors-proposal.md` (workspace) —
method from Anthropic `crypto-notes` 000011 ch. 14 (`faults.py` / one-fault
vectors). Evidence: `spec/notes/f49d-single-fault-vectors.md`.

## Why

F-49b's `engine/crates/zks-verifier/tests/f49_adversarial.rs` is **seeded
mutation/fuzz**: truncate/extend/bit-flip a valid proof, all 256 `log_t`,
garbage, malformed in-memory structs. It proves "never panic + deterministic
reject". It does **not** prove each individual verifier rule is tested — a
mutated input is usually rejected by the first check it hits, so removing a
later check can still pass the suite. (Their result: spec tests caught 11 of 34
hand-broken verifiers; one-fault vectors caught 34/34.)

## Deliverables (slices; one commit each, pushed to origin/develop)

- [x] **F-49d-a — one-fault vectors** per rule, each input satisfies **every**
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
      - `IO-B9` retired in spec changelog 2026-12-18(e) when the memory-width
        manifest field was dropped; not fabricated, reported explicitly.
- [x] **F-49d-b — boundary rows**: `log_t = 6` real `T=64` accept and `= 40`
      range predicate accept, `5` and `41` reject; canonical outbound lengths
      2/4/255/256/1024 B and seal length >65535 B (u16/u32 edges); `T` exactly
      minimum; `max_input_bytes` exact/±1 and empty/1-byte input; memory limit
      ceiling accept / ceiling+1 and 0 reject; max-name (256-char) profile;
      `max_script_bytes` exact/+1; memory64/memory32 limits flag.
- [x] **F-49d-c — planted hand faults**: 14 one-check hand-broken
      verifier/receipt builds scored against existing F-08 matrix, F-49b-style
      seeded mutations and new vectors; 7/7 non-duplicate faults caught by
      F-49d, 7/14 provable no-op duplicates (defense in depth). Table recorded
      in `spec/notes/f49d-single-fault-vectors.md` §5.
- [x] **F-49d-d — automatic mutants**: `cargo-mutants` unavailable offline;
      10 bounded scripted source edits over `zkvm-receipt`, `zkvm-backend`
      and `zkvm-wasm` classified caught / no-op / surviving defense-in-depth;
      survivors explained (and `vr-b9-length-overrun-1` added to kill the
      +1 length-bound mutant). Note §6.
- [x] **F-49d-e — cross-verifier agreement**: every verify-seal vector runs
      through native verifier, pinned wasm verifier and backend adapter (41/41);
      every boundary vector runs through its enforcing production component
      (30/30); results recorded in Note §3–4.
- [x] **F-49d-f — fixtures**: deterministic `verifier/fixtures/f49d/corpus.json`
      with SHA-256-addressed base64 blobs, two checked-in real-seal fixture
      images (main A=11 T=256, min_t A=9 T=64), generator
      `verifier/fixtures/gen_f49d.py`, runner
      `compiler/tools/f49d-vector-matrix.mjs`, boundary evaluator
      `compiler/crates/zkvm-backend/examples/f49d_boundary.rs`, planted
      evaluator `compiler/tools/f49d-planted-eval.mjs`.

## Constraints

- No wire/receipt/circuit/layout/manifest/image/verifier-semantics change;
  report spec ambiguities instead of coding around them.
- Pinned wasm verifier bytes unchanged (`3e1f19c3…ebb54a3`).
- Heavy cargo builds/tests run with `cargo build/test --release --offline`, never
  an unbounded memory run; box slept after.

## Acceptance

Every active `VR-B*`/`IO-B*` rule has at least one failing vector where only
that rule can reject (`IO-B9` retired per spec); planted-fault table shows
vectors catch what seeded fuzz missed; scripted mutants classified;
native/wasm/backend agree on all vectors; gates green (vector runner 102/102,
V-05 11/11); note written; TASKS/PLAN updated.
