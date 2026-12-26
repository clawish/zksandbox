use zkvm_subset::{parse_shape_text, validate_shapes_source, RuleId, ShapeType};

#[test]
fn annotation_grammar_parses_full_example() {
    let ty = parse_shape_text(
        "{ id: number, name: string, tags: array-of<string>, meta?: record{ ok: boolean } }",
    )
    .expect("parse");
    let ShapeType::Record(rec) = ty else { panic!("expected record") };
    assert_eq!(rec.fields.len(), 4);
    assert_eq!(rec.fields["id"].0, ShapeType::Number);
    assert_eq!(rec.fields["name"].0, ShapeType::String);
    assert!(matches!(rec.fields["tags"].0, ShapeType::Array(_)));
    assert!(rec.fields["meta"].1, "meta is optional");
    let ShapeType::Record(meta) = &rec.fields["meta"].0 else { panic!("nested record") };
    assert_eq!(meta.fields["ok"].0, ShapeType::Boolean);
}

#[test]
fn annotation_grammar_rejects_bad_types_and_trailing() {
    assert!(parse_shape_text("{ id: numbr }").is_err());
    assert!(parse_shape_text("array-of<>").is_err());
    assert!(parse_shape_text("number trailing").is_err());
}

#[test]
fn json_parse_requires_declared_shape() {
    let bad = "const r = JSON.parse(readInput());\n";
    let ds = validate_shapes_source("bad.js", bad).unwrap();
    assert!(ds.iter().any(|d| d.rule == RuleId::B4), "{ds:?}");

    let good = "// shape: { id: number, name: string }\nconst r = JSON.parse(readInput());\n";
    let ds = validate_shapes_source("good.js", good).unwrap();
    assert!(ds.is_empty(), "{ds:?}");
}

#[test]
fn object_literal_keys_are_checked() {
    let bad = "const o = { a: 1 };\nconst x = o.b;\n";
    let ds = validate_shapes_source("bad.js", bad).unwrap();
    assert_eq!(ds.len(), 1);
    assert_eq!(ds[0].rule, RuleId::B4);
    assert_eq!(ds[0].location.line, 2);

    let good = "const o = { a: 1, b: 'x' };\nconst x = o.b;\no.a = 2;\n";
    let ds = validate_shapes_source("good.js", good).unwrap();
    assert!(ds.is_empty(), "{ds:?}");
}

#[test]
fn direct_literal_and_computed_access() {
    let bad = "const x = ({ a: 1 }).b;\n";
    assert!(validate_shapes_source("bad.js", bad).unwrap().iter().any(|d| d.rule == RuleId::B4));
    let bad2 = "const o = { a: 1 };\nconst k = 'a';\nconst x = o[k];\n";
    assert!(validate_shapes_source("bad2.js", bad2).unwrap().iter().any(|d| d.rule == RuleId::B4));
}

#[test]
fn object_assign_requires_known_shapes() {
    let bad = "const t = Object.assign({}, unknownSource);\n";
    assert!(validate_shapes_source("bad.js", bad).unwrap().iter().any(|d| d.rule == RuleId::B4));
    let good = "const a = { x: 1 };\nconst b = { y: 2 };\nconst t = Object.assign({}, a, b);\nconst z = t.y;\n";
    let ds = validate_shapes_source("good.js", good).unwrap();
    assert!(ds.is_empty(), "{ds:?}");
}

#[test]
fn clean_corpus_still_passes_shape_check() {
    let src = r#"
// shape: { id: number }
const data = JSON.parse(readInput());
const out = { id: data.id, list: [1, 2, 3] };
const s = JSON.stringify(out);
"#;
    let ds = validate_shapes_source("clean.js", src).unwrap();
    assert!(ds.is_empty(), "{ds:?}");
}

/// Regression for CI run 51899136252: `parse_str` used pid + `SystemTime`
/// nanos as its temp filename; on coarse-clock runners two parallel tests
/// could get the same path, so `clean.js` sometimes parsed another test's
/// `const x = ({ a: 1 }).b;` and reported B4 at `1:10`. Hammer the bridge
/// concurrently to keep the temp-name allocation collision-free.
#[test]
fn concurrent_parse_str_does_not_clobber_temp_sources() {
    let clean = r#"
// shape: { id: number }
const data = JSON.parse(readInput());
const out = { id: data.id, list: [1, 2, 3] };
const s = JSON.stringify(out);
"#;
    let bad = "const x = ({ a: 1 }).b;\n";
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                for i in 0..6 {
                    let (src, expect_clean) = if i % 2 == 0 { (clean, true) } else { (bad, false) };
                    let ds = validate_shapes_source("case.js", src).unwrap();
                    if expect_clean {
                        assert!(ds.is_empty(), "clean source got diagnostics: {ds:?}");
                    } else {
                        assert_eq!(ds.len(), 1, "bad source diagnostics: {ds:?}");
                        assert_eq!(ds[0].rule, RuleId::B4);
                        assert_eq!(ds[0].location.line, 1);
                        assert_eq!(ds[0].location.column, 10);
                        assert!(ds[0].message.contains("`b`"));
                    }
                }
            });
        }
    });
}
