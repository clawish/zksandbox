//! F-19b — per-run dispatch, hot add/remove snapshots and image-keyed caches.
//!
//! Dispatch never reads a global "current image": compile resolves the
//! requested `image_id`, prove resolves the artifact's `meta.image_id`, verify
//! resolves the receipt's `image_id`. Unknown images are explicit rejects; there
//! is no default fallback. A dispatch takes an `Arc<ImageEntry>` snapshot and
//! holds it for the whole run, so removing the image only affects new runs.

use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex};

use zkvm_receipt::artifact::Artifact;
use zkvm_receipt::region::InputRegion;
use zkvm_receipt::{ParseError, Receipt};

use crate::{io_b4, io_b7, ImageEntry, RegistryError};

/// Cache key for any shared host cache: always names both the image and backend
/// implementation so mutable state cannot leak across an image boundary.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CacheKey {
    pub image_id: String,
    pub backend_id: String,
    pub namespace: String,
}

/// Shared host cache keyed by `(image_id, backend_id, namespace)`.
#[derive(Default)]
pub struct HostCaches<T> {
    inner: Mutex<HashMap<CacheKey, T>>,
}

impl<T: Clone> HostCaches<T> {
    pub fn new() -> Self { Self { inner: Mutex::new(HashMap::new()) } }

    pub fn get(&self, entry: &ImageEntry, namespace: &str) -> Option<T> {
        let key = entry.cache_key(namespace);
        self.inner.lock().expect("cache lock poisoned").get(&key).cloned()
    }

    pub fn put(&self, entry: &ImageEntry, namespace: &str, value: T) -> Option<T> {
        let key = entry.cache_key(namespace);
        self.inner.lock().expect("cache lock poisoned").insert(key, value)
    }

    pub fn remove(&self, entry: &ImageEntry, namespace: &str) -> Option<T> {
        let key = entry.cache_key(namespace);
        self.inner.lock().expect("cache lock poisoned").remove(&key)
    }

    pub fn contains(&self, entry: &ImageEntry, namespace: &str) -> bool {
        let key = entry.cache_key(namespace);
        self.inner.lock().expect("cache lock poisoned").contains_key(&key)
    }

    pub fn len(&self) -> usize {
        self.inner.lock().expect("cache lock poisoned").len()
    }

    pub fn is_empty(&self) -> bool { self.len() == 0 }

    pub fn keys(&self) -> Vec<CacheKey> {
        let mut keys: Vec<CacheKey> = self.inner.lock().expect("cache lock poisoned").keys().cloned().collect();
        keys.sort();
        keys
    }
}

/// Dispatch error carrying an explicit boundary/verify/backend rule string.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DispatchError {
    pub rule: &'static str,
    pub detail: String,
}

impl DispatchError {
    pub fn new(rule: &'static str, detail: impl Into<String>) -> Self {
        DispatchError { rule, detail: detail.into() }
    }
    pub fn rule_id(&self) -> &'static str { self.rule }
}

impl From<RegistryError> for DispatchError {
    fn from(e: RegistryError) -> Self { DispatchError { rule: e.rule, detail: e.detail } }
}

impl fmt::Display for DispatchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.rule, self.detail)
    }
}

impl std::error::Error for DispatchError {}

/// Snapshot returned by the compile path for a requested `image_id`.
#[derive(Clone, Debug)]
pub struct CompileTarget {
    pub entry: Arc<ImageEntry>,
    pub script_limit: u64,
}

/// Snapshot held for an entire prove run. Holds the entry Arc so removing the
/// image from the active registry does not affect the in-flight run.
#[derive(Clone, Debug)]
pub struct ProvePlan {
    pub entry: Arc<ImageEntry>,
    pub artifact: Artifact,
    pub region: InputRegion,
}

/// Backend output returned through the prove adapter seam.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProvedOutput {
    pub t: u64,
    pub exit_code: u64,
    pub output: Vec<u8>,
    pub instance_blob: Vec<u8>,
    pub proof_blob: Vec<u8>,
}

/// Result of a prove dispatch, explicitly attributed to the image/backend used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProveDispatch {
    pub image_id: String,
    pub backend_id: String,
    pub proved: ProvedOutput,
}

/// Adapter seam for a backend implementation (independent of the registry).
pub trait ProveBackend: Send + Sync {
    fn prove(&self, plan: &ProvePlan) -> Result<ProvedOutput, String>;
}

/// Verify reject returned by a verifier binding (VR rule or IO-B8/malformed).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerifyReject {
    pub rule: &'static str,
    pub detail: String,
}

impl VerifyReject {
    pub fn new(rule: &'static str, detail: impl Into<String>) -> Self {
        VerifyReject { rule, detail: detail.into() }
    }
}

impl fmt::Display for VerifyReject {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.rule, self.detail)
    }
}

/// Adapter seam for a receipt verifier binding. Implementations receive the
/// already-resolved immutable entry and must verify against that entry only.
pub trait ReceiptVerifier: Send + Sync {
    fn verify(
        &self,
        entry: &ImageEntry,
        receipt_bytes: &[u8],
        artifact: &[u8],
        output: &[u8],
        region: &[u8],
    ) -> Result<Receipt, VerifyReject>;
}

fn parse_receipt_for_dispatch(receipt_bytes: &[u8]) -> Result<Receipt, DispatchError> {
    Receipt::parse_canonical(receipt_bytes).map_err(|e| match e {
        ParseError::Outbound(s) => DispatchError::new("VR-B5", s),
        ParseError::Schema(s) if s.contains("status is not one of") => DispatchError::new("VR-B7", s),
        ParseError::Schema(s) => DispatchError::new("VR-B2", s),
        ParseError::Canon(s) => DispatchError::new("VR-B2", s.to_string()),
    })
}

impl super::ImageRegistry {
    /// Compile dispatch: look up the requested image and enforce its script
    /// publish limit (`IO-B7` for unknown image or oversized script).
    pub fn resolve_compile(&self, image_id: &str, script_len: usize) -> Result<CompileTarget, DispatchError> {
        let entry = self.get(image_id).ok_or_else(|| {
            DispatchError::new("IO-B7", format!("compile requested unknown image_id {image_id}"))
        })?;
        let script_limit = entry.limits().max_script_bytes;
        if script_len as u64 > script_limit {
            return Err(DispatchError::new(
                "IO-B7",
                format!("script length {script_len} exceeds image max_script_bytes {script_limit}"),
            ));
        }
        Ok(CompileTarget { entry, script_limit })
    }

    /// Validate that an artifact template/compiled artifact belongs to the named
    /// image (`meta.image_id` must equal the requested image; `IO-B7`).
    pub fn check_artifact_for_image(
        &self,
        image_id: &str,
        artifact_bytes: &[u8],
    ) -> Result<(Arc<ImageEntry>, Artifact), RegistryError> {
        let entry = self.get(image_id).ok_or_else(|| {
            io_b7(format!("artifact pairing references unknown image_id {image_id}"))
        })?;
        let artifact = Artifact::parse(artifact_bytes)
            .map_err(|e| io_b7(format!("artifact template invalid: {e}")))?;
        if artifact.image_id != entry.image_id {
            return Err(io_b7(format!(
                "artifact meta.image_id {} does not match requested image_id {}",
                artifact.image_id, entry.image_id
            )));
        }
        Self::validate_artifact_profile(&entry, &artifact)?;
        Ok((entry, artifact))
    }

    fn validate_artifact_profile(entry: &ImageEntry, artifact: &Artifact) -> Result<(), RegistryError> {
        if artifact.backend != entry.backend_id {
            return Err(io_b4(format!(
                "artifact backend {:?} disagrees with image backend.id {:?}",
                artifact.backend, entry.backend_id
            )));
        }
        if artifact.language != entry.language.id {
            return Err(io_b4(format!(
                "artifact language {:?} disagrees with image language.id {:?}",
                artifact.language, entry.language.id
            )));
        }
        if artifact.payload_len > entry.limits().max_artifact_bytes {
            return Err(io_b7(format!(
                "artifact payload_len {} exceeds image max_artifact_bytes {}",
                artifact.payload_len, entry.limits().max_artifact_bytes
            )));
        }
        Ok(())
    }

    fn validate_prove_for_entry(
        entry: &Arc<ImageEntry>,
        artifact_bytes: &[u8],
        region_bytes: &[u8],
    ) -> Result<ProvePlan, DispatchError> {
        let artifact = Artifact::parse(artifact_bytes)
            .map_err(|e| DispatchError::new("IO-B3", format!("artifact parse failed: {e}")))?;
        if artifact.image_id != entry.image_id {
            return Err(DispatchError::new(
                "IO-B7",
                format!(
                    "artifact meta.image_id {} does not match dispatch image_id {}",
                    artifact.image_id, entry.image_id
                ),
            ));
        }
        Self::validate_artifact_profile(entry, &artifact)?;
        let region = InputRegion::parse(region_bytes)
            .map_err(|e| DispatchError::new("IO-B7", format!("bound input region invalid: {e}")))?;
        if region.artifact != artifact_bytes {
            return Err(DispatchError::new(
                "IO-B7",
                "bound input region artifact bytes do not match supplied artifact (wrong image/artifact pairing)",
            ));
        }
        if region.input.len() as u64 > entry.limits().max_input_bytes {
            return Err(DispatchError::new(
                "IO-B7",
                format!(
                    "input length {} exceeds image max_input_bytes {}",
                    region.input.len(),
                    entry.limits().max_input_bytes
                ),
            ));
        }
        for (name, value) in [
            ("step_limit", region.step_limit),
            ("run_memory_limit", region.run_memory_limit),
            ("max_cycles", region.max_cycles),
        ] {
            if value == 0 {
                return Err(DispatchError::new("IO-B5", format!("{name} must be positive")));
            }
        }
        if region.run_memory_limit > entry.limits().max_image_memory_bytes {
            return Err(DispatchError::new(
                "IO-B5",
                format!(
                    "run_memory_limit {} exceeds image max_image_memory_bytes {}",
                    region.run_memory_limit,
                    entry.limits().max_image_memory_bytes
                ),
            ));
        }
        let mem_cap = 1u64
            .checked_shl(entry.ram_log_words() + 3)
            .ok_or_else(|| DispatchError::new("IO-B5", "2^(A+3) overflow"))?;
        if entry.limits().max_image_memory_bytes > mem_cap {
            return Err(DispatchError::new(
                "IO-B5",
                "image max_image_memory_bytes exceeds 2^(A+3)",
            ));
        }
        Ok(ProvePlan { entry: Arc::clone(entry), artifact, region })
    }

    /// Prove dispatch: resolve the image from the artifact's `meta.image_id`
    /// (no fallback), validate pairing/limits, and return an in-flight snapshot.
    pub fn prepare_prove(&self, artifact_bytes: &[u8], region_bytes: &[u8]) -> Result<ProvePlan, DispatchError> {
        let artifact = Artifact::parse(artifact_bytes)
            .map_err(|e| DispatchError::new("IO-B3", format!("artifact parse failed: {e}")))?;
        let entry = self.get(&artifact.image_id).ok_or_else(|| {
            DispatchError::new(
                "IO-B7",
                format!("artifact meta.image_id {} is unknown to the registry", artifact.image_id),
            )
        })?;
        Self::validate_prove_for_entry(&entry, artifact_bytes, region_bytes)
    }

    /// Prove dispatch constrained to a requested image id; an artifact compiled
    /// for another image is a wrong pairing (`IO-B7`).
    pub fn prepare_prove_for_image(
        &self,
        image_id: &str,
        artifact_bytes: &[u8],
        region_bytes: &[u8],
    ) -> Result<ProvePlan, DispatchError> {
        let entry = self.get(image_id).ok_or_else(|| {
            DispatchError::new("IO-B7", format!("requested image_id {image_id} is not registered"))
        })?;
        let artifact = Artifact::parse(artifact_bytes)
            .map_err(|e| DispatchError::new("IO-B3", format!("artifact parse failed: {e}")))?;
        if artifact.image_id != image_id {
            return Err(DispatchError::new(
                "IO-B7",
                format!(
                    "artifact meta.image_id {} does not match requested image_id {image_id}",
                    artifact.image_id
                ),
            ));
        }
        Self::validate_prove_for_entry(&entry, artifact_bytes, region_bytes)
    }

    /// Run a prepared prove snapshot through the backend adapter. Does not
    /// consult the active registry again; removing the image lets this finish.
    pub fn execute_prove(
        &self,
        plan: &ProvePlan,
        backend: &dyn ProveBackend,
    ) -> Result<ProveDispatch, DispatchError> {
        let proved = backend.prove(plan).map_err(|e| {
            DispatchError::new("OUT-OF-MODEL", format!("backend prove failed: {e}"))
        })?;
        Ok(ProveDispatch {
            image_id: plan.entry.image_id.clone(),
            backend_id: plan.entry.backend_id.clone(),
            proved,
        })
    }

    /// One-call prove dispatch (prepare snapshot + execute through adapter).
    pub fn prove(
        &self,
        artifact_bytes: &[u8],
        region_bytes: &[u8],
        backend: &dyn ProveBackend,
    ) -> Result<ProveDispatch, DispatchError> {
        let plan = self.prepare_prove(artifact_bytes, region_bytes)?;
        self.execute_prove(&plan, backend)
    }

    fn verify_with_entry_inner(
        entry: &ImageEntry,
        receipt_bytes: &[u8],
        artifact: &[u8],
        output: &[u8],
        region: &[u8],
        verifier: &dyn ReceiptVerifier,
    ) -> Result<Receipt, DispatchError> {
        let receipt = parse_receipt_for_dispatch(receipt_bytes)?;
        if receipt.image_id != entry.image_id {
            return Err(DispatchError::new(
                "VR-B3",
                format!(
                    "receipt image_id {} does not match dispatched image {}",
                    receipt.image_id, entry.image_id
                ),
            ));
        }
        // A supplied artifact whose own meta names a different image is a
        // wrong pairing; never verify it under this entry.
        if let Ok(parsed) = Artifact::parse(artifact) {
            if parsed.image_id != entry.image_id {
                return Err(DispatchError::new(
                    "VR-B2",
                    format!(
                        "artifact meta.image_id {} disagrees with receipt/entry image_id {}",
                        parsed.image_id, entry.image_id
                    ),
                ));
            }
        }
        verifier
            .verify(entry, receipt_bytes, artifact, output, region)
            .map_err(|e| DispatchError::new(e.rule, e.detail))
    }

    /// Verify path: resolve the image from the receipt's `image_id` in the
    /// active registry; unknown/untrusted image rejects `VR-B3`.
    pub fn verify(
        &self,
        receipt_bytes: &[u8],
        artifact: &[u8],
        output: &[u8],
        region: &[u8],
        verifier: &dyn ReceiptVerifier,
    ) -> Result<Receipt, DispatchError> {
        let receipt = parse_receipt_for_dispatch(receipt_bytes)?;
        let entry = self.get(&receipt.image_id).ok_or_else(|| {
            DispatchError::new(
                "VR-B3",
                format!("receipt image_id {} is unknown/untrusted in the active registry", receipt.image_id),
            )
        })?;
        Self::verify_with_entry_inner(&entry, receipt_bytes, artifact, output, region, verifier)
    }

    /// Verify an old receipt against an explicitly supplied immutable entry
    /// (e.g. one returned by `remove()`) even after it left the active set.
    /// The entry's key must equal the receipt's `image_id` (`VR-B3`).
    pub fn verify_with_entry(
        &self,
        entry: &ImageEntry,
        receipt_bytes: &[u8],
        artifact: &[u8],
        output: &[u8],
        region: &[u8],
        verifier: &dyn ReceiptVerifier,
    ) -> Result<Receipt, DispatchError> {
        Self::verify_with_entry_inner(entry, receipt_bytes, artifact, output, region, verifier)
    }
}
