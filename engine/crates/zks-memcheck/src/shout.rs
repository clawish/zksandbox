//! BinaryShout (spec 07 §7.4). Mirrors `reference/zksref/shout.py`
//! byte for byte in its transcript interaction.

use zks_field::K;
use zks_sumcheck::{
    SumcheckProof, VerificationError, combine_sum, mle_eval, sumcheck_prove, sumcheck_verify,
};
use zks_transcript::{Transcript, u64le};
use rayon::prelude::*;

use crate::onehot::PAR_THRESHOLD;
use crate::onehot::{
    AddrComps, EvalClaim, OneHotProof, VirtGroup, VirtProof, VirtTerm, onehot_prove, onehot_verify,
    virt_prove, virt_verify,
};
use crate::sublabel;

/// Parameters of one BinaryShout instance.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShoutParams {
    pub name: String,
    /// Table has `2^a` rows.
    pub a: usize,
    /// Number of address components, `d | a`.
    pub d: usize,
    /// `T = 2^n` cycles.
    pub n: usize,
}

/// One claim group: all claims at one cycle point `r_c`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShoutClaims {
    /// Cycle point, `K^n`.
    pub r_c: Vec<K>,
    /// Indices of the table columns claimed (increasing).
    pub cols: Vec<usize>,
    /// `rv_h~(r_c)` for `h` in `cols`.
    pub rv: Vec<K>,
    /// `f_t~(r_c)`, `t = 0..a-1` (`t = 0` is the LSB), or `None`.
    pub bits: Option<Vec<K>>,
}

/// Proof of one BinaryShout instance.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShoutProof {
    pub read: SumcheckProof,
    pub ra_evals: Vec<K>,
    pub virt: Option<VirtProof>,
    pub onehot: OneHotProof,
}

/// The component polynomial names `{name}/ra/{i}`, `i` 1-based.
pub fn comp_names(params: &ShoutParams) -> Vec<String> {
    (0..params.d)
        .map(|i| format!("{}/ra/{}", params.name, i + 1))
        .collect()
}

/// `ra~(k, r_c)` for all Boolean `k` (length `2^a`): a histogram of
/// the addresses weighted by `eq(r_c, j)` (§7.10), `O(T + 2^a)`.
fn ra_at(params: &ShoutParams, comps: &AddrComps, r_c: &[K]) -> Vec<K> {
    comps.ra_at(params.a, r_c)
}

/// The honest claim group at cycle point `r_c` for the given table and
/// address components. `cols = None` claims every column.
pub fn shout_honest_claims(
    params: &ShoutParams,
    table: &[Vec<K>],
    comps: &AddrComps,
    r_c: &[K],
    cols: Option<&[usize]>,
    with_bits: bool,
) -> ShoutClaims {
    let cols: Vec<usize> = match cols {
        None => (0..table.len()).collect(),
        Some(c) => c.to_vec(),
    };
    let ra = ra_at(params, comps, r_c);
    let mut rv = Vec::with_capacity(cols.len());
    for &h in &cols {
        let mut acc = K::ZERO;
        for (k, &v) in ra.iter().enumerate() {
            acc += v * table[h][k];
        }
        rv.push(acc);
    }
    let bits = if with_bits {
        let mut bits = Vec::with_capacity(params.a);
        for t in 0..params.a {
            let mut acc = K::ZERO;
            for (k, &v) in ra.iter().enumerate() {
                if (k >> t) & 1 == 1 {
                    acc += v;
                }
            }
            bits.push(acc);
        }
        Some(bits)
    } else {
        None
    };
    ShoutClaims {
        r_c: r_c.to_vec(),
        cols,
        rv,
        bits,
    }
}

fn phi_table(
    alpha0: K,
    alphas: Option<&[K]>,
    gammas: &[K],
    table: &[Vec<K>],
    cols: &[usize],
    a: usize,
) -> Vec<K> {
    let nk = 1usize << a;
    let base = |k: usize| {
        let mut v = alpha0;
        if let Some(alphas) = alphas {
            for (t, &al) in alphas.iter().enumerate().take(a) {
                if (k >> t) & 1 == 1 {
                    v += al;
                }
            }
        }
        v
    };
    let mut out: Vec<K> = if nk >= PAR_THRESHOLD {
        (0..nk).into_par_iter().map(base).collect()
    } else {
        (0..nk).map(base).collect()
    };
    for (&g, &h) in gammas.iter().zip(cols) {
        if nk >= PAR_THRESHOLD {
            out.par_iter_mut()
                .zip(&table[h])
                .for_each(|(v, &tv)| *v += g * tv);
        } else {
            for (v, &tv) in out.iter_mut().zip(&table[h]) {
                *v += g * tv;
            }
        }
    }
    out
}

fn absorb(tr: &mut Transcript, label: &[u8], groups: &[ShoutClaims]) {
    tr.absorb_bytes(&sublabel(label, b"/ngroups"), &u64le(groups.len() as u64));
    for g in groups {
        tr.absorb_ks(&sublabel(label, b"/point"), &g.r_c);
        let mut cols_bytes = Vec::with_capacity(8 * g.cols.len() + 1);
        for &h in &g.cols {
            cols_bytes.extend_from_slice(&u64le(h as u64));
        }
        cols_bytes.push(if g.bits.is_some() { 0x01 } else { 0x00 });
        tr.absorb_bytes(&sublabel(label, b"/cols"), &cols_bytes);
        tr.absorb_ks(&sublabel(label, b"/rv"), &g.rv);
        if let Some(bits) = &g.bits {
            tr.absorb_ks(&sublabel(label, b"/bits"), bits);
        }
    }
}

/// Per group `(α_{g,0}, α_{g,1..a} or None, γ_g)`, then `β`.
type GroupCoeffs = (K, Option<Vec<K>>, Vec<K>);

fn coeffs(
    tr: &mut Transcript,
    label: &[u8],
    a: usize,
    groups: &[ShoutClaims],
) -> (Vec<GroupCoeffs>, Vec<K>) {
    let mut out = Vec::with_capacity(groups.len());
    for g in groups {
        let alpha0 = tr.challenge_nonzero_k(&sublabel(label, b"/alpha0"));
        let alphas = if g.bits.is_some() {
            Some(tr.challenge_ks(&sublabel(label, b"/alpha"), a))
        } else {
            None
        };
        let gammas = tr.challenge_ks(&sublabel(label, b"/gamma"), g.cols.len());
        out.push((alpha0, alphas, gammas));
    }
    let beta = tr.challenge_ks(&sublabel(label, b"/beta"), groups.len());
    (out, beta)
}

/// The verifier's per-group claim `alpha0 + Σ α f + Σ γ rv`.
fn group_claim(g: &ShoutClaims, co: &GroupCoeffs) -> K {
    let (alpha0, alphas, gammas) = co;
    let mut c = *alpha0;
    if let (Some(alphas), Some(bits)) = (alphas, &g.bits) {
        for (&al, &f) in alphas.iter().zip(bits) {
            c += al * f;
        }
    }
    for (&ga, &v) in gammas.iter().zip(&g.rv) {
        c += ga * v;
    }
    c
}

/// Prove one BinaryShout instance (spec 07 §7.4). `table` is the public
/// table: `c` columns of `2^a` field elements. Returns the proof and
/// the output claims (virtualization claims, then one-hot claims).
pub fn shout_prove(
    params: &ShoutParams,
    table: &[Vec<K>],
    comps: &AddrComps,
    groups: &[ShoutClaims],
    transcript: &mut Transcript,
    label: &[u8],
) -> (ShoutProof, Vec<EvalClaim>) {
    let (a, d, n) = (params.a, params.d, params.n);
    absorb(transcript, label, groups);
    let (cos, beta) = coeffs(transcript, label, a, groups);
    let ra_rs: Vec<Vec<K>> = groups
        .iter()
        .map(|g| ra_at(params, comps, &g.r_c))
        .collect();
    let phis: Vec<Vec<K>> = groups
        .iter()
        .zip(&cos)
        .map(|(g, co)| phi_table(co.0, co.1.as_deref(), &co.2, table, &g.cols, a))
        .collect();
    let g_count = groups.len();
    let combine = {
        let beta = beta.clone();
        move |v: &[K]| {
            let mut acc = K::ZERO;
            for g in 0..g_count {
                acc += beta[g] * v[g] * v[g_count + g];
            }
            acc
        }
    };
    let mut tables = ra_rs;
    tables.extend(phis);
    // The honest prover sums its actual tables (not the claimed value).
    let claim = combine_sum(&tables, &combine);
    let (sc, r_k, mles) = sumcheck_prove(
        claim,
        tables,
        &combine,
        2,
        transcript,
        &sublabel(label, b"/read"),
    );
    let ra_evals = mles[..groups.len()].to_vec();
    transcript.absorb_ks(&sublabel(label, b"/ra_evals"), &ra_evals);
    let names = comp_names(params);
    let grp = VirtGroup {
        names: names.clone(),
        r_k,
        terms: groups
            .iter()
            .zip(&ra_evals)
            .map(|(g, &v)| VirtTerm {
                cyc: g.r_c.clone(),
                value: v,
            })
            .collect(),
    };
    let (vproof, mut claims) = virt_prove(
        &[grp],
        &[comps],
        a,
        d,
        n,
        transcript,
        &sublabel(label, b"/virt"),
    );
    let (oproof, oclaims) = onehot_prove(
        &[comps],
        &names,
        a / d,
        n,
        transcript,
        &sublabel(label, b"/onehot"),
    );
    claims.extend(oclaims);
    (
        ShoutProof {
            read: sc,
            ra_evals,
            virt: vproof,
            onehot: oproof,
        },
        claims,
    )
}

/// Verify one BinaryShout instance, returning the output claims.
/// `table` is the public table: `c` columns of `2^a` field elements.
///
/// # Errors
/// Returns [`VerificationError`] on malformed claims or proof or any
/// failing check.
pub fn shout_verify(
    params: &ShoutParams,
    table: &[Vec<K>],
    groups: &[ShoutClaims],
    proof: &ShoutProof,
    transcript: &mut Transcript,
    label: &[u8],
) -> Result<Vec<EvalClaim>, VerificationError> {
    let (a, d, n) = (params.a, params.d, params.n);
    for g in groups {
        if g.r_c.len() != n
            || g.rv.len() != g.cols.len()
            || g.bits.as_ref().is_some_and(|b| b.len() != a)
            || g.cols.iter().any(|&h| h >= table.len())
        {
            return Err(VerificationError::new("shout: malformed claims"));
        }
    }
    if proof.ra_evals.len() != groups.len() {
        return Err(VerificationError::new("shout: malformed proof"));
    }
    absorb(transcript, label, groups);
    let (cos, beta) = coeffs(transcript, label, a, groups);
    let mut claim = K::ZERO;
    for ((&b, g), co) in beta.iter().zip(groups).zip(&cos) {
        claim += b * group_claim(g, co);
    }
    let (r_k, expected) = sumcheck_verify(
        claim,
        a,
        2,
        &proof.read,
        transcript,
        &sublabel(label, b"/read"),
    )?;
    let mut val = K::ZERO;
    for (((&b, g), co), &ra) in beta.iter().zip(groups).zip(&cos).zip(&proof.ra_evals) {
        let (alpha0, alphas, gammas) = co;
        let mut phi = *alpha0;
        if let Some(alphas) = alphas {
            for (&al, &x) in alphas.iter().zip(&r_k) {
                phi += al * x;
            }
        }
        for (&ga, &h) in gammas.iter().zip(&g.cols) {
            phi += ga * mle_eval(&table[h], &r_k);
        }
        val += b * ra * phi;
    }
    if val != expected {
        return Err(VerificationError::new("shout: read check failed"));
    }
    transcript.absorb_ks(&sublabel(label, b"/ra_evals"), &proof.ra_evals);
    let names = comp_names(params);
    let grp = VirtGroup {
        names: names.clone(),
        r_k,
        terms: groups
            .iter()
            .zip(&proof.ra_evals)
            .map(|(g, &v)| VirtTerm {
                cyc: g.r_c.clone(),
                value: v,
            })
            .collect(),
    };
    let mut claims = virt_verify(
        &[grp],
        a,
        d,
        n,
        proof.virt.as_ref(),
        transcript,
        &sublabel(label, b"/virt"),
    )?;
    let oclaims = onehot_verify(
        &names,
        a / d,
        n,
        &proof.onehot,
        transcript,
        &sublabel(label, b"/onehot"),
    )?;
    claims.extend(oclaims);
    Ok(claims)
}

// ---- F-48e.4: prover-only bounded paged Shout table -----------------------
//
// Everything below is compiled only with the `prover` feature (zks-prover /
// zks-memcheck --features prover); the verifier build (without `prover`)
// keeps the original dense `shout_prove`/`shout_verify` byte-identical.

/// A column-major Shout table: `ncols` columns of `rows` field elements.
/// The prover uses this to stream dense `Vec<Vec<K>>` columns or `zks-paged`
/// columns from the shared bounded store.
#[cfg(feature = "prover")]
pub trait ShoutTable {
    /// Number of columns.
    fn ncols(&self) -> usize;
    /// Rows per column (`2^a`).
    fn rows(&self) -> usize;
    /// Load `out.len()` elements of column `h` starting at row `start`.
    fn load_col_range(&self, h: usize, start: usize, out: &mut [K]);
}

#[cfg(feature = "prover")]
impl ShoutTable for [Vec<K>] {
    fn ncols(&self) -> usize {
        self.len()
    }
    fn rows(&self) -> usize {
        self.first().map_or(0, Vec::len)
    }
    fn load_col_range(&self, h: usize, start: usize, out: &mut [K]) {
        out.copy_from_slice(&self[h][start..start + out.len()]);
    }
}

#[cfg(feature = "prover")]
impl ShoutTable for Vec<Vec<K>> {
    fn ncols(&self) -> usize {
        self.as_slice().ncols()
    }
    fn rows(&self) -> usize {
        self.as_slice().rows()
    }
    fn load_col_range(&self, h: usize, start: usize, out: &mut [K]) {
        self.as_slice().load_col_range(h, start, out)
    }
}

#[cfg(feature = "prover")]
fn phi_table_with<T: ShoutTable + ?Sized>(
    alpha0: K,
    alphas: Option<&[K]>,
    gammas: &[K],
    table: &T,
    cols: &[usize],
    a: usize,
) -> Vec<K> {
    let nk = 1usize << a;
    assert_eq!(table.rows(), nk, "shout table row count mismatch");
    for &h in cols {
        assert!(h < table.ncols(), "shout table column out of range");
    }
    let base = |k: usize| {
        let mut v = alpha0;
        if let Some(alphas) = alphas {
            for (t, &al) in alphas.iter().enumerate().take(a) {
                if (k >> t) & 1 == 1 {
                    v += al;
                }
            }
        }
        v
    };
    // Stream in bounded chunks so a paged column is read sequentially with a
    // small working buffer; per-element arithmetic order is identical to the
    // dense form (base, then `gammas` columns in order).
    const CHUNK: usize = 1 << 14;
    let mut out = vec![K::ZERO; nk];
    let mut buf = vec![K::ZERO; CHUNK.min(nk)];
    let mut start = 0usize;
    while start < nk {
        let n = (nk - start).min(CHUNK);
        for j in 0..n {
            out[start + j] = base(start + j);
        }
        for (&g, &h) in gammas.iter().zip(cols) {
            table.load_col_range(h, start, &mut buf[..n]);
            for j in 0..n {
                out[start + j] += g * buf[j];
            }
        }
        start += n;
    }
    out
}

/// [`shout_prove`] over any [`ShoutTable`] (dense columns or the shared paged
/// store). Same transcript and proof bytes as the dense form.
#[cfg(feature = "prover")]
pub fn shout_prove_with<T: ShoutTable + ?Sized>(
    params: &ShoutParams,
    table: &T,
    comps: &AddrComps,
    groups: &[ShoutClaims],
    transcript: &mut Transcript,
    label: &[u8],
) -> (ShoutProof, Vec<EvalClaim>) {
    let (a, d, n) = (params.a, params.d, params.n);
    absorb(transcript, label, groups);
    let (cos, beta) = coeffs(transcript, label, a, groups);
    let ra_rs: Vec<Vec<K>> = groups
        .iter()
        .map(|g| ra_at(params, comps, &g.r_c))
        .collect();
    let phis: Vec<Vec<K>> = groups
        .iter()
        .zip(&cos)
        .map(|(g, co)| phi_table_with(co.0, co.1.as_deref(), &co.2, table, &g.cols, a))
        .collect();
    let g_count = groups.len();
    let combine = {
        let beta = beta.clone();
        move |v: &[K]| {
            let mut acc = K::ZERO;
            for g in 0..g_count {
                acc += beta[g] * v[g] * v[g_count + g];
            }
            acc
        }
    };
    let mut tables = ra_rs;
    tables.extend(phis);
    // The honest prover sums its actual tables (not the claimed value).
    let claim = combine_sum(&tables, &combine);
    let (sc, r_k, mles) = sumcheck_prove(
        claim,
        tables,
        &combine,
        2,
        transcript,
        &sublabel(label, b"/read"),
    );
    let ra_evals = mles[..groups.len()].to_vec();
    transcript.absorb_ks(&sublabel(label, b"/ra_evals"), &ra_evals);
    let names = comp_names(params);
    let grp = VirtGroup {
        names: names.clone(),
        r_k,
        terms: groups
            .iter()
            .zip(&ra_evals)
            .map(|(g, &v)| VirtTerm {
                cyc: g.r_c.clone(),
                value: v,
            })
            .collect(),
    };
    let (vproof, mut claims) = virt_prove(
        &[grp],
        &[comps],
        a,
        d,
        n,
        transcript,
        &sublabel(label, b"/virt"),
    );
    let (oproof, oclaims) = onehot_prove(
        &[comps],
        &names,
        a / d,
        n,
        transcript,
        &sublabel(label, b"/onehot"),
    );
    claims.extend(oclaims);
    (
        ShoutProof {
            read: sc,
            ra_evals,
            virt: vproof,
            onehot: oproof,
        },
        claims,
    )
}

/// F-48e.4: [`shout_prove_with`] with the `2^a`-row `ra` and `phi` sum-check
/// tables (two per claim group) stored in `store` as bounded [`zks_paged::PagedTable`]s
/// instead of `Vec<Vec<K>>`. One temporary `2^a` vector is alive at a time
/// while each table is materialized and released immediately after writing.
/// Transcript interaction, round messages, evaluations, and proof bytes are
/// identical to [`shout_prove_with`] (`K` addition is XOR, so chunked table
/// sums are exact regardless of chunk reduction order).
///
/// Appended at EOF with fully qualified helper paths to preserve existing
/// line numbers for `verifier.wasm` metadata.
#[cfg(feature = "prover")]
pub fn shout_prove_paged_with<T: ShoutTable + ?Sized>(
    params: &ShoutParams,
    table: &T,
    comps: &AddrComps,
    groups: &[ShoutClaims],
    transcript: &mut Transcript,
    label: &[u8],
    store: &zks_paged::BlockStore,
) -> (ShoutProof, Vec<EvalClaim>) {
    fn checked<T>(r: Result<T, zks_paged::PagedError>, what: &str) -> T {
        r.unwrap_or_else(|e| {
            panic!("out-of-model host failure: zks-paged {what} failed: {e}; no proof and no receipt produced")
        })
    }

    let (a, d, n) = (params.a, params.d, params.n);
    absorb(transcript, label, groups);
    let (cos, beta) = coeffs(transcript, label, a, groups);
    let g_count = groups.len();
    let nk = 1usize << a;

    // Build and page all `ra` tables first, then all `phi` tables, matching
    // `tables = ra_rs` followed by `tables.extend(phis)` in `shout_prove_with`.
    let mut tables: Vec<zks_paged::PagedTable<K>> = Vec::with_capacity(2 * g_count);
    for (g, grp) in groups.iter().enumerate() {
        let t = checked(
            store.table(nk, &format!("shout-ra-{g}")),
            "shout ra table",
        );
        let v = ra_at(params, comps, &grp.r_c);
        checked(t.store_range(0, &v), "shout ra store_range");
        drop(v);
        tables.push(t);
    }
    for (g, grp) in groups.iter().enumerate() {
        let t = checked(
            store.table(nk, &format!("shout-phi-{g}")),
            "shout phi table",
        );
        let co = &cos[g];
        let v = phi_table_with(co.0, co.1.as_deref(), &co.2, table, &grp.cols, a);
        checked(t.store_range(0, &v), "shout phi store_range");
        drop(v);
        tables.push(t);
    }

    let combine = {
        let beta = beta.clone();
        move |v: &[K]| {
            let mut acc = K::ZERO;
            for g in 0..g_count {
                acc += beta[g] * v[g] * v[g_count + g];
            }
            acc
        }
    };

    // Chunked initial claim sum.
    const CHUNK: usize = 1 << 14;
    let chunk = CHUNK.min(nk).max(2);
    let mut bufs: Vec<Vec<K>> = (0..tables.len()).map(|_| vec![K::ZERO; chunk]).collect();
    let mut vals = vec![K::ZERO; tables.len()];
    let mut claim = K::ZERO;
    let mut start = 0usize;
    while start < nk {
        let len = (nk - start).min(chunk);
        for (i, t) in tables.iter().enumerate() {
            checked(t.load_range(start, &mut bufs[i][..len]), "shout claim load");
        }
        for j in 0..len {
            for i in 0..tables.len() {
                vals[i] = bufs[i][j];
            }
            claim += combine(&vals);
        }
        start += len;
    }

    // Degree-2 sum-check over `a` low-first variables, identical to
    // `sumcheck_prove(claim, tables, &combine, 2, transcript, label/read)`.
    let read_label = sublabel(label, b"/read");
    zks_sumcheck::sumcheck_init(transcript, &read_label, claim, a, 2);
    let msg_label = sublabel(&read_label, b"/msg");
    let chal_label = sublabel(&read_label, b"/chal");
    let mut msgs = Vec::with_capacity(a);
    let mut rs = Vec::with_capacity(a);
    let mut cur = claim;
    let pair_chunk = (chunk / 2).max(1);
    for _ in 0..a {
        let half = nk_cur_half(&tables);
        let mut ev = vec![K::ZERO; 3];
        let mut i0 = 0usize;
        while i0 < half {
            let count = (half - i0).min(pair_chunk);
            for (i, t) in tables.iter().enumerate() {
                checked(
                    t.load_range(2 * i0, &mut bufs[i][..2 * count]),
                    "shout round load",
                );
                bufs[i].truncate(2 * count);
            }
            let part = zks_sumcheck::sumcheck_round_evals(&bufs, &combine, 2);
            for k in 0..3 {
                ev[k] += part[k];
            }
            // Restore full scratch length for next iteration.
            for b in &mut bufs {
                b.resize(chunk, K::ZERO);
            }
            i0 += count;
        }
        assert_eq!(
            ev[0] + ev[1],
            cur,
            "claim inconsistent with tables (g(0)+g(1) != claim)"
        );
        let mut msg = Vec::with_capacity(2);
        msg.push(ev[0]);
        msg.extend_from_slice(&ev[2..]);
        transcript.absorb_ks(&msg_label, &msg);
        let r = transcript.challenge_k(&chal_label);
        msgs.push(msg);
        rs.push(r);
        cur = zks_sumcheck::interpolate_eval(&ev, r);
        for t in &mut tables {
            checked(t.fold_in_place_with(|x, y| x + r * (x + y)), "shout fold");
        }
    }
    debug_assert_eq!(tables[0].len(), 1);
    let mles: Vec<K> = tables
        .iter()
        .map(|t| checked(t.get(0), "shout mle get"))
        .collect();
    let ra_evals = mles[..g_count].to_vec();
    // Release the 2*g store tables before virt/onehot so they do not occupy
    // store cache slots or backing files during the remaining Shout phases.
    drop(tables);

    let sc = SumcheckProof { round_msgs: msgs };
    let r_k = rs;
    transcript.absorb_ks(&sublabel(label, b"/ra_evals"), &ra_evals);
    let names = comp_names(params);
    let grp = VirtGroup {
        names: names.clone(),
        r_k,
        terms: groups
            .iter()
            .zip(&ra_evals)
            .map(|(g, &v)| VirtTerm {
                cyc: g.r_c.clone(),
                value: v,
            })
            .collect(),
    };
    let (vproof, mut claims) = virt_prove(
        &[grp],
        &[comps],
        a,
        d,
        n,
        transcript,
        &sublabel(label, b"/virt"),
    );
    let (oproof, oclaims) = onehot_prove(
        &[comps],
        &names,
        a / d,
        n,
        transcript,
        &sublabel(label, b"/onehot"),
    );
    claims.extend(oclaims);
    (
        ShoutProof {
            read: sc,
            ra_evals,
            virt: vproof,
            onehot: oproof,
        },
        claims,
    )
}

#[cfg(feature = "prover")]
fn nk_cur_half(tables: &[zks_paged::PagedTable<K>]) -> usize {
    tables[0].len() / 2
}

#[cfg(all(test, feature = "prover"))]
mod paged_shout_tests {
    use super::*;

    fn run_case(a: usize, d: usize, n: usize, group_col_sets: &[Vec<usize>], cache_bytes: usize) {
        let nk = 1usize << a;
        let ncols = 5usize;
        let mut table = vec![vec![K::ZERO; nk]; ncols];
        for (h, col) in table.iter_mut().enumerate() {
            for (k, slot) in col.iter_mut().enumerate() {
                *slot = K::from_u128(
                    ((k * (h + 3) * 2654435761usize) ^ (k >> 3)) as u128,
                );
            }
        }
        let params = ShoutParams {
            name: "test/shout".to_string(),
            a,
            d,
            n,
        };
        let cycles = 1usize << n;
        let addrs: Vec<u32> = (0..cycles)
            .map(|j| ((j * 37) % nk) as u32)
            .collect();
        let comps = if a.is_multiple_of(d) {
            AddrComps::from_addrs(addrs, a, d)
        } else {
            // ShoutParams allows a non-divisible d (e.g. a=10,d=4); build the
            // equivalent one-hot bit-table components with ac = a / d.
            let ac = a / d;
            let nu = 1usize << ac;
            let tables: Vec<Vec<bool>> = (0..d)
                .map(|i| {
                    let mut t = vec![false; cycles << ac];
                    for (j, &ad) in addrs.iter().enumerate() {
                        let ch = ((ad as usize) >> (i * ac)) & (nu - 1);
                        t[ch + (j << ac)] = true;
                    }
                    t
                })
                .collect();
            AddrComps::Bits { tables, ac }
        };
        let groups: Vec<ShoutClaims> = group_col_sets
            .iter()
            .enumerate()
            .map(|(g, cols)| {
                let r: Vec<K> = (0..n)
                    .map(|i| K::t(((g * 17 + i + 1) % 31 + 2) as u128))
                    .collect();
                shout_honest_claims(&params, &table, &comps, &r, Some(cols), true)
            })
            .collect();
        assert_eq!(groups.len(), group_col_sets.len());

        let mut tr_dense = Transcript::new(b"paged-shout-test", zks_transcript::Hasher::Sha256);
        let mut tr_paged = Transcript::new(b"paged-shout-test", zks_transcript::Hasher::Sha256);
        let (p_dense, c_dense) =
            shout_prove_with(&params, &table, &comps, &groups, &mut tr_dense, b"shout/test");

        let dir = std::env::temp_dir().join(format!(
            "zks-shout-paged-test-{}-{a}-{d}-{n}-{cache_bytes}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let store = zks_paged::BlockStore::new(zks_paged::Config {
            cache_bytes,
            block_bytes: 4096,
            prefetch: 0,
            policy: zks_paged::Policy::Clock,
            scratch_dir: dir.clone(),
            tag: "shout-test".to_string(),
        })
        .unwrap();
        let (p_paged, c_paged) = shout_prove_paged_with(
            &params,
            &table,
            &comps,
            &groups,
            &mut tr_paged,
            b"shout/test",
            &store,
        );
        assert_eq!(p_dense, p_paged);
        assert_eq!(c_dense, c_paged);
        assert_eq!(
            store.active_tables(),
            0,
            "paged Shout tables must be released"
        );
        if cache_bytes == 8192 {
            assert!(
                store.stats().evictions > 0,
                "2-block cache case must actually evict/reload mid-fold"
            );
        }
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn paged_shout_matches_dense_proof_and_claims_byte_for_byte() {
        // Existing 1 MiB cache case (2 groups, one partial column subset).
        run_case(8, 2, 4, &[vec![0, 1, 2, 3, 4], vec![0, 2, 4]], 1 << 20);
        // Shape matrix: 1 group at a=10,d=4,n=8 forced through a 2-block
        // 4096-byte CLOCK cache so paged tables exceed cache and evict/reload
        // mid-fold; plus 3 groups at a=10,d=2,n=8.
        run_case(10, 4, 8, &[vec![0, 1, 2, 3, 4]], 8192);
        run_case(10, 2, 8, &[vec![0, 1, 2, 3, 4], vec![0, 2, 4], vec![1, 3]], 1 << 20);
    }
}
