# F-21 evidence — runtime startup cost (SHA-384 commitments + ELF size)

> **Superseded direction (2026-12-20 F-23 ruling):** F-23 moves module
> commitments/hashing out of the guest entirely (§3.3.1), so the production
> direction becomes script-sized cycles with native derivation. This F-21
> software/ELF optimization and precompile study remain the exact fallback
> evidence; F-23 has now rebuilt the production image with guest hashing
> removed (see [`f23-minimal-attested-output.md`](./f23-minimal-attested-output.md)).

Non-normative acceptance evidence for `tasks/feature/F-21-tasks.md`,
`spec/zksandbox.md` §3.3–§3.4/§4.3/§9.2.3, and the P-04 startup levers in
[`p04-hello-memory.md`](./p04-hello-memory.md). Slices: F-21a (RV64I SHA-384
compression), F-21b (ELF size reduction), F-21c (precompile study, measurements,
fresh production seal and evidence). No receipt/artifact/manifest wire format
or commitment semantics changed; no A=26/A=28 proof was attempted.

## F-21a — RV64I SHA-384 compression

Baseline (`images/js-v1/` from F-20/F-22): production hello ELF 28,640 B
(artifact 29,049 B = 227 artifact blocks + 3 domain/output/outbound hash
blocks = 230 SHA blocks), measured `om run` threshold **1,835,420** backend
cycles, i.e. **~7,980 cycles/block** on average including the fixed runtime
startup (P-04 predicted ~8k/block from 478 blocks / ~3.82M cycles for the old
61 KiB image). The guest computed SHA-384 over the artifact with a scalar C
loop using an `u64 w[80]` stack schedule and `-Os`; its SHA compressions were
the dominant startup cost.

`images/js-v1/sha384_rv64i.S` replaces the C block function with hand-written
RV64I-strict assembly (`sha384_block`):

- 16-word rolling message schedule held in registers (`s0..s11,t0..t3`), no
  `w[80]` stack array;
- 80 rounds executed as five 16-round iterations of unrolled `ROUND`/`SCHED`
  assembler macros, using state-role rotation at the macro call sites (no
  per-round state moves);
- rotates as explicit shift/or pairs (RV64I has no rotate instruction), `CH`/`MAJ`
  and additions inlined, `K` in `.rodata`, big-endian block load via a compact
  helper (byte loads, safe for any alignment);
- no new instructions/extensions, no wire or commitment change.

`images/js-v1/runtime_shim.c` keeps the SHA-384 init/update/final padding and
domain-hash logic unchanged and calls the assembly `sha384_block`.
`images/js-v1/build.sh` compiles the new `.S` file into the production ELF.

Digest verification: the SHA-384 functions were tested on the host against
`python3 hashlib.sha384` and `sha384sum` for the FIPS `abc` vector and byte
lengths `0,1,111,112,113,127,128,129,255,256,1000,28640` (all byte-identical),
and the rebuilt `images/js-v1/` runtime was run under `om run` with the claim
tuple's `artifact_hash`, `input_hash`, `output_hash` and
`outbound_requests` checked independently against Python `hashlib` — all
matched. The full F-12b integration suite also passes (statuses/messages,
input/seed/output/outbound hashes and limits unchanged).

F-21a measurement (production image rebuilt with the asm block; manifest
refreshed because the ELF/vk change):

| image | ELF | artifact | SHA blocks | hello threshold cycles | avg cycles/block |
|---|---|---|---|---|---|
| F-20 baseline | 28,640 B | 29,049 B | 230 | 1,835,420 | ~7,980 |
| F-21a (asm SHA) | 32,336 B | 32,745 B | 259 | 1,644,980 | ~6,351 |

The assembly block itself is faster, but the 16-round unrolled code grew the
ELF by 3,696 B, adding 29 SHA blocks; the net hello threshold improvement at
F-21a alone was only ~1.12×. (This also showed that every 128-byte artifact
block costs ~6.2k cycles and every ELF byte costs both copy/parse and hash
work — ELF size is as important as per-block speed.)

## F-21b — ELF size reduction

`images/js-v1/build.sh` now builds the production image with:

- Rust runtime-ABI flags `-C opt-level=z -C lto=fat -C embed-bitcode=yes
  -C codegen-units=1 -C panic=abort` (in addition to the existing pinned source
  path remapping), removing unreachable generic/format code via fat LTO;
- clang `-Oz` for the guest C sources;
- lld `--icf=all` in addition to the existing `--gc-sections -s` strip.

No behaviour changed: manifest/profile/wire layout is identical except the
normal ELF/vk/image_id hashes for the smaller binary; the F-12b suite passes
and all claim digests match `hashlib`.

| image | ELF | artifact | SHA blocks | hello threshold cycles | avg cycles/block |
|---|---|---|---|---|---|
| F-20 baseline | 28,640 B | 29,049 B | 230 | 1,835,420 | ~7,980 |
| F-21b (asm SHA + LTO/-Oz/ICF) | **24,168 B** | **24,577 B** | **196** | **1,279,220** | **~6,527** |

- Overall measured hello startup drop: **1,835,420 → 1,279,220 cycles
  (1.435×)**, ELF 28,640 → 24,168 B, SHA block count 230 → 196.
- The marginal cost of one extra 128-byte artifact block was measured on the
  final image by padding the region artifact by 1,280 B (10 blocks):
  threshold 1,279,220 → 1,341,200 = **6,198 cycles per block** (SHA block
  plus parse/copy share), confirming the optimized assembly block is ~5.3k
  SHA cycles plus per-byte runtime parsing/copying.
- Threshold is still above `2^20 = 1,048,576`, so the smallest padded trace
  remains **T = 2^21 = 2,097,152** (no padded-T drop yet).

### Why the ≥5× acceptance target is not met in pure RV64I software

A SHA-512/384 compression is 80 rounds of 64-bit add/xor/rotate work. RV64I
has no rotate instruction, so each logical rotate costs shift+shift+or (3
instructions), and every round has 6 state rotates plus 4 schedule rotates
(rounds 16..79) before additions/CH/MAJ. The instruction-count floor is
~3.8–4.4k instructions per block even with a perfect register schedule; the
assembly implementation measures ~5.3k SHA cycles per block incl. K loads and
loop/prologue, plus ~0.9k per-block share of the runtime's artifact
parse/copy loop. With 196 blocks that is already ~1.0M–1.28M cycles before any
useful script work. Reaching the task's ≤367k-cycle (5×) goal would require
either a ~4× smaller ELF (impossible with the required runtime) or a
~5× fewer-cycle block primitive — i.e. a backend precompile or a spec-ruled
change to the artifact binding. No approximation or commitment change was
made to claim the target; the exact software path is what ships.

## F-21c — precompile option study + fresh production seal

### Option study: SHA-384/512 compress precompile (Tier-2 family)

The existing Tier-2 design (`spec/zksandbox.md` §9.2.3) defines selectors
`a7=3` `sha256_compress`, `a7=4` `sha256_extend`, `a7=5` `keccak_permute`;
SHA-384 uses the SHA-512 compression function (different IV, 48-byte output,
128-byte block, 80 rounds). A `sha384_compress` (or shared `sha512_compress`)
gadget would therefore be a new spec-ruled Tier-2 entry, not an existing menu
item, and requires a new image/precompile manifest entry plus KATs and proof
smoke.

Sketch if pursued in F-13-family work:

- **ABI:** selector `a7=6` (free next to 3/4/5), `a0` = 8-byte-aligned pointer
  to a 128-byte message block, `a1` = 8-byte-aligned pointer to the 64-byte
  state `H0..H7` in big-endian u64 words; compress in place, return `a7=0`;
  runtime-internal only (no script builtin), same 8-byte alignment/bounds
  preconditions and INTERNAL_FAULT break rules as §9.2.3. Padding/length
  encoding stays in runtime code; the guest SHA-384 wrapper calls the
  precompile per block when the manifest lists it, which changes only image
  manifest/`image_id`, not receipts or commitment semantics.
- **Witness budget sketch:** naive per-round witness is 8 state words + one
  message-schedule word = 9×64 = 576 bits/round; 80 rounds = 46,080 bits,
  far over the 7,680-bit reserve of one c=6 64-cycle SIMD instance (even an
  aggressive Boolean-constraint gadget encoding of the round state will need
  on the order of ≥15–30k witness bits). This needs a layout ruling (raise
  `c`, or a dedicated multi-instance block gadget) and measured witness/memory
  impact — not a silent widening. Expect O(100–400) virtual cycles per block
  as a row-level gadget (plus witness rows) depending on the layout; even
  ~200 cycles/block would cut the 196-block SHA cost from ~1.0M to ~40k
  cycles, bringing hello startup to ~0.1–0.3M cycles and allowing T=2^19/2^20,
  a ~5–10× total startup win.
- **Recommendation:** do not bundle this into v1/0.1.x F-21a/b (wire/profile
  stability, new circuit gadget/layout work, and the existing 7,680-bit
  reserve cannot hold a naive block gadget). Pursue it as a separate
  F-13-family Tier-2 feature on a 2.0.x image with an explicit spec §9.2.3
  selector entry, KAT vectors vs the exact soft SHA-384, witness-budget and
  layout ruling, proof smoke, and a measured soft-vs-precompile byte-identity
  test. Until then the optimized software path is the exact production floor.

### Fresh A=24 seal for the F-21 image

The production manifest changed twice (F-21a/F-21b ELF/vk refreshes), so the
F-22 seal for the F-20 image (`38b817de…bade`) is historical. A fresh real
`om prove` on the final F-21 image (`7d551e91…a1a8`, ELF 24,168 B) was run via
the shipping path:

```bash
V01_IMAGE_DIR=images/js-v1 V01_A=24 V01_CAPTURE_DEFAULT_LOWER=1 \
  V01_SAVE_DIR=/tmp/f21-a24-fixture node verifier/v01-e2e.mjs
```

Captured result (local 12 GiB WSL2 host, 2026-12-20; `ulimit -v 9000000`):

```json
{
  "image_id": "7d551e919619841d7f40e66b918022e589cc9c459230993a853785a83ac2b3deeae2b4f0cf3b9e556a7f96c5f5aae1a8",
  "compiler_image": "34a6fcbe4d787814623ff0f515dbe60838e0f3ee1713adfea7df38ae62363ac5e4861b161f842dc3ebcb19de0f693826",
  "artifact_hash": "c511ded0e945a63ecaa263499121b4b8128663104176159ba6c668831a51a1ac808430d2672edb1ed9ea1c036c9333ee",
  "input_hash": "eee2d140adcda91f5e31ca9615398bbb88d77b04f846efb703f91caeb2799a46e4450c868f14dc8a697f558d9d1d7b5c",
  "output_hash": "f7b380da03a6bcf88bdd66d442589bc535224dd61004f8c598e48ab3722beb9d065063a533301ad8b46345c28970282b",
  "program_output_hex": "68656c6c6f",
  "status": "OK",
  "steps_used": 40,
  "step_limit": 10000000,
  "run_memory_limit": 67108864,
  "max_cycles": 2097152,
  "backend_T": 2097152,
  "exit_code": 0,
  "proof_bytes": 635702,
  "prove_peak_rss_kib": 3685696,
  "prove_peak_rss_mib": 3599.3,
  "prove_wall_seconds": 95.317,
  "proof_sha384": "08e1cbaa0caa7135cfa7517bc29e37786cfd1b37d99cc7dca291df045bb06c3b2df84fa06f9dd097655b56a5504633e5",
  "instance_sha384": "0bafe5092d10b08e39aca4f84be12af43e86e0181708152f8b2e477648bd0016684fccd9e8d137c68fc936dd37df726c",
  "receipt_bytes": 1271995,
  "receipt_sha384": "5bdc90b21c3b6edf8614e8ad5a2f8b5cd75498a527136c65780de03f41f46d40ac2111ddc46aa5012151646bc34cf88f",
  "om_verify": "OK",
  "zkvm_backend_verify": "OK input_len=24659 output_len=671 exit_code=0",
  "f08_verifier": "OK seal verified",
  "tamper_output_reject": "VR-B6 supplied output bytes do not hash to output_hash",
  "pack_output": [
    "image_id: 7d551e919619841d7f40e66b918022e589cc9c459230993a853785a83ac2b3deeae2b4f0cf3b9e556a7f96c5f5aae1a8",
    "artifact_hash: c511ded0e945a63ecaa263499121b4b8128663104176159ba6c668831a51a1ac808430d2672edb1ed9ea1c036c9333ee",
    "artifact_bytes: 24577",
    "region_bytes: 24659"
  ],
  "prove_summary": [
    "T: 2097152",
    "exit_code: 0",
    "input_len: 24659",
    "output_len: 671",
    "proof_bytes: 635702"
  ]
}
```

- Verified by `om verify` (`OK`), `zkvm-backend::verify`
  (`OK input_len=24659 output_len=671 exit_code=0`), and F-08
  `verifier.wasm` (`OK seal verified`); tampered output rejects `VR-B6`.
- `steps_used=40` (runtime §4.3 count) ≠ backend `T=2,097,152`; proof 635,702 B,
  peak RSS 3,599.3 MiB (~3.52 GiB), wall 95.3 s. (The smaller ELF reduces
  executed cycles, but the padded T for this image remains 2^21, so prover
  RSS is still dominated by T=2^21.)
- `bash images/js-v1/build.sh /tmp/...` verifies the tracked F-21 manifest;
  `python3 images/js-v1/test_runtime_integration.py` passes; strict v1 runner
  **102/102**; F-20 gate `F20 JSON-NUMBER PASS`; V-05 release gate mandatory
  **10/10** all green (V-01 A=20, V-02, V-03, V-04, V-05a/b, F-08 Node/browser
  and deterministic verifier build). No A=26/A=28 proofs.

## Verdict / follow-up

- **Implemented and verified:** faster exact RV64I SHA-384, LTO/size ELF
  reduction (`28,640 → 24,168 B`), exact digest/claim identity, refreshed
  production manifest/image/evidence and fresh A=24 seal, F-12b suite and
  all strict gates green.
- **Measured result:** hello threshold `1,835,420 → 1,279,220 cycles`
  (**1.435×**), padded T remains `2^21`; the brief's **≥5× acceptance target is
  not met** by pure RV64I software (instruction-floor/layout analysis above).
  The F-21c study recommends a spec-ruled Tier-2 SHA-384/512 compress
  precompile as the only realistic path to ≥5× and a padded-T drop; no
  approximation or wire/commitment shortcut was taken.
