# zksandbox — task naming

Normative naming rules for task IDs and files. Tasks are **instructions**
(goal, slices, constraints, acceptance pointer); technical detail and
normative requirements live in `spec/`, never duplicated in task briefs.

## Prefixes and folders

The task's type is its prefix, and its brief lives in the matching folder:

| Prefix | Type | Brief folder |
|---|---|---|
| `F-<nn>` | feature / implementation task | `tasks/feature/` |
| `V-<nn>` | verify / test / acceptance task | `tasks/verify/` |
| `P-<nn>` | probe task — time-boxed feasibility/measurement investigation → report or go/no-go (not production feature work) | `tasks/probe/` |
| `<X>-<nn>` | a new task type, defined first in `tasks/README.md` | `tasks/<type>/` |

- **`<nn>`** is zero-padded to at least two digits (`F-07`, `V-01`); numbers
  are never reused within a prefix.
- **Slices** append a lowercase letter with no separator: `F-08a`, `V-01a`,
  `V-01b`, `V-01c`. A slice belongs to its parent and is not a separate task;
  no third level of IDs.
- One brief per task: `tasks/<type>/<ID>-tasks.md` — e.g.
  `tasks/verify/V-01-tasks.md`.
- Do not invent a new prefix for a task that fits an existing type; add a new
  type only when genuinely new and document it in `tasks/README.md`.

## Where IDs go

- `TASKS.md` — ordered tickable checklist, exact task IDs. Status: `[ ]` open,
  `[~]` in progress, `[x]` done (done requires pushed commit + evidence).
- `tasks/PLAN.md` — major phases and task references for `F-`, `V-`, and `P-`
  tasks; normative acceptance stays in `spec/`.
- `spec/zksandbox.md` — normative/technical acceptance naming the task ID.
- `tasks/<type>/<ID>-tasks.md` — short instructions and slices only; link the
  spec sections instead of restating technical detail.
- `docs/` — user-facing only. Never put task briefs there.

## Rule IDs are not task IDs

`JS-B1…`, `IO-B1…`, `VR-B1…`, `R-08`, etc. are specification rule/vector IDs,
not work-tracking IDs. Never use them as task identifiers.

## Legacy / transient maps

| Former | Standard |
|---|---|
| `F-09` (transient verification-naming experiment) | `V-01` (slices `V-01a/b/c`) |
| `F-11` | `V-02` |
| `F-12` | `V-03` |
| `F-13` | `V-04` |
| `F-14` | `V-05` |
| `F-15` | `V-06` (done) |
| un-padded `V-1`…`V-6` | `V-01`…`V-06` |
| `F-00` | `P-01` (numeric-law probe) |
| `P-1` | `P-02` (prover-memory probe) |
| `F-10` | `P-03` (out-of-core feasibility probe) |

Legacy work-order IDs (`F-VS`, `F-RT`, `F-04.1`…, `F-04p`, `F-06b`, `F-05c`)
remain as written in historical rows and are not templates for new IDs.
