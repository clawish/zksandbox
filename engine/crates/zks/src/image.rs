//! F-47 host image manager: official index, local image store, image bundle
//! verification and selection helpers.
//!
//! Host-level feature only: no protocol, receipt, proof, circuit, manifest or
//! image-byte change. The bundled `images/js-v1` profile remains the offline
//! default; installed images live under `~/.zksandbox/images/<name>/<release>/`
//! and are used only when selected (`[image] default` or `--image name@ver`).
#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;
use sha2::{Digest, Sha256, Sha384};
use zks_sdk::{Hasher, PcsMode, PcsProfile};

pub const IMAGE_BUNDLE_MAGIC: &[u8; 8] = b"ZKSIMG01";
pub const MAX_BUNDLE_BYTES: usize = 256 * 1024 * 1024;
pub const MAX_RECIPE_FILES: usize = 4096;
const DEFAULT_REPO: &str = "clawish/zksandbox";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexEntry {
    pub image: String,
    pub version: String,
    pub release: String,
    pub tag: String,
    pub image_id: String,
    pub manifest_sha256: String,
    pub elf_sha256: String,
    pub vk_sha256: String,
    pub artifact_hash: String,
    pub language: String,
    pub bundle_url: String,
    pub bundle_sha256: Option<String>,
    pub bundle_bytes: Option<u64>,
    pub source_commit: String,
    pub date: String,
}

impl IndexEntry {
    pub fn spec(&self) -> String {
        format!("{}@{}", self.image, self.release)
    }

    pub fn as_json(&self) -> Value {
        let mut m = serde_json::Map::new();
        for (k, v) in [
            ("image", &self.image),
            ("version", &self.version),
            ("tag", &self.tag),
            ("image_id", &self.image_id),
            ("manifest_sha256", &self.manifest_sha256),
            ("elf_sha256", &self.elf_sha256),
            ("vk_sha256", &self.vk_sha256),
            ("artifact_hash", &self.artifact_hash),
            ("language", &self.language),
            ("bundle_url", &self.bundle_url),
            ("source_commit", &self.source_commit),
            ("date", &self.date),
        ] {
            m.insert(k.to_string(), Value::String(v.clone()));
        }
        if let Some(v) = &self.bundle_sha256 {
            m.insert("bundle_sha256".into(), Value::String(v.clone()));
        }
        if let Some(v) = self.bundle_bytes {
            m.insert("bundle_bytes".into(), Value::from(v));
        }
        Value::Object(m)
    }
}

#[derive(Clone, Debug)]
pub enum BundleSource {
    Local(PathBuf),
    Http(String),
}

#[derive(Clone, Debug)]
pub struct Index {
    pub path: PathBuf,
    pub schema: u64,
    pub entries: Vec<IndexEntry>,
}

fn hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        s.push(HEX[(b >> 4) as usize] as char);
        s.push(HEX[(b & 15) as usize] as char);
    }
    s
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

pub fn sha384_hex(bytes: &[u8]) -> String {
    hex(&Sha384::digest(bytes))
}

pub fn image_id_of(manifest_bytes: &[u8]) -> String {
    let mut h = Sha384::new();
    h.update(b"zksandbox/image/v1\0");
    h.update(manifest_bytes);
    hex(&h.finalize())
}

pub fn artifact_hash_of(artifact_bytes: &[u8]) -> String {
    let mut h = Sha384::new();
    h.update(b"zksandbox/artifact/v1\0");
    h.update(artifact_bytes);
    hex(&h.finalize())
}

fn req_str(obj: &serde_json::Map<String, Value>, key: &str, ctx: &str) -> Result<String, String> {
    obj.get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .ok_or_else(|| format!("{ctx}: missing/non-string {key}"))
}

fn parse_index_entry(v: &Value) -> Result<IndexEntry, String> {
    let obj = v
        .as_object()
        .ok_or_else(|| "index entry is not an object".to_string())?;
    let image = req_str(obj, "image", "index entry")?;
    let version = req_str(obj, "version", "index entry")?;
    let (vimg, release_raw) = version
        .split_once('@')
        .ok_or_else(|| format!("index entry version {version:?} must look like <image>@<release>"))?;
    let release = release_raw.to_string();
    if vimg != image {
        return Err(format!(
            "index entry version image {vimg:?} disagrees with image {image:?}"
        ));
    }
    for (what, val) in [("image", image.as_str()), ("release", release.as_str())] {
        if val.is_empty()
            || val == "."
            || val == ".."
            || !val
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-._+".contains(&b))
        {
            return Err(format!("index entry invalid {what} {val:?}"));
        }
    }
    let tag = req_str(obj, "tag", "index entry")?;
    if tag != format!("image-{}", version.replace('@', "-")) {
        return Err(format!("index entry tag {tag:?} does not match version {version:?}"));
    }
    let image_id = req_str(obj, "image_id", "index entry")?;
    if image_id.len() != 96 || !image_id.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()) {
        return Err(format!("index entry image_id is not 96 lowercase hex: {image_id:?}"));
    }
    let mut hashes = Vec::new();
    for key in ["manifest_sha256", "elf_sha256", "vk_sha256", "artifact_hash"] {
        let val = req_str(obj, key, "index entry")?;
        let want = if key == "artifact_hash" { 96 } else { 64 };
        if val.len() != want
            || !val
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        {
            return Err(format!("index entry {key} is not {want} lowercase hex"));
        }
        hashes.push(val);
    }
    let language = obj
        .get("language")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| image.split('-').next().unwrap_or("js").to_string());
    let bundle_url = match obj.get("bundle_url").and_then(Value::as_str) {
        Some(s) if !s.is_empty() => s.to_string(),
        _ => default_bundle_url(&tag),
    };
    let bundle_sha256 = match obj.get("bundle_sha256") {
        Some(Value::String(s)) => {
            if s.len() != 64
                || !s
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            {
                return Err("index entry bundle_sha256 is not 64 lowercase hex".into());
            }
            Some(s.clone())
        }
        Some(Value::Null) | None => None,
        Some(_) => return Err("index entry bundle_sha256 must be a string".into()),
    };
    let bundle_bytes = match obj.get("bundle_bytes") {
        Some(Value::Number(n)) => Some(n.as_u64().ok_or_else(|| "bundle_bytes must be unsigned".to_string())?),
        Some(Value::Null) | None => None,
        Some(_) => return Err("index entry bundle_bytes must be a number".into()),
    };
    let source_commit = obj
        .get("source_commit")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let date = obj.get("date").and_then(Value::as_str).unwrap_or("").to_string();
    Ok(IndexEntry {
        image,
        version,
        release,
        tag,
        image_id,
        manifest_sha256: hashes[0].clone(),
        elf_sha256: hashes[1].clone(),
        vk_sha256: hashes[2].clone(),
        artifact_hash: hashes[3].clone(),
        language,
        bundle_url,
        bundle_sha256,
        bundle_bytes,
        source_commit,
        date,
    })
}

fn default_bundle_url(tag: &str) -> String {
    if let Ok(base) = std::env::var("ZKS_IMAGE_BASE_URL") {
        if !base.trim().is_empty() {
            return format!("{}/{tag}.zksimg", base.trim_end_matches('/'));
        }
    }
    format!("https://github.com/{DEFAULT_REPO}/releases/download/{tag}/{tag}.zksimg")
}

impl Index {
    pub fn bundle_source(&self, entry: &IndexEntry) -> BundleSource {
        let url = entry.bundle_url.as_str();
        if url.starts_with("http://") || url.starts_with("https://") {
            return BundleSource::Http(url.to_string());
        }
        let raw = url.strip_prefix("file://").unwrap_or(url);
        let p = PathBuf::from(raw);
        let p = if p.is_absolute() {
            p
        } else {
            self.path.parent().unwrap_or(Path::new(".")).join(p)
        };
        BundleSource::Local(p)
    }

    pub fn find(&self, spec: &str) -> Result<&IndexEntry, String> {
        let (name, version) = match spec.split_once('@') {
            Some((n, v)) => (n, Some(v)),
            None => (spec, None),
        };
        let matches: Vec<&IndexEntry> = self
            .entries
            .iter()
            .filter(|e| e.image == name && version.is_none_or(|v| v == e.release || v == e.version))
            .collect();
        if matches.is_empty() {
            let avail: Vec<String> = self.entries.iter().map(IndexEntry::spec).collect();
            return Err(format!(
                "unknown image/version {spec:?} (available: {})",
                if avail.is_empty() { "<none>".into() } else { avail.join(", ") }
            ));
        }
        if matches.len() > 1 {
            let mut sorted = matches;
            sorted.sort_by(|a, b| a.release.cmp(&b.release));
            return Ok(sorted.last().unwrap());
        }
        Ok(matches[0])
    }
}

pub fn load_index(path: &Path) -> Result<Index, String> {
    let text = fs::read_to_string(path)
        .map_err(|e| format!("cannot read official image index {}: {e}", path.display()))?;
    let root: Value = serde_json::from_str(&text)
        .map_err(|e| format!("invalid official image index {}: {e}", path.display()))?;
    let obj = root
        .as_object()
        .ok_or_else(|| "official image index must be a JSON object".to_string())?;
    let schema = obj
        .get("schema")
        .and_then(Value::as_u64)
        .ok_or_else(|| "official image index missing schema".to_string())?;
    if schema != 1 {
        return Err(format!("unsupported official image index schema {schema}"));
    }
    let images = obj
        .get("images")
        .and_then(Value::as_array)
        .ok_or_else(|| "official image index missing images array".to_string())?;
    let mut entries = Vec::new();
    for v in images {
        entries.push(parse_index_entry(v)?);
    }
    Ok(Index {
        path: path.to_path_buf(),
        schema,
        entries,
    })
}

/// Deterministic `.zksimg` archive encoder (sorted entry names).
#[cfg(test)]
pub fn encode_image_bundle(entries: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut sorted: Vec<&(String, Vec<u8>)> = entries.iter().collect();
    sorted.sort_by(|a, b| a.0.cmp(&b.0));
    let mut out = Vec::new();
    out.extend_from_slice(IMAGE_BUNDLE_MAGIC);
    out.extend_from_slice(&(sorted.len() as u32).to_be_bytes());
    for (name, data) in sorted {
        out.extend_from_slice(&(name.len() as u16).to_be_bytes());
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(&(data.len() as u64).to_be_bytes());
        out.extend_from_slice(data);
    }
    out
}

fn safe_rel_path(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('/')
        && !name.contains('\\')
        && name
            .split('/')
            .all(|p| !p.is_empty() && p != "." && p != ".." && !p.contains('\0'))
}

/// Decode a `.zksimg` archive. Entries must be sorted, unique and relative-safe.
pub fn decode_image_bundle(bytes: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
    if bytes.len() > MAX_BUNDLE_BYTES {
        return Err("image bundle exceeds size limit".into());
    }
    if bytes.len() < 12 || &bytes[..8] != IMAGE_BUNDLE_MAGIC {
        return Err("not a canonical ZKSIMG01 image bundle".into());
    }
    let count = u32::from_be_bytes(bytes[8..12].try_into().unwrap()) as usize;
    if count > MAX_RECIPE_FILES + 4 {
        return Err("image bundle has too many entries".into());
    }
    let mut pos = 12usize;
    let mut out: Vec<(String, Vec<u8>)> = Vec::with_capacity(count);
    let mut prev_name: Option<String> = None;
    let mut total = 0usize;
    for _ in 0..count {
        let nl_end = pos.checked_add(2).ok_or("image bundle offset overflow")?;
        if nl_end > bytes.len() {
            return Err("truncated image bundle entry name length".into());
        }
        let nlen = u16::from_be_bytes([bytes[pos], bytes[pos + 1]]) as usize;
        pos = nl_end;
        let name_end = pos.checked_add(nlen).ok_or("image bundle offset overflow")?;
        if name_end > bytes.len() {
            return Err("truncated image bundle entry name".into());
        }
        let name = std::str::from_utf8(&bytes[pos..name_end])
            .map_err(|_| "image bundle entry name is not UTF-8".to_string())?
            .to_string();
        pos = name_end;
        if !safe_rel_path(&name) {
            return Err(format!("unsafe image bundle path {name:?}"));
        }
        if let Some(prev) = &prev_name {
            if name <= *prev {
                return Err("image bundle entries are not sorted/unique".into());
            }
        }
        prev_name = Some(name.clone());
        let len_end = pos.checked_add(8).ok_or("image bundle offset overflow")?;
        if len_end > bytes.len() {
            return Err("truncated image bundle entry data length".into());
        }
        let dlen_u64 = u64::from_be_bytes(bytes[pos..len_end].try_into().unwrap());
        pos = len_end;
        let dlen = usize::try_from(dlen_u64).map_err(|_| "image bundle entry too large".to_string())?;
        total = total
            .checked_add(dlen)
            .filter(|&n| n <= MAX_BUNDLE_BYTES)
            .ok_or("image bundle data exceeds size limit")?;
        let data_end = pos.checked_add(dlen).ok_or("image bundle offset overflow")?;
        if data_end > bytes.len() {
            return Err("truncated image bundle entry data".into());
        }
        out.push((name, bytes[pos..data_end].to_vec()));
        pos = data_end;
    }
    if pos != bytes.len() {
        return Err("trailing bytes after image bundle entries".into());
    }
    let _ = total;
    Ok(out)
}

pub struct VerifiedBundle {
    pub manifest: Vec<u8>,
    pub vk: Vec<u8>,
    pub elf: Vec<u8>,
    pub artifact: Vec<u8>,
    pub recipe: Vec<(String, Vec<u8>)>,
    pub files: Vec<(String, Vec<u8>)>,
}

fn verify_components(
    entry: &IndexEntry,
    manifest: &[u8],
    vk: &[u8],
    elf: &[u8],
    artifact: &[u8],
) -> Result<(), String> {
    let msha = sha256_hex(manifest);
    if msha != entry.manifest_sha256 {
        return Err(format!(
            "image manifest sha256 mismatch: got {msha}, index {}",
            entry.manifest_sha256
        ));
    }
    let iid = image_id_of(manifest);
    if iid != entry.image_id {
        return Err(format!(
            "image_id mismatch: manifest hashes to {iid}, index {}",
            entry.image_id
        ));
    }
    let vsha = sha256_hex(vk);
    if vsha != entry.vk_sha256 {
        return Err(format!(
            "vk.bin sha256 mismatch: got {vsha}, index {}",
            entry.vk_sha256
        ));
    }
    let esha = sha256_hex(elf);
    if esha != entry.elf_sha256 {
        return Err(format!(
            "runtime.elf sha256 mismatch: got {esha}, index {}",
            entry.elf_sha256
        ));
    }
    let asha = artifact_hash_of(artifact);
    if asha != entry.artifact_hash {
        return Err(format!(
            "artifact_hash mismatch: got {asha}, index {}",
            entry.artifact_hash
        ));
    }
    let json = zkvm_receipt::canonical::parse_canonical(manifest)
        .map_err(|e| format!("manifest is not canonical JSON: {e}"))?;
    let backend_json = json
        .get("backend")
        .ok_or("manifest missing backend object")?;
    backend_json
        .as_object()
        .ok_or("manifest backend is not an object")?;
    let vk_hex = backend_json
        .get("verifying_key")
        .and_then(|v| v.as_str())
        .ok_or("manifest missing backend.verifying_key")?;
    let manifest_vk = zkvm_receipt::hash::hex_decode(vk_hex)
        .ok_or("manifest backend.verifying_key is not hex")?;
    if manifest_vk != vk {
        return Err("manifest backend.verifying_key does not match vk.bin".into());
    }
    let decoded = zks_sdk::decode_vk(vk).map_err(|e| format!("vk.bin invalid: {e}"))?;
    if decoded.pcs != PcsMode::Ligerito
        || decoded.pcs_profile != PcsProfile::Provable120
        || decoded.pcs_r != 2
        || decoded.pcs_t != 0
        || decoded.abi.hash_profile != Hasher::Sha384
    {
        return Err("vk.bin is outside the pinned ligerito/provable-120/sha384 profile".into());
    }
    crate::validate_manifest_for_bundle(&json, &decoded)
        .map_err(|e| format!("manifest invalid: {}", e.message))?;
    let artifact_meta = zkvm_receipt::artifact::Artifact::parse(artifact)
        .map_err(|e| format!("artifact invalid: {e}"))?;
    if artifact_meta.image_id != entry.image_id {
        return Err("artifact meta.image_id does not match index image_id".into());
    }
    let backend_id = backend_json
        .get("id")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let lang_id = json
        .get("language")
        .and_then(|l| l.get("id"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if artifact_meta.backend != backend_id {
        return Err("artifact meta.backend does not match manifest backend.id".into());
    }
    if artifact_meta.language != lang_id {
        return Err("artifact meta.language does not match manifest language.id".into());
    }
    if artifact_meta.payload != elf {
        return Err("artifact payload does not match runtime.elf".into());
    }
    if artifact_meta.payload_sha384 != sha384_hex(elf) {
        return Err("artifact meta.payload_sha384 does not match runtime.elf".into());
    }
    Ok(())
}

/// Verify downloaded bundle bytes against the index entry. Required content:
/// `manifest.json`, `vk.bin`, `runtime.elf`, `artifact.bin` and `recipe/...`
/// (including `recipe/build.sh`).
pub fn verify_bundle(entry: &IndexEntry, bytes: &[u8]) -> Result<VerifiedBundle, String> {
    if let Some(want) = &entry.bundle_sha256 {
        let got = sha256_hex(bytes);
        if &got != want {
            return Err(format!(
                "image bundle sha256 mismatch: got {got}, index {want}"
            ));
        }
    }
    if let Some(want) = entry.bundle_bytes {
        if bytes.len() as u64 != want {
            return Err(format!(
                "image bundle size mismatch: got {}, index {want}",
                bytes.len()
            ));
        }
    }
    let parsed = decode_image_bundle(bytes)?;
    let files = parsed.clone();
    let mut map = std::collections::BTreeMap::new();
    for (name, data) in parsed {
        map.insert(name, data);
    }
    let mut recipe = Vec::new();
    for (name, data) in &map {
        if name.starts_with("recipe/") {
            let rel = name["recipe/".len()..].to_string();
            if rel == "manifest.json"
                && map.get("manifest.json").is_some_and(|top| top != data)
            {
                return Err("image bundle recipe/manifest.json differs from manifest.json".into());
            }
            recipe.push((rel, data.clone()));
        } else if !matches!(
            name.as_str(),
            "manifest.json" | "vk.bin" | "runtime.elf" | "artifact.bin"
        ) {
            return Err(format!("unexpected top-level image bundle entry {name:?}"));
        }
    }
    let must = |name: &str| -> Result<Vec<u8>, String> {
        map.get(name)
            .cloned()
            .ok_or_else(|| format!("image bundle missing {name}"))
    };
    let manifest = must("manifest.json")?;
    let vk = must("vk.bin")?;
    let elf = must("runtime.elf")?;
    let artifact = must("artifact.bin")?;
    if !recipe.iter().any(|(rel, _)| rel == "build.sh") {
        return Err("image bundle recipe missing recipe/build.sh".into());
    }
    verify_components(entry, &manifest, &vk, &elf, &artifact)?;
    Ok(VerifiedBundle {
        manifest,
        vk,
        elf,
        artifact,
        recipe,
        files,
    })
}

pub fn offline_mode_from_env() -> bool {
    std::env::var("ZKS_IMAGE_OFFLINE")
        .map(|v| matches!(v.to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on"))
        .unwrap_or(false)
}

/// Fetch/download bundle bytes from a local file or HTTP(S) URL. Offline mode
/// only blocks network URLs; local fake-index/file:// sources work offline.
pub fn fetch_bundle(
    source: &BundleSource,
    offline: bool,
) -> Result<Vec<u8>, String> {
    match source {
        BundleSource::Local(path) => {
            let bytes = fs::read(path)
                .map_err(|e| format!("cannot read image bundle {}: {e}", path.display()))?;
            Ok(bytes)
        }
        BundleSource::Http(url) => {
            if offline {
                return Err(format!(
                    "offline mode: refusing to fetch image bundle from {url}"
                ));
            }
            let unique = format!(
                "zks-image-fetch-{}-{}.tmp",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_nanos())
                    .unwrap_or(0)
            );
            let tmp = std::env::temp_dir().join(unique);
            let out = Command::new("curl")
                .args(["-fsSL", "--max-time", "120", "-o"])
                .arg(&tmp)
                .arg(url)
                .output()
                .map_err(|e| format!("failed to fetch {url}: cannot run curl: {e}"))?;
            if !out.status.success() {
                let _ = fs::remove_file(&tmp);
                let detail = String::from_utf8_lossy(&out.stderr);
                return Err(format!(
                    "failed to fetch image bundle {url}: {}",
                    detail.trim()
                ));
            }
            let bytes = fs::read(&tmp)
                .map_err(|e| format!("cannot read fetched image bundle: {e}"));
            let _ = fs::remove_file(&tmp);
            bytes
        }
    }
}

#[derive(Clone, Debug)]
pub struct InstalledImage {
    pub entry: IndexEntry,
    pub dir: PathBuf,
}

#[derive(Clone, Debug)]
pub struct ImageStore {
    pub root: PathBuf,
}

impl ImageStore {
    pub fn from_env() -> Result<Self, String> {
        let home = std::env::var_os("HOME")
            .filter(|h| !h.is_empty())
            .ok_or_else(|| "cannot determine home directory (HOME is unset)".to_string())?;
        Ok(Self::at(PathBuf::from(home).join(".zksandbox").join("images")))
    }

    pub fn at(root: PathBuf) -> Self {
        ImageStore { root }
    }

    pub fn install_dir(&self, entry: &IndexEntry) -> PathBuf {
        self.root.join(&entry.image).join(&entry.release)
    }

    pub fn metadata_path(dir: &Path) -> PathBuf {
        dir.join("image.json")
    }

    /// Atomically install a verified image bundle under `<root>/<image>/<release>/`.
    pub fn install(&self, entry: &IndexEntry, verified: &VerifiedBundle) -> Result<InstalledImage, String> {
        fs::create_dir_all(&self.root)
            .map_err(|e| format!("cannot create image store {}: {e}", self.root.display()))?;
        static NEXT_TMP: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let tmp = self.root.join(format!(
            ".install-{}-{}",
            std::process::id(),
            NEXT_TMP.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).map_err(|e| format!("cannot create install temp: {e}"))?;
        let fail = |e: String| -> String {
            let _ = fs::remove_dir_all(&tmp);
            e
        };
        let write = |rel: &str, data: &[u8]| -> Result<(), String> {
            let p = tmp.join(rel);
            if let Some(parent) = p.parent() {
                fs::create_dir_all(parent).map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
            }
            fs::write(&p, data).map_err(|e| format!("cannot write {}: {e}", p.display()))
        };
        if let Err(e) = (|| -> Result<(), String> {
            write("manifest.json", &verified.manifest)?;
            write("vk.bin", &verified.vk)?;
            write("runtime.elf", &verified.elf)?;
            write("artifact.bin", &verified.artifact)?;
            let mut recipe_files = serde_json::Map::new();
            let mut recipe = verified.recipe.clone();
            recipe.sort_by(|a, b| a.0.cmp(&b.0));
            for (rel, data) in &recipe {
                if !safe_rel_path(rel) {
                    return Err(format!("unsafe recipe path {rel:?}"));
                }
                write(&format!("recipe/{rel}"), data)?;
                recipe_files.insert(rel.clone(), Value::String(sha256_hex(data)));
            }
            let mut meta = serde_json::Map::new();
            meta.insert("schema".into(), Value::from(1));
            meta.insert("entry".into(), entry.as_json());
            meta.insert("recipe_files".into(), Value::Object(recipe_files));
            let text = serde_json::to_string_pretty(&Value::Object(meta))
                .map_err(|e| format!("cannot encode install metadata: {e}"))?;
            write("image.json", format!("{text}\n").as_bytes())?;
            Ok(())
        })() {
            return Err(fail(e));
        }
        let dest = self.install_dir(entry);
        if dest.exists() {
            fs::remove_dir_all(&dest)
                .map_err(|e| fail(format!("cannot replace installed image {}: {e}", dest.display())))?;
        }
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| fail(format!("cannot create image directory {}: {e}", parent.display())))?;
        }
        fs::rename(&tmp, &dest)
            .map_err(|e| fail(format!("cannot install image to {}: {e}", dest.display())))?;
        Ok(InstalledImage {
            entry: entry.clone(),
            dir: dest,
        })
    }

    pub fn installed_versions(&self, image: &str) -> Result<Vec<(String, PathBuf)>, String> {
        let dir = self.root.join(image);
        if !dir.is_dir() {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        let rd = fs::read_dir(&dir).map_err(|e| format!("cannot read {}: {e}", dir.display()))?;
        for ent in rd.flatten() {
            let p = ent.path();
            if p.is_dir() && p.join("image.json").is_file() {
                out.push((ent.file_name().to_string_lossy().into_owned(), p));
            }
        }
        out.sort();
        Ok(out)
    }

    pub fn load(&self, spec: &str) -> Result<InstalledImage, String> {
        let (name, rel) = match spec.split_once('@') {
            Some((n, r)) => (n, Some(r)),
            None => (spec, None),
        };
        let dir = if let Some(rel) = rel {
            let rel = rel.split_once('@').map(|(_, r)| r).unwrap_or(rel);
            let p = self.root.join(name).join(rel);
            if !p.join("image.json").is_file() {
                return Err(format!("image {spec:?} is not installed (run `zks image add {spec}`)"));
            }
            p
        } else {
            let vers = self.installed_versions(name)?;
            if vers.is_empty() {
                return Err(format!("image {name:?} is not installed (run `zks image add` first)"));
            }
            vers.last().unwrap().1.clone()
        };
        let img = self.read_installed(&dir)?;
        self.verify_installed(&img)?;
        Ok(img)
    }

    fn read_installed(&self, dir: &Path) -> Result<InstalledImage, String> {
        let text = fs::read_to_string(Self::metadata_path(dir))
            .map_err(|e| format!("cannot read installed image metadata {}: {e}", dir.display()))?;
        let v: Value = serde_json::from_str(&text)
            .map_err(|e| format!("invalid installed image metadata {}: {e}", dir.display()))?;
        let obj = v.as_object().ok_or("installed image metadata is not an object")?;
        if obj.get("schema").and_then(Value::as_u64) != Some(1) {
            return Err("unsupported installed image metadata schema".into());
        }
        let entry_v = obj.get("entry").ok_or("installed image metadata missing entry")?;
        let entry = parse_index_entry(entry_v)?;
        Ok(InstalledImage {
            entry,
            dir: dir.to_path_buf(),
        })
    }

    pub fn verify_installed(&self, img: &InstalledImage) -> Result<(), String> {
        let read = |name: &str| -> Result<Vec<u8>, String> {
            fs::read(img.dir.join(name))
                .map_err(|e| format!("corrupt installed image {}: missing/unreadable {name}: {e}", img.entry.spec()))
        };
        let manifest = read("manifest.json")?;
        let vk = read("vk.bin")?;
        let elf = read("runtime.elf")?;
        let artifact = read("artifact.bin")?;
        verify_components(&img.entry, &manifest, &vk, &elf, &artifact)
            .map_err(|e| format!("corrupt installed image {}: {e}", img.entry.spec()))?;
        let text = fs::read_to_string(Self::metadata_path(&img.dir))
            .map_err(|e| format!("corrupt installed image {}: {e}", img.entry.spec()))?;
        let meta: Value = serde_json::from_str(&text)
            .map_err(|e| format!("corrupt installed image metadata {}: {e}", img.dir.display()))?;
        let files = meta
            .get("recipe_files")
            .and_then(Value::as_object)
            .ok_or_else(|| format!("corrupt installed image {}: metadata missing recipe_files", img.entry.spec()))?;
        let recipe_dir = img.dir.join("recipe");
        if !recipe_dir.join("build.sh").is_file() {
            return Err(format!("corrupt installed image {}: recipe/build.sh missing", img.entry.spec()));
        }
        let mut seen = std::collections::BTreeSet::new();
        fn walk(base: &Path, dir: &Path, out: &mut Vec<(String, PathBuf)>) -> Result<(), String> {
            for ent in fs::read_dir(dir).map_err(|e| format!("cannot read recipe {}: {e}", dir.display()))? {
                let ent = ent.map_err(|e| format!("cannot read recipe entry: {e}"))?;
                let p = ent.path();
                if p.is_dir() {
                    walk(base, &p, out)?;
                } else if p.is_file() {
                    let rel = p
                        .strip_prefix(base)
                        .map_err(|_| "recipe path escape".to_string())?
                        .to_string_lossy()
                        .replace('\\', "/");
                    out.push((rel, p));
                }
            }
            Ok(())
        }
        let mut actual = Vec::new();
        walk(&recipe_dir, &recipe_dir, &mut actual)?;
        actual.sort_by(|a, b| a.0.cmp(&b.0));
        for (rel, p) in actual {
            let want = files
                .get(&rel)
                .and_then(Value::as_str)
                .ok_or_else(|| format!("corrupt installed image {}: unexpected recipe file {rel:?}", img.entry.spec()))?;
            seen.insert(rel.clone());
            let data = fs::read(&p).map_err(|e| format!("cannot read recipe {rel}: {e}"))?;
            if sha256_hex(&data) != want {
                return Err(format!("corrupt installed image {}: recipe file {rel} hash mismatch", img.entry.spec()));
            }
        }
        for rel in files.keys() {
            if !seen.contains(rel) {
                return Err(format!("corrupt installed image {}: recipe file {rel} missing", img.entry.spec()));
            }
        }
        Ok(())
    }

    pub fn list_installed(&self) -> Result<Vec<InstalledImage>, String> {
        let mut out = Vec::new();
        if !self.root.is_dir() {
            return Ok(out);
        }
        let rd = fs::read_dir(&self.root).map_err(|e| format!("cannot read image store {}: {e}", self.root.display()))?;
        let mut names = Vec::new();
        for ent in rd.flatten() {
            let p = ent.path();
            if p.is_dir() && !ent.file_name().to_string_lossy().starts_with('.') {
                names.push(p);
            }
        }
        names.sort();
        for dir in names {
            let rd = fs::read_dir(&dir).map_err(|e| format!("cannot read {}: {e}", dir.display()))?;
            let mut versions: Vec<PathBuf> = rd
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.is_dir() && p.join("image.json").is_file())
                .collect();
            versions.sort();
            for v in versions {
                out.push(self.read_installed(&v)?);
            }
        }
        Ok(out)
    }

    fn resolve_dir(&self, spec: &str) -> Result<PathBuf, String> {
        let (name, rel) = match spec.split_once('@') {
            Some((n, r)) => (n, Some(r)),
            None => (spec, None),
        };
        if let Some(rel) = rel {
            let rel = rel.split_once('@').map(|(_, r)| r).unwrap_or(rel);
            let p = self.root.join(name).join(rel);
            if !p.is_dir() {
                return Err(format!("image {spec:?} is not installed"));
            }
            return Ok(p);
        }
        let vers = self.installed_versions(name)?;
        if vers.is_empty() {
            return Err(format!("image {name:?} is not installed"));
        }
        // If metadata is corrupt/missing, installed_versions may miss it; fall back
        // to scanning subdirectories so `image remove` can repair a corrupt cache.
        if vers.len() == 1 {
            return Ok(vers[0].1.clone());
        }
        let mut dirs: Vec<PathBuf> = Vec::new();
        if let Ok(rd) = fs::read_dir(self.root.join(name)) {
            for ent in rd.flatten() {
                if ent.path().is_dir() {
                    dirs.push(ent.path());
                }
            }
        }
        dirs.sort();
        dirs.last()
            .cloned()
            .ok_or_else(|| format!("image {name:?} is not installed"))
    }

    /// Remove an installed image directory (also works on a corrupt cache).
    /// Returns `(image@release, removed_dir)`.
    pub fn remove(&self, spec: &str) -> Result<(String, PathBuf), String> {
        let dir = self.resolve_dir(spec)?;
        let image = dir
            .parent()
            .and_then(|p| p.file_name())
            .map(|s| s.to_string_lossy().into_owned())
            .ok_or_else(|| "invalid installed image path".to_string())?;
        let release = dir
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .ok_or_else(|| "invalid installed image path".to_string())?;
        let canonical = format!("{image}@{release}");
        fs::remove_dir_all(&dir)
            .map_err(|e| format!("cannot remove installed image {}: {e}", dir.display()))?;
        if let Some(parent) = dir.parent() {
            let _ = fs::remove_dir(parent);
        }
        Ok((canonical, dir))
    }

}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> Vec<u8> {
        std::fs::read(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../verifier/fixtures").join(name),
        )
        .unwrap()
    }

    fn fake_entry_and_bundle() -> (IndexEntry, Vec<u8>) {
        let manifest = fixture("v01/manifest.json");
        let artifact = fixture("v01/artifact.bin");
        let meta_len = u16::from_be_bytes([artifact[10], artifact[11]]) as usize;
        let elf = artifact[12 + meta_len..].to_vec();
        let vk_hex = serde_json::from_slice::<Value>(&manifest)
            .ok()
            .and_then(|v| v.pointer("/backend/verifying_key").and_then(Value::as_str).map(str::to_string))
            .unwrap();
        let vk = zkvm_receipt::hash::hex_decode(&vk_hex).unwrap();
        let image_id = image_id_of(&manifest);
        let entry = IndexEntry {
            image: "js-v1".into(),
            version: "js-v1@0.1.0".into(),
            release: "0.1.0".into(),
            tag: "image-js-v1-0.1.0".into(),
            image_id: image_id.clone(),
            manifest_sha256: sha256_hex(&manifest),
            elf_sha256: sha256_hex(&elf),
            vk_sha256: sha256_hex(&vk),
            artifact_hash: artifact_hash_of(&artifact),
            language: "js".into(),
            bundle_url: "file:///unused.zksimg".into(),
            bundle_sha256: None,
            bundle_bytes: None,
            source_commit: "0".repeat(40),
            date: "2026-12-24".into(),
        };
        let recipe = vec![
            ("build.sh".to_string(), b"#!/usr/bin/env bash\nset -euo pipefail\n".to_vec()),
            ("manifest.json".to_string(), manifest.clone()),
        ];
        let mut files = vec![
            ("manifest.json".to_string(), manifest.clone()),
            ("vk.bin".to_string(), vk),
            ("runtime.elf".to_string(), elf),
            ("artifact.bin".to_string(), artifact),
        ];
        for (rel, data) in recipe {
            files.push((format!("recipe/{rel}"), data));
        }
        (entry, encode_image_bundle(&files))
    }

    #[test]
    fn image_bundle_roundtrip_and_tamper_rejects() {
        let (entry, bytes) = fake_entry_and_bundle();
        let v = verify_bundle(&entry, &bytes).expect("valid fake bundle");
        assert_eq!(v.recipe.len(), 2);
        // corrupt any component / bundle hash / truncation
        let mut bad = bytes.clone();
        bad.push(0);
        assert!(verify_bundle(&entry, &bad).is_err());
        let mut flipped = bytes.clone();
        let pos = flipped
            .windows(8)
            .position(|w| w == b"ZKSBART\x01")
            .expect("artifact entry")
            + 64;
        flipped[pos] ^= 1;
        assert!(verify_bundle(&entry, &flipped).is_err());
        let mut wrong = entry.clone();
        wrong.image_id = "00".repeat(48);
        assert!(verify_bundle(&wrong, &bytes).is_err());
        let mut hashed = entry.clone();
        hashed.bundle_sha256 = Some(sha256_hex(&bytes));
        hashed.bundle_bytes = Some(bytes.len() as u64);
        assert!(verify_bundle(&hashed, &bytes).is_ok());
        let mut bad_hash = hashed.clone();
        bad_hash.bundle_sha256 = Some("00".repeat(32));
        assert!(verify_bundle(&bad_hash, &bytes).is_err());
    }

    #[test]
    fn index_parse_fake_and_find() {
        let dir = std::env::temp_dir().join(format!("zks-index-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let idx = dir.join("official-images.json");
        let (entry, _) = fake_entry_and_bundle();
        let doc = serde_json::json!({"schema": 1, "images": [entry.as_json()]});
        fs::write(&idx, serde_json::to_string_pretty(&doc).unwrap()).unwrap();
        let parsed = load_index(&idx).unwrap();
        assert_eq!(parsed.entries.len(), 1);
        let found = parsed.find("js-v1@0.1.0").unwrap();
        assert_eq!(found.release, "0.1.0");
        assert!(parsed.find("js-v1@9.9.9").is_err());
        assert!(parsed.find("other").is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn store_install_verify_list_remove_and_corruption() {
        let dir = std::env::temp_dir().join(format!("zks-store-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let store = ImageStore::at(dir.join("images"));
        let (entry, bytes) = fake_entry_and_bundle();
        let v = verify_bundle(&entry, &bytes).unwrap();
        let img = store.install(&entry, &v).unwrap();
        assert!(img.dir.ends_with("js-v1/0.1.0"));
        let loaded = store.load("js-v1@0.1.0").unwrap();
        assert_eq!(loaded.entry.image_id, entry.image_id);
        assert_eq!(store.list_installed().unwrap().len(), 1);
        // corrupt metadata/top file/recipe file
        fs::write(img.dir.join("manifest.json"), b"tampered").unwrap();
        assert!(store.load("js-v1@0.1.0").is_err());
        // reinstall repairs corruption
        store.install(&entry, &v).unwrap();
        assert!(store.load("js-v1@0.1.0").is_ok());
        fs::write(img.dir.join("recipe/build.sh"), b"changed").unwrap();
        assert!(store.load("js-v1@0.1.0").is_err());
        store.install(&entry, &v).unwrap();
        let (removed_spec, _) = store.remove("js-v1@0.1.0").unwrap();
        assert_eq!(removed_spec, "js-v1@0.1.0");
        assert!(store.list_installed().unwrap().is_empty());
        assert!(store.load("js-v1@0.1.0").is_err());
        let _ = fs::remove_dir_all(&dir);
    }

}
