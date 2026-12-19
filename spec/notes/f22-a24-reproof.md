# F-22 evidence — fresh A=24 seal for the F-20 production image

> **Historical image note (F-21):** this seal is for the F-20 image
> (`38b817de…bade`). F-21 later changed the ELF/vk (`7d551e91…a1a8`); the
> intermediate F-21 evidence is in [`f21-runtime-startup.md`](./f21-runtime-startup.md),
> and the current F-23 production image/seal is in
> [`f23-minimal-attested-output.md`](./f23-minimal-attested-output.md).

Non-normative acceptance evidence for `tasks/feature/F-22-tasks.md`,
`spec/zksandbox.md` §3.1–§3.5/§7, `images/js-v1/README.md`, and the refreshed
production `images/js-v1/` image whose `image_id` moved from F-12's
`9521af61…9b91` to F-20's `38b817de…bade`. No receipt/artifact/manifest wire
field changed; no A=26/A=28 proof was attempted.

## Cycle measurement and smallest padded T

The refreshed production image (`images/js-v1/`, ELF 28,640 B,
`image_id = 38b817de0309ec2ac38f5b15b75eaa2219c3bfbf76d7f6891dc1e07f653be0405a01a59284f5e395e6e342709388bade`)
was packaged with the standard hello script and run under `om run` with
`--hash sha384 --ram-log-words 24 --input-log-words 18 --output-log-words 8`
and a `ulimit -v 7000000` safety cap. Bisection on `--max-cycles`:

| `max_cycles` | result |
|---|---|
| 1,835,419 | fails (nonzero, cycle budget exhausted) |
| **1,835,420** | **succeeds**, exit_code 0, status OK, `steps_used=40` |
| 2,097,152 | succeeds, exit_code 0, status OK, `steps_used=40` |

The runtime needs **1,835,420 backend cycles** (down from ~3.82M for the old
61 KiB ELF: runtime init + SHA-384 over the 28,640 B artifact). The backend
pads the trace length to the next power of two (§3.3/§4.3), so the smallest
admissible padded trace is **T = 2^21 = 2,097,152**. `images/js-v1/package.py`
now packages the host-derived `max_cycles = 2,097,152` by default (previous
`4,194,304`/T=2^22), and `images/js-v1/README.md` records that choice. This
changes only the run region/limit, not the manifest, `image_id`, ELF,
`vk.bin`, or artifact hashes.

## Fresh real A=24 proof

Command (shipping path, real `ligerito` / `provable-120` / `sha384`; no
hand-built receipt/proof fields):

```bash
V01_IMAGE_DIR=images/js-v1 V01_A=24 V01_CAPTURE_DEFAULT_LOWER=1 \
  V01_SAVE_DIR=/tmp/f22-a24-fixture node verifier/v01-e2e.mjs
```

Captured result (local 12 GiB WSL2 host, 2026-12-20; `ulimit -v 9000000`
safety cap):

```json
{
  "image_id": "38b817de0309ec2ac38f5b15b75eaa2219c3bfbf76d7f6891dc1e07f653be0405a01a59284f5e395e6e342709388bade",
  "compiler_image": "34a6fcbe4d787814623ff0f515dbe60838e0f3ee1713adfea7df38ae62363ac5e4861b161f842dc3ebcb19de0f693826",
  "artifact_hash": "a54e5a72fd7c91c4ff57c7802cf6100f6ef6e7e64573c08be9031d54a72d58ac2861a6b82d24df1fc1f312f7d410d5be",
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
  "proof_bytes": 632534,
  "prove_peak_rss_kib": 3689340,
  "prove_peak_rss_mib": 3602.9,
  "prove_wall_seconds": 105.935,
  "proof_sha384": "b12f615a6fcd4b0b46ee7e934aa280f0c07110bf4d02374653d5e33417bc9c1ccad06a2cd3417cc83d5d42b6bafdb3e5",
  "instance_sha384": "316f0a014b94035a5dc8b0d75bd94cce8e7a716d582af6bdbde8ccb548bf02e0c60373147feb1d5816afdf2e447bc4da",
  "receipt_bytes": 1265659,
  "receipt_sha384": "fc5e7c42c5359afcb8b518d5a4829838450e25c8279b768360fdea8d180bef7e5324c073cbadcdcf33e0e0a1afcbbcd6",
  "om_verify": "OK",
  "zkvm_backend_verify": "OK input_len=29131 output_len=671 exit_code=0",
  "f08_verifier": "OK seal verified",
  "tamper_output_reject": "VR-B6 supplied output bytes do not hash to output_hash"
}
```

- The real `om prove` instance is `T = max_cycles = 2,097,152` (already a
  power of two), proof 632,534 B, peak RSS **3,689,340 KiB = 3,602.9 MiB
  (~3.52 GiB)**, wall **105.9 s** (down from F-12c's T=2^22, 704,278 B,
  6,954.1 MiB, 294.1 s on the old image).
- Verified independently by `om verify` (`OK`), `zkvm-backend::verify`
  (`OK input_len=29131 output_len=671 exit_code=0`), and shipping F-08
  `verifier.wasm` (`OK seal verified`); tampered output bytes reject with
  exact `VR-B6`.
- `steps_used = 40` is the runtime §4.3 wasm-boundary count and is distinct
  from backend `T = 2,097,152`; program output `hello` stays separate and
  hashes into `output_hash`.
- Rebuild check: `bash images/js-v1/build.sh /tmp/f22-build` verifies the
  tracked manifest (`image_id` unchanged) and now packages
  `max_cycles = 2,097,152` (hello region 29,121 B for empty input).

## Gates / preserved evidence

- `python3 images/js-v1/test_runtime_integration.py` PASS with the refreshed
  image/packaging (all metering/limit paths).
- Strict v1 vector runner **102/102** gap-free; F-20 gate
  `F20 JSON-NUMBER PASS`; V-05 release gate **mandatory 10/10** (V-01 live
  A=20 evidence, V-02, V-03, V-04, V-05a/b, F-08 Node/browser 17/17 and
  deterministic verifier build all green; F-05b/P-02 remain explicitly
  gated/pending and uncounted).
- Historical F-12c A=24 seal in `spec/notes/f12-runtime-integration.md`
  remains evidence for the old 61 KiB image (`9521af61…9b91`); this note is
  the current A=24 production seal for the refreshed F-20 image
  (`38b817de…bade`).
