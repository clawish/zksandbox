//! F-16d — raw AOT script-heap bridge to the pinned deterministic GC.
//!
//! Kept in a separate crate from `zkvm-runtime` (whose pre-existing library
//! bytes are pinned by the v1 image) so v1 ELF/vk/image bytes stay identical.
#![no_std]
extern crate alloc;

use alloc::collections::VecDeque;
use alloc::vec::Vec;
use zkvm_runtime::{outcome_document, Status, MSG_ALLOC_SIZE_OVERFLOW, MSG_INTERNAL_FAULT, MSG_MEMORY_LIMIT};

/// Pinned collector id recorded in `allocator.gc` (`IO-B11`).
pub const GC_COLLECTOR_ID: &str = "zkvm-runtime-ms-v1";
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
        outcome_document(self.status(), self.message())
    }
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

/// Script heap arena base fixed by lowering (`lower.mjs` runtime-ABI image).
pub const RAW_SCRIPT_ARENA_BASE: u64 = 0x1000000;
/// Reserved root-frame stack region (`lower.mjs` spills 64-bit locals here).
pub const RAW_ROOT_STACK_BASE: u64 = 0x400000;
pub const RAW_ROOT_STACK_LIMIT: u64 = 0x800000;
pub const RAW_BLOCK_METADATA_BYTES: u64 = 64;

/// Guest word reader used by the raw collector (host tests and runtime ABI).
pub trait WordReader {
    fn read_word(&self, addr: u64) -> Option<u64>;
}

#[derive(Clone, Debug)]
struct RawBlock {
    addr: u64,
    size: u64,
    data_off: u64,
    slots: u64,
    marked: bool,
}

/// Pinned deterministic mark-sweep allocator over the AOT lowered script heap.
/// Object layout is the lowering layout: [header ...][data]; `data_off` and
/// `slots` describe the fixed 8-byte slots scanned for child pointers. Slots
/// are validated against live block bases, so non-reference numeric fields are
/// never treated as edges. Mark/sweep order is root-stack address order then
/// block-slot index order; free ranges are first-fit in ascending address
/// order with deterministic coalescing. No addresses/identity enter receipts.
#[derive(Clone, Debug)]
pub struct RawGc {
    threshold_bytes: u64,
    max_image_memory_bytes: u64,
    ceiling_live_bytes: u64,
    blocks: Vec<Option<RawBlock>>,
    free_slots: VecDeque<u32>,
    addr_order: Vec<u32>,
    free_ranges: Vec<(u64, u64)>,
    next_addr: u64,
    live_bytes: u64,
    mark_stack: Vec<u32>,
    scan_buf: Vec<u64>,
    stats: GcStats,
}

fn align8_checked(v: u64) -> Result<u64, GcError> {
    let a = v.checked_add(7).ok_or(GcError::AllocationSizeOverflow)?;
    Ok(a & !7)
}

impl RawGc {
    pub fn new(threshold_bytes: u64, max_image_memory_bytes: u64, run_memory_limit: u64) -> Self {
        let hard = run_memory_limit.min(max_image_memory_bytes);
        RawGc {
            threshold_bytes,
            max_image_memory_bytes,
            ceiling_live_bytes: hard.saturating_sub(RAW_SCRIPT_ARENA_BASE),
            blocks: Vec::new(),
            free_slots: VecDeque::new(),
            addr_order: Vec::new(),
            free_ranges: Vec::new(),
            next_addr: RAW_SCRIPT_ARENA_BASE,
            live_bytes: 0,
            mark_stack: Vec::new(),
            scan_buf: Vec::new(),
            stats: GcStats::default(),
        }
    }

    pub fn live_bytes(&self) -> u64 { self.live_bytes }
    pub fn stats(&self) -> GcStats { self.stats }
    pub fn threshold_bytes(&self) -> u64 { self.threshold_bytes }

    fn metadata_bytes(&self) -> u64 {
        (self.blocks.len() as u64).saturating_mul(RAW_BLOCK_METADATA_BYTES)
            .saturating_add((self.addr_order.capacity() as u64).saturating_mul(4))
            .saturating_add((self.mark_stack.capacity() as u64).saturating_mul(4))
            .saturating_add((self.scan_buf.capacity() as u64).saturating_mul(8))
            .saturating_add((self.free_ranges.capacity() as u64).saturating_mul(16))
    }

    fn find_slot_by_addr(&self, addr: u64) -> Option<u32> {
        let mut lo = 0usize;
        let mut hi = self.addr_order.len();
        while lo < hi {
            let mid = (lo + hi) / 2;
            let slot = self.addr_order[mid];
            let a = self.blocks.get(slot as usize).and_then(|b| b.as_ref()).map(|b| b.addr)?;
            if a == addr { return Some(slot); }
            if a < addr { lo = mid + 1; } else { hi = mid; }
        }
        None
    }

    fn insert_addr(&mut self, addr: u64, slot: u32) {
        let pos = self.addr_order.partition_point(|&s| {
            self.blocks.get(s as usize).and_then(|b| b.as_ref()).map(|b| b.addr < addr).unwrap_or(false)
        });
        self.addr_order.insert(pos, slot);
    }

    fn remove_addr(&mut self, addr: u64) -> Option<u32> {
        let pos = self.addr_order.partition_point(|&s| {
            self.blocks.get(s as usize).and_then(|b| b.as_ref()).map(|b| b.addr < addr).unwrap_or(false)
        });
        if pos < self.addr_order.len() {
            let s = self.addr_order[pos];
            let a = self.blocks.get(s as usize).and_then(|b| b.as_ref()).map(|b| b.addr);
            if a == Some(addr) {
                self.addr_order.remove(pos);
                return Some(s);
            }
        }
        None
    }

    fn add_free_range(&mut self, addr: u64, mut size: u64) {
        // Keep sorted by address and coalesce adjacent ranges in place.
        let mut i = 0usize;
        while i < self.free_ranges.len() && self.free_ranges[i].0 < addr { i += 1; }
        self.free_ranges.insert(i, (addr, size));
        if i > 0 {
            let prev_end = self.free_ranges[i - 1].0.saturating_add(self.free_ranges[i - 1].1);
            if prev_end == addr {
                self.free_ranges[i - 1].1 = self.free_ranges[i - 1].1.saturating_add(self.free_ranges[i].1);
                self.free_ranges.remove(i);
                i -= 1;
                size = self.free_ranges[i].1;
                let _ = size;
            }
        }
        if i + 1 < self.free_ranges.len() {
            let end = self.free_ranges[i].0.saturating_add(self.free_ranges[i].1);
            if end == self.free_ranges[i + 1].0 {
                let next_size = self.free_ranges[i + 1].1;
                self.free_ranges[i].1 = self.free_ranges[i].1.saturating_add(next_size);
                self.free_ranges.remove(i + 1);
            }
        }
    }

    fn find_place(&mut self, size: u64) -> Option<u64> {
        for i in 0..self.free_ranges.len() {
            let (a, s) = self.free_ranges[i];
            if s >= size {
                if s == size {
                    self.free_ranges.remove(i);
                } else {
                    self.free_ranges[i] = (a + size, s - size);
                }
                return Some(a);
            }
        }
        let end = self.next_addr.checked_add(size)?;
        let hard = RAW_ROOT_STACK_BASE.max(RAW_SCRIPT_ARENA_BASE)
            .saturating_add(self.ceiling_live_bytes);
        if end > hard { return None; }
        let a = self.next_addr;
        self.next_addr = end;
        Some(a)
    }

    fn choose_addr(&self, size: u64) -> bool {
        if self.free_ranges.iter().any(|&(_, s)| s >= size) { return true; }
        let hard = RAW_SCRIPT_ARENA_BASE.saturating_add(self.ceiling_live_bytes);
        self.next_addr.checked_add(size).map(|e| e <= hard).unwrap_or(false)
    }

    /// Allocate an aligned script object and return its guest (relative linear
    /// memory) address. Collection runs only here, with root frames in
    /// `[RAW_ROOT_STACK_BASE, root_top)` already spilled by lowering.
    pub fn alloc<R: WordReader + ?Sized>(
        &mut self,
        mem: &R,
        size: u64,
        data_off: u64,
        slots: u64,
        root_top: u64,
    ) -> Result<u64, GcError> {
        let size = align8_checked(size)?;
        if data_off.checked_add(slots.checked_mul(8).ok_or(GcError::AllocationSizeOverflow)?)
            .map(|end| end > size).unwrap_or(true)
        {
            return Err(GcError::AllocationSizeOverflow);
        }
        let prospective = self.live_bytes.checked_add(size)
            .ok_or(GcError::AllocationSizeOverflow)?;
        if prospective > self.threshold_bytes {
            self.collect(mem, root_top)?;
        }
        let need_retry = |gc: &RawGc| {
            let live = gc.live_bytes.saturating_add(size);
            live > gc.ceiling_live_bytes
                || live.saturating_add(gc.metadata_bytes().saturating_add(RAW_BLOCK_METADATA_BYTES))
                    > gc.max_image_memory_bytes
                || !gc.choose_addr(size)
        };
        if need_retry(self) {
            self.collect(mem, root_top)?;
            if need_retry(self) { return Err(GcError::MemoryLimit); }
        }
        let Some(addr) = self.find_place(size) else { return Err(GcError::MemoryLimit); };
        let slot = if let Some(s) = self.free_slots.pop_front() {
            s
        } else {
            if self.blocks.len() >= u32::MAX as usize { return Err(GcError::AllocationSizeOverflow); }
            self.blocks.push(None);
            (self.blocks.len() - 1) as u32
        };
        self.blocks[slot as usize] = Some(RawBlock { addr, size, data_off, slots, marked: false });
        self.insert_addr(addr, slot);
        self.live_bytes = self.live_bytes.checked_add(size).ok_or(GcError::AllocationSizeOverflow)?;
        self.stats.total_allocations = self.stats.total_allocations.saturating_add(1);
        self.refresh_stats();
        Ok(addr)
    }

    fn refresh_stats(&mut self) {
        self.stats.live_bytes = self.live_bytes;
        self.stats.live_objects = self.blocks.iter().filter(|b| b.is_some()).count() as u64;
    }

    fn mark_slot<R: WordReader + ?Sized>(
        &mut self,
        mem: &R,
        slot: Option<u32>,
        work: &mut u64,
        marked: &mut u64,
    ) -> Result<(), GcError> {
        let Some(sidx) = slot else { return Ok(()); };
        let already = match self.blocks.get(sidx as usize) {
            Some(Some(b)) => b.marked,
            _ => return Ok(()),
        };
        if already { return Ok(()); }
        if self.mark_stack.len() as u64 >= self.blocks.len() as u64 {
            return Err(GcError::MemoryLimit);
        }
        self.mark_stack.try_reserve(1).map_err(|_| GcError::MemoryLimit)?;
        if let Some(Some(block)) = self.blocks.get_mut(sidx as usize) { block.marked = true; }
        *marked = marked.saturating_add(1);
        *work = work.saturating_add(GC_WORK_MARK_STEP);
        self.mark_stack.push(sidx);
        let _ = mem;
        Ok(())
    }

    fn collect<R: WordReader + ?Sized>(&mut self, mem: &R, root_top: u64) -> Result<(), GcError> {
        self.stats.collection_attempts = self.stats.collection_attempts.saturating_add(1);
        if !(RAW_ROOT_STACK_BASE..=RAW_ROOT_STACK_LIMIT).contains(&root_top) || (root_top & 7) != 0 {
            return Err(GcError::InternalFault);
        }
        if self
            .live_bytes
            .saturating_add(self.metadata_bytes())
            > self.max_image_memory_bytes
        {
            return Err(GcError::MemoryLimit);
        }
        for b in self.blocks.iter_mut().flatten() { b.marked = false; }
        self.mark_stack.clear();
        let mut marked_objects = 0u64;
        let mut work = 0u64;
        let mut scanned_edges = 0u64;
        // Roots in fixed ascending root-stack address order (frames -> slots).
        let mut root_addr = RAW_ROOT_STACK_BASE;
        while root_addr < root_top {
            let word = match mem.read_word(root_addr) {
                Some(w) => w,
                None => return Err(GcError::MemoryLimit),
            };
            if word != 0 {
                if let Some(slot) = self.find_slot_by_addr(word) {
                    self.mark_slot(mem, Some(slot), &mut work, &mut marked_objects)?;
                }
            }
            root_addr += 8;
        }
        // Deterministic traversal; children visited in ascending slot order.
        while let Some(sidx) = self.mark_stack.pop() {
            let (addr, data_off, slots) = match self.blocks.get(sidx as usize).and_then(|b| b.as_ref()) {
                Some(b) => (b.addr, b.data_off, b.slots),
                None => continue,
            };
            self.scan_buf.clear();
            if slots > 0 {
                self.scan_buf.try_reserve(slots as usize).map_err(|_| GcError::MemoryLimit)?;
            }
            for i in 0..slots {
                let at = addr.checked_add(data_off).and_then(|x| x.checked_add(i.saturating_mul(8)))
                    .ok_or(GcError::AllocationSizeOverflow)?;
                let w = mem.read_word(at).ok_or(GcError::MemoryLimit)?;
                self.scan_buf.push(w);
            }
            let nscan = self.scan_buf.len();
            for k in (0..nscan).rev() {
                let w = self.scan_buf[k];
                if w != 0 {
                    if let Some(cslot) = self.find_slot_by_addr(w) {
                        scanned_edges = scanned_edges.saturating_add(1);
                        work = work.saturating_add(GC_WORK_SCAN_EDGE);
                        self.mark_slot(mem, Some(cslot), &mut work, &mut marked_objects)?;
                    }
                }
            }
        }
        // Sweep in block slot index order.
        let mut swept_objects = 0u64;
        let mut swept_bytes = 0u64;
        for idx in 0..self.blocks.len() {
            let dead = match self.blocks[idx].as_ref() {
                Some(b) if !b.marked => Some((b.addr, b.size)),
                _ => None,
            };
            if let Some((addr, size)) = dead {
                work = work.saturating_add(GC_WORK_SWEEP_STEP);
                swept_objects += 1;
                swept_bytes = swept_bytes.saturating_add(size);
                self.remove_addr(addr);
                self.blocks[idx] = None;
                self.add_free_range(addr, size);
            }
        }
        while matches!(self.blocks.last(), Some(None)) { self.blocks.pop(); }
        self.free_slots.clear();
        for (i, b) in self.blocks.iter().enumerate() {
            if b.is_none() { self.free_slots.push_back(i as u32); }
        }
        self.live_bytes = self.live_bytes.saturating_sub(swept_bytes);
        for b in self.blocks.iter_mut().flatten() { b.marked = false; }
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
}
