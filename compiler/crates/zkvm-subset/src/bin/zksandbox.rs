//! Minimal PJS CLI: `check`, `compile` (stage 2 only), and `check-vectors`.
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use zkvm_subset::{parse_file, validate_script_with_extensions, validate_full_source_with_extensions, Diagnostic};

fn usage() -> ! {
    eprintln!("usage:\n  zksandbox check <script.js>\n  zksandbox compile <script.js> --out <path>\n  zksandbox check-vectors --class reject [--json]");
    std::process::exit(2);
}

fn print_diags_json(ds: &[Diagnostic]) {
    let arr: Vec<_> = ds.iter().map(Diagnostic::to_json).collect();
    println!("{}", serde_json::to_string(&arr).unwrap());
}

fn parse_extensions(args: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--extensions" && i + 1 < args.len() {
            for e in args[i + 1].split(',') {
                let e = e.trim();
                if !e.is_empty() { out.push(e.to_string()); }
            }
            i += 2;
            continue;
        }
        i += 1;
    }
    out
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
    let exts = parse_extensions(args);
    let ext_refs: Vec<&str> = exts.iter().map(String::as_str).collect();
    let ds = validate_script_with_extensions(&ps, &ext_refs);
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
    let exts = parse_extensions(args);
    let ext_refs: Vec<&str> = exts.iter().map(String::as_str).collect();
    let ds = validate_script_with_extensions(&ps, &ext_refs);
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
    let json_mode = args.iter().any(|a| a == "--json");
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
    let mut records: Vec<serde_json::Value> = Vec::new();
    for dir in dirs {
        let case_path = dir.join("case.json");
        if !case_path.exists() {
            if json_mode {
                failed += 1;
                records.push(serde_json::json!({
                    "name": dir.file_name().unwrap().to_string_lossy(),
                    "dir": dir.display().to_string(),
                    "expected_rule": "",
                    "pass": false,
                    "diagnostics": [],
                    "error": "missing case.json",
                }));
            }
            continue;
        }
        checked += 1;
        let case_text = match std::fs::read_to_string(&case_path) {
            Ok(t) => t,
            Err(e) => {
                if json_mode {
                    failed += 1;
                    records.push(serde_json::json!({
                        "name": dir.file_name().unwrap().to_string_lossy(),
                        "dir": dir.display().to_string(),
                        "expected_rule": "",
                        "pass": false,
                        "diagnostics": [],
                        "error": format!("cannot read case.json: {e}"),
                    }));
                } else {
                    eprintln!("FAIL {}: cannot read case.json: {}", dir.display(), e);
                    failed += 1;
                }
                continue;
            }
        };
        let case: serde_json::Value = match serde_json::from_str(&case_text) {
            Ok(v) => v,
            Err(e) => {
                if json_mode {
                    failed += 1;
                    records.push(serde_json::json!({
                        "name": dir.file_name().unwrap().to_string_lossy(),
                        "dir": dir.display().to_string(),
                        "expected_rule": "",
                        "pass": false,
                        "diagnostics": [],
                        "error": format!("malformed case.json: {e}"),
                    }));
                } else {
                    eprintln!("FAIL {}: malformed case.json: {}", dir.display(), e);
                    failed += 1;
                }
                continue;
            }
        };
        let name = case["name"].as_str().unwrap_or("").to_string();
        let rule = case["rule"].as_str().unwrap_or("").to_string();
        let script_name = case["script"].as_str().unwrap_or("script.js");
        let script = dir.join(script_name);
        let src = match std::fs::read_to_string(&script) {
            Ok(s) => s,
            Err(e) => {
                let msg = format!("cannot read script {}: {e}", script.display());
                if json_mode {
                    failed += 1;
                    records.push(serde_json::json!({
                        "name": if name.is_empty() { dir.file_name().unwrap().to_string_lossy().into_owned() } else { name },
                        "dir": dir.display().to_string(),
                        "script": script.display().to_string(),
                        "expected_rule": rule,
                        "pass": false,
                        "diagnostics": [],
                        "error": msg,
                    }));
                } else {
                    eprintln!("FAIL {}: {}", dir.display(), msg);
                    failed += 1;
                }
                continue;
            }
        };
        let script_name_display = script.display().to_string();
        let exts = parse_extensions(args);
        let ext_refs: Vec<&str> = exts.iter().map(String::as_str).collect();
        let ds = match validate_full_source_with_extensions(&script_name_display, &src, &ext_refs) {
            Ok(ds) => ds,
            Err(e) => {
                let msg = format!("syntax error: {e}");
                if json_mode {
                    failed += 1;
                    records.push(serde_json::json!({
                        "name": if name.is_empty() { dir.file_name().unwrap().to_string_lossy().into_owned() } else { name },
                        "dir": dir.display().to_string(),
                        "script": script_name_display,
                        "expected_rule": rule,
                        "pass": false,
                        "diagnostics": [],
                        "error": msg,
                    }));
                } else {
                    eprintln!("FAIL {}: {}", dir.display(), msg);
                    failed += 1;
                }
                continue;
            }
        };
        let hit = ds.iter().find(|d| {
            d.rule.as_str() == rule
                && d.location.file == script_name_display
                && d.location.line >= 1
        });
        let pass = hit.is_some();
        let got_rules: Vec<&str> = ds.iter().map(|d| d.rule.as_str()).collect();
        if json_mode {
            if !pass { failed += 1; }
            let location = hit.map(|d| serde_json::json!({
                "file": d.location.file,
                "line": d.location.line,
                "column": d.location.column,
            }));
            let error = if pass { None } else {
                Some(format!("expected {}, got {:?} with a valid location", rule, got_rules))
            };
            let diags: Vec<serde_json::Value> = ds.iter().map(Diagnostic::to_json).collect();
            records.push(serde_json::json!({
                "name": if name.is_empty() { dir.file_name().unwrap().to_string_lossy().into_owned() } else { name },
                "dir": dir.display().to_string(),
                "script": script_name_display,
                "expected_rule": rule,
                "got_rules": got_rules,
                "location": location,
                "pass": pass,
                "diagnostics": diags,
                "error": error,
            }));
        } else if pass {
            println!("ok   {} -> {}", dir.file_name().unwrap().to_string_lossy(), rule);
        } else {
            eprintln!("FAIL {}: expected {}, got {:?}", dir.display(), rule, got_rules);
            failed += 1;
        }
    }
    if json_mode {
        let out = serde_json::json!({
            "checked": checked,
            "failed": failed,
            "cases": records,
        });
        println!("{}", serde_json::to_string(&out).unwrap());
        if checked == 0 || failed > 0 { std::process::exit(1); }
    } else {
        println!("{checked} reject vectors checked, {failed} failed");
        if checked < 19 || failed > 0 { std::process::exit(1); }
    }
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
