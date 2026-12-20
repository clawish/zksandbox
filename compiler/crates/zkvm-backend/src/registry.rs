//! F-19b adapter seam: routes the existing zkvm-backend prove/verify paths
//! (and zkvm-receipt receipt rules) through `zkvm-registry` entry snapshots.
//! The registry core remains independent of `zks`/backend crates.

use zkvm_receipt::{
    verify_receipt_with_policy, ParseError, Receipt, SealStatement, VerifyError,
};
use zkvm_registry::dispatch::{
    ProveBackend, ProvePlan, ProvedOutput, ReceiptVerifier, VerifyReject,
};
use zkvm_registry::ImageEntry;

/// Adapter for a registry prove run: uses the dispatched entry's verifying key
/// (and limit/ABI binding), never a caller-supplied or global key.
pub fn prove_plan(plan: &ProvePlan) -> Result<ProvedOutput, String> {
    let region_bytes = plan
        .region
        .build()
        .map_err(|e| format!("bound region build failed: {e}"))?;
    let proved = crate::prove(
        plan.entry.verifying_key(),
        &plan.artifact.payload,
        &region_bytes,
    )
    .map_err(|e| e.to_string())?;
    Ok(ProvedOutput {
        t: proved.t,
        exit_code: proved.exit_code,
        output: proved.output,
        instance_blob: proved.instance_blob,
        proof_blob: proved.proof_blob,
    })
}

/// Fast execution variant through the same dispatched entry/key (used to
/// exercise prove-path pairing without paying proof time in tests).
pub fn execute_plan(plan: &ProvePlan) -> Result<crate::Executed, String> {
    let region_bytes = plan
        .region
        .build()
        .map_err(|e| format!("bound region build failed: {e}"))?;
    crate::execute(
        plan.entry.verifying_key(),
        &plan.artifact.payload,
        &region_bytes,
    )
    .map_err(|e| e.to_string())
}

/// `zkvm-backend` adapter for [`ProveBackend`].
#[derive(Clone, Copy, Debug, Default)]
pub struct BackendAdapter;

impl ProveBackend for BackendAdapter {
    fn prove(&self, plan: &ProvePlan) -> Result<ProvedOutput, String> {
        prove_plan(plan)
    }
}

fn parse_failure(e: ParseError) -> VerifyReject {
    match e {
        ParseError::Outbound(s) => VerifyReject::new("VR-B5", s),
        ParseError::Schema(s) if s.contains("status is not one of") => {
            VerifyReject::new("VR-B7", s)
        }
        ParseError::Schema(s) => VerifyReject::new("VR-B2", s),
        ParseError::Canon(e) => VerifyReject::new("VR-B2", e.to_string()),
    }
}

fn verify_error(e: VerifyError) -> VerifyReject {
    VerifyReject::new(e.rule(), e.to_string())
}

/// Verify a receipt using the dispatched entry's manifest bytes and verifying
/// key, then apply the shared zkvm-receipt rules. `attested_output` is the
/// supplied §3.3.1 minimal binary envelope.
pub fn verify_entry(
    entry: &ImageEntry,
    receipt_bytes: &[u8],
    artifact: &[u8],
    attested_output: &[u8],
    region: &[u8],
) -> Result<Receipt, VerifyReject> {
    verify_entry_with_policy(entry, receipt_bytes, artifact, attested_output, region, None)
}

/// [`verify_entry`] with an optional verifier policy cap `T <= policy_max_T`
/// applied to the proof-authenticated `log_t`; no host-reported cost field is
/// trusted.
pub fn verify_entry_with_policy(
    entry: &ImageEntry,
    receipt_bytes: &[u8],
    artifact: &[u8],
    attested_output: &[u8],
    region: &[u8],
    policy_max_t: Option<u64>,
) -> Result<Receipt, VerifyReject> {
    let receipt = Receipt::parse_canonical(receipt_bytes).map_err(parse_failure)?;
    if receipt.v != zkvm_receipt::RECEIPT_VERSION {
        return Err(VerifyReject::new(
            "VR-B4",
            format!("unsupported receipt v={}", receipt.v),
        ));
    }
    zkvm_receipt::check_attested_fields(&receipt, attested_output)
        .map_err(verify_error)?;
    let proof_blob = zkvm_receipt::hash::hex_decode(&receipt.seal)
        .ok_or_else(|| VerifyReject::new("VR-B1", "seal is not lowercase hex"))?;
    if proof_blob.len() < 92 || &proof_blob[..4] != b"OMPF" || proof_blob[4] != 1 {
        return Err(VerifyReject::new(
            "VR-B1",
            "seal is not a canonical OMPF proof blob",
        ));
    }
    let log_t = proof_blob[5];
    if !(7..=40).contains(&log_t) {
        return Err(VerifyReject::new("VR-B1", "seal T is outside the backend range"));
    }
    let t = 1u64 << log_t;
    let instance = zks_sdk::PublicInstance {
        t,
        input: region.to_vec(),
        output: attested_output.to_vec(),
        exit_code: receipt.status.exit_code(),
    };
    let instance_blob = zks_sdk::encode_instance(&instance);
    let verified = crate::verify(entry.verifying_key(), &instance_blob, &proof_blob).map_err(
        |e| match e {
            crate::BoundaryError::IoB8(io) => VerifyReject::new("IO-B8", io.to_string()),
            crate::BoundaryError::OutOfModel(o) => VerifyReject::new("VR-B1", o.to_string()),
        },
    )?;
    let statement = SealStatement {
        t,
        input: verified.input,
        output: verified.output,
        exit_code: verified.exit_code,
    };
    verify_receipt_with_policy(
        receipt_bytes,
        entry.manifest_bytes(),
        artifact,
        attested_output,
        region,
        &statement,
        true,
        policy_max_t,
    )
    .map_err(verify_error)
}

/// `zkvm-backend` adapter for [`ReceiptVerifier`].
#[derive(Clone, Copy, Debug, Default)]
pub struct BackendReceiptVerifier;

impl ReceiptVerifier for BackendReceiptVerifier {
    fn verify(
        &self,
        entry: &ImageEntry,
        receipt_bytes: &[u8],
        artifact: &[u8],
        output: &[u8],
        region: &[u8],
    ) -> Result<Receipt, VerifyReject> {
        verify_entry(entry, receipt_bytes, artifact, output, region)
    }
}
