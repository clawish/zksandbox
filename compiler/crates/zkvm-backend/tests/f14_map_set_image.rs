use std::fs;
use std::path::PathBuf;

use zkvm_receipt::canonical::{self, Json};
use zkvm_receipt::hash;
use zkvm_receipt::region::InputRegion;
use zkvm_registry::{ImageRegistry, RegisterImage};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..").canonicalize().unwrap()
}

fn make_template(manifest_bytes: &[u8]) -> Vec<u8> {
    let m = canonical::parse_canonical(manifest_bytes).unwrap();
    let id = hash::hex_encode(&hash::image_id(manifest_bytes));
    let meta = Json::Object(vec![
        ("backend".into(), Json::Str("rv64i".into())),
        ("language".into(), Json::Str("js".into())),
        ("compiler_image".into(), Json::Str("0".repeat(96))),
        ("image_id".into(), Json::Str(id)),
        ("payload_len".into(), Json::Number("0".into())),
        ("payload_sha384".into(), Json::Str("0".repeat(96))),
    ]);
    let meta_bytes = canonical::to_canonical(&meta);
    assert_eq!(m.get("backend").unwrap().get("id").unwrap().as_str(), Some("rv64i"));
    let mut out = Vec::new();
    out.extend_from_slice(b"ZKSBART\x01");
    out.extend_from_slice(&1u16.to_be_bytes());
    out.extend_from_slice(&(meta_bytes.len() as u16).to_be_bytes());
    out.extend_from_slice(&meta_bytes);
    out
}

#[test]
fn map_set_2_0_manifest_registers_and_dispatches_alongside_v1_image() {
    let manifest_path = repo_root().join("images/js-v1-map-set/manifest.json");
    let v2_manifest = fs::read(&manifest_path).unwrap();
    let manifest_json = canonical::parse_canonical(&v2_manifest).unwrap();
    let lang = manifest_json.get("language").unwrap();
    assert_eq!(lang.get("spec_version").unwrap().as_str(), Some("2.0.0"));
    let exts: Vec<String> = lang.get("extensions").unwrap().as_array().unwrap()
        .iter().map(|v| v.as_str().unwrap().to_string()).collect();
    assert_eq!(exts, vec!["map-set".to_string()]);
    let v2_id = hash::hex_encode(&hash::image_id(&v2_manifest));
    assert_eq!(v2_id, "828af588916aea6ce6c696142c26e3420e9cc800cded7df599659aad925013c22a6f807784aa694a9fa620402f37d0db");
    let v2_template = make_template(&v2_manifest);

    let v01_dir = repo_root().join("verifier/fixtures/v01");
    let v20_manifest = fs::read(v01_dir.join("manifest.json")).unwrap();
    let v20_artifact = fs::read(v01_dir.join("artifact.bin")).unwrap();
    let receipt = fs::read(v01_dir.join("receipt.json")).unwrap();
    let output = fs::read(v01_dir.join("output.bin")).unwrap();
    let region = fs::read(v01_dir.join("region.bin")).unwrap();
    let v20_id = hash::hex_encode(&hash::image_id(&v20_manifest));

    let reg = ImageRegistry::new();
    let e2 = reg.register(RegisterImage {
        image_id: v2_id.clone(),
        manifest_bytes: v2_manifest,
        artifact_template: v2_template.clone(),
        verifier_binding: "zkvm-backend-rv64i".into(),
    }).unwrap();
    let e1 = reg.register(RegisterImage {
        image_id: v20_id.clone(),
        manifest_bytes: v20_manifest,
        artifact_template: v20_artifact.clone(),
        verifier_binding: "zkvm-backend-rv64i".into(),
    }).unwrap();
    assert_eq!(reg.len(), 2);
    assert_eq!(e2.language.spec_version, "2.0.0");
    assert_eq!(e2.language.extensions, vec!["map-set".to_string()]);
    assert_eq!(e1.language.spec_version, "1.0.0");

    // Compile + prove dispatch resolve the 2.0 map-set image by image_id /
    // artifact meta, while a wrong pairing stays an IO-B7 reject.
    let ct = reg.resolve_compile(&v2_id, 128).unwrap();
    assert_eq!(ct.entry.image_id, v2_id);
    assert_eq!(ct.entry.ram_log_words(), 24);
    let v2_region = InputRegion {
        artifact: v2_template.clone(),
        input: b"".to_vec(),
        seed: [0u8; 32],
        step_limit: 10_000_000,
        run_memory_limit: 67_108_864,
        max_cycles: 1_048_576,
    }.build().unwrap();
    let plan = reg.prepare_prove(&v2_template, &v2_region).unwrap();
    assert_eq!(plan.entry.image_id, v2_id);
    assert_eq!(
        reg.prepare_prove_for_image(&v2_id, &v20_artifact, &region).unwrap_err().rule_id(),
        "IO-B7"
    );

    // Verify dispatch resolves the A=20 v1 receipt to its own entry even while
    // the 2.0 map-set image is registered (never the "current" image).
    let verifier = zkvm_backend::registry::BackendReceiptVerifier;
    let verified = reg.verify(&receipt, &v20_artifact, &output, &region, &verifier).unwrap();
    assert_eq!(verified.image_id, v20_id);
}
