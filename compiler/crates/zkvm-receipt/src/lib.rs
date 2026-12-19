//! F-06 — receipt assembly and host-side verification rules.
//!
//! Law: `spec/zksandbox.md` §3.3 (receipt, claim tuple, status map), §3.4
//! (canonical encodings + hash domain separation), §3.5 (bound input-region
//! layout). The receipt is a canonical JSON object whose fields serialize in
//! creation order:
//! `v, image_id, artifact_hash, seal, input_hash, step_limit, run_memory_limit,
//!  max_cycles, output_hash, steps_used, status, outbound_requests`.
//!
//! The ten-field claim tuple attested by the seal is the canonical JSON object
//! `{image_id, artifact_hash, input_hash, step_limit, run_memory_limit,
//! max_cycles, output_hash, status, steps_used, outbound_requests}` where
//! `outbound_requests` is the lowercase-hex SHA-384 digest of
//! `canonical_json(outbound_requests)`. `v` is not part of the claim.

pub mod artifact;
pub mod canonical;
pub mod hash;
pub mod prover_budget;
pub mod region;

use std::fmt;

use zkvm_runtime::{Outcome, Runtime, Status};

pub use hash::{Digest, is_digest_hex};
pub use region::{InputRegion, RegionError};
pub use prover_budget::{gate_prover, FootprintModel, HostProverConfig, ProverAdmission, ProverGateError};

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
            VerifyError::MalformedReceipt(s) => write!(f, "malformed receipt: {s}"),
        }
    }
}

impl std::error::Error for VerifyError {}

// ---------------------------------------------------------------------------
// Claim tuple
// ---------------------------------------------------------------------------

/// The ten-field claim tuple committed by the runtime and attested by the seal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaimTuple {
    pub image_id: String,
    pub artifact_hash: String,
    pub input_hash: String,
    pub step_limit: u64,
    pub run_memory_limit: u64,
    pub max_cycles: u64,
    pub output_hash: String,
    pub status: Status,
    pub steps_used: u64,
    /// Lowercase-hex SHA-384(canonical_json(outbound_requests)).
    pub outbound_requests_digest: String,
}

impl ClaimTuple {
    /// Canonical JSON encoding used as the runtime's public output/claim.
    pub fn canonical_json(&self) -> Vec<u8> {
        let mut s = String::new();
        s.push_str("{\"image_id\":");
        canonical::push_json_string(&mut s, &self.image_id);
        s.push_str(",\"artifact_hash\":");
        canonical::push_json_string(&mut s, &self.artifact_hash);
        s.push_str(",\"input_hash\":");
        canonical::push_json_string(&mut s, &self.input_hash);
        s.push_str(&format!(",\"step_limit\":{}", self.step_limit));
        s.push_str(&format!(",\"run_memory_limit\":{}", self.run_memory_limit));
        s.push_str(&format!(",\"max_cycles\":{}", self.max_cycles));
        s.push_str(",\"output_hash\":");
        canonical::push_json_string(&mut s, &self.output_hash);
        s.push_str(",\"status\":");
        canonical::push_json_string(&mut s, self.status.name());
        s.push_str(&format!(",\"steps_used\":{}", self.steps_used));
        s.push_str(",\"outbound_requests\":");
        canonical::push_json_string(&mut s, &self.outbound_requests_digest);
        s.push('}');
        s.into_bytes()
    }

    pub fn from_receipt(receipt: &Receipt) -> Result<Self, ReceiptError> {
        let outbound = receipt.validate_outbound()?;
        let digest = hash::outbound_requests_digest(&outbound);
        Ok(ClaimTuple {
            image_id: receipt.image_id.clone(),
            artifact_hash: receipt.artifact_hash.clone(),
            input_hash: receipt.input_hash.clone(),
            step_limit: receipt.step_limit,
            run_memory_limit: receipt.run_memory_limit,
            max_cycles: receipt.max_cycles,
            output_hash: receipt.output_hash.clone(),
            status: receipt.status,
            steps_used: receipt.steps_used,
            outbound_requests_digest: hash::hex_encode(&digest),
        })
    }
}

// ---------------------------------------------------------------------------
// Receipt
// ---------------------------------------------------------------------------

pub const RECEIPT_VERSION: u64 = 1;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Receipt {
    pub v: u64,
    pub image_id: String,
    pub artifact_hash: String,
    pub seal: String,
    pub input_hash: String,
    pub step_limit: u64,
    pub run_memory_limit: u64,
    pub max_cycles: u64,
    pub output_hash: String,
    pub steps_used: u64,
    pub status: Status,
    /// Canonical JSON array bytes, in call order.
    pub outbound_requests: Vec<u8>,
}

const RECEIPT_KEYS: [&str; 12] = [
    "v",
    "image_id",
    "artifact_hash",
    "seal",
    "input_hash",
    "step_limit",
    "run_memory_limit",
    "max_cycles",
    "output_hash",
    "steps_used",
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
    /// bytes and the backend seal hex. `image_id` is always the manifest hash,
    /// never a verifying-key digest.
    pub fn from_runtime(
        rt: &Runtime,
        manifest_bytes: &[u8],
        seal_hex: &str,
    ) -> Result<Self, ReceiptError> {
        let Outcome { status, exit_code, steps_used, output, .. } = rt.finish();
        if status.exit_code() != exit_code {
            return Err(ReceiptError::OutcomeMismatch);
        }
        let mut outbound = Vec::new();
        outbound.push(b'[');
        for (i, item) in rt.outbound_requests().iter().enumerate() {
            if i > 0 {
                outbound.push(b',');
            }
            // Runtime stores each declaration as canonical JSON object bytes;
            // validate them so the assembled array is canonical.
            let parsed = canonical::parse_canonical(item)
                .map_err(|e| ReceiptError::Parse(ParseError::Outbound(e.to_string())))?;
            if parsed.as_object().is_none() {
                return Err(ReceiptError::Parse(ParseError::Outbound(
                    "outbound declaration is not an object".into(),
                )));
            }
            outbound.extend_from_slice(item);
        }
        outbound.push(b']');
        let receipt = Receipt {
            v: RECEIPT_VERSION,
            image_id: hash::hex_encode(&hash::image_id(manifest_bytes)),
            artifact_hash: hash::hex_encode(&hash::artifact_hash(rt.artifact())),
            seal: seal_hex.to_string(),
            input_hash: hash::hex_encode(&hash::input_hash(rt.input(), rt.seed())),
            step_limit: rt.step_limit(),
            run_memory_limit: rt.run_memory_limit(),
            max_cycles: rt.max_cycles(),
            output_hash: hash::hex_encode(&hash::output_hash(&output)),
            steps_used,
            status,
            outbound_requests: outbound,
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
        ] {
            if !is_digest_hex(value) {
                return Err(ReceiptError::InvalidField(name));
            }
        }
        if !is_lower_hex_even(&self.seal) {
            return Err(ReceiptError::InvalidField("seal"));
        }
        self.validate_outbound().map_err(ReceiptError::Parse)?;
        Ok(())
    }

    /// Validate that `outbound_requests` is a canonical JSON array of objects.
    pub fn validate_outbound(&self) -> Result<Vec<u8>, ParseError> {
        let json = canonical::parse_canonical(&self.outbound_requests)
            .map_err(|e| ParseError::Outbound(e.to_string()))?;
        let Some(items) = json.as_array() else {
            return Err(ParseError::Outbound("outbound_requests is not an array".into()));
        };
        for item in items {
            if item.as_object().is_none() {
                return Err(ParseError::Outbound(
                    "outbound_requests element is not an object".into(),
                ));
            }
        }
        Ok(canonical::to_canonical(&json))
    }

    pub fn claim_tuple(&self) -> Result<ClaimTuple, ReceiptError> {
        ClaimTuple::from_receipt(self)
    }

    pub fn to_canonical_json(&self) -> Result<Vec<u8>, ReceiptError> {
        let outbound = self.validate_outbound().map_err(ReceiptError::Parse)?;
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
        s.push_str(&format!(",\"step_limit\":{}", self.step_limit));
        s.push_str(&format!(",\"run_memory_limit\":{}", self.run_memory_limit));
        s.push_str(&format!(",\"max_cycles\":{}", self.max_cycles));
        s.push_str(",\"output_hash\":");
        canonical::push_json_string(&mut s, &self.output_hash);
        s.push_str(&format!(",\"steps_used\":{}", self.steps_used));
        s.push_str(",\"status\":");
        canonical::push_json_string(&mut s, self.status.name());
        s.push_str(",\"outbound_requests\":");
        // `outbound` is valid UTF-8 canonical JSON.
        s.push_str(std::str::from_utf8(&outbound).map_err(|_| {
            ReceiptError::Parse(ParseError::Outbound("outbound_requests is not UTF-8".into()))
        })?);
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
        let step_limit = field(5)
            .as_u64()
            .ok_or_else(|| schema("step_limit must be an unsigned integer"))?;
        let run_memory_limit = field(6)
            .as_u64()
            .ok_or_else(|| schema("run_memory_limit must be an unsigned integer"))?;
        let max_cycles = field(7)
            .as_u64()
            .ok_or_else(|| schema("max_cycles must be an unsigned integer"))?;
        let output_hash = field(8)
            .as_str()
            .filter(|s| is_digest_hex(s))
            .ok_or_else(|| schema("output_hash must be 96 lowercase hex"))?
            .to_string();
        let steps_used = field(9)
            .as_u64()
            .ok_or_else(|| schema("steps_used must be an unsigned integer"))?;
        let status_name = field(10)
            .as_str()
            .ok_or_else(|| schema("status must be a string"))?;
        let status = Status::ALL
            .iter()
            .copied()
            .find(|s| s.name() == status_name)
            .ok_or_else(|| schema("status is not one of the ten pinned values"))?;
        let Some(items) = field(11).as_array() else {
            return Err(ParseError::Outbound("outbound_requests is not an array".into()));
        };
        for item in items {
            if item.as_object().is_none() {
                return Err(ParseError::Outbound(
                    "outbound_requests element is not an object".into(),
                ));
            }
        }
        let outbound = canonical::to_canonical(field(11));
        Ok(Receipt {
            v,
            image_id,
            artifact_hash,
            seal,
            input_hash,
            step_limit,
            run_memory_limit,
            max_cycles,
            output_hash,
            steps_used,
            status,
            outbound_requests: outbound,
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

/// Verify a receipt under the §3.4 rules. The caller verifies the seal against
/// the trusted verifying key/manifest and supplies the resulting statement via
/// `statement` + `seal_valid` (F-05c backend boundary).
pub fn verify_receipt(
    receipt_bytes: &[u8],
    manifest_bytes: &[u8],
    artifact_bytes: &[u8],
    output_bytes: &[u8],
    bound_input_region: &[u8],
    statement: &SealStatement,
    seal_valid: bool,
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
    let expected_image = hash::hex_encode(&hash::image_id(manifest_bytes));
    if receipt.image_id != expected_image {
        return Err(VerifyError::UntrustedImage(format!(
            "receipt {} != manifest {}",
            receipt.image_id, expected_image
        )));
    }
    let region = InputRegion::parse(bound_input_region)
        .map_err(|e| VerifyError::MalformedReceipt(format!("bound input region: {e}")))?;
    if receipt.step_limit != region.step_limit
        || receipt.run_memory_limit != region.run_memory_limit
        || receipt.max_cycles != region.max_cycles
    {
        return Err(VerifyError::LimitsMismatch(
            "step_limit/run_memory_limit/max_cycles",
        ));
    }
    if artifact_bytes != region.artifact.as_slice() {
        return Err(VerifyError::ClaimMismatch(
            "supplied artifact bytes differ from the bound input region".into(),
        ));
    }
    let claim = receipt
        .claim_tuple()
        .map_err(|e| VerifyError::ClaimMismatch(e.to_string()))?;
    if receipt.artifact_hash != hash::hex_encode(&hash::artifact_hash(&region.artifact)) {
        return Err(VerifyError::ClaimMismatch("artifact_hash".into()));
    }
    if receipt.input_hash != hash::hex_encode(&hash::input_hash(&region.input, &region.seed)) {
        return Err(VerifyError::ClaimMismatch("input_hash".into()));
    }
    if receipt.output_hash != hash::hex_encode(&hash::output_hash(output_bytes)) {
        return Err(VerifyError::OutputHashMismatch);
    }
    if statement.input != bound_input_region {
        return Err(VerifyError::ClaimMismatch(
            "seal statement input differs from bound input region".into(),
        ));
    }
    let expected_claim = claim.canonical_json();
    if statement.output != expected_claim {
        return Err(VerifyError::ClaimMismatch(
            "seal statement output differs from canonical claim tuple".into(),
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
        let outcome_status = outcome_document_status(output_bytes);
        if outcome_status.as_deref() != Some(receipt.status.name()) {
            return Err(VerifyError::OutcomeStatusMismatch {
                receipt: receipt.status.name().to_string(),
                outcome: outcome_status,
            });
        }
    }
    Ok(receipt)
}
