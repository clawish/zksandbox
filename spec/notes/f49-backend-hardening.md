# F-49 — internal backend fork hardening (NOT an independent audit)

**Status:** DONE 2026-12-24 (internally hardened; **not independently audited**).
**Type:** internal robustness/soundness hardening + adversarial tests +
evidence. **This is not an independent audit.**
The independent audit/validation milestone is F-50 (`spec/zksandbox.md` §9 OQ 5);
OQ 5 stays **OPEN** pending F-50. No wire/receipt/circuit/layout/manifest/image
or verifier-semantics change is intended; the pinned verifier wasm
(`3e1f19c3…ebb54a3`) is preserved.

## F-49a — inventory + threat model

### Scope and component map

Trusted/verifier path (inside the pinned verifier wasm dependency graph;
source frozen for this task to keep `verifier.wasm` byte-identical):

| component | spec role | trust / boundary notes |
|---|---|---|
| `engine/crates/zks-field` | §3.1/§3.4 `GF(2^128)` arithmetic, `K` encodings | parser-independent; SIMD CLMUL accelerators are `unsafe` and must equal portable mul |
| `engine/crates/zks-transcript` | §3.4 domain-separated hashing/transcript (SHA-256/384/512, SHA3-256) | hash implementations; aarch64 SHA path is `unsafe`; challenge order is transcript law |
| `engine/crates/zks-elf` | §3.1/§3.5 ABI params, ELF loader, region encode/decode, program digest | parses attacker-supplied ELF/region bytes; must reject malformed input without panics |
| `engine/crates/zks-format` | §3.1/§3.3/§12 encodings/decoders for ZKSV/ZKSI/ZKSP | parses attacker-supplied vk/instance/proof blobs; `Reader` bounds lengths before allocation |
| `engine/crates/zks-isa` / `zks-circuit` | §4.3 RV64IM execution, c6 circuit/witness | prover/verifier circuit; asserts are programmer invariants after validation |
| `engine/crates/zks-memcheck`, `zks-mosaic`, `zks-pcs`, `zks-router`, `zks-spartan`, `zks-sumcheck` | §3.3 proof verification (Twist/Shout/one-hot/Mosaic/PCS/Spartan/Router/sum-check) | check decoded proof shapes; `VerificationError` contract; internal `assert!` sites are programmer checks |
| `engine/crates/zks-protocol` | shared keygen/derivation/params/soundness ledger | verifier-safe shared helpers; no prover crate dependency in verifier graph |
| `engine/crates/zks-verifier` | §3.4 strict verifier and bool verifier | `verify` catches sub-verifier panics as rejection; byte decoders bound input; pinned wasm frozen |
| `compiler/crates/zkvm-receipt` | §3.3/§3.5 receipt, attested envelope, canonical JSON, region, JSON Schema checks, host budget | parses attacker receipt/output/region/manifest bytes; canonical parser is hand-written |
| `verifier/` (`verifier.wasm` + wrapper) | F-08 browser/Node verifier binding | wasm ABI FFI surface; `verify_seal` combines receipt rules + pinned backend verifier; pinned bytes unchanged |

Host/backend path (outside verifier wasm dependency graph; hardening allowed
without touching pinned wasm):

| component | spec role | trust / boundary notes |
|---|---|---|
| `engine/crates/zks-prover` | prover/keygen/execute, host memory manager | host-run; ELF/vk/input from host caller; `hostmem` owns process-wide allocator unsafe code |
| `engine/crates/zks-sdk` | safe host SDK boundary (`guard` catches sub-crate panics) | maps malformed inputs/prover errors to `SdkError`, never panics on user input |
| `engine/crates/zks` | host CLI, bundle parser, policy/preflight, config | parses untrusted `.zks` bundles/scripts/ELFs/inputs; enforces §4.4 CLI contract |
| `compiler/crates/zkvm-backend` | F-05c boundary + F-19 registry adapter | pins profile (`IO-B8`), maps backend errors to out-of-model; registry verify adapter |
| `compiler/crates/zkvm-registry` | F-19 immutable image registry/dispatch | parses untrusted manifests/artifacts/regions; keyed by self-hash `image_id`; no default fallback |
| `compiler/crates/zkvm-runtime` / `zkvm-bridge` | guest runtime/compiler (not backend circuit) | separately V-04 fuzzed; only `unsafe` copy helpers in runtime |

### Attacker-controlled inputs and trust boundaries

- **Verifier boundary:** receipt bytes, minimal attested output bytes, artifact
  bytes, bound input region bytes, and (outside the pinned-trusted image) image
  manifest/verifying-key bytes. Proof bytes are decoded only after length,
  magic, `log_t`, and profile/shape checks. Reject taxonomy is `VR-B1…VR-B9`
  plus `IO-B8`; malformed bytes must never panic or abort the wasm instance.
- **Prover/SDK boundary:** arbitrary ELF bytes, malformed vk/instance/proof
  blobs, malformed/mutated in-memory proof structs, arbitrary input bytes, and
  invalid parameters. The SDK `guard` converts sub-crate panics to
  `SdkError::Internal`; raw prover APIs document programmer-error panics.
- **CLI boundary:** `.zks` bundle member lengths/ordering/magics, manifest
  canonical JSON/schema fields/limits, artifact meta, ELF bytes, inputs, config
  files, paths. Bundle/manifest validation must reject malformed or
  out-of-contract inputs before executing/proving, with no proof/receipt.
- **Host/registry boundary:** manifest names must match pinned profile
  (`ligerito`, `provable-120`, `sha384`, `r=2`, `t=0`); unknown image IDs and
  malformed artifacts/regions reject explicitly (`IO-B4/B7/B8`, `VR-B3`).
- **Pinned-verifier boundary:** manifest/artifact bytes are supplied by the
  host/embedding environment and are trusted only as bound inputs; pinned
  verifier wasm bytes are fixed (F-08 deterministic rebuild hash).

### `unsafe` inventory

Counts are by source lines in `src/` (comments excluded where noted):

- `engine/crates/zks-field/src/lib.rs` — 10 unsafe sites: x86-64 `pclmulqdq`
  (`clmul128_x86_64`, `_mm_storeu_si128`) and aarch64 PMULL
  (`clmul128_aarch64`) fast paths selected by `cfg(target_arch/feature)`;
  every path is gated and tested against portable `mul_portable` in unit tests.
- `engine/crates/zks-transcript/src/sha256.rs` — 5 unsafe sites: aarch64 SHA-256
  compression intrinsic path, cfg-gated at compile target/feature.
- `engine/crates/zks-prover/src/hostmem.rs` — 56 unsafe lines: POSIX
  `open/ftruncate/mmap/close/unlink/munmap/statfs/statvfs/sysconf` wrappers,
  aligned `BigHeader` mapping metadata, and the global allocator hooks.
  Alloc/dealloc/realloc/alignment/pool cap/tmpfs paths have unit tests; fixed
  header reserve & bounds checks are documented at each unsafe block.
- `engine/crates/zks-prover/src/memtrace.rs` — GlobalAlloc/`getrusage` unsafe
  FFI wrapper; only counters + fixed `write(2)` fatal path, no client data.
- `compiler/crates/zkvm-runtime/src/lib.rs` — 2 `copy_nonoverlapping` unsafe
  copies for guest memory/slot copies (runtime V-04 fuzzed; outside verifier).
- `verifier/src/lib.rs` — 2 unsafe lines in `zks_alloc/zks_free` and
  `from_raw_parts` wasm ABI wrappers; pinned wasm frozen in F-49. The JS wrapper
  passes valid pointers/lengths and catches null-length slices. (Any hardening
  here would change pinned `verifier.wasm` or semantics; recorded as residual
  FFI assumption, not changed.)

All other engine/compiler/verifier crates have no `unsafe` blocks.

### Panic/assert/deserialization inventory

- **External decoders (`zks-format`, `zks-elf`, `zkvm-receipt`,
  `zkvm-registry`, CLI bundle)** were scanned for `unwrap/expect/panic/assert`
  and allocation-before-length-check. Findings:
  - `zks-format` `Reader` checks bounds before allocation/slicing; its
    `decode_proof`/`decode_vk`/`decode_instance` are total on byte input (fixed
    shape/remaining checks; `expect` only on statically sized slices).
  - `zks-elf::load` bounds header/program-header table/segment lengths with
    checked arithmetic and rejects canonical/code-shape violations; no panic
    found in seeded mutated ELF probes.
  - `zkvm-receipt::canonical` is a bounded-depth (≤64) recursive parser with
    explicit UTF-8/escape/number/key-order checks; `parse_canonical`,
    `Receipt::parse_canonical`, `Artifact::parse`, `InputRegion::parse` did not
    panic on random/mutated probes.
  - `zkvm-registry::parse_and_validate_manifest` checks top-level/language/
    backend/limits/slots/precompiles/allocator/tables shapes and vk profile
    header; no panic found in mutated/random probes.
  - `zks CLI` `bundle::decode_bundle` rejects bad magic/count/order/length/
    truncation/trailing bytes; member magics are checked immediately.
- **Intentional programmer-error asserts/panics** remain in inner math/proof
  crates (`zks-memcheck`, `zks-mosaic`, `zks-pcs`, `zks-router`,
  `zks-spartan`, `zks-sumcheck`, `zks-circuit`, `zks-isa`, `zks-field`,
  `zks-transcript`) for violated preconditions (e.g. malformed in-memory
  structs, wrong matrix/point shapes). Byte decoders validate shapes before
  calling them; `zks-verifier::verify` wraps panic as rejection, and
  `zks-sdk` wraps all public APIs with `guard`. Residual: the pinned wasm
  wrapper uses `catch_unwind` around `verify_seal`, but the verifier crate's
  `panic = "abort"` release profile means a true panic would trap rather than
  return a code; F-49b adds adversarial coverage to keep malformed byte inputs
  on the error path (not a panic) without changing pinned wasm bytes.
- **CLI bundle/manifest validation gap found (priority P1):**
  `validate_bundle` in `engine/crates/zks/src/main.rs` validates member magics,
  vk/profile and artifact payload, but does not validate the manifest `v`,
  language/limits positivity/coherence (`max_image_memory_bytes <= 2^(A+3)`),
  `backend.ram_log_words == vk.abi.ram_log_words`, closed slots/precompiles or
  the `max_input_bytes` boundary. A crafted bundle with
  `limits.max_image_memory_bytes = 0` was accepted and produced a proof/receipt
  with `run_memory_limit = 0` (violates §1.1/§3.5 `IO-B5` boundary contract).
  Also no `max_input_bytes` (`IO-B6`) check before executing/proving. Priority:
  fix in F-49c with adversarial tests.

### Dependencies and licenses (workspace audit)

`cargo metadata --offline --locked` package/license census (2026-12-24):

| workspace | packages | license expressions |
|---|---:|---|
| `engine` | 46 (27 registry, 19 path) | `MIT OR Apache-2.0` (39), `MIT` (4), `Unlicense OR MIT` (1), `(MIT OR Apache-2.0) AND Unicode-3.0` (1), `MIT/Apache-2.0` (1) |
| `compiler` | 53 (27 registry, 26 path) | `MIT OR Apache-2.0` (38), `MIT` (12), `Unlicense OR MIT` (1), `(MIT OR Apache-2.0) AND Unicode-3.0` (1), `MIT/Apache-2.0` (1) |
| `verifier` | 33 (16 registry, 17 path) | `MIT OR Apache-2.0` (28), `MIT` (4), `MIT/Apache-2.0` (1) |

All observed dependencies are permissive (MIT/Apache-2.0/Unicode-3.0/Unlicense);
no GPL/AGPL/unknown-license crate; no git dependencies; all registry crates are
pinned by `Cargo.lock`. `cargo-deny` is not installed in this environment;
F-49c records a deterministic offline `cargo metadata --locked` license/registry
audit script equivalent + SBOM/provenance notes.

### Findings and priorities (reported before code changes)

| id | priority | finding | decision |
|---|---:|---|---|
| F49-1 | P1 | CLI `validate_bundle` accepts manifest limits `0`/invalid `v`/profile ABI mismatch and does not enforce `max_input_bytes` (`IO-B5`/`IO-B6` boundary violations; crafted bundle proved with `run_memory_limit = 0`) | **fix in F-49c**; add adversarial tests in F-49b |
| F49-2 | P1 | `zkvm-backend/src/registry.rs` verify adapter requires `log_t ∈ 7..=40`, rejecting valid minimum-size `T=64` (`log_t=6`) proofs that wasm/host verifier and spec `T≥64` accept | **fix in F-49c**; regression/cross-verifier test in F-49b |
| F49-3 | P2 | Manifest/artifact/registry adapters do not fully decode vk/profile at registry insertion (only header checks by design; backend/verifier rejects later) | record as defense-in-depth/deferred; cross-verifier tests ensure rejects |
| F49-4 | P2 | `verifier/src/lib.rs` wasm FFI `from_raw_parts` assumes valid JS-passed pointers/lengths (null+len>0 would be UB from a hostile wasm host) | record residual FFI assumption; **not changed** because pinned wasm bytes/semantics frozen in F-49; JS wrapper enforces allocation pointers |
| F49-5 | P3 | Inner crates retain deliberate `assert!/unwrap/expect` on programmer-precondition violations; malformed byte paths should never reach them | document + add seeded byte/memory mutation tests in F-49b; no blanket assert removal |
| F49-6 | P3 | `hostmem` allocator `unsafe` fallback on corrupted `BigHeader` magic delegates to `System.realloc/dealloc`; normal allocations always carry valid header magics; impossible through safe API | document invariant + unit coverage; no change without allocator redesign |

F-49b adds deterministic adversarial/fuzz tests for the parser/verifier/prover/
registry/bundle boundaries and cross-verifier checks. F-49c fixes F49-1/F49-2,
adds the dependency/license check script + SBOM/provenance notes, records full
gate evidence, and updates TASKS/PLAN/OQ 5 wording without claiming an audit.


## F-49b — adversarial/fuzz tests (committed, deterministic, bounded)

Added offline deterministic adversarial coverage across the verifier, SDK,
registry/receipt/artifact parsers, backend adapter and CLI bundle boundary (no
verifier semantics weakened):

- `engine/crates/zks-verifier/tests/f49_adversarial.rs` — seeded proof-byte
  mutations (truncation/extension/bit flips, all 256 `log_t` header values,
  garbage), vk/instance/ELF parser mutations and 32 malformed in-memory proof
  mutations through both `verify` and `verify_strict`; panic-free and
  deterministic rejects; valid proof still accepts.
- `engine/crates/zks-sdk/tests/sdk.rs` — `f49_sdk_malformed_prover_inputs_are_errors_not_panics`:
  truncated/mutated ELFs, random garbage buffers, malformed vk/instance/proof
  blobs and bit flips through the public SDK boundary; deterministic `SdkError`
  results, no panic.
- `compiler/crates/zkvm-registry/tests/f49_hardening.rs` — manifest rule-ID
  matrix (`IO-B4/B5/B7/B8`), artifact/region/receipt boundaries, `validate_entry`
  pairing/self-hash rejects, and 200 seeded parser mutations with deterministic
  repeat results and no panic.
- `compiler/crates/zkvm-backend/tests/f49_adversarial.rs` — registry-adapter
  verify rejects with pinned `VR-B*`/`POLICY-T` rules on malformed receipt,
  image_id, artifact, region and output cases; valid `T=64` fixture acceptance
  and policy boundary (regression for F49-2).
- `engine/crates/zks/tests/cli.rs` — malformed bundle framing/member-magic/name
  rejects (F-49b) plus manifest schema/limits/ABI/input-boundary regression
  cases (F-49c).

## F-49c — fixes, dependency audit and evidence

### Fixes

- **F49-1 (fixed):** `engine/crates/zks/src/main.rs` `validate_bundle` now
  validates the full manifest schema/limits used by the CLI (§3.1/§8.1):
  `v=1`, exact top-level/language/backend keys, pinned profile names,
  `backend.ram_log_words == vk.ABI A` in `3..=28`, language `js`/`floats=true`/
  spec version and sorted allowed extensions + `libm` pairing, positive limits,
  `max_call_depth <= u32::MAX`, `max_image_memory_bytes <= 2^(A+3)` (so
  `run_memory_limit` is positive), closed v1 `slots`, allowed deduplicated
  `precompiles`, allocator/gc pairing, softfloat/tables fields, artifact size
  vs `max_artifact_bytes`, and public-input `max_input_bytes` (`IO-B6`) before
  region build/trace/prove in `run`/`prove`/`prerun`. Valid bundles unchanged;
  a crafted zero-limit bundle can no longer prove or produce a
  `run_memory_limit=0` receipt.
- **F49-2 (fixed):** `compiler/crates/zkvm-backend/src/registry.rs`
  `verify_entry_with_policy` now accepts `log_t ∈ 6..=40` (minimum padded
  `T=64`, matching wasm/host verifier and spec) instead of `7..=40`; the `ok`
  fixture regression and policy `Some(64)`/`Some(63)` tests pass.

### Dependency/license audit + SBOM

`cargo-deny` is not installed in this environment; `scripts/check-deps.py`
provides the documented equivalent offline check using
`cargo metadata --offline --locked` for `engine`, `compiler`, `verifier`:
rejects missing/non-allowlisted licenses (`MIT`, `Apache-2.0`, `Unicode-3.0`,
`Unlicense` combinations only) and any non-crates.io, non-path source, and emits
the per-package provenance inventory `spec/notes/f49-sbom.txt`
(132 workspace-package records: engine 46 = 27 registry + 19 path, compiler
53 = 27 + 26, verifier 33 = 16 + 17). All package licenses are permissive; no
git/alternate-registry dependency. Provenance remains `engine/PROVENANCE.md`
(open-magnetar fork lineage, dual MIT/Apache-2.0 engine; compiler MIT; verifier
MIT) and the generated SBOM records locked versions/licenses per workspace.

### Gate evidence (2026-12-24)

- `python3 scripts/check-deps.py --write spec/notes/f49-sbom.txt`: PASS
  (46/53/33 packages; all licenses allowlisted; no non-crates.io/path sources).
- `cargo test --release --offline -p zks-verifier`: PASS (f49_adversarial 3
  new tests + existing verifier/fuzz/vector suites).
- `cargo test --release --offline -p zks-prover`: PASS (25 tests: 6 hostmem +
  18 protocol + 1 vector).
- `cargo test --release --offline -p zks-sdk --test sdk`: PASS (9 tests,
  including F-49b malformed prover inputs).
- `cargo test --release --offline -p zks --test cli`: PASS (9 tests,
  including malformed bundles and manifest/input regressions).
- Compiler tests: `cargo test --offline -p zkvm-receipt`, `-p zkvm-registry`,
  `-p zkvm-backend` (including F-49b/F-49c adversarial and regression tests):
  PASS.
- `node compiler/tools/vector-runner.mjs`: PASS 102/102.
- `node compiler/tools/v05-release-gate.mjs`: PASS mandatory 10/10; F-05b and
  P-02 remain explicitly GATED/PENDING (not counted as passed).
- F-08 deterministic verifier build unchanged: `verifier/verifier.wasm`
  sha256 `3e1f19c39e9ac46a062717cf55c58edb242bca53670e86077a32f18b0ebb54a3`
  (756,004 B); no verifier-dependency crate source was changed in F-49.
- No wire/receipt/circuit/layout/manifest/image/verifier-semantics change.

### Residual items / non-claims

F49-3 (registry only header-validates vk; backend/verifier rejects later),
F49-4 (wasm FFI pointer/length assumption in pinned wrapper), F49-5
(programmer-error asserts in inner proof crates behind validated byte decoders)
and F49-6 (allocator corruption fallback invariant) remain documented residual
risks/decisions; no contract change was made for them. **Internal hardening is
not an audit:** OQ 5 stays OPEN pending the independent F-50 audit/validation
milestone.
