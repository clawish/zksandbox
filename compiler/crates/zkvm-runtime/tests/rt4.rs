use std::cell::{Cell, RefCell};
use std::rc::Rc;

use zkvm_runtime::values::*;
use zkvm_runtime::*;

fn region(artifact: &[u8], input: &[u8], seed: [u8; 32], step: u64, mem: u64, cycles: u64) -> Vec<u8> {
    let mut r = Vec::new();
    r.extend_from_slice(&(artifact.len() as u64).to_be_bytes());
    r.extend_from_slice(artifact);
    r.extend_from_slice(&(input.len() as u64).to_be_bytes());
    r.extend_from_slice(input);
    r.extend_from_slice(&seed);
    r.extend_from_slice(&step.to_be_bytes());
    r.extend_from_slice(&mem.to_be_bytes());
    r.extend_from_slice(&cycles.to_be_bytes());
    r
}

fn fresh() -> Runtime {
    Runtime::enter(&region(b"art", b"", [0; 32], 10_000, 1 << 22, 10_000_000)).unwrap()
}

fn alloc(rt: &mut Runtime, s: &str) -> StringRef {
    rt.alloc_string(s.as_bytes()).unwrap()
}

fn num(n: f64) -> Value {
    Value::Number(n)
}

fn nums(arr: &ArrayRef) -> Vec<f64> {
    arr.borrow()
        .iter()
        .map(|v| match v {
            Value::Number(n) => *n,
            _ => f64::NAN,
        })
        .collect()
}

fn str_of(rt: &Runtime, v: &Value) -> String {
    match v {
        Value::Str(s) => String::from_utf8(rt.read_string(*s).unwrap()).unwrap(),
        _ => panic!("not a string"),
    }
}

fn shape_id_name_opt() -> Shape {
    Shape::Record(RecordShape::new(vec![
        ShapeField::required("id", Shape::Number),
        ShapeField::optional("name", Shape::String),
    ]))
}

fn shape_id() -> Shape {
    Shape::Record(RecordShape::new(vec![ShapeField::required("id", Shape::Number)]))
}

#[test]
fn array_bounds_fault_is_byte_exact_array_bounds() {
    let mut rt = fresh();
    let arr = array_new(vec![num(1.0)]);
    assert_eq!(rt.array_get(&arr, 0).unwrap().is_undefined(), false);
    assert_eq!(rt.array_set(&arr, 1, num(2.0)), Ok(())); // index == len grows
    assert_eq!(array_len(&arr), 2);
    assert_eq!(rt.array_set(&arr, 1, num(3.0)), Ok(())); // overwrite
    assert_eq!(nums(&arr), vec![1.0, 3.0]);

    // Limits vector: `let a = [1]; a[5] = 2;` -> ARRAY_BOUNDS + R-02 exact.
    let mut rt = fresh();
    let a = array_new(vec![num(1.0)]);
    assert_eq!(rt.array_set(&a, 5, num(2.0)), Err(ValueError::ArrayBounds));
    assert_eq!(rt.status(), Status::ArrayBounds);
    assert_eq!(rt.message(), MSG_ARRAY_BOUNDS);
    assert_eq!(
        rt.outcome_bytes(),
        br#"{"status":"ARRAY_BOUNDS","error":{"name":"Error","message":"array index out of bounds"}}"#.to_vec()
    );

    // Non-integer and negative indices also trap ARRAY_BOUNDS.
    let mut rt = fresh();
    let a = array_new(vec![num(1.0)]);
    assert_eq!(rt.array_set_index_f64(&a, 1.5, num(2.0)), Err(ValueError::ArrayBounds));
    assert_eq!(rt.status(), Status::ArrayBounds);
    let mut rt = fresh();
    let a = array_new(vec![num(1.0)]);
    assert_eq!(rt.array_set(&a, -1, num(2.0)), Err(ValueError::ArrayBounds));
    let mut rt = fresh();
    let a = array_new(vec![num(1.0)]);
    assert_eq!(rt.array_get(&a, 1), Err(ValueError::ArrayBounds));
}

#[test]
fn array_push_pop_growth_shift_unshift_and_methods() {
    let arr = array_new(vec![num(1.0)]);
    assert_eq!(array_push(&arr, num(2.0)), 2);
    assert_eq!(array_push(&arr, num(3.0)), 3);
    assert_eq!(array_pop(&arr), Some(num(3.0)));
    assert_eq!(array_len(&arr), 2);
    assert_eq!(array_shift(&arr), Some(num(1.0)));
    assert_eq!(array_unshift(&arr, vec![num(0.0), num(9.0)]), 3);
    assert_eq!(nums(&arr), vec![0.0, 9.0, 2.0]);
    assert_eq!(array_at(&arr, -1), Some(num(2.0)));
    assert_eq!(array_at(&arr, 3), None);

    let sliced = array_slice(&arr, -2, Some(99));
    assert_eq!(nums(&sliced), vec![9.0, 2.0]);
    assert_eq!(array_slice(&arr, 2, Some(1)).borrow().len(), 0);
    let cat = array_concat(&[arr.clone(), array_new(vec![num(7.0)])]);
    assert_eq!(nums(&cat), vec![0.0, 9.0, 2.0, 7.0]);
    assert_eq!(nums(&array_reverse(&arr)), vec![2.0, 9.0, 0.0]);
    assert_eq!(nums(&array_fill(&arr, num(5.0), 1, Some(2))), vec![0.0, 5.0, 2.0]);
    assert_eq!(
        nums(&array_copy_within(&arr, 0, 1, Some(3))),
        vec![9.0, 2.0, 2.0]
    );

    // flat / flatMap
    let nested = array_new(vec![
        num(1.0),
        Value::Array(array_new(vec![num(2.0), Value::Array(array_new(vec![num(3.0)]))])),
    ]);
    let flat1 = array_flat(&nested, 1);
    assert_eq!(array_len(&flat1), 3);
    assert_eq!(flat1.borrow()[0], num(1.0));
    assert_eq!(flat1.borrow()[1], num(2.0));
    assert!(matches!(flat1.borrow()[2], Value::Array(_)));
    assert_eq!(nums(&array_flat(&nested, 2)), vec![1.0, 2.0, 3.0]);
    let fm = array_flat_map(&array_new(vec![num(1.0), num(2.0)]), |el, _, _| {
        Value::Array(array_new(vec![el.clone(), el]))
    });
    assert_eq!(nums(&fm), vec![1.0, 1.0, 2.0, 2.0]);

    // callbacks receive (element, index, array)
    let base = array_new(vec![num(1.0), num(2.0), num(3.0), num(4.0)]);
    let seen = RefCell::new(Vec::new());
    array_for_each(&base, |el, i, a| {
        assert!(Rc::ptr_eq(&a, &base));
        if let Value::Number(n) = el {
            seen.borrow_mut().push((i, n as i64));
        }
    });
    assert_eq!(*seen.borrow(), vec![(0, 1), (1, 2), (2, 3), (3, 4)]);

    let mapped = array_map(&base, |el, i, _| match el {
        Value::Number(n) => num(n * 10.0 + i as f64),
        _ => panic!(),
    });
    assert_eq!(mapped.iter().map(|v| match v { Value::Number(n) => *n, _ => 0.0 }).collect::<Vec<_>>(), vec![10.0, 21.0, 32.0, 43.0]);
    let filtered = array_filter(&base, |el, i, _| match el { Value::Number(n) => (*n as usize) % 2 == 0 && i > 0, _ => false });
    assert_eq!(nums(&filtered), vec![2.0, 4.0]);
    assert!(array_some(&base, |el, _, _| matches!(el, Value::Number(n) if *n == 3.0)));
    assert!(!array_some(&base, |_, _, _| false));
    assert!(array_every(&base, |el, _, _| matches!(el, Value::Number(n) if *n > 0.0)));
    assert_eq!(array_find(&base, |el, _, _| matches!(el, Value::Number(n) if *n > 2.5)), Some(num(3.0)));
    assert_eq!(array_find_index(&base, |el, _, _| matches!(el, Value::Number(n) if *n > 2.5)), Some(2));
    assert_eq!(array_find_last(&base, |el, _, _| matches!(el, Value::Number(n) if *n < 3.5)), Some(num(3.0)));
    assert_eq!(array_find_last_index(&base, |el, _, _| matches!(el, Value::Number(n) if *n < 3.5)), Some(2));
    let sum = array_reduce(&base, num(0.0), |acc, el, _, _| match (acc, el) {
        (Value::Number(a), Value::Number(b)) => num(a + b),
        _ => panic!(),
    });
    assert_eq!(sum, num(10.0));
    let rsum = array_reduce_right(&base, num(0.0), |acc, el, _, _| match (acc, el) {
        (Value::Number(a), Value::Number(b)) => num(a + b),
        _ => panic!(),
    });
    assert_eq!(rsum, num(10.0));

    // includes / indexOf / lastIndexOf (SameValueZero; strings content)
    let mut rt = fresh();
    let s = alloc(&mut rt, "x");
    let a = array_new(vec![Value::Str(s), num(f64::NAN), num(-0.0)]);
    assert!(rt.array_includes(&a, &Value::Str(s)));
    assert!(rt.array_includes(&a, &num(f64::NAN)));
    assert!(rt.array_includes(&a, &num(0.0)));
    assert_eq!(rt.array_index_of(&a, &num(f64::NAN), 0), 1);
    assert_eq!(rt.array_last_index_of(&a, &Value::Str(s), 99), 0);
    assert_eq!(rt.array_index_of(&a, &num(99.0), 0), -1);

    let joined = rt.array_join(&array_new(vec![num(1.0), Value::Null, num(2.0)]), "-").unwrap();
    assert_eq!(String::from_utf8(rt.read_string(joined).unwrap()).unwrap(), "1--2");
}

#[test]
fn pinned_stable_merge_sort_control_sort_lex_and_undefined_rules() {
    // vectors/control/control-sort-lex: [10,2,1].sort() -> "1,10,2"
    let mut rt = fresh();
    let arr = array_new(vec![num(10.0), num(2.0), num(1.0)]);
    rt.array_sort_default(&arr).unwrap();
    assert_eq!(
        nums(&arr).iter().map(|n| n.to_string()).collect::<Vec<_>>().join(","),
        "1,10,2"
    );

    // Stability: comparator always 0 keeps original order (top-down merge takes
    // left when Compare <= 0).
    let stable = array_new(vec![num(1.0), num(2.0), num(3.0), num(4.0), num(5.0)]);
    array_sort_with(&stable, |_, _| 0.0);
    assert_eq!(nums(&stable), vec![1.0, 2.0, 3.0, 4.0, 5.0]);
    // NaN comparator result is treated as +0 (also stable).
    let nan_cmp = array_new(vec![num(4.0), num(3.0), num(2.0), num(1.0)]);
    array_sort_with(&nan_cmp, |_, _| f64::NAN);
    assert_eq!(nums(&nan_cmp), vec![4.0, 3.0, 2.0, 1.0]);
    // Descending comparator: left taken when <= 0 => larger first.
    let desc = array_new(vec![num(1.0), num(4.0), num(2.0), num(3.0)]);
    array_sort_with(&desc, |a, b| match (a, b) {
        (Value::Number(x), Value::Number(y)) => y - x,
        _ => 0.0,
    });
    assert_eq!(nums(&desc), vec![4.0, 3.0, 2.0, 1.0]);

    // undefined sorts last and comparator is never called when either is undefined.
    let calls = Cell::new(0);
    let with_undef = array_new(vec![Value::Undefined, num(3.0), Value::Undefined, num(1.0), num(2.0)]);
    array_sort_with(&with_undef, |a, b| {
        assert!(!a.is_undefined() && !b.is_undefined(), "comparator called with undefined");
        calls.set(calls.get() + 1);
        match (a, b) {
            (Value::Number(x), Value::Number(y)) => x - y,
            _ => 0.0,
        }
    });
    let got: Vec<Value> = with_undef.borrow().clone();
    assert!(matches!(got[0], Value::Number(n) if n == 1.0));
    assert!(matches!(got[1], Value::Number(n) if n == 2.0));
    assert!(matches!(got[2], Value::Number(n) if n == 3.0));
    assert!(got[3].is_undefined() && got[4].is_undefined());
    assert!(calls.get() > 0);

    // Stable sort by parity (records with labels to observe order).
    let items = array_new(vec![num(3.0), num(1.0), num(2.0), num(4.0), num(6.0), num(5.0)]);
    array_sort_with(&items, |a, b| match (a, b) {
        (Value::Number(x), Value::Number(y)) => ((*x as i64) % 2).cmp(&((*y as i64) % 2)) as i32 as f64,
        _ => 0.0,
    });
    assert_eq!(nums(&items), vec![2.0, 4.0, 6.0, 3.0, 1.0, 5.0]);
}

#[test]
fn shapes_records_object_assign_and_key_order() {
    let mut rt = fresh();
    let rec = record_new(vec![
        ("b".into(), num(1.0)),
        ("10".into(), num(2.0)),
        ("2".into(), num(3.0)),
        ("a".into(), num(4.0)),
    ]);
    // OwnPropertyKeys order (annex B.3)
    let keys: Vec<String> = rt
        .object_keys(&rec)
        .into_iter()
        .map(|k| String::from_utf8(k).unwrap())
        .collect();
    assert_eq!(keys, vec!["2", "10", "b", "a"]);
    assert_eq!(rt.object_values(&rec), vec![num(3.0), num(2.0), num(1.0), num(4.0)]);
    let entries = rt.object_entries(&rec);
    assert_eq!(entries[0], (b"2".to_vec(), num(3.0)));
    assert!(Runtime::object_has_own(&rec, b"10"));
    assert!(!Runtime::object_has_own(&rec, b"missing"));

    // Shape conformance: missing required field, wrong type, extra key.
    let shape = shape_id_name_opt();
    let missing = record_new(vec![("name".into(), Value::Str(alloc(&mut rt, "x")))]);
    assert_eq!(conform_value(&Value::Record(missing), &shape), Err(ValueError::ShapeMismatch));
    let wrong = record_new(vec![("id".into(), Value::Str(alloc(&mut rt, "x"))), ("name".into(), Value::Null)]);
    assert_eq!(conform_value(&Value::Record(wrong), &shape), Err(ValueError::ShapeMismatch));
    let extra = record_new(vec![("id".into(), num(1.0)), ("extra".into(), num(2.0))]);
    assert_eq!(conform_value(&Value::Record(extra), &shape), Err(ValueError::ShapeMismatch));
    // Optional absent materializes as Null; explicit null also accepted.
    let ok = record_new(vec![("id".into(), num(1.0))]);
    conform_value(&Value::Record(ok.clone()), &shape).unwrap();
    assert!(Runtime::object_has_own(&ok, b"name"));
    assert_eq!(record_get(&ok, b"name"), Some(Value::Null));

    let nested_shape = Shape::ArrayOf(Box::new(Shape::Record(RecordShape::new(vec![
        ShapeField::required("id", Shape::Number),
    ]))));
    let nested = array_new(vec![Value::Record(record_new(vec![("id".into(), num(1.0))]))]);
    conform_value(&Value::Array(nested.clone()), &nested_shape).unwrap();
    let bad_nested = array_new(vec![Value::Record(record_new(vec![("id".into(), Value::Bool(true))]))]);
    assert_eq!(conform_value(&Value::Array(bad_nested), &nested_shape), Err(ValueError::ShapeMismatch));

    // check_shape runtime fault / R-01 mismatch outcome.
    let bad = Value::Record(record_new(vec![("id".into(), Value::Str(alloc(&mut rt, "x")))]));
    assert_eq!(rt.check_shape(&bad, &shape), Err(ValueError::ShapeMismatch));
    assert_eq!(rt.status(), Status::ShapeMismatch);
    assert_eq!(rt.message(), MSG_SHAPE_MISMATCH);

    // Object.assign restricted merge + optional materialization.
    let mut rt = fresh();
    let target = record_new(vec![("id".into(), num(1.0))]);
    let source = record_new(vec![("name".into(), Value::Str(alloc(&mut rt, "alice")))]);
    let res = rt.object_assign(
        &RecordShape::new(vec![
            ShapeField::required("id", Shape::Number),
            ShapeField::optional("name", Shape::String),
        ]),
        &target,
        &[source],
    ).unwrap();
    assert_eq!(record_get(&res, b"id"), Some(num(1.0)));
    assert_eq!(str_of(&rt, &record_get(&res, b"name").unwrap()), "alice");
    let bad_src = record_new(vec![("nope".into(), num(2.0))]);
    let mut rt = fresh();
    let target = record_new(vec![("id".into(), num(1.0))]);
    assert_eq!(
        rt.object_assign(
            &RecordShape::new(vec![ShapeField::required("id", Shape::Number)]),
            &target,
            &[bad_src],
        ),
        Err(ValueError::ShapeMismatch)
    );
    assert_eq!(rt.status(), Status::ShapeMismatch);

    // Array.isArray / Object.is semantics
    assert!(Runtime::is_array(&Value::Array(array_new(vec![]))));
    assert!(!Runtime::is_array(&num(1.0)));
    let mut rt = fresh();
    assert!(rt.value_same_value(&num(f64::NAN), &num(f64::NAN)));
    assert!(!rt.value_same_value(&num(0.0), &num(-0.0)));
    assert!(rt.value_same_value_zero(&num(0.0), &num(-0.0)));
    assert!(rt.value_same_value_zero(&num(f64::NAN), &num(f64::NAN)));
}

#[test]
fn json_parse_vectors_and_r09_offsets() {
    // Optional null vector: shape { id:number, name?:string }, input {"id":1}
    let mut rt = fresh();
    let shape = shape_id_name_opt();
    let input = alloc(&mut rt, r#"{"id":1}"#);
    let v = rt.json_parse(input, &shape).unwrap();
    let out = rt.json_stringify(&v).unwrap();
    assert_eq!(String::from_utf8(out).unwrap(), r#"{"id":1,"name":null}"#);

    // Int key vector literal/stringification.
    let rec = record_new(vec![
        ("b".into(), num(1.0)),
        ("10".into(), num(2.0)),
        ("2".into(), num(3.0)),
        ("a".into(), num(4.0)),
    ]);
    let out = rt.json_stringify(&Value::Record(rec)).unwrap();
    assert_eq!(String::from_utf8(out).unwrap(), r#"{"2":3,"10":2,"b":1,"a":4}"#);

    // Parse all JSON value kinds, whitespace, escapes, surrogate pair, duplicate
    // keys (last wins), and nested arrays/records.
    let shape_any = Shape::Record(RecordShape::new(vec![
        ShapeField::required("a", Shape::Number),
        ShapeField::required("s", Shape::String),
        ShapeField::required("arr", Shape::ArrayOf(Box::new(Shape::Number))),
        ShapeField::required("b", Shape::Boolean),
        ShapeField::required("n", Shape::Null),
    ]));
    let mut rt = fresh();
    let input = alloc(
        &mut rt,
        r#" { "a": 1.5e2, "a": 2, "s": "x\n\u00e9\ud83d\ude00", "arr": [1, 2, 3], "b": true, "n": null } "#,
    );
    let v = rt.json_parse(input, &shape_any).unwrap();
    let out = rt.json_stringify(&v).unwrap();
    assert_eq!(
        String::from_utf8(out).unwrap(),
        "{\"a\":2,\"s\":\"x\\né😀\",\"arr\":[1,2,3],\"b\":true,\"n\":null}"
    );

    // Invalid JSON vector: "{" -> R-09 offset 1, UNCAUGHT, exact outcome.
    let mut rt = fresh();
    let bad = alloc(&mut rt, "{");
    assert_eq!(rt.json_parse(bad, &shape_id()), Err(ValueError::InvalidJson(1)));
    assert_eq!(rt.status(), Status::Uncaught);
    assert_eq!(rt.message(), "invalid JSON at offset 1");
    assert_eq!(
        rt.outcome_bytes(),
        br#"{"status":"UNCAUGHT","error":{"name":"Error","message":"invalid JSON at offset 1"}}"#.to_vec()
    );
    assert_eq!(
        ValueError::InvalidJson(7).message(),
        "invalid JSON at offset 7"
    );
    // Other malformed inputs fail deterministically with offsets.
    for (bad_src, _off) in [
        ("", 0usize),
        ("[1,]", 3),
        ("{\"a\":}", 5),
        ("tru", 3),
        ("01", 1),
        ("\"\\x\"", 2),
        ("{} x", 3),
    ] {
        let mut rt = fresh();
        let inp = alloc(&mut rt, bad_src);
        match rt.json_parse(inp, &Shape::Number) {
            Err(ValueError::InvalidJson(off)) => {
                // Ensure error is at a byte offset within the input.
                assert!(off <= bad_src.len(), "{bad_src:?} offset {off}");
            }
            // "01" parses as number 0 then trailing '1' -> offset 1; either
            // InvalidJson or ShapeMismatch is not acceptable for malformed.
            other => panic!("{bad_src:?} -> {other:?}"),
        }
    }
}

#[test]
fn json_parse_runtime_fault_outcomes_shape_and_syntax() {
    // Shape mismatch vector exact outcome.
    let mut rt = fresh();
    let inp = alloc(&mut rt, r#"{"id":"x"}"#);
    assert_eq!(rt.json_parse(inp, &shape_id()), Err(ValueError::ShapeMismatch));
    assert_eq!(rt.status(), Status::ShapeMismatch);
    assert_eq!(rt.message(), MSG_SHAPE_MISMATCH);
    assert_eq!(
        rt.outcome_bytes(),
        br#"{"status":"SHAPE_MISMATCH","error":{"name":"Error","message":"shape mismatch: value does not conform to declared shape"}}"#.to_vec()
    );

    // Missing required field is shape mismatch; unexpected key too.
    let mut rt = fresh();
    let inp = alloc(&mut rt, r#"{"name":"x"}"#);
    assert_eq!(rt.json_parse(inp, &shape_id_name_opt()), Err(ValueError::ShapeMismatch));
    let mut rt = fresh();
    let inp = alloc(&mut rt, r#"{"id":1,"z":2}"#);
    assert_eq!(rt.json_parse(inp, &shape_id()), Err(ValueError::ShapeMismatch));
}

#[test]
fn canonical_json_stringify_escaping_cycles_and_depth_limits() {
    let mut rt = fresh();
    let s = alloc(&mut rt, "a\"b\\c\n\u{1}é");
    let v = Value::Array(array_new(vec![
        Value::Str(s),
        Value::Undefined,
        num(f64::NAN),
        num(f64::INFINITY),
        num(-0.0),
    ]));
    let out = rt.json_stringify(&v).unwrap();
    assert_eq!(
        String::from_utf8(out).unwrap(),
        "[\"a\\\"b\\\\c\\n\\u0001é\",null,null,null,0]"
    );
    // undefined omitted in records; canonical key order.
    let rec = record_new(vec![
        ("z".into(), Value::Undefined),
        ("10".into(), num(2.0)),
        ("a".into(), num(1.0)),
        ("2".into(), Value::Null),
    ]);
    assert_eq!(
        String::from_utf8(rt.json_stringify(&Value::Record(rec)).unwrap()).unwrap(),
        r#"{"2":null,"10":2,"a":1}"#
    );

    // Shared non-cyclic reference serializes twice (stack-only cycle check).
    let inner = array_new(vec![num(1.0)]);
    let shared = array_new(vec![Value::Array(inner.clone()), Value::Array(inner)]);
    assert_eq!(
        String::from_utf8(rt.json_stringify(&Value::Array(shared)).unwrap()).unwrap(),
        "[[1],[1]]"
    );

    // Cyclic structure R-08 exact outcome (vectors/limits/limits-cyclic-json).
    let mut rt = fresh();
    let a = array_new(vec![]);
    array_push(&a, Value::Array(a.clone()));
    assert_eq!(rt.json_stringify(&Value::Array(a)), Err(ValueError::CyclicJson));
    assert_eq!(rt.status(), Status::Uncaught);
    assert_eq!(rt.message(), MSG_R08);
    assert_eq!(
        rt.outcome_bytes(),
        br#"{"status":"UNCAUGHT","error":{"name":"Error","message":"cyclic structure in JSON.stringify"}}"#.to_vec()
    );

    // Depth <= 64 allowed; 65 nested containers -> R-21 exact message.
    fn nested_arrays(n: usize) -> ArrayRef {
        let mut v = array_new(vec![]);
        for _ in 1..n {
            v = array_new(vec![Value::Array(v)]);
        }
        v
    }
    let mut rt = fresh();
    let ok64 = nested_arrays(64);
    assert!(rt.json_stringify(&Value::Array(ok64)).is_ok());

    let mut rt = fresh();
    let bad65 = nested_arrays(65);
    assert_eq!(rt.json_stringify(&Value::Array(bad65)), Err(ValueError::JsonDepth));
    assert_eq!(rt.status(), Status::Uncaught);
    assert_eq!(rt.message(), MSG_R21);
    assert_eq!(
        rt.outcome_bytes(),
        br#"{"status":"UNCAUGHT","error":{"name":"Error","message":"JSON nesting depth exceeded"}}"#.to_vec()
    );

    // JSON.parse enforces the same depth limit.
    let mut rt = fresh();
    let deep: String = format!("{}1{}", "[".repeat(65), "]".repeat(65));
    let deep_ref = alloc(&mut rt, &deep);
    assert_eq!(rt.json_parse(deep_ref, &Shape::Number), Err(ValueError::JsonDepth));
    assert_eq!(rt.message(), MSG_R21);
}
