use std::process::Command;

fn zksandbox(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_zksandbox"))
        .args(args)
        .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../../.."))
        .output()
        .expect("spawn zksandbox")
}

fn tmp(name: &str, src: &str) -> std::path::PathBuf {
    let p = std::env::temp_dir().join(format!("zkvm-cli-{}-{name}.js", std::process::id()));
    std::fs::write(&p, src).unwrap();
    p
}

#[test]
fn check_clean_script_is_ok() {
    let p = tmp("clean", "const x = 1 + 2;\n");
    let out = zksandbox(&["check", p.to_str().unwrap()]);
    let _ = std::fs::remove_file(&p);
    assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(String::from_utf8_lossy(&out.stdout).contains("ok"));
}

#[test]
fn check_reject_script_reports_rule_and_location() {
    let p = tmp("bad", "const r = Math.random();\n");
    let out = zksandbox(&["check", p.to_str().unwrap()]);
    let _ = std::fs::remove_file(&p);
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("JS-B1"), "{err}");
    assert!(err.contains(":1:"), "{err}");
}

#[test]
fn check_syntax_error_reports_location() {
    let p = tmp("syntax", "function ( {\n");
    let out = zksandbox(&["check", p.to_str().unwrap()]);
    let _ = std::fs::remove_file(&p);
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("syntax error"), "{err}");
}

#[test]
fn compile_valid_script_stops_cleanly_at_stage3() {
    let p = tmp("compile", "const x = 1;\n");
    let out = zksandbox(&["compile", p.to_str().unwrap(), "--out", "/tmp/never.bin"]);
    let _ = std::fs::remove_file(&p);
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("stage 3"));
}

#[test]
fn check_vectors_runs_all_reject_cases() {
    let out = zksandbox(&["check-vectors", "--class", "reject"]);
    let s = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{s}\n{}", String::from_utf8_lossy(&out.stderr));
    assert!(s.contains("19 reject vectors checked, 0 failed"), "{s}");
}
