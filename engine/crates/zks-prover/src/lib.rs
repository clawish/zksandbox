//! The zksandbox prover: KeyGen, execution and proving
//! (Construction 3, prover side).
//!
//! Normative reference: `docs/spec/11-protocol.md` (§11.2 KeyGen,
//! §11.3–§11.5, §11.7 claim graph) with `12-proof-format.md` for the
//! encodings. Behavioral reference: `reference/zksref/keygen.py`
//! (in [`keygen`]), `params.py` (in [`params`], the §13.2 soundness
//! ledger and proof-size model) and the prover side of
//! `protocol.py` (in [`prove`], with the prover/verifier-shared
//! helpers in [`common`] for `zks-verifier` to reuse).
//!
//! Judgment calls where Rust idiom differs from the Python model:
//!
//! - The `VerifyingKey` type is `zks_format::VerifyingKey`. Python's
//!   `VerifyingKey` additionally carries two *behavioral* members
//!   with no wire fields: the cached property `derived` and the
//!   cached `hasher`/`digest()`. `zks-format` provides `hasher()` and
//!   `digest()` computing on demand, but has no `derived` cache
//!   (deliberately: derivation is this crate's job), so callers build
//!   a [`keygen::Derived`] explicitly. No wire field is missing.
//! - Python `KeyError_` is [`keygen::KeyError`]; prover failures are
//!   [`prove::ProverError`]. Sub-crate asserts (programmer errors)
//!   still panic, matching the other `zks-*` crates.
//! - Python's test-only `hooks={"trace": fn}` is
//!   [`prove::prove_instance_with_trace_hook`] / the `hook` argument
//!   of [`prove::prove_execution`].
//! - The verifier-safe derivation/shared helpers (`common`, `keygen`,
//!   `params`) live in `zks-protocol`; this crate re-exports them for API
//!   compatibility.

mod compact_pages;
mod paged_rom;
mod paged_trace;
mod paged_rels;
pub mod common;
mod gbits;
pub mod hostmem;
pub mod keygen;
pub mod lean;
pub mod memtrace;
pub mod params;
pub mod prove;
mod shout_plan;
mod witness_rows;

pub use lean::{derived_and_execute_lean, derive_and_stage_execution};
pub use keygen::{
    Derived, Instance, KeyError, LOG_CYCLES, MAX_LOG_T, REG_A, REG_D, REG_P, VK_VERSION, WORD_BITS,
    keygen, keygen_default, keygen_from_elf,
};
pub use prove::{
    Execution, ProverError, StagedExecution, TraceHook, execute, execute_with_derived, prove,
    prove_execution, prove_execution_owned, prove_execution_staged, prove_instance,
    prove_instance_with_trace_hook,
};
