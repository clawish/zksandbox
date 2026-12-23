# F-50 — independent backend audit (external; ON HOLD)

**Status:** ON HOLD / future — owner 2026-12-24: the independent audit is a
separate task later, outside F-49's internal hardening. **Type:** external audit
/ assurance milestone.

## Job

Obtain an independent third-party audit (or spec-equivalent public validation)
of the vendored backend fork: circuit/constraint soundness, verifier correctness,
protocol/prover implementation, key/field/hash profile, and the image build
provenance. Target scope follows the F-49 hardening report + `engine/PROVENANCE.md`.

## Read first

- `spec/zksandbox.md` §8 (backend admission/rotation), §9 OQ 5
- `engine/PROVENANCE.md`, `spec/notes/f49-backend-hardening.md` (when done)

## Deliverables

- [ ] Scope + threat model + evidence package handed to an independent auditor.
- [ ] Findings triaged, fixes landed/re-reviewed, public report attached.
- [ ] OQ 5 closed only after the audit/validation milestone is met.

## Constraints

- Do not claim or imply an audit before it is actually complete; internal F-49
  evidence is not an audit.
- No reliance on undocumented or self-attested security properties.

## Acceptance

Independent report + remediation evidence recorded; spec/README security status
updated; OQ 5 closed.
