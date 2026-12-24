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
- **Image** `images/js-v1-gc/` built with the pinned A=24 recipe:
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

### Scope boundary / residual (explicit)

The pinned collector and all stress/limit/root/cycle checks are implemented and
passing in the `zkvm-runtime` GC heap, and the 2.0.0 `gc` manifest/allocator
image is built, validated and registry-dispatched. However, the AOT lowered
script heap in `compiler/tools/lower/lower.mjs` still allocates script objects
from its monotonic linear-memory bump pointer and does not yet spill lowered
frame/operand roots into the collector. Thus the default `images/js-v1-gc`
script (which fits the 64 MiB packaged ceiling) does not itself trigger a
collection; true "live set fits while cumulative allocation exceeds the
ceiling" execution through the AOT script heap remains open (tracked in
`TASKS.md` as an F-16 residual). No `om` backend binary is present in this
workspace, so no new `om run`/proof claim is made for the gc image.
