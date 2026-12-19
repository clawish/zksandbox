use zkvm_subset::{parse_str, validate_script_with_extensions};

fn rules(src: &str, ext: &[&str]) -> Vec<&'static str> {
    let ps = parse_str("test.js", src).unwrap();
    validate_script_with_extensions(&ps, ext).iter().map(|d| d.rule.as_str()).collect()
}

#[test]
fn number_formats_extension_releases_only_the_d4_surface() {
    let src = "const a = (1.25).toFixed(1); const b = (1.25).toPrecision(2); const c = (1.25).toExponential(1); const d = (255).toString(16);";
    assert_eq!(rules(src, &[]), vec!["JS-B17", "JS-B17", "JS-B17", "JS-B17"]);
    assert!(rules(src, &["number-formats"]).is_empty());
    // Still banned outside D.4: toLocaleString, Math.sin, **, and v1 b9 constructs.
    assert_eq!(rules("const x = (1).toLocaleString();", &["number-formats"]), vec!["JS-B17"]);
    assert_eq!(rules("const x = Math.sin(1);", &["number-formats"]), vec!["JS-B17"]);
    assert_eq!(rules("const x = 2 ** 3;", &["number-formats"]), vec!["JS-B17"]);
    assert_eq!(rules("const m = new Map();", &["number-formats"]), vec!["JS-B9"]);
}
