//! F-05c — narrow backend boundary over the vendored zksandbox backend SDK.
//!
//! This crate exposes **exactly four operations** — [`keygen`], [`execute`],
//! [`prove`], and [`verify`] — and pins the security profile at the boundary:
//! `pcs = ligerito`, `pcs_profile = provable-120`, `hash_profile = sha384`
//! (spec `zksandbox.md` §3.1, rulings ⑤⑥). Callers cannot supply `SdkParams`,
//! PCS/hash choices, or query counts; the only keygen inputs are the non-security
//! image ABI shape fields in [`ImageAbi`].
//!
//! Error taxonomy (`spec/zksandbox.md` §3.3):
//! - an unsound profile in a manifest name or verifying key is a boundary reject
//!   [`BoundaryError::IoB8`] (`IO-B8`);
//! - every `zks_sdk::SdkError` / backend failure is mapped to
//!   [`BoundaryError::OutOfModel`], carrying an explicit failure log and **no
//!   receipt and no runtime status**;
//! - [`UnsupportedReceiptBackend`] is a separate error type for a receipt whose
//!   manifest names a backend build this crate cannot run; callers match it
//!   distinctly from the out-of-model boundary error and the generic VR rules.

use std::fmt;

pub mod registry;

use zks_sdk::{
    AbiParams, Hasher, PcsMode, PcsProfile, PcsProfile as SdkPcsProfile, SdkError, SdkParams,
};

/// Pinned backend identity named by image manifests.
pub const BACKEND_ID: &str = "rv64im";
/// Pinned backend version named by image manifests.
pub const BACKEND_VERSION: &str = "0.2.0";

/// Pinned PCS mode (`backend.pcs`).
pub const PINNED_PCS: &str = "ligerito";
/// Pinned PCS profile (`backend.pcs_profile`).
pub const PINNED_PCS_PROFILE: &str = "provable-120";
/// Pinned hash profile (`backend.hash_profile`).
pub const PINNED_HASH_PROFILE: &str = "sha384";
/// Pinned Ligerito log inverse rate.
pub const PINNED_PCS_R: u8 = 2;
/// Pinned query count for `provable-120` (unused there; must be zero).
pub const PINNED_PCS_T: u32 = 0;

/// Boundary reject `IO-B8`: a named profile or verifying key is outside the
/// pinned `(ligerito, provable-120, sha384)` set. Produces no seal/receipt/status.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IoB8Reject {
    /// Manifest/key field that disagreed with the pinned profile.
    pub field: &'static str,
    /// The only admitted value for that field.
    pub expected: &'static str,
    /// The rejected value or parameter description.
    pub got: String,
    /// Human-readable detail.
    pub detail: String,
}

impl IoB8Reject {
    pub fn rule_id(&self) -> &'static str {
        "IO-B8"
    }

    pub fn failure_log(&self) -> String {
        format!(
            "boundary reject IO-B8: {}; no proof and no receipt produced",
            self.detail
        )
    }
}

impl fmt::Display for IoB8Reject {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "IO-B8: {}", self.detail)
    }
}

impl std::error::Error for IoB8Reject {}

/// The only profile admitted by this build. The type has no constructors that
/// can change the pinned values; [`PinnedProfile::validate_names`] is for
/// rejecting manifest strings (including `test` and `conjectured-100`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct PinnedProfile;

impl PinnedProfile {
    pub const fn pcs(&self) -> &'static str {
        PINNED_PCS
    }

    pub const fn pcs_profile(&self) -> &'static str {
        PINNED_PCS_PROFILE
    }

    pub const fn hash_profile(&self) -> &'static str {
        PINNED_HASH_PROFILE
    }

    /// Validate manifest/profile names against the pinned set. Any other PCS,
    /// PCS profile (including `test` and `conjectured-100`), or hash profile is
    /// rejected with `IO-B8`.
    pub fn validate_names(
        &self,
        pcs: &str,
        pcs_profile: &str,
        hash_profile: &str,
    ) -> Result<(), IoB8Reject> {
        if pcs != PINNED_PCS {
            return Err(IoB8Reject {
                field: "backend.pcs",
                expected: PINNED_PCS,
                got: pcs.to_string(),
                detail: format!(
                    "profile pcs={pcs:?} is outside the pinned profile (expected {PINNED_PCS:?})"
                ),
            });
        }
        if pcs_profile != PINNED_PCS_PROFILE {
            return Err(IoB8Reject {
                field: "backend.pcs_profile",
                expected: PINNED_PCS_PROFILE,
                got: pcs_profile.to_string(),
                detail: format!(
                    "profile pcs_profile={pcs_profile:?} is outside the pinned profile (expected {PINNED_PCS_PROFILE:?}; unsound/test or conjectured profiles are unreachable)"
                ),
            });
        }
        if hash_profile != PINNED_HASH_PROFILE {
            return Err(IoB8Reject {
                field: "backend.hash_profile",
                expected: PINNED_HASH_PROFILE,
                got: hash_profile.to_string(),
                detail: format!(
                    "profile hash_profile={hash_profile:?} is outside the pinned profile (expected {PINNED_HASH_PROFILE:?})"
                ),
            });
        }
        Ok(())
    }
}

/// Non-security ABI shape of the runtime image that keygen loads the ELF under.
/// It deliberately has **no** PCS/profile/hash field: the wrapper fills the
/// pinned profile (`ligerito`, `provable-120`, `sha384`, `r=2`, `t=0`) itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImageAbi {
    pub ram_log_words: u32,
    pub input_log_words: u32,
    pub output_log_words: u32,
    pub max_code_words: u64,
}

impl ImageAbi {
    pub const fn new(
        ram_log_words: u32,
        input_log_words: u32,
        output_log_words: u32,
        max_code_words: u64,
    ) -> Self {
        ImageAbi {
            ram_log_words,
            input_log_words,
            output_log_words,
            max_code_words,
        }
    }

    fn to_sdk_abi(self) -> AbiParams {
        AbiParams {
            ram_log_words: self.ram_log_words,
            input_log_words: self.input_log_words,
            output_log_words: self.output_log_words,
            max_code_words: self.max_code_words,
            hash_profile: Hasher::Sha384,
        }
    }
}

impl Default for ImageAbi {
    fn default() -> Self {
        // Matches the reference backend defaults (A=20, I=12, O=8, MAX_CODE=2^20),
        // with the boundary-pinned SHA-384 hash profile instead of the SDK default.
        ImageAbi {
            ram_log_words: 20,
            input_log_words: 12,
            output_log_words: 8,
            max_code_words: 1 << 20,
        }
    }
}

fn pinned_sdk_params(abi: ImageAbi) -> SdkParams {
    SdkParams {
        abi: abi.to_sdk_abi(),
        pcs: PcsMode::Ligerito,
        pcs_profile: SdkPcsProfile::Provable120,
        pcs_r: PINNED_PCS_R,
        pcs_t: PINNED_PCS_T,
    }
}

fn check_vk_profile(vk: &zks_sdk::VerifyingKey) -> Result<(), IoB8Reject> {
    if vk.pcs != PcsMode::Ligerito {
        return Err(IoB8Reject {
            field: "backend.pcs",
            expected: PINNED_PCS,
            got: format!("{:?}", vk.pcs),
            detail: format!(
                "verifying key pcs={:?} is outside the pinned profile (expected Ligerito)",
                vk.pcs
            ),
        });
    }
    if vk.pcs_profile != PcsProfile::Provable120 {
        return Err(IoB8Reject {
            field: "backend.pcs_profile",
            expected: PINNED_PCS_PROFILE,
            got: format!("{:?}", vk.pcs_profile),
            detail: format!(
                "verifying key pcs_profile={:?} is outside the pinned profile (expected provable-120; test/conjectured profiles are unreachable)",
                vk.pcs_profile
            ),
        });
    }
    if vk.abi.hash_profile != Hasher::Sha384 {
        return Err(IoB8Reject {
            field: "backend.hash_profile",
            expected: PINNED_HASH_PROFILE,
            got: format!("{:?}", vk.abi.hash_profile),
            detail: format!(
                "verifying key hash_profile={:?} is outside the pinned profile (expected sha384)",
                vk.abi.hash_profile
            ),
        });
    }
    if vk.pcs_r != PINNED_PCS_R || vk.pcs_t != PINNED_PCS_T {
        return Err(IoB8Reject {
            field: "backend.pcs_params",
            expected: "ligerito/provable-120/r=2/t=0",
            got: format!("r={},t={}", vk.pcs_r, vk.pcs_t),
            detail: format!(
                "verifying key PCS parameters r={},t={} are outside the pinned profile (expected r={PINNED_PCS_R},t={PINNED_PCS_T})",
                vk.pcs_r, vk.pcs_t
            ),
        });
    }
    Ok(())
}

/// Category of an underlying `zks_sdk::SdkError`, preserved for diagnostics
/// without re-exporting the SDK error type across the boundary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutOfModelCategory {
    Key,
    Prover,
    Format,
    Elf,
    Abi,
    Verification,
    ProgramMismatch,
    InvalidInput,
    Resource,
    CostCap,
    Internal,
}

impl OutOfModelCategory {
    pub const fn as_str(self) -> &'static str {
        match self {
            OutOfModelCategory::Key => "key",
            OutOfModelCategory::Prover => "prover",
            OutOfModelCategory::Format => "format",
            OutOfModelCategory::Elf => "elf",
            OutOfModelCategory::Abi => "abi",
            OutOfModelCategory::Verification => "verification",
            OutOfModelCategory::ProgramMismatch => "program-mismatch",
            OutOfModelCategory::InvalidInput => "invalid-input",
            OutOfModelCategory::Resource => "resource",
            OutOfModelCategory::CostCap => "cost-cap",
            OutOfModelCategory::Internal => "internal",
        }
    }
}

/// An out-of-model backend/boundary failure: never a status and never a receipt
/// (`spec/zksandbox.md` §3.3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutOfModelError {
    pub category: OutOfModelCategory,
    pub detail: String,
}

impl OutOfModelError {
    /// Explicit host failure log line for an out-of-model backend failure.
    pub fn failure_log(&self) -> String {
        format!(
            "out-of-model backend failure ({}): {}; no proof and no receipt produced",
            self.category.as_str(),
            self.detail
        )
    }

    /// Out-of-model failures never carry a runtime status.
    pub fn status(&self) -> Option<&'static str> {
        None
    }

    /// Out-of-model failures never produce a receipt.
    pub fn receipt(&self) -> Option<()> {
        None
    }
}

impl fmt::Display for OutOfModelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.failure_log())
    }
}

impl std::error::Error for OutOfModelError {}

/// Boundary failure returned by the four operations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BoundaryError {
    /// `IO-B8`: unsound/unsupported profile names or verifying key.
    IoB8(IoB8Reject),
    /// Underlying SDK/backend failure mapped outside the receipt/status model.
    OutOfModel(OutOfModelError),
}

impl BoundaryError {
    /// Rule ID for a boundary reject, when applicable (`IO-B8`).
    pub fn rule_id(&self) -> Option<&'static str> {
        match self {
            BoundaryError::IoB8(e) => Some(e.rule_id()),
            BoundaryError::OutOfModel(_) => None,
        }
    }

    pub fn is_out_of_model(&self) -> bool {
        matches!(self, BoundaryError::OutOfModel(_))
    }

    pub fn failure_log(&self) -> String {
        match self {
            BoundaryError::IoB8(e) => e.failure_log(),
            BoundaryError::OutOfModel(e) => e.failure_log(),
        }
    }

    /// Failure paths never carry a runtime status.
    pub fn status(&self) -> Option<&'static str> {
        None
    }

    /// Failure paths never produce a receipt.
    pub fn receipt(&self) -> Option<()> {
        None
    }
}

impl From<IoB8Reject> for BoundaryError {
    fn from(e: IoB8Reject) -> Self {
        BoundaryError::IoB8(e)
    }
}

impl From<OutOfModelError> for BoundaryError {
    fn from(e: OutOfModelError) -> Self {
        BoundaryError::OutOfModel(e)
    }
}

impl fmt::Display for BoundaryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BoundaryError::IoB8(e) => e.fmt(f),
            BoundaryError::OutOfModel(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for BoundaryError {}

fn map_sdk_error(e: SdkError) -> BoundaryError {
    let category = match &e {
        SdkError::Key(_) => OutOfModelCategory::Key,
        SdkError::Prover(_) => OutOfModelCategory::Prover,
        SdkError::Format(_) => OutOfModelCategory::Format,
        SdkError::Elf(_) => OutOfModelCategory::Elf,
        SdkError::Abi(_) => OutOfModelCategory::Abi,
        SdkError::Verification(_) => OutOfModelCategory::Verification,
        SdkError::ProgramMismatch => OutOfModelCategory::ProgramMismatch,
        SdkError::InvalidInput(_) => OutOfModelCategory::InvalidInput,
        SdkError::Resource(_) => OutOfModelCategory::Resource,
        SdkError::CostCap { .. } => OutOfModelCategory::CostCap,
        SdkError::Internal(_) => OutOfModelCategory::Internal,
    };
    BoundaryError::OutOfModel(OutOfModelError {
        category,
        detail: e.to_string(),
    })
}

/// A receipt whose manifest names a backend build this crate cannot run.
///
/// Kept separate from [`BoundaryError`] (and from generic VR rules) so callers
/// can report deployment skew distinctly.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnsupportedReceiptBackend {
    pub backend_id: String,
    pub backend_version: String,
    pub reason: String,
}

impl fmt::Display for UnsupportedReceiptBackend {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "unsupported receipt backend: {}", self.reason)
    }
}

impl std::error::Error for UnsupportedReceiptBackend {}

/// Check that an image manifest's backend identity is runnable by this build.
/// Unknown ids/versions return the distinct [`UnsupportedReceiptBackend`] error
/// rather than an out-of-model failure or a generic verification rejection.
pub fn check_receipt_backend(
    backend_id: &str,
    backend_version: &str,
) -> Result<(), UnsupportedReceiptBackend> {
    if backend_id == BACKEND_ID && backend_version == BACKEND_VERSION {
        Ok(())
    } else {
        Err(UnsupportedReceiptBackend {
            backend_id: backend_id.to_string(),
            backend_version: backend_version.to_string(),
            reason: format!(
                "backend {backend_id:?} version {backend_version:?} is not {BACKEND_ID:?} version {BACKEND_VERSION:?} (this build cannot run it)"
            ),
        })
    }
}

/// Result of [`execute`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Executed {
    pub output: Vec<u8>,
    pub exit_code: u64,
}

/// Result of [`prove`]: encoded `ZKSI` public instance + `ZKSP` proof blob.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proved {
    pub instance_blob: Vec<u8>,
    pub proof_blob: Vec<u8>,
    pub t: u64,
    pub exit_code: u64,
    pub output: Vec<u8>,
}

/// Statement extracted by [`verify`] from a valid seal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerifiedStatement {
    pub input: Vec<u8>,
    pub output: Vec<u8>,
    pub exit_code: u64,
}

fn decode_pinned_vk(vk_blob: &[u8]) -> Result<zks_sdk::VerifyingKey, BoundaryError> {
    let vk = zks_sdk::decode_vk(vk_blob).map_err(|e| map_sdk_error(SdkError::from(e)))?;
    check_vk_profile(&vk)?;
    Ok(vk)
}

/// Operation 1/4 — keygen: load `elf_bytes` under the non-security [`ImageAbi`]
/// shape and derive a verifying key with the pinned profile. Returns the
/// canonical `ZKSV` blob. No caller-supplied PCS/profile/hash parameters exist.
pub fn keygen(elf_bytes: &[u8], abi: ImageAbi) -> Result<Vec<u8>, BoundaryError> {
    let params = pinned_sdk_params(abi);
    let vk = zks_sdk::keygen_from_elf(elf_bytes, &params).map_err(map_sdk_error)?;
    check_vk_profile(&vk)?;
    Ok(zks_sdk::encode_vk(&vk))
}

/// Operation 2/4 — execute the pinned-profile key's program without proving.
pub fn execute(
    vk_blob: &[u8],
    elf_bytes: &[u8],
    input: &[u8],
) -> Result<Executed, BoundaryError> {
    let vk = decode_pinned_vk(vk_blob)?;
    let (output, exit_code) =
        zks_sdk::execute(&vk, elf_bytes, input).map_err(map_sdk_error)?;
    Ok(Executed { output, exit_code })
}

/// Operation 3/4 — execute and prove under the pinned profile, returning the
/// encoded public instance and proof blobs.
pub fn prove(
    vk_blob: &[u8],
    elf_bytes: &[u8],
    input: &[u8],
) -> Result<Proved, BoundaryError> {
    let vk = decode_pinned_vk(vk_blob)?;
    let (instance, proof_blob) =
        zks_sdk::prove(&vk, elf_bytes, input).map_err(map_sdk_error)?;
    Ok(Proved {
        instance_blob: zks_sdk::encode_instance(&instance),
        proof_blob,
        t: instance.t,
        exit_code: instance.exit_code,
        output: instance.output,
    })
}

/// Operation 3b — execute/trace, admit `(A,T)` against the host memory budget
/// before proving; refusal is out-of-model with no receipt/status.
pub fn prove_with_budget(
    vk_blob: &[u8],
    elf_bytes: &[u8],
    input: &[u8],
    max_memory_bytes: u64,
) -> Result<Proved, BoundaryError> {
    let vk = decode_pinned_vk(vk_blob)?;
    let (instance, proof_blob) =
        zks_sdk::prove_with_budget(&vk, elf_bytes, input, max_memory_bytes)
            .map_err(map_sdk_error)?;
    Ok(Proved {
        instance_blob: zks_sdk::encode_instance(&instance),
        proof_blob,
        t: instance.t,
        exit_code: instance.exit_code,
        output: instance.output,
    })
}

/// Operation 4/4 — verify a proof blob against a pinned-profile key and encoded
/// public instance, returning the verified statement for receipt checks.
pub fn verify(
    vk_blob: &[u8],
    instance_blob: &[u8],
    proof_blob: &[u8],
) -> Result<VerifiedStatement, BoundaryError> {
    let vk = decode_pinned_vk(vk_blob)?;
    let instance = zks_sdk::decode_instance(instance_blob).map_err(|e| map_sdk_error(SdkError::from(e)))?;
    zks_sdk::verify(&vk, &instance, proof_blob).map_err(map_sdk_error)?;
    Ok(VerifiedStatement {
        input: instance.input,
        output: instance.output,
        exit_code: instance.exit_code,
    })
}
