//! Minimal strict canonical-JSON reader/writer for module-level structures
//! (receipts, claim tuples, bound input-region metadata, outcome documents).
//!
//! Law: `spec/language/js.md` §2.8 + annex B.3 and `spec/zksandbox.md` §3.4.
//! - compact (no whitespace);
//! - UTF-8, raw non-ASCII, minimal ECMAScript string escaping;
//! - canonical decimal numbers (no leading zeros, lowercase exponent, no `+` in
//!   the integer part);
//! - object keys: integer-like keys first in ascending numeric order, then
//!   remaining keys in creation order; duplicates rejected;
//! - nesting depth ≤ 64.

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CanonError {
    InvalidUtf8,
    UnexpectedEof,
    UnexpectedByte(u8, usize),
    InvalidEscape(usize),
    InvalidString(usize),
    InvalidNumber(usize),
    InvalidLiteral(usize),
    DuplicateKey(String),
    KeyOrder(String),
    DepthLimit,
    TrailingBytes(usize),
}

impl fmt::Display for CanonError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CanonError::InvalidUtf8 => f.write_str("canonical JSON is not valid UTF-8"),
            CanonError::UnexpectedEof => f.write_str("unexpected end of canonical JSON"),
            CanonError::UnexpectedByte(b, at) => {
                write!(f, "unexpected byte 0x{b:02x} at offset {at}")
            }
            CanonError::InvalidEscape(at) => write!(f, "non-canonical escape at offset {at}"),
            CanonError::InvalidString(at) => write!(f, "invalid string at offset {at}"),
            CanonError::InvalidNumber(at) => write!(f, "non-canonical number at offset {at}"),
            CanonError::InvalidLiteral(at) => write!(f, "invalid literal at offset {at}"),
            CanonError::DuplicateKey(k) => write!(f, "duplicate object key {k:?}"),
            CanonError::KeyOrder(k) => write!(f, "non-canonical object key order at {k:?}"),
            CanonError::DepthLimit => f.write_str("canonical JSON nesting exceeds 64"),
            CanonError::TrailingBytes(at) => write!(f, "trailing bytes at offset {at}"),
        }
    }
}

impl std::error::Error for CanonError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Json {
    Null,
    Bool(bool),
    /// Raw canonical decimal text (already validated by the parser).
    Number(String),
    Str(String),
    Array(Vec<Json>),
    /// Preserves serialization order.
    Object(Vec<(String, Json)>),
}

impl Json {
    pub fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Object(ps) => ps.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Json::Str(s) => Some(s),
            _ => None,
        }
    }
    pub fn as_u64(&self) -> Option<u64> {
        match self {
            Json::Number(n) if n.bytes().all(|b| b.is_ascii_digit()) => n.parse().ok(),
            _ => None,
        }
    }
    pub fn as_array(&self) -> Option<&[Json]> {
        match self {
            Json::Array(a) => Some(a),
            _ => None,
        }
    }
    pub fn as_object(&self) -> Option<&[(String, Json)]> {
        match self {
            Json::Object(o) => Some(o),
            _ => None,
        }
    }
}

/// ECMAScript `SerializeJSONProperty` string escaping (raw UTF-8 for non-ASCII).
pub fn push_json_string(out: &mut String, s: &str) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                use std::fmt::Write;
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

pub fn string_literal(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    push_json_string(&mut out, s);
    out
}

/// Serialize a parsed value in canonical form (object order preserved).
pub fn write_canonical(value: &Json, out: &mut String) {
    match value {
        Json::Null => out.push_str("null"),
        Json::Bool(true) => out.push_str("true"),
        Json::Bool(false) => out.push_str("false"),
        Json::Number(n) => out.push_str(n),
        Json::Str(s) => push_json_string(out, s),
        Json::Array(xs) => {
            out.push('[');
            for (i, x) in xs.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_canonical(x, out);
            }
            out.push(']');
        }
        Json::Object(ps) => {
            out.push('{');
            for (i, (k, v)) in ps.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                push_json_string(out, k);
                out.push(':');
                write_canonical(v, out);
            }
            out.push('}');
        }
    }
}

pub fn to_canonical(value: &Json) -> Vec<u8> {
    let mut s = String::new();
    write_canonical(value, &mut s);
    s.into_bytes()
}

/// Parse canonical JSON, rejecting any non-canonical encoding.
pub fn parse_canonical(bytes: &[u8]) -> Result<Json, CanonError> {
    let text = std::str::from_utf8(bytes).map_err(|_| CanonError::InvalidUtf8)?;
    let mut p = Parser { bytes: bytes.to_vec(), text: text.to_string(), pos: 0 };
    let value = p.value(0)?;
    if p.pos != bytes.len() {
        return Err(CanonError::TrailingBytes(p.pos));
    }
    Ok(value)
}

struct Parser {
    bytes: Vec<u8>,
    text: String,
    pos: usize,
}

impl Parser {
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn value(&mut self, depth: usize) -> Result<Json, CanonError> {
        if depth > 64 {
            return Err(CanonError::DepthLimit);
        }
        let Some(b) = self.peek() else {
            return Err(CanonError::UnexpectedEof);
        };
        match b {
            b'{' => self.object(depth + 1),
            b'[' => self.array(depth + 1),
            b'"' => Ok(Json::Str(self.string()?)),
            b't' => {
                self.literal(b"true")?;
                Ok(Json::Bool(true))
            }
            b'f' => {
                self.literal(b"false")?;
                Ok(Json::Bool(false))
            }
            b'n' => {
                self.literal(b"null")?;
                Ok(Json::Null)
            }
            b'-' | b'0'..=b'9' => Ok(Json::Number(self.number()?)),
            other => Err(CanonError::UnexpectedByte(other, self.pos)),
        }
    }

    fn literal(&mut self, lit: &[u8]) -> Result<(), CanonError> {
        let at = self.pos;
        if self.bytes.get(self.pos..self.pos + lit.len()) != Some(lit) {
            return Err(CanonError::InvalidLiteral(at));
        }
        self.pos += lit.len();
        Ok(())
    }

    fn object(&mut self, depth: usize) -> Result<Json, CanonError> {
        self.pos += 1; // '{'
        let mut out = Vec::new();
        let mut seen_non_int = false;
        let mut last_int: Option<u32> = None;
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(Json::Object(out));
        }
        loop {
            if self.peek() != Some(b'"') {
                return match self.peek() {
                    Some(b) => Err(CanonError::UnexpectedByte(b, self.pos)),
                    None => Err(CanonError::UnexpectedEof),
                };
            }
            let key = self.string()?;
            if out.iter().any(|(k, _): &(String, Json)| k == &key) {
                return Err(CanonError::DuplicateKey(key));
            }
            match integer_like_key(&key) {
                Some(n) => {
                    if seen_non_int {
                        return Err(CanonError::KeyOrder(key));
                    }
                    if let Some(prev) = last_int {
                        if n <= prev {
                            return Err(CanonError::KeyOrder(key));
                        }
                    }
                    last_int = Some(n);
                }
                None => seen_non_int = true,
            }
            if self.peek() != Some(b':') {
                return match self.peek() {
                    Some(b) => Err(CanonError::UnexpectedByte(b, self.pos)),
                    None => Err(CanonError::UnexpectedEof),
                };
            }
            self.pos += 1;
            let value = self.value(depth)?;
            out.push((key, value));
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                }
                Some(b'}') => {
                    self.pos += 1;
                    break;
                }
                Some(b) => return Err(CanonError::UnexpectedByte(b, self.pos)),
                None => return Err(CanonError::UnexpectedEof),
            }
        }
        Ok(Json::Object(out))
    }

    fn array(&mut self, depth: usize) -> Result<Json, CanonError> {
        self.pos += 1; // '['
        let mut out = Vec::new();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(Json::Array(out));
        }
        loop {
            out.push(self.value(depth)?);
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    break;
                }
                Some(b) => return Err(CanonError::UnexpectedByte(b, self.pos)),
                None => return Err(CanonError::UnexpectedEof),
            }
        }
        Ok(Json::Array(out))
    }

    fn string(&mut self) -> Result<String, CanonError> {
        debug_assert_eq!(self.peek(), Some(b'"'));
        self.pos += 1;
        let mut out = String::new();
        loop {
            let Some(b) = self.peek() else {
                return Err(CanonError::UnexpectedEof);
            };
            match b {
                b'"' => {
                    self.pos += 1;
                    return Ok(out);
                }
                b'\\' => {
                    let esc_at = self.pos;
                    self.pos += 1;
                    let Some(e) = self.peek() else {
                        return Err(CanonError::UnexpectedEof);
                    };
                    self.pos += 1;
                    match e {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'b' => out.push('\u{08}'),
                        b'f' => out.push('\u{0c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            if self.pos + 4 > self.bytes.len() {
                                return Err(CanonError::UnexpectedEof);
                            }
                            let hex = &self.text[self.pos..self.pos + 4];
                            if !hex.bytes().all(|h| h.is_ascii_digit() || (b'a'..=b'f').contains(&h)) {
                                return Err(CanonError::InvalidEscape(esc_at));
                            }
                            let code = u16::from_str_radix(hex, 16)
                                .map_err(|_| CanonError::InvalidEscape(esc_at))?;
                            self.pos += 4;
                            // Only control characters not covered by short escapes are
                            // canonically emitted as \u00xx.
                            if code >= 0x20
                                || matches!(code, 0x08 | 0x09 | 0x0a | 0x0c | 0x0d)
                            {
                                return Err(CanonError::InvalidEscape(esc_at));
                            }
                            let ch = char::from_u32(u32::from(code))
                                .ok_or(CanonError::InvalidEscape(esc_at))?;
                            out.push(ch);
                        }
                        _ => return Err(CanonError::InvalidEscape(esc_at)),
                    }
                }
                0x00..=0x1f => return Err(CanonError::InvalidString(self.pos)),
                _ => {
                    let ch = self.text[self.pos..]
                        .chars()
                        .next()
                        .ok_or(CanonError::InvalidString(self.pos))?;
                    out.push(ch);
                    self.pos += ch.len_utf8();
                }
            }
        }
    }

    fn number(&mut self) -> Result<String, CanonError> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        match self.peek() {
            Some(b'0') => {
                self.pos += 1;
                if matches!(self.peek(), Some(b'0'..=b'9')) {
                    return Err(CanonError::InvalidNumber(start));
                }
            }
            Some(b'1'..=b'9') => {
                self.pos += 1;
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }
            _ => return Err(CanonError::InvalidNumber(start)),
        }
        if self.peek() == Some(b'.') {
            self.pos += 1;
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(CanonError::InvalidNumber(start));
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        if self.peek() == Some(b'e') {
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            let exp_start = self.pos;
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(CanonError::InvalidNumber(start));
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
            if self.pos - exp_start > 1 && self.bytes[exp_start] == b'0' {
                return Err(CanonError::InvalidNumber(start));
            }
        }
        Ok(self.text[start..self.pos].to_string())
    }
}

/// Canonical array-index property name: numeric string in [0, 2^32 - 2].
pub fn integer_like_key(s: &str) -> Option<u32> {
    if s.is_empty() || (s.len() > 1 && s.starts_with('0')) {
        return None;
    }
    if !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n: u32 = s.parse().ok()?;
    (n <= 0xffff_fffe).then_some(n)
}
