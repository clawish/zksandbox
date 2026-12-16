# TASKS — builder's running checklist

> **The contract is `spec/WORK-ORDER.md`** (per-feature acceptance) + the specs it
> references. This file is only the ordered, tickable view of what is open now.
> It does not restate acceptance criteria — read the work-order row before starting.
> Tick items, link the commit/PR, keep the order honest.

## Phase 0 — gates (both must exit green before Phase 1 opens)

- [x] **F-VS** — vertical slice: micro-program → one seal produced and verified end-to-end.
  *Historical, do not re-run.*
- [ ] **F-00** — numeric-law spike — **in progress** (`probes/f00-numeric/fmt2.c`,
  uncommitted draft, 6/14 named oracle cases pass; details in
  `probes/f00-numeric/README.md`). Outcome already ruled: **(a) `floats: true`**.
  Remaining acceptance work:
  - [ ] fix ① `cmp_dist` NULL out-param — pass a scratch `bi` (or make `bi_div_pow10`
        NULL-tolerant); never write guest address 0
  - [ ] fix ② x<1 hang — give `render_digits`' `while (!bi_is_zero(&t))` a provable
        bound (digit count ≤ 17 + guard) and trap instead of spinning; bisect with low
        `--max-cycles` and an `RLIMIT_AS` cap
  - [ ] fix ④ denormal exponent — derive from the bit pattern only (`e = -1074`, no
        implicit bit), never from the n-search estimate (`5e-324` currently prints
        `1e-327`)
  - [ ] 31/31 `NAMED` oracle cases + 64/64 generated-pattern sweep pass, with the A.6
        round-trip check on every finite sweep pattern
  - [ ] 20-case float-edge cycle-cost table + final go/no-go note in
        `docs/spike-numeric.md`
  - [ ] promote the named cases into `vectors/` in the same commit as the printer fix
        (vector law)
  - [ ] commit `probes/f00-numeric/fmt2.c` (currently untracked)

## Phase 1 — the compiler (opens after F-00 green + the GO)

- [ ] **F-01** — subset validator (stage 2) + static shape checker; `vectors/reject/`
      one case per JS-B1…JS-B19 in the same commit; minimal `zksandbox check`/`compile`
      CLI (and vector-runner scaffolding F-07 needs already) lands with it
- [ ] **F-02** — bundle stage (stage 1): pinned `compiler/tool-versions.json`, two-runner
      hash identity; if byte-stability fails, measure and bring the defined Rust
      fallback decision — do not switch silently
- [ ] **F-03** — WASM emission (stage 3), canonical closed feature set
- [ ] **F-04** — wasm→RV64I bridge (stage 4), mapping as data + invariants

## Phase 2 — the interpreter and the module (staged)

- [ ] **F-RT** — interpreter runtime library (UTF-8 string methods, canonical JSON,
      arrays, pinned merge sort, `crypto.sha256`, softfloat, slot impls, step counter)
- [ ] **F-05a / F-05b** — backend-fork integration + image manifest: F-05a local
      integration proven; F-05b CI-reproducible build **gated on the fork's hardening
      milestone**
- [ ] **F-05c** — narrow backend boundary (pinned `pcs`/`pcs_profile`/`hash_profile`;
      `SdkError` → out-of-model errors, no receipt)
- [ ] **F-04p** — precompiles (`mul64`, `divrem64`, `sha256_compress`, `sha256_extend`);
      may not widen the per-cycle witness
- [ ] **F-06** — receipt assembly (matches §3.3 exactly; exit-code map over all ten
      statuses; `VR-B7`)
- [ ] **F-07** — vector runner: all seven classes, one command, CI + standalone
- [ ] **F-08** — verify wasm: browser + node, no prover code; rejects `VR-B1…VR-B8`,
      accepts synthetic `INTERNAL_FAULT` receipt

## Out of Phase 1 / later

- [ ] **F-06b** — chained receipts / recursive backend — v2, not scheduled
- [ ] **F-10** — Q10 out-of-core proving feasibility — report only: peak RSS vs T,
      wall clock, scratch size
- [ ] open questions in `spec/zksandbox.md` §9 (e.g. OQ 11 bundler byte-stability,
      pending F-02 measurement)
