# TASKS — builder's running checklist

> **The contract is `spec/WORK-ORDER.md`** (per-feature acceptance) + the specs it
> references. This file is only the ordered, tickable view of what is open now.
> It does not restate acceptance criteria — read the work-order row before starting.
> Tick items, link the commit/PR, keep the order honest.

## Phase 0 — gates (both must exit green before Phase 1 opens)

- [x] **F-VS** — vertical slice: micro-program → one seal produced and verified end-to-end.
  *Historical, do not re-run.*
- [x] **F-00** — numeric-law spike — **green**: printer passes the gate, cost table
  in `docs/spike-numeric.md` §7, NAMED cases promoted to `vectors/float/`.
  Outcome: **(a) `floats: true`**. Details in `probes/f00-numeric/README.md`.
  Acceptance work:
  - [x] fix ① `cmp_dist` NULL out-param — pass a scratch `bi`; never write guest address 0
  - [x] fix ② x<1 hang — root causes fixed (`decimal_exponent` floor, `ge_pow10` negative exponent, division remainder); `render_digits` bounded
  - [x] fix ④ denormal exponent — predecessor-zero lower bound and s-nearest choice fixed (`5e-324` prints `5e-324`)
  - [x] 31/31 `NAMED` + 64/64 sweep pass (oracle + A.6 round-trip) on the guest
  - [x] 20-case float-edge cycle-cost table + final go/no-go note in `docs/spike-numeric.md` (§7, 2026-12-17)
  - [x] promote the NAMED cases into `vectors/float/` (+ A.6 extras) — 37 vectors, `ce8ae97`
  - [x] commit `probes/f00-numeric/fmt2.c` (+ harness) — committed 2026-12-16; fixes 2026-12-17

## Phase 1 — the compiler (opens after F-00 green + the GO)

- [ ] **F-04p — `mul64` precompile (MOVED UP: mandatory v1, first priority)** — design note
      `docs/mul64-design.md`; **layout decided: `c=6`, `NW=131,072`, 64 cycles/instance,
      7,680 free bits/instance reserved for precompile witness, memory neutral (2,048
      bits/cycle)**. Build `mul64` + `divrem64` (both mandatory), ECALL dispatch, KATs,
      measured cycles/call; then re-measure F-00 conversion against baseline T = 2^18 /
      <1 GiB ceiling T = 2^19. Then `sha256_compress` / `sha256_extend` (block-level, may
      span instances), `keccak_permute` on demand. Higher tiers (256-bit, field towers,
      curves) compose as ordinary code over `mul64`/`divrem64`.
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
