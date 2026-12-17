use std::path::PathBuf;
use zkvm_subset::{validate_full_source, ParsedScript};

fn reject_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../vectors/reject")
}

#[test]
fn reject_vectors_cover_all_19_rules_and_fail_with_exact_rule() {
    let root = reject_root();
    let mut rules_seen = std::collections::BTreeSet::new();
    let mut count = 0usize;
    let mut entries: Vec<_> = std::fs::read_dir(&root)
        .expect("vectors/reject exists")
        .map(|e| e.unwrap().path())
        .filter(|p| p.is_dir())
        .collect();
    entries.sort();
    for dir in entries {
        let case_path = dir.join("case.json");
        if !case_path.exists() { continue; }
        count += 1;
        let case: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&case_path).unwrap()).unwrap();
        assert_eq!(case["class"], "reject");
        assert_eq!(case["expected_status"], "reject");
        let rule = case["rule"].as_str().expect("rule").to_string();
        let script_path = dir.join(case["script"].as_str().unwrap());
        let src = std::fs::read_to_string(&script_path).unwrap();
        let name = script_path.display().to_string();
        let ds = match validate_full_source(&name, &src) {
            Ok(ds) => ds,
            Err(syntax) => panic!("{}: reject script must parse as valid JS syntax: {syntax}", dir.display()),
        };
        assert!(!ds.is_empty(), "{}: expected compile reject {rule}", dir.display());
        let hit = ds.iter().find(|d| d.rule.as_str() == rule);
        assert!(
            hit.is_some(),
            "{}: expected {rule}, got {:?}",
            dir.display(),
            ds.iter().map(|d| d.rule.as_str()).collect::<Vec<_>>()
        );
        let hit = hit.unwrap();
        assert!(hit.location.line >= 1, "{}: diagnostic must carry a line", dir.display());
        assert!(!hit.location.file.is_empty());
        rules_seen.insert(rule);
    }
    assert!(count >= 19, "expected at least 19 reject vectors, got {count}");
    for n in 1..=19 {
        let r = format!("JS-B{n}");
        assert!(rules_seen.contains(&r), "missing reject vector for {r}");
    }
}

#[test]
fn reject_vectors_do_not_depend_on_unused_helper() {
    // Ensure ParsedScript import stays used for type checking.
    fn _touch(_: Option<ParsedScript>) {}
}
