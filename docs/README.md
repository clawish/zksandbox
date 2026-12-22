# zksandbox docs — user guides

User-facing documentation only. Developer material lives elsewhere:

- **Contract / technical detail:** [`../spec/`](../spec/) (start with
  [`../spec/zksandbox.md`](../spec/zksandbox.md) and
  [`../spec/language/js.md`](../spec/language/js.md))
- **Developer plan / tasks:** [`../tasks/PLAN.md`](../tasks/PLAN.md) and
  [`../TASKS.md`](../TASKS.md)
- **Implementation:** `compiler/`, `verifier/`, `engine/`, `images/`, `vectors/`

## Guides

- [Overview — what zksandbox is and how a run works](./overview.md)
- [CLI quickstart and command reference](./cli.md) — `zks compile`, `zks prerun`, full-flow `zks run` (`--max-t`), suffixes, bundles, raw escape hatch
- [The provable JavaScript subset](./javascript-subset.md) — what you can write
- [Receipts and verification](./receipts-and-verification.md) — what a receipt means and
  how to check it
- [Versioning policy](./versioning.md) — SemVer release tags, branches, and independent wire/image versions
- [How the proof works — a plain-language primer](./zk-primer.md): trace → columns →
  commitments → opening proof → verification, without formulas

Project overview and quickstart commands are in the root [`README.md`](../README.md).
