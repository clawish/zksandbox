// F-18 differential helper: reads `method x_bits_hex arg_bits_hex` lines from
// stdin and prints `OK <string>` or `ERR <pinned message>` per line.
use std::io::{self, BufRead, Write};
use zkvm_number_formats::*;

fn parse_hex(s: &str) -> u64 {
    u64::from_str_radix(s.trim(), 16).expect("hex bits")
}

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
        let x = parse_hex(it.next().expect("x bits"));
        let a = parse_hex(it.next().expect("arg bits"));
        let r = match method {
            "toFixed" => to_fixed_bits(x, a),
            "toPrecision" => to_precision_bits(x, a),
            "toExponential" => to_exponential_bits(x, a),
            "toString" => to_radix_bits(x, a),
            other => panic!("unknown method {other}"),
        };
        match r {
            Ok(s) => writeln!(out, "OK {}", s).unwrap(),
            Err(e) => writeln!(out, "ERR {}", e.message()).unwrap(),
        }
    }
    out.flush().unwrap();
}
