//! F-01.3: AST rule checks for JS-B1…B3, B5…B19 (B4 shape rules live in F-01.4;
//! B4 structural bans and the B18 whitelist catch-all are handled here too).

use serde_json::Value;

use crate::diagnostic::{RuleId, SourceLocation};
use crate::parse::ParsedScript;
use crate::rules::{sort_diagnostics, Diagnostic};

struct Ctx<'a> {
    file: &'a str,
    ds: Vec<Diagnostic>,
    map_set: bool,
    number_formats: bool,
    libm: bool,
    bigint: bool,
}

impl<'a> Ctx<'a> {
    fn loc(&self, node: &Value) -> SourceLocation {
        let start = node.get("loc").and_then(|l| l.get("start"));
        let line = start
            .and_then(|s| s.get("line"))
            .and_then(Value::as_u64)
            .unwrap_or(1) as usize;
        let column = start
            .and_then(|s| s.get("column"))
            .and_then(Value::as_u64)
            .unwrap_or(0) as usize;
        SourceLocation::new(self.file, line, column)
    }
    fn diag(&mut self, rule: RuleId, node: &Value, msg: impl Into<String>) {
        let loc = self.loc(node);
        self.ds.push(Diagnostic::new(rule, loc, msg));
    }
}

fn ident_name(n: &Value) -> Option<&str> {
    if n.get("type").and_then(Value::as_str) == Some("Identifier") {
        n.get("name").and_then(Value::as_str)
    } else {
        None
    }
}

fn prop_name(n: &Value) -> Option<String> {
    // non-computed member property name
    if n.get("computed").and_then(Value::as_bool) == Some(false) {
        let p = n.get("property")?;
        match p.get("type").and_then(Value::as_str) {
            Some("Identifier") => p.get("name").and_then(Value::as_str).map(str::to_string),
            Some("Literal") => p.get("value").and_then(Value::as_str).map(str::to_string),
            _ => None,
        }
    } else {
        None
    }
}

fn key_name(n: &Value) -> Option<String> {
    let key = n.get("key")?;
    match key.get("type").and_then(Value::as_str) {
        Some("Identifier") => key.get("name").and_then(Value::as_str).map(str::to_string),
        Some("Literal") => key.get("value").and_then(Value::as_str).map(str::to_string),
        _ => None,
    }
}

fn is_noncomputed_property_key(parent: Option<&Value>, field: &str) -> bool {
    let Some(p) = parent else { return false };
    let pt = p.get("type").and_then(Value::as_str).unwrap_or("");
    let computed = p.get("computed").and_then(Value::as_bool).unwrap_or(false);
    match (pt, field) {
        ("MemberExpression", "property") => !computed,
        ("Property", "key") => !computed,
        ("MethodDefinition", "key") => !computed,
        ("PropertyDefinition", "key") => !computed,
        _ => false,
    }
}

fn walk(v: &Value, parent: Option<&Value>, field: &str, ctx: &mut Ctx<'_>) {
    let Some(nt) = v.get("type").and_then(Value::as_str) else {
        // recurse into plain arrays/objects (e.g. Program body)
        match v {
            Value::Array(items) => {
                for it in items {
                    walk(it, parent, "", ctx);
                }
            }
            Value::Object(map) => {
                for (k, val) in map {
                    if k == "loc" || k == "start" || k == "end" || k == "range" {
                        continue;
                    }
                    walk(val, Some(v), k, ctx);
                }
            }
            _ => {}
        }
        return;
    };

    match nt {
        "Identifier" => {
            let name = v.get("name").and_then(Value::as_str).unwrap_or("");
            let skip = is_noncomputed_property_key(parent, field);
            if !skip {
                match name {
                    // B1 clock/entropy globals
                    "Date" => ctx.diag(RuleId::B1, v, "`Date` is banned (determinism: no wall-clock)"),
                    // B6 ambient/host globals
                    "globalThis" | "window" | "self" | "global" | "process" | "require"
                    | "console" | "fetch" | "XMLHttpRequest" | "localStorage" => {
                        ctx.diag(RuleId::B6, v, format!("ambient global `{name}` is banned"));
                    }
                    // B9 v1 scope cut (Annex D extensions remove only their surface)
                    "Map" | "Set" if ctx.map_set => {}
                    "BigInt" if ctx.bigint => {}
                    "Symbol" | "BigInt" | "WeakMap" | "WeakSet" | "Map" | "Set"
                    | "WeakRef" | "FinalizationRegistry" | "ArrayBuffer" | "DataView" => {
                        ctx.diag(RuleId::B9, v, format!("`{name}` is not in v1"));
                    }
                    // B10
                    "arguments" => ctx.diag(RuleId::B10, v, "`arguments` is banned"),
                    _ => {}
                }
            }
            // Typed arrays (B9)
            if name.ends_with("Array") && name != "Array" && name != "ArrayBuffer" {
                ctx.diag(RuleId::B9, v, format!("`{name}` typed arrays are not in v1"));
            }
        }
        "ThisExpression" => ctx.diag(RuleId::B10, v, "`this` is banned"),
        "Super" => ctx.diag(RuleId::B10, v, "`super` is banned"),
        "MetaProperty" => {
            if v.pointer("/meta/name").and_then(Value::as_str) == Some("new") {
                ctx.diag(RuleId::B10, v, "`new.target` is banned");
            }
        }
        "MemberExpression" => {
            if let Some(obj) = v.get("object") {
                if let Some(on) = ident_name(obj) {
                    // B1/B17: intrinsic method namespaces
                    if let Some(prop) = prop_name(v) {
                        if on == "Math" && prop == "random" {
                            ctx.diag(RuleId::B1, v, "`Math.random` is banned");
                        }
                        let libm_released = ctx.libm && matches!(prop.as_str(), "cbrt" | "hypot");
                        if on == "Math" && !libm_released
                            && matches!(
                                prop.as_str(),
                                "sin" | "cos" | "tan" | "asin" | "acos" | "atan" | "atan2"
                                    | "sinh" | "cosh" | "tanh" | "asinh" | "acosh" | "atanh"
                                    | "exp" | "expm1" | "log" | "log1p" | "log2" | "log10"
                                    | "pow" | "cbrt" | "hypot"
                            )
                        {
                            ctx.diag(RuleId::B17, v, format!("`Math.{prop}` is implementation-approximated"));
                        }
                        if on == "performance" && prop == "now" {
                            ctx.diag(RuleId::B1, v, "`performance.now` is banned");
                        }
                        if on == "crypto" && prop == "getRandomValues" {
                            ctx.diag(RuleId::B1, v, "`crypto.getRandomValues` is banned");
                        }
                        // B15 prototype-escape property reads
                        if prop == "__proto__" || prop == "constructor" || prop == "prototype" {
                            ctx.diag(RuleId::B15, v, format!("property `{prop}` is banned (prototype escape)"));
                        }
                        // B7 built-in prototype mutation
                        if prop == "prototype" {
                            if let Some(anc) = parent {
                                if anc.get("type").and_then(Value::as_str) == Some("AssignmentExpression") {
                                    ctx.diag(RuleId::B7, v, "mutation of a built-in prototype");
                                }
                            }
                        }
                    }
                }
            }
            // B15 also computed access with literal `obj["__proto__"]`
            if v.get("computed").and_then(Value::as_bool) == Some(true) {
                if let Some(p) = v.get("property") {
                    if p.get("type").and_then(Value::as_str) == Some("Literal") {
                        if let Some(s) = p.get("value").and_then(Value::as_str) {
                            if matches!(s, "__proto__" | "constructor" | "prototype") {
                                ctx.diag(RuleId::B15, v, format!("property `{s}` is banned (prototype escape)"));
                            }
                        }
                    }
                }
            }
        }
        "CallExpression" => {
            if let Some(callee) = v.get("callee") {
                if let Some(cn) = ident_name(callee) {
                    // B1/B2/B3/B17 callees
                    if cn == "setTimeout" || cn == "setInterval" || cn == "setImmediate" || cn == "queueMicrotask" {
                        ctx.diag(RuleId::B3, v, format!("`{cn}` is banned (timers/microtasks)"));
                    }
                    if matches!(cn, "eval") {
                        ctx.diag(RuleId::B2, v, "`eval` is banned");
                    }
                    if matches!(cn, "String" | "Array" | "Object" | "Number" | "Boolean" | "Function" | "RegExp") {
                        // Function(...) dynamic codegen; RegExp(...) B5; others allowed
                        if cn == "Function" {
                            ctx.diag(RuleId::B2, v, "`Function(...)` is banned (dynamic codegen)");
                        }
                        if cn == "RegExp" {
                            ctx.diag(RuleId::B5, v, "`RegExp` is banned");
                        }
                    }
                    if cn == "__call" {
                        let args = v.get("arguments").and_then(Value::as_array);
                        match args.and_then(|a| a.first()) {
                            Some(first) if first.get("type").and_then(Value::as_str) == Some("Literal")
                                && first.get("value").and_then(Value::as_str).is_some() => {
                                // slot name checked against table in later integration; here accept literal shape
                            }
                            _ => ctx.diag(RuleId::B19, v, "`__call` requires a literal slot name"),
                        }
                    }
                }
                // B10 thisArg arguments to array methods
                if let Some(p) = prop_name_from_call(callee) {
                    if !ctx.number_formats {
                        if matches!(p.as_str(), "toFixed" | "toPrecision" | "toExponential") {
                            ctx.diag(RuleId::B17, v, format!("`Number.prototype.{p}` is banned in v1 (JS-B17)"));
                        }
                        if p == "toString" {
                            let args = v.get("arguments").and_then(Value::as_array);
                            let ok_radix = match args {
                                None => true,
                                Some(a) if a.is_empty() => true,
                                Some(a) if a.len() == 1 => a[0].get("type").and_then(Value::as_str) == Some("Literal")
                                    && a[0].get("value").and_then(Value::as_f64) == Some(10.0),
                                _ => false,
                            };
                            if !ok_radix {
                                ctx.diag(RuleId::B17, v, "`Number.prototype.toString` radix other than 10 is banned in v1 (JS-B17)");
                            }
                        }
                    }
                    if p == "toLocaleString" {
                        ctx.diag(RuleId::B17, v, "`Number.prototype.toLocaleString` is banned (JS-B17)");
                    }
                    let nargs = v.get("arguments").and_then(Value::as_array).map_or(0, Vec::len);
                    let has_this = match p.as_str() {
                        "map" | "filter" | "forEach" | "some" | "every" | "find" | "findIndex" => nargs > 1,
                        "reduce" | "reduceRight" => nargs > 2,
                        _ => false,
                    };
                    if has_this {
                        ctx.diag(RuleId::B10, v, "`thisArg` argument is banned");
                    }
                }
            }
        }
        "NewExpression" => {
            if let Some(cn) = ident_name(v.get("callee").unwrap_or(&Value::Null)) {
                if cn == "Function" {
                    ctx.diag(RuleId::B2, v, "`new Function` is banned (dynamic codegen)");
                }
                if cn == "Date" {
                    ctx.diag(RuleId::B1, v, "`new Date(...)` is banned");
                }
                if cn == "RegExp" {
                    ctx.diag(RuleId::B5, v, "`RegExp` is banned");
                }
                if cn == "Promise" {
                    ctx.diag(RuleId::B3, v, "`Promise` is banned");
                }
            }
        }
        "ImportExpression" => ctx.diag(RuleId::B2, v, "dynamic `import` is banned"),
        "FunctionDeclaration" | "FunctionExpression" | "ArrowFunctionExpression" => {
            if v.get("async").and_then(Value::as_bool) == Some(true) {
                ctx.diag(RuleId::B3, v, "async functions are banned");
            }
            if v.get("generator").and_then(Value::as_bool) == Some(true) {
                ctx.diag(RuleId::B3, v, "generators are banned");
            }
        }
        "AwaitExpression" => ctx.diag(RuleId::B3, v, "`await` is banned"),
        "YieldExpression" => ctx.diag(RuleId::B3, v, "`yield` is banned"),
        "ForInStatement" => ctx.diag(RuleId::B12, v, "`for..in` is banned"),
        "SequenceExpression" => ctx.diag(RuleId::B13, v, "the comma operator is banned"),
        "LabeledStatement" => {
            // only labeled break/continue are banned (B11); label statements that
            // contain them are caught at the Break/Continue node below.
        }
        "BreakStatement" | "ContinueStatement" => {
            if v.get("label").map_or(false, |l| !l.is_null()) {
                ctx.diag(RuleId::B11, v, "labeled break/continue is banned");
            }
        }
        "BinaryExpression" => {
            let op = v.get("operator").and_then(Value::as_str).unwrap_or("");
            if op == "instanceof" {
                ctx.diag(RuleId::B14, v, "`instanceof` is banned");
            }
            if op == "**" {
                ctx.diag(RuleId::B17, v, "`**` is banned (implementation-approximated)");
            }
        }
        "AssignmentExpression" => {
            let op = v.get("operator").and_then(Value::as_str).unwrap_or("");
            if op == "**=" {
                ctx.diag(RuleId::B17, v, "`**=` is banned");
            }
            if op == "=" {
                // B7 mutation of a built-in prototype: X.prototype.k = ...
                if let Some(left) = v.get("left") {
                    if left.get("type").and_then(Value::as_str) == Some("MemberExpression") {
                        if let Some(obj) = left.get("object") {
                            if obj.get("type").and_then(Value::as_str) == Some("MemberExpression") {
                                if prop_name(obj).as_deref() == Some("prototype") {
                                    let base = obj.get("object").and_then(ident_name).unwrap_or("");
                                    if matches!(base, "String" | "Array" | "Object" | "Number" | "Boolean" | "Function" | "Error" | "Math" | "JSON") {
                                        ctx.diag(RuleId::B7, v, format!("mutation of `{base}.prototype` is banned"));
                                    }
                                }
                            }
                        }
                    }
                }
                // B16 direct constant out-of-range write on an array literal
                if let Some(left) = v.get("left") {
                    if left.get("type").and_then(Value::as_str) == Some("MemberExpression")
                        && left.get("computed").and_then(Value::as_bool) == Some(true)
                    {
                        if let Some(obj) = left.get("object") {
                            if obj.get("type").and_then(Value::as_str) == Some("ArrayExpression") {
                                let len = obj.get("elements").and_then(Value::as_array).map_or(0, Vec::len) as i64;
                                if let Some(idx) = left.get("property").and_then(|p| p.get("value")).and_then(Value::as_i64) {
                                    if idx < 0 || idx >= len {
                                        ctx.diag(RuleId::B16, v, "array write beyond the literal's length");
                                    }
                                }
                            }
                        }
                    }
                }
                // B4 assignment to `.length`
                if let Some(left) = v.get("left") {
                    if let Some(prop) = member_prop_any(left) {
                        if prop == "length" {
                            ctx.diag(RuleId::B4, v, "assignment to `length` is banned");
                        }
                    }
                }
            }
        }
        "DeleteExpression" | "UnaryExpression" => {
            if v.get("operator").and_then(Value::as_str) == Some("delete") {
                ctx.diag(RuleId::B4, v, "`delete` is banned");
            }
            if v.get("operator").and_then(Value::as_str) == Some("void") {
                // void is allowed by §2.3
            }
        }
        "ObjectExpression" => {
            if let Some(props) = v.get("properties").and_then(Value::as_array) {
                for prop in props {
                    let kind = prop.get("kind").and_then(Value::as_str).unwrap_or("init");
                    if kind == "get" || kind == "set" {
                        ctx.diag(RuleId::B8, prop, "get/set accessors are banned");
                    }
                    let ptype = prop.get("type").and_then(Value::as_str).unwrap_or("");
                    if ptype == "SpreadElement" {
                        ctx.diag(RuleId::B4, prop, "object spread is banned");
                        continue;
                    }
                    if prop.get("computed").and_then(Value::as_bool) == Some(true) {
                        ctx.diag(RuleId::B4, prop, "computed object keys are banned");
                    }
                    if let Some(k) = key_name(prop) {
                        if matches!(k.as_str(), "toJSON" | "valueOf" | "toString") {
                            ctx.diag(RuleId::B8, prop, format!("property key `{k}` is banned (coercion hook)"));
                        }
                        if k == "__proto__" {
                            ctx.diag(RuleId::B4, prop, "`__proto__` key is banned");
                        }
                    }
                }
            }
        }
        "Property" => {
            // Property nodes are visited via ObjectExpression children; handled above.
        }
        "Literal" => {
            if v.get("regex").map_or(false, |r| !r.is_null()) {
                ctx.diag(RuleId::B5, v, "RegExp literals are banned");
            }
            if !ctx.bigint && v.get("bigint").map_or(false, |b| !b.is_null()) {
                ctx.diag(RuleId::B9, v, "BigInt literals are banned");
            }
        }
        "VariableDeclaration" => {
            if v.get("kind").and_then(Value::as_str) == Some("var") {
                ctx.diag(RuleId::B18, v, "`var` is not in the whitelist (use const/let)");
            }
        }
        "ClassDeclaration" | "ClassExpression" => {
            ctx.diag(RuleId::B18, v, "`class` is not in the whitelist");
        }
        "WithStatement" => ctx.diag(RuleId::B18, v, "`with` is not in the whitelist"),
        "DebuggerStatement" => ctx.diag(RuleId::B18, v, "`debugger` is not in the whitelist"),
        "TaggedTemplateExpression" => {
            ctx.diag(RuleId::B18, v, "tagged templates are not in the whitelist");
        }
        "ImportDeclaration" | "ExportNamedDeclaration" | "ExportDefaultDeclaration"
        | "ExportAllDeclaration" => ctx.diag(RuleId::B18, v, "ES module import/export is not in the whitelist"),
        "ThrowStatement" => {
            let ok = v
                .get("argument")
                .and_then(|a| {
                    (a.get("type").and_then(Value::as_str) == Some("NewExpression"))
                        .then(|| a.get("callee"))
                        .flatten()
                })
                .and_then(ident_name)
                == Some("Error");
            if !ok {
                ctx.diag(RuleId::B18, v, "`throw` operand must be `new Error(...)`");
            }
        }
        _ => {}
    }

    // Recurse into children, skipping metadata fields.
    match v {
        Value::Object(map) => {
            for (k, val) in map {
                if matches!(k.as_str(), "loc" | "start" | "end" | "range" | "regex" | "bigint") {
                    continue;
                }
                if val.is_array() || val.is_object() {
                    walk(val, Some(v), k, ctx);
                }
            }
        }
        Value::Array(items) => {
            for it in items {
                walk(it, parent, "", ctx);
            }
        }
        _ => {}
    }
}

fn prop_name_from_call(callee: &Value) -> Option<String> {
    if callee.get("type").and_then(Value::as_str) == Some("MemberExpression") {
        prop_name(callee)
    } else {
        None
    }
}

fn member_prop_any(n: &Value) -> Option<String> {
    if n.get("type").and_then(Value::as_str) == Some("MemberExpression") {
        let p = n.get("property")?;
        match p.get("type").and_then(Value::as_str) {
            Some("Identifier") => p.get("name").and_then(Value::as_str).map(str::to_string),
            Some("Literal") => p.get("value").and_then(Value::as_str).map(str::to_string),
            _ => None,
        }
    } else {
        None
    }
}

/// Run all non-shape-specific rule checks over a parsed script (v1 profile).
pub fn validate_ast(ps: &ParsedScript) -> Vec<Diagnostic> {
    validate_ast_with_extensions(ps, &[])
}

/// Rule checks under an explicit Annex D extension profile (e.g. `["map-set"]`).
pub fn validate_ast_with_extensions(ps: &ParsedScript, extensions: &[&str]) -> Vec<Diagnostic> {
    let map_set = extensions.contains(&"map-set");
    let number_formats = extensions.contains(&"number-formats");
    let libm = extensions.contains(&"libm");
    let bigint = extensions.contains(&"bigint");
    let mut ctx = Ctx { file: &ps.file, ds: Vec::new(), map_set, number_formats, libm, bigint };
    walk(&ps.ast, None, "", &mut ctx);
    sort_diagnostics(&mut ctx.ds);
    ctx.ds
}

/// Convenience: parse + validate, returning either syntax error or diagnostics.
pub fn validate_source(name: &str, source: &str) -> Result<Vec<Diagnostic>, crate::SyntaxDiagnostic> {
    validate_source_with_extensions(name, source, &[])
}

/// Parse + validate under an explicit Annex D extension profile.
pub fn validate_source_with_extensions(
    name: &str,
    source: &str,
    extensions: &[&str],
) -> Result<Vec<Diagnostic>, crate::SyntaxDiagnostic> {
    let ps = crate::parse::parse_str(name, source)?;
    Ok(validate_ast_with_extensions(&ps, extensions))
}

/// Full validator: rule checks plus the static shape checker, deduplicated
/// and deterministically sorted (v1 profile).
pub fn validate_script(ps: &ParsedScript) -> Vec<Diagnostic> {
    validate_script_with_extensions(ps, &[])
}

/// Full validator under an explicit Annex D extension profile.
pub fn validate_script_with_extensions(ps: &ParsedScript, extensions: &[&str]) -> Vec<Diagnostic> {
    let mut ds = validate_ast_with_extensions(ps, extensions);
    ds.extend(crate::shape::check_shapes(ps));
    sort_diagnostics(&mut ds);
    ds.dedup_by(|a, b| {
        a.rule == b.rule && a.location == b.location && a.message == b.message
    });
    ds
}

/// Parse + full validation for a source string (v1 profile).
pub fn validate_full_source(
    name: &str,
    source: &str,
) -> Result<Vec<Diagnostic>, crate::SyntaxDiagnostic> {
    validate_full_source_with_extensions(name, source, &[])
}

/// Parse + full validation under an explicit Annex D extension profile.
pub fn validate_full_source_with_extensions(
    name: &str,
    source: &str,
    extensions: &[&str],
) -> Result<Vec<Diagnostic>, crate::SyntaxDiagnostic> {
    let ps = crate::parse::parse_str(name, source)?;
    Ok(validate_script_with_extensions(&ps, extensions))
}
