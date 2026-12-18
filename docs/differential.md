# F-04.3 — Differential test (reference WASM runtime)

Reference runtime: **Node/V8 WebAssembly** (`node` in the pinned toolchain image).
Harness: `compiler/crates/zkvm-bridge/tests/differential.rs`.

Fixtures cover i64 division via precompile, f64 arithmetic via softfloat calls,
memory64 load/store + `memory.size`, and divide-by-zero trap semantics. Each
fixture is executed in Node/V8 and emitted by the bridge; when `clang-20` and an
`om-fork` checkout with `target/release/om` are present, the harness also links
the emitted RV64I assembly with the guest linker script and compares `om run`
exit codes against V8.

**Local environment (2026-12-18):** `clang-20`/`ld.lld` are installed user-locally
under `~/.local/llvm20` + `~/.local/bin/clang-20`, and the vendored fork is at
`<repo>/backend` (`harden` snapshot `f0d2e5c` + `divrem64`). Both the memory64
fixture and the `i64.div` (`a7=2` divrem64) ELF leg run and match V8; only the
f64 ELF leg is skipped because pinned softfloat runtime symbols are not part of
the guest runtime yet.
