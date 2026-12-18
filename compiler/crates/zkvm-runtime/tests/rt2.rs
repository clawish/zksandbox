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
fn read_input_and_seed_are_runtime_memory_strings_and_idempotent() {
    let r = region(b"art", b"hello input", [0xab; 32], 100, 4096, 10000);
    let mut rt = Runtime::enter(&r).unwrap();
    let a = rt.read_input().unwrap();
    let b = rt.read_input().unwrap();
    assert!(a.ptr >= HEAP_START && b.ptr >= HEAP_START);
    assert_eq!(rt.read_string(a).unwrap(), b"hello input");
    assert_eq!(rt.read_string(b).unwrap(), b"hello input");
    // string is also materialized in runtime memory layout [u32 len][bytes]
    assert_eq!(rt.memory().read_bytes(a.ptr, 4).unwrap(), 11u32.to_le_bytes().to_vec());
    assert_eq!(rt.memory().read_bytes(a.ptr + 4, 11).unwrap(), b"hello input");

    let s1 = rt.__seed().unwrap();
    let s2 = rt.__seed().unwrap();
    let want = "ab".repeat(32);
    assert_eq!(rt.read_string(s1).unwrap(), want.as_bytes());
    assert_eq!(rt.read_string(s2).unwrap(), want.as_bytes());
}

#[test]
fn slot_output_order_and_sha256_abc_match_vectors() {
    let r = region(b"art", b"", [0; 32], 100, 65536, 100000);
    let mut rt = Runtime::enter(&r).unwrap();
    // slot-output-order: "first " then "second"
    let a = rt.alloc_string(b"first ").unwrap();
    let b = rt.alloc_string(b"second").unwrap();
    assert_eq!(rt.call_slot_literal("output.write", &[SlotArg::Str(a)]), Ok(SlotReturn::Undefined));
    assert_eq!(rt.call_slot_literal("output.write", &[SlotArg::Str(b)]), Ok(SlotReturn::Undefined));
    assert_eq!(rt.output(), b"first second");
    assert_eq!(rt.status(), Status::Ok);

    // slot-sha256-abc
    let r = region(b"art", b"", [0; 32], 100, 65536, 100000);
    let mut rt = Runtime::enter(&r).unwrap();
    let abc = rt.alloc_string(b"abc").unwrap();
    let ret = rt.call_slot_literal("crypto.sha256", &[SlotArg::Str(abc)]).unwrap();
    let SlotReturn::Str(digest) = ret else { panic!("sha returns string") };
    let hex = String::from_utf8(rt.read_string(digest).unwrap()).unwrap();
    assert_eq!(hex, "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    assert_eq!(rt.call_slot_literal("output.write", &[SlotArg::Str(digest)]), Ok(SlotReturn::Undefined));
    assert_eq!(rt.output(), hex.as_bytes());
    // pure slot did not alter output before the explicit write
    assert!(rt.memory().read_bytes(digest.ptr, 4).unwrap() == 64u32.to_le_bytes().to_vec());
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
fn slot_arg_shape_fault_r17_is_byte_exact_and_unknown_slot_rejected() {
    let r = region(b"art", b"", [0; 32], 100, 4096, 10000);
    let mut rt = Runtime::enter(&r).unwrap();
    assert_eq!(rt.call_slot_literal("nope", &[]), Err(SlotError::UnknownSlot));
    assert_eq!(rt.status(), Status::Ok);

    // NaN is not JSON-shaped
    assert_eq!(rt.call_slot_literal("crypto.sha256", &[SlotArg::Number(f64::NAN)]), Err(SlotError::ArgNotJsonShaped));
    assert_eq!(rt.status(), Status::Uncaught);
    assert_eq!(rt.message(), MSG_R17);
    assert_eq!(rt.outcome_bytes(),
        br#"{"status":"UNCAUGHT","error":{"name":"Error","message":"slot argument is not JSON-shaped"}}"#.to_vec());

    // wrong arg type (undefined/null for output.write) also faults R-17
    let r = region(b"art", b"", [0; 32], 100, 4096, 10000);
    let mut rt = Runtime::enter(&r).unwrap();
    assert_eq!(rt.call_slot_literal("output.write", &[SlotArg::Null]), Err(SlotError::ArgNotJsonShaped));
    assert_eq!(rt.outcome_bytes(),
        br#"{"status":"UNCAUGHT","error":{"name":"Error","message":"slot argument is not JSON-shaped"}}"#.to_vec());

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
    let r = region(b"art", b"", [0xab; 32], 100, 4096, 10000);
    let mut rt = Runtime::enter(&r).unwrap();
    let s1 = rt.__seed().unwrap();
    let s2 = rt.__seed().unwrap();
    let a = String::from_utf8(rt.read_string(s1).unwrap()).unwrap();
    let b = String::from_utf8(rt.read_string(s2).unwrap()).unwrap();
    assert_eq!(format!("{a}|{b}"), {
        let h = "ab".repeat(32);
        format!("{h}|{h}")
    });
}
