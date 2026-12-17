//! Stage-2 subset validator crate (F-01).
//!
//! F-01.1: parser + AST with locations (pinned Acorn bridge) and diagnostics.

pub mod diagnostic;
pub mod parse;

pub use diagnostic::{SourceLocation, SyntaxDiagnostic};
pub use parse::{parse_file, parse_str, Comment, ParsedScript};
