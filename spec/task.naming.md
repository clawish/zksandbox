# zksandbox — task naming

Normative naming rules for task IDs in `TASKS.md`, `spec/WORK-ORDER.md`,
`docs/*-tasks.md`, and commit/PR messages. This file defines IDs only; the
task content and acceptance live in the work order/spec.

## Standard form

- **One feature sequence: `F-<nn>`.** `F-` is uppercase, `<nn>` is zero-padded
  to at least two digits: `F-00`, `F-08`, `F-09`, `F-10`. Numbers are never
  reused. The next new feature takes the next unused number (`F-16` while
  `F-00`…`F-15` are allocated).
- **A slice is `F-<nn><letter>`**: the lowercase letter follows the digits with
  no separator — `F-08a`, `F-08b`, `F-09a`, `F-09b`, `F-09c`. A slice is part
  of its parent feature and is not a separate feature row. Slices use `a`, `b`,
  `c`… in order; never insert or reuse an earlier letter.
- **No third level of IDs.** Work inside a slice is a checklist/paragraph in
  that slice's `tasks/<type>/F-<nn>-tasks.md` section, not a new ID.
- **One prefix family.** Do not introduce a parallel task prefix (`V-`, `T-`,
  `P-`, etc.) for new work. Feature tasks use `F-`. Existing legacy forms
  already written in the repo (`F-VS`, `F-RT`, `F-04.1`…, `F-04p`, `F-06b`,
  `F-05c`, `P-1`) remain historical/active identifiers as written; they are not
  templates for new IDs.
- **Rule IDs are not task IDs.** `JS-B1…`, `IO-B1…`, `VR-B1…`, `R-08`, etc.
  are specification rule/vector IDs. Never use them to track work.

## Where IDs go

- `spec/WORK-ORDER.md` — canonical feature table; every new `F-<nn>` gets a
  row there.
- `TASKS.md` — ordered tickable view; exact same ID as the work-order row.
  Status markers: `[ ]` open, `[~]` in progress, `[x]` done (done requires the
  pushed commit and evidence, not just a local change).
- `tasks/<type>/F-<nn>-tasks.md` — detailed slices/acceptance for a split
  feature; `<type>` is `feature` or `verify` (or a new category documented in
  `tasks/README.md`): e.g. `tasks/verify/F-09-tasks.md` for `F-09` +
  `F-09a`…`F-09c`. Developer task briefs live in `tasks/`, never in `docs/`
  (which is the user guide).
- `spec/zksandbox.md` — normative acceptance may name the `F-<nn>` it governs.

## Legacy V-map (retired)

The December 19 verification-hardening work briefly used a parallel `V-`
series. It is retired; active references use the `F-` IDs below:

| Legacy | Standard |
|---|---|
| `V-1` | `F-09` (slices `V-1a/b/c` → `F-09a/b/c`) |
| `V-2` | `F-11` |
| `V-3` | `F-12` |
| `V-4` | `F-13` |
| `V-5` | `F-14` |
| `V-6` | `F-15` (done) |

`F-10` remains Q10 out-of-core proving. Historical rows in `spec/zksandbox.md`
may still show the pre-rename `V-` IDs; new rows and task references use `F-`.
