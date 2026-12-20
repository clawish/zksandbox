# zkvm-backend (F-05c) — narrow backend boundary

Thin host-facing wrapper over the vendored zksandbox backend SDK (`backend/crates/zks-sdk`)
for `spec/zksandbox.md` §3.1 / §3.3.

## Boundary surface (exactly four operations)

The crate exposes only these four operations:

```rust
keygen(elf_bytes: &[u8], abi: ImageAbi) -> Result<Vec<u8>, BoundaryError>
execute(vk_blob: &[u8], elf_bytes: &[u8], input: &[u8])
    -> Result<Executed, BoundaryError>
prove(vk_blob: &[u8], elf_bytes: &[u8], input: &[u8])
prove_with_budget(vk_blob: &[u8], elf_bytes: &[u8], input: &[u8], max_memory_bytes: u64)
    -> Result<Proved, BoundaryError>
verify(vk_blob: &[u8], instance_blob: &[u8], proof_blob: &[u8])
    -> Result<VerifiedStatement, BoundaryError>
```

- `keygen` accepts only the non-security image ABI shape in `ImageAbi`
  (`ram_log_words`, `input_log_words`, `output_log_words`, `max_code_words`).
  It returns a canonical `OMVK` verifying-key blob.
- `execute` returns `(output, exit_code)`; `prove` returns encoded `OMIN` +
  `OMPF` blobs plus `T`/exit/output; `verify` validates the proof under the
  pinned key and returns the verified statement (`input`, `output`,
  `exit_code`) for receipt checks.
- **No caller-supplied prover params pass through.** There is no `SdkParams`,
  `PcsMode`, `PcsProfile`, `Hasher`, query-count, or PCS-rate argument on any
  operation. `ImageAbi` has no hash/PCS field.

## Security profile pinned at the boundary

Every keygen and every key blob accepted by `execute`/`prove`/`verify` is
checked against the only admitted profile:

| Field | Pinned value |
|---|---|
| `backend.pcs` | `ligerito` |
| `backend.pcs_profile` | `provable-120` |
| `backend.hash_profile` | `sha384` |
| Ligerito `pcs_r` / `pcs_t` | `2` / `0` |

`PinnedProfile::validate_names(pcs, pcs_profile, hash_profile)` rejects any
other manifest name — including the backend's `test` profile and
`conjectured-100` — with **`IO-B8`**. A verifying-key blob whose PCS mode is
the transparent mock, whose PCS profile is `test`, whose hash is SHA-256/SHA3,
or whose parameters differ is likewise rejected as `BoundaryError::IoB8`
before execution/proving/verification. The unsound profiles are unreachable
through this crate.

## Error taxonomy (`spec/zksandbox.md` §3.3)

- **`BoundaryError::IoB8(IoB8Reject)`** — profile/key boundary reject. Carries
  `rule_id() == Some("IO-B8")`, no receipt, no status.
- **`BoundaryError::OutOfModel(OutOfModelError)`** — every `zks_sdk::SdkError` /
  backend failure (keygen, execute, prove, or verification failure, traps,
  malformed blobs, program mismatch, internal panic caught by the SDK) is mapped
  to an out-of-model error. `failure_log()` returns an explicit host log line
  ending `no proof and no receipt produced`; `status()` and `receipt()` are
  always `None`. A backend failure never becomes a forged runtime status or
  receipt.
- **`UnsupportedReceiptBackend`** — a separate error type (not inside
  `BoundaryError`) returned by `check_receipt_backend(backend_id,
  backend_version)` when an image/receipt names a backend build this crate
  cannot run. Callers match it distinctly from out-of-model failures and
  generic VR rules (deployment skew).

The pinned backend identity is `rv64im` version `0.2.0` (`BACKEND_ID`,
`BACKEND_VERSION`).

## Tests

`cargo test -p zkvm-backend` (`tests/boundary.rs`, 4 tests) covers:

- keygen pins `ligerito` / `provable-120` / `sha384` / `r=2` / `t=0`;
- keygen → execute → prove → verify round-trip and verified statement;
- unsound `test`, `conjectured-100`, mock, and SHA-256 profiles/keys rejected
  with `IO-B8` and no receipt/status;
- SDK/backend failures (malformed key, program mismatch, cycle-budget trap,
  tampered proof) mapped to explicit out-of-model failure logs with no
  receipt/status;
- unsupported receipt backend id/version returned as the distinct
  `UnsupportedReceiptBackend` type.

No A=28 proving is performed by these tests (small A=4/T=64 fixture only).
