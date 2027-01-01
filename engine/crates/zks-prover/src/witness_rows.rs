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
//! byte-identical transcript/proof output.
//!
//! F-58 slice 1 (paged-`w` read-path recovery): instead of loading one 16 KiB
//! row per `packed_words()` miss (~4% last-row hit rate on Spartan scans,
//! 98,305 / 393,217 `load_range` calls on CT / batch in P-13), each rayon
//! worker keeps one bounded contiguous **row slab** (`SLAB_ROWS` rows, 256 KiB
//! = one `zks-paged` block at production `wpr=2048`) keyed by a monotonic
//! `table_id` (never `Arc` address). A slab miss issues one sequential
//! `load_range` for the whole slab; all rows in that slab then evaluate every
//! relation and round contribution from the worker's buffer without further
//! paged reads. Rayon parallelism stays over contiguous instance slabs, so
//! reduction order and proof bytes remain deterministic and identical across
//! thread counts. `active_tables()`/release and the F-48e paging model are
//! unchanged; no flat `w`/`g` is materialised.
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

/// Monotonic process-wide table generation. Never reused within the process
/// lifetime (unlike `Arc::as_ptr`, which an allocator can hand back to a later
/// proof after the previous table is dropped on the same thread).
static NEXT_TABLE_ID: AtomicU64 = AtomicU64::new(1);

/// Paged `w` in the proof's own bounded `BlockStore`.
pub(crate) struct PagedWitnessRows {
    table: Arc<PagedTable<u64>>,
    table_id: u64,
    q: usize,
    bits: usize,
    wpr: usize,
}

impl PagedWitnessRows {
    /// Stream `w` out of a dense `trace` in bounded row chunks (used by dense
    /// equivalence tests; production uses `build_from_paged`).
    #[cfg(test)]
    pub(crate) fn build(
        store: &BlockStore,
        trace: &[TraceRecord],
        params: &Params,
        exit_code: u64,
    ) -> Self {
        let cc = zks_circuit::circuit::Cols::new(params);
        let n = params.cycles();
        assert!(
            trace.len() > 0 && trace.len().is_multiple_of(n),
            "trace length must be a nonzero multiple of 2^c"
        );
        let q = trace.len() / n;
        let bits = cc.nw;
        let wpr = bits.div_ceil(64);
        let table = Arc::new(ok(store.table(q * wpr, "w-bits")));
        let table_id = NEXT_TABLE_ID.fetch_add(1, Ordering::Relaxed);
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
        PagedWitnessRows { table, table_id, q, bits, wpr }
    }

    /// Same `w` rows as `build`, streamed from the proof's paged trace so the
    /// dense `Vec<TraceRecord>` never needs to be resident. Each row's
    /// `2^log_cycles` records (plus the previous row's last record for
    /// `state_in_words`) are reconstructed into a small bounded buffer using
    /// `row_of` (a bounded `Arc<Row>` cache over `PagedRom`).
    pub(crate) fn build_from_paged(
        store: &BlockStore,
        trace: &crate::paged_trace::PagedTrace,
        row_of: &mut impl FnMut(u32) -> std::sync::Arc<zks_isa::bytecode::Row>,
        params: &Params,
        exit_code: u64,
    ) -> Self {
        let cc = zks_circuit::circuit::Cols::new(params);
        let n = params.cycles();
        assert!(
            trace.len() > 0 && trace.len().is_multiple_of(n),
            "trace length must be a nonzero multiple of 2^c"
        );
        let q = trace.len() / n;
        let bits = cc.nw;
        let wpr = bits.div_ceil(64);
        let table = Arc::new(ok(store.table(q * wpr, "w-bits")));
        let table_id = NEXT_TABLE_ID.fetch_add(1, Ordering::Relaxed);
        // ~1 MiB row-slab per chunk, capped at 64 rows (bounded fixed buffer).
        let chunk_rows = ((1usize << 20) / (wpr * 8).max(1)).clamp(1, 64);
        let mut buf = vec![0u64; chunk_rows * wpr];
        let mut recs = Vec::with_capacity((chunk_rows + 1) * n);
        let mut row_slice = vec![
            TraceRecord {
                rom: std::sync::Arc::new(zks_isa::bytecode::Row::default()),
                v1: 0, v2: 0, rd_val: 0, ram_old: 0,
                upc: 0, ram_idx: 0, dynu: 0, next_upc: 0,
                rs1: 0, rs2: 0, rd: 0,
            };
            2 * n
        ];
        for start in (0..q).step_by(chunk_rows) {
            let count = (q - start).min(chunk_rows);
            let load_from = if start == 0 { 0 } else { start * n - 1 };
            let hi = (start + count) * n;
            recs.clear();
            trace.load_chunk(load_from, hi - load_from, &mut recs, row_of);
            for (k, j) in (start..start + count).enumerate() {
                let base = j * n - load_from;
                if j == 0 {
                    row_slice[0..n].clone_from_slice(&recs[base..base + n]);
                    witness_packed_row_words(
                        &row_slice[0..n],
                        0,
                        params,
                        Some(exit_code),
                        &mut buf[k * wpr..(k + 1) * wpr],
                    );
                } else {
                    // `j=1` on a `2*n` slice: `state_in_words` reads
                    // `slice[n-1] = recs[base-1]`, cycle fields read
                    // `slice[n..2n] = recs[base..base+n]`, and
                    // `state_out_words` reads `slice[2n-1]`. `slice[0..n-1]`
                    // is never read.
                    let fill = recs[base - 1].clone();
                    for slot in &mut row_slice[0..n] {
                        *slot = fill.clone();
                    }
                    row_slice[n - 1] = recs[base - 1].clone();
                    row_slice[n..2 * n].clone_from_slice(&recs[base..base + n]);
                    witness_packed_row_words(
                        &row_slice,
                        1,
                        params,
                        Some(exit_code),
                        &mut buf[k * wpr..(k + 1) * wpr],
                    );
                }
            }
            ok(table.store_range(start * wpr, &buf[..count * wpr]));
        }
        PagedWitnessRows { table, table_id, q, bits, wpr }
    }

    /// One lightweight `BitRow` handle per instance (`q` × 48 B), sharing
    /// the single paged table via `Arc` and its `table_id`.
    pub(crate) fn row_handles(&self) -> Vec<PagedWitnessRow> {
        (0..self.q)
            .map(|row| PagedWitnessRow {
                table: Arc::clone(&self.table),
                table_id: self.table_id,
                row,
                q: self.q,
                wpr: self.wpr,
                bits: self.bits,
            })
            .collect()
    }
}

/// Bounded contiguous row slab per rayon worker (16 rows × 16 KiB = 256 KiB
/// at production `wpr=2048`, matching one `zks-paged` cache block so a slab
/// miss is one `load_range` block access). Kept small enough that even 12
/// workers hold < 3 MiB total; never grows beyond `SLAB_ROWS * wpr`.
pub(crate) const SLAB_ROWS: usize = 16;

/// `ZKS_W_ROW_STATS=1` hit-rate diagnostic: diagnostic-only, compiled in ONLY
/// under the non-default `test-policy-switch` feature (A/B / probe builds).
/// Default release builds compile out both this `Drop` body and the
/// `ROW_CACHE_HITS`/`ROW_CACHE_MISSES` counters and their bumps (see
/// `bump_row_cache_hit`/`bump_row_cache_miss`), so the hot path performs no
/// extra atomics; it is never a release optimization switch.
#[cfg(feature = "test-policy-switch")]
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
    /// Bounded buffer for one contiguous `w` row slab on this thread.
    words: Vec<u64>,
    /// Monotonic generation id of the paged table backing `words` (0 never
    /// matches a built table, since `NEXT_TABLE_ID` starts at 1). Using an id
    /// instead of `Arc` pointer prevents false cache hits when a dropped
    /// table's heap address is reused by a later proof on the same thread.
    table_id: u64,
    /// First row of the resident slab (aligned down to `SLAB_ROWS`).
    slab_start: Option<usize>,
    /// Number of valid rows in the resident slab (clamped at table end).
    rows_loaded: usize,
    wpr: usize,
}

impl RowCache {
    const fn new() -> Self {
        RowCache {
            words: Vec::new(),
            table_id: 0,
            slab_start: None,
            rows_loaded: 0,
            wpr: 0,
        }
    }
}

// Hit/miss counters exist only in `test-policy-switch` builds so default
// release `words_for_row` has zero atomic RMWs on the hot path.
#[cfg(feature = "test-policy-switch")]
static ROW_CACHE_HITS: AtomicU64 = AtomicU64::new(0);
#[cfg(feature = "test-policy-switch")]
static ROW_CACHE_MISSES: AtomicU64 = AtomicU64::new(0);

#[inline(always)]
fn bump_row_cache_hit() {
    #[cfg(feature = "test-policy-switch")]
    ROW_CACHE_HITS.fetch_add(1, Ordering::Relaxed);
}

#[inline(always)]
fn bump_row_cache_miss() {
    #[cfg(feature = "test-policy-switch")]
    ROW_CACHE_MISSES.fetch_add(1, Ordering::Relaxed);
}

thread_local! {
    /// Per-thread last-row cache (one row per rayon worker).
    static ROW_CACHE: RefCell<RowCache> = const { RefCell::new(RowCache::new()) };
    /// Debug-only flag: true while a cache-miss `load_range` is executing or
    /// while `for_each_one()` holds a live slice from `ROW_CACHE`.
    static ROW_WORDS_BUSY: Cell<bool> = const { Cell::new(false) };
}

/// Debug-only re-entrancy guard (`ROW_WORDS_BUSY`).
///
/// **What it catches (`debug_assertions` only):**
/// - a `packed_words()` / `for_each_one()` call made from inside a
///   `for_each_one()` callback while `for_each_one`'s row slice is still live;
/// - re-entrant `packed_words()` / `for_each_one()` during a cache-miss load.
///
/// **What it does NOT catch (in ANY build mode):** `packed_words()` drops this
/// guard on return, before the caller uses the returned `&[u64]`. Two direct
/// overlapping calls such as
/// `let a = row0.packed_words(); let b = row1.packed_words();`
/// are NOT runtime-detected: `b` overwrites `ROW_CACHE.words` while `a` is live
/// (UB: mutating memory behind a live shared `&[u64]` reference). Avoiding
/// overlapping direct calls is a pure caller invariant. There is intentionally
/// no test asserting a panic for that pattern, because no panic occurs.
struct ReentryGuard;

impl ReentryGuard {
    fn enter() -> Self {
        if cfg!(debug_assertions) {
            ROW_WORDS_BUSY.with(|busy| {
                assert!(
                    !busy.get(),
                    "PagedWitnessRow::packed_words/for_each_one re-entered during another active slice/load (live for_each_one slice or cache load)"
                );
                busy.set(true);
            });
        }
        ReentryGuard
    }
}

impl Drop for ReentryGuard {
    fn drop(&mut self) {
        if cfg!(debug_assertions) {
            ROW_WORDS_BUSY.with(|busy| busy.set(false));
        }
    }
}

/// `BitRow` view onto one paged `w` row.
///
/// **Caller invariant (single slice per thread, NOT runtime-checked for direct
/// calls):** `packed_words()` returns a slice into `ROW_CACHE`, a thread-local
/// bounded row-slab buffer reused on the next `packed_words()` call on that
/// thread. A consumer must consume or copy one row's words before requesting
/// another row on the same thread, and must never hold two `ROW_CACHE` slices
/// simultaneously. All current Spartan/PCS consumers obey this (each consumes
/// one row's words within a loop iteration before advancing).
///
/// WARNING — forbidden two-slice pattern (UB / unchecked, guard will NOT fire):
/// ```text
/// // let a = row0.packed_words().unwrap();
/// // let b = row1.packed_words().unwrap(); // UB: overwrites words behind `a`
/// ```
/// `ReentryGuard` only catches nested calls inside `for_each_one()` callbacks
/// and re-entrancy during cache-miss loads.
pub(crate) struct PagedWitnessRow {
    table: Arc<PagedTable<u64>>,
    table_id: u64,
    row: usize,
    q: usize,
    wpr: usize,
    bits: usize,
}

impl PagedWitnessRow {
    /// Return this row's words from the thread-local row-slab cache. A miss on
    /// `(table_id, slab_start, wpr)` loads one bounded contiguous slab of up
    /// to `SLAB_ROWS` rows via a single `load_range`; subsequent rows in that
    /// slab (and rows revisited across rounds) hit the buffer with zero paged
    /// reads. Caller must uphold the single-slice-per-thread invariant (only
    /// partially checked: `ReentryGuard` covers `for_each_one` and cache-miss
    /// loads, not two direct `packed_words()` slices).
    fn words_for_row(&self) -> &[u64] {
        let slab_start = (self.row / SLAB_ROWS) * SLAB_ROWS;
        let off = self.row - slab_start;
        ROW_CACHE.with_borrow_mut(|cache| {
            if cache.table_id != self.table_id
                || cache.wpr != self.wpr
                || cache.slab_start != Some(slab_start)
                || off >= cache.rows_loaded
            {
                bump_row_cache_miss();
                let count = SLAB_ROWS.min(self.q - slab_start);
                let need = count * self.wpr;
                if cache.words.len() < need {
                    cache.words.resize(need, 0);
                }
                ok(self.table.load_range(slab_start * self.wpr, &mut cache.words[..need]));
                cache.table_id = self.table_id;
                cache.slab_start = Some(slab_start);
                cache.rows_loaded = count;
                cache.wpr = self.wpr;
            } else {
                bump_row_cache_hit();
            }
            // SAFETY: `ROW_CACHE` is thread-local and `words` is never shrunk
            // (`resize` only runs before slice creation). `off < rows_loaded`
            // and `rows_loaded * wpr <= words.len()`, so the subslice is in
            // bounds. The slice lifetime is tied to `&self` by the `BitRow`
            // signature; no `RefCell` guard is kept. Overlapping direct
            // `packed_words()` slices are excluded ONLY by the caller's
            // single-slice-per-thread invariant (UB if violated); for direct
            // `packed_words()` calls no guard is live when the caller uses the
            // slice (`ReentryGuard` only spans `for_each_one`'s loop and
            // cache-miss loads).
            unsafe {
                std::slice::from_raw_parts(
                    cache.words.as_ptr().add(off * self.wpr),
                    self.wpr,
                )
            }
        })
    }
}

impl BitRow for PagedWitnessRow {
    fn bit_len(&self) -> usize {
        self.bits
    }

    fn bit(&self, i: usize) -> bool {
        assert!(i < self.bits, "witness bit index out of range");
        let slab_start = (self.row / SLAB_ROWS) * SLAB_ROWS;
        let off = self.row - slab_start;
        let cached = ROW_CACHE.with_borrow(|cache| {
            if cache.table_id == self.table_id
                && cache.wpr == self.wpr
                && cache.slab_start == Some(slab_start)
                && off < cache.rows_loaded
                && off * cache.wpr + i / 64 < cache.words.len()
            {
                Some((cache.words[off * cache.wpr + i / 64] >> (i % 64)) & 1 == 1)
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
        // Guard spans ONLY the load/cache access; it is dropped before the
        // returned slice is used by the caller (direct overlap is unchecked).
        let _guard = ReentryGuard::enter();
        Some(self.words_for_row())
    }

    fn for_each_one<F: FnMut(usize)>(&self, mut f: F) {
        // Enter guard BEFORE loading so it spans both a cache-miss load and
        // the whole live-slice callback loop.
        let _guard = ReentryGuard::enter();
        let words = self.words_for_row();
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
    use zks_field::K;
    use zks_isa::bytecode::Row;
    use zks_paged::{Config, Policy};
    use zks_spartan::r1cs::{RelationField, R1CS, SparseMatrix};
    use zks_spartan::spartan::prove;
    use zks_transcript::Transcript;

    fn toy_trace_seeded(seed: u64) -> (Vec<TraceRecord>, Params) {
        toy_trace_instances(seed, 2)
    }

    fn toy_trace_instances(seed: u64, instances: u64) -> (Vec<TraceRecord>, Params) {
        let params = Params { ram_log_words: 4, log_cycles: 2 };
        let mix = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15);
        let mut trace = Vec::new();
        for j in 0..instances {
            for t in 0..4u64 {
                trace.push(TraceRecord {
                    rom: StdArc::new(Row::default()),
                    v1: 0x1122_3344_5566_7788u64
                        .wrapping_mul(j + 1)
                        .wrapping_add(t)
                        .wrapping_add(mix),
                    v2: 0x0f0e_0d0c_0b0a_0908u64 ^ (t << 3) ^ (j << 9) ^ (mix >> 13),
                    rd_val: 0xdead_beef_cafe_0000u64
                        .wrapping_add(t * 7 + j * 13)
                        .wrapping_add(mix >> 29),
                    ram_old: 0x1234_5678_9abc_def0u64 ^ (t * 11 + j * 17) ^ mix,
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

    fn toy_trace() -> (Vec<TraceRecord>, Params) {
        toy_trace_seeded(0)
    }

    fn test_store(tag: &str, dir_name: &str) -> (BlockStore, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("{dir_name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let store = BlockStore::new(Config {
            cache_bytes: 1 << 20,
            block_bytes: 4096,
            prefetch: 0,
            policy: Policy::Clock,
            scratch_dir: dir.clone(),
            tag: tag.into(),
        })
        .unwrap();
        (store, dir)
    }

    #[test]
    fn paged_w_matches_dense_bit_for_bit_and_spartan_proof_bytes() {
        let (trace, params) = toy_trace();
        let dense = witness_packed(&trace, &params, Some(7));
        let (store, dir) = test_store("w-rows-test", "zks-w-row-test");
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
    fn paged_w_from_paged_trace_matches_dense() {
        let params = Params { ram_log_words: 4, log_cycles: 2 };
        let n = params.cycles();
        let rows: Vec<StdArc<Row>> = (0..4)
            .map(|i| {
                let mut row = Row::default();
                row.upc = i;
                row.rs1 = (i + 1) as u8;
                row.rpc = i as u64 * 7;
                StdArc::new(row)
            })
            .collect();
        let trace: Vec<TraceRecord> = (0..(8 * n))
            .map(|i| {
                let upc = (i % rows.len()) as u32;
                TraceRecord {
                    rom: StdArc::clone(&rows[upc as usize]),
                    v1: i as u64 * 3 + 1,
                    v2: i as u64 * 5 + 7,
                    rd_val: i as u64 * 11 + 13,
                    ram_old: i as u64 * 17 + 19,
                    upc,
                    ram_idx: (i % 16) as u32,
                    dynu: (i % 3) as u32,
                    next_upc: ((i + 1) % rows.len()) as u32,
                    rs1: (i % 31) as u8,
                    rs2: ((i / 3) % 31) as u8,
                    rd: ((i * 7) % 31) as u8,
                }
            })
            .collect();
        let dense = witness_packed(&trace, &params, Some(7));
        let (store, dir) = test_store("w-rows-paged-trace-test", "zks-w-paged-trace-test");
        let from_dense = PagedWitnessRows::build(&store, &trace, &params, 7);
        let staged = crate::paged_trace::PagedTrace::from_dense(&store, &trace);
        let from_paged = PagedWitnessRows::build_from_paged(
            &store,
            &staged,
            &mut |upc| StdArc::clone(&rows[upc as usize]),
            &params,
            7,
        );
        let wpr = from_dense.row_words_len();
        let mut a = vec![0u64; wpr];
        let mut b = vec![0u64; wpr];
        for u in 0..dense.len() {
            from_dense.load_row_words(u, &mut a);
            from_paged.load_row_words(u, &mut b);
            assert_eq!(a, b, "w row {u} from paged trace");
            assert_eq!(a.as_slice(), dense[u].words(), "w row {u} vs dense");
        }
        staged.release();
        drop((from_dense, from_paged));
        assert_eq!(store.active_tables(), 0);
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn paged_w_spartan_fold_and_pair_sums_match_dense_with_paged_tables_released() {
        // F-48e.4 slice-3d: exercises the bounded-accumulator `fold_witness`
        // and row-round `pair_sums` paths with non-empty sparse matrices and
        // 32 paged instances, asserting dense paged BitRow proof+claims
        // byte equality and that all paged tables are released on return.
        let (trace, params) = toy_trace_instances(19, 32);
        let dense = witness_packed(&trace, &params, Some(7));
        let (store, dir) = test_store("w-3d-spartan-test", "zks-w-3d-spartan-test");
        let paged = PagedWitnessRows::build(&store, &trace, &params, 7);
        let handles = paged.row_handles();
        let rho = 4usize;
        let nu = (paged.row_bits().ilog2() as usize) + 1;
        let entries = |salt: u64| -> Vec<((usize, usize), K)> {
            (0..(1usize << rho))
                .map(|r| {
                    let c = ((r as u64 * 7 + salt * 13) % (1u64 << nu)) as usize;
                    ((r, c), K::from_u128((r as u64 + salt + 1) as u128))
                })
                .collect()
        };
        let rels = [
            R1CS::new(
                RelationField::K,
                rho,
                nu,
                SparseMatrix::new(rho, nu, entries(1)),
                SparseMatrix::new(rho, nu, entries(2)),
                SparseMatrix::new(rho, nu, entries(3)),
            ),
            R1CS::new(
                RelationField::K,
                rho,
                nu,
                SparseMatrix::new(rho, nu, entries(4)),
                SparseMatrix::new(rho, nu, entries(5)),
                SparseMatrix::new(rho, nu, entries(6)),
            ),
        ];
        let mut tr_dense = Transcript::new(b"3d-spartan-test", zks_transcript::Hasher::Sha256);
        let mut tr_paged = Transcript::new(b"3d-spartan-test", zks_transcript::Hasher::Sha256);
        let sp_dense = prove(&rels, &dense, &[], &mut tr_dense, b"vsp", None, None, None, true);
        let sp_paged = prove(&rels, &handles, &[], &mut tr_paged, b"vsp", None, None, None, true);
        assert_eq!(sp_dense, sp_paged, "Spartan proof+claims must match dense");
        drop(handles);
        drop(paged);
        assert_eq!(store.active_tables(), 0, "paged w table released");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn last_row_cache_avoids_repeated_paged_loads() {
        let (trace, params) = toy_trace();
        let (store, dir) = test_store("w-cache-test", "zks-w-cache-test");
        let paged = PagedWitnessRows::build(&store, &trace, &params, 7);
        let handles = paged.row_handles();
        let wpr = paged.row_words_len();
        let slab_words = (SLAB_ROWS.min(paged.num_rows()) * wpr) as u64;
        let before = store.stats().element_reads;
        // Copy out of the thread-local buffer before the next packed_words()
        // call. Never hold two `packed_words()` slices live at once on this
        // thread (`let a = h0.packed_words(); let b = h1.packed_words();` is UB
        // and is NOT caught by ReentryGuard once packed_words returns).
        let first = handles[0].packed_words().unwrap().to_vec();
        assert_eq!(first.len(), wpr);
        let after_first = store.stats().element_reads;
        assert_eq!(
            after_first - before,
            slab_words,
            "first access must load one contiguous row slab"
        );
        assert_eq!(handles[0].packed_words().unwrap(), first.as_slice());
        assert_eq!(
            store.stats().element_reads,
            after_first,
            "same-row packed_words must hit the row-slab cache"
        );
        assert_eq!(handles[0].bit(1), first[0] >> 1 & 1 == 1);
        assert_eq!(
            store.stats().element_reads,
            after_first,
            "bit() must use the cached row"
        );
        {
            let other = handles[1].packed_words().unwrap();
            assert_eq!(
                store.stats().element_reads,
                after_first,
                "another row in the same slab must hit the cache"
            );
            assert_ne!(other, first.as_slice());
        }
        drop(handles);
        drop(paged);
        assert_eq!(store.active_tables(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn row_slab_cache_amortizes_paged_loads_across_rows_and_rounds() {
        // F-58 slice 1: 32 instances / 16 rows per slab. Two fused scan rounds
        // over all rows must issue exactly two slab loads (one per slab), not
        // 32 + 32 per-row loads, and return dense-identical words.
        let (trace, params) = toy_trace_instances(23, 32);
        let dense = witness_packed(&trace, &params, Some(7));
        let (store, dir) = test_store("w-slab-test", "zks-w-slab-test");
        let paged = PagedWitnessRows::build(&store, &trace, &params, 7);
        let handles = paged.row_handles();
        let wpr = paged.row_words_len();
        let slab_words = (SLAB_ROWS * wpr) as u64;
        assert_eq!(handles.len(), 32);
        for round in 0..2 {
            let before = store.stats().element_reads;
            for (u, h) in handles.iter().enumerate() {
                assert_eq!(
                    h.packed_words(),
                    Some(dense[u].words()),
                    "round {round} row {u} words"
                );
            }
            assert_eq!(
                store.stats().element_reads - before,
                2 * slab_words,
                "round {round} must load exactly two contiguous row slabs"
            );
        }
        drop(handles);
        drop(paged);
        assert_eq!(store.active_tables(), 0, "paged w table released");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn row_cache_table_id_prevents_stale_hits_after_drop() {
        let (trace1, params) = toy_trace_seeded(1);
        let dense1 = witness_packed(&trace1, &params, Some(7));
        let (store, dir) = test_store("w-aba-test", "zks-w-aba-test");
        let wpr = dense1[0].words().len();

        // Repeatedly drop table k and rebuild table k+1 of identical shape
        // with different trace data on the same thread and same BlockStore.
        // Each round leaves row 0 of table k in ROW_CACHE at drop time, then
        // verifies table k+1 never reads those stale words/bits.
        let mut cur_trace = trace1;
        let mut cur_dense = dense1;
        for round in 0..4u64 {
            let next_trace = toy_trace_seeded(20 + round).0;
            let next_dense = witness_packed(&next_trace, &params, Some(7));
            assert_ne!(
                cur_dense[0].words(),
                next_dense[0].words(),
                "consecutive rounds must have different row 0 words"
            );
            let diff_bit = (0..cur_dense[0].len())
                .find(|&i| cur_dense[0].bit(i) != next_dense[0].bit(i))
                .expect("row 0 must have a differing bit between rounds");

            let paged_old = PagedWitnessRows::build(&store, &cur_trace, &params, 7);
            let old_table_id = paged_old.table_id;
            {
                let h_old = paged_old.row_handles();
                // Touch another row first, then row 0 last so row 0 is cached.
                let _ = h_old[1].packed_words().unwrap().to_vec();
                assert_eq!(h_old[0].packed_words(), Some(cur_dense[0].words()));
            }
            drop(paged_old);
            assert_eq!(store.active_tables(), 0, "old table released before rebuild");

            let paged_new = PagedWitnessRows::build(&store, &next_trace, &params, 7);
            assert_ne!(
                paged_new.table_id, old_table_id,
                "rebuilt table must get a fresh table_id"
            );
            let handles_new = paged_new.row_handles();
            // bit() runs before any packed_words() on handles_new: a stale
            // row-0 cache hit would return cur_dense's bit at diff_bit.
            assert_eq!(handles_new[0].bit(diff_bit), next_dense[0].bit(diff_bit));
            for i in 0..next_dense[0].len() {
                assert_eq!(handles_new[0].bit(i), next_dense[0].bit(i));
            }
            // packed_words() must miss and load one contiguous row slab from
            // table k+1 (never stale words from table k).
            let before_load = store.stats().element_reads;
            assert_eq!(handles_new[0].packed_words(), Some(next_dense[0].words()));
            assert_eq!(
                store.stats().element_reads - before_load,
                (SLAB_ROWS.min(paged_new.num_rows()) * wpr) as u64,
                "first packed_words() after rebuild must be a cache miss (round {round})"
            );

            // Two handles sharing the same PagedWitnessRows still hit cache.
            let h_a = paged_new.row_handles();
            let h_b = paged_new.row_handles();
            let after_row0 = store.stats().element_reads;
            assert_eq!(h_a[0].packed_words(), Some(next_dense[0].words()));
            assert_eq!(h_b[0].packed_words(), Some(next_dense[0].words()));
            assert_eq!(
                store.stats().element_reads, after_row0,
                "handles sharing the same PagedWitnessRows must hit the cache"
            );
            assert_eq!(h_a[0].bit(diff_bit), next_dense[0].bit(diff_bit));
            assert_eq!(
                store.stats().element_reads, after_row0,
                "bit() on shared cached row must not reload"
            );

            drop(handles_new);
            drop(h_a);
            drop(h_b);
            drop(paged_new);
            assert_eq!(store.active_tables(), 0);
            cur_trace = next_trace;
            cur_dense = next_dense;
        }
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "live for_each_one slice or cache load")]
    fn reentry_guard_panics_on_for_each_one_nested_packed_words() {
        // Tests ONLY what ReentryGuard actually catches: a nested
        // `packed_words()` issued from inside a `for_each_one` callback while
        // `for_each_one`'s slice is live. It deliberately does NOT test two
        // direct overlapping `packed_words()` slices (never panics).
        let (trace, params) = toy_trace();
        let (store, _dir) = test_store("w-guard-test", "zks-w-guard-test");
        let paged = PagedWitnessRows::build(&store, &trace, &params, 7);
        {
            let handles = paged.row_handles();
            handles[0].for_each_one(|_| {
                let _ = handles[1].packed_words();
            });
        }
    }
}
