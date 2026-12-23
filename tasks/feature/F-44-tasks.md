# F-44 — large example + host-memory-manager performance showcase (0.2)

**Status:** proposed — 0.2.0 (after F-40). **Type:** example + benchmark/evidence
(no protocol/runtime/proof change). Owner direction 2026-12-23: "create a larger
example and show performance."

## Job

Add one larger, real example (target padded `T ≈ 2^20`, ≥4× credit-transfer's
262,144) whose in-memory A=24 proof does not fit the 8 GB box, then show it
proving under a small cgroup memory cap with the host memory manager
(`ZKS_HOST_MEMORY_MANAGER=1`), with byte-identical proofs and `zks verify` OK.
The story: "proved a ~1M-cycle program in ~512 MiB RAM — impossible here without
the host memory manager."

## Read first

- `examples/credit-transfer/` and `examples/README.md` (example format, fixed seed)
- `docs/cli.md` (compile/prerun/run/prove/verify), `spec/language/js.md` §2
  (supported statements: `for`, `while`, arrays, records, JSON)
- `spec/notes/f25-host-memory-manager.md`; `spec/notes/p03-out-of-core.md`
- `tasks/feature/F-25-tasks.md`, `tasks/feature/F-40-tasks.md`

## Deliverables (slices; one commit each, pushed to origin/develop)

- [ ] **F-44a — large example.** New folder `examples/credit-transfer-batch/`
      (or equivalent name): a JS script that applies a batch of transfers over an
      accounts JSON (build on the F-33 credit-transfer logic; loop over
      `tx.transfers`), with `script.js`, `input.json`, `output.json`, README and
      a generated `.vk`. Tune input size so `zks prerun` reports `T ≈ 2^20`
      (record exact T); deterministic with the fixed seed
      `000102…1e1f`; add to `examples/README.md` table and any examples index.
      No runtime/compiler changes — if the JS subset blocks the design, stop and
      report the blocker instead of widening scope.
- [ ] **F-44b — benchmark + showcase.** Measure at the example's T on the 8 GB
      box: (a) in-memory attempt (expected to fail/OOM or be refused; record the
      exact failure) and (b) manager-on under cgroup caps (e.g. 512 MiB, and a
      lower point if feasible): wall, peak RSS/VmHWM, cgroup `memory.peak`, scratch
      bytes/peak live, proof sha256 off-vs-on (both identical), `zks verify` OK,
      scratch dir empty at exit. Record commands + numbers in a note
      (`spec/notes/f44-large-example.md`), README performance table and
      `docs/overview.md` status; link from F-25 note.

## Constraints

- Example only: no changes to `engine/`, `compiler/`, runtime, image/manifest, proof
  or receipt formats; fixed seed; no new opcodes/slots; keep the example's
  `run_memory_limit` within the production js-v1 ceiling.
- Box hours: run the long proofs on the 8 GB box, sleep it after; record the
  host/disk used. Do not run A=28 proofs.

## Acceptance

`zks prerun` shows the target T; the example produces the expected output;
manager-off vs manager-on proofs are byte-identical and verify OK; the manager-on
run at the chosen cap stays at/below cap with cgroup peak evidence and empty
scratch; numbers + commands are reproducible from the note/README.
