# F-12 evidence — real `zkvm-runtime` integration and §4.3 metering (A=24)

Non-normative acceptance evidence for `tasks/feature/F-12-tasks.md` and
`spec/zksandbox.md` §3.3–§3.5, §3.8, §4.3 / `spec/language/js.md` §2, §4,
annexes B/C. Three slices: F-12a `29957f8` (runtime linkage), F-12b `96f92cf`
(metering/limits tests), F-12c in the commit adding this note (A=24 proof,
verification, evidence and gate refreshes).

> **Historical image note (F-22):** the A=24 seal below is for the original
> 61 KiB production image (`9521af61…9b91`). F-20 refreshed the production
> image to `38b817de…bade` (F-22 seal), F-21 to `7d551e91…a1a8`, and F-23 to
> `e0d715b5…f0c4` (current minimal-attested image, T=2^16). See
> [`f23-minimal-attested-output.md`](./f23-minimal-attested-output.md).

## F-12a — production image linkage (`images/js-v1/`)

- `images/js-v1/runtime-abi/` builds the actual `zkvm-runtime` crate (plus the
  pinned `cycle.rs` table and `softfloat.rs`) as a `no_std` staticlib for a
  custom RV64I-strict target (`riscv64-none.json`: no M/A/F/D/C extensions,
  LP64 ABI, `build-std=core,alloc`). `zkvm-runtime::Memory64` gained an
  external-backing constructor (`Runtime::enter_with_limits_external`) so
  runtime strings/values live in the bridge's guest linear memory at
  `0x8000_0000`; runtime init parses the §3.5 bound region once.
- `compiler/tools/lower/lower.mjs` in `ZKVM_RUNTIME_ABI=1` mode emits real
  `zksandbox` imports (`zkrt_read_input`, `zkrt_seed`, `zkrt_output_write`,
  `zkrt_sha256`, `zkrt_outbound_request`) instead of literal substitution;
  the unknown-slot compile reject is retained. `zkvm-bridge` parses those
  imports, shifts local function indices, and uses unaligned-safe bytewise
  memory accesses on the integration path.
- `images/js-v1/runtime_shim.c` builds the canonical ten-field claim tuple
  (§3.3) from the runtime's own artifact/input/seed/limits/status/steps/output/
  outbound state and the §3.4 commitments; program output stays separate from
  the claim tuple and is committed only through `output_hash`.
- ABI profile: **A=24, I=18, O=8** (I=18 fits the 61 KiB runtime ELF in the
  §3.5 region). Manifest `ram_log_words = 24`, `max_image_memory_bytes =
  100663296`, `run_memory_limit = 67108864`; `package.py` now defaults
  `max_cycles = 4_194_304` (host-derived prover capacity for T=2^22; the
  integrated runtime executes ~3.82M RV64I instructions, dominated by SHA-384
  over the ELF artifact, so padded T=2^22 is the smallest profile fitting it).
- No literal pre-binding: the F-12b test drives the same image with different
  bound inputs and seeds and gets different output hashes while the runtime
  step count is unchanged.

Pinned production image (`images/js-v1/`):

- `image_id = 9521af613e246275c229434cfc5f350e1398a6a3f77c70da955be3488509592eec31b21386f4d55a9980f150407d9b91`
- `compiler_image = 60264144977b6c58182cb4f70164a9de0144407aed84c3b35b505aac534e12be3f10d6a91db608c6ad5c680d5fa0ad25`
- `artifact_hash = 46a99f88719334d641f2898aaaddac9be8cc341fd877f42cd7faec99c590ff4034b01329b9b1dde1b0ee47896683c6bf`
- `payload_len = 61144`; `payload_sha384 =
  1f188dc3f9be149e4e2093cafea42f679cf29e1a4da195f7980f56d39584600083f02a12d5285e8c5a5830d35bd5a6a6`
  (`sha384(runtime.elf)`); `vk.bin` sha384 =
  `f29600091f21941fcafe39fa9a758b9de28b62b45917c4332b85a4b0fb534fab346d34bbf51f44ba15c711a95dc4010b`.
- Default package region bytes = 61,625 (artifact 61,553 + input/seed/limits).

### Clean-tree reproducibility

The pinned production image reproduces byte-identically from clean checkouts at
different paths with fresh `compiler/target` and `runtime-abi/target` dirs and a
clean environment (no `ZKVM_*` vars), using the pinned `om` binary and Rust
1.100.1 + `rust-src`:

```bash
git archive HEAD | tar -x -C /tmp/f12-clean1
OM="$PWD/backend/target/release/om" bash /tmp/f12-clean1/images/js-v1/build.sh /tmp/f12-out1
# and the same in a second clean path /tmp/f12-clean2 -> /tmp/f12-out2
```

Both builds exit 0 (default build verifies the tracked `manifest.json`; **no**
`--write-manifest` is used) and are byte-identical across `hello.wasm`,
`hello.s`, `runtime.elf`, `vk.bin`, `vk.hex`, `image_id.txt`, `artifact.bin`,
`region.bin`, `meta.json`, and `hashes.json`. Resulting hashes:

- `runtime.elf` = 61,144 B; sha384
  `1f188dc3f9be149e4e2093cafea42f679cf29e1a4da195f7980f56d39584600083f02a12d5285e8c5a5830d35bd5a6a6`;
  sha256 `071819cf7cbc140b7b774e292c566e074651c2dc117bf6e86ba37796a64e09ce`
- `vk.bin` sha384
  `f29600091f21941fcafe39fa9a758b9de28b62b45917c4332b85a4b0fb534fab346d34bbf51f44ba15c711a95dc4010b`;
  sha256 `aa5aadcd6286f404ad980d185144de91bf2e7c9ca6790a08f1653af42cfc2413`
- `artifact.bin` sha384
  `7ae04eb61289e7adb984c50fe5260852f2bbc5796ef820132fdbea8e8a2f3ea558f4b586b27e0e4db97bccc9ebe17553`
  (`artifact_hash = 46a99f88…c6bf`), `hello.wasm` sha384
  `93d8387ca7d136c7e0a72d6aff7cccc86b9bd50fbdf38426cd1c9f437ed1c984792b6173bc2b7e9a13ab68d63106e9cf`,
  manifest/image_id `9521af61…9b91`.
- Root cause of the earlier mismatch (rebuilt 61,136 B / different vk): Rust
  embeds absolute panic-location source paths for `zkvm-runtime`, `core`, and
  `alloc` in `.rodata`; building from a different checkout path or rustup
  sysroot produced different string lengths/alignment and therefore a different
  ELF, vk, and manifest. The runtime sources were **not** stale (the pinned
  ELF matches the current tree). `build.sh` now passes deterministic
  `--remap-path-prefix` flags to the runtime-ABI staticlib build (mapped to the
  pinned build-location strings), making the output independent of checkout
  path/sysroot path while leaving the pinned manifest/image_id/proof evidence
  unchanged.

## F-12b — real §4.3 metering and enforced limits

- The bridge instruments every executed lowered-WASM instruction with
  `zkrt_op(cost)`; the runtime charges one step at each wasm boundary and the
  conservative cycle cost from the pinned `zkvm-runtime` `cycle.rs` table,
  halting with the pinned status/message on `step_limit` or `max_cycles`.
  `zkrt_enter_call`/`zkrt_leave_call` enforce `max_call_depth`;
  `run_memory_limit` is enforced by the runtime bump allocator and bridge
  bounds; `max_output_bytes` by `append_output`. Script instructions are never
  charged as backend `T`.
- `steps_used` is the runtime's own wasm-boundary count (hello image = 40;
  input/seed/sha256 script = 61; outbound JSON script = 535; recursive call
  script = 4098 before `CALL_DEPTH_LIMIT`), deterministic and distinct from
  backend `T` (4,194,304).
- Command:

```bash
python3 images/js-v1/test_runtime_integration.py
```

Captured result:

```text
F-12b runtime integration tests PASS: real input/seed/slot/output, runtime steps, and step/cycle/memory/call-depth/output limit faults
```

The test asserts pinned status codes, outcome-document hashes, and step counts:
`STEP_LIMIT` / "step limit exceeded" (steps=10), `STEP_LIMIT` / "cycle budget
exhausted" (steps=1), `MEMORY_LIMIT` / "memory limit exceeded" (steps=1),
`CALL_DEPTH_LIMIT` / "call depth limit exceeded" (steps=4098, exit 7), and
`OUTPUT_LIMIT` / "output limit exceeded" (steps=41, exit 8 via a test manifest
override of `max_output_bytes=5`); unlisted slot `host.evil` is a compile-stage
reject.

## F-12c — real A=24 proof, verification and tamper rejection

Command (real production manifest/vk/artifact/region; program-output reference
comes from default lowering of the same hello script, production WASM imports
the runtime slots):

```bash
V01_IMAGE_DIR=images/js-v1 V01_A=24 V01_CAPTURE_DEFAULT_LOWER=1 \
  V01_SAVE_DIR=/tmp/f12-a24-fixture node verifier/v01-e2e.mjs
```

Captured result (local 12 GiB WSL2 host, AMD Ryzen 5 5600U, 12 logical CPUs;
proof is real `ligerito` / `provable-120` / `sha384`; no hand-built receipt
fields):

```json
{
  "image_id": "9521af613e246275c229434cfc5f350e1398a6a3f77c70da955be3488509592eec31b21386f4d55a9980f150407d9b91",
  "compiler_image": "60264144977b6c58182cb4f70164a9de0144407aed84c3b35b505aac534e12be3f10d6a91db608c6ad5c680d5fa0ad25",
  "artifact_hash": "46a99f88719334d641f2898aaaddac9be8cc341fd877f42cd7faec99c590ff4034b01329b9b1dde1b0ee47896683c6bf",
  "input_hash": "eee2d140adcda91f5e31ca9615398bbb88d77b04f846efb703f91caeb2799a46e4450c868f14dc8a697f558d9d1d7b5c",
  "output_hash": "f7b380da03a6bcf88bdd66d442589bc535224dd61004f8c598e48ab3722beb9d065063a533301ad8b46345c28970282b",
  "program_output_hex": "68656c6c6f",
  "status": "OK",
  "steps_used": 40,
  "step_limit": 10000000,
  "run_memory_limit": 67108864,
  "max_cycles": 4194304,
  "backend_T": 4194304,
  "exit_code": 0,
  "proof_bytes": 704278,
  "prove_peak_rss_kib": 7121040,
  "prove_peak_rss_mib": 6954.1,
  "prove_wall_seconds": 294.112,
  "proof_sha384": "ce0c4ad48b54bf01469d94ba1127d5d3321671357ae560a1519fd4529927760c74e38000e3d7cd70189d00be09224889",
  "instance_sha384": "af90f0e2e75fc3c9ab3bd75819a0e06fd4d40d42371884f0737c94ce3a7e36dae1a5e184302eb56497db08b8ca260ea8",
  "receipt_bytes": 1409147,
  "receipt_sha384": "a3c6e9a528eacb12015b5ca76e6922c6f0ca42eb1e1156bb69caab2f7aa2a18d3de6b32a7014a2beb8563281159838da",
  "om_verify": "OK",
  "zkvm_backend_verify": "OK input_len=61635 output_len=671 exit_code=0",
  "f08_verifier": "OK seal verified",
  "tamper_output_reject": "VR-B6 supplied output bytes do not hash to output_hash"
}
```

- Real A=24 `om prove` under padded `T = 4,194,304` (2^22): proof 704,278 B,
  peak RSS **7,121,040 KiB = 6,954.1 MiB (~6.79 GiB)**, wall **294.1 s**
  (full harness wall 314.9 s). This host is near the safe memory ceiling at
  T=2^22; no A=26/A=28 proof was attempted (A=24 is the production default).
- Verified independently by `om verify` (`OK`), `zkvm-backend::verify`
  (`OK input_len=61635 output_len=671 exit_code=0`), and shipping F-08
  `verifier.wasm` (`OK seal verified`); tampered program output rejects with
  exact `VR-B6`.
- `steps_used = 40` is the runtime §4.3 wasm-boundary count and is not backend
  `T = 4,194,304`; program output `hello` stays separate and hashes into
  `output_hash`.

### Verifier/wasm32 fix and stale-gate refreshes

The first T=2^22 F-08 wasm run rejected a valid proof with `too many opened
columns`. Root cause: `om_mosaic::compute_layout` stored `Placement.offset` as
`usize`; on wasm32 (usize = 32 bits) a T=2^22 layout (`ell=33`, total layout
end 6,442,450,944) overflowed, producing a smaller `ell` and a desynchronised
`decode_proof` shape even though the native 64-bit verifiers accepted it. The
fix widens `Placement.offset` to `u64` (native/prover index casts to `usize`)
and adds the Ligerito layout coverage; `verifier.wasm` was rebuilt, yielding
sha256
`bf514529fb8a53fc11afc7bdff7b43a434ba573eedbaaf45026b660b73680402`
(729,112 B; sha384
`a9cb5ec49b7dc0b8f8d91ed0d85f0c9b88e361e2e2bb77e42fef7d2c5a1995c51adcd6e7a56c68ee2ac98a47721a1a61`).

Because `lower.mjs` changed (so A=20's `compiler_image`/artifact changed) and
the shared `zkvm-runtime` crate changed (so F-08 wasm changed), F-12c also
refreshed the stale V-01 A=20 evidence JSON / V-05b line / A=20 README hashes
and the verifier README hash; no receipt wire format, manifest profile or
verifier rule changed. `node compiler/tools/v05-release-gate.mjs` is the
authoritative check (see its PASS result after F-12c).

## Preserved gates / no A=28

- V-02 strict vector runner remains **102/102** gap-free; V-03 oracle 39/39 +
  differential 79/83 (4 explicit skips); V-04a 2,700 cases + V-04b 14,981
  checks; V-05c release gate and F-08 deterministic verifier build green after
  the above refresh.
- `images/js-v1-a28/` remains the non-default high-memory recipe; no A=28
  (and no A=26) proof was attempted on this 12 GiB host.
