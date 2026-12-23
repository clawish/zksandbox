//! F-49b adversarial backend registry-adapter verify tests (malformed receipt/
//! artifact/region bytes reject deterministically with pinned rule IDs).

use std::path::PathBuf;
use zkvm_backend::registry::{verify_entry, verify_entry_with_policy};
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

    // Valid fixture (T=64 -> log_t=6): the minimum-size proof must be accepted
    // by the registry adapter (wasm/host verifier minimum is log_t=6).
    let ok = verify_entry(&entry, &receipt, &artifact, &output, &region)
        .expect("valid T=64 fixture receipt must verify through registry adapter");
    assert_eq!(ok.v, 2);
    assert!(verify_entry_with_policy(&entry, &receipt, &artifact, &output, &region, Some(64)).is_ok());
    let policy_err = verify_entry_with_policy(&entry, &receipt, &artifact, &output, &region, Some(63))
        .expect_err("policy cap below T=64 must refuse");
    assert_eq!(policy_err.rule, "POLICY-T");

    let mut bad_id = receipt.clone();
    let text = String::from_utf8(bad_id.clone()).unwrap();
    let pos = text.find("\"image_id\":\"").unwrap() + 12;
    let mut t = text.clone();
    let ch = if text.as_bytes()[pos] == b'0' { '1' } else { '0' };
    t.replace_range(pos..pos + 1, &ch.to_string());
    bad_id = t.into_bytes();

    let cases: Vec<(&str, Vec<u8>, Vec<u8>, Vec<u8>, Vec<u8>, &str)> = vec![
        ("receipt_v1", replace_once(&receipt, "\"v\":2", "\"v\":1"), artifact.clone(), output.clone(), region.clone(), "VR-B4"),
        ("receipt_truncated", receipt[..receipt.len() / 2].to_vec(), artifact.clone(), output.clone(), region.clone(), "VR-B2"),
        ("receipt_bad_top", replacement_json_field(&receipt, "\"output_hash\":", "null"), artifact.clone(), output.clone(), region.clone(), "VR-B2"),
        ("receipt_bad_image_id", bad_id, artifact.clone(), output.clone(), region.clone(), "VR-B3"),
        ("artifact_extra", receipt.clone(), [artifact.clone(), vec![0x00]].concat(), output.clone(), region.clone(), "VR-B2"),
        ("region_truncated", receipt.clone(), artifact.clone(), output.clone(), region[..region.len() - 1].to_vec(), "VR-B1"),
        ("output_extra", receipt.clone(), artifact.clone(), [output.clone(), b"!".to_vec()].concat(), region.clone(), "VR-B6"),
    ];
    for (i, (name, r, a, o, g, want)) in cases.iter().enumerate() {
        let res = verify_entry(&entry, r, a, o, g);
        let err = res.expect_err(name);
        assert_eq!(err.rule, *want, "case {i} {name}: {err}");
    }

    // A malformed artifact supplied with a valid receipt is always a reject
    // (never OK), and a different registry entry/key does not verify it.
    assert!(verify_entry(&entry, &receipt, b"not-an-artifact", &output, &region).is_err());
    assert!(verify_entry(&entry, &receipt, &artifact, &output, b"bad-region").is_err());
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
