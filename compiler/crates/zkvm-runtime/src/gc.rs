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

// ---------------------------------------------------------------------------
// F-16b — pinned deterministic mark-sweep collector (`zkvm-runtime-ms-v1`)
// ---------------------------------------------------------------------------

use alloc::collections::VecDeque;
use alloc::format;
use crate::{Status, MSG_ALLOC_SIZE_OVERFLOW, MSG_INTERNAL_FAULT, MSG_MEMORY_LIMIT};

/// Pinned collector metadata cost per heap slot (outside the counted heap,
/// bounded by `max_image_memory_bytes`).
pub const GC_SLOT_METADATA_BYTES: u64 = 48;
/// Pinned worst-case trace-cost accounting for a collection (host-side metric
/// only; never a receipt field and no guest step meter).
pub const GC_WORK_MARK_STEP: u64 = 8;
pub const GC_WORK_SCAN_EDGE: u64 = 2;
pub const GC_WORK_SWEEP_STEP: u64 = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GcError {
    /// Allocation or mark cannot complete inside the pinned ceiling.
    MemoryLimit,
    /// Size arithmetic overflow (`allocation size overflow`).
    AllocationSizeOverflow,
    /// Broken runtime/collector invariant (never a program outcome).
    InternalFault,
}

impl GcError {
    pub fn status(self) -> Status {
        match self {
            GcError::MemoryLimit | GcError::AllocationSizeOverflow => Status::MemoryLimit,
            GcError::InternalFault => Status::InternalFault,
        }
    }
    pub fn message(self) -> &'static str {
        match self {
            GcError::MemoryLimit => MSG_MEMORY_LIMIT,
            GcError::AllocationSizeOverflow => MSG_ALLOC_SIZE_OVERFLOW,
            GcError::InternalFault => MSG_INTERNAL_FAULT,
        }
    }
    /// Canonical minimal outcome document (`spec/zksandbox.md` §4.2). No
    /// `memory_used` or collector internals ever appear.
    pub fn outcome_document(self) -> Vec<u8> {
        crate::outcome_document(self.status(), self.message())
    }
}

#[derive(Clone, Debug)]
enum Block {
    /// UTF-8 bytes; counted as `align8(4 + len)` like `Memory64` strings.
    String(Vec<u8>),
    /// Fixed-capacity array value; elements in index order.
    Array { elems: Vec<GcVal>, cap: usize },
    /// Static-shape-like record; field order is creation order.
    Record { fields: Vec<(Vec<u8>, GcVal)> },
}

impl Block {
    fn visit_refs<F: FnMut(GcRef)>(&self, f: &mut F) {
        match self {
            Block::String(_) => {}
            Block::Array { elems, .. } => {
                for v in elems {
                    if let Some(r) = v.as_ref() { f(r); }
                }
            }
            Block::Record { fields } => {
                for (_, v) in fields {
                    if let Some(r) = v.as_ref() { f(r); }
                }
            }
        }
    }
}

#[derive(Clone, Debug)]
struct Slot {
    block: Option<Block>,
    marked: bool,
    size: u64,
}

/// Host-visible collector statistics / worst-case trace-cost metrics. These
/// are deterministic functions of allocation history and roots; they are not
/// receipt fields and not guest metering.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GcStats {
    pub live_bytes: u64,
    pub live_objects: u64,
    pub total_allocations: u64,
    pub collection_attempts: u64,
    pub completed_collections: u64,
    pub last_marked_objects: u64,
    pub last_scanned_edges: u64,
    pub last_swept_objects: u64,
    pub last_swept_bytes: u64,
    /// Pinned worst-case cost units charged by the last collection.
    pub last_work_units: u64,
    /// Cumulative pinned cost units (ordinary trace work; no guest meter).
    pub total_work_units: u64,
}

fn align8(v: u64) -> u64 { (v.saturating_add(7)) & !7 }

/// Deterministic mark-sweep heap implementing `zkvm-runtime-ms-v1`.
///
/// - Blocks are stored in a fixed slot layout; mark and sweep always traverse
///   slot index order (allocation order with deterministic free-slot reuse).
/// - Collection runs only from an allocation helper and only at the pinned
///   threshold / pre-`MEMORY_LIMIT` triggers. There is no wall-clock,
///   host-pressure or backend trigger.
/// - `GcRef` handles name values only; identity, addresses and collector
///   internals are unobservable.
#[derive(Clone, Debug)]
pub struct GcHeap {
    config: GcConfig,
    slots: Vec<Slot>,
    free_slots: VecDeque<u32>,
    live_bytes: u64,
    stats: GcStats,
}

fn schedule_ceil(a: u64, b: u64) -> Result<u64, GcError> {
    let sum = a.checked_add(b).ok_or(GcError::AllocationSizeOverflow)?;
    Ok(align8(sum))
}

impl GcHeap {
    pub fn new(config: GcConfig) -> Self {
        GcHeap {
            config,
            slots: Vec::new(),
            free_slots: VecDeque::new(),
            live_bytes: 0,
            stats: GcStats::default(),
        }
    }

    pub fn config(&self) -> &GcConfig { &self.config }
    pub fn stats(&self) -> GcStats { self.stats }
    pub fn live_bytes(&self) -> u64 { self.live_bytes }

    fn metadata_bytes(&self) -> u64 {
        (self.slots.len() as u64).saturating_mul(GC_SLOT_METADATA_BYTES)
    }

    /// Collection working set (including worst-case mark stack for the
    /// current slot count) must fit inside `max_image_memory_bytes`, the hard
    /// image ceiling above `run_memory_limit`.
    fn check_metadata_ceiling(&self, mark_stack: u64) -> Result<(), GcError> {
        let need = self.metadata_bytes()
            .checked_add(mark_stack.saturating_mul(4))
            .ok_or(GcError::AllocationSizeOverflow)?;
        if need > self.config.max_image_memory_bytes {
            return Err(GcError::MemoryLimit);
        }
        Ok(())
    }

    fn slot_index(handle: GcRef) -> Result<usize, GcError> {
        if handle.is_none() { return Err(GcError::InternalFault); }
        usize::try_from(handle.0 - 1).map_err(|_| GcError::InternalFault)
    }

    fn block(&self, handle: GcRef) -> Result<&Block, GcError> {
        let idx = Self::slot_index(handle)?;
        self.slots.get(idx).and_then(|s| s.block.as_ref()).ok_or(GcError::InternalFault)
    }

    fn block_mut(&mut self, handle: GcRef) -> Result<&mut Block, GcError> {
        let idx = Self::slot_index(handle)?;
        self.slots.get_mut(idx).and_then(|s| s.block.as_mut()).ok_or(GcError::InternalFault)
    }

    pub fn string_bytes(&self, handle: GcRef) -> Result<&[u8], GcError> {
        match self.block(handle)? {
            Block::String(b) => Ok(b.as_slice()),
            _ => Err(GcError::InternalFault),
        }
    }
    pub fn array_len(&self, handle: GcRef) -> Result<usize, GcError> {
        match self.block(handle)? {
            Block::Array { elems, .. } => Ok(elems.len()),
            _ => Err(GcError::InternalFault),
        }
    }
    pub fn array_capacity(&self, handle: GcRef) -> Result<usize, GcError> {
        match self.block(handle)? {
            Block::Array { cap, .. } => Ok(*cap),
            _ => Err(GcError::InternalFault),
        }
    }
    pub fn array_get(&self, handle: GcRef, index: usize) -> Result<GcVal, GcError> {
        match self.block(handle)? {
            Block::Array { elems, .. } => elems.get(index).cloned().ok_or(GcError::InternalFault),
            _ => Err(GcError::InternalFault),
        }
    }
    pub fn record_get(&self, handle: GcRef, key: &[u8]) -> Result<Option<GcVal>, GcError> {
        match self.block(handle)? {
            Block::Record { fields } => {
                Ok(fields.iter().find(|(k, _)| k.as_slice() == key).map(|(_, v)| v.clone()))
            }
            _ => Err(GcError::InternalFault),
        }
    }

    /// Mutate an existing array element (no allocation, no trigger).
    pub fn array_set(&mut self, handle: GcRef, index: usize, value: GcVal) -> Result<(), GcError> {
        match self.block_mut(handle)? {
            Block::Array { elems, .. } => {
                let slot = elems.get_mut(index).ok_or(GcError::InternalFault)?;
                *slot = value;
                Ok(())
            }
            _ => Err(GcError::InternalFault),
        }
    }

    /// Append/set a record field by key (no allocation trigger here; field key
    /// bytes are metadata while the value slot is counted on creation).
    pub fn record_set(&mut self, handle: GcRef, key: &[u8], value: GcVal) -> Result<(), GcError> {
        match self.block_mut(handle)? {
            Block::Record { fields } => {
                if let Some((_, existing)) = fields.iter_mut().find(|(k, _)| k.as_slice() == key) {
                    *existing = value;
                } else {
                    fields.push((key.to_vec(), value));
                }
                Ok(())
            }
            _ => Err(GcError::InternalFault),
        }
    }

    /// Public allocation helpers. The caller passes the exact root set at a
    /// safe point where no un-rooted temporary exists; collection runs only
    /// from here (`throw`-free deterministic path).
    pub fn alloc_string(&mut self, roots: &Roots, bytes: &[u8]) -> Result<GcRef, GcError> {
        let size = align8(4u64.checked_add(bytes.len() as u64).ok_or(GcError::AllocationSizeOverflow)?);
        self.allocate(roots, size, Block::String(bytes.to_vec()))
    }

    pub fn alloc_array(&mut self, roots: &Roots, elems: Vec<GcVal>, capacity: usize) -> Result<GcRef, GcError> {
        let cap = capacity.max(elems.len());
        let cap_elems = u64::try_from(cap).map_err(|_| GcError::AllocationSizeOverflow)?;
        let size = schedule_ceil(8, cap_elems.checked_mul(8).ok_or(GcError::AllocationSizeOverflow)?)?;
        self.allocate(roots, size, Block::Array { elems, cap })
    }

    pub fn alloc_record(&mut self, roots: &Roots, fields: Vec<(Vec<u8>, GcVal)>) -> Result<GcRef, GcError> {
        let n = u64::try_from(fields.len()).map_err(|_| GcError::AllocationSizeOverflow)?;
        let size = align8(n.checked_mul(8).ok_or(GcError::AllocationSizeOverflow)?);
        self.allocate(roots, size, Block::Record { fields })
    }

    /// The single collection site: invoked only from this allocation helper.
    fn allocate(&mut self, roots: &Roots, size: u64, block: Block) -> Result<GcRef, GcError> {
        let requested = size;
        // Check arithmetic overflow first (size is already aligned and small).
        let prospective = self.live_bytes.checked_add(requested)
            .ok_or(GcError::AllocationSizeOverflow)?;

        // Trigger 1: requested allocation would cross the pinned threshold.
        if prospective > self.config.threshold_bytes {
            self.collect(roots)?;
        }
        let prospective = self.live_bytes.checked_add(requested)
            .ok_or(GcError::AllocationSizeOverflow)?;

        // Ceiling checks: hard max image ceiling covers metadata + live data;
        // run_memory_limit bounds live heap bytes. Both attempt one more
        // collection before declaring MEMORY_LIMIT.
        let metadata_after = if self.free_slots.is_empty() {
            self.metadata_bytes().saturating_add(GC_SLOT_METADATA_BYTES)
        } else {
            self.metadata_bytes()
        };
        let over_ceiling = prospective > self.config.run_memory_limit
            || prospective.checked_add(metadata_after)
                .map(|v| v > self.config.max_image_memory_bytes)
                .unwrap_or(true);
        if over_ceiling {
            self.collect(roots)?;
            let prospective = self.live_bytes.checked_add(requested)
                .ok_or(GcError::AllocationSizeOverflow)?;
            let metadata_after = if self.free_slots.is_empty() {
                self.metadata_bytes().saturating_add(GC_SLOT_METADATA_BYTES)
            } else {
                self.metadata_bytes()
            };
            if prospective > self.config.run_memory_limit
                || prospective.checked_add(metadata_after)
                    .map(|v| v > self.config.max_image_memory_bytes)
                    .unwrap_or(true)
            {
                return Err(GcError::MemoryLimit);
            }
        }
        let metadata_after = if self.free_slots.is_empty() {
            self.metadata_bytes().saturating_add(GC_SLOT_METADATA_BYTES)
        } else {
            self.metadata_bytes()
        };
        self.check_metadata_ceiling(0)?;
        if self.live_bytes.checked_add(requested)
            .and_then(|v| v.checked_add(metadata_after))
            .map(|v| v > self.config.max_image_memory_bytes)
            .unwrap_or(true)
        {
            return Err(GcError::MemoryLimit);
        }

        let handle = if let Some(idx) = self.free_slots.pop_front() {
            let slot = self.slots.get_mut(idx as usize).ok_or(GcError::InternalFault)?;
            if slot.block.is_some() { return Err(GcError::InternalFault); }
            slot.block = Some(block);
            slot.size = size;
            slot.marked = false;
            GcRef(idx + 1)
        } else {
            if self.slots.len() >= u32::MAX as usize { return Err(GcError::AllocationSizeOverflow); }
            self.slots.push(Slot { block: Some(block), marked: false, size });
            GcRef(self.slots.len() as u32)
        };
        self.live_bytes = self.live_bytes.checked_add(size).ok_or(GcError::AllocationSizeOverflow)?;
        self.stats.total_allocations = self.stats.total_allocations.saturating_add(1);
        self.refresh_stats();
        Ok(handle)
    }

    fn refresh_stats(&mut self) {
        let live_objects = self.slots.iter().filter(|s| s.block.is_some()).count() as u64;
        self.stats.live_bytes = self.live_bytes;
        self.stats.live_objects = live_objects;
    }

    /// Mark from the explicit root set in fixed root order, then sweep in slot
    /// index order. Any error leaves all mark bits cleared and no block
    /// removed (allocation then halts with the pinned status).
    fn collect(&mut self, roots: &Roots) -> Result<(), GcError> {
        self.stats.collection_attempts = self.stats.collection_attempts.saturating_add(1);
        for slot in &mut self.slots { slot.marked = false; }

        let mut mark_stack: Vec<GcRef> = Vec::new();
        // Worst-case mark stack is bounded by the number of heap slots. Check
        // metadata + mark stack before growing any host allocation.
        let slot_bound = self.slots.len() as u64;
        if let Err(e) = self.check_metadata_ceiling(slot_bound) {
            return Err(e);
        }
        if mark_stack.try_reserve(self.slots.len().min(1024)).is_err() {
            return Err(GcError::MemoryLimit);
        }

        let mut marked_objects = 0u64;
        let mut scanned_edges = 0u64;
        let mut work = 0u64;

        // Push roots in fixed visit order (iterative DFS). A root slot that is
        // None/cleared is never visited by `visit_refs`.
        let mut root_refs: Vec<GcRef> = Vec::new();
        roots.visit_refs(|r| root_refs.push(r));
        for (k, r) in root_refs.iter().enumerate() {
            if let Err(e) = self.mark_ref(*r, &mut mark_stack, &mut marked_objects, &mut work) {
                for slot in &mut self.slots { slot.marked = false; }
                return Err(e);
            }
            let _ = k;
        }
        let mut edge_order: Vec<GcRef> = Vec::new();
        while let Some(handle) = mark_stack.pop() {
            work = work.saturating_add(GC_WORK_MARK_STEP);
            let idx = match Self::slot_index(handle) {
                Ok(i) => i,
                Err(e) => { for slot in &mut self.slots { slot.marked = false; } return Err(e); }
            };
            let Some(block) = self.slots.get(idx).and_then(|s| s.block.as_ref()) else {
                for slot in &mut self.slots { slot.marked = false; }
                return Err(GcError::InternalFault);
            };
            edge_order.clear();
            block.visit_refs(&mut |r| edge_order.push(r));
            // Push in reverse so traversal visits children in deterministic
            // ascending field/element order (LIFO).
            for r in edge_order.iter().rev() {
                scanned_edges = scanned_edges.saturating_add(1);
                work = work.saturating_add(GC_WORK_SCAN_EDGE);
                if let Err(e) = self.mark_ref(*r, &mut mark_stack, &mut marked_objects, &mut work) {
                    for slot in &mut self.slots { slot.marked = false; }
                    return Err(e);
                }
            }
        }

        // Sweep in slot index order (fixed heap layout order).
        let mut swept_objects = 0u64;
        let mut swept_bytes = 0u64;
        for idx in 0..self.slots.len() {
            let (is_live_unmarked, size) = match &self.slots[idx] {
                Slot { block: Some(_), marked: false, size } => (true, *size),
                _ => (false, 0),
            };
            if is_live_unmarked {
                work = work.saturating_add(GC_WORK_SWEEP_STEP);
                swept_objects = swept_objects.saturating_add(1);
                swept_bytes = swept_bytes.saturating_add(size);
                let slot = &mut self.slots[idx];
                slot.block = None;
                slot.marked = false;
                slot.size = 0;
            }
        }
        self.live_bytes = self.live_bytes.saturating_sub(swept_bytes);

        // Drop trailing empty slots to keep the metadata footprint bounded;
        // rebuild the deterministic free queue in ascending index order.
        while matches!(self.slots.last(), Some(Slot { block: None, .. })) {
            self.slots.pop();
        }
        self.free_slots.clear();
        for (idx, slot) in self.slots.iter().enumerate() {
            if slot.block.is_none() {
                self.free_slots.push_back(idx as u32);
            }
        }
        for slot in &mut self.slots {
            slot.marked = false;
        }

        self.stats.completed_collections = self.stats.completed_collections.saturating_add(1);
        self.stats.last_marked_objects = marked_objects;
        self.stats.last_scanned_edges = scanned_edges;
        self.stats.last_swept_objects = swept_objects;
        self.stats.last_swept_bytes = swept_bytes;
        self.stats.last_work_units = work;
        self.stats.total_work_units = self.stats.total_work_units.saturating_add(work);
        self.refresh_stats();
        Ok(())
    }

    fn mark_ref(
        &mut self,
        handle: GcRef,
        stack: &mut Vec<GcRef>,
        marked_objects: &mut u64,
        work: &mut u64,
    ) -> Result<(), GcError> {
        if handle.is_none() { return Ok(()); }
        let idx = Self::slot_index(handle)?;
        let already = match self.slots.get(idx) {
            Some(slot) if slot.block.is_some() => Some(slot.marked),
            Some(_) => return Ok(()), // stale handle after collection: not an edge
            None => return Err(GcError::InternalFault),
        };
        if already == Some(true) { return Ok(()); }
        // Bound the worst-case mark stack before pushing.
        let next_len = stack.len().checked_add(1).ok_or(GcError::AllocationSizeOverflow)?;
        self.check_metadata_ceiling(next_len as u64)?;
        stack.try_reserve(1).map_err(|_| GcError::MemoryLimit)?;
        let slot = self.slots.get_mut(idx).ok_or(GcError::InternalFault)?;
        slot.marked = true;
        *marked_objects = marked_objects.saturating_add(1);
        *work = work.saturating_add(GC_WORK_MARK_STEP);
        stack.push(handle);
        Ok(())
    }

    /// Deterministic diagnostic summary used by evidence gates only.
    pub fn debug_summary(&self) -> alloc::string::String {
        format!(
            "live_bytes={} live_objects={} collections={} attempts={} swept={} work={}",
            self.stats.live_bytes,
            self.stats.live_objects,
            self.stats.completed_collections,
            self.stats.collection_attempts,
            self.stats.last_swept_objects,
            self.stats.total_work_units,
        )
    }
}
