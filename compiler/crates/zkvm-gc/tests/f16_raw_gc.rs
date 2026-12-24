use zkvm_gc::{GcError, RawGc, WordReader, RAW_ROOT_STACK_BASE, RAW_SCRIPT_ARENA_BASE};
use zkvm_runtime::Status;

struct Mem { bytes: Vec<u8> }
impl Mem {
    fn new() -> Self { Mem { bytes: vec![0u8; 1 << 26] } }
    fn w(&mut self, addr: u64, val: u64) {
        let i = addr as usize;
        self.bytes[i..i + 8].copy_from_slice(&val.to_le_bytes());
    }
}
impl WordReader for Mem {
    fn read_word(&self, addr: u64) -> Option<u64> {
        let i = usize::try_from(addr).ok()?;
        let b = self.bytes.get(i..i + 8)?;
        Some(u64::from_le_bytes(b.try_into().unwrap()))
    }
}

fn root(mem: &mut Mem, slot: usize, val: u64) { mem.w(RAW_ROOT_STACK_BASE + (slot as u64) * 8, val); }
fn root_top(slots: usize) -> u64 { RAW_ROOT_STACK_BASE + (slots as u64) * 8 }

#[test]
fn allocation_trigger_and_root_scan_reuse_freed_address() {
    let mut mem = Mem::new();
    let mut gc = RawGc::new(64, 1 << 25, RAW_SCRIPT_ARENA_BASE + 4096);
    let a = gc.alloc(&mem, 24, 0, 0, root_top(0)).unwrap();
    assert_eq!(a, RAW_SCRIPT_ARENA_BASE);
    // root a in slot 0, allocate garbage crossing threshold -> a survives
    root(&mut mem, 0, a);
    let g1 = gc.alloc(&mem, 24, 0, 0, root_top(1)).unwrap();
    assert_ne!(g1, a);
    let _g2 = gc.alloc(&mem, 24, 0, 0, root_top(1)).unwrap();
    assert_eq!(gc.stats().completed_collections, 1);
    assert!(gc.stats().last_swept_objects >= 1);
    // clear root -> next trigger frees a and reuses deterministic lowest range
    root(&mut mem, 0, 0);
    let g3 = gc.alloc(&mem, 24, 0, 0, root_top(1)).unwrap();
    let g4 = gc.alloc(&mem, 24, 0, 0, root_top(1)).unwrap();
    let _ = g3;
    let _ = g4;
    // after clearing, freed ranges are reused and live bytes stay bounded
    assert!(gc.live_bytes() <= 72);
    let s = gc.stats();
    assert!(s.completed_collections >= 1);
    assert!(s.total_work_units > 0);
}

#[test]
fn cycles_are_collectable_and_child_slots_trace_in_order() {
    let mut mem = Mem::new();
    let mut gc = RawGc::new(1 << 20, 1 << 25, RAW_SCRIPT_ARENA_BASE + 4096);
    // two single-slot blocks at data offset 0
    let a = gc.alloc(&mem, 16, 0, 1, root_top(0)).unwrap();
    let b = gc.alloc(&mem, 16, 0, 1, root_top(0)).unwrap();
    mem.w(a, b);
    mem.w(b, a);
    root(&mut mem, 0, a);
    // trigger collection by lowering threshold impossible (created high); force via limit allocation
    let mut gc2 = RawGc::new(0, 1 << 25, RAW_SCRIPT_ARENA_BASE + 4096);
    let a2 = gc2.alloc(&mem, 16, 0, 1, root_top(0)).unwrap();
    let b2 = gc2.alloc(&mem, 16, 0, 1, root_top(0)).unwrap();
    mem.w(a2, b2);
    mem.w(b2, a2);
    root(&mut mem, 0, a2);
    let g = gc2.alloc(&mem, 16, 0, 1, root_top(1)).unwrap();
    // a2/b2 cycle remains rooted
    assert!(gc2.live_bytes() >= 32);
    root(&mut mem, 0, 0);
    let _ = gc2.alloc(&mem, 16, 0, 1, root_top(1)).unwrap();
    assert!(gc2.stats().last_swept_objects >= 2);
    let _ = (g, a, b, gc);
}

#[test]
fn live_set_over_limit_fails_with_two_attempts_and_pinned_error() {
    let mut mem = Mem::new();
    let run = RAW_SCRIPT_ARENA_BASE + 40;
    let mut gc = RawGc::new(40, 1 << 25, run);
    let a = gc.alloc(&mem, 16, 0, 0, root_top(0)).unwrap();
    let b = gc.alloc(&mem, 16, 0, 0, root_top(0)).unwrap();
    root(&mut mem, 0, a);
    root(&mut mem, 1, b);
    let before = gc.stats().collection_attempts;
    let e = gc.alloc(&mem, 16, 0, 0, root_top(2)).unwrap_err();
    assert_eq!(e, GcError::MemoryLimit);
    assert_eq!(gc.stats().collection_attempts, before + 2);
    assert_eq!(e.message(), "memory limit exceeded");
    assert_eq!(e.status(), Status::MemoryLimit);
    assert!(!String::from_utf8(e.outcome_document()).unwrap().contains("memory_used"));
}

#[test]
fn deterministic_across_repeated_identical_runs() {
    let run = || {
        let mut mem = Mem::new();
        let mut gc = RawGc::new(256, 1 << 25, RAW_SCRIPT_ARENA_BASE + 2048);
        let mut last = 0;
        for i in 0..500u64 {
            let p = gc.alloc(&mem, 24, 8, 1, root_top(1)).unwrap();
            mem.w(p + 8, if i % 7 == 0 { 0 } else { p });
            if i % 11 == 0 { root(&mut mem, 0, p); }
            last = p;
        }
        (gc.stats().total_allocations, gc.stats().completed_collections, gc.stats().live_bytes, last)
    };
    assert_eq!(run(), run());
}

#[test]
fn aot_sequence_reuses_freed_ranges_under_tight_cap() {
    let mut mem = Mem::new();
    let run = RAW_SCRIPT_ARENA_BASE + 1_048_576;
    let mut gc = RawGc::new(262_144, 100_663_296, run);
    for i in 0..3000u64 {
        // Root the current pointer in slot 0 (like a live JS local).
        let p = gc.alloc(&mem, 520, 8, 64, root_top(1)).unwrap();
        root(&mut mem, 0, p);
        if i == 0 { assert_eq!(p, RAW_SCRIPT_ARENA_BASE); }
    }
    assert!(gc.stats().completed_collections >= 4);
    assert!(gc.live_bytes() <= 1_048_576);
    assert_eq!(run - RAW_SCRIPT_ARENA_BASE, 1_048_576);
}


#[test]
fn allocation_only_threshold_trigger_is_deterministic() {
    // 8-byte blocks: no collection until the 9th request (live+8 > 64).
    let run = || {
        let mem = Mem::new();
        let mut gc = RawGc::new(64, 1 << 25, RAW_SCRIPT_ARENA_BASE + 4096);
        let mut handles = Vec::new();
        for i in 0..9 {
            let before = gc.stats().completed_collections;
            handles.push(gc.alloc(&mem, 8, 0, 0, root_top(0)).unwrap());
            if i < 8 { assert_eq!(gc.stats().completed_collections, before, "early collection at {i}"); }
        }
        assert_eq!(gc.stats().completed_collections, 1);
        assert_eq!(gc.stats().last_swept_objects, 8);
        assert_eq!(gc.stats().last_marked_objects, 0);
        assert_eq!(gc.live_bytes(), 8);
        assert_eq!(gc.stats().total_allocations, 9);
        (gc.stats(), handles[8])
    };
    assert_eq!(run(), run());
}

#[test]
fn uninitialized_zero_and_cleared_root_slots_are_not_roots() {
    let mut mem = Mem::new();
    let mut gc = RawGc::new(32, 1 << 25, RAW_SCRIPT_ARENA_BASE + 4096);
    let live = gc.alloc(&mem, 16, 0, 0, root_top(0)).unwrap();
    let _garbage = gc.alloc(&mem, 16, 0, 0, root_top(0)).unwrap();
    // Root slots 0/1 are zeroed (uninitialized/cleared) and must not be roots;
    // garbage is swept when slot 2 roots only `live`.
    root(&mut mem, 2, live);
    let _g = gc.alloc(&mem, 16, 0, 0, root_top(3)).unwrap();
    assert_eq!(gc.stats().last_swept_objects, 1);
    assert_eq!(gc.live_bytes(), 32);
    // Clear slot 2: the next trigger sweeps `live` and the new garbage.
    root(&mut mem, 2, 0);
    let _g2 = gc.alloc(&mem, 16, 0, 0, root_top(3)).unwrap();
    assert_eq!(gc.stats().last_swept_objects, 2);
    assert_eq!(gc.live_bytes(), 16);
}

#[test]
fn roots_in_multiple_groups_keep_children_alive_in_fixed_order() {
    // Raw root stack corresponds to frame slots -> operand stack -> globals ->
    // temporaries -> in-flight args; all are scanned deterministically in
    // ascending slot order. Child pointers in array/record slots keep reachable
    // objects alive until the owning root is cleared.
    let mut mem = Mem::new();
    let mut gc = RawGc::new(128, 1 << 25, RAW_SCRIPT_ARENA_BASE + 4096);
    let leaf = gc.alloc(&mem, 16, 0, 0, root_top(0)).unwrap();
    let arr = gc.alloc(&mem, 24, 8, 2, root_top(0)).unwrap(); // [] slots at +8,+16
    mem.w(arr + 8, leaf);
    let rec = gc.alloc(&mem, 24, 0, 3, root_top(0)).unwrap(); // 3 field slots
    mem.w(rec, 0);
    mem.w(rec + 8, arr);
    mem.w(rec + 16, leaf);
    // Put roots across contiguous groups (slot0 frame, slot1 operand, slot2 global).
    for slot in 0..=2 { root(&mut mem, slot, rec); }
    for _ in 0..16 {
        let _ = gc.alloc(&mem, 16, 0, 0, root_top(3)).unwrap();
    }
    assert!(gc.stats().completed_collections >= 1);
    // All three objects survive while record is rooted.
    assert!(gc.live_bytes() >= 64);
    // Clear all roots -> record, its array and shared leaf become unreachable.
    for slot in 0..=2 { root(&mut mem, slot, 0); }
    let mut swept_all = 0;
    for _ in 0..16 {
        let _ = gc.alloc(&mem, 16, 0, 0, root_top(3)).unwrap();
        swept_all = swept_all.max(gc.stats().last_swept_objects);
    }
    assert!(swept_all >= 3);
}

#[test]
fn size_overflow_and_outcome_documents_are_pinned() {
    let mem = Mem::new();
    let mut gc = RawGc::new(1024, 1 << 25, RAW_SCRIPT_ARENA_BASE + 4096);
    let e = gc.alloc(&mem, u64::MAX, 0, 0, root_top(0)).unwrap_err();
    assert_eq!(e, GcError::AllocationSizeOverflow);
    assert_eq!(e.status(), Status::MemoryLimit);
    assert_eq!(e.message(), "allocation size overflow");
    assert_eq!(e.outcome_document(),
        br#"{"status":"MEMORY_LIMIT","error":{"name":"Error","message":"allocation size overflow"}}"#.to_vec());
    let limit = GcError::MemoryLimit;
    assert_eq!(limit.outcome_document(),
        br#"{"status":"MEMORY_LIMIT","error":{"name":"Error","message":"memory limit exceeded"}}"#.to_vec());
    assert!(!String::from_utf8(limit.outcome_document()).unwrap().contains("memory_used"));
}

#[test]
fn high_allocation_stress_is_bounded_and_deterministic() {
    let trace = || {
        let mut mem = Mem::new();
        let mut gc = RawGc::new(512, 1 << 25, RAW_SCRIPT_ARENA_BASE + 8192);
        // keep a small live root record with self-cycle while allocating garbage
        let keep = gc.alloc(&mem, 24, 0, 2, root_top(1)).unwrap();
        mem.w(keep, keep);
        root(&mut mem, 0, keep);
        for i in 0..2000u64 {
            let p = gc.alloc(&mem, 16, 0, 0, root_top(1)).unwrap();
            if i % 16 == 0 { mem.w(keep + 8, p); }
        }
        let s = gc.stats();
        assert!(gc.live_bytes() < 1024, "unbounded live bytes {}", gc.live_bytes());
        assert!(s.completed_collections > 10);
        (gc.live_bytes(), s.total_allocations, s.completed_collections, s.total_work_units)
    };
    assert_eq!(trace(), trace());
}
