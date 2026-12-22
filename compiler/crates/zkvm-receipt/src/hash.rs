//! §3.4 domain-separated SHA-384 commitments and lowercase-hex helpers.

use sha2::{Digest as Sha2Digest, Sha384};

pub const LABEL_IMAGE: &[u8] = b"zksandbox/image/v1\0";
pub const LABEL_ARTIFACT: &[u8] = b"zksandbox/artifact/v1\0";
pub const LABEL_INPUT: &[u8] = b"zksandbox/input/v1\0";
pub const LABEL_OUTPUT: &[u8] = b"zksandbox/output/v1\0";

pub type Digest = [u8; 48];

fn sha384(parts: &[&[u8]]) -> Digest {
    let mut h = Sha384::new();
    for p in parts {
        h.update(p);
    }
    let out = Sha2Digest::finalize(h);
    let mut d = [0u8; 48];
    d.copy_from_slice(&out);
    d
}

pub fn image_id(manifest_bytes: &[u8]) -> Digest {
    sha384(&[LABEL_IMAGE, manifest_bytes])
}

pub fn artifact_hash(artifact_bytes: &[u8]) -> Digest {
    sha384(&[LABEL_ARTIFACT, artifact_bytes])
}

pub fn input_hash(input_bytes: &[u8], seed: &[u8; 32]) -> Digest {
    let len = (input_bytes.len() as u64).to_be_bytes();
    sha384(&[LABEL_INPUT, &len, input_bytes, seed])
}

pub fn output_hash(output_bytes: &[u8]) -> Digest {
    let len = (output_bytes.len() as u64).to_be_bytes();
    sha384(&[LABEL_OUTPUT, &len, output_bytes])
}

/// `SHA-384(canonical_json(outbound_requests))` — no domain label (§3.3).
pub fn outbound_requests_digest(canonical_json: &[u8]) -> Digest {
    sha384(&[canonical_json])
}

pub fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push(HEX[(b >> 4) as usize] as char);
        s.push(HEX[(b & 15) as usize] as char);
    }
    s
}

pub fn hex_decode(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) || !s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
        return None;
    }
    let mut out = Vec::with_capacity(s.len() / 2);
    for pair in s.as_bytes().chunks(2) {
        let hi = (pair[0] as char).to_digit(16)? as u8;
        let lo = (pair[1] as char).to_digit(16)? as u8;
        out.push((hi << 4) | lo);
    }
    Some(out)
}

/// A 96-lowercase-hex digest field.
pub fn is_digest_hex(s: &str) -> bool {
    s.len() == 96 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
