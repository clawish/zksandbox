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
    assert_eq!(a24.image_id, "4004b3f91976d2473becfd12f524abe1610e878697751755c46af37572e0c361a5869491fe6693c90c6551a4d6b9e28a");
    assert_eq!(a20.image_id, "54594194588dbd46f9c66cb831a8bc1d5cbf693efa09a0bb8d46450a91d39671d39f1e9dca94dc008d1beb125f7d36a4");
    assert_eq!(a24.ram_log_words(), 24);
    assert_eq!(a20.ram_log_words(), 20);
    assert_eq!(a24.limits().max_image_memory_bytes, 100663296);
    assert_eq!(a20.limits().max_image_memory_bytes, 4194304);
    assert_eq!(a24.precompiles(), ["mulpair".to_string(), "divrempair".to_string()]);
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
fn current_rv64im_manifest_identity_is_accepted() {
    let mb = fs::read(repo_root().join("verifier/fixtures/ok/manifest.json")).unwrap();
    let m = zkvm_registry::parse_and_validate_manifest(&mb).expect("rv64im fixture manifest");
    assert_eq!(m.backend.id, "rv64im");
    assert_eq!(m.backend.version, "0.2.0");
    assert!(m.precompiles.is_empty());
    assert_eq!(zkvm_registry::SUPPORTED_BACKENDS, &["rv64im"]);
    // Historical pinned rv64i manifest parses for registry history, but is
    // not a current runnable backend id (see zkvm-backend boundary test).
    let legacy = manifest("js-v1-a28");
    let lm = zkvm_registry::parse_and_validate_manifest(&legacy).expect("historical manifest parses");
    assert_eq!(lm.backend.id, "rv64i");
    assert!(zkvm_registry::LEGACY_PARSE_ONLY_BACKENDS.contains(&lm.backend.id.as_str()));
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
    let bad_lang = text.replace("\"spec_version\":\"1.0.0\"", "\"spec_version\":\"3.0.0\"").into_bytes();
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

fn register_manifest_with_image_id(mb: Vec<u8>) -> Result<zkvm_registry::ImageEntry, zkvm_registry::RegistryError> {
    let id = image_id(&mb);
    let tmpl = make_template(&mb);
    validate_entry(RegisterImage { image_id: id, manifest_bytes: mb, artifact_template: tmpl, verifier_binding: "test".into() })
}

#[test]
fn accepts_2_0_0_map_set_manifest_and_rejects_io_b11_extension_forms() {
    // Build 2.0.0 + extensions by textual edit preserving canonical JSON key order.
    let base = String::from_utf8(manifest("js-v1")).unwrap();
    let v2 = base
        .replace("\"spec_version\":\"1.0.0\"", "\"spec_version\":\"2.0.0\",\"extensions\":[\"map-set\"]")
        .into_bytes();
    let entry = register_manifest_with_image_id(v2.clone()).unwrap();
    assert_eq!(entry.language.spec_version, "2.0.0");
    assert_eq!(entry.language.extensions, vec!["map-set".to_string()]);
    assert_ne!(entry.image_id, image_id(&manifest("js-v1")));

    // extensions on 1.0.0 -> IO-B11.
    let bad1 = base.replace("\"spec_version\":\"1.0.0\"", "\"spec_version\":\"1.0.0\",\"extensions\":[\"map-set\"]").into_bytes();
    assert_eq!(register_manifest_with_image_id(bad1).unwrap_err().rule_id(), "IO-B11");

    // unknown id -> IO-B11.
    let bad2 = base.replace("\"spec_version\":\"1.0.0\"", "\"spec_version\":\"2.0.0\",\"extensions\":[\"bogus\"]").into_bytes();
    assert_eq!(register_manifest_with_image_id(bad2).unwrap_err().rule_id(), "IO-B11");

    // duplicate -> IO-B11.
    let bad3 = base.replace("\"spec_version\":\"1.0.0\"", "\"spec_version\":\"2.0.0\",\"extensions\":[\"map-set\",\"map-set\"]").into_bytes();
    assert_eq!(register_manifest_with_image_id(bad3).unwrap_err().rule_id(), "IO-B11");

    // unsorted -> IO-B11.
    let bad4 = base.replace("\"spec_version\":\"1.0.0\"", "\"spec_version\":\"2.0.0\",\"extensions\":[\"map-set\",\"bigint\"]").into_bytes();
    assert_eq!(register_manifest_with_image_id(bad4).unwrap_err().rule_id(), "IO-B11");

    // libm active without top-level libm -> IO-B11.
    let bad5 = base.replace("\"spec_version\":\"1.0.0\"", "\"spec_version\":\"2.0.0\",\"extensions\":[\"libm\"]").into_bytes();
    assert_eq!(register_manifest_with_image_id(bad5).unwrap_err().rule_id(), "IO-B11");

    // gc active without allocator gc fields -> IO-B11.
    let bad6 = base.replace("\"spec_version\":\"1.0.0\"", "\"spec_version\":\"2.0.0\",\"extensions\":[\"gc\"]").into_bytes();
    assert_eq!(register_manifest_with_image_id(bad6).unwrap_err().rule_id(), "IO-B11");
}

#[test]
fn rv64im_precompile_menu_admits_mulpair_and_divrempair() {
    let raw = fs::read(repo_root().join("verifier/fixtures/ok/manifest.json")).unwrap();
    let text = String::from_utf8(raw).unwrap();
    for menu in [
        vec!["mulpair"],
        vec!["divrempair"],
        vec!["mulpair", "divrempair"],
    ] {
        let encoded = menu.iter().map(|s| format!("\"{s}\"")).collect::<Vec<_>>().join(",");
        let with_menu = text.replace("\"precompiles\":[]", &format!("\"precompiles\":[{encoded}]"));
        let m = zkvm_registry::parse_and_validate_manifest(with_menu.as_bytes())
            .unwrap_or_else(|e| panic!("rv64im menu {menu:?}: {e:?}"));
        assert_eq!(m.precompiles, menu.iter().map(|s| s.to_string()).collect::<Vec<_>>());
    }
    for bad_name in ["mul64", "divrem64", "unknown"] {
        let bad = text.replace("\"precompiles\":[]", &format!("\"precompiles\":[\"{bad_name}\"]"));
        let e = zkvm_registry::parse_and_validate_manifest(bad.as_bytes()).unwrap_err();
        assert_eq!(e.rule_id(), "IO-B7", "rejected rv64im menu {bad_name}");
    }
    let dup = text.replace("\"precompiles\":[]", "\"precompiles\":[\"mulpair\",\"mulpair\"]");
    assert_eq!(zkvm_registry::parse_and_validate_manifest(dup.as_bytes()).unwrap_err().rule_id(), "IO-B7");
}
