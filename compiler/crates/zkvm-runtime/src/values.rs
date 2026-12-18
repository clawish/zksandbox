//! RT-4 — dynamic arrays, statically shaped records, and canonical JSON.
//!
//! Values live inside runtime memory/state; no host collections are observable.
//! Array bounds and shape violations are the pinned catchable faults
//! (`ARRAY_BOUNDS` / `SHAPE_MISMATCH`), while R-08/R-09/R-21 are uncaught
//! `UNCAUGHT` faults with byte-exact messages.

use alloc::boxed::Box;
use alloc::format;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::cell::RefCell;

use crate::strings::{is_char_boundary, StringError};
use crate::{
    push_json_string, Runtime, Status, StringRef, MSG_ALLOC_SIZE_OVERFLOW,
    MSG_ARRAY_BOUNDS, MSG_INTERNAL_FAULT, MSG_MEMORY_LIMIT, MSG_R08, MSG_R09_PREFIX,
    MSG_R21, MSG_SHAPE_MISMATCH,
};

pub const JSON_MAX_DEPTH: usize = 64;

pub type ArrayRef = Rc<RefCell<Vec<Value>>>;
pub type RecordRef = Rc<RefCell<Record>>;

/// Runtime value model for RT-4. Strings stay as runtime-memory `StringRef`s.
#[derive(Clone, Debug)]
pub enum Value {
    Undefined,
    Null,
    Bool(bool),
    Number(f64),
    Str(StringRef),
    Array(ArrayRef),
    Record(RecordRef),
}

impl Value {
    pub fn is_undefined(&self) -> bool {
        matches!(self, Value::Undefined)
    }
    pub fn is_null(&self) -> bool {
        matches!(self, Value::Null)
    }
}

impl PartialEq for Value {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Value::Undefined, Value::Undefined) => true,
            (Value::Null, Value::Null) => true,
            (Value::Bool(a), Value::Bool(b)) => a == b,
            (Value::Number(a), Value::Number(b)) => a == b,
            (Value::Str(a), Value::Str(b)) => a.ptr == b.ptr && a.len == b.len,
            (Value::Array(a), Value::Array(b)) => Rc::ptr_eq(a, b),
            (Value::Record(a), Value::Record(b)) => Rc::ptr_eq(a, b),
            _ => false,
        }
    }
}

// ---------------------------------------------------------------------------
// Shapes
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShapeField {
    pub name: Vec<u8>,
    pub ty: Shape,
    pub optional: bool,
}

impl ShapeField {
    pub fn required(name: &str, ty: Shape) -> Self {
        ShapeField { name: name.as_bytes().to_vec(), ty, optional: false }
    }
    pub fn optional(name: &str, ty: Shape) -> Self {
        ShapeField { name: name.as_bytes().to_vec(), ty, optional: true }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordShape {
    pub fields: Vec<ShapeField>,
}

impl RecordShape {
    pub fn new(fields: Vec<ShapeField>) -> Self {
        RecordShape { fields }
    }
    pub fn field(&self, name: &[u8]) -> Option<&ShapeField> {
        self.fields.iter().find(|f| f.name == name)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shape {
    Number,
    String,
    Boolean,
    Null,
    ArrayOf(Box<Shape>),
    Record(RecordShape),
}

// ---------------------------------------------------------------------------
// Errors / status mapping
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ValueError {
    ArrayBounds,
    ShapeMismatch,
    CyclicJson,
    InvalidJson(usize),
    JsonDepth,
    MemoryLimit,
    AllocationOverflow,
    InternalFault,
}

impl ValueError {
    pub fn message(&self) -> String {
        match self {
            ValueError::ArrayBounds => String::from(MSG_ARRAY_BOUNDS),
            ValueError::ShapeMismatch => String::from(MSG_SHAPE_MISMATCH),
            ValueError::CyclicJson => String::from(MSG_R08),
            ValueError::InvalidJson(off) => format!("{}{}", MSG_R09_PREFIX, off),
            ValueError::JsonDepth => String::from(MSG_R21),
            ValueError::MemoryLimit => String::from(MSG_MEMORY_LIMIT),
            ValueError::AllocationOverflow => String::from(MSG_ALLOC_SIZE_OVERFLOW),
            ValueError::InternalFault => String::from(MSG_INTERNAL_FAULT),
        }
    }
    pub fn status(&self) -> Status {
        match self {
            ValueError::ArrayBounds => Status::ArrayBounds,
            ValueError::ShapeMismatch => Status::ShapeMismatch,
            ValueError::CyclicJson
            | ValueError::InvalidJson(_)
            | ValueError::JsonDepth => Status::Uncaught,
            ValueError::MemoryLimit | ValueError::AllocationOverflow => Status::MemoryLimit,
            ValueError::InternalFault => Status::InternalFault,
        }
    }
}

fn from_string_error(e: StringError) -> ValueError {
    match e {
        StringError::StringBoundary => ValueError::ShapeMismatch, // not used by JSON layer
        StringError::AllocationOverflow => ValueError::AllocationOverflow,
        StringError::MemoryLimit => ValueError::MemoryLimit,
        StringError::InvalidUtf8
        | StringError::InvalidCodePoint
        | StringError::InvalidCount
        | StringError::InternalFault => ValueError::InternalFault,
    }
}

// ---------------------------------------------------------------------------
// Records
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub struct Record {
    /// Fields in creation order. Canonical key order is computed by
    /// `own_property_key_order` at enumeration/serialization time.
    pub fields: Vec<(Vec<u8>, Value)>,
}

pub fn record_new(fields: Vec<(Vec<u8>, Value)>) -> RecordRef {
    let mut rec = Record { fields: Vec::new() };
    for (k, v) in fields {
        record_insert(&mut rec, k, v);
    }
    Rc::new(RefCell::new(rec))
}

fn record_insert(rec: &mut Record, key: Vec<u8>, value: Value) {
    if let Some((_, existing)) = rec.fields.iter_mut().find(|(k, _)| *k == key) {
        *existing = value;
    } else {
        rec.fields.push((key, value));
    }
}

pub fn record_get(rec: &RecordRef, key: &[u8]) -> Option<Value> {
    rec.borrow().fields.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone())
}

pub fn record_set(rec: &RecordRef, key: Vec<u8>, value: Value) {
    record_insert(&mut rec.borrow_mut(), key, value);
}

/// ECMAScript OwnPropertyKeys order (annex B.3): integer-like keys in
/// ascending numeric order, then remaining keys in creation order.
pub fn own_property_key_order(fields: &[(Vec<u8>, Value)]) -> Vec<usize> {
    fn integer_key(k: &[u8]) -> Option<u64> {
        let s = core::str::from_utf8(k).ok()?;
        if s.is_empty() || (s.len() > 1 && s.starts_with('0')) {
            return None;
        }
        if !s.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let n: u64 = s.parse().ok()?;
        (n <= 0xFFFF_FFFE).then_some(n)
    }
    let mut order: Vec<usize> = (0..fields.len()).collect();
    order.sort_by(|&a, &b| {
        let ka = integer_key(&fields[a].0);
        let kb = integer_key(&fields[b].0);
        match (ka, kb) {
            (Some(x), Some(y)) => x.cmp(&y),
            (Some(_), None) => core::cmp::Ordering::Less,
            (None, Some(_)) => core::cmp::Ordering::Greater,
            (None, None) => core::cmp::Ordering::Equal,
        }
    });
    order
}

/// Insert a property preserving creation order of first occurrence and
/// replacing an existing value (duplicate JSON keys: last wins).
fn object_insert(fields: &mut Vec<(Vec<u8>, Value)>, key: Vec<u8>, value: Value) {
    if let Some((_, existing)) = fields.iter_mut().find(|(k, _)| *k == key) {
        *existing = value;
    } else {
        fields.push((key, value));
    }
}

// ---------------------------------------------------------------------------
// Arrays
// ---------------------------------------------------------------------------

pub fn array_new(elements: Vec<Value>) -> ArrayRef {
    Rc::new(RefCell::new(elements))
}

pub fn array_len(arr: &ArrayRef) -> usize {
    arr.borrow().len()
}

pub fn array_get_opt(arr: &ArrayRef, index: i64) -> Option<Value> {
    if index < 0 {
        return None;
    }
    arr.borrow().get(index as usize).cloned()
}

/// Array write: index must be an integer in `0..=length`; `index == length`
/// grows the array by one. Out of range or non-integer → `ARRAY_BOUNDS` (R-02).
pub fn array_set(arr: &ArrayRef, index: i64, value: Value) -> Result<(), ValueError> {
    if index < 0 {
        return Err(ValueError::ArrayBounds);
    }
    let i = index as usize;
    let mut v = arr.borrow_mut();
    if i > v.len() {
        return Err(ValueError::ArrayBounds);
    }
    if i == v.len() {
        v.push(value);
    } else {
        v[i] = value;
    }
    Ok(())
}

pub fn array_set_f64(arr: &ArrayRef, index: f64, value: Value) -> Result<(), ValueError> {
    if index != index || index == f64::INFINITY || index == f64::NEG_INFINITY {
        return Err(ValueError::ArrayBounds);
    }
    // Integer check without std float methods: truncation via i64 cast is
    // exact only inside i64; require index == (index as i64) as f64.
    if index < 0.0 || index > i64::MAX as f64 {
        return Err(ValueError::ArrayBounds);
    }
    let i = index as i64;
    if (i as f64) != index {
        return Err(ValueError::ArrayBounds);
    }
    array_set(arr, i, value)
}

pub fn array_push(arr: &ArrayRef, value: Value) -> usize {
    let mut v = arr.borrow_mut();
    v.push(value);
    v.len()
}

pub fn array_pop(arr: &ArrayRef) -> Option<Value> {
    arr.borrow_mut().pop()
}

pub fn array_shift(arr: &ArrayRef) -> Option<Value> {
    let mut v = arr.borrow_mut();
    if v.is_empty() { None } else { Some(v.remove(0)) }
}

pub fn array_unshift(arr: &ArrayRef, values: Vec<Value>) -> usize {
    let mut v = arr.borrow_mut();
    for (i, value) in values.into_iter().enumerate() {
        v.insert(i, value);
    }
    v.len()
}

pub fn array_at(arr: &ArrayRef, index: i64) -> Option<Value> {
    let v = arr.borrow();
    let len = v.len() as i128;
    let pos = if index < 0 { len + index as i128 } else { index as i128 };
    if pos < 0 || pos >= len {
        None
    } else {
        v.get(pos as usize).cloned()
    }
}

pub fn array_for_each<F: FnMut(Value, usize, ArrayRef)>(arr: &ArrayRef, mut f: F) {
    let len = arr.borrow().len();
    for i in 0..len {
        let el = arr.borrow().get(i).cloned().unwrap_or(Value::Undefined);
        f(el, i, arr.clone());
    }
}

pub fn array_map<F, R>(arr: &ArrayRef, mut f: F) -> Vec<R>
where
    F: FnMut(Value, usize, ArrayRef) -> R,
{
    let len = arr.borrow().len();
    let mut out = Vec::with_capacity(len);
    for i in 0..len {
        let el = arr.borrow().get(i).cloned().unwrap_or(Value::Undefined);
        out.push(f(el, i, arr.clone()));
    }
    out
}

pub fn array_filter<F: FnMut(&Value, usize, &ArrayRef) -> bool>(
    arr: &ArrayRef,
    mut f: F,
) -> ArrayRef {
    let len = arr.borrow().len();
    let mut out = Vec::new();
    for i in 0..len {
        let el = arr.borrow().get(i).cloned().unwrap_or(Value::Undefined);
        if f(&el, i, arr) {
            out.push(el);
        }
    }
    array_new(out)
}

pub fn array_some<F: FnMut(&Value, usize, &ArrayRef) -> bool>(
    arr: &ArrayRef,
    mut f: F,
) -> bool {
    let len = arr.borrow().len();
    for i in 0..len {
        let el = arr.borrow().get(i).cloned().unwrap_or(Value::Undefined);
        if f(&el, i, arr) {
            return true;
        }
    }
    false
}

pub fn array_every<F: FnMut(&Value, usize, &ArrayRef) -> bool>(
    arr: &ArrayRef,
    mut f: F,
) -> bool {
    let len = arr.borrow().len();
    for i in 0..len {
        let el = arr.borrow().get(i).cloned().unwrap_or(Value::Undefined);
        if !f(&el, i, arr) {
            return false;
        }
    }
    true
}

pub fn array_find<F: FnMut(&Value, usize, &ArrayRef) -> bool>(
    arr: &ArrayRef,
    mut f: F,
) -> Option<Value> {
    let len = arr.borrow().len();
    for i in 0..len {
        let el = arr.borrow().get(i).cloned().unwrap_or(Value::Undefined);
        if f(&el, i, arr) {
            return Some(el);
        }
    }
    None
}

pub fn array_find_index<F: FnMut(&Value, usize, &ArrayRef) -> bool>(
    arr: &ArrayRef,
    mut f: F,
) -> Option<usize> {
    let len = arr.borrow().len();
    for i in 0..len {
        let el = arr.borrow().get(i).cloned().unwrap_or(Value::Undefined);
        if f(&el, i, arr) {
            return Some(i);
        }
    }
    None
}

pub fn array_find_last<F: FnMut(&Value, usize, &ArrayRef) -> bool>(
    arr: &ArrayRef,
    mut f: F,
) -> Option<Value> {
    let len = arr.borrow().len();
    for i in (0..len).rev() {
        let el = arr.borrow().get(i).cloned().unwrap_or(Value::Undefined);
        if f(&el, i, arr) {
            return Some(el);
        }
    }
    None
}

pub fn array_find_last_index<F: FnMut(&Value, usize, &ArrayRef) -> bool>(
    arr: &ArrayRef,
    mut f: F,
) -> Option<usize> {
    let len = arr.borrow().len();
    for i in (0..len).rev() {
        let el = arr.borrow().get(i).cloned().unwrap_or(Value::Undefined);
        if f(&el, i, arr) {
            return Some(i);
        }
    }
    None
}

pub fn array_reduce<F>(arr: &ArrayRef, init: Value, mut f: F) -> Value
where
    F: FnMut(Value, Value, usize, ArrayRef) -> Value,
{
    let len = arr.borrow().len();
    let mut acc = init;
    for i in 0..len {
        let el = arr.borrow().get(i).cloned().unwrap_or(Value::Undefined);
        acc = f(acc, el, i, arr.clone());
    }
    acc
}

pub fn array_reduce_right<F>(arr: &ArrayRef, init: Value, mut f: F) -> Value
where
    F: FnMut(Value, Value, usize, ArrayRef) -> Value,
{
    let len = arr.borrow().len();
    let mut acc = init;
    for i in (0..len).rev() {
        let el = arr.borrow().get(i).cloned().unwrap_or(Value::Undefined);
        acc = f(acc, el, i, arr.clone());
    }
    acc
}

fn relative_clamp(idx: i64, len: usize) -> usize {
    if idx < 0 {
        let v = len as i128 + idx as i128;
        if v <= 0 { 0 } else if v >= len as i128 { len } else { v as usize }
    } else if (idx as i128) >= len as i128 {
        len
    } else {
        idx as usize
    }
}

pub fn array_slice(arr: &ArrayRef, start: i64, end: Option<i64>) -> ArrayRef {
    let v = arr.borrow();
    let len = v.len();
    let s = relative_clamp(start, len);
    let e = match end {
        Some(x) => relative_clamp(x, len),
        None => len,
    };
    if s >= e {
        array_new(Vec::new())
    } else {
        array_new(v[s..e].to_vec())
    }
}

pub fn array_concat(arrays: &[ArrayRef]) -> ArrayRef {
    let mut out = Vec::new();
    for a in arrays {
        out.extend(a.borrow().iter().cloned());
    }
    array_new(out)
}

pub fn array_reverse(arr: &ArrayRef) -> ArrayRef {
    let mut v = arr.borrow().clone();
    v.reverse();
    array_new(v)
}

pub fn array_fill(
    arr: &ArrayRef,
    value: Value,
    start: i64,
    end: Option<i64>,
) -> ArrayRef {
    let mut v = arr.borrow().clone();
    let len = v.len();
    let s = relative_clamp(start, len);
    let e = match end {
        Some(x) => relative_clamp(x, len),
        None => len,
    };
    if s < e {
        for slot in &mut v[s..e] {
            *slot = value.clone();
        }
    }
    array_new(v)
}

pub fn array_copy_within(
    arr: &ArrayRef,
    target: i64,
    start: i64,
    end: Option<i64>,
) -> ArrayRef {
    let mut v = arr.borrow().clone();
    let len = v.len();
    let t = relative_clamp(target, len);
    let s = relative_clamp(start, len);
    let e = match end {
        Some(x) => relative_clamp(x, len),
        None => len,
    };
    if s < e && t < len {
        let count = core::cmp::min(e - s, len - t);
        let src: Vec<Value> = v[s..s + count].to_vec();
        for (i, value) in src.into_iter().enumerate() {
            v[t + i] = value;
        }
    }
    array_new(v)
}

fn flatten_into(arr: &ArrayRef, depth: i64, out: &mut Vec<Value>) {
    let v = arr.borrow().clone();
    for value in v {
        match value {
            Value::Array(inner) if depth > 0 => flatten_into(&inner, depth - 1, out),
            other => out.push(other),
        }
    }
}

pub fn array_flat(arr: &ArrayRef, depth: i64) -> ArrayRef {
    let mut out = Vec::new();
    flatten_into(arr, depth, &mut out);
    array_new(out)
}

pub fn array_flat_map<F: FnMut(Value, usize, ArrayRef) -> Value>(
    arr: &ArrayRef,
    mut f: F,
) -> ArrayRef {
    let mapped = array_map(arr, |el, i, a| f(el, i, a));
    let mut out = Vec::new();
    for value in mapped {
        match value {
            Value::Array(inner) => out.extend(inner.borrow().iter().cloned()),
            other => out.push(other),
        }
    }
    array_new(out)
}

// ---------------------------------------------------------------------------
// Pinned stable top-down merge sort (annex B.2)
// ---------------------------------------------------------------------------

fn merge_sort_rec<F: FnMut(&Value, &Value) -> f64>(
    items: &mut [Value],
    buf: &mut [Value],
    lo: usize,
    hi: usize,
    cmp: &mut F,
) {
    if hi - lo <= 1 {
        return;
    }
    let mid = lo + (hi - lo) / 2;
    merge_sort_rec(items, buf, lo, mid, cmp);
    merge_sort_rec(items, buf, mid, hi, cmp);
    // merge [lo,mid) and [mid,hi) into buf, then copy back
    let (mut i, mut j, mut k) = (lo, mid, lo);
    while i < mid && j < hi {
        let take_left = {
            let a = &items[i];
            let b = &items[j];
            match (a.is_undefined(), b.is_undefined()) {
                (true, true) => true,
                (true, false) => false,
                (false, true) => true,
                (false, false) => {
                    let v = cmp(a, b);
                    let v = if v != v { 0.0 } else { v };
                    v <= 0.0
                }
            }
        };
        if take_left {
            buf[k] = items[i].clone();
            i += 1;
        } else {
            buf[k] = items[j].clone();
            j += 1;
        }
        k += 1;
    }
    while i < mid {
        buf[k] = items[i].clone();
        i += 1;
        k += 1;
    }
    while j < hi {
        buf[k] = items[j].clone();
        j += 1;
        k += 1;
    }
    for idx in lo..hi {
        items[idx] = buf[idx].clone();
    }
}

/// Stable top-down merge sort with a JS comparator returning a number. The
/// left run is taken when `Compare(a[i], a[j]) <= 0`; NaN is treated as +0.
pub fn array_sort_with<F: FnMut(&Value, &Value) -> f64>(arr: &ArrayRef, mut cmp: F) {
    let mut items = arr.borrow().clone();
    let n = items.len();
    if n > 1 {
        let mut buf = items.clone();
        merge_sort_rec(&mut items, &mut buf, 0, n, &mut cmp);
        *arr.borrow_mut() = items;
    }
}

/// Default comparator: abstract relational comparison of `ToString(x)` and
/// `ToString(y)`; `undefined` sorts last and does not call the comparator.
pub fn compare_values_default_str(a: &str, b: &str) -> f64 {
    if a <= b { -1.0 } else { 1.0 }
}

// ---------------------------------------------------------------------------
// Canonical JSON number / string serialization
// ---------------------------------------------------------------------------

/// Basic integer/decimal number-to-string used by RT-4 canonical JSON and
/// default array sort. Exact annex A.3 shortest-roundtrip `numberToString`
/// is implemented in RT-5 and replaces this helper.
pub fn number_to_string_basic(n: f64) -> String {
    if n != n {
        return String::from("NaN");
    }
    if n == f64::INFINITY {
        return String::from("Infinity");
    }
    if n == f64::NEG_INFINITY {
        return String::from("-Infinity");
    }
    if n == 0.0 {
        return String::from("0");
    }
    let neg = n < 0.0;
    let x = if neg { -n } else { n };
    let mut out = String::new();
    if neg {
        out.push('-');
    }
    // RT-4 vectors use ordinary integer/decimal magnitudes. Keep a
    // deterministic decimal representation here; RT-5 supplies annex A.3.
    if x >= 1e21 || x < 1e-6 {
        // Deterministic scientific form for out-of-range values.
        let mut mant = x;
        let mut exp: i32 = 0;
        if mant >= 10.0 {
            while mant >= 10.0 {
                mant /= 10.0;
                exp += 1;
            }
        } else {
            while mant < 1.0 {
                mant *= 10.0;
                exp -= 1;
            }
        }
        let ip = mant as u32;
        out.push((b'0' + (ip % 10) as u8) as char);
        let mut frac = mant - (ip as f64);
        let mut digits = String::new();
        for _ in 0..16 {
            if frac == 0.0 {
                break;
            }
            frac *= 10.0;
            let d = frac as u32;
            digits.push((b'0' + (d % 10) as u8) as char);
            frac -= d as f64;
        }
        while digits.ends_with('0') {
            digits.pop();
        }
        if !digits.is_empty() {
            out.push('.');
            out.push_str(&digits);
        }
        out.push('e');
        if exp >= 0 {
            out.push('+');
        } else {
            out.push('-');
            exp = -exp;
        }
        out.push_str(&format!("{}", exp));
        return out;
    }
    let ip = x as u128;
    let mut frac = x - (ip as f64);
    if ip == 0 {
        out.push('0');
    } else {
        let mut digits = Vec::new();
        let mut v = ip;
        while v > 0 {
            digits.push(b'0' + (v % 10) as u8);
            v /= 10;
        }
        for d in digits.iter().rev() {
            out.push(*d as char);
        }
    }
    if frac != 0.0 {
        let mut frac_digits = String::new();
        for _ in 0..17 {
            if frac <= 0.0 {
                break;
            }
            frac *= 10.0;
            let mut d = frac as u32;
            if d > 9 {
                d = 9;
            }
            frac_digits.push((b'0' + d as u8) as char);
            frac -= d as f64;
            if frac < 1e-15 {
                frac = 0.0;
            }
        }
        while frac_digits.ends_with('0') {
            frac_digits.pop();
        }
        if !frac_digits.is_empty() {
            out.push('.');
            out.push_str(&frac_digits);
        }
    }
    out
}

/// Canonical JSON string quoting (ECMAScript SerializeJSONProperty escaping:
// control <0x20, quote, backslash escaped; raw UTF-8 otherwise).
pub fn write_json_string_bytes(out: &mut String, bytes: &[u8]) -> Result<(), ValueError> {
    let s = core::str::from_utf8(bytes).map_err(|_| ValueError::InternalFault)?;
    push_json_string(out, s);
    Ok(())
}

// ---------------------------------------------------------------------------
// JSON parser (RFC 8259 / ECMAScript JSON.parse, byte-offset errors R-09)
// ---------------------------------------------------------------------------

struct JsonParser<'a> {
    b: &'a [u8],
    pos: usize,
}

impl<'a> JsonParser<'a> {
    fn new(b: &'a [u8]) -> Self {
        JsonParser { b, pos: 0 }
    }
    fn err<T>(&self, at: usize) -> Result<T, ValueError> {
        Err(ValueError::InvalidJson(at))
    }
    fn skip_ws(&mut self) {
        while self.pos < self.b.len() {
            match self.b[self.pos] {
                b' ' | b'\t' | b'\n' | b'\r' => self.pos += 1,
                _ => break,
            }
        }
    }
    fn expect_literal(&mut self, lit: &[u8]) -> Result<(), ValueError> {
        if self.pos + lit.len() > self.b.len() {
            return self.err(self.b.len());
        }
        for (i, &c) in lit.iter().enumerate() {
            if self.b[self.pos + i] != c {
                return self.err(self.pos + i);
            }
        }
        self.pos += lit.len();
        Ok(())
    }
    fn read_hex4(&mut self) -> Result<u32, usize> {
        let start = self.pos;
        if self.pos + 4 > self.b.len() {
            return Err(self.b.len());
        }
        let mut v = 0u32;
        for i in 0..4 {
            let c = self.b[self.pos + i];
            let d = match c {
                b'0'..=b'9' => (c - b'0') as u32,
                b'a'..=b'f' => (c - b'a' + 10) as u32,
                b'A'..=b'F' => (c - b'A' + 10) as u32,
                _ => return Err(start + i),
            };
            v = (v << 4) | d;
        }
        self.pos += 4;
        Ok(v)
    }
    fn parse_string_bytes(&mut self) -> Result<Vec<u8>, ValueError> {
        if self.pos >= self.b.len() || self.b[self.pos] != b'"' {
            return self.err(self.pos);
        }
        self.pos += 1;
        let mut out = Vec::new();
        loop {
            if self.pos >= self.b.len() {
                return self.err(self.pos);
            }
            let c = self.b[self.pos];
            match c {
                b'"' => {
                    self.pos += 1;
                    return Ok(out);
                }
                b'\\' => {
                    self.pos += 1;
                    if self.pos >= self.b.len() {
                        return self.err(self.pos);
                    }
                    let esc = self.b[self.pos];
                    self.pos += 1;
                    match esc {
                        b'"' => out.push(b'"'),
                        b'\\' => out.push(b'\\'),
                        b'/' => out.push(b'/'),
                        b'b' => out.push(0x08),
                        b'f' => out.push(0x0C),
                        b'n' => out.push(b'\n'),
                        b'r' => out.push(b'\r'),
                        b't' => out.push(b'\t'),
                        b'u' => {
                            let cp1 = match self.read_hex4() {
                                Ok(v) => v,
                                Err(at) => return self.err(at),
                            };
                            let cp = if (0xD800..=0xDBFF).contains(&cp1) {
                                if self.pos + 2 > self.b.len()
                                    || self.b[self.pos] != b'\\'
                                    || self.b[self.pos + 1] != b'u'
                                {
                                    return self.err(self.pos);
                                }
                                self.pos += 2;
                                let cp2 = match self.read_hex4() {
                                    Ok(v) => v,
                                    Err(at) => return self.err(at),
                                };
                                if !(0xDC00..=0xDFFF).contains(&cp2) {
                                    return self.err(self.pos);
                                }
                                0x10000 + ((cp1 - 0xD800) << 10) + (cp2 - 0xDC00)
                            } else if (0xDC00..=0xDFFF).contains(&cp1) {
                                return self.err(self.pos);
                            } else {
                                cp1
                            };
                            let ch = match char::from_u32(cp) {
                                Some(ch) => ch,
                                None => return self.err(self.pos),
                            };
                            let mut buf = [0u8; 4];
                            out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                        }
                        _ => return self.err(self.pos - 1),
                    }
                }
                0x00..=0x1F => return self.err(self.pos),
                _ => {
                    out.push(c);
                    self.pos += 1;
                }
            }
        }
    }
    fn parse_number(&mut self) -> Result<f64, ValueError> {
        let start = self.pos;
        if self.pos < self.b.len() && self.b[self.pos] == b'-' {
            self.pos += 1;
        }
        if self.pos >= self.b.len() {
            return self.err(self.pos);
        }
        match self.b[self.pos] {
            b'0' => self.pos += 1,
            b'1'..=b'9' => {
                while self.pos < self.b.len() && self.b[self.pos].is_ascii_digit() {
                    self.pos += 1;
                }
            }
            _ => return self.err(self.pos),
        }
        if self.pos < self.b.len() && self.b[self.pos] == b'.' {
            self.pos += 1;
            if self.pos >= self.b.len() || !self.b[self.pos].is_ascii_digit() {
                return self.err(self.pos);
            }
            while self.pos < self.b.len() && self.b[self.pos].is_ascii_digit() {
                self.pos += 1;
            }
        }
        if self.pos < self.b.len() && (self.b[self.pos] == b'e' || self.b[self.pos] == b'E') {
            self.pos += 1;
            if self.pos < self.b.len() && (self.b[self.pos] == b'+' || self.b[self.pos] == b'-') {
                self.pos += 1;
            }
            if self.pos >= self.b.len() || !self.b[self.pos].is_ascii_digit() {
                return self.err(self.pos);
            }
            while self.pos < self.b.len() && self.b[self.pos].is_ascii_digit() {
                self.pos += 1;
            }
        }
        let s = match core::str::from_utf8(&self.b[start..self.pos]) {
            Ok(s) => s,
            Err(_) => return self.err(start),
        };
        match s.parse::<f64>() {
            Ok(v) => Ok(v),
            Err(_) => self.err(start),
        }
    }
    fn parse_value(&mut self, rt: &mut Runtime, depth: usize) -> Result<Value, ValueError> {
        self.skip_ws();
        if self.pos >= self.b.len() {
            return self.err(self.pos);
        }
        match self.b[self.pos] {
            b'n' => {
                self.expect_literal(b"null")?;
                Ok(Value::Null)
            }
            b't' => {
                self.expect_literal(b"true")?;
                Ok(Value::Bool(true))
            }
            b'f' => {
                self.expect_literal(b"false")?;
                Ok(Value::Bool(false))
            }
            b'"' => {
                let bytes = self.parse_string_bytes()?;
                let sr = rt.alloc_rt_string(&bytes).map_err(from_string_error)?;
                Ok(Value::Str(sr))
            }
            b'[' => {
                if depth + 1 > JSON_MAX_DEPTH {
                    return Err(ValueError::JsonDepth);
                }
                self.pos += 1;
                self.skip_ws();
                let mut elems = Vec::new();
                if self.pos < self.b.len() && self.b[self.pos] == b']' {
                    self.pos += 1;
                    return Ok(Value::Array(array_new(elems)));
                }
                loop {
                    let v = self.parse_value(rt, depth + 1)?;
                    elems.push(v);
                    self.skip_ws();
                    if self.pos >= self.b.len() {
                        return self.err(self.pos);
                    }
                    match self.b[self.pos] {
                        b',' => {
                            self.pos += 1;
                            self.skip_ws();
                        }
                        b']' => {
                            self.pos += 1;
                            break;
                        }
                        _ => return self.err(self.pos),
                    }
                }
                Ok(Value::Array(array_new(elems)))
            }
            b'{' => {
                if depth + 1 > JSON_MAX_DEPTH {
                    return Err(ValueError::JsonDepth);
                }
                self.pos += 1;
                self.skip_ws();
                let mut fields: Vec<(Vec<u8>, Value)> = Vec::new();
                if self.pos < self.b.len() && self.b[self.pos] == b'}' {
                    self.pos += 1;
                    return Ok(Value::Record(record_new(fields)));
                }
                loop {
                    self.skip_ws();
                    if self.pos >= self.b.len() || self.b[self.pos] != b'"' {
                        return self.err(self.pos);
                    }
                    let key = self.parse_string_bytes()?;
                    self.skip_ws();
                    if self.pos >= self.b.len() || self.b[self.pos] != b':' {
                        return self.err(self.pos);
                    }
                    self.pos += 1;
                    let v = self.parse_value(rt, depth + 1)?;
                    object_insert(&mut fields, key, v);
                    self.skip_ws();
                    if self.pos >= self.b.len() {
                        return self.err(self.pos);
                    }
                    match self.b[self.pos] {
                        b',' => {
                            self.pos += 1;
                            self.skip_ws();
                        }
                        b'}' => {
                            self.pos += 1;
                            break;
                        }
                        _ => return self.err(self.pos),
                    }
                }
                Ok(Value::Record(record_new(fields)))
            }
            b'-' | b'0'..=b'9' => Ok(Value::Number(self.parse_number()?)),
            _ => self.err(self.pos),
        }
    }
}

// ---------------------------------------------------------------------------
// Shape conformance / materialization
// ---------------------------------------------------------------------------

/// Validate `value` against a declared shape and materialize absent optional
/// record fields as `Null` (so serialization always emits the key). Returns
/// `SHAPE_MISMATCH` on any violation, including extra keys.
pub fn conform_value(value: &Value, shape: &Shape) -> Result<(), ValueError> {
    match shape {
        Shape::Number => match value {
            Value::Number(_) => Ok(()),
            _ => Err(ValueError::ShapeMismatch),
        },
        Shape::String => match value {
            Value::Str(_) => Ok(()),
            _ => Err(ValueError::ShapeMismatch),
        },
        Shape::Boolean => match value {
            Value::Bool(_) => Ok(()),
            _ => Err(ValueError::ShapeMismatch),
        },
        Shape::Null => match value {
            Value::Null => Ok(()),
            _ => Err(ValueError::ShapeMismatch),
        },
        Shape::ArrayOf(elem_shape) => match value {
            Value::Array(arr) => {
                let items = arr.borrow().clone();
                for v in items.iter() {
                    conform_value(v, elem_shape)?;
                }
                Ok(())
            }
            _ => Err(ValueError::ShapeMismatch),
        },
        Shape::Record(shape_rec) => match value {
            Value::Record(rec) => conform_record(rec, shape_rec),
            _ => Err(ValueError::ShapeMismatch),
        },
    }
}

fn conform_record(rec: &RecordRef, shape: &RecordShape) -> Result<(), ValueError> {
    // Every existing key must be declared by the shape.
    let existing: Vec<(Vec<u8>, Value)> = rec.borrow().fields.clone();
    for (k, _) in &existing {
        if shape.field(k).is_none() {
            return Err(ValueError::ShapeMismatch);
        }
    }
    // Validate existing fields and fill missing optional fields as Null.
    let fields_snapshot = shape.fields.clone();
    for field in &fields_snapshot {
        let current = rec
            .borrow()
            .fields
            .iter()
            .find(|(k, _)| *k == field.name)
            .map(|(_, v)| v.clone());
        match current {
            Some(v) => {
                if field.optional && v.is_null() {
                    continue;
                }
                conform_value(&v, &field.ty)?;
            }
            None => {
                if field.optional {
                    rec.borrow_mut().fields.push((field.name.clone(), Value::Null));
                } else {
                    return Err(ValueError::ShapeMismatch);
                }
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// JSON stringifier
// ---------------------------------------------------------------------------

fn stringify_value(
    rt: &Runtime,
    value: &Value,
    out: &mut String,
    depth: usize,
    stack: &mut Vec<*const ()>,
) -> Result<(), ValueError> {
    match value {
        Value::Undefined => {
            out.push_str("null");
            Ok(())
        }
        Value::Null => {
            out.push_str("null");
            Ok(())
        }
        Value::Bool(true) => {
            out.push_str("true");
            Ok(())
        }
        Value::Bool(false) => {
            out.push_str("false");
            Ok(())
        }
        Value::Number(n) => {
            if *n != *n || *n == f64::INFINITY || *n == f64::NEG_INFINITY {
                out.push_str("null");
            } else {
                out.push_str(&number_to_string_basic(*n));
            }
            Ok(())
        }
        Value::Str(s) => {
            let bytes = rt.read_string(*s).map_err(|_| ValueError::InternalFault)?;
            write_json_string_bytes(out, &bytes)
        }
        Value::Array(arr) => {
            let ptr = Rc::as_ptr(arr) as *const ();
            if stack.contains(&ptr) {
                return Err(ValueError::CyclicJson);
            }
            if depth >= JSON_MAX_DEPTH {
                return Err(ValueError::JsonDepth);
            }
            stack.push(ptr);
            out.push('[');
            let items = arr.borrow().clone();
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                if item.is_undefined() {
                    out.push_str("null");
                } else {
                    stringify_value(rt, item, out, depth + 1, stack)?;
                }
            }
            out.push(']');
            stack.pop();
            Ok(())
        }
        Value::Record(rec) => {
            let ptr = Rc::as_ptr(rec) as *const ();
            if stack.contains(&ptr) {
                return Err(ValueError::CyclicJson);
            }
            if depth >= JSON_MAX_DEPTH {
                return Err(ValueError::JsonDepth);
            }
            stack.push(ptr);
            out.push('{');
            let fields = rec.borrow().fields.clone();
            let order = own_property_key_order(&fields);
            let mut first = true;
            for idx in order {
                let (k, v) = &fields[idx];
                if v.is_undefined() {
                    continue; // undefined omitted in records
                }
                if !first {
                    out.push(',');
                }
                first = false;
                write_json_string_bytes(out, k)?;
                out.push(':');
                stringify_value(rt, v, out, depth + 1, stack)?;
            }
            out.push('}');
            stack.pop();
            Ok(())
        }
    }
}

pub fn stringify_value_bytes(rt: &Runtime, value: &Value) -> Result<Vec<u8>, ValueError> {
    let mut out = String::new();
    let mut stack = Vec::new();
    stringify_value(rt, value, &mut out, 0, &mut stack)?;
    Ok(out.into_bytes())
}

// ---------------------------------------------------------------------------
// Runtime wrappers: faults, arrays, shapes, JSON, Object.assign
// ---------------------------------------------------------------------------

impl Runtime {
    pub(crate) fn value_fault<T>(&mut self, err: ValueError) -> Result<T, ValueError> {
        let msg = err.message();
        self.halt(err.status(), &msg);
        Err(err)
    }

    /// Array write with bounds check: index > length or non-integer index
    /// faults `ARRAY_BOUNDS` / R-02 byte-exactly.
    pub fn array_set(
        &mut self,
        arr: &ArrayRef,
        index: i64,
        value: Value,
    ) -> Result<(), ValueError> {
        match array_set(arr, index, value) {
            Ok(()) => Ok(()),
            Err(e) => self.value_fault(e),
        }
    }

    pub fn array_set_index_f64(
        &mut self,
        arr: &ArrayRef,
        index: f64,
        value: Value,
    ) -> Result<(), ValueError> {
        match array_set_f64(arr, index, value) {
            Ok(()) => Ok(()),
            Err(e) => self.value_fault(e),
        }
    }

    pub fn array_get(&mut self, arr: &ArrayRef, index: i64) -> Result<Value, ValueError> {
        match array_get_opt(arr, index) {
            Some(v) => Ok(v),
            None => self.value_fault(ValueError::ArrayBounds),
        }
    }

    /// Stable merge sort with the pinned default comparator (ToString(x) vs
    /// ToString(y)); `undefined` sorts last without invoking the comparator.
    pub fn array_sort_default(&mut self, arr: &ArrayRef) -> Result<(), ValueError> {
        let rt: &Runtime = self;
        array_sort_with(arr, |a, b| {
            let sa = value_to_string_basic_runtime(rt, a);
            let sb = value_to_string_basic_runtime(rt, b);
            compare_values_default_str(&sa, &sb)
        });
        Ok(())
    }

    /// Stable merge sort with a JS comparator `(a,b) -> number`.
    pub fn array_sort_cmp<F: FnMut(&Value, &Value) -> f64>(
        &mut self,
        arr: &ArrayRef,
        cmp: F,
    ) -> Result<(), ValueError> {
        array_sort_with(arr, cmp);
        Ok(())
    }

    /// `Object.assign` under a declared target shape; result must conform and
    /// optional fields materialize as `Null`.
    pub fn object_assign(
        &mut self,
        target_shape: &RecordShape,
        target: &RecordRef,
        sources: &[RecordRef],
    ) -> Result<RecordRef, ValueError> {
        let mut fields = target.borrow().fields.clone();
        for src in sources {
            let src_fields = src.borrow().fields.clone();
            for (k, v) in src_fields {
                if target_shape.field(&k).is_none() {
                    return self.value_fault(ValueError::ShapeMismatch);
                }
                object_insert(&mut fields, k, v);
            }
        }
        let result = record_new(fields);
        if let Err(e) = conform_value(&Value::Record(result.clone()), &Shape::Record(target_shape.clone())) {
            return self.value_fault(e);
        }
        target.borrow_mut().fields = result.borrow().fields.clone();
        Ok(target.clone())
    }

    /// `Array.isArray`.
    pub fn is_array(value: &Value) -> bool {
        matches!(value, Value::Array(_))
    }

    /// `Object.keys` in OwnPropertyKeys order.
    pub fn object_keys(&self, rec: &RecordRef) -> Vec<Vec<u8>> {
        let fields = rec.borrow().fields.clone();
        own_property_key_order(&fields)
            .into_iter()
            .map(|i| fields[i].0.clone())
            .collect()
    }

    /// `Object.values` in OwnPropertyKeys order.
    pub fn object_values(&self, rec: &RecordRef) -> Vec<Value> {
        let fields = rec.borrow().fields.clone();
        own_property_key_order(&fields)
            .into_iter()
            .map(|i| fields[i].1.clone())
            .collect()
    }

    /// `Object.entries` in OwnPropertyKeys order.
    pub fn object_entries(&self, rec: &RecordRef) -> Vec<(Vec<u8>, Value)> {
        let fields = rec.borrow().fields.clone();
        own_property_key_order(&fields)
            .into_iter()
            .map(|i| fields[i].clone())
            .collect()
    }

    pub fn object_has_own(rec: &RecordRef, key: &[u8]) -> bool {
        rec.borrow().fields.iter().any(|(k, _)| k == key)
    }

    /// SameValueZero used by Array.prototype.includes/indexOf (`NaN` equals
    /// `NaN`, `+0` equals `-0`, string contents compared byte-for-byte).
    pub fn value_same_value_zero(&self, a: &Value, b: &Value) -> bool {
        match (a, b) {
            (Value::Undefined, Value::Undefined) => true,
            (Value::Null, Value::Null) => true,
            (Value::Bool(x), Value::Bool(y)) => x == y,
            (Value::Number(x), Value::Number(y)) => {
                if x.is_nan() && y.is_nan() {
                    true
                } else {
                    x == y
                }
            }
            (Value::Str(x), Value::Str(y)) => {
                let xb = self.read_string(*x).ok();
                let yb = self.read_string(*y).ok();
                match (xb, yb) {
                    (Some(xb), Some(yb)) => xb == yb,
                    _ => false,
                }
            }
            (Value::Array(x), Value::Array(y)) => Rc::ptr_eq(x, y),
            (Value::Record(x), Value::Record(y)) => Rc::ptr_eq(x, y),
            _ => false,
        }
    }

    /// SameValue (`Object.is`): NaN equals NaN, +0 and -0 are distinct.
    pub fn value_same_value(&self, a: &Value, b: &Value) -> bool {
        match (a, b) {
            (Value::Number(x), Value::Number(y)) => {
                if x.is_nan() && y.is_nan() {
                    true
                } else if *x == 0.0 && *y == 0.0 {
                    x.is_sign_positive() == y.is_sign_positive()
                } else {
                    x == y
                }
            }
            _ => self.value_same_value_zero(a, b),
        }
    }

    pub fn array_includes(&self, arr: &ArrayRef, needle: &Value) -> bool {
        arr.borrow().iter().any(|v| self.value_same_value_zero(v, needle))
    }

    /// `Array.prototype.indexOf` returning a byte/integer index or -1.
    pub fn array_index_of(&self, arr: &ArrayRef, needle: &Value, from: i64) -> i64 {
        let v = arr.borrow();
        let len = v.len() as i128;
        let mut start = if from < 0 { len + from as i128 } else { from as i128 };
        if start < 0 { start = 0; }
        let mut i = start;
        while i < len {
            if self.value_same_value_zero(&v[i as usize], needle) {
                return i as i64;
            }
            i += 1;
        }
        -1
    }

    pub fn array_last_index_of(&self, arr: &ArrayRef, needle: &Value, from: i64) -> i64 {
        let v = arr.borrow();
        let len = v.len() as i128;
        let mut start = if from < 0 { len + from as i128 } else { from as i128 };
        if start >= len { start = len - 1; }
        let mut i = start;
        while i >= 0 {
            if self.value_same_value_zero(&v[i as usize], needle) {
                return i as i64;
            }
            i -= 1;
        }
        -1
    }

    pub fn array_join(&mut self, arr: &ArrayRef, sep: &str) -> Result<StringRef, ValueError> {
        let items = arr.borrow().clone();
        let mut out = String::new();
        for (i, item) in items.iter().enumerate() {
            if i > 0 {
                out.push_str(sep);
            }
            if !item.is_null() && !item.is_undefined() {
                out.push_str(&value_to_string_basic_runtime(self, item));
            }
        }
        match self.alloc_rt_string(out.as_bytes()) {
            Ok(s) => Ok(s),
            Err(e) => {
                let ve = from_string_error(e);
                if !self.is_halted() {
                    return self.value_fault(ve);
                }
                Err(ve)
            }
        }
    }

    pub fn array_to_string(&mut self, arr: &ArrayRef) -> Result<StringRef, ValueError> {
        self.array_join(arr, ",")
    }

    /// Check a value against a declared shape, materializing optional fields
    /// and faulting `SHAPE_MISMATCH` / R-01 on violation.
    pub fn check_shape(&mut self, value: &Value, shape: &Shape) -> Result<(), ValueError> {
        match conform_value(value, shape) {
            Ok(()) => Ok(()),
            Err(e) => self.value_fault(e),
        }
    }

    /// `JSON.parse` against a declared shape. Invalid input faults R-09 /
    /// UNCAUGHT with the byte offset; shape violations fault SHAPE_MISMATCH /
    /// R-01; missing optional fields materialize as `null`.
    pub fn json_parse(&mut self, input: StringRef, shape: &Shape) -> Result<Value, ValueError> {
        let bytes = match self.read_str_bytes(input) {
            Ok(b) => b,
            Err(e) => return self.value_fault(from_string_error(e)),
        };
        self.json_parse_bytes(&bytes, shape)
    }

    pub fn json_parse_bytes(&mut self, bytes: &[u8], shape: &Shape) -> Result<Value, ValueError> {
        let mut parser = JsonParser::new(bytes);
        let value = match parser.parse_value(self, 0) {
            Ok(v) => v,
            Err(e) => return self.value_fault(e),
        };
        parser.skip_ws();
        if parser.pos != parser.b.len() {
            return self.value_fault(ValueError::InvalidJson(parser.pos));
        }
        if let Err(e) = conform_value(&value, shape) {
            return self.value_fault(e);
        }
        Ok(value)
    }

    /// `JSON.stringify` canonical form (compact, OwnPropertyKeys order, raw
    /// UTF-8 non-ASCII, R-08 cycles, R-21 depth > 64).
    pub fn json_stringify(&mut self, value: &Value) -> Result<Vec<u8>, ValueError> {
        let rt: &Runtime = self;
        match stringify_value_bytes(rt, value) {
            Ok(v) => Ok(v),
            Err(e) => self.value_fault(e),
        }
    }

    pub fn json_stringify_string(&mut self, value: &Value) -> Result<StringRef, ValueError> {
        let bytes = self.json_stringify(value)?;
        match self.alloc_rt_string(&bytes) {
            Ok(s) => Ok(s),
            Err(e) => self.value_fault(from_string_error(e)),
        }
    }
}

/// ToString for RT-4 default sort/array join/toString. Instance strings are
/// read from runtime memory; exact numberToString is an RT-5 responsibility.
pub fn value_to_string_basic_runtime(rt: &Runtime, value: &Value) -> String {
    match value {
        Value::Undefined => String::from("undefined"),
        Value::Null => String::from("null"),
        Value::Bool(true) => String::from("true"),
        Value::Bool(false) => String::from("false"),
        Value::Number(n) => number_to_string_basic(*n),
        Value::Str(s) => match rt.read_string(*s) {
            Ok(b) => String::from_utf8_lossy(&b).into_owned(),
            Err(_) => String::new(),
        },
        Value::Array(a) => {
            let items = a.borrow().clone();
            let mut out = String::new();
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                if !item.is_null() && !item.is_undefined() {
                    out.push_str(&value_to_string_basic_runtime(rt, item));
                }
            }
            out
        }
        Value::Record(_) => String::from("[object Object]"),
    }
}

// Keep `is_char_boundary` re-exported through this module's dependency so the
// UTF-8 boundary notion stays shared with RT-3 (JSON strings are UTF-8).
pub fn json_string_is_boundary(bytes: &[u8], offset: usize) -> bool {
    is_char_boundary(bytes, offset)
}

// `vec!` is used in tests only through alloc; keep the import meaningful.
#[allow(dead_code)]
fn _empty_vec() -> Vec<Value> {
    vec![]
}
