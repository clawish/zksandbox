use std::fs;
use std::path::PathBuf;

use zkvm_receipt::hash;
use zkvm_registry::dispatch::ReceiptVerifier;
use zkvm_registry::{ImageRegistry, RegisterImage};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..").canonicalize().unwrap()
}

fn fixture(name: &str) -> PathBuf {
    repo_root().join("verifier/fixtures").join(name)
}

#[test]
fn backend_adapter_dispatches_real_v01_receipt_and_execute_path() {
    let manifest = fs::read(fixture("v01/manifest.json")).unwrap();
    let artifact = fs::read(fixture("v01/artifact.bin")).unwrap();
    let receipt = fs::read(fixture("v01/receipt.json")).unwrap();
    let output = fs::read(fixture("v01/output.bin")).unwrap();
    let region = fs::read(fixture("v01/region.bin")).unwrap();
    let image_id = hash::hex_encode(&hash::image_id(&manifest));

    let reg = ImageRegistry::new();
    let entry = reg
        .register(RegisterImage {
            image_id: image_id.clone(),
            manifest_bytes: manifest,
            artifact_template: artifact.clone(),
            verifier_binding: "zkvm-backend-rv64i".into(),
        })
        .unwrap();

    // Prove-path prepare uses entry vk/A from the artifact's meta.image_id and
    // the real backend executes the bound region without proof-time cost.
    let plan = reg.prepare_prove(&artifact, &region).unwrap();
    assert_eq!(plan.entry.image_id, image_id);
    assert_eq!(plan.entry.ram_log_words(), 20);
    let executed = zkvm_backend::registry::execute_plan(&plan).unwrap();
    assert_eq!(executed.exit_code, 0);
    assert_eq!(executed.output.len(), 15); // v2 attested envelope: outbound_len(0)+outbound+result(hello)

    // Real verify adapter resolves the entry by receipt image_id and verifies
    // the fixture under exactly that entry's manifest/vk.
    let verifier = zkvm_backend::registry::BackendReceiptVerifier;
    let verified = reg
        .verify(&receipt, &artifact, &output, &region, &verifier)
        .unwrap();
    assert_eq!(verified.image_id, image_id);

    // Tampered output rejects VR-B6 through the adapter.
    let mut bad_output = output.clone();
    bad_output.push(b'!');
    let e = reg
        .verify(&receipt, &artifact, &bad_output, &region, &verifier)
        .unwrap_err();
    assert_eq!(e.rule_id(), "VR-B6");

    // Unknown receipt image rejects VR-B3 before any verifier work.
    let other_id = "f".repeat(96);
    let bad_receipt = String::from_utf8(receipt.clone())
        .unwrap()
        .replace(&image_id, &other_id)
        .into_bytes();
    let e = reg
        .verify(&bad_receipt, &artifact, &output, &region, &verifier)
        .unwrap_err();
    assert_eq!(e.rule_id(), "VR-B3");

    // Direct adapter still uses supplied entry only.
    assert!(verifier
        .verify(&entry, &receipt, &artifact, &output, &region)
        .is_ok());
}
