//! V-02b — shared vector loader bridge for zkvm-runtime conformance tests.
//!
//! Every vector input/expectation is obtained by running the one shared
//! `compiler/tools/vector-loader.mjs --json` against `vectors/*/*/case.json`.
//! No expected hash/status/message is copied into runtime tests; drivers below
//! execute the vector program semantics through the actual zkvm-runtime API and
//! assert the loaded SHA-384 output hash and status.

#![allow(dead_code)]

use std::path::PathBuf;
use std::process::Command;
use std::sync::OnceLock;

use sha2::{Digest, Sha384};
use zkvm_runtime::faults::*;
use zkvm_runtime::math::*;
use zkvm_runtime::softfloat::*;
use zkvm_runtime::values::*;
use zkvm_runtime::*;

#[derive(Clone, Debug)]
pub struct Vector {
    pub name: String,
    pub class: String,
    pub script: String,
    pub script_text: String,
    pub input: Vec<u8>,
    pub seed: [u8; 32],
    pub run_memory_limit: u64,
    pub max_output_bytes: Option<u64>,
    pub max_call_depth: Option<u64>,
    pub expected_status: String,
    pub expected_output_hash: Option<String>,
    pub expected_rule: Option<String>,
    pub expected_line: Option<u64>,
    pub expected_column: Option<u64>,
    pub oracle_output: Option<String>,
    pub coverage_mode: String,
    pub coverage_path: Option<String>,
    pub coverage_reason: Option<String>,
    pub coverage_note: Option<String>,
}

pub fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

fn hex_bytes(hex: &str) -> Vec<u8> {
    assert!(hex.len() % 2 == 0, "odd hex length");
    let mut out = Vec::with_capacity(hex.len() / 2);
    for pair in hex.as_bytes().chunks(2) {
        let s = std::str::from_utf8(pair).unwrap();
        out.push(u8::from_str_radix(s, 16).unwrap_or_else(|_| panic!("bad hex {s:?}")));
    }
    out
}

fn load_vec() -> &'static Vec<Vector> {
    static VECTORS: OnceLock<Vec<Vector>> = OnceLock::new();
    VECTORS.get_or_init(|| {
        let root = repo_root();
        let loader = root.join("compiler/tools/vector-loader.mjs");
        let out = Command::new("node")
            .arg(&loader)
            .args(["--json", "--vectors"])
            .arg(root.join("vectors"))
            .output()
            .expect("spawn node vector-loader.mjs");
        assert!(
            out.status.success(),
            "shared vector loader failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let parsed: serde_json::Value =
            serde_json::from_slice(&out.stdout).expect("vector-loader JSON");
        let errors = parsed["errors"].as_array().expect("errors array");
        assert!(errors.is_empty(), "shared loader reported errors: {errors:?}");
        let mut vectors = Vec::new();
        for c in parsed["cases"].as_array().expect("cases array") {
            let seed_hex = c["seedHex"].as_str().expect("seedHex");
            let mut seed = [0u8; 32];
            let seed_parsed = hex_bytes(seed_hex);
            assert_eq!(seed_parsed.len(), 32);
            seed.copy_from_slice(&seed_parsed);
            let input_hex = c["inputHex"].as_str().expect("inputHex");
            let limits = &c["limits"];
            let cov = &c["coverage"];
            vectors.push(Vector {
                name: c["name"].as_str().expect("name").to_string(),
                class: c["class"].as_str().expect("class").to_string(),
                script: c["script"].as_str().expect("script").to_string(),
                script_text: c["scriptText"].as_str().expect("scriptText").to_string(),
                input: hex_bytes(input_hex),
                seed,
                run_memory_limit: limits["run_memory_limit"].as_u64().expect("run_memory_limit"),
                max_output_bytes: limits["max_output_bytes"].as_u64(),
                max_call_depth: limits["max_call_depth"].as_u64(),
                expected_status: c["expectedStatus"].as_str().expect("expectedStatus").to_string(),
                expected_output_hash: c["expectedOutputHash"].as_str().map(str::to_string),
                expected_rule: c["rule"].as_str().map(str::to_string),
                expected_line: c["expectedLine"].as_u64(),
                expected_column: c["expectedColumn"].as_u64(),
                oracle_output: c["oracleOutput"].as_str().map(str::to_string),
                coverage_mode: cov["mode"].as_str().expect("coverage.mode").to_string(),
                coverage_path: cov["path"].as_str().map(str::to_string),
                coverage_reason: cov["reason"].as_str().map(str::to_string),
                coverage_note: cov["note"].as_str().map(str::to_string),
            });
        }
        vectors
    })
}

pub fn vectors() -> &'static [Vector] {
    load_vec()
}

pub fn vectors_in_class(class: &str) -> Vec<&'static Vector> {
    load_vec().iter().filter(|v| v.class == class).collect()
}

pub fn vector(class: &str, name: &str) -> &'static Vector {
    load_vec()
        .iter()
        .find(|v| v.class == class && v.name == name)
        .unwrap_or_else(|| panic!("vector {class}/{name} not loaded"))
}

pub fn output_hash(bytes: &[u8]) -> String {
    let mut h = Sha384::new();
    h.update(b"zksandbox/output/v1\0");
    h.update((bytes.len() as u64).to_be_bytes());
    h.update(bytes);
    let digest = h.finalize();
    let mut out = String::with_capacity(96);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

pub fn assert_output_hash(v: &Vector, bytes: &[u8]) {
    let want = v.expected_output_hash.as_deref().unwrap_or_else(|| panic!("{} has no hash", v.name));
    let got = output_hash(bytes);
    assert_eq!(got, want, "vector {} output hash mismatch", v.name);
}

pub fn assert_runtime(v: &Vector, rt: &Runtime) {
    assert_eq!(rt.status().name(), v.expected_status, "vector {} status", v.name);
    assert_output_hash(v, &rt.outcome_bytes());
}

pub fn region_for(v: &Vector) -> Vec<u8> {
    region_with(v, b"art")
}

pub fn region_with(v: &Vector, artifact: &[u8]) -> Vec<u8> {
    let mut r = Vec::new();
    r.extend_from_slice(&(artifact.len() as u64).to_be_bytes());
    r.extend_from_slice(artifact);
    r.extend_from_slice(&(v.input.len() as u64).to_be_bytes());
    r.extend_from_slice(&v.input);
    r.extend_from_slice(&v.seed);
    r.extend_from_slice(&v.run_memory_limit.to_be_bytes());
    r
}

pub fn runtime_for(v: &Vector) -> Runtime {
    Runtime::enter_with_limits(
        &region_for(v),
        v.max_output_bytes.unwrap_or(u64::MAX),
        v.max_call_depth.unwrap_or(1024) as u32,
    )
    .expect("runtime entry")
}

fn alloc(rt: &mut Runtime, s: &[u8]) -> StringRef {
    rt.alloc_string(s).expect("alloc string")
}

fn write(rt: &mut Runtime, s: &[u8]) {
    let r = alloc(rt, s);
    rt.output_write(r).expect("output_write");
}

fn write_ref(rt: &mut Runtime, r: StringRef) {
    rt.output_write(r).expect("output_write");
}

// ---------------------------------------------------------------------------
// Tiny JS lexer for extracting input literals from the vector script itself.
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub enum Token {
    Str(String),
    Num(f64),
    Ident(String),
    Punct(char),
}

fn decode_escape(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> char {
    match chars.next() {
        Some('n') => '\n',
        Some('r') => '\r',
        Some('t') => '\t',
        Some('b') => '\u{08}',
        Some('f') => '\u{0c}',
        Some('v') => '\u{0b}',
        Some('0') => '\0',
        Some('\\') => '\\',
        Some('"') => '"',
        Some('\'') => '\'',
        Some('/') => '/',
        Some('x') => {
            let mut h = String::new();
            for _ in 0..2 { h.push(chars.next().expect("hex escape")); }
            char::from_u32(u32::from_str_radix(&h, 16).expect("hex")).expect("char")
        }
        Some('u') => {
            if chars.peek() == Some(&'{') {
                chars.next();
                let mut h = String::new();
                while let Some(c) = chars.next() {
                    if c == '}' { break; }
                    h.push(c);
                }
                char::from_u32(u32::from_str_radix(&h, 16).expect("unicode")).expect("char")
            } else {
                let mut h = String::new();
                for _ in 0..4 { h.push(chars.next().expect("unicode escape")); }
                let cp = u32::from_str_radix(&h, 16).expect("unicode");
                if (0xD800..=0xDBFF).contains(&cp) {
                    let mut look = chars.clone();
                    if look.next() == Some('\\') && look.next() == Some('u') {
                        let mut lo = String::new();
                        for _ in 0..4 { lo.push(look.next().expect("low surrogate")); }
                        let lo_cp = u32::from_str_radix(&lo, 16).expect("low surrogate");
                        if (0xDC00..=0xDFFF).contains(&lo_cp) {
                            *chars = look;
                            let full = 0x10000 + ((cp - 0xD800) << 10) + (lo_cp - 0xDC00);
                            return char::from_u32(full).expect("scalar");
                        }
                    }
                }
                char::from_u32(cp).unwrap_or('\u{FFFD}')
            }
        }
        Some(c) => c,
        None => panic!("unterminated escape"),
    }
}

pub fn tokens(src: &str) -> Vec<Token> {
    let mut out = Vec::new();
    let mut chars = src.chars().peekable();
    while let Some(&c) = chars.peek() {
        if c.is_whitespace() {
            chars.next();
        } else if c == '/' {
            let mut look = chars.clone();
            look.next();
            if look.peek() == Some(&'/') {
                while let Some(n) = chars.next() { if n == '\n' { break; } }
            } else if look.peek() == Some(&'*') {
                chars.next(); chars.next();
                let mut prev = '\0';
                while let Some(n) = chars.next() {
                    if prev == '*' && n == '/' { break; }
                    prev = n;
                }
            } else {
                chars.next();
                out.push(Token::Punct(c));
            }
        } else if c == '"' || c == '\'' {
            let quote = c;
            chars.next();
            let mut s = String::new();
            while let Some(n) = chars.next() {
                if n == quote { break; }
                if n == '\\' { s.push(decode_escape(&mut chars)); }
                else { s.push(n); }
            }
            out.push(Token::Str(s));
        } else if c.is_ascii_digit() || (c == '.' && chars.clone().nth(1).map_or(false, |x| x.is_ascii_digit())) {
            let mut raw = String::new();
            while let Some(&n) = chars.peek() {
                if n.is_ascii_digit() || n == '.' || n == '_' {
                    raw.push(n); chars.next();
                } else if n == 'e' || n == 'E' {
                    raw.push(n); chars.next();
                    if let Some(&s) = chars.peek() {
                        if s == '+' || s == '-' { raw.push(s); chars.next(); }
                    }
                } else { break; }
            }
            let clean = raw.replace('_', "");
            out.push(Token::Num(clean.parse::<f64>().unwrap_or_else(|_| panic!("bad number {raw}"))));
        } else if c.is_alphabetic() || c == '_' || c == '$' {
            let mut raw = String::new();
            while let Some(&n) = chars.peek() {
                if n.is_alphanumeric() || n == '_' || n == '$' { raw.push(n); chars.next(); }
                else { break; }
            }
            out.push(Token::Ident(raw));
        } else {
            chars.next();
            out.push(Token::Punct(c));
        }
    }
    out
}

pub fn string_literals(src: &str) -> Vec<String> {
    tokens(src)
        .into_iter()
        .filter_map(|t| match t { Token::Str(s) => Some(s), _ => None })
        .collect()
}

pub fn number_literals(src: &str) -> Vec<f64> {
    tokens(src)
        .into_iter()
        .filter_map(|t| match t { Token::Num(n) => Some(n), _ => None })
        .collect()
}

// ---------------------------------------------------------------------------
// Float vector script expression evaluator (literal arithmetic only).
// ---------------------------------------------------------------------------

struct FloatParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> FloatParser<'a> {
    fn skip(&mut self) {
        while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_whitespace() { self.pos += 1; }
    }
    fn peek(&mut self) -> Option<u8> {
        self.skip();
        self.bytes.get(self.pos).copied()
    }
    fn expr(&mut self) -> f64 {
        let mut lhs = self.term();
        loop {
            match self.peek() {
                Some(b'+') => { self.pos += 1; let rhs = self.term(); lhs = f64::from_bits(f64_add_bits(lhs.to_bits(), rhs.to_bits())); }
                Some(b'-') => { self.pos += 1; let rhs = self.term(); lhs = f64::from_bits(f64_sub_bits(lhs.to_bits(), rhs.to_bits())); }
                _ => return lhs,
            }
        }
    }
    fn term(&mut self) -> f64 {
        let mut lhs = self.unary();
        loop {
            match self.peek() {
                Some(b'*') => { self.pos += 1; let rhs = self.unary(); lhs = f64::from_bits(f64_mul_bits(lhs.to_bits(), rhs.to_bits())); }
                Some(b'/') => { self.pos += 1; let rhs = self.unary(); lhs = f64::from_bits(f64_div_bits(lhs.to_bits(), rhs.to_bits())); }
                Some(b'%') => { self.pos += 1; let rhs = self.unary(); lhs = f64::from_bits(f64_rem_bits(lhs.to_bits(), rhs.to_bits())); }
                _ => return lhs,
            }
        }
    }
    fn unary(&mut self) -> f64 {
        match self.peek() {
            Some(b'-') => { self.pos += 1; -self.unary() }
            Some(b'+') => { self.pos += 1; self.unary() }
            _ => self.primary(),
        }
    }
    fn primary(&mut self) -> f64 {
        match self.peek() {
            Some(b'(') => { self.pos += 1; let v = self.expr(); assert_eq!(self.peek(), Some(b')')); self.pos += 1; v }
            Some(c) if c.is_ascii_digit() || c == b'.' => {
                self.skip();
                let start = self.pos;
                while let Some(c) = self.bytes.get(self.pos).copied() {
                    if c.is_ascii_digit() || c == b'.' || c == b'e' || c == b'E' || c == b'+' || c == b'-' {
                        if (c == b'+' || c == b'-') && self.pos > start {
                            let prev = self.bytes[self.pos - 1];
                            if prev != b'e' && prev != b'E' { break; }
                        }
                        self.pos += 1;
                    } else { break; }
                }
                let raw = std::str::from_utf8(&self.bytes[start..self.pos]).unwrap();
                raw.parse::<f64>().unwrap_or_else(|_| panic!("bad float literal {raw:?}"))
            }
            Some(c) if c.is_ascii_alphabetic() => {
                let start = self.pos;
                while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_alphanumeric() { self.pos += 1; }
                match &self.bytes[start..self.pos] {
                    b"Infinity" => f64::INFINITY,
                    b"NaN" => f64::NAN,
                    other => panic!("unexpected identifier {:?}", String::from_utf8_lossy(other)),
                }
            }
            other => panic!("unexpected token in float script at {}: {:?}", self.pos, other.map(|b| b as char)),
        }
    }
}

/// Evaluate the numeric argument expression of a float-edge vector script
/// (e.g. `String(0.1 + 0.2)` or `(9007199254740992).toString()`).
pub fn eval_float_vector(v: &Vector) -> f64 {
    let src = v.script_text.trim();
    let prefix = "__call(\"output.write\", ";
    assert!(src.starts_with(prefix), "unexpected float script: {src}");
    let rest = src[prefix.len()..].trim_start();
    assert!(rest.starts_with('['), "unexpected float script: {src}");
    let rest = rest[1..].trim_start();
    let rest = rest.strip_suffix("]);").unwrap_or(rest).trim();
    let expr = if let Some(x) = rest.strip_prefix("String(") {
        x.strip_suffix(')').unwrap_or(x).trim()
    } else if let Some(x) = rest.strip_suffix(".toString()") {
        let x = x.trim();
        let x = x.strip_prefix('(').and_then(|y| y.strip_suffix(')')).unwrap_or(x);
        x.trim()
    } else {
        panic!("unexpected float expression {rest:?} in {}", v.name);
    };
    let mut p = FloatParser { bytes: expr.as_bytes(), pos: 0 };
    let value = p.expr();
    assert!(p.peek().is_none(), "trailing tokens in {expr:?}");
    value
}

// ---------------------------------------------------------------------------
// Runtime drivers for every vector whose coverage mapping mode is `runtime`.
// ---------------------------------------------------------------------------

fn nested_arrays(n: usize) -> ArrayRef {
    let mut v = array_new(vec![]);
    for _ in 1..n {
        v = array_new(vec![Value::Array(v)]);
    }
    v
}

fn shape_id() -> Shape {
    Shape::Record(RecordShape::new(vec![ShapeField::required("id", Shape::Number)]))
}

fn shape_id_name_opt() -> Shape {
    Shape::Record(RecordShape::new(vec![
        ShapeField::required("id", Shape::Number),
        ShapeField::optional("name", Shape::String),
    ]))
}

fn shape_accounts() -> Shape {
    Shape::Record(RecordShape::new(vec![ShapeField::required(
        "accounts",
        Shape::ArrayOf(Box::new(Shape::Record(RecordShape::new(vec![
            ShapeField::required("id", Shape::String),
            ShapeField::required("balance", Shape::Number),
        ])))),
    )]))
}

fn drive_string(v: &Vector, rt: &mut Runtime) {
    let lits = string_literals(&v.script_text);
    let nums = number_literals(&v.script_text);
    match v.name.as_str() {
        "string-ascii-hello" | "string-utf8-arche" => {
            let s = lits.iter().find(|x| x.as_str() != "output.write").unwrap();
            write(rt, s.as_bytes());
        }
        "string-concat-concat" => {
            let args: Vec<&String> = lits.iter().filter(|x| x.as_str() != "output.write").collect();
            let a = alloc(rt, args[0].as_bytes());
            let b = alloc(rt, args[1].as_bytes());
            let c = alloc(rt, args[2].as_bytes());
            let joined = rt.str_concat(a, &[b, c]).unwrap();
            write_ref(rt, joined);
        }
        "string-repeat-ab" => {
            let s = lits.iter().find(|x| x.as_str() != "output.write").unwrap();
            let n = *nums.first().unwrap() as i64;
            let sr = alloc(rt, s.as_bytes());
            let out = rt.str_repeat(sr, n).unwrap();
            write_ref(rt, out);
        }
        "string-starts-ends" => {
            let vals: Vec<&String> = lits.iter().filter(|x| x.as_str() != "output.write" && !x.is_empty()).collect();
            let (s, prefix, yes_s, suffix, yes_e) = (vals[0].as_str(), vals[1].as_str(), vals[2].as_str(), vals[3].as_str(), vals[4].as_str());
            let sref = alloc(rt, s.as_bytes());
            let pref = alloc(rt, prefix.as_bytes());
            let suff = alloc(rt, suffix.as_bytes());
            let mut out = String::new();
            if rt.str_starts_with(sref, pref, None).unwrap() { out.push_str(yes_s); }
            if rt.str_ends_with(sref, suff, None).unwrap() { out.push_str(yes_e); }
            write(rt, out.as_bytes());
        }
        "string-index-includes" => {
            let vals: Vec<&String> = lits.iter().filter(|x| x.as_str() != "output.write" && !x.is_empty()).collect();
            let (s, needle_inc, yes_i, needle_idx, yes_x) =
                (vals[0].as_str(), vals[1].as_str(), vals[2].as_str(), vals[3].as_str(), vals[4].as_str());
            let sref = alloc(rt, s.as_bytes());
            let inc = alloc(rt, needle_inc.as_bytes());
            let idx = alloc(rt, needle_idx.as_bytes());
            let mut out = String::new();
            if rt.str_includes(sref, inc, None).unwrap() { out.push_str(yes_i); }
            if rt.str_index_of(sref, idx, None).unwrap() == 6 { out.push_str(yes_x); }
            write(rt, out.as_bytes());
        }
        "string-trim-unicode" => {
            let s = lits.iter().find(|x| x.as_str() != "output.write").unwrap();
            let sr = alloc(rt, s.as_bytes());
            let trimmed = rt.str_trim(sr).unwrap();
            write_ref(rt, trimmed);
        }
        "string-byte-length-utf8" => {
            let s = lits.iter().find(|x| x.as_str() != "output.write").unwrap();
            let sr = alloc(rt, s.as_bytes());
            let n = rt.str_len(sr).unwrap();
            write(rt, n.to_string().as_bytes());
        }
        "string-byte-length-widths" => {
            let vals: Vec<&String> = lits.iter().filter(|x| x.as_str() != "output.write").collect();
            let mut out = String::new();
            for s in vals { let sr = alloc(rt, s.as_bytes()); out.push_str(&rt.str_len(sr).unwrap().to_string()); }
            write(rt, out.as_bytes());
        }
        "string-byte-indexing-utf8" => {
            let vals: Vec<&String> = lits.iter().filter(|x| x.as_str() != "output.write").collect();
            let s = alloc(rt, vals[0].as_bytes());
            let b0 = *nums.iter().find(|n| **n == 195.0).unwrap() as u8;
            let b1 = *nums.iter().find(|n| **n == 169.0).unwrap() as u8;
            let mut out = String::new();
            if rt.str_byte_at(s, 0).unwrap() == Some(b0) { out.push_str(vals[2]); }
            if rt.str_byte_at(s, 1).unwrap() == Some(b1) { out.push_str(vals[3]); }
            assert_eq!(rt.str_byte_at(s, 2).unwrap(), None);
            write(rt, out.as_bytes());
        }
        "string-case-mapping" => {
            let pipe = lits.iter().find(|x| x.as_str() == "|").unwrap().clone();
            let vals: Vec<&String> = lits.iter().filter(|x| x.as_str() != "output.write" && x.as_str() != "|").collect();
            let a = alloc(rt, vals[0].as_bytes());
            let b = alloc(rt, vals[1].as_bytes());
            let c = alloc(rt, vals[2].as_bytes());
            let d = alloc(rt, vals[3].as_bytes());
            let up_a = rt.str_to_upper(a).unwrap();
            let low_b = rt.str_to_lower(b).unwrap();
            let low_c = rt.str_to_lower(c).unwrap();
            let up_d = rt.str_to_upper(d).unwrap();
            let len_c = rt.str_len(low_c).unwrap().to_string();
            let mut joined_bytes = Vec::new();
            joined_bytes.extend_from_slice(&rt.read_string(up_a).unwrap());
            joined_bytes.extend_from_slice(pipe.as_bytes());
            joined_bytes.extend_from_slice(&rt.read_string(low_b).unwrap());
            joined_bytes.extend_from_slice(pipe.as_bytes());
            joined_bytes.extend_from_slice(len_c.as_bytes());
            joined_bytes.extend_from_slice(pipe.as_bytes());
            joined_bytes.extend_from_slice(&rt.read_string(up_d).unwrap());
            write(rt, &joined_bytes);
        }
        "string-json-int-keys" => {
            let keys: Vec<&String> = lits.iter().filter(|x| x.as_str() != "output.write").collect();
            let rec = record_new(keys.iter().zip(nums.iter()).map(|(k, n)| (k.as_bytes().to_vec(), Value::Number(*n))).collect());
            let out = rt.json_stringify(&Value::Record(rec)).unwrap();
            write(rt, &out);
        }
        "string-json-optional-null" => {
            let src = lits.iter().find(|x| x.starts_with('{')).unwrap().clone();
            let input = alloc(rt, src.as_bytes());
            let value = rt.json_parse(input, &shape_id_name_opt()).unwrap();
            let out = rt.json_stringify(&value).unwrap();
            write(rt, &out);
        }
        "string-json-array-record" => {
            let src = lits.iter().find(|x| x.starts_with('{')).unwrap().clone();
            let input = alloc(rt, src.as_bytes());
            let value = rt.json_parse(input, &shape_accounts()).unwrap();
            let out = rt.json_stringify(&value).unwrap();
            write(rt, &out);
        }
        "string-shape-mismatch-caught" => {
            let src = lits.iter().find(|x| x.starts_with('{')).unwrap().clone();
            let input = alloc(rt, src.as_bytes());
            let shape = shape_id();
            let caught = rt.run_try(|rt| rt.json_parse(input, &shape));
            let msg = match caught { Err(TryOutcome::Caught(e)) => e.message, other => panic!("{other:?}") };
            write(rt, msg.as_bytes());
        }
        "string-boundary-caught" => {
            let vals: Vec<&String> = lits.iter().filter(|x| x.as_str() != "output.write").collect();
            let s = alloc(rt, vals[0].as_bytes());
            let i = *nums.first().unwrap() as i64;
            let caught = rt.run_try(|rt| rt.str_slice(s, i, None));
            let msg = match caught { Err(TryOutcome::Caught(e)) => e.message, other => panic!("{other:?}") };
            write(rt, msg.as_bytes());
        }
        "string-split-basic" => {
            let vals: Vec<&String> = lits.iter().filter(|x| x.as_str() != "output.write").collect();
            let s = alloc(rt, vals[0].as_bytes());
            let sep = alloc(rt, vals[1].as_bytes());
            let parts = rt.str_split(s, sep).unwrap();
            let mut out = String::new();
            out.push_str(&String::from_utf8(rt.read_string(parts[0]).unwrap()).unwrap());
            out.push_str(&String::from_utf8(rt.read_string(parts[2]).unwrap()).unwrap());
            write(rt, out.as_bytes());
        }
        "string-replace-dollar" => {
            let vals: Vec<&String> = lits.iter().filter(|x| x.as_str() != "output.write").collect();
            let pipe = (*vals.iter().find(|x| x.as_str() == "|").unwrap()).clone();
            let inputs: Vec<&String> = vals.iter().copied().filter(|x| x.as_str() != "|").collect();
            let s1 = alloc(rt, inputs[0].as_bytes());
            let p1 = alloc(rt, inputs[1].as_bytes());
            let r1s = alloc(rt, inputs[2].as_bytes());
            let out1 = rt.str_replace(s1, p1, r1s).unwrap();
            let s2 = alloc(rt, inputs[3].as_bytes());
            let p2 = alloc(rt, inputs[4].as_bytes());
            let r2s = alloc(rt, inputs[5].as_bytes());
            let out2 = rt.str_replace_all(s2, p2, r2s).unwrap();
            let mut joined = rt.read_string(out1).unwrap();
            joined.extend_from_slice(pipe.as_bytes());
            joined.extend_from_slice(&rt.read_string(out2).unwrap());
            write(rt, &joined);
        }
        other => panic!("unhandled string vector {other}"),
    }
}

fn drive_limits(v: &Vector, rt: &mut Runtime) {
    let lits = string_literals(&v.script_text);
    let nums = number_literals(&v.script_text);
    match v.name.as_str() {
        "limits-array-bounds-caught" => {
            let a = array_new(vec![Value::Number(nums[0])]);
            let caught = rt.run_try(|rt| rt.array_set(&a, nums[1] as i64, Value::Number(nums[2])));
            let msg = match caught { Err(TryOutcome::Caught(e)) => e.message, other => panic!("{other:?}") };
            write(rt, msg.as_bytes());
        }
        "limits-array-bounds" => {
            let a = array_new(vec![Value::Number(nums[0])]);
            let _ = rt.array_set(&a, nums[1] as i64, Value::Number(nums[2]));
        }
        "limits-call-depth" => {
            while rt.enter_call_frame().is_ok() {}
        }
        "limits-cyclic-json-caught" => {
            let a = array_new(vec![]);
            array_push(&a, Value::Array(a.clone()));
            let caught = rt.run_try(|rt| rt.json_stringify(&Value::Array(a.clone())));
            let msg = match caught { Err(TryOutcome::Caught(e)) => e.message, other => panic!("{other:?}") };
            write(rt, msg.as_bytes());
        }
        "limits-cyclic-json" => {
            let a = array_new(vec![]);
            array_push(&a, Value::Array(a.clone()));
            let _ = rt.json_stringify(&Value::Array(a));
        }
        "limits-invalid-json-caught" => {
            let src = lits.iter().find(|x| x.as_str() == "{").unwrap().clone();
            let input = alloc(rt, src.as_bytes());
            let shape = shape_id();
            let caught = rt.run_try(|rt| rt.json_parse(input, &shape));
            let msg = match caught { Err(TryOutcome::Caught(e)) => e.message, other => panic!("{other:?}") };
            write(rt, msg.as_bytes());
        }
        "limits-invalid-json" => {
            let src = lits.iter().find(|x| x.as_str() == "{").unwrap().clone();
            let input = alloc(rt, src.as_bytes());
            let _ = rt.json_parse(input, &shape_id());
        }
        "limits-json-depth-caught" => {
            let depth = *nums.iter().find(|n| **n > 1.0).unwrap() as usize;
            let a = nested_arrays(depth);
            let caught = rt.run_try(|rt| rt.json_stringify(&Value::Array(a.clone())));
            let msg = match caught { Err(TryOutcome::Caught(e)) => e.message, other => panic!("{other:?}") };
            write(rt, msg.as_bytes());
        }
        "limits-json-depth" => {
            let depth = *nums.iter().find(|n| **n > 1.0).unwrap() as usize;
            let a = nested_arrays(depth);
            let _ = rt.json_stringify(&Value::Array(a));
        }
        "limits-memory-limit" => {
            while rt.allocate(8, 8).is_ok() {}
        }
        "limits-output-cap" => {
            let s = lits.iter().find(|x| x.as_str() != "output.write").unwrap().clone();
            let n = *nums.iter().find(|n| **n > 1.0).unwrap() as i64;
            let sr = alloc(rt, s.as_bytes());
            let out = rt.str_repeat(sr, n).unwrap();
            let _ = rt.output_write(out);
        }
        "limits-shape-mismatch" => {
            let src = lits.iter().find(|x| x.starts_with('{')).unwrap().clone();
            let input = alloc(rt, src.as_bytes());
            let _ = rt.json_parse(input, &shape_id());
        }
        "limits-array-shape-mismatch" => {
            let src = lits.iter().find(|x| x.starts_with('{')).unwrap().clone();
            let input = alloc(rt, src.as_bytes());
            let _ = rt.json_parse(input, &shape_accounts());
        }
        "limits-slot-arg-shape" => {
            let _ = rt.call_slot_literal("crypto.sha256", &[SlotArg::Null]);
        }
        "limits-string-boundary" => {
            let s = lits.iter().find(|x| x.as_str() != "output.write").unwrap().clone();
            let i = *nums.first().unwrap() as i64;
            let sr = alloc(rt, s.as_bytes());
            let _ = rt.str_slice(sr, i, None);
        }
        "limits-uncaught-throw" => {
            let msg = lits.iter().find(|x| x.as_str() != "output.write").unwrap().clone();
            let e = rt.error_new_from_str(&msg);
            let _ = rt.throw_error(&e.message);
        }
        other => panic!("unhandled limits vector {other}"),
    }
}

fn drive_control(v: &Vector, rt: &mut Runtime) {
    let lits = string_literals(&v.script_text);
    let nums = number_literals(&v.script_text);
    match v.name.as_str() {
        "control-sort-lex" => {
            let a = array_new(nums[0..3].iter().map(|n| Value::Number(*n)).collect());
            rt.array_sort_default(&a).unwrap();
            let sep = lits.iter().find(|x| x.as_str() == ",").unwrap().clone();
            let vals: Vec<f64> = a.borrow().iter().map(|v| match v { Value::Number(n) => *n, _ => panic!() }).collect();
            let mut out = String::new();
            for (i, n) in vals.iter().enumerate() {
                if i > 0 { out.push_str(&sep); }
                out.push_str(&number_to_string(*n));
            }
            write(rt, out.as_bytes());
        }
        "control-try-finally" => {
            let t = lits[1].clone();
            let x = lits[2].clone();
            let c = lits[3].clone();
            let f = lits[4].clone();
            let res = rt.run_try_catch_finally(
                |rt| {
                    write(rt, t.as_bytes());
                    let e = rt.error_new_from_str(&x);
                    rt.throw_error(&e.message).map(|_| ()).map_err(|_| ())
                },
                |rt, e| {
                    write(rt, format!("{c}{}", e.message).as_bytes());
                    Ok(())
                },
                |rt| { write(rt, f.as_bytes()); },
            );
            assert_eq!(res, Ok(()));
        }
        other => panic!("unhandled control vector {other}"),
    }
}

pub fn execute_vector(v: &Vector) -> Runtime {
    let mut rt = runtime_for(v);
    match v.class.as_str() {
        "string" => drive_string(v, &mut rt),
        "limits" => drive_limits(v, &mut rt),
        "control" => drive_control(v, &mut rt),
        "slot" => {
            let lits = string_literals(&v.script_text);
            match v.name.as_str() {
                "slot-output-order" => {
                    let vals: Vec<&String> = lits.iter().filter(|x| x.as_str() != "output.write").collect();
                    let a = alloc(&mut rt, vals[0].as_bytes());
                    let b = alloc(&mut rt, vals[1].as_bytes());
                    assert_eq!(rt.call_slot_literal("output.write", &[SlotArg::Str(a)]), Ok(SlotReturn::Undefined));
                    assert_eq!(rt.call_slot_literal("output.write", &[SlotArg::Str(b)]), Ok(SlotReturn::Undefined));
                }
                "slot-seed-idempotent" => {
                    let pipe_lit = lits.iter().find(|x| x.as_str() == "|").unwrap().clone();
                    let s1 = rt.__seed().unwrap();
                    let s2 = rt.__seed().unwrap();
                    let pipe = alloc(&mut rt, pipe_lit.as_bytes());
                    let joined = rt.str_concat(s1, &[pipe, s2]).unwrap();
                    write_ref(&mut rt, joined);
                }
                "slot-sha256-abc" => {
                    let input = lits.iter().find(|x| x.as_str() != "output.write" && x.as_str() != "crypto.sha256").unwrap().clone();
                    let s = alloc(&mut rt, input.as_bytes());
                    let ret = rt.call_slot_literal("crypto.sha256", &[SlotArg::Str(s)]).unwrap();
                    let SlotReturn::Str(digest) = ret else { panic!("sha returns string") };
                    let _ = rt.call_slot_literal("output.write", &[SlotArg::Str(digest)]).unwrap();
                }
                other => panic!("unhandled slot vector {other}"),
            }
        }
        "determinism" => match v.name.as_str() {
            "determinism-hello" => {
                let lits = string_literals(&v.script_text);
                let msg = lits.iter().find(|x| x.as_str() != "output.write").unwrap().clone();
                write(&mut rt, msg.as_bytes());
            }
            "determinism-readinput" => {
                let input = rt.read_input().unwrap();
                write_ref(&mut rt, input);
            }
            other => panic!("unhandled determinism vector {other}"),
        },
        "float-edge" => {
            let value = eval_float_vector(v);
            let out = number_to_string(value);
            let r = alloc(&mut rt, out.as_bytes());
            rt.output_write(r).unwrap();
        }
        "reject" => panic!("reject vector {} is not a runtime vector", v.name),
        other => panic!("unhandled class {other}"),
    }
    rt
}
