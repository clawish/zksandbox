//! Direct `zkvm-backend` proof/statement verification helper used by V-01.
//! Usage: verify <vk_blob> <instance_blob> <proof_blob>
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() != 3 {
        eprintln!("usage: verify <vk_blob> <instance_blob> <proof_blob>");
        return ExitCode::from(2);
    }
    let read = |p: &str| match std::fs::read(p) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("read {p}: {e}");
            std::process::exit(2);
        }
    };
    let vk = read(&args[0]);
    let instance = read(&args[1]);
    let proof = read(&args[2]);
    match zkvm_backend::verify(&vk, &instance, &proof) {
        Ok(st) => {
            println!(
                "OK input_len={} output_len={} exit_code={}",
                st.input.len(),
                st.output.len(),
                st.exit_code
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("REJECT {e}");
            ExitCode::from(1)
        }
    }
}
