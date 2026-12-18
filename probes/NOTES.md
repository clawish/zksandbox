# probes/NOTES.md — F-VS output (binding input for F-04)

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

# the harness in probes/f-vs/ installs itself into the checkout
bash probes/f-vs/run.sh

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

**`T` is derived from the program's actual length, not from the budget.** `run_padded`
(`crates/om-isa/src/bytecode.rs:1041`) runs to HALT, then appends `HALTED` rows until the
trace length is the smallest power of two that *exceeds* the real cycle count. `--max-cycles`
is only a trap threshold (`Trap::MaxCyclesExceeded`); it does not pad anything. Measured:
`fib(19)` yields `T = 256` and a byte-identical 85,862 B proof at `--max-cycles` 256, 4,096
and 1,048,576 alike, and the probe guest at a fixed `--max-cycles 4194304` yields
`T = 16,384 / 524,288 / 4,194,304` for `n = 1,000 / 20,000 / 200,000`. An over-generous
budget costs nothing, and the table above is genuine — each row is a real execution of that
many cycles, not a padded short one.

> **Correction.** This section previously read "`T` is the budget, not the program's actual
> length … an over-generous budget is paid for in full. Gas accounting must set the budget
> tightly." That was wrong on both counts, and it was load-bearing for the gas story in
> §7.5. See §8.4(a).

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
| `gas_used` cannot be sealed | **Partly solved, and the first half was overstated.** `PublicInstance.t` is a *proven ceiling* (`cycles < T`), tight to within 2× for an honest prover — but the verifier checks only that `T` is a power of two in `[4, 2^40]` and that `proof.log_t` matches; it never checks `T` against a cycle count, and nothing stops a prover padding further. Exact gas must therefore be a counter the guest commits into `output`. See §8.4. |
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
level: `probes/difftest/diff3.py` hand-encodes RV64I words from the spec (no assembler),
writes a minimal ELF64 for open-magnetar and the raw words for idrees2516, and compares
against a third implementation — `probes/difftest/rv64i_ref.py`, a ~200-line from-spec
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
`probes/difftest/magnetar-soundness.rs` (`keygen` → `prove` → `verify` at `trace_len = 256`):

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

---

# 8. Backend interface groundwork

Read on `nebularen/open-magnetar` @ `harden` (`febfc0e` + `ed123f2`), 2026-12-12. Nothing in
the prover, verifier or circuit has been modified; this section is a survey of the API
surface a narrow backend interface would have to sit on, plus three facts that constrain
the receipt. Every claim here was read out of the source or measured, and the file/line
references are to this pin.

## 8.0 The plan this section is executing

Three steps, in order. Each one is only worth doing if the previous one is settled, because
the interface cannot be narrower than what the receipt actually needs and cannot be wider
than what the backend actually binds.

**Step 1 — Survey the API surface.** *What exists, and what does a proof actually bind?*
Output: §8.1–8.6. **Done** (commit `19e86ab`). Findings that constrain the rest: a proof
binds exactly `(vk digest, T, input, output, exit_code)`; `T` is a ceiling rather than a
measurement; the guest cannot read a cycle counter; budget exhaustion yields no proof;
`SdkParams::test_profile()` makes an unsound configuration one call away.

**Step 2 — Map the receipt onto `PublicInstance`.** *For each receipt field
`{v, image_id, artifact_hash, seal, input_hash, output_hash, gas_used, status,
outbound_requests, host_float_impl?}`, where does its authority come from?* Each field gets
exactly one of four verdicts:

| Verdict | Meaning |
|---|---|
| **Bound** | inside the Fiat-Shamir statement of §8.2; the backend authenticates it directly |
| **Guest-committed** | must be carried inside `output` by the interpreter guest; the backend binds it only because it binds `output` |
| **Derived** | the verifier can recompute it from `vk` / `instance` without trusting the prover (e.g. a digest the verifier hashes itself) |
| **Unprovable** | no place to put it; either drop it, or it becomes a claim about something other than this execution |

**Where this step actually landed.** Not §9 — the receipt mapping was drafted in
`drafts/2026-12-13-backend-pivot-and-chunked-prover.md` §2 (Arche, 12-13) before this plan
reached it, and the reviewer response in
`drafts/2026-12-13-agent-review-of-backend-pivot.md` §1–§2, §6 checks it against the source
readings above and corrects four rows: `vk` is missing from the verification material
(2,818 B, not a digest); `image_id` must not be `vk.digest()`, which binds neither language
profile nor limits nor tables; `output_hash` is read *out of* the bound claim tuple, not
derived from it; and the artifact ceiling is set by `I`, which sits inside
`program_digest`, so pointer+hash buys receipt size and nothing else. The **Unprovable**
column came back with one member — `gas_used` — plus the discovery that backend-level limit
statuses cannot appear in a verified receipt at all, since `Trap::MaxCyclesExceeded` yields
no proof. §9 was reassigned to the residency measurements those rulings needed.

**Step 3 — Write the narrow backend interface.** *What is the minimum set of operations
zksandbox depends on?* Three operations — keygen for a fixed image, prove given input,
verify given receipt — with everything else explicitly out of scope. Must also: pin
`pcs = Ligerito` / `pcs_profile = Provable120` / hash profile at the boundary and reject
anything else (§8.5); state the no-private-input consequence for the receipt format; and
state the runner/prover re-execution cost (§8.5) as a known property rather than hiding it.

Output: §10, with a Rust trait sketch. **Open question to settle before writing it:** does
this land as spec text under `spec/`, or as a crate in the fork? The first is cheaper and
reversible; the second is what actually constrains the code.

## 8.1 The seam is `om-sdk`

`crates/om-sdk/src/lib.rs` is 467 lines and already is the host-facing boundary: it wraps
`om-prover` / `om-verifier` / `om-format` / `om-elf`, every function returns
`Result<_, SdkError>`, and panics from the sub-crates are caught at the boundary by
`guard()` (`catch_unwind`) and reported as `SdkError::Internal`. The module doc states the
property explicitly: "No function here panics on user input." That is most of what a
backend boundary needs, already built.

Public surface:

```rust
keygen_from_elf(&[u8], &SdkParams)            -> VerifyingKey
keygen_from_code(&BTreeMap<u64,u32>, entry_pc, &BTreeMap<usize,u64>, &SdkParams)
                                               -> VerifyingKey
execute(&VerifyingKey, &[u8] elf, &[u8] input) -> (Vec<u8> output, u64 exit_code)
execute_input(&VerifyingKey, &[u8] input)      -> (Vec<u8>, u64)
execute_with_max_cycles(vk, elf, input, usize) -> (Vec<u8>, u64)
prove(&VerifyingKey, &[u8] elf, &[u8] input)   -> (PublicInstance, Vec<u8> proof_blob)
prove_input(vk, input) / prove_with_max_cycles(vk, elf, input, max_cycles)
verify(&VerifyingKey, &PublicInstance, &[u8] proof_blob) -> ()
verify_bytes(&[u8] vk_blob, &[u8] instance_blob, &[u8] proof_blob) -> ()
to_statement_instance(vk, &PublicInstance)     -> StatementInstance
from_statement_instance(&StatementInstance, t) -> PublicInstance
```

Re-exports: `AbiParams` (= `om_elf::Params`), `StatementInstance` (= `om_elf::PublicInstance`),
`PcsMode`, `PcsProfile`, `PublicInstance`, `VerifyingKey`, `decode_instance`, `decode_vk`,
`encode_instance`, `encode_vk`, `vk_digest`, `memtrace`, `Hasher`.

`prove` and `verify` both call `check_vk` (→ `vk.validate()`, plus `3 <= A <= 28`) and the
ELF-taking variants call `check_elf_matches`, which reloads the ELF under the vk's ABI and
compares `program_digest`. So the SDK already refuses to prove a program the key was not
made for, rather than trusting the caller's bytes.

## 8.2 What a verifying proof actually attests

`absorb_statement` (`crates/om-prover/src/common.rs:30`) is the Fiat-Shamir statement:

```rust
tr.absorb_bytes(b"vk/digest",  &vk.digest());
tr.absorb_bytes(b"stmt/T",     &u64le(inst.t));
tr.absorb_bytes(b"stmt/input",  &inst.input);
tr.absorb_bytes(b"stmt/output", &inst.output);
tr.absorb_bytes(b"stmt/exit",   &u64le(inst.exit_code));
```

So a proof binds exactly five things: the vk digest, the trace length, the input bytes, the
output bytes and the exit code. Everything else a receipt might want to claim is outside
the statement and must be carried inside `output` by the guest.

`encode_proof` does **not** write a vk digest into the `OMPF` blob — the binding is via the
transcript, and `verify_bytes_strict_with_derived` re-derives the shape from the vk
(`derived.proof_shape(&inst)`) before decoding. That is why a wrong vk rejects, and it is
also why a verifier handed the wrong vk gets a rejection rather than a clear "wrong image"
error.

## 8.3 The types that matter

```rust
// om-format/src/lib.rs:613 — the canonical (prove/verify) instance, serialized as OMIN
pub struct PublicInstance { pub t: u64, pub input: Vec<u8>, pub output: Vec<u8>, pub exit_code: u64 }

// om-elf/src/abi.rs — the §14.3 statement form, program_digest in place of T
pub struct PublicInstance { pub program_digest: [u8;32], pub input: Vec<u8>,
                            pub output: Vec<u8>, pub exit_code: u64 }

// om-format/src/lib.rs:318 — note: no T
pub struct VerifyingKey { pub abi: Params, pub code: BTreeMap<u64,u32>, pub entry_pc: u64,
                          pub m0_program: BTreeMap<usize,u64>, pub pcs: PcsMode,
                          pub pcs_profile: PcsProfile, pub pcs_r: u8, pub pcs_t: u32,
                          pub program_digest: [u8;32] }

// om-elf/src/abi.rs:69 — ABI shape
pub struct Params { pub ram_log_words: u32, pub input_log_words: u32,
                    pub output_log_words: u32, pub max_code_words: u64, pub hash_profile: Hasher }
// default: A=20, I=12, O=8, MAX_CODE=2^20, SHA-256
```

Identity, in increasing width:

- `program_digest` = `H(DIGEST_DOMAIN, A, I, O, max_code_words, entry_pc, code.len, code
  entries, non-zero RAM words)` (`om-elf/src/abi.rs:322`). Binds the image **and** the ABI
  shape, so it changes if `A`/`I`/`O` change.
- `vk.digest()` / `vk_digest` = `H("openmagnetar/vk/v1" || encode_vk(vk))`
  (`om-format/src/lib.rs:551`). Also covers PCS mode, profile, rate and query count.

Blob magics are `OMVK` / `OMIN` / `OMPF`, all version 1; `MAX_BYTES = 2^40`.

## 8.4 Three facts that constrain the receipt

### (a) `T` is execution-derived, and it is a ceiling — not a measurement

`run_padded` pads to the smallest power of two exceeding the real cycle count, so for an
honest prover `cycles < T <= 2·cycles`. But `Derived::instance(t)` (`om-prover/src/keygen.rs:309`)
checks only `t >= 4 && t.is_power_of_two() && t <= 2^40`, and `verify_detailed_with_derived`
checks only `proof.log_t == di.n`. There is **no minimality check**: a prover may pad to any
larger `T` and the proof still verifies, at proportionally higher cost. So `T` is a sound
upper bound and nothing more. It cannot be reported as `gas_used`.

The verifier's side of this is symmetric: nothing in the verifier learns the real cycle
count. Exact gas has to be a counter the guest maintains and commits into `output`, where
the statement in §8.2 does bind it.

### (b) The guest cannot read a cycle counter

`om-isa/src/riscv.rs:272` — "Anything outside strict RV64I (M/A/F/D/C extensions, CSR,
`FENCE.I`, reserved funct fields) decodes to `Op::Illegal`." Opcode `0x73` is accepted for
exactly two words: `0x0000_0073` (`ECALL`) and `0x0010_0073` (`EBREAK`). There is no CSR
access and no `rdcycle`. Combined with (a): the only way to get a provable exact gas figure
is for the interpreter guest to count its own dispatches. That is also the semantically
right quantity for a deterministic VM — it is a step count in the guest's own model, not a
microarchitectural cycle count.

### (c) Budget exhaustion produces no proof at all

`Trap::MaxCyclesExceeded` (`om-isa/src/riscv.rs:36`) is a `ProverError::Trap`, i.e. no
instance and no proof. So resource-limit statuses cannot be backend-level: the guest must
enforce its own budget, halt, and report the status as an exit code. This confirms the
§7.5 conclusion, now against the `Trap` enum rather than by inference. Related:
`ProverError::PrivateInputNotSupported` — there is no private input, so the artifact is
public input and the verifier needs the bytecode.

`SdkError` variants available for mapping: `Key`, `Prover`, `Format`, `Elf`, `Abi`,
`Verification`, `ProgramMismatch`, `InvalidInput(String)`, `Internal(String)`.

## 8.5 Two footguns the narrow interface must close

**`SdkParams::test_profile()` is one call away from an unsound configuration.** It sets
`PcsProfile::Test` with `pcs_t = 8`, which the doc comment itself marks "Not sound at
production levels; for tests only", and `PcsMode::Transparent` is "the test-only transparent
mock". Both are reachable through the same `SdkParams` struct a caller would hand to
`keygen_from_elf`. A backend interface that accepts `SdkParams` from its caller inherits
the footgun: it must pin `pcs = Ligerito`, `pcs_profile = Provable120`, and reject anything
else at the boundary rather than passing it through. The same applies to `hash_profile`,
where SHA-256 is the default but §7.7 already flagged that it is only ~85-bit
post-quantum under BHT and `--hash sha384` is needed for ~128 bits.

**`prove` re-executes; there is no "prove this trace" entry point.** `prove_instance_with_max_cycles`
runs the VM and proves the result in one call, and `Execution` (`om-prover/src/prove.rs:102`)
carries the padded `trace`, `m0` and `exit_code`. A runner/prover split (§7.9's node roles)
can use `execute` for the cheap native/wasm path, but it cannot hand a trace to the prover —
the prover would run it again. For a design where a runner and a prover are different
machines, that is a real cost to account for, not something the current API avoids.

## 8.6 What is deliberately out of scope

`keygen_from_code` (the non-ELF path), the `execute*` family (runner role, not prover),
`memtrace`, and `StatementInstance` as a wire format — it is useful for reasoning about what
is being claimed, but proving and verifying always go through the `T` form, and the SDK says
so: "No semantics are forked: proving and verifying always go through the `T` form, exactly
as in Python."

---

# 9. Prover residency: the measured per-cycle constant

> **SUPERSEDED (2026-12-17(b)):** the `NW = 8192` / c=2 circuit-shape numbers in §9 are historical. Current layout is c=6 / `NW = 131,072` with the precompile witness reserve; per-cycle prover memory (~1.6–1.85 KiB) remains the measured constant used for the `max_cycles` → T derivation.

Measured 2026-12-13 on `nebularen/open-magnetar` @ `harden` (`febfc0e` + `ed123f2`). Nothing
in the prover, verifier or circuit was modified; every number comes from the tree's own
instrumentation (`OM_TRACE=1`, `cpu_circuit.stats()`) or from bisecting an existing CLI
threshold. Reproduction in §9.6.

This section exists because the residency question in
`drafts/2026-12-13-backend-pivot-and-chunked-prover.md` §8 could not be answered from the
§6 scaling table: that table gives peak RSS at four trace lengths, which fixes the constant
but not its composition. The composition is what decides whether the constant is reducible,
and it is not — not by the amount the draft assumed.

## 9.1 Circuit shape: zero padding, therefore zero headroom

`reference/openmagnetar/cpu_circuit.py::stats()` with default `Params`
(`ram_log_words = 16`, `log_cycles = 2`, i.e. 4 cycles per SIMD instance):

```
NW = 8192   cycles_per_instance = 4   used_bits = 8192
direct_bits_per_cycle = 1108   virtual_bits_per_cycle = 812
direct_bits_per_instance_state = 512
s1_rows = 862 (215/cycle)   s2_rows = 123 (30/cycle)
s1_nnz = 5750               s2_nnz = 16089
```

`used_bits` = `(1108 + 812) × 4 + 512` = **8192 exactly**, and
`num_w_cols = used_bits.next_power_of_two()` (`om-circuit/src/circuit.rs:329`), so
`NW = 8192` with **0% padding**. The columns, from `FIELDS`:

| group | bits/cycle | largest members |
|---|---|---|
| direct | 1108 | `stc` 128 (router-store sources), then nine 64-bit ALU / shift / load-barrel segments |
| virtual | 812 | six 64-bit values (`v1 v2 rdv rw ridx Y`), then the ShoutBytecode decode fields (`imm kc rpc rf Q_lo` 64 each, `upc seq tgt` 32 each) |
| per-instance state | 512 total | `S_in` 256 + `S_out` 256 |

`G` — the packed hypercube the PCS opens — is also exactly tight. At `T = 2^19`,
`G = 2^30` bits = `NW × T / 8` = 2048 bits/cycle, i.e. `ell = 30` with 0% padding.
`Layout.ell = max(ceil_log2(Σ 2^log_size), max log_size, ell_min)`
(`om-mosaic/src/mosaic.rs:119`).

So both roundings are saturated. That is the single fact §9.3 turns on.

## 9.2 Per-phase memory decomposition

`om-prover` ships an opt-in phase tracer: `OM_TRACE=1` makes `memtrace::mark()` print peak
RSS after each phase, and the `om` CLI installs `CountingAlloc` as its global allocator
(`crates/om/src/main.rs:385`) so each line also reports peak heap *within* that phase. No
instrumentation was added. `probe.elf`, mode 0, at three trace lengths:

| phase | T=2^14 | T=2^19 | T=2^22 | B/cycle |
|---|---|---|---|---|
| execute | 7.4 | 193.4 | 1537.4 | 384 |
| witness | 11.4 | 325.2 | 2593.2 | 648 |
| component witnesses | 13.0 | 359.7 | 2865.7 | 716 |
| build G | 11.2 | 303.7 | 2417.7 | 604 |
| commit | 21.0 | 583.8 | 4657.8 | 1164 |
| spartan | 21.1 | 404.7 | 3218.7 | 804 |
| register twist | 14.4 | 336.6 | 2691.2 | 673 |
| ram twist | 18.3 | 305.0 | 2404.6 | 600 |
| routers | 12.9 | 216.5 | 1702.3 | 425 |
| shout | 10.4 | 215.7 | 1714.0 | 428 |
| mosaic batch | 13.1 | 226.8 | 1801.8 | 450 |
| **pcs open** | 28.8 | 753.8 | **5985.8** | **1495** |
| *RSS peak, whole process* | *47.3* | *858.4* | *6554.0* | ***1627*** |

Phase columns are peak heap within the phase (MiB); the B/cycle column is computed from the
2^19 → 2^22 delta (ΔT = 3,670,016). The 2^14 → 2^19 delta reproduces the same constants to
within 0.1%, so the scaling is linear across eight doublings. Phases overlap — they are
peaks, not a partition.

**The Ligerito opening dominates, and it is not close.** `pcs open` peaks at 1495 B/cycle,
**92% of the 1627 B/cycle marginal RSS**. The data it opens is 256 B/cycle (both `w` and `G`,
§9.1), so **the opening costs ~5.8× the size of the data it opens** — the NTT/sumcheck
working set over GF(2^128) at 16 B per field element. Fixed overhead is ~21 MiB, so
essentially the whole figure is marginal.

The host-side `TraceRecord` vector (384 B/cycle) is freed before `G` is built — `prove.rs`
drops it explicitly, with the comment "the trace (hundreds of bytes per cycle) is freed
before G is built" — so it overlaps the later phases rather than adding to them.

This inverts the attribution in the draft's §8.1, which credits "trace columns + commitment
trees". The trace columns are 16% of the constant.

## 9.3 Two consequences that follow by arithmetic, not estimation

**(a) Column reduction pays nothing below a 50% cut.** Both `NW` and `ell` round up to a
power of two, and both sit exactly on a boundary today. A 20% column cut moves `used_bits`
to ~6554, which still rounds to 8192, and moves `G`'s content to ~0.8 × 2^30, which is still
above 2^29 — so `ell` stays 30. **Zero bytes saved.** The first quantum of payoff requires
cutting the total column count by more than half: at c=2, from 1920 bits/cycle to ≤1024.
That is a different circuit, not a tuning pass.

**(b) Adding columns is a 2× step, and one bit is enough to trigger it.**

```
today:  per-cycle 1108 + 812 = 1920 bits
        used_bits = 1920 × 4 + 512 = 8192   →  NW = 8192

+1 bit/cycle:  8196  →  NW = 16384        (2×)
+M's ~128:     8704  →  NW = 16384        (2×)
```

`G` doubles, `pcs open` doubles, peak RSS and prove time roughly double. Raising `c` does
not help: bits/cycle stays at 2048 only while `cols ≤ 2048 − 512/2^c`, and 2048 leaves
nothing for the instance state at any `c`. Headroom without additions is
`128 − 512/2^c` bits/cycle — 0 at c=2, 64 at c=3, 96 at c=4, 120 at c=6, 126 at c=8 — and
never reaches 128.

Avoiding the step means freeing ≥128 bits/cycle elsewhere. The obvious candidate is `ridx`
64 → 16 (a RAM index for `A=16` needs 16 bits), but its width is deliberate: the `FIELDS`
comment says it is 64 wide "so its Spartan claim shares the point of `rw`". `Q_lo` (64) and
`stc` (128) are the other candidates, each with a stated reason for its current width.

**Field size is the one lever that is not quantised.** `params.py` pins `FIELD_BITS = 128`
and `TARGET = 120`; 16 B per element is most of the 1495 B/cycle. Halving the field roughly
halves the constant and roughly halves the security margin (GF(2^64) ≈ 60-bit security). It
is closed as a v1 *decision*, but it is a trade, not a wall — worth recording as such,
because every other lever is quantised.

## 9.4 Cycle model

`--max-cycles` is a trap threshold, not a padding budget (`run_padded` pads to the smallest
power of two exceeding the real cycle count — see §8.4(a)), so bisecting on it with
`om run` yields exact cycle counts, which `om run` does not print:

| probe mode | n=1000 | n=20000 | marginal | fixed |
|---|---|---|---|---|
| 0 — spin (load/add/shift/store) | 15,123 | 300,123 | **15.0 cycles/iteration** | 123 |
| 1 — software 64×64 multiply | 522,127 | 10,440,127 | **522.0 cycles/multiply** | 127 |

The 522 figure in §7.6 is confirmed exactly. `522 / 64 = 8.16` cycles per inner iteration of
a shift-and-add loop whose body is ~8 instructions; the mode-0 body is ~14 instructions for
15 cycles. Both give **≈1.0–1.1 cycles per RV64I instruction**.

A register-resident step counter with a budget check is `addi` + `bgeu` = 2 instructions
≈ **2 cycles per interpreter step**, i.e. 5–10% against a 15–40 cycle bytecode dispatch.
The counter is paid per interpreter step, which is exactly the quantity `gas_used` reports,
so it is gas accounting rather than overhead on top of it.

## 9.5 Hash profile cost

Same input and vk shape (`A=16, I=14, O=14`, `provable-120`, `ligerito`), T=2^19:

| | sha256 | sha384 | Δ |
|---|---|---|---|
| vk | 2,818 B | 2,818 B | — |
| proof | 429,990 B | 512,854 B | +19.3% |
| prove wall | 10.67 s | 10.47 s | none (noise) |
| prove peak RSS | 879,024 kB | 911,260 kB | +3.7% |
| verify wall | 0.19 s | 0.15 s | none |
| verify peak RSS | 24,656 kB | 24,692 kB | none |

Verifier time is unchanged, which is the property the design rests on. Note that the hash
profile selects the digest function — `program_digest` is
`p.hash_profile.digest(&preimage)` (`om-elf/src/abi.rs:346`), with the profile absent from
the preimage but choosing the hash — so re-pinning the profile later changes every
`program_digest` and `vk_digest`.

## 9.6 Reproduction

All of it runs against the `harden` pin with no source changes.

```bash
# §9.1 — circuit statistics (Python reference the Rust mirrors)
cd reference && python3 -c "
from openmagnetar import cpu_circuit as cc
for k, v in sorted(cc.stats(cc.Params()).items()): print('%-34s %s' % (k, v))"

# §9.2 — per-phase memory; probe.elf input is 16 bytes LE (mode, n)
python3 -c "import struct; open('/tmp/probe_in.bin','wb').write(struct.pack('<QQ', 0, 20000))"
OM_TRACE=1 ./target/release/om prove --vk /tmp/probe.vk --elf guest/examples/probe.elf \
  --input /tmp/probe_in.bin --out /tmp/p.pf --instance /tmp/p.inst --max-cycles 4194304

# §9.4 — exact cycle count: bisect the trap threshold
#   smallest --max-cycles for which `om run` does not print "max_cycles exceeded"

# §9.5 — same input, --hash sha256 vs --hash sha384
```

`probe.vk` is `om keygen --elf guest/examples/probe.elf --profile provable-120
--ram-log-words 16 --input-log-words 14 --output-log-words 14`. The guest sources are
`guest/examples/probe.c` and `guest/examples/difftest.S`, added on `harden` in `ed123f2`
precisely so these numbers stay reproducible.
