//! `.zks` bundle format, magic sniffing and the cosmetic suffix scheme
//! (spec §4.4, F-31).

pub const BUNDLE_MAGIC: &[u8; 8] = b"ZKSBNDL\x01";
pub const ELF_MAGIC: &[u8; 4] = b"\x7fELF";
pub const VK_MAGIC: &[u8; 5] = b"ZKSV\x01";
pub const INSTANCE_MAGIC: &[u8; 5] = b"ZKSI\x01";
pub const PROOF_MAGIC: &[u8; 5] = b"ZKSP\x01";
pub const ARTIFACT_MAGIC: &[u8; 8] = b"ZKSBART\x01";

const ENTRY_NAMES: [&str; 4] = ["runtime.elf", "manifest.json", "vk.bin", "artifact.bin"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Elf,
    Bundle,
    Vk,
    Instance,
    Proof,
    Artifact,
    Region,
    Json,
    Script,
    Unknown,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Elf => "ELF guest executable (.elf)",
            Kind::Bundle => "ZKS bundle (.zks)",
            Kind::Vk => "verifying key (.vk, ZKSV)",
            Kind::Instance => "public instance (.instance, ZKSI)",
            Kind::Proof => "proof/seal (.proof, ZKSP)",
            Kind::Artifact => "packaged artifact (.artifact, ZKSBART)",
            Kind::Region => "bound input region (.region)",
            Kind::Json => "JSON manifest/receipt (.json)",
            Kind::Script => "JavaScript script (.js)",
            Kind::Unknown => "unknown/unrecognized content",
        }
    }

    pub fn suffix(self) -> Option<&'static str> {
        match self {
            Kind::Elf => Some("elf"),
            Kind::Bundle => Some("zks"),
            Kind::Vk => Some("vk"),
            Kind::Instance => Some("instance"),
            Kind::Proof => Some("proof"),
            Kind::Artifact => Some("artifact"),
            Kind::Region => Some("region"),
            Kind::Json => Some("json"),
            Kind::Script => Some("js"),
            Kind::Unknown => None,
        }
    }
}

/// A parsed `.zks` bundle (deterministic order/names; no timestamps or host paths).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bundle {
    pub runtime_elf: Vec<u8>,
    pub manifest_json: Vec<u8>,
    pub vk: Vec<u8>,
    pub artifact: Vec<u8>,
}

pub fn encode_bundle(b: &Bundle) -> Vec<u8> {
    let entries: [(&str, &[u8]); 4] = [
        (ENTRY_NAMES[0], &b.runtime_elf),
        (ENTRY_NAMES[1], &b.manifest_json),
        (ENTRY_NAMES[2], &b.vk),
        (ENTRY_NAMES[3], &b.artifact),
    ];
    let mut out = Vec::new();
    out.extend_from_slice(BUNDLE_MAGIC);
    out.extend_from_slice(&(entries.len() as u16).to_be_bytes());
    for (name, data) in entries {
        let nb = name.as_bytes();
        out.extend_from_slice(&(nb.len() as u16).to_be_bytes());
        out.extend_from_slice(nb);
        out.extend_from_slice(&(data.len() as u64).to_be_bytes());
        out.extend_from_slice(data);
    }
    out
}

fn take<'a>(bytes: &'a [u8], pos: &mut usize, n: usize, what: &str) -> Result<&'a [u8], String> {
    let end = pos
        .checked_add(n)
        .ok_or_else(|| format!("bundle length overflow reading {what}"))?;
    if end > bytes.len() {
        return Err(format!("truncated .zks bundle while reading {what}"));
    }
    let s = &bytes[*pos..end];
    *pos = end;
    Ok(s)
}

fn take_u16(bytes: &[u8], pos: &mut usize, what: &str) -> Result<u16, String> {
    let b = take(bytes, pos, 2, what)?;
    Ok(u16::from_be_bytes([b[0], b[1]]))
}

fn take_u64(bytes: &[u8], pos: &mut usize, what: &str) -> Result<u64, String> {
    let b = take(bytes, pos, 8, what)?;
    Ok(u64::from_be_bytes(b.try_into().unwrap()))
}

pub fn decode_bundle(bytes: &[u8]) -> Result<Bundle, String> {
    let mut pos = 0usize;
    let magic = take(bytes, &mut pos, BUNDLE_MAGIC.len(), "bundle magic")?;
    if magic != BUNDLE_MAGIC {
        return Err("not a .zks bundle (bad bundle magic; expected ZKSBNDL\\x01)".into());
    }
    let count = take_u16(bytes, &mut pos, "entry count")? as usize;
    if count != ENTRY_NAMES.len() {
        return Err(format!(
            "invalid .zks bundle entry count {count} (expected {})",
            ENTRY_NAMES.len()
        ));
    }
    let mut raw: Vec<Vec<u8>> = Vec::with_capacity(count);
    for expected in ENTRY_NAMES {
        let name_len = take_u16(bytes, &mut pos, "entry name length")? as usize;
        let name_bytes = take(bytes, &mut pos, name_len, "entry name")?;
        let name = std::str::from_utf8(name_bytes)
            .map_err(|_| "bundle entry name is not valid UTF-8".to_string())?;
        if name != expected {
            return Err(format!(
                "unexpected bundle entry {name:?} (expected {expected:?} in deterministic order)"
            ));
        }
        let data_len_u64 = take_u64(bytes, &mut pos, "entry data length")?;
        let data_len = usize::try_from(data_len_u64)
            .map_err(|_| format!("bundle entry {name} length overflows usize"))?;
        raw.push(take(bytes, &mut pos, data_len, &format!("entry {name}"))?.to_vec());
    }
    if pos != bytes.len() {
        return Err(format!("trailing bytes after .zks bundle entries at offset {pos}"));
    }
    let mut it = raw.into_iter();
    let b = Bundle {
        runtime_elf: it.next().unwrap(),
        manifest_json: it.next().unwrap(),
        vk: it.next().unwrap(),
        artifact: it.next().unwrap(),
    };
    // Validate the embedded member magics immediately.
    if !b.runtime_elf.starts_with(ELF_MAGIC) {
        return Err("bundle entry runtime.elf does not have ELF magic".into());
    }
    if !b.vk.starts_with(VK_MAGIC) {
        return Err("bundle entry vk.bin does not have ZKSV magic".into());
    }
    if !b.artifact.starts_with(ARTIFACT_MAGIC) {
        return Err("bundle entry artifact.bin does not have ZKSBART magic".into());
    }
    if !b.manifest_json.starts_with(b"{") {
        return Err("bundle entry manifest.json is not a JSON object".into());
    }
    Ok(b)
}

/// Sniff content by magic (never by suffix).
pub fn sniff(bytes: &[u8]) -> Kind {
    if bytes.starts_with(BUNDLE_MAGIC) {
        return Kind::Bundle;
    }
    if bytes.starts_with(ELF_MAGIC) {
        return Kind::Elf;
    }
    if bytes.starts_with(VK_MAGIC) {
        return Kind::Vk;
    }
    if bytes.starts_with(INSTANCE_MAGIC) {
        return Kind::Instance;
    }
    if bytes.starts_with(PROOF_MAGIC) {
        return Kind::Proof;
    }
    if bytes.starts_with(ARTIFACT_MAGIC) {
        return Kind::Artifact;
    }
    if bytes.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b'{') {
        return Kind::Json;
    }
    if let Ok(region) = zkvm_receipt::InputRegion::parse(bytes) {
        if region.artifact.starts_with(ARTIFACT_MAGIC) {
            return Kind::Region;
        }
    }
    if !bytes.contains(&0) && std::str::from_utf8(bytes).is_ok() {
        return Kind::Script;
    }
    Kind::Unknown
}

pub fn suffix_of(path: &str) -> Option<String> {
    let name = std::path::Path::new(path).file_name()?.to_str()?;
    let (_, ext) = name.rsplit_once('.')?;
    if ext.is_empty() { None } else { Some(ext.to_ascii_lowercase()) }
}

pub fn kind_for_suffix(ext: &str) -> Option<Kind> {
    Some(match ext {
        "elf" => Kind::Elf,
        "zks" => Kind::Bundle,
        "vk" => Kind::Vk,
        "instance" => Kind::Instance,
        "proof" => Kind::Proof,
        "artifact" => Kind::Artifact,
        "region" => Kind::Region,
        "json" => Kind::Json,
        "js" => Kind::Script,
        _ => return None,
    })
}

/// Check that the content magic is the expected kind and, if the path uses a
/// known scheme suffix, that the suffix agrees with the magic.
pub fn require_kind(path: &str, bytes: &[u8], expected: Kind) -> Result<(), String> {
    let actual = sniff(bytes);
    if let Some(ext) = suffix_of(path) {
        if let Some(suffix_kind) = kind_for_suffix(&ext) {
            if suffix_kind != actual {
                return Err(format!(
                    "suffix/magic mismatch for {path}: .{ext} names {} but content is {}",
                    suffix_kind.label(),
                    actual.label()
                ));
            }
            if suffix_kind != expected {
                return Err(format!(
                    "suffix/magic mismatch for {path}: .{ext} names {} but {} is required here",
                    suffix_kind.label(),
                    expected.label()
                ));
            }
        }
    }
    if actual != expected {
        return Err(format!(
            "content mismatch for {path}: found {} but expected {}",
            actual.label(),
            expected.label()
        ));
    }
    Ok(())
}


/// For inputs whose content kind is not fixed by the command (for example a raw
/// backend `--input` file), reject only when a known scheme suffix disagrees
/// with the content magic. Unknown/absent suffixes are accepted.
pub fn check_known_suffix_matches(path: &str, bytes: &[u8]) -> Result<(), String> {
    if let Some(ext) = suffix_of(path) {
        if let Some(kind) = kind_for_suffix(&ext) {
            return require_kind(path, bytes, kind);
        }
    }
    Ok(())
}

/// Check an output path's cosmetic suffix: known suffixes must agree with the
/// kind being emitted; unknown/no suffixes are allowed.
pub fn check_output_suffix(path: &str, expected: Kind) -> Result<(), String> {
    if let Some(ext) = suffix_of(path) {
        if let Some(kind) = kind_for_suffix(&ext) {
            if kind != expected {
                let want = expected.suffix().map(|s| format!(".{s}")).unwrap_or_else(|| "<no suffix>".into());
                return Err(format!(
                    "output suffix mismatch for {path}: .{ext} implies {} but this output is {want} ({})",
                    kind.label(),
                    expected.label()
                ));
            }
        }
    }
    Ok(())
}

/// Read and validate a script source file as UTF-8 text (not a binary format).
pub fn read_script_source(path: &str) -> Result<Vec<u8>, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("cannot read script {path}: {e}"))?;
    let actual = sniff(&bytes);
    if actual != Kind::Script {
        return Err(format!(
            "script source mismatch for {path}: found {} but expected {}",
            actual.label(),
            Kind::Script.label()
        ));
    }
    if let Some(ext) = suffix_of(path) {
        if let Some(kind) = kind_for_suffix(&ext) {
            if kind != Kind::Script {
                return Err(format!(
                    "suffix/magic mismatch for {path}: .{ext} names {} but content is {}",
                    kind.label(),
                    Kind::Script.label()
                ));
            }
        }
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Bundle {
        Bundle {
            runtime_elf: b"\x7fELF-fake".to_vec(),
            manifest_json: b"{\"v\":1}".to_vec(),
            vk: b"ZKSV\x01fake".to_vec(),
            artifact: b"ZKSBART\x01fake".to_vec(),
        }
    }

    #[test]
    fn bundle_roundtrip_is_deterministic_and_strict() {
        let b = sample();
        let bytes = encode_bundle(&b);
        assert_eq!(encode_bundle(&b), bytes);
        assert_eq!(sniff(&bytes), Kind::Bundle);
        assert_eq!(decode_bundle(&bytes).unwrap(), b);
        let mut trailing = bytes.clone();
        trailing.push(0);
        assert!(decode_bundle(&trailing).unwrap_err().contains("trailing"));
        let mut badmagic = bytes.clone();
        badmagic[0] = b'X';
        assert!(decode_bundle(&badmagic).is_err());
        assert!(decode_bundle(&bytes[..bytes.len() - 1]).is_err());
    }

    #[test]
    fn sniffing_and_suffix_validation() {
        assert_eq!(sniff(b"\x7fELFxx"), Kind::Elf);
        assert_eq!(sniff(b"ZKSV\x01xx"), Kind::Vk);
        assert_eq!(sniff(b"ZKSI\x01xx"), Kind::Instance);
        assert_eq!(sniff(b"ZKSP\x01xx"), Kind::Proof);
        assert_eq!(sniff(b"ZKSBART\x01xx"), Kind::Artifact);
        assert_eq!(sniff(b"{\"v\":2}"), Kind::Json);
        assert_eq!(sniff(b"let x = 1;\n"), Kind::Script);
        assert_eq!(sniff(b"\x00\x01"), Kind::Unknown);
        let elf = b"\x7fELFxx";
        assert!(require_kind("foo.elf", elf, Kind::Elf).is_ok());
        assert!(require_kind("foo.vk", elf, Kind::Elf).unwrap_err().contains("suffix/magic mismatch"));
        assert!(require_kind("foo.bin", elf, Kind::Vk).unwrap_err().contains("content mismatch"));
        assert!(check_output_suffix("x.zks", Kind::Bundle).is_ok());
        assert!(check_output_suffix("x.bin", Kind::Bundle).is_ok());
        assert!(check_output_suffix("x.json", Kind::Bundle).unwrap_err().contains("output suffix mismatch"));
        assert!(check_output_suffix("receipt.json", Kind::Json).is_ok());
        assert!(check_output_suffix("receipt.proof", Kind::Json).is_err());
    }
}
