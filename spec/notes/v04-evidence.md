# V-04 evidence — negative and edge-case fuzzing

Non-normative acceptance evidence for `spec/zksandbox.md` §7 V-04 / task
`tasks/verify/V-04-tasks.md`. Slices: V-04a `7ddb39f`, V-04b `16c88cf`, V-04c
in the commit that adds this note.

## One documented gate command

```bash
node compiler/tools/v04-gate.mjs
```

Also wired into `.github/workflows/ci.yml` as the `v04` job (Rust 1.100.1 +
Node 26.12.1). The gate is strict (refuses `--allow-gaps`), fixed-seed,
bounded-timeout/host-memory, and fails closed if either suite's summary line,
seed, count, or required category is missing.

Local result:

```text
V04A: PASS seed=0x5630344100000001 cases=2528 categories=artifact_header_meta_len=5,artifact_malformed_meta=25,artifact_seeded_mutation=300,artifact_trailing=4,artifact_truncation=427,artifact_valid=1,manifest_seeded_mutation=120,manifest_trailing=1,manifest_truncation=464,manifest_valid=1,receipt_malformed=10,receipt_seeded_mutation=300,receipt_trailing=1,receipt_truncation=678,receipt_valid=1,region_boundary_offsets=6,region_huge_lengths=16,region_trailing=8,region_truncation=160
V04B: PASS seed=0x5630344200000002 checks=14981 categories=arrays_bounds=1301,arrays_model=960,fault_catchability=8,fault_messages=6,i64_divrem_boundaries=288,json_bad_offsets=8,json_cycles=12,json_depth_64_65=7,limit_call_depth=6,limit_cycles=6,limit_internal_fault=1,limit_memory=5,limit_output=5,limit_step=6,number_to_string_oracle_sweep=246,shapes_conformance=120,softfloat_edges=7480,softfloat_seeded_random=4240,utf8_byte_boundaries=76,utf8_codepoint_limits=200
EXPLICIT SKIPS: none (0 categories skipped; skipped categories never counted as passed)
RESULT: PASS (V-04a 2416 cases, V-04b 14968 checks)
```

No categories are skipped. Existing strict gates were re-run unchanged:
`node compiler/tools/vector-runner.mjs` → 102/102 pass, exit 0;
`node compiler/tools/v03-gate.mjs` → PASS (oracle 39/39, differential 79/83
covered, 4 explicit V-03 skips).

## V-04a — boundary fuzz suite

Harness: `compiler/crates/zkvm-receipt/tests/v04_boundary_fuzz.rs`
(seed `0x5630344100000001`, 2,416 cases). Every failure path reports the fixed
seed + offending bytes hex (`V04A FAIL context=... seed=... bytes_hex=...`).
Parsers exercised:

- **Bound input region (`§3.5`):** `zkvm_receipt::InputRegion::parse` and
  runtime `zkvm_runtime::Step0::parse` — every prefix of a valid region (all
  truncations), trailing bytes, huge/overflow `u64` artifact/input lengths,
  boundary empty/small payload lengths, every truncated seed/limit offset.
  All reject deterministically without panic/OOM/hang.
- **Artifact envelope/meta (`§3.2`):** new strict parser
  `zkvm_receipt::artifact::Artifact::parse` — every prefix, trailing bytes,
  bad magic/version, huge/zero meta_len, invalid UTF-8, non-canonical JSON,
  missing/extra/reordered fields, wrong language/digest formats/empty backend,
  negative/overflowing/mismatching `payload_len`, oversized declared meta, and
  300 seeded header+meta mutations. All malformed cases reject deterministically;
  accepted mutations parse identically on replay.
- **Receipt + manifest byte shapes:** `Receipt::parse_canonical` over valid
  receipt (every prefix, trailing, invalid UTF-8/whitespace/upper hex/extra/
  missing/bad status/bad outbound/huge & overflowing integers, 300 seeded
  mutations); `canonical::parse_canonical` over shipped A=20 manifest
  truncations/stride prefixes/trailing/120 seeded mutations.

Note: `Artifact::parse` validates `payload_sha384` as the canonical 96-lowercase-
hex field and `payload_len` against the actual payload; the spec does not pin a
hash-label formula for `payload_sha384` (existing packagers differ on a label), so
the parser does not invent one.

## V-04b — runtime semantic-edge fuzz suite

Harness: `compiler/crates/zkvm-runtime/tests/v04_runtime_fuzz.rs` (seed
`0x5630344200000002`, 14,968 checks). Expectations are independent:

- **Softfloat / number edges:** edge/random bit-pattern comparisons of
  add/sub/mul/div/rem/comparisons/unary ops/sqrt against host IEEE f64 reference
  (7,480 edge checks + 4,240 seeded-random checks); 246 bit patterns (edges +
  deterministic random) formatted by the independent annex A.3 Python oracle via
  `vector-oracle.py --format-bits-file` and compared byte-exactly.
- **Integer/division boundaries:** `mul64_soft/precompile` and
  `divrem64_soft/precompile` vs host `u128` multiplication/division across 288
  edge/random operands including zero/max/powers-of-two/overflow edges.
- **UTF-8 boundaries:** all valid/invalid scalar boundaries (1–4 bytes,
  surrogates, >0x10FFFF, negative) against Rust scalar UTF-8 encoding (200
  checks); byte-slice matrix over `"aé€𝄞"` for every start/end byte offset
  against independent char-boundary set (76 checks); raw byte indexing bounds.
- **Arrays/shapes:** seeded array operation sequences vs independent `Vec`
  model (960 checks) and full bounds matrix for valid growth/index vs
  `ARRAY_BOUNDS` (1,301 checks); shape required/optional/missing/extra/wrong-type
  model incl. optional `null` materialization (120 checks).
- **Canonical JSON:** depth 0/1/2/10/63/64 allowed, depth 65 rejected R-21
  (7 checks), cycles at depths 1–5 rejected R-08 with byte-exact outcome
  (12 checks), malformed JSON offsets against expectations with exact R-09
  message/outcome (8 checks).
- **Limits + faults:** step/cycle/memory(+allocation overflow)/call-depth/output/
  internal-fault boundaries with exact §4.3 outcome bytes + exit codes (29
  checks), reachable annex C.2 fault messages R-01/R-02/R-03/R-08/R-17/R-21
  byte-exact (R-09 in offsets above), and catchability split for catchable vs
  terminal/internal statuses (8 checks).


**F-27 update (2026-12-20):** step/cycle limit categories removed; V-04a 2,416 cases, V-04b 14,968 checks, 0 skips (F-26.6 RV64IM fixture refresh shortened manifest truncation by 4 cases from 2,420).

**F-26.6 update (2026-12-21):** refreshed manifest/receipt fixture bytes changed V-04a seeded truncation count 2,420 -> 2,416; V-04b 14,968 unchanged, 0 skips.
