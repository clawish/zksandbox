//! F-49b adversarial manifest/artifact/region/receipt tests for the registry and
//! receipt boundary. Deterministic, bounded seeded fuzz + explicit reject rules.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;

use zkvm_receipt::artifact::Artifact;
use zkvm_receipt::canonical;
use zkvm_receipt::region::InputRegion;
use zkvm_receipt::Receipt;
use zkvm_registry::{parse_and_validate_manifest, validate_entry, RegisterImage};

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: usize) -> usize { (self.next() as usize) % n }
    fn byte(&mut self) -> u8 { self.next() as u8 }
}

fn fixture(name: &str) -> Vec<u8> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../verifier/fixtures");
    std::fs::read(root.join(name)).unwrap()
}

fn manifest_bytes() -> Vec<u8> { fixture("v01/manifest.json") }
fn artifact_bytes() -> Vec<u8> { fixture("v01/artifact.bin") }
fn region_bytes() -> Vec<u8> { fixture("v01/region.bin") }
fn receipt_bytes() -> Vec<u8> { fixture("v01/receipt.json") }

fn replace_once(bytes: &[u8], from: &str, to: &str) -> Vec<u8> {
    let text = String::from_utf8(bytes.to_vec()).unwrap();
    let Some(pos) = text.find(from) else { panic!("fixture missing {from:?}") };
    let mut out = text[..pos].to_string();
    out.push_str(to);
    out.push_str(&text[pos + from.len()..]);
    out.into_bytes()
}

#[test]
fn f49_manifest_rules_and_artifact_region_boundaries() {
    let manifest = manifest_bytes();
    let parsed = parse_and_validate_manifest(&manifest).expect("valid fixture manifest");
    assert_eq!(parsed.backend.id, "rv64im");
    assert_eq!(parsed.backend.ram_log_words, 20);

    let cases: Vec<(Vec<u8>, &str)> = vec![
        (replace_once(&manifest, "\"v\":1", "\"v\":2"), "IO-B7"),
        (replace_once(&manifest, "\"id\":\"rv64im\"", "\"id\":\"bogus\""), "IO-B4"),
        (replace_once(&manifest, "\"pcs\":\"ligerito\"", "\"pcs\":\"mock\""), "IO-B8"),
        (replace_once(&manifest, "\"pcs_profile\":\"provable-120\"", "\"pcs_profile\":\"test\""), "IO-B8"),
        (replace_once(&manifest, "\"hash_profile\":\"sha384\"", "\"hash_profile\":\"sha256\""), "IO-B8"),
        (replace_once(&manifest, "\"ram_log_words\":20", "\"ram_log_words\":29"), "IO-B8"),
        (replace_once(&manifest, "\"max_image_memory_bytes\":4194304", "\"max_image_memory_bytes\":0"), "IO-B5"),
        (replace_once(&manifest, "\"max_call_depth\":1024", "\"max_call_depth\":4294967296"), "IO-B5"),
        (replace_once(&manifest, "\"max_image_memory_bytes\":4194304", "\"max_image_memory_bytes\":8388609"), "IO-B5"),
        (replace_once(&manifest, "\"output.write\"", "\"evil.write\""), "IO-B7"),
        (b"{}".to_vec(), "IO-B7"),
        (b"[]".to_vec(), "IO-B7"),
        (b"{\"v\":1}".to_vec(), "IO-B7"),
        (vec![0xff, 0xfe, 0x00], "IO-B7"),
    ];
    for (i, (bytes, want)) in cases.iter().enumerate() {
        let r = catch_unwind(AssertUnwindSafe(|| parse_and_validate_manifest(bytes)))
            .unwrap_or_else(|_| panic!("manifest case {i} panicked"));
        let err = r.expect_err("malformed manifest accepted");
        assert_eq!(err.rule_id(), *want, "case {i}: {err}");
    }

    // Registry entry validation also checks image_id self-hash and artifact meta pairing.
    let img_id = zkvm_receipt::hash::hex_encode(&zkvm_receipt::hash::image_id(&manifest));
    let good = RegisterImage {
        image_id: img_id.clone(),
        manifest_bytes: manifest.clone(),
        artifact_template: artifact_bytes(),
        verifier_binding: "v01".into(),
    };
    assert!(validate_entry(good.clone()).is_ok());
    let mut bad_id = good.clone();
    bad_id.image_id = "00".repeat(48);
    assert_eq!(validate_entry(bad_id).unwrap_err().rule_id(), "IO-B7");
    let mut bad_art = good.clone();
    bad_art.artifact_template = artifact_bytes()[..artifact_bytes().len() - 1].to_vec();
    assert_eq!(validate_entry(bad_art).unwrap_err().rule_id(), "IO-B7");
    let mut bad_binding = good.clone();
    bad_binding.verifier_binding.clear();
    assert_eq!(validate_entry(bad_binding).unwrap_err().rule_id(), "IO-B7");

    // Artifact parser: truncation/header/meta/length/payload boundaries.
    let art = artifact_bytes();
    for len in [0usize, 1, 8, 11, 12, 13, art.len() - 1] {
        assert!(Artifact::parse(&art[..len.min(art.len())]).is_err(), "artifact trunc {len}");
    }
    for pos in [0usize, 7, 8, 9, 10, 11] {
        let mut b = art.clone();
        b[pos] ^= 0xff;
        assert!(Artifact::parse(&b).is_err(), "artifact header mutation {pos}");
    }
    let mut b = art.clone();
    b[10..12].copy_from_slice(&u16::MAX.to_le_bytes());
    assert!(Artifact::parse(&b).is_err());
    let mut b2 = art.clone();
    b2.push(0);
    assert!(Artifact::parse(&b2).is_err(), "artifact payload length mismatch");
    let mut b3 = art.clone();
    b3.extend_from_slice(&[0xff; 2]);
    assert!(Artifact::parse(&b3).is_err());

    // Input region parser: truncation, overflow lengths, trailing bytes.
    let region = region_bytes();
    for len in [0usize, 1, 7, 8, 15, region.len() - 1] {
        assert!(InputRegion::parse(&region[..len.min(region.len())]).is_err(), "region trunc {len}");
    }
    let mut r = region.clone();
    r.extend_from_slice(b"x");
    assert!(InputRegion::parse(&r).is_err());
    let mut r2 = region.clone();
    r2[0..8].copy_from_slice(&u64::MAX.to_be_bytes());
    assert!(InputRegion::parse(&r2).is_err());
    let mut r3 = region.clone();
    let art_len = u64::from_be_bytes(region[0..8].try_into().unwrap()) as usize;
    r3[8 + art_len..8 + art_len + 8].copy_from_slice(&u64::MAX.to_be_bytes());
    assert!(InputRegion::parse(&r3).is_err());

    // Receipt canonical parser: malformed fields/types/order/truncation reject.
    let rec = receipt_bytes();
    for len in [0usize, 1, 8, rec.len() / 2, rec.len() - 1] {
        assert!(Receipt::parse_canonical(&rec[..len.min(rec.len())]).is_err(), "receipt trunc {len}");
    }
    let mut rec_ws = rec.clone();
    let pos = rec_ws.iter().position(|&b| b == b':').unwrap();
    rec_ws.insert(pos + 1, b' ');
    assert!(Receipt::parse_canonical(&rec_ws).is_err());
    let mut rec_extra = rec.clone();
    let end = rec_extra.len() - 1;
    rec_extra.splice(end..end, b",\"extra\":1".iter().copied());
    assert!(Receipt::parse_canonical(&rec_extra).is_err());
}

#[test]
fn f49_manifest_artifact_region_receipt_seeded_fuzz_no_panic_deterministic() {
    let manifest = manifest_bytes();
    let receipt = receipt_bytes();
    let artifact = artifact_bytes();
    let region = region_bytes();
    let mut rng = Rng(0xF49B_2001);
    for trial in 0..200 {
        let base = match trial % 4 {
            0 => &manifest,
            1 => &receipt,
            2 => &artifact,
            _ => &region,
        };
        let mut buf = base.clone();
        if trial % 9 == 0 {
            buf = (0..rng.below(512)).map(|_| rng.byte()).collect();
        } else {
            let flips = 1 + rng.below(5);
            for _ in 0..flips {
                if buf.is_empty() { break; }
                let p = rng.below(buf.len());
                buf[p] ^= 1 << rng.below(8);
            }
            if trial % 7 == 0 && !buf.is_empty() {
                let cut = rng.below(buf.len());
                buf.truncate(cut);
            }
        }
        let b2 = buf.clone();
        let run = || {
            let m = parse_and_validate_manifest(&b2).is_ok();
            let a = Artifact::parse(&b2).is_ok();
            let r = InputRegion::parse(&b2).is_ok();
            let c = Receipt::parse_canonical(&b2).is_ok();
            let j = canonical::parse_canonical(&b2).is_ok();
            (m, a, r, c, j)
        };
        let r1 = catch_unwind(AssertUnwindSafe(run))
            .unwrap_or_else(|_| panic!("parser panic on fuzz trial {trial}"));
        let r2 = catch_unwind(AssertUnwindSafe(run))
            .unwrap_or_else(|_| panic!("parser panic on second fuzz trial {trial}"));
        assert_eq!(r1, r2, "nondeterministic result on trial {trial}");
    }
}
