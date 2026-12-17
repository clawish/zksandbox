//! Stage-2 subset validator crate (F-01).
//!
//! F-01.1: parser + AST with locations (pinned Acorn bridge) and diagnostics.

pub mod checks;
pub mod diagnostic;
pub mod parse;
pub mod rules;

pub use diagnostic::{RuleId, SourceLocation, SyntaxDiagnostic};
pub use checks::{validate_ast, validate_source};
pub use rules::{rule_summary, sort_diagnostics, Diagnostic};
pub use parse::{parse_file, parse_str, Comment, ParsedScript};
