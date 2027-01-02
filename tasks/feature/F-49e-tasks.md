# F-49e — `spec/SOUNDNESS.md` claims/status register (0.3.x/0.4.x; before F-50)

**Status:** DONE 2027-01-02 (owner GO 2026-12-24) — follows F-49; feeds F-50. **Type:**
docs/evidence; no code/wire change. Evidence [`spec/SOUNDNESS.md`](../../spec/SOUNDNESS.md).

Source: `memory/research/f49d-single-fault-vectors-proposal.md` (workspace);
modelled on Anthropic `crypto-notes` 000011/SOUNDNESS.md.

## Why

F-49 says "internally hardened, NOT independently audited" in prose. A single
register makes that precise and gives F-50 a checklist: every security claim
with a status word, what it rests on, and the fixture/test that backs it.

## Deliverables

- [x] `spec/SOUNDNESS.md` (or `docs/claims.md`; pick one and link from
      `README.md` + `spec/zksandbox.md` security section):
      a terms table defined **before** any claim: `tested` (a named test/vector
      fails if broken), `measured` (a recorded run, host + command),
      `assumed` (cryptographic/hardware assumption named), `trusted` (outside
      the verified boundary — e.g. host, wasm, auditor), plus `open`.
- [x] Claim table: claim | status | rests on | fixture/test (path or evidence
      file) — cover at minimum:
      - seal soundness / verifier rejects tampered proof (`VR-B1`), receipt
        binding (`VR-B2`), image binding (`VR-B3`), version (`VR-B4`), canonical
        encodings (`VR-B5`), output hash (`VR-B6`), status (`VR-B7`), memory
        limit (`VR-B8`), envelope (`VR-B9`), input bounds (`IO-B*`)
      - determinism law: build reproducibility (F-45), verifier wasm pin, image
        pin, receipt derivation
      - host memory manager: proofs byte-identical across RAM/scratch budgets
        (measured; F-25/F-40/F-44/F-48), pool accounting is host-side assumption
      - PQC/PCS profile assumptions (`sha384`, `provable-120`, Ligerito) —
        named assumptions, not "tested"
      - "internally hardened, not independently audited" as an explicit
        `assumed`/`open` row until F-50 completes.
- [x] Every row links to evidence that exists (vector path, note, commit hash);
      no empty `tested` claims; if a claim has no fixture yet, mark `open` and
      point at F-49d.
- [x] Update `spec/zksandbox.md` §9 OQ 5 wording to reference the register;
      TASKS/PLAN link the document.

## Constraints

- Do not upgrade a status word without a named fixture/test or recorded run
  (F-49d supplies vectors for `tested` rows; F-50 will revisit).
- No wire/code/semantics change.

## Acceptance

`SOUNDNESS.md` committed with terms table + claim rows, every claim backed by a
path/evidence or marked `open`; README/spec links; no claim contradicts "not an
audit".
