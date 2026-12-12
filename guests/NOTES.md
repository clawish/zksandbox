# guests/NOTES.md — F-VS output (binding input for F-04)

Produced by the F-VS vertical slice: a hand-written RV32IM guest, no JS / bundler / WASM
stage, run through zkDTVM's own toolchain. Everything below was measured on the machine
described in §1 unless it is explicitly marked as read from upstream source.

## 1. Environment and pins

| Item | Value |
|---|---|
| zkDTVM commit | `c3b73db30489ed4e4f7cd1fc865383640b6cde73` (2026-12-09) |
| zkdtvm-cli | `1.0.0-alpha` (`cargo install --locked --path crates/tooling/cli`) |
| Host Rust | `1.94.0` (pinned by zkDTVM's `rust-toolchain.toml`) |
| Guest Rust | `nightly-2026-06-30`, target `riscv32im-risc0-zkvm-elf` (installed by `zkdtvm setup`) |
| Clang | `14.0.6` (`ZKDTVM_GUEST_CLANG`) — required even for a pure-Rust guest |
| AOT translator | `rv2x86` built from `crates/runtime/aot/native` (CMake 3.28.3, g++) |
| Machine | Ubuntu 24.04 (WSL2), 12 threads, **11 GiB RAM**, no GPU |

Our repo pins `1.100.1` in `rust-toolchain.toml`; zkDTVM pins `1.94.0` for the host and a
nightly for the guest. They are separate builds, so there is no conflict — but the F-05
guest build recipe must record **all three**.

## 2. What was measured

| Measurement | Result |
|---|---|
| Guest ELF | `fvs.elf`, 62,312 B, sha256 `b32427f9284216d9ec73b4fa050200e3b7d5735679e678797d9acdd44e31d001` |
| `SealKey`, `--output-hash sha256` | `zkdt:c36114079e8e0fbc43ff202f425d8d98e10b94c170847c3936cd1dd418667163` |
| `SealKey`, `--output-hash blake3` | `zkdt:f16ac558b7b6045d901da0d8865f57b4582e22153ab078921bd88d0b29a7b754` |
| `zkdtvm execute` (OK case) | `cycles=66239 exit_code=0 public_digest=5c054a6c7b9c9fe99347b2a8db50101ea79444c439b71f9f6d929b20d0b908a7` |
| Public output | 458 B, **byte-identical** to an independent Python reference (`expected.py`) |
| `zkdtvm execute` (status 7 case) | `Error: Execute(Guest(HaltWithNonZeroExitCode(7)))` |
| `zkdtvm prove --cpu` | **blocked on host RAM** — see §5 |
| Fixed proving overhead | **NOT MEASURED** |
| Seal size for this guest | **NOT MEASURED** (upstream: 205–250 KB observed, ≤ 300,000 B wire limit) |

The 66,239-cycle floor is worth keeping: a guest that does four SHA-256 hashes, one
`format!` and nothing else already costs 66k cycles, almost all of it runtime start-up.

**The output-hash tag is part of key identity.** The same ELF yields two different
`SealKey`s under `sha256` and `blake3`. Any `image_id` scheme must pin the tag.

## 3. Answers to the F-VS questions

### (a) Seal-claim compatibility — answered, with consequences

The seal's public statement is a **fixed shape**: `output digest`, `application digest`,
`guest exit code` (`crates/verifier/seal/src/seal.rs`, architecture §5.3). There is no
slot for arbitrary claim fields. So the seven-field tuple maps as follows:

| Tuple field | How it can be bound | Verdict |
|---|---|---|
| `image_id` | by the trusted 32-byte `SealKey`, not by guest output | **OK** — but `image_id` must *be* (or contain) the `SealKey` |
| `artifact_hash` | guest commits it in public output | OK, costs guest cycles |
| `input_hash` | guest commits it in public output | OK |
| `output_hash` | guest commits it in public output | OK |
| `status` | guest commits it in public output | OK — **but not as the exit code**, see below |
| `gas_used` | **cannot be bound** | **BLOCKED**, see below |
| `hash(outbound_requests)` | guest commits it in public output | OK |

Supporting facts:

- **Verification does not need the public bytes.** `zkdtvm verify` calls
  `verifier.verify_statement(&key, &seal)` and only *then* optionally checks
  `--public` (`crates/tooling/cli/src/main.rs`). `VerifiedSeal` exposes `mode`,
  `exit_code` and `output_digest`; the wasm verifier returns them in a fixed layout
  (`exit_code` at `result[2..6]`, `output_digest` at `result[6..38]`).
  So a **hash-only receipt works**, provided the public output is *exactly* the canonical
  tuple encoding — the verifier recomputes `digest(tuple)` from the receipt fields and
  compares it to `output_digest`.
- **`gas_used` is not provable.** The guest ABI has 60 syscalls (7 core + 53 precompiles);
  none exposes a cycle counter, and the guest has no CSR access for one. Upstream says the
  same thing in prose: *"The cycle count is operational metadata and is not proved."*
  A prover can therefore state any `gas_used` and still produce a verifying seal.
- **A non-zero exit code is unverifiable.** `crates/verifier/seal/src/seal.rs`:
  `if seal.exit_code != 0 { return Err(VerifyError::NonZeroExitCode(..)) }`.
  The interpreter refuses it too. So `status` must live in public output and the guest must
  always exit 0.

### (b) Fixed proving overhead — not measured

`zkdtvm prove --cpu` fails during `prepare`, before any guest-specific work:

```
Prepare("invalid recursion program: host budget for preprocessing:
live=8559596576 requested=5886960448 limit=10737418240")
```

The budget is `MemAvailable` (`crates/sdk/src/config/cpu.rs`), and the planner sizes its
topology to that budget, so raising it raises the request too: at a 6 GiB budget it wanted
3.5 GB on top of 6.0 GB live; at 10 GiB it wanted 5.9 GB on top of 8.6 GB live. Upstream's
documented CPU-proving requirement is **32–128 GiB**. This machine cannot satisfy it.

`RAYON_NUM_THREADS=4` changes nothing — identical `live`/`requested`/`limit` and the same
6.2 GB peak RSS — so the working set is not per-thread and cannot be shrunk from outside.

### (c) Seal size — not measured

Needs a completed proof. Upstream figures: bare `.seal` ≤ 300,000 B wire limit, 205–250 KB
observed across all four terminal modes, header a few hundred bytes. A receipt
(`DT_RCPT\0`) additionally bundles the raw public output and the unauthenticated cycle count.

### (d) Key model

```
SealKey = BLAKE3-derive_key(APP_CONTEXT,
    protocol_id ‖ elf_sha256 ‖ output_hash_tag ‖ application ‖
    mode_pin(Direct) ‖ mode_pin(Single) ‖ mode_pin(Pair) ‖ mode_pin(Multi))
```

One key per guest ELF **and** output-hash choice; it covers all four terminal modes, and the
seal header self-describes which mode was used, so the receipt needs no mode field.

## 4. Binding consequences for F-04, F-RT and F-06

1. **`image_id` = the `SealKey`** (or a manifest hash that contains it). The manifest must
   pin the output-hash tag; `sha256` matches our §3.4 domain separation.
2. **Public output = the canonical claim tuple and nothing else.** The receipt's tuple
   fields must fully determine that encoding, so a verifier can recompute the digest and
   compare it against the seal's `output_digest`. Anything else in public output (extra
   bytes, program output) breaks hash-only verification.
3. **`gas_used` must leave the sealed claim.** It cannot be authenticated by this backend.
   Either demote it to unauthenticated operational metadata, or redefine gas as something
   the guest counts itself.
4. **`status` must be committed in public output; the guest always exits 0.** Every fault
   in the language (`ARRAY_BOUNDS`, `SHAPE_MISMATCH`, `STRING_BOUNDARY`, `UNCAUGHT`) has to
   be caught in-guest and committed, never expressed as a non-zero halt.
5. **Resource-exhaustion statuses cannot be sealed as specified.** A run that trips the
   gas or memory limit produces no proof, so "every status produces a receipt" is not
   achievable for `GAS_LIMIT` / `MEMORY_LIMIT` / `FRAME_LIMIT` / `OUTPUT_LIMIT` unless the
   guest enforces the budget itself and commits the status before halting. This needs a
   spec decision before F-06.
6. **Guest builds are reproducible by construction.** `zkdtvm build` enforces `--locked`
   plus six fixed codegen flags that `--rustflags` cannot override, and emits
   `fvs.elf.zkdtvm-build.toml`. This is good news for F-05b.
7. **The guest has a deterministic, publicly seeded RNG** (`zkvm_getrandom` /
   `fill_random_bytes`). That is a possible alternative to our host-provided `__seed()`;
   worth an explicit ruling rather than a silent default.
8. **Proof stack migration.** Upstream plans to move BLAKE3-256 → Keccak across the proof
   stack. That changes key derivation and the verifier, so "old receipts stay valid
   forever" needs an epoch/migration story.

## 5. What is still open for F-VS

- Fixed proving overhead (b) and seal size (c) — rerun §6 on a Linux x86-64 box with
  **≥ 32 GiB RAM** (64 GiB to be comfortable). GPU is not required; `--cpu` is enough.
- Which terminal mode the planner picks for a 66k-cycle guest (expect `Direct`).
- Whether a gas-limit trip can produce any seal at all (test `--max-cycles` below the
  guest's needs) — this decides consequence 5 above.
- Empirical confirmation that `verify` accepts a seal with no `--public` and that a wrong
  `--public` is rejected; `--repeat N --json` gives hot verification latency.

## 6. Reproduction

```bash
# from a zkDTVM checkout at commit c3b73db30489ed4e4f7cd1fc865383640b6cde73
export ZKDTVM_GUEST_CLANG=/usr/bin/clang-14        # or a 14.x clang anywhere on PATH
cargo install --locked --path crates/tooling/cli
zkdtvm setup --check
cmake -S crates/runtime/aot/native -B build/rv2x86 -DCMAKE_BUILD_TYPE=Release
cmake --build build/rv2x86 --parallel && cmake --install build/rv2x86

# the harness in guests/f-vs/ installs itself into the checkout
bash guests/f-vs/run.sh

# or by hand, from examples/fvs/program
zkdtvm build --elf-name fvs.elf --output-directory ../elf
zkdtvm key --elf ../elf/fvs.elf --uri
zkdtvm key --elf ../elf/fvs.elf --output-hash blake3 --uri
zkdtvm execute --elf ../elf/fvs.elf \
  --frame frames/artifact.bin --frame frames/input.bin --frame frames/seed.bin \
  --public-out out/exec_ok.bin
zkdtvm prove --cpu --elf ../elf/fvs.elf \
  --frame frames/artifact.bin --frame frames/input.bin --frame frames/seed.bin \
  -o out/fvs_ok.seal --receipt out/fvs_ok.receipt --public-out out/prove_ok.public
zkdtvm verify --key out/fvs.sha256.key --seal out/fvs_ok.seal --public out/expected_ok.bin
```

`cmp out/exec_ok.bin out/expected_ok.bin` must be silent: the Python reference shares no
code with the guest.

---

# 7. Backend evaluation: Magnetar (measured 2026-12-12)

zkDTVM cannot prove on a machine this size (§5). That is a **structural** property, not a
tuning problem: the prover's capacity is a compile-time constant (`rv32_air::cpu::LOG_CAPACITY
= 23`, `ram::LOG_CAPACITY = 23`, hard-coded at `crates/proof/prover/src/pipeline.rs:32` and
pinned to `MAX_MEMORY_LOG_CAPACITY` at `application.rs:48`), so a 66k-cycle guest still pays
for a full 2^23 CPU chip plus two 2^23 RAM chips. There is no CLI flag for it.

Magnetar (Setty, ePrint 2026/2423, 2026-10-05) is a hash-based, post-quantum **RV64I** zkVM
whose prover memory is a function of trace length. Two independent third-party
implementations exist. `Lulzx/open-magnetar` was evaluated here because it ships a CLI, a
guest ABI and a documented spec; `idrees2516/magnetar` was cloned but not benchmarked (its
published figure is 1,707 cycles/s at 2^16 on a 2-core container — two orders of magnitude
slower than open-magnetar, though it has more of the paper's roadmap landed).

## 7.1 Environment and pins

| Item | Value |
|---|---|
| `open-magnetar` commit | `febfc0e66f5809e034dd1afac78202bd4882de27` (2026-10-16) |
| Upstream | `Lulzx/open-magnetar` (Apache-2.0) |
| **Fork** | **`nebularen/open-magnetar`**, branch `harden` = `febfc0e` + `ed123f2` |
| Host Rust | `1.100.1`, `lto = "thin"`, `codegen-units = 1`; retested with `RUSTFLAGS="-C target-cpu=native"` |
| Guest toolchain | Clang 14.0.6 + `ld.lld` 14.0.6, `--target=riscv64 -march=rv64i -mabi=lp64` |
| Machine | Ubuntu 24.04 (WSL2), AMD Ryzen 5 5600U, 6C/12T, **11 GiB RAM**, no GPU |
| CPU features | `pclmulqdq`, `vpclmulqdq`, `sha_ni`, `avx2`, `bmi2`, `adx` — **no AVX-512, no GFNI** |
| Profile | `provable-120` throughout (120-bit provable soundness) |

Every number in §7 was measured at upstream `febfc0e`. The fork's `harden` branch adds only
two guest sources on top of it — `guest/examples/probe.c` (the scaling / software-multiply
cost probe) and `guest/examples/difftest.S` (the register-only differential program) — so
the measurements remain reproducible from the fork. Nothing in the prover, verifier or
circuit has been modified yet; `harden` is where that work is meant to happen.

Guests were built with `make -C guest A=16 I=14 O=14`. All 15 example guests plus a custom
probe compile and link with stock LLVM 14 on Linux — no Homebrew, no patched toolchain.

## 7.2 End-to-end results

`fib(19)` — 256 cycles, the smallest useful program:

| Step | Result |
|---|---|
| `keygen` | 0.12 s, 27 MiB RSS, `vk` = **1,166 B**, `vk_digest = bb25f6e6…` |
| `prove` | **0.25 s wall, 27.1 MiB peak RSS**, proof = **85,862 B** |
| `verify` | **OK**, 0.14 s wall (incl. process start), 27.6 MiB RSS |
| `sha256("abc")` | T = 8,192, prove 0.55 s, 33 MiB, proof 210,878 B, verify OK |

Memory and time against padded trace length `T` (custom probe guest, `provable-120`):

| T (cycles) | prove wall | peak RSS | proof size | verify wall | verify RSS |
|---|---|---|---|---|---|
| 2^17 = 131,072 | 2.92 s | 230 MiB | 396,958 B | 0.10 s | 25 MiB |
| 2^18 = 262,144 | 6.76 s | 473 MiB | 386,550 B | 0.16 s | 25 MiB |
| 2^21 = 2,097,152 | 44.1 s | 3.26 GiB | 544,198 B | 0.23 s | 25 MiB |
| 2^21, `target-cpu=native` | **33.95 s** | 3.41 GiB | 544,198 B | 0.22 s | 25 MiB |
| 2^22 = 4,194,304 | 94.7 s | 6.39 GiB | 605,462 B | 0.24 s | 26 MiB |

**Prover memory is linear in `T` at ≈ 1.6–1.85 KiB per cycle**, and it is the only thing that
scales. `target-cpu=native` buys 1.3× wall clock, changes no proof byte and no memory figure.
Throughput on this box is ≈ 62k cycles/s — roughly 8× below open-magnetar's published 491k
cycles/s on a 14-core M4 Pro, which is consistent with 6 laptop cores, no AVX-512/GFNI and
WSL overhead.

**`T` is the budget, not the program's actual length.** `--max-cycles N` pads the trace to
exactly `N` when the execution fits, so an over-generous budget is paid for in full. Gas
accounting must set the budget tightly.

## 7.3 Tamper rejection (all confirmed)

| Case | Result |
|---|---|
| Baseline | `OK` |
| One byte flipped mid-proof | `error: Merkle root mismatch` |
| One byte flipped in the instance (output) | `error: outer sum-check final check failed` |
| Wrong `vk` (another guest's) | `error: outer sum-check final check failed` |
| Same guest, different input | different output, `OK` |

## 7.4 The guest ABI

Pure memory-mapped I/O — **there are no syscalls at all**. `guest/rt/om.h` and
`guest/rust/om-guest/src/lib.rs`:

- **Input region**: `u64` little-endian byte length, then the input bytes.
- **Output region**: same encoding, **append-only** (`om_write`). RAM starts zeroed, so
  append-only keeps the encoding canonical.
- **Exit code**: `a0` at `ecall`. The instance carries it and the verifier checks it.
- **Allocator**: bump allocator over the linker heap region, never frees.
- Region sizes are `keygen` parameters: `A` = RAM words, `I` = input words, `O` = output words.

## 7.5 What this changes relative to §3

Every blocker in §3 is resolved, and one new constraint appears.

| §3 finding | Under open-magnetar |
|---|---|
| `gas_used` cannot be sealed | **Solved twice over.** `PublicInstance.t` is "checked by the verifier", and the guest can count its own steps and commit them into the output. Both are authenticated. |
| Non-zero exit code is unverifiable | **Solved.** Measured: a proof with `exit_code: 1` verifies `OK`. The instance carries `exit_code`. |
| Limit statuses cannot produce a seal | **Solved** for the same reason: the guest enforces its own gas budget and commits the status. The prover budget (`--max-cycles`) is set above the guest's self-limit. |
| Seal's public statement is a fixed shape | **Solved.** `PublicInstance = (t, input, output, exit_code)`. The claim tuple goes in `output`; program identity comes from `vk`. |
| Per-ELF key makes `image_id` unstable | **Solved** if the guest is a fixed interpreter and the artifact arrives as input: one `vk`, one `image_id`. |
| Prover needs 32–128 GiB | **Solved.** 11 GiB proves 2^22 cycles; 230 MiB proves 2^17. |

**The new constraint: there is no private input.** `prove_instance_inner` returns
`ProverError::PrivateInputNotSupported` for any `private_input` (`crates/om-prover/src/prove.rs:223`),
and open-magnetar is explicitly not zero-knowledge. So the artifact cannot be hidden from the
verifier: the receipt must carry the bytecode, because the verifier reconstructs the instance
from `(t, input, output, exit_code)` and `input` contains the program. This is acceptable —
the artifact is small and is the thing being verified — but "self-contained receipt" becomes
"receipt + program", and it should be stated in the spec rather than discovered later.

## 7.6 The ISA constraint that matters most

**open-magnetar is strict RV64I: no `M`, `A`, `F`, `D` or `C` extension.** There is no
multiply or divide instruction, so every multiply in the guest is a software routine.
Measured on this machine:

| Operation | Cycles |
|---|---|
| Simple loop body (add / xor / shift / store) | **15** |
| xor-shift mixing, 8 rounds | 54 |
| **64×64 software multiply (shift-and-add)** | **522** |

A shift-and-add multiply is ~35× a loop body. An f64 soft-float multiply is a multiply plus
exponent handling, normalisation and rounding, so expect **1,500–3,000 cycles per f64
operation**. That is the single biggest input to the interpreter design: a script doing 1,000
float multiplies is ~3M cycles ≈ 5 GiB of prover memory, while the same script doing integer
and string work is an order of magnitude cheaper. The existing `language.floats` per-image
profile flag is the right lever, and F-00's go/no-go should be read against *these* numbers.

A table-driven multiply (8-bit limbs against a 256×256 `u16` table in RAM, 64 lookups) is
plausibly 2× cheaper than shift-and-add and is worth measuring before the runtime is written.

## 7.7 Verdict

**Usable, and a better fit than zkDTVM for this project's stated constraint** — any ordinary
computer can be a node. Concretely, on an 11 GiB machine: a 2^17-cycle program proves in 3 s
using 230 MiB, and verification is ~0.1–0.25 s in 25 MiB regardless of program size.

The costs to accept:

- **Proof size 390–605 KB** at `provable-120`. The `test` profile is ~10× smaller (60,806 B
  at 2^22) but is not secure; there is no intermediate profile, so the security/size knob is
  coarse and would need upstream work.
- **Both implementations are unaudited research code.** open-magnetar's mitigation is a
  zero-dependency Python reference model that agrees byte-for-byte with the Rust workspace
  across 27 test vector files, plus a 46-vector conformance suite — a real correctness
  story, but not an audit. `idrees2516/magnetar` is worse than merely unaudited: §7.9 shows
  it produces **verifying proofs for false statements** about RV64I execution (`slt` and
  `lui`). Do not use it as a cross-check, and do not treat "two independent implementations
  exist" as evidence of anything.
- **Not zero-knowledge.** Fine here; the project never claimed privacy.
- **Post-quantum hash bound**: SHA-256 gives ~85-bit quantum collision resistance under BHT;
  `--hash sha384` is needed for ~128 bits.
- **Throughput is 8× below the paper's implementation** on comparable hardware, and the
  paper's own implementation is not public.

## 7.8 Reproduction

```bash
git clone https://github.com/Lulzx/open-magnetar.git && cd open-magnetar
cargo build -p om --release                      # 24 s on 6 cores
make -C guest A=16 I=14 O=14 CC=clang-14         # needs clang + ld.lld with riscv64

ABI="--ram-log-words 16 --input-log-words 14 --output-log-words 14"
./target/release/om keygen --elf guest/examples/fib.elf --out fib.vk --profile provable-120 $ABI
printf '\x13\0\0\0\0\0\0\0' > in.bin
./target/release/om prove  --vk fib.vk --elf guest/examples/fib.elf \
                           --input in.bin --out fib.pf --instance fib.inst
./target/release/om verify --vk fib.vk --instance fib.inst --proof fib.pf   # -> OK
```

`OM_TRACE=1` prints per-phase wall clock, RSS and heap peak. `--profile` is a `keygen`
option only; `prove` and `verify` take the ABI from the `vk`. `om run --elf … --max-cycles N`
executes without proving and is the cheap way to bisect an exact cycle count.

## 7.9 Differential test across three implementations

The two third-party implementations do **not** share a guest ABI, so "run the same ELF on
both" is impossible:

| | `Lulzx/open-magnetar` | `idrees2516/magnetar` |
|---|---|---|
| Program input | real ELF64 | raw `Vec<u32>` instruction words, hand-assembled in Rust |
| I/O model | memory-mapped input/output regions, append-only, byte-granular | `PublicInput { input: Vec<u64>, output: u64 }` — output is `x10` at halt, a single word |
| Exit code | `a0` at `ecall`; requires `a7 == 0` | `ECALL`/`EBREAK` halt; no `a7` requirement |
| CLI | `keygen` / `prove` / `verify` / `run` for arbitrary programs | `fib` / `check` / `profiles` only |
| Throughput | ~62k cycles/s (this box) | ~11k cycles/s at 2^12 on 2 vCPU |

The common observable is **`x10` (a0) at halt**, so the test was built at the instruction
level: `guests/difftest/diff3.py` hand-encodes RV64I words from the spec (no assembler),
writes a minimal ELF64 for open-magnetar and the raw words for idrees2516, and compares
against a third implementation — `guests/difftest/rv64i_ref.py`, a ~200-line from-spec
interpreter sharing no code with either.

**Result: 24 of 26 cases agree across all three. The 2 divergences are both in
`idrees2516/magnetar`.**

| Case | open-magnetar | Python ref | idrees2516 | Correct |
|---|---|---|---|---|
| `lui(0xDEADC) + addi -1` | `0xffffffffdeadbfff` | `0xffffffffdeadbfff` | `0x00000000deadbfff` | `0xffffffffdeadbfff` |
| `slt(-1, 1)` | `1` | `1` | `0` | `1` |

Both are RV64I conformance bugs in idrees2516's interpreter: **LUI's result is not
sign-extended to 64 bits**, and **SLT compares unsigned**. The 24 agreeing cases cover
`addi`, `add`, `sub`, `xor`/`or`/`and`, `slli`, `srli`, `srai`, `sll`/`srl`/`sra` (register
forms), `sltu`, all six branch conditions taken *and* not-taken (12 cases), and a
backward-branch loop.

### 7.9.1 A defect in the first version of this suite

The suite originally ran 19 cases and reported 17/19. Re-running it surfaced a flaw in the
test, not in the implementations: **none of the six branch cases could distinguish taken
from not-taken.** Each one branched over two writes and then fell through to a shared
trailing `addi x10, 42`, so `beq_taken` and `branch_nottaken` both ended at `a0 = 42`. An
implementation whose branches never fired would have passed every branch case, and the
claim "all six branch conditions covered, taken and not-taken" was not supported by the
evidence. Three hand-computed `expect` values were also wrong (`xor_or_and`,
`lui_signext`, `branch_nottaken`); those only affected the printed cross-check, not the
agreement verdict.

The cases now preset `x10 = 42`, branch over exactly one instruction that overwrites it
with `111`, and halt — taken yields `0x2a`, not-taken yields `0x6f`. The suite is 26 cases
and the branch coverage claim is now true. The divergence set is unchanged, so the
conclusion about idrees2516 did not depend on the broken cases.

**These are not cosmetic — the circuit agrees with the buggy interpreter.** Probing with
`guests/difftest/magnetar-soundness.rs` (`keygen` → `prove` → `verify` at `trace_len = 256`):

```
=== slt(-1, 1) ===
  correct output : 0x0000000000000001
  interp output  : 0x0000000000000000
  claim interp/buggy  0x0000000000000000 -> prove ok, verify OK
      *** VERIFIES -- proves a false statement about RV64I execution ***

=== lui(0xDEADC) + addi -1 ===
  correct output : 0xffffffffdeadbfff
  interp output  : 0x00000000deadbfff
  claim interp/buggy  0x00000000deadbfff -> prove ok, verify OK
      *** VERIFIES -- proves a false statement about RV64I execution ***
```

Claiming the *correct* output makes the prover abort (`assertion left == right failed:
execution output mismatch`), so the implementation cannot even produce a proof of the true
statement. It produces a verifying proof of the false one. That makes `idrees2516/magnetar`
**not a valid RV64I zkVM** as it stands, and unusable as a cross-check.

Its own demo does not catch this: `magnetar fib` uses only `add`/`sub`/`beq`, and neither
`slt` nor `lui` appears in its tested instruction set.

**What this does and does not establish.** It establishes that open-magnetar's *semantics*
agree with an independent from-spec implementation on every instruction class the subset
needs, and that idrees2516's do not. It does not audit open-magnetar's *soundness* — the
Python reference shares the same author's reading of the paper, so a shared misreading
would not show up. open-magnetar's own 46-vector conformance suite
(`reference/run_conformance.py --prove`) passes, and covers loads/stores, `jal`/`jalr`,
`auipc` and the word ops that this 26-case set omits.

**Consequence for the earlier proposal.** The plan to use a second independent
implementation as correctness evidence does not survive contact: the second implementation
is the one with the bugs. The evidence that does survive is (a) open-magnetar's Rust↔Python
byte-exact agreement over 27 test vectors, (b) its 46-vector conformance suite, and (c) this
26-case three-way check. None of those is an audit.

**A note on how much this test is worth.** The three-way check caught two real conformance
bugs, and it also caught a defect in itself (§7.9.1) that had been hiding in plain sight for
the length of one session. That is a useful calibration: a differential test against a
reference you wrote yourself is a *bug filter*, not a correctness proof, and its coverage
claims are only as good as the cases actually discriminate. The two idrees2516 bugs are
real and decisive; the "26 cases agree" line should be read as "26 specific programs behave
identically", not as "open-magnetar implements RV64I correctly".
