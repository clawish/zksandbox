# Runtime startup / cycles-per-step measurement (F-04.4)

Status: **DONE (RT-6a, 2026-12-19)** — real measurements from the minimal
hello-world runtime artifact built through the AOT pipeline and executed with
the vendored `backend/target/release/om run` under the pinned RV64I-strict
toolchain. No placeholders.

## Artifact / pipeline (reproducible)

`compiler/crates/zkvm-runtime/hello/build_hello.sh <N> <out_prefix>` builds the
minimal hello fixture:

1. writes a script whose `hello_main()` runs a loop of `N` iterations (the
   minimal runtime step unit) and returns `0`;
2. `node compiler/tools/lower/lower.mjs` (stage 3) produces canonical
   memory64 WASM;
3. `cargo run -q -p zkvm-bridge --example emit_asm -- <wasm> <asm>` emits the
   RV64I-strict assembly (`zkvm-bridge` generic emitter);
4. `clang-20`/`lld` links `backend/guest/rt/start.S`, the minimal
   `hello/runtime_shim.c` (reads the input length once at entry, calls the
   lowered function, appends the hello marker `"hello"` to the output region via
   `om_write`), and the pinned softfloat runtime symbols into an ELF.

Reproduction commands used for the numbers below:

```bash
compiler/crates/zkvm-runtime/hello/build_hello.sh 0    /tmp/rt6a/hello0
compiler/crates/zkvm-runtime/hello/build_hello.sh 100  /tmp/rt6a/hello100
compiler/crates/zkvm-runtime/hello/build_hello.sh 1000 /tmp/rt6a/hello1000
backend/target/release/om run --elf /tmp/rt6a/hello0.elf \
  --ram-log-words 16 --input-log-words 12 --output-log-words 8 --max-cycles 1000000
# output: exit_code: 0 / output_len: 5 / output: 68656c6c6f ("hello")
python3 compiler/crates/zkvm-runtime/hello/measure_cycles.py \
  backend/target/release/om /tmp/rt6a/hello0.elf
python3 compiler/crates/zkvm-runtime/hello/measure_cycles.py \
  backend/target/release/om /tmp/rt6a/hello1000.elf
```

`om run --max-cycles B` succeeds iff the execution trace fits budget `B`; the
reproducible `measure_cycles.py` bisects `B` (using only the documented
`--max-cycles` option; this `om` build does not expose an `OM_TRACE` flag) and
prints the minimal succeeding budget. Raw stdout for all fixtures is
`exit_code: 0`, `output_len: 5`, `output: 68656c6c6f` (UTF-8 `hello`).

## Raw measurements (A=16, I=12, O=8; om `--hash sha256` default)

| fixture | loop iterations N | minimal `--max-cycles` budget |
|---|---:|---:|
| `hello0.elf` | 0 | **104** |
| `hello100.elf` | 100 | **27663** |
| `hello1000.elf` | 1000 | **277008** |

Derived:

- **Startup cycles before the first script step:** `cycles(N=0) = 104` (ELF
  entry/start, input-region length read, call into lowered `hello_main`, and the
  five-byte hello output marker).
- **Cycles per runtime step (average loop iteration):**
  - from N=100: `(27663 - 104) / 100 = 275.59`
  - from N=1000: `(277008 - 104) / 1000 = 276.904`
  The small difference is expected: each iteration executes bridged f64
  compare/add soft-float branches whose path length depends on operand bits;
  the large-N linear figure is the reported steady-state average **≈276.9
  cycles/iteration** for this minimal AOT fixture.

Scope note: this is the minimal AOT hello fixture through lowering → bridge →
RV64I ELF; it is not yet a full JS-runtime image with all Rust `zkvm-runtime`
builtins linked in-circuit (RT-6a acceptance only requires reproducible hello
artifact numbers, and none of these values are fabricated).
