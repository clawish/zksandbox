# tasks/ — developer task briefs

Agent-facing task splits and acceptance notes. **Developer-only.** User-facing
documentation lives in `docs/`; do not mix the two directories.

## Structure

```
tasks/
  README.md          this file — ID, naming and structure rules
  feature/           feature implementation briefs (build work)
  verify/            verification / test / acceptance briefs
  <new-type>/        only for a genuinely new task category, added here first
```

| Folder | Use for | Examples |
|---|---|---|
| `feature/` | implementing or changing product/compiler/runtime functionality | `F-03.2`, `F-04p`, `F-RT` |
| `verify/` | verification, conformance, test harnesses, fuzzing, release acceptance | `F-07`, `F-08`, `F-09` |
| new `tasks/<type>/` | a new category not covered above — create the folder, add a row to this table explaining its scope, then use it | — |

Do not create a folder per task or per person. Task type is a small, stable set;
the feature ID carries uniqueness.

## Task IDs

IDs follow [`../spec/task.naming.md`](../spec/task.naming.md):

- **`F-<nn>`** = feature/feature task (`F-08`, `F-09`, …); numbers never reused.
- **`F-<nn><letter>`** = slice of that feature (`F-09a`, `F-09b`, `F-09c`), not
  a separate task; no third level of IDs.
- One `F-` sequence across all folders. The folder is **category**, not part of
  the ID: `F-09` stays `F-09` whether its brief sits in `verify/` or later moves.
- Rule IDs (`JS-Bn`, `IO-Bn`, `VR-Bn`, `R-nn`) are spec rules, never task IDs.
- Legacy IDs (`F-VS`, `F-RT`, `F-04.1`…, `F-04p`, `P-1`, retired `V-*`) remain
  as written in historical rows.

## File naming and placement

- New briefs: `tasks/<type>/F-<nn>-tasks.md` — e.g.
  [`tasks/verify/F-09-tasks.md`](./verify/F-09-tasks.md) for `F-09` and its
  slices `F-09a`…`F-09c`.
- One brief per feature, with all its slices inside; don't split a slice into
  its own file unless a feature explicitly outgrows one document.
- Legacy filenames already in `feature/` (`F-03.2-split*.md`,
  `F-04p-tasks.md`, `F-RT-tasks.md`, `phase1-tasks.md`) keep their names.
- The canonical feature table is [`../spec/WORK-ORDER.md`](../spec/WORK-ORDER.md);
  the ordered live checklist is [`../TASKS.md`](../TASKS.md). Every split
  feature links its brief from `TASKS.md` and opens a row in the work order.
- Current next task: **F-09** — [`verify/F-09-tasks.md`](./verify/F-09-tasks.md).
