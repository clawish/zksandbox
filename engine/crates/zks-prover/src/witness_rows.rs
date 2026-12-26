//! F-48e.4 — bounded CPU witness `w` row source (prover-only).
//!
//! `w` is the packed CPU/SIMD witness matrix: `q = T / 2^c` rows of `NW` bits
//! each (~530 MiB at batch `T=2^20`). Previously `prove_execution` materialized
//! the whole `Vec<PackedBits>` and kept it live through `build_paged_g` and
//! `zks_spartan::spartan::prove`. Here rows are built one chunk at a time from
//! the trace and written into the proof's own `BlockStore` as one
//! `PagedTable<u64>`, and consumers read bounded row slices instead.
//!
//! `PagedWitnessRow` implements `zks_spartan::r1cs::BitRow`, so Spartan's
//! existing `prove` consumes paged rows through `packed_words()` /
//! `for_each_one()` with **zero changes to verifier-shared crates** and
//! byte-identical transcript/proof output. `packed_words()` loads one row
//! into a per-thread bounded buffer (one row per rayon worker) with a
//! last-row cache, avoiding repeated `PagedTable::load_range` calls when
//! consecutive accesses hit the same row.
//!
//! Paged I/O failures are out-of-model host errors (same fatal policy as the
//! paged PCS path), never a guest status.

use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use zks_circuit::circuit::{Params, witness_packed_row_words};
use zks_isa::bytecode::TraceRecord;
use zks_paged::{BlockStore, PagedError, PagedTable};
use zks_spartan::r1cs::BitRow;
use zks_sumcheck::PackedBits;

fn ok<T>(r: Result<T, PagedError>) -> T {
    r.unwrap_or_else(|e| {
        panic!(
            "out-of-model host failure: zks-paged witness-w operation failed: {e}; no proof and no receipt produced"
        )
    })
}

/// Small bit-source trait over dense `Vec<PackedBits>` and paged `w`.
/// Consumers request one row's words into a caller-owned bounded buffer; no
/// whole-`w` accessor is exposed.
pub(crate) trait WitnessRows {
    fn num_rows(&self) -> usize;
    fn row_bits(&self) -> usize;
    fn row_words_len(&self) -> usize;
    fn load_row_words(&self, u: usize, out: &mut [u64]);
    /// Bulk contiguous row load for streaming consumers (`out.len()` is a
    /// multiple of `row_words_len()`). Implementations keep the caller's
    /// bounded buffer size; paged `w` issues one `load_range` per chunk
    /// instead of one per row, reducing cache-lock/lookup overhead.
    fn load_rows_words(&self, start: usize, out: &mut [u64]) {
        let wpr = self.row_words_len();
        assert_eq!(out.len() % wpr, 0, "witness row slab buffer size");
        for (k, chunk) in out.chunks_exact_mut(wpr).enumerate() {
            self.load_row_words(start + k, chunk);
        }
    }
    #[cfg_attr(not(test), allow(dead_code))]
    fn row_bit(&self, u: usize, i: usize) -> bool;
}

/// Dense fallback (A<24 / no plan / test-disable).
pub(crate) struct DenseWitnessRows<'a>(pub &'a [PackedBits]);

impl WitnessRows for DenseWitnessRows<'_> {
    fn num_rows(&self) -> usize {
        self.0.len()
    }
    fn row_bits(&self) -> usize {
        self.0.first().map_or(0, PackedBits::len)
    }
    fn row_words_len(&self) -> usize {
        self.0.first().map_or(0, |r| r.words().len())
    }
    fn load_row_words(&self, u: usize, out: &mut [u64]) {
        let src = self.0[u].words();
        assert_eq!(src.len(), out.len(), "witness row word buffer size");
        out.copy_from_slice(src);
    }
    fn load_rows_words(&self, start: usize, out: &mut [u64]) {
        let wpr = self.row_words_len();
        assert_eq!(out.len() % wpr, 0, "witness row slab buffer size");
        for (k, chunk) in out.chunks_exact_mut(wpr).enumerate() {
            chunk.copy_from_slice(self.0[start + k].words());
        }
    }
    fn row_bit(&self, u: usize, i: usize) -> bool {
        self.0[u].bit(i)
    }
}

/// Paged `w` in the proof's own bounded `BlockStore`.
pub(crate) struct PagedWitnessRows {
    table: Arc<PagedTable<u64>>,
    q: usize,
    bits: usize,
    wpr: usize,
}

impl PagedWitnessRows {
    /// Stream `w` out of `trace` in bounded row chunks. The trace is already
    /// live at this point in `prove_execution` (compact witnesses are built
    /// from it immediately afterwards), so this does not extend trace lifetime.
    pub(crate) fn build(
        store: &BlockStore,
        trace: &[TraceRecord],
        params: &Params,
        exit_code: u64,
    ) -> Self {
        let cc = zks_circuit::circuit::Cols::new(params);
        let n = params.cycles();
        assert!(
            !trace.is_empty() && trace.len().is_multiple_of(n),
            "trace length must be a nonzero multiple of 2^c"
        );
        let q = trace.len() / n;
        let bits = cc.nw;
        let wpr = bits.div_ceil(64);
        let table = Arc::new(ok(store.table(q * wpr, "w-bits")));
        // ~1 MiB row-slab per chunk, capped at 64 rows (bounded fixed buffer).
        let chunk_rows = ((1usize << 20) / (wpr * 8).max(1)).clamp(1, 64);
        let mut buf = vec![0u64; chunk_rows * wpr];
        for start in (0..q).step_by(chunk_rows) {
            let count = (q - start).min(chunk_rows);
            for (k, j) in (start..start + count).enumerate() {
                witness_packed_row_words(
                    trace,
                    j,
                    params,
                    Some(exit_code),
                    &mut buf[k * wpr..(k + 1) * wpr],
                );
            }
            ok(table.store_range(start * wpr, &buf[..count * wpr]));
        }
        PagedWitnessRows { table, q, bits, wpr }
    }

    /// One lightweight `BitRow` handle per instance (q × ~48 B, ~0.8 MiB at
    /// batch), sharing the single paged table via `Arc`.
    pub(crate) fn row_handles(&self) -> Vec<PagedWitnessRow> {
        (0..self.q)
            .map(|row| PagedWitnessRow {
                table: Arc::clone(&self.table),
                row,
                wpr: self.wpr,
                bits: self.bits,
            })
            .collect()
    }
}

impl Drop for PagedWitnessRows {
    fn drop(&mut self) {
        if std::env::var_os("ZKS_W_ROW_STATS").is_some() {
            let h = ROW_CACHE_HITS.load(Ordering::Relaxed);
            let m = ROW_CACHE_MISSES.load(Ordering::Relaxed);
            let rate = if h + m == 0 { 0.0 } else { h as f64 / (h + m) as f64 };
            eprintln!(
                "[w-rows] last_row_cache_hits={h} misses={m} hit_rate={rate:.4}"
            );
        }
    }
}

impl WitnessRows for PagedWitnessRows {
    fn num_rows(&self) -> usize {
        self.q
    }
    fn row_bits(&self) -> usize {
        self.bits
    }
    fn row_words_len(&self) -> usize {
        self.wpr
    }
    fn load_row_words(&self, u: usize, out: &mut [u64]) {
        assert_eq!(out.len(), self.wpr, "witness row word buffer size");
        ok(self.table.load_range(u * self.wpr, out));
    }
    fn load_rows_words(&self, start: usize, out: &mut [u64]) {
        assert_eq!(out.len() % self.wpr, 0, "witness row slab buffer size");
        ok(self.table.load_range(start * self.wpr, out));
    }
    fn row_bit(&self, u: usize, i: usize) -> bool {
        assert!(i < self.bits, "witness bit index out of range");
        let w = ok(self.table.get(u * self.wpr + i / 64));
        (w >> (i % 64)) & 1 == 1
    }
}

struct RowCache {
    /// Bounded buffer for the most recently loaded `w` row on this thread.
    words: Vec<u64>,
    /// Identity of the paged table backing `words` (prevents stale hits if
    /// two distinct proof stores are used on the same thread, e.g. in tests).
    table_ptr: usize,
    row: Option<usize>,
    wpr: usize,
}

impl RowCache {
    const fn new() -> Self {
        RowCache { words: Vec::new(), table_ptr: 0, row: None, wpr: 0 }
    }
}

static ROW_CACHE_HITS: AtomicU64 = AtomicU64::new(0);
static ROW_CACHE_MISSES: AtomicU64 = AtomicU64::new(0);

thread_local! {
    /// Per-thread last-row cache for `ROW_WORDS` (one row per rayon worker).
    static ROW_CACHE: RefCell<RowCache> = const { RefCell::new(RowCache::new()) };
    /// Debug-only guard: true while `packed_words()` is loading a row or
    /// `for_each_one()` holds a live slice from `ROW_CACHE`.
    static ROW_WORDS_BUSY: Cell<bool> = const { Cell::new(false) };
}

/// Debug-only re-entrancy / live-slice guard for `ROW_CACHE`.
///
/// `BitRow::packed_words(&self) -> Option<&[u64]>` returns a plain slice with
/// no drop token, so the borrow cannot be tracked by Rust's borrow checker.
/// Under `debug_assertions`, any nested `packed_words()` call — including one
/// made from inside a `for_each_one()` closure while its slice is live, or a
/// re-entrant call during a cache miss load — panics here instead of silently
/// aliasing/overwriting the thread-local row buffer.
struct BusyGuard;

impl BusyGuard {
    fn enter() -> Self {
        if cfg!(debug_assertions) {
            ROW_WORDS_BUSY.with(|busy| {
                assert!(
                    !busy.get(),
                    "PagedWitnessRow::packed_words called while another ROW_WORDS slice is live on this thread (single-slice-per-thread invariant)"
                );
                busy.set(true);
            });
        }
        BusyGuard
    }
}

impl Drop for BusyGuard {
    fn drop(&mut self) {
        if cfg!(debug_assertions) {
            ROW_WORDS_BUSY.with(|busy| busy.set(false));
        }
    }
}

/// `BitRow` view onto one paged `w` row.
///
/// **Invariant (single slice per thread):** `packed_words()` returns a slice
/// into `ROW_CACHE`, a thread-local buffer reused on the next call. A consumer
/// must not hold two `ROW_CACHE` slices at once on the same thread, and must
/// not call `packed_words()` / `for_each_one()` while a slice from an earlier
/// call is still live. All Spartan/PCS consumers obey this (they consume one
/// row's words within a loop iteration before advancing to the next row).
/// Under `debug_assertions`, `BusyGuard` panics on re-entrancy and on any
/// `packed_words()` call issued from inside `for_each_one()`.
pub(crate) struct PagedWitnessRow {
    table: Arc<PagedTable<u64>>,
    row: usize,
    wpr: usize,
    bits: usize,
}

impl PagedWitnessRow {
    /// Return this row's words from the thread-local cache, loading only on a
    /// table/row change. Caller must uphold the single-slice-per-thread
    /// invariant (enforced by `BusyGuard` at the public `BitRow` entry points).
    fn words_for_row(&self) -> &[u64] {
        ROW_CACHE.with_borrow_mut(|cache| {
            let ptr = Arc::as_ptr(&self.table) as usize;
            if cache.table_ptr != ptr
                || cache.row != Some(self.row)
                || cache.wpr != self.wpr
                || cache.words.len() < self.wpr
            {
                ROW_CACHE_MISSES.fetch_add(1, Ordering::Relaxed);
                if cache.words.len() < self.wpr {
                    cache.words.resize(self.wpr, 0);
                }
                ok(self.table.load_range(self.row * self.wpr, &mut cache.words[..self.wpr]));
                cache.table_ptr = ptr;
                cache.row = Some(self.row);
                cache.wpr = self.wpr;
            } else {
                ROW_CACHE_HITS.fetch_add(1, Ordering::Relaxed);
            }
            // SAFETY: `ROW_CACHE` is thread-local and never shrunk/reallocated
            // while a returned slice is live; `BusyGuard` (debug) plus the
            // documented single-slice-per-thread invariant prevent overlapping
            // mutable reuse of `cache.words`. The slice's lifetime is tied to
            // `&self` by the `BitRow` trait signature.
            unsafe { std::slice::from_raw_parts(cache.words.as_ptr(), self.wpr) }
        })
    }
}

impl BitRow for PagedWitnessRow {
    fn bit_len(&self) -> usize {
        self.bits
    }

    fn bit(&self, i: usize) -> bool {
        assert!(i < self.bits, "witness bit index out of range");
        let ptr = Arc::as_ptr(&self.table) as usize;
        let cached = ROW_CACHE.with_borrow(|cache| {
            if cache.table_ptr == ptr
                && cache.row == Some(self.row)
                && cache.wpr == self.wpr
                && i / 64 < cache.words.len()
            {
                Some((cache.words[i / 64] >> (i % 64)) & 1 == 1)
            } else {
                None
            }
        });
        if let Some(b) = cached {
            return b;
        }
        let w = ok(self.table.get(self.row * self.wpr + i / 64));
        (w >> (i % 64)) & 1 == 1
    }

    fn packed_words(&self) -> Option<&[u64]> {
        let _guard = BusyGuard::enter();
        Some(self.words_for_row())
    }

    fn for_each_one<F: FnMut(usize)>(&self, mut f: F) {
        let words = self.words_for_row();
        let _guard = BusyGuard::enter();
        for (wi, &w) in words.iter().enumerate() {
            let mut m = w;
            while m != 0 {
                let b = m.trailing_zeros() as usize;
                m &= m - 1;
                f(wi * 64 + b);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc as StdArc;
    use zks_circuit::circuit::witness_packed;
    use zks_isa::bytecode::Row;
    use zks_paged::{Config, Policy};
    use zks_spartan::r1cs::{RelationField, R1CS, SparseMatrix};
    use zks_spartan::spartan::prove;
    use zks_transcript::Transcript;

    fn toy_trace() -> (Vec<TraceRecord>, Params) {
        let params = Params { ram_log_words: 4, log_cycles: 2 };
        let mut trace = Vec::new();
        for j in 0..2u64 {
            for t in 0..4u64 {
                trace.push(TraceRecord {
                    rom: StdArc::new(Row::default()),
                    v1: 0x1122_3344_5566_7788u64.wrapping_mul(j + 1).wrapping_add(t),
                    v2: 0x0f0e_0d0c_0b0a_0908u64 ^ (t << 3) ^ (j << 9),
                    rd_val: 0xdead_beef_cafe_0000u64 + t * 7 + j * 13,
                    ram_old: 0x1234_5678_9abc_def0u64 ^ (t * 11 + j * 17),
                    upc: (t % 2) as u32,
                    ram_idx: (t + j) as u32,
                    dynu: 1,
                    next_upc: ((t + 1) % 2) as u32,
                    rs1: (t + 1) as u8,
                    rs2: (t + 2) as u8,
                    rd: (t + 3) as u8,
                });
            }
        }
        (trace, params)
    }

    #[test]
    fn paged_w_matches_dense_bit_for_bit_and_spartan_proof_bytes() {
        let (trace, params) = toy_trace();
        let dense = witness_packed(&trace, &params, Some(7));
        let dir = std::env::temp_dir().join(format!("zks-w-row-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let store = BlockStore::new(Config {
            cache_bytes: 1 << 20,
            block_bytes: 4096,
            prefetch: 0,
            policy: Policy::Clock,
            scratch_dir: dir.clone(),
            tag: "w-rows-test".into(),
        })
        .unwrap();
        let paged = PagedWitnessRows::build(&store, &trace, &params, 7);
        assert_eq!(paged.num_rows(), dense.len());
        assert_eq!(paged.row_bits(), dense[0].len());
        assert_eq!(paged.row_words_len(), dense[0].words().len());
        let mut buf = vec![0u64; paged.row_words_len()];
        for u in 0..dense.len() {
            paged.load_row_words(u, &mut buf);
            assert_eq!(buf.as_slice(), dense[u].words(), "row {u} words");
            for i in 0..dense[u].len() {
                assert_eq!(paged.row_bit(u, i), dense[u].bit(i), "row {u} bit {i}");
            }
        }
        // Bulk slab load (used by g-bits direct segments) matches dense rows.
        let wpr = paged.row_words_len();
        let mut slab = vec![0u64; dense.len() * wpr];
        paged.load_rows_words(0, &mut slab);
        let dense_rows = DenseWitnessRows(&dense);
        let mut dense_slab = vec![0u64; dense.len() * wpr];
        dense_rows.load_rows_words(0, &mut dense_slab);
        assert_eq!(slab, dense_slab, "bulk row slab must match dense");
        let handles = paged.row_handles();
        for (u, h) in handles.iter().enumerate() {
            assert_eq!(h.packed_words(), Some(dense[u].words()), "BitRow words row {u}");
            let ones: Vec<usize> = {
                let mut v = Vec::new();
                h.for_each_one(|i| v.push(i));
                v
            };
            let want: Vec<usize> = (0..dense[u].len()).filter(|&i| dense[u].bit(i)).collect();
            assert_eq!(ones, want, "for_each_one row {u}");
        }
        // Same Spartan transcript/proof with dense vs paged BitRow handles.
        let rho = 2usize;
        let nu = (paged.row_bits().ilog2() as usize) + 1;
        let mat = || SparseMatrix::new(rho, nu, []);
        let rels = [R1CS::new(RelationField::B, rho, nu, mat(), mat(), mat())];
        let mut tr_dense = Transcript::new(b"w-equivalence-test", zks_transcript::Hasher::Sha256);
        let mut tr_paged = Transcript::new(b"w-equivalence-test", zks_transcript::Hasher::Sha256);
        let sp_dense = prove(&rels, &dense, &[], &mut tr_dense, b"vsp", None, None, None, true);
        let sp_paged = prove(&rels, &handles, &[], &mut tr_paged, b"vsp", None, None, None, true);
        assert_eq!(sp_dense, sp_paged, "Spartan proof bytes must match");
        drop(handles);
        drop(paged);
        assert_eq!(store.active_tables(), 0, "paged w table released");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn last_row_cache_avoids_repeated_paged_loads() {
        let (trace, params) = toy_trace();
        let dir = std::env::temp_dir().join(format!("zks-w-cache-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let store = BlockStore::new(Config {
            cache_bytes: 1 << 20,
            block_bytes: 4096,
            prefetch: 0,
            policy: Policy::Clock,
            scratch_dir: dir.clone(),
            tag: "w-cache-test".into(),
        })
        .unwrap();
        let paged = PagedWitnessRows::build(&store, &trace, &params, 7);
        let handles = paged.row_handles();
        let wpr = paged.row_words_len();
        let before = store.stats().element_reads;
        // Copy out of the thread-local buffer before the next packed_words()
        // call (single-slice-per-thread invariant).
        let first = handles[0].packed_words().unwrap().to_vec();
        assert_eq!(first.len(), wpr);
        let after_first = store.stats().element_reads;
        assert!(after_first > before, "first access must load the row");
        assert_eq!(handles[0].packed_words().unwrap(), first.as_slice());
        assert_eq!(
            store.stats().element_reads,
            after_first,
            "same-row packed_words must hit the last-row cache"
        );
        assert_eq!(handles[0].bit(1), first[0] >> 1 & 1 == 1);
        assert_eq!(
            store.stats().element_reads,
            after_first,
            "bit() must use the cached row"
        );
        let other = handles[1].packed_words().unwrap();
        assert_eq!(
            store.stats().element_reads - after_first,
            wpr as u64,
            "row change must load exactly one row"
        );
        assert_ne!(other, first.as_slice());
        drop(handles);
        drop(paged);
        assert_eq!(store.active_tables(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "single-slice-per-thread invariant")]
    fn busy_guard_panics_on_overlapping_packed_words() {
        let (trace, params) = toy_trace();
        let dir = std::env::temp_dir().join(format!("zks-w-guard-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let store = BlockStore::new(Config {
            cache_bytes: 1 << 20,
            block_bytes: 4096,
            prefetch: 0,
            policy: Policy::Clock,
            scratch_dir: dir.clone(),
            tag: "w-guard-test".into(),
        })
        .unwrap();
        let paged = PagedWitnessRows::build(&store, &trace, &params, 7);
        let handles = paged.row_handles();
        // Nested packed_words() while for_each_one holds a live ROW_WORDS slice.
        handles[0].for_each_one(|_| {
            let _ = handles[1].packed_words();
        });
    }
}
