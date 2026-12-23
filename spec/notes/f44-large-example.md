# F-44 — large example + host-memory-manager performance showcase (0.2.0)

**Status:** DONE 2026-12-23. **Type:** example + benchmark/evidence only; no
engine, compiler, runtime, image, manifest, proof or receipt change.

> **F-48 interface update:** the opt-in manager env flags used in the historical
> command shape below were removed pre-release and replaced by `[memory] ram`/
> `scratch`/`scratch_dir` config or `--ram`/`--scratch` overrides; the F-44
> measurements remain historical evidence. Current default-config (`ram=1g`,
> `scratch=2g`) verification is in `spec/notes/f48-memory-config.md`.

## F-44a — example: `examples/credit-transfer-batch/`

A larger ledger example modelled on `examples/credit-transfer`: one batch applies
an array of transfers to an array of accounts.

- Shape: `{ accounts: array-of<record{ id: string, balance: number }>,
  transfers: array-of<record{ from: string, to: string, amount: number }> }`.
- The script validates integer balances/positive integer amounts, sender ≠
  receiver, existing sender/receiver, and sufficient balance for every transfer;
  applies each transfer in order; emits **one** `outbound.request` summary for
  the whole batch (`{"kind":"credit-transfer-batch","count":8,"total":78}`) over
  the existing slot; and emits the final accounts JSON with `output.write`.
- Committed inputs: `input.json` **576 B** (8 accounts, 8 transfers, total moved
  78); expected `output.json` **225 B**; `script.js` **1,493 B**; generated
  `credit-transfer-batch.vk` **5,488,798 B**
  (sha256 `9e1d317906164fa8331598f455c6e6c5bf7a04110bf74cbb86791f22494102b2`).
  Input sha256 `1aa8d1817152a15f48e6803e189b06764b5d3c14dd335b6552ea868092f116eb`;
  output sha256 `6d02f3b9086c53e83f2266d9b1b68952c6b35e98c1c0b9272b5b4b56a63c4499`.
- Compiled `js-v1` bundle: 20,139,175 B, image_id
  `81d3053679684f1d6d8ad7aff5ea71b18b9445ff57503b432a6c0dd7508b6983726ad5369cff0c0de7063a52a9d36ca1`,
  artifact_hash `a984d5325703eb42557b39b6ea9d15e650c9fea5685f7aebff82718a80fe113db0bfa13c0de40ba0ecc8107ea75a7bfa`.
- Fixed seed `000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f`;
  `zks prerun` reports **`T = 1,048,576` (`2^20`)**, `status: OK`,
  `exit_code: 0`, `output_len: 225`, and output hex byte-identical to
  `output.json`. Execute time `1.31 s` on the benchmark host below.
- `examples/generate.sh` now includes `credit-transfer-batch` in its default
  example list and supports `EXAMPLES_VK_ONLY=1` for the large examples so the
  committed `.vk` can be regenerated without the long proof run. The proof and
  instance are not committed; hashes and benchmark evidence are below.

## F-44b — benchmark and showcase

**Host used:** 12 GiB RAM, 12 CPUs, Linux 6.6 WSL2 x86_64; `/tmp` on ext4
(`/dev/sdd`); available RAM ~9.7 GiB; fixed seed above;
`RAYON_NUM_THREADS=1 MALLOC_ARENA_MAX=1`; cgroup v2 enforced with
`systemd-run --user --scope -q -p MemoryMax=…`. This is the same host used for
F-25/F-40; it is **not** the 8 GB box mentioned in the brief, and the F-40
optimizations are present.

### (a) Protective 6 GiB cgroup attempts with the manager OFF

1. **Default 5 GiB budget refusal (`--max-memory-bytes 5368709120`)** under
   `MemoryMax=6G`: exit `1`, no proof file. Exact error:

   ```
   error: out-of-model host failure: prover.max_memory_bytes exceeded before proving: image A=24, padded T=1048576, estimated footprint 6509559808 bytes > prover.max_memory_bytes 5368709120; no proof and no receipt produced
   ```

2. **No explicit budget** (`zks prove` manager off, still inside `MemoryMax=6G`):
   it **succeeded** on this host after F-40 — wall **2:21.17 (141.17 s)**,
   `Maximum resident set size` **2,050,176 KiB = 2002.1 MiB**, cgroup
   `memory.peak` **2,100,871,168 B = 2003.6 MiB** (well under the 6 GiB cap),
   proof **569,142 B** sha256
   `8cc3689cc1609f34dbbd47fa669a223be2473f1144dd624665f85c8e04ff64d9`.
   The brief expected the in-memory attempt to fail/be refused on the 8 GB box;
   on this 12 GiB host the actual in-memory proof fits in ~2.0 GiB (the estimate
   gate is conservative at 6.51 GB), so this real manager-off proof is the
   byte-identity baseline rather than an invented/unavailable baseline. No OOM
   or host swap was used.

### (b) Manager-ON under the 512 MiB cgroup cap

Command shape:

```bash
# Historical pre-F-48 interface shape (env flags since removed; see F-48 note):
systemd-run --user --scope -q -p MemoryMax=512M -- bash -c \
  'ZKS_TRACE=1 <pre-F-48 manager env flags> RAYON_NUM_THREADS=1 MALLOC_ARENA_MAX=1 \
   /usr/bin/time -v ./engine/target/release/zks prove \
   /tmp/zks-examples-gen/credit-transfer-batch.zks \
   --input-file examples/credit-transfer-batch/input.json \
   --seed-hex 000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f \
   --out /tmp/f44/on512.proof --instance /tmp/f44/on512.instance'
```

| run (A=24, T=1,048,576) | manager | cgroup cap | wall | peak RSS (VmHWM) | cgroup memory.peak | proof sha256 | verify |
|---|---|---:|---:|---:|---:|---|---|
| in-memory (no budget) | off | 6 GiB (peak 2.0 GiB) | 141.17 s | 2002.1 MiB | 2,100,871,168 B (2003.6 MiB) | `8cc3689cc1609f34dbbd47fa669a223be2473f1144dd624665f85c8e04ff64d9` | OK |
| spill pool | on | 512 MiB | **228.13 s** | **511.6 MiB** | 537,112,576 B (512.23 MiB; +241,664 B page/accounting above nominal max 536,870,912 B) | same `8cc3689c…4ff64d9` | OK |

- Proof size 569,142 B and public instance 1,837,065 B (sha256
  `9d60e7fb586bad9d39388505d07ae7cf15e9803eb52b31451ab5ed129ef2a86b`) are
  byte-identical manager off vs on; `zks verify --vk
  examples/credit-transfer-batch/credit-transfer-batch.vk` prints `OK` for both.
  Verify time 1.89 s on this host.
- Manager accounting: `file_allocs=531`,
  `file_bytes=7,572,906,798` (~7.05 GiB cumulative),
  `peak_live_bytes=1,785,702,711` (~1.66 GiB), `live_bytes=0`, `failures=0`,
  `cap_refusals=0`, `system_fallbacks=0`.
- Scratch directory `/tmp/f44/spill-on-512` contains `0` files after exit
  (files unlinked at `mmap`/free). Process VmHWM 511.6 MiB is below the 512 MiB
  cap; cgroup peak is within 0.24 MiB nominal accounting overhead.
- On/off wall ratio 228.13 / 141.17 = **1.62×**; resident RAM reduction
  2002.1 → 511.6 MiB = **3.91×**. Lower than 512 MiB was not attempted: VmHWM
  was already at 511.6 MiB / 512 MiB cap (no headroom).
- Story note: on this host/F-40 build the in-memory run is ~2.0 GiB rather than
  failing at 6 GiB, so the honest claim is "proved the T=2^20 program in a
  512 MiB cgroup cap with 511.6 MiB peak RSS using the host memory manager",
  not that the in-memory proof is impossible on an 8 GiB machine here.

**Host-build alignment (F-45c):** all hashes in this note are from the benchmark
host (12 GiB WSL2) with the pinned image toolchain (clang/lld 20.1.2, rustc
1.100.1). F-45 added the exact toolchain preflight and a path-independent
runtime-ABI build; two clean checkout paths reproduce the same bundle
`4765f61c…353566` (20,139,175 B), vk `9e1d3179…4102b2` (5,488,798 B), image_id
`81d30536…83726` and proof `8cc3689c…4ff64d9` (569,142 B), verified `OK`. The
earlier 8 GB box values (`image_id 6d5e7e43…`, proof 571,414 B `32e1d161…`, off
115.96 s / 2,002 MiB, on @512 MiB 194.18 s / 512.5 MiB) came from clang-18
aliased as `clang-20`; that toolchain is now rejected by the preflight
(`spec/notes/f45-build-determinism.md`).

## Verification / constraints

- `zks prerun` T=1,048,576, output equals `output.json` (225 B); both proofs
  verify `OK`; off/on proof+instance byte-identical.
- No changes to `engine/`, `compiler/`, runtime, manifest/image, proof or
  receipt format; fixed seed; existing slots only; no A=28 proof.
- Example-only CLI sanity: `cargo test --release --offline -p zks --test cli`
  passes; `node compiler/tools/vector-runner.mjs` PASS 102/102; V-05 release
  gate mandatory 10/10 with pinned verifier wasm `3e1f19c3…`.
