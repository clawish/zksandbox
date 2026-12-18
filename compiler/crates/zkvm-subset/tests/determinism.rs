use std::path::PathBuf;
use std::process::Command;

fn root() -> PathBuf { PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..") }

fn lower_from(src: &str, cwd: &std::path::Path, tag: &str) -> Vec<u8> {
    let script = root().join("tools/lower/lower.mjs");
    let dir = std::env::temp_dir().join(format!("zkvm-det-{}-{tag}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src_path = dir.join(format!("{tag}.js"));
    let out_path = dir.join(format!("{tag}.wasm"));
    std::fs::write(&src_path, src).unwrap();
    let st = Command::new("node").arg(&script).arg(&src_path).arg(&out_path).current_dir(cwd).status().unwrap();
    assert!(st.success(), "lowering failed tag={tag}");
    let bytes = std::fs::read(&out_path).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    bytes
}

#[test]
fn lowering_is_byte_identical_across_runs_cwds_and_metadata_stable() {
    let src = "function inc(x){ return x + 1; } let s = \"hi\"; let a = [3,1,2]; a.sort(); inc(a[0]) + s.length;\n";
    let cwd1 = std::env::temp_dir();
    let cwd2 = root();
    let a1 = lower_from(src, &cwd1, "a1");
    let a2 = lower_from(src, &cwd1, "a2");
    let b1 = lower_from(src, &cwd2, "b1");
    assert_eq!(a1, a2, "two runs must be byte-identical");
    assert_eq!(a1, b1, "different cwd must not affect bytes");
    zkvm_wasm::validate(&a1).expect("valid canonical wasm");
    let secs = zkvm_wasm::parse_sections(&a1).unwrap();
    let (last_id, last_payload) = secs.last().unwrap();
    assert_eq!(*last_id, 0, "`.zksandbox` must be last");
    let want_meta = [10u8, b'.', b'z', b'k', b's', b'a', b'n', b'd', b'b', b'o', b'x'];
    assert!(last_payload.starts_with(&want_meta));
    assert_eq!(&last_payload[want_meta.len()..], b"{\"v\":1}", "metadata payload stable");
    // memory is memory64-only (flag 0x04)
    let mem = secs.iter().find(|(id, _)| *id == 5).unwrap();
    assert_eq!(mem.1[1] & 0x04, 0x04);
}

#[test]
fn source_order_function_indices_are_deterministic() {
    let a = "function aa(){ return 1; } function bb(){ return 2; } let x = aa() + bb();\n";
    let b = "function bb(){ return 2; } function aa(){ return 1; } let x = aa() + bb();\n";
    let a1 = lower_from(a, &std::env::temp_dir(), "ord_a1");
    let a2 = lower_from(a, &std::env::temp_dir(), "ord_a2");
    let b1 = lower_from(b, &std::env::temp_dir(), "ord_b1");
    let b2 = lower_from(b, &std::env::temp_dir(), "ord_b2");
    assert_eq!(a1, a2);
    assert_eq!(b1, b2);
    assert_ne!(a1, b1, "source order changes function/type index encoding deterministically");
    zkvm_wasm::validate(&a1).unwrap();
    zkvm_wasm::validate(&b1).unwrap();
}
