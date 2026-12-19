use zkvm_subset::{validate_script_with_extensions, parse_str};

fn rules(src: &str, ext: &[&str]) -> Vec<&'static str> {
    let ps = parse_str("test.js", src).unwrap();
    validate_script_with_extensions(&ps, ext).iter().map(|d| d.rule.as_str()).collect()
}

#[test]
fn map_set_extension_removes_only_map_and_set_from_b9() {
    assert_eq!(rules("let m = new Map();", &[]), vec!["JS-B9"]);
    assert!(rules("let m = new Map(); let s = new Set();", &["map-set"]).is_empty());
    assert_eq!(rules("let w = new WeakMap();", &["map-set"]), vec!["JS-B9"]);
    assert_eq!(rules("let x = Symbol('x');", &["map-set"]), vec!["JS-B9"]);
}
