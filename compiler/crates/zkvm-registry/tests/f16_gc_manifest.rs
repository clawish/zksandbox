use std::fs;
use std::path::PathBuf;

use zkvm_registry::{
    parse_and_validate_manifest, GC_COLLECTOR_ID,
};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..").canonicalize().unwrap()
}

fn base_manifest() -> Vec<u8> {
    fs::read(repo_root().join("images/js-v1/manifest.json")).unwrap()
}

fn gc_manifest(threshold: u64) -> Vec<u8> {
    let base = String::from_utf8(base_manifest()).unwrap();
    let with_ext = base.replace(
        "\"spec_version\":\"1.0.0\"",
        "\"spec_version\":\"2.0.0\",\"extensions\":[\"gc\"]",
    );
    with_ext
        .replace(
            "\"allocator\":{\"id\":\"zkvm-runtime-memory64-bump-v1\"}",
            &format!(
                "\"allocator\":{{\"id\":\"zkvm-runtime-memory64-bump-v1\",\"gc\":\"{GC_COLLECTOR_ID}\",\"gc_threshold_bytes\":{threshold}}}"
            ),
        )
        .into_bytes()
}

#[test]
fn gc_allocator_fields_parse_into_manifest() {
    let bytes = gc_manifest(8_388_608);
    let m = parse_and_validate_manifest(&bytes).unwrap();
    assert_eq!(m.language.spec_version, "2.0.0");
    assert_eq!(m.language.extensions, vec!["gc".to_string()]);
    let gc = m.gc.expect("gc profile");
    assert_eq!(gc.id, GC_COLLECTOR_ID);
    assert_eq!(gc.threshold_bytes, 8_388_608);
    assert_eq!(m.allocator_id, "zkvm-runtime-memory64-bump-v1");
}

#[test]
fn non_gc_manifest_has_no_gc_profile() {
    let m = parse_and_validate_manifest(&base_manifest()).unwrap();
    assert!(m.gc.is_none());
    assert!(m.language.extensions.is_empty());
}

#[test]
fn gc_boundary_rejects_are_io_b11() {
    // threshold must satisfy 0 < n <= max_image_memory_bytes (96 MiB)
    for bad in [0u64, 100_663_297] {
        let bytes = gc_manifest(bad);
        let e = parse_and_validate_manifest(&bytes).unwrap_err();
        assert_eq!(e.rule_id(), "IO-B11", "threshold {bad}: {e}");
    }
    // wrong collector id
    let bytes = String::from_utf8(gc_manifest(4096)).unwrap()
        .replace(GC_COLLECTOR_ID, "zkvm-runtime-other-v1").into_bytes();
    assert_eq!(parse_and_validate_manifest(&bytes).unwrap_err().rule_id(), "IO-B11");
    // missing threshold key
    let bytes = String::from_utf8(gc_manifest(4096)).unwrap()
        .replace(",\"gc_threshold_bytes\":4096", "").into_bytes();
    assert_eq!(parse_and_validate_manifest(&bytes).unwrap_err().rule_id(), "IO-B11");
    // gc fields without gc extension
    let bytes = String::from_utf8(base_manifest()).unwrap()
        .replace(
            "\"allocator\":{\"id\":\"zkvm-runtime-memory64-bump-v1\"}",
            &format!("\"allocator\":{{\"id\":\"zkvm-runtime-memory64-bump-v1\",\"gc\":\"{GC_COLLECTOR_ID}\",\"gc_threshold_bytes\":4096}}"),
        ).into_bytes();
    assert_eq!(parse_and_validate_manifest(&bytes).unwrap_err().rule_id(), "IO-B11");
    // extension on 1.0.0 is illegal
    let bytes = String::from_utf8(base_manifest()).unwrap()
        .replace("\"spec_version\":\"1.0.0\"", "\"spec_version\":\"1.0.0\",\"extensions\":[\"gc\"]")
        .into_bytes();
    assert_eq!(parse_and_validate_manifest(&bytes).unwrap_err().rule_id(), "IO-B11");
}
