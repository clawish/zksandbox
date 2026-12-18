# F-04.3 — Differential test (reference WASM runtime)

Reference runtime: **Node/V8 WebAssembly** (`node` in the pinned toolchain image).
Harness: `compiler/crates/zkvm-bridge/tests/differential.rs`.

Fixtures cover i64 division via precompile, f64 arithmetic via softfloat calls,
memory64 load/store + `memory.size`, and divide-by-zero trap semantics. Each
fixture is executed in Node/V8 and emitted by the bridge; when `clang-20` and an
`om-fork` checkout with `target/release/om` are present, the harness also links
the emitted RV64I assembly with the guest linker script and compares `om run`
exit codes against V8.

**Local environment (2026-12-18):** `clang-20`/`ld.lld` were installed user-locally
under `~/.local/llvm20` + `~/.local/bin/clang-20`, and the upstream `harden`
checkout was vendored at `<repo>/backend` (snapshot `f0d2e5c`; upstream base `ed123f2`) (`ed123f2`, base fork).
The memory64 ELF leg runs and matches V8. `i64.div` ELF comparison is gated on
`OM_PRECOMPILES_AVAILABLE=1` (base fork lacks `a7=2`), and the f64 ELF leg is
skipped because the pinned softfloat runtime symbols are not in that base
guest runtime. The writer's local fork commits are still required for full
F-04p/F-04.2d–e ELF coverage.
