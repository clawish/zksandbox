# spec/notes/ — non-normative technical notes

Developer/reference material that supports the contract but is **not** the
contract: design notes, decisions (ADRs), measurements, and test evidence.

Normative law lives one level up in [`../zksandbox.md`](../zksandbox.md) and
[`../language/js.md`](../language/js.md). If a note and a spec disagree, the
spec wins.

| Item | What |
|---|---|
| [`adr/`](./adr/) | architecture decision records (pinned parser, bundler, etc.) |
| [`mul64-design.md`](./mul64-design.md) | `mul64`/`divrem64` precompile design note (F-04p) |
| [`oq13-gadget-decode.md`](./oq13-gadget-decode.md) | historical gadget-decode analysis (not current layout) |
| [`runtime-costs.md`](./runtime-costs.md) | startup/cycles-per-step measurements (F-04.4) |
| [`differential.md`](./differential.md) | differential-test report (F-04.3) |
| [`spike-numeric.md`](./spike-numeric.md) | numeric-law spike measurement report (F-00) |
| [`v01-evidence.md`](./v01-evidence.md) | V-01 end-to-end artifact pipeline acceptance evidence (low-A A=20) |

User-facing guides are in [`../../docs/`](../../docs/); task instructions are in
[`../../tasks/`](../../tasks/).
