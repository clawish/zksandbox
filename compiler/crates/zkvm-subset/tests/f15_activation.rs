use zkvm_subset::{parse_str, validate_script_with_extensions};

fn rules(src: &str, ext: &[&str]) -> Vec<&'static str> {
    let ps = parse_str("test.js", src).unwrap();
    validate_script_with_extensions(&ps, ext).iter().map(|d| d.rule.as_str()).collect()
}

#[test]
fn bigint_extension_removes_only_bigint_from_b9() {
    assert_eq!(rules("let x = 1n;", &[]), vec!["JS-B9"]);
    assert_eq!(rules("let x = BigInt(1);", &[]), vec!["JS-B9"]);
    assert!(rules("let x = 1n; let y = BigInt('2');", &["bigint"]).is_empty());
    assert_eq!(rules("let s = Symbol('x');", &["bigint"]), vec!["JS-B9"]);
    assert_eq!(rules("let m = new Map();", &["bigint"]), vec!["JS-B9"]);
    assert_eq!(rules("let w = new WeakMap();", &["bigint"]), vec!["JS-B9"]);
    // Other extensions/constructs unchanged.
    assert_eq!(rules("Math.sin(1);", &["bigint"]), vec!["JS-B17"]);
}
