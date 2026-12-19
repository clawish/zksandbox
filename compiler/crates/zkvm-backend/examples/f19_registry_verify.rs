//! F-19c adapter seam: verify a receipt through a one-entry registry (the
//! existing single-image behaviour expressed as a registry entry), using the
//! zkvm-backend + zkvm-receipt verifier binding and the entry's manifest/vk.
//! Usage: f19_registry_verify <manifest> <receipt> <artifact> <output> <region>
use std::process::ExitCode;
use zkvm_receipt::hash;
use zkvm_registry::{ImageRegistry, RegisterImage};

fn read(path: &str) -> Vec<u8> {
    match std::fs::read(path) {
        Ok(b) => b,
        Err(e) => { eprintln!("read {path}: {e}"); std::process::exit(2); }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() != 5 {
        eprintln!("usage: f19_registry_verify <manifest> <receipt> <artifact> <output> <region>");
        return ExitCode::from(2);
    }
    let manifest = read(&args[0]);
    let receipt = read(&args[1]);
    let artifact = read(&args[2]);
    let output = read(&args[3]);
    let region = read(&args[4]);
    let image_id = hash::hex_encode(&hash::image_id(&manifest));
    let reg = ImageRegistry::new();
    if let Err(e) = reg.register(RegisterImage {
        image_id,
        manifest_bytes: manifest,
        artifact_template: artifact.clone(),
        verifier_binding: "zkvm-backend-rv64i".into(),
    }) {
        println!("REJECT {}", e.rule_id());
        return ExitCode::from(1);
    }
    let verifier = zkvm_backend::registry::BackendReceiptVerifier;
    match reg.verify(&receipt, &artifact, &output, &region, &verifier) {
        Ok(_) => {
            println!("OK");
            ExitCode::SUCCESS
        }
        Err(e) => {
            println!("REJECT {}", e.rule_id());
            ExitCode::from(1)
        }
    }
}
