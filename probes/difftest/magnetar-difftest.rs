//! Differential-test harness: run a raw RV64I instruction vector through this
//! implementation's interpreter and print the final machine state.
//!
//! Usage: magnetar-difftest <words.bin> [max_cycles]
//!   words.bin   raw little-endian u32 instruction words
//!   max_cycles  execution budget (default 1<<20)
//!
//! Prints `a0 = 0x...`, the cycle count, and the full register file so the
//! result can be diffed against another implementation.

use std::time::Instant;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let path = match args.get(1) {
        Some(p) => p.clone(),
        None => {
            eprintln!("usage: magnetar-difftest <words.bin> [max_cycles]");
            std::process::exit(2);
        }
    };
    let max_cycles: usize = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(1 << 20);

    let bytes = std::fs::read(&path).expect("read words file");
    assert!(
        bytes.len() % 4 == 0,
        "words file must be a multiple of 4 bytes, got {}",
        bytes.len()
    );
    let program: Vec<u32> = bytes
        .chunks_exact(4)
        .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect();
    eprintln!("loaded {} instruction words", program.len());

    let t0 = Instant::now();
    let trace = magnetar_cpu::interp::execute(&program, &[], max_cycles);
    let dt = t0.elapsed();

    let st = &trace.final_state;
    println!("a0 = 0x{:016x}", st.output);
    println!("halted = {}", st.halted);
    println!("cycles = {}", st.cycles);
    println!("records = {}", trace.records.len());
    println!("interp_ms = {:.3}", dt.as_secs_f64() * 1e3);
    for (i, r) in st.regs.iter().enumerate().take(32) {
        println!("x{:<2} = 0x{:016x}", i, r);
    }

    if !st.halted {
        eprintln!("WARNING: execution did not halt within {} cycles", max_cycles);
        std::process::exit(1);
    }
}
