//! F-58 slice 2 — relation-specialized Spartan prover (prover-only).
//!
//! Appended as a child module of `spartan` so the verifier-shared source above
//! is untouched (pinned `verifier.wasm` hash). Computes identical R1CS
//! evaluations, transcript messages and proof bytes as `super::prove`.

use super::*;

/// Flat K-valued parity term: `coef * parity(words[wi] & mask)`.
#[derive(Clone, Copy)]
struct FlatTerm {
    wi: u16,
    mask: u64,
    coef: K,
}

/// Relation-specialized compiled row. Produces bit-identical values to
/// `CompiledRow::eval_words` / `eval_bit` while skipping no-op entries,
/// merging duplicate masks/coefficients and using a single flat parity loop.
struct SpecRow {
    const_term: K,
    const_bit: u32,
    /// Per-word merged GF(2) masks (XOR of masks preserves parity).
    gf2_masks: Vec<(u16, u64)>,
    /// Flat parity terms, merged by `(wi, coef)` and sorted by `wi`.
    flat_terms: Vec<FlatTerm>,
    /// Shift/mux/address-select geometric runs `X^shift * bits`.
    unit_runs: Vec<(u16, u32, u64)>,
    /// Scaled geometric runs `base_coef * X^shift * bits`.
    scaled_runs: Vec<(u16, u32, u64, K)>,
    pub_terms: Vec<(usize, K)>,
    is_empty: bool,
}

impl SpecRow {
    fn from_compiled(cr: &CompiledRow) -> Self {
        // Merge consecutive/split `ones_masks` entries for the same word.
        let mut gf2_masks: Vec<(u16, u64)> = Vec::with_capacity(cr.ones_masks.len());
        for &(wi, mask) in &cr.ones_masks {
            if mask == 0 {
                continue;
            }
            if let Some(last) = gf2_masks.last_mut().filter(|(w, _)| *w == wi as u16) {
                last.1 ^= mask;
            } else {
                gf2_masks.push((wi as u16, mask));
            }
        }
        gf2_masks.retain(|(_, m)| *m != 0);

        // Flatten `ones_masks` + `single_coef_masks` + `coef_groups` into one
        // sorted list, then merge equal `(wi, coef)` pairs via mask XOR.
        let mut flat: Vec<FlatTerm> = Vec::new();
        for &(wi, mask) in &gf2_masks {
            flat.push(FlatTerm { wi, mask, coef: K::ONE });
        }
        for &(wi, mask, coef) in &cr.single_coef_masks {
            if mask != 0 && !coef.is_zero() {
                flat.push(FlatTerm { wi, mask, coef });
            }
        }
        for (coef, masks) in &cr.coef_groups {
            if coef.is_zero() {
                continue;
            }
            for &(wi, mask) in masks {
                if mask != 0 {
                    flat.push(FlatTerm { wi: wi as u16, mask, coef: *coef });
                }
            }
        }
        flat.sort_unstable_by_key(|t| (t.wi, t.coef.value()));
        let mut flat_terms: Vec<FlatTerm> = Vec::with_capacity(flat.len());
        for t in flat {
            if let Some(last) = flat_terms
                .last_mut()
                .filter(|p| p.wi == t.wi && p.coef == t.coef)
            {
                last.mask ^= t.mask;
            } else {
                flat_terms.push(t);
            }
        }
        flat_terms.retain(|t| t.mask != 0);

        let mut unit_runs = cr.unit_geom_runs.clone();
        unit_runs.sort_unstable_by_key(|&(wi, shift, _)| (wi, shift));
        let mut unit_merged: Vec<(u16, u32, u64)> = Vec::with_capacity(unit_runs.len());
        for (wi, shift, mask) in unit_runs {
            if let Some(last) = unit_merged
                .last_mut()
                .filter(|(w, s, _)| *w == wi as u16 && *s == shift)
            {
                last.2 ^= mask;
            } else {
                unit_merged.push((wi as u16, shift, mask));
            }
        }
        unit_merged.retain(|(_, _, m)| *m != 0);

        let scaled_runs: Vec<(u16, u32, u64, K)> = cr
            .scaled_geom_runs
            .iter()
            .copied()
            .filter(|&(_, _, mask, coef)| mask != 0 && !coef.is_zero())
            .map(|(wi, shift, mask, coef)| (wi as u16, shift, mask, coef))
            .collect();
        let pub_terms: Vec<(usize, K)> = cr
            .pub_terms
            .iter()
            .copied()
            .filter(|&(_, coef)| !coef.is_zero())
            .collect();
        let is_empty = cr.const_term.is_zero()
            && flat_terms.is_empty()
            && unit_merged.is_empty()
            && scaled_runs.is_empty()
            && pub_terms.is_empty();
        SpecRow {
            const_term: cr.const_term,
            const_bit: cr.const_bit,
            gf2_masks,
            flat_terms,
            unit_runs: unit_merged,
            scaled_runs,
            pub_terms,
            is_empty,
        }
    }

    #[inline(always)]
    fn eval_words(&self, words: &[u64], x_row: &[K]) -> K {
        if self.is_empty {
            return self.const_term;
        }
        let mut v = self.const_term;
        // Structured shift/mux/address-select runs collapse to one u64 XOR.
        let mut unit_bits = 0u64;
        for &(wi, shift, mask) in &self.unit_runs {
            unit_bits ^= (words[wi as usize] >> shift) & mask;
        }
        if unit_bits != 0 {
            v += K::from_u128(u128::from(unit_bits));
        }
        if !self.scaled_runs.is_empty() {
            let mut acc = U256::ZERO;
            for &(wi, shift, mask, base) in &self.scaled_runs {
                let bits = (words[wi as usize] >> shift) & mask;
                if bits != 0 {
                    acc += K::from_u128(u128::from(bits)).clmul(base);
                }
            }
            v += acc.reduce();
        }
        for t in &self.flat_terms {
            let w = words[t.wi as usize];
            if w != 0 && (w & t.mask).count_ones() & 1 != 0 {
                v += t.coef;
            }
        }
        for &(xi, coef) in &self.pub_terms {
            if let Some(&xv) = x_row.get(xi)
                && !xv.is_zero()
            {
                v += coef * xv;
            }
        }
        v
    }
}

/// Bit-sliced evaluator for one `bin` active row pair's six GF(2) linear forms.
/// Word indices are merged across all six rows in deterministic ascending
/// order; zero words and zero rows are skipped.
struct BinPairSpec {
    words: Vec<(u16, [u64; 6])>,
    const_bits: [u32; 6],
}

impl BinPairSpec {
    fn empty() -> Self {
        BinPairSpec {
            words: Vec::new(),
            const_bits: [0; 6],
        }
    }

    fn new(rows: &[SpecRow; 6]) -> Self {
        let mut const_bits = [0u32; 6];
        let mut map: std::collections::BTreeMap<u16, [u64; 6]> =
            std::collections::BTreeMap::new();
        for (j, r) in rows.iter().enumerate() {
            const_bits[j] = r.const_bit;
            for &(wi, mask) in &r.gf2_masks {
                let e = map.entry(wi).or_insert([0u64; 6]);
                e[j] ^= mask;
            }
        }
        let words: Vec<(u16, [u64; 6])> = map
            .into_iter()
            .filter(|(_, ms)| ms.iter().any(|&m| m != 0))
            .collect();
        BinPairSpec { words, const_bits }
    }

    #[inline(always)]
    fn accum(
        &self,
        words: &[u64],
        equ: K,
        use_c_sums_round0: bool,
        check: bool,
        unsatisfied: &AtomicBool,
        slot: &mut [U256; 3],
    ) {
        let mut par = self.const_bits;
        for &(wi, m) in &self.words {
            let w = words[wi as usize];
            if w == 0 {
                continue;
            }
            par[0] ^= (w & m[0]).count_ones();
            par[1] ^= (w & m[1]).count_ones();
            par[2] ^= (w & m[2]).count_ones();
            par[3] ^= (w & m[3]).count_ones();
            par[4] ^= (w & m[4]).count_ones();
            par[5] ^= (w & m[5]).count_ones();
        }
        for p in &mut par {
            *p &= 1;
        }
        let (a0, a1, b0, b1, c0, c1) = (par[0], par[1], par[2], par[3], par[4], par[5]);
        let p0 = (a0 & b0) ^ c0;
        let p1 = (a1 & b1) ^ c1;
        let p2 = (a0 ^ a1) & (b0 ^ b1);
        let eq_u = U256::from_k(equ);
        if use_c_sums_round0 {
            if (p0 | p1) != 0 {
                unsatisfied.store(true, Ordering::Relaxed);
            }
            if c0 != 0 {
                slot[0] += eq_u;
            }
            if c1 != 0 {
                slot[1] += eq_u;
            }
            if p2 != 0 {
                slot[2] += eq_u;
            }
        } else {
            if p0 != 0 {
                if check {
                    unsatisfied.store(true, Ordering::Relaxed);
                }
                slot[0] += eq_u;
            }
            if p1 != 0 {
                if check {
                    unsatisfied.store(true, Ordering::Relaxed);
                }
                slot[1] += eq_u;
            }
            if p2 != 0 {
                slot[2] += eq_u;
            }
        }
    }
}

/// Flat-position LUT for `Gf2RoundLut`, precomputing per-active-pair word
/// offsets once per round so the per-instance loop has no closure/indirection,
/// division or enum dispatch.
enum Gf2LutFast {
    Round1 {
        pair_lut: Box<[[K; 3]; 256]>,
        positions: Vec<(u16, u32)>,
    },
    Round2 {
        lut4: Box<[K; 16]>,
        positions: Vec<(u16, u32)>,
    },
    ByteLut {
        nbytes_per_row: usize,
        tables: Vec<[K; 256]>,
        positions: Vec<(usize, u32, usize, u32)>,
    },
}

impl Gf2LutFast {
    fn new(lut: &Gf2RoundLut, active: &[usize]) -> Self {
        match lut {
            Gf2RoundLut::Round1 { pair_lut } => Gf2LutFast::Round1 {
                pair_lut: pair_lut.clone(),
                positions: active
                    .iter()
                    .map(|&i| ((i / 16) as u16, ((i % 16) * 4) as u32))
                    .collect(),
            },
            Gf2RoundLut::Round2 { lut4 } => Gf2LutFast::Round2 {
                lut4: lut4.clone(),
                positions: active
                    .iter()
                    .map(|&i| ((i / 8) as u16, ((i % 8) * 8) as u32))
                    .collect(),
            },
            Gf2RoundLut::ByteLut {
                nbytes_per_row,
                tables,
            } => {
                let nb = *nbytes_per_row;
                Gf2LutFast::ByteLut {
                    nbytes_per_row: nb,
                    tables: tables.clone(),
                    positions: active
                        .iter()
                        .map(|&i| {
                            let b0 = 2 * i * nb;
                            let b1 = b0 + nb;
                            (
                                b0 / 8,
                                (8 * (b0 % 8)) as u32,
                                b1 / 8,
                                (8 * (b1 % 8)) as u32,
                            )
                        })
                        .collect(),
                }
            }
        }
    }

    #[inline(always)]
    fn eval_row_bytes(words: &[u64; 16], base_w: usize, shift: u32, nb: usize, tables: &[[K; 256]]) -> K {
        if nb == 1 {
            let b = ((words[base_w] >> shift) & 0xff) as usize;
            return tables[0][b];
        }
        if nb == 2 {
            let w = words[base_w] >> shift;
            if (w & 0xffff) == 0 {
                return K::ZERO;
            }
            return tables[0][(w & 0xff) as usize] + tables[1][((w >> 8) & 0xff) as usize];
        }
        if nb == 4 {
            let w = words[base_w] >> shift;
            if (w & 0xffff_ffff) == 0 {
                return K::ZERO;
            }
            return tables[0][(w & 0xff) as usize]
                + tables[1][((w >> 8) & 0xff) as usize]
                + tables[2][((w >> 16) & 0xff) as usize]
                + tables[3][((w >> 24) & 0xff) as usize];
        }
        let nwords = nb / 8;
        let mut acc = K::ZERO;
        for wi in 0..nwords {
            let w = words[base_w + wi];
            if w == 0 {
                continue;
            }
            let tb = &tables[8 * wi..8 * wi + 8];
            acc += tb[0][(w & 0xff) as usize]
                + tb[1][((w >> 8) & 0xff) as usize]
                + tb[2][((w >> 16) & 0xff) as usize]
                + tb[3][((w >> 24) & 0xff) as usize]
                + tb[4][((w >> 32) & 0xff) as usize]
                + tb[5][((w >> 40) & 0xff) as usize]
                + tb[6][((w >> 48) & 0xff) as usize]
                + tb[7][((w >> 56) & 0xff) as usize];
        }
        acc
    }

    #[inline(always)]
    fn accum_instance(
        &self,
        au: &[u64; 16],
        bu: &[u64; 16],
        equ: K,
        rel_acc: &mut [[U256; 3]],
    ) {
        match self {
            Gf2LutFast::Round1 { pair_lut, positions } => {
                for (k_idx, &(wi, shift)) in positions.iter().enumerate() {
                    let na = ((au[wi as usize] >> shift) & 0xf) as usize;
                    let nb = ((bu[wi as usize] >> shift) & 0xf) as usize;
                    if na == 0 || nb == 0 {
                        continue;
                    }
                    let [p0, p1, p2] = pair_lut[(na << 4) | nb];
                    let slot = &mut rel_acc[k_idx];
                    if !p0.is_zero() {
                        slot[0] += equ.clmul(p0);
                    }
                    if !p1.is_zero() {
                        slot[1] += equ.clmul(p1);
                    }
                    if !p2.is_zero() {
                        slot[2] += equ.clmul(p2);
                    }
                }
            }
            Gf2LutFast::Round2 { lut4, positions } => {
                for (k_idx, &(wi, shift)) in positions.iter().enumerate() {
                    let ba = ((au[wi as usize] >> shift) & 0xff) as usize;
                    let bb = ((bu[wi as usize] >> shift) & 0xff) as usize;
                    if ba == 0 || bb == 0 {
                        continue;
                    }
                    let (a0, a1) = (lut4[ba & 0xf], lut4[ba >> 4]);
                    let (b0, b1) = (lut4[bb & 0xf], lut4[bb >> 4]);
                    let slot = &mut rel_acc[k_idx];
                    if !a0.is_zero() && !b0.is_zero() {
                        slot[0] += equ.clmul(a0 * b0);
                    }
                    if !a1.is_zero() && !b1.is_zero() {
                        slot[1] += equ.clmul(a1 * b1);
                    }
                    let da = a0 + a1;
                    let db = b0 + b1;
                    if !da.is_zero() && !db.is_zero() {
                        slot[2] += equ.clmul(da * db);
                    }
                }
            }
            Gf2LutFast::ByteLut {
                nbytes_per_row,
                tables,
                positions,
            } => {
                let nb = *nbytes_per_row;
                for (k_idx, &(w0, s0, w1, s1)) in positions.iter().enumerate() {
                    let a0 = Self::eval_row_bytes(au, w0, s0, nb, tables);
                    let a1 = Self::eval_row_bytes(au, w1, s1, nb, tables);
                    let b0 = Self::eval_row_bytes(bu, w0, s0, nb, tables);
                    let b1 = Self::eval_row_bytes(bu, w1, s1, nb, tables);
                    let slot = &mut rel_acc[k_idx];
                    if !a0.is_zero() && !b0.is_zero() {
                        slot[0] += equ.clmul(a0 * b0);
                    }
                    if !a1.is_zero() && !b1.is_zero() {
                        slot[1] += equ.clmul(a1 * b1);
                    }
                    let da = a0 + a1;
                    let db = b0 + b1;
                    if !da.is_zero() && !db.is_zero() {
                        slot[2] += equ.clmul(da * db);
                    }
                }
            }
        }
    }
}

#[inline]
fn eval_sparse_row_spec<R: BitRow>(
    entries: &[(usize, K)],
    compiled: &SpecRow,
    w_row: &R,
    x_row: &[K],
    half: usize,
) -> K {
    if let Some(words) = w_row.packed_words() {
        return compiled.eval_words(words, x_row);
    }
    let mut v = K::ZERO;
    for &(col, coef) in entries {
        if col < half {
            if w_row.bit(col) {
                v += coef;
            }
        } else {
            let zv = z_at(w_row, x_row, half, col);
            if !zv.is_zero() {
                v += coef * zv;
            }
        }
    }
    v
}

#[allow(clippy::too_many_arguments)]
pub fn prove<R: BitRow>(
    rels: &[R1CS],
    w: &[R],
    x: &[Vec<K>],
    transcript: &mut Transcript,
    p: &[u8],
    names: Option<&[Vec<u8>]>,
    segments: Option<&[Segment]>,
    cross: Option<&CrossStep>,
    unchecked: bool,
) -> (SpartanProof, Vec<Claim>) {
    let t = rels.len();
    let names = resolve_names(names, t);
    let (rho, nu) = {
        let first = rels.first().expect("no relations");
        (first.rho, first.nu)
    };
    assert!(
        rels.iter().all(|r| (r.rho, r.nu) == (rho, nu)),
        "relations must share (rho, nu)"
    );
    let q = w.len();
    assert!(
        q.is_power_of_two(),
        "number of instances must be a power of two"
    );
    let s = q.trailing_zeros() as usize;
    assert!(
        x.is_empty() || x.len() == q,
        "W and X must have one row per instance"
    );
    check_witness_bits(w, nu);
    // With row rounds, the satisfiability check rides along the first
    // row round (which computes every instance's `Az`, `Bz`, `Cz` rows
    // anyway); without them it runs here.
    if !unchecked && rho == 0 {
        assert!(
            simd_satisfied(rels, w, x),
            "witness does not satisfy the SIMD R1CS"
        );
    }
    let nx = if x.is_empty() {
        0
    } else {
        let nx = x[0].len();
        assert!(
            x.iter().all(|xi| xi.len() == nx),
            "public inputs must have equal length"
        );
        nx
    };
    if let Some(segs) = segments {
        check_layout(segs, nu);
    }

    let tau = setup(transcript, p, t, rho, nu, s, nx, x, &names);

    // Sparse row phase: stream instances against folded sparse
    // matrices (see the note above `OuterRel`). No table of
    // `q * 2^rho` field elements is materialised.
    let half = 1usize << (nu - 1);
    let mut orels: Vec<OuterRel> = rels
        .iter()
        .enumerate()
        .map(|(ti, rel)| OuterRel {
            mats: [
                sparse_rows(&rel.a),
                sparse_rows(&rel.b),
                sparse_rows(&rel.c),
            ],
            eq_row: eq_table(&tau[ti][..rho]),
            eq_inst: eq_table(&tau[ti][rho..]),
        })
        .collect();
    let mut msgs: Vec<Vec<Vec<K>>> = vec![Vec::new(); t];
    let mut r_row: Vec<Vec<K>> = vec![Vec::new(); t];
    let mut r_inst: Vec<K> = Vec::new();
    let unsatisfied = AtomicBool::new(false);

    // Pre-evaluate purely GF(2) relations (`is_gf2_only`, e.g. `bin` / R1CS 1)
    // into compact bit-packed words (`a_bits[u]`, `b_bits[u]`) and pre-fold linear
    // `C` sums (`c_sums[ti]`) across instances when `!unchecked && nx == 0`.
    let has_packed_w = !w.is_empty() && w[0].packed_words().is_some();
    let use_c_sums = !unchecked && nx == 0 && rho >= 1;
    let mut c_sums: Vec<Vec<K>> = if use_c_sums {
        (0..t).map(|_| vec![K::ZERO; 1usize << rho]).collect()
    } else {
        Vec::new()
    };
    let mut gf2_round0_p2: Vec<Option<Vec<K>>> = (0..t).map(|_| None).collect();
    let mut gf2_caches: Vec<Option<Gf2RelCache>> = (0..t).map(|_| None).collect();

    if use_c_sums && has_packed_w && (3..=10).contains(&rho) {
        let is_gf2_mat = |rows: &SparseRows| {
            rows.iter()
                .all(|r| r.iter().all(|&(col, coef)| col <= half && coef.is_one()))
        };
        for (ti, orel) in orels.iter().enumerate() {
            if is_gf2_mat(&orel.mats[0]) && is_gf2_mat(&orel.mats[1]) && is_gf2_mat(&orel.mats[2]) {
                let max_active = (0..(1usize << rho))
                    .rev()
                    .find(|&r| {
                        !orel.mats[0][r].is_empty()
                            || !orel.mats[1][r].is_empty()
                            || !orel.mats[2][r].is_empty()
                    })
                    .unwrap_or(0);
                let n_w = (max_active + 1).div_ceil(64).max(1);
                let flat_a = FlatGf2Mat::from_rows(&orel.mats[0], half, n_w);
                let flat_b = FlatGf2Mat::from_rows(&orel.mats[1], half, n_w);
                let flat_c = FlatGf2Mat::from_rows(&orel.mats[2], half, n_w);
                let mut a_bits = vec![[0u64; 16]; q];
                let mut b_bits = vec![[0u64; 16]; q];
                let n_rows = 1usize << rho;
                let half_rows = 1usize << (rho - 1);
                let chunk = q.div_ceil(rayon::current_num_threads().max(1)).max(1);
                let (c_raw, p2_raw) = a_bits
                    .par_chunks_mut(chunk)
                    .zip(b_bits.par_chunks_mut(chunk))
                    .zip(w.par_chunks(chunk).zip(orel.eq_inst.par_chunks(chunk)))
                    .map(|((ab_c, bb_c), (w_c, eq_c))| {
                        let mut c_acc = vec![0u128; n_rows];
                        let mut p2_acc = vec![0u128; half_rows];
                        for ((au, bu), (wu, &equ)) in ab_c
                            .iter_mut()
                            .zip(bb_c.iter_mut())
                            .zip(w_c.iter().zip(eq_c))
                        {
                            let words = wu.packed_words().expect("packed_words");
                            let equ_val = equ.value();
                            for w_idx in 0..n_w {
                                let aw = flat_a.eval_word(words, w_idx);
                                let bw = flat_b.eval_word(words, w_idx);
                                let cw = flat_c.eval_word(words, w_idx);
                                au[w_idx] = aw;
                                bu[w_idx] = bw;
                                if (aw & bw) != cw {
                                    unsatisfied.store(true, Ordering::Relaxed);
                                }
                                let mut cm = cw;
                                while cm != 0 {
                                    let b = cm.trailing_zeros() as usize;
                                    cm &= cm - 1;
                                    c_acc[64 * w_idx + b] ^= equ_val;
                                }
                                let mut pm =
                                    (aw ^ (aw >> 1)) & (bw ^ (bw >> 1)) & 0x5555_5555_5555_5555;
                                while pm != 0 {
                                    let b = (pm.trailing_zeros() as usize) >> 1;
                                    pm &= pm - 1;
                                    p2_acc[32 * w_idx + b] ^= equ_val;
                                }
                            }
                        }
                        (c_acc, p2_acc)
                    })
                    .reduce(
                        || (vec![0u128; n_rows], vec![0u128; half_rows]),
                        |(mut ca, mut pa), (cb, pb)| {
                            for (x, y) in ca.iter_mut().zip(&cb) {
                                *x ^= *y;
                            }
                            for (x, y) in pa.iter_mut().zip(&pb) {
                                *x ^= *y;
                            }
                            (ca, pa)
                        },
                    );
                for (r_idx, slot) in c_sums[ti].iter_mut().enumerate() {
                    *slot = K::from_u128(c_raw[r_idx]);
                }
                gf2_round0_p2[ti] = Some((0..half_rows).map(|i| K::from_u128(p2_raw[i])).collect());
                gf2_caches[ti] = Some(Gf2RelCache {
                    n_w,
                    a_bits,
                    b_bits,
                });
            }
        }
    }

    for round in 0..rho {
        // Identify active row pairs `i` where at least one of the three
        // matrices has a non-empty row at `2i` or `2i+1` and compile
        // only those active pairs in parallel.
        let check = round == 0 && !unchecked;
        let skip_c = use_c_sums && round > 0;
        type CompiledRelPairs = (Vec<usize>, Vec<([SpecRow; 6], bool, BinPairSpec)>);
        let compiled: Vec<CompiledRelPairs> = orels
            .iter()
            .enumerate()
            .map(|(ti, orel)| {
                let half_rows = orel.eq_row.len() / 2;
                let is_active = |&i: &usize| {
                    !orel.mats[0][2 * i].is_empty()
                        || !orel.mats[0][2 * i + 1].is_empty()
                        || !orel.mats[1][2 * i].is_empty()
                        || !orel.mats[1][2 * i + 1].is_empty()
                        || !orel.mats[2][2 * i].is_empty()
                        || !orel.mats[2][2 * i + 1].is_empty()
                };
                let active: Vec<usize> = if half_rows >= PAR_THRESHOLD {
                    (0..half_rows).into_par_iter().filter(is_active).collect()
                } else {
                    (0..half_rows).filter(is_active).collect()
                };
                if gf2_caches[ti].is_some() {
                    return (active, Vec::new());
                }
                let compile_pair = |&i: &usize| -> ([SpecRow; 6], bool, BinPairSpec) {
                    let (r0, r1) = (2 * i, 2 * i + 1);
                    let raw = [
                        CompiledRow::from_entries(&orel.mats[0][r0], half),
                        CompiledRow::from_entries(&orel.mats[0][r1], half),
                        CompiledRow::from_entries(&orel.mats[1][r0], half),
                        CompiledRow::from_entries(&orel.mats[1][r1], half),
                        if skip_c {
                            CompiledRow::empty()
                        } else {
                            CompiledRow::from_entries(&orel.mats[2][r0], half)
                        },
                        if skip_c {
                            CompiledRow::empty()
                        } else {
                            CompiledRow::from_entries(&orel.mats[2][r1], half)
                        },
                    ];
                    let gf2 = !skip_c && raw.iter().all(|c| c.is_gf2_only);
                    let arr = [
                        SpecRow::from_compiled(&raw[0]),
                        SpecRow::from_compiled(&raw[1]),
                        SpecRow::from_compiled(&raw[2]),
                        SpecRow::from_compiled(&raw[3]),
                        SpecRow::from_compiled(&raw[4]),
                        SpecRow::from_compiled(&raw[5]),
                    ];
                    let bin = if gf2 { BinPairSpec::new(&arr) } else { BinPairSpec::empty() };
                    (arr, gf2, bin)
                };
                let cmats: Vec<([SpecRow; 6], bool, BinPairSpec)> = if active.len() >= PAR_THRESHOLD {
                    active.par_iter().map(compile_pair).collect()
                } else {
                    active.iter().map(compile_pair).collect()
                };
                (active, cmats)
            })
            .collect();

        // Precompute round-specific LUTs for any `gf2_caches[ti]`.
        let gf2_luts: Vec<Option<Gf2LutFast>> = (0..t)
            .map(|ti| {
                if gf2_caches[ti].is_some() && round >= 1 {
                    Some(Gf2LutFast::new(
                        &Gf2RoundLut::new(round, &r_row[ti]),
                        &compiled[ti].0,
                    ))
                } else {
                    None
                }
            })
            .collect();

        // Stream each instance `u` across the active row pairs so `w[u]`
        // stays hot in L1/L2 cache; accumulate in unreduced `U256` and
        // multiply by `eq_row` once after the instance reduction.
        let init_sums = || -> Vec<Vec<[U256; 3]>> {
            compiled
                .iter()
                .map(|(active, _)| vec![[U256::ZERO; 3]; active.len()])
                .collect()
        };
        let chunk = q.div_ceil(rayon::current_num_threads().max(1)).max(1);
        let pair_sums: Vec<Vec<[U256; 3]>> = (0..q)
            .into_par_iter()
            .chunks(chunk)
            .fold(init_sums, |mut acc, us| {
                // Reuse one accumulator per fold split/task across its chunks.
                for u in us {
                    let wu = &w[u];
                    let words_opt = wu.packed_words();
                    let xu: &[K] = if nx == 0 { &[] } else { &x[u] };
                    for (ti, (orel, (active, cmats))) in orels.iter().zip(&compiled).enumerate() {
                        let equ = orel.eq_inst[u];
                        let rel_acc = &mut acc[ti];
                        if let Some(cache) = &gf2_caches[ti] {
                            if round == 0 {
                                // Already computed during Gf2RelCache initialization.
                                continue;
                            }
                            if let Some(lut) = &gf2_luts[ti] {
                                lut.accum_instance(
                                    &cache.a_bits[u],
                                    &cache.b_bits[u],
                                    equ,
                                    rel_acc,
                                );
                            }
                            continue;
                        }
                        if let Some(words) = words_opt {
                            for (k_idx, (cm, is_gf2, bin)) in cmats.iter().enumerate() {
                                if *is_gf2 {
                                    bin.accum(words, equ, use_c_sums && round == 0, check, &unsatisfied, &mut rel_acc[k_idx]);
                                } else if skip_c {
                                    let sm = cm;
                                    let a0 = sm[0].eval_words(words, xu);
                                    let a1 = sm[1].eval_words(words, xu);
                                    let b0 = sm[2].eval_words(words, xu);
                                    let b1 = sm[3].eval_words(words, xu);
                                    let slot = &mut rel_acc[k_idx];
                                    if !a0.is_zero() && !b0.is_zero() {
                                        let ab0 = a0 * b0;
                                        slot[0] += if ab0.is_one() {
                                            U256::from_k(equ)
                                        } else {
                                            equ.clmul(ab0)
                                        };
                                    }
                                    if !a1.is_zero() && !b1.is_zero() {
                                        let ab1 = a1 * b1;
                                        slot[1] += if ab1.is_one() {
                                            U256::from_k(equ)
                                        } else {
                                            equ.clmul(ab1)
                                        };
                                    }
                                    let da = a0 + a1;
                                    let db = b0 + b1;
                                    if !da.is_zero() && !db.is_zero() {
                                        let p2 = da * db;
                                        slot[2] += if p2.is_one() {
                                            U256::from_k(equ)
                                        } else {
                                            equ.clmul(p2)
                                        };
                                    }
                                } else {
                                    let sm = cm;
                                    let a0 = sm[0].eval_words(words, xu);
                                    let a1 = sm[1].eval_words(words, xu);
                                    let b0 = sm[2].eval_words(words, xu);
                                    let b1 = sm[3].eval_words(words, xu);
                                    let c0 = sm[4].eval_words(words, xu);
                                    let c1 = sm[5].eval_words(words, xu);
                                    let p0 = (a0.clmul(b0) + U256::from_k(c0)).reduce();
                                    let p1 = (a1.clmul(b1) + U256::from_k(c1)).reduce();
                                    if check && (!p0.is_zero() || !p1.is_zero()) {
                                        unsatisfied.store(true, Ordering::Relaxed);
                                    }
                                    let p2 = (a0 + a1) * (b0 + b1);
                                    let slot = &mut rel_acc[k_idx];
                                    if use_c_sums && round == 0 {
                                        if !c0.is_zero() {
                                            slot[0] += if c0.is_one() {
                                                U256::from_k(equ)
                                            } else {
                                                equ.clmul(c0)
                                            };
                                        }
                                        if !c1.is_zero() {
                                            slot[1] += if c1.is_one() {
                                                U256::from_k(equ)
                                            } else {
                                                equ.clmul(c1)
                                            };
                                        }
                                    } else {
                                        if !p0.is_zero() {
                                            slot[0] += if p0.is_one() {
                                                U256::from_k(equ)
                                            } else {
                                                equ.clmul(p0)
                                            };
                                        }
                                        if !p1.is_zero() {
                                            slot[1] += if p1.is_one() {
                                                U256::from_k(equ)
                                            } else {
                                                equ.clmul(p1)
                                            };
                                        }
                                    }
                                    if !p2.is_zero() {
                                        slot[2] += if p2.is_one() {
                                            U256::from_k(equ)
                                        } else {
                                            equ.clmul(p2)
                                        };
                                    }
                                }
                            }
                        } else {
                            for (k_idx, (&i, (cm, _, _))) in active.iter().zip(cmats).enumerate() {
                                let (r0, r1) = (2 * i, 2 * i + 1);
                                let sm = cm;
                                let a0 = eval_sparse_row_spec(&orel.mats[0][r0], &sm[0], wu, xu, half);
                                let a1 = eval_sparse_row_spec(&orel.mats[0][r1], &sm[1], wu, xu, half);
                                let b0 = eval_sparse_row_spec(&orel.mats[1][r0], &sm[2], wu, xu, half);
                                let b1 = eval_sparse_row_spec(&orel.mats[1][r1], &sm[3], wu, xu, half);
                                let slot = &mut rel_acc[k_idx];
                                if skip_c {
                                    let ab0 = a0 * b0;
                                    let ab1 = a1 * b1;
                                    let p2 = (a0 + a1) * (b0 + b1);
                                    if !ab0.is_zero() {
                                        slot[0] += equ.clmul(ab0);
                                    }
                                    if !ab1.is_zero() {
                                        slot[1] += equ.clmul(ab1);
                                    }
                                    if !p2.is_zero() {
                                        slot[2] += equ.clmul(p2);
                                    }
                                } else {
                                    let c0 =
                                        eval_sparse_row_spec(&orel.mats[2][r0], &sm[4], wu, xu, half);
                                    let c1 =
                                        eval_sparse_row_spec(&orel.mats[2][r1], &sm[5], wu, xu, half);
                                    let p0 = (a0.clmul(b0) + U256::from_k(c0)).reduce();
                                    let p1 = (a1.clmul(b1) + U256::from_k(c1)).reduce();
                                    if check && (!p0.is_zero() || !p1.is_zero()) {
                                        unsatisfied.store(true, Ordering::Relaxed);
                                    }
                                    let p2 = (a0 + a1) * (b0 + b1);
                                    if use_c_sums && round == 0 {
                                        if !c0.is_zero() {
                                            slot[0] += equ.clmul(c0);
                                        }
                                        if !c1.is_zero() {
                                            slot[1] += equ.clmul(c1);
                                        }
                                    } else {
                                        if !p0.is_zero() {
                                            slot[0] += equ.clmul(p0);
                                        }
                                        if !p1.is_zero() {
                                            slot[1] += equ.clmul(p1);
                                        }
                                    }
                                    if !p2.is_zero() {
                                        slot[2] += equ.clmul(p2);
                                    }
                                }
                            }
                        }
                    }
                }
                acc
            })
            .reduce(init_sums, |mut a, b| {
                for (ra, rb) in a.iter_mut().zip(&b) {
                    for (sa, sb) in ra.iter_mut().zip(rb) {
                        sa[0] += sb[0];
                        sa[1] += sb[1];
                        sa[2] += sb[2];
                    }
                }
                a
            });

        let mut evs = vec![[K::ZERO; 4]; t];
        for (ti, (orel, (active, _))) in orels.iter().zip(&compiled).enumerate() {
            if round == 0
                && let Some(p2_vec) = &gf2_round0_p2[ti]
            {
                for &i in active {
                    let s2 = p2_vec[i];
                    let (e0, e1) = (orel.eq_row[2 * i], orel.eq_row[2 * i + 1]);
                    let px = s2.mul_x() + s2.mul_x().mul_x();
                    let de = e0 + e1;
                    let ex = e0 + de.mul_x();
                    let ex1 = ex + de;
                    evs[ti][2] += ex * px;
                    evs[ti][3] += ex1 * px;
                }
                continue;
            }
            for (k_idx, &i) in active.iter().enumerate() {
                let [u0, u1, u2] = pair_sums[ti][k_idx];
                let (s0, s1, s2) = if use_c_sums && round == 0 {
                    c_sums[ti][2 * i] = u0.reduce();
                    c_sums[ti][2 * i + 1] = u1.reduce();
                    (K::ZERO, K::ZERO, u2.reduce())
                } else if skip_c {
                    (
                        u0.reduce() + c_sums[ti][2 * i],
                        u1.reduce() + c_sums[ti][2 * i + 1],
                        u2.reduce(),
                    )
                } else {
                    (u0.reduce(), u1.reduce(), u2.reduce())
                };
                let (e0, e1) = (orel.eq_row[2 * i], orel.eq_row[2 * i + 1]);
                let s_mid = s0 + s1 + s2;
                let px = s0 + s_mid.mul_x() + s2.mul_x().mul_x();
                let px1 = px + s0 + s1;
                let de = e0 + e1;
                let ex = e0 + de.mul_x();
                let ex1 = ex + de;
                evs[ti][0] += e0 * s0;
                evs[ti][1] += e1 * s1;
                evs[ti][2] += ex * px;
                evs[ti][3] += ex1 * px1;
            }
        }

        if check {
            assert!(
                !unsatisfied.load(Ordering::Relaxed),
                "witness does not satisfy the SIMD R1CS"
            );
            for ev in &evs {
                assert!(ev[0] + ev[1] == K::ZERO, "outer claim is non-zero");
            }
        }
        for ti in 0..t {
            let msg = vec![evs[ti][0], evs[ti][2], evs[ti][3]];
            transcript.absorb_ks(&lbl(p, &[b"outer", &names[ti], b"msg"]), &msg);
            let r = transcript.challenge_k(&lbl(p, &[b"outer", &names[ti], b"row"]));
            msgs[ti].push(msg);
            r_row[ti].push(r);
            bind_low_in_place(&mut orels[ti].eq_row, r);
            if use_c_sums {
                bind_low_in_place(&mut c_sums[ti], r);
            }
            let mats = std::mem::take(&mut orels[ti].mats);
            orels[ti].mats = mats.map(|rows| fold_sparse_rows(rows, r));
        }
    }
    drop(c_sums);
    drop(gf2_round0_p2);

    // Instance phase tables: one scalar per instance and matrix.
    let mut tabs: Vec<[Vec<K>; 4]> = Vec::with_capacity(t);
    for (ti, orel) in orels.iter().enumerate() {
        let e0 = orel.eq_row[0];
        let eq0 = if q >= 1 << 14 {
            orel.eq_inst.par_iter().map(|&e| e0 * e).collect()
        } else {
            orel.eq_inst.iter().map(|&e| e0 * e).collect()
        };
        if let Some(cache) = gf2_caches[ti].take() {
            let [col_a, col_b, col_c] = cache.eval_final_cols(&r_row[ti], rho);
            tabs.push([eq0, col_a, col_b, col_c]);
            continue;
        }
        let c0 = CompiledRow::from_entries(&orel.mats[0][0], half);
        let c1 = CompiledRow::from_entries(&orel.mats[1][0], half);
        let c2 = CompiledRow::from_entries(&orel.mats[2][0], half);
        let eval_col = |entries: &[(usize, K)], comp: &CompiledRow| -> Vec<K> {
            if q >= 1 << 12 {
                (0..q)
                    .into_par_iter()
                    .map(|u| {
                        let xu: &[K] = if nx == 0 { &[] } else { &x[u] };
                        eval_sparse_row(entries, comp, &w[u], xu, half)
                    })
                    .collect()
            } else {
                (0..q)
                    .map(|u| {
                        let xu: &[K] = if nx == 0 { &[] } else { &x[u] };
                        eval_sparse_row(entries, comp, &w[u], xu, half)
                    })
                    .collect()
            }
        };
        tabs.push([
            eq0,
            eval_col(&orel.mats[0][0], &c0),
            eval_col(&orel.mats[1][0], &c1),
            eval_col(&orel.mats[2][0], &c2),
        ]);
    }
    if rho == 0 && !unchecked {
        for tab in &tabs {
            let total = (0..q).fold(K::ZERO, |acc, i| {
                acc + tab[0][i] * (tab[1][i] * tab[2][i] + tab[3][i])
            });
            assert!(total == K::ZERO, "outer claim is non-zero");
        }
    }
    for _ in 0..s {
        let evs: Vec<[K; 4]> = (0..t)
            .map(|ti| g_evals(&tabs[ti][0], &tabs[ti][1], &tabs[ti][2], &tabs[ti][3]))
            .collect();
        for ti in 0..t {
            let msg = vec![evs[ti][0], evs[ti][2], evs[ti][3]];
            transcript.absorb_ks(&lbl(p, &[b"outer", &names[ti], b"msg"]), &msg);
            msgs[ti].push(msg);
        }
        let r = transcript.challenge_k(&lbl(p, &[b"outer", b"inst"]));
        r_inst.push(r);
        for tab in &mut tabs {
            for t in tab.iter_mut() {
                bind_low_in_place(t, r);
            }
        }
    }
    let finals: Vec<Vec<K>> = (0..t)
        .map(|ti| vec![tabs[ti][1][0], tabs[ti][2][0], tabs[ti][3][0]])
        .collect();
    drop(tabs);
    for ti in 0..t {
        transcript.absorb_ks(&lbl(p, &[b"outer", &names[ti], b"final"]), &finals[ti]);
    }
    let alpha = transcript.challenge_ks(&lbl(p, &[b"alpha"]), 3 * t);

    // Inner sum-check over columns: `orel.mats[m][0]` already holds the
    // sparse entries of `M~(r_row, .)` after folding all `rho` row rounds.
    let mut v_star = K::ZERO;
    let mut mcomb = vec![K::ZERO; 1 << nu];
    for (ti, orel) in orels.iter().enumerate() {
        for m in 0..3 {
            let a = alpha[3 * ti + m];
            v_star += a * finals[ti][m];
            for &(c, v) in &orel.mats[m][0] {
                mcomb[c] += a * v;
            }
        }
    }
    drop(orels);
    let eqi = eq_table(&r_inst);
    let wfold = fold_witness(w, &eqi, half);
    let mut zfold = wfold.clone();
    zfold.extend(fold_public_sparse(x, nu, &eqi));
    let (inner, r_y, _) = sumcheck_prove(
        v_star,
        vec![mcomb, zfold],
        &|v: &[K]| v[0] * v[1],
        2,
        transcript,
        &lbl(p, &[b"inner"]),
    );
    let r_col: Vec<K> = r_y[..nu - 1].to_vec();
    let v_w = mle_eval(&wfold, &r_col);
    transcript.absorb_k(&lbl(p, &[b"vw"]), v_w);

    let mut claims: Vec<Claim> = Vec::new();
    let mut seg_vals: Vec<K> = Vec::new();
    match segments {
        None => {
            let mut point = r_col.clone();
            point.extend_from_slice(&r_inst);
            claims.push(Claim {
                comp_id: -1,
                point,
                value: v_w,
            });
        }
        Some(segs) => {
            let vals = segment_values(&wfold, segs, &r_col);
            for (sg, v) in segs
                .iter()
                .filter(|sg| sg.kind != SegmentKind::Pad)
                .zip(vals)
            {
                let mut point: Vec<K> = r_col[..sg.log_cols].to_vec();
                point.extend_from_slice(&r_inst);
                transcript.absorb_k(&lbl(p, &[b"seg"]), v);
                seg_vals.push(v);
                claims.push(Claim {
                    comp_id: sg.seg_id,
                    point,
                    value: v,
                });
            }
        }
    }
    drop(wfold);
    drop(eqi);
    let mut proof = SpartanProof {
        outer_msgs: msgs,
        outer_finals: finals,
        inner,
        v_w,
        seg_vals,
        xs_proof: None,
        xs_vals: None,
    };

    if let Some(cross) = cross {
        cross_prove(
            &mut proof,
            &mut claims,
            segments,
            cross,
            w,
            s,
            transcript,
            p,
            unchecked,
        );
    }
    (proof, claims)
}
