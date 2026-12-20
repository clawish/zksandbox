//! Verifier-safe protocol derivation and shared composition helpers.
//!
//! This crate holds the pieces shared by the prover and verifier —
//! [`keygen::Derived`]/[`keygen::Instance`] and keygen parameters,
//! [`common`] statement/commitment/claim composition, and the [`params`]
//! soundness ledger — without any proving/execution operations. `zks-prover`
//! re-exports these modules for compatibility; `zks-verifier` depends on this
//! crate directly so the verifier dependency graph contains no `zks-prover`.

pub mod common;
pub mod keygen;
pub mod params;

pub use keygen::{
    Derived, Instance, KeyError, LOG_CYCLES, MAX_LOG_T, REG_A, REG_D, REG_P, VK_VERSION, WORD_BITS,
    keygen, keygen_default, keygen_from_elf,
};
