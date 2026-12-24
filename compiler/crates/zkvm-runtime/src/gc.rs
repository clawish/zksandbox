//! F-16 — deterministic GC (`zkvm-runtime-ms-v1`).
//!
//! Normative requirements: `spec/zksandbox.md` §9.2.2 and
//! `spec/language/js.md` §11.5 (Annex D.5). The collector is a pinned
//! mark-sweep collector over the runtime's value heap. This module owns the
//! roots contract, allocation-only trigger policy and (F-16b) the collector.
//!
//! No guest step/cycle meter is exposed: collector work is ordinary trace work
//! reflected in the padded `T`; `memory_used` never enters a receipt.

use alloc::vec::Vec;

/// Pinned collector id recorded in `allocator.gc` (`IO-B11`).
pub const GC_COLLECTOR_ID: &str = "zkvm-runtime-ms-v1";

/// 1-based handle into the runtime value heap. `0` is the null/absent handle
/// and never names a live object.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct GcRef(pub u32);

impl GcRef {
    pub const NONE: GcRef = GcRef(0);
    pub fn is_none(self) -> bool { self.0 == 0 }
}

/// Runtime value stored in a GC-visible location (root slot, array element or
/// record field). Primitive values never own heap objects by pointer.
#[derive(Clone, Debug, PartialEq)]
pub enum GcVal {
    Undefined,
    Null,
    Bool(bool),
    Number(f64),
    Str(GcRef),
    Array(GcRef),
    Record(GcRef),
}

impl GcVal {
    pub fn as_ref(&self) -> Option<GcRef> {
        match self {
            GcVal::Str(r) | GcVal::Array(r) | GcVal::Record(r) => {
                if r.is_none() { None } else { Some(*r) }
            }
            _ => None,
        }
    }
}

/// Explicit root set fixed by the lowering contract (§9.2.2):
/// frame slots, operand stack, globals, live temporaries and in-flight builtin
/// arguments. Slots are `Option`, live-stack entries are removed on pop, and
/// clearing a slot removes it — stale or uninitialized slots are never visited.
///
/// Enumeration order is fixed (the order the fields are declared) so mark
/// traversal and worst-case collector cost are deterministic.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Roots {
    pub frame_slots: Vec<Option<GcVal>>,
    pub operand_stack: Vec<Option<GcVal>>,
    pub globals: Vec<Option<GcVal>>,
    pub live_temporaries: Vec<Option<GcVal>>,
    pub in_flight_builtin_args: Vec<Option<GcVal>>,
}

impl Roots {
    pub fn new() -> Self { Self::default() }

    /// Push `count` uninitialized frame slots for a new call frame.
    pub fn push_frames(&mut self, count: usize) {
        self.frame_slots.resize(self.frame_slots.len() + count, None);
    }
    /// Pop a call frame only after its slots are out of scope. The removed
    /// slots cannot be observed by a later collection.
    pub fn pop_frames(&mut self, count: usize) {
        let n = self.frame_slots.len().saturating_sub(count);
        self.frame_slots.truncate(n);
    }
    pub fn set_frame_slot(&mut self, idx: usize, value: Option<GcVal>) {
        if idx < self.frame_slots.len() { self.frame_slots[idx] = value; }
    }
    pub fn clear_frame_slot(&mut self, idx: usize) {
        if idx < self.frame_slots.len() { self.frame_slots[idx] = None; }
    }

    pub fn push_operand(&mut self, value: GcVal) { self.operand_stack.push(Some(value)); }
    pub fn pop_operand(&mut self) -> Option<GcVal> {
        self.operand_stack.pop().and_then(|v| v)
    }
    pub fn clear_operand_at(&mut self, idx: usize) {
        if let Some(slot) = self.operand_stack.get_mut(idx) { *slot = None; }
    }

    pub fn set_global(&mut self, idx: usize, value: Option<GcVal>) {
        if idx >= self.globals.len() { self.globals.resize(idx + 1, None); }
        self.globals[idx] = value;
    }

    pub fn push_temporary(&mut self, value: GcVal) { self.live_temporaries.push(Some(value)); }
    pub fn pop_temporary(&mut self) -> Option<GcVal> {
        self.live_temporaries.pop().and_then(|v| v)
    }
    pub fn clear_temporary_at(&mut self, idx: usize) {
        if let Some(slot) = self.live_temporaries.get_mut(idx) { *slot = None; }
    }

    pub fn push_builtin_arg(&mut self, value: GcVal) { self.in_flight_builtin_args.push(Some(value)); }
    pub fn pop_builtin_arg(&mut self) -> Option<GcVal> {
        self.in_flight_builtin_args.pop().and_then(|v| v)
    }
    pub fn clear_builtin_arg_at(&mut self, idx: usize) {
        if let Some(slot) = self.in_flight_builtin_args.get_mut(idx) { *slot = None; }
    }

    /// Visit every live heap reference in the fixed root order. `None` slots
    /// (uninitialized, cleared or popped) are skipped.
    pub fn visit_refs<F: FnMut(GcRef)>(&self, mut f: F) {
        for group in [
            &self.frame_slots,
            &self.operand_stack,
            &self.globals,
            &self.live_temporaries,
            &self.in_flight_builtin_args,
        ] {
            for slot in group.iter().flatten() {
                if let Some(r) = slot.as_ref() { f(r); }
            }
        }
    }
}

/// Pinned collector configuration from a 2.0.0 manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GcConfig {
    pub collector_id: &'static str,
    pub threshold_bytes: u64,
    pub max_image_memory_bytes: u64,
    pub run_memory_limit: u64,
}

impl GcConfig {
    pub fn new(threshold_bytes: u64, max_image_memory_bytes: u64, run_memory_limit: u64) -> Self {
        GcConfig { collector_id: GC_COLLECTOR_ID, threshold_bytes, max_image_memory_bytes, run_memory_limit }
    }
}
