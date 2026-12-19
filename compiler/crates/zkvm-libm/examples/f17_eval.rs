// F-17 differential helper: reads `cbrt <bits>` / `hypot <bits...>` lines
// (hex binary64 bit patterns) from stdin and prints the resulting bits.
use std::io::{self, BufRead, Write};
use zkvm_libm::{cbrt_bits, hypot_bits};

fn h(s: &str) -> u64 { u64::from_str_radix(s.trim(), 16).expect("hex bits") }

fn main() {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut out = io::BufWriter::new(stdout.lock());
    for line in stdin.lock().lines() {
        let line = line.expect("line");
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') { continue; }
        let mut it = line.split_whitespace();
        let method = it.next().expect("method");
        let r = match method {
            "cbrt" => cbrt_bits(h(it.next().expect("bits"))),
            "hypot" => {
                let args: Vec<u64> = it.map(h).collect();
                hypot_bits(&args)
            }
            other => panic!("unknown method {other}"),
        };
        writeln!(out, "{r:016x}").unwrap();
    }
    out.flush().unwrap();
}
