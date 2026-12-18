use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

fn runner() -> PathBuf {
    repo_root().join("compiler/tools/vector-runner.mjs")
}

fn temp_root(tag: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("zkvm-f07-runner-{}-{tag}", std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    p
}

fn copy_dir_all(src: &Path, dst: &Path) {
    fs::create_dir_all(dst).unwrap();
    for entry in fs::read_dir(src).unwrap() {
        let entry = entry.unwrap();
        let ty = entry.file_type().unwrap();
        let to = dst.join(entry.file_name());
        if ty.is_dir() {
            copy_dir_all(&entry.path(), &to);
        } else {
            fs::copy(entry.path(), to).unwrap();
        }
    }
}

fn copy_sample_case(dst_root: &Path, sample_dir: &str, class_dir: &str) {
    let src = repo_root().join("vectors").join(sample_dir);
    let case_name = src.file_name().unwrap();
    copy_dir_all(&src, &dst_root.join(class_dir).join(case_name));
}

fn sample_path(dst_root: &Path, class_dir: &str, sample_dir: &str) -> PathBuf {
    let src = repo_root().join("vectors").join(sample_dir);
    let name = src.file_name().unwrap();
    dst_root.join(class_dir).join(name)
}

const FULL_FIXTURE_SAMPLES: &[(&str, &str)] = &[
    ("float", "float/float-0-1"),
    ("string", "string/string-case-mapping"),
    ("control", "control/control-loop-sum"),
    ("slot", "slot/slot-output-order"),
    ("reject", "reject/b1-entropy"),
    ("determinism", "determinism/determinism-hello"),
    ("limits", "limits/limits-array-bounds"),
];

fn make_full_fixture(tag: &str) -> PathBuf {
    let root = temp_root(tag);
    for (class_dir, sample) in FULL_FIXTURE_SAMPLES {
        copy_sample_case(&root, sample, class_dir);
    }
    root
}

fn run_runner(args: &[&str]) -> std::process::Output {
    Command::new("node")
        .arg(runner())
        .args(args)
        .current_dir(repo_root())
        .output()
        .expect("spawn vector runner")
}

fn stdout(out: &std::process::Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn stderr(out: &std::process::Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

fn load_case(dir: &Path) -> serde_json::Value {
    serde_json::from_str(&fs::read_to_string(dir.join("case.json")).unwrap()).unwrap()
}

fn save_case(dir: &Path, value: &serde_json::Value) {
    fs::write(dir.join("case.json"), serde_json::to_string_pretty(value).unwrap()).unwrap();
}

#[test]
fn runner_full_fixture_passes_and_reports_all_seven_classes() {
    let root = make_full_fixture("full_pass");
    let out = run_runner(&["--vectors", root.to_str().unwrap()]);
    let so = stdout(&out);
    let se = stderr(&out);
    let _ = fs::remove_dir_all(&root);
    assert!(out.status.success(), "stdout:\n{so}\nstderr:\n{se}");
    for class in ["float-edge", "string", "control", "slot", "reject", "determinism", "limits"] {
        assert!(so.contains(&format!("== {class}: total=1 pass=1 fail=0 gap=0")), "{so}");
    }
    assert!(so.contains("TOTAL: total=7 pass=7 fail=0 gap=0"), "{so}");
    assert!(so.contains("RESULT: PASS (7/7)"), "{so}");
}

#[test]
fn runner_rejects_wrong_expected_hash() {
    let root = temp_root("wrong_hash");
    copy_sample_case(&root, "control/control-loop-sum", "control");
    let dir = sample_path(&root, "control", "control/control-loop-sum");
    let mut case = load_case(&dir);
    case["expected_output_hash"] = serde_json::Value::String("0".repeat(96));
    save_case(&dir, &case);
    let out = run_runner(&["--vectors", root.to_str().unwrap(), "--class", "control"]);
    let so = stdout(&out);
    let _ = fs::remove_dir_all(&root);
    assert!(!out.status.success(), "{so}");
    assert!(so.contains("FAIL control-loop-sum [control]"), "{so}");
    assert!(so.contains(&format!("expected_hash={}", "0".repeat(96))), "{so}");
    assert!(so.contains("got_hash=518fa35b80b3e754a4c0e23d1f496a333bfe0eab38e9ba8a0e7c2084a71dca7327155707dd392ffa6e8b2fdf1e19838a"), "{so}");
    assert!(so.contains("RESULT: FAIL"), "{so}");
}

#[test]
fn runner_rejects_wrong_expected_status() {
    let root = temp_root("wrong_status");
    copy_sample_case(&root, "control/control-loop-sum", "control");
    let dir = sample_path(&root, "control", "control/control-loop-sum");
    let mut case = load_case(&dir);
    case["expected_status"] = serde_json::Value::String("ARRAY_BOUNDS".to_string());
    save_case(&dir, &case);
    let out = run_runner(&["--vectors", root.to_str().unwrap(), "--class", "control"]);
    let so = stdout(&out);
    let _ = fs::remove_dir_all(&root);
    assert!(!out.status.success(), "{so}");
    assert!(so.contains("FAIL control-loop-sum [control]"), "{so}");
    assert!(so.contains("expected_status=ARRAY_BOUNDS got_status=OK"), "{so}");
    assert!(so.contains("RESULT: FAIL"), "{so}");
}

#[test]
fn runner_rejects_missing_and_malformed_case_json() {
    // Malformed case.json.
    let root = temp_root("malformed_case");
    fs::create_dir_all(root.join("control/broken")).unwrap();
    fs::write(root.join("control/broken/case.json"), "{not json").unwrap();
    fs::write(root.join("control/broken/script.js"), "__call(\"output.write\", [\"x\"]);\n").unwrap();
    let out = run_runner(&["--vectors", root.to_str().unwrap(), "--class", "control"]);
    let so = stdout(&out);
    let _ = fs::remove_dir_all(&root);
    assert!(!out.status.success(), "{so}");
    assert!(so.contains("FAIL broken [control]"), "{so}");
    assert!(so.contains("malformed case.json"), "{so}");
    assert!(so.contains("RESULT: FAIL"), "{so}");

    // Missing case.json in a case directory.
    let root = temp_root("missing_case");
    fs::create_dir_all(root.join("control/no-case")).unwrap();
    fs::write(root.join("control/no-case/script.js"), "const x = 1;\n").unwrap();
    let out = run_runner(&["--vectors", root.to_str().unwrap(), "--class", "control"]);
    let so = stdout(&out);
    let _ = fs::remove_dir_all(&root);
    assert!(!out.status.success(), "{so}");
    assert!(so.contains("FAIL no-case [control]"), "{so}");
    assert!(so.contains("missing case.json"), "{so}");
    assert!(so.contains("RESULT: FAIL"), "{so}");
}

#[test]
fn runner_rejects_reject_wrong_rule_and_location() {
    // Wrong rule ID expected.
    let root = temp_root("reject_rule");
    copy_sample_case(&root, "reject/b1-entropy", "reject");
    let dir = sample_path(&root, "reject", "reject/b1-entropy");
    let mut case = load_case(&dir);
    case["rule"] = serde_json::Value::String("JS-B2".to_string());
    save_case(&dir, &case);
    let out = run_runner(&["--vectors", root.to_str().unwrap(), "--class", "reject"]);
    let so = stdout(&out);
    let _ = fs::remove_dir_all(&root);
    assert!(!out.status.success(), "{so}");
    assert!(so.contains("FAIL b1-entropy [reject]"), "{so}");
    assert!(so.contains("expected_rule=JS-B2 got_rules=JS-B1"), "{so}");
    assert!(so.contains("got_location="), "{so}");
    assert!(so.contains("RESULT: FAIL"), "{so}");

    // Wrong expected diagnostic location.
    let root = temp_root("reject_location");
    copy_sample_case(&root, "reject/b1-entropy", "reject");
    let dir = sample_path(&root, "reject", "reject/b1-entropy");
    let mut case = load_case(&dir);
    case["expected_line"] = serde_json::json!(99);
    save_case(&dir, &case);
    let out = run_runner(&["--vectors", root.to_str().unwrap(), "--class", "reject"]);
    let so = stdout(&out);
    let _ = fs::remove_dir_all(&root);
    assert!(!out.status.success(), "{so}");
    assert!(so.contains("FAIL b1-entropy [reject]"), "{so}");
    assert!(so.contains("expected_location=line:99 column:*"), "{so}");
    assert!(so.contains("got_location="), "{so}");
    assert!(so.contains("location check failed"), "{so}");
    assert!(so.contains("RESULT: FAIL"), "{so}");
}

#[test]
fn runner_rejects_missing_and_empty_classes() {
    let root = make_full_fixture("missing_class");
    fs::remove_dir_all(root.join("control")).unwrap();
    let out = run_runner(&["--vectors", root.to_str().unwrap()]);
    let so = stdout(&out);
    let _ = fs::remove_dir_all(&root);
    assert!(!out.status.success(), "{so}");
    assert!(so.contains("FAIL <class> [control]"), "{so}");
    assert!(so.contains("missing class directory 'control'"), "{so}");
    assert!(so.contains("RESULT: FAIL"), "{so}");

    let root = make_full_fixture("empty_class");
    for entry in fs::read_dir(root.join("control")).unwrap() {
        fs::remove_dir_all(entry.unwrap().path()).unwrap();
    }
    let out = run_runner(&["--vectors", root.to_str().unwrap()]);
    let so = stdout(&out);
    let _ = fs::remove_dir_all(&root);
    assert!(!out.status.success(), "{so}");
    assert!(so.contains("FAIL <class> [control]"), "{so}");
    assert!(so.contains("empty class 'control'"), "{so}");
    assert!(so.contains("RESULT: FAIL"), "{so}");
}

#[test]
fn runner_adapter_gap_exits_nonzero() {
    let root = temp_root("adapter_gap");
    let dir = root.join("control/gap-case");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("script.js"), "class A {}\n").unwrap();
    let case = serde_json::json!({
        "name": "gap-case",
        "class": "control",
        "rule": null,
        "script": "script.js",
        "expected_status": "OK",
        "expected_output_hash": "0".repeat(96),
        "oracle": false,
    });
    save_case(&dir, &case);
    let out = run_runner(&["--vectors", root.to_str().unwrap(), "--class", "control"]);
    let so = stdout(&out);
    let _ = fs::remove_dir_all(&root);
    assert!(!out.status.success(), "{so}");
    assert!(so.contains("GAP gap-case [control]"), "{so}");
    assert!(so.contains("lower error"), "{so}");
    assert!(so.contains("gap=1"), "{so}");
    assert!(so.contains("RESULT: FAIL"), "{so}");
    assert!(!so.contains("RESULT: PASS"), "{so}");
}

#[test]
fn runner_compile_only_is_labelled_non_acceptance_and_nonzero() {
    let root = temp_root("compile_only");
    copy_sample_case(&root, "control/control-loop-sum", "control");
    let dir = sample_path(&root, "control", "control/control-loop-sum");
    let mut case = load_case(&dir);
    case["expected_output_hash"] = serde_json::Value::String("0".repeat(96));
    save_case(&dir, &case);
    let out = run_runner(&[
        "--vectors", root.to_str().unwrap(), "--class", "control", "--compile-only",
    ]);
    let so = stdout(&out);
    let _ = fs::remove_dir_all(&root);
    assert!(!out.status.success(), "{so}");
    assert!(so.contains("NON-ACCEPTANCE MODE: --compile-only"), "{so}");
    assert!(so.contains("RESULT: NON-ACCEPTANCE"), "{so}");
    assert!(!so.contains("RESULT: PASS"), "{so}");
}

#[test]
fn runner_refuses_allow_gaps_flag() {
    let out = run_runner(&["--allow-gaps"]);
    assert!(!out.status.success());
    assert!(stderr(&out).contains("--allow-gaps is not supported"), "{}", stderr(&out));
}
