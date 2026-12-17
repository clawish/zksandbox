//! Rule table for the PJS subset: JS-B1…JS-B19 (language/js.md §3).

use crate::diagnostic::{RuleId, SourceLocation};

/// Short human description of a rule (from language/js.md §3).
pub fn rule_summary(rule: RuleId) -> &'static str {
    match rule {
        RuleId::B1 => "entropy or wall-clock read (Math.random, Date, performance.now, crypto.getRandomValues)",
        RuleId::B2 => "dynamic codegen or this-binding helpers (eval, new Function, dynamic import, bind/call/apply)",
        RuleId::B3 => "async, generators, Promises, timers, microtasks",
        RuleId::B4 => "dynamic shape or undeclared property (shapes must be statically evident)",
        RuleId::B5 => "RegExp is banned in v1",
        RuleId::B6 => "ambient global or host binding",
        RuleId::B7 => "mutation of a built-in prototype",
        RuleId::B8 => "accessors or coercion hooks (get/set, toJSON, valueOf, toString, Symbol.toPrimitive)",
        RuleId::B9 => "Symbol, BigInt, Map/Set/WeakMap/WeakSet, typed arrays, ArrayBuffer/DataView",
        RuleId::B10 => "`this` is banned (this, thisArg, arguments, new.target, super)",
        RuleId::B11 => "labeled break/continue",
        RuleId::B12 => "`for..in`",
        RuleId::B13 => "comma operator",
        RuleId::B14 => "`instanceof`",
        RuleId::B15 => "`__proto__` / `constructor` / `prototype` property access",
        RuleId::B16 => "sparse array: constant write beyond statically-known length",
        RuleId::B17 => "implementation-approximated numerics or banned number formatting",
        RuleId::B18 => "construct not in the §2 whitelist",
        RuleId::B19 => "`__call` with non-literal name or name absent from the slot table",
    }
}

/// A validation diagnostic: rule ID + location + message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub rule: RuleId,
    pub location: SourceLocation,
    pub message: String,
}

impl Diagnostic {
    pub fn new(
        rule: RuleId,
        location: SourceLocation,
        message: impl Into<String>,
    ) -> Self {
        Diagnostic {
            rule,
            location,
            message: message.into(),
        }
    }

    /// Human format: `file:line:col: JS-B4: message`.
    pub fn to_human(&self) -> String {
        format!(
            "{}: {}: {}",
            self.location,
            self.rule.as_str(),
            self.message
        )
    }

    /// Deterministic JSON value for one diagnostic.
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "rule": self.rule.as_str(),
            "file": self.location.file,
            "line": self.location.line,
            "column": self.location.column,
            "message": self.message,
        })
    }
}

/// Sort diagnostics deterministically: file, line, column, rule ID.
pub fn sort_diagnostics(diags: &mut [Diagnostic]) {
    diags.sort_by(|a, b| {
        (
            &a.location.file,
            a.location.line,
            a.location.column,
            a.rule.as_str(),
            &a.message,
        )
            .cmp(&(
                &b.location.file,
                b.location.line,
                b.location.column,
                b.rule.as_str(),
                &b.message,
            ))
    });
}
