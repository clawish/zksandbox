use zkvm_subset::{parse_file, parse_str};

fn temp_script(name: &str, src: &str) -> std::path::PathBuf {
    let p = std::env::temp_dir().join(format!("zkvm-subset-test-{}-{name}.js", std::process::id()));
    std::fs::write(&p, src).unwrap();
    p
}

#[test]
fn parses_clean_script_with_locations_and_comments() {
    let src = "// shape: { id: number }\nfunction f(x) { return x + 1; }\nf(2);\n";
    let p = temp_script("clean", src);
    let ps = parse_file(&p).expect("parse");
    let _ = std::fs::remove_file(&p);
    assert_eq!(ps.ast["type"], "Program");
    let body = ps.ast["body"].as_array().unwrap();
    assert_eq!(body.len(), 2);
    let fn_node = &body[0];
    assert_eq!(fn_node["type"], "FunctionDeclaration");
    assert_eq!(fn_node["id"]["name"], "f");
    // locations are present and 1-based lines
    assert_eq!(fn_node["loc"]["start"]["line"], 2);
    assert!(fn_node["loc"]["start"]["column"].is_number());
    assert!(fn_node["loc"]["end"]["line"].is_number());
    assert_eq!(ps.comments.len(), 1);
    assert_eq!(ps.comments[0].line, 1);
    assert!(ps.comments[0].value.contains("shape:"));
}

#[test]
fn syntax_error_reports_location() {
    let err = parse_str("bad.js", "function ( {").expect_err("must fail");
    assert!(err.message.len() > 0);
    assert!(err.location.line >= 1);
    assert_eq!(err.location.file, "bad.js");
}

#[test]
fn parses_strings_templates_and_arrow_functions() {
    let src = "const s = `a${1 + 2}b`; const g = (x) => x * 2;";
    let ps = parse_str("features.js", src).expect("parse");
    let body = ps.ast["body"].as_array().unwrap();
    assert_eq!(body.len(), 2);
    assert_eq!(body[0]["declarations"][0]["init"]["type"], "TemplateLiteral");
    assert_eq!(body[1]["declarations"][0]["init"]["type"], "ArrowFunctionExpression");
}

#[test]
fn ast_is_deterministic_for_same_source() {
    let src = "let x = 1; function a() { return x; }";
    let a = parse_str("d.js", src).unwrap();
    let b = parse_str("d.js", src).unwrap();
    assert_eq!(a.ast, b.ast);
    assert_eq!(a.comments, b.comments);
}
