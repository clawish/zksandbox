use zkvm_subset::{rule_summary, sort_diagnostics, Diagnostic, RuleId, SourceLocation};

#[test]
fn all_19_rules_exist_and_round_trip() {
    assert_eq!(RuleId::ALL.len(), 19);
    let mut seen = std::collections::BTreeSet::new();
    for r in RuleId::ALL {
        let s = r.as_str();
        assert!(s.starts_with("JS-B"));
        assert!(seen.insert(s), "duplicate rule {s}");
        assert_eq!(RuleId::from_str(s), Some(r));
        assert!(!rule_summary(r).is_empty());
    }
    for n in 1..=19 {
        assert_eq!(RuleId::from_str(&format!("JS-B{n}")).unwrap().as_str(), format!("JS-B{n}"));
    }
    assert_eq!(RuleId::from_str("JS-B20"), None);
}

#[test]
fn diagnostic_formats_human_and_json() {
    let d = Diagnostic::new(
        RuleId::B4,
        SourceLocation::new("a.js", 3, 7),
        "property `x` is not declared",
    );
    assert_eq!(
        d.to_human(),
        "a.js:3:7: JS-B4: property `x` is not declared"
    );
    let j = d.to_json();
    assert_eq!(j["rule"], "JS-B4");
    assert_eq!(j["file"], "a.js");
    assert_eq!(j["line"], 3);
    assert_eq!(j["column"], 7);
}

#[test]
fn diagnostics_sort_deterministically() {
    let mut ds = vec![
        Diagnostic::new(RuleId::B18, SourceLocation::new("b.js", 2, 1), "x"),
        Diagnostic::new(RuleId::B5, SourceLocation::new("a.js", 5, 2), "x"),
        Diagnostic::new(RuleId::B2, SourceLocation::new("a.js", 5, 1), "x"),
    ];
    sort_diagnostics(&mut ds);
    let got: Vec<_> = ds
        .iter()
        .map(|d| (d.location.file.as_str(), d.location.line, d.location.column, d.rule.as_str()))
        .collect();
    assert_eq!(
        got,
        vec![("a.js", 5, 1, "JS-B2"), ("a.js", 5, 2, "JS-B5"), ("b.js", 2, 1, "JS-B18")]
    );
}
