// Host pre-proof prover-memory gate CLI:
//   prover_gate --a 20 --t 1024 --max-memory-bytes 1073741824
// exits 0 on admission; on budget refusal prints the explicit out-of-model
// host failure log to stderr and exits 1 (no receipt/status is produced).
use zkvm_receipt::prover_budget::HostProverConfig;
fn main() {
    let mut a = None;
    let mut t = None;
    let mut max_memory = None;
    let args: Vec<String> = std::env::args().collect();
    let mut i = 1;
    while i < args.len() {
        let val = args.get(i + 1).cloned().unwrap_or_default();
        match args[i].as_str() {
            "--a" => { a = val.parse::<u32>().ok(); i += 2; }
            "--t" => { t = val.parse::<u64>().ok(); i += 2; }
            "--max-memory-bytes" => { max_memory = val.parse::<u64>().ok(); i += 2; }
            _ => { eprintln!("usage: prover_gate --a <A> --t <padded T> --max-memory-bytes <bytes>"); std::process::exit(2); }
        }
    }
    let (Some(a), Some(t), Some(max_memory)) = (a, t, max_memory) else {
        eprintln!("usage: prover_gate --a <A> --t <padded T> --max-memory-bytes <bytes>");
        std::process::exit(2);
    };
    let cfg = HostProverConfig::new(max_memory);
    match cfg.admit(a, t) {
        Ok(adm) => println!("admitted: A={} T={} estimated_footprint_bytes={} budget_bytes={}",
            adm.a, adm.t, adm.estimated_bytes, max_memory),
        Err(e) => { eprintln!("{}", e.failure_log()); std::process::exit(1); }
    }
}
