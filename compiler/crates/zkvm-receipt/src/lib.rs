//! F-06 — receipt assembly and host-side verification rules.
//!
//! Law: `spec/zksandbox.md` §3.3 (receipt, claim tuple, status map), §3.4
//! (canonical encodings + hash domain separation), §3.5 (bound input-region
//! layout). The receipt is a canonical JSON object whose fields serialize in
//! creation order:
//! `v, image_id, artifact_hash, seal, input_hash, run_memory_limit,
//!  output_hash, status, outbound_requests`.
//!
//! The guest's backend public output is the §3.3.1 minimal binary attested
//! envelope `u64be(outbound_len) || outbound_bytes || result_bytes`. All receipt commitments/hashes are derived natively by the
//! host/verifier from the attested bytes, supplied bytes, manifest and region.

#![allow(clippy::manual_is_multiple_of)] // Keep source byte-stable: the verifier wasm build pins this crate's output.

pub mod artifact;
pub mod canonical;
pub mod hash;
pub mod prover_budget;
pub mod region;

use std::fmt;

use zkvm_runtime::{Outcome, Runtime, Status};

pub use hash::{Digest, is_digest_hex};
pub use region::{InputRegion, RegionError};
pub use prover_budget::{
    gate_prover, recommended_ram_bytes, FootprintModel, HostProverConfig, ProverAdmission,
    ProverGateError, RamBudgetPartition, RandomAccessMode,
};

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseError {
    Canon(canonical::CanonError),
    Schema(String),
    /// VR-B5: `outbound_requests` is not a canonical JSON array of objects.
    Outbound(String),
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ParseError::Canon(e) => write!(f, "non-canonical receipt JSON: {e}"),
            ParseError::Schema(s) => write!(f, "receipt schema: {s}"),
            ParseError::Outbound(s) => write!(f, "VR-B5: malformed outbound_requests: {s}"),
        }
    }
}

impl std::error::Error for ParseError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReceiptError {
    Parse(ParseError),
    InvalidField(&'static str),
    OutcomeMismatch,
}

impl From<ParseError> for ReceiptError {
    fn from(e: ParseError) -> Self {
        ReceiptError::Parse(e)
    }
}

impl fmt::Display for ReceiptError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ReceiptError::Parse(e) => e.fmt(f),
            ReceiptError::InvalidField(s) => write!(f, "invalid receipt field {s}"),
            ReceiptError::OutcomeMismatch => {
                f.write_str("runtime outcome status and exit_code disagree")
            }
        }
    }
}

impl std::error::Error for ReceiptError {}

/// Verify-stage rejects (`spec/zksandbox.md` §3.4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VerifyError {
    /// VR-B1
    SealInvalid,
    /// VR-B2
    ClaimMismatch(String),
    /// VR-B3
    UntrustedImage(String),
    /// VR-B4
    UnsupportedVersion(u64),
    /// VR-B5
    MalformedOutbound(String),
    /// VR-B6
    OutputHashMismatch,
    /// VR-B7
    ExitCodeOutOfImage(u64),
    /// VR-B7
    OutcomeStatusMismatch { receipt: String, outcome: Option<String> },
    /// VR-B8
    LimitsMismatch(&'static str),
    /// VR-B9
    MalformedAttested(String),
    /// Optional verifier policy cap: padded T exceeds the host's policy ceiling.
    TraceTooLarge { t: u64, max_t: u64 },
    MalformedReceipt(String),
}

impl VerifyError {
    pub fn rule(&self) -> &'static str {
        match self {
            VerifyError::SealInvalid => "VR-B1",
            VerifyError::ClaimMismatch(_) => "VR-B2",
            VerifyError::UntrustedImage(_) => "VR-B3",
            VerifyError::UnsupportedVersion(_) => "VR-B4",
            VerifyError::MalformedOutbound(_) => "VR-B5",
            VerifyError::OutputHashMismatch => "VR-B6",
            VerifyError::ExitCodeOutOfImage(_) | VerifyError::OutcomeStatusMismatch { .. } => {
                "VR-B7"
            }
            VerifyError::LimitsMismatch(_) => "VR-B8",
            VerifyError::MalformedAttested(_) => "VR-B9",
            VerifyError::TraceTooLarge { .. } => "POLICY-T",
            VerifyError::MalformedReceipt(_) => "CLI-MALFORMED",
        }
    }
}

impl fmt::Display for VerifyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            VerifyError::SealInvalid => write!(f, "VR-B1: seal does not validate"),
            VerifyError::ClaimMismatch(s) => write!(f, "VR-B2: seal claim disagrees: {s}"),
            VerifyError::UntrustedImage(s) => write!(f, "VR-B3: untrusted image_id: {s}"),
            VerifyError::UnsupportedVersion(v) => write!(f, "VR-B4: unsupported receipt v={v}"),
            VerifyError::MalformedOutbound(s) => {
                write!(f, "VR-B5: malformed canonical JSON in outbound_requests: {s}")
            }
            VerifyError::OutputHashMismatch => {
                write!(f, "VR-B6: supplied output bytes do not hash to output_hash")
            }
            VerifyError::ExitCodeOutOfImage(c) => {
                write!(f, "VR-B7: exit_code {c} outside the status image")
            }
            VerifyError::OutcomeStatusMismatch { receipt, outcome } => write!(
                f,
                "VR-B7: outcome status {:?} disagrees with receipt status {receipt:?}",
                outcome.as_deref().unwrap_or("<malformed>")
            ),
            VerifyError::LimitsMismatch(s) => {
                write!(f, "VR-B8: {s} disagrees with the bound input region")
            }
            VerifyError::MalformedAttested(s) => {
                write!(f, "VR-B9: malformed attested output: {s}")
            }
            VerifyError::TraceTooLarge { t, max_t } => write!(
                f,
                "POLICY-T: padded T={t} exceeds verifier policy_max_T={max_t}"
            ),
            VerifyError::MalformedReceipt(s) => write!(f, "malformed receipt: {s}"),
        }
    }
}

impl std::error::Error for VerifyError {}

// ---------------------------------------------------------------------------
// Minimal attested output (§3.3.1)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AttestedError {
    TruncatedHeader,
    LengthOverrun,
}

impl fmt::Display for AttestedError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AttestedError::TruncatedHeader => f.write_str("attested output truncated header"),
            AttestedError::LengthOverrun => f.write_str("attested outbound length overrun"),
        }
    }
}
impl std::error::Error for AttestedError {}

/// Parsed §3.3.1 minimal attested output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttestedOutput {
    pub outbound_bytes: Vec<u8>,
    pub result_bytes: Vec<u8>,
}

/// Split `u64be(outbound_len) || outbound_bytes || result_bytes`.
/// Header/length errors are VR-B9; canonical-JSON validation of the outbound
/// slice is separate (VR-B5).
pub fn parse_attested_output(bytes: &[u8]) -> Result<AttestedOutput, AttestedError> {
    if bytes.len() < 8 {
        return Err(AttestedError::TruncatedHeader);
    }
    let outbound_len_u64 = u64::from_be_bytes(bytes[0..8].try_into().unwrap());
    let outbound_len = usize::try_from(outbound_len_u64).map_err(|_| AttestedError::LengthOverrun)?;
    let end = 8usize
        .checked_add(outbound_len)
        .filter(|e| *e <= bytes.len())
        .ok_or(AttestedError::LengthOverrun)?;
    Ok(AttestedOutput {
        outbound_bytes: bytes[8..end].to_vec(),
        result_bytes: bytes[end..].to_vec(),
    })
}

pub fn encode_attested_output(outbound_bytes: &[u8], result_bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(8 + outbound_bytes.len() + result_bytes.len());
    out.extend_from_slice(&(outbound_bytes.len() as u64).to_be_bytes());
    out.extend_from_slice(outbound_bytes);
    out.extend_from_slice(result_bytes);
    out
}

/// Validate canonical JSON array-of-objects bytes for `outbound_bytes` (VR-B5).
pub fn validate_outbound_bytes(bytes: &[u8]) -> Result<(), ParseError> {
    let json = canonical::parse_canonical(bytes)
        .map_err(|e| ParseError::Outbound(e.to_string()))?;
    let Some(items) = json.as_array() else {
        return Err(ParseError::Outbound("outbound_bytes is not an array".into()));
    };
    for item in items {
        if item.as_object().is_none() {
            return Err(ParseError::Outbound(
                "outbound_bytes element is not an object".into(),
            ));
        }
    }
    Ok(())
}

/// Native check of a supplied attested output against receipt-derived fields:
/// header/overrun (VR-B9), canonical outbound bytes (VR-B5), output_hash (VR-B6),
/// outbound digest (VR-B2). Returns the parsed slices.
pub fn check_attested_fields(
    receipt: &Receipt,
    attested_output: &[u8],
) -> Result<AttestedOutput, VerifyError> {
    let attested = parse_attested_output(attested_output)
        .map_err(|e| VerifyError::MalformedAttested(e.to_string()))?;
    validate_outbound_bytes(&attested.outbound_bytes).map_err(|e| match e {
        ParseError::Outbound(s) => VerifyError::MalformedOutbound(s),
        other => VerifyError::MalformedOutbound(other.to_string()),
    })?;
    if receipt.output_hash != hash::hex_encode(&hash::output_hash(&attested.result_bytes)) {
        return Err(VerifyError::OutputHashMismatch);
    }
    let digest = hash::hex_encode(&hash::outbound_requests_digest(&attested.outbound_bytes));
    if receipt.outbound_requests != digest {
        return Err(VerifyError::ClaimMismatch("outbound_requests".into()));
    }
    Ok(attested)
}

// ---------------------------------------------------------------------------
// Receipt
// ---------------------------------------------------------------------------

pub const RECEIPT_VERSION: u64 = 2;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Receipt {
    pub v: u64,
    pub image_id: String,
    pub artifact_hash: String,
    pub seal: String,
    pub input_hash: String,
    pub run_memory_limit: u64,
    pub output_hash: String,
    pub status: Status,
    /// Lowercase-hex SHA-384(outbound_bytes) (no domain label).
    pub outbound_requests: String,
}

const RECEIPT_KEYS: [&str; 9] = [
    "v",
    "image_id",
    "artifact_hash",
    "seal",
    "input_hash",
    "run_memory_limit",
    "output_hash",
    "status",
    "outbound_requests",
];

fn is_lower_hex_even(s: &str) -> bool {
    !s.is_empty()
        && s.len() % 2 == 0
        && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

impl Receipt {
    /// Assemble a receipt from a completed runtime run plus the trusted manifest
    /// bytes, supplied artifact bytes and the backend seal hex. All fields are
    /// derived natively from the runtime outcome / attested output, never from a
    /// guest claim tuple.
    pub fn from_runtime(
        rt: &Runtime,
        manifest_bytes: &[u8],
        artifact_bytes: &[u8],
        seal_hex: &str,
    ) -> Result<Self, ReceiptError> {
        let Outcome { status, exit_code, .. } = rt.finish();
        if status.exit_code() != exit_code {
            return Err(ReceiptError::OutcomeMismatch);
        }
        let attested = rt.attested_output();
        Self::from_attested(
            manifest_bytes,
            artifact_bytes,
            rt.input(),
            rt.seed(),
            rt.run_memory_limit(),
            exit_code,
            &attested,
            seal_hex,
        )
    }

    /// Native receipt derivation from the §3.3.1 attested output envelope and
    /// supplied run bytes/limits. `v` is 2 (F-27 format: no step/cycle fields);
    /// the entire attestation scheme is the minimal attested output.
    #[allow(clippy::too_many_arguments)]
    pub fn from_attested(
        manifest_bytes: &[u8],
        artifact_bytes: &[u8],
        input_bytes: &[u8],
        seed: &[u8; 32],
        run_memory_limit: u64,
        exit_code: u64,
        attested_output: &[u8],
        seal_hex: &str,
    ) -> Result<Self, ReceiptError> {
        let attested = parse_attested_output(attested_output)
            .map_err(|e| ReceiptError::Parse(ParseError::Schema(e.to_string())))?;
        validate_outbound_bytes(&attested.outbound_bytes)?;
        let status = Status::from_exit_code(exit_code)
            .ok_or(ReceiptError::InvalidField("exit_code"))?;
        let receipt = Receipt {
            v: RECEIPT_VERSION,
            image_id: hash::hex_encode(&hash::image_id(manifest_bytes)),
            artifact_hash: hash::hex_encode(&hash::artifact_hash(artifact_bytes)),
            seal: seal_hex.to_string(),
            input_hash: hash::hex_encode(&hash::input_hash(input_bytes, seed)),
            run_memory_limit,
            output_hash: hash::hex_encode(&hash::output_hash(&attested.result_bytes)),
            status,
            outbound_requests: hash::hex_encode(&hash::outbound_requests_digest(
                &attested.outbound_bytes,
            )),
        };
        receipt.validate()?;
        Ok(receipt)
    }

    pub fn validate(&self) -> Result<(), ReceiptError> {
        for (name, value) in [
            ("image_id", &self.image_id),
            ("artifact_hash", &self.artifact_hash),
            ("input_hash", &self.input_hash),
            ("output_hash", &self.output_hash),
            ("outbound_requests", &self.outbound_requests),
        ] {
            if !is_digest_hex(value) {
                return Err(ReceiptError::InvalidField(name));
            }
        }
        if !is_lower_hex_even(&self.seal) {
            return Err(ReceiptError::InvalidField("seal"));
        }
        Ok(())
    }

    pub fn to_canonical_json(&self) -> Result<Vec<u8>, ReceiptError> {
        let mut s = String::new();
        s.push_str(&format!("{{\"v\":{}", self.v));
        s.push_str(",\"image_id\":");
        canonical::push_json_string(&mut s, &self.image_id);
        s.push_str(",\"artifact_hash\":");
        canonical::push_json_string(&mut s, &self.artifact_hash);
        s.push_str(",\"seal\":");
        canonical::push_json_string(&mut s, &self.seal);
        s.push_str(",\"input_hash\":");
        canonical::push_json_string(&mut s, &self.input_hash);
        s.push_str(&format!(",\"run_memory_limit\":{}", self.run_memory_limit));
        s.push_str(",\"output_hash\":");
        canonical::push_json_string(&mut s, &self.output_hash);
        s.push_str(",\"status\":");
        canonical::push_json_string(&mut s, self.status.name());
        s.push_str(",\"outbound_requests\":");
        canonical::push_json_string(&mut s, &self.outbound_requests);
        s.push('}');
        Ok(s.into_bytes())
    }

    /// Strict canonical parser: exact key set/order, types, lowercase hex.
    pub fn parse_canonical(bytes: &[u8]) -> Result<Self, ParseError> {
        let json = canonical::parse_canonical(bytes).map_err(ParseError::Canon)?;
        let Some(fields) = json.as_object() else {
            return Err(ParseError::Schema("receipt is not an object".into()));
        };
        if fields.len() != RECEIPT_KEYS.len() {
            return Err(ParseError::Schema(format!(
                "expected {} fields, got {}",
                RECEIPT_KEYS.len(),
                fields.len()
            )));
        }
        for (i, key) in RECEIPT_KEYS.iter().enumerate() {
            if fields[i].0 != *key {
                return Err(ParseError::Schema(format!(
                    "field {i} is {:?}, expected {key:?}",
                    fields[i].0
                )));
            }
        }
        let field = |i: usize| &fields[i].1;
        let schema = |msg: &str| ParseError::Schema(msg.to_string());

        let v = field(0).as_u64().ok_or_else(|| schema("v must be an unsigned integer"))?;
        let image_id = field(1)
            .as_str()
            .filter(|s| is_digest_hex(s))
            .ok_or_else(|| schema("image_id must be 96 lowercase hex"))?
            .to_string();
        let artifact_hash = field(2)
            .as_str()
            .filter(|s| is_digest_hex(s))
            .ok_or_else(|| schema("artifact_hash must be 96 lowercase hex"))?
            .to_string();
        let seal = field(3)
            .as_str()
            .filter(|s| is_lower_hex_even(s))
            .ok_or_else(|| schema("seal must be lowercase hex"))?
            .to_string();
        let input_hash = field(4)
            .as_str()
            .filter(|s| is_digest_hex(s))
            .ok_or_else(|| schema("input_hash must be 96 lowercase hex"))?
            .to_string();
        let run_memory_limit = field(5)
            .as_u64()
            .ok_or_else(|| schema("run_memory_limit must be an unsigned integer"))?;
        let output_hash = field(6)
            .as_str()
            .filter(|s| is_digest_hex(s))
            .ok_or_else(|| schema("output_hash must be 96 lowercase hex"))?
            .to_string();
        let status_name = field(7)
            .as_str()
            .ok_or_else(|| schema("status must be a string"))?;
        let status = Status::ALL
            .iter()
            .copied()
            .find(|s| s.name() == status_name)
            .ok_or_else(|| schema("status is not one of the nine pinned values"))?;
        let outbound_requests = field(8)
            .as_str()
            .filter(|s| is_digest_hex(s))
            .ok_or_else(|| ParseError::Outbound(
                "outbound_requests must be 96 lowercase hex digits".into(),
            ))?
            .to_string();
        Ok(Receipt {
            v,
            image_id,
            artifact_hash,
            seal,
            input_hash,
            run_memory_limit,
            output_hash,
            status,
            outbound_requests,
        })
    }
}

// ---------------------------------------------------------------------------
// Verification (VR-B1 … VR-B8)
// ---------------------------------------------------------------------------

/// The statement extracted by the backend boundary after verifying the seal.
/// `output` is the bound public output (the canonical claim tuple bytes) and
/// `exit_code` is the backend's `a0` at halt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SealStatement {
    /// Padded trace length T authenticated by the proof (`log_t`).
    pub t: u64,
    pub input: Vec<u8>,
    pub output: Vec<u8>,
    pub exit_code: u64,
}

/// Parse a non-`OK` outcome document and return its `status` field.
pub fn outcome_document_status(bytes: &[u8]) -> Option<String> {
    let json = canonical::parse_canonical(bytes).ok()?;
    let fields = json.as_object()?;
    if fields.len() != 2 || fields[0].0 != "status" || fields[1].0 != "error" {
        return None;
    }
    let status = fields[0].1.as_str()?.to_string();
    let err = fields[1].1.as_object()?;
    if err.len() != 2 || err[0].0 != "name" || err[1].0 != "message" {
        return None;
    }
    if err[0].1.as_str()? != "Error" || err[1].1.as_str().is_none() {
        return None;
    }
    Some(status)
}

/// Verify a receipt under the §3.3.1/§3.4 rules. The caller verifies the seal
/// against the trusted verifying key/manifest and supplies the resulting
/// statement via `statement` + `seal_valid` (F-05c backend boundary).
/// `attested_output` is the supplied minimal attested envelope; receipt fields
/// are checked natively against it and the bound bytes.
pub fn verify_receipt(
    receipt_bytes: &[u8],
    manifest_bytes: &[u8],
    artifact_bytes: &[u8],
    attested_output: &[u8],
    bound_input_region: &[u8],
    statement: &SealStatement,
    seal_valid: bool,
) -> Result<Receipt, VerifyError> {
    verify_receipt_with_policy(
        receipt_bytes,
        manifest_bytes,
        artifact_bytes,
        attested_output,
        bound_input_region,
        statement,
        seal_valid,
        None,
    )
}

/// [`verify_receipt`] with an optional verifier policy cap `T <= policy_max_T`
/// derived from the proof's authenticated `log_t` (`statement.t`). A
/// host-reported cost/steps field is never consulted.
#[allow(clippy::too_many_arguments)]
pub fn verify_receipt_with_policy(
    receipt_bytes: &[u8],
    manifest_bytes: &[u8],
    artifact_bytes: &[u8],
    attested_output: &[u8],
    bound_input_region: &[u8],
    statement: &SealStatement,
    seal_valid: bool,
    policy_max_t: Option<u64>,
) -> Result<Receipt, VerifyError> {
    let receipt = Receipt::parse_canonical(receipt_bytes).map_err(|e| match e {
        ParseError::Outbound(s) => VerifyError::MalformedOutbound(s),
        other => VerifyError::MalformedReceipt(other.to_string()),
    })?;
    if receipt.v != RECEIPT_VERSION {
        return Err(VerifyError::UnsupportedVersion(receipt.v));
    }
    if !seal_valid {
        return Err(VerifyError::SealInvalid);
    }
    if let Some(max_t) = policy_max_t {
        if statement.t > max_t {
            return Err(VerifyError::TraceTooLarge { t: statement.t, max_t });
        }
    }
    let expected_image = hash::hex_encode(&hash::image_id(manifest_bytes));
    if receipt.image_id != expected_image {
        return Err(VerifyError::UntrustedImage(format!(
            "receipt {} != manifest {}",
            receipt.image_id, expected_image
        )));
    }
    let region = InputRegion::parse(bound_input_region)
        .map_err(|e| VerifyError::MalformedReceipt(format!("bound input region: {e}")))?;
    if receipt.run_memory_limit != region.run_memory_limit {
        return Err(VerifyError::LimitsMismatch("run_memory_limit"));
    }
    if artifact_bytes != region.artifact.as_slice() {
        return Err(VerifyError::ClaimMismatch(
            "supplied artifact bytes differ from the bound input region".into(),
        ));
    }
    if receipt.artifact_hash != hash::hex_encode(&hash::artifact_hash(&region.artifact)) {
        return Err(VerifyError::ClaimMismatch("artifact_hash".into()));
    }
    if receipt.input_hash != hash::hex_encode(&hash::input_hash(&region.input, &region.seed)) {
        return Err(VerifyError::ClaimMismatch("input_hash".into()));
    }
    let attested = check_attested_fields(&receipt, attested_output)?;
    if statement.input != bound_input_region {
        return Err(VerifyError::ClaimMismatch(
            "seal statement input differs from bound input region".into(),
        ));
    }
    if statement.output != attested_output {
        return Err(VerifyError::ClaimMismatch(
            "seal statement output differs from supplied attested output".into(),
        ));
    }
    let Some(exit_status) = Status::from_exit_code(statement.exit_code) else {
        return Err(VerifyError::ExitCodeOutOfImage(statement.exit_code));
    };
    if exit_status != receipt.status {
        return Err(VerifyError::ClaimMismatch(format!(
            "exit_code maps to {}, receipt status is {}",
            exit_status.name(),
            receipt.status.name()
        )));
    }
    if receipt.status != Status::Ok {
        let outcome_status = outcome_document_status(&attested.result_bytes);
        if outcome_status.as_deref() != Some(receipt.status.name()) {
            return Err(VerifyError::OutcomeStatusMismatch {
                receipt: receipt.status.name().to_string(),
                outcome: outcome_status,
            });
        }
    }
    Ok(receipt)
}

// F-48e.5 slice-1 (appended: no line shift in verifier tree)
pub use prover_budget::{check_logical_scratch_admission, logical_paged_scratch_breakdown, LogicalScratchBreakdown};
