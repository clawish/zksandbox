use zkvm_runtime::gc::*;
use zkvm_runtime::{Status, MSG_ALLOC_SIZE_OVERFLOW, MSG_MEMORY_LIMIT};

fn cfg(threshold: u64, max_image: u64, run_limit: u64) -> GcConfig {
    GcConfig::new(threshold, max_image, run_limit)
}
fn sref(n: u32) -> GcVal { GcVal::Str(GcRef(n)) }
fn aref(n: u32) -> GcVal { GcVal::Array(GcRef(n)) }
fn rref(n: u32) -> GcVal { GcVal::Record(GcRef(n)) }

#[test]
fn allocation_only_threshold_trigger_and_deterministic_stats() {
    // 4-byte string -> align8(4 + 4) = 8 bytes. threshold 64 -> collects on
    // the 9th 8-byte allocation (prospective 72 > 64), never before.
    let run = || {
        let mut h = GcHeap::new(cfg(64, 4096, 1024));
        let roots = Roots::new();
        let mut handles = Vec::new();
        for i in 0..9 {
            let before = h.stats().completed_collections;
            handles.push(h.alloc_string(&roots, b"abcd").unwrap());
            if i < 8 {
                assert_eq!(h.stats().completed_collections, before, "early collection at alloc {i}");
            }
        }
        // First 8 are garbage; the 9th allocation triggered collection before
        // allocating itself, so only the final string is live.
        assert_eq!(h.stats().completed_collections, 1);
        assert_eq!(h.stats().last_swept_objects, 8);
        assert_eq!(h.stats().last_marked_objects, 0);
        assert_eq!(h.live_bytes(), 8);
        assert_eq!(h.string_bytes(handles[8]).unwrap(), b"abcd");
        assert_eq!(h.stats().total_allocations, 9);
        assert!(h.stats().total_work_units > 0);
        // no wall-clock/host trigger: stats are same every run
        (h.stats(), h.string_bytes(handles[8]).unwrap().to_vec())
    };
    let a = run();
    let b = run();
    assert_eq!(a, b);
}

#[test]
fn exact_roots_keep_objects_alive_and_cleared_slots_do_not() {
    let mut h = GcHeap::new(cfg(48, 4096, 1024));
    let mut roots = Roots::new();
    roots.push_frames(2);
    roots.push_operand(GcVal::Bool(true));
    let frame_s = h.alloc_string(&roots, b"frame").unwrap(); // 8 bytes (4+5=9 -> 16) actually align8(9)=16
    let temp_s = h.alloc_string(&roots, b"temp").unwrap();
    let arg_s = h.alloc_string(&roots, b"arg").unwrap();
    let global_s = h.alloc_string(&roots, b"global").unwrap();
    roots.set_frame_slot(0, Some(sref(frame_s.0)));
    roots.clear_frame_slot(1); // uninitialized frame slot stays None
    roots.push_temporary(sref(temp_s.0));
    roots.push_builtin_arg(sref(arg_s.0));
    roots.set_global(0, Some(sref(global_s.0)));
    // garbage allocations push over threshold and collect
    for _ in 0..8 {
        let _ = h.alloc_string(&roots, b"garbage!").unwrap();
    }
    assert!(h.stats().completed_collections >= 1);
    // all four rooted objects survive and remain readable
    assert_eq!(h.string_bytes(frame_s).unwrap(), b"frame");
    assert_eq!(h.string_bytes(temp_s).unwrap(), b"temp");
    assert_eq!(h.string_bytes(arg_s).unwrap(), b"arg");
    assert_eq!(h.string_bytes(global_s).unwrap(), b"global");
    // pop cleared temporaries/args and clear globals; then collection sweeps
    assert!(roots.pop_temporary().is_some());
    assert!(roots.pop_builtin_arg().is_some());
    roots.set_global(0, None);
    // collect via trigger
    let mut max_swept = 0;
    for _ in 0..8 {
        let _ = h.alloc_string(&roots, b"garbage!").unwrap();
        max_swept = max_swept.max(h.stats().last_swept_objects);
    }
    assert!(max_swept >= 3, "popped/cleared roots must not pin objects: swept={max_swept}");
    assert_eq!(h.string_bytes(frame_s).unwrap(), b"frame");
    // frame slot remains; popped temp/arg/global should not be live; checking
    // them directly would be an internal fault only if accessed as object.
    assert_eq!(h.stats().live_objects >= 1, true);
}

#[test]
fn reachable_and_unreachable_cycles_are_collectable() {
    let mut h = GcHeap::new(cfg(64, 8192, 4096));
    let mut roots = Roots::new();
    roots.push_frames(1);
    let a = h.alloc_array(&roots, vec![GcVal::Null, GcVal::Null], 2).unwrap();
    let b = h.alloc_array(&roots, vec![GcVal::Null, GcVal::Null], 2).unwrap();
    h.array_set(a, 0, aref(b.0)).unwrap();
    h.array_set(b, 0, aref(a.0)).unwrap();
    let cycle_s = h.alloc_string(&roots, b"cycle").unwrap();
    h.array_set(a, 1, sref(cycle_s.0)).unwrap();
    roots.set_frame_slot(0, Some(aref(a.0)));

    // Trigger collections while a->b->a is rooted: cycle must survive.
    for _ in 0..12 { let _ = h.alloc_string(&roots, b"garbage!").unwrap(); }
    assert_eq!(h.array_len(a).unwrap(), 2);
    match h.array_get(a, 0).unwrap() { GcVal::Array(r) => assert_eq!(r, b), _ => panic!() }
    assert_eq!(h.string_bytes(match h.array_get(a, 1).unwrap() { GcVal::Str(r) => r, _ => panic!() }).unwrap(), b"cycle");

    // Unroot both directions (a still held only by b; b not rooted): the whole
    // cycle and its string become garbage and the next trigger sweeps them.
    roots.clear_frame_slot(0);
    let mut swept = 0;
    for _ in 0..16 {
        let _ = h.alloc_string(&roots, b"garbage!").unwrap();
        swept = swept.max(h.stats().last_swept_objects);
    }
    assert!(swept >= 3, "unreachable cycle not collected: {swept}");
}

#[test]
fn records_and_nested_values_are_traced_in_field_order() {
    let mut h = GcHeap::new(cfg(96, 8192, 4096));
    let mut roots = Roots::new();
    let leaf = h.alloc_string(&roots, b"leaf").unwrap();
    let arr = h.alloc_array(&roots, vec![sref(leaf.0)], 3).unwrap();
    let rec = h.alloc_record(&roots, vec![
        (b"a".to_vec(), GcVal::Number(1.0)),
        (b"b".to_vec(), aref(arr.0)),
        (b"c".to_vec(), sref(leaf.0)),
    ]).unwrap();
    roots.set_global(0, Some(rref(rec.0)));
    for _ in 0..16 { let _ = h.alloc_string(&roots, b"garbage!").unwrap(); }
    assert_eq!(h.record_get(rec, b"a").unwrap(), Some(GcVal::Number(1.0)));
    assert_eq!(h.record_get(rec, b"c").unwrap(), Some(sref(leaf.0)));
    let b = h.record_get(rec, b"b").unwrap().unwrap();
    let GcVal::Array(ar) = b else { panic!() };
    assert_eq!(h.array_get(ar, 0).unwrap(), sref(leaf.0));
    assert_eq!(h.array_capacity(ar).unwrap(), 3);
}

/// No-GC reference: identical object sizes, bump-only allocation, no
/// collection, same ceiling. It fails at the first allocation whose
/// `live + requested > run_memory_limit`.
struct NoGcReference { live: u64, limit: u64, allocs: u64 }
impl NoGcReference {
    fn try_alloc(&mut self, size: u64) -> bool {
        if self.live + size > self.limit { return false; }
        self.live += size;
        self.allocs += 1;
        true
    }
}

#[test]
fn live_set_over_limit_fails_at_same_allocation_as_no_gc_reference() {
    // Root array holds 4 string slots (cap 4 -> size 8 + 32 = 40).
    // Each child string is 4 bytes -> align8(8) = 8 bytes.
    // run limit 72: root 40 + 4*8 = 72 fits; the 5th child (8) fails.
    // threshold=limit=72 => over-threshold attempt plus pre-MEMORY_LIMIT retry.
    let limit = 72;
    let mut h = GcHeap::new(cfg(limit, 1024, limit));
    let mut roots = Roots::new();
    let root = h.alloc_array(&roots, vec![GcVal::Null; 4], 4).unwrap();
    roots.set_global(0, Some(aref(root.0)));
    let mut refh = NoGcReference { live: 40, limit, allocs: 1 };
    for i in 0..4 {
        let s = h.alloc_string(&roots, b"test").unwrap();
        assert!(refh.try_alloc(8));
        h.array_set(root, i, sref(s.0)).unwrap();
    }
    assert_eq!(h.live_bytes(), 72);
    assert_eq!(refh.allocs, 5);
    let attempts_before = h.stats().collection_attempts;
    let err = h.alloc_string(&roots, b"test").unwrap_err();
    assert_eq!(err, GcError::MemoryLimit);
    assert!(!refh.try_alloc(8));
    assert_eq!(refh.allocs, 5);
    // At the same allocation ordinal (6th attempt, 5 successes) both fail.
    assert_eq!(h.stats().total_allocations, 5);
    assert_eq!(h.stats().collection_attempts, attempts_before + 2,
        "expected threshold attempt + pre-MEMORY_LIMIT retry");
    // outcome unchanged and no memory_used
    assert_eq!(err.outcome_document(), br#"{"status":"MEMORY_LIMIT","error":{"name":"Error","message":"memory limit exceeded"}}"#.to_vec());
    assert_eq!(err.status(), Status::MemoryLimit);
    assert_eq!(err.message(), MSG_MEMORY_LIMIT);
    assert!(!String::from_utf8(err.outcome_document()).unwrap().contains("memory_used"));
}

#[test]
fn size_overflow_and_outcome_documents_are_pinned() {
    let err = GcError::AllocationSizeOverflow;
    assert_eq!(err.status(), Status::MemoryLimit);
    assert_eq!(err.message(), MSG_ALLOC_SIZE_OVERFLOW);
    assert_eq!(err.outcome_document(),
        br#"{"status":"MEMORY_LIMIT","error":{"name":"Error","message":"allocation size overflow"}}"#.to_vec());
    assert!(!String::from_utf8(err.outcome_document()).unwrap().contains("memory_used"));
    // threshold 0 is not constructible via registry; direct config still
    // behaves allocation-only and collects before every allocation.
    let mut h = GcHeap::new(cfg(0, 1024, 512));
    let roots = Roots::new();
    let _ = h.alloc_string(&roots, b"x").unwrap();
    assert_eq!(h.stats().completed_collections, 1);
}

#[test]
fn high_allocation_stress_is_bounded_and_deterministic() {
    let trace = || {
        let mut h = GcHeap::new(cfg(512, 16384, 8192));
        let mut roots = Roots::new();
        roots.push_frames(2);
        let mut out = Vec::new();
        // Keep one small root array; generate lots of garbage each iteration.
        let keep = h.alloc_array(&roots, vec![GcVal::Null; 4], 4).unwrap();
        roots.set_frame_slot(0, Some(aref(keep.0)));
        for i in 0..2000u32 {
            let s = h.alloc_string(&roots, b"iteration").unwrap();
            let garbage_arr = h.alloc_array(&roots, vec![sref(s.0); 4], 4).unwrap();
            // drop garbage_arr; every 16 iterations retain a string in keep[0]
            if i % 16 == 0 {
                h.array_set(keep, 0, sref(s.0)).unwrap();
                h.array_set(keep, 1, aref(keep.0)).unwrap(); // self cycle in live root
            }
            let _ = garbage_arr;
        }
        let kept = match h.array_get(keep, 0).unwrap() { GcVal::Str(r) => h.string_bytes(r).unwrap().to_vec(), _ => panic!() };
        out.extend_from_slice(&kept);
        out.extend_from_slice(format!("|{}|{}|{}", h.stats().live_bytes, h.stats().completed_collections, h.stats().last_work_units).as_bytes());
        // live bytes must be bounded by a small multiple of the threshold/slots,
        // not proportional to 2000 iterations (~16+16 bytes each).
        assert!(h.stats().live_bytes < 640, "unbounded live bytes {}", h.stats().live_bytes);
        assert!(h.stats().completed_collections > 10);
        (out, h.stats().total_allocations, h.stats().total_work_units)
    };
    let a = trace();
    let b = trace();
    assert_eq!(a, b);
}
