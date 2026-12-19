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
  <new-type>/        only for a genuinely new task type, documented here first
```

| Folder | Task type | Briefs |
|---|---|---|
| `feature/` | `F-<nn>` implementation work | `F-03.2-split*.md`, `F-04p-tasks.md`, `F-07-tasks.md`, `F-08-tasks.md`, `F-RT-tasks.md`, `phase1-tasks.md` |
| `verify/` | `V-<nn>` verification, conformance, acceptance | `V-01-tasks.md` (next); future V-02…V-06 |
| new `tasks/<type>/` | new prefix defined in `task.naming.md` + a row added here | — |

Do not create a folder per task or per person.

## IDs and file names

- IDs follow [`../spec/task.naming.md`](../spec/task.naming.md):
  - **`F-<nn>`** = feature task; **`V-<nn>`** = verify task; zero-padded,
    never reused within the prefix.
  - **`F-<nn><letter>` / `V-<nn><letter>`** = slice of that task
    (`V-01a`, `V-01b`, `V-01c`), not a separate task; no third level.
- New files: `tasks/<type>/<ID>-tasks.md` — e.g.
  [`tasks/verify/V-01-tasks.md`](./verify/V-01-tasks.md).
- One brief per task, all slices inside. Legacy filenames in `feature/` keep
  their names.
- Rule IDs (`JS-Bn`, `IO-Bn`, `VR-Bn`, `R-nn`) are spec rules, not task IDs.
- Legacy IDs (`F-VS`, `F-RT`, `F-04.1`…, `F-04p`, `P-1`) remain historical.

## What goes in a task brief

1. Goal and status.
2. Link to the authoritative spec section (technical detail stays in `spec/`).
3. Current code gap, briefly (no formulas or normative restatement).
4. Do: ordered slices/checklist.
5. Constraints and acceptance pointer.

Runtime/acceptance detail belongs in `spec/zksandbox.md` (e.g. §7 V-01), not
here. The ordered live checklist is [`../TASKS.md`](../TASKS.md); canonical
tables are [`../spec/WORK-ORDER.md`](../spec/WORK-ORDER.md) and
[`../spec/zksandbox.md`](../spec/zksandbox.md).

**Current next task: `V-01`** — [`verify/V-01-tasks.md`](./verify/V-01-tasks.md)
(end-to-end artifact pipeline, slices V-01a/V-01b/V-01c).
