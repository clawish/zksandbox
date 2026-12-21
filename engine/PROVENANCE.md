# Provenance — open-magnetar fork

This directory is the module's vendored fork of **open-magnetar**
(`https://github.com/nebularen/open-magnetar`), originally cloned at commit
`ed123f2` (upstream `harden` branch). It is the zkVM backend source used by
zksandbox; upstream sync is not expected (the fork carries module-specific
changes).

Vendored snapshot: `harden` branch at `f0d2e5c`, including:
- c=6 circuit layout (64 cycles/instance, `NW=131072`, 7680-bit witness reserve)
- `pmul8` gadget + `mul64` ECALL/precompile and measured 230-cycle macro
- updated layout tests and legacy c=2 golden-vector cleanup

Upstream license files (`LICENSE-APACHE`, `LICENSE-MIT`) are retained here.
Build/test instructions remain in `README.md` and `docs/`.


## Post-snapshot additions in zksandbox (2026-12-18)

- Implemented `divrem64` (`ECALL a7=2`) in `crates/om-isa/src/bytecode.rs`:
  branchless 64-step restoring division using only ordinary RV64I virtual rows
  (no circuit/column changes); divisor zero traps; measured 779 cycles/call
  (dispatch + 773-row macro). KATs + proof smoke added in `om-isa` and
  `om-verifier`.
- Regenerated the c=6 golden vectors `reference/vectors/10-cpu/cpu.json` and
  `reference/vectors/11-12/fib_ligerito_test.json` via the Rust generators
  `crates/om-circuit/examples/regen_cpu_vector.rs` and
  `crates/om-prover/examples/regen_fib_vector.rs` (the Python reference in
  `reference/` remains the historical c=2 model). Unignored all four legacy
  vector tests and updated stale c=2 constants in backend tests.

- wasm32 verifier build compatibility (F-08): `om-format::MAX_BYTES` uses
  `usize::MAX` when pointers are 32-bit (instead of overflowing `1 << 40`), and
  `om-verifier`'s transparent-opening `max_bits` uses saturating multiplication.
  These preserve 64-bit native behavior and tests while allowing the verifier
  core to build for `wasm32-unknown-unknown`.

- Verifier-safe shared crate (F-08 dependency boundary): `om-protocol` now owns
  `Derived`/`Instance`/keygen (`keygen.rs`), shared statement/commitment/claim
  composition (`common.rs`), and the soundness ledger (`params.rs`). `om-prover`
  re-exports these modules for API compatibility. `om-verifier` depends on
  `om-protocol` instead of `om-prover`, so the verifier wasm's normal dependency
  graph contains no prover crate; no proving logic was moved into
  `om-protocol` (only derivation/shared verification helpers).
