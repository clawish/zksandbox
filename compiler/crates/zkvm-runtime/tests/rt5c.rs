mod support;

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

#[test]
fn caught_limit_vectors_produce_expected_ok_outputs() {
    let caught: Vec<_> = support::vectors_in_class("limits")
        .into_iter()
        .filter(|v| v.expected_status == "OK")
        .collect();
    assert_eq!(caught.len(), 4);
    for v in caught {
        let rt = support::execute_vector(v);
        support::assert_runtime(v, &rt);
    }
}

#[test]
fn error_constructor_throw_try_catch_finally_control() {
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


}

#[test]
fn internal_fault_and_catchability_split_api_only() {
    // INTERNAL_FAULT exit code/outcome 9 (no vector covers it).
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
