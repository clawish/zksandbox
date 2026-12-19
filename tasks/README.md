# tasks/ — developer task instructions

Short, actionable briefs for developers/agents. **Tasks are instructions;
technical detail and normative requirements live in `spec/`.** User-facing
documentation lives in `docs/` — do not mix the directories.

## Structure

```
tasks/
  README.md          this file — folders, IDs, how to add a type
  feature/           F-<nn> feature / implementation briefs
  verify/            V-<nn> verify / test / acceptance briefs
  probe/           P-<nn> probe / feasibility-check briefs
  <new-type>/        only for a genuinely new task type, documented here first
```

| Folder | Task type | Briefs |
|---|---|---|
| `feature/` | `F-<nn>` implementation work | `F-03.2-split*.md`, `F-04p-tasks.md`, `F-07-tasks.md`, `F-08-tasks.md`, `F-RT-tasks.md`, `phase1-tasks.md` |
| `verify/` | `V-<nn>` verification, conformance, acceptance | `V-01-tasks.md`–`V-05-tasks.md` (done); V-06 historical |
| `probe/` | `P-<nn>` probe — time-boxed feasibility/measurement investigation → report/gate (not production feature) | `P-01-tasks.md` (numeric law), `P-02-tasks.md` (memory sweep), `P-03-tasks.md` (out-of-core report) |
| new `tasks/<type>/` | new prefix defined in `task.naming.md` + a row added here | — |

Do not create a folder per task or per person.

## IDs and file names

- IDs follow [`../spec/task.naming.md`](../spec/task.naming.md):
  - **`F-<nn>`** = feature task; **`V-<nn>`** = verify task; **`P-<nn>`** = probe
    task (feasibility/measurement); zero-padded, never reused within the prefix.
  - **`F-<nn><letter>` / `V-<nn><letter>` / `P-<nn><letter>`** = slice of that task
    (`V-01a`, `V-01b`, `V-01c`), not a separate task; no third level.
- New files: `tasks/<type>/<ID>-tasks.md` — e.g.
  [`tasks/verify/V-01-tasks.md`](./verify/V-01-tasks.md).
- One brief per task, all slices inside. Legacy filenames in `feature/` keep
  their names.
- Rule IDs (`JS-Bn`, `IO-Bn`, `VR-Bn`, `R-nn`) are spec rules, not task IDs.
- Legacy IDs (`F-VS`, `F-RT`, `F-04.1`…, `F-04p`) remain historical; old `P-1` maps to `P-02`.

## What goes in a task brief

Use [`TEMPLATE.md`](./TEMPLATE.md). A task brief says what job to do, what to
read, and what to deliver; it does not restate technical detail:

1. **Job** — what problem this task solves and the outcome required.
2. **Read first** — exact `spec/...` sections (authoritative technical detail).
3. **Deliverables** — commits/artifacts/tests/evidence to hand back.
4. **Do** — ordered slices and concrete work items.
5. **Constraints** — limits, forbidden shortcuts, spec-conflict rule.

Normative acceptance and formulas stay in `spec/` (e.g. §7 V-01). The ordered
live checklist is [`../TASKS.md`](../TASKS.md); phases/task references are
[`PLAN.md`](./PLAN.md).

**Current next task: `F-11`** — [`feature/F-11-tasks.md`](./feature/F-11-tasks.md)
(production A=24 runtime image, owner-selected 0.1.x default).
All V tasks and P-02 host-limited probe are DONE; F-05b gated; P-03 parked.
