//! F-19 — host image registry and per-run dispatch (`spec/zksandbox.md` §8.1).
//!
//! This crate is a host library, independent of the `zks` CLI: it
//! stores immutable image entries keyed by `image_id` and validates manifests,
//! verifying keys, language/profile support, limit coherence and artifact
//! templates at load time. Entries are never mutated; a new image is a new key.
//!
//! The registry adds no wire fields and changes no receipt/artifact/manifest
//! format. Per-run dispatch looks up the image named by the input (compile path
//! by requested `image_id`, prove path by artifact `meta.image_id`, verify path
//! by receipt `image_id`) and never falls back to a default or global image.

use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, RwLock};

use zkvm_receipt::artifact::{Artifact, ArtifactError};
use zkvm_receipt::canonical::{self, Json};
use zkvm_receipt::hash;

pub mod dispatch;

/// Current backend implementation id for new images and dispatch.
pub const SUPPORTED_BACKENDS: &[&str] = &["rv64im"];
/// Historical pinned manifests keep their legacy id for parsing/registry
/// history only; the current backend rejects it (`zkvm-backend` accepts only
/// `rv64im` 0.2.0). This is not a runnable compatibility mode.
pub const LEGACY_PARSE_ONLY_BACKENDS: &[&str] = &["rv64i"];
/// Language ids supported by this host build.
pub const SUPPORTED_LANGUAGES: &[&str] = &["js"];
/// Language spec versions supported by this host build (v1 and the active 0.2.x frame).
pub const SUPPORTED_LANGUAGE_SPEC_VERSIONS: &[&str] = &["1.0.0", "2.0.0"];
/// Known Annex D extension ids (`spec/language/js.md` §11 / zksandbox §9.2.1).
pub const ALLOWED_EXTENSIONS: &[&str] = &["map-set", "bigint", "libm", "number-formats", "gc"];
/// Pinned deterministic GC collector id for the `gc` extension.
pub const GC_COLLECTOR_ID: &str = "zkvm-runtime-ms-v1";
/// Pinned backend profile names (`spec/zksandbox.md` §3.1, IO-B8).
pub const PINNED_PCS: &str = "ligerito";
pub const PINNED_PCS_PROFILE: &str = "provable-120";
pub const PINNED_HASH_PROFILE: &str = "sha384";
/// Pinned PCS parameters for the ligerito/provable-120 profile.
pub const PINNED_PCS_R: u8 = 2;
pub const PINNED_PCS_T: u32 = 0;
/// Closed v1 slot table (`spec/zksandbox.md` §3.1/§3.5).
pub const CLOSED_SLOTS: &[&str] = &["output.write", "crypto.sha256", "outbound.request"];
/// Current RV64IM closed-menu precompile entries admitted for new images
/// (F-26.5/F-26.10 fresh fused multiply/divide pairs; legacy names are not
/// accepted on RV64IM manifests).
pub const KNOWN_PRECOMPILES: &[&str] = &["mulpair", "divrempair"];
/// Historical RV64I pinned-image menu retained only for parsing old manifests.
pub const HISTORICAL_RV64I_PRECOMPILES: &[&str] = &["mul64", "divrem64"];

/// An explicit boundary reject with a pinned rule ID (`IO-B4`/`IO-B5`/`IO-B7`/`IO-B8`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegistryError {
    pub rule: &'static str,
    pub detail: String,
}

impl RegistryError {
    pub fn new(rule: &'static str, detail: impl Into<String>) -> Self {
        RegistryError { rule, detail: detail.into() }
    }
    pub fn rule_id(&self) -> &'static str { self.rule }
}

impl fmt::Display for RegistryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.rule, self.detail)
    }
}

impl std::error::Error for RegistryError {}

fn io_b4(detail: impl Into<String>) -> RegistryError { RegistryError::new("IO-B4", detail) }
fn io_b5(detail: impl Into<String>) -> RegistryError { RegistryError::new("IO-B5", detail) }
fn io_b7(detail: impl Into<String>) -> RegistryError { RegistryError::new("IO-B7", detail) }
fn io_b8(detail: impl Into<String>) -> RegistryError { RegistryError::new("IO-B8", detail) }
fn io_b11(detail: impl Into<String>) -> RegistryError { RegistryError::new("IO-B11", detail) }

fn obj<'a>(json: &'a Json, what: &str) -> Result<&'a [(String, Json)], RegistryError> {
    json.as_object().ok_or_else(|| io_b7(format!("{what} must be a JSON object")))
}

fn field<'a>(json: &'a Json, what: &str, key: &str) -> Result<&'a Json, RegistryError> {
    json.get(key).ok_or_else(|| io_b7(format!("{what} missing field {key:?}")))
}

fn str_field(json: &Json, what: &str, key: &str) -> Result<String, RegistryError> {
    field(json, what, key)?
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| io_b7(format!("{what}.{key} must be a string")))
}

fn u64_field(json: &Json, what: &str, key: &str) -> Result<u64, RegistryError> {
    field(json, what, key)?
        .as_u64()
        .ok_or_else(|| io_b7(format!("{what}.{key} must be an unsigned integer")))
}

fn string_array(json: &Json, what: &str, key: &str) -> Result<Vec<String>, RegistryError> {
    let arr = field(json, what, key)?
        .as_array()
        .ok_or_else(|| io_b7(format!("{what}.{key} must be an array")))?;
    arr.iter()
        .map(|v| v.as_str().map(str::to_string).ok_or_else(|| io_b7(format!("{what}.{key} entries must be strings"))))
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackendProfile {
    pub id: String,
    pub version: String,
    pub verifying_key_hex: String,
    pub verifying_key: Vec<u8>,
    pub pcs: String,
    pub pcs_profile: String,
    pub hash_profile: String,
    pub ram_log_words: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LanguageProfile {
    pub id: String,
    pub spec_version: String,
    pub ecma_edition: String,
    pub unicode_version: String,
    pub floats: bool,
    /// Annex D extension ids, sorted and duplicate-free (§9.2.1).
    pub extensions: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImageLimits {
    pub max_image_memory_bytes: u64,
    pub max_call_depth: u64,
    pub max_output_bytes: u64,
    pub max_script_bytes: u64,
    pub max_artifact_bytes: u64,
    pub max_input_bytes: u64,
}

/// Pinned deterministic collector declaration on a `gc`-active 2.0.0
/// manifest (`spec/zksandbox.md` §9.2.1/§9.2.2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GcProfile {
    pub id: String,
    pub threshold_bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImageManifest {
    pub v: u64,
    pub backend: BackendProfile,
    pub language: LanguageProfile,
    pub limits: ImageLimits,
    pub slots: Vec<String>,
    pub precompiles: Vec<String>,
    pub allocator_id: String,
    /// Present iff the `gc` language extension is active (`IO-B11`).
    pub gc: Option<GcProfile>,
    pub softfloat_id: String,
    pub softfloat_hash: String,
    pub case_mapping: String,
}

/// Validate the minimal ZKSV profile header without depending on a backend
/// crate. Full key decoding remains the verifier/backend adapter's job.
fn validate_vk_profile(manifest: &ImageManifest) -> Result<(), RegistryError> {
    let vk = &manifest.backend.verifying_key;
    if vk.len() < 12 || &vk[..4] != b"ZKSV" || vk[4] != 1 {
        return Err(io_b8("verifying_key is not a canonical ZKSV v1 blob"));
    }
    let prof_len = usize::from(vk[5]);
    let mut p = 6usize;
    let prof_end = p.checked_add(prof_len).ok_or_else(|| io_b8("vk profile length overflow"))?;
    if prof_end > vk.len() {
        return Err(io_b8("truncated vk hash profile"));
    }
    let prof = std::str::from_utf8(&vk[p..prof_end]).map_err(|_| io_b8("vk hash profile is not UTF-8"))?;
    if prof != PINNED_HASH_PROFILE {
        return Err(io_b8(format!(
            "verifying key hash_profile={prof:?} is outside the pinned profile (expected {PINNED_HASH_PROFILE:?})"
        )));
    }
    p = prof_end;
    if p + 3 > vk.len() {
        return Err(io_b8("truncated vk ABI log words"));
    }
    let (a, i, o) = (vk[p], vk[p + 1], vk[p + 2]);
    p += 3;
    if u32::from(a) != manifest.backend.ram_log_words {
        return Err(io_b8(format!(
            "verifying key ram_log_words={a} disagrees with manifest backend.ram_log_words={}",
            manifest.backend.ram_log_words
        )));
    }
    if p + 8 + 32 + 8 + 8 > vk.len() {
        return Err(io_b8("truncated vk header"));
    }
    let max_code = u64::from_le_bytes(vk[p..p + 8].try_into().unwrap());
    p += 8 + 32; // max_code_words + program_digest
    let entry_pc = u64::from_le_bytes(vk[p..p + 8].try_into().unwrap());
    p += 8;
    if entry_pc == 0 {
        return Err(io_b8("verifying key entry_pc is zero"));
    }
    let ncode = u64::from_le_bytes(vk[p..p + 8].try_into().unwrap());
    p += 8;
    if ncode > max_code {
        return Err(io_b8("verifying key code image exceeds max_code_words"));
    }
    let code_bytes = ncode.checked_mul(12).ok_or_else(|| io_b8("vk code table overflow"))?;
    let p2 = p.checked_add(usize::try_from(code_bytes).map_err(|_| io_b8("vk code table too large"))?)
        .ok_or_else(|| io_b8("vk code table overflow"))?;
    if p2 + 8 > vk.len() {
        return Err(io_b8("truncated vk code image"));
    }
    p = p2;
    let nm0 = u64::from_le_bytes(vk[p..p + 8].try_into().unwrap());
    p += 8;
    let m0_bytes = nm0.checked_mul(16).ok_or_else(|| io_b8("vk data table overflow"))?;
    let p3 = p.checked_add(usize::try_from(m0_bytes).map_err(|_| io_b8("vk data table too large"))?)
        .ok_or_else(|| io_b8("vk data table overflow"))?;
    if p3 + 7 != vk.len() {
        return Err(io_b8("verifying key trailing/truncated PCS fields"));
    }
    let (mode, profile, pcs_r) = (vk[p3], vk[p3 + 1], vk[p3 + 2]);
    let pcs_t = u32::from_le_bytes(vk[p3 + 3..p3 + 7].try_into().unwrap());
    if mode != 0 {
        return Err(io_b8(format!("verifying key pcs mode={mode} is not Ligerito (0)")));
    }
    if profile != 0 {
        return Err(io_b8(format!("verifying key pcs_profile={profile} is not provable-120 (0)")));
    }
    if pcs_r != PINNED_PCS_R || pcs_t != PINNED_PCS_T {
        return Err(io_b8(format!(
            "verifying key pcs params r={pcs_r},t={pcs_t} outside pinned r={PINNED_PCS_R},t={PINNED_PCS_T}"
        )));
    }
    let _ = (i, o);
    Ok(())
}

/// Parse and validate an image manifest per §3.1/§8.1.
pub fn parse_and_validate_manifest(manifest_bytes: &[u8]) -> Result<ImageManifest, RegistryError> {
    let json = canonical::parse_canonical(manifest_bytes)
        .map_err(|e| io_b7(format!("manifest is not canonical JSON: {e}")))?;
    let top = obj(&json, "manifest")?;
    let base_top = ["v", "backend", "language", "limits", "slots", "precompiles", "allocator", "softfloat", "tables"];
    let has_extensions_top = top.iter().any(|(k, _)| k == "libm");
    if top.iter().any(|(k, _)| !base_top.contains(&k.as_str()) && k != "libm") {
        return Err(io_b7("manifest has unknown top-level fields"));
    }
    if base_top.iter().any(|k| !top.iter().any(|(n, _)| n == k)) {
        return Err(io_b7("manifest top-level fields do not match the §3.1 v1 shape"));
    }
    if top.len() != base_top.len() + usize::from(has_extensions_top) {
        return Err(io_b7("manifest top-level fields do not match the §3.1 v1 shape"));
    }
    let v = u64_field(&json, "manifest", "v")?;
    if v != 1 {
        return Err(io_b7(format!("unsupported manifest v={v}")));
    }
    let backend_json = field(&json, "manifest", "backend")?;
    let backend_obj = obj(backend_json, "manifest.backend")?;
    if backend_obj.len() != 7 {
        return Err(io_b7("manifest.backend must have exactly 7 fields"));
    }
    let b_id = str_field(backend_json, "manifest.backend", "id")?;
    if !SUPPORTED_BACKENDS.contains(&b_id.as_str())
        && !LEGACY_PARSE_ONLY_BACKENDS.contains(&b_id.as_str())
    {
        return Err(io_b4(format!("backend.id={b_id:?} is not a supported backend implementation")));
    }
    let b_version = str_field(backend_json, "manifest.backend", "version")?;
    if b_version.is_empty() {
        return Err(io_b4("backend.version is empty"));
    }
    let vk_hex = str_field(backend_json, "manifest.backend", "verifying_key")?;
    let vk_bytes = hash::hex_decode(&vk_hex)
        .filter(|b| !b.is_empty())
        .ok_or_else(|| io_b8("backend.verifying_key is not lowercase hex"))?;
    let pcs = str_field(backend_json, "manifest.backend", "pcs")?;
    let pcs_profile = str_field(backend_json, "manifest.backend", "pcs_profile")?;
    let hash_profile = str_field(backend_json, "manifest.backend", "hash_profile")?;
    for (field_name, got, expected) in [
        ("pcs", pcs.as_str(), PINNED_PCS),
        ("pcs_profile", pcs_profile.as_str(), PINNED_PCS_PROFILE),
        ("hash_profile", hash_profile.as_str(), PINNED_HASH_PROFILE),
    ] {
        if got != expected {
            return Err(io_b8(format!(
                "manifest backend.{field_name}={got:?} is outside the pinned profile (expected {expected:?})"
            )));
        }
    }
    let ram_log_words = u32::try_from(u64_field(backend_json, "manifest.backend", "ram_log_words")?)
        .map_err(|_| io_b8("backend.ram_log_words does not fit u32"))?;
    if !(3..=28).contains(&ram_log_words) {
        return Err(io_b8(format!("backend.ram_log_words={ram_log_words} outside v1 range 3..=28")));
    }

    let lang_json = field(&json, "manifest", "language")?;
    let lang_obj = obj(lang_json, "manifest.language")?;
    let has_ext_key = lang_obj.iter().any(|(k, _)| k == "extensions");
    if lang_obj.len() != 5 + usize::from(has_ext_key) {
        return Err(io_b7("manifest.language must have exactly the §3.1 fields (plus optional extensions on 2.0.0)"));
    }
    if lang_obj.iter().any(|(k, _)| !["id", "spec_version", "ecma_edition", "unicode_version", "floats", "extensions"].contains(&k.as_str())) {
        return Err(io_b7("manifest.language has unknown fields"));
    }
    let l_id = str_field(lang_json, "manifest.language", "id")?;
    if !SUPPORTED_LANGUAGES.contains(&l_id.as_str()) {
        return Err(io_b4(format!("language.id={l_id:?} is not a supported language")));
    }
    let spec_version = str_field(lang_json, "manifest.language", "spec_version")?;
    if !SUPPORTED_LANGUAGE_SPEC_VERSIONS.contains(&spec_version.as_str()) {
        return Err(io_b4(format!(
            "language.spec_version={spec_version:?} is not supported by this host build"
        )));
    }
    let ecma_edition = str_field(lang_json, "manifest.language", "ecma_edition")?;
    let unicode_version = str_field(lang_json, "manifest.language", "unicode_version")?;
    let floats = match field(lang_json, "manifest.language", "floats")? {
        Json::Bool(b) => *b,
        _ => return Err(io_b7("language.floats must be a boolean")),
    };
    if !floats {
        return Err(io_b4("language profile floats=false is not supported by this host build"));
    }
    let mut extensions: Vec<String> = Vec::new();
    if has_ext_key {
        if spec_version == "1.0.0" {
            return Err(io_b11("language.extensions is illegal on a 1.0.0 manifest"));
        }
        let arr = field(lang_json, "manifest.language", "extensions")?
            .as_array()
            .ok_or_else(|| io_b11("language.extensions must be an array of extension ids"))?;
        for (i, item) in arr.iter().enumerate() {
            let id = item.as_str().ok_or_else(|| io_b11("language.extensions entries must be strings"))?;
            if !ALLOWED_EXTENSIONS.contains(&id) {
                return Err(io_b11(format!("unknown language extension id {id:?}")));
            }
            if let Some(prev) = extensions.last() {
                if prev == id {
                    return Err(io_b11(format!("duplicate language extension id {id:?}")));
                }
                if prev.as_str() > id {
                    return Err(io_b11("language.extensions must be sorted (canonical order)"));
                }
            }
            if i == 0 && false { let _ = i; }
            extensions.push(id.to_string());
        }
    }
    if has_extensions_top && spec_version == "1.0.0" {
        return Err(io_b11("top-level libm is forbidden on a 1.0.0 manifest"));
    }
    let libm_active = extensions.iter().any(|e| e == "libm");
    if libm_active && !has_extensions_top {
        return Err(io_b11("libm extension requires the top-level libm field"));
    }
    if has_extensions_top {
        if !libm_active {
            return Err(io_b11("top-level libm field is present without the libm extension"));
        }
        let libm_json = field(&json, "manifest", "libm")?;
        let libm_obj = obj(libm_json, "manifest.libm")?;
        if libm_obj.len() != 2 || libm_obj.iter().any(|(k, _)| !["id", "hash"].contains(&k.as_str())) {
            return Err(io_b11("manifest.libm must have exactly id and hash fields"));
        }
        let libm_id = str_field(libm_json, "manifest.libm", "id")?;
        let libm_hash = str_field(libm_json, "manifest.libm", "hash")?;
        if libm_id.is_empty() || libm_hash.is_empty() {
            return Err(io_b11("manifest.libm id/hash must be non-empty"));
        }
    }

    let limits_json = field(&json, "manifest", "limits")?;
    let limits_obj = obj(limits_json, "manifest.limits")?;
    if limits_obj.len() != 6 {
        return Err(io_b7("manifest.limits must have exactly 6 fields"));
    }
    let limits = ImageLimits {
        max_image_memory_bytes: u64_field(limits_json, "manifest.limits", "max_image_memory_bytes")?,
        max_call_depth: u64_field(limits_json, "manifest.limits", "max_call_depth")?,
        max_output_bytes: u64_field(limits_json, "manifest.limits", "max_output_bytes")?,
        max_script_bytes: u64_field(limits_json, "manifest.limits", "max_script_bytes")?,
        max_artifact_bytes: u64_field(limits_json, "manifest.limits", "max_artifact_bytes")?,
        max_input_bytes: u64_field(limits_json, "manifest.limits", "max_input_bytes")?,
    };
    for (name, val) in [
        ("max_image_memory_bytes", limits.max_image_memory_bytes),
        ("max_call_depth", limits.max_call_depth),
        ("max_output_bytes", limits.max_output_bytes),
        ("max_script_bytes", limits.max_script_bytes),
        ("max_artifact_bytes", limits.max_artifact_bytes),
        ("max_input_bytes", limits.max_input_bytes),
    ] {
        if val == 0 {
            return Err(io_b5(format!("manifest limit {name} must be positive")));
        }
    }
    if limits.max_call_depth > u64::from(u32::MAX) {
        return Err(io_b5("manifest limit max_call_depth exceeds u32"));
    }
    let mem_cap = 1u64.checked_shl(ram_log_words + 3)
        .ok_or_else(|| io_b5("2^(A+3) overflows u64"))?;
    if limits.max_image_memory_bytes > mem_cap {
        return Err(io_b5(format!(
            "manifest max_image_memory_bytes={} exceeds 2^(A+3)={mem_cap} for A={ram_log_words}",
            limits.max_image_memory_bytes
        )));
    }

    let slots = string_array(&json, "manifest", "slots")?;
    if slots != CLOSED_SLOTS {
        return Err(io_b7(format!("manifest slots {slots:?} do not match the closed v1 slot table")));
    }
    let precompiles = string_array(&json, "manifest", "precompiles")?;
    let allowed_precompiles: &[&str] = if b_id == "rv64im" {
        KNOWN_PRECOMPILES
    } else {
        HISTORICAL_RV64I_PRECOMPILES
    };
    for (i, p) in precompiles.iter().enumerate() {
        if !allowed_precompiles.contains(&p.as_str()) {
            return Err(io_b7(format!(
                "manifest precompile {p:?} is not in the allowed menu for backend.id={b_id:?}"
            )));
        }
        if precompiles[..i].contains(p) {
            return Err(io_b7(format!("manifest precompile {p:?} is duplicated")));
        }
    }
    let allocator_json = field(&json, "manifest", "allocator")?;
    let allocator_obj = obj(allocator_json, "manifest.allocator")?;
    let gc_active = extensions.iter().any(|e| e == "gc");
    let gc = if gc_active {
        if allocator_obj.len() != 3
            || allocator_obj.iter().any(|(k, _)| !["id", "gc", "gc_threshold_bytes"].contains(&k.as_str()))
        {
            return Err(io_b11("gc extension requires allocator.{gc,gc_threshold_bytes} and no other extra keys"));
        }
        let gc_id = str_field(allocator_json, "manifest.allocator", "gc")?;
        if gc_id != GC_COLLECTOR_ID {
            return Err(io_b11(format!("allocator.gc={gc_id:?} is not the pinned collector {GC_COLLECTOR_ID:?}")));
        }
        let threshold = u64_field(allocator_json, "manifest.allocator", "gc_threshold_bytes")?;
        if threshold == 0 || threshold > limits.max_image_memory_bytes {
            return Err(io_b11("allocator.gc_threshold_bytes must satisfy 0 < n <= max_image_memory_bytes"));
        }
        Some(GcProfile { id: gc_id, threshold_bytes: threshold })
    } else {
        if allocator_obj.len() != 1 || allocator_obj.iter().any(|(k, _)| k != "id") {
            return Err(io_b11("allocator.gc/gc_threshold_bytes are forbidden without the gc extension"));
        }
        None
    };
    let allocator_id = str_field(allocator_json, "manifest.allocator", "id")?;
    let softfloat_json = field(&json, "manifest", "softfloat")?;
    let _ = obj(softfloat_json, "manifest.softfloat")?;
    let softfloat_id = str_field(softfloat_json, "manifest.softfloat", "id")?;
    let softfloat_hash = str_field(softfloat_json, "manifest.softfloat", "hash")?;
    let tables_json = field(&json, "manifest", "tables")?;
    let _ = obj(tables_json, "manifest.tables")?;
    let case_mapping = str_field(tables_json, "manifest.tables", "case_mapping")?;

    let manifest = ImageManifest {
        v,
        backend: BackendProfile {
            id: b_id,
            version: b_version,
            verifying_key_hex: vk_hex,
            verifying_key: vk_bytes,
            pcs,
            pcs_profile,
            hash_profile,
            ram_log_words,
        },
        language: LanguageProfile {
            id: l_id,
            spec_version,
            ecma_edition,
            unicode_version,
            floats,
            extensions,
        },
        limits,
        slots,
        precompiles,
        allocator_id,
        gc,
        softfloat_id,
        softfloat_hash,
        case_mapping,
    };
    // Full key/profile validation applies to runnable backends. Legacy
    // parse-only rv64i manifests keep their historical bytes (and historical
    // vk header magic) so old pins remain inspectable, never runnable.
    if SUPPORTED_BACKENDS.contains(&manifest.backend.id.as_str()) {
        validate_vk_profile(&manifest)?;
    }
    Ok(manifest)
}

/// Immutable registry entry. All fields are set at registration; there is no
/// method that mutates an entry in place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImageEntry {
    pub image_id: String,
    pub manifest_bytes: Vec<u8>,
    pub manifest: ImageManifest,
    pub verifying_key_hex: String,
    pub verifying_key: Vec<u8>,
    pub artifact_template: Vec<u8>,
    pub artifact_template_meta: Artifact,
    pub verifier_binding: String,
    pub backend_id: String,
    pub language: LanguageProfile,
}

impl ImageEntry {
    pub fn manifest_bytes(&self) -> &[u8] { &self.manifest_bytes }
    pub fn verifying_key(&self) -> &[u8] { &self.verifying_key }
    pub fn ram_log_words(&self) -> u32 { self.manifest.backend.ram_log_words }
    pub fn limits(&self) -> &ImageLimits { &self.manifest.limits }
    pub fn precompiles(&self) -> &[String] { &self.manifest.precompiles }
    pub fn backend_id(&self) -> &str { &self.backend_id }
    pub fn backend_version(&self) -> &str { &self.manifest.backend.version }
    /// Cache key component that includes both `image_id` and `backend.id`.
    pub fn cache_key(&self, namespace: &str) -> dispatch::CacheKey {
        dispatch::CacheKey {
            image_id: self.image_id.clone(),
            backend_id: self.backend_id.clone(),
            namespace: namespace.to_string(),
        }
    }
}

/// Load input for one immutable registry entry.
#[derive(Clone, Debug)]
pub struct RegisterImage {
    /// Expected `image_id` key; must equal SHA-384("zksandbox/image/v1\0" || manifest_bytes).
    pub image_id: String,
    pub manifest_bytes: Vec<u8>,
    /// Compiled runtime ELF / artifact template carrying this image's meta.image_id.
    pub artifact_template: Vec<u8>,
    pub verifier_binding: String,
}

/// Validate a registration request and build an immutable entry.
pub fn validate_entry(input: RegisterImage) -> Result<ImageEntry, RegistryError> {
    if !hash::is_digest_hex(&input.image_id) {
        return Err(io_b7("image_id must be 96 lowercase hex"));
    }
    let computed = hash::hex_encode(&hash::image_id(&input.manifest_bytes));
    if computed != input.image_id {
        return Err(io_b7(format!(
            "manifest self-hash {computed} does not match supplied image_id {}",
            input.image_id
        )));
    }
    let manifest = parse_and_validate_manifest(&input.manifest_bytes)?;
    if input.verifier_binding.trim().is_empty() {
        return Err(io_b7("verifier_binding must be non-empty"));
    }
    let template = Artifact::parse(&input.artifact_template).map_err(|e| match e {
        ArtifactError::UnsupportedVersion(_) | ArtifactError::BadMagic | ArtifactError::TruncatedHeader
        | ArtifactError::TruncatedMeta { .. } | ArtifactError::InvalidMeta(_)
        | ArtifactError::InvalidField(_) | ArtifactError::PayloadLengthMismatch { .. }
        | ArtifactError::PayloadLengthOverflow(_) => io_b7(format!("artifact template invalid: {e}")),
    })?;
    if template.image_id != input.image_id {
        return Err(io_b7(format!(
            "artifact template meta.image_id {} does not match entry image_id {}",
            template.image_id, input.image_id
        )));
    }
    if template.backend != manifest.backend.id {
        return Err(io_b4(format!(
            "artifact template backend {:?} disagrees with manifest backend.id {:?}",
            template.backend, manifest.backend.id
        )));
    }
    if template.language != manifest.language.id {
        return Err(io_b4(format!(
            "artifact template language {:?} disagrees with manifest language.id {:?}",
            template.language, manifest.language.id
        )));
    }
    if template.payload_len > manifest.limits.max_artifact_bytes {
        return Err(io_b7(format!(
            "artifact template payload_len {} exceeds manifest max_artifact_bytes {}",
            template.payload_len, manifest.limits.max_artifact_bytes
        )));
    }
    Ok(ImageEntry {
        image_id: input.image_id,
        manifest_bytes: input.manifest_bytes,
        verifying_key_hex: manifest.backend.verifying_key_hex.clone(),
        verifying_key: manifest.backend.verifying_key.clone(),
        backend_id: manifest.backend.id.clone(),
        language: manifest.language.clone(),
        manifest,
        artifact_template: input.artifact_template,
        artifact_template_meta: template,
        verifier_binding: input.verifier_binding,
    })
}

/// Thread-safe registry of immutable image entries plus shared caches keyed by
/// `(image_id, backend_id, namespace)`. Lookup/dispatch always takes an
/// `Arc<ImageEntry>` snapshot; add/remove affects later lookups only.
pub struct ImageRegistry {
    entries: RwLock<HashMap<String, Arc<ImageEntry>>>,
    caches: dispatch::HostCaches<Vec<u8>>,
}

impl Default for ImageRegistry {
    fn default() -> Self {
        Self { entries: RwLock::new(HashMap::new()), caches: dispatch::HostCaches::new() }
    }
}

impl ImageRegistry {
    pub fn new() -> Self { Self::default() }

    /// Shared host cache, keyed by image_id + backend.id + namespace.
    pub fn caches(&self) -> &dispatch::HostCaches<Vec<u8>> { &self.caches }

    /// Register a new immutable entry. Duplicate keys are rejected (an entry
    /// is never replaced/mutated; remove first and register a new entry).
    pub fn register(&self, input: RegisterImage) -> Result<Arc<ImageEntry>, RegistryError> {
        let entry = Arc::new(validate_entry(input)?);
        let mut map = self.entries.write().expect("registry lock poisoned");
        if map.contains_key(&entry.image_id) {
            return Err(io_b7(format!("image_id {} is already registered (entries are immutable)", entry.image_id)));
        }
        map.insert(entry.image_id.clone(), Arc::clone(&entry));
        Ok(entry)
    }

    /// Remove an entry from the active set; in-flight snapshots/it returns
    /// remain valid for callers that retain them.
    pub fn remove(&self, image_id: &str) -> Option<Arc<ImageEntry>> {
        let mut map = self.entries.write().expect("registry lock poisoned");
        map.remove(image_id)
    }

    pub fn get(&self, image_id: &str) -> Option<Arc<ImageEntry>> {
        let map = self.entries.read().expect("registry lock poisoned");
        map.get(image_id).cloned()
    }

    pub fn contains(&self, image_id: &str) -> bool { self.get(image_id).is_some() }

    pub fn len(&self) -> usize { self.entries.read().expect("registry lock poisoned").len() }

    pub fn is_empty(&self) -> bool { self.len() == 0 }

    pub fn image_ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = self.entries.read().expect("registry lock poisoned").keys().cloned().collect();
        ids.sort();
        ids
    }

    pub fn entries(&self) -> Vec<Arc<ImageEntry>> {
        let ids = self.image_ids();
        ids.into_iter().filter_map(|id| self.get(&id)).collect()
    }
}
