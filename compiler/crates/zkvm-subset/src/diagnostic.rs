//! Source locations and diagnostics for the stage-2 subset validator.

use std::fmt;

/// A location in a source file (1-based line, 0-based column, matching Acorn).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceLocation {
    pub file: String,
    pub line: usize,
    pub column: usize,
}

impl SourceLocation {
    pub fn new(file: impl Into<String>, line: usize, column: usize) -> Self {
        SourceLocation {
            file: file.into(),
            line,
            column,
        }
    }
}

impl fmt::Display for SourceLocation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}:{}", self.file, self.line, self.column)
    }
}

/// A syntax diagnostic from the stage-2 parser.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyntaxDiagnostic {
    pub message: String,
    pub location: SourceLocation,
}

impl fmt::Display for SyntaxDiagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}: syntax error: {}",
            self.location, self.message
        )
    }
}

impl std::error::Error for SyntaxDiagnostic {}

/// The 19 statically-decidable reject rules of language/js.md §3.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RuleId {
    B1,
    B2,
    B3,
    B4,
    B5,
    B6,
    B7,
    B8,
    B9,
    B10,
    B11,
    B12,
    B13,
    B14,
    B15,
    B16,
    B17,
    B18,
    B19,
}

impl RuleId {
    /// All 19 rule IDs in numbered order.
    pub const ALL: [RuleId; 19] = [
        RuleId::B1,
        RuleId::B2,
        RuleId::B3,
        RuleId::B4,
        RuleId::B5,
        RuleId::B6,
        RuleId::B7,
        RuleId::B8,
        RuleId::B9,
        RuleId::B10,
        RuleId::B11,
        RuleId::B12,
        RuleId::B13,
        RuleId::B14,
        RuleId::B15,
        RuleId::B16,
        RuleId::B17,
        RuleId::B18,
        RuleId::B19,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            RuleId::B1 => "JS-B1",
            RuleId::B2 => "JS-B2",
            RuleId::B3 => "JS-B3",
            RuleId::B4 => "JS-B4",
            RuleId::B5 => "JS-B5",
            RuleId::B6 => "JS-B6",
            RuleId::B7 => "JS-B7",
            RuleId::B8 => "JS-B8",
            RuleId::B9 => "JS-B9",
            RuleId::B10 => "JS-B10",
            RuleId::B11 => "JS-B11",
            RuleId::B12 => "JS-B12",
            RuleId::B13 => "JS-B13",
            RuleId::B14 => "JS-B14",
            RuleId::B15 => "JS-B15",
            RuleId::B16 => "JS-B16",
            RuleId::B17 => "JS-B17",
            RuleId::B18 => "JS-B18",
            RuleId::B19 => "JS-B19",
        }
    }

    pub fn from_str(s: &str) -> Option<RuleId> {
        RuleId::ALL.into_iter().find(|r| r.as_str() == s)
    }
}

impl fmt::Display for RuleId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}
