use std::fs;
fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 3 {
        eprintln!("usage: emit_asm <in.wasm> <out.s>");
        std::process::exit(2);
    }
    let wasm = fs::read(&args[1]).expect("read wasm");
    let emitted = zkvm_bridge::emit::emit_i32_module(&wasm).expect("emit");
    fs::write(&args[2], &emitted.asm).expect("write asm");
}
