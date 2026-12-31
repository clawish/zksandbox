//! F-56 slice 2 prover-only optimizations for Twist `virt` / `onehot`:
//! `U256` combine accumulation, precomputed `lam·c`, `AddrComps::Addrs` row
//! fast path, duplicate-cycle `VirtTerm` merging, and `[f56-virt]` /
//! `[f56-onehot]` attribution timers.
//!
//! Compiled only under the `prover` feature: the verifier's `onehot.rs`,
//! `lazy.rs` and `shout.rs` are untouched so `verifier.wasm` stays
//! byte-identical. No behavior switch in release builds.

use rayon::prelude::*;
use zks_field::K;
use zks_sumcheck::{
    SumcheckProof, bind_low_in_place, eq_table, interpolate_eval, sumcheck_init,
    sumcheck_round_evals,
};
use zks_transcript::Transcript;

use crate::lazy::{BOUND_TABLE_BUDGET, DIRECT_ROUNDS, SplitEq};
use crate::onehot::{
    AddrComps, EvalClaim, OneHotProof, PAR_THRESHOLD, VirtGroup, VirtProof, sample_onehot_point,
    split_point,
};
use crate::sublabel;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

static PROFILE_ON: OnceLock<bool> = OnceLock::new();
static DIRECT_ROW_NS: AtomicU64 = AtomicU64::new(0);
static DIRECT_COMBINE_NS: AtomicU64 = AtomicU64::new(0);
static MATERIALIZE_NS: AtomicU64 = AtomicU64::new(0);
static ROUND_EVALS_NS: AtomicU64 = AtomicU64::new(0);
static BIND_NS: AtomicU64 = AtomicU64::new(0);

#[inline(always)]
pub(crate) fn profile_enabled() -> bool {
    *PROFILE_ON.get_or_init(|| {
        std::env::var("ZKS_TWIST_PROFILE")
            .map(|v| v == "1")
            .unwrap_or(false)
    })
}

#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct SumcheckSnapshot {
    pub direct_row_ns: u64,
    pub direct_combine_ns: u64,
    pub materialize_ns: u64,
    pub round_evals_ns: u64,
    pub bind_ns: u64,
}

pub(crate) fn sumcheck_profile_snapshot() -> SumcheckSnapshot {
    SumcheckSnapshot {
        direct_row_ns: DIRECT_ROW_NS.load(Ordering::Relaxed),
        direct_combine_ns: DIRECT_COMBINE_NS.load(Ordering::Relaxed),
        materialize_ns: MATERIALIZE_NS.load(Ordering::Relaxed),
        round_evals_ns: ROUND_EVALS_NS.load(Ordering::Relaxed),
        bind_ns: BIND_NS.load(Ordering::Relaxed),
    }
}

pub(crate) fn snapshot_delta(before: SumcheckSnapshot) -> SumcheckSnapshot {
    let a = sumcheck_profile_snapshot();
    SumcheckSnapshot {
        direct_row_ns: a.direct_row_ns - before.direct_row_ns,
        direct_combine_ns: a.direct_combine_ns - before.direct_combine_ns,
        materialize_ns: a.materialize_ns - before.materialize_ns,
        round_evals_ns: a.round_evals_ns - before.round_evals_ns,
        bind_ns: a.bind_ns - before.bind_ns,
    }
}

#[inline]
fn record_direct(row_ns: u64, combine_ns: u64) {
    if row_ns != 0 {
        DIRECT_ROW_NS.fetch_add(row_ns, Ordering::Relaxed);
    }
    if combine_ns != 0 {
        DIRECT_COMBINE_NS.fetch_add(combine_ns, Ordering::Relaxed);
    }
}

#[inline]
fn record(timer: &AtomicU64, ns: u64) {
    if ns != 0 {
        timer.fetch_add(ns, Ordering::Relaxed);
    }
}

/// Number of direct rounds for given `n` and table `width` (same rule as
/// [`sumcheck_prove_rows`]).
pub(crate) fn direct_rounds(n: usize, width: usize) -> usize {
    let bound_bytes = (1u128 << n.saturating_sub(1))
        .saturating_mul(width as u128)
        .saturating_mul(std::mem::size_of::<K>() as u128);
    n.min(DIRECT_ROUNDS + usize::from(bound_bytes > BOUND_TABLE_BUDGET))
}

pub(crate) type RowFn<'a> = dyn Fn(usize, &mut [K]) + Sync + 'a;

#[inline(always)]
fn bound_row(row: &RowFn<'_>, eqw: &[K], g: usize, out: &mut [K], scratch: &mut [K]) {
    let base = g * eqw.len();
    if eqw.len() == 1 {
        row(base, out);
        return;
    }
    if eqw.len() == 2 {
        let ch = eqw[1];
        row(base, out);
        row(base + 1, scratch);
        for (o, &s) in out.iter_mut().zip(scratch.iter()) {
            *o += ch * (*o + s);
        }
        return;
    }
    out.iter_mut().for_each(|v| *v = K::ZERO);
    for (u, &e) in eqw.iter().enumerate() {
        row(base + u, scratch);
        for (o, &s) in out.iter_mut().zip(scratch.iter()) {
            *o += e * s;
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn sumcheck_prove_rows_profiled(
    n: usize,
    width: usize,
    row: &RowFn<'_>,
    combine: &(dyn Fn(&[K]) -> K + Sync),
    degree: usize,
    transcript: &mut Transcript,
    label: &[u8],
) -> (K, SumcheckProof, Vec<K>, Vec<K>) {
    assert!(degree >= 1, "degree must be >= 1");
    if n == 0 {
        let mut v = vec![K::ZERO; width];
        row(0, &mut v);
        let claim = combine(&v);
        sumcheck_init(transcript, label, claim, 0, degree);
        return (claim, SumcheckProof { round_msgs: vec![] }, vec![], v);
    }
    let msg_label = sublabel(label, b"/msg");
    let chal_label = sublabel(label, b"/chal");
    let mut msgs = Vec::with_capacity(n);
    let mut rs: Vec<K> = Vec::with_capacity(n);
    let (mut claim, mut cur) = (K::ZERO, K::ZERO);
    let bound_bytes = (1u128 << n.saturating_sub(1))
        .saturating_mul(width as u128)
        .saturating_mul(std::mem::size_of::<K>() as u128);
    let direct = n.min(DIRECT_ROUNDS + usize::from(bound_bytes > BOUND_TABLE_BUDGET));
    let prof = profile_enabled();
    for r in 0..direct {
        let eqw = eq_table(&rs);
        let half = 1usize << (n - r - 1);
        let pair = |acc: &mut Vec<K>, bufs: &mut [Vec<K>; 4], timers: &mut [u64; 2], m: usize| {
            let t0 = prof.then(Instant::now);
            let [l, rr, vals, scratch] = bufs;
            bound_row(row, &eqw, 2 * m, l, scratch);
            bound_row(row, &eqw, 2 * m + 1, rr, scratch);
            if let Some(t) = t0 {
                timers[0] += t.elapsed().as_nanos() as u64;
            }
            let t1 = prof.then(Instant::now);
            acc[0] += combine(l);
            if degree >= 1 {
                acc[1] += combine(rr);
            }
            // `scratch` is free after bound_row; reuse it for l + rr so the
            // sum is computed once per pair instead of once per k.
            for i in 0..width {
                scratch[i] = l[i] + rr[i];
            }
            for (k, slot) in acc.iter_mut().enumerate().skip(2) {
                for i in 0..width {
                    vals[i] = l[i] + scratch[i].mul_t(k as u128);
                }
                *slot += combine(vals);
            }
            if let Some(t) = t1 {
                timers[1] += t.elapsed().as_nanos() as u64;
            }
        };
        let new_bufs = || -> [Vec<K>; 4] { std::array::from_fn(|_| vec![K::ZERO; width]) };
        let ev: Vec<K> = if (1usize << n) >= PAR_THRESHOLD {
            (0..half)
                .into_par_iter()
                .with_min_len(1024)
                .fold(
                    || (vec![K::ZERO; degree + 1], new_bufs(), [0u64; 2]),
                    |(mut acc, mut bufs, mut timers), m| {
                        pair(&mut acc, &mut bufs, &mut timers, m);
                        (acc, bufs, timers)
                    },
                )
                .map(|(acc, _, timers)| {
                    if prof {
                        record_direct(timers[0], timers[1]);
                    }
                    acc
                })
                .reduce(
                    || vec![K::ZERO; degree + 1],
                    |mut a, b| {
                        for (x, y) in a.iter_mut().zip(&b) {
                            *x += *y;
                        }
                        a
                    },
                )
        } else {
            let (mut acc, mut bufs, mut timers) =
                (vec![K::ZERO; degree + 1], new_bufs(), [0u64; 2]);
            for m in 0..half {
                pair(&mut acc, &mut bufs, &mut timers, m);
            }
            if prof {
                record_direct(timers[0], timers[1]);
            }
            acc
        };
        if r == 0 {
            claim = ev[0] + ev[1];
            cur = claim;
            sumcheck_init(transcript, label, claim, n, degree);
        }
        assert_eq!(
            ev[0] + ev[1],
            cur,
            "claim inconsistent with tables (g(0)+g(1) != claim)"
        );
        let mut msg = Vec::with_capacity(degree);
        msg.push(ev[0]);
        msg.extend_from_slice(&ev[2..]);
        transcript.absorb_ks(&msg_label, &msg);
        let ch = transcript.challenge_k(&chal_label);
        msgs.push(msg);
        rs.push(ch);
        cur = interpolate_eval(&ev, ch);
    }
    // Materialise the bound tables (length 2^(n - direct)).
    let eqw = eq_table(&rs);
    let size = 1usize << (n - direct);
    let mut tables: Vec<Vec<K>> = vec![vec![K::ZERO; size]; width];
    {
        // Disjoint column pieces per chunk of groups, filled in parallel.
        const CH: usize = 1 << 10;
        let mut pieces: Vec<(usize, Vec<&mut [K]>)> = (0..size.div_ceil(CH))
            .map(|c| (c * CH, Vec::with_capacity(width)))
            .collect();
        for tb in &mut tables {
            for (c, part) in tb.chunks_mut(CH).enumerate() {
                pieces[c].1.push(part);
            }
        }
        let fill = |(g0, cols): (usize, Vec<&mut [K]>)| {
            let t0 = prof.then(Instant::now);
            let (mut out, mut scratch) = (vec![K::ZERO; width], vec![K::ZERO; width]);
            let mut cols = cols;
            for u in 0..cols[0].len() {
                bound_row(row, &eqw, g0 + u, &mut out, &mut scratch);
                for (col, &v) in cols.iter_mut().zip(&out) {
                    col[u] = v;
                }
            }
            if let Some(t) = t0 {
                record(&MATERIALIZE_NS, t.elapsed().as_nanos() as u64);
            }
        };
        if (1usize << n) >= PAR_THRESHOLD {
            pieces.into_par_iter().for_each(fill);
        } else {
            pieces.into_iter().for_each(fill);
        }
    }
    let mut bind_ns = 0u64;
    for _ in direct..n {
        let t0 = prof.then(Instant::now);
        let ev = sumcheck_round_evals(&tables, combine, degree);
        if let Some(t) = t0 {
            record(&ROUND_EVALS_NS, t.elapsed().as_nanos() as u64);
        }
        assert_eq!(
            ev[0] + ev[1],
            cur,
            "claim inconsistent with tables (g(0)+g(1) != claim)"
        );
        let mut msg = Vec::with_capacity(degree);
        msg.push(ev[0]);
        msg.extend_from_slice(&ev[2..]);
        transcript.absorb_ks(&msg_label, &msg);
        let ch = transcript.challenge_k(&chal_label);
        msgs.push(msg);
        rs.push(ch);
        cur = interpolate_eval(&ev, ch);
        let t1 = prof.then(Instant::now);
        for t in &mut tables {
            bind_low_in_place(t, ch);
        }
        if let Some(t) = t1 {
            bind_ns += t.elapsed().as_nanos() as u64;
        }
    }
    if prof {
        record(&BIND_NS, bind_ns);
    }
    let mles = tables.iter().map(|t| t[0]).collect();
    (claim, SumcheckProof { round_msgs: msgs }, rs, mles)
}

fn f56_onehot_claims(
    names: &[String],
    r: &[K],
    rp: &[K],
    s: &[K],
    evals: &[Vec<K>],
) -> Vec<EvalClaim> {
    let mut claims = Vec::with_capacity(2 * names.len());
    for (x, nm) in names.iter().enumerate() {
        let mut p1 = r.to_vec();
        p1.extend_from_slice(s);
        claims.push(EvalClaim {
            poly: nm.clone(),
            point: p1,
            value: evals[x][0],
        });
        let mut p2 = rp.to_vec();
        p2.extend_from_slice(s);
        claims.push(EvalClaim {
            poly: nm.clone(),
            point: p2,
            value: evals[x][1],
        });
    }
    claims
}

fn f56_virt_direct(groups: &[VirtGroup]) -> Vec<EvalClaim> {
    let mut out = Vec::new();
    for g in groups {
        for t in &g.terms {
            let mut point = g.r_k.clone();
            point.extend_from_slice(&t.cyc);
            out.push(EvalClaim {
                poly: g.names[0].clone(),
                point,
                value: t.value,
            });
        }
    }
    out
}

fn f56_virt_claims(
    groups: &[VirtGroup],
    d: usize,
    s: &[K],
    evals: &[K],
    a: usize,
) -> Vec<EvalClaim> {
    let mut out = Vec::with_capacity(groups.len() * d);
    for (gi, g) in groups.iter().enumerate() {
        for (i, rc) in split_point(&g.r_k, a, d).into_iter().enumerate() {
            let mut point = rc;
            point.extend_from_slice(s);
            out.push(EvalClaim {
                poly: g.names[i].clone(),
                point,
                value: evals[gi * d + i],
            });
        }
    }
    out
}

/// Exact `v[0] · Σ_x lam[x] · (v[1+2x]^3 + c · v[2+2x])`.
/// Accumulates unreduced `U256` carry-less products (reduction is linear over
/// GF(2)) so only one reduction per term's cube/square plus the final two are
/// needed instead of one per product. `lam_c[x] = lam[x] · c` is precomputed.
#[inline(always)]
fn f56_onehot_combine(lam: &[K], lam_c: &[K], v: &[K]) -> K {
    use zks_field::U256;
    let mut u = U256::ZERO;
    for x in 0..lam.len() {
        let xv = v[1 + 2 * x];
        let yv = v[2 + 2 * x];
        let xv3 = xv * xv * xv;
        u += lam[x].clmul(xv3);
        u += lam_c[x].clmul(yv);
    }
    v[0].clmul(u.reduce()).reduce()
}

pub(crate) fn f56_onehot_prove(
    comps: &[&AddrComps],
    names: &[String],
    ac: usize,
    n: usize,
    transcript: &mut Transcript,
    label: &[u8],
) -> (OneHotProof, Vec<EvalClaim>) {
    let prof = profile_enabled();
    let t_start = prof.then(Instant::now);
    let flat: Vec<(&AddrComps, usize)> = comps
        .iter()
        .flat_map(|c| (0..c.d()).map(move |i| (*c, i)))
        .collect();
    assert!(
        flat.iter()
            .all(|(c, _)| c.ac() == ac && c.cycles() == 1 << n),
        "onehot_prove: component shape mismatch"
    );
    let (r, rp, c) = sample_onehot_point(transcript, label, ac);
    let rho = transcript.challenge_ks(&sublabel(label, b"/rho"), n);
    let lam = transcript.challenge_ks(&sublabel(label, b"/lambda"), flat.len());
    let (er, erp, se) = (eq_table(&r), eq_table(&rp), SplitEq::new(&rho));
    // Production path: every component is `AddrComps::Addrs` (one address per
    // cycle), so a row is a direct table lookup with no enum dispatch.
    let ac_mask = (1usize << ac) - 1;
    let fast_addrs: Option<Vec<(&[u32], usize)>> = flat
        .iter()
        .map(|&(cm, i)| match cm {
            AddrComps::Addrs { addrs, .. } => Some((addrs.as_slice(), i * ac)),
            AddrComps::Bits { .. } => None,
        })
        .collect();
    let row = |j: usize, out: &mut [K]| {
        out[0] = se.at(j);
        if let Some(spec) = &fast_addrs {
            for (x, &(addrs, shift)) in spec.iter().enumerate() {
                let idx = ((addrs[j] as usize) >> shift) & ac_mask;
                out[1 + 2 * x] = er[idx];
                out[2 + 2 * x] = erp[idx];
            }
        } else {
            for (x, &(cm, i)) in flat.iter().enumerate() {
                out[1 + 2 * x] = cm.row_eval(i, j, &er);
                out[2 + 2 * x] = cm.row_eval(i, j, &erp);
            }
        }
    };
    let lam_c: Vec<K> = lam.iter().map(|&l| l * c).collect();
    let combine = |v: &[K]| f56_onehot_combine(&lam, &lam_c, v);
    let t_sc = prof.then(Instant::now);
    let snap = prof.then(sumcheck_profile_snapshot);
    let width = 1 + 2 * flat.len();
    // The honest prover sums its actual tables (0 for valid rows).
    let (_, sc, s, mles) = sumcheck_prove_rows_profiled(
        n,
        width,
        &row,
        &combine,
        4,
        transcript,
        &sublabel(label, b"/sc"),
    );
    if let (Some(t_start), Some(t_sc), Some(snap)) = (t_start, t_sc, snap) {
        let p = snapshot_delta(snap);
        let s = |ns: u64| ns as f64 / 1e9;
        eprintln!(
            "[f56-onehot] flat={} width={} n={} direct={} setup_s={:.4} sc_s={:.4} row_s={:.4} combine_s={:.4} materialize_s={:.4} round_evals_s={:.4} bind_s={:.4}",
            flat.len(),
            width,
            n,
            direct_rounds(n, width),
            t_sc.duration_since(t_start).as_secs_f64(),
            t_sc.elapsed().as_secs_f64(),
            s(p.direct_row_ns),
            s(p.direct_combine_ns),
            s(p.materialize_ns),
            s(p.round_evals_ns),
            s(p.bind_ns)
        );
    }
    let evals: Vec<Vec<K>> = (0..flat.len())
        .map(|x| vec![mles[1 + 2 * x], mles[2 + 2 * x]])
        .collect();
    let ev_flat: Vec<K> = evals.iter().flatten().copied().collect();
    transcript.absorb_ks(&sublabel(label, b"/evals"), &ev_flat);
    let claims = f56_onehot_claims(names, &r, &rp, &s, &evals);
    (OneHotProof { sc, evals }, claims)
}

pub(crate) fn f56_virt_prove(
    groups: &[VirtGroup],
    comps_per_group: &[&AddrComps],
    a: usize,
    d: usize,
    n: usize,
    transcript: &mut Transcript,
    label: &[u8],
) -> (Option<VirtProof>, Vec<EvalClaim>) {
    if d == 1 {
        return (None, f56_virt_direct(groups));
    }
    assert_eq!(groups.len(), comps_per_group.len(), "virt_prove: groups");
    assert!(
        comps_per_group
            .iter()
            .all(|c| c.d() == d && c.ac() == a / d && c.cycles() == 1 << n),
        "virt_prove: component shape mismatch"
    );
    let prof = profile_enabled();
    let t_start = prof.then(Instant::now);
    let nterms: usize = groups.iter().map(|g| g.terms.len()).sum();
    let nu = transcript.challenge_ks(&sublabel(label, b"/nu"), nterms);
    // Per group: its terms' (ν_t, split eq(c_t, ·)), and eq_table of
    // each chunk point.
    let mut tpos = 0usize;
    let mut terms: Vec<Vec<(K, SplitEq)>> = Vec::with_capacity(groups.len());
    let mut chunk_eqs: Vec<Vec<Vec<K>>> = Vec::with_capacity(groups.len());
    for g in groups {
        // Terms with the same cycle point share one SplitEq; ν is drawn in
        // the original order first, so merging coefficients is exact.
        let mut ts: Vec<(K, &[K], SplitEq)> = Vec::with_capacity(g.terms.len());
        for term in &g.terms {
            let nv = nu[tpos];
            tpos += 1;
            if let Some(entry) = ts.iter_mut().find(|(_, cyc, _)| *cyc == &term.cyc[..]) {
                entry.0 += nv;
            } else {
                ts.push((nv, &term.cyc, SplitEq::new(&term.cyc)));
            }
        }
        terms.push(ts.into_iter().map(|(nv, _, se)| (nv, se)).collect());
        chunk_eqs.push(
            split_point(&g.r_k, a, d)
                .iter()
                .map(|rc| eq_table(rc))
                .collect(),
        );
    }
    let ng = groups.len();
    // Table layout: one coefficient table per group, then d per group.
    let row = |j: usize, out: &mut [K]| {
        for gi in 0..ng {
            let mut coef = K::ZERO;
            for (nv, se) in &terms[gi] {
                coef += *nv * se.at(j);
            }
            out[gi] = coef;
            for (i, e) in chunk_eqs[gi].iter().enumerate() {
                out[ng + gi * d + i] = comps_per_group[gi].row_eval(i, j, e);
            }
        }
    };
    // Accumulate the term products in U256; reduce once (GF(2)-linear).
    let combine = |v: &[K]| {
        use zks_field::U256;
        let mut u = U256::ZERO;
        for gi in 0..ng {
            let mut prod = v[ng + gi * d];
            for i in 1..d {
                prod *= v[ng + gi * d + i];
            }
            u += v[gi].clmul(prod);
        }
        u.reduce()
    };
    let t_sc = prof.then(Instant::now);
    let snap = prof.then(sumcheck_profile_snapshot);
    let width = ng * (1 + d);
    // The honest prover sums the actual tables (not the claimed value).
    let (_, sc, s, mles) = sumcheck_prove_rows_profiled(
        n,
        width,
        &row,
        &combine,
        d + 1,
        transcript,
        &sublabel(label, b"/sc"),
    );
    if let (Some(t_start), Some(t_sc), Some(snap)) = (t_start, t_sc, snap) {
        let p = snapshot_delta(snap);
        let s = |ns: u64| ns as f64 / 1e9;
        eprintln!(
            "[f56-virt] ng={} d={} width={} n={} direct={} setup_s={:.4} sc_s={:.4} row_s={:.4} combine_s={:.4} materialize_s={:.4} round_evals_s={:.4} bind_s={:.4}",
            ng,
            d,
            width,
            n,
            direct_rounds(n, width),
            t_sc.duration_since(t_start).as_secs_f64(),
            t_sc.elapsed().as_secs_f64(),
            s(p.direct_row_ns),
            s(p.direct_combine_ns),
            s(p.materialize_ns),
            s(p.round_evals_ns),
            s(p.bind_ns)
        );
    }
    let evals = mles[ng..].to_vec();
    transcript.absorb_ks(&sublabel(label, b"/evals"), &evals);
    let claims = f56_virt_claims(groups, d, &s, &evals, a);
    (Some(VirtProof { sc, evals }), claims)
}
