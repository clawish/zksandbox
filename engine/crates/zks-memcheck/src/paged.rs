//! F-48e.3 — production bounded paging of the dense A=24 twist `hist`/`vtab`
//! tables (768 MiB) and address-sorted/chunked `m0_list` access.
//!
//! Uses `zks-paged` (`Config.cache_bytes` = `cache_streams` from the F-48e.2
//! `[memory] ram` partition) with unlinked backing files in the configured
//! scratch dir, 256 KiB blocks, CLOCK eviction and sequential prefetch depth 2.
//! All field arithmetic, the transcript, and proof bytes are identical to the
//! in-memory path. Remaining large tables (trace/w/g/commit/Shout/PCS) and
//! retiring the F-48 mmap spill stay for F-48e.4; `ram` is still not a total
//! hard RSS cap until F-48e.4/.5.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use rayon::prelude::*;
use zks_field::K;
use zks_paged::{BlockStore, Config, PagedError, PagedTable, Policy};
use zks_sumcheck::{SumcheckProof, interpolate_eval};
use zks_transcript::Transcript;
use zkvm_receipt::prover_budget::{
    FIXED_FLOOR_BYTES, MIN_STREAM_BYTES, M0_ELEM_BYTES, M0_PINNED_MIN_A, MAX_MODELLED_A,
    MIN_OTHER_STREAMS_BYTES, MIN_TWIST_STREAM_BYTES, RamBudgetPartition, RandomAccessMode,
    pinned_window_bytes,
};

use crate::lazy::WordEval;
use crate::twist::{LogGroups, PhiEval, RwView, entry_val};

const MIB: u64 = 1 << 20;
pub const BLOCK_BYTES: usize = 256 << 10;
pub const PREFETCH: usize = 2;
/// Minimum A for which the dense twist tables are worth paging (3 * 2^A * 16 B).
pub const PAGED_MIN_A: u32 = 24;
static LAST_STATS: Mutex<Option<String>> = Mutex::new(None);

/// Checked `zks-paged` operation: errors here mean misconfiguration/disk
/// failure before any claim/wire value is produced, so fail fast cleanly.
/// F-48e.3 residual: this is still a panic (process abort before the proof/
/// receipt is written), not a structured `SdkError`; threading `Result`
/// through `twist_prove` is deferred to F-48e.4/.5.
pub(super) fn checked<T>(r: Result<T, PagedError>, what: &str) -> T {
    r.unwrap_or_else(|e| {
        panic!("out-of-model host failure: zks-paged {what} failed: {e}; no proof and no receipt produced")
    })
}

/// Where `m0_list` (2^A u64 words) lives for the twist prover.
pub enum M0Source<'a> {
    /// Pinned resident `Vec<u64>` (the F-48e.2 pinned random window).
    Slice(&'a [u64]),
    /// Bounded paged table read in address-sorted/chunked order (no pinned window).
    Paged(&'a PagedTable<u64>),
}

impl M0Source<'_> {
    pub fn len(&self) -> usize {
        match self {
            M0Source::Slice(s) => s.len(),
            M0Source::Paged(t) => t.len(),
        }
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    #[inline]
    pub fn get(&self, idx: usize) -> u64 {
        match self {
            M0Source::Slice(s) => s[idx],
            M0Source::Paged(t) => checked(t.get(idx), "m0 get"),
        }
    }
    pub fn load_range(&self, start: usize, out: &mut [u64]) {
        match self {
            M0Source::Slice(s) => out.copy_from_slice(&s[start..start + out.len()]),
            M0Source::Paged(t) => checked(t.load_range(start, out), "m0 load_range"),
        }
    }
    /// Evaluate `M_0~` for all `2^A` words into `out` (parallel for pinned
    /// slice, chunked sequential for paged table).
    pub(crate) fn eval_all(&self, we: &WordEval, out: &mut [K]) {
        assert_eq!(out.len(), self.len(), "m0 eval_all length");
        match self {
            M0Source::Slice(s) => {
                if s.len() >= crate::onehot::PAR_THRESHOLD {
                    out.par_iter_mut()
                        .zip(s.par_iter())
                        .for_each(|(dst, &w)| *dst = we.eval(w));
                } else {
                    for (dst, &w) in out.iter_mut().zip(s.iter()) {
                        *dst = we.eval(w);
                    }
                }
            }
            M0Source::Paged(_) => {
                const CHUNK: usize = 1 << 14;
                let mut words = vec![0u64; CHUNK];
                let mut start = 0usize;
                while start < out.len() {
                    let n = (out.len() - start).min(CHUNK);
                    self.load_range(start, &mut words[..n]);
                    for j in 0..n {
                        out[start + j] = we.eval(words[j]);
                    }
                    start += n;
                }
            }
        }
    }
}

/// F-48e.3/.4 policy plan derived from the F-48e.2 partition and `[memory] ram`.
///
/// All paged prover tables (twist `hist`/`vtab`, sorted `m0_list`, Shout
/// columns) share **one** [`BlockStore`] and its single bounded cache across
/// phases, so caches never stack. The real cache capacity is
/// `store.config().cache_bytes` (`= cache_streams`, e.g. 112 MiB at ram=256
/// MiB); `twist_cache_bytes` / `m0_cache_bytes` below are only **virtual
/// telemetry partitions** of that one shared cache, not separate caches.
pub struct PagingPlan {
    pub mode: RandomAccessMode,
    pub partition: RamBudgetPartition,
    /// The single shared bounded store (block cache = `cache_streams`).
    pub store: BlockStore,
    /// Virtual telemetry share of the shared cache attributed to twist.
    /// Not a separate cache: the whole `store` cache is shared across phases.
    pub twist_cache_bytes: u64,
    /// Virtual telemetry share of the shared cache attributed to sorted
    /// `m0_list`. Not a separate cache.
    pub m0_cache_bytes: u64,
}

impl PagingPlan {
    /// True when `m0_list` is paged in the shared store (AddressSorted mode);
    /// false when it stays a pinned dense resident `Vec<u64>`.
    pub fn m0_in_store(&self) -> bool {
        self.mode == RandomAccessMode::AddressSorted
    }
}

/// Create and fill the sorted `m0_list` table inside the shared store
/// (AddressSorted mode only). The returned table owns its store slot; dropping
/// it (phase end) releases the backing file and cache slots.
pub fn build_sorted_m0(
    plan: &PagingPlan,
    a: u32,
    m0: &std::collections::BTreeMap<usize, u64>,
) -> Option<PagedTable<u64>> {
    if !plan.m0_in_store() {
        return None;
    }
    let nk = 1usize << a;
    // A new paged table is zero-initialized (sparse backing file), so write
    // only the sparse `m0` entries instead of looking up all 2^A keys in the
    // BTreeMap (16.7M lookups at A=24).
    let table: PagedTable<u64> = checked(plan.store.table(nk, "m0_list"), "m0 table");
    for (&k, &w) in m0 {
        if k < nk && w != 0 {
            checked(table.set(k, w), "m0 set");
        }
    }
    Some(table)
}

/// Test/A-B-only kill switch, available only in binaries built with the
/// non-default `test-policy-switch` Cargo feature (the F-48e.3 gate builds
/// one for its same-binary in-memory baseline). Default release builds compile
/// this to `false`, so an environment variable can never disable paging there.
#[cfg(feature = "test-policy-switch")]
fn test_disable_requested() -> bool {
    std::env::var_os("ZKS_PAGED_TEST_DISABLE").is_some()
}
#[cfg(not(feature = "test-policy-switch"))]
fn test_disable_requested() -> bool {
    false
}

/// True when production bounded paging applies for image profile `a`.
pub fn should_page(a: u32) -> bool {
    !test_disable_requested()
        && a >= PAGED_MIN_A
        && a <= MAX_MODELLED_A
        && zks_paged::prover_config().is_some()
}

fn make_store(cache_bytes: u64, scratch_dir: &std::path::Path, tag: &str) -> BlockStore {
    let cache_bytes = usize::try_from(cache_bytes).unwrap_or(usize::MAX);
    checked(
        BlockStore::new(Config {
            cache_bytes,
            block_bytes: BLOCK_BYTES,
            prefetch: PREFETCH,
            policy: Policy::Clock,
            scratch_dir: scratch_dir.to_path_buf(),
            tag: tag.to_string(),
        }),
        "store new",
    )
}

/// Replace the process-wide shared PCS/table store with this plan's store.
/// A later `PagingPlan` (e.g. a different image profile `A`) must become the
/// one shared store for all phases; keeping the first store would split PCS
/// and twist/Shout onto two caches/budgets. If an older store is returned,
/// dropping it here releases that store handle (its live tables are unlinked
/// and close when their owning phase/plan releases them).
fn replace_shared_store(store: &BlockStore, a: u32) {
    if let Some(old) = zks_paged::register_shared_store(store.clone()) {
        eprintln!(
            "[zks-paged] replaced process shared store with new PagingPlan A={a} (PCS and all phases now share this store)"
        );
        drop(old);
    }
}

/// Build the F-48e.3 paging plan from the process-wide host config.
/// - `Pinned` (when `ram >= floor + 8*2^A + 112 MiB`): `m0_list` stays a dense
///   resident `Vec<u64>` of exactly `8*2^A` bytes (the pinned random window);
///   twist `hist`/`vtab` share `cache_streams`.
/// - `AddressSorted` (smaller `ram`): no pinned window; `m0_list` is a bounded
///   `PagedTable<u64>` read in address-sorted order and twist tables share the
///   remaining `cache_streams`.
pub fn plan(a: u32) -> Option<Arc<PagingPlan>> {
    // Single-active-plan cache: an A<24 (or A>28) call must never poison a
    // later A>=24 proof in the same long-lived process, and switching from
    // A1 to A2 must drop the old plan's store/cache instead of retaining one
    // store per A (two caches/budgets, and PCS on the newest store while the
    // old plan's twist/Shout still pointed at its own store). Callers hold an
    // `Arc` for the lifetime of their proof; when the active-A cache replaces
    // the entry the old plan (and its BlockStore cache) drops as soon as no
    // in-flight proof still owns it.
    if a < PAGED_MIN_A || a > MAX_MODELLED_A {
        return None;
    }
    static ACTIVE_PLAN: Mutex<Option<(u32, Arc<PagingPlan>)>> = Mutex::new(None);
    let mut active = ACTIVE_PLAN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((cached_a, p)) = active.as_ref() {
        if *cached_a == a {
            return Some(Arc::clone(p));
        }
    }
    let built = build_plan(a)?;
    let new_plan = Arc::new(built);
    let previous = active.replace((a, Arc::clone(&new_plan)));
    drop(active);
    if let Some((_old_a, old_plan)) = previous {
        drop(old_plan);
    }
    Some(new_plan)
}

fn build_plan(a: u32) -> Option<PagingPlan> {
    if !should_page(a) {
        return None;
    }
    let cfg = zks_paged::prover_config()?;
    let mode = zkvm_receipt::prover_budget::effective_random_access_mode(a, cfg.ram_bytes);
    let dir: PathBuf = cfg.scratch_dir.join("zks-paged");
    if mode == RandomAccessMode::Pinned {
        let pinned = RamBudgetPartition::new(cfg.ram_bytes, a, mode);
        if !pinned.fits {
            return None;
        }
        let store = make_store(pinned.cache_streams_bytes, &dir, "twist");
        replace_shared_store(&store, a);
        return Some(PagingPlan {
            mode,
            partition: pinned,
            store,
            twist_cache_bytes: pinned.cache_streams_bytes,
            m0_cache_bytes: (1u64 << a) * M0_ELEM_BYTES,
        });
    }
    let sorted = RamBudgetPartition::new(cfg.ram_bytes, a, mode);
    if !sorted.fits {
        return None;
    }
    // One shared bounded store: the sorted stream share is a virtual
    // telemetry partition of the same cache, never a second stacked cache.
    // The sorted `m0_list` table itself is created per proof and released at
    // the end of the RAM-twist phase (`build_sorted_m0` + `Drop`).
    let m0_cache = (16 * MIB).min(sorted.cache_streams_bytes / 4).max(2 * BLOCK_BYTES as u64);
    let twist_cache = sorted.cache_streams_bytes.saturating_sub(m0_cache);
    let store = make_store(sorted.cache_streams_bytes, &dir, "twist");
    replace_shared_store(&store, a);
    Some(PagingPlan {
        mode: RandomAccessMode::AddressSorted,
        partition: sorted,
        store,
        twist_cache_bytes: twist_cache,
        m0_cache_bytes: m0_cache,
    })
}

/// Combined `[zks-paged]` telemetry line (printed on stderr when
/// `ZKS_PAGED_STATS=1`, and captured for regression assertions).
pub fn stats_summary(plan: &PagingPlan) -> String {
    let mut out = format!(
        "[zks-paged] mode={:?} ram_bytes={} floor_bytes={} pinned_window_bytes={} twist_cache_bytes={} m0_cache_bytes={} min_stream_bytes={}",
        plan.mode,
        plan.partition.ram_bytes,
        FIXED_FLOOR_BYTES,
        if plan.mode == RandomAccessMode::Pinned { (1u64 << plan.partition.a) * M0_ELEM_BYTES } else { 0 },
        plan.twist_cache_bytes,
        plan.m0_cache_bytes,
        MIN_STREAM_BYTES,
    );
    if let Ok(line) = plan.store.try_stats_line() {
        out.push('\n');
        out.push_str(&line);
    }
    out
}

pub fn log_stats(plan: &PagingPlan) {
    let line = stats_summary(plan);
    *LAST_STATS.lock().unwrap_or_else(|e| e.into_inner()) = Some(line.clone());
    if std::env::var_os("ZKS_PAGED_STATS").is_some() {
        eprintln!("{line}");
    }
}

/// Last emitted stats summary, for in-process regression tests.
pub fn last_stats_line() -> Option<String> {
    LAST_STATS.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Paged Shout plan table: columns stored in the single shared bounded store.
/// Each column is a `PagedTable<K>` of `rows = 2^rom_a` field elements; the
/// prover streams them through the shared cache once in `phi_table`.
pub struct PagedShoutTable {
    /// Owned column tables in the shared store; dropping this struct releases
    /// every column table (backing files and cache slots) via `PagedTable::drop`.
    cols: Vec<PagedTable<K>>,
    rows: usize,
}

impl PagedShoutTable {
    pub fn new() -> Self {
        PagedShoutTable { cols: Vec::new(), rows: 0 }
    }

    /// Append a column whose values are `values(k)` for `k in 0..rows`.
    /// Written sequentially in cache-block chunks (no dense column Vec).
    pub fn add_column(&mut self, plan: &PagingPlan, rows: usize, values: impl Fn(usize) -> K) {
        if self.rows == 0 {
            self.rows = rows;
        }
        assert_eq!(self.rows, rows, "shout columns must share row count");
        let tag = format!("shout{}", self.cols.len());
        let table: PagedTable<K> = checked(plan.store.table(rows, &tag), "shout table");
        let chunk = (plan.store.config().block_bytes / std::mem::size_of::<K>()).min(1 << 14).max(1);
        let mut buf = vec![K::ZERO; chunk];
        let mut start = 0usize;
        while start < rows {
            let n = (rows - start).min(chunk);
            for j in 0..n {
                buf[j] = values(start + j);
            }
            checked(table.store_range(start, &buf[..n]), "shout column store");
            start += n;
        }
        self.cols.push(table);
    }
}

impl Default for PagedShoutTable {
    fn default() -> Self {
        Self::new()
    }
}

impl crate::shout::ShoutTable for PagedShoutTable {
    fn ncols(&self) -> usize {
        self.cols.len()
    }
    fn rows(&self) -> usize {
        self.rows
    }
    fn load_col_range(&self, h: usize, start: usize, out: &mut [K]) {
        checked(self.cols[h].load_range(start, out), "shout column load");
    }
}

/// Paged replacement for the address rounds of `rw_sumcheck_sparse`.
/// Returns the same `(SumcheckProof, challenges, table MLEs)` triple.
#[allow(clippy::too_many_arguments)]
pub(crate) fn rw_sumcheck_address_rounds(
    plan: &PagingPlan,
    a: usize,
    np: usize,
    alpha0: &[K],
    alphas: &[Vec<K>],
    beta: &[K],
    m0: &M0Source<'_>,
    witness_r_o: &[K],
    view: RwView<'_>,
    log: impl LogGroups,
    transcript: &mut Transcript,
    msg_label: &[u8],
    chal_label: &[u8],
    msgs: &mut Vec<Vec<K>>,
    rs: &mut Vec<K>,
    mut cur: K,
) -> (SumcheckProof, Vec<K>, Vec<K>) {
    let p = np - 1;
    let nk = 1usize << a;
    assert_eq!(m0.len(), nk, "paged twist: m0 length");

    let mut tables: Vec<PagedTable<K>> = (0..np)
        .map(|x| checked(plan.store.table(nk, &format!("hist{x}")), "hist table"))
        .collect();
    let mut vtab: PagedTable<K> = checked(plan.store.table(nk, "vtab"), "vtab table");

    // Sequential initialization of vtab from M_0 (one chunk at a time), then
    // sequential override of active cells in ascending key order.
    let ie = WordEval::new(witness_r_o);
    let chunk = (plan.store.config().block_bytes / std::mem::size_of::<K>()).min(1 << 14);
    let mut buf = vec![K::ZERO; chunk];
    let mut u64_buf = vec![0u64; chunk];
    let mut start = 0usize;
    while start < nk {
        let n = (nk - start).min(chunk);
        m0.load_range(start, &mut u64_buf[..n]);
        for j in 0..n {
            buf[j] = ie.eval(u64_buf[j]);
        }
        checked(vtab.store_range(start, &buf[..n]), "vtab store_range");
        start += n;
    }
    for (ai, &k) in log.active().iter().enumerate() {
        checked(vtab.set(k as usize, log.v_group_active(ai, 0)), "vtab active set");
    }
    // hist starts zero-filled (sparse file); active entries are in ascending
    // key order from both WriteLog and the per-cycle counting sort.
    for (x, h) in tables.iter_mut().enumerate() {
        let (ks, vs) = view.entries(0, x);
        for (i, &k) in ks.iter().enumerate() {
            let idx = k as usize;
            let val = checked(h.get(idx), "hist get") + entry_val(vs, i);
            checked(h.set(idx, val), "hist set");
        }
    }
    let (eq0, inc0) = (view.eq(0), view.inc(0));
    // Address rounds read only hist/vtab/eq0/inc0 from here on. Release the
    // bound cycle-round view and write log before building the per-round
    // tables so their CSR/value arrays do not stay resident through all a
    // address rounds.
    drop(view);
    drop(log);

    let mut phi_const: Vec<K> = (0..np).map(|x| alpha0[x]).collect();
    let mut phi_coefs: Vec<Vec<K>> = (0..np).map(|x| alphas[x][..a].to_vec()).collect();
    let ts: Vec<K> = (0..4).map(|k| K::t(k as u128)).collect();
    let scan_chunk = (plan.store.config().block_bytes / std::mem::size_of::<K>())
        .min(1 << 14)
        .max(2);
    let mut h_buf = vec![K::ZERO; np * scan_chunk * 2];
    let mut v_buf = vec![K::ZERO; scan_chunk * 2];
    let mut phi_buf = vec![K::ZERO; np];

    for round in 0..a {
        let remaining = a - round;
        let half = 1usize << (remaining - 1);
        let luts: Vec<PhiEval> = (0..np)
            .map(|x| PhiEval::new(phi_const[x], &phi_coefs[x][1..]))
            .collect();
        let alow: Vec<K> = (0..np).map(|x| phi_coefs[x][0]).collect();

        let mut ev = [K::ZERO; 4];
        let mut i0 = 0usize;
        while i0 < half {
            let count = (half - i0).min(scan_chunk);
            let lo = 2 * i0;
            checked(vtab.load_range(lo, &mut v_buf[..2 * count]), "vtab load_range");
            for x in 0..np {
                checked(
                    tables[x].load_range(
                        lo,
                        &mut h_buf[x * scan_chunk * 2..x * scan_chunk * 2 + 2 * count],
                    ),
                    "hist load_range",
                );
            }
            for j in 0..count {
                let v0 = v_buf[2 * j];
                let dv = v0 + v_buf[2 * j + 1];
                for x in 0..np {
                    phi_buf[x] = luts[x].eval(i0 + j);
                }
                let mut vals = [K::ZERO; 4];
                for (t, &tv) in ts.iter().enumerate() {
                    let vt = v0 + tv * dv;
                    let mut acc = K::ZERO;
                    for x in 0..np {
                        let hl = h_buf[x * scan_chunk * 2 + 2 * j];
                        let hh = h_buf[x * scan_chunk * 2 + 2 * j + 1];
                        let ht = hl + tv * (hl + hh);
                        let ph = phi_buf[x] + tv * alow[x];
                        acc += beta[x] * ht * (vt + ph);
                    }
                    let hp = h_buf[p * scan_chunk * 2 + 2 * j]
                        + tv * (h_buf[p * scan_chunk * 2 + 2 * j]
                            + h_buf[p * scan_chunk * 2 + 2 * j + 1]);
                    acc += beta[p] * hp * inc0;
                    vals[t] = eq0 * acc;
                }
                for k in 0..4 {
                    ev[k] += vals[k];
                }
            }
            i0 += count;
        }
        assert_eq!(ev[0] + ev[1], cur, "paged twist: claim inconsistent (g(0)+g(1) != claim)");
        let mut msg = vec![ev[0]];
        msg.extend_from_slice(&ev[2..]);
        transcript.absorb_ks(msg_label, &msg);
        let chal = transcript.challenge_k(chal_label);
        msgs.push(msg);
        rs.push(chal);
        cur = interpolate_eval(&ev, chal);

        let binder = |x: K, y: K| x + chal * (x + y);
        for tb in &mut tables {
            checked(tb.fold_in_place_with(binder), "hist fold");
        }
        checked(vtab.fold_in_place_with(binder), "vtab fold");
        for x in 0..np {
            let low = phi_coefs[x][0];
            phi_const[x] += chal * low;
            phi_coefs[x].remove(0);
        }
    }
    let mut mles = Vec::with_capacity(3 + np);
    mles.push(eq0);
    mles.push(checked(vtab.get(0), "vtab mle"));
    mles.push(inc0);
    for tb in &tables {
        mles.push(checked(tb.get(0), "hist mle"));
    }
    log_stats(plan);
    (SumcheckProof { round_msgs: std::mem::take(msgs) }, std::mem::take(rs), mles)
}

/// Address-sorted unique keys from the access sequences (ascending, deduped).
/// Used by both `build_witness_lean_paged` and `WriteLog::new_paged` so that
/// all reads from a paged `m0_list` are sequential in key order.
pub fn sorted_unique_addresses(addrs: &[&[u32]]) -> Vec<u32> {
    let mut keys: Vec<u32> = addrs.iter().flat_map(|s| s.iter().copied()).collect();
    keys.sort_unstable();
    keys.dedup();
    keys
}

/// Visit `m0[k]` for all `keys` in ascending key order with sequential bounded
/// `load_range` chunks (span <= CHUNK, regardless of gaps between keys).
pub fn for_each_word_in_key_order(m0: &M0Source<'_>, keys: &[u32], mut visit: impl FnMut(u32, u64)) {
    const CHUNK: usize = 1 << 14;
    let mut words = vec![0u64; CHUNK];
    let mut start = 0usize;
    while start < keys.len() {
        let lo = keys[start] as usize;
        let mut end = start + 1;
        while end < keys.len() && (keys[end] as usize - lo + 1) <= CHUNK {
            end += 1;
        }
        let span = keys[end - 1] as usize - lo + 1;
        m0.load_range(lo, &mut words[..span]);
        for &k in &keys[start..end] {
            visit(k, words[(k as usize) - lo]);
        }
        start = end;
    }
}

/// Check the F-48e.2 partition constants are consistent with the derived A.
pub fn m0_policy(a: u32, ram_bytes: u64) -> (RandomAccessMode, u64) {
    let mode = zkvm_receipt::prover_budget::effective_random_access_mode(a, ram_bytes);
    let pinned = pinned_window_bytes(a, mode);
    let _ = M0_PINNED_MIN_A; // A<=20 folds into the fixed floor (pinned=0).
    (mode, pinned)
}

/// Re-export stream minimums for regression assertions.
pub const STREAM_MINIMUMS: (u64, u64) = (MIN_TWIST_STREAM_BYTES, MIN_OTHER_STREAMS_BYTES);

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn f48e3_m0_policy_matches_f48e2_partition_thresholds() {
        let mib = MIB;
        // F-48e.4: pinned m0_list requires >= 1 GiB; 256/448/512 MiB use
        // AddressSorted (no 128 MiB resident pinned window).
        assert_eq!(m0_policy(24, 512 * mib), (RandomAccessMode::AddressSorted, 0));
        assert_eq!(m0_policy(24, 1 << 30), (RandomAccessMode::Pinned, 128 * mib));
        assert_eq!(m0_policy(24, (1 << 30) - 1), (RandomAccessMode::AddressSorted, 0));
        // A=22/23/25/28 pinned windows derived from 8 * 2^A at 1 GiB+.
        assert_eq!(m0_policy(22, 1 << 30), (RandomAccessMode::Pinned, 32 * mib));
        assert_eq!(m0_policy(23, 1 << 30), (RandomAccessMode::Pinned, 64 * mib));
        assert_eq!(m0_policy(25, 1 << 30), (RandomAccessMode::Pinned, 256 * mib));
        assert_eq!(m0_policy(28, 3 << 30), (RandomAccessMode::Pinned, 2 * 1024 * mib));
        // A<=20 folded into fixed floor; A>28 refused (sorted mode, pinned=0).
        assert_eq!(m0_policy(20, 1 << 30), (RandomAccessMode::Pinned, 0));
        assert_eq!(m0_policy(29, 8 << 30), (RandomAccessMode::AddressSorted, 0));
    }

    /// Serializes the paged tests that share the process-global plan/
    /// shared-store state and scratch config (all paged table creators in
    /// this crate). Lazy cache buffers made these tests fast enough that
    /// parallel table creation raced the `/proc/self/fd` assertions.
    pub(crate) static PAGED_TEST_LOCK: Mutex<()> = Mutex::new(());

    /// Shared test configuration: first-call-wins process-global config with
    /// ram=2 GiB (A=24/25 pinned under the F-48e.4 >=1 GiB pinned rule). The
    /// scratch dir stays alive (all backing files are unlinked at creation).
    fn test_plan(a: u32) -> Option<Arc<PagingPlan>> {
        let dir = std::env::temp_dir().join(format!("zks-memcheck-paged-shared-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let _ = zks_paged::configure_prover(zks_paged::ProverPagingConfig {
            ram_bytes: 2 << 30,
            scratch_dir: dir,
        });
        plan(a)
    }

    #[cfg(target_os = "linux")]
    fn backing_fd_count() -> usize {
        std::fs::read_dir("/proc/self/fd")
            .map(|rd| {
                rd.filter_map(|e| e.ok())
                    .filter(|e| {
                        std::fs::read_link(e.path())
                            .ok()
                            .and_then(|p| p.to_str().map(|s| s.contains("zks-paged-")))
                            .unwrap_or(false)
                    })
                    .count()
            })
            .unwrap_or(0)
    }

    #[test]
    fn f48e4_repeated_paged_builds_release_tables_and_fds() {
        let _guard = PAGED_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let plan = test_plan(24).expect("A=24 plan");
        let store = &plan.store;
        assert_eq!(plan.mode, RandomAccessMode::Pinned);
        let base_tables = store.active_tables();
        #[cfg(target_os = "linux")]
        let base_fds = backing_fd_count();
        for round in 0..3 {
            // Simulate one proof's paged phases: twist tables and Shout columns.
            let twist: Vec<PagedTable<K>> = (0..3)
                .map(|i| checked(store.table(2048, &format!("tw{round}-{i}")), "twist table"))
                .collect();
            assert_eq!(store.active_tables(), base_tables + 3);
            #[cfg(target_os = "linux")]
            assert_eq!(backing_fd_count(), base_fds + 3, "round {round}: twist table fds");
            twist[0].set(5, K::from_u128(42)).unwrap();
            assert_eq!(twist[0].get(5).unwrap(), K::from_u128(42));

            let mut shout = PagedShoutTable::new();
            for h in 0..4usize {
                shout.add_column(plan.as_ref(), 256, |k| K::from_u128((k + h) as u128));
            }
            assert_eq!(store.active_tables(), base_tables + 7);
            #[cfg(target_os = "linux")]
            assert_eq!(backing_fd_count(), base_fds + 7, "round {round}: Shout column fds");
            {
                use crate::shout::ShoutTable;
                let mut buf = vec![K::ZERO; 4];
                shout.load_col_range(1, 10, &mut buf);
                assert_eq!(buf[0], K::from_u128(11));
            }
            drop(shout);
            assert_eq!(store.active_tables(), base_tables + 3);
            #[cfg(target_os = "linux")]
            assert_eq!(backing_fd_count(), base_fds + 3, "round {round}: Shout tables released");
            drop(twist);
            assert_eq!(store.active_tables(), base_tables, "round {round}: tables released at phase end");
            #[cfg(target_os = "linux")]
            assert_eq!(backing_fd_count(), base_fds, "round {round}: backing fds released");
        }
        // Explicit release API (as used for a sorted m0_list at phase end).
        let m0 = checked(store.table::<u64>(64, "m0_list"), "m0 table");
        assert_eq!(store.active_tables(), base_tables + 1);
        m0.release().unwrap();
        assert_eq!(store.active_tables(), base_tables);
        // The store's table array is reused, not grown by repeated builds.
        assert!(store.active_tables() <= 8);
    }

    #[test]
    fn f48e3_plan_cache_is_single_active_and_not_poisoned_by_small_a() {
        let _guard = PAGED_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        // A=20 proof first: no plan, and it must not poison a later A>=24.
        assert!(plan(20).is_none());
        let p24 = test_plan(24).expect("A=24 plan after A=20");
        assert_eq!(p24.mode, RandomAccessMode::Pinned);
        assert_eq!(p24.twist_cache_bytes, 1728 << 20);
        assert_eq!(p24.m0_cache_bytes, 128 << 20);
        let p24_cfg = p24.store.config();
        // Repeated A=24 calls reuse the same cached active plan.
        let p24_again = plan(24).expect("A=24 cached");
        assert!(Arc::ptr_eq(&p24, &p24_again));
        drop(p24_again);
        let p24_weak = Arc::downgrade(&p24);
        // PCS's shared store is the active plan's store (A=24 cache = 1728 MiB).
        let shared24 = zks_paged::shared_store().expect("A=24 shared store");
        assert_eq!(shared24.config().cache_bytes, p24_cfg.cache_bytes);

        // Switching A=24 -> A=25 must evict the old plan and drop its
        // store/cache, not retain both (A=25 pinned window is 256 MiB).
        drop(p24);
        let p25 = plan(25).expect("A=25 plan");
        assert_eq!(p25.mode, RandomAccessMode::Pinned);
        assert_eq!(p25.twist_cache_bytes, 1600 << 20);
        assert_eq!(p25.m0_cache_bytes, 256 << 20);
        assert!(
            p24_weak.upgrade().is_none(),
            "A=25 must evict/drop the old A=24 PagingPlan and its BlockStore cache"
        );
        assert!(Arc::ptr_eq(&p25, &plan(25).expect("A=25 cached")));
        let p25_cfg = p25.store.config();
        let shared25 = zks_paged::shared_store().expect("A=25 shared store");
        assert_eq!(
            shared25.config().cache_bytes, p25_cfg.cache_bytes,
            "PCS shared store must be the new A=25 store, not the old A=24 store"
        );
        assert_ne!(p24_cfg.cache_bytes, p25_cfg.cache_bytes);
        assert_ne!(shared24.config().cache_bytes, shared25.config().cache_bytes);

        // A<24 after A>=24 returns None without disturbing the active A=25.
        assert!(plan(23).is_none());
        assert!(Arc::ptr_eq(&p25, &plan(25).expect("A=25 still cached")));
        // Switching back to A=24 rebuilds correct A=24 params (not poisoned)
        // and evicts A=25's store/cache again.
        let p25_weak = Arc::downgrade(&p25);
        drop(p25);
        let p24_b = plan(24).expect("A=24 rebuilt after A=25");
        assert_eq!(p24_b.mode, RandomAccessMode::Pinned);
        assert_eq!(p24_b.twist_cache_bytes, 1728 << 20);
        assert_eq!(p24_b.m0_cache_bytes, 128 << 20);
        assert!(p25_weak.upgrade().is_none(), "A=24 must evict/drop the old A=25 plan");
        assert_eq!(
            zks_paged::shared_store()
                .expect("A=24 rebuilt shared store")
                .config()
                .cache_bytes,
            p24_b.store.config().cache_bytes
        );
        // A>28 is outside the model and has no plan.
        assert!(plan(29).is_none());
    }

    #[test]
    fn f48e4_inflight_plan_store_survives_other_a_eviction() {
        let _guard = PAGED_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        // An A=24 proof resolved and holds its plan Arc for the proof life.
        let p24 = test_plan(24).expect("A=24 in-flight plan");
        let p24_weak = Arc::downgrade(&p24);
        let cfg24 = p24.store.config();
        // Another thread starts A=25: cache evicts A=24 (no cache Arc), and
        // the legacy shared store is replaced by A=25's store.
        let p25 = test_plan(25).expect("A=25 concurrent plan");
        let shared = zks_paged::shared_store().expect("A=25 shared store");
        assert_eq!(shared.config().cache_bytes, p25.store.config().cache_bytes);
        assert_ne!(shared.config().cache_bytes, cfg24.cache_bytes);
        // The in-flight proof's Arc keeps its own A=24 plan/store alive and
        // usable; its tables are accounted in A=24's store, not A=25's.
        assert!(p24_weak.upgrade().is_some(), "in-flight Arc keeps old plan alive");
        let t = p24
            .store
            .table::<u64>(64, "inflight-a24")
            .expect("A=24 store still usable");
        t.set(3, 7).unwrap();
        assert_eq!(t.get(3).unwrap(), 7);
        assert_eq!(p24.store.active_tables(), 1);
        assert_eq!(p25.store.active_tables(), 0);
        drop(t);
        assert_eq!(p24.store.active_tables(), 0);
        assert_eq!(p25.store.active_tables(), 0);
        // Only after the in-flight proof drops its Arc does the evicted plan
        // (and its store/cache) go away.
        drop(p24);
        assert!(p24_weak.upgrade().is_none());
    }

    #[test]
    fn f48e3_sorted_key_loader_handles_sparse_gaps() {
        let data: Vec<u64> = (0..(1 << 16)).map(|k| k as u64 + 7).collect();
        let src = M0Source::Slice(&data);
        let keys: Vec<u32> = vec![0, 1, 16383, 16384, 65535];
        let mut got = Vec::new();
        for_each_word_in_key_order(&src, &keys, |k, w| got.push((k, w)));
        assert_eq!(
            got,
            vec![
                (0, 7),
                (1, 8),
                (16383, 16390),
                (16384, 16391),
                (65535, 65542),
            ]
        );
        assert_eq!(sorted_unique_addresses(&[&[3u32, 1, 3, 2], &[2, 5]]), vec![1, 2, 3, 5]);
    }
}
