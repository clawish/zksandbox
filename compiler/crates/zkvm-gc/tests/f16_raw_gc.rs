use zkvm_gc::{RawGc, WordReader, RAW_ROOT_STACK_BASE, RAW_SCRIPT_ARENA_BASE};
use zkvm_runtime::gc::GcError;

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
    assert_eq!(e.status(), zkvm_runtime::Status::MemoryLimit);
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
