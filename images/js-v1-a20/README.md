# Runtime image `js-v1-a20` — low-A F-05a integration seal (A=20, 8 MiB backend RAM)

This is a **distinct integration-test image** allowed by the spec's F-05a low-A
exception (`spec/zksandbox.md` §3.1: down to A=16/20 with its own manifest and
`image_id`). It proves the recipe/pipeline and produces a real `provable-120`
seal on a constrained host. It does **not** change the production profile
default; the A=24/A=16–28 A/T sweep remains a later task.

- Manifest: [`manifest.json`](manifest.json) (canonical JSON, no trailing newline)
- `image_id = SHA-384("zksandbox/image/v1\0" || manifest_bytes)`:
  `25b0e4ff7db1051ab38ef468ec1cbadac841a7b2e43b855ca8c42aa0910da1f09a8e58b345920e659b1b0ed74353305c`
  (never `vk.digest()`).
- `backend.ram_log_words = 20` (8 MiB RAM), `backend.pcs = ligerito`,
  `pcs_profile = provable-120`, `hash_profile = sha384`.
- `limits.max_image_memory_bytes = 4194304` (4 MiB), `max_call_depth = 1024`;
  package run defaults: `step_limit = 10000000`, `run_memory_limit = 4194304`,
  `max_cycles = 262144`.

## Checked-in recipe

| File | Role |
|---|---|
| `build.sh` | Deterministic local build: hello vector → `lower.mjs` WASM → RV64I assembler (bridge) → ELF (A=20/I=12/O=8) → `om keygen` (pinned profile) → canonical manifest/image_id. |
| `package.py` | Pure-Python §3.2 artifact and §3.5 bound input-region packager. |
| `runtime_shim.c` | Minimal runtime entry shim: reads bound input at step 0, invokes the AOT-lowered `_start`, appends captured `output.write` bytes to the `om` output region. |
| `link-a20.ld` | A=20 link layout (standard backend code/RAM split base). |
| `manifest.json` | Canonical image manifest for the low-A integration image. |

`build/` is generated and ignored by git.

## Local reproduction (verified on this WSL host, 2026-12-19)

```bash
# 1. Build deterministic image ELF + vk + manifest check + image_id.
bash images/js-v1-a20/build.sh
# image_id: 25b0e4ff7db1051ab38ef468ec1cbadac841a7b2e43b855ca8c42aa0910da1f09a8e58b345920e659b1b0ed74353305c

# 2. Package artifact + bound input region and print commitments.
python3 images/js-v1-a20/package.py \
  images/js-v1-a20/build/runtime.elf images/js-v1-a20/manifest.json images/js-v1-a20/build
# artifact_bytes 9336, region_bytes 9408

# Extract the full verifying-key blob (from manifest.backend.verifying_key)
python3 - <<'PY'
import json
m=json.load(open('images/js-v1-a20/manifest.json'))
open('images/js-v1-a20/build/vk_from_manifest.bin','wb').write(bytes.fromhex(m['backend']['verifying_key']))
PY

# 3. Host pre-proof memory-budget gate (prover.max_memory_bytes; out of receipt).
(cd compiler && cargo run -q --locked -p zkvm-receipt --example prover_gate -- \
  --a 20 --t 1024 --max-memory-bytes 1073741824)
# admitted: A=20 T=1024 estimated_footprint_bytes=337641472 budget_bytes=1073741824

# 4. Real provable-120 seal (T=1024) + verifier.
OM_TRACE=1 backend/target/release/om prove \
  --vk images/js-v1-a20/build/vk_from_manifest.bin \
  --elf images/js-v1-a20/build/runtime.elf \
  --input images/js-v1-a20/build/region.bin \
  --out images/js-v1-a20/build/proof.bin \
  --instance images/js-v1-a20/build/instance.bin
backend/target/release/om verify \
  --vk images/js-v1-a20/build/vk_from_manifest.bin \
  --instance images/js-v1-a20/build/instance.bin \
  --proof images/js-v1-a20/build/proof.bin
```

## Captured real evidence

`om run` (pinned A=20/I=12/O=8): `exit_code: 0`, `output_len: 5`,
`output: 68656c6c6f` (`hello`).

`om prove` (real `provable-120` Ligerito profile, no unsound profile):

```
T: 1024
exit_code: 0
input_len: 9408
output_len: 5
proof_bytes: 145798
```

`om verify`:

```
OK
```

`OM_TRACE=1` peak RSS/wall from this run: **237.2 MiB peak RSS**, ~1.9 s prove
(total peak at `ram twist` 237.2 MiB; no OOM; contrast A=28 dense witness which
was OOM-killed ~10.2 GiB on 12 GiB WSL).

Commitments (`images/js-v1-a20/build/hashes.json`):

```
image_id       25b0e4ff7db1051ab38ef468ec1cbadac841a7b2e43b855ca8c42aa0910da1f09a8e58b345920e659b1b0ed74353305c
artifact_hash  2f5d7d74ba88f72fd46f574e386eb128e8934130fb97eedfa8dfd39ad609699f0adc759490895811b1cc476d906d013f
input_hash     8f9da60273095a113e5e15d60787680952f1014b98813b088064bde766817fd677219cb60d06554d9cd9d5435f3b1c17
payload_len    8928
payload_sha384 fa34585f55f01f1f3ac21216cc5992a89339a264f07200f91ce934decae6f78b8d5865a31f84e906a3fa230f1b6d7def
step_limit     10000000   run_memory_limit 4194304   max_cycles 262144
```

Seal / instance evidence:

```
vk_digest_sha384    b805e0c873b4476d30dfb702ee3e6ccc4e60cc3fe1d4486a03552e19c06a0dc97244c6fa022960c84e28b0de136af9d3
proof_bytes         145798
proof_sha384        d38ccfc68efeca818d323e57657b79a14d8eb149b6641b4dba15e504c4753a6c59e1de69008bfa3286c99916ae63c856
instance_sha384     da4b94408ad255db12b86377638633d55e2ff84cc1a958bb0e98ce216104a1c46a64517d11d3d24cfc5a4f44831fce7a
```

**Seal determinism:** two independent `om prove` runs on the same vk and bound
input produced byte-identical `proof.bin` and `instance.bin` (`cmp` clean) with
the same hashes above. `om verify` returns `OK`.

### Host prover-max-memory refusal evidence

The host gate is `zkvm_receipt::prover_budget::HostProverConfig::admit` (also
CLI `cargo run -q --locked -p zkvm-receipt --example prover_gate`). It is an
operational host guard, never a receipt field. Refusing an inadmissible A:

```
$ (cd compiler && cargo run -q --locked -p zkvm-receipt --example prover_gate -- \
    --a 28 --t 1024 --max-memory-bytes 12884901888)
out-of-model host failure: prover.max_memory_bytes exceeded before proving: image A=28, padded T=1024, estimated footprint 68788682752 bytes > prover.max_memory_bytes 12884901888; no proof and no receipt produced
exit status 1
```

No receipt/status is produced on refusal; the host config is absent from
`Receipt`/`ClaimTuple` JSON serialization.
