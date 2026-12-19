use zkvm_subset::{parse_str, validate_script_with_extensions};

fn rules(src: &str, ext: &[&str]) -> Vec<&'static str> {
    let ps = parse_str("test.js", src).unwrap();
    validate_script_with_extensions(&ps, ext).iter().map(|d| d.rule.as_str()).collect()
}

#[test]
fn libm_extension_releases_only_established_functions() {
    assert_eq!(rules("Math.cbrt(27);", &[]), vec!["JS-B17"]);
    assert_eq!(rules("Math.hypot(3, 4);", &[]), vec!["JS-B17"]);
    assert!(rules("Math.cbrt(27); Math.hypot(3, 4);", &["libm"]).is_empty());
    // Unreleased JS-B17 surface stays banned under libm.
    for src in [
        "Math.sin(1);", "Math.exp(1);", "Math.log(1);", "Math.pow(2, 3);",
        "const x = 2 ** 3;", "let x = 2; x **= 3;",
    ] {
        assert_eq!(rules(src, &["libm"]), vec!["JS-B17"], "source: {src}");
    }
    // Other extensions/constructs are not activated by libm.
    assert_eq!(rules("new Map();", &["libm"]), vec!["JS-B9"]);
    assert_eq!(rules("Math.random();", &["libm"]), vec!["JS-B1"]);
}
