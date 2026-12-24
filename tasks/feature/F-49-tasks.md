# F-49 — backend fork internal hardening (0.3.x / before WASM; audit excluded)

**Status:** **DONE 2026-12-24** — internally hardened, NOT independently audited (OQ 5 open
pending F-50); follow-ons F-49d (single-fault vectors) + F-49e (`SOUNDNESS.md`) queued.
Originally queued after 0.3.0 (F-47 + F-16), before the WASM source image
(owner 2026-12-24). **Type:** security/robustness review + tests; no wire/receipt/
circuit/image change intended. Independent audit is explicitly out of scope (F-50).

## Job

Harden the vendored backend fork (`engine/`: prover, verifier, circuit/protocol
crates) internally: find and fix robustness/soundness risks, add adversarial and
fuzz coverage, audit dependencies/unsafe/panic paths, and write the audit-ready
threat model + evidence. This does **not** replace the independent audit gate
(OQ 5); it reduces risk and prepares the evidence for it.

## Read first

- `spec/zksandbox.md` §3.1–§3.7, §4, §8 (backend admission), §9 OQ 5
- `engine/PROVENANCE.md`; `spec/notes/v05-evidence.md`; `spec/notes/f33-*.md`
- `verifier/` (wasm/host verifier, fuzz/tamper tests); `engine/crates/` (zks-verifier,
  zks-prover, zks-circuit, zks-protocol, zks-pcs, zks-format, zks-sdk, zks CLI)
- `tasks/feature/F-50-tasks.md` (independent audit — out of scope here)

## Deliverables (slices; one commit each, pushed to origin/develop)

- [x] **F-49a — inventory + threat model** (`spec/notes/f49-backend-hardening.md`):
      map every trusted/verifier component to spec clauses; list `unsafe` blocks,
      `unwrap`/`expect`/panic/abort/overflow sites, allocation/deserialization
      parsers, dependencies + licenses; trust boundaries and attacker-controlled
      inputs (proof, vk, instance, artifact, bundle, image manifest). Report
      findings + priorities before code changes.
- [x] **F-49b — adversarial/fuzz tests.** Add/extend verifier and prover input
      mutation tests: truncated/oversized/bit-flipped proofs, malformed vk/
      instance/artifact/bundle/manifest, wrong lengths/types, boundary field
      values; deterministic reject with the correct `VR-*`/`IO-*` rule ID where
      specified; cross-verifier differential (native host/wasm/backend) on
      valid+synthetic rejects; panic-free/exit-code guarantees; property-based
      or seeded fuzz loop runnable offline and in CI (bounded corpus/runtime).
      No weakening of existing strict rejects.
- [x] **F-49c — fixes + evidence.** Fix the concrete findings (panic->error, bounds
      checks, missing validation, unsafe/overflow), keeping proofs/wire/images
      unchanged; if a finding requires a spec rule change, stop and report it
      rather than changing the contract. Add `cargo deny`/dependency/license
      check (or documented equivalent) and SBOM/provenance notes; security
      review checklist + hardening evidence in the note; run full gates
      (cargo suites, vector runner 102/102, V-05 release gate, F-08 verifier
      build unchanged) and update TASKS/PLAN/OQ 5 wording.

## Constraints

- **No independent audit claim**: docs/notes must say "internally hardened, not
  independently audited"; OQ 5 stays open for F-50/external audit.
- No wire/receipt/circuit/layout/manifest/image/verifier-semantics change; no
  weakening tests; report spec ambiguities instead of silently coding around.
- Do not touch WASM image work here (F-41 starts after this task).
- Fuzz/CI runs bounded; heavy builds on the 8 GB box/VPS; sleep box after.

## Acceptance

Hardening report with component/spec map and findings; adversarial/fuzz tests
committed and passing offline; all actionable findings fixed or explicitly
recorded with risk/decision; dependency/unsafe/panic review done; full gates
green with pinned verifier wasm unchanged; OQ 5 correctly still marked open
pending external audit (F-50).
