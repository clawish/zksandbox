//! P-12 probe only (feature `p12-sparse-twist`, off by default and off unless
//! `ZKS_P12_SPARSE=1` is set in feature-enabled builds): sparse address-round
//! evaluation for the BinaryTwist `rw` sum-check.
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
//!   `vtab` is `M_0~` (streamed in sequential chunks, nonzero `ie.eval(w)` kept)
//!   overridden at `log.active` cells by `log.v_group_active(ai, 0)`; no dense
//!   `2^a` `hist` or `vtab` vectors/tables are ever materialised.
//! - Fold of a `SparseTab` groups sorted keys by parent `k >> 1` and applies the
//!   exact `bind_low` rule `lo + chal*(lo + hi)` (missing child = 0), dropping
//!   parent entries whose folded value is zero.

use std::cell::Cell;
use std::time::Instant;

use rayon::prelude::*;
use zks_field::K;
use zks_sumcheck::{SumcheckProof, interpolate_eval};
use zks_transcript::Transcript;

use crate::lazy::WordEval;
use crate::paged::M0Source;
use crate::twist::{PhiEval, RwView, WriteLog, entry_val};

// Test-only thread-local override (`None` = consult `ZKS_P12_SPARSE`).
thread_local! {
    static FORCE: Cell<Option<bool>> = const { Cell::new(None) };
}

/// Whether the sparse probe path is selected for this thread/call.
pub(crate) fn requested() -> bool {
    if let Some(v) = FORCE.try_with(|c| c.get()).unwrap_or(None) {
        return v;
    }
    std::env::var_os("ZKS_P12_SPARSE").is_some_and(|v| v != "0")
}

/// Run `f` with the sparse address-round switch forced to `force` on the
/// current thread (unit tests only; does not mutate process environment).
#[cfg(test)]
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
struct SparseTab {
    keys: Vec<u32>,
    vals: Vec<K>,
}

impl SparseTab {
    fn len(&self) -> usize {
        self.keys.len()
    }

    #[inline]
    fn get(&self, k: usize) -> K {
        let k32 = k as u32;
        match self.keys.binary_search(&k32) {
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
    /// `lo + chal * (lo + hi)` and drop zero results.
    fn fold(&self, chal: K) -> Self {
        let mut keys = Vec::with_capacity(self.keys.len() / 2 + 1);
        let mut vals = Vec::with_capacity(self.keys.len() / 2 + 1);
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
                keys.push(parent);
                vals.push(v);
            }
        }
        SparseTab { keys, vals }
    }
}

/// Build initial `vtab` sparse map: `M_0~` on all nonzero evaluated words,
/// overridden at active written cells by `log.v_group_active(ai, 0)`.
/// Streams `m0` sequentially in bounded chunks (no random `m0` reads).
fn build_initial_vtab(m0: &M0Source<'_>, ie: &WordEval, log: &WriteLog) -> SparseTab {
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
                m0_keys.push((start + j) as u32);
                m0_vals.push(v);
            }
        }
        start += n;
    }
    drop(buf);

    // Two-pointer merge of sorted nonzero M_0 keys with sorted log.active keys.
    let active = &log.active;
    let mut keys = Vec::with_capacity(m0_keys.len() + active.len());
    let mut vals = Vec::with_capacity(m0_keys.len() + active.len());
    let (mut i, mut ai) = (0usize, 0usize);
    while i < m0_keys.len() || ai < active.len() {
        // Override semantics (NOT addition): dense does
        // `vtab[k] = log.v_group_active(ai, 0)` after `m0.eval_all`.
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

/// Sparse replacement for the address rounds of `rw_sumcheck_sparse`.
/// Returns the exact same `(SumcheckProof, challenges, table MLEs)` triple.
#[allow(clippy::too_many_arguments)]
pub(crate) fn rw_sumcheck_address_rounds_sparse(
    a: usize,
    np: usize,
    alpha0: &[K],
    alphas: &[Vec<K>],
    beta: &[K],
    m0: &M0Source<'_>,
    witness_r_o: &[K],
    view: &RwView<'_>,
    log: &WriteLog,
    transcript: &mut Transcript,
    msg_label: &[u8],
    chal_label: &[u8],
    msgs: &mut Vec<Vec<K>>,
    rs: &mut Vec<K>,
    mut cur: K,
) -> (SumcheckProof, Vec<K>, Vec<K>) {
    let p = np - 1;
    let t_all = Instant::now();
    let mut tables: Vec<SparseTab> = (0..np)
        .map(|x| {
            let (ks, vs) = view.entries(0, x);
            SparseTab::from_sorted_pairs(ks, (0..ks.len()).map(|i| entry_val(vs, i)))
        })
        .collect();
    let (eq0, inc0) = (view.eq(0), view.inc(0));
    let ie = WordEval::new(witness_r_o);
    let mut vtab = build_initial_vtab(m0, &ie, log);
    let init_hist_nonzero: Vec<usize> = tables.iter().map(|t| t.len()).collect();
    let init_vtab_nonzero = vtab.len();
    let setup_s = t_all.elapsed().as_secs_f64();

    let mut phi_const: Vec<K> = (0..np).map(|x| alpha0[x]).collect();
    let mut phi_coefs: Vec<Vec<K>> = (0..np).map(|x| alphas[x][..a].to_vec()).collect();
    let ts: Vec<K> = (0..4).map(|k| K::t(k as u128)).collect();

    let mut round0_s = 0.0f64;
    let mut rest_s = 0.0f64;
    let mut fold_s_total = 0.0f64;
    let mut round_lines = Vec::with_capacity(a);

    for round in 0..a {
        let remaining = a - round;
        let hist_nz_before: Vec<usize> = tables.iter().map(|t| t.len()).collect();
        let luts: Vec<PhiEval> = (0..np)
            .map(|x| PhiEval::new(phi_const[x], &phi_coefs[x][1..]))
            .collect();
        let alow: Vec<K> = (0..np).map(|x| phi_coefs[x][0]).collect();

        // Active pairs = distinct parents k >> 1 of nonzero hist keys.
        let mut pair_keys: Vec<u32> = Vec::new();
        for tb in &tables {
            pair_keys.reserve(tb.keys.len());
            for &k in &tb.keys {
                pair_keys.push(k >> 1);
            }
        }
        pair_keys.sort_unstable();
        pair_keys.dedup();
        let active_pairs = pair_keys.len();

        let ev_t0 = Instant::now();
        let eval_pair =
            |i: u32, out_hlo: &mut [K], out_hhi: &mut [K], out_phi: &mut [K]| -> [K; 4] {
                let iu = i as usize;
                let (lo, hi) = (2 * iu, 2 * iu + 1);
                for x in 0..np {
                    out_hlo[x] = tables[x].get(lo);
                    out_hhi[x] = tables[x].get(hi);
                    out_phi[x] = luts[x].eval(iu);
                }
                let v0 = vtab.get(lo);
                let dv = v0 + vtab.get(hi);
                let mut vals = [K::ZERO; 4];
                for (t, &tv) in ts.iter().enumerate() {
                    let vt = v0 + tv * dv;
                    let mut acc = K::ZERO;
                    for x in 0..np {
                        let ht = out_hlo[x] + tv * (out_hlo[x] + out_hhi[x]);
                        let ph = out_phi[x] + tv * alow[x];
                        acc += beta[x] * ht * (vt + ph);
                    }
                    let hp = out_hlo[p] + tv * (out_hlo[p] + out_hhi[p]);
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
        let ev: [K; 4] = if active_pairs >= 2048 {
            pair_keys
                .par_iter()
                .map_init(
                    || (vec![K::ZERO; np], vec![K::ZERO; np], vec![K::ZERO; np]),
                    |(hlo, hhi, phi), &i| eval_pair(i, hlo, hhi, phi),
                )
                .reduce(|| [K::ZERO; 4], add4)
        } else {
            let (mut acc, mut hlo, mut hhi, mut phi) = (
                [K::ZERO; 4],
                vec![K::ZERO; np],
                vec![K::ZERO; np],
                vec![K::ZERO; np],
            );
            for &i in &pair_keys {
                acc = add4(acc, eval_pair(i, &mut hlo, &mut hhi, &mut phi));
            }
            acc
        };
        let eval_s = ev_t0.elapsed().as_secs_f64();

        assert_eq!(
            ev[0] + ev[1],
            cur,
            "sparse twist: claim inconsistent with tables (g(0)+g(1) != claim)"
        );
        let mut msg = vec![ev[0]];
        msg.extend_from_slice(&ev[2..]);
        transcript.absorb_ks(msg_label, &msg);
        let chal = transcript.challenge_k(chal_label);
        msgs.push(msg);
        rs.push(chal);
        cur = interpolate_eval(&ev, chal);

        let fold_t0 = Instant::now();
        for tb in &mut tables {
            *tb = tb.fold(chal);
        }
        vtab = vtab.fold(chal);
        for x in 0..np {
            let low = phi_coefs[x][0];
            phi_const[x] += chal * low;
            phi_coefs[x].remove(0);
        }
        let fold_s = fold_t0.elapsed().as_secs_f64();

        if round == 0 {
            round0_s = eval_s + fold_s;
        } else {
            rest_s += eval_s + fold_s;
        }
        fold_s_total += fold_s;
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

    let vtab_mle = vtab.get(0);
    let mut mles = Vec::with_capacity(3 + np);
    mles.push(eq0);
    mles.push(vtab_mle);
    mles.push(inc0);
    for tb in &tables {
        mles.push(tb.get(0));
    }

    if std::env::var_os("ZKS_P12_STATS").is_some() {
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
        for r in 0..10 {
            let chal = K::from_u128((r as u128) * 0x9e37_79b9 + 7);
            bind_low_in_place(&mut dense, chal);
            sp = sp.fold(chal);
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
