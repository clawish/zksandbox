//! F-48e.1 — `zks-paged`: explicit bounded paging over ordinary files.
//!
//! Option C for `[memory] ram` (P-11 `GO_WITH_CONDITIONS`, promoted from the
//! probe `p06-blockstore`). Fixed-size blocks live in unlinked backing files
//! and are read/written with positional `FileExt` I/O; only a bounded set of
//! 64-byte-aligned resident buffers is held by this process. `Config.cache_bytes`
//! is the **cache-only** budget, not total `[memory] ram`: process RSS also
//! includes non-paged live data, pinned random windows and fixed overhead, while
//! OS page cache for `pread`/`pwrite` is kernel-managed/reclaimable and outside
//! the `ram` contract (cgroup remains optional for total-host limits). CLOCK eviction
//! (with optional LRU), sequential prefetch, and dirty writeback before reuse
//! are deterministic functions of the cache layout and access order: no wall
//! clock, address-dependent ordering, or hash iteration order participates.
//!
//! F-48e.3 wires this crate into the production prover for the dense A=24
//! twist `hist`/`vtab` tables and (when needed) `m0_list`; trace/w/commit/PCS
//! and retiring the F-48 mmap spill remain for F-48e.4. No receipt/claim/wire/
//! T/image change is made here.
//!
//! Caveats (see `spec/notes/p11-explicit-paging.md`):
//! - `pread`/`pwrite` still pass through the OS page cache. This bounds the
//!   process's own resident buffers (`VmHWM`), not kernel file-page cache.
//! - `PagedTable<T>` requires `T: Copy + Send + Sync + 'static`,
//!   `align_of::<T>() <= 64`, `block_bytes` a multiple of `size_of::<T>()`,
//!   and an all-zero-bit valid representation (e.g. `K(u128)` or integers) for
//!   zero-initialized tables and fold scratch. `Copy` ensures no Drop/finalizer
//!   side effects; no non-zero-invariant pointer/reference types are allowed.
//! - **Concurrency:** one `Arc<Mutex<Inner>>` serializes all `BlockStore` and
//!   `PagedTable` accesses. CLOCK/LRU order stays deterministic, but parallel
//!   folds contend on the global lock; F-48e.3 will measure the effect and
//!   decide whether partitioned stores are needed. This single-lock behavior
//!   is accepted until that measurement.
//! - Random-access tables (e.g. `m0_list` at A=24, 128 MiB) thrash unless
//!   given a pinned window at least the table's size or address-sorted access;
//!   see the `m0_random_access_needs_pinned_window` test and `src/bin/access_model.rs`.
//! - Windows `FileExt` support is deferred to F-42; see `read_at`/`write_at`.

use std::alloc::{Layout, dealloc};
#[cfg(not(target_os = "linux"))]
use std::alloc::alloc_zeroed;
use std::collections::HashMap;
use std::fmt;
use std::fs::{File, OpenOptions};
use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicU64, Ordering};

/// Clean operational error type: budget, I/O, disk space, or refusal.
#[derive(Debug)]
pub enum PagedError {
    /// Configured resident budget cannot hold the required cache/window.
    Budget { message: String },
    /// Positional file I/O failed.
    Io { op: &'static str, source: io::Error },
    /// Backing-file growth/write failed due to insufficient disk space/quota.
    Space { op: &'static str, source: io::Error },
    /// Invalid configuration, alignment, range, lock state, or platform hook.
    Refusal { message: String },
}

impl PagedError {
    pub fn from_io(op: &'static str, err: io::Error) -> Self {
        if err.kind() == io::ErrorKind::StorageFull
            || matches!(err.raw_os_error(), Some(28 | 112)) // ENOSPC / EDQUOT
        {
            PagedError::Space { op, source: err }
        } else {
            PagedError::Io { op, source: err }
        }
    }
    pub fn refusal(message: impl Into<String>) -> Self {
        PagedError::Refusal { message: message.into() }
    }
    pub fn budget(message: impl Into<String>) -> Self {
        PagedError::Budget { message: message.into() }
    }
    pub fn is_space(&self) -> bool {
        matches!(self, PagedError::Space { .. })
    }
}

impl fmt::Display for PagedError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PagedError::Budget { message } => write!(f, "paged budget refusal: {message}"),
            PagedError::Io { op, source } => write!(f, "paged I/O error ({op}): {source}"),
            PagedError::Space { op, source } => write!(f, "paged out-of-space ({op}): {source}"),
            PagedError::Refusal { message } => write!(f, "paged refusal: {message}"),
        }
    }
}
impl std::error::Error for PagedError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            PagedError::Io { source, .. } | PagedError::Space { source, .. } => Some(source),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Policy {
    Clock,
    Lru,
}

#[derive(Clone, Debug)]
pub struct Config {
    /// Cache-only resident buffer budget in bytes (rounded down to whole
    /// blocks); not total `[memory] ram` (which also includes non-paged live
    /// data, pinned windows and fixed overhead).
    pub cache_bytes: usize,
    /// Fixed block size in bytes (power of two, >= 4096; default 256 KiB).
    pub block_bytes: usize,
    /// Sequential prefetch depth in blocks (default 2; 0 disables prefetch).
    pub prefetch: usize,
    /// Deterministic eviction policy (default CLOCK).
    pub policy: Policy,
    /// Directory used to create unlinked backing files.
    pub scratch_dir: PathBuf,
    /// Short tag used in the optional stats line.
    pub tag: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            cache_bytes: 256 << 20,
            block_bytes: 256 << 10,
            prefetch: 2,
            policy: Policy::Clock,
            scratch_dir: std::env::temp_dir().join("zks-paged"),
            tag: "zks-paged".into(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub element_reads: u64,
    pub element_writes: u64,
    pub block_reads: u64,
    pub block_writes: u64,
    pub bytes_read: u64,
    pub bytes_written: u64,
    /// Demand hits (including blocks served from sequential prefetch).
    pub hits: u64,
    pub misses: u64,
    pub prefetch_hits: u64,
    pub evictions: u64,
    pub dirty_writebacks: u64,
    pub prefetch_issues: u64,
    /// Prefetch attempts skipped because no free/disposable slot existed.
    pub prefetch_dropped: u64,
    pub tables_created: u64,
    /// Sum of `file_bytes` of all currently active logical tables (disk
    /// backing footprint, rounded up to block boundaries). Distinct from
    /// cache residency: cache is bounded by `cache_bytes` and counted once.
    pub active_logical_bytes: u64,
}

impl Stats {
    pub fn hit_rate(&self) -> f64 {
        let total = self.hits + self.misses;
        if total == 0 { 0.0 } else { self.hits as f64 / total as f64 }
    }
}

#[cfg(unix)]
fn read_at(file: &File, buf: &mut [u8], off: u64) -> Result<(), PagedError> {
    use std::os::unix::fs::FileExt;
    file.read_exact_at(buf, off).map_err(|e| PagedError::from_io("pread", e))
}

#[cfg(unix)]
fn write_at(file: &File, buf: &[u8], off: u64) -> Result<(), PagedError> {
    use std::os::unix::fs::FileExt;
    file.write_all_at(buf, off).map_err(|e| PagedError::from_io("pwrite", e))
}

// F-42 (Windows) hook: `std::os::windows::fs::FileExt::seek_read` /
// `seek_write` loop until all bytes are transferred, then map partial reads to
// zero-extension and partial writes to PagedError::Space/IO. Left unimplemented
// here so this slice does not claim Windows support.
#[cfg(windows)]
fn read_at(_file: &File, _buf: &mut [u8], _off: u64) -> Result<(), PagedError> {
    Err(PagedError::refusal(
        "Windows FileExt paging hook deferred to F-42 (std::os::windows::fs::FileExt::seek_read)",
    ))
}

#[cfg(windows)]
fn write_at(_file: &File, _buf: &[u8], _off: u64) -> Result<(), PagedError> {
    Err(PagedError::refusal(
        "Windows FileExt paging hook deferred to F-42 (std::os::windows::fs::FileExt::seek_write)",
    ))
}

#[cfg(not(any(unix, windows)))]
fn read_at(_file: &File, _buf: &mut [u8], _off: u64) -> Result<(), PagedError> {
    Err(PagedError::refusal("positional file I/O unavailable on this platform"))
}

#[cfg(not(any(unix, windows)))]
fn write_at(_file: &File, _buf: &[u8], _off: u64) -> Result<(), PagedError> {
    Err(PagedError::refusal("positional file I/O unavailable on this platform"))
}

/// 64-byte-aligned, zeroed buffer (sufficient for `K(u128)` and scalar types).
struct AlignedBuf {
    ptr: *mut u8,
    len: usize,
    /// True when `ptr` came from `mmap` (and must be released with `munmap`).
    mapped: bool,
}

impl AlignedBuf {
    fn new(len: usize) -> Result<Self, PagedError> {
        #[cfg(not(target_os = "linux"))]
        let layout = Layout::from_size_align(len, 64)
            .map_err(|_| PagedError::refusal("invalid aligned block layout"))?;
        // On Linux, a direct anonymous mapping of one block releases its
        // resident pages immediately on `munmap`. Routing 256 KiB block
        // buffers through glibc instead pins them in the main arena high-water
        // mark across phases (F-48e.4 slice-3f), inflating peak RSS well above
        // the bounded cache working set even though `cached_blocks()` is low.
        #[cfg(target_os = "linux")]
        let ptr = {
            // `block_bytes` is a power of two >= 4096, hence page-aligned.
            let p = unsafe {
                libc::mmap(
                    std::ptr::null_mut(),
                    len,
                    libc::PROT_READ | libc::PROT_WRITE,
                    libc::MAP_PRIVATE | libc::MAP_ANONYMOUS,
                    -1,
                    0,
                )
            };
            if p == libc::MAP_FAILED {
                return Err(PagedError::budget(format!("cannot allocate {len}-byte cache buffer")));
            }
            p as *mut u8
        };
        #[cfg(not(target_os = "linux"))]
        let ptr = {
            // SAFETY: `layout` is non-zero-sized with power-of-two alignment.
            let p = unsafe { alloc_zeroed(layout) };
            if p.is_null() {
                return Err(PagedError::budget(format!("cannot allocate {len}-byte cache buffer")));
            }
            p
        };
        Ok(Self {
            ptr,
            len,
            mapped: cfg!(target_os = "linux"),
        })
    }
    fn as_slice(&self) -> &[u8] {
        // SAFETY: `ptr` is a live, 64-byte-aligned allocation of `len`
        // initialized bytes owned by this Slot, and `&self` excludes writers.
        unsafe { std::slice::from_raw_parts(self.ptr, self.len) }
    }
    fn as_mut_slice(&mut self) -> &mut [u8] {
        // SAFETY: `ptr` is a live, 64-byte-aligned allocation of `len`
        // initialized bytes uniquely borrowed by `&mut self`.
        unsafe { std::slice::from_raw_parts_mut(self.ptr, self.len) }
    }
}
// SAFETY: `AlignedBuf` owns its raw allocation exclusively; every access goes
// through `&self`/`&mut self` while the owning `Inner` Mutex is held, so it can
// be moved/shared across threads only under that serialization.
unsafe impl Send for AlignedBuf {}
unsafe impl Sync for AlignedBuf {}
impl Drop for AlignedBuf {
    fn drop(&mut self) {
        #[cfg(target_os = "linux")]
        if self.mapped {
            // SAFETY: `self.ptr`/`self.len` came from `mmap` with this exact
            // length and is never released elsewhere; Drop runs once.
            unsafe { libc::munmap(self.ptr as *mut libc::c_void, self.len); }
            return;
        }
        #[cfg(not(target_os = "linux"))]
        let _ = self.mapped;
        // SAFETY: `self.ptr` came from `alloc_zeroed` with this exact layout
        // and is never deallocated elsewhere; Drop runs once.
        if let Ok(layout) = Layout::from_size_align(self.len, 64) {
            unsafe { dealloc(self.ptr, layout); }
        }
    }
}

struct Slot {
    table: u32,
    block: u64,
    /// Allocated lazily on first block load and released when the owning
    /// table drops, so unused/freed cache capacity costs no resident memory
    /// while `capacity_blocks()`/`cache_bytes` still bound the working set.
    buf: Option<AlignedBuf>,
    dirty: bool,
    refbit: bool,
    prefetched: bool,
    stamp: u64,
    valid: bool,
}

impl Slot {
    /// Only valid (loaded) slots have a buffer; `access` always loads a block
    /// into a slot before returning its index.
    fn buf(&self) -> &AlignedBuf {
        self.buf.as_ref().expect("loaded cache slot has a buffer")
    }
    fn buf_mut(&mut self) -> &mut AlignedBuf {
        self.buf.as_mut().expect("loaded cache slot has a buffer")
    }
}

struct TableFile {
    file: File,
    file_bytes: u64,
    last_miss_block: Option<u64>,
    seq_streak: u64,
}

/// Handle lifetime bookkeeping for one table slot, parallel to `Inner::tables`.
/// The vector never shrinks so stale handles can never address a shifted slot.
struct TableSlot {
    /// Monotonic generation of the most recent table created at this `tid`.
    /// A handle carrying an older `generation` is stale and must not affect the
    /// current occupant even after `tid` reuse (ABA protection).
    generation: u64,
    /// Number of live `PagedTable` handles for `generation`. `tid` stays occupied
    /// (never reused) while `handles > 0`.
    handles: u32,
}

struct Inner {
    cfg: Config,
    slots: Vec<Slot>,
    index: HashMap<(u32, u64), usize>,
    free: Vec<usize>,
    hand: usize,
    tick: u64,
    /// Table slots; `None` marks a released table whose `tid` is free for
    /// reuse. Released slots keep their index so live `PagedTable` handles
    /// never observe shifted ids.
    tables: Vec<Option<TableFile>>,
    /// Refcount + generation per `tid` slot (see [`TableSlot`]).
    table_slots: Vec<TableSlot>,
    next_generation: u64,
    stats: Stats,
}

impl Inner {
    fn choose_slot(&mut self) -> Result<usize, PagedError> {
        if let Some(s) = self.free.pop() {
            return Ok(s);
        }
        let cap = self.slots.len();
        if cap == 0 {
            return Err(PagedError::budget("cache capacity is zero"));
        }
        match self.cfg.policy {
            Policy::Clock => {
                for _ in 0..cap * 2 {
                    let i = self.hand;
                    self.hand = (self.hand + 1) % cap;
                    let s = &mut self.slots[i];
                    if s.prefetched && !s.dirty {
                        return self.recycle(i);
                    }
                    if !s.refbit {
                        return self.recycle(i);
                    }
                    s.refbit = false;
                }
                let i = self.hand;
                self.hand = (self.hand + 1) % cap;
                self.recycle(i)
            }
            Policy::Lru => {
                let mut best = 0usize;
                for i in 1..cap {
                    if self.slots[i].stamp < self.slots[best].stamp {
                        best = i;
                    }
                }
                self.recycle(best)
            }
        }
    }

    fn recycle(&mut self, idx: usize) -> Result<usize, PagedError> {
        if !self.slots[idx].valid {
            return Err(PagedError::refusal("invalid cache slot in eviction"));
        }
        if self.slots[idx].dirty {
            let tid = self.slots[idx].table as usize;
            let off = self.slots[idx].block * self.cfg.block_bytes as u64;
            let Some(tf) = self.tables.get(tid).and_then(|t| t.as_ref()) else {
                return Err(PagedError::refusal("dirty block references missing table"));
            };
            write_at(&tf.file, self.slots[idx].buf().as_slice(), off)?;
            self.stats.dirty_writebacks += 1;
            self.stats.block_writes += 1;
            self.stats.bytes_written += self.cfg.block_bytes as u64;
        }
        let s = &mut self.slots[idx];
        self.index.remove(&(s.table, s.block));
        self.stats.evictions += 1;
        s.valid = false;
        s.dirty = false;
        s.refbit = false;
        s.prefetched = false;
        Ok(idx)
    }

    fn load_block(
        &mut self,
        tid: u32,
        block: u64,
        write: bool,
        prefetched: bool,
        slot_idx: usize,
    ) -> Result<usize, PagedError> {
        let block_bytes = self.cfg.block_bytes;
        let Some(tf) = self.tables.get(tid as usize).and_then(|t| t.as_ref()) else {
            return Err(PagedError::refusal("block load references missing table"));
        };
        let off = block * block_bytes as u64;
        let want = block_bytes.min(tf.file_bytes.saturating_sub(off) as usize);
        {
            let slot = &mut self.slots[slot_idx];
            if slot.buf.is_none() {
                slot.buf = Some(AlignedBuf::new(block_bytes)?);
            }
            if want > 0 {
                read_at(&tf.file, &mut slot.buf_mut().as_mut_slice()[..want], off)?;
            }
            if want < block_bytes {
                slot.buf_mut().as_mut_slice()[want..].fill(0);
            }
            slot.table = tid;
            slot.block = block;
            slot.valid = true;
            slot.dirty = write;
            slot.prefetched = prefetched;
            slot.refbit = false;
            self.tick += 1;
            slot.stamp = self.tick;
        }
        self.index.insert((tid, block), slot_idx);
        self.stats.block_reads += 1;
        self.stats.bytes_read += block_bytes as u64;
        Ok(slot_idx)
    }

    fn access(&mut self, tid: u32, block: u64, write: bool) -> Result<usize, PagedError> {
        if tid as usize >= self.tables.len() || self.tables[tid as usize].is_none() {
            return Err(PagedError::refusal("access to missing table"));
        }
        if let Some(&idx) = self.index.get(&(tid, block)) {
            self.tick += 1;
            let s = &mut self.slots[idx];
            let was_prefetched = s.prefetched;
            s.refbit = true;
            s.stamp = self.tick;
            s.prefetched = false;
            s.dirty |= write;
            self.stats.hits += 1;
            if was_prefetched {
                self.stats.prefetch_hits += 1;
            }
            return Ok(idx);
        }
        self.stats.misses += 1;
        let seq = self.tables[tid as usize]
            .as_ref()
            .and_then(|tf| tf.last_miss_block)
            .is_some_and(|last| block == last + 1);
        {
            let tf = self.tables[tid as usize]
                .as_mut()
                .expect("access checks table is present");
            tf.seq_streak = if seq { tf.seq_streak + 1 } else { 1 };
            tf.last_miss_block = Some(block);
        }
        let slot = self.choose_slot()?;
        let idx = self.load_block(tid, block, write, false, slot)?;

        // Sequential prefetch uses only free or disposable clean prefetched
        // slots: it never evicts a live demand block.
        let seq_streak = self.tables[tid as usize]
            .as_ref()
            .map_or(0, |tf| tf.seq_streak);
        if self.cfg.prefetch > 0 && seq_streak >= 2 {
            let depth = self.cfg.prefetch as u64;
            let max_block = self.tables[tid as usize]
                .as_ref()
                .map_or(0, |tf| tf.file_bytes / self.cfg.block_bytes as u64);
            for k in 1..=depth {
                let nb = block + k;
                if nb >= max_block || self.index.contains_key(&(tid, nb)) {
                    continue;
                }
                let victim = if let Some(f) = self.free.last().copied() {
                    Some(f)
                } else {
                    let cap = self.slots.len();
                    let mut found = None;
                    for _ in 0..cap {
                        let i = self.hand;
                        self.hand = (self.hand + 1) % cap;
                        if self.slots[i].prefetched && !self.slots[i].dirty {
                            found = Some(i);
                            break;
                        }
                    }
                    found
                };
                let Some(v) = victim else {
                    self.stats.prefetch_dropped += 1;
                    break;
                };
                if self.free.last().copied() == Some(v) {
                    self.free.pop();
                } else {
                    self.recycle(v)?;
                }
                self.load_block(tid, nb, false, true, v)?;
                self.stats.prefetch_issues += 1;
            }
        }
        Ok(idx)
    }

    /// Force-release `tid` regardless of outstanding handles: close its
    /// backing file, invalidate/free its cache slots and mark the slot free
    /// for reuse (with a fresh generation on the next `table()` call).
    fn force_release(&mut self, tid: u32) -> Result<(), PagedError> {
        let idx = tid as usize;
        if idx >= self.tables.len() {
            return Err(PagedError::refusal("drop of missing table"));
        }
        if self.tables[idx].is_none() {
            return Ok(());
        }
        // Drop the TableFile (closes the backing file descriptor).
        if let Some(tf) = self.tables[idx].take() {
            self.stats.active_logical_bytes = self.stats.active_logical_bytes
                .saturating_sub(tf.file_bytes);
        }
        // Any handle of this generation is now stale. Keep `generation` unchanged so
        // late drops of those handles never affect the future occupant of tid.
        self.table_slots[idx].handles = 0;
        // Invalidate every cached slot of this table without writeback (the
        // backing file is gone), remove its index entries and return the slots
        // to the free pool so they are reused before evicting live blocks.
        let dead: Vec<(usize, u64)> = self
            .slots
            .iter()
            .enumerate()
            .filter(|(_, s)| s.valid && s.table == tid)
            .map(|(i, s)| (i, s.block))
            .collect();
        for (i, block) in dead {
            let s = &mut self.slots[i];
            s.valid = false;
            s.dirty = false;
            s.refbit = false;
            s.prefetched = false;
            s.buf = None;
            self.index.remove(&(tid, block));
            self.free.push(i);
        }
        Ok(())
    }

    /// Consume one `PagedTable` handle: decrement its generation's refcount
    /// and force-release only when the last handle is gone. Stale handles
    /// (released generation, or `tid` already reused by a newer generation)
    /// are no-ops and never touch the current occupant.
    fn release_handle(&mut self, tid: u32, generation: u64) -> Result<(), PagedError> {
        let idx = tid as usize;
        let Some(slot) = self.table_slots.get(idx) else {
            return Err(PagedError::refusal("release of missing table"));
        };
        if self.tables.get(idx).and_then(|t| t.as_ref()).is_none() || slot.generation != generation {
            return Ok(());
        }
        debug_assert!(slot.handles > 0, "live table must have a live handle");
        self.table_slots[idx].handles -= 1;
        if self.table_slots[idx].handles == 0 {
            self.force_release(tid)?;
        }
        Ok(())
    }

    /// Increment the handle refcount for a live generation. Fails cleanly if
    /// the handle is stale (so `Clone` cannot silently attach to a reused tid).
    fn clone_handle(&mut self, tid: u32, generation: u64) -> Result<(), PagedError> {
        let idx = tid as usize;
        let Some(slot) = self.table_slots.get(idx) else {
            return Err(PagedError::refusal("clone of missing table"));
        };
        if self.tables.get(idx).and_then(|t| t.as_ref()).is_none() || slot.generation != generation {
            return Err(PagedError::refusal("clone of released PagedTable handle"));
        }
        self.table_slots[idx].handles = self.table_slots[idx]
            .handles
            .checked_add(1)
            .ok_or_else(|| PagedError::refusal("PagedTable handle count overflow"))?;
        Ok(())
    }
}

static FILE_SEQ: AtomicU64 = AtomicU64::new(0);

/// Sanitize a caller tag for crash-safe ephemeral backing filenames.
fn safe_tag(tag: &str) -> String {
    let mut s = String::with_capacity(tag.len().min(32));
    for c in tag.chars().take(32) {
        if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
            s.push(c);
        } else {
            s.push('_');
        }
    }
    if s.is_empty() { "t".to_string() } else { s }
}

/// Shared bounded block store. Cloning is cheap (`Arc<Mutex<Inner>>`).
///
/// A single global mutex serializes tables, eviction and I/O for deterministic
/// cache order; parallel callers (e.g. F-48e.3 parallel folds) contend on it.
#[derive(Clone)]
pub struct BlockStore {
    inner: Arc<Mutex<Inner>>,
}

impl BlockStore {
    pub fn new(cfg: Config) -> Result<Self, PagedError> {
        if cfg.block_bytes < 4096 || !cfg.block_bytes.is_power_of_two() {
            return Err(PagedError::refusal(
                "block_bytes must be a power of two >= 4096",
            ));
        }
        let cap = cfg.cache_bytes / cfg.block_bytes;
        if cap < 2 {
            return Err(PagedError::budget(
                "cache_bytes must hold at least two whole blocks",
            ));
        }
        std::fs::create_dir_all(&cfg.scratch_dir)
            .map_err(|e| PagedError::from_io("create_dir_all", e))?;
        let mut slots = Vec::with_capacity(cap);
        for _ in 0..cap {
            slots.push(Slot {
                table: 0,
                block: 0,
                buf: None,
                dirty: false,
                refbit: false,
                prefetched: false,
                stamp: 0,
                valid: false,
            });
        }
        let free = (0..cap).rev().collect();
        Ok(Self {
            inner: Arc::new(Mutex::new(Inner {
                free,
                cfg,
                slots,
                index: HashMap::new(),
                hand: 0,
                tick: 0,
                tables: Vec::new(),
                table_slots: Vec::new(),
                next_generation: 1,
                stats: Stats::default(),
            })),
        })
    }

    pub fn config(&self) -> Config {
        self.inner.lock().map(|g| g.cfg.clone()).unwrap_or_else(|_| Config::default())
    }
    pub fn stats(&self) -> Stats {
        self.inner.lock().map(|g| g.stats).unwrap_or_default()
    }
    pub fn capacity_blocks(&self) -> usize {
        self.inner.lock().map(|g| g.slots.len()).unwrap_or(0)
    }
    /// Number of slot buffers currently allocated (diagnostics).
    pub fn allocated_buffers(&self) -> usize {
        let g = self.inner.lock().map_err(|_| PagedError::refusal("cache lock poisoned")).unwrap();
        g.slots.iter().filter(|s| s.buf.is_some()).count()
    }

    pub fn cached_blocks(&self) -> usize {
        self.inner.lock().map(|g| g.index.len()).unwrap_or(0)
    }
    /// Number of live (created and not released) tables in this store.
    pub fn active_tables(&self) -> usize {
        self.inner
            .lock()
            .map(|g| g.tables.iter().filter(|t| t.is_some()).count())
            .unwrap_or(0)
    }

    /// Force-release table `tid`: close its backing file, invalidate and free
    /// all cache slots belonging to it, and make its table slot reusable.
    /// Idempotent. This bypasses [`PagedTable`] handle refcounts (it is the
    /// store-level escape hatch); normal handle drop/release uses
    /// refcounted `release_handle` so clones stay valid and `tid` is not
    /// reused while any handle is live. Any access/clone through a stale
    /// handle fails cleanly, and dropping a stale handle never affects a
    /// newer table that reused `tid`.
    pub fn drop_table(&self, tid: u32) -> Result<(), PagedError> {
        let mut g = self.inner.lock().map_err(|_| PagedError::refusal("cache lock poisoned"))?;
        g.force_release(tid)
    }

    /// Refcounted handle operations used by `PagedTable::clone/drop/release`.
    fn release_handle(&self, tid: u32, generation: u64) -> Result<(), PagedError> {
        let mut g = self.inner.lock().map_err(|_| PagedError::refusal("cache lock poisoned"))?;
        g.release_handle(tid, generation)
    }
    fn clone_handle(&self, tid: u32, generation: u64) -> Result<(), PagedError> {
        let mut g = self.inner.lock().map_err(|_| PagedError::refusal("cache lock poisoned"))?;
        g.clone_handle(tid, generation)
    }

    pub fn try_stats_line(&self) -> Result<String, PagedError> {
        let g = self.inner.lock().map_err(|_| PagedError::refusal("cache lock poisoned"))?;
        let s = g.stats;
        let cap = g.slots.len();
        let cached = g.index.len();
        let active = g.tables.iter().filter(|t| t.is_some()).count();
        Ok(format!(
            "[zks-paged] tag={} block_bytes={} cache_bytes={} capacity_blocks={} cached_blocks={} policy={:?} prefetch={} elem_reads={} elem_writes={} block_reads={} block_writes={} bytes_read={} bytes_written={} hits={} misses={} prefetch_hits={} hit_rate={:.6} evictions={} dirty_writebacks={} prefetch_issues={} prefetch_dropped={} tables_created={} active_tables={} active_logical_bytes={}",
            g.cfg.tag,
            g.cfg.block_bytes,
            cap * g.cfg.block_bytes,
            cap,
            cached,
            g.cfg.policy,
            g.cfg.prefetch,
            s.element_reads,
            s.element_writes,
            s.block_reads,
            s.block_writes,
            s.bytes_read,
            s.bytes_written,
            s.hits,
            s.misses,
            s.prefetch_hits,
            s.hit_rate(),
            s.evictions,
            s.dirty_writebacks,
            s.prefetch_issues,
            s.prefetch_dropped,
            s.tables_created,
            active,
            s.active_logical_bytes,
        ))
    }

    /// Create a zero-initialized logical table of `len_elems` elements of `T`,
    /// backed by an ephemeral unlinked file in `scratch_dir`.
    pub fn table<T: Copy + Send + Sync + 'static>(
        &self,
        len_elems: usize,
        tag: &str,
    ) -> Result<PagedTable<T>, PagedError> {
        let elem_bytes = std::mem::size_of::<T>();
        if elem_bytes == 0 || std::mem::align_of::<T>() > 64 {
            return Err(PagedError::refusal(
                "PagedTable<T> requires non-zero size and alignment <= 64",
            ));
        }
        let mut g = self.inner.lock().map_err(|_| PagedError::refusal("cache lock poisoned"))?;
        if g.cfg.block_bytes % elem_bytes != 0 {
            return Err(PagedError::refusal(
                "block_bytes must be a multiple of size_of::<T>()",
            ));
        }
        // Reuse a released table slot when available so repeated proofs do not
        // grow the table array (and `tid`s of live tables stay stable).
        let tid = match g.tables.iter().position(|t| t.is_none()) {
            Some(i) => i,
            None => {
                g.tables.push(None);
                g.table_slots.push(TableSlot { generation: 0, handles: 0 });
                g.tables.len() - 1
            }
        } as u32;
        let raw_bytes = (len_elems as u64)
            .checked_mul(elem_bytes as u64)
            .ok_or_else(|| PagedError::refusal("table length overflows u64 bytes"))?;
        let block_bytes = g.cfg.block_bytes as u64;
        let file_bytes = raw_bytes.div_ceil(block_bytes).checked_mul(block_bytes)
            .ok_or_else(|| PagedError::refusal("backing file size overflow"))?;

        // Crash-safe temp naming: `create_new` never truncates/clobbers a
        // pre-existing file (e.g. a leftover from a killed process), and the
        // fd is unlinked immediately at open.
        let base = format!("zks-paged-{}-{}-{}", std::process::id(), tid, safe_tag(tag));
        let mut file = None;
        let mut chosen_path = None;
        for _ in 0..64 {
            let seq = FILE_SEQ.fetch_add(1, Ordering::Relaxed);
            let path = g.cfg.scratch_dir.join(format!("{base}-{seq}.bin"));
            match OpenOptions::new().read(true).write(true).create_new(true).open(&path) {
                Ok(f) => { file = Some(f); chosen_path = Some(path); break; }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(PagedError::from_io("create", e)),
            }
        }
        let (file, path) = match (file, chosen_path) {
            (Some(f), Some(p)) => (f, p),
            _ => return Err(PagedError::refusal("cannot allocate unique backing filename")),
        };
        if let Err(e) = std::fs::remove_file(&path) {
            drop(file);
            let _ = std::fs::remove_file(&path);
            return Err(PagedError::from_io("unlink", e));
        }
        if let Err(e) = file.set_len(file_bytes) {
            return Err(PagedError::from_io("set_len", e));
        }
        g.stats.tables_created += 1;
        g.stats.active_logical_bytes = g.stats.active_logical_bytes
            .saturating_add(file_bytes);
        let generation = g.next_generation;
        g.next_generation = g.next_generation.checked_add(1)
            .ok_or_else(|| PagedError::refusal("table generation overflow"))?;
        g.tables[tid as usize] = Some(TableFile {
            file,
            file_bytes,
            last_miss_block: None,
            seq_streak: 0,
        });
        g.table_slots[tid as usize] = TableSlot { generation, handles: 1 };
        Ok(PagedTable {
            store: self.clone(),
            tid,
            generation,
            len_elems,
            _marker: std::marker::PhantomData,
        })
    }
}

/// One typed logical table sharing its `BlockStore`'s bounded cache.
///
/// `T` must be `Copy + Send + Sync + 'static`, have `align_of::<T>() <= 64`,
/// an all-zero-bit valid representation, and `block_bytes` must be a multiple
/// of `size_of::<T>()` (checked in `BlockStore::table`). All operations take
/// the store's global mutex, so concurrent folds serialize deterministically.
pub struct PagedTable<T: Copy + Send + Sync + 'static> {
    store: BlockStore,
    tid: u32,
    /// Generation of the table this handle refers to; guards against `tid`
    /// reuse after an explicit store-level `drop_table`.
    generation: u64,
    len_elems: usize,
    _marker: std::marker::PhantomData<T>,
}

// Cloning a handle shares the same logical table (and backing file) and bumps
// its refcount; the slot is released only when the last handle drops/releases.
impl<T: Copy + Send + Sync + 'static> Clone for PagedTable<T> {
    fn clone(&self) -> Self {
        self.store
            .clone_handle(self.tid, self.generation)
            .expect("clone of a released PagedTable handle");
        Self {
            store: self.store.clone(),
            tid: self.tid,
            generation: self.generation,
            len_elems: self.len_elems,
            _marker: std::marker::PhantomData,
        }
    }
}

impl<T: Copy + Send + Sync + 'static> PagedTable<T> {
    pub fn len(&self) -> usize { self.len_elems }
    pub fn is_empty(&self) -> bool { self.len_elems == 0 }
    /// The store-local table id.
    pub fn tid(&self) -> u32 { self.tid }
    /// Consume this handle (decrement its refcount; close the backing file,
    /// invalidate its cache slots and free its `tid` only when this was the
    /// last handle). Returns any store error.
    pub fn release(self) -> Result<(), PagedError> {
        // Decrement + last-handle force-release happen atomically under the
        // store lock, so there is no window for a second drop to touch a
        // reused `tid`. `forget(self)` prevents `Drop` from decrementing twice.
        let store = self.store.clone();
        let (tid, generation) = (self.tid, self.generation);
        let res = store.release_handle(tid, generation);
        // Test-only hook: lets the regression test allocate a replacement table
        // with a reused tid after the handle has been consumed.
        run_release_gap_hook();
        std::mem::forget(self);
        res
    }

    fn elem_bytes() -> usize { std::mem::size_of::<T>() }
    fn block_elems(&self) -> usize {
        self.store.config().block_bytes / Self::elem_bytes()
    }
    fn block_of(&self, idx: usize) -> Result<(u64, usize), PagedError> {
        let eb = Self::elem_bytes();
        let byte_off = idx.checked_mul(eb)
            .ok_or_else(|| PagedError::refusal("element offset overflow"))?;
        let cfg = self.store.config();
        Ok(((byte_off as u64) / cfg.block_bytes as u64, byte_off % cfg.block_bytes))
    }
    fn with_access<R>(&self, idx: usize, write: bool, f: impl FnOnce(&mut [u8]) -> R) -> Result<R, PagedError> {
        if idx >= self.len_elems {
            return Err(PagedError::refusal(format!("PagedTable index {idx} out of range {}", self.len_elems)));
        }
        let (block, off) = self.block_of(idx)?;
        let mut g = self.store.inner.lock().map_err(|_| PagedError::refusal("cache lock poisoned"))?;
        let slot = g.access(self.tid, block, write)?;
        let eb = Self::elem_bytes();
        Ok(f(&mut g.slots[slot].buf_mut().as_mut_slice()[off..off + eb]))
    }

    pub fn get(&self, idx: usize) -> Result<T, PagedError> {
        self.with_access(idx, false, |bytes| {
            // SAFETY: `with_access` slices exactly `size_of::<T>()` bytes at an
            // element-aligned offset; unaligned read tolerates host alignment of
            // T beyond the 64-byte buffer alignment; T: Copy and all-zero-bit
            // valid, so any initialized bytes form a valid T.
            unsafe { std::ptr::read_unaligned(bytes.as_ptr() as *const T) }
        })
    }
    pub fn set(&self, idx: usize, val: T) -> Result<(), PagedError> {
        self.with_access(idx, true, |bytes| {
            // SAFETY: `with_access` provides a mutable slice of exactly
            // `size_of::<T>()` bytes; T: Copy has no Drop, so overwriting the
            // previous bits cannot leak or run a destructor.
            unsafe { std::ptr::write_unaligned(bytes.as_mut_ptr() as *mut T, val) }
        })
    }

    /// Sequential bulk read of `out.len()` elements starting at `start`.
    pub fn load_range(&self, start: usize, out: &mut [T]) -> Result<(), PagedError> {
        let end = start.checked_add(out.len())
            .ok_or_else(|| PagedError::refusal("load_range end overflow"))?;
        if end > self.len_elems {
            return Err(PagedError::refusal("load_range out of range"));
        }
        if out.is_empty() { return Ok(()); }
        self.store.inner.lock().map_err(|_| PagedError::refusal("cache lock poisoned"))?.stats.element_reads += out.len() as u64;
        let cfg = self.store.config();
        let eb = Self::elem_bytes();
        let mut done = 0usize;
        while done < out.len() {
            let (block, block_off) = self.block_of(start + done)?;
            let take_bytes = (cfg.block_bytes - block_off).min((out.len() - done) * eb);
            let take = take_bytes / eb;
            let mut g = self.store.inner.lock().map_err(|_| PagedError::refusal("cache lock poisoned"))?;
            let slot = g.access(self.tid, block, false)?;
            let src = &g.slots[slot].buf().as_slice()[block_off..block_off + take_bytes];
            // SAFETY: `out[done..done + take]` holds `take * size_of::<T>() ==
            // take_bytes` initialized bytes of T; reinterpreting as u8 with the
            // same length is valid and the mutable borrow ends after this copy.
            let dst = unsafe {
                std::slice::from_raw_parts_mut(out[done..done + take].as_mut_ptr() as *mut u8, take_bytes)
            };
            dst.copy_from_slice(src);
            drop(g);
            done += take;
        }
        Ok(())
    }

    /// Sequential bulk write of `src.len()` elements starting at `start`.
    pub fn store_range(&self, start: usize, src: &[T]) -> Result<(), PagedError> {
        let end = start.checked_add(src.len())
            .ok_or_else(|| PagedError::refusal("store_range end overflow"))?;
        if end > self.len_elems {
            return Err(PagedError::refusal("store_range out of range"));
        }
        if src.is_empty() { return Ok(()); }
        self.store.inner.lock().map_err(|_| PagedError::refusal("cache lock poisoned"))?.stats.element_writes += src.len() as u64;
        let cfg = self.store.config();
        let eb = Self::elem_bytes();
        let mut done = 0usize;
        while done < src.len() {
            let (block, block_off) = self.block_of(start + done)?;
            let take_bytes = (cfg.block_bytes - block_off).min((src.len() - done) * eb);
            let take = take_bytes / eb;
            let mut g = self.store.inner.lock().map_err(|_| PagedError::refusal("cache lock poisoned"))?;
            let slot = g.access(self.tid, block, true)?;
            let dst = &mut g.slots[slot].buf_mut().as_mut_slice()[block_off..block_off + take_bytes];
            // SAFETY: `src[done..done + take]` holds `take * size_of::<T>() ==
            // take_bytes` initialized bytes of T; reinterpreting as u8 with the
            // same length is valid for the duration of this copy.
            let s = unsafe {
                std::slice::from_raw_parts(src[done..done + take].as_ptr() as *const u8, take_bytes)
            };
            dst.copy_from_slice(s);
            drop(g);
            done += take;
        }
        Ok(())
    }

    /// Bulk sequential write directly to the backing file, bypassing the
    /// bounded cache. Only valid for freshly created tables whose blocks have
    /// no cached/dirty slots (one-time staging of source data while the dense
    /// source is still resident). Process RSS is bounded by `src.len()` rather
    /// than filling `cache_bytes` with staged blocks; subsequent reads
    /// populate the cache normally on demand.
    pub fn store_range_direct(&self, start: usize, src: &[T]) -> Result<(), PagedError> {
        let end = start.checked_add(src.len())
            .ok_or_else(|| PagedError::refusal("store_range_direct end overflow"))?;
        if end > self.len_elems {
            return Err(PagedError::refusal("store_range_direct out of range"));
        }
        if src.is_empty() { return Ok(()); }
        let cfg = self.store.config();
        let eb = Self::elem_bytes();
        let mut g = self.store.inner.lock().map_err(|_| PagedError::refusal("cache lock poisoned"))?;
        let tid = self.tid as usize;
        let mut done = 0usize;
        while done < src.len() {
            let abs = start + done;
            let block = abs / (cfg.block_bytes / eb);
            let block_off = (abs % (cfg.block_bytes / eb)) * eb;
            let take_bytes = (cfg.block_bytes - block_off).min((src.len() - done) * eb);
            let take = take_bytes / eb;
            let s = unsafe {
                std::slice::from_raw_parts(src[done..done + take].as_ptr() as *const u8, take_bytes)
            };
            let file = &g.tables[tid]
                .as_ref()
                .ok_or_else(|| PagedError::refusal("direct write to released table"))?
                .file;
            write_at(file, s, (block as u64) * (cfg.block_bytes as u64) + block_off as u64)?;
            g.stats.element_writes += take as u64;
            g.stats.block_writes += 1;
            done += take;
        }
        g.stats.bytes_written += (src.len() * eb) as u64;
        Ok(())
    }

    /// Streaming in-place fold: `out[i] = f(in[2i], in[2i+1])`, halving the
    /// logical length. Scratch buffers are bounded to <= 1.5 * block_bytes
    /// outside the cache budget. Requires an all-zero-bit valid `T`.
    pub fn fold_in_place_with(&mut self, f: impl Fn(T, T) -> T) -> Result<(), PagedError> {
        if !self.len_elems.is_multiple_of(2) {
            return Err(PagedError::refusal("fold requires even length"));
        }
        let chunk = (self.block_elems() / 2).max(1);
        let half = self.len_elems / 2;
        let mut in_buf = zero_vec::<T>(chunk * 2)?;
        let mut out_buf = zero_vec::<T>(chunk)?;
        let mut out_start = 0usize;
        while out_start < half {
            let count = (half - out_start).min(chunk);
            let in_start = 2 * out_start;
            let in_count = count * 2;
            self.load_range(in_start, &mut in_buf[..in_count])?;
            for j in 0..count {
                out_buf[j] = f(in_buf[2 * j], in_buf[2 * j + 1]);
            }
            self.store_range(out_start, &out_buf[..count])?;
            out_start += count;
        }
        self.len_elems = half;
        Ok(())
    }
}

/// Zero-initialized scratch Vec<T> (caller guarantees all-zero bits valid for T).
fn zero_vec<T: Copy>(n: usize) -> Result<Vec<T>, PagedError> {
    let bytes = n.checked_mul(std::mem::size_of::<T>())
        .ok_or_else(|| PagedError::refusal("scratch buffer size overflow"))?;
    let mut v = Vec::<T>::with_capacity(n);
    // SAFETY: `Vec::with_capacity(n)` allocates `n * size_of::<T>() == bytes`
    // bytes; the u8 view covers exactly that capacity and zeroes every byte,
    // which is a valid bit pattern for T by contract.
    let raw = unsafe {
        std::slice::from_raw_parts_mut(v.as_mut_ptr() as *mut u8, bytes)
    };
    raw.fill(0);
    // SAFETY: all `n` elements were zero-initialized above and T requires an
    // all-zero-bit valid representation.
    unsafe { v.set_len(n) };
    Ok(v)
}

#[cfg(test)]
thread_local! {
    static RELEASE_GAP_HOOK: std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
        const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
fn run_release_gap_hook() {
    RELEASE_GAP_HOOK.with(|h| {
        if let Some(f) = h.borrow_mut().take() {
            f();
        }
    });
}

#[cfg(not(test))]
#[inline]
fn run_release_gap_hook() {}

impl<T: Copy + Send + Sync + 'static> Drop for PagedTable<T> {
    fn drop(&mut self) {
        // Consume exactly one handle; only the last handle releases the
        // backing file and makes `tid` reusable. Stale generations are no-ops.
        let _ = self.store.release_handle(self.tid, self.generation);
    }
}

pub fn unique_tag() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    format!("p{}", COUNTER.fetch_add(1, Ordering::Relaxed))
}

/// F-48e.3 — host-derived paging configuration for the production prover.
/// Set once from the resolved `[memory] ram` + `scratch_dir` when the host
/// memory manager initializes; `None` means the caller did not configure
/// managed paging (small-profile / test paths stay in-memory).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProverPagingConfig {
    pub ram_bytes: u64,
    pub scratch_dir: PathBuf,
}

static PROVER_PAGING_CONFIG: std::sync::OnceLock<ProverPagingConfig> = std::sync::OnceLock::new();

/// Install the process-wide prover paging configuration.
///
/// Process-global and **first-call-wins**: the first call (normally from
/// `hostmem::init` at host startup) installs the config for the lifetime of
/// the process; later calls with a different config are ignored, so a
/// long-lived process that wants different `[memory] ram`/`scratch_dir` must
/// start a new process (or use the prover's explicit `--ram`/`--scratch`
/// config resolution before init). Returns `true` if this call installed the
/// config, `false` if an earlier call had already won.
pub fn configure_prover(config: ProverPagingConfig) -> bool {
    PROVER_PAGING_CONFIG.set(config).is_ok()
}

/// Process-wide prover paging configuration, if installed.
pub fn prover_config() -> Option<&'static ProverPagingConfig> {
    PROVER_PAGING_CONFIG.get()
}

static SHARED_STORE: std::sync::Mutex<Option<BlockStore>> =
    std::sync::Mutex::new(None);

/// F-48e.4: install/replace the single process-wide shared bounded store (the
/// one `zks-memcheck::paged::PagingPlan` uses for twist, sorted `m0_list`,
/// Shout and PCS tables). A later call **replaces** the previous store and
/// returns it (dropped by the caller when no longer referenced), so a new
/// `PagingPlan` for a different A/config never leaves PCS on the old store
/// with a second cache/budget. The replacement store must have its own
/// scratch directory setup; backing files are unlinked at open, so dropping
/// the old store (after its tables are released) closes any stale fds.
pub fn register_shared_store(store: BlockStore) -> Option<BlockStore> {
    SHARED_STORE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .replace(store)
}

/// Remove and return the registered process-wide shared bounded store, if
/// any. Call before cleaning up a scratch directory; after this call PCS
/// falls back to its dense path until a store is registered again.
pub fn clear_shared_store() -> Option<BlockStore> {
    SHARED_STORE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take()
}

/// The currently registered process-wide shared bounded store, if any
/// (cloned cheaply; holds the store alive while a paged state/tables use it).
pub fn shared_store() -> Option<BlockStore> {
    SHARED_STORE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn active_logical_bytes_tracks_live_tables_and_release() {
        let dir = std::env::temp_dir().join(format!("zks-paged-logical-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let store = BlockStore::new(Config {
            cache_bytes: 4 * 4096,
            block_bytes: 4096,
            prefetch: 0,
            policy: Policy::Clock,
            scratch_dir: dir.clone(),
            tag: "logical".into(),
        })
        .unwrap();
        let a = store.table::<u64>(512, "a").unwrap();
        assert!(store.try_stats_line().unwrap().contains("active_logical_bytes=4096"));
        let b = store.table::<u64>(512, "b").unwrap();
        assert!(store.try_stats_line().unwrap().contains("active_logical_bytes=8192"));
        store.drop_table(a.tid()).unwrap();
        assert!(store.try_stats_line().unwrap().contains("active_logical_bytes=4096"));
        store.drop_table(b.tid()).unwrap();
        assert!(store.try_stats_line().unwrap().contains("active_logical_bytes=0"));
        drop((a, b));
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn store_range_direct_bypasses_cache_and_preserves_contents() {
        let dir = std::env::temp_dir().join(format!("zks-paged-direct-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let store = BlockStore::new(Config {
            cache_bytes: 4 * 4096,
            block_bytes: 4096,
            prefetch: 0,
            policy: Policy::Clock,
            scratch_dir: dir.clone(),
            tag: "direct".into(),
        })
        .unwrap();
        let t = store.table::<u64>(9 * 512, "direct").unwrap();
        let src: Vec<u64> = (0..t.len()).map(|i| i as u64 * 13 + 1).collect();
        // Span 19 blocks (> cache capacity) across two chunks.
        for (start, chunk) in [(0usize, &src[..2500]), (2500usize, &src[2500..])] {
            t.store_range_direct(start, chunk).unwrap();
        }
        assert_eq!(store.cached_blocks(), 0, "direct staging must not fill cache");
        assert_eq!(store.allocated_buffers(), 0);
        let mut out = vec![0u64; t.len()];
        t.load_range(0, &mut out).unwrap();
        assert_eq!(out, src);
        store.drop_table(t.tid()).unwrap();
        assert_eq!(store.active_tables(), 0);
        drop(t);
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn lazy_cache_buffers_allocate_on_demand_and_release_with_table() {
        let dir = std::env::temp_dir().join(format!("zks-paged-lazy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = BlockStore::new(Config {
            cache_bytes: 64 * 4096,
            block_bytes: 4096,
            prefetch: 0,
            policy: Policy::Clock,
            scratch_dir: dir.clone(),
            tag: "lazy".into(),
        })
        .unwrap();
        let allocated = || store.allocated_buffers();
        // On Linux, buffers are direct anonymous mappings (released on drop).
        #[cfg(target_os = "linux")]
        assert!(AlignedBuf::new(4096).unwrap().mapped);
        // Capacity is reserved, but cache buffers are not materialized up front.
        assert_eq!(store.capacity_blocks(), 64);
        assert_eq!(allocated(), 0);
        let t = store.table::<u64>(64 * 512, "lazy").unwrap();
        assert_eq!(allocated(), 0);
        for b in 0..32usize {
            t.set(b * 512, b as u64 + 7).unwrap();
        }
        assert_eq!(store.cached_blocks(), 32);
        assert_eq!(allocated(), 32);
        for b in 0..32usize {
            assert_eq!(t.get(b * 512).unwrap(), b as u64 + 7);
        }
        store.drop_table(t.tid()).unwrap();
        assert_eq!(store.cached_blocks(), 0);
        assert_eq!(allocated(), 0);
        assert_eq!(store.capacity_blocks(), 64);
        drop(t);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn drop_table_releases_file_cache_and_reuses_tid() {
        let dir = std::env::temp_dir().join(format!("zks-paged-drop-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = BlockStore::new(Config {
            cache_bytes: 8 * 4096,
            block_bytes: 4096,
            prefetch: 0,
            policy: Policy::Clock,
            scratch_dir: dir.clone(),
            tag: "drop".into(),
        })
        .unwrap();
        let t = store.table::<u64>(2048, "a").unwrap();
        t.set(10, 123).unwrap();
        assert_eq!(store.active_tables(), 1);
        assert_eq!(store.cached_blocks(), 1);
        let tid = t.tid();
        store.drop_table(tid).unwrap();
        assert_eq!(store.active_tables(), 0);
        assert_eq!(store.cached_blocks(), 0);
        assert!(t.get(10).is_err(), "released table must refuse access");
        store.drop_table(tid).unwrap(); // idempotent
        drop(t);
        // The released table slot is reused: table array does not grow.
        let t2 = store.table::<u64>(16, "b").unwrap();
        assert_eq!(t2.tid(), tid);
        assert_eq!(store.active_tables(), 1);
        t2.release().unwrap();
        assert_eq!(store.active_tables(), 0);
        let t3 = store.table::<u64>(16, "c").unwrap();
        assert_eq!(t3.tid(), tid);
        drop(t3);
        assert_eq!(store.active_tables(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn release_does_not_drop_twice_or_disturb_reused_tid_table() {
        let dir = std::env::temp_dir().join(format!("zks-paged-release-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = BlockStore::new(Config {
            cache_bytes: 8 * 4096,
            block_bytes: 4096,
            prefetch: 0,
            policy: Policy::Clock,
            scratch_dir: dir.clone(),
            tag: "rel".into(),
        })
        .unwrap();
        let t = store.table::<u64>(16, "old").unwrap();
        let tid = t.tid();
        // In the gap between `release`'s drop_table and where the old Drop impl
        // would run, simulate another thread allocating a new table that reuses
        // `tid` and writing a value into it.
        let replacement: std::rc::Rc<std::cell::RefCell<Option<PagedTable<u64>>>> =
            std::rc::Rc::new(std::cell::RefCell::new(None));
        let store_hook = store.clone();
        let replacement_hook = replacement.clone();
        RELEASE_GAP_HOOK.with(|h| {
            *h.borrow_mut() = Some(Box::new(move || {
                let t2 = store_hook.table::<u64>(16, "new").unwrap();
                assert_eq!(t2.tid(), tid, "replacement table must reuse the released tid");
                t2.set(3, 0xDEAD_BEEF).unwrap();
                *replacement_hook.borrow_mut() = Some(t2);
            }));
        });
        t.release().unwrap();
        // If release had run Drop a second time, the replacement table with the
        // reused tid would have been released here.
        let t2 = replacement
            .borrow_mut()
            .take()
            .expect("hook must have allocated the replacement table");
        assert_eq!(t2.tid(), tid);
        assert_eq!(t2.get(3).unwrap(), 0xDEAD_BEEF, "reused-tid table must remain live");
        assert_eq!(store.active_tables(), 1);
        // Ensure the hook was consumed (no stale test hook left for other tests).
        RELEASE_GAP_HOOK.with(|h| assert!(h.borrow().is_none()));
        drop(t2);
        assert_eq!(store.active_tables(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Count open backing-file descriptors whose path lives under `dir`.
    /// Backing files are unlinked at open, but Linux `/proc/self/fd` symlinks
    /// retain `<dir>/zks-paged-... (deleted)`, so this gives a race-free fd
    /// baseline even when other tests run concurrently in the same process.
    #[cfg(target_os = "linux")]
    fn open_backing_fds(dir: &std::path::Path) -> usize {
        let prefix = format!("{}/", dir.display());
        std::fs::read_dir("/proc/self/fd")
            .map(|entries| {
                entries
                    .filter_map(|e| e.ok())
                    .filter(|e| {
                        std::fs::read_link(e.path())
                            .map(|p| p.to_string_lossy().starts_with(&prefix))
                            .unwrap_or(false)
                    })
                    .count()
            })
            .unwrap_or(0)
    }

    fn clone_test_store(name: &str) -> (BlockStore, PathBuf) {
        let dir = std::env::temp_dir().join(format!("zks-paged-{}-{}", name, std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let store = BlockStore::new(Config {
            cache_bytes: 8 * 4096,
            block_bytes: 4096,
            prefetch: 0,
            policy: Policy::Clock,
            scratch_dir: dir.clone(),
            tag: name.into(),
        })
        .unwrap();
        (store, dir)
    }

    #[test]
    fn cloned_handle_remains_readable_after_original_drop_and_last_drop_releases() {
        let (store, dir) = clone_test_store("clone-drop");
        #[cfg(target_os = "linux")]
        assert_eq!(open_backing_fds(&dir), 0, "fd baseline before table creation");

        let t = store.table::<u64>(2048, "orig").unwrap();
        t.set(10, 0xCAFE_BABE).unwrap();
        assert_eq!(store.active_tables(), 1);
        #[cfg(target_os = "linux")]
        assert_eq!(open_backing_fds(&dir), 1);

        let c = t.clone();
        drop(t);
        // First drop only decrements the handle refcount: table, data and fd stay.
        assert_eq!(store.active_tables(), 1);
        assert_eq!(c.get(10).unwrap(), 0xCAFE_BABE);
        #[cfg(target_os = "linux")]
        assert_eq!(open_backing_fds(&dir), 1);

        // Last drop releases the table, its fd and its cached slot.
        drop(c);
        assert_eq!(store.active_tables(), 0);
        assert_eq!(store.cached_blocks(), 0);
        assert_eq!(store.allocated_buffers(), 0);
        #[cfg(target_os = "linux")]
        assert_eq!(open_backing_fds(&dir), 0, "fd baseline after last drop");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn release_with_outstanding_clone_decrements_only_consumed_handle() {
        let (store, dir) = clone_test_store("clone-release");
        #[cfg(target_os = "linux")]
        assert_eq!(open_backing_fds(&dir), 0);

        let t = store.table::<u64>(2048, "orig").unwrap();
        let c = t.clone();
        t.set(10, 0x1234).unwrap();
        t.release().unwrap();
        // The outstanding clone keeps the logical table (and its fd) alive.
        assert_eq!(store.active_tables(), 1);
        assert_eq!(c.get(10).unwrap(), 0x1234);
        c.set(11, 0x5678).unwrap();
        assert_eq!(c.get(11).unwrap(), 0x5678);
        #[cfg(target_os = "linux")]
        assert_eq!(open_backing_fds(&dir), 1);
        c.release().unwrap();
        assert_eq!(store.active_tables(), 0);
        #[cfg(target_os = "linux")]
        assert_eq!(open_backing_fds(&dir), 0);

        // Symmetric direction: releasing the clone first, then dropping original.
        let t2 = store.table::<u64>(2048, "second").unwrap();
        let c2 = t2.clone();
        c2.release().unwrap();
        assert_eq!(store.active_tables(), 1);
        t2.set(5, 0x9ABC).unwrap();
        assert_eq!(t2.get(5).unwrap(), 0x9ABC);
        #[cfg(target_os = "linux")]
        assert_eq!(open_backing_fds(&dir), 1);
        drop(t2);
        assert_eq!(store.active_tables(), 0);
        #[cfg(target_os = "linux")]
        assert_eq!(open_backing_fds(&dir), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn late_stale_handle_drop_after_tid_reuse_does_not_release_new_table() {
        let (store, dir) = clone_test_store("stale-clone");
        let t = store.table::<u64>(2048, "old").unwrap();
        let c = t.clone();
        let tid = t.tid();
        t.set(10, 0x1111).unwrap();

        // Store-level force release invalidates the generation even with live
        // handles; a subsequent table reuses the same tid with a new generation.
        store.drop_table(tid).unwrap();
        assert_eq!(store.active_tables(), 0);
        assert!(t.get(10).is_err());
        assert!(c.get(10).is_err());
        let t2 = store.table::<u64>(2048, "new").unwrap();
        assert_eq!(t2.tid(), tid, "replacement table must reuse the released tid");
        t2.set(3, 0xDEAD_BEEF).unwrap();
        #[cfg(target_os = "linux")]
        assert_eq!(open_backing_fds(&dir), 1);

        // Stale handles of the old generation drop after tid reuse: they must
        // not decrement the new generation's refcount or close its fd.
        drop(t);
        assert_eq!(store.active_tables(), 1);
        assert_eq!(t2.get(3).unwrap(), 0xDEAD_BEEF);
        drop(c);
        assert_eq!(store.active_tables(), 1);
        assert_eq!(t2.get(3).unwrap(), 0xDEAD_BEEF);
        #[cfg(target_os = "linux")]
        assert_eq!(open_backing_fds(&dir), 1);

        t2.release().unwrap();
        assert_eq!(store.active_tables(), 0);
        #[cfg(target_os = "linux")]
        assert_eq!(open_backing_fds(&dir), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[should_panic(expected = "clone of a released PagedTable handle")]
    fn cloning_a_stale_handle_panics_instead_of_attaching_to_reused_tid() {
        let (store, dir) = clone_test_store("stale-clone-panic");
        let t = store.table::<u64>(16, "old").unwrap();
        let tid = t.tid();
        store.drop_table(tid).unwrap();
        let _replacement = store.table::<u64>(16, "new").unwrap();
        assert_eq!(_replacement.tid(), tid);
        let _ = t.clone();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn aligned_buffers_are_64_byte_aligned() {
        let buf = AlignedBuf::new(4096).unwrap();
        assert_eq!((buf.ptr as usize) % 64, 0);
        assert_eq!(buf.as_slice().len(), 4096);
        assert!(buf.as_slice().iter().all(|&b| b == 0));
    }

    #[test]
    fn file_errors_classify_cleanly() {
        let budget = PagedError::budget("tiny");
        assert!(matches!(budget, PagedError::Budget { .. }));
        let space = PagedError::from_io("set_len", io::Error::from_raw_os_error(28));
        assert!(space.is_space() && matches!(space, PagedError::Space { .. }));
        let io_err = PagedError::from_io("pread", io::Error::from(io::ErrorKind::UnexpectedEof));
        assert!(!io_err.is_space() && matches!(io_err, PagedError::Io { .. }));
        assert!(matches!(PagedError::refusal("bad"), PagedError::Refusal { .. }));
    }
}
