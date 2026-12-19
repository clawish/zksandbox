use std::fs;
use std::path::PathBuf;

use zkvm_receipt::artifact::Artifact;
use zkvm_receipt::canonical::{self, Json};
use zkvm_receipt::hash;

use zkvm_registry::{
    validate_entry, ImageRegistry, RegisterImage, CLOSED_SLOTS, PINNED_HASH_PROFILE,
};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..").canonicalize().unwrap()
}

fn manifest(which: &str) -> Vec<u8> {
    fs::read(repo_root().join(format!("images/{which}/manifest.json"))).unwrap()
}

fn image_id(bytes: &[u8]) -> String {
    hash::hex_encode(&hash::image_id(bytes))
}

fn make_template(manifest_bytes: &[u8]) -> Vec<u8> {
    let m = canonical::parse_canonical(manifest_bytes).unwrap();
    let image_id = image_id(manifest_bytes);
    let backend = m.get("backend").unwrap().get("id").unwrap().as_str().unwrap().to_string();
    let language = m.get("language").unwrap().get("id").unwrap().as_str().unwrap().to_string();
    let payload = Vec::new();
    let payload_sha384 = hash::hex_encode(&{
        use sha2::{Digest, Sha384};
        let d = Sha384::digest(&payload);
        let mut out = [0u8; 48];
        out.copy_from_slice(&d);
        out
    });
    let meta = Json::Object(vec![
        ("backend".into(), Json::Str(backend)),
        ("language".into(), Json::Str(language)),
        ("compiler_image".into(), Json::Str("0".repeat(96))),
        ("image_id".into(), Json::Str(image_id)),
        ("payload_len".into(), Json::Number("0".into())),
        ("payload_sha384".into(), Json::Str(payload_sha384)),
    ]);
    let meta_bytes = canonical::to_canonical(&meta);
    let mut out = Vec::new();
    out.extend_from_slice(b"ZKSBART\x01");
    out.extend_from_slice(&1u16.to_be_bytes());
    out.extend_from_slice(&(meta_bytes.len() as u16).to_be_bytes());
    out.extend_from_slice(&meta_bytes);
    out.extend_from_slice(&payload);
    out
}

fn register_input(which: &str) -> RegisterImage {
    let mb = manifest(which);
    RegisterImage {
        image_id: image_id(&mb),
        artifact_template: make_template(&mb),
        manifest_bytes: mb,
        verifier_binding: "test-verifier".into(),
    }
}

#[test]
fn registers_both_production_manifests_and_immutable_entries() {
    let reg = ImageRegistry::new();
    let a24 = reg.register(register_input("js-v1")).unwrap();
    let a20 = reg.register(register_input("js-v1-a20")).unwrap();
    assert_eq!(a24.image_id, "9521af613e246275c229434cfc5f350e1398a6a3f77c70da955be3488509592eec31b21386f4d55a9980f150407d9b91");
    assert_eq!(a20.image_id, "721817240212adf4e2ad230173a1a95d9268791d79f0aba2117ca589b84c93bf798a0bbb8fa69695756e9d65e976b200");
    assert_eq!(a24.ram_log_words(), 24);
    assert_eq!(a20.ram_log_words(), 20);
    assert_eq!(a24.limits().max_image_memory_bytes, 100663296);
    assert_eq!(a20.limits().max_image_memory_bytes, 4194304);
    assert_eq!(a24.precompiles(), ["mul64".to_string(), "divrem64".to_string()]);
    assert_eq!(a24.manifest.backend.pcs, "ligerito");
    assert_eq!(a24.manifest.backend.pcs_profile, "provable-120");
    assert_eq!(a24.manifest.backend.hash_profile, PINNED_HASH_PROFILE);
    assert_eq!(a24.manifest.slots, CLOSED_SLOTS.iter().map(|s| s.to_string()).collect::<Vec<_>>());
    assert_eq!(reg.len(), 2);
    // Duplicate registration does not mutate or replace the immutable entry.
    let dup = reg.register(register_input("js-v1"));
    assert!(dup.is_err());
    assert_eq!(dup.unwrap_err().rule_id(), "IO-B7");
    // Remove returns the exact immutable entry snapshot.
    let removed = reg.remove(&a20.image_id).unwrap();
    assert_eq!(removed, a20);
    assert!(!reg.contains(&a20.image_id));
    assert!(reg.contains(&a24.image_id));
    assert_eq!(reg.len(), 1);
}

#[test]
fn rejects_manifest_self_hash_profile_language_limits_and_template_mismatch() {
    // Self-hash mismatch -> IO-B7.
    let mut inp = register_input("js-v1");
    inp.image_id = "0".repeat(96);
    let e = validate_entry(inp).unwrap_err();
    assert_eq!(e.rule_id(), "IO-B7");

    // Pinned profile mismatch -> IO-B8.
    let mb = manifest("js-v1");
    let text = String::from_utf8(mb.clone()).unwrap();
    let bad = text.replace("\"pcs_profile\":\"provable-120\"", "\"pcs_profile\":\"test\"").into_bytes();
    // Keep manifest image_id key equal to the mutated bytes' self-hash.
    let bad_id = image_id(&bad);
    let e = validate_entry(RegisterImage {
        image_id: bad_id,
        artifact_template: make_template(&bad),
        manifest_bytes: bad,
        verifier_binding: "test".into(),
    }).unwrap_err();
    assert_eq!(e.rule_id(), "IO-B8");

    // Unsupported language spec version -> IO-B4.
    let bad_lang = text.replace("\"spec_version\":\"1.0.0\"", "\"spec_version\":\"2.0.0\"").into_bytes();
    let bad_lang_id = image_id(&bad_lang);
    let e = validate_entry(RegisterImage {
        image_id: bad_lang_id,
        artifact_template: make_template(&bad_lang),
        manifest_bytes: bad_lang,
        verifier_binding: "test".into(),
    }).unwrap_err();
    assert_eq!(e.rule_id(), "IO-B4");

    // Limit coherence max_image_memory_bytes > 2^(A+3) -> IO-B5.
    let bad_lim = text.replace("\"max_image_memory_bytes\":100663296", "\"max_image_memory_bytes\":1073741825").into_bytes();
    let bad_lim_id = image_id(&bad_lim);
    let e = validate_entry(RegisterImage {
        image_id: bad_lim_id,
        artifact_template: make_template(&bad_lim),
        manifest_bytes: bad_lim,
        verifier_binding: "test".into(),
    }).unwrap_err();
    assert_eq!(e.rule_id(), "IO-B5");

    // Artifact template meta.image_id mismatch -> IO-B7.
    let mut inp = register_input("js-v1");
    // Rebuild with A20 image id in meta while keeping A24 manifest.
    inp.artifact_template = make_template(&manifest("js-v1-a20"));
    let e = validate_entry(inp).unwrap_err();
    assert_eq!(e.rule_id(), "IO-B7");

    // Malformed template -> IO-B7.
    let mut inp = register_input("js-v1");
    inp.artifact_template = b"not an artifact".to_vec();
    let e = validate_entry(inp).unwrap_err();
    assert_eq!(e.rule_id(), "IO-B7");

    // Stored template parses cleanly.
    let inp = register_input("js-v1");
    let parsed = Artifact::parse(&inp.artifact_template).unwrap();
    assert_eq!(parsed.image_id, inp.image_id);
}
