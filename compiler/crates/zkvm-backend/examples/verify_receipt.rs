//! V-05a backend + host zkvm-receipt cross-verifier path.
//! Usage: verify_receipt <manifest> <receipt> <artifact> <output> <region>
use std::process::ExitCode;
use zkvm_receipt::{
    canonical, hash, outcome_document_status, verify_receipt, InputRegion, ParseError, Receipt,
    SealStatement,
};

fn read(path: &str) -> Vec<u8> {
    match std::fs::read(path) {
        Ok(b) => b,
        Err(e) => { eprintln!("read {path}: {e}"); std::process::exit(2); }
    }
}

fn parse_code(e: &ParseError) -> &'static str {
    match e {
        ParseError::Outbound(_) => "VR-B5",
        ParseError::Schema(s) if s.contains("status is not one of") => "VR-B7",
        ParseError::Schema(_) => "VR-B2",
        ParseError::Canon(_) => "VR-B2",
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() != 5 {
        eprintln!("usage: verify_receipt <manifest> <receipt> <artifact> <output> <region>");
        return ExitCode::from(2);
    }
    let manifest = read(&args[0]);
    let receipt_bytes = read(&args[1]);
    let artifact = read(&args[2]);
    let output = read(&args[3]);
    let region_bytes = read(&args[4]);

    let receipt = match Receipt::parse_canonical(&receipt_bytes) {
        Ok(r) => r,
        Err(e) => { println!("REJECT {}", parse_code(&e)); return ExitCode::from(1); }
    };
    if receipt.v != zkvm_receipt::RECEIPT_VERSION {
        println!("REJECT VR-B4");
        return ExitCode::from(1);
    }
    let manifest_json = match canonical::parse_canonical(&manifest) {
        Ok(j) => j,
        Err(_) => { println!("REJECT MANIFEST"); return ExitCode::from(1); }
    };
    let expected_image = hash::hex_encode(&hash::image_id(&manifest));
    if receipt.image_id != expected_image {
        println!("REJECT VR-B3");
        return ExitCode::from(1);
    }
    let region = match InputRegion::parse(&region_bytes) {
        Ok(r) => r,
        Err(_) => { println!("REJECT VR-B8"); return ExitCode::from(1); }
    };
    if receipt.step_limit != region.step_limit
        || receipt.run_memory_limit != region.run_memory_limit
        || receipt.max_cycles != region.max_cycles
    {
        println!("REJECT VR-B8");
        return ExitCode::from(1);
    }
    if artifact != region.artifact {
        println!("REJECT VR-B2");
        return ExitCode::from(1);
    }
    if receipt.artifact_hash != hash::hex_encode(&hash::artifact_hash(&region.artifact))
        || receipt.input_hash != hash::hex_encode(&hash::input_hash(&region.input, &region.seed))
    {
        println!("REJECT VR-B2");
        return ExitCode::from(1);
    }
    if receipt.output_hash != hash::hex_encode(&hash::output_hash(&output)) {
        println!("REJECT VR-B6");
        return ExitCode::from(1);
    }
    let status_name = receipt.status.name();
    if status_name != "OK" && outcome_document_status(&output).as_deref() != Some(status_name) {
        println!("REJECT VR-B7");
        return ExitCode::from(1);
    }
    let vk_hex = manifest_json
        .get("backend")
        .and_then(|b| b.get("verifying_key"))
        .and_then(|v| v.as_str());
    let Some(vk_blob) = vk_hex.and_then(hash::hex_decode) else {
        println!("REJECT MANIFEST");
        return ExitCode::from(1);
    };
    let claim = match receipt.claim_tuple() {
        Ok(c) => c,
        Err(_) => { println!("REJECT VR-B2"); return ExitCode::from(1); }
    };
    let proof_blob = match hash::hex_decode(&receipt.seal) {
        Some(p) => p,
        None => { println!("REJECT VR-B1"); return ExitCode::from(1); }
    };
    if proof_blob.len() < 92 || &proof_blob[..4] != b"OMPF" || proof_blob[4] != 1 {
        println!("REJECT VR-B1");
        return ExitCode::from(1);
    }
    let log_t = proof_blob[5];
    if !(6..=40).contains(&log_t) {
        println!("REJECT VR-B1");
        return ExitCode::from(1);
    }
    let t = 1u64 << log_t;
    let expected_claim = claim.canonical_json();
    let instance = om_sdk::PublicInstance {
        t,
        input: region_bytes.clone(),
        output: expected_claim.clone(),
        exit_code: receipt.status.exit_code(),
    };
    let instance_blob = om_sdk::encode_instance(&instance);
    let verified = match zkvm_backend::verify(&vk_blob, &instance_blob, &proof_blob) {
        Ok(st) => st,
        Err(e) => {
            println!("REJECT BACKEND {}", e.rule_id().unwrap_or("OUT-OF-MODEL"));
            return ExitCode::from(1);
        }
    };
    let statement = SealStatement {
        input: verified.input,
        output: verified.output,
        exit_code: verified.exit_code,
    };
    match verify_receipt(
        &receipt_bytes,
        &manifest,
        &artifact,
        &output,
        &region_bytes,
        &statement,
        true,
    ) {
        Ok(_) => {
            println!("OK");
            ExitCode::SUCCESS
        }
        Err(e) => {
            println!("REJECT {}", e.rule());
            ExitCode::from(1)
        }
    }
}
