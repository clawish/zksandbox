//! F-19c end-to-end registry evidence: two real image manifests registered at
//! once, per-run dispatch, wrong-pairing/unknown-image rejects, hot removal
//! with an in-flight run, old-receipt verification under a pinned entry, and
//! the shipping F-08 verifier.wasm invoked with the registry-selected manifest.

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use zkvm_receipt::canonical::{self, Json};
use zkvm_receipt::hash;
use zkvm_receipt::region::InputRegion;
use zkvm_receipt::Receipt;
use zkvm_registry::dispatch::{ReceiptVerifier, VerifyReject};
use zkvm_registry::{ImageEntry, ImageRegistry, RegisterImage};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..").canonicalize().unwrap()
}

fn fixture(name: &str) -> PathBuf {
    repo_root().join("verifier/fixtures").join(name)
}

fn image_id(manifest: &[u8]) -> String {
    hash::hex_encode(&hash::image_id(manifest))
}

/// Build a minimal valid §3.2 artifact envelope carrying `image_id` (payload
/// empty; used as the placeholder A=24 artifact template in this dispatch test).
fn make_artifact_template(manifest_bytes: &[u8]) -> Vec<u8> {
    let m = canonical::parse_canonical(manifest_bytes).unwrap();
    let id = image_id(manifest_bytes);
    let backend = m.get("backend").unwrap().get("id").unwrap().as_str().unwrap().to_string();
    let language = m.get("language").unwrap().get("id").unwrap().as_str().unwrap().to_string();
    let meta = Json::Object(vec![
        ("backend".into(), Json::Str(backend)),
        ("language".into(), Json::Str(language)),
        ("compiler_image".into(), Json::Str("0".repeat(96))),
        ("image_id".into(), Json::Str(id)),
        ("payload_len".into(), Json::Number("0".into())),
        ("payload_sha384".into(), Json::Str("0".repeat(96))),
    ]);
    let meta_bytes = canonical::to_canonical(&meta);
    let mut out = Vec::new();
    out.extend_from_slice(b"ZKSBART\x01");
    out.extend_from_slice(&1u16.to_be_bytes());
    out.extend_from_slice(&(meta_bytes.len() as u16).to_be_bytes());
    out.extend_from_slice(&meta_bytes);
    out
}

fn make_region(artifact: &[u8], mem: u64) -> Vec<u8> {
    InputRegion {
        artifact: artifact.to_vec(),
        input: b"".to_vec(),
        seed: [0u8; 32],
        step_limit: 10_000_000,
        run_memory_limit: mem,
        max_cycles: 1_048_576,
    }
    .build()
    .unwrap()
}

fn static_code(code: &str) -> &'static str {
    match code {
        "OK" => "OK",
        "VR-B1" => "VR-B1",
        "VR-B2" => "VR-B2",
        "VR-B3" => "VR-B3",
        "VR-B4" => "VR-B4",
        "VR-B5" => "VR-B5",
        "VR-B6" => "VR-B6",
        "VR-B7" => "VR-B7",
        "VR-B8" => "VR-B8",
        "VR-B9" => "VR-B9",
        "IO-B8" => "IO-B8",
        _ => "MALFORMED",
    }
}

/// ReceiptVerifier binding that invokes the shipping F-08 verifier.wasm through
/// Node with the *registry-selected* entry manifest (never a global manifest).
struct F08WasmVerifier {
    calls: AtomicUsize,
}

impl ReceiptVerifier for F08WasmVerifier {
    fn verify(
        &self,
        entry: &ImageEntry,
        receipt: &[u8],
        artifact: &[u8],
        output: &[u8],
        region: &[u8],
    ) -> Result<Receipt, VerifyReject> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "f19-f08-{}-{}",
            std::process::id(),
            self.calls.load(Ordering::SeqCst)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let files = [
            ("manifest.json", entry.manifest_bytes()),
            ("receipt.json", receipt),
            ("artifact.bin", artifact),
            ("output.bin", output),
            ("region.bin", region),
        ];
        for (name, bytes) in files {
            fs::write(dir.join(name), bytes).unwrap();
        }
        let script = r#"
import fs from 'node:fs';
import path from 'node:path';
import { pathToFileURL } from 'node:url';
const { instantiateVerifier } = await import(pathToFileURL(process.env.F19_VERIFIER_MJS).href);
const d = process.env.F19_DIR;
const wasm = fs.readFileSync(process.env.F19_VERIFIER_WASM);
const v = await instantiateVerifier(new Uint8Array(wasm));
const r = v.verify({
  manifest: fs.readFileSync(path.join(d, 'manifest.json')),
  receipt: fs.readFileSync(path.join(d, 'receipt.json')),
  artifact: fs.readFileSync(path.join(d, 'artifact.bin')),
  output: fs.readFileSync(path.join(d, 'output.bin')),
  region: fs.readFileSync(path.join(d, 'region.bin')),
});
process.stdout.write(r.ok ? 'OK' : `${r.code}\t${r.message}`);
"#;
        let out = Command::new("node")
            .args(["--input-type=module", "-e", script])
            .env("F19_DIR", &dir)
            .env("F19_VERIFIER_MJS", repo_root().join("verifier/verifier.mjs"))
            .env("F19_VERIFIER_WASM", repo_root().join("verifier/verifier.wasm"))
            .output()
            .expect("node must be available for the F-08 wasm adapter test");
        let _ = fs::remove_dir_all(&dir);
        assert!(out.status.success(), "node failed: {}", String::from_utf8_lossy(&out.stderr));
        let stdout = String::from_utf8_lossy(&out.stdout);
        let mut parts = stdout.trim().splitn(2, '\t');
        let code = parts.next().unwrap_or("");
        if code == "OK" {
            return Receipt::parse_canonical(receipt)
                .map_err(|e| VerifyReject::new("VR-B2", e.to_string()));
        }
        Err(VerifyReject::new(
            static_code(code),
            parts.next().unwrap_or("F-08 wasm reject").to_string(),
        ))
    }
}

#[test]
fn two_images_dispatch_f08_verify_hot_remove_and_pairing_rejects() {
    let a24_manifest = fs::read(repo_root().join("images/js-v1/manifest.json")).unwrap();
    let a20_manifest = fs::read(fixture("v01/manifest.json")).unwrap();
    let a20_artifact = fs::read(fixture("v01/artifact.bin")).unwrap();
    let receipt = fs::read(fixture("v01/receipt.json")).unwrap();
    let output = fs::read(fixture("v01/output.bin")).unwrap();
    let region = fs::read(fixture("v01/region.bin")).unwrap();
    let a24_id = image_id(&a24_manifest);
    let a20_id = image_id(&a20_manifest);
    assert_eq!(a24_id, "e0d715b56304ad0d24648d9c026d6dc4a824570141a8280cefe4e70f156aa1a058b0342599d7476f987cc47b8bc4f0c4");
    assert_eq!(a20_id, "ab8c093f2dde0735e9c749d623143dde5a78dc3d99ff95d6597e9da8f3c5f87d9a005aba335e30237e6d355f8e6ad8b8");

    let reg = Arc::new(ImageRegistry::new());
    let a24_template = make_artifact_template(&a24_manifest);
    let a24 = reg
        .register(RegisterImage {
            image_id: a24_id.clone(),
            manifest_bytes: a24_manifest,
            artifact_template: a24_template.clone(),
            verifier_binding: "f08-wasm-v1".into(),
        })
        .unwrap();
    let a20 = reg
        .register(RegisterImage {
            image_id: a20_id.clone(),
            manifest_bytes: a20_manifest,
            artifact_template: a20_artifact.clone(),
            verifier_binding: "f08-wasm-v1".into(),
        })
        .unwrap();
    assert_eq!(reg.len(), 2);
    assert_ne!(a24.ram_log_words(), a20.ram_log_words());

    // Compile dispatch each by image_id; unknown -> IO-B7.
    assert_eq!(reg.resolve_compile(&a24_id, 64).unwrap().entry.image_id, a24_id);
    assert_eq!(reg.resolve_compile(&a20_id, 64).unwrap().entry.image_id, a20_id);
    assert_eq!(reg.resolve_compile(&"f".repeat(96), 0).unwrap_err().rule_id(), "IO-B7");

    // Prove path: A=20 artifact resolves A=20 entry; wrong image/artifact pairing
    // requested for A=24 rejects IO-B7; run memory ceiling enforces IO-B5.
    let plan = reg.prepare_prove(&a20_artifact, &region).unwrap();
    assert_eq!(plan.entry.image_id, a20_id);
    assert_eq!(plan.entry.ram_log_words(), 20);
    assert_eq!(
        reg.prepare_prove_for_image(&a24_id, &a20_artifact, &region).unwrap_err().rule_id(),
        "IO-B7"
    );
    let a24_region = make_region(&a24_template, 67_108_864);
    let mut over = InputRegion::parse(&a24_region).unwrap();
    // A run limit above the A=24 image's max_image_memory_bytes (100663296).
    over.run_memory_limit = 100_663_297;
    let over_region = over.build().unwrap();
    assert_eq!(
        reg.prepare_prove(&a24_template, &over_region).unwrap_err().rule_id(),
        "IO-B5"
    );

    // F-08 wasm verify resolves receipt image_id to A=20 entry (A=24 also loaded).
    let verifier = F08WasmVerifier { calls: AtomicUsize::new(0) };
    let verified = reg
        .verify(&receipt, &a20_artifact, &output, &region, &verifier)
        .unwrap();
    assert_eq!(verified.image_id, a20_id);
    assert_eq!(verifier.calls.load(Ordering::SeqCst), 1);

    // Tampered output rejects VR-B6 through F-08 wasm.
    let mut bad_out = output.clone();
    bad_out.push(b'!');
    let e = reg.verify(&receipt, &a20_artifact, &bad_out, &region, &verifier).unwrap_err();
    assert_eq!(e.rule_id(), "VR-B6");
    assert_eq!(verifier.calls.load(Ordering::SeqCst), 2);

    // Unknown verify image rejects VR-B3 before invoking any verifier binding.
    let unknown_receipt = String::from_utf8(receipt.clone())
        .unwrap()
        .replace(&a20_id, &"f".repeat(96))
        .into_bytes();
    let e = reg.verify(&unknown_receipt, &a20_artifact, &output, &region, &verifier).unwrap_err();
    assert_eq!(e.rule_id(), "VR-B3");
    assert_eq!(verifier.calls.load(Ordering::SeqCst), 2);

    // Wrong image/artifact pairing on verify rejects before F-08 too.
    let a24_region = make_region(&a24_template, 67_108_864);
    let e = reg.verify(&receipt, &a24_template, &output, &a24_region, &verifier).unwrap_err();
    assert_eq!(e.rule_id(), "VR-B2");
    assert_eq!(verifier.calls.load(Ordering::SeqCst), 2);

    // Hot remove while an in-flight run is prepared: new runs refuse, in-flight
    // completes, old receipt stays verifiable with the pinned entry snapshot.
    let inflight = reg.prepare_prove(&a20_artifact, &region).unwrap();
    let removed = reg.remove(&a20_id).unwrap();
    assert!(!reg.contains(&a20_id));
    assert!(reg.contains(&a24_id));
    assert_eq!(reg.prepare_prove(&a20_artifact, &region).unwrap_err().rule_id(), "IO-B7");
    assert_eq!(reg.resolve_compile(&a20_id, 1).unwrap_err().rule_id(), "IO-B7");
    let executed = zkvm_backend::registry::execute_plan(&inflight).unwrap();
    assert_eq!(executed.exit_code, 0);
    assert_eq!(executed.output.len(), 23);
    let e = reg.verify(&receipt, &a20_artifact, &output, &region, &verifier).unwrap_err();
    assert_eq!(e.rule_id(), "VR-B3");
    assert_eq!(verifier.calls.load(Ordering::SeqCst), 2, "removed image must not invoke verifier");
    let old = reg
        .verify_with_entry(&removed, &receipt, &a20_artifact, &output, &region, &verifier)
        .unwrap();
    assert_eq!(old.image_id, a20_id);
    assert_eq!(verifier.calls.load(Ordering::SeqCst), 3);

    // Shared cache keys include image_id + backend.id and never cross images.
    reg.caches().put(&a24, "key-material", b"a24".to_vec());
    reg.caches().put(&a20, "key-material", b"a20".to_vec());
    assert_eq!(reg.caches().get(&a24, "key-material").unwrap(), b"a24");
    assert_eq!(reg.caches().get(&a20, "key-material").unwrap(), b"a20");
    assert_eq!(reg.caches().len(), 2);
    println!("F19C PASS images=2 a24={a24_id} a20={a20_id} f08_verify=OK tamper=VR-B6 unknown=VR-B3 wrong_pair=IO-B7 hot_remove=inflight_ok old_pinned=OK");
}
