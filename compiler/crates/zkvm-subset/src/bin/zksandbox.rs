//! Minimal PJS CLI: `check`, `compile` (stage 2 only), and `check-vectors`.
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use zkvm_subset::{parse_file, validate_script, validate_full_source, Diagnostic};

fn usage() -> ! {
    eprintln!("usage:\n  zksandbox check <script.js>\n  zksandbox compile <script.js> --out <path>\n  zksandbox check-vectors --class reject");
    std::process::exit(2);
}

fn print_diags_json(ds: &[Diagnostic]) {
    let arr: Vec<_> = ds.iter().map(Diagnostic::to_json).collect();
    println!("{}", serde_json::to_string(&arr).unwrap());
}

fn cmd_check(args: &[String]) {
    if args.is_empty() { usage(); }
    let path = Path::new(&args[0]);
    let ps = match parse_file(path) {
        Ok(ps) => ps,
        Err(e) => {
            eprintln!("{}: syntax error: {}", e.location, e.message);
            std::process::exit(1);
        }
    };
    let ds = validate_script(&ps);
    if ds.is_empty() {
        println!("ok");
    } else {
        for d in &ds {
            eprintln!("{}", d.to_human());
        }
        if args.iter().any(|a| a == "--json") {
            print_diags_json(&ds);
        }
        std::process::exit(1);
    }
}

fn cmd_compile(args: &[String]) {
    if args.is_empty() { usage(); }
    let path = Path::new(&args[0]);
    if !args.iter().any(|a| a == "--out") { usage(); }
    let ps = match parse_file(path) {
        Ok(ps) => ps,
        Err(e) => {
            eprintln!("{}: syntax error: {}", e.location, e.message);
            std::process::exit(1);
        }
    };
    let ds = validate_script(&ps);
    if !ds.is_empty() {
        for d in &ds {
            eprintln!("{}", d.to_human());
        }
        std::process::exit(1);
    }
    eprintln!("error: stage 3 (WASM emission) is not implemented yet");
    std::process::exit(2);
}

fn find_vectors_root() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("ZKVM_VECTORS") {
        let p = PathBuf::from(p);
        if p.join("reject").is_dir() { return Some(p); }
    }
    let mut cur = std::env::current_dir().ok()?;
    loop {
        let cand = cur.join("vectors");
        if cand.join("reject").is_dir() { return Some(cand); }
        if !cur.pop() { break; }
    }
    None
}

fn cmd_check_vectors(args: &[String]) {
    let want_reject = args.iter().any(|a| a == "--class") &&
        args.iter().any(|a| a == "reject");
    if !want_reject { usage(); }
    let root = find_vectors_root().expect("vectors/reject not found (set ZKVM_VECTORS)");
    let reject = root.join("reject");
    let mut dirs: Vec<_> = std::fs::read_dir(&reject)
        .expect("read vectors/reject")
        .map(|e| e.unwrap().path())
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();
    let mut failed = 0usize;
    let mut checked = 0usize;
    for dir in dirs {
        let case_path = dir.join("case.json");
        if !case_path.exists() { continue; }
        checked += 1;
        let case: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&case_path).unwrap()).unwrap();
        let rule = case["rule"].as_str().unwrap_or("").to_string();
        let script = dir.join(case["script"].as_str().unwrap_or("script.js"));
        let src = std::fs::read_to_string(&script).unwrap();
        let name = script.display().to_string();
        let ds = match validate_full_source(&name, &src) {
            Ok(ds) => ds,
            Err(e) => {
                eprintln!("FAIL {}: syntax error: {}", dir.display(), e);
                failed += 1;
                continue;
            }
        };
        let ok = ds.iter().any(|d| d.rule.as_str() == rule && d.location.line >= 1);
        if !ok {
            eprintln!("FAIL {}: expected {}, got {:?}", dir.display(), rule, ds.iter().map(|d| d.rule.as_str()).collect::<Vec<_>>());
            failed += 1;
        } else {
            println!("ok   {} -> {}", dir.file_name().unwrap().to_string_lossy(), rule);
        }
    }
    println!("{checked} reject vectors checked, {failed} failed");
    if checked < 19 || failed > 0 { std::process::exit(1); }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() { usage(); }
    match args[0].as_str() {
        "check" => cmd_check(&args[1..]),
        "compile" => cmd_compile(&args[1..]),
        "check-vectors" => cmd_check_vectors(&args[1..]),
        "--help" | "-h" => usage(),
        _ => usage(),
    }
    ExitCode::SUCCESS
}
