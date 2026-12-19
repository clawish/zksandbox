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


## V-03b — extended runtime-semantic differential (beyond bridge ops)

Harness: `compiler/tools/semantic-differential.mjs`, invoked by the one V-03
gate `node compiler/tools/v03-gate.mjs`. Actual behavior under test is the
stage-3 lowered WASM artifact executed in Node/V8 WebAssembly via the vector
adapter (not the runtime used as its own expectation). Independent references:

- Node/V8 native JS + host shim (`__call`/`readInput`/`__seed`) for
  standard-intersection programs: 7 control/arrays/sort, 3 slot/seed/output,
  2 determinism, 10 UTF-8/string cases (22 vectors).
- V-03a from-spec oracle (`vector-oracle.py`) for pinned-law cases: 37
  float-edge + 2 literal string UTF-8 cases (39 reference checks).
- Annex C.2 / §4.3 spec fault/limit tables for 19 fault/limit status cases.
- Pinned optional-field canonical shape law for 1 shape/canonical-JSON case.

Coverage result: 79/83 non-reject vectors covered with 0 failures; 4 explicit
host-dependent string skips (UTF-8 byte indexing, byte length utf8/widths,
pinned Unicode table case mapping) are listed and not counted as passes; the
19 compile-time reject vectors are out of scope for runtime differential.
Evidence: `spec/notes/v03-evidence.md`.
