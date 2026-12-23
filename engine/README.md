# zksandbox backend — RV64IM/c6 engine (`zks-*`)

This directory contains the standalone Rust proof engine used by zksandbox: the
RV64IM vCPU/ROM, the c6 circuit layout, the prover/verifier, the verifier-safe
protocol crate, the host SDK and the `zks` host CLI. It is a self-contained
engine (crate family `zks-*`, binary `zks`); compiler/runtime crates stay
`zkvm-*`. Upstream fork lineage and license attribution are recorded in
[`PROVENANCE.md`](PROVENANCE.md) and the license files, not in active names.

## Features

- **Standard hashes only**: no elliptic curves, lattices, or trusted setup.
- **120-bit provable security** (`provable-120` profile): unique-decoding proximity bounds with gap amplification (`g_s = 2`), no conjectured gaps, no grinding ([spec §04.4a](docs/spec/04-pcs.md), [§13](docs/spec/13-security.md)).
- **Architecture**: dual SIMD R1CS over `GF(2)` and `GF(2^128)` on a shared bit-witness, reduced via Virtual Spartan; BinaryTwist and BinaryShout for register, RAM, and ROM consistency; BinaryRouter for shifts and sub-word stores; single commitment and opening via MosaicPCS, ring switching, and Ligerito.
- **RV64IM runtime ISA**: all 13 RV64M operations execute as multi-row macros on the production **c=6** layout (64 cycles per SIMD instance, `NW=131,072`, `FIELDS=41`, 120-bit/cycle gadget reserve = 7,680 bits/instance, minimum padded `T=64`). The manifest menu admits the fused pair precompiles `mulpair` (`a7=7/8/9`) and `divrempair` (`a7=10..13`); legacy `rv64i` images remain historical pins only.
- **Deterministic proof backend**: `backend.id="rv64im"` (v0.2.0), receipt format `v=2`; proof cost is the public padded trace length `T` (no guest step/cycle meter). The host admits `(A,T)` against its prover memory budget before proving, and verification accepts no host-reported cost fields.
- **Bit-exact cross-verification**: normative backend specification notes ([`docs/spec/`](docs/spec/)), a stdlib-only Python reference model ([`reference/`](reference/)), and the 17-crate Rust workspace ([`crates/`](crates/)) agree byte-for-byte across all 27 test vector files.
- **Guest support**: C (`clang --target=riscv64`) and Rust (`no_std` via `guest/rust/zks-guest`) example guests are provided for exercising the engine; the production A=24 JS runtime image is built from `images/js-v1/`.

## Build and Usage

Requires the pinned Rust toolchain (`rust-toolchain.toml`), Python 3.12+ (for reference tests), and LLVM + `lld` (for C/Rust guest examples).

```sh
# Build the host CLI and run Rust/reference suites
cargo build --release -p zks
cargo test --workspace --release
python3 -m unittest discover -s reference/tests -t reference
PYTHONPATH=reference python3 reference/run_conformance.py --prove

# Build C guest examples (A = log2(RAM words), I = log2(input words), O = log2(output words))
make -C guest clean && make -C guest A=16

# Public flow: compile a script once, prerun for local trace/T, or run with proof (default)
zks compile script.js -o hello.zks
zks prerun hello.zks                    # local execute/trace only; prints exact padded T
zks run hello.zks --out receipt.json
zks run hello.zks --max-t 8192 --out receipt.json  # refuse before proving if T > cap

# Raw backend escape hatch (development / fixtures): keygen, prove, verify fib(19)
ABI="--ram-log-words 16 --input-log-words 14 --output-log-words 14"
cargo run -p zks --release -- keygen --elf guest/examples/fib.elf --out /tmp/fib.vk $ABI
printf '\x13\0\0\0\0\0\0\0' > /tmp/in.bin
cargo run -p zks --release -- prove --vk /tmp/fib.vk --elf guest/examples/fib.elf \
    --input /tmp/in.bin --out /tmp/fib.pf --instance /tmp/fib.inst
cargo run -p zks --release -- verify --vk /tmp/fib.vk --instance /tmp/fib.inst --proof /tmp/fib.pf
```

See [`../docs/cli.md`](../docs/cli.md) for the full CLI reference, `.zks` bundle layout and
cosmetic suffix/magic rules.

The binary is `zks` (`zks keygen|prove|verify|run`, `zks --help`; no `om`
compatibility alias). Pass `--profile provable-120` to `keygen` for full
120-bit provable security (default is `test`). Set `ZKS_TRACE=1` to print
per-phase timing and heap usage. The always-on host memory manager is configured by
`[memory] ram/scratch` in `.zksandbox/config.toml`/`~/.zksandbox/config.toml` or by
`--config`/`--ram`/`--scratch` (defaults `1g`/`2g`; `scratch=0` = pure RAM); refusal
for a too-small pool is out-of-model, with no proof/receipt.

## Directory Layout

```text
crates/               Rust workspace (zks-field, zks-transcript, zks-sumcheck, zks-pcs,
                       zks-mosaic, zks-spartan, zks-memcheck, zks-router, zks-isa,
                       zks-circuit, zks-elf, zks-format, zks-protocol, zks-prover,
                       zks-verifier, zks-sdk, zks)
docs/spec/            Historical protocol specification notes (see root spec/zksandbox.md for product contract)
docs/BENCHMARKS.md    Prover/verifier historical benchmark measurements and memory profiles
guest/                Example C and Rust guests (zks.h / zks-guest)
reference/            Stdlib-only Python reference model (package `zksref`) and JSON test vectors
```

## Notes and Limitations

- **Unaudited**: experimental research code; do not use in production until the audit gate.
- **Not zero-knowledge**: proofs reveal information about the execution trace and witness. Do not prove secret inputs.
- **ISA scope**: RV64IM backend (RV64I + all 13 M operations; no A/F/D/C extensions). The example guest tooling under `guest/` targets the RV64I-compatible subset of that ISA.
- **Post-quantum hash bound**: SHA-256 provides ~85-bit quantum collision resistance (BHT bound); use `--hash sha384` for ~128-bit quantum collision resistance.
- **Attribution and provenance**: see [`PROVENANCE.md`](PROVENANCE.md) and the dual-license files; protocol details documented as **[ZKS-choice]** in `docs/spec/` keep their historical notation.

## License

Dual-licensed under [Apache-2.0](LICENSE-APACHE) or [MIT](LICENSE-MIT).
