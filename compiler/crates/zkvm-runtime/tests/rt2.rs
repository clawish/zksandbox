mod support;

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

#[test]
fn read_input_and_seed_api_units_with_synthetic_values() {
    let r = region(b"art", b"api input", [0x5a; 32], 100, 4096, 10000);
    let mut rt = Runtime::enter(&r).unwrap();
    let a = rt.read_input().unwrap();
    let b = rt.read_input().unwrap();
    assert!(a.ptr >= HEAP_START && b.ptr >= HEAP_START);
    assert_eq!(rt.read_string(a).unwrap(), b"api input");
    assert_eq!(rt.read_string(b).unwrap(), b"api input");
    assert_eq!(rt.memory().read_bytes(a.ptr, 4).unwrap(), 9u32.to_le_bytes().to_vec());
    assert_eq!(rt.memory().read_bytes(a.ptr + 4, 9).unwrap(), b"api input");
    let s1 = rt.__seed().unwrap();
    let s2 = rt.__seed().unwrap();
    let want = "5a".repeat(32);
    assert_eq!(rt.read_string(s1).unwrap(), want.as_bytes());
    assert_eq!(rt.read_string(s2).unwrap(), want.as_bytes());
}

#[test]
fn slot_output_order_and_sha256_abc_match_vectors() {
    for v in [
        support::vector("slot", "slot-output-order"),
        support::vector("slot", "slot-sha256-abc"),
    ] {
        let rt = support::execute_vector(v);
        support::assert_runtime(v, &rt);
    }
}

#[test]
fn outbound_requests_append_in_order_with_canonical_json() {
    let r = region(b"art", b"", [0; 32], 100, 65536, 100000);
    let mut rt = Runtime::enter(&r).unwrap();
    let v = rt.alloc_string(b"x").unwrap();
    let obj1 = SlotArg::Object(vec![
        (b"b".to_vec(), SlotArg::Number(2.0)),
        (b"a".to_vec(), SlotArg::Str(v)),
    ]);
    let obj2 = SlotArg::Object(vec![(b"id".to_vec(), SlotArg::Number(7.0))]);
    assert_eq!(rt.call_slot_literal("outbound.request", &[obj1]), Ok(SlotReturn::Undefined));
    assert_eq!(rt.call_slot_literal("outbound.request", &[obj2]), Ok(SlotReturn::Undefined));
    assert_eq!(rt.outbound_requests(), &[
        br#"{"b":2,"a":"x"}"#.to_vec(),
        br#"{"id":7}"#.to_vec(),
    ]);
    // integer-like keys sort first in numeric order, then creation order
    let obj3 = SlotArg::Object(vec![
        (b"b".to_vec(), SlotArg::Number(1.0)),
        (b"10".to_vec(), SlotArg::Number(2.0)),
        (b"2".to_vec(), SlotArg::Number(3.0)),
        (b"a".to_vec(), SlotArg::Number(4.0)),
    ]);
    rt.call_slot_literal("outbound.request", &[obj3]).unwrap();
    assert_eq!(rt.outbound_requests()[2], br#"{"2":3,"10":2,"b":1,"a":4}"#.to_vec());
}

#[test]
fn json_number_serialization_exact_annex_a3_fastpath_and_fallback() {
    let r = region(b"art", b"", [0; 32], 100, 65536, 100000);
    let mut rt = Runtime::enter(&r).unwrap();
    let obj = SlotArg::Object(vec![
        (b"i".to_vec(), SlotArg::Number(2.0)),
        (b"nz".to_vec(), SlotArg::Number(-0.0)),
        (b"big".to_vec(), SlotArg::Number(9007199254740992.0)),
        (b"exp".to_vec(), SlotArg::Number(1e21)),
        (b"frac".to_vec(), SlotArg::Number(0.1)),
        (b"neg".to_vec(), SlotArg::Number(-2.5)),
        (b"tiny".to_vec(), SlotArg::Number(5e-324)),
        (b"max".to_vec(), SlotArg::Number(f64::MAX)),
    ]);
    rt.call_slot_literal("outbound.request", &[obj]).unwrap();
    assert_eq!(rt.outbound_requests(), &[
        br#"{"i":2,"nz":0,"big":9007199254740992,"exp":1e+21,"frac":0.1,"neg":-2.5,"tiny":5e-324,"max":1.7976931348623157e+308}"#.to_vec(),
    ]);
}

#[test]
fn slot_arg_shape_fault_r17_is_byte_exact_and_unknown_slot_rejected() {
    let r = region(b"art", b"", [0; 32], 100, 4096, 10000);
    let mut rt = Runtime::enter(&r).unwrap();
    assert_eq!(rt.call_slot_literal("nope", &[]), Err(SlotError::UnknownSlot));
    assert_eq!(rt.status(), Status::Ok);

    // NaN is not JSON-shaped
    assert_eq!(rt.call_slot_literal("crypto.sha256", &[SlotArg::Number(f64::NAN)]), Err(SlotError::ArgNotJsonShaped));
    assert_eq!(rt.status(), Status::Uncaught);
    assert_eq!(rt.message(), MSG_R17);
    assert_eq!(rt.outcome_bytes(), outcome_document(Status::Uncaught, MSG_R17));

    // wrong arg type (undefined/null for output.write) also faults R-17
    let r = region(b"art", b"", [0; 32], 100, 4096, 10000);
    let mut rt = Runtime::enter(&r).unwrap();
    assert_eq!(rt.call_slot_literal("output.write", &[SlotArg::Null]), Err(SlotError::ArgNotJsonShaped));
    assert_eq!(rt.outcome_bytes(), outcome_document(Status::Uncaught, MSG_R17));

    // outbound.request requires an object argument
    let r = region(b"art", b"", [0; 32], 100, 4096, 10000);
    let mut rt = Runtime::enter(&r).unwrap();
    let v = rt.alloc_string(b"x").unwrap();
    assert_eq!(rt.call_slot_literal("outbound.request", &[SlotArg::Str(v)]), Err(SlotError::ArgNotJsonShaped));
    assert_eq!(rt.status(), Status::Uncaught);
}

#[test]
fn slot_name_literal_table_is_closed_and_seed_vector_concatenation() {
    assert_eq!(SlotName::from_literal("output.write"), Some(SlotName::OutputWrite));
    assert_eq!(SlotName::from_literal("crypto.sha256"), Some(SlotName::CryptoSha256));
    assert_eq!(SlotName::from_literal("outbound.request"), Some(SlotName::OutboundRequest));
    for other in ["readInput", "__seed", "outbound.request ", "OUTPUT.WRITE", ""] {
        assert_eq!(SlotName::from_literal(other), None);
    }
    let r = region(b"art", b"", [0x7c; 32], 100, 4096, 10000);
    let mut rt = Runtime::enter(&r).unwrap();
    let s1 = rt.__seed().unwrap();
    let s2 = rt.__seed().unwrap();
    let a = String::from_utf8(rt.read_string(s1).unwrap()).unwrap();
    let b = String::from_utf8(rt.read_string(s2).unwrap()).unwrap();
    assert_eq!(format!("{a}|{b}"), {
        let h = "7c".repeat(32);
        format!("{h}|{h}")
    });
}
