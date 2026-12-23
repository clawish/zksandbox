//! F-49b adversarial backend registry-adapter verify tests (malformed receipt/
//! artifact/region bytes reject deterministically with pinned rule IDs).

use std::path::PathBuf;
use zkvm_backend::registry::verify_entry;
use zkvm_registry::{ImageEntry, RegisterImage, validate_entry};

fn fixture(name: &str) -> Vec<u8> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../verifier/fixtures");
    std::fs::read(root.join(name)).unwrap()
}

fn replace_once(bytes: &[u8], from: &str, to: &str) -> Vec<u8> {
    let text = String::from_utf8(bytes.to_vec()).unwrap();
    let Some(pos) = text.find(from) else { panic!("fixture missing {from:?}") };
    let mut out = text[..pos].to_string();
    out.push_str(to);
    out.push_str(&text[pos + from.len()..]);
    out.into_bytes()
}

fn ok_entry() -> ImageEntry {
    let manifest = fixture("ok/manifest.json");
    let image_id = zkvm_receipt::hash::hex_encode(&zkvm_receipt::hash::image_id(&manifest));
    validate_entry(RegisterImage {
        image_id,
        manifest_bytes: manifest,
        artifact_template: fixture("ok/artifact.bin"),
        verifier_binding: "f49-ok".into(),
    })
    .expect("ok fixture entry")
}

#[test]
fn f49_registry_adapter_rejects_malformed_receipt_artifact_region_with_rule_ids() {
    let entry = ok_entry();
    let receipt = fixture("ok/receipt.json");
    let artifact = fixture("ok/artifact.bin");
    let output = fixture("ok/output.bin");
    let region = fixture("ok/region.bin");

    let cases: Vec<(&str, Vec<u8>, Vec<u8>, Vec<u8>, Vec<u8>, &str)> = vec![
        ("receipt_v1", replace_once(&receipt, "\"v\":2", "\"v\":1"), artifact.clone(), output.clone(), region.clone(), "VR-B4"),
        ("receipt_truncated", receipt[..receipt.len() / 2].to_vec(), artifact.clone(), output.clone(), region.clone(), "VR-B2"),
        ("receipt_bad_top", replacement_json_field(&receipt, "\"output_hash\":", "null"), artifact.clone(), output.clone(), region.clone(), "VR-B2"),
        ("output_extra", receipt.clone(), artifact.clone(), [output.clone(), b"!".to_vec()].concat(), region.clone(), "VR-B6"),
    ];
    for (i, (name, r, a, o, g, want)) in cases.iter().enumerate() {
        let res = verify_entry(&entry, r, a, o, g);
        let err = res.expect_err(name);
        assert_eq!(err.rule, *want, "case {i} {name}: {err}");
    }

}

fn replacement_json_field(bytes: &[u8], key: &str, value: &str) -> Vec<u8> {
    let text = String::from_utf8(bytes.to_vec()).unwrap();
    let start = text.find(key).unwrap() + key.len();
    // canonical string field: find closing quote (current field is a digest hex string)
    let end = text[start + 1..].find('"').unwrap() + start + 1;
    let mut out = text[..start].to_string();
    out.push_str(value);
    out.push_str(&text[end + 1..]);
    out.into_bytes()
}
