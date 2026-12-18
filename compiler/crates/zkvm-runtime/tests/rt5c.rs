use zkvm_runtime::faults::*;
use zkvm_runtime::values::*;
use zkvm_runtime::*;

fn region(step: u64, mem: u64, cycles: u64) -> Vec<u8> {
    let mut r = Vec::new();
    r.extend_from_slice(&0u64.to_be_bytes());
    r.extend_from_slice(&0u64.to_be_bytes());
    r.extend_from_slice(&[0u8; 32]);
    r.extend_from_slice(&step.to_be_bytes());
    r.extend_from_slice(&mem.to_be_bytes());
    r.extend_from_slice(&cycles.to_be_bytes());
    r
}

fn fresh() -> Runtime {
    Runtime::enter(&region(1_000_000, 1 << 22, 10_000_000)).unwrap()
}

fn alloc(rt: &mut Runtime, s: &str) -> StringRef {
    rt.alloc_string(s.as_bytes()).unwrap()
}

fn shape_id() -> Shape {
    Shape::Record(RecordShape::new(vec![ShapeField::required("id", Shape::Number)]))
}

#[test]
fn caught_limit_vectors_produce_expected_ok_outputs() {
    // limits-array-bounds-caught
    let mut rt = fresh();
    let arr = array_new(vec![Value::Number(1.0)]);
    let caught = rt.run_try(|rt| rt.array_set(&arr, 5, Value::Number(2.0)));
    let msg = match caught { Err(TryOutcome::Caught(e)) => e.message, other => panic!("{other:?}") };
    assert_eq!(msg, "array index out of bounds");
    assert_eq!(rt.status(), Status::Ok);
    assert!(!rt.is_halted());
    let m = alloc(&mut rt, &msg);
    assert_eq!(rt.output_write(m), Ok(()));
    assert_eq!(rt.outcome_bytes(), b"array index out of bounds");

    // string-shape-mismatch-caught / limits-shape-mismatch caught
    let mut rt = fresh();
    let input = alloc(&mut rt, "{\"id\":\"x\"}");
    let caught = rt.run_try(|rt| rt.json_parse(input, &shape_id()));
    let msg = match caught { Err(TryOutcome::Caught(e)) => e.message, other => panic!("{other:?}") };
    assert_eq!(msg, "shape mismatch: value does not conform to declared shape");
    assert_eq!(rt.status(), Status::Ok);
    let m = alloc(&mut rt, &msg);
    rt.output_write(m).unwrap();
    assert_eq!(rt.outcome_bytes(), b"shape mismatch: value does not conform to declared shape");
    assert_eq!(rt.finish().exit_code, 0);

    // string-boundary-caught
    let mut rt = fresh();
    let e = alloc(&mut rt, "é");
    let caught = rt.run_try(|rt| rt.str_slice(e, 1, None));
    let msg = match caught { Err(TryOutcome::Caught(e)) => e.message, other => panic!("{other:?}") };
    assert_eq!(msg, "string offset is not on a codepoint boundary");
    let m = alloc(&mut rt, &msg);
    rt.output_write(m).unwrap();
    assert_eq!(rt.outcome_bytes(), b"string offset is not on a codepoint boundary");

    // limits-cyclic-json-caught
    let mut rt = fresh();
    let cyc = array_new(vec![]);
    array_push(&cyc, Value::Array(cyc.clone()));
    let caught = rt.run_try(|rt| rt.json_stringify(&Value::Array(cyc)));
    let msg = match caught { Err(TryOutcome::Caught(e)) => e.message, other => panic!("{other:?}") };
    assert_eq!(msg, "cyclic structure in JSON.stringify");
    let m = alloc(&mut rt, &msg);
    rt.output_write(m).unwrap();
    assert_eq!(rt.outcome_bytes(), b"cyclic structure in JSON.stringify");

    // limits-invalid-json-caught
    let mut rt = fresh();
    let input = alloc(&mut rt, "{");
    let caught = rt.run_try(|rt| rt.json_parse(input, &shape_id()));
    let msg = match caught { Err(TryOutcome::Caught(e)) => e.message, other => panic!("{other:?}") };
    assert_eq!(msg, "invalid JSON at offset 1");
    let m = alloc(&mut rt, &msg);
    rt.output_write(m).unwrap();
    assert_eq!(rt.outcome_bytes(), b"invalid JSON at offset 1");

    // limits-json-depth-caught
    let mut rt = fresh();
    let mut deep = array_new(vec![]);
    for _ in 0..65 {
        let b = array_new(vec![]);
        array_push(&b, Value::Array(deep));
        deep = b;
    }
    let caught = rt.run_try(|rt| rt.json_stringify(&Value::Array(deep)));
    let msg = match caught { Err(TryOutcome::Caught(e)) => e.message, other => panic!("{other:?}") };
    assert_eq!(msg, "JSON nesting depth exceeded");
    let m = alloc(&mut rt, &msg);
    rt.output_write(m).unwrap();
    assert_eq!(rt.outcome_bytes(), b"JSON nesting depth exceeded");
}

#[test]
fn error_constructor_throw_try_catch_finally_control() {
    // control-try-finally ordering: try -> throw -> catch -> finally
    let mut rt = fresh();
    let order = alloc(&mut rt, "");
    let _ = order;
    let res = rt.run_try_catch_finally(
        |rt| {
            let t = alloc(rt, "t");
            rt.output_write(t).unwrap();
            let e = rt.error_new_from_str("x");
            // simulate throw new Error("x")
            rt.throw_error(&e.message).map(|_| ()).map_err(|_| ())
        },
        |rt, e| {
            let s = alloc(rt, &format!("c{}", e.message));
            rt.output_write(s).unwrap();
            Ok(())
        },
        |rt| {
            let f = alloc(rt, "f");
            rt.output_write(f).unwrap();
        },
    );
    assert_eq!(res, Ok(()));
    assert_eq!(rt.status(), Status::Ok);
    assert_eq!(rt.outcome_bytes(), b"tcxf");

    // new Error(message) from runtime string, caught with name/message.
    let mut rt = fresh();
    let msg_ref = alloc(&mut rt, "neg");
    let caught = rt.run_try(|rt| {
        let err = match rt.error_new(msg_ref) {
            Ok(e) => e,
            Err(_) => return Err(()),
        };
        assert_eq!(err.name, "Error");
        assert_eq!(err.message, "neg");
        rt.throw_error(&err.message).map(|_| ()).map_err(|_| ())
    });
    match caught {
        Err(TryOutcome::Caught(e)) => {
            assert_eq!(e.name, "Error");
            assert_eq!(e.message, "neg");
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(rt.status(), Status::Ok);

    // Uncaught throw exact outcome: limits-uncaught-throw.
    let mut rt = fresh();
    let e = rt.error_new_from_str("boom");
    let _ = rt.throw_error(&e.message);
    assert_eq!(rt.status(), Status::Uncaught);
    assert_eq!(rt.message(), "boom");
    assert_eq!(
        rt.outcome_bytes(),
        br#"{"status":"UNCAUGHT","error":{"name":"Error","message":"boom"}}"#.to_vec()
    );
    assert_eq!(rt.finish().exit_code, 4);

    // finally runs even when a terminal limit is active
    let mut rt = Runtime::enter_with_limits(&region(1000, 1 << 20, 1000), u64::MAX, 1024).unwrap();
    let fin_ran = std::cell::Cell::new(false);
    let res: Result<(), TryOutcome> = rt.run_try_catch_finally(
        |rt| { rt.charge_cycles(2000); Ok::<(), ()>(()) },
        |_, _| Ok(()),
        |_rt| { fin_ran.set(true); },
    );
    assert!(fin_ran.get());
    assert_eq!(res, Err(TryOutcome::Terminal(Status::StepLimit)));
    assert_eq!(rt.status(), Status::StepLimit);
    assert_eq!(rt.message(), MSG_CYCLE_BUDGET);
}

#[test]
fn annex_c2_fault_table_messages_are_byte_exact() {
    assert_eq!(R01_MESSAGE, "shape mismatch: value does not conform to declared shape");
    assert_eq!(R02_MESSAGE, "array index out of bounds");
    assert_eq!(R03_MESSAGE, "string offset is not on a codepoint boundary");
    assert_eq!(R08_MESSAGE, "cyclic structure in JSON.stringify");
    assert_eq!(r09_message(1), "invalid JSON at offset 1");
    assert_eq!(r09_message(42), "invalid JSON at offset 42");
    assert_eq!(R17_MESSAGE, "slot argument is not JSON-shaped");
    assert_eq!(R21_MESSAGE, "JSON nesting depth exceeded");

    // R-17 uncaught outcome (limits-slot-arg-shape).
    let mut rt = fresh();
    let _ = rt.call_slot_literal("crypto.sha256", &[SlotArg::Null]);
    assert_eq!(rt.status(), Status::Uncaught);
    assert_eq!(rt.message(), "slot argument is not JSON-shaped");
    assert_eq!(
        rt.outcome_bytes(),
        br#"{"status":"UNCAUGHT","error":{"name":"Error","message":"slot argument is not JSON-shaped"}}"#.to_vec()
    );

    // R-01 uncaught exact outcome (limits-shape-mismatch).
    let mut rt = fresh();
    let inp = alloc(&mut rt, "{\"id\":\"x\"}");
    let _ = rt.json_parse(inp, &shape_id());
    assert_eq!(
        rt.outcome_bytes(),
        br#"{"status":"SHAPE_MISMATCH","error":{"name":"Error","message":"shape mismatch: value does not conform to declared shape"}}"#.to_vec()
    );
    assert_eq!(rt.finish().exit_code, 2);

    // R-09 uncaught exact outcome (limits-invalid-json).
    let mut rt = fresh();
    let inp = alloc(&mut rt, "{");
    let _ = rt.json_parse(inp, &shape_id());
    assert_eq!(
        rt.outcome_bytes(),
        br#"{"status":"UNCAUGHT","error":{"name":"Error","message":"invalid JSON at offset 1"}}"#.to_vec()
    );

    // R-08 and R-21 uncaught exact outcomes.
    let mut rt = fresh();
    let cyc = array_new(vec![]);
    array_push(&cyc, Value::Array(cyc.clone()));
    let _ = rt.json_stringify(&Value::Array(cyc));
    assert_eq!(
        rt.outcome_bytes(),
        br#"{"status":"UNCAUGHT","error":{"name":"Error","message":"cyclic structure in JSON.stringify"}}"#.to_vec()
    );
    let mut rt = fresh();
    let mut deep = array_new(vec![]);
    for _ in 0..65 { let b = array_new(vec![]); array_push(&b, Value::Array(deep)); deep = b; }
    let _ = rt.json_stringify(&Value::Array(deep));
    assert_eq!(
        rt.outcome_bytes(),
        br#"{"status":"UNCAUGHT","error":{"name":"Error","message":"JSON nesting depth exceeded"}}"#.to_vec()
    );
}

#[test]
fn reachable_terminal_limit_vectors_and_catchability_split() {
    // limits-step-limit
    let mut rt = Runtime::enter(&region(1000, 1 << 20, 1_000_000)).unwrap();
    while rt.charge_step() {}
    assert_eq!(rt.status(), Status::StepLimit);
    assert_eq!(rt.message(), "step limit exceeded");
    assert_eq!(rt.steps_used(), 1000);
    assert_eq!(
        rt.outcome_bytes(),
        br#"{"status":"STEP_LIMIT","error":{"name":"Error","message":"step limit exceeded"}}"#.to_vec()
    );
    assert_eq!(rt.finish().exit_code, 5);

    // limits-cycle-budget
    let mut rt = Runtime::enter(&region(1_000_000, 1 << 20, 1000)).unwrap();
    assert!(!rt.charge_cycles(1001));
    assert_eq!(rt.status(), Status::StepLimit);
    assert_eq!(rt.message(), "cycle budget exhausted");
    assert_eq!(
        rt.outcome_bytes(),
        br#"{"status":"STEP_LIMIT","error":{"name":"Error","message":"cycle budget exhausted"}}"#.to_vec()
    );

    // limits-memory-limit (run_memory_limit 1 MiB)
    let mut rt = Runtime::enter(&region(1_000_000, 1_048_576, 1_000_000)).unwrap();
    assert!(rt.allocate(2_000_000, 8).is_err());
    assert_eq!(rt.status(), Status::MemoryLimit);
    assert_eq!(rt.message(), "memory limit exceeded");
    assert_eq!(
        rt.outcome_bytes(),
        br#"{"status":"MEMORY_LIMIT","error":{"name":"Error","message":"memory limit exceeded"}}"#.to_vec()
    );
    let mut rt = Runtime::enter(&region(1_000_000, u64::MAX, 1_000_000)).unwrap();
    assert!(rt.allocate(u64::MAX, 8).is_err());
    assert_eq!(rt.status(), Status::MemoryLimit);
    assert_eq!(rt.message(), "allocation size overflow");
    assert_eq!(rt.finish().exit_code, 6);

    // limits-call-depth
    let mut rt = Runtime::enter_with_limits(&region(1_000_000, 1 << 20, 1_000_000), u64::MAX, 1024).unwrap();
    let mut depth = 0u32;
    while rt.enter_call_frame().is_ok() { depth += 1; if depth > 2000 { break; } }
    assert_eq!(depth, 1024);
    assert_eq!(rt.status(), Status::CallDepthLimit);
    assert_eq!(rt.message(), "call depth limit exceeded");
    assert_eq!(
        rt.outcome_bytes(),
        br#"{"status":"CALL_DEPTH_LIMIT","error":{"name":"Error","message":"call depth limit exceeded"}}"#.to_vec()
    );
    assert_eq!(rt.finish().exit_code, 7);

    // limits-output-cap
    let mut rt = Runtime::enter_with_limits(&region(1_000_000, 1 << 20, 1_000_000), 50, 1024).unwrap();
    let s = alloc(&mut rt, &"a".repeat(100));
    let _ = rt.output_write(s);
    assert_eq!(rt.status(), Status::OutputLimit);
    assert_eq!(rt.message(), "output limit exceeded");
    assert_eq!(
        rt.outcome_bytes(),
        br#"{"status":"OUTPUT_LIMIT","error":{"name":"Error","message":"output limit exceeded"}}"#.to_vec()
    );
    assert_eq!(rt.finish().exit_code, 8);

    // INTERNAL_FAULT exit code/outcome 9
    let mut rt = fresh();
    rt.trip_internal_fault();
    assert_eq!(rt.status(), Status::InternalFault);
    assert_eq!(rt.message(), "runtime internal fault");
    assert_eq!(rt.finish().exit_code, 9);

    // Catchability split: non-terminal faults are caught; terminal limits stay halted.
    let mut rt = fresh();
    let arr = array_new(vec![Value::Number(1.0)]);
    let r = rt.run_try(|rt| rt.array_set(&arr, 5, Value::Number(2.0)));
    assert!(matches!(r, Err(TryOutcome::Caught(_))));
    assert_eq!(rt.status(), Status::Ok);

    // terminal faults are never converted to caught errors
    for (status, trip) in [
        (Status::StepLimit, 0usize),
        (Status::MemoryLimit, 1),
        (Status::CallDepthLimit, 2),
        (Status::OutputLimit, 3),
        (Status::InternalFault, 4),
    ] {
        let mut rt = fresh();
        let r: Result<(), TryOutcome> = rt.run_try(|rt| {
            match trip {
                0 => rt.trip_step_limit(),
                1 => rt.trip_memory_limit(),
                2 => { rt.set_manifest_limits(u64::MAX, 0); let _ = rt.enter_call_frame(); }
                3 => rt.trip_output_limit(),
                _ => rt.trip_internal_fault(),
            }
            Ok::<(), ()>(())
        }).map_err(|e| e);
        assert_eq!(r, Err(TryOutcome::Terminal(status)), "trip {trip}");
        assert_eq!(rt.status(), status);
        assert!(rt.is_halted());
    }
}
