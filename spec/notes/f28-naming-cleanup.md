# F-28 — backend naming cleanup (`om-*` → `zks-*`, `om` → `zks`) and RV64IM surface alignment

**Status:** DONE 2026-12-21 (slices F-28a–F-28d). Surface/naming/docs/CLI-metadata
task only: no protocol/layout/circuit/witness/wire/receipt/`backend.id`/image-ID
change. Owner ruling recorded in `spec/zksandbox.md` changelog 2026-12-21 (a).

## F-28a — audit and naming decisions

The audit covered active `om`/`om-*`/`om_*`, `Open Magnetar`/`open-magnetar`,
"Open Magnetar host tool", `strict RV64I`, `OM_*` environment variables and
Clawish/upstream repository metadata across `backend/`, `compiler/`, `verifier/`,
`images/`, `.github/`, `docs/`, root `README.md`, `tasks/`, `spec/` and `probes/`.
It separated:

1. **Active tool/crate/package identifiers to rename**: the 17-crate backend
   engine family, host binary, help/usage/README strings, Cargo dependency
   names/imports, build/test/CI invocations, active environment variables,
   package metadata and active docs;
2. **Protocol/backend constants to keep**: `backend.id="rv64im"` and historical
   `"rv64i"` pins, manifests, receipt-v2 fields, hash domain separators
   (`openmagnetar/transcript/v1`, `openmagnetar/zkvm/v1`,
   `openmagnetar/transparent-G/v1`, `openmagnetar/vk/v1`,
   `open-magnetar/program/v1`), old pinned RV64I manifests and opaque
   test-vector transcript labels (`om/test`, `om/sc`, etc.);
3. **Historical/legal lineage to keep**: root `LICENSE`, backend
   `LICENSE-APACHE`/`LICENSE-MIT`, `backend/PROVENANCE.md`, historical
   `spec/notes/` evidence/probe results, `spec/zksandbox.md` historical
   changelog rows, historical task entries, and the historical upstream
   protocol-spec notes under `backend/docs/spec/` (including `[OM-choice]`
   notation).

No Clawish/claw branding exists in active identifiers/package metadata. The
upstream `repository = "https://github.com/Lulzx/open-magnetar"` metadata and
all per-crate `repository.workspace = true` keys were removed rather than
replaced with a guessed URL.

## F-28b/c — exact rename map and updated surfaces

### Rust workspace (17 crates, directories/packages/imports)

| before | after |
|---|---|
| `backend/crates/om-field` (`om-field`, `om_field`) | `backend/crates/zks-field` (`zks-field`, `zks_field`) |
| `om-transcript` | `zks-transcript` |
| `om-sumcheck` | `zks-sumcheck` |
| `om-pcs` | `zks-pcs` |
| `om-mosaic` | `zks-mosaic` |
| `om-spartan` | `zks-spartan` |
| `om-memcheck` | `zks-memcheck` |
| `om-router` | `zks-router` |
| `om-isa` | `zks-isa` |
| `om-circuit` | `zks-circuit` |
| `om-elf` | `zks-elf` |
| `om-format` | `zks-format` |
| `om-protocol` | `zks-protocol` |
| `om-prover` | `zks-prover` |
| `om-verifier` | `zks-verifier` |
| `om-sdk` | `zks-sdk` |
| `om` (binary crate) | `zks` (package/binary `zks`) |

Compiler/runtime crate names (`zkvm-*`) are unchanged. `backend/Cargo.toml`,
all crate `Cargo.toml`s, `Cargo.lock`s, Rust `use`/path identifiers, tests,
examples and comments were updated. `compiler/crates/zkvm-backend` and
`verifier/Cargo.toml` now depend on `zks-sdk`/`zks-format`/`zks-transcript`/
`zks-verifier`; `verifier/dep-check.mjs` checks no `zks-prover`/`zks-sdk` and
the verifier-safe `zks-protocol` dependency. The host CLI is now:

```
zks keygen|prove|verify|run
```

with updated usage/help text (`zks — zksandbox backend host tool (RV64IM/c6)`)
and **no `om` compatibility alias/shim** (per owner ruling).

### Scripts, tests, env, CI, docs

- `images/*/build.sh`: backend env/path `OM`/`target/release/om` →
  `ZKS`/`target/release/zks`; `package.py` artifact magic unchanged
  (`ZKSBART`).
- `images/*/test*.py`, `images/js-v1/test_runtime_integration.py`: `ZKS` env
  and `zks run`; active READMEs use `zks keygen/prove/verify/run` and
  `ZKS_TRACE=1`.
- `verifier/{v01-e2e.mjs,fixtures/gen_fixtures.py,dep-check.mjs,bundle-scan.mjs,README.md}`:
  `ZKS` env/path, `zks` commands/verifier crate names, current V-01 evidence key
  `om_verify` → `zks_verify`, forbidden prover markers `zks-prover`/`zks-sdk`.
- `compiler/tools/{v05-image-repro.mjs,v05-release-gate.mjs,v05-verifier-matrix.mjs}`:
  `ZKS` env/path and crate names; `compiler/crates/zkvm-bridge/tests/*`
  `ZKS_BACKEND_DIR`/`target/release/zks`; `zkvm-runtime/hello/measure_cycles.py`
  `ZKS`; `zkvm-backend`/`zkvm-registry` comments updated.
- `.github/workflows/ci.yml`: builds `-p zks`, no `om-prover`/`om-sdk` text,
  stale `102/102` comment corrected to `100/100`.
- `backend/README.md` rewritten as the standalone RV64IM/c6 `zks-*` backend
  README (layout/cost/precompiles/guest/CLI truth; no "strict RV64I" or
  "Open Magnetar host tool"). Root `README.md` updated for current RV64IM
  agent/cost wording, layout (`backend/` + `zks`), current status and `zks`
  quickstart; `docs/overview.md` updated to `zks`/`zks-*` and current status.
  Active `backend/docs/{BENCHMARKS,VALIDATION}.md` commands/crate names
  updated; `BENCHMARKS.md` marked as historical upstream/fork measurements;
  `backend/docs/spec/README.md` marked historical upstream protocol notes and
  guest-ABI references updated to `zks` names. Root/backend license and
  provenance files left intact (legal lineage).
- Environment diagnostics renamed: `OM_TRACE` → `ZKS_TRACE`,
  `OM_TRACE_LAYOUT` → `ZKS_TRACE_LAYOUT`, `OM_FORK_DIR` → `ZKS_BACKEND_DIR`.
- Guest example tooling (not part of the 17 engine crates but active guest
  identifiers): `guest/rt/om.h` → `guest/rt/zks.h`; C helpers
  `om_input_len`/`om_input`/`om_read_u64`/`om_write`/`om_write_u64` →
  `zks_*`; `om-guest`/`om-guest-fib` → `zks-guest`/`zks-guest-fib`;
  `om_main` → `zks_main`; `_om_panic` → `_zks_panic`; `OM_H` → `ZKS_H`;
  `OM_ZERO_BSS` → `ZKS_ZERO_BSS`; Rust custom target JSON
  `riscv64i-open-magnetar-none-elf.json` → `riscv64i-zks-none-elf.json`
  (`vendor: "zksandbox"`). The example target still uses the RV64I-compatible
  subset (no M ops); the production backend is RV64IM.
- Python reference package: `backend/reference/openmagnetar` →
  `backend/reference/zksref`; imports/tests/generator scripts, reference
  README and Rust doc comments now point to `reference/zksref`; its protocol
  domain strings (`openmagnetar/...`, `open-magnetar/program/v1`) are unchanged.

## Unavoidable differences and unchanged identities

- **Images/proofs:** rebuilding `images/js-v1` with the new `zks` binary
  (default tracked-manifest check) reproduces the exact F-26.6 identity:
  `image_id=f7bd23877c40593336ba50b335328b2f8eff2442f10e53082e7ee1ac8c04223907bddf31838f73ce39f4a5f126d2e0ce`,
  `artifact_hash=fcd900dfbb7cdc3ae3bc51e7a643086d8713251b9eea723beac23c6bea63992421383a422ad85f546d2c944505c6c0dd`,
  `payload_len=13,608`, ELF/payload sha384
  `396831c8d4c2fd2fe2e73e51bbf1c9146f302f06a4d68080286e59139e2a701b28a4e83457f8ab5424eceb74d217e51f`,
  vk sha384
  `be1f504f4ca8d3ab55523678fdebe68e7f60d73499919db8fde52b4c15436d0701df6960e0c7ae17008ce24c7e7c4d4c`
  (the `zks keygen` output matches the old `om keygen` output byte-for-byte).
  `images/js-v1-a20` likewise reproduces
  `image_id=c0fc137c3fd8e78c8fdcf4c4bafddb18e53aa406438b5839e279304a657ef31c6795eee9ab1d6e8800b35c4b80d3ad53`,
  `artifact_hash=201ea1a98d8050027936088af2d3326dcc7932f9f858c9d4c713c416fe1afd3392190c6bdfa581e08b20ae23438963ea`,
  `payload_len=8,176`, ELF/payload sha384
  `c3056028d85e6405183ed9e4faf27eb71f2ad4b40dce0943be8eab720da84c36008a32e74a185a76bdd0035cd00dbf38`,
  vk sha384
  `cae9309f1fa6b098ee292f2378bc31b8881bca42f3f7bd4aeb1bc1bf63feac93cc068d0b3a1ee6e2d2567f82456b746b`.
- **Deterministic verifier wasm:** because crate/package names changed,
  embedded Rust path/panic metadata in the stripped wasm changed. Rebuilding
  deterministically gives **756,088 B**, sha256
  **`72ac32a9a05c7031874b16c26eaaa6d8162ded3ac08a727f3038bb098b942116`**
  (was 756,056 B / `d0167e75…`). The committed `verifier/verifier.wasm` and
  active `verifier/README.md` hash were refreshed; verification semantics,
  exports and fixtures are unchanged, Node/browser harnesses remain 20/20,
  dep-check/bundle-scan PASS, and the deterministic three-way build PASS.
  Historical F-26 evidence notes retain the older hashes as historical values.
- **Kept protocol/test/historical names:** the hash domain labels listed in
  F-28a, test-only transcript labels (`b"om/test"`, `b"om/sc"`, etc. in unit
  tests/reference generators and existing vector JSON), `backend.id`
  `rv64im`/`rv64i`, receipt v2 schema, manifests/wire format, all image
  IDs/artifact hashes, and old pinned RV64I extension manifests
  (`images/js-v1-a28`, `-bigint`, `-libm`, `-map-set`, `-number-formats`
  remain historical parse-only pins with their original `mul64`/`divrem64`
  menu data). `backend/PROVENANCE.md` keeps the upstream lineage and old
  `crates/om-*` paths as historical provenance; historical notes/changelog/
  probe results and the A=28 historical OOM kernel log `(om)` were not
  rewritten.

## Verification

- **Backend:** `cargo test --workspace --release` PASS (68 `test result: ok`
  groups, zero failures); `zks` CLI test 3/3 PASS; `zks --help` shows
  `zks keygen|prove|verify|run` and RV64IM/c6 description.
- **Compiler:** `cargo test --workspace` PASS (62 groups, zero failures);
  `Cargo.lock` updated to `zks-*`.
- **Verifier:** `cargo test` compiles/tests; `node verifier/dep-check.mjs`
  PASS (no `zks-prover`/`zks-sdk`, `zks-protocol` present);
  `node verifier/bundle-scan.mjs verifier/verifier.wasm` PASS (756,088 B,
  imports=0, minimal exports); deterministic verifier build PASS.
- **Image integrity:** `images/js-v1/build.sh` default build verified tracked
  manifest and yielded identical image/artifact/ELF/payload/vk hashes;
  `images/js-v1-a20/build.sh` likewise. `images/js-v1/test_runtime_integration.py`
  and `images/js-v1-a20/test_claim_runtime.py` PASS using `ZKS`/`zks`.
- **Reference model:** `reference/tests` 226/227 pass; the single failure
  (`test_protocol.TestVectors.test_replay_vector`) was reproduced unchanged at
  the pre-F-28 base `3eeb3ba` and is pre-existing (historical c=2 replay vector
  vs current vector), not caused by the package rename.
- **Final close gates:** V-05 release gate rerun on the committed F-28 tree:
  **PASS mandatory 10/10** — V-01 live==evidence, V-02 strict runner 100/100,
  V-03 39/39 + 77/81 (4 skips), V-04a 2,416 / V-04b 14,968, V-05a matrix PASS,
  V-05b clean-checkout build PASS (identical A20 image/artifact/ELF/vk hashes),
  F-08 dependency-boundary + bundle-scan PASS, Node/browser 20/20,
  deterministic verifier build PASS sha256 `72ac32a9…`; `v05-release-gate.test.mjs`
  3/3 PASS. Gated/pending items remain explicitly uncounted (F-05b CI
  reproducibility gated; P-02 A/T sweep pending).

## Remaining stale-looking strings (intentional)

- Explicit retirements: root `README.md` and `backend/README.md` state the old
  `om` names are retired / no compatibility alias.
- Protocol constants: `openmagnetar/...` and `open-magnetar/program/v1`.
- Test-only labels/vectors: `om/test`, `om/sc`, `om/x`, `om/t`, `om/test/...`
  in unit tests/reference generators/JSON vectors.
- Historical/legal lineage: `backend/PROVENANCE.md` (upstream open-magnetar
  URLs and old `crates/om-*` historical paths), `LICENSE*` files, historical
  `spec/notes/`, `spec/zksandbox.md` historical changelog rows, historical
  `TASKS.md`/`tasks/` logs, `probes/NOTES.md`/results, `backend/docs/spec/`
  historical upstream notes (`[OM-choice]`, old c=2/RV64I-compatible notes),
  and the historical A=28 README OOM log (`om`).
- Old pinned RV64I manifests under `images/js-v1-{a28,bigint,libm,map-set,number-formats}/`
  retain historical `rv64i`/`mul64`/`divrem64` data by pin-preservation rule.

F-29 (npm packaging) is the next task and was not started here.
