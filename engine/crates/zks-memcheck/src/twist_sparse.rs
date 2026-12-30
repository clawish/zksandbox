//! F-55 — production sparse address-round evaluation for the BinaryTwist `rw`
//! sum-check (promoted from the P-12 `GO` probe).
//!
//! Enabled for `a >= SPARSE_MIN_A` (A=24 RAM Twist) when the density guard
//! passes; small profiles (register Twist a=6) stay on the dense/in-memory
//! path. High-touch guests or dense `M_0` fall back to the bounded paged (or
//! dense no-plan) address-round path, preserving proof bytes exactly.
//!
//! This module replaces ONLY the evaluation strategy of the last `a` (address)
//! rounds of `twist::rw_sumcheck_sparse`. The polynomial, round messages,
//! challenge derivation, fold rule and final table MLEs are unchanged:
//!
//! - In address round `round` (`remaining = a - round` variables left), pair
//!   `i` has `hlo[x] = hist_x[2i]`, `hhi[x] = hist_x[2i+1]` and contributes
//!   `vals[t] = eq0 * (sum_x beta[x]*ht_x(t)*(vt(t)+ph_x(t)) + beta[p]*hp(t)*inc0)`
//!   at `t in ts[0..4]`.
//! - `ht_x(t) = hlo[x] + t*(hlo[x] + hhi[x])` is the affine polynomial with
//!   endpoints `hlo[x]`, `hhi[x]`. If `hlo[x] == 0` AND `hhi[x] == 0` for ALL
//!   `x`, then `ht_x(t) == 0` for every `t`, so `vals[t] == 0` for every `t`.
//!   Omitting such a pair adds only exact `K::ZERO` terms; field addition is
//!   exact and associative/commutative, so `ev[0..4]` is identical.
//! - `hist_x` is stored as a canonical `SparseTab` (sorted unique keys, nonzero
//!   values only). Pairs visited in a round are exactly the distinct `k >> 1`
//!   of keys present in ANY `hist_x`.
//! - `vtab` is stored as a global canonical `SparseTab` of its nonzero folded
//!   entries — NOT restricted to active pairs — so for every active pair `i`
//!   both siblings `vtab[2i]` and `vtab[2i+1]` (missing = 0) are exact. Initial
//!   `vtab` is seeded directly from the sparse nonzero `M_0` entries (or a
//!   bounded chunked scan for raw-ELF callers) and overridden at `log.active`
//!   cells by `log.v_group_active(ai, 0)`; no dense `2^a` `hist` or `vtab`
//!   vectors/tables are ever materialised on the sparse path.
//! - Fold of a `SparseTab` groups sorted keys by parent `k >> 1` and applies
//!   the exact `bind_low` rule `lo + chal*(lo + hi)` (missing child = 0),
//!   dropping parent entries whose folded value is zero.
//!
//! A/B switches (`ZKS_P12_SPARSE=0` / `ZKS_FORCE_DENSE_ADDRESS_ROUNDS`) are
//! compiled only under the non-default `test-policy-switch` feature; release
//! builds have no environment kill switch.

use std::cell::Cell;

use rayon::prelude::*;
use zks_field::K;
use zks_sumcheck::{SumcheckProof, interpolate_eval};
use zks_transcript::Transcript;

use crate::lazy::WordEval;
use crate::paged::M0Source;
use crate::twist::{LogGroups, PhiEval, RwView, entry_val};

/// Smallest `A` using sparse address rounds (A=24 RAM Twist only).
pub(super) const SPARSE_MIN_A: usize = 24;
/// Density guard: require `active_pairs * DENSITY_GUARD_DEN <= half` (i.e.
/// <= 1/8 of the dense pairs) before taking the sparse path. Dense/uniform
/// high-touch workloads fall back to the bounded paged/dense scan.
pub(super) const DENSITY_GUARD_DEN: usize = 8;
/// Cap on sparse `vtab` support (nonzero `M_0~` entries). Each entry is 12 B;
/// 1,048,576 entries ≈ 12 MiB of keys/vals, well inside the F-48e fixed
/// allowance. Uniform dense `M_0` exceeds this and takes the bounded fallback.
pub(super) const SPARSE_VTAB_MAX_ENTRIES: usize = 1 << 20;
/// Parallel active-pair evaluation threshold and deterministic chunk size.
const PAR_PAIRS_THRESHOLD: usize = 2048;
const CHUNK_PAIRS: usize = 4096;

// Test-only thread-local override (`None` = consult the test-only env switch).
thread_local! {
    static FORCE: Cell<Option<bool>> = const { Cell::new(None) };
}

/// Whether the test-only dense A/B switch is compiled in and requested.
/// Release builds always return `false` (no env kill switch).
#[cfg(feature = "test-policy-switch")]
pub(crate) fn dense_forced() -> bool {
    if let Some(v) = FORCE.try_with(|c| c.get()).unwrap_or(None) {
        return !v;
    }
    std::env::var_os("ZKS_FORCE_DENSE_ADDRESS_ROUNDS").is_some()
        || std::env::var_os("ZKS_P12_SPARSE").is_some_and(|v| v == "0")
}

#[cfg(not(feature = "test-policy-switch"))]
pub(crate) fn dense_forced() -> bool {
    false
}

/// Run `f` with the test-only sparse switch forced to `force` on this thread.
/// Used by unit tests (`test-policy-switch` A/B and sparse-vs-dense equality).
#[cfg(any(test, feature = "test-policy-switch"))]
#[allow(dead_code)]
pub(crate) fn with_forced<T>(force: Option<bool>, f: impl FnOnce() -> T) -> T {
    let prev = FORCE.with(|c| {
        let prev = c.get();
        c.set(force);
        prev
    });
    let out = f();
    FORCE.with(|c| c.set(prev));
    out
}

/// Canonical sparse vector: keys strictly ascending, every stored value
/// nonzero. Missing keys evaluate to `K::ZERO`.
#[derive(Clone, Debug, Default)]
pub(super) struct SparseTab {
    pub(super) keys: Vec<u32>,
    pub(super) vals: Vec<K>,
}

impl SparseTab {
    pub(super) fn len(&self) -> usize {
        self.keys.len()
    }

    #[inline]
    fn get(&self, k: usize) -> K {
        match self.keys.binary_search(&(k as u32)) {
            Ok(idx) => self.vals[idx],
            Err(_) => K::ZERO,
        }
    }

    /// Build from a key-sorted slice, summing duplicate keys and dropping
    /// entries whose summed value is zero.
    fn from_sorted_pairs(ks: &[u32], mut vals: impl Iterator<Item = K>) -> Self {
        let mut keys = Vec::with_capacity(ks.len());
        let mut out_vals = Vec::with_capacity(ks.len());
        let mut i = 0usize;
        while i < ks.len() {
            let k = ks[i];
            let mut acc = K::ZERO;
            while i < ks.len() && ks[i] == k {
                acc += vals.next().unwrap_or(K::ZERO);
                i += 1;
            }
            if acc != K::ZERO {
                keys.push(k);
                out_vals.push(acc);
            }
        }
        SparseTab {
            keys,
            vals: out_vals,
        }
    }

    /// Fold low variable at `chal` using the exact `bind_low` arithmetic
    /// `lo + chal * (lo + hi)` and drop zero results, writing into `out`
    /// (reusing `out`'s allocations across rounds).
    fn fold_into_with(&self, chal: K, out: &mut SparseTab) {
        out.keys.clear();
        out.vals.clear();
        let mut idx = 0usize;
        while idx < self.keys.len() {
            let parent = self.keys[idx] >> 1;
            let mut lo = K::ZERO;
            let mut hi = K::ZERO;
            if (self.keys[idx] & 1) == 0 {
                lo = self.vals[idx];
                idx += 1;
            }
            if idx < self.keys.len() && (self.keys[idx] >> 1) == parent {
                hi = self.vals[idx];
                idx += 1;
            }
            let v = lo + chal * (lo + hi);
            if v != K::ZERO {
                out.keys.push(parent);
                out.vals.push(v);
            }
        }
    }
}

/// Cached merge cursor over a sorted `SparseTab`, advancing monotonically
/// over active pair indices `i` with `O(len + pairs)` total work (replacing
/// per-pair `binary_search`).
struct PairCursor<'a> {
    keys: &'a [u32],
    vals: &'a [K],
    pos: usize,
}

impl<'a> PairCursor<'a> {
    fn new(tab: &'a SparseTab, first_pair: usize) -> Self {
        let target = (first_pair as u32).saturating_mul(2);
        let pos = tab.keys.partition_point(|&k| k < target);
        PairCursor {
            keys: &tab.keys,
            vals: &tab.vals,
            pos,
        }
    }

    #[inline]
    fn pair(&mut self, i: usize) -> (K, K) {
        let lo = (i as u32) * 2;
        while self.pos < self.keys.len() && self.keys[self.pos] < lo {
            self.pos += 1;
        }
        let mut lo_v = K::ZERO;
        let mut hi_v = K::ZERO;
        if self.pos < self.keys.len() && self.keys[self.pos] == lo {
            lo_v = self.vals[self.pos];
            self.pos += 1;
        }
        if self.pos < self.keys.len() && self.keys[self.pos] == lo + 1 {
            hi_v = self.vals[self.pos];
        }
        (lo_v, hi_v)
    }
}

/// Initial `hist` sparse tables from the bound cycle-round view.
pub(super) fn initial_hist_tables(view: &RwView<'_>, np: usize) -> Vec<SparseTab> {
    (0..np)
        .map(|x| {
            let (ks, vs) = view.entries(0, x);
            SparseTab::from_sorted_pairs(ks, (0..ks.len()).map(|i| entry_val(vs, i)))
        })
        .collect()
}

/// Number of distinct active pairs in address round 0 (exact round-0 density
/// of the nonzero `hist` support).
pub(super) fn round0_active_pairs(tables: &[SparseTab]) -> usize {
    let mut pair_keys: Vec<u32> = Vec::new();
    for tb in tables {
        pair_keys.reserve(tb.keys.len());
        for &k in &tb.keys {
            pair_keys.push(k >> 1);
        }
    }
    pair_keys.sort_unstable();
    pair_keys.dedup();
    pair_keys.len()
}

/// Whether the density guard admits the sparse path for an `a`-bit Twist
/// instance with `active_pairs` active pairs in round 0.
pub(super) fn density_guard_passes(a: usize, active_pairs: usize) -> bool {
    let half = 1usize << (a - 1);
    active_pairs.saturating_mul(DENSITY_GUARD_DEN) <= half
}

/// Build initial sparse `vtab` from the sparse nonzero `M_0` entries
/// (`m0_sparse`, ascending keys), overriding active written cells with exact
/// `log.v_group_active(ai, 0)` semantics. Returns `None` when support exceeds
/// `SPARSE_VTAB_MAX_ENTRIES` (caller falls back to the bounded dense/paged
/// path). `ie.eval(0) == K::ZERO`, so omitted zero `M_0` words are exact.
fn build_initial_vtab_from_sparse(
    m0_sparse: &[(u32, u64)],
    ie: &WordEval,
    log: &impl LogGroups,
) -> Option<SparseTab> {
    let mut m0_keys: Vec<u32> = Vec::with_capacity(m0_sparse.len().min(SPARSE_VTAB_MAX_ENTRIES));
    let mut m0_vals: Vec<K> = Vec::with_capacity(m0_sparse.len().min(SPARSE_VTAB_MAX_ENTRIES));
    for &(k, w) in m0_sparse {
        if w == 0 {
            continue;
        }
        let v = ie.eval(w);
        if v != K::ZERO {
            if m0_keys.len() >= SPARSE_VTAB_MAX_ENTRIES {
                return None;
            }
            m0_keys.push(k);
            m0_vals.push(v);
        }
    }
    Some(merge_vtab_with_active(m0_keys, m0_vals, log))
}

/// Bounded chunked fallback for raw-ELF callers without a sparse `M_0` map.
/// Returns `None` if nonzero `M_0~` support would exceed the sparse cap.
fn build_initial_vtab_chunked(
    m0: &M0Source<'_>,
    ie: &WordEval,
    log: &impl LogGroups,
) -> Option<SparseTab> {
    const CHUNK: usize = 1 << 14;
    let mut m0_keys: Vec<u32> = Vec::new();
    let mut m0_vals: Vec<K> = Vec::new();
    let mut buf = vec![0u64; CHUNK];
    let mut start = 0usize;
    while start < m0.len() {
        let n = (m0.len() - start).min(CHUNK);
        m0.load_range(start, &mut buf[..n]);
        for (j, &w) in buf[..n].iter().enumerate() {
            let v = ie.eval(w);
            if v != K::ZERO {
                if m0_keys.len() >= SPARSE_VTAB_MAX_ENTRIES {
                    return None;
                }
                m0_keys.push((start + j) as u32);
                m0_vals.push(v);
            }
        }
        start += n;
    }
    drop(buf);
    Some(merge_vtab_with_active(m0_keys, m0_vals, log))
}

/// Two-pointer merge of sorted nonzero `M_0~` keys with sorted `log.active`
/// keys. Override semantics (NOT addition): at an active written cell `k`,
/// `vtab[k]` **replaces** `M_0~[k]` with `log.v_group_active(ai, 0)` (dropped
/// if zero), matching the dense `vtab[k] = ...` assignment.
fn merge_vtab_with_active(
    m0_keys: Vec<u32>,
    m0_vals: Vec<K>,
    log: &impl LogGroups,
) -> SparseTab {
    let active = log.active();
    let mut keys = Vec::with_capacity(m0_keys.len() + active.len());
    let mut vals = Vec::with_capacity(m0_keys.len() + active.len());
    let (mut i, mut ai) = (0usize, 0usize);
    while i < m0_keys.len() || ai < active.len() {
        if ai < active.len() && (i >= m0_keys.len() || active[ai] <= m0_keys[i]) {
            let k = active[ai];
            let v = log.v_group_active(ai, 0);
            ai += 1;
            if i < m0_keys.len() && m0_keys[i] == k {
                i += 1; // skip overridden M_0 entry
            }
            if v != K::ZERO {
                keys.push(k);
                vals.push(v);
            }
        } else {
            if m0_vals[i] != K::ZERO {
                keys.push(m0_keys[i]);
                vals.push(m0_vals[i]);
            }
            i += 1;
        }
    }
    SparseTab { keys, vals }
}

/// Seed initial sparse `vtab`: direct from sparse nonzero `M_0` entries when
/// available, else bounded chunked scan of `m0`.
pub(super) fn build_initial_vtab(
    m0: &M0Source<'_>,
    m0_sparse: Option<&[(u32, u64)]>,
    ie: &WordEval,
    log: &impl LogGroups,
) -> Option<SparseTab> {
    match m0_sparse {
        Some(sparse) => build_initial_vtab_from_sparse(sparse, ie, log),
        None => build_initial_vtab_chunked(m0, ie, log),
    }
}

/// Sparse replacement for the address rounds of `rw_sumcheck_sparse`.
/// Returns the exact same `(SumcheckProof, challenges, table MLEs)` triple.
/// `tables`/`vtab` are the density-guarded initial sparse maps; the caller
/// has already dropped `view`/`log` before this call.
#[allow(clippy::too_many_arguments)]
pub(super) fn rw_sumcheck_address_rounds_sparse(
    a: usize,
    np: usize,
    alpha0: &[K],
    alphas: &[Vec<K>],
    beta: &[K],
    eq0: K,
    inc0: K,
    mut tables: Vec<SparseTab>,
    mut vtab: SparseTab,
    transcript: &mut Transcript,
    msg_label: &[u8],
    chal_label: &[u8],
    msgs: &mut Vec<Vec<K>>,
    rs: &mut Vec<K>,
    mut cur: K,
    setup_s: f64,
) -> (SumcheckProof, Vec<K>, Vec<K>) {
    let p = np - 1;
    let t_all = std::time::Instant::now();
    let init_hist_nonzero: Vec<usize> = tables.iter().map(|t| t.len()).collect();
    let init_vtab_nonzero = vtab.len();

    let mut phi_const: Vec<K> = (0..np).map(|x| alpha0[x]).collect();
    let phi_coefs: Vec<Vec<K>> = (0..np).map(|x| alphas[x][..a].to_vec()).collect();
    let mut luts: Vec<PhiEval> = (0..np)
        .map(|x| PhiEval::new(phi_const[x], &phi_coefs[x][1..]))
        .collect();
    let ts: Vec<K> = (0..4).map(|k| K::t(k as u128)).collect();

    // Reused per-round buffers (no allocations in the hot loop).
    let mut pair_keys: Vec<u32> = Vec::new();
    let mut ev_chunks: Vec<[K; 4]> = Vec::new();
    let mut tab_scratch: Vec<SparseTab> = (0..np).map(|_| SparseTab::default()).collect();
    let mut vtab_scratch = SparseTab::default();
    let mut msg: Vec<K> = Vec::with_capacity(np + 2);
    let mut round0_s = 0.0f64;
    let mut rest_s = 0.0f64;
    let mut fold_s_total = 0.0f64;
    let stats = std::env::var_os("ZKS_P12_STATS").is_some();
    let mut round_lines = if stats {
        Vec::with_capacity(a)
    } else {
        Vec::new()
    };

    for (phi_offset, round) in (0..a).enumerate() {
        let remaining = a - round;
        let hist_nz_before: Vec<usize> = if stats {
            tables.iter().map(|t| t.len()).collect()
        } else {
            Vec::new()
        };
        let ev_t0 = std::time::Instant::now();
        for x in 0..np {
            luts[x].reset(phi_const[x], &phi_coefs[x][phi_offset + 1..]);
        }
        let alow: Vec<K> = (0..np).map(|x| phi_coefs[x][phi_offset]).collect();

        // Active pairs = distinct parents k >> 1 of nonzero hist keys.
        pair_keys.clear();
        for tb in &tables {
            pair_keys.reserve(tb.keys.len());
            for &k in &tb.keys {
                pair_keys.push(k >> 1);
            }
        }
        pair_keys.sort_unstable();
        pair_keys.dedup();
        let active_pairs = pair_keys.len();

        let eval_pair = |i: usize,
                         cursors: &mut [PairCursor<'_>],
                         vtab_cur: &mut PairCursor<'_>,
                         hbuf: &mut [(K, K)]|
         -> [K; 4] {
            let (v0, v1) = vtab_cur.pair(i);
            let dv = v0 + v1;
            for x in 0..np {
                hbuf[x] = cursors[x].pair(i);
            }
            let mut vals = [K::ZERO; 4];
            for (t, &tv) in ts.iter().enumerate() {
                let vt = v0 + tv * dv;
                let mut acc = K::ZERO;
                for x in 0..np {
                    let (hl, hh) = hbuf[x];
                    let ht = hl + tv * (hl + hh);
                    let ph = luts[x].eval(i) + tv * alow[x];
                    acc += beta[x] * ht * (vt + ph);
                }
                let (hp_l, hp_h) = hbuf[p];
                let hp = hp_l + tv * (hp_l + hp_h);
                acc += beta[p] * hp * inc0;
                vals[t] = eq0 * acc;
            }
            vals
        };
        let add4 = |mut a: [K; 4], b: [K; 4]| {
            for (x, y) in a.iter_mut().zip(b) {
                *x += y;
            }
            a
        };
        let ev: [K; 4] = if active_pairs >= PAR_PAIRS_THRESHOLD {
            // Deterministic parallel chunk evaluation: each chunk has its own
            // monotonic linear-merge cursors, and chunk sums are combined in
            // fixed index order.
            let nchunks = pair_keys.par_chunks(CHUNK_PAIRS).len();
            ev_chunks.clear();
            ev_chunks.resize(nchunks, [K::ZERO; 4]);
            pair_keys
                .par_chunks(CHUNK_PAIRS)
                .zip(ev_chunks.par_iter_mut())
                .for_each(|(chunk, dst)| {
                    let start_pair = chunk[0] as usize;
                    let mut cursors: Vec<PairCursor<'_>> = tables
                        .iter()
                        .map(|tb| PairCursor::new(tb, start_pair))
                        .collect();
                    let mut vtab_cur = PairCursor::new(&vtab, start_pair);
                    let mut hbuf = vec![(K::ZERO, K::ZERO); np];
                    let mut acc = [K::ZERO; 4];
                    for &i in chunk {
                        acc = add4(acc, eval_pair(i as usize, &mut cursors, &mut vtab_cur, &mut hbuf));
                    }
                    *dst = acc;
                });
            ev_chunks.iter().copied().fold([K::ZERO; 4], add4)
        } else {
            let mut cursors: Vec<PairCursor<'_>> =
                tables.iter().map(|tb| PairCursor::new(tb, 0)).collect();
            let mut vtab_cur = PairCursor::new(&vtab, 0);
            let mut hbuf = vec![(K::ZERO, K::ZERO); np];
            let mut acc = [K::ZERO; 4];
            for &i in &pair_keys {
                acc = add4(acc, eval_pair(i as usize, &mut cursors, &mut vtab_cur, &mut hbuf));
            }
            acc
        };
        let eval_s = ev_t0.elapsed().as_secs_f64();

        assert_eq!(
            ev[0] + ev[1],
            cur,
            "sparse twist: claim inconsistent with tables (g(0)+g(1) != claim)"
        );
        msg.clear();
        msg.push(ev[0]);
        msg.extend_from_slice(&ev[2..]);
        transcript.absorb_ks(msg_label, &msg);
        let chal = transcript.challenge_k(chal_label);
        msgs.push(std::mem::take(&mut msg));
        rs.push(chal);
        cur = interpolate_eval(&ev, chal);
        msg = Vec::with_capacity(np + 2);

        let fold_t0 = std::time::Instant::now();
        for (tb, scratch) in tables.iter_mut().zip(tab_scratch.iter_mut()) {
            tb.fold_into_with(chal, scratch);
            std::mem::swap(tb, scratch);
        }
        vtab.fold_into_with(chal, &mut vtab_scratch);
        std::mem::swap(&mut vtab, &mut vtab_scratch);
        for x in 0..np {
            phi_const[x] += chal * phi_coefs[x][phi_offset];
        }
        let fold_s = fold_t0.elapsed().as_secs_f64();

        if round == 0 {
            round0_s = eval_s + fold_s;
        } else {
            rest_s += eval_s + fold_s;
        }
        fold_s_total += fold_s;
        if stats {
            let sizes_str = tables
                .iter()
                .map(|t| t.len().to_string())
                .collect::<Vec<_>>()
                .join(",");
            let before_str = hist_nz_before
                .iter()
                .map(|s| s.to_string())
                .collect::<Vec<_>>()
                .join(",");
            round_lines.push(format!(
                "  round={round} remaining={remaining} active_pairs={active_pairs} hist_nonzero_before=[{before_str}] hist_nonzero_after_fold=[{sizes_str}] vtab_nonzero_after_fold={} eval_s={eval_s:.4} fold_s={fold_s:.4}",
                vtab.len()
            ));
        }
    }

    let vtab_mle = vtab.get(0);
    let mut mles = Vec::with_capacity(3 + np);
    mles.push(eq0);
    mles.push(vtab_mle);
    mles.push(inc0);
    for tb in &tables {
        mles.push(tb.get(0));
    }

    if stats {
        let init_str = init_hist_nonzero
            .iter()
            .map(|s| s.to_string())
            .collect::<Vec<_>>()
            .join(",");
        eprintln!(
            "[p12-sparse] a={a} np={np} setup_s={setup_s:.4} round0_s={round0_s:.4} rest_s={rest_s:.4} fold_s_total={fold_s_total:.4} address_total_s={:.4} init_hist_nonzero=[{init_str}] init_vtab_nonzero={init_vtab_nonzero}",
            t_all.elapsed().as_secs_f64()
        );
        for line in &round_lines {
            eprintln!("[p12-sparse]{line}");
        }
    }

    (
        SumcheckProof {
            round_msgs: std::mem::take(msgs),
        },
        std::mem::take(rs),
        mles,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::twist::{
        FinalMem, TwistClaims, TwistParams, build_witness, honest_claims, m0_table, twist_prove,
        twist_prove_m0, twist_verify,
    };
    use zks_sumcheck::{bind_low_in_place, mle_eval_bits};

    #[test]
    fn sparse_tab_fold_matches_dense_bind_low() {
        let nk = 1usize << 10;
        let mut dense = vec![K::ZERO; nk];
        let mut seed = 0x1234_5678_9abc_def0u64;
        for slot in &mut dense {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            if seed % 5 != 0 {
                *slot = K::from_u128(seed as u128 | 1);
            }
        }
        let ks: Vec<u32> = (0..nk).map(|i| i as u32).collect();
        let mut sp = SparseTab::from_sorted_pairs(&ks, dense.iter().copied());
        let mut scratch = SparseTab::default();
        for r in 0..10 {
            let chal = K::from_u128((r as u128) * 0x9e37_79b9 + 7);
            bind_low_in_place(&mut dense, chal);
            sp.fold_into_with(chal, &mut scratch);
            std::mem::swap(&mut sp, &mut scratch);
            let len = dense.len();
            assert_eq!(
                sp.len(),
                dense[..len].iter().filter(|v| **v != K::ZERO).count()
            );
            assert_eq!(sp.get(0), dense[0]);
            for (&k, &v) in sp.keys.iter().zip(sp.vals.iter()) {
                assert_eq!(v, dense[k as usize]);
            }
        }
    }

    #[test]
    fn pair_cursor_matches_binary_search() {
        let mut seed = 0x9876_5432_10u64;
        let mut keys = Vec::new();
        let mut vals = Vec::new();
        for k in 0..(1usize << 12) {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            if seed % 7 != 0 {
                keys.push(k as u32);
                vals.push(K::from_u128(seed as u128 | 1));
            }
        }
        let tab = SparseTab {
            keys: keys.clone(),
            vals: vals.clone(),
        };
        for start in [0usize, 17, 512, 1000] {
            let mut cur = PairCursor::new(&tab, start);
            for i in start..(1usize << 11) {
                let (a, b) = cur.pair(i);
                assert_eq!(a, tab.get(2 * i));
                assert_eq!(b, tab.get(2 * i + 1));
            }
        }
    }

    #[test]
    fn density_guard_boundary() {
        let a = 24usize;
        let half = 1usize << (a - 1);
        assert!(density_guard_passes(a, 0));
        assert!(density_guard_passes(a, 722));
        assert!(density_guard_passes(a, half / DENSITY_GUARD_DEN));
        assert!(!density_guard_passes(a, half / DENSITY_GUARD_DEN + 1));
        assert!(!density_guard_passes(a, half));
    }

    #[test]
    fn sparse_m0_seed_matches_chunked_seed_with_overrides() {
        let mut seed = 0x55aa_33cc_u64;
        let nk = 1usize << 10;
        let mut m0 = vec![0u64; nk];
        for (k, w) in m0.iter_mut().enumerate() {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            if k % 3 == 0 {
                *w = seed & 0x3f;
            }
        }
        let sparse: Vec<(u32, u64)> = m0
            .iter()
            .enumerate()
            .filter(|&(_, &w)| w != 0)
            .map(|(k, &w)| (k as u32, w))
            .collect();
        let r_o: Vec<K> = (0..6).map(|i| K::from_u128(i as u128 * 7 + 3)).collect();
        let ie = WordEval::new(&r_o);
        // Active cells: override an existing nonzero M_0 word (k=0), add a
        // new cell (k=1000), and zero out a nonzero M_0 word (k=3).
        struct MockLog {
            active: Vec<u32>,
            vals: Vec<K>,
        }
        impl LogGroups for MockLog {
            fn active(&self) -> &[u32] {
                &self.active
            }
            fn v_group_active(&self, ai: usize, _g: usize) -> K {
                self.vals[ai]
            }
            fn v_group(&self, _k: usize, _g: usize, _m0: &M0Source<'_>, _we: &WordEval) -> K {
                K::ZERO
            }
        }
        let log = MockLog {
            active: vec![0, 3, 1000],
            vals: vec![K::from_u128(77), K::ZERO, K::from_u128(99)],
        };
        let a = build_initial_vtab_from_sparse(&sparse, &ie, &log).unwrap();
        let b = build_initial_vtab_chunked(&M0Source::Slice(&m0), &ie, &log).unwrap();
        assert_eq!(a.keys, b.keys);
        assert_eq!(a.vals, b.vals);
        assert_eq!(a.get(0), K::from_u128(77));
        assert_eq!(a.get(3), K::ZERO);
        assert_eq!(a.get(1000), K::from_u128(99));
        // Uniform dense M_0 must trip the support cap (fallback).
        let dense_sparse: Vec<(u32, u64)> = (0..(2 * SPARSE_VTAB_MAX_ENTRIES) as u32)
            .map(|k| (k, (k as u64) | 1))
            .collect();
        assert!(build_initial_vtab_from_sparse(&dense_sparse, &ie, &log).is_none());
    }

    #[test]
    fn end_to_end_sparse_matches_dense_twist_proofs() {
        let mut seed = 42u64;
        let mut next_u64 = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for &(a, d, p, n) in &[
            (4usize, 2usize, 1usize, 5usize),
            (8, 4, 2, 7),
            (12, 6, 2, 9),
            (16, 8, 3, 11),
        ] {
            let nk = 1usize << a;
            let t = 1usize << n;
            let ell = 6usize;
            let l = 1u64 << ell;
            // Hot cluster of 4096 addresses plus cold random touches and
            // mostly-zero M_0 (models BinaryTwist locality at larger A).
            let mut m0: Vec<u64> = vec![0u64; nk];
            for slot in m0.iter_mut().take(4096.min(nk)) {
                if next_u64() % 3 != 0 {
                    *slot = next_u64() & (l - 1);
                }
            }
            let mut reads = vec![vec![0usize; t]; p];
            for r in &mut reads {
                for v in r.iter_mut() {
                    *v = if next_u64() % 4 == 0 {
                        (next_u64() as usize) % nk
                    } else {
                        (next_u64() as usize) % 4096.min(nk)
                    };
                }
            }
            let writes: Vec<usize> = (0..t)
                .map(|_| {
                    if next_u64() % 5 == 0 {
                        (next_u64() as usize) % nk
                    } else {
                        (next_u64() as usize) % 4096.min(nk)
                    }
                })
                .collect();
            let new_words: Vec<u64> = (0..t).map(|_| next_u64() & (l - 1)).collect();
            let params = TwistParams {
                name: format!("p12-a{a}"),
                a,
                d,
                p,
                n,
                ell,
            };
            let (wit, info) = build_witness(&params, &m0, &reads, &writes, &new_words);
            let r_o: Vec<K> = (0..ell)
                .map(|_| K::from_u128(next_u64() as u128 | 1))
                .collect();
            let r_c: Vec<K> = (0..n)
                .map(|_| K::from_u128(next_u64() as u128 | 1))
                .collect();
            let claims: TwistClaims = honest_claims(&params, &info, &r_o, &r_c);
            let fin_words = (0..4).map(|i| info.final_state[i]).collect();
            let fin = FinalMem {
                m: 2,
                s_out: 0,
                words: fin_words,
            };

            let mut tr1 = Transcript::new_default(b"p12-test");
            let (pr1, out1) = with_forced(Some(false), || {
                twist_prove(
                    &params,
                    &m0,
                    &wit,
                    &claims,
                    &mut tr1,
                    b"T",
                    Some(&fin),
                    true,
                )
            });
            let mut tr2 = Transcript::new_default(b"p12-test");
            let (pr2, _out2_unused) = with_forced(Some(true), || {
                twist_prove_m0(
                    &params,
                    &M0Source::Slice(&m0),
                    &wit,
                    &claims,
                    &mut tr2,
                    b"T",
                    Some(&fin),
                    true,
                )
            });
            assert_eq!(pr1, pr2, "proof mismatch for a={a}");

            let m0_bit = m0_table(&m0, a, ell);
            let m0_eval = |pt: &[K]| mle_eval_bits(&m0_bit, pt);
            let verified = twist_verify(
                &params,
                &m0_eval,
                &claims,
                &pr2,
                &mut Transcript::new_default(b"p12-test"),
                b"T",
                Some(&fin),
                true,
            )
            .expect("sparse proof verifies");
            assert_eq!(verified, out1);
        }
    }
}
