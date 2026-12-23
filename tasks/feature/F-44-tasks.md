# F-44 — large example + host-memory-manager performance showcase (0.2)

**Status:** DONE 2026-12-23 — 0.2.0 (after F-40/F-25); evidence `spec/notes/f44-large-example.md`. **Type:** example + benchmark/
evidence (no protocol/runtime/proof change). Owner direction 2026-12-23: "create a
larger example and show performance."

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

- [x] **F-44a — large example.** New folder `examples/credit-transfer-batch/`
      (or equivalent name), modeled on `examples/credit-transfer/`: `script.js`
      parses `{accounts:[{id,balance}], transfers:[{from,to,amount}]}` with the
      same shape comments/integer checks, loops over `transfers` applying each
      after validating sender/receiver/balance, then emits the final accounts
      JSON and one outbound request per batch (existing slot only); include
      `input.json`, expected `output.json`, README, generated `<name>.vk` via
      `examples/generate.sh` (extend the default names list and `examples/README.md`
      table). Tune accounts/transfers so `zks prerun` reports `T ≈ 2^20`
      (accept 2^19–2^21; record the exact T and the input sizes). Fixed seed
      `000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f`.
      No runtime/compiler changes — if the JS subset blocks the design (e.g.
      array-of-record JSON shapes, loops), stop and report the blocker instead of
      widening scope.
- [x] **F-44b — benchmark + showcase.** Measure at the example's T on the 8 GB
      box (fixed seed, `RAYON_NUM_THREADS=1 MALLOC_ARENA_MAX=1`):
      (a) in-memory attempt inside a protective cgroup cap (e.g. `MemoryMax=6G`,
      expected to fail/be refused — record exact error/exit, never let it OOM the
      host); (b) manager-on (`ZKS_HOST_MEMORY_MANAGER=1`, `ZKS_HOST_MEMORY_DIR`,
      `ZKS_HOST_MEMORY_STATS=1`) under cgroup caps (start 512 MiB; try a lower
      point if it fits): wall, peak RSS/VmHWM, cgroup `memory.peak`, `file_allocs`,
      cumulative `file_bytes`, `peak_live_bytes`, proof sha256 vs in-memory
      baseline (must be identical; compute baseline hash from a lower-T run or
      compare off/on where off fits), `zks verify` OK, scratch dir empty.
      Write `spec/notes/f44-large-example.md` with commands/numbers, update
      `examples/README.md`, README performance table, `docs/overview.md` status,
      and link from the F-25 note. If the off baseline cannot be produced on the
      box, say so explicitly and give the estimated/refusal evidence instead of
      inventing bytes.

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

- [ ] **F-44c — README feature highlight (owner 2026-12-23 16:02).** Add a
      **Dynamic memory management** bullet to README **Feature highlights** (and
      the same in `docs/overview.md` guarantees if it fits): the prover can serve
      large working tables from a host-managed RAM + disk scratch pool
      (`ZKS_HOST_MEMORY_MANAGER=1`), so A=24 proofs run in a few hundred MiB
      instead of gigabytes; clients use ordinary memory, proofs stay byte-identical,
      verifier unchanged. Mention it is 0.2 (not a 0.1.x feature) and keep the
      existing "low resource requirements" bullet consistent. Do this after the
      F-44a/b edits so there is no README collision.
