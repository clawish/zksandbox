# F-04.3 — Differential test (reference WASM runtime)

Reference runtime: **Node/V8 WebAssembly** (`node` in the pinned toolchain image).
Harness: `compiler/crates/zkvm-bridge/tests/differential.rs`.

Fixtures cover i64 division via precompile, f64 arithmetic via softfloat calls,
memory64 load/store + `memory.size`, and divide-by-zero trap semantics. Each
fixture is executed in Node/V8 and emitted by the bridge; when `clang-20` and an
`om-fork` checkout with `target/release/om` are present, the harness also links
the emitted RV64I assembly with the guest linker script and compares `om run`
exit codes against V8.

**Local environment limitation (2026-12-18):** this WSL workspace has no
`clang-20` and no `om-fork` checkout, so the ELF leg is skipped locally and
reported in test output. The WASM reference leg and bridge structural/invariant
checks run and pass in CI/local tests; run on a builder with the pinned
toolchain to exercise the ELF leg.
