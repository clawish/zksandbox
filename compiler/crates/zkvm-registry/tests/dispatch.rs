use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Barrier, Mutex};
use std::thread;

use sha2::{Digest, Sha384};
use zkvm_receipt::canonical::{self, Json};
use zkvm_receipt::hash;
use zkvm_receipt::region::InputRegion;
use zkvm_receipt::Receipt;

use zkvm_registry::dispatch::{
    ProveBackend, ProvePlan, ProvedOutput, ReceiptVerifier, VerifyReject,
};
use zkvm_registry::{ImageEntry, ImageRegistry, RegisterImage};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..").canonicalize().unwrap()
}

fn manifest(which: &str) -> Vec<u8> {
    fs::read(repo_root().join(format!("images/{which}/manifest.json"))).unwrap()
}

fn image_id(bytes: &[u8]) -> String {
    hash::hex_encode(&hash::image_id(bytes))
}

fn plain_sha384(bytes: &[u8]) -> String {
    let d = Sha384::digest(bytes);
    let mut out = [0u8; 48];
    out.copy_from_slice(&d);
    hash::hex_encode(&out)
}

fn make_artifact(manifest_bytes: &[u8], payload: &[u8]) -> Vec<u8> {
    let m = canonical::parse_canonical(manifest_bytes).unwrap();
    let id = image_id(manifest_bytes);
    let backend = m.get("backend").unwrap().get("id").unwrap().as_str().unwrap().to_string();
    let language = m.get("language").unwrap().get("id").unwrap().as_str().unwrap().to_string();
    let meta = Json::Object(vec![
        ("backend".into(), Json::Str(backend)),
        ("language".into(), Json::Str(language)),
        ("compiler_image".into(), Json::Str("0".repeat(96))),
        ("image_id".into(), Json::Str(id)),
        ("payload_len".into(), Json::Number(payload.len().to_string())),
        ("payload_sha384".into(), Json::Str(plain_sha384(payload))),
    ]);
    let meta_bytes = canonical::to_canonical(&meta);
    let mut out = Vec::new();
    out.extend_from_slice(b"ZKSBART\x01");
    out.extend_from_slice(&1u16.to_be_bytes());
    out.extend_from_slice(&(meta_bytes.len() as u16).to_be_bytes());
    out.extend_from_slice(&meta_bytes);
    out.extend_from_slice(payload);
    out
}

fn register_image(reg: &ImageRegistry, which: &str, payload: &[u8]) -> Arc<ImageEntry> {
    let mb = manifest(which);
    reg.register(RegisterImage {
        image_id: image_id(&mb),
        artifact_template: make_artifact(&mb, payload),
        manifest_bytes: mb,
        verifier_binding: "test-verifier".into(),
    })
    .unwrap()
}

fn make_region(artifact: &[u8], input: &[u8], seed: [u8; 32], step: u64, mem: u64, cycles: u64) -> Vec<u8> {
    InputRegion {
        artifact: artifact.to_vec(),
        input: input.to_vec(),
        seed,
        step_limit: step,
        run_memory_limit: mem,
        max_cycles: cycles,
    }
    .build()
    .unwrap()
}

fn make_receipt(image_id: &str) -> Vec<u8> {
    let r = Receipt {
        v: 1,
        image_id: image_id.to_string(),
        artifact_hash: "0".repeat(96),
        seal: "aa".repeat(92),
        input_hash: "1".repeat(96),
        step_limit: 10_000_000,
        run_memory_limit: 1_048_576,
        max_cycles: 1_048_576,
        output_hash: "2".repeat(96),
        steps_used: 1,
        status: zkvm_runtime::Status::Ok,
        outbound_requests: hash::hex_encode(&hash::outbound_requests_digest(b"[]")),
    };
    r.to_canonical_json().unwrap()
}

struct RecordingBackend {
    seen: Mutex<Vec<(String, u32, Vec<String>)>>,
}

impl ProveBackend for RecordingBackend {
    fn prove(&self, plan: &ProvePlan) -> Result<ProvedOutput, String> {
        self.seen.lock().unwrap().push((
            plan.entry.image_id.clone(),
            plan.entry.ram_log_words(),
            plan.entry.precompiles().to_vec(),
        ));
        Ok(ProvedOutput {
            t: plan.region.max_cycles.next_power_of_two(),
            exit_code: 0,
            output: plan.entry.image_id.as_bytes().to_vec(),
            instance_blob: plan.region.build().unwrap(),
            proof_blob: b"proof".to_vec(),
        })
    }
}

struct EchoVerifier {
    seen: Mutex<Vec<String>>,
}

impl ReceiptVerifier for EchoVerifier {
    fn verify(
        &self,
        entry: &ImageEntry,
        receipt_bytes: &[u8],
        _artifact: &[u8],
        _output: &[u8],
        _region: &[u8],
    ) -> Result<Receipt, VerifyReject> {
        self.seen.lock().unwrap().push(entry.image_id.clone());
        let receipt = Receipt::parse_canonical(receipt_bytes)
            .map_err(|e| VerifyReject::new("VR-B2", e.to_string()))?;
        if receipt.image_id != entry.image_id {
            return Err(VerifyReject::new("VR-B3", "receipt image mismatch"));
        }
        if receipt.image_id != hash::hex_encode(&hash::image_id(entry.manifest_bytes())) {
            return Err(VerifyReject::new("VR-B3", "entry manifest hash mismatch"));
        }
        Ok(receipt)
    }
}

#[test]
fn compile_prove_dispatch_and_no_fallback() {
    let reg = ImageRegistry::new();
    let a24 = register_image(&reg, "js-v1", b"a24-runtime-elf");
    let a20 = register_image(&reg, "js-v1-a20", b"a20-runtime-elf");
    assert_ne!(a24.image_id, a20.image_id);
    assert_eq!(a24.ram_log_words(), 24);
    assert_eq!(a20.ram_log_words(), 20);

    // Compile dispatch resolves only by image_id; unknown/oversized -> IO-B7.
    let t = reg.resolve_compile(&a24.image_id, 128).unwrap();
    assert_eq!(t.entry.image_id, a24.image_id);
    assert_eq!(t.script_limit, 1_048_576);
    assert_eq!(reg.resolve_compile("f".repeat(96).as_str(), 0).unwrap_err().rule_id(), "IO-B7");
    assert_eq!(
        reg.resolve_compile(&a24.image_id, 1_048_577).unwrap_err().rule_id(),
        "IO-B7"
    );

    // Prove dispatch resolves artifact meta.image_id and uses that entry's
    // vk/ram_log_words/limits/precompile menu.
    let a24_art = make_artifact(&manifest("js-v1"), b"a24-runtime-elf");
    let a20_art = make_artifact(&manifest("js-v1-a20"), b"a20-runtime-elf");
    let a24_region = make_region(&a24_art, b"in", [7u8; 32], 10_000_000, 67_108_864, 1_048_576);
    let a20_region = make_region(&a20_art, b"in", [7u8; 32], 10_000_000, 4_194_304, 1_048_576);
    let backend = RecordingBackend { seen: Mutex::new(Vec::new()) };
    let out24 = reg.prove(&a24_art, &a24_region, &backend).unwrap();
    let out20 = reg.prove(&a20_art, &a20_region, &backend).unwrap();
    assert_eq!(out24.image_id, a24.image_id);
    assert_eq!(out20.image_id, a20.image_id);
    assert_eq!(out24.backend_id, "rv64i");
    assert_eq!(out24.proved.output, a24.image_id.as_bytes());
    assert_eq!(out20.proved.output, a20.image_id.as_bytes());
    {
        let seen = backend.seen.lock().unwrap();
        assert_eq!(seen.len(), 2);
        assert_eq!(seen[0].0, a24.image_id);
        assert_eq!(seen[0].1, 24);
        assert_eq!(seen[0].2, ["mul64".to_string(), "divrem64".to_string()]);
        assert_eq!(seen[1].0, a20.image_id);
        assert_eq!(seen[1].1, 20);
    }

    // Wrong image/artifact pairing rejects IO-B7; unknown artifact image rejects IO-B7.
    assert_eq!(
        reg.prepare_prove_for_image(&a24.image_id, &a20_art, &a20_region).unwrap_err().rule_id(),
        "IO-B7"
    );
    assert_eq!(
        reg.prepare_prove_for_image(&"f".repeat(96), &a24_art, &a24_region).unwrap_err().rule_id(),
        "IO-B7"
    );
    let mismatched_region = make_region(&a20_art, b"in", [7u8; 32], 10_000_000, 67_108_864, 1_048_576);
    assert_eq!(
        reg.prepare_prove(&a24_art, &mismatched_region).unwrap_err().rule_id(),
        "IO-B7"
    );

    // Limits: positive and run_memory_limit <= image ceiling -> IO-B5.
    let over_mem = make_region(&a24_art, b"in", [7u8; 32], 10_000_000, 100_663_297, 1_048_576);
    assert_eq!(reg.prepare_prove(&a24_art, &over_mem).unwrap_err().rule_id(), "IO-B5");
    let zero_step = make_region(&a24_art, b"in", [7u8; 32], 0, 67_108_864, 1_048_576);
    assert_eq!(reg.prepare_prove(&a24_art, &zero_step).unwrap_err().rule_id(), "IO-B5");
    let zero_cycles = make_region(&a24_art, b"in", [7u8; 32], 10_000_000, 67_108_864, 0);
    assert_eq!(reg.prepare_prove(&a24_art, &zero_cycles).unwrap_err().rule_id(), "IO-B5");
}

#[test]
fn verify_dispatch_unknown_vr_b3_and_no_wrong_image() {
    let reg = ImageRegistry::new();
    let a24 = register_image(&reg, "js-v1", b"a24-elf");
    let a20 = register_image(&reg, "js-v1-a20", b"a20-elf");
    let a20_art = make_artifact(&manifest("js-v1-a20"), b"a20-elf");
    let a24_art = make_artifact(&manifest("js-v1"), b"a24-elf");
    let region = make_region(&a20_art, b"", [0u8; 32], 10_000_000, 4_194_304, 1_048_576);
    let receipt20 = make_receipt(&a20.image_id);
    let verifier = EchoVerifier { seen: Mutex::new(Vec::new()) };

    let r = reg.verify(&receipt20, &a20_art, b"out", &region, &verifier).unwrap();
    assert_eq!(r.image_id, a20.image_id);
    assert_eq!(*verifier.seen.lock().unwrap(), vec![a20.image_id.clone()]);

    // Unknown verify image -> VR-B3 before any verifier invocation.
    let unknown = make_receipt(&"f".repeat(96));
    let e = reg.verify(&unknown, &a20_art, b"out", &region, &verifier).unwrap_err();
    assert_eq!(e.rule_id(), "VR-B3");

    // Receipt names A20 but artifact is A24 -> wrong pairing rejected, never verified.
    let a24_region = make_region(&a24_art, b"", [0u8; 32], 10_000_000, 67_108_864, 1_048_576);
    let e = reg.verify(&receipt20, &a24_art, b"out", &a24_region, &verifier).unwrap_err();
    assert_eq!(e.rule_id(), "VR-B2");
    // The A24 entry is still usable by its own receipt.
    let receipt24 = make_receipt(&a24.image_id);
    let r = reg.verify(&receipt24, &a24_art, b"out", &a24_region, &verifier).unwrap();
    assert_eq!(r.image_id, a24.image_id);
}

#[test]
fn hot_remove_keeps_in_flight_run_and_old_receipt_verifiable() {
    let reg = Arc::new(ImageRegistry::new());
    let a24 = register_image(&reg, "js-v1", b"a24-elf");
    let a20 = register_image(&reg, "js-v1-a20", b"a20-elf");
    let a24_art = make_artifact(&manifest("js-v1"), b"a24-elf");
    let a24_region = make_region(&a24_art, b"in", [1u8; 32], 10_000_000, 67_108_864, 1_048_576);
    let plan = reg.prepare_prove(&a24_art, &a24_region).unwrap();
    assert_eq!(plan.entry.image_id, a24.image_id);

    // Remove while the run is in flight.
    let removed = reg.remove(&a24.image_id).unwrap();
    assert_eq!(removed.image_id, a24.image_id);
    // New runs see removal immediately (no default fallback).
    assert_eq!(reg.prepare_prove(&a24_art, &a24_region).unwrap_err().rule_id(), "IO-B7");
    assert_eq!(reg.resolve_compile(&a24.image_id, 1).unwrap_err().rule_id(), "IO-B7");

    // In-flight plan still completes using its pinned snapshot.
    let backend = RecordingBackend { seen: Mutex::new(Vec::new()) };
    let out = reg.execute_prove(&plan, &backend).unwrap();
    assert_eq!(out.image_id, a24.image_id);
    assert_eq!(backend.seen.lock().unwrap()[0].0, a24.image_id);

    // Old receipt: active lookup now rejects VR-B3; explicit pinned entry verifies.
    let receipt = make_receipt(&a24.image_id);
    let verifier = EchoVerifier { seen: Mutex::new(Vec::new()) };
    assert_eq!(
        reg.verify(&receipt, &a24_art, b"out", &a24_region, &verifier).unwrap_err().rule_id(),
        "VR-B3"
    );
    let r = reg
        .verify_with_entry(&removed, &receipt, &a24_art, b"out", &a24_region, &verifier)
        .unwrap();
    assert_eq!(r.image_id, a24.image_id);

    // Hot re-add affects new runs; old snapshot still works.
    let readded = register_image(&reg, "js-v1", b"a24-elf");
    assert_eq!(readded.image_id, a24.image_id);
    assert!(reg.prepare_prove(&a24_art, &a24_region).is_ok());
    assert_eq!(a20.image_id, reg.get(&a20.image_id).unwrap().image_id);
}

#[test]
fn concurrent_runs_across_images_are_isolated_and_caches_are_image_keyed() {
    let reg = Arc::new(ImageRegistry::new());
    let a24 = register_image(&reg, "js-v1", b"a24-elf");
    let a20 = register_image(&reg, "js-v1-a20", b"a20-elf");
    let a24_art = make_artifact(&manifest("js-v1"), b"a24-elf");
    let a20_art = make_artifact(&manifest("js-v1-a20"), b"a20-elf");
    let a24_region = make_region(&a24_art, b"a24in", [2u8; 32], 10_000_000, 67_108_864, 1_048_576);
    let a20_region = make_region(&a20_art, b"a20in", [3u8; 32], 10_000_000, 4_194_304, 1_048_576);
    let plans: Vec<ProvePlan> = vec![
        reg.prepare_prove(&a24_art, &a24_region).unwrap(),
        reg.prepare_prove(&a20_art, &a20_region).unwrap(),
    ];
    // Shared host cache values under the same namespace stay image-separated.
    reg.caches().put(&a24, "scratch", b"a24-cache".to_vec());
    reg.caches().put(&a20, "scratch", b"a20-cache".to_vec());
    assert_ne!(a24.cache_key("scratch"), a20.cache_key("scratch"));
    assert_eq!(reg.caches().len(), 2);
    assert_eq!(reg.caches().get(&a24, "scratch").unwrap(), b"a24-cache");
    assert_eq!(reg.caches().get(&a20, "scratch").unwrap(), b"a20-cache");

    // Barrier: prepare all plans, remove both images, then let in-flight runs finish.
    let barrier = Arc::new(Barrier::new(3));
    let mut handles = Vec::new();
    for _ in 0..2 {
        let reg = Arc::clone(&reg);
        let barrier = Arc::clone(&barrier);
        let plan = plans[0].clone();
        handles.push(thread::spawn(move || {
            barrier.wait();
            let backend = RecordingBackend { seen: Mutex::new(Vec::new()) };
            let out = reg.execute_prove(&plan, &backend).unwrap();
            assert_eq!(out.image_id, plan.entry.image_id);
            assert_eq!(out.proved.output, plan.entry.image_id.as_bytes());
            assert_eq!(backend.seen.lock().unwrap()[0].0, plan.entry.image_id);
        }));
    }
    reg.remove(&a24.image_id);
    reg.remove(&a20.image_id);
    barrier.wait();
    for h in handles {
        h.join().unwrap();
    }
    assert_eq!(reg.prepare_prove(&a24_art, &a24_region).unwrap_err().rule_id(), "IO-B7");
    assert_eq!(reg.prepare_prove(&a20_art, &a20_region).unwrap_err().rule_id(), "IO-B7");

    // Concurrent verify across images keeps cache/dispatch attribution exact.
    let reg = Arc::new(ImageRegistry::new());
    let a24 = register_image(&reg, "js-v1", b"a24-elf");
    let a20 = register_image(&reg, "js-v1-a20", b"a20-elf");
    let verifier = Arc::new(EchoVerifier { seen: Mutex::new(Vec::new()) });
    let mut handles = Vec::new();
    for i in 0..8 {
        let reg = Arc::clone(&reg);
        let verifier = Arc::clone(&verifier);
        let (id, art, region) = if i % 2 == 0 {
            (a24.image_id.clone(), a24_art.clone(), a24_region.clone())
        } else {
            (a20.image_id.clone(), a20_art.clone(), a20_region.clone())
        };
        handles.push(thread::spawn(move || {
            let receipt = make_receipt(&id);
            let r = reg.verify(&receipt, &art, b"out", &region, verifier.as_ref()).unwrap();
            assert_eq!(r.image_id, id);
        }));
    }
    for h in handles {
        h.join().unwrap();
    }
    let seen = verifier.seen.lock().unwrap();
    assert_eq!(seen.len(), 8);
    assert_eq!(seen.iter().filter(|x| **x == a24.image_id).count(), 4);
    assert_eq!(seen.iter().filter(|x| **x == a20.image_id).count(), 4);
}
