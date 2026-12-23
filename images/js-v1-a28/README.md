# Runtime image `js-v1-a28` — A=28 high-memory profile (non-default)

> **A=28 high-memory profile note (2026-12-19, retained by F-11):** the
> **0.1.x production default is A=24** in
> [`../js-v1/`](../js-v1/README.md) (owner ruling after P-02 sweep). This
> directory is retained as a clearly separated non-default high-memory recipe;
> A=28 dense proving does not fit a constrained 12 GiB WSL host (OOM evidence
> below) and is never attempted on such a host. The low-A A=20 integration
> evidence remains separately in [`../js-v1-a20/`](../js-v1-a20/).

Source-of-truth manifest: [`manifest.json`](manifest.json). It is canonical JSON and
`image_id = SHA-384("zksandbox/image/v1\0" || manifest_bytes)`:

```
744ef4a0303ba01e95e6a4658e3e7a89b6751f557eeca48770d9476ef4a837d2d7be24b9c4750d4db9bea030f8e671f8
```

The manifest pins `backend.pcs = ligerito`, `backend.pcs_profile = provable-120`,
`backend.hash_profile = sha384`, `backend.ram_log_words = 28`,
`limits.max_image_memory_bytes = 1073741824`, `limits.max_call_depth = 1024`,
`language.floats = true`, the closed slot table, the `mul64`/`divrem64` precompile
menu, the softfloat hash, and the Unicode case-mapping table hash. `image_id` is
always the manifest hash — never `vk.digest()`.

## Checked-in recipe

| File | Role |
|---|---|
| `build.sh` | Deterministic local image build: lower the hello vector → RV64I assembler → ELF (A=28/I=12/O=8) → `zks keygen` (pinned profile) → canonical manifest/image_id → artifact/input-region packaging. |
| `package.py` | Pure-Python §3.2 artifact and §3.5 bound input-region packager (`hashes.json` records all commitments). |
| `runtime_shim.c` | Minimal F-05a local runtime entry shim: reads the bound input at step 0, invokes the AOT-lowered `_start`, appends captured `output.write` bytes to the backend output region. |
| `link-a28.ld` | A=28 link layout (code below `RAM_BASE` within `auipc` range; stack/input/output in the high A=28 RAM window). |
| `manifest.json` | Canonical image manifest (`image_id` pinned above). |

`build/` is generated and ignored by git; running the recipe reproduces it
byte-for-byte.

## Local reproduction

Requirements: the vendored backend release binary
(`engine/target/release/zks`; built from `engine/`), a `clang-20`/`clang` and
LLD for `riscv64` (plain local builds accept whatever is present; the official
reference path enforces the exact pins in `compiler/toolchain-versions.json` via
`OFFICIAL_IMAGE_BUILD=1`), Rust `1.100.1`, Node (see
`compiler/tool-versions.json`), Python 3.

```bash
# From repository root.
bash images/js-v1-a28/build.sh
# -> images/js-v1-a28/build/{hello.wasm,hello.s,runtime.elf,vk.bin,vk.hex,
#    manifest-checked image_id.txt, artifact.bin,meta.json,region.bin,hashes.json}

# Deterministic check (two clean output dirs):
bash images/js-v1-a28/build.sh /tmp/js-v1-a >/tmp/a.log
bash images/js-v1-a28/build.sh /tmp/js-v1-b >/tmp/b.log
for f in hello.wasm hello.s runtime.elf vk.bin vk.hex image_id.txt \
         artifact.bin meta.json region.bin hashes.json; do
  cmp "/tmp/js-v1-a/$f" "/tmp/js-v1-b/$f"
done

# Execute the pinned A=28 image against its bound input region (no proof):
engine/target/release/zks run \
  --elf images/js-v1-a28/build/runtime.elf \
  --input images/js-v1-a28/build/region.bin \
  --ram-log-words 28 --input-log-words 12 --output-log-words 8 \
  --max-cycles 262144
# exit_code: 0
# output_len: 5
# output: 68656c6c6f          ("hello")

# Prove + verify (requires a machine with enough RAM; see the limitation below):
ZKS_TRACE=1 engine/target/release/zks prove \
  --vk images/js-v1-a28/build/vk.bin \
  --elf images/js-v1-a28/build/runtime.elf \
  --input images/js-v1-a28/build/region.bin \
  --out images/js-v1-a28/build/proof.bin \
  --instance images/js-v1-a28/build/instance.bin \
  --max-cycles 262144
engine/target/release/zks verify \
  --vk images/js-v1-a28/build/vk.bin \
  --instance images/js-v1-a28/build/instance.bin \
  --proof images/js-v1-a28/build/proof.bin
# expected: OK (exit 0)

# Package artifacts/hashes:
python3 images/js-v1-a28/package.py images/js-v1-a28/build/runtime.elf \
  images/js-v1-a28/manifest.json images/js-v1-a28/build
cat images/js-v1-a28/build/hashes.json
```

The checked-in `manifest.json` is rebuilt by `build.sh`; if it differs from the
generated manifest, the script fails with `manifest mismatch: run build.sh
--write-manifest` (use that only when intentionally rotating the image).

## Verified local evidence (2026-12-19)

Deterministic rebuild: two clean `build.sh` runs produced byte-identical
`runtime.elf`, `vk.bin`, `vk.hex`, `image_id.txt`, `artifact.bin`, `meta.json`,
`region.bin`, and `hashes.json`. The pinned `hashes.json` values:

```
image_id       744ef4a0303ba01e95e6a4658e3e7a89b6751f557eeca48770d9476ef4a837d2d7be24b9c4750d4db9bea030f8e671f8
artifact_hash  786b0018b92f444540d64ba3e40a61d29be424262a8743028b17bcc1c3b48e051c16412b4dce76ef6f7660b62c80ea37
input_hash     8f9da60273095a113e5e15d60787680952f1014b98813b088064bde766817fd677219cb60d06554d9cd9d5435f3b1c17
artifact_bytes 9336   region_bytes 9408   payload_len 8928
step_limit 10000000   run_memory_limit 67108864   max_cycles 262144
```

`zks run` with the pinned A=28/I=12/O=8 ABI returns `exit_code: 0`,
`output_len: 5`, `output: 68656c6c6f` (the hello vector's `hello`).

### Prover-residency limitation (F-05a seal NOT produced on this WSL machine)

The pinned A=28 image requirements are not a local WSL memory fit. `zks prove`
materializes the full `2^28`-entry RAM witness/domain (dense prover, unmodified
vendored backend), so even at the minimal T=64 hello trace it exceeds this
machine's 12 GiB WSL limit + 8 GiB swap. The 2026-12-19 02:51:30 previous-boot
kernel log confirms the OOM kill:

```
kernel: om invoked oom-killer ...
kernel: Free swap  = 0kB
kernel: Out of memory: Killed process 454001 (om) total-vm:19753288kB,
        anon-rss:10728428kB, file-rss:384kB ... UID:1000
```

`ZKS_TRACE=1` on the same run also shows the growth path before the OOM:
`execute` 61.6 MiB → `witness` 61.6 MiB → `component witnesses` 4,148 MiB
→ `register twist` (and then the `2^28` RAM twist domain exhausts swap).
The host has 16 GiB physical RAM, so raising the WSL cap is not possible here.
Per the F-05a/F-05b rule we do **not** substitute an unsound profile or fake a
seal: the `zks prove`/`zks verify` commands above are the exact reproduction
procedure to run on a machine with enough RAM (≥32 GiB recommended), and
`ZKS_TRACE=1` is mandatory so residency stays measurable. The local build,
`image_id`, deterministic recipe, and `zks run` integration are green; the
single real A=28 seal + verifier transcript remain the only F-05a item blocked
by this machine, and are not claimed done in `TASKS.md`.
