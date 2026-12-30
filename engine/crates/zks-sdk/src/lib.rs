//! Host SDK for zksandbox: the small ergonomic surface a host
//! program uses to keygen, execute, prove and verify guest ELF
//! programs (spec 14 host flow, over `zks-prover` / `zks-verifier`).
//!
//! The canonical public instance in this SDK is
//! [`zks_format::PublicInstance`] — `(T, input, output, exit_code)`,
//! the instance `protocol.prove_instance` returns and
//! `protocol.verify` checks in the reference model, and the one
//! serialized as `ZKSI` (§12.3). The other instance type,
//! `zks_elf::PublicInstance`, is the §14.3 *statement* form
//! `(program_digest, input, output, exit_code)`: it carries the
//! digest instead of `T`. The two are interconvertible given the vk
//! (whose `program_digest` the statement form duplicates) and `T`;
//! see [`to_statement_instance`] / [`from_statement_instance`]. No
//! semantics are forked: proving and verifying always go through the
//! `T` form, exactly as in Python.
//!
//! No function here panics on user input: underlying failures are
//! returned as [`SdkError`], and panics from sub-crates on malformed
//! input (which the protocol crates treat as programmer errors) are
//! caught at this boundary and reported as [`SdkError::Internal`].

use std::collections::BTreeMap;
use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};

pub use zks_elf::Params as AbiParams;
pub use zks_elf::PublicInstance as StatementInstance;
pub use zks_format::{
    PcsMode, PcsProfile, PublicInstance, VerifyingKey, decode_instance, decode_vk, encode_instance,
    encode_vk, vk_digest,
};
pub use zks_prover::hostmem;
pub use zks_prover::memtrace;
pub use zks_transcript::Hasher;

/// Parameters for key generation: the ABI parameters (§14.1) plus the
/// PCS selection. The default is the production profile: Ligerito
/// `provable-120`, SHA-256, `r = 2` (Python `keygen` defaults over
/// `Params()` defaults `A=20, I=12, O=8, MAX_CODE=2^20`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SdkParams {
    /// ABI parameters: `A`/`I`/`O` log word counts, `MAX_CODE`, hash.
    pub abi: AbiParams,
    /// PCS mode (Ligerito, or the test-only transparent mock).
    pub pcs: PcsMode,
    /// PCS profile (`provable-120` or `test`).
    pub pcs_profile: PcsProfile,
    /// `log2(1/rate)` of the Ligerito levels (default 2).
    pub pcs_r: u8,
    /// Queries per level under the `test` profile (must be >= 1
    /// there; ignored under `provable-120`).
    pub pcs_t: u32,
}

impl Default for SdkParams {
    fn default() -> Self {
        SdkParams {
            abi: AbiParams::default(),
            pcs: PcsMode::Ligerito,
            pcs_profile: PcsProfile::Provable120,
            pcs_r: 2,
            pcs_t: 0,
        }
    }
}

impl SdkParams {
    /// The fast profile the reference tests use: Ligerito with the
    /// `test` PCS profile at `pcs_t = 8` queries per level (Python
    /// `make_vk`). Not sound at production levels; for tests only.
    pub fn test_profile() -> Self {
        SdkParams {
            pcs_profile: PcsProfile::Test,
            pcs_t: 8,
            ..SdkParams::default()
        }
    }

    /// Set the ABI parameters (builder style).
    pub fn with_abi(mut self, abi: AbiParams) -> Self {
        self.abi = abi;
        self
    }

    /// Set the hash profile (builder style).
    pub fn with_hash(mut self, hash_profile: Hasher) -> Self {
        self.abi.hash_profile = hash_profile;
        self
    }
}

/// An SDK failure. Every variant wraps the underlying crate's error
/// (whose `Display` is preserved) or states the boundary failure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SdkError {
    /// Key generation or derivation failed (`zks_prover::KeyError`).
    Key(zks_prover::KeyError),
    /// Execution or proving failed (`zks_prover::ProverError`).
    Prover(zks_prover::ProverError),
    /// A vk/instance/proof blob is malformed (`zks_format::FormatError`).
    Format(zks_format::FormatError),
    /// The ELF image does not load (`zks_elf::ElfError`).
    Elf(zks_elf::ElfError),
    /// An ABI bound was violated (`zks_elf::AbiError`).
    Abi(zks_elf::AbiError),
    /// Verification rejected (`zks_verifier::VerificationError`).
    Verification(zks_verifier::VerificationError),
    /// The ELF's program digest does not match the vk's: the key was
    /// generated for a different program.
    ProgramMismatch,
    /// The input is invalid at the SDK boundary (e.g. a vk whose
    /// `A` is outside the circuit's supported range).
    InvalidInput(String),
    /// Host-side pre-proof resource admission refused the measured `(A,T)`.
    /// Out-of-model host failure: no receipt and no runtime status.
    Resource(String),
    /// Host-side cost cap refused the padded trace length `T` before proving.
    /// No proof and no receipt were produced.
    CostCap { t: u64, max_t: u64 },
    /// A sub-crate panicked on this input; caught at the boundary
    /// so the SDK itself never panics on user input.
    Internal(String),
}

impl fmt::Display for SdkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SdkError::Key(e) => write!(f, "{e}"),
            SdkError::Prover(e) => write!(f, "{e}"),
            SdkError::Format(e) => write!(f, "{e}"),
            SdkError::Elf(e) => write!(f, "{e}"),
            SdkError::Abi(e) => write!(f, "{e}"),
            SdkError::Verification(e) => write!(f, "{e}"),
            SdkError::ProgramMismatch => {
                f.write_str("ELF program does not match the verifying key (program digest)")
            }
            SdkError::InvalidInput(m) => f.write_str(m),
            SdkError::Resource(m) => f.write_str(m),
            SdkError::CostCap { t, max_t } => write!(
                f,
                "padded trace length T={t} exceeds --max-t={max_t}; not proving"
            ),
            SdkError::Internal(m) => write!(f, "internal error: {m}"),
        }
    }
}

impl std::error::Error for SdkError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            SdkError::Key(e) => Some(e),
            SdkError::Prover(e) => Some(e),
            SdkError::Format(e) => Some(e),
            SdkError::Elf(e) => Some(e),
            SdkError::Abi(e) => Some(e),
            SdkError::Verification(e) => Some(e),
            _ => None,
        }
    }
}

impl From<zks_prover::KeyError> for SdkError {
    fn from(e: zks_prover::KeyError) -> SdkError {
        SdkError::Key(e)
    }
}

impl From<zks_prover::ProverError> for SdkError {
    fn from(e: zks_prover::ProverError) -> SdkError {
        SdkError::Prover(e)
    }
}

impl From<zks_format::FormatError> for SdkError {
    fn from(e: zks_format::FormatError) -> SdkError {
        SdkError::Format(e)
    }
}

impl From<zks_elf::ElfError> for SdkError {
    fn from(e: zks_elf::ElfError) -> SdkError {
        SdkError::Elf(e)
    }
}

impl From<zks_elf::AbiError> for SdkError {
    fn from(e: zks_elf::AbiError) -> SdkError {
        SdkError::Abi(e)
    }
}

impl From<zks_verifier::VerificationError> for SdkError {
    fn from(e: zks_verifier::VerificationError) -> SdkError {
        SdkError::Verification(e)
    }
}

/// Run `f`, converting any panic into [`SdkError::Internal`] (the
/// no-panic-on-user-input boundary).
fn guard<T>(f: impl FnOnce() -> Result<T, SdkError>) -> Result<T, SdkError> {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(r) => r,
        Err(payload) => {
            let msg = if let Some(s) = payload.downcast_ref::<&str>() {
                (*s).to_string()
            } else if let Some(s) = payload.downcast_ref::<String>() {
                s.clone()
            } else {
                "sub-crate panicked on this input".to_string()
            };
            Err(SdkError::Internal(msg))
        }
    }
}

/// Validate a vk before deriving from it (derivation itself assumes a
/// validated key, as in `zks-verifier`'s pre-checks).
fn check_vk(vk: &VerifyingKey) -> Result<(), SdkError> {
    vk.validate()?;
    if !(3..=28).contains(&vk.abi.ram_log_words) {
        return Err(SdkError::InvalidInput(
            "vk A (ram_log_words) must satisfy 3 <= A <= 28".to_string(),
        ));
    }
    Ok(())
}

/// Check that `elf_bytes` is the program `vk` was generated for, by
/// loading it under the vk's ABI parameters and comparing program
/// digests (§14.3).
fn check_elf_matches(vk: &VerifyingKey, elf_bytes: &[u8]) -> Result<(), SdkError> {
    let img = zks_elf::load(elf_bytes, &vk.abi)?;
    let digest = zks_elf::program_digest(&img.code, img.entry_pc, &img.ram_words, &vk.abi);
    if digest != vk.program_digest {
        return Err(SdkError::ProgramMismatch);
    }
    Ok(())
}

/// KeyGen from an ELF64 guest image: load the ELF (§14.2) under
/// `params.abi`, then derive the verifying key (§11.2).
///
/// # Errors
/// Returns [`SdkError`] if the ELF does not load or the parameters
/// do not form a valid key.
pub fn keygen_from_elf(elf_bytes: &[u8], params: &SdkParams) -> Result<VerifyingKey, SdkError> {
    guard(|| {
        let p = params;
        Ok(zks_prover::keygen_from_elf(
            elf_bytes,
            p.abi,
            p.pcs,
            p.pcs_profile,
            p.pcs_r,
            p.pcs_t,
        )?)
    })
}

/// KeyGen from a programmatic code/data image (Python `keygen`):
/// `code` maps pc -> instruction word, `data_image` maps RAM word
/// index -> word (non-zero words of the program's data image).
///
/// # Errors
/// Returns [`SdkError`] if the images and parameters do not form a
/// valid key.
pub fn keygen_from_code(
    code: &BTreeMap<u64, u32>,
    entry_pc: u64,
    data_image: &BTreeMap<usize, u64>,
    params: &SdkParams,
) -> Result<VerifyingKey, SdkError> {
    guard(|| {
        let p = params;
        Ok(zks_prover::keygen(
            code.clone(),
            entry_pc,
            data_image.clone(),
            p.abi,
            p.pcs,
            p.pcs_profile,
            p.pcs_r,
            p.pcs_t,
        )?)
    })
}

/// Execute the vk's program on `input` without proving, returning
/// `(output, exit_code)`. `elf_bytes` must be the program the vk was
/// generated for (checked by program digest), so a host cannot
/// silently run a different program than it keygenned.
///
/// # Errors
/// Returns [`SdkError`] if the ELF does not match the vk, the input
/// does not fit the input region, execution traps, or the output region is
/// non-canonical.
pub fn execute(
    vk: &VerifyingKey,
    elf_bytes: &[u8],
    input: &[u8],
) -> Result<(Vec<u8>, u64), SdkError> {
    guard(|| {
        check_vk(vk)?;
        check_elf_matches(vk, elf_bytes)?;
        execute_input_inner(vk, input)
    })
}

/// [`execute`] without an ELF image: run the program already bound
/// in `vk` (the path for keys built with [`keygen_from_code`]).
///
/// # Errors
/// As [`execute`], minus the ELF checks.
pub fn execute_input(vk: &VerifyingKey, input: &[u8]) -> Result<(Vec<u8>, u64), SdkError> {
    guard(|| {
        check_vk(vk)?;
        execute_input_inner(vk, input)
    })
}

fn execute_input_inner(vk: &VerifyingKey, input: &[u8]) -> Result<(Vec<u8>, u64), SdkError> {
    let ex = zks_prover::execute(vk, input)?;
    Ok((ex.instance.output, ex.exit_code))
}

/// Execute/trace the vk's program on `input` without proving, returning
/// `(output, exit_code, padded trace length T)`. This is the real local
/// prerun path: the script actually runs and `T` is the exact padded trace
/// length from the trace, not an estimate. `elf_bytes` must be the program
/// the vk was generated for (checked by program digest).
///
/// # Errors
/// Returns [`SdkError`] if the ELF does not match the vk, the input does
/// not fit the input region, execution traps, or the output region is
/// non-canonical.
pub fn execute_traced(
    vk: &VerifyingKey,
    elf_bytes: &[u8],
    input: &[u8],
) -> Result<(Vec<u8>, u64, u64), SdkError> {
    guard(|| {
        check_vk(vk)?;
        check_elf_matches(vk, elf_bytes)?;
        let ex = zks_prover::execute(vk, input)?;
        Ok((ex.instance.output, ex.exit_code, ex.instance.t))
    })
}

/// Execute and prove, returning `(public instance, encoded proof
/// blob)`. `elf_bytes` must be the program the vk was generated for
/// (checked by program digest).
///
/// # Errors
/// Returns [`SdkError`] on any execution/proving failure (see
/// [`execute`]).
pub fn prove(
    vk: &VerifyingKey,
    elf_bytes: &[u8],
    input: &[u8],
) -> Result<(PublicInstance, Vec<u8>), SdkError> {
    guard(|| {
        check_vk(vk)?;
        check_elf_matches(vk, elf_bytes)?;
        prove_input_inner(vk, input)
    })
}

/// [`prove`] without an ELF image: prove the program already bound
/// in `vk` (the path for keys built with [`keygen_from_code`]).
///
/// # Errors
/// As [`prove`], minus the ELF checks.
pub fn prove_input(vk: &VerifyingKey, input: &[u8]) -> Result<(PublicInstance, Vec<u8>), SdkError> {
    guard(|| {
        check_vk(vk)?;
        prove_input_inner(vk, input)
    })
}

fn prove_input_inner(
    vk: &VerifyingKey,
    input: &[u8],
) -> Result<(PublicInstance, Vec<u8>), SdkError> {
    let (instance, proof) = zks_prover::prove_instance(vk, input, None)?;
    Ok((instance, zks_format::encode_proof(vk, &proof)))
}

/// Check an explicit host prover memory budget for `(A, T)` against the
/// declared footprint estimate. This is the SDK/raw explicit-budget gate (the
/// CLI uses the configured `[memory] ram/scratch` pool admission built on the
/// host memory manager). Refusal is an out-of-model host failure with no
/// proof/receipt and no guest status.
pub fn preflight_memory_budget(a: u32, t: u64, max_memory_bytes: u64) -> Result<(), SdkError> {
    let cfg = zkvm_receipt::prover_budget::HostProverConfig::new(max_memory_bytes);
    cfg.admit(a, t)
        .map(|_| ())
        .map_err(|e| SdkError::Resource(e.failure_log()))
}

/// Check `(A, T)` against the configured host memory pool (`ram + scratch`,
/// where effective scratch is limited by scratch free space) using the
/// calibrated footprint model. The pool is read from the process-wide host
/// memory manager initialized from the resolved `[memory]` config. Refusal is
/// an out-of-model host failure with no proof/receipt and no guest status.
pub fn preflight_memory_pool(a: u32, t: u64) -> Result<(), SdkError> {
    let model = zkvm_receipt::prover_budget::HostProverConfig::new(0);
    let estimated = model
        .estimate_footprint_bytes(a, t)
        .map_err(|e| SdkError::Resource(e.failure_log()))?;
    let info = zks_prover::hostmem::pool_info();
    if let Some(err) = &info.init_error {
        return Err(SdkError::Resource(format!(
            "out-of-model host failure: host memory manager unavailable before proving: {err}; no proof and no receipt produced"
        )));
    }
    let Some(capacity) = info.pool_capacity_bytes else {
        return Err(SdkError::Resource(format!(
            "out-of-model host failure: cannot determine host memory pool capacity (scratch dir {} free space unavailable); no proof and no receipt produced",
            info.scratch_dir.display()
        )));
    };
    if estimated > capacity {
        let free = info
            .dir_free_bytes
            .map_or_else(|| "unknown".to_string(), |v| v.to_string());
        return Err(SdkError::Resource(format!(
            "out-of-model host failure: host memory pool too small before proving: image A={a}, padded T={t}, estimated footprint {estimated} bytes > pool capacity {capacity} bytes (ram {} + scratch {} bytes, scratch free {free}); no proof and no receipt produced",
            info.ram_bytes, info.scratch_bytes
        )));
    }
    // F-48e.2/.3: the RAM portion alone must hold the target partition
    // (fixed floor + pinned random-access window + minimum streaming caches).
    // When `ram` cannot hold the pinned 8*2^A window, F-48e.3's paged path
    // switches m0_list to address-sorted/chunked access (RandomAccessMode::
    // AddressSorted, pinned=0) and admission uses that partition instead. Disk
    // scratch cannot back a resident pinned window or streaming cache.
    use zkvm_receipt::prover_budget::{RamBudgetPartition, effective_random_access_mode};
    let mode = effective_random_access_mode(a, info.ram_bytes);
    RamBudgetPartition::new(info.ram_bytes, a, mode)
        .check_admission(t)
        .map_err(|e| SdkError::Resource(e.failure_log()))?;
    // F-48e.5 slice-1: the shared store's logical backing footprint must also
    // fit the pool (w-bits + g-bits + PCS level-0 f/a/Merkle + twist tables +
    // staged ROM/m0/trace/compact streams; bounded cache counted once).
    zkvm_receipt::check_logical_scratch_admission(a, t, capacity, info.ram_bytes)
        .map_err(|e| SdkError::Resource(e.failure_log()))?;
    Ok(())
}

/// Execute/trace first to learn the public padded trace length `T`, then
/// admit `(A,T)` against the host memory pool before proving. A refusal is an
/// out-of-model host failure with no proof/receipt; another host with a larger
/// pool can prove the same run.
///
/// # Errors
/// Returns [`SdkError::Resource`] on pre-proof pool refusal, or the same
/// errors as [`prove`].
pub fn prove_with_pool(
    vk: &VerifyingKey,
    elf_bytes: &[u8],
    input: &[u8],
) -> Result<(PublicInstance, Vec<u8>), SdkError> {
    prove_with_pool_limits(vk, elf_bytes, input, None)
}

/// Execute/trace once, enforce an optional host cost cap `max_t`, admit
/// `(A,T)` against the configured host memory pool **before** proving, then
/// prove and encode. Used by `zks run` and `zks prove`.
///
/// # Errors
/// Returns [`SdkError::CostCap`] when `T > max_t`, [`SdkError::Resource`] on
/// host memory pool refusal, or the same errors as [`prove`].
pub fn prove_with_pool_limits(
    vk: &VerifyingKey,
    elf_bytes: &[u8],
    input: &[u8],
    max_t: Option<u64>,
) -> Result<(PublicInstance, Vec<u8>), SdkError> {
    guard(|| {
        check_vk(vk)?;
        check_elf_matches(vk, elf_bytes)?;
        let (derived, staged) = zks_prover::derive_and_stage_execution(vk, input)?;
        let t = staged.instance.t;
        if let Some(cap) = max_t {
            if t > cap {
                return Err(SdkError::CostCap { t, max_t: cap });
            }
        }
        preflight_memory_pool(vk.abi.ram_log_words, t)?;
        let (instance, proof) = zks_prover::prove_execution_staged(derived, staged, &mut None)?;
        let blob = zks_format::encode_proof(vk, &proof);
        // F-48e.6: the encoded proof is only returned (and written) after a
        // final resident-budget check.
        hostmem::check_resident_budget();
        Ok((instance, blob))
    })
}

/// Execute/trace first to learn the public padded trace length `T`, then
/// admit `(A,T)` against an explicit host prover memory budget before proving.
/// A refusal is an out-of-model host failure with no proof/receipt; another
/// host with a larger budget can prove the same run.
///
/// # Errors
/// Returns [`SdkError::Resource`] on pre-proof budget refusal, or the same
/// errors as [`prove`].
pub fn prove_with_budget(
    vk: &VerifyingKey,
    elf_bytes: &[u8],
    input: &[u8],
    max_memory_bytes: u64,
) -> Result<(PublicInstance, Vec<u8>), SdkError> {
    guard(|| {
        check_vk(vk)?;
        check_elf_matches(vk, elf_bytes)?;
        let (derived, staged) = zks_prover::derive_and_stage_execution(vk, input)?;
        let t = staged.instance.t;
        preflight_memory_budget(vk.abi.ram_log_words, t, max_memory_bytes)?;
        let (instance, proof) = zks_prover::prove_execution_staged(derived, staged, &mut None)?;
        let blob = zks_format::encode_proof(vk, &proof);
        // F-48e.6: the encoded proof is only returned (and written) after a
        // final resident-budget check.
        hostmem::check_resident_budget();
        Ok((instance, blob))
    })
}

/// Execute/trace once, check the public padded trace length `T` against a
/// host-side cost cap, and prove only when `T <= max_t`. A refusal happens
/// after tracing and before proving, so no proof or receipt exists for a
/// refused run. This changes no wire, receipt, or guest-metering behavior.
///
/// # Errors
/// Returns [`SdkError::CostCap`] when the traced padded `T` exceeds `max_t`,
/// or the same errors as [`prove`].
pub fn prove_with_max_t(
    vk: &VerifyingKey,
    elf_bytes: &[u8],
    input: &[u8],
    max_t: u64,
) -> Result<(PublicInstance, Vec<u8>), SdkError> {
    guard(|| {
        check_vk(vk)?;
        check_elf_matches(vk, elf_bytes)?;
        let (derived, staged) = zks_prover::derive_and_stage_execution(vk, input)?;
        let t = staged.instance.t;
        if t > max_t {
            return Err(SdkError::CostCap { t, max_t });
        }
        let (instance, proof) = zks_prover::prove_execution_staged(derived, staged, &mut None)?;
        let blob = zks_format::encode_proof(vk, &proof);
        // F-48e.6: the encoded proof is only returned (and written) after a
        // final resident-budget check.
        hostmem::check_resident_budget();
        Ok((instance, blob))
    })
}

/// Execute/trace once, enforce an optional host cost cap `max_t` and the host
/// memory budget/pool admission **before** proving, then prove and verify-path
/// encode. Used by `zks run` when the host memory manager is active; the
/// manager-off path keeps its existing no-post-trace-estimate `run` behavior.
///
/// # Errors
/// Returns [`SdkError::CostCap`] when `T > max_t`, [`SdkError::Resource`] on
/// host memory admission refusal, or the same errors as [`prove`].
pub fn prove_with_limits(
    vk: &VerifyingKey,
    elf_bytes: &[u8],
    input: &[u8],
    max_t: Option<u64>,
    max_memory_bytes: u64,
) -> Result<(PublicInstance, Vec<u8>), SdkError> {
    guard(|| {
        check_vk(vk)?;
        check_elf_matches(vk, elf_bytes)?;
        let (derived, staged) = zks_prover::derive_and_stage_execution(vk, input)?;
        let t = staged.instance.t;
        if let Some(cap) = max_t {
            if t > cap {
                return Err(SdkError::CostCap { t, max_t: cap });
            }
        }
        preflight_memory_budget(vk.abi.ram_log_words, t, max_memory_bytes)?;
        let (instance, proof) = zks_prover::prove_execution_staged(derived, staged, &mut None)?;
        let blob = zks_format::encode_proof(vk, &proof);
        // F-48e.6: the encoded proof is only returned (and written) after a
        // final resident-budget check.
        hostmem::check_resident_budget();
        Ok((instance, blob))
    })
}

/// Verify an encoded proof blob against `(vk, instance)` (§11.6, the
/// strict verifier).
///
/// # Errors
/// Returns [`SdkError`] if the vk is invalid, the blob is malformed,
/// or any verifier check rejects.
pub fn verify(
    vk: &VerifyingKey,
    instance: &PublicInstance,
    proof_blob: &[u8],
) -> Result<(), SdkError> {
    guard(|| {
        zks_verifier::verify_bytes_strict(vk, instance, proof_blob)?;
        Ok(())
    })
}

/// Byte-oriented [`verify`]: decode the `ZKSV` and `ZKSI` blobs,
/// then verify the `ZKSP` proof blob.
///
/// # Errors
/// Returns [`SdkError`] if any blob is malformed or the proof
/// rejects.
pub fn verify_bytes(
    vk_blob: &[u8],
    instance_blob: &[u8],
    proof_blob: &[u8],
) -> Result<(), SdkError> {
    guard(|| {
        let vk = zks_format::decode_vk(vk_blob)?;
        let instance = zks_format::decode_instance(instance_blob)?;
        zks_verifier::verify_bytes_strict(&vk, &instance, proof_blob)?;
        Ok(())
    })
}

/// The §14.3 statement form of `instance` under `vk`: the vk's
/// `program_digest` in place of `T`.
pub fn to_statement_instance(vk: &VerifyingKey, instance: &PublicInstance) -> StatementInstance {
    StatementInstance {
        program_digest: vk.program_digest,
        input: instance.input.clone(),
        output: instance.output.clone(),
        exit_code: instance.exit_code,
    }
}

/// The canonical (prove/verify) instance for a §14.3 statement and
/// trace length `t`. The statement's digest is not checked here;
/// verification binds it through the vk a caller verifies against.
pub fn from_statement_instance(statement: &StatementInstance, t: u64) -> PublicInstance {
    PublicInstance {
        t,
        input: statement.input.clone(),
        output: statement.output.clone(),
        exit_code: statement.exit_code,
    }
}
