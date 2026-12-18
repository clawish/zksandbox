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
fn parses_input_region_and_copies_step0() {
    let mut r = region(b"ARTIFACT", b"hello", [0xab; 32], 100, 4096, 10000);
    let rt = Runtime::enter(&r).expect("entry");
    assert_eq!(rt.artifact(), b"ARTIFACT");
    assert_eq!(rt.input(), b"hello");
    assert_eq!(rt.seed(), &[0xab; 32]);
    assert_eq!(rt.seed_hex(), "ab".repeat(32));
    assert_eq!(rt.step_limit(), 100);
    assert_eq!(rt.run_memory_limit(), 4096);
    assert_eq!(rt.max_cycles(), 10000);
    assert_eq!(rt.status(), Status::Ok);
    assert_eq!(rt.memory().limit(), 4096);
    assert_eq!(rt.memory().heap_ptr(), HEAP_START);
    // Mutating the original input region after step 0 changes nothing in runtime state.
    for b in &mut r { *b = 0; }
    assert_eq!(rt.artifact(), b"ARTIFACT");
    assert_eq!(rt.input(), b"hello");
    assert_eq!(rt.seed(), &[0xab; 32]);
}

#[test]
fn malformed_sizes_rejected_deterministically() {
    assert_eq!(Step0::parse(&[]), Err(EntryError::TruncatedArtifactLength));
    assert_eq!(Step0::parse(&[0; 7]), Err(EntryError::TruncatedArtifactLength));
    // huge artifact length must not allocate; it is simply truncated
    let mut huge_art = 99u64.to_be_bytes().to_vec();
    huge_art.extend_from_slice(b"x");
    assert_eq!(Step0::parse(&huge_art), Err(EntryError::TruncatedArtifact));

    let mut r = region(b"a", b"b", [0; 32], 1, 2, 3);
    let good = r.clone();
    assert!(Step0::parse(&good).is_ok());
    // truncations at every prefix must fail
    for cut in 0..good.len() {
        assert!(Step0::parse(&good[..cut]).is_err(), "prefix {cut} accepted");
    }
    // trailing byte
    r.push(0);
    assert_eq!(Step0::parse(&r), Err(EntryError::TrailingBytes));
    // huge input length
    let mut bad_input = Vec::new();
    bad_input.extend_from_slice(&0u64.to_be_bytes());
    bad_input.extend_from_slice(&u64::MAX.to_be_bytes());
    bad_input.extend_from_slice(b"xx");
    assert_eq!(Step0::parse(&bad_input), Err(EntryError::TruncatedInput));
}

#[test]
fn heap_is_deterministic_and_enforces_limits_and_reserved_zero() {
    let r = region(b"a", b"b", [0; 32], 100, 2048, 1000);
    let mut rt = Runtime::enter(&r).unwrap();
    let p1 = rt.allocate(16, 8).unwrap();
    let p2 = rt.allocate(8, 8).unwrap();
    assert_eq!(p1, HEAP_START);
    assert_eq!(p2, HEAP_START + 16);
    assert!(p1 != 0 && p2 != 0);
    rt.memory_mut().write_bytes(p1, b"hello").unwrap();
    assert_eq!(rt.memory().read_bytes(p1, 5).unwrap(), b"hello");
    // uninitialized area reads zero deterministically
    assert_eq!(rt.memory().read_bytes(p2, 4).unwrap(), vec![0, 0, 0, 0]);
    // address 0 is reserved
    assert_eq!(rt.memory().read_u8(0), Err(MemoryError::ReservedAddress));
    assert_eq!(rt.memory_mut().write_u8(0, 1), Err(MemoryError::ReservedAddress));
    // limit exceeded -> MEMORY_LIMIT / memory limit exceeded
    assert!(rt.allocate(2048, 8).is_err());
    assert_eq!(rt.status(), Status::MemoryLimit);
    assert_eq!(rt.message(), MSG_MEMORY_LIMIT);
    assert_eq!(rt.outcome_bytes(),
        br#"{"status":"MEMORY_LIMIT","error":{"name":"Error","message":"memory limit exceeded"}}"#.to_vec());

    // allocation size arithmetic overflow -> MEMORY_LIMIT / allocation size overflow
    let r = region(b"a", b"b", [0; 32], 100, u64::MAX, 1000);
    let mut rt = Runtime::enter(&r).unwrap();
    let alloc_big = rt.allocate(u64::MAX, 8);
    // heap 1024 + u64::MAX overflows first; must report allocation size overflow
    assert!(alloc_big.is_err());
    assert_eq!(rt.status(), Status::MemoryLimit);
    assert_eq!(rt.message(), MSG_ALLOC_SIZE_OVERFLOW);
    assert_eq!(rt.outcome_bytes(),
        br#"{"status":"MEMORY_LIMIT","error":{"name":"Error","message":"allocation size overflow"}}"#.to_vec());
}

#[test]
fn step_and_cycle_meters_halt_with_pinned_outcomes() {
    let r = region(b"a", b"b", [0; 32], 3, 4096, 100);
    let mut rt = Runtime::enter(&r).unwrap();
    assert!(rt.charge_step());
    assert!(rt.charge_step());
    assert!(rt.charge_step());
    assert_eq!(rt.steps_used(), 3);
    assert!(!rt.charge_step());
    assert_eq!(rt.status(), Status::StepLimit);
    assert_eq!(rt.steps_used(), 3);
    assert_eq!(rt.message(), MSG_STEP_LIMIT);
    assert_eq!(rt.outcome_bytes(),
        br#"{"status":"STEP_LIMIT","error":{"name":"Error","message":"step limit exceeded"}}"#.to_vec());

    let r = region(b"a", b"b", [0; 32], 100, 4096, 100);
    let mut rt = Runtime::enter(&r).unwrap();
    assert!(rt.charge_cycles(40));
    assert!(rt.charge_cycles(40));
    assert_eq!(rt.cycles_used(), 80);
    assert!(!rt.charge_cycles(21));
    assert_eq!(rt.cycles_used(), 80);
    assert_eq!(rt.status(), Status::StepLimit);
    assert_eq!(rt.message(), MSG_CYCLE_BUDGET);
    assert_eq!(rt.outcome_bytes(),
        br#"{"status":"STEP_LIMIT","error":{"name":"Error","message":"cycle budget exhausted"}}"#.to_vec());

    // pinned op table is conservative against measured precompiles/softfloat
    assert!(cycle_cost("i64.mul") >= 230);
    assert!(cycle_cost("i64.div_s") >= 779);
    assert!(cycle_cost("f64.add") >= 1688);
    assert_eq!(cycle_cost("not-an-op"), DEFAULT_CYCLE_COST);

    let r = region(b"a", b"b", [0; 32], 100, 4096, 100);
    let mut rt = Runtime::enter(&r).unwrap();
    assert!(!rt.charge_op("i64.div_s"));
    assert_eq!(rt.message(), MSG_CYCLE_BUDGET);
}

#[test]
fn all_statuses_and_outcome_documents_are_exact() {
    let names = ["OK","ARRAY_BOUNDS","SHAPE_MISMATCH","STRING_BOUNDARY","UNCAUGHT",
                 "STEP_LIMIT","MEMORY_LIMIT","CALL_DEPTH_LIMIT","OUTPUT_LIMIT","INTERNAL_FAULT"];
    for (i, s) in Status::ALL.iter().enumerate() {
        assert_eq!(s.name(), names[i]);
        assert_eq!(s.exit_code(), i as u64);
        assert_eq!(Status::from_exit_code(i as u64), Some(*s));
        assert_eq!(s.is_catchable(), matches!(s, Status::ArrayBounds | Status::ShapeMismatch | Status::StringBoundary));
    }
    assert_eq!(Status::from_exit_code(10), None);
    let cases = [
        (Status::ArrayBounds, MSG_ARRAY_BOUNDS, br#"{"status":"ARRAY_BOUNDS","error":{"name":"Error","message":"array index out of bounds"}}"#.as_slice()),
        (Status::ShapeMismatch, MSG_SHAPE_MISMATCH, br#"{"status":"SHAPE_MISMATCH","error":{"name":"Error","message":"shape mismatch: value does not conform to declared shape"}}"#.as_slice()),
        (Status::StringBoundary, MSG_STRING_BOUNDARY, br#"{"status":"STRING_BOUNDARY","error":{"name":"Error","message":"string offset is not on a codepoint boundary"}}"#.as_slice()),
        (Status::Uncaught, "boom", br#"{"status":"UNCAUGHT","error":{"name":"Error","message":"boom"}}"#.as_slice()),
        (Status::CallDepthLimit, MSG_CALL_DEPTH_LIMIT, br#"{"status":"CALL_DEPTH_LIMIT","error":{"name":"Error","message":"call depth limit exceeded"}}"#.as_slice()),
        (Status::OutputLimit, MSG_OUTPUT_LIMIT, br#"{"status":"OUTPUT_LIMIT","error":{"name":"Error","message":"output limit exceeded"}}"#.as_slice()),
        (Status::InternalFault, MSG_INTERNAL_FAULT, br#"{"status":"INTERNAL_FAULT","error":{"name":"Error","message":"runtime internal fault"}}"#.as_slice()),
    ];
    for (st, msg, want) in cases {
        assert_eq!(outcome_document(st, msg), want.to_vec(), "outcome for {st:?}");
    }
    // JSON escaping of quotes/backslash/control/non-ASCII (raw UTF-8)
    let doc = outcome_document(Status::Uncaught, "a\"b\\c\n\u{1}é");
    let want = "{\"status\":\"UNCAUGHT\",\"error\":{\"name\":\"Error\",\"message\":\"a\\\"b\\\\c\\n\\u0001é\"}}";
    assert_eq!(doc, want.as_bytes().to_vec());

    // catchable fault outcome via Runtime::halt
    let r = region(b"a", b"b", [0; 32], 10, 4096, 100);
    let mut rt = Runtime::enter(&r).unwrap();
    rt.halt(Status::ArrayBounds, MSG_ARRAY_BOUNDS);
    assert_eq!(rt.outcome_bytes(),
        br#"{"status":"ARRAY_BOUNDS","error":{"name":"Error","message":"array index out of bounds"}}"#.to_vec());
    assert_eq!(rt.finish().exit_code, 1);
}
