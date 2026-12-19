# F-19 evidence — image registry and per-run hot switch

Non-normative acceptance evidence for `tasks/feature/F-19-tasks.md` and
`spec/zksandbox.md` §8.1 (with §8, §1.2, §3.4, §3.1). Slices: F-19a `cfbcc7b`
(immutable registry store + validation), F-19b `3ddc3c5` (per-run dispatch,
hot add/remove snapshots, caches, backend adapter), F-19c in the commit adding
this note (end-to-end tests, F-08 wasm registry dispatch, evidence/docs).
No receipt, manifest, or artifact field was added and no format version was
bumped.

## F-19a — registry store and validation (`compiler/crates/zkvm-registry/`)

`zkvm-registry` is a standalone host library depending only on `zkvm-receipt`
(no dependency on `om`, `zkvm-backend`, or the shipping verifier wasm):

- `ImageRegistry` stores immutable `Arc<ImageEntry>` values keyed by
  `image_id` behind an `RwLock`; entries expose manifest bytes, parsed
  backend/language/limits profiles, verifying key, artifact template, and
  verifier binding. There is no mutable per-image state.
- `register` validates before insertion and rejects invalid entries:
  - manifest canonical parse / v1 shape / self-hash
    `SHA-384("zksandbox/image/v1\0" || manifest_bytes) == image_id` -> `IO-B7`;
  - backend implementation id / language id / `spec_version` / language profile
    support -> `IO-B4`;
  - pinned backend profile (`ligerito`, `provable-120`, `sha384`) and OMVK
    header agreement (`hash_profile=sha384`, `ram_log_words` = manifest `A`,
    Ligerito mode, provable-120 profile, `r=2`, `t=0`) -> `IO-B8`;
  - limit coherence: all limits positive, `max_call_depth <= u32::MAX`,
    `max_image_memory_bytes <= 2^(A+3)` -> `IO-B5` (per-run
    `run_memory_limit <= max_image_memory_bytes` is enforced on prove dispatch);
  - closed v1 slot table and known/unique precompile menu entries -> `IO-B7`;
  - artifact template parse, `meta.image_id == image_id` (`IO-B7`), template
    `backend`/`language` agreement (`IO-B4`), template payload within
    `max_artifact_bytes` (`IO-B7`).
- Duplicate `image_id` registration is rejected (`IO-B7`); entries are never
  replaced or mutated (remove then register creates a new active entry).
- Manifest validation is also available directly via
  `parse_and_validate_manifest`; `validate_entry` is the full load path.

## F-19b — per-run dispatch, hot add/remove, caches, adapter seam

- **Compile path:** `ImageRegistry::resolve_compile(image_id, script_len)`
  resolves only the requested key; unknown image or script over
  `max_script_bytes` -> `IO-B7`. No default/global image fallback.
- **Prove path:** `prepare_prove(artifact, region)` takes the image from
  `artifact.meta.image_id`, validates artifact backend/language/payload limit,
  region/artifact pairing and run limits (`IO-B5`/`IO-B7`), and returns a
  `ProvePlan` holding an `Arc<ImageEntry>` snapshot. `execute_prove` /
  `prove` pass that snapshot to the `ProveBackend` adapter; removing the entry
  does not affect an in-flight plan. `prepare_prove_for_image(image_id, ...)`
  additionally rejects an artifact compiled for another image as `IO-B7`
  (wrong image/artifact pairing).
- **Verify path:** `verify(receipt, artifact, output, region, verifier)`
  resolves from `receipt.image_id`; unknown/untrusted image -> `VR-B3` before
  any verifier binding runs. A supplied artifact whose `meta.image_id`
  disagrees with the receipt/entry is rejected (`VR-B2`) before verification.
  `verify_with_entry(&entry, ...)` verifies an old receipt under an explicitly
  supplied immutable entry (for example the snapshot returned by `remove()`)
  and checks the receipt `image_id` matches that entry (`VR-B3`).
- **Adapter seam:** `compiler/crates/zkvm-backend/src/registry.rs` implements
  `ProveBackend` and `ReceiptVerifier` over the existing `zkvm-backend` prove/
  verify boundary and `zkvm-receipt::verify_receipt`; it uses only the
  dispatched entry's verifying key/manifest bytes. The registry core itself
  has no backend/`om` dependency.
- **Caches:** `HostCaches<T>` / `ImageRegistry::caches()` keys every shared
  entry by `(image_id, backend_id, namespace)`; no cache key omits `image_id`
  or `backend.id`.
- **Single-image compatibility:** `compiler/crates/zkvm-backend/examples/f19_registry_verify.rs`
  registers exactly one manifest/artifact template and verifies a receipt via
  the registry lookup, preserving the existing single-image behaviour.

## F-19c — tests and evidence

Commands and captured results:

```bash
cd compiler
cargo test -p zkvm-registry
# registry_validation: 2 passed; dispatch: 4 passed
cargo test -p zkvm-backend --test f19_backend_adapter
# passed (real V-01 A=20 fixture: registry lookup + zkvm-backend execute/verify,
# tamper VR-B6, unknown VR-B3)
cargo test -p zkvm-backend --test f19_registry_e2e -- --nocapture
# F19C PASS images=2 a24=9521af613e246275c229434cfc5f350e1398a6a3f77c70da955be3488509592eec31b21386f4d55a9980f150407d9b91 a20=721817240212adf4e2ad230173a1a95d9268791d79f0aba2117ca589b84c93bf798a0bbb8fa69695756e9d65e976b200 f08_verify=OK tamper=VR-B6 unknown=VR-B3 wrong_pair=IO-B7 hot_remove=inflight_ok old_pinned=OK
cargo run -p zkvm-backend --example f19_registry_verify -- \
  ../verifier/fixtures/v01/manifest.json ../verifier/fixtures/v01/receipt.json \
  ../verifier/fixtures/v01/artifact.bin ../verifier/fixtures/v01/output.bin \
  ../verifier/fixtures/v01/region.bin
# OK
```

What the tests prove:

- **Two images at once:** A=24 production manifest `9521af61…9b91` and A=20
  manifest `72181724…b200` are registered in one registry (`len == 2`);
  compile dispatch returns each by requested `image_id`; prove dispatch selects
  each from artifact `meta.image_id` and uses that entry's ram_log_words
  (24/20), verifying key, limits and precompile menu.
- **Rejects:** wrong image/artifact pairing rejects `IO-B7`; an artifact with
  unknown `meta.image_id` rejects `IO-B7`; run limit over image ceiling, zero
  step/cycles reject `IO-B5`; unknown verify image rejects `VR-B3` without
  invoking any verifier binding; wrong verify artifact pairing rejects
  `VR-B2` before verification; bad manifest/profile/language/limits/template
  entries never register (`IO-B7`/`IO-B8`/`IO-B4`/`IO-B5`).
- **Hot remove / in-flight:** a prove plan prepared before `remove()` still
  executes through the backend (real A=20 execute output 671 bytes, exit 0)
  while new prove/compile dispatches for the removed image reject `IO-B7`;
  active verify rejects `VR-B3` and invokes no verifier, while the old receipt
  verifies `OK` with the retained immutable entry snapshot.
- **F-08 wasm verifier path:** the shipping `verifier/verifier.wasm` (through
  `verifier/verifier.mjs`) is invoked with the manifest bytes selected by the
  registry for the receipt's `image_id`; valid A=20 receipt verifies `OK`,
  tampered output rejects `VR-B6`, and the removed-image/unknown cases reject
  before the wasm is called.
- **Concurrency / no state leak:** barrier-synchronised in-flight runs execute
  after both images are removed; 8 concurrent verify dispatches across A=24
  and A=20 invoke the verifier with the matching manifest every time; shared
  cache entries under the same namespace remain image-separated and keys include
  `image_id` + `backend_id`.
- **Gates/no A=28:** strict vector runner 102/102, V-03 oracle/differential,
  V-04 fuzz, and V-05 release gate remain green after the change (run at F-19c
  commit); no proof was attempted for A=26/A=28.
