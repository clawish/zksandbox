//! F-01.4: static shape checker — `// shape:` annotations, object-literal
//! shapes, property key checks, JSON.parse declared-shape rule, Object.assign.

use std::collections::BTreeMap;

use serde_json::Value;

use crate::diagnostic::{RuleId, SourceLocation};
use crate::parse::{Comment, ParsedScript};
use crate::rules::{sort_diagnostics, Diagnostic};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShapeType {
    Number,
    String,
    Boolean,
    Null,
    Unknown,
    Array(Box<ShapeType>),
    Record(RecordShape),
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RecordShape {
    /// field name -> (type, optional)
    pub fields: BTreeMap<String, (ShapeType, bool)>,
}

impl ShapeType {
    fn is_record(&self) -> bool {
        matches!(self, ShapeType::Record(_))
    }
}

/// One parsed `// shape: <type>` annotation at a source line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Annotation {
    pub line: usize,
    pub shape: ShapeType,
}

// ---------------------------------------------------------------------------
// Annotation parser (closed grammar from js.md §2.10)
// ---------------------------------------------------------------------------

struct P<'a> {
    s: &'a [u8],
    i: usize,
}

impl<'a> P<'a> {
    fn new(s: &'a str) -> Self {
        P { s: s.as_bytes(), i: 0 }
    }
    fn ws(&mut self) {
        while self.i < self.s.len() && (self.s[self.i] as char).is_whitespace() {
            self.i += 1;
        }
    }
    fn peek(&mut self) -> Option<u8> {
        self.ws();
        self.s.get(self.i).copied()
    }
    fn eat(&mut self, c: u8) -> bool {
        self.ws();
        if self.s.get(self.i) == Some(&c) {
            self.i += 1;
            true
        } else {
            false
        }
    }
    fn ident(&mut self) -> Result<String, String> {
        self.ws();
        let start = self.i;
        while self.i < self.s.len() {
            let c = self.s[self.i] as char;
            if c.is_ascii_alphanumeric() || c == '_' || c == '$' || c == '-' {
                self.i += 1;
            } else {
                break;
            }
        }
        if self.i == start {
            return Err("expected identifier".to_string());
        }
        Ok(String::from_utf8_lossy(&self.s[start..self.i]).to_string())
    }
    fn parse_type(&mut self) -> Result<ShapeType, String> {
        self.ws();
        if self.peek() == Some(b'{') {
            return self.parse_record_fields();
        }
        let id = self.ident()?;
        match id.as_str() {
            "number" => Ok(ShapeType::Number),
            "string" => Ok(ShapeType::String),
            "boolean" => Ok(ShapeType::Boolean),
            "null" => Ok(ShapeType::Null),
            "array-of" => {
                if !self.eat(b'<') {
                    return Err("expected `<` after array-of".to_string());
                }
                let inner = self.parse_type()?;
                if !self.eat(b'>') {
                    return Err("expected `>`".to_string());
                }
                Ok(ShapeType::Array(Box::new(inner)))
            }
            "record" => {
                if !self.eat(b'{') {
                    return Err("expected `{` after record".to_string());
                }
                self.parse_record_body()
            }
            other => Err(format!("unknown shape type `{other}`")),
        }
    }
    fn parse_record_fields(&mut self) -> Result<ShapeType, String> {
        // caller's peek was `{`; consume it
        if !self.eat(b'{') {
            return Err("expected `{`".to_string());
        }
        self.parse_record_body()
    }
    fn parse_record_body(&mut self) -> Result<ShapeType, String> {
        let mut fields = BTreeMap::new();
        loop {
            if self.eat(b'}') {
                break;
            }
            let key = if self.peek() == Some(b'"') || self.peek() == Some(b'\'') {
                let q = self.s[self.i];
                self.i += 1;
                let start = self.i;
                while self.i < self.s.len() && self.s[self.i] != q {
                    self.i += 1;
                }
                let k = String::from_utf8_lossy(&self.s[start..self.i]).to_string();
                if self.i >= self.s.len() {
                    return Err("unterminated quoted key".to_string());
                }
                self.i += 1;
                k
            } else {
                self.ident()?
            };
            let optional = self.eat(b'?');
            if !self.eat(b':') {
                return Err(format!("expected `:` after field `{key}`"));
            }
            let ty = self.parse_type()?;
            fields.insert(key, (ty, optional));
            if self.eat(b',') {
                continue;
            }
            if self.eat(b'}') {
                break;
            }
            return Err("expected `,` or `}` in record".to_string());
        }
        Ok(ShapeType::Record(RecordShape { fields }))
    }
}

/// Parse the text after `shape:` into a shape type.
pub fn parse_shape_text(text: &str) -> Result<ShapeType, String> {
    let mut p = P::new(text);
    let ty = p.parse_type()?;
    p.ws();
    if p.i != p.s.len() {
        return Err(format!("trailing characters in shape annotation: `{}`", &text[p.i..]));
    }
    Ok(ty)
}

/// Collect all `// shape:` annotations from script comments.
pub fn annotations_from_comments(comments: &[Comment]) -> Vec<Annotation> {
    let mut out = Vec::new();
    for c in comments {
        let v = c.value.trim();
        if let Some(rest) = v.strip_prefix("shape:") {
            if let Ok(shape) = parse_shape_text(rest.trim()) {
                out.push(Annotation { line: c.line, shape });
            }
        }
    }
    out.sort_by_key(|a| a.line);
    out
}

// ---------------------------------------------------------------------------
// Shape checking walker
// ---------------------------------------------------------------------------

struct Checker<'a> {
    file: &'a str,
    annotations: Vec<Annotation>,
    env: BTreeMap<String, ShapeType>,
    json_ok: std::collections::BTreeSet<usize>,
    ds: Vec<Diagnostic>,
}

impl<'a> Checker<'a> {
    fn active_before(&self, node: &Value) -> Option<ShapeType> {
        let line = node
            .pointer("/loc/start/line")
            .and_then(Value::as_u64)
            .unwrap_or(0) as usize;
        self.annotations
            .iter()
            .rev()
            .find(|a| a.line < line)
            .map(|a| a.shape.clone())
    }
    fn loc(&self, node: &Value) -> SourceLocation {
        let line = node
            .pointer("/loc/start/line")
            .and_then(Value::as_u64)
            .unwrap_or(1) as usize;
        let col = node
            .pointer("/loc/start/column")
            .and_then(Value::as_u64)
            .unwrap_or(0) as usize;
        SourceLocation::new(self.file, line, col)
    }
    fn diag(&mut self, rule: RuleId, node: &Value, msg: impl Into<String>) {
        let loc = self.loc(node);
        self.ds.push(Diagnostic::new(rule, loc, msg));
    }

    fn check_program(&mut self, ast: &Value) -> Vec<Diagnostic> {
        if let Some(body) = ast.get("body").and_then(Value::as_array) {
            for st in body {
                self.check_stmt(st);
            }
        }
        sort_diagnostics(&mut self.ds);
        self.ds.clone()
    }

    fn check_stmts(&mut self, stmts: &[Value]) {
        for s in stmts {
            self.check_stmt(s);
        }
    }

    fn check_stmt(&mut self, st: &Value) {
        let nt = st.get("type").and_then(Value::as_str).unwrap_or("");
        match nt {
            "VariableDeclaration" => {
                if let Some(decls) = st.get("declarations").and_then(Value::as_array) {
                    for d in decls {
                        let init_ty = d
                            .get("init")
                            .filter(|v| !v.is_null())
                            .and_then(|v| self.check_expr(v));
                        if let Some(id) = d.get("id").and_then(|i| i.get("name")).and_then(Value::as_str) {
                            if let Some(ty) = init_ty {
                                self.env.insert(id.to_string(), ty);
                            }
                        }
                    }
                }
            }
            "FunctionDeclaration" => {
                // Params have unknown type; function-local annotations still apply by line.
                if let Some(body) = st.pointer("/body/body").and_then(Value::as_array) {
                    self.check_stmts(body);
                }
            }
            "BlockStatement" => {
                if let Some(body) = st.get("body").and_then(Value::as_array) {
                    self.check_stmts(body);
                }
            }
            "ExpressionStatement" => {
                if let Some(e) = st.get("expression") {
                    self.check_expr(e);
                }
            }
            "ReturnStatement" | "ThrowStatement" => {
                if let Some(a) = st.get("argument") {
                    if !a.is_null() {
                        self.check_expr(a);
                    }
                }
            }
            "IfStatement" => {
                if let Some(t) = st.get("test") { self.check_expr(t); }
                if let Some(c) = st.get("consequent") { self.check_stmt(c); }
                if let Some(a) = st.get("alternate") {
                    if !a.is_null() { self.check_stmt(a); }
                }
            }
            "ForStatement" => {
                if let Some(i) = st.get("init") { if !i.is_null() { self.check_stmt(i); } }
                if let Some(t) = st.get("test") { if !t.is_null() { self.check_expr(t); } }
                if let Some(u) = st.get("update") { if !u.is_null() { self.check_expr(u); } }
                if let Some(b) = st.get("body") { self.check_stmt(b); }
            }
            "ForOfStatement" => {
                if let Some(r) = st.get("right") { self.check_expr(r); }
                if let Some(b) = st.get("body") { self.check_stmt(b); }
            }
            "WhileStatement" | "DoWhileStatement" => {
                if let Some(t) = st.get("test") { self.check_expr(t); }
                if let Some(b) = st.get("body") { self.check_stmt(b); }
            }
            "SwitchStatement" => {
                if let Some(d) = st.get("discriminant") { self.check_expr(d); }
                if let Some(cs) = st.get("cases").and_then(Value::as_array) {
                    for c in cs {
                        if let Some(t) = c.get("test") { if !t.is_null() { self.check_expr(t); } }
                        if let Some(cs2) = c.get("consequent").and_then(Value::as_array) {
                            self.check_stmts(cs2);
                        }
                    }
                }
            }
            "TryStatement" => {
                if let Some(b) = st.pointer("/block/body").and_then(Value::as_array) {
                    self.check_stmts(b);
                }
                if let Some(b) = st.pointer("/handler/body/body").and_then(Value::as_array) {
                    self.check_stmts(b);
                }
                if let Some(b) = st.pointer("/finalizer/body").and_then(Value::as_array) {
                    self.check_stmts(b);
                }
            }
            "LabeledStatement" => {
                if let Some(b) = st.get("body") { self.check_stmt(b); }
            }
            _ => {}
        }
    }

    fn key_of_prop(prop: &Value) -> Option<String> {
        let key = prop.get("key")?;
        match key.get("type").and_then(Value::as_str) {
            Some("Identifier") => key.get("name").and_then(Value::as_str).map(str::to_string),
            Some("Literal") => key.get("value").and_then(Value::as_str).map(str::to_string),
            _ => None,
        }
    }

    fn member_key(&self, n: &Value) -> Option<String> {
        if n.get("computed").and_then(Value::as_bool) == Some(true) {
            let p = n.get("property")?;
            if p.get("type").and_then(Value::as_str) == Some("Literal") {
                return p.get("value").and_then(Value::as_str).map(str::to_string);
            }
            return None;
        }
        let p = n.get("property")?;
        match p.get("type").and_then(Value::as_str) {
            Some("Identifier") => p.get("name").and_then(Value::as_str).map(str::to_string),
            Some("Literal") => p.get("value").and_then(Value::as_str).map(str::to_string),
            _ => None,
        }
    }

    fn check_member_on(&mut self, node: &Value, obj_ty: Option<ShapeType>) -> Option<ShapeType> {
        let key = self.member_key(node)?;
        if let Some(ShapeType::Record(rec)) = obj_ty {
            if let Some((ty, _)) = rec.fields.get(&key) {
                return Some(ty.clone());
            } else {
                self.diag(
                    RuleId::B4,
                    node,
                    format!("property `{key}` is not in the declared/inferred shape"),
                );
            }
        }
        None
    }

    /// Check an expression; returns inferred static shape type when evident.
    fn check_expr(&mut self, node: &Value) -> Option<ShapeType> {
        let nt = node.get("type").and_then(Value::as_str).unwrap_or("");
        if nt == "Identifier" {
            return self
                .env
                .get(node.get("name").and_then(Value::as_str).unwrap_or(""))
                .cloned();
        }
        if nt == "ObjectExpression" {
            let mut fields = BTreeMap::new();
            if let Some(props) = node.get("properties").and_then(Value::as_array) {
                for p in props {
                    let ptype = p.get("type").and_then(Value::as_str).unwrap_or("");
                    if ptype == "SpreadElement" {
                        if let Some(a) = p.get("argument") { self.check_expr(a); }
                        continue;
                    }
                    let kind = p.get("kind").and_then(Value::as_str).unwrap_or("init");
                    if kind == "get" || kind == "set" {
                        if let Some(v) = p.get("value") { self.check_expr(v); }
                        continue;
                    }
                    let key = Self::key_of_prop(p);
                    let ty = if p.get("method").and_then(Value::as_bool) == Some(true) {
                        ShapeType::Unknown
                    } else if p.get("shorthand").and_then(Value::as_bool) == Some(true) {
                        let id = p.get("value").and_then(|v| v.get("name")).and_then(Value::as_str).unwrap_or("");
                        self.env.get(id).cloned().unwrap_or(ShapeType::Unknown)
                    } else {
                        p.get("value").and_then(|v| self.check_expr(v)).unwrap_or(ShapeType::Unknown)
                    };
                    if let Some(k) = key {
                        fields.insert(k, (ty, false));
                    }
                }
            }
            return Some(ShapeType::Record(RecordShape { fields }));
        }
        if nt == "ArrayExpression" {
            if let Some(els) = node.get("elements").and_then(Value::as_array) {
                for e in els {
                    if !e.is_null() { self.check_expr(e); }
                }
            }
            return Some(ShapeType::Array(Box::new(ShapeType::Unknown)));
        }
        if nt == "Literal" {
            let ty = match node.get("value") {
                Some(Value::Number(_)) => ShapeType::Number,
                Some(Value::String(_)) => ShapeType::String,
                Some(Value::Bool(_)) => ShapeType::Boolean,
                Some(Value::Null) => ShapeType::Null,
                _ => ShapeType::Unknown,
            };
            return Some(ty);
        }
        if nt == "MemberExpression" {
            let obj_ty = node.get("object").and_then(|o| self.check_expr(o));
            if node.get("computed").and_then(Value::as_bool) == Some(true) {
                // check property expression too
                if let Some(p) = node.get("property") {
                    if p.get("type").and_then(Value::as_str) != Some("Literal") {
                        self.check_expr(p);
                    }
                }
                // literal string key on a known record is checked; variable index on record is B4
                if let Some(ShapeType::Record(_)) = &obj_ty {
                    if self.member_key(node).is_none() {
                        self.diag(RuleId::B4, node, "computed property access on a record has no static key");
                    }
                }
            }
            let _ = self.check_member_on(node, obj_ty.clone());
            return None;
        }
        if nt == "CallExpression" {
            // JSON.parse / Object.assign special cases
            if let Some(callee) = node.get("callee") {
                if let Some(cn) = Self::callee_member_prop(callee) {
                    if callee.get("object").and_then(|o| o.get("name")).and_then(Value::as_str) == Some("JSON")
                        && cn == "parse"
                    {
                        let start = node.get("start").and_then(Value::as_u64).unwrap_or(0) as usize;
                        if !self.json_ok.contains(&start) {
                            match self.active_before(node) {
                                Some(t) if t.is_record() => {
                                    self.json_ok.insert(start);
                                    // check argument expressions
                                    if let Some(args) = node.get("arguments").and_then(Value::as_array) {
                                        for a in args { self.check_expr(a); }
                                    }
                                    return Some(t);
                                }
                                _ => {
                                    self.diag(RuleId::B4, node, "`JSON.parse` requires a declared `// shape:` at the call site");
                                }
                            }
                        }
                    }
                    if callee.get("object").and_then(|o| o.get("name")).and_then(Value::as_str) == Some("Object")
                        && cn == "assign"
                    {
                        let mut recs: Vec<RecordShape> = Vec::new();
                        let mut all_known = true;
                        if let Some(args) = node.get("arguments").and_then(Value::as_array) {
                            for a in args {
                                match self.check_expr(a) {
                                    Some(ShapeType::Record(r)) => recs.push(r),
                                    _ => all_known = false,
                                }
                            }
                        }
                        if !all_known || recs.is_empty() {
                            self.diag(RuleId::B4, node, "`Object.assign` requires statically-known shapes");
                            return None;
                        }
                        let mut merged = RecordShape::default();
                        for r in recs {
                            for (k, v) in r.fields {
                                merged.fields.insert(k, v);
                            }
                        }
                        return Some(ShapeType::Record(merged));
                    }
                }
            }
            // generic recursion
            if let Some(c) = node.get("callee") { self.check_expr(c); }
            if let Some(args) = node.get("arguments").and_then(Value::as_array) {
                for a in args { self.check_expr(a); }
            }
            return None;
        }
        if nt == "AssignmentExpression" {
            if let Some(left) = node.get("left") {
                let lty = self.check_expr(left);
                let _ = lty;
            }
            if let Some(right) = node.get("right") { self.check_expr(right); }
            return None;
        }
        if nt == "ConditionalExpression" {
            if let Some(t) = node.get("test") { self.check_expr(t); }
            let a = node.get("consequent").and_then(|v| self.check_expr(v));
            let b = node.get("alternate").and_then(|v| self.check_expr(v));
            return a.or(b);
        }
        if nt == "BinaryExpression" || nt == "LogicalExpression" {
            if let Some(l) = node.get("left") { self.check_expr(l); }
            if let Some(r) = node.get("right") { self.check_expr(r); }
            return None;
        }
        if nt == "UnaryExpression" || nt == "UpdateExpression" {
            if let Some(a) = node.get("argument") { self.check_expr(a); }
            return None;
        }
        if nt == "TemplateLiteral" {
            if let Some(es) = node.get("expressions").and_then(Value::as_array) {
                for e in es { self.check_expr(e); }
            }
            return Some(ShapeType::String);
        }
        if nt == "ArrowFunctionExpression" || nt == "FunctionExpression" {
            if let Some(body) = node.get("body") {
                if body.get("type").and_then(Value::as_str) == Some("BlockStatement") {
                    if let Some(stmts) = body.get("body").and_then(Value::as_array) {
                        self.check_stmts(stmts);
                    }
                } else {
                    self.check_expr(body);
                }
            }
            return None;
        }
        // generic recursive fallback for other expression nodes
        if let Value::Object(map) = node {
            for (k, v) in map {
                if matches!(k.as_str(), "loc" | "start" | "end" | "range") {
                    continue;
                }
                match v {
                    Value::Object(_) => { self.check_expr(v); }
                    Value::Array(items) => {
                        for it in items {
                            if it.is_object() { self.check_expr(it); }
                        }
                    }
                    _ => {}
                }
            }
        }
        None
    }

    fn callee_member_prop(callee: &Value) -> Option<String> {
        if callee.get("type").and_then(Value::as_str) == Some("MemberExpression") {
            let p = callee.get("property")?;
            match p.get("type").and_then(Value::as_str) {
                Some("Identifier") => p.get("name").and_then(Value::as_str).map(str::to_string),
                _ => None,
            }
        } else {
            None
        }
    }
}

/// Run the shape checker over a parsed script.
pub fn check_shapes(ps: &ParsedScript) -> Vec<Diagnostic> {
    let annotations = annotations_from_comments(&ps.comments);
    let mut c = Checker {
        file: &ps.file,
        annotations,
        env: BTreeMap::new(),
        json_ok: std::collections::BTreeSet::new(),
        ds: Vec::new(),
    };
    c.check_program(&ps.ast)
}

/// Parse + validate shapes for a source string.
pub fn validate_shapes_source(
    name: &str,
    source: &str,
) -> Result<Vec<Diagnostic>, crate::SyntaxDiagnostic> {
    let ps = crate::parse::parse_str(name, source)?;
    Ok(check_shapes(&ps))
}
