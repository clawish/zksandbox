# F-26 close evidence — RV64IM M extension and production layout c=6

**Status:** **F-26 CLOSED / DONE 2026-12-21** (F-26.7 evidence + close; merges the
F-26.8 c6 layout note and all later F-26 slices). This is the single F-26 close
record. Earlier F-26.1–F-26.3 c7 layout/decoder work remains historical in
[`rv64im-c7.md`](./rv64im-c7.md); production is c=6 throughout.

**Owner update 2026-12-21(f) — target withdrawn:** the owner withdrew the
≤128-slot (goal 64–80) multiply target after the measured c6 result and accepted
the production counts (`mul` 93, `mulw` 29, `mulhu` 174, `mulhsu` 177, `mulh` 180
trace slots; div/rem 772–786). F-26.4 is closed as target-withdrawn/accepted; no
further optimization is required and no c8/width/field/column/wire/`backend.id`
change was made. The earlier measurement record is retained below for history.
No layout or code change is part of the F-26.7 close (docs/tasks/evidence only).

## 1. Owner ruling and production layout arithmetic (c=6)

Ruling: RV64IM is the runtime ISA contract; all 13 RV64M instructions execute
as multi-row macros (latency not architecturally fixed), with no legacy
c6/RV64I `mul64`/`divrem64` compatibility path. Production layout returned to
**c=6** per owner ruling 2026-12-20(g) after P-07–P-10 measurements; c=7 remains
historical probe layout only.

`om-circuit::Params::default().log_cycles = 6`,
`om-protocol::keygen::LOG_CYCLES = 6`, and `om-format::LOG_CYCLES = 6` are
unconditional. `FIELDS` is unconditionally the 41-field default table; there
are no probe features/fields (`p09_*`/`p10_*`/`pw_x*`) in production after
F-26.11.

| property | production c6 | historical c7 |
|---|---:|---:|
| `c` / slots per SIMD instance | **6 / 64** | 7 / 128 |
| committed bits/cycle `W` | 2,048 | 2,048 |
| `NW` bits per instance | **131,072** | 262,144 |
| ordinary fields/cycle | 1,920 | 1,920 |
| `pw` reserve/cycle (`pw64+pw32+pw16+pw8`) | 120 | 120 |
| total fields/cycle | 2,040 | 2,040 |
| field bits/instance (`2,040 × 64`) | **130,560** | 261,120 |
| fixed state (`S_in`+`S_out`) | 512 | 512 |
| used bits/instance | **131,072** | 261,632 |
| spare bits/instance | **0** | 512 |
| reserve bits/instance | **7,680** | 15,360 |
| committed bits/cycle check | `131,072 / 64 = 2,048` | `262,144 / 128 = 2,048` |
| minimum padded `T` | **64** (`2^6`) | 128 (`2^7`) |
| `s1` rows/cycle | **399** | 399 |
| `s1` rows/instance | **25,538** | 51,074 |
| `s2` rows/cycle / instance | 30 / **1,923** | 30 / 3,843 |
| `s1` nnz / `s2` nnz | **158,470 / 252,673** | 316,934 / 505,025 |
| `rho` / `nu` | **15 / 18** | 16 / 19 |
| `FIELDS` | **41** | — |

`om-circuit/tests/circuit.rs::c6_layout_arithmetic` asserts these values
including `FIELDS.len() == 41`, ordinary=1,920, pw=120, state=512,
`NW=131,072`, used=131,072, spare=0, reserve=7,680, `2,040×64+512=131,072`,
committed=2,048, and `s1`/`s2` row counts; the relation test asserts
`(rho, nu) = (15, 18)`. The keygen conversion and default c6 suite remain the
production tests. `backend/reference/vectors/10-cpu/cpu.json` records
`cycles=64`, `NW=131072`, `cycles_per_instance=64`, `used_bits=131072`,
`direct_bits_per_cycle=1228`, `virtual_bits_per_cycle=812`,
`direct_bits_per_instance_state=512`, `s1_rows=25538`, `s2_rows=1923`,
`s1_rows_per_cycle=399`, `s2_rows_per_cycle=30`,
`s1_nnz=158470`, `s2_nnz=252673`.

## 2. M instruction KAT matrix and macro row counts

RV64IM defines all 13 M ops (`om-isa` `Op` variants and M v2.0 reference
`riscv::alu`, also mirrored by the plain `Machine` oracle). Decode accepts
`opcode=0x33`/`funct7=1` for `funct3=000..111` and `opcode=0x3B`/`funct7=1` for
`funct3=000,100,101,110,111`; reserved funct3/funct7 encodings stay `Illegal`.
The bridge maps all 11 Wasm integer mappings to M instructions (`i32.mul`→
`mulw`, `i32.div/rem`→`divw/divuw/remw/remuw`, `i64.mul`→`mul`,
`i64.div/rem`→`div/divu/rem/remu`); generic/fast emitters preserve i32
masking/sign-extension and Wasm divide-by-zero/signed-overflow traps.

The `om-isa` M KAT matrix covers **all 13 ops** over an edge×edge operand matrix
plus seeded randoms, `rd=0` and `rd`/`rs` aliasing, architectural input
preservation, and the semantics below:

| op group | operations | required semantics covered by KATs/oracle |
|---|---|---|
| low multiply | `mul`, `mulw` | low 64 / sign-extended low 32 (`ADDIW`); wrapping |
| high multiply | `mulhu`, `mulhsu`, `mulh` | unsigned high; signed×unsigned high; signed×signed high (sign correction for the signed operands) |
| divide/remainder 64 | `divu`, `div`, `remu`, `rem` | truncation toward zero; `MIN/-1` → `INT_MIN`/0; divide-by-zero → quotient all-ones/remainder dividend; branchless restoring core |
| divide/remainder W | `divuw`, `divw`, `remuw`, `remw` | low-32 unsigned/signed semantics then sign-extended 64-bit result; same zero/overflow rules |

Circuit/proof coverage: `om-circuit/tests/circuit.rs::rv64m_macro_witness_honest_and_corruption_rejected`
accepts an honest `mul`+`divu`+`remw` witness and rejects flipped
`pw64/pw32/pw16/pw8`, `pmul8` `rdv`, and architectural `rdv` bits;
`om-verifier/tests/protocol.rs::rv64m_macro_proof_smoke` proves/verifies a real
c6 program executing `mul`+`divu`. The bridge differential ELF legs execute all
11 M mappings through `clang-20 -march=rv64im` and `om run` against Node Wasm.

**Actual macro trace-slot counts (c6; KAT row counts locked in
`om-isa` `m_macro_tests`):**

| op | baseline rows | final c6 rows | final accounting / note |
|---|---:|---:|---|
| `mul` | 203 | **93** | 36 `pmul8` tiles + 28 add + 14 extract + 14 combine + 1 copy |
| `mulw` | 203 | **29** | 10 tiles + 6 add + 6 extract + 6 combine + 1 `ADDIW` |
| `mulhu` | 203 | **174** | 14 extract + 64 tiles + 49 add + 46 combine + 1 final |
| `mulhsu` | 206 | **177** | same family + 4 final sign rows |
| `mulh` | 209 | **180** | same family + 7 final sign rows |
| `divu`/`remu` | — | **772** | branchless 64-iteration restoring core |
| `divuw`/`remuw` | — | **774** | W operand/result wrappers over core |
| `div`/`rem` | — | **784** | signed magnitude/sign correction over core |
| `divw`/`remw` | — | **786** | signed W wrapper over core |

Per-tile `pmul8` rows use the existing 120-bit/cycle `pw` reserve (64 partial +
56 Dadda carries); other rows are existing ALU rows with no new fields/columns.
F-26.4 round-2 candidates (fused product+accumulate 139 pw bits >120;
lane-select best high 167/170/173; 4×4/Karatsuba blocked) are recorded as
blocked in [`rv64im-c7.md`](./rv64im-c7.md) and historical tasks. **Result:
`mul` 93, `mulw` 29, `mulhu` 174, `mulhsu` 177, `mulh` 180. The ≤128/64–80 target
was withdrawn by owner ruling 2026-12-21(f) and these counts are accepted.**

## 3. Accepted fused-pair precompiles and lowering

Active manifest menu for the new RV64IM production image is the closed fresh
menu **`["mulpair", "divrempair"]`**. Legacy selectors/names (`mul64`,
`divrem64`) are not active selectors/menu entries; only historical RV64I
pinned manifests and the parse-only history allowlist
(`HISTORICAL_RV64I_PRECOMPILES`), negative registry test strings, historical
notes/changelog, and archival probe results mention them.

**`mulpair`** (§3.6 normative ABI; F-26.5/F-26.9; historical note
[`f26.5-glue-mul.md`](./f26.5-glue-mul.md) keeps working name `glue_mul`):
- selectors `a7=7` unsigned×unsigned (`mulhu`), `a7=8` signed×unsigned
  (`mulhsu`), `a7=9` signed×signed (`mulh`); operands `a0=x`, `a1=y`; results
  `a0=lo64`, `a1=high64`; `a2–a6` and original `a7` preserved; other selectors
  trap cleanly.
- **192 executed trace slots** (5 selector dispatch + 173 product core + 12
  branchless sign correction + 2 copies); combined static ECALL expansion
  1029 ROM rows after F-26.10.
- `zkvm-bridge::peephole_mulpair` matches only the exact hazard-free canonical
  triple `mul t,a0,a1; mulh{u|su|h} a1,a0,a1; mv/addi a0,t,0` (t not aliasing
  a0/a1/x0/sp), preserves `a7`/temp including `t=a7`; all else stays baseline
  RV64M (ordinary M emitter tests see no ECALL).
- measured: 192 slots vs two-M 267/270/273 (saves 75/78/81 slots); signed
  guest proof smoke T=256 / 95,830 B / 1.57 s / 96,816 KiB vs T=512 / 119,510 B
  / 1.55 s / 108,804 KiB (provable-120, sha384, ligerito, A=11/I=8/O=8).

**`divrempair`** (§3.6; F-26.10):

| `a7` | mode | results |
|---:|---|---|
| 10 | unsigned 64 | `a0=divu(x,y)`, `a1=remu(x,y)` |
| 11 | signed 64 | `a0=div(x,y)`, `a1=rem(x,y)` |
| 12 | unsigned W | `a0=divuw(x,y)`, `a1=remuw(x,y)` |
| 13 | signed W | `a0=divw(x,y)`, `a1=remw(x,y)` |

- operands `a0=x`, `a1=y`; results `a0=q`, `a1=r`; `a2–a6` and original `a7`
  preserved; other selectors trap. Semantics match RV64M exactly (divide-by-
  zero, signed `INT_MIN/-1`, W sign-extension): **840 executed trace slots**
  (7 dispatch + 40 operand prep + 769 shared restoring core + 8 signed/zero
  correction + 10 W/copy); existing rows only, closed-menu entry.
- `zkvm-bridge::peephole_divrempair` (composed via `peephole_pairs`) matches
  only exact canonical hazard-free `div* t,a0,a1; rem* a1,a0,a1; mv/addi a0,t,0`
  width/signedness pairs, emits selectors 10–13 preserving `a7`/temp; partial/
  mismatched/aliased/reversed/wrong-source/ordinary M sequences stay baseline.
- measured: 840 slots vs two-M 1544 (unsigned64), 1568 (signed64), 1548
  (unsigned W), 1572 (signed W); signed guest proof T=1,024 / 146,774 B /
  1.98 s / 130,240 KiB vs T=2,048 / 193,702 B / 2.25 s / 159,124 KiB.

KATs cover all modes, edges, selector traps/preservation, 192/840 slots;
circuit corruption tests reject tampered witness/result rows; c6 proof smokes
verify `mulpair` (`7 × -3`, `a7=9`) and `divrempair` (signed `-7/3`,
`q=-2,r=-1`). Registry tests exercise the new RV64IM image/menu and reject
legacy/unknown/duplicate menu entries (`IO-B7`); historical RV64I manifests
remain parse-only. Evidence details: [`f26.9-f26.10-pairs.md`](./f26.9-f26.10-pairs.md).

## 4. F-27 contract state (receipt v2, no guest meter, host `(A,T)` admission)

F-27 is the active contract on this F-26 image (evidence
[`t-cost-metering-removal.md`](./t-cost-metering-removal.md)):
- Receipt format **`v=2`**, nine fields
  `{v,image_id,artifact_hash,seal,input_hash,run_memory_limit,output_hash,status,outbound_requests}`;
  historical `v=1` receipts reject `VR-B4` (never reinterpreted). Bound input
  region is `u64be(len(artifact))||artifact||u64be(len(input))||input||seed(32)||u64be(run_memory_limit)`.
  Attested output is `u64be(outbound_len)||outbound_bytes||result_bytes`.
  Nine-status map (`OK=0, ARRAY_BOUNDS=1, SHAPE_MISMATCH=2, STRING_BOUNDARY=3,
  UNCAUGHT=4, MEMORY_LIMIT=6, CALL_DEPTH_LIMIT=7, OUTPUT_LIMIT=8,
  INTERNAL_FAULT=9`); exit 5/`STEP_LIMIT` retired.
- **No guest meter:** `zkrt_op`, cycle-cost table, step/cycle counters,
  `step_limit`/`max_cycles`/`steps_used` removed from bridge/runtime/ABI/shims/
  lowering/vectors/CLI/SDK; semantic memory/call-depth/output limits remain.
- Cost is public padded `T`. Host admission uses `om-sdk::prove_with_budget` /
  `om prove --max-memory-bytes` (and backend wrapper) to admit `(A,T)` against
  prover memory/scratch budget after tracing, refusing pre-proof with
  `SdkError::Resource`/`OutOfModelCategory::Resource` and **no receipt/status**.
  Optional verifier policy `verify_receipt_with_policy` /
  `zkvm-backend::verify_entry_with_policy` / `verifier::verify_seal_with_policy`
  enforces `T <= policy_max_T` from proof-authenticated `log_t`
  (`POLICY-T`), never host-reported cost fields.
- F-26.6 runtime integration executes RV64M arithmetic and M-based softfloat
  multiply/divide in the guest (no RV64I soft-int active loops, no guest cycle
  meter).

## 5. New RV64IM production image, low-A image, and runtime evidence

`images/js-v1/build.sh` builds the A=24 production RV64IM image with custom
target `features:"+m"`, `-march=rv64im`, M-based softint/softfloat, fresh
precompile menu and receipt-v2 packaging. Manifest/profile: `backend.id="rv64im"`,
version `0.2.0`, `pcs=ligerito`, `pcs_profile=provable-120`,
`hash_profile=sha384`, `ram_log_words=24`, max image memory 100,663,296 B,
packaged `run_memory_limit=67,108,864` B, softfloat source hash
`0ef0c443…c21d41` (`zkvm-runtime/softfloat-v1`).

| field | production A=24 image |
|---|---|
| `image_id` | **`f7bd23877c40593336ba50b335328b2f8eff2442f10e53082e7ee1ac8c04223907bddf31838f73ce39f4a5f126d2e0ce`** |
| `artifact_hash` | **`fcd900dfbb7cdc3ae3bc51e7a643086d8713251b9eea723beac23c6bea63992421383a422ad85f546d2c944505c6c0dd`** |
| `payload_len` / `payload_sha384` | **13,608 B** / `396831c8d4c2fd2fe2e73e51bbf1c9146f302f06a4d68080286e59139e2a701b28a4e83457f8ab5424eceb74d217e51f` |
| `precompiles` | **`["mulpair","divrempair"]`** |
| `vk.bin` sha384 | `be1f504f4ca8d3ab55523678fdebe68e7f60d73499919db8fde52b4c15436d0701df6960e0c7ae17008ce24c7e7c4d4c` |
| `compiler_image` | `f74ccfa6eedc2a19e1e7b720c2697d3a24c4ee5557cca0f81378e4f39369ea500549f971186c61e6f9b686a730e4d933` |

The historical RV64I A=24 image (`e0d715b5…f0c4`) and its receipts remain
historical in F-21/F-22/F-23 notes/git history, not reinterpreted. The low-A
A=20 integration image was also rebuilt on the shared M runtime and refreshed
V-01 fixture/evidence: **`image_id =
c0fc137c3fd8e78c8fdcf4c4bafddb18e53aa406438b5839e279304a657ef31c6795eee9ab1d6e8800b35c4b80d3ad53`**,
`artifact_hash =
201ea1a98d8050027936088af2d3326dcc7932f9f858c9d4c713c416fe1afd3392190c6bdfa581e08b20ae23438963ea`,
`payload_len=8,176`, `payload_sha384=c3056028…bf38`.

M instruction evidence in the final stripped A=24 ELF (raw `.text` decode):
`.text` 11,892 B, containing RV64M opcodes `mul`×10, `mulhu`×4, `divu`×2,
`remu`×3; pre-F-26.6 ELF had no `divu`/`remu` and only 2 `mulhu`. The heavy
guest ELF likewise contains `mul`×11, `mulhu`×4, `divu`×2, `remu`×3. Full
runtime/softfloat integration evidence is in
[`f26.6-rv64im-image.md`](./f26.6-rv64im-image.md).

## 6. Measured JS-level workload and A=24 proof evidence

**Real A=24 hello (new production image):** V-01 A=24 live run
(`V01_IMAGE_DIR=images/js-v1 V01_A=24`, A=24/I=18/O=8, hello script) and
`om prove`/`om verify`:

| metric | hello A=24 |
|---|---:|
| `backend_T` | **8,192** |
| `proof_bytes` | **250,910** |
| `prove_wall` | **9.279 s** |
| `prove_peak_rss` | **2,161,512 KiB** (2,110.9 MiB) |
| `exit_code` / status / output | 0 / `OK` / 15-byte minimal attested envelope |
| verification | `om verify` OK; `zkvm-backend::verify` OK (`input_len=14084 output_len=15 exit_code=0`); F-08 wasm OK seal verified; tampered output `VR-B6` |
| receipt bytes | 502,448 |

**JS-level heavy workload** (full JS → Wasm → RV64IM compile → prove → verify;
same guest/input provenance as the script-specific `images/js-v1` recipe with
`ZKVM_SCRIPT` and packaged input region; text-heavy string `trim`/`replace`/
concat + integer multiply/add/mod loop, deterministic, no host functions):

```js
let s = "alpha-beta-gamma-delta-";
for (let i = 0; i < 6; i++) {
  s = s + "abcé";
  s = s.trim();
  s = s.replace("a", "A");
}
let x = 12345;
for (let i = 0; i < 8; i++) {
  x = (x * 25173 + 13849) % 65521;
}
__call("output.write", [s + "|" + String(x)]);
```

Script-specific image `image_id=623ae848…8bc38`,
`artifact_hash=e64a4e19…c3d472`, `payload_len=53,560`; `om run` output matches
Node exactly (69-byte attested output, result
`AlphA-betA-gAmmA-deltA-abcé…|14625`), including the softfloat
multiply/divide/remainder paths on the RV64IM guest.

| metric (A=24, provable-120, sha384, ligerito) | heavy workload |
|---|---:|
| `backend_T` | **1,048,576** |
| `proof_bytes` | **570,758** |
| `prove_wall` | **63.28 s** |
| `prove_peak_rss` | **2,937,916 KiB** (2,869.1 MiB) |
| `exit_code` / output_len | 0 / 69 |
| `om verify` | **OK** |

This complements the C layout probes and does not alter c6 arithmetic or claim
64–80.

## 7. Probe extraction and active-name confirmation

F-26.11 removed all probe-only P-09/P-10 features (`p09_w8192`,
`p09_w8192_full`, `p09_w4096`, `p10_w4096_direct`), witness fields (`pw_x*`),
row fields, gadgets, constraints, tests, and the `p09_stats` example from the
production crates into `probes/f26.11-p09-p10-circuit/` with an executable
restore patch and exact base-`e5bc3f9`/feature/command reproduction notes.
P-07–P-10 reports/results are preserved untouched. Evidence:
[`f26.11-probe-extraction.md`](./f26.11-probe-extraction.md).

Active production code and new RV64IM manifests contain no `p09_*`/`p10_*`
features, `pw_x*` fields, probe tests/examples, or `glue_mul`/legacy
precompile selectors/menu entries. Historical `mul64`/`divrem64` names exist
only in historical notes/changelog, old pinned RV64I manifests (parse-only),
the registry's historical-RV64I allowlist (`HISTORICAL_RV64I_PRECOMPILES`),
and negative registry-validation strings; they are not runnable on RV64IM.
New manifests (`images/js-v1`, `images/js-v1-a20`, F-08
`ok`/`internal_fault`) have `backend.id="rv64im"`, version `0.2.0`; the
production manifest menu is `["mulpair","divrempair"]`, low-A/fixtures are
empty menu.

## 8. Final gate results (F-26 close state)

All mandatory gates pass. The final docs-only F-26.7 close commit reran the
release gate; code/artifact state is unchanged from `71dad9f`.

- **Strict vector runner (F-07/V-02):** **100/100** gap-free (76 runtime, 24
  explicit gaps); loader 6/6.
- **V-03:** oracle **39/39**; semantic differential **77/81 covered** + **4
  explicit skips**, 0 failures.
- **V-04:** V-04a boundary fuzz **2,416 cases**; V-04b **14,968 checks**;
  explicit skips none (0).
- **V-05a cross-verifier matrix:** PASS, seed `0x5630354100000001`, total=121,
  matrix=41, malformed=20, fuzz=60, ok=5, reject=116,
  cross_verifier=wasm+host+backend, fixtures=ok,internal_fault,v01.
- **V-05b image reproducibility:** PASS, builds=2, clean_checkout=true,
  low-A `image_id=c0fc137c3fd8e78c8fdcf4c4bafddb18e53aa406438b5839e279304a657ef31c6795eee9ab1d6e8800b35c4b80d3ad53`,
  artifact `201ea1a9…63ea`, payload_len=8,176,
  payload_sha384=`c3056028d85e6405183ed9e4faf27eb71f2ad4b40dce0943be8eab720da84c36008a32e74a185a76bdd0035cd00dbf38`.
- **V-01:** live fixture/evidence matches low-A image/proof 194,486 B; V-01a
  A=20 PASS.
- **F-08:** dependency-boundary PASS; bundle-scan PASS (imports=0, minimal
  exports); Node **20/20** + browser **20/20** (all VR-B1…B9); deterministic
  verifier build PASS — `verifier.wasm` **756,056 B**, sha256
  **`d0167e75bb86a595a801ec1c1cc11c5ed1eea31040a1c323e741b1ab92ed898a`**
  (refreshed after F-26.11 production source cleanup).
- **Release gate:** PASS, mandatory **10/10**; gated/pending items remain
  explicitly uncounted: F-05b CI reproducibility gated, P-02 A/T sweep
  pending (only low-A evidence accepted).
- **Runtime/backend/compiler tests:** `images/js-v1/test_runtime_integration.py`
  PASS (real input/seed/slots/output; no guest meter; memory/call-depth/output
  faults); `backend cargo test --workspace` PASS (default production features,
  incl. c6 layout arithmetic, M KATs, registry dispatch/menu, receipt-v2
  boundary); `compiler cargo test --workspace` PASS (incl. golden lowering
  corpus after the F-27 de-metering hash refresh and softfloat/div128 M tests).
- **Probe-free/name checks:** `grep` over production `backend/`/`compiler/`
  (outside `probes/`) finds no probe feature/field/test/example symbols; new
  RV64IM manifests contain only `mulpair`/`divrempair` (production) or empty
  menu (low-A/fixtures), no retired legacy entries.

## 9. Follow-ups and historical notes

- F-26.4 was closed by owner ruling 2026-12-21(f): ≤128 target withdrawn, c6 counts accepted.
- F-28 (`zks-*` backend naming) and F-29 (npm packaging) are later tasks and
  were not started in F-26.7.
- Historical c7 work: [`rv64im-c7.md`](./rv64im-c7.md). Other historical
  evidence: [`f26.5-glue-mul.md`](./f26.5-glue-mul.md),
  [`f26.9-f26.10-pairs.md`](./f26.9-f26.10-pairs.md),
  [`t-cost-metering-removal.md`](./t-cost-metering-removal.md),
  [`f26.11-probe-extraction.md`](./f26.11-probe-extraction.md),
  [`f26.6-rv64im-image.md`](./f26.6-rv64im-image.md), and
  [`v05-evidence.md`](./v05-evidence.md).
