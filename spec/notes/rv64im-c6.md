# F-26.8 — RV64IM production layout c=6 evidence

> **Later update (F-26.5):** ECALL expansion gained the fresh `mulpair`
> (originally `glue_mul`) selectors (`a7=7/8/9`), which changed the CPU vector head row, fib test
> proof, F-08 fixture proof sizes and `verifier.wasm` hash recorded below.
> This note remains the F-26.8 layout-migration record; later ECALL-expansion
> refresh evidence is in [`f26.5-glue-mul.md`](./f26.5-glue-mul.md) and
> [`f26.9-f26.10-pairs.md`](./f26.9-f26.10-pairs.md).

**Status:** DONE 2026-12-20 — production RV64IM defaults migrated from historical
c=7 to c=6 per owner ruling 2026-12-20(g). This note records the c6 layout
arithmetic, refreshed fixtures, proof evidence, focused test results, and the
remaining historical c7 references. No production A=24 image/artifact pin,
`backend.id`, wire format, or retired c6 precompile was added or restored.

## Production layout (c=6)

`om-circuit::Params::default().log_cycles = 6`,
`om-protocol::keygen::LOG_CYCLES = 6`, and `om-format::LOG_CYCLES = 6`; the
non-feature cfg branches changed from 7 to 6. Probe branches remain gated:
`p09_w8192` = 5, `p09_w4096`/`p10_w4096_direct` = 6, default = 6. Default
`FIELDS` has 41 normal fields and no P-09/P-10 probe field (`pw_x2048` etc.
are absent unless their feature is enabled).

| property | production c6 | previous historical c7 |
|---|---:|---:|
| `c` / slots per SIMD instance | **6 / 64** | 7 / 128 |
| committed bits/cycle `W` | 2,048 | 2,048 |
| `NW` bits per instance | **131,072** | 262,144 |
| ordinary fields/cycle | 1,920 | 1,920 |
| `pw` reserve/cycle (`pw64+pw32+pw16+pw8`) | 120 | 120 |
| total fields/cycle | 2,040 | 2,040 |
| field bits/instance (`2,040 × 64`) | **130,560** | 261,120 |
| fixed state (`S_in`+`S_out`) | 512 | 512 |
| used bits/instance | **131,072** | 261,632 |
| spare bits/instance | **0** | 512 |
| reserve bits/instance | **7,680** | 15,360 |
| committed bits/cycle check | `131,072 / 64 = 2,048` | `262,144 / 128 = 2,048` |
| minimum padded `T` | **64** (`2^6`) | 128 (`2^7`) |
| `s1` rows/cycle | **399** | 399 |
| `s1` rows/instance | **25,538** | 51,074 |
| `s2` rows/cycle / instance | 30 / **1,923** | 30 / 3,843 |
| `s1` nnz / `s2` nnz | **158,470 / 252,673** | 316,934 / 505,025 |
| `rho` / `nu` | **15 / 18** | 16 / 19 |

`om-circuit/tests/circuit.rs::c6_layout_arithmetic` asserts these exact values,
including `FIELDS.len() == 41`, absence of `pw_x*` probe fields, ordinary=1,920,
pw=120, state=512, `NW=131,072`, `used=131,072`, spare=0, reserve=7,680,
committed=2,048, and `s1`/`s2` row counts. The circuit relation test asserts
the keygen conversion `(rho, nu) = (15, 18)`.

## Fixtures and generators (c6)

- `om-circuit/examples/regen_cpu_vector.rs` now runs the VM padded to min 64
  with `Params { log_cycles: 6 }`; regenerated
  `backend/reference/vectors/10-cpu/cpu.json`:
  `cycles=64`, `NW=131072`, `cycles_per_instance=64`, `used_bits=131072`,
  `direct_bits_per_cycle=1228`, `virtual_bits_per_cycle=812`,
  `direct_bits_per_instance_state=512`, `s1_rows=25538`, `s2_rows=1923`,
  `s1_rows_per_cycle=399`, `s2_rows_per_cycle=30`,
  `s1_nnz=158470`, `s2_nnz=252673`.
- `om-prover/examples/regen_fib_vector.rs` regenerated
  `backend/reference/vectors/11-12/fib_ligerito_test.json` for c6:
  **`T=64`, `proof_bytes=18,238`, `ell=17`, `components=36`**, vk bytes 254.
  `om-format/tests/vectors.rs` derives the c6 shape and checks the non-PCS
  size model **`4 + 2 + 32 + 16*k = 13,910`** (c6 `pcs_free_k_count=813` for
  the synthetic shape).
- `om-format/src/lib.rs` deterministic synthetic proof/instance unit tests
  use c=6/T=64/s=0 and reject T=32 as below the c6 minimum.
- `om-circuit/tests/vectors.rs`, `om-prover/tests/{protocol,vectors}.rs`,
  `om-verifier/tests/{protocol,fuzz}.rs`, `om-sdk/tests/sdk.rs`, and
  `om/tests/cli.rs` now expect c6 min T=64, `rho/nu=(15,18)`, and 70 Mosaic
  claims (was 79 under c7).

## Proof smoke and measurements (default c6 build)

Production profile: `provable-120`, sha384, ligerito, A=11/I=8/O=8, CLI
`backend/target/release/om` built with default c6 constants.

| evidence | T | proof bytes | wall | RSS KiB | result |
|---|---:|---:|---:|---:|---|
| F-08 `ok` fixture fresh prove (`verifier/fixtures/ok`) | 256 | 95,222 | 1.28 s | 98,420 | `om verify` OK |
| F-08 `internal_fault` fixture prove (generated) | 1024 | 146,406 | — | — | fixture receipt / verifier |
| fib test-profile vector (`T=64`) | 64 | 18,238 | — | — | byte-for-byte vector gate |

For comparison with the P-09 c6@2,048 baseline measurements (same profile and
A/I/O, saved before F-26.8): `mul+mulhu` T=512 / 118,726 B / 2.24 s / 111,088
KiB; `mul+divu` T=1024 / 146,054 B / 2.39 s / 132,444 KiB; text/ALU T=128 /
88,558 B / 2.26 s / 87,880 KiB. The fresh F-08 `ok` proof smoke confirms the
current default c6 build produces and verifies real seals.

## Verifier wasm / F-08 refresh

`verifier.wasm` was rebuilt deterministically (c6 `om-format`/`om-verifier`
closure):

- bytes: **730,281**
- sha256: **`543eff1485f08ceb48bb1e45bace815528f679c06d27faed04176a172aacee32`**
- sha384: **`a4f7ecd7ff357d242c9fb4e77bf5acbd6766f7dd338f166191643d60f13d96b6b5b1fd2b2e8711d87ec9c9de97e749d1`**

F-08 fixtures regenerated with `verifier/fixtures/gen_fixtures.py`:
`ok` T=256 / 95,222 B / receipt 191,127 B; `internal_fault` T=1024 / 146,406 B
/ receipt 293,507 B. Checked-in `manifest.json`/`artifact.bin`/`region.bin`
bytes remain stable (layout-independent key/artifact inputs); only
`receipt.json`/`meta.json` seal metadata changed.

Harness results: `dep-check` PASS, `bundle-scan` PASS (imports=0, minimal
exports), Node **20/20 PASS** (all VR-B1..B9), headless browser **20/20 PASS**.
`verifier/check-deterministic.sh` three-way clean/separate-target/second-checkout
comparison **PASS** (all three rebuilt wasm files byte-identical to committed
`543eff1485f08ceb48bb1e45bace815528f679c06d27faed04176a172aacee32`).

## Focused test results

- `om-circuit`: 2 lib tests + 13 circuit + 1 vector replay tests PASS (layout,
  stats, corrupted witness, CPU vector replay).
- `om-format`: 9 lib + 1 fib vector replay PASS.
- `om-prover`: 18 protocol + 1 fib vector byte-for-byte PASS.
- `om-verifier`: 20 protocol + 1 vector replay + 5 fuzz tests PASS (fuzz run
  in release: 80.51 s; c6 min-T updated).
- `om-sdk`: 5/5 PASS. `om` CLI: 2/2 PASS (keygen→prove→verify shows `T: 64`).
- P-09/P-10 probe feature tests remain feature-gated and pass with their
  existing expected layouts: `p09_w4096` (c6@4,096 DIAG8), `p09_w8192`
  (c5@8,192 low), `p09_w8192_full` (c5@8,192 full), `p10_w4096_direct`
  (c6@4,096 direct); no probe fields or constraints leak into the default
  build.
- `om-protocol` has no standalone tests; its `LOG_CYCLES=6` is exercised by
  prover/verifier/sdk/CLI tests and the `Derived` shape assertions.

## Remaining c7 references

Historical only; no production runtime/test default uses c7:
- `spec/notes/rv64im-c7.md` (F-26.1–3 historical c7 evidence)
- `spec/notes/p07-width-layout-probe.md`, `p08-...`, `p09-...`, `p10-...`,
  `spec/notes/layout-instance-comparison.md`, and `probes/` JSON results
- `spec/zksandbox.md` changelog 2026-12-20(c)/(d)/(f) and historical
  `tasks/feature/F-26-tasks.md` F-26.1 text
- `spec/notes/v05-evidence.md` / F-23/F-24 historical verifier hashes and
  image evidence.

No active source constant, fixture generator, reference vector, verifier wasm,
or F-08 fixture remains on the old c7 layout.
