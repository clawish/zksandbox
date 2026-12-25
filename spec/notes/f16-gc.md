# F-16 evidence — deterministic GC (`zkvm-runtime-ms-v1`)

Non-normative acceptance evidence for `tasks/feature/F-16-tasks.md`,
`spec/zksandbox.md` §§4.1/9.2.2 and `spec/language/js.md` §11.5 (annex D.5).
Slices: F-16a `b060b09` (manifest gc profile + roots contract), F-16b `87cfa24`
(pinned mark-sweep collector + stress/limit tests), F-16c this commit (vectors,
2.0.0 `gc` image, registry dispatch test, gate and evidence).

No receipt field, proof/wire/artifact format or v1 image/corpus byte changed.
`memory_used` remains absent from receipts and outcome documents; the pinned
`verifier/verifier.wasm` and `images/js-v1/` are untouched.

## Spec-vs-brief conflict recorded

The F-16 brief's F-16b wording mentions metered worst-case cost in
`steps_used`/cycles. The normative spec (§9.2.2, §4.3, ruling 2026-12-20(e))
removed guest step/cycle metering and `steps_used` entirely: collector work is
ordinary trace work reflected in the padded `T`, and no guest meter exists.
This implementation follows the spec. `GcStats.last_work_units` /
`total_work_units` are host-side deterministic accounting metrics only — not a
guest meter and never serialized into a receipt or outcome.

## F-16a — manifest/allocator fields + roots contract (`b060b09`)

- `zkvm-registry` now exposes `ImageManifest.gc: Option<GcProfile>` with the
  pinned `id = "zkvm-runtime-ms-v1"` and `threshold_bytes` parsed from
  `allocator.gc` / `allocator.gc_threshold_bytes`; `IO-B11` validation stays
  exact (missing/extra keys, wrong id, `0` or `> max_image_memory_bytes`,
  fields without the `gc` extension, `extensions` on 1.0.0).
- `zkvm-runtime::gc` defines the roots contract as five ordered groups:
  frame slots → operand stack → globals → live temporaries → in-flight builtin
  arguments. Slots are `Option<GcVal>`; popped/cleared slots are removed or
  `None`, so stale/uninitialized slots are never visited as roots. Mark/sweep
  traversal order is fixed by this order and heap slot index order.
- Tests: `zkvm-registry --test f16_gc_manifest` (3 passed);
  `zkvm-runtime --test f16_gc_roots` (3 passed).

## F-16b — pinned collector `zkvm-runtime-ms-v1` (`87cfa24`)

`compiler/crates/zkvm-runtime/src/gc.rs` implements the deterministic
mark-sweep heap:

- **Allocation-only trigger.** Allocation attempts one collection when
  `live_bytes + requested > gc_threshold_bytes`, and another collection before
  declaring `MEMORY_LIMIT` when `live_bytes + requested` would exceed
  `run_memory_limit` (or image metadata/mark working set exceeds
  `max_image_memory_bytes`). There are no wall-clock, host-pressure, backend or
  finalizer triggers.
- **Single collection site.** Collection runs only from `GcHeap::allocate` at
  the caller-supplied root safe point. Heap metadata and the mark stack live
  outside the counted live heap and are bounded by `max_image_memory_bytes`.
- **Deterministic order/cycles.** Mark uses an iterative stack over roots in
  fixed group order and object children in field/element order; sweep traverses
  slot index order. Mark bits make reachable/unreachable cycles collectable;
  no hash/address/pointer-comparison order is used.
- **Ceilings/outcomes.** Arithmetic overflow maps to `MEMORY_LIMIT` /
  `allocation size overflow`; ceiling failures map to `MEMORY_LIMIT` /
  `memory limit exceeded`; internal invariants map to `INTERNAL_FAULT`. Outcome
  JSON is pinned and carries no `memory_used`.
- **No guest metering / no receipt fields.** Stats are host diagnostics only.

Tests: `zkvm-runtime --test f16_gc_collector` (7 passed) cover threshold trigger
and deterministic repeated stats; exact roots vs cleared/popped slots; reachable
and unreachable cycles; record/array tracing; live-set-over-limit failing at the
same allocation ordinal as a no-GC bump reference with threshold + pre-limit
retry attempts; pinned outcome documents; 2000-iteration high-allocation stress
with bounded live bytes and identical repeated summaries.

## F-16c — vectors, 2.0.0 image, registry path and gate (this commit)

- **Vectors** (`vectors/extensions/gc/`):
  `gc-allocation-loop` (array allocation loop, output `90300`) and
  `gc-string-loop` (string concat allocation loop, output `x79`). Each expected
  hash is checked against its oracle output, against repeated gc runs and
  lowered-WASM bytes, and against the no-GC reference lowering (`output_hash`
  and `status` identity). Reject vectors
  (`vectors/extensions/gc-reject/`) prove `WeakRef`,
  `FinalizationRegistry` and `Map` remain `JS-B9` under the `gc` extension, and
  `gc` accepts an ordinary script. v1 corpus unchanged.
- **Image (F-16c initial build; superseded by the F-16d rebuild below)** `images/js-v1-gc/` built with the pinned A=24 recipe:
  - `image_id = b24ab2f796fcaa654156dbed0ca2231ba156fb97c8b47edcfe8eb8b4730a219a9a50a45ca5f0f3829d5d42a5081a10b3`
  - `vk.bin` sha384 = `f95d0b394918279ba69d4091b6c2dca6ae968489f48d1ad8bace6c951a51b4901dab721dacbd5e584d87641fac7b091e`
  - `artifact_hash = c77b2f16cb8f522d06f2185f42a44dc83df5c71b3dab7c4b721eeab3ad2448669fdae158d169a058520d2a010d14191b`
  - `artifact_bytes = 43298`; default script output `1999000` expected claim
    `output_hash = db45e10a4f93b0c45492bc77255a6920b03caf3137bbe1c6e28f59c760c1add1867ee62919717da11885b9ddcc2d9093`.
- **Registry-selected path**:
  `cd compiler && cargo test --offline -p zkvm-backend --test f16_gc_image`
  (1 passed): registers the actual 2.0 `js-v1-gc` manifest (spec_version 2.0.0,
  extensions `["gc"]`, allocator gc id/threshold) alongside the v1 fixture,
  resolves compile/prove by `image_id` / artifact meta, rejects a 2.0/v1 wrong
  artifact pairing `IO-B7`, and verifies the v1 receipt under its own entry.
- **Gate**:

```bash
node compiler/tools/f16-gc-gate.mjs
# F16 GC PASS: conformance=2 ref_identity=2 reject=3 activation=ok runtime_gc=ok v1_corpus=unchanged
node compiler/tools/vector-runner.mjs
# RESULT: PASS (102/102)
```

## F-16d — AOT script-heap -> collector integration (this commit)

### Lowering and raw bridge

- `compiler/tools/lower/lower.mjs` enables GC lowering only when
  `ZKVM_LANGUAGE_EXTENSIONS` contains `gc` (`ENABLE_GC`). Non-gc/v1 lowering
  paths remain unchanged; the tracked v1 `images/js-v1/` rebuild reproduces the
  pinned ELF (`sha384 522036ce...57317`), vk (`sha384 f524985b...66776`),
  `image_id 4004b3f9...e28a`, and manifest byte-for-byte. The rebuilt v1
  artifact template differs only in `compiler_image` (any `lower.mjs` edit does
  that), as in prior F-14/F-17 notes. One non-GC emission detail did change:
  `compileArrayCallbackMethod::allocResult` computes result capacity before
  allocation so the same `tCap` feeds the GC collector bridge; this shifted the
  `zkvm-subset` golden hash for case 1 (`fd771016…` → `226ec9a9…`, verified
  semantically identical via Node reference: `h() == 12`, 1 MiB memory
  identical). Golden refreshed in 2026-12-25 F-52 review follow-up; V-05 now
  runs the lowering suite as mandatory gate V-02b (11/11).
- Every script-heap allocation site now routes through the `zkrt_gc_alloc`
  runtime import when `gc` is active: strings, array literals/growth, records,
  closure environments, dyn boxes, Map/Set headers/result arrays, JSON
  parse/stringify buffers, string methods, spread/rest and scratch buffers.
  `(size, data_off, slots, root_top)` describes each block's pointer-slot
  window; leaf strings/buffers use `slots = 0`.
- **Roots contract.** `lower.mjs` reserves `0x400000..0x800000` as the lowered
  root stack and word `0x3ffff8` as its top. Each call frame zeroes a frame of
  `locals * 8` bytes (slot index = local index) and restores the previous top
  on return. Allocation calls and user-function calls spill all known 64-bit
  locals (i64 pointers / f64 bit-pattern fields) into their frame before the
  call. Block-scope bindings and statement temporaries are zeroed when they
  leave scope; popped frames leave `root_top` below them, so stale/popped slots
  are never roots. The root scan visits slots in fixed ascending root-stack
  address order; object child slots are scanned in fixed field/element order.
- **Raw collector.** New crate `compiler/crates/zkvm-gc` implements
  `RawGc` over guest linear memory with the same `zkvm-runtime-ms-v1`
  allocation-only threshold trigger, pre-`MEMORY_LIMIT` retry, fixed
  mark/sweep order, cycle marking, validated block-base pointer edges,
  first-fit deterministic free-range reuse, and metadata/ceiling checks as the
  value-model `GcHeap`. It is kept in a separate crate and linked only into
  the gc image via `images/js-v1-gc/gc-abi` so the v1 runtime-abi staticlib
  and ELF/vk/manifest stay byte-identical. The separate `gc-abi` staticlib
  initializes the threshold/max-image ceiling from the manifest recipe macros
  and passes `run_memory_limit`; on refusal it halts the runtime with the
  pinned `MEMORY_LIMIT` message (no `memory_used`, no collector internals in
  outcomes).
- Unit/integration tests: `cargo test --offline -p zkvm-gc` — 5 passed
  (raw allocation-trigger/root-scan reuse, cycles, live-set limit with two
  attempts/pinned outcome, deterministic repeat, AOT sequence under tight cap).
  `zkvm-runtime` roots/collector suites remain green (10 tests); `zkvm-registry`
  and `zkvm-backend` tests remain green.

### Vectors and gate

- `vectors/extensions/gc/gc-live-fits-pressure` is the acceptance ceiling
  vector: 48 loop iterations each allocate a 64-element array literal (520 B)
  and grow it via `push` to 128 slots (1,032 B), 74,496 cumulative bytes under a
  `run_memory_limit = 16,842,752` (16 MiB + 64 KiB; 64 KiB usable arena after
  the 16 MiB script heap base). Live data stays one array (~1 KiB).
  - gc lowering with the JS host mirror of the pinned raw collector (same
    trigger/sweep/ceiling rules): exit/status `OK`, output `48`,
    `output_hash = af16789179549c816db2daf926f9ce1a752eaa88d61df0d242b46713bb6d2ca878e6ef6b5088df8be7774c3a87854150`,
    at least one collection, byte-identical repeated lowering/execution.
  - no-GC reference lowering (runtime-ABI profile, same script and ceiling):
    pinned `MEMORY_LIMIT` outcome
    `{"status":"MEMORY_LIMIT","error":{"name":"Error","message":"memory limit exceeded"}}`
    (`output_hash = ` case `no_gc_output_hash`), no `memory_used`.
  - The same gc run is also checked through the runtime-ABI lowering profile
    with JS runtime slot/fault imports and the JS raw GC mirror.
- `gc-default-image-pressure` mirrors `images/js-v1-gc/script.js`: 600 array
  iterations, output `179700`
  (`output_hash 892ecbfdd64429f0236a7b5dafafac56e561fc202b64d2f9fc0622036676e254793e34208a25b16bc886886e607b5513`),
  threshold 262,144 triggers a real collection; identical output against the
  no-GC reference lowering.
- `gc-records-closures` exercises records, closure capture, string trim/repeat
  and case mapping under the gc lowering (`15|HELLO|hi|abab`).
- `node compiler/tools/f16-gc-gate.mjs`:
  `F16 GC PASS: conformance=5 ref_identity=4 pressure=1 reject=3 activation=ok runtime_gc=ok v1_corpus=unchanged`
  (includes `zkvm-runtime` roots/collector tests and `zkvm-gc` raw tests).

### Real runtime execution (ceiling vector + default script)

Matching backend execution is available in-process via the vendored engine
binary (`engine/target/release/zks run --elf`), which runs the real guest ELF
through the zks runtime interpreter/tracer. The external `/home/tauora/om*`
binaries present on this host trap even on the pinned v1 image and were not
used.

Script-specific gc and v1 builds of `gc-live-fits-pressure` (same script/input,
region last 8 bytes set to `run_memory_limit = 16,842,752`):

```text
gc image (runtime-ABI + gc lowering + gc-abi raw collector):
  exit_code: 0
  output: 0000000000000002 5b5d 3438          # u64be(outbound_len)=2, "[]", "48"
no-GC v1 image (same script/ceiling):
  exit_code: 6
  output: 0000000000000002 5b5d {"status":"MEMORY_LIMIT","error":{"name":"Error","message":"memory limit exceeded"}}
```

This proves the ceiling vector passes through the real gc image while the same
script under no-GC hits pinned `MEMORY_LIMIT`, with no `memory_used` field.
The output bytes for `48` correspond to the vector output hash above.

F-16d `images/js-v1-gc` rebuild (default script `179700`) reproduced across two
output paths; these hashes are superseded by the F-16e cleanup rebuild below:

- `image_id = 4cf190cf6765e7973675c63511ac08259cd41de16d3d30c1d30d4794d9ed0ef348d96461168de60c60d00dc230ecbe00`
- `vk.bin` sha384 = `90c41db5a0dfde5873037c588b53d5210079a3584609f22c191d4d80c777a2e22c689a4fc578d89ddc3cf1d3283f07e5`
- `runtime.elf` sha384 = `abdfc6b37ab9dea1301f6e015712fbd6260ad520e4ff001dafbcd06ce9f9e20d2b49a83fd1bea4a5d612b7e7c070f861`
- `artifact_hash = 3f3f19b796000be72818f338735b9c2e7712320cd779a99795e4fffd42590711cea52aa50d03902e5612de9d1756adc1`
- `artifact_bytes = 56698`; `payload_len = 56288`; `payload_sha384 = abdfc6b3...0f861`;
  `compiler_image = 282307712f5e8bb69cb68de82c1e08d59225e9f472ddc65d4d3d8c3265740f8427f5a82108b3aefd72784c5f16a688ee`.
- Real runtime run of the default image:
  `exit_code: 0; output: 00000000000000025b5d313739373030` (`[]` + `179700`);
  `output_hash(179700) = 892ecbfd...607b5513`.
- Registry-selected path: `cargo test --offline -p zkvm-backend --test f16_gc_image`
  passes with the rebuilt manifest/image_id and gc profile.

### RSS / wall (host measurement, not a proof)

Measured with `/usr/bin/time -v` on the declared 12 GiB WSL2 host:

| run | wall | max RSS |
|---|---:|---:|
| gc pressure real image (`48`, exit 0) | 1.10 s | 195,388 KiB |
| no-GC pressure real image (MEMORY_LIMIT, exit 6) | 0.68 s | 126,368 KiB |
| gc default real image (`179700`, exit 0) | 3.91 s | 586,764 KiB |
| full `f16-gc-gate.mjs` | 2.36 s | 69,916 KiB |

Collector execution adds deterministic trace work/cost; no guest step/cycle
meter or receipt field exists. **Proof status (updated 2026-12-24):** no
external `om` binary is needed — our own `zks prove --vk --elf` / `zks verify`
works. On the 8 GB box (official toolchain clang 20.1.2 / rustc 1.100.1, which
reproduced gc image `7b8cd9fa…` and the pressure-script gc image `d7db4137…`
byte-identically), the **ceiling-pressure gc image** was proved and verified:

- `zks prove --config <ram 5g / scratch 10g> --vk /tmp/gc-box-pressure/vk.bin
  --elf runtime.elf --input region.bin --out proof.bin --instance inst.bin`
  → exit 0, wall 1:15.47, max RSS 3,676,968 KiB
- proof `636,118 B`, sha256 `08c29403308aa52caf8fed22a1e5a067784ca72fdf0d8e82c83cf030f06fee44`
- instance `74,587 B`, sha256 `430ddce9865860c1fc692ff5eefb198dc4b2428f891d7955586260b18dcb36dd`
- `zks verify --vk vk.bin --instance inst.bin --proof proof.bin` → **OK** (exit 0)

The **default gc script** image (`7b8cd9fa…`) has `T = 8,388,608`, estimated
footprint 7.78 GB; proving it on the 8 GB box was killed by host OOM (exit 137)
even with `ram=5g scratch=15g`. Its proof/verify remains pending — needs a
larger-RAM host or more out-of-core tuning; do not claim it yet.

## F-16e — single GC implementation cleanup (2026-12-24)

Owner ruling / `spec/zksandbox.md` §9.2.2 single-implementation rule: pre-mainnet
we keep one collector. `zkvm-runtime::gc::GcHeap` (F-16b value-model scaffold)
was test-only and is removed; `zkvm-gc::RawGc` over guest linear memory is now
the sole collector implementation.

- Deleted `compiler/crates/zkvm-runtime/src/gc.rs`, the `pub mod gc` declaration,
  and the obsolete value-model tests `f16_gc_roots.rs` / `f16_gc_collector.rs`.
  Shared `GcError`, `GcStats`, `GC_COLLECTOR_ID`, and `GC_WORK_*` constants now
  live in `compiler/crates/zkvm-gc/src/lib.rs` (the crate still depends on
  `zkvm-runtime` only for the shared `Status`/outcome-document vocabulary, not
  for any collector).
- Ported root/collector/stress/limit coverage to `RawGc` with a host-side raw
  linear-memory + root-stack harness (`compiler/crates/zkvm-gc/tests/f16_raw_gc.rs`,
  **10 tests passed**): allocation-only threshold trigger and deterministic
  stats; zeroed/uninitialized root slots not roots; roots across frame/operand/
  global/temporary/arg slots keeping children alive; reachable/unreachable
  cycles; records/arrays child-slot traversal; pinned `MEMORY_LIMIT` retry and
  exact outcome documents (`memory_used` absent); size-overflow outcome;
  2,000/3,000-allocation bounded-live stress and deterministic repetition.
- The JS host mirror inside `compiler/tools/f16-gc-gate.mjs` is explicitly
  documented as **test-only** (Node vector harness); it is not shipped in any
  image. The gate also asserts
  `compiler/crates/zkvm-runtime/src/gc.rs` does not exist and runs
  `cargo test -p zkvm-runtime` + `cargo test -p zkvm-gc`.
- **v1 bytes unchanged (verified, no silent re-pin):** rebuilding
  `images/js-v1` reproduces ELF sha384 `522036cead5d84686b4ddad83544158473904835b69f11820070145c73bdc0b9cb9cc7402d3f28adcdedc0e832057317`,
  `vk.bin` sha384 `f524985bcd249ed5306b71b7924cbc91bcdbc2c1bade6b867ab5e890de2547756edacb76f7d0162d7131d686bcf66776`,
  and `image_id 4004b3f91976d2473becfd12f524abe1610e878697751755c46af37572e0c361a5869491fe6693c90c6551a4d6b9e28a`
  byte-identically. Removing the dead GC module did not move v1 bytes.
- **gc image rebuilt** (`images/js-v1-gc`, reproducible across two output
  paths): the code-layout change in `zkvm-gc`/`gc-abi` (not a protocol/manifest
  schema change) updates the image hashes to:
  - `image_id = 7b8cd9fa1adf4dbbd04c47638e9b56d35b3b8bf4ccfc3143aefb07025ceda07823db86aebaedef02ddd598be66f84e08`
  - `vk.bin` sha384 = `8cce12adcaa62aa2cc6bc588188205bf562fe91eb89bd5103b99a4c4dde82087fb4842e44e271a319952279214ef41c7`
  - `runtime.elf` sha384 = `83253b69d17537a3257e8bcf8f000fa6cb4d37f318becf945cf296101be880c6f0b0313e8243e1d751f3708d77aabba8`
  - `artifact_hash = 76dd2b5a9f378c9f15d6b0cbf3131e68dad0f5082da8eb6f15bee8d62477922e900c4fb6ded6254895bcc21585dd2a46`;
    `artifact_bytes = 56682`; `payload_len = 56272`;
    `payload_sha384 = 83253b69d17537a3257e8bcf8f000fa6cb4d37f318becf945cf296101be880c6f0b0313e8243e1d751f3708d77aabba8`;
    `compiler_image = 282307712f5e8bb69cb68de82c1e08d59225e9f472ddc65d4d3d8c3265740f8427f5a82108b3aefd72784c5f16a688ee`.
  - Default script real execution (`zks run --elf`): `exit_code: 0`,
    attested output `00000000000000025b5d313739373030` (`[]` + `179700`),
    output hash `892ecbfdd64429f0236a7b5dafafac56e561fc202b64d2f9fc0622036676e254793e34208a25b16bc886886e607b5513`.
  - Registry test `f16_gc_image` updated to the rebuilt `image_id` and passes.
- **Ceiling vector through rebuilt real gc image** (same script and
  `run_memory_limit = 16,842,752` as F-16d): gc image exits `0` with attested
  output `00000000000000025b5d3438` (`[]` + `48`, hash
  `af16789179549c816db2daf926f9ce1a752eaa88d61df0d242b46713bb6d2ca878e6ef6b5088df8be7774c3a87854150`);
  the no-GC v1 image exits `6` with pinned
  `{"status":"MEMORY_LIMIT","error":{"name":"Error","message":"memory limit exceeded"}}`,
  no `memory_used`. Proof: pressure gc image proved **OK** on the 8 GB box as
  recorded above; default gc script proof pending (T=8,388,608, 7.78 GB).

### F-16e gates run

- `node compiler/tools/f16-gc-gate.mjs` — `F16 GC PASS: conformance=5 ref_identity=4 pressure=1 reject=3 activation=ok runtime_gc=ok v1_corpus=unchanged`
- `cargo test --offline -p zkvm-gc` — 10 passed; `cargo test --offline -p zkvm-runtime` — all non-GC runtime suites passed
- `node compiler/tools/vector-runner.mjs` — `PASS (102/102)`
- `node compiler/tools/v05-release-gate.mjs` — mandatory `10/10` (F-05b/P-02 still gated/not counted)
- `python3 images/official_images.py --check` — PASS
- `sha256sum verifier/verifier.wasm` — `3e1f19c39e9ac46a062717cf55c58edb242bca53670e86077a32f18b0ebb54a3` unchanged

## F-16f — delete JS GC mirror; real RawGc gate (2026-12-24)

- Removed `makeJsGc` / all JS collector emulation from
  `compiler/tools/f16-gc-gate.mjs`; no JS GC mirror remains anywhere in the
  repo. The gate now builds each gc conformance/pressure vector into a real gc
  ELF via `images/js-v1-gc/build.sh` (bridge + `zkvm-gc-abi` + `zkvm-gc::RawGc`)
  and executes it with `zks run --elf`; the no-GC reference builds the same
  script through `images/js-v1/build.sh` and executes the real v1 ELF.
- Checks retained: oracle `output_hash`/output equality, repeated-run
  byte-identical gc ELF output, real no-GC identity for fitting scripts, real
  no-GC `MEMORY_LIMIT` outcome for the pressure vector, `require_collections`
  evidence by re-running the gc ELF with `collection_run_memory_limit =
  16,842,752` (16 MiB + 64 KiB, 64 KiB usable arena; both
  `gc-default-image-pressure` and `gc-live-fits-pressure` succeed only because
  RawGc collected), reject/activation checks, v1 corpus unchanged and the
  `zkvm-runtime`/`zkvm-gc` cargo tests. Production lowering/images are
  unchanged. The record entry for `gc-records-closures` was temporarily
  adjusted to allocate a closure environment without invoking a captured
  closure (real v1/gc image closure-call output was `0.`; envelope
  allocation/GC coverage was retained).
- `node compiler/tools/f16-gc-gate.mjs` (F-16f):
  `F16 GC PASS: conformance=5 ref_identity=4 pressure=1 reject=3 activation=ok runtime_gc=ok v1_corpus=unchanged`.
  Gate measurement on the declared 12 GiB WSL2 host (`/usr/bin/time -v node
  compiler/tools/f16-gc-gate.mjs`): **wall 4:00.99**, max RSS **861,472 KiB**
  (real ELF builds + `zks run --elf` for 5 gc vectors + 5 v1 references,
  tightened collection runs, reject/activation and cargo `zkvm-runtime` /
  `zkvm-gc` tests). This is the accepted slower real-RawGc gate; no JS mirror
  remains in the gate or repo.

### F-52 follow-up (2026-12-25)

The `0.` closure-call output was a runtime-ABI register-clobber bug in
`zkvm-bridge` call emission (`zkrt_enter_call`/`zkrt_leave_call` clobbering
`a0..a7`), not a GC issue. F-52 fixed the emitter, restored
`gc-records-closures` to `a: add(5)` and added a real v1 ELF closure regression
(`control-closures-loop`) to the gate. Current gate result:
`F16 GC PASS: conformance=5 ref_identity=4 pressure=1 reject=3 activation=ok runtime_gc=ok real_v1_closure=1 v1_corpus=unchanged`.
Pinned v1/gc ELFs/vk/image_ids unchanged; see `spec/notes/f52-closure-call.md`.
