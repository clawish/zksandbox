# F-20 evidence — canonical JSON number fast path / outbound argument serialization

Non-normative acceptance evidence for `tasks/feature/F-20-tasks.md`,
`spec/language/js.md` annex A.3/A.5, `spec/zksandbox.md` §3.5/§4.3,
and the P-04 findings in `spec/notes/p04-hello-memory.md`. Slices: F-20a
`0981864` (exact JSON number fast path/fallback + oracle vectors), F-20b
`27b0b4b` (constant outbound lowering + single-pass runtime validation +
gate), F-20c in the commit adding this note (measurements, refreshed production
image/evidence, TASKS/PLAN). No receipt/artifact/manifest wire field changed;
no A=26/A=28 proofs.

## F-20a — exact JSON number serialization fast path

- `compiler/tools/lower/lower.mjs` `compileJsonStringify.emitNumberLike` now
  has an exact fast path for integer-valued binary64 in `[-2^53, 2^53]`:
  `f64.trunc(x) == x` plus range check, `i64.trunc_f64_s`, then an exact
  i64/decimal-digit loop into the JSON buffer. `-0` emits `"0"`, non-finite
  values emit `null`, and no exponent/shortest-roundtrip search runs for the
  safe-integer case. Everything else uses exact Annex A.3:
  - production runtime-ABI lowering imports `zkrt_number_to_string`
    (conditionally, only when a JSON number fallback is reachable), which calls
    `zkvm_runtime::math::number_to_string_bits` (existing exact A.3 printer) and
    returns a runtime string;
  - `JSON.stringify` of constant scalar literals is exact-compiled to its
    canonical JSON string (`jsonConstNumber`/`jsonEscapeConstString`).
- `compiler/crates/zkvm-runtime/src/lib.rs` `json_number` uses the same safe
  integer fast path and exact `number_to_string_bits` fallback for large ints,
  fractions, exponent forms, `-0` and subnormals; direct runtime API exactness
  is covered by `rt2::json_number_serialization_exact_annex_a3_fastpath_and_fallback`.
- Independent oracle: `compiler/tools/f20-json-number-oracle.py` evaluates the
  vector scripts with exact binary64 values and the existing exact-rational
  Annex A.3 formatter (`vector-oracle.py`), no lowering/runtime/JS engine.
- Vectors `vectors/extensions/f20-json-number/` (5 cases): literal integers/-0/2^53
  boundaries, fractions/exponent/subnormal/max, large ints/1e21 exponent forms,
  NaN/±Infinity/strings/booleans/null, and dynamic safe-integer fields. The
  strict gate `compiler/tools/f20-json-number-gate.mjs` executes lowering in
  Node and checks byte-exact outputs against the oracle:

```bash
node compiler/tools/f20-json-number-gate.mjs
# F20 JSON-NUMBER PASS: vectors=5 oracle=5 fastpath=ok outbound_const=475B dynamic_helper=ok runtime_exact=ok v1_corpus=unchanged
```

## F-20b — outbound lowering and single-pass runtime validation

- For a constant record literal passed to `outbound.request`, lowering now
  computes its canonical JSON at compile time (`tryConstOutboundJson` follows
  the same inferred/declared record field and integer-key order as
  `compileJsonStringify`) and emits one string literal. The two-call outbound
  script lowers to a 475-byte WASM (vs. the previous inline record +
  `compileNumberToString` expansion) with no `zkrt_number_to_string` import.
  Dynamic outbound records still use the general JSON serializer (fast path for
  safe ints, exact runtime fallback for other numbers).
- `Runtime::outbound_request_canonical` validates the parsed object with the
  existing JSON-shape/R-17 rules and stores the lowering-produced canonical JSON
  bytes directly in `outbound_requests` (one serialization pass).
  `images/js-v1/runtime-abi` keeps `parse_outbound_json` and its canonical
  syntax/object checks, and uses lightweight `output_write_checked` /
  `crypto_sha256_checked` helpers with identical shape/R-17 validation. This
  avoids retaining the generic `json_write` serializer in the production ABI
  and shrinks the production ELF from 61,144 B to **28,640 B**.
- The gate additionally checks constant outbound lowering (≤1024 B, no helper
  import) and dynamic non-safe JSON (imports `zkrt_number_to_string`), and runs
  the runtime `rt2` test suite (`6 passed`).

## F-20c — measurements, refreshed production image and gates

Refreshed production A=24 image (`images/js-v1/`):

- `image_id = 38b817de0309ec2ac38f5b15b75eaa2219c3bfbf76d7f6891dc1e07f653be0405a01a59284f5e395e6e342709388bade`
- `compiler_image = 34a6fcbe4d787814623ff0f515dbe60838e0f3ee1713adfea7df38ae62363ac5e4861b161f842dc3ebcb19de0f693826`
- `artifact_hash = a54e5a72fd7c91c4ff57c7802cf6100f6ef6e7e64573c08be9031d54a72d58ac2861a6b82d24df1fc1f312f7d410d5be`
- `payload_len = 28640`; `payload_sha384 =
  0461cfdb2439df8057b5cf30ebfaa78a6685b1dbbae94df29aec47e860e2c97129b678debe7a721275e901749a3843e8`;
  `vk.bin` sha384 =
  97a2eea2957f969f2665086aa1c21b0814a1bffe23971521763b8ab663655f9770016e5c38acf97cc6ba1bf0f02fb29d.
  Clean default build verifies the refreshed tracked manifest; F-12 proof
  evidence remains the historical seal for the earlier 61 KiB production image.

Measurements (`om run`, local 12 GiB WSL host, `ulimit -v 7000000` safety cap):

| case | before (P-04) | after F-20 |
|---|---|---|
| production hello image ELF | 61,144 B | **28,640 B** |
| hello at `max_cycles=4,194,304` | OK, ~1.59 GiB RSS | OK, `steps_used=40`, 859,484 KiB (~0.82 GiB), wall 1.70 s |
| two-call outbound script ELF | ~92 KiB | **63,624 B** |
| outbound threshold `max_cycles` | fails at 10,000,000, passes at 11,000,000 | **fails at 4,000,339, passes at 4,000,340**; passes at 4,194,304 |
| outbound peak RSS | 6.49 GiB (6,492,596 KiB) | **1,664,752 KiB (~1.59 GiB)** |
| outbound `steps_used` (F-12b) | 535 | **104** |
| F-12b suite peak RSS / wall | 6.49 GiB | **3,271,604 KiB (~3.12 GiB) / 44.3 s** |

Outbound command (built with `ZKVM_SCRIPT` on the refreshed production recipe):

```bash
# script: __call("outbound.request", [{"b": 2, "a": 1}]); __call("output.write", ["ok"]);
ZKVM_SCRIPT=/tmp/f20-outbound.js bash images/js-v1/build.sh /tmp/f20-out-img
ulimit -v 7000000
om run --elf /tmp/f20-out-img/runtime.elf --input <region with max_cycles=4194304> \
  --hash sha384 --ram-log-words 24 --input-log-words 18 --output-log-words 8 --max-cycles 4194304
# exit_code 0; status OK; steps_used=104; output_hash=dd0e5f4c... ("ok");
# outbound_requests=eaa9a6a141b1... = sha384('[{"b":2,"a":1}]')
```

The outbound run now fits the hello baseline cycle/RSS envelope (passes the
same 4,194,304 `max_cycles` cap); the threshold dropped from >10.5M to
4,000,340 cycles and peak RSS from 6.49 GiB to ~1.59 GiB. The F-12b suite
passes with peak ~3.12 GiB (other limit tests dominate that suite peak).

## Gates / refresh note

- `F20 JSON-NUMBER PASS` (5 vectors, oracle/fast path/outbound shortcut/dynamic
  helper/runtime exact); `cargo test -p zkvm-runtime --test rt2` 6/6;
  `cargo test -p zkvm-runtime` full suite green; strict vector runner
  **102/102**; V-02..V-05 release gate mandatory **10/10**.
- Lowering changes refreshed V-01 live evidence (`proof_bytes=570,374`, peak
  RSS ~1.90 GiB, wall ~41.7 s) and `images/js-v1-a20/README` / V-05b line
  (`artifact_hash=51cf1416…`, `compiler_image=34a6fcbe…`). A20
  manifest/image_id/ELF/vk remain unchanged.
- `images/js-v1/README.md` and `manifest.json` updated to the F-20 production
  image hashes; `images/js-v1/test_runtime_integration.py` passes.
- F-22 subsequently measured this refreshed image at 1,835,420 cycles and
  re-proved it with the smallest padded trace T=2^21; F-21 then optimized
  startup to 1,279,220 cycles and refreshed the manifest again; see
  [`f22-a24-reproof.md`](./f22-a24-reproof.md) and
  [`f21-runtime-startup.md`](./f21-runtime-startup.md).
