//! P-06 probe: explicit bounded block store over ordinary files.
//!
//! Option C for host memory: fixed-size blocks in unlinked backing files,
//! `pread`/`pwrite` (via `std::os::unix::fs::FileExt`) for all I/O, and a
//! bounded CLOCK/LRU cache of resident buffers whose total size is `ram_budget`.
//! Nothing here is wired into the production prover; it is linked only by the
//! `p06-paging` cargo feature for the feasibility probe.
//!
//! Important caveat: `pread`/`pwrite` still pass through the OS page cache.
//! What this store bounds is the process's *own* resident buffers (and hence
//! process RSS); the kernel may keep file pages cached independently.

use std::alloc::{Layout, alloc_zeroed, dealloc};
use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Policy {
    Clock,
    Lru,
}

#[derive(Clone, Debug)]
pub struct Config {
    /// Total resident buffer budget in bytes (rounded down to whole blocks).
    pub ram_budget: usize,
    /// Fixed block size in bytes (power of two, >= 4096).
    pub block_bytes: usize,
    /// Sequential prefetch depth in blocks (0 disables prefetch).
    pub prefetch: usize,
    pub policy: Policy,
    /// Directory for backing files (files are unlinked immediately at open).
    pub dir: PathBuf,
    /// Short tag used in the optional stats line.
    pub tag: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            ram_budget: 64 << 20,
            block_bytes: 256 << 10,
            prefetch: 2,
            policy: Policy::Clock,
            dir: std::env::temp_dir().join("p06-blockstore"),
            tag: "p06".into(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Stats {
    pub element_reads: u64,
    pub element_writes: u64,
    pub block_reads: u64,
    pub block_writes: u64,
    pub bytes_read: u64,
    pub bytes_written: u64,
    /// Hits on demand accesses (including prefetched blocks).
    pub hits: u64,
    pub misses: u64,
    /// Subset of `hits` served from a block that was prefetched.
    pub prefetch_hits: u64,
    pub evictions: u64,
    pub dirty_writebacks: u64,
    pub prefetch_issues: u64,
    /// Prefetch attempts skipped because no clean/free slot was available.
    pub prefetch_dropped: u64,
    pub files_created: u64,
}

impl Stats {
    pub fn hit_rate(&self) -> f64 {
        let total = self.hits + self.misses;
        if total == 0 { 0.0 } else { self.hits as f64 / total as f64 }
    }
}

/// 64-byte aligned, zeroed buffer (sufficient for `K(u128)` and scalar types).
struct AlignedBuf {
    ptr: *mut u8,
    len: usize,
}

impl AlignedBuf {
    fn new(len: usize) -> Self {
        let layout = Layout::from_size_align(len, 64).expect("aligned block layout");
        let ptr = unsafe { alloc_zeroed(layout) };
        assert!(!ptr.is_null(), "block buffer allocation failed");
        Self { ptr, len }
    }
    fn as_slice(&self) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.ptr, self.len) }
    }
    fn as_mut_slice(&mut self) -> &mut [u8] {
        unsafe { std::slice::from_raw_parts_mut(self.ptr, self.len) }
    }
}

// SAFETY: the buffer is uniquely owned by its Slot and all access is mediated
// by the BlockStore's Mutex.
unsafe impl Send for AlignedBuf {}
unsafe impl Sync for AlignedBuf {}

impl Drop for AlignedBuf {
    fn drop(&mut self) {
        unsafe {
            dealloc(
                self.ptr,
                Layout::from_size_align(self.len, 64).expect("aligned block layout"),
            );
        }
    }
}

struct Slot {
    table: u32,
    block: u64,
    buf: AlignedBuf,
    dirty: bool,
    refbit: bool,
    prefetched: bool,
    stamp: u64,
    valid: bool,
}

struct TableFile {
    file: File,
    len_elems: usize,
    file_bytes: u64,
    last_miss_block: Option<u64>,
    seq_streak: u64,
    tag: String,
}

struct Inner {
    cfg: Config,
    slots: Vec<Slot>,
    index: HashMap<(u32, u64), usize>,
    free: Vec<usize>,
    hand: usize,
    tick: u64,
    tables: Vec<TableFile>,
    stats: Stats,
}

impl Inner {
    fn choose_slot(&mut self) -> usize {
        if let Some(s) = self.free.pop() {
            return s;
        }
        let cap = self.slots.len();
        assert!(cap > 0, "cache capacity must be positive");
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
                // All blocks referenced: force a clean victim.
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

    fn recycle(&mut self, idx: usize) -> usize {
        let s = &self.slots[idx];
        assert!(s.valid, "free/evicted slot must be valid");
        self.index.remove(&(s.table, s.block));
        if s.dirty {
            let tf = &self.tables[s.table as usize];
            let off = s.block * self.cfg.block_bytes as u64;
            tf.file
                .write_all_at(s.buf.as_slice(), off)
                .expect("pwrite backing block");
            self.stats.dirty_writebacks += 1;
            self.stats.block_writes += 1;
            self.stats.bytes_written += s.buf.len as u64;
        }
        self.stats.evictions += 1;
        self.slots[idx].valid = false;
        self.slots[idx].dirty = false;
        self.slots[idx].refbit = false;
        self.slots[idx].prefetched = false;
        idx
    }

    fn load_block(
        &mut self,
        tid: u32,
        block: u64,
        write: bool,
        prefetched: bool,
        slot_idx: usize,
    ) -> usize {
        let block_bytes = self.cfg.block_bytes;
        let file_bytes = self.tables[tid as usize].file_bytes;
        let off = block * block_bytes as u64;
        let want = block_bytes.min(file_bytes.saturating_sub(off) as usize);
        {
            let slot = &mut self.slots[slot_idx];
            let tf = &self.tables[tid as usize];
            if want > 0 {
                tf.file
                    .read_exact_at(&mut slot.buf.as_mut_slice()[..want], off)
                    .expect("pread backing block");
            }
            if want < block_bytes {
                slot.buf.as_mut_slice()[want..].fill(0);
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
        slot_idx
    }

    fn access(&mut self, tid: u32, block: u64, write: bool) -> usize {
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
            return idx;
        }
        self.stats.misses += 1;
        let seq = self.tables[tid as usize]
            .last_miss_block
            .is_some_and(|last| block == last + 1);
        {
            let tf = &mut self.tables[tid as usize];
            tf.seq_streak = if seq { tf.seq_streak + 1 } else { 1 };
            tf.last_miss_block = Some(block);
        }
        let slot = self.choose_slot();
        let idx = self.load_block(tid, block, write, false, slot);

        // Sequential prefetch: only fill otherwise-free slots (or disposable
        // prefetched slots) so prefetch never evicts live demand blocks.
        let seq_streak = self.tables[tid as usize].seq_streak;
        if self.cfg.prefetch > 0 && seq_streak >= 2 {
            let depth = self.cfg.prefetch as u64;
            let max_block = self.tables[tid as usize].file_bytes / self.cfg.block_bytes as u64;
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
                    self.recycle(v);
                }
                self.load_block(tid, nb, false, true, v);
                self.stats.prefetch_issues += 1;
            }
        }
        idx
    }
}

/// Shared bounded block store. Clone is cheap (Arc).
#[derive(Clone)]
pub struct BlockStore {
    inner: Arc<Mutex<Inner>>,
}

impl BlockStore {
    pub fn new(cfg: Config) -> Self {
        assert!(cfg.block_bytes >= 4096 && cfg.block_bytes.is_power_of_two());
        assert!(cfg.ram_budget >= cfg.block_bytes * 2, "cache must hold >= 2 blocks");
        std::fs::create_dir_all(&cfg.dir).expect("create p06 scratch dir");
        let cap = cfg.ram_budget / cfg.block_bytes;
        let slots = (0..cap)
            .map(|_| Slot {
                table: 0,
                block: 0,
                buf: AlignedBuf::new(cfg.block_bytes),
                dirty: false,
                refbit: false,
                prefetched: false,
                stamp: 0,
                valid: false,
            })
            .collect();
        let free = (0..cap).rev().collect();
        Self {
            inner: Arc::new(Mutex::new(Inner {
                free,
                cfg,
                slots,
                index: HashMap::new(),
                hand: 0,
                tick: 0,
                tables: Vec::new(),
                stats: Stats::default(),
            })),
        }
    }

    pub fn config(&self) -> Config {
        self.inner.lock().unwrap().cfg.clone()
    }

    pub fn stats(&self) -> Stats {
        self.inner.lock().unwrap().stats
    }

    pub fn stats_line(&self) -> String {
        let g = self.inner.lock().unwrap();
        let s = g.stats;
        let cap = g.slots.len();
        let cached = g.index.len();
        format!(
            "[p06-blockstore] tag={} block_bytes={} cache_budget_bytes={} capacity_blocks={} cached_blocks={} policy={:?} prefetch={} elem_reads={} elem_writes={} block_reads={} block_writes={} bytes_read={} bytes_written={} hits={} misses={} prefetch_hits={} hit_rate={:.6} evictions={} dirty_writebacks={} prefetch_issues={} prefetch_dropped={} files_created={}",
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
            s.files_created,
        )
    }

    /// Create a logical table of `len_elems` elements of `T`, backed by an
    /// unlinked ordinary file. Zero-initialized by sparse `set_len`.
    pub fn table<T: Copy + Send + Sync + 'static>(
        &self,
        len_elems: usize,
        tag: &str,
    ) -> PagedTable<T> {
        assert!(
            std::mem::align_of::<T>() <= 64,
            "PagedTable element alignment exceeds 64"
        );
        let mut g = self.inner.lock().unwrap();
        let tid = g.tables.len() as u32;
        let path: PathBuf = g
            .cfg
            .dir
            .join(format!("p06-{}-{}-{}.bin", std::process::id(), tid, tag));
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(&path)
            .expect("create backing file");
        let _ = std::fs::remove_file(&path); // unlinked immediately; fd owns storage
        let block_bytes = g.cfg.block_bytes as u64;
        let elem_bytes = std::mem::size_of::<T>() as u64;
        assert!(elem_bytes > 0 && block_bytes % elem_bytes == 0);
        let raw_bytes = (len_elems as u64) * elem_bytes;
        let file_bytes = raw_bytes.div_ceil(block_bytes) * block_bytes;
        file.set_len(file_bytes).expect("size backing file");
        g.stats.files_created += 1;
        g.tables.push(TableFile {
            file,
            len_elems,
            file_bytes,
            last_miss_block: None,
            seq_streak: 0,
            tag: tag.to_string(),
        });
        PagedTable {
            store: self.clone(),
            tid,
            len_elems,
            _marker: std::marker::PhantomData,
        }
    }
}

pub struct PagedTable<T: Copy + Send + Sync + 'static> {
    store: BlockStore,
    tid: u32,
    len_elems: usize,
    _marker: std::marker::PhantomData<T>,
}

impl<T: Copy + Send + Sync + 'static> PagedTable<T> {
    pub fn len(&self) -> usize {
        self.len_elems
    }
    pub fn is_empty(&self) -> bool {
        self.len_elems == 0
    }

    fn elem_bytes() -> usize {
        std::mem::size_of::<T>()
    }
    fn block_elems(&self) -> usize {
        self.store.config().block_bytes / Self::elem_bytes()
    }

    fn with_access<R>(&self, idx: usize, write: bool, f: impl FnOnce(&mut [u8]) -> R) -> R {
        assert!(idx < self.len_elems, "PagedTable index out of range");
        let cfg = self.store.config();
        let block = (idx * Self::elem_bytes()) as u64 / cfg.block_bytes as u64;
        let off = (idx * Self::elem_bytes()) % cfg.block_bytes;
        let mut g = self.store.inner.lock().unwrap();
        let slot = g.access(self.tid, block, write);
        f(&mut g.slots[slot].buf.as_mut_slice()[off..off + Self::elem_bytes()])
    }

    pub fn get(&self, idx: usize) -> T {
        self.with_access(idx, false, |bytes| unsafe {
            std::ptr::read_unaligned(bytes.as_ptr() as *const T)
        })
    }

    pub fn set(&self, idx: usize, val: T) {
        self.with_access(idx, true, |bytes| unsafe {
            std::ptr::write_unaligned(bytes.as_mut_ptr() as *mut T, val)
        });
    }

    /// Sequential bulk read of `out.len()` elements starting at `start`.
    pub fn load_range(&self, start: usize, out: &mut [T]) {
        assert!(start + out.len() <= self.len_elems, "load_range out of range");
        if out.is_empty() {
            return;
        }
        self.store.inner.lock().unwrap().stats.element_reads += out.len() as u64;
        let cfg = self.store.config();
        let eb = Self::elem_bytes();
        let mut done = 0;
        while done < out.len() {
            let abs = start + done;
            let block = (abs * eb) as u64 / cfg.block_bytes as u64;
            let block_off = (abs * eb) % cfg.block_bytes;
            let take_bytes = (cfg.block_bytes - block_off).min((out.len() - done) * eb);
            let take = take_bytes / eb;
            let mut g = self.store.inner.lock().unwrap();
            let slot = g.access(self.tid, block, false);
            let src = &g.slots[slot].buf.as_slice()[block_off..block_off + take_bytes];
            let dst = unsafe {
                std::slice::from_raw_parts_mut(
                    out[done..done + take].as_mut_ptr() as *mut u8,
                    take_bytes,
                )
            };
            dst.copy_from_slice(src);
            drop(g);
            done += take;
        }
    }

    /// Sequential bulk write of `src.len()` elements starting at `start`.
    pub fn store_range(&self, start: usize, src: &[T]) {
        assert!(start + src.len() <= self.len_elems, "store_range out of range");
        if src.is_empty() {
            return;
        }
        self.store.inner.lock().unwrap().stats.element_writes += src.len() as u64;
        let cfg = self.store.config();
        let eb = Self::elem_bytes();
        let mut done = 0;
        while done < src.len() {
            let abs = start + done;
            let block = (abs * eb) as u64 / cfg.block_bytes as u64;
            let block_off = (abs * eb) % cfg.block_bytes;
            let take_bytes = (cfg.block_bytes - block_off).min((src.len() - done) * eb);
            let take = take_bytes / eb;
            let mut g = self.store.inner.lock().unwrap();
            let slot = g.access(self.tid, block, true);
            let dst = &mut g.slots[slot].buf.as_mut_slice()[block_off..block_off + take_bytes];
            let s = unsafe {
                std::slice::from_raw_parts(
                    src[done..done + take].as_ptr() as *const u8,
                    take_bytes,
                )
            };
            dst.copy_from_slice(s);
            drop(g);
            done += take;
        }
    }

    /// Streaming in-place fold: `out[i] = f(in[2i], in[2i+1])`, halving the
    /// logical length each call. Strictly sequential read (blocks 2b, 2b+1)
    /// and sequential write (block b), no full-table allocation.
    pub fn fold_in_place_with(&mut self, f: impl Fn(T, T) -> T) {
        assert!(self.len_elems.is_multiple_of(2), "fold requires even length");
        // Keep scratch buffers <= 1.5 * block_bytes (small fixed overhead
        // outside the cache budget).
        let chunk = (self.block_elems() / 2).max(1);
        let half = self.len_elems / 2;
        let mut in_buf = zero_vec::<T>(chunk * 2);
        let mut out_buf = zero_vec::<T>(chunk);
        let mut out_start = 0usize;
        while out_start < half {
            let count = (half - out_start).min(chunk);
            let in_start = 2 * out_start;
            let in_count = count * 2;
            self.load_range(in_start, &mut in_buf[..in_count]);
            for j in 0..count {
                out_buf[j] = f(in_buf[2 * j], in_buf[2 * j + 1]);
            }
            self.store_range(out_start, &out_buf[..count]);
            out_start += count;
        }
        self.len_elems = half;
    }
}

/// Return a zero-initialized Vec<T> for internal scratch buffers (T must have
/// an all-zero-bit valid representation, e.g. K(u128) or integers).
fn zero_vec<T: Copy>(n: usize) -> Vec<T> {
    let mut v = Vec::with_capacity(n);
    let bytes = unsafe {
        std::slice::from_raw_parts_mut(v.as_mut_ptr() as *mut u8, n * std::mem::size_of::<T>())
    };
    bytes.fill(0);
    unsafe { v.set_len(n) };
    v
}

static _STATIC_COUNTER: AtomicU64 = AtomicU64::new(0);
pub fn unique_tag() -> String {
    format!("p{}", _STATIC_COUNTER.fetch_add(1, Ordering::Relaxed))
}

pub fn scratch_dir(base: &Path, tag: &str) -> PathBuf {
    base.join(tag)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_store(tag: &str, budget: usize, block: usize, prefetch: usize) -> BlockStore {
        BlockStore::new(Config {
            ram_budget: budget,
            block_bytes: block,
            prefetch,
            policy: Policy::Clock,
            dir: std::env::temp_dir().join(format!("p06-unit-{tag}-{}", std::process::id())),
            tag: tag.into(),
        })
    }

    #[test]
    fn random_and_sequential_roundtrip_matches_vec() {
        let store = test_store("roundtrip", 4 * 4096, 4096, 2);
        let n = 40_000;
        let mut expected = vec![0u64; n];
        let mut t = store.table::<u64>(n, "t");
        for i in 0..n {
            let v = (i as u64).wrapping_mul(1_000_003) ^ 0x5a5a;
            t.set(i, v);
            expected[i] = v;
        }
        for i in (0..n).rev() {
            assert_eq!(t.get(i), expected[i]);
        }
        let mut buf = vec![0u64; 3333];
        t.load_range(12345, &mut buf);
        assert_eq!(&buf[..], &expected[12345..12345 + 3333]);
    }

    #[test]
    fn fold_matches_in_place_vec() {
        let store = test_store("fold", 8 * 4096, 4096, 2);
        let n = 1 << 16;
        let mut t = store.table::<u64>(n, "fold");
        let init: Vec<u64> = (0..n).map(|i| (i as u64 * 17 + 3) % 1000).collect();
        t.store_range(0, &init);
        let mut expected = init;
        let chal = 7u64;
        let f = |a: u64, b: u64| a.wrapping_add(chal.wrapping_mul(a.wrapping_add(b)));
        for _ in 0..16 {
            for i in 0..expected.len() / 2 {
                expected[i] = f(expected[2 * i], expected[2 * i + 1]);
            }
            expected.truncate(expected.len() / 2);
            t.fold_in_place_with(f);
            assert_eq!(t.len(), expected.len());
        }
        let mut got = vec![0u64; 1];
        t.load_range(0, &mut got);
        assert_eq!(got[0], expected[0]);
    }

    #[test]
    fn cache_budget_is_bounded_and_stats_populated() {
        let store = test_store("budget", 4 * 4096, 4096, 1);
        let n = 1 << 16;
        let mut t = store.table::<u64>(n, "stream");
        let data: Vec<u64> = (0..n).map(|i| i as u64).collect();
        t.store_range(0, &data);
        let mut got = vec![0u64; n];
        t.load_range(0, &mut got);
        assert_eq!(got, data);
        let s = store.stats();
        assert!(s.bytes_read > 0 && s.bytes_written > 0);
        assert!(s.hits > 0 && s.misses > 0);
        assert!(s.prefetch_issues > 0);
        assert!(store.config().ram_budget / store.config().block_bytes == 4);
    }
}
