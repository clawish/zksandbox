//! F-48e.4 slice-3h: execution trace staged in the proof's own paged store.
//!
//! The dense `Vec<TraceRecord>` (~64 MiB at batch `T=2^20`) plus its per-record
//! `Arc<Row>` heap (~32 MiB) dominate the witness-phase resident floor. Here
//! each record's scalar fields are packed into 7 `u64` words (56 B/record,
//! ~58.7 MiB logical) in one `PagedTable` of the proof's single shared
//! `BlockStore`; the `Arc<Row>` is not stored at all and is reconstructed on
//! demand from the staged `PagedRom` through a bounded LRU cache.
//!
//! Both witness builders (`PagedWitnessRows` and `PagedCompact`) consume
//! bounded reconstructed chunks, so no second dense O(T) copy is ever made.
//! The dense fallback (no paging plan / A<24 / test-disable) is untouched.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use zks_isa::bytecode::{Row, TraceRecord};
use zks_paged::{BlockStore, PagedError, PagedTable};

use crate::paged_rom::PagedRom;

pub(crate) const WORDS_PER_RECORD: usize = 7;
const STAGE_CHUNK: usize = 1 << 12;

fn checked<T>(r: Result<T, PagedError>) -> T {
    r.unwrap_or_else(|e| {
        panic!(
            "out-of-model host failure: zks-paged trace staging failed: {e}; no proof and no receipt produced"
        )
    })
}

#[cfg(test)]
#[inline]
fn words_from_record(r: &TraceRecord) -> [u64; WORDS_PER_RECORD] {
    [
        r.v1,
        r.v2,
        r.rd_val,
        r.ram_old,
        u64::from(r.upc) | (u64::from(r.ram_idx) << 32),
        u64::from(r.dynu) | (u64::from(r.next_upc) << 32),
        u64::from(r.rs1) | (u64::from(r.rs2) << 8) | (u64::from(r.rd) << 16),
    ]
}

#[inline]
fn record_from_words(w: &[u64], rom: Arc<Row>) -> TraceRecord {
    assert_eq!(w.len(), WORDS_PER_RECORD);
    TraceRecord {
        rom,
        v1: w[0],
        v2: w[1],
        rd_val: w[2],
        ram_old: w[3],
        upc: w[4] as u32,
        ram_idx: (w[4] >> 32) as u32,
        dynu: w[5] as u32,
        next_upc: (w[5] >> 32) as u32,
        rs1: w[6] as u8,
        rs2: (w[6] >> 8) as u8,
        rd: (w[6] >> 16) as u8,
    }
}

/// Bounded `upc -> Arc<Row>` cache backed by the staged `PagedRom`.
pub(crate) struct RomRowCache<'a> {
    rom: &'a PagedRom,
    rows: HashMap<u32, Arc<Row>>,
    order: VecDeque<u32>,
    cap: usize,
}

impl<'a> RomRowCache<'a> {
    pub(crate) fn new(rom: &'a PagedRom, cap: usize) -> Self {
        Self {
            rom,
            rows: HashMap::new(),
            order: VecDeque::new(),
            cap,
        }
    }

    pub(crate) fn row(&mut self, upc: u32) -> Arc<Row> {
        if let Some(row) = self.rows.get(&upc) {
            return Arc::clone(row);
        }
        let row = Arc::new(self.rom.load_row(upc as usize));
        if self.rows.len() >= self.cap {
            if let Some(evicted) = self.order.pop_front() {
                self.rows.remove(&evicted);
            }
        }
        self.rows.insert(upc, Arc::clone(&row));
        self.order.push_back(upc);
        row
    }
}

/// Streaming trace stager used during VM execution: packed cycles are written
/// directly to the backing file in bounded chunks, so no dense
/// `Vec<TraceRecord>` or per-record `Arc<Row>` ever coexists with `vm.ram`.
pub(crate) struct PagedTraceBuilder {
    table: PagedTable<u64>,
    buf: Vec<u64>,
    len: usize,
}

impl PagedTraceBuilder {
    pub(crate) fn new(store: &BlockStore, max_records: usize) -> Self {
        let table = checked(store.table(max_records * WORDS_PER_RECORD, "pv-trace"));
        Self {
            table,
            buf: Vec::with_capacity(STAGE_CHUNK * WORDS_PER_RECORD),
            len: 0,
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.len + self.buf.len() / WORDS_PER_RECORD
    }

    pub(crate) fn push(&mut self, words: [u64; WORDS_PER_RECORD]) {
        assert!(self.len < self.table.len() / WORDS_PER_RECORD, "trace exceeds staging table");
        self.buf.extend_from_slice(&words);
        if self.buf.len() >= self.buf.capacity() {
            self.flush();
        }
    }

    fn flush(&mut self) {
        if self.buf.is_empty() {
            return;
        }
        checked(self.table.store_range_direct(self.len * WORDS_PER_RECORD, &self.buf));
        self.len += self.buf.len() / WORDS_PER_RECORD;
        self.buf.clear();
    }

    pub(crate) fn finish(mut self) -> PagedTrace {
        self.flush();
        PagedTrace { table: self.table, len: self.len }
    }
}

/// One proof's execution trace, staged in its shared `BlockStore`.
pub(crate) struct PagedTrace {
    table: PagedTable<u64>,
    len: usize,
}

impl PagedTrace {
    /// Test helper: stage a dense trace for dense-vs-paged equivalence tests.
    #[cfg(test)]
    pub(crate) fn from_dense(store: &BlockStore, trace: &[TraceRecord]) -> Self {
        let len = trace.len();
        let table = checked(store.table(len * WORDS_PER_RECORD, "pv-trace"));
        let mut buf = Vec::with_capacity(STAGE_CHUNK * WORDS_PER_RECORD);
        let mut start = 0usize;
        for chunk in trace.chunks(STAGE_CHUNK) {
            buf.clear();
            for r in chunk {
                buf.extend_from_slice(&words_from_record(r));
            }
            // Direct backing-file write: the dense trace is still resident, so
            // filling the bounded cache here would double the peak RSS.
            checked(table.store_range_direct(start * WORDS_PER_RECORD, &buf));
            start += chunk.len();
        }
        Self { table, len }
    }

    pub(crate) fn len(&self) -> usize {
        self.len
    }

    /// Load `[start..start+count)` records into `out` (reused buffer) with
    /// `Arc<Row>` resolved through `row_of`.
    pub(crate) fn load_chunk(
        &self,
        start: usize,
        count: usize,
        out: &mut Vec<TraceRecord>,
        row_of: &mut impl FnMut(u32) -> Arc<Row>,
    ) {
        assert!(start + count <= self.len, "paged trace chunk out of range");
        let want = count * WORDS_PER_RECORD;
        let mut buf = vec![0u64; want];
        checked(self.table.load_range(start * WORDS_PER_RECORD, &mut buf));
        out.clear();
        out.reserve(count);
        for w in buf.as_chunks::<WORDS_PER_RECORD>().0 {
            out.push(record_from_words(w, row_of(w[4] as u32)));
        }
    }

    pub(crate) fn for_each_chunk(
        &self,
        chunk_records: usize,
        row_of: &mut impl FnMut(u32) -> Arc<Row>,
        f: &mut dyn FnMut(usize, &[TraceRecord]),
    ) {
        assert!(chunk_records > 0);
        let mut out = Vec::with_capacity(chunk_records);
        let mut start = 0usize;
        while start < self.len {
            let n = (self.len - start).min(chunk_records);
            self.load_chunk(start, n, &mut out, row_of);
            f(start, &out);
            start += n;
        }
    }

    pub(crate) fn release(self) {
        checked(self.table.release());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zks_paged::Config;

    fn tagged_fd_count(tag: &str) -> usize {
        std::fs::read_dir("/proc/self/fd")
            .map(|d| {
                d.flatten()
                    .filter(|e| {
                        std::fs::read_link(e.path())
                            .map(|p| p.to_string_lossy().contains(tag))
                            .unwrap_or(false)
                    })
                    .count()
            })
            .unwrap_or(0)
    }

    #[test]
    fn paged_trace_roundtrips_records_and_releases_table() {
        let rows: Vec<Arc<Row>> = (0..16)
            .map(|i| {
                let mut row = Row::default();
                row.upc = i;
                row.rs1 = (i % 32) as u8;
                row.rs2 = ((i / 2) % 32) as u8;
                Arc::new(row)
            })
            .collect();
        let trace: Vec<TraceRecord> = (0..(1 << 13) + 5)
            .map(|i| TraceRecord {
                rom: Arc::clone(&rows[i % rows.len()]),
                v1: i as u64 * 3,
                v2: i as u64 * 7,
                rd_val: i as u64 * 11,
                ram_old: i as u64 * 13,
                upc: (i % rows.len()) as u32,
                ram_idx: (i % 1024) as u32,
                dynu: (i % 17) as u32,
                next_upc: ((i + 1) % rows.len()) as u32,
                rs1: (i % 32) as u8,
                rs2: ((i / 2) % 32) as u8,
                rd: (i % 31) as u8,
            })
            .collect();
        let dir = std::env::temp_dir().join(format!("zks-paged-trace-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let tag = format!("pv-trace-test-{}", std::process::id());
        let store = BlockStore::new(Config {
            cache_bytes: 1 << 20,
            block_bytes: 4096,
            prefetch: 0,
            policy: zks_paged::Policy::Clock,
            scratch_dir: dir.clone(),
            tag: tag.clone(),
        })
        .unwrap();
        let before = tagged_fd_count(&tag);
        let staged = PagedTrace::from_dense(&store, &trace);
        let mut got = Vec::new();
        staged.for_each_chunk(
            1024,
            &mut |upc| Arc::clone(&rows[upc as usize]),
            &mut |start, chunk| {
                assert_eq!(start % 1024, 0);
                got.extend_from_slice(chunk);
            },
        );
        assert_eq!(got.len(), trace.len());
        for (a, b) in got.iter().zip(trace.iter()) {
            assert_eq!(a.v1, b.v1);
            assert_eq!(a.v2, b.v2);
            assert_eq!(a.rd_val, b.rd_val);
            assert_eq!(a.ram_old, b.ram_old);
            assert_eq!(a.upc, b.upc);
            assert_eq!(a.ram_idx, b.ram_idx);
            assert_eq!(a.dynu, b.dynu);
            assert_eq!(a.next_upc, b.next_upc);
            assert_eq!(a.rs1, b.rs1);
            assert_eq!(a.rs2, b.rs2);
            assert_eq!(a.rd, b.rd);
            assert_eq!(a.rom.upc, b.rom.upc);
        }
        staged.release();
        assert_eq!(store.active_tables(), 0);
        assert_eq!(tagged_fd_count(&tag), before);
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
