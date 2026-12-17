use std::path::{Path, PathBuf};
use std::process::Command;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn bundle(entry: &Path, out: &Path, cwd: &Path) {
    let script = root().join("tools/bundler/bundle.mjs");
    let status = Command::new("node")
        .arg(&script)
        .arg(entry)
        .arg(out)
        .current_dir(cwd)
        .status()
        .expect("spawn node bundle");
    assert!(status.success(), "bundle failed");
}

#[test]
fn pinned_tool_versions_and_lockfiles_exist() {
    let root = root();
    let tv: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(root.join("tool-versions.json")).unwrap())
            .unwrap();
    assert_eq!(tv["node"], "26.12.1");
    assert_eq!(tv["bundler"]["name"], "esbuild");
    assert_eq!(tv["bundler"]["version"], "0.28.2");
    assert!(root.join("tools/bundler/package-lock.json").exists());
    assert!(root.join("tools/parser/package-lock.json").exists());
    let pkg: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(root.join("tools/bundler/package.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(pkg["dependencies"]["esbuild"], "0.28.2");
}

#[test]
fn bundle_is_byte_identical_across_working_directories() {
    let root = root();
    let entry = root.join("crates/zkvm-subset/tests/fixtures/bundle/entry.js");
    let out1 = std::env::temp_dir().join(format!("zkvm-bundle-{}-1.js", std::process::id()));
    let out2 = std::env::temp_dir().join(format!("zkvm-bundle-{}-2.js", std::process::id()));
    bundle(&entry, &out1, &root);
    let other_cwd = std::env::temp_dir();
    bundle(&entry, &out2, &other_cwd);
    let a = std::fs::read(&out1).unwrap();
    let b = std::fs::read(&out2).unwrap();
    assert_eq!(a, b, "bundle bytes differ across working directories");
    let text = String::from_utf8(a).unwrap();
    assert!(!text.contains("ordinary comment"), "non-shape comments must be stripped: {text}");
    assert!(text.contains("// shape: { id: number }"), "shape annotation must survive: {text}");
    assert!(!text.contains("var "), "bundle must be PJS-valid (no `var`): {text}");
    assert!(!text.contains("./a.js"), "module path comments must not leak: {text}");
    // The normalized bundle passes stage-2 subset validation.
    let ds = zkvm_subset::validate_full_source("bundle.js", &text).unwrap();
    assert!(ds.is_empty(), "bundle not PJS-clean: {:?}", ds.iter().map(|d| d.to_human()).collect::<Vec<_>>());
    let _ = std::fs::remove_file(out1);
    let _ = std::fs::remove_file(out2);
}

#[test]
fn bundle_contains_no_absolute_host_paths() {
    let root = root();
    let entry = root.join("crates/zkvm-subset/tests/fixtures/bundle/entry.js");
    let out = std::env::temp_dir().join(format!("zkvm-bundle-path-{}.js", std::process::id()));
    bundle(&entry, &out, &root);
    let text = std::fs::read_to_string(&out).unwrap();
    assert!(!text.contains(&root.display().to_string()), "absolute root path leaked: {text}");
    assert!(!text.contains("/home/"), "host path leaked: {text}");
    let _ = std::fs::remove_file(out);
}
