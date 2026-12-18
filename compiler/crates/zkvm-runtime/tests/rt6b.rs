use std::path::PathBuf;
use std::process::Command;

#[test]
fn vector_adapter_executes_control_and_determinism_vectors() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let adapter = root.join("compiler/tools/vector-adapter.mjs");
    for (cls, expect) in [
        ("control", "== control: total=7 pass=7 fail=0 gap=0"),
        ("determinism", "== determinism: total=2 pass=2 fail=0 gap=0"),
    ] {
        let out = Command::new("node")
            .arg(&adapter)
            .args(["--class", cls, "--allow-gaps"])
            .output()
            .expect("spawn vector adapter");
        assert!(
            out.status.success(),
            "adapter {cls} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let so = String::from_utf8_lossy(&out.stdout);
        assert!(so.contains(expect), "adapter {cls} output:\n{so}");
    }
}
