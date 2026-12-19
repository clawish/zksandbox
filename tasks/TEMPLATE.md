# Task brief template

Copy for new briefs to `tasks/<type>/<ID>-tasks.md`. Keep it instructions and
deliverables only — technical detail and normative acceptance stay in `spec/`.

```markdown
# <ID> — <task name>

**Status:** open. **Type:** feature | verify. **Slices:** <ID>a, <ID>b, ...

## Job

One short paragraph: what problem this task solves and the outcome the
developer should produce.

## Read first

- `spec/...` §... — authoritative technical requirements
- `spec/...` §... — encoding/rule/spec details
- `tasks/README.md` / `spec/task.naming.md` — task conventions

## Deliverables

- [ ] <ID>a — <artifact/change + tests>
- [ ] <ID>b — <artifact/change + evidence>
- [ ] <ID>c — <command/CI/docs + TASKS update>
- Commits pushed to `origin/develop`; evidence recorded where spec requires.

## Do

- [ ] <ID>a — ...
- [ ] <ID>b — ...
- [ ] <ID>c — ...

## Constraints

- <e.g. low-A image only, no A=28; no fake fixtures; one slice per commit>
- If spec and implementation disagree, report the contradiction.
```
