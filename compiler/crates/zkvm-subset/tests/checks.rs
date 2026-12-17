use zkvm_subset::{validate_source, RuleId};

fn rules(src: &str) -> Vec<RuleId> {
    validate_source("case.js", src).expect("syntax").into_iter().map(|d| d.rule).collect()
}
fn assert_rule(src: &str, want: RuleId) {
    let rs = rules(src);
    assert!(rs.contains(&want), "expected {want} in {rs:?} for source: {src}");
}

#[test]
fn clean_corpus_has_no_diagnostics() {
    let src = r#"
// shape: { id: number }
function add(a, b) { return a + b; }
const xs = [1, 2, 3];
for (const x of xs) { if (x > 1) { continue; } }
const out = { id: add(1, 2), extra: `v${1 + 2}` };
out.id = out.id + 1;
const s = JSON.stringify(out);
const n = Number(s.length);
"#;
    let ds = validate_source("clean.js", src).expect("syntax");
    assert!(ds.is_empty(), "unexpected diagnostics: {:?}", ds.iter().map(|d| d.to_human()).collect::<Vec<_>>());
}

#[test]
fn every_rule_has_a_positive_case() {
    assert_rule("const r = Math.random();", RuleId::B1);
    assert_rule("eval('1');", RuleId::B2);
    assert_rule("async function f() { await g(); }", RuleId::B3);
    assert_rule("const k = 'a'; const o = { [k]: 1 };", RuleId::B4);
    assert_rule("const re = /a/;", RuleId::B5);
    assert_rule("console.log(1);", RuleId::B6);
    assert_rule("String.prototype.foo = 1;", RuleId::B7);
    assert_rule("const o = { get x() { return 1; } };", RuleId::B8);
    assert_rule("const s = Symbol('x');", RuleId::B9);
    assert_rule("const f = function () { return this; };", RuleId::B10);
    assert_rule("outer: for (;;) { break outer; }", RuleId::B11);
    assert_rule("for (const k in o) { }", RuleId::B12);
    assert_rule("const x = (1, 2);", RuleId::B13);
    assert_rule("const x = a instanceof b;", RuleId::B14);
    assert_rule("const x = obj.__proto__;", RuleId::B15);
    assert_rule("([1, 2])[5] = 3;", RuleId::B16);
    assert_rule("const x = 2 ** 3;", RuleId::B17);
    assert_rule("class A {}", RuleId::B18);
    assert_rule("__call(name);", RuleId::B19);
}

#[test]
fn diagnostics_carry_locations_and_rule_ids() {
    let ds = validate_source("loc.js", "const x = 1;\nconst y = Math.random();\n").unwrap();
    assert_eq!(ds.len(), 1);
    assert_eq!(ds[0].rule.as_str(), "JS-B1");
    assert_eq!(ds[0].location.file, "loc.js");
    assert_eq!(ds[0].location.line, 2);
    assert!(ds[0].to_human().contains("JS-B1"));
}

#[test]
fn several_rules_detected_and_deterministically_sorted() {
    let ds = validate_source("multi.js", "console.log(1);\nconst x = eval('2');\n").unwrap();
    let got: Vec<&str> = ds.iter().map(|d| d.rule.as_str()).collect();
    assert_eq!(got, vec!["JS-B6", "JS-B2"]); // line order: B6 line1, B2 line2
}
