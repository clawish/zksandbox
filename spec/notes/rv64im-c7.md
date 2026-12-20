# F-26.1 evidence — c=7 layout + fixtures (RV64IM/c7 clean structure)

Draft evidence for `tasks/feature/F-26-tasks.md` F-26.1 and
`spec/zksandbox.md` §3.6 / changelog 2026-12-20(c)/(d). Only F-26.1 is done;
no M opcodes are implemented and no 64–80-row multiply claim is made. The old
c6 constants are replaced cleanly with c7; no dual-layout or c6 compatibility
branch is carried.

## Layout arithmetic (c=7)

- `om-circuit::Params::default().log_cycles = 7` (128 cycles/instance),
  `om-protocol::keygen::LOG_CYCLES = 7`, `om-format::LOG_CYCLES = 7`.
- Per-cycle fields: ordinary fields **1,920** + `pw64/pw32/pw16/pw8` reserve
  **120** = **2,040**; fixed `S_in`/`S_out` state **512** bits/instance.
- `2,040 × 128 + 512 = 261,632` used bits; `NW = 262,144` bits (32 KiB);
  **spare = 512 bits/instance (4 bits/cycle)**.
- Committed bits/cycle: `262,144 / 128 = 2,048` (reserve 120 bits/cycle =
  15,360 bits/instance; `pw` field definitions unchanged).
- Minimum padded trace `T ≥ 2^7 = 128` cycles; `Derived::instance` rejects
  smaller/non-power-of-two T. `om-prover` padding uses
  `run_padded_with_min(max_cycles, cpu_params.cycles())` with 128 for c7.
- Asserted by `om-circuit/tests/circuit.rs::c7_layout_arithmetic` (and
  `stats_counts`), `om-circuit/tests/vectors.rs`, `om-format`/`om-protocol`/
  `om-prover` tests. Fixture stats (`backend/reference/vectors/10-cpu/cpu.json`):
  `cycles_per_instance=128`, `NW=262144`, `used_bits=261632`,
  `direct_bits_per_cycle=1228`, `virtual_bits_per_cycle=812`,
  `direct_bits_per_instance_state=512`.

## Fixtures and proof smoke

- Regenerated in place for c7: `backend/reference/vectors/10-cpu/cpu.json`
  (`cycles=128`, `NW=262144`, c7 layout/witness rows) and
  `backend/reference/vectors/11-12/fib_ligerito_test.json`
  (`T=128`, proof 21,726 B, `ell=18`, components 39).
  Generators `om-circuit/examples/regen_cpu_vector.rs` and
  `om-prover/examples/regen_fib_vector.rs` now emit c7; old c6 numbers remain
  historical in notes only.
- c7 proof smoke: the fib Ligerito test-profile vector proves and verifies
  byte-for-byte (`om-prover/tests/vectors.rs`, `om-verifier/tests/vectors.rs`),
  `om-verifier/tests/protocol.rs::c7_layout_and_proof_smoke` checks keygen
  c7/`T=128`/single 128-cycle instance verifies, SDK/CLI c7 keygen→prove→verify
  roundtrips pass (`instance.t=128`), and the fixture guest proof below is a
  real `provable-120` c7 proof.
- `verifier.wasm` was rebuilt for the c7 `om-format/om-verifier` closure:
  sha256 `ab7eed2b58cf7c8124dc563956c36aa6d3f4baaada98c32707bdd0112843b320`
  (724,215 B; sha384
  `0a197bf9a89f84f696ff9896ee8bc73384ed7986067d9b67a8c3fa6b9acc9f84d4a766321327340c5096ec39d85cdb73`).
  F-08 fixtures `ok`/`internal_fault` were regenerated as c7 proofs
  (`ok` T=256 / 96,214 B; `internal_fault` T=1024 / 149,286 B); Node/browser
  F-08 harnesses pass 20/20 with the refreshed wasm.

## Measurement — c7 vs historical c6 (same guest/proof profile)

Historical c6 baseline was measured with the pre-change `om` binary (saved
before F-26.1) on the same `verifier/fixtures/ok` guest ELF and bound region
(`A=11,I=8,O=8`, `ligerito/provable-120/sha384`, T=256, 4 instances at
T/64):

| metric (T=256) | historical c6 | c7 | delta |
|---|---:|---:|---:|
| instances | 4 | **2** | −2 |
| proof bytes | 95,734 | **96,214** | −2,640 (−2.8%) |
| prover peak RSS (`time -v`) | 95,880 KiB (~93.6 MiB) | **169,080 KiB (~165.1 MiB)** | +73,200 KiB (+76.3%) |
| prove wall time | 1.60 s | **2.62 s** | +1.02 s (+63.8%) |
| committed bits/cycle | 2,048 | 2,048 | raw neutral |

(The historical c6 fib vector was T=64 / 18,734 B / ell 17; c7 fib is T=128 /
21,726 B / ell 18. Raw committed bits/cycle remains 2,048 and each c7 instance
has 512 spare bits, but **c7 is not memory-neutral end-to-end at this small T**:
peak RSS and wall increased materially while proof bytes shrank slightly. No
end-to-end memory-neutrality claim is made.)

## F-26.2 — RV64IM ISA/toolchain identity + decoder

- **Decoder/reference (`om-isa`):** all 13 RV64M ops are now first-class `Op`
  variants with names and M v2.0 reference semantics in `riscv::alu` (used by
  the plain `Machine` oracle): `mul/mulh/mulhsu/mulhu`, `div/divu/rem/remu`,
  and RV64-only W forms `mulw/divw/divuw/remw/remuw`. Decode accepts
  `opcode=0x33`/`funct7=1` for `funct3=000..111` and `opcode=0x3B`/`funct7=1`
  for `funct3=000,100,101,110,111`; reserved funct3/funct7 encodings stay
  `Illegal`. Edge semantics cover signed/unsigned high halves, divide-by-zero,
  signed `MIN/-1`, truncation toward zero, and W-result sign-extension.
- **Bridge mapping/emitter:** `mapping.toml` now maps `i32.mul`→`mulw`,
  `i32.div_s/div_u/rem_s/rem_u`→`divw/divuw/remw/remuw`, `i64.mul`→`mul`, and
  `i64.div_s/div_u/rem_s/rem_u`→`div/divu/rem/remu`; all retired c6 ECALL
  selectors are gone (validator rejects them). The generic/fast emitters emit
  those M instructions with existing i32 canonical masking/sign-extension and
  explicit Wasm divide-by-zero/signed-overflow traps preserved. No end-to-end
  M execution is claimed yet — VM macro rows are F-26.3; ELF execution legs in
  bridge differential tests are skipped until then.
- **Targets:** runtime custom targets (`images/*/runtime-abi/riscv64-none.json`)
  set LLVM features `+m`; active image/hello/fixture build scripts compile with
  `-march=rv64im`.
- **F-08 fixture refresh after identity:** `verifier/fixtures/ok/` and
  `internal_fault/` were regenerated with `backend.id="rv64im"`, version
  `0.2.0`, `precompiles:[]` (including artifact meta backend `rv64im`). Current
  c7 proofs are `ok` T=256 / **96,214 B** (receipt 193,111 B) and
  `internal_fault` T=1024 / **149,286 B** (receipt 299,267 B); `verifier.wasm`
  is unchanged (`ab7eed2b…b320`), and Node/browser F-08 harnesses pass 20/20.
- **Identity:** `zkvm-backend::BACKEND_ID="rv64im"` /
  `BACKEND_VERSION="0.2.0"`; current image build scripts emit manifest
  `backend.id="rv64im"`, version `0.2.0`, `precompiles: []` (no legacy c6
  precompile entries). `zkvm-registry` accepts the new id for new images while
  retaining `rv64i` only for historical pinned 0.1.0 manifests; old c6
  manifests/artifacts remain historical pins, not rebuilt by F-26.2.
- **Tests run:** `om-isa` 24/24 (incl. new 13-op decode/roundtrip/illegal and
  exhaustive edge semantics tests), `zkvm-bridge` all suites (mapping totality,
  emitter goldens/width rules, differential compile), `zkvm-backend` boundary
  identity test, `zkvm-registry` all suites (incl. rv64im manifest identity);
  backend `cargo check --workspace --tests` clean. F-26.1 layout arithmetic is
  untouched.

## Focused tests run / blockers

- Passed: `om-format` (lib 9 + vector 1), `om-circuit` (`circuit` 11 tests
  including c7 layout arithmetic and `c7_layout_arithmetic`/`stats_counts`;
  `vectors` c7 replay), `om-prover` (`vectors` c7 byte-for-byte proof;
  `protocol` focused c7 keygen/execution tests), `om-verifier` (`vectors` c7
  replay; `protocol` 18+2 tests including c7 proof smoke and wrong-public
  rejects), `om-sdk` SDK suite 5/5, `om` CLI suite 2/2, F-08 Node/browser
  20/20 after c7 fixture refresh.
- **Historical c6 blocker (expected under clean c7 replacement):** the
  checked-in old c6 `verifier/fixtures/v01` receipt/image pins and old c6
  A20/A24 image manifests remain historical; `V-05b` clean rebuild of
  `images/js-v1-a20/` (which invokes `om keygen` with the new c7 layout) and
  old c6 V-01/V-05 evidence tokens are not regenerated by F-26.1. Full
  release-gate refresh waits for new c7/RV64IM production image work (F-26.6).
