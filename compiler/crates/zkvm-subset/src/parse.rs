//! Stage-2 parser bridge: shell out to the pinned Acorn helper and return a
//! JSON AST with source locations plus comments (for `// shape:` annotations).
//! Validation never executes the script: the helper only parses it.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

use crate::diagnostic::{SourceLocation, SyntaxDiagnostic};

/// One comment from the source, with its location (Acorn `onComment` shape).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comment {
    pub kind: String,
    pub value: String,
    pub start: usize,
    pub end: usize,
    pub line: usize,
}

/// A successfully parsed script.
#[derive(Debug, Clone)]
pub struct ParsedScript {
    pub file: String,
    /// Acorn Program node (with `loc` spans on every node and offset
    /// `start`/`end` ranges).
    pub ast: Value,
    pub comments: Vec<Comment>,
}

/// Path to the checked-in AST bridge (`tools/parser/ast.mjs`).
pub fn parser_script_path() -> PathBuf {
    if let Ok(p) = std::env::var("ZKVM_PARSER_JS") {
        return PathBuf::from(p);
    }
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tools/parser/ast.mjs")
        .canonicalize()
        .unwrap_or_else(|_| {
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/parser/ast.mjs")
        })
}

/// Node executable (pinned by the compiler image; overridable for CI/local).
pub fn node_bin() -> String {
    std::env::var("ZKVM_NODE").unwrap_or_else(|_| "node".to_string())
}

/// Parse `path` with the pinned parser.
pub fn parse_file(path: &Path) -> Result<ParsedScript, SyntaxDiagnostic> {
    let file = path.display().to_string();
    let script = parser_script_path();
    let output = Command::new(node_bin())
        .arg(&script)
        .arg(path)
        .output()
        .map_err(|e| SyntaxDiagnostic {
            message: format!("failed to run parser bridge ({}): {e}", script.display()),
            location: SourceLocation::new(file.clone(), 1, 0),
        })?;
    if !output.status.success() {
        return Err(SyntaxDiagnostic {
            message: format!(
                "parser bridge exited with {}: {}",
                output.status,
                String::from_utf8_lossy(&output.stderr).trim()
            ),
            location: SourceLocation::new(file, 1, 0),
        });
    }
    let value: Value = serde_json::from_slice(&output.stdout).map_err(|e| SyntaxDiagnostic {
        message: format!("parser bridge returned non-JSON: {e}"),
        location: SourceLocation::new(file.clone(), 1, 0),
    })?;
    if value.get("ok").and_then(Value::as_bool) != Some(true) {
        let err = value.get("error");
        let message = err
            .and_then(|e| e.get("message"))
            .and_then(Value::as_str)
            .unwrap_or("parse error")
            .to_string();
        let line = err
            .and_then(|e| e.get("line"))
            .and_then(Value::as_u64)
            .unwrap_or(1) as usize;
        let column = err
            .and_then(|e| e.get("column"))
            .and_then(Value::as_u64)
            .unwrap_or(0) as usize;
        return Err(SyntaxDiagnostic {
            message,
            location: SourceLocation::new(file, line, column),
        });
    }
    let ast = value.get("ast").cloned().unwrap_or(Value::Null);
    let mut comments = Vec::new();
    if let Some(arr) = value.get("comments").and_then(Value::as_array) {
        for c in arr {
            let loc = c.get("loc");
            let start = loc.and_then(|l| l.get("start"));
            comments.push(Comment {
                kind: c
                    .get("type")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                value: c
                    .get("value")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                start: c.get("start").and_then(Value::as_u64).unwrap_or(0) as usize,
                end: c.get("end").and_then(Value::as_u64).unwrap_or(0) as usize,
                line: start
                    .and_then(|s| s.get("line"))
                    .and_then(Value::as_u64)
                    .unwrap_or(0) as usize,
            });
        }
    }
    Ok(ParsedScript { file, ast, comments })
}

/// Parse source text already in memory (written to a temporary file for the
/// bridge, so line/column semantics match file parsing exactly).
pub fn parse_str(name: &str, source: &str) -> Result<ParsedScript, SyntaxDiagnostic> {
    let mut path = std::env::temp_dir();
    let unique = format!(
        "zkvm-subset-parse-{}-{}.js",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    );
    path.push(unique);
    std::fs::write(&path, source).map_err(|e| SyntaxDiagnostic {
        message: format!("cannot write temporary source: {e}"),
        location: SourceLocation::new(name.to_string(), 1, 0),
    })?;
    let mut res = parse_file(&path);
    let _ = std::fs::remove_file(&path);
    match res.as_mut() {
        Ok(ps) => ps.file = name.to_string(),
        Err(e) => e.location.file = name.to_string(),
    }
    res
}
