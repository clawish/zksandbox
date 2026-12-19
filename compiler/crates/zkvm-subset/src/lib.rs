//! Stage-2 subset validator crate (F-01).
//!
//! F-01.1: parser + AST with locations (pinned Acorn bridge) and diagnostics.

pub mod checks;
pub mod diagnostic;
pub mod parse;
pub mod rules;
pub mod shape;

pub use diagnostic::{RuleId, SourceLocation, SyntaxDiagnostic};
pub use checks::{
    validate_ast, validate_ast_with_extensions, validate_full_source,
    validate_full_source_with_extensions, validate_script, validate_script_with_extensions,
    validate_source, validate_source_with_extensions,
};
pub use rules::{rule_summary, sort_diagnostics, Diagnostic};
pub use shape::{check_shapes, parse_shape_text, validate_shapes_source, Annotation, RecordShape, ShapeType};
pub use parse::{parse_file, parse_str, Comment, ParsedScript};
