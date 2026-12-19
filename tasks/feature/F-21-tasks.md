# F-21 — runtime startup cost: SHA-384 commitments and ELF size

**Status:** SUPERSEDED by F-23 (2026-12-20 ruling: move hashing out of the guest, not make SHA faster). Kept as fallback only; fallback F-21a/b software work + F-21c study landed (`spec/notes/f21-runtime-startup.md`) with documented ≥5× gap. **Type:** feature.

## Job

Hello (no real script work) needs ~4.19M cycles / 1.59 GiB `om run` RSS. Almost all
of it is the runtime's startup: the guest computes SHA-384 over the artifact ELF
(61,144 B = 478 blocks of 128 B) with a scalar C implementation compiled `-Os`
(`images/js-v1/runtime_shim.c`), ~8k instructions/block on RV64I (no rotate
instruction; 80-word schedule on the stack) ≈ 3.8M cycles. Cut this cost — it is
the floor for every program and it forces T=2^22 (6.95 GiB / 294 s proofs).
Goal: bring startup to well under 1M cycles (ideally ~0.3–0.5M) without changing
any commitment semantics or wire format.

## Read first

- `spec/notes/p04-hello-memory.md` (§1, addendum), `spec/notes/f12-runtime-integration.md`
- `images/js-v1/runtime_shim.c` (`sha384_block`, `sha_init/update/final`, claim emission)
- `spec/zksandbox.md` §3.3–§3.4 (claim tuple, domain-separated commitments), §4.3
- `compiler/crates/zkvm-runtime`, `images/js-v1/build.sh` (compile flags)

## Deliverables (slices F-21a/b/c, one commit each, pushed)

- [x] **F-21a — faster SHA-384.** Rewrite `sha384_block` for RV64I: unroll the 80
      rounds, 16-word rolling schedule in registers (no 80-word stack array),
      rotate via shift/or macros, inline. Verify byte-identical digests against
      test vectors + sha384sum; measure cycles/block and hello `max_cycles`
      threshold before/after (profile first to confirm the 8k/block estimate).
      Done via `images/js-v1/sha384_rv64i.S` (five 16-round unrolled blocks over a
      16-word register ring); exact digests + runtime claim hashes verified;
      baseline 230 blocks/1,835,420 cycles (~7,980/block) → F-21a
      259 blocks/1,644,980 cycles (asm code growth offset SHA speedup).
- [x] **F-21b — ELF size reduction.** Trim the runtime ELF where safe
      (LTO/size flags, dead code/tables, strip) without changing behaviour;
      record the block count / startup cycle drop. (Optional: does the guest
      need to hash the whole artifact, or a spec-ruled smaller binding?)
      Done: Rust `opt-level=z`/fat-LTO/`codegen-units=1`/`panic=abort`, clang
      `-Oz`, lld `--icf=all` → ELF 24,168 B / artifact 24,577 B / 196 SHA
      blocks / threshold 1,279,220 cycles (1.435× total; still T=2^21).
- [x] **F-21c — precompile option study + evidence.** Evaluate a SHA-384/512
      compress precompile (Tier-2 family, §9.2.3) vs the optimized software path;
      record the recommendation and, if pursued, the ABI/witness budget sketch.
      Evidence `spec/notes/f21-runtime-startup.md`; update P-04 numbers.
      Done: new selector a7=6 ABI sketch, witness budget (~46k bits naive vs
      7,680-bit reserve → layout ruling needed); recommendation separate
      F-13-family 2.0.x Tier-2 precompile; fresh A=24 seal for F-21 image;
      **≥5× acceptance not met by pure RV64I software, no false claim made**.

## Constraints

- Hash outputs byte-identical (same domain labels, same digests) — no commitment
  change without a spec ruling.
- No receipt/artifact/manifest wire changes in F-21a/b; any "do not hash whole
  ELF in guest" option is a spec-ruling proposal only.
- Measure on the 8 GB box if the local exec cap interferes; no A=26/28 proofs.

## Acceptance

Measured startup cycles drop by ≥5× with identical digests, hello `max_cycles`
threshold drops correspondingly (and a padded-T drop if it reaches <1M), all
strict gates and the F-12b integration suite stay green.
