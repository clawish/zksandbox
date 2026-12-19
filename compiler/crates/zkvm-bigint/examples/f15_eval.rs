// F-15 differential helper: reads whitespace-separated BigInt operation trace
// lines from stdin and prints `OK <value>` / `ERR <message>` per line.
use std::io::{self, BufRead, Write};
use zkvm_bigint::BigInt;

fn parse_dec(s: &str) -> BigInt {
    BigInt::parse_decimal_bytes(s.as_bytes()).expect("decimal BigInt")
}
fn hex_bytes(s: &str) -> Vec<u8> {
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i+2], 16).expect("hex")).collect()
}
fn hex_u64(s: &str) -> u64 {
    u64::from_str_radix(s, 16).expect("hex u64")
}
fn main() {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut out = io::BufWriter::new(stdout.lock());
    for line in stdin.lock().lines() {
        let line = line.expect("line");
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') { continue; }
        let p: Vec<&str> = line.split_whitespace().collect();
        let method = p[0];
        let res: Result<String, &'static str> = match method {
            "add" | "sub" | "mul" | "div" | "mod" | "pow" | "and" | "or" | "xor" | "shl" | "shr" => {
                let a = parse_dec(p[1]); let b = parse_dec(p[2]);
                match method {
                    "add" => Ok(a.add(&b).to_string_radix(10)),
                    "sub" => Ok(a.sub(&b).to_string_radix(10)),
                    "mul" => a.mul(&b).map(|v| v.to_string_radix(10)).ok_or("memory limit exceeded"),
                    "div" | "mod" => match a.div_rem(&b) {
                        None => Err("division by zero"),
                        Some((q, r)) => Ok((if method == "div" { q } else { r }).to_string_radix(10)),
                    },
                    "pow" => {
                        if b.is_negative() { Err("exponent must be non-negative") }
                        else { a.pow(&b).map(|v| v.to_string_radix(10)).ok_or("memory limit exceeded") }
                    }
                    "and" => Ok(a.bitand(&b).to_string_radix(10)),
                    "or" => Ok(a.bitor(&b).to_string_radix(10)),
                    "xor" => Ok(a.bitxor(&b).to_string_radix(10)),
                    "shl" => a.shl_big(&b).map(|v| v.to_string_radix(10)).ok_or("memory limit exceeded"),
                    "shr" => a.shr_big(&b).map(|v| v.to_string_radix(10)).ok_or("memory limit exceeded"),
                    _ => unreachable!(),
                }
            }
            "neg" => { let a = parse_dec(p[1]); Ok(a.negated().to_string_radix(10)) }
            "not" => { let a = parse_dec(p[1]); Ok(a.not().to_string_radix(10)) }
            "tostring" => {
                let a = parse_dec(p[1]);
                if p[2] == "bad" { Err("radix out of range") }
                else {
                    let r: u32 = p[2].parse().unwrap();
                    Ok(a.to_string_radix(r))
                }
            }
            "tonum" => {
                let a = parse_dec(p[1]);
                Ok(format!("{:016x}", a.to_f64_bits()))
            }
            "fromstr" => {
                let bytes = if p.get(1).map_or(true, |s| *s == "-") { Vec::new() } else { hex_bytes(p[1]) };
                match BigInt::parse_decimal_bytes(&bytes) {
                    Some(v) => Ok(v.to_string_radix(10)),
                    None => Err("invalid BigInt string"),
                }
            }
            "fromnum" => match BigInt::from_f64_bits(hex_u64(p[1])) {
                Some(v) => Ok(v.to_string_radix(10)),
                None => Err("invalid BigInt string"),
            },
            "cmp" => {
                let a = parse_dec(p[1]); let b = parse_dec(p[2]);
                let c = a.cmp_signed(&b);
                Ok(match c { core::cmp::Ordering::Less => "-1".into(), core::cmp::Ordering::Equal => "0".into(), core::cmp::Ordering::Greater => "1".into() })
            }
            "cmpf64" => {
                let a = parse_dec(p[1]);
                Ok(a.cmp_f64_bits(hex_u64(p[2])).to_string())
            }
            "jsonbig" => Err("cannot serialize a BigInt"),
            "mixerr" => Err("cannot mix BigInt and other types"),
            other => panic!("unknown method {other}"),
        };
        match res {
            Ok(v) => writeln!(out, "OK {v}").unwrap(),
            Err(e) => writeln!(out, "ERR {e}").unwrap(),
        }
    }
    out.flush().unwrap();
}
