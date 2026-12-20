//! V-05a native host verifier path: same shipping verifier crate source as the
//! wasm, compiled as a host binary over `zkvm-receipt` + `zks-verifier`.
use std::process::ExitCode;

fn read(path: &str) -> Vec<u8> {
    match std::fs::read(path) {
        Ok(b) => b,
        Err(e) => { eprintln!("read {path}: {e}"); std::process::exit(2); }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() != 5 {
        eprintln!("usage: host-verify <manifest> <receipt> <artifact> <output> <region>");
        return ExitCode::from(2);
    }
    let manifest = read(&args[0]);
    let receipt = read(&args[1]);
    let artifact = read(&args[2]);
    let output = read(&args[3]);
    let region = read(&args[4]);
    let (code, msg) = zksandbox_verifier::verify_seal_code(
        &manifest, &receipt, &artifact, &output, &region,
    );
    println!("{}", code.as_str());
    if code != zksandbox_verifier::VerifyCode::Ok {
        eprintln!("{msg}");
        return ExitCode::from(1);
    }
    ExitCode::SUCCESS
}
