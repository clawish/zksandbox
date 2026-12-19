//! Strict §3.2 artifact envelope parser (`magic || u16be(version) ||
//! u16be(meta_len) || meta || payload`).  Boundary parser used by V-04 fuzzing
//! and available to verification tooling; it never allocates based on an
//! untrusted length before bounds-checking it against the input slice.

use std::fmt;

use crate::canonical;

pub const ARTIFACT_MAGIC: &[u8; 8] = b"ZKSBART\x01";
pub const ARTIFACT_VERSION: u16 = 1;
pub const META_KEYS: [&str; 6] = [
    "backend",
    "language",
    "compiler_image",
    "image_id",
    "payload_len",
    "payload_sha384",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArtifactError {
    TruncatedHeader,
    BadMagic,
    UnsupportedVersion(u16),
    TruncatedMeta { declared: usize, available: usize },
    InvalidMeta(String),
    InvalidField(&'static str),
    PayloadLengthMismatch { declared: u64, actual: usize },
    PayloadLengthOverflow(u64),
}

impl fmt::Display for ArtifactError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ArtifactError::TruncatedHeader => f.write_str("truncated artifact header"),
            ArtifactError::BadMagic => f.write_str("bad artifact magic"),
            ArtifactError::UnsupportedVersion(v) => write!(f, "unsupported artifact version {v}"),
            ArtifactError::TruncatedMeta { declared, available } => {
                write!(f, "truncated artifact meta: declared {declared} bytes, only {available} available")
            }
            ArtifactError::InvalidMeta(s) => write!(f, "invalid artifact meta: {s}"),
            ArtifactError::InvalidField(name) => write!(f, "invalid artifact meta field {name}"),
            ArtifactError::PayloadLengthMismatch { declared, actual } => {
                write!(f, "artifact payload_len {declared} != actual payload length {actual}")
            }
            ArtifactError::PayloadLengthOverflow(n) => {
                write!(f, "artifact payload_len {n} overflows usize")
            }
        }
    }
}

impl std::error::Error for ArtifactError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Artifact {
    pub format_version: u16,
    pub backend: String,
    pub language: String,
    pub compiler_image: String,
    pub image_id: String,
    pub payload_len: u64,
    pub payload_sha384: String,
    pub payload: Vec<u8>,
}

impl Artifact {
    pub fn parse(bytes: &[u8]) -> Result<Self, ArtifactError> {
        if bytes.len() < 12 {
            return Err(ArtifactError::TruncatedHeader);
        }
        if &bytes[..8] != ARTIFACT_MAGIC {
            return Err(ArtifactError::BadMagic);
        }
        let version = u16::from_be_bytes([bytes[8], bytes[9]]);
        if version != ARTIFACT_VERSION {
            return Err(ArtifactError::UnsupportedVersion(version));
        }
        let meta_len = u16::from_be_bytes([bytes[10], bytes[11]]) as usize;
        let meta_end = 12usize
            .checked_add(meta_len)
            .ok_or(ArtifactError::TruncatedHeader)?;
        if meta_end > bytes.len() {
            return Err(ArtifactError::TruncatedMeta {
                declared: meta_len,
                available: bytes.len().saturating_sub(12),
            });
        }
        let meta_bytes = &bytes[12..meta_end];
        let payload = &bytes[meta_end..];
        let json = canonical::parse_canonical(meta_bytes)
            .map_err(|e| ArtifactError::InvalidMeta(e.to_string()))?;
        let Some(fields) = json.as_object() else {
            return Err(ArtifactError::InvalidMeta("meta is not an object".into()));
        };
        if fields.len() != META_KEYS.len() {
            return Err(ArtifactError::InvalidMeta(format!(
                "expected {} meta fields, got {}",
                META_KEYS.len(),
                fields.len()
            )));
        }
        for (i, key) in META_KEYS.iter().enumerate() {
            if fields[i].0 != *key {
                return Err(ArtifactError::InvalidMeta(format!(
                    "meta field {i} is {:?}, expected {key:?}",
                    fields[i].0
                )));
            }
        }
        let backend = fields[0]
            .1
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or(ArtifactError::InvalidField("backend"))?
            .to_string();
        let language = fields[1]
            .1
            .as_str()
            .filter(|s| *s == "js")
            .ok_or(ArtifactError::InvalidField("language"))?
            .to_string();
        let digest = |i: usize, name: &'static str| -> Result<String, ArtifactError> {
            fields[i]
                .1
                .as_str()
                .filter(|s| crate::hash::is_digest_hex(s))
                .map(str::to_string)
                .ok_or(ArtifactError::InvalidField(name))
        };
        let compiler_image = digest(2, "compiler_image")?;
        let image_id = digest(3, "image_id")?;
        let payload_len = fields[4]
            .1
            .as_u64()
            .ok_or(ArtifactError::InvalidField("payload_len"))?;
        let payload_sha384 = digest(5, "payload_sha384")?;
        let declared_usize = usize::try_from(payload_len)
            .map_err(|_| ArtifactError::PayloadLengthOverflow(payload_len))?;
        if declared_usize != payload.len() {
            return Err(ArtifactError::PayloadLengthMismatch {
                declared: payload_len,
                actual: payload.len(),
            });
        }
        Ok(Artifact {
            format_version: version,
            backend,
            language,
            compiler_image,
            image_id,
            payload_len,
            payload_sha384,
            payload: payload.to_vec(),
        })
    }
}
