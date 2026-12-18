//! F-08 verifier core + wasm ABI.
//!
//! Verifies a real Open Magnetar seal the public instance reconstructed from the
//! receipt claim tuple, the bound input region, and the receipt status, then
//! applies the `spec/zksandbox.md` §3.4 verify rules `VR-B1…VR-B8`.  This crate
//! depends only on the verifier/format crates (and `zkvm-receipt` checks) and
//! deliberately does not expose or call any prover operation.

use std::cell::RefCell;

use om_format::{PcsMode, PcsProfile, PublicInstance, VerifyingKey};
use om_transcript::Hasher;
use zkvm_receipt::canonical;
use zkvm_receipt::hash::{self, hex_decode, hex_encode};
use zkvm_receipt::{
    outcome_document_status, verify_receipt, InputRegion, ParseError, Receipt, SealStatement,
    VerifyError,
};

/// Result category returned through the wasm ABI.  Numeric values are stable:
/// 0 = accepted, 1..=8 = `VR-B1`..`VR-B8`, 9 = malformed/other, 10 = `IO-B8`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VerifyCode {
    Ok,
    VrB1,
    VrB2,
    VrB3,
    VrB4,
    VrB5,
    VrB6,
    VrB7,
    VrB8,
    Malformed,
    IoB8,
}

impl VerifyCode {
    pub const fn as_str(self) -> &'static str {
        match self {
            VerifyCode::Ok => "OK",
            VerifyCode::VrB1 => "VR-B1",
            VerifyCode::VrB2 => "VR-B2",
            VerifyCode::VrB3 => "VR-B3",
            VerifyCode::VrB4 => "VR-B4",
            VerifyCode::VrB5 => "VR-B5",
            VerifyCode::VrB6 => "VR-B6",
            VerifyCode::VrB7 => "VR-B7",
            VerifyCode::VrB8 => "VR-B8",
            VerifyCode::Malformed => "MALFORMED",
            VerifyCode::IoB8 => "IO-B8",
        }
    }

    pub const fn as_i32(self) -> i32 {
        match self {
            VerifyCode::Ok => 0,
            VerifyCode::VrB1 => 1,
            VerifyCode::VrB2 => 2,
            VerifyCode::VrB3 => 3,
            VerifyCode::VrB4 => 4,
            VerifyCode::VrB5 => 5,
            VerifyCode::VrB6 => 6,
            VerifyCode::VrB7 => 7,
            VerifyCode::VrB8 => 8,
            VerifyCode::Malformed => 9,
            VerifyCode::IoB8 => 10,
        }
    }

    pub const fn from_i32(v: i32) -> VerifyCode {
        match v {
            0 => VerifyCode::Ok,
            1 => VerifyCode::VrB1,
            2 => VerifyCode::VrB2,
            3 => VerifyCode::VrB3,
            4 => VerifyCode::VrB4,
            5 => VerifyCode::VrB5,
            6 => VerifyCode::VrB6,
            7 => VerifyCode::VrB7,
            8 => VerifyCode::VrB8,
            10 => VerifyCode::IoB8,
            _ => VerifyCode::Malformed,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerifyFailure {
    pub code: VerifyCode,
    pub message: String,
}

impl VerifyFailure {
    fn new(code: VerifyCode, message: impl Into<String>) -> Self {
        VerifyFailure {
            code,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for VerifyFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code.as_str(), self.message)
    }
}

impl std::error::Error for VerifyFailure {}

fn parse_failure(e: ParseError) -> VerifyFailure {
    match e {
        ParseError::Outbound(s) => VerifyFailure::new(VerifyCode::VrB5, s),
        ParseError::Schema(s) => {
            if s.contains("status is not one of") {
                VerifyFailure::new(VerifyCode::VrB7, s)
            } else {
                VerifyFailure::new(VerifyCode::VrB2, s)
            }
        }
        ParseError::Canon(e) => VerifyFailure::new(VerifyCode::VrB2, e.to_string()),
    }
}

fn verify_error_failure(e: VerifyError) -> VerifyFailure {
    let code = match e.rule() {
        "VR-B1" => VerifyCode::VrB1,
        "VR-B2" => VerifyCode::VrB2,
        "VR-B3" => VerifyCode::VrB3,
        "VR-B4" => VerifyCode::VrB4,
        "VR-B5" => VerifyCode::VrB5,
        "VR-B6" => VerifyCode::VrB6,
        "VR-B7" => VerifyCode::VrB7,
        "VR-B8" => VerifyCode::VrB8,
        _ => VerifyCode::Malformed,
    };
    VerifyFailure::new(code, e.to_string())
}

fn extract_vk(manifest: &[u8]) -> Result<VerifyingKey, VerifyFailure> {
    let json = canonical::parse_canonical(manifest)
        .map_err(|e| VerifyFailure::new(VerifyCode::Malformed, format!("manifest: {e}")))?;
    let backend = json
        .get("backend")
        .ok_or_else(|| VerifyFailure::new(VerifyCode::Malformed, "manifest missing backend"))?;
    let vk_hex = backend
        .get("verifying_key")
        .and_then(|v| v.as_str())
        .ok_or_else(|| {
            VerifyFailure::new(VerifyCode::Malformed, "manifest missing verifying_key")
        })?;
    let vk_blob = hex_decode(vk_hex).ok_or_else(|| {
        VerifyFailure::new(
            VerifyCode::Malformed,
            "manifest verifying_key is not lowercase hex",
        )
    })?;
    let vk = om_format::decode_vk(&vk_blob)
        .map_err(|e| VerifyFailure::new(VerifyCode::Malformed, format!("verifying key: {e}")))?;
    // Pinned profile check (F-05c): unsound keys are not accepted by the verifier.
    if vk.pcs != PcsMode::Ligerito
        || vk.pcs_profile != PcsProfile::Provable120
        || vk.abi.hash_profile != Hasher::Sha384
        || vk.pcs_r != 2
        || vk.pcs_t != 0
    {
        return Err(VerifyFailure::new(
            VerifyCode::IoB8,
            "image verifying key is outside the pinned ligerito/provable-120/sha384 profile",
        ));
    }
    Ok(vk)
}

fn proof_t_from_seal(receipt: &Receipt) -> Result<(Vec<u8>, u64), VerifyFailure> {
    let proof = hex_decode(&receipt.seal)
        .ok_or_else(|| VerifyFailure::new(VerifyCode::VrB1, "seal is not lowercase hex"))?;
    if proof.len() < 92 || &proof[..4] != b"OMPF" || proof[4] != 1 {
        return Err(VerifyFailure::new(
            VerifyCode::VrB1,
            "seal is not a canonical OMPF proof blob",
        ));
    }
    let log_t = proof[5];
    if !(6..=40).contains(&log_t) {
        return Err(VerifyFailure::new(
            VerifyCode::VrB1,
            "seal T is outside the backend range",
        ));
    }
    Ok((proof, 1u64 << log_t))
}

/// Verify a receipt/seal with the trusted image manifest, artifact bytes,
/// supplied program output bytes, and the bound input region.
///
/// The public instance is reconstructed from the receipt claim tuple, the bound
/// input region, and the receipt status exit code. The proof is verified by the
/// strict Open Magnetar verifier (`om_verifier::verify_bytes_strict`).
pub fn verify_seal(
    manifest: &[u8],
    receipt_bytes: &[u8],
    artifact_bytes: &[u8],
    output_bytes: &[u8],
    bound_input_region: &[u8],
) -> Result<Receipt, VerifyFailure> {
    // Parse receipt and enforce canonical schema (VR-B5 outbound, unknown
    // status -> VR-B7, other schema/claim corruption -> VR-B2).
    let receipt = Receipt::parse_canonical(receipt_bytes).map_err(parse_failure)?;

    // VR-B4: unsupported receipt format version.
    if receipt.v != zkvm_receipt::RECEIPT_VERSION {
        return Err(VerifyFailure::new(
            VerifyCode::VrB4,
            format!("unsupported receipt v={}", receipt.v),
        ));
    }

    // Trusted manifest key + VR-B3 image_id check.
    let expected_image = hex_encode(&hash::image_id(manifest));
    if receipt.image_id != expected_image {
        return Err(VerifyFailure::new(
            VerifyCode::VrB3,
            format!(
                "receipt image_id {} != trusted manifest {}",
                receipt.image_id, expected_image
            ),
        ));
    }
    let vk = extract_vk(manifest)?;

    // Bound region checks (VR-B8 limits, VR-B2 artifact commitment, hash checks).
    let region = InputRegion::parse(bound_input_region).map_err(|e| {
        VerifyFailure::new(
            VerifyCode::VrB8,
            format!("malformed bound input region: {e}"),
        )
    })?;
    if receipt.step_limit != region.step_limit
        || receipt.run_memory_limit != region.run_memory_limit
        || receipt.max_cycles != region.max_cycles
    {
        return Err(VerifyFailure::new(
            VerifyCode::VrB8,
            "step_limit/run_memory_limit/max_cycles disagrees with the bound input region",
        ));
    }
    if artifact_bytes != region.artifact.as_slice() {
        return Err(VerifyFailure::new(
            VerifyCode::VrB2,
            "supplied artifact bytes differ from the bound input region",
        ));
    }
    if receipt.artifact_hash != hex_encode(&hash::artifact_hash(&region.artifact)) {
        return Err(VerifyFailure::new(
            VerifyCode::VrB2,
            "receipt artifact_hash mismatch",
        ));
    }
    if receipt.input_hash != hex_encode(&hash::input_hash(&region.input, &region.seed)) {
        return Err(VerifyFailure::new(
            VerifyCode::VrB2,
            "receipt input_hash mismatch",
        ));
    }
    // VR-B6 output bytes commitment.
    if receipt.output_hash != hex_encode(&hash::output_hash(output_bytes)) {
        return Err(VerifyFailure::new(
            VerifyCode::VrB6,
            "supplied output bytes do not hash to output_hash",
        ));
    }
    // VR-B7 outcome document status agreement for non-OK receipts.
    let status_name = receipt.status.name();
    if status_name != "OK" && outcome_document_status(output_bytes).as_deref() != Some(status_name)
    {
        return Err(VerifyFailure::new(
            VerifyCode::VrB7,
            format!(
                "outcome document status disagrees with receipt status {}",
                receipt.status.name()
            ),
        ));
    }

    // Reconstruct the canonical claim tuple and seal statement.
    let claim = receipt
        .claim_tuple()
        .map_err(|e| VerifyFailure::new(VerifyCode::VrB2, e.to_string()))?;
    let expected_claim = claim.canonical_json();
    let (proof_blob, t) = proof_t_from_seal(&receipt)?;
    let instance = PublicInstance {
        t,
        input: bound_input_region.to_vec(),
        output: expected_claim.clone(),
        exit_code: receipt.status.exit_code(),
    };
    // VR-B1: strict seal verification against the trusted image key.
    om_verifier::verify_bytes_strict(&vk, &instance, &proof_blob).map_err(|e| {
        VerifyFailure::new(VerifyCode::VrB1, format!("seal does not validate: {e}"))
    })?;

    // Defense-in-depth: run the shared receipt rules with the verified seal
    // statement (should agree with every precheck above).
    let statement = SealStatement {
        input: bound_input_region.to_vec(),
        output: expected_claim,
        exit_code: receipt.status.exit_code(),
    };
    verify_receipt(
        receipt_bytes,
        manifest,
        artifact_bytes,
        output_bytes,
        bound_input_region,
        &statement,
        true,
    )
    .map_err(verify_error_failure)
}

// ---------------------------------------------------------------------------
// wasm ABI (plain C exports; no wasm-bindgen/prover symbols)
// ---------------------------------------------------------------------------

thread_local! {
    static LAST_RESULT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

fn store_result(code: VerifyCode, msg: &str) {
    let text = format!("{}\0{}", code.as_str(), msg);
    LAST_RESULT.with(|c| {
        *c.borrow_mut() = text.into_bytes();
    });
}

fn run_verify(
    manifest: &[u8],
    receipt: &[u8],
    artifact: &[u8],
    output: &[u8],
    region: &[u8],
) -> i32 {
    let result =
        std::panic::catch_unwind(|| verify_seal(manifest, receipt, artifact, output, region));
    match result {
        Ok(Ok(_)) => {
            store_result(VerifyCode::Ok, "seal verified");
            0
        }
        Ok(Err(f)) => {
            store_result(f.code, &f.message);
            f.code.as_i32()
        }
        Err(_) => {
            store_result(VerifyCode::Malformed, "verifier panic on malformed input");
            VerifyCode::Malformed.as_i32()
        }
    }
}

#[cfg(target_arch = "wasm32")]
mod wasm_abi {
    use super::*;

    #[no_mangle]
    pub extern "C" fn zks_alloc(len: usize) -> *mut u8 {
        if len == 0 {
            return core::ptr::NonNull::<u8>::dangling().as_ptr();
        }
        let mut v = Vec::<u8>::with_capacity(len);
        let ptr = v.as_mut_ptr();
        core::mem::forget(v);
        ptr
    }

    #[no_mangle]
    pub extern "C" fn zks_free(ptr: *mut u8, len: usize) {
        if len == 0 || ptr.is_null() {
            return;
        }
        unsafe {
            let _ = Vec::from_raw_parts(ptr, 0, len);
        }
    }

    #[no_mangle]
    pub extern "C" fn zks_verify(
        manifest_ptr: *const u8,
        manifest_len: usize,
        receipt_ptr: *const u8,
        receipt_len: usize,
        artifact_ptr: *const u8,
        artifact_len: usize,
        output_ptr: *const u8,
        output_len: usize,
        region_ptr: *const u8,
        region_len: usize,
    ) -> i32 {
        let slice = |ptr: *const u8, len: usize| -> &'static [u8] {
            if len == 0 {
                &[]
            } else {
                unsafe { core::slice::from_raw_parts(ptr, len) }
            }
        };
        let manifest = slice(manifest_ptr, manifest_len);
        let receipt = slice(receipt_ptr, receipt_len);
        let artifact = slice(artifact_ptr, artifact_len);
        let output = slice(output_ptr, output_len);
        let region = slice(region_ptr, region_len);
        run_verify(manifest, receipt, artifact, output, region)
    }

    #[no_mangle]
    pub extern "C" fn zks_result_ptr() -> *const u8 {
        LAST_RESULT.with(|c| {
            let b = c.borrow();
            if b.is_empty() {
                core::ptr::null()
            } else {
                b.as_ptr()
            }
        })
    }

    #[no_mangle]
    pub extern "C" fn zks_result_len() -> usize {
        LAST_RESULT.with(|c| c.borrow().len())
    }
}

/// Host-side helper used by Rust unit tests (same logic as wasm export).
pub fn verify_seal_code(
    manifest: &[u8],
    receipt: &[u8],
    artifact: &[u8],
    output: &[u8],
    region: &[u8],
) -> (VerifyCode, String) {
    let code = run_verify(manifest, receipt, artifact, output, region);
    let text = LAST_RESULT.with(|c| String::from_utf8_lossy(&c.borrow()).into_owned());
    let mut parts = text.splitn(2, '\0');
    let _code_str = parts.next().unwrap_or("");
    let msg = parts.next().unwrap_or("").to_string();
    (VerifyCode::from_i32(code), msg)
}
