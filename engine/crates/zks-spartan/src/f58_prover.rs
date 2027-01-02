//! F-58 slices 2–4 — relation-specialized Spartan prover (prover-only).
//!
//! Appended as a child module of `spartan` so the verifier-shared source above
//! is untouched (pinned `verifier.wasm` hash). Computes identical R1CS
//! evaluations, transcript messages and proof bytes as `super::prove`.

use super::*;

/// Scratch form of a flat K-valued parity term `coef * parity(words[wi] & mask)`.
#[derive(Clone, Copy)]
struct FlatTerm {
    wi: u16,
    mask: u64,
    coef: K,
}

/// Compact descriptor for one compiled row in a [`FieldArena`].
///
/// 32 bytes: coefficient ranges point into the arena's flat/run arrays, so the
/// hot loop reads one contiguous descriptor stream instead of chasing per-row
/// `Vec` pointers. `flat_start == u32::MAX` marks an empty row.
#[derive(Clone, Copy)]
struct RowSpec {
    flat_start: u32,
    flat_len: u32,
    unit_start: u32,
    unit_len: u32,
    scaled_start: u32,
    scaled_len: u32,
    pub_start: u32,
    pub_len: u32,
}

impl RowSpec {
    #[inline]
    fn empty() -> Self {
        RowSpec {
            flat_start: u32::MAX,
            flat_len: 0,
            unit_start: 0,
            unit_len: 0,
            scaled_start: 0,
            scaled_len: 0,
            pub_start: 0,
            pub_len: 0,
        }
    }
}

/// Per-relation, per-round arena holding all compiled field rows and pair
/// descriptors. Reused across rounds (clear keeps capacity) so the hot loop
/// reads dense parallel arrays with no per-row allocations.
///
/// Flat terms are stored structure-of-arrays (`flat_wi`/`flat_mask`/
/// `flat_coef`, 26 B/term vs 32 B for an AoS `FlatTerm`) and evaluated
/// branchlessly: F-58 slice 4 measured the flat parity loop at ~73% of
/// single-thread CT fold time.
struct FieldArena {
    /// Active slot (index into `active` / `rel_acc`) for each pair.
    slots: Vec<u32>,
    /// `stride` row descriptors per pair, in pair order.
    rows: Vec<RowSpec>,
    flat_wi: Vec<u16>,
    flat_mask: Vec<u64>,
    flat_coef: Vec<K>,
    units: Vec<(u16, u32, u64)>,
    scaled: Vec<(u16, u32, u64, K)>,
    /// Public terms `(col - half - 1, coef)`; `usize::MAX` encodes a constant
    /// term (the former `RowSpec::const_term`).
    pubs: Vec<(usize, K)>,
}

impl FieldArena {
    fn new() -> Self {
        FieldArena {
            slots: Vec::new(),
            rows: Vec::new(),
            flat_wi: Vec::new(),
            flat_mask: Vec::new(),
            flat_coef: Vec::new(),
            units: Vec::new(),
            scaled: Vec::new(),
            pubs: Vec::new(),
        }
    }

    fn clear(&mut self) {
        self.slots.clear();
        self.rows.clear();
        self.flat_wi.clear();
        self.flat_mask.clear();
        self.flat_coef.clear();
        self.units.clear();
        self.scaled.clear();
        self.pubs.clear();
    }

    #[inline]
    fn const_term_of(&self, row: &RowSpec) -> K {
        if row.pub_len != 0 {
            let s = row.pub_start as usize;
            for &(xi, coef) in &self.pubs[s..s + row.pub_len as usize] {
                if xi == usize::MAX {
                    return coef;
                }
            }
        }
        K::ZERO
    }

    #[inline(always)]
    fn eval_row(&self, row: &RowSpec, words: &[u64], x_row: &[K]) -> K {
        if row.flat_start == u32::MAX {
            return K::ZERO;
        }
        let mut v = K::ZERO;
        if row.unit_len != 0 {
            let start = row.unit_start as usize;
            let mut unit_bits = 0u64;
            for &(wi, shift, mask) in &self.units[start..start + row.unit_len as usize] {
                unit_bits ^= (words[wi as usize] >> shift) & mask;
            }
            v = K::from_u128(u128::from(unit_bits));
        }
        if row.scaled_len != 0 {
            let start = row.scaled_start as usize;
            let mut acc = U256::ZERO;
            for &(wi, shift, mask, base) in &self.scaled[start..start + row.scaled_len as usize] {
                let bits = (words[wi as usize] >> shift) & mask;
                if bits != 0 {
                    acc += K::from_u128(u128::from(bits)).clmul(base);
                }
            }
            v += acc.reduce();
        }
        if row.flat_len != 0 {
            let start = row.flat_start as usize;
            let end = start + row.flat_len as usize;
            let wis = &self.flat_wi[start..end];
            let masks = &self.flat_mask[start..end];
            let coefs = &self.flat_coef[start..end];
            let (lo, hi) = flat_xor4(wis, masks, coefs, words);
            v += K::from_u128(u128::from(lo) | (u128::from(hi) << 64));
        }
        if row.pub_len != 0 {
            let start = row.pub_start as usize;
            for &(xi, coef) in &self.pubs[start..start + row.pub_len as usize] {
                if xi == usize::MAX {
                    v += coef;
                } else if let Some(&xv) = x_row.get(xi)
                    && !xv.is_zero()
                {
                    v += coef * xv;
                }
            }
        }
        v
    }
}

/// Branchless XOR of `coef` over flat terms whose parity bit is set, unrolled
/// 4-way to hide load/popcnt latency. `wis`, `masks` and `coefs` are parallel
/// slices (guaranteed equal length by the arena builder); all `wi` are below
/// `words.len()` (checked once per proof before the fast fold).
#[inline(always)]
fn flat_xor4(wis: &[u16], masks: &[u64], coefs: &[K], words: &[u64]) -> (u64, u64) {
    let n = wis.len();
    let mut lo = 0u64;
    let mut hi = 0u64;
    let mut i = 0usize;
    while i + 4 <= n {
        let wi0 = wis[i] as usize;
        let wi1 = wis[i + 1] as usize;
        let wi2 = wis[i + 2] as usize;
        let wi3 = wis[i + 3] as usize;
        let b0 = ((words[wi0] & masks[i]).count_ones() & 1) as u64;
        let b1 = ((words[wi1] & masks[i + 1]).count_ones() & 1) as u64;
        let b2 = ((words[wi2] & masks[i + 2]).count_ones() & 1) as u64;
        let b3 = ((words[wi3] & masks[i + 3]).count_ones() & 1) as u64;
        let c0 = coefs[i].value();
        let c1 = coefs[i + 1].value();
        let c2 = coefs[i + 2].value();
        let c3 = coefs[i + 3].value();
        let m0 = 0u64.wrapping_sub(b0);
        let m1 = 0u64.wrapping_sub(b1);
        let m2 = 0u64.wrapping_sub(b2);
        let m3 = 0u64.wrapping_sub(b3);
        lo ^= ((c0 as u64) & m0) ^ ((c1 as u64) & m1) ^ ((c2 as u64) & m2) ^ ((c3 as u64) & m3);
        hi ^= (((c0 >> 64) as u64) & m0)
            ^ (((c1 >> 64) as u64) & m1)
            ^ (((c2 >> 64) as u64) & m2)
            ^ (((c3 >> 64) as u64) & m3);
        i += 4;
    }
    while i < n {
        let w = words[wis[i] as usize];
        let bit = ((w & masks[i]).count_ones() & 1) as u64;
        let m = 0u64.wrapping_sub(bit);
        let c = coefs[i].value();
        lo ^= (c as u64) & m;
        hi ^= ((c >> 64) as u64) & m;
        i += 1;
    }
    (lo, hi)
}

/// Compile one sparse row into `arena`, returning its descriptor and whether
/// it is pure GF(2) (all coefficients 0/1, no runs or public terms), matching
/// `CompiledRow::from_entries` + `SpecRow::from_compiled`.
fn compile_row_into(
    entries: &[(usize, K)],
    half: usize,
    arena: &mut FieldArena,
    scratch: &mut Vec<FlatTerm>,
) -> (RowSpec, bool) {
    let flat0 = arena.flat_mask.len();
    let unit0 = arena.units.len();
    let scaled0 = arena.scaled.len();
    let pub0 = arena.pubs.len();
    scratch.clear();
    let mut const_term = K::ZERO;
    let mut gf2_only = true;
    let mut idx = 0usize;
    while idx < entries.len() {
        let (col, coef) = entries[idx];
        if col == half {
            const_term += coef;
            idx += 1;
            continue;
        }
        if col > half {
            arena.pubs.push((col - half - 1, coef));
            gf2_only = false;
            idx += 1;
            continue;
        }
        let wi = col / 64;
        let shift = (col % 64) as u32;
        let mut len = 1usize;
        let mut prev = coef;
        while idx + len < entries.len() {
            let (nc, ncoef) = entries[idx + len];
            if nc != col + len || nc >= half || nc / 64 != wi {
                break;
            }
            let expected = prev.mul_x();
            if ncoef != expected {
                break;
            }
            prev = expected;
            len += 1;
        }
        if len >= 2 {
            let mask = if len == 64 {
                u64::MAX
            } else {
                (1u64 << len) - 1
            };
            if coef.is_one() {
                arena.units.push((wi as u16, shift, mask));
            } else {
                arena.scaled.push((wi as u16, shift, mask, coef));
            }
            gf2_only = false;
            idx += len;
        } else {
            scratch.push(FlatTerm {
                wi: wi as u16,
                mask: 1u64 << shift,
                coef,
            });
            if !coef.is_one() {
                gf2_only = false;
            }
            idx += 1;
        }
    }
    if !(const_term.is_zero() || const_term.is_one()) {
        gf2_only = false;
    }

    scratch.sort_unstable_by_key(|t| (t.wi, t.coef.value()));
    let mut w = 0usize;
    for r in 0..scratch.len() {
        if w > 0
            && scratch[w - 1].wi == scratch[r].wi
            && scratch[w - 1].coef == scratch[r].coef
        {
            scratch[w - 1].mask ^= scratch[r].mask;
        } else {
            if w != r {
                scratch.swap(w, r);
            }
            w += 1;
        }
    }
    scratch.truncate(w);
    scratch.retain(|t| t.mask != 0);
    let flat_len = scratch.len() as u32;
    for t in scratch.iter() {
        arena.flat_wi.push(t.wi);
        arena.flat_mask.push(t.mask);
        arena.flat_coef.push(t.coef);
    }
    if !const_term.is_zero() {
        arena.pubs.push((usize::MAX, const_term));
    }

    let unit_len = (arena.units.len() - unit0) as u32;
    let scaled_len = (arena.scaled.len() - scaled0) as u32;
    let pub_len = (arena.pubs.len() - pub0) as u32;
    let empty = flat_len == 0 && unit_len == 0 && scaled_len == 0 && pub_len == 0;
    if empty {
        return (RowSpec::empty(), gf2_only);
    }
    let row = RowSpec {
        flat_start: flat0 as u32,
        flat_len,
        unit_start: unit0 as u32,
        unit_len,
        scaled_start: scaled0 as u32,
        scaled_len,
        pub_start: pub0 as u32,
        pub_len,
    };
    (row, gf2_only)
}

/// Compact bit-sliced arena for pure GF(2) pair rows (`bin` round 0).
#[derive(Clone, Copy)]
struct BinWord {
    wi: u16,
    masks: [u64; 6],
}

#[derive(Clone, Copy)]
struct BinSpec {
    slot: u32,
    word_start: u32,
    word_len: u32,
    const_bits: [u32; 6],
}

struct BinArena {
    specs: Vec<BinSpec>,
    words: Vec<BinWord>,
}

impl BinArena {
    fn new() -> Self {
        BinArena {
            specs: Vec::new(),
            words: Vec::new(),
        }
    }

    fn clear(&mut self) {
        self.specs.clear();
        self.words.clear();
    }

    fn add_pair(&mut self, slot: u32, arena: &FieldArena, rows: &[RowSpec; 6]) {
        let mut const_bits = [0u32; 6];
        let mut map: std::collections::BTreeMap<u16, [u64; 6]> =
            std::collections::BTreeMap::new();
        for (j, r) in rows.iter().enumerate() {
            if r.flat_start == u32::MAX {
                continue;
            }
            const_bits[j] = u32::from(arena.const_term_of(r).is_one());
            let s = r.flat_start as usize;
            let e = s + r.flat_len as usize;
            for i in s..e {
                let ent = map.entry(arena.flat_wi[i]).or_insert([0u64; 6]);
                ent[j] ^= arena.flat_mask[i];
            }
        }
        let word_start = self.words.len() as u32;
        for (wi, masks) in map {
            if masks.iter().any(|&m| m != 0) {
                self.words.push(BinWord { wi, masks });
            }
        }
        let word_len = self.words.len() as u32 - word_start;
        self.specs.push(BinSpec {
            slot,
            word_start,
            word_len,
            const_bits,
        });
    }

    #[allow(clippy::too_many_arguments)]
    #[inline(always)]
    fn accum_slot(
        &self,
        spec: &BinSpec,
        words: &[u64],
        equ: K,
        use_c_sums_round0: bool,
        check: bool,
        unsatisfied: &AtomicBool,
        slot: &mut [U256; 3],
    ) {
        let mut par = spec.const_bits;
        let start = spec.word_start as usize;
        for bw in &self.words[start..start + spec.word_len as usize] {
            let w = words[bw.wi as usize];
            if w == 0 {
                continue;
            }
            par[0] ^= (w & bw.masks[0]).count_ones();
            par[1] ^= (w & bw.masks[1]).count_ones();
            par[2] ^= (w & bw.masks[2]).count_ones();
            par[3] ^= (w & bw.masks[3]).count_ones();
            par[4] ^= (w & bw.masks[4]).count_ones();
            par[5] ^= (w & bw.masks[5]).count_ones();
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

/// Per-relation compiled structures for one row round (reused across rounds).
struct RoundRel {
    active: Vec<usize>,
    bins: BinArena,
    fields: FieldArena,
    stride: usize,
}

impl RoundRel {
    fn new() -> Self {
        RoundRel {
            active: Vec::new(),
            bins: BinArena::new(),
            fields: FieldArena::new(),
            stride: 0,
        }
    }

    fn clear(&mut self) {
        self.active.clear();
        self.bins.clear();
        self.fields.clear();
        self.stride = 0;
    }
}

/// Compile one active pair into the compact arenas. Pure GF(2) non-`skip_c`
/// pairs go to `bins` and roll back the temporary field-arena rows; all other
/// pairs keep 4 (`skip_c`) or 6 compact row descriptors in `fields`.
#[allow(clippy::too_many_arguments)]
fn compile_pair_into(
    fields: &mut FieldArena,
    bins: &mut BinArena,
    slot: u32,
    i: usize,
    mats: &[SparseRows; 3],
    half: usize,
    skip_c: bool,
    scratch: &mut Vec<FlatTerm>,
) {
    let (r0, r1) = (2 * i, 2 * i + 1);
    let snap_rows = fields.rows.len();
    let snap_flat = fields.flat_mask.len();
    let snap_units = fields.units.len();
    let snap_scaled = fields.scaled.len();
    let snap_pubs = fields.pubs.len();
    let num_rows = if skip_c { 4 } else { 6 };
    let mut rows = [RowSpec::empty(); 6];
    let mut all_gf2 = true;
    for (j, row) in rows.iter_mut().enumerate().take(num_rows) {
        let mi = j >> 1;
        let ri = if j & 1 == 0 { r0 } else { r1 };
        let (rs, gf2) = compile_row_into(&mats[mi][ri], half, fields, scratch);
        *row = rs;
        all_gf2 &= gf2;
    }
    if !skip_c && all_gf2 {
        bins.add_pair(slot, fields, &rows);
        fields.rows.truncate(snap_rows);
        fields.flat_wi.truncate(snap_flat);
        fields.flat_mask.truncate(snap_flat);
        fields.flat_coef.truncate(snap_flat);
        fields.units.truncate(snap_units);
        fields.scaled.truncate(snap_scaled);
        fields.pubs.truncate(snap_pubs);
    } else {
        fields.rows.extend_from_slice(&rows[..num_rows]);
        fields.slots.push(slot);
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

/// F-58 slice 4 — x86-64 fast path for the packed fold: the generic build
/// has no `popcnt`/`pclmulqdq` target features, so `count_ones()` expands to
/// the software bit-twiddling sequence and `K` products go through
/// out-of-line runtime-dispatched helpers on every call. This worker is
/// compiled once with those features enabled (selected per proof by runtime
/// detection in `prove`) and reproduces the same arithmetic bit for bit.
#[cfg(target_arch = "x86_64")]
mod fast_x86 {
    #![allow(unsafe_op_in_unsafe_fn)]
    use super::*;
    use core::arch::x86_64::*;

    #[target_feature(enable = "popcnt,pclmulqdq,sse2")]
    #[inline]
    unsafe fn clmul64(a: u64, b: u64) -> u128 {
        let pa = _mm_set_epi64x(0, a as i64);
        let pb = _mm_set_epi64x(0, b as i64);
        let prod = _mm_clmulepi64_si128::<0x00>(pa, pb);
        let lo = _mm_cvtsi128_si64(prod) as u64 as u128;
        let hi = _mm_cvtsi128_si64(_mm_srli_si128::<8>(prod)) as u64 as u128;
        lo | (hi << 64)
    }

    #[target_feature(enable = "popcnt,pclmulqdq,sse2")]
    #[inline]
    pub(super) unsafe fn clmul_fast(a: K, b: K) -> U256 {
        let (av, bv) = (a.value(), b.value());
        let (a0, a1) = (av as u64, (av >> 64) as u64);
        let (b0, b1) = (bv as u64, (bv >> 64) as u64);
        let p00 = clmul64(a0, b0);
        let mid = clmul64(a0, b1) ^ clmul64(a1, b0);
        let p11 = clmul64(a1, b1);
        U256(p00 ^ (mid << 64), p11 ^ (mid >> 64))
    }

    #[inline]
    fn reduce_fast(lo: u128, hi: u128) -> u128 {
        let low = hi ^ (hi << 1) ^ (hi << 2) ^ (hi << 7);
        let overflow = (hi >> 127) ^ (hi >> 126) ^ (hi >> 121);
        lo ^ low ^ overflow ^ (overflow << 1) ^ (overflow << 2) ^ (overflow << 7)
    }

    #[target_feature(enable = "popcnt,pclmulqdq,sse2")]
    #[inline]
    unsafe fn mul_fast(a: K, b: K) -> K {
        let p = clmul_fast(a, b);
        K::from_u128(reduce_fast(p.0, p.1))
    }

    #[target_feature(enable = "popcnt,pclmulqdq,sse2")]
    #[inline]
    unsafe fn reduce_u256_fast(p: U256) -> K {
        K::from_u128(reduce_fast(p.0, p.1))
    }

    /// Macro form of the row evaluator: expanded inside [`fold_packed_fast`]
    /// so the per-row call disappears and `count_ones`/CLMUL pick up the
    /// enclosing function's `popcnt`/`pclmulqdq` target features.
    macro_rules! eval_row_fast {
        ($arena:expr, $row:expr, $words:expr, $x_row:expr) => {{
            let arena: &FieldArena = $arena;
            let row: &RowSpec = $row;
            let words: &[u64] = $words;
            let x_row: &[K] = $x_row;
            if row.flat_start == u32::MAX {
                K::ZERO
            } else {
                let mut v = K::ZERO;
                if row.unit_len != 0 {
                    let start = row.unit_start as usize;
                    let mut unit_bits = 0u64;
                    for &(wi, shift, mask) in &arena.units[start..start + row.unit_len as usize] {
                        unit_bits ^= (*words.get_unchecked(wi as usize) >> shift) & mask;
                    }
                    v = K::from_u128(u128::from(unit_bits));
                }
                if row.scaled_len != 0 {
                    let start = row.scaled_start as usize;
                    let mut acc = U256::ZERO;
                    for &(wi, shift, mask, base) in
                        &arena.scaled[start..start + row.scaled_len as usize]
                    {
                        let bits = (*words.get_unchecked(wi as usize) >> shift) & mask;
                        if bits != 0 {
                            acc += clmul_fast(K::from_u128(u128::from(bits)), base);
                        }
                    }
                    v += reduce_u256_fast(acc);
                }
                if row.flat_len != 0 {
                    let start = row.flat_start as usize;
                    let end = start + row.flat_len as usize;
                    let wis = &arena.flat_wi[start..end];
                    let masks = &arena.flat_mask[start..end];
                    let coefs = &arena.flat_coef[start..end];
                    let n = wis.len();
                    let mut lo = 0u64;
                    let mut hi = 0u64;
                    let mut i = 0usize;
                    while i + 4 <= n {
                        let wi0 = *wis.get_unchecked(i) as usize;
                        let wi1 = *wis.get_unchecked(i + 1) as usize;
                        let wi2 = *wis.get_unchecked(i + 2) as usize;
                        let wi3 = *wis.get_unchecked(i + 3) as usize;
                        let b0 = ((*words.get_unchecked(wi0) & *masks.get_unchecked(i)).count_ones()
                            & 1) as u64;
                        let b1 = ((*words.get_unchecked(wi1) & *masks.get_unchecked(i + 1)).count_ones()
                            & 1) as u64;
                        let b2 = ((*words.get_unchecked(wi2) & *masks.get_unchecked(i + 2)).count_ones()
                            & 1) as u64;
                        let b3 = ((*words.get_unchecked(wi3) & *masks.get_unchecked(i + 3)).count_ones()
                            & 1) as u64;
                        let c0 = coefs.get_unchecked(i).value();
                        let c1 = coefs.get_unchecked(i + 1).value();
                        let c2 = coefs.get_unchecked(i + 2).value();
                        let c3 = coefs.get_unchecked(i + 3).value();
                        let m0 = 0u64.wrapping_sub(b0);
                        let m1 = 0u64.wrapping_sub(b1);
                        let m2 = 0u64.wrapping_sub(b2);
                        let m3 = 0u64.wrapping_sub(b3);
                        lo ^= ((c0 as u64) & m0)
                            ^ ((c1 as u64) & m1)
                            ^ ((c2 as u64) & m2)
                            ^ ((c3 as u64) & m3);
                        hi ^= (((c0 >> 64) as u64) & m0)
                            ^ (((c1 >> 64) as u64) & m1)
                            ^ (((c2 >> 64) as u64) & m2)
                            ^ (((c3 >> 64) as u64) & m3);
                        i += 4;
                    }
                    while i < n {
                        let w = *words.get_unchecked(*wis.get_unchecked(i) as usize);
                        let bit = ((w & *masks.get_unchecked(i)).count_ones() & 1) as u64;
                        let m = 0u64.wrapping_sub(bit);
                        let c = coefs.get_unchecked(i).value();
                        lo ^= (c as u64) & m;
                        hi ^= ((c >> 64) as u64) & m;
                        i += 1;
                    }
                    v += K::from_u128(u128::from(lo) | (u128::from(hi) << 64));
                }
                if row.pub_len != 0 {
                    let start = row.pub_start as usize;
                    for &(xi, coef) in &arena.pubs[start..start + row.pub_len as usize] {
                        if xi == usize::MAX {
                            v += coef;
                        } else if let Some(&xv) = x_row.get(xi)
                            && !xv.is_zero()
                        {
                            v += mul_fast(coef, xv);
                        }
                    }
                }
                v
            }
        }};
    }

    #[target_feature(enable = "popcnt,pclmulqdq,sse2")]
    #[inline]
    #[allow(clippy::too_many_arguments)]
    unsafe fn accum_slot_fast(
        bins: &BinArena,
        spec: &BinSpec,
        words: &[u64],
        equ: K,
        use_c_sums_round0: bool,
        check: bool,
        unsatisfied: &AtomicBool,
        slot: &mut [U256; 3],
    ) {
        let mut par = spec.const_bits;
        let start = spec.word_start as usize;
        for bw in &bins.words[start..start + spec.word_len as usize] {
            let w = *words.get_unchecked(bw.wi as usize);
            if w == 0 {
                continue;
            }
            par[0] ^= (w & bw.masks[0]).count_ones();
            par[1] ^= (w & bw.masks[1]).count_ones();
            par[2] ^= (w & bw.masks[2]).count_ones();
            par[3] ^= (w & bw.masks[3]).count_ones();
            par[4] ^= (w & bw.masks[4]).count_ones();
            par[5] ^= (w & bw.masks[5]).count_ones();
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

    #[target_feature(enable = "popcnt,pclmulqdq,sse2")]
    #[allow(clippy::too_many_arguments)]
    pub(super) unsafe fn fold_packed_fast(
        rr: &RoundRel,
        words: &[u64],
        xu: &[K],
        equ: K,
        use_c_sums: bool,
        skip_c: bool,
        round0: bool,
        check: bool,
        unsatisfied: &AtomicBool,
        rel_acc: &mut [[U256; 3]],
    ) {
        if !rr.bins.specs.is_empty() {
            let ucs = use_c_sums && round0;
            for spec in &rr.bins.specs {
                let slot = spec.slot as usize;
                accum_slot_fast(
                    &rr.bins,
                    spec,
                    words,
                    equ,
                    ucs,
                    check,
                    unsatisfied,
                    &mut rel_acc[slot],
                );
            }
        }
        let fields = &rr.fields;
        if skip_c {
            for p in 0..fields.slots.len() {
                let base = p * 4;
                let rows = &fields.rows[base..base + 4];
                let slot = fields.slots[p] as usize;
                let a0 = eval_row_fast!(fields, &rows[0], words, xu);
                let a1 = eval_row_fast!(fields, &rows[1], words, xu);
                let b0 = eval_row_fast!(fields, &rows[2], words, xu);
                let b1 = eval_row_fast!(fields, &rows[3], words, xu);
                let sl = &mut rel_acc[slot];
                if !a0.is_zero() && !b0.is_zero() {
                    let ab0 = mul_fast(a0, b0);
                    sl[0] += if ab0.is_one() {
                        U256::from_k(equ)
                    } else {
                        clmul_fast(equ, ab0)
                    };
                }
                if !a1.is_zero() && !b1.is_zero() {
                    let ab1 = mul_fast(a1, b1);
                    sl[1] += if ab1.is_one() {
                        U256::from_k(equ)
                    } else {
                        clmul_fast(equ, ab1)
                    };
                }
                let da = a0 + a1;
                let db = b0 + b1;
                if !da.is_zero() && !db.is_zero() {
                    let p2 = mul_fast(da, db);
                    sl[2] += if p2.is_one() {
                        U256::from_k(equ)
                    } else {
                        clmul_fast(equ, p2)
                    };
                }
            }
        } else {
            for p in 0..fields.slots.len() {
                let base = p * 6;
                let rows = &fields.rows[base..base + 6];
                let slot = fields.slots[p] as usize;
                let a0 = eval_row_fast!(fields, &rows[0], words, xu);
                let a1 = eval_row_fast!(fields, &rows[1], words, xu);
                let b0 = eval_row_fast!(fields, &rows[2], words, xu);
                let b1 = eval_row_fast!(fields, &rows[3], words, xu);
                let c0 = eval_row_fast!(fields, &rows[4], words, xu);
                let c1 = eval_row_fast!(fields, &rows[5], words, xu);
                let p0 = {
                    let mut t = clmul_fast(a0, b0);
                    t += U256::from_k(c0);
                    reduce_u256_fast(t)
                };
                let p1 = {
                    let mut t = clmul_fast(a1, b1);
                    t += U256::from_k(c1);
                    reduce_u256_fast(t)
                };
                if check && (!p0.is_zero() || !p1.is_zero()) {
                    unsatisfied.store(true, Ordering::Relaxed);
                }
                let p2 = mul_fast(a0 + a1, b0 + b1);
                let sl = &mut rel_acc[slot];
                if use_c_sums && round0 {
                    if !c0.is_zero() {
                        sl[0] += if c0.is_one() {
                            U256::from_k(equ)
                        } else {
                            clmul_fast(equ, c0)
                        };
                    }
                    if !c1.is_zero() {
                        sl[1] += if c1.is_one() {
                            U256::from_k(equ)
                        } else {
                            clmul_fast(equ, c1)
                        };
                    }
                } else {
                    if !p0.is_zero() {
                        sl[0] += if p0.is_one() {
                            U256::from_k(equ)
                        } else {
                            clmul_fast(equ, p0)
                        };
                    }
                    if !p1.is_zero() {
                        sl[1] += if p1.is_one() {
                            U256::from_k(equ)
                        } else {
                            clmul_fast(equ, p1)
                        };
                    }
                }
                if !p2.is_zero() {
                    sl[2] += if p2.is_one() {
                        U256::from_k(equ)
                    } else {
                        clmul_fast(equ, p2)
                    };
                }
            }
        }
    }

}

#[inline]
fn eval_sparse_row_entries<R: BitRow>(
    entries: &[(usize, K)],
    w_row: &R,
    x_row: &[K],
    half: usize,
) -> K {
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

#[inline]
fn eval_row_or_entries<R: BitRow>(
    entries: &[(usize, K)],
    arena: &FieldArena,
    row: &RowSpec,
    w_row: &R,
    x_row: &[K],
    half: usize,
) -> K {
    if let Some(words) = w_row.packed_words() {
        arena.eval_row(row, words, x_row)
    } else {
        eval_sparse_row_entries(entries, w_row, x_row, half)
    }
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
    let label_outer_msg: Vec<Vec<u8>> = names
        .iter()
        .map(|nm| lbl(p, &[b"outer", nm, b"msg"]))
        .collect();
    let label_outer_row: Vec<Vec<u8>> = names
        .iter()
        .map(|nm| lbl(p, &[b"outer", nm, b"row"]))
        .collect();
    let label_outer_final: Vec<Vec<u8>> = names
        .iter()
        .map(|nm| lbl(p, &[b"outer", nm, b"final"]))
        .collect();
    let label_outer_inst = lbl(p, &[b"outer", b"inst"]);
    let label_alpha = lbl(p, &[b"alpha"]);
    let label_inner = lbl(p, &[b"inner"]);
    let label_vw = lbl(p, &[b"vw"]);
    let label_seg = lbl(p, &[b"seg"]);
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

    #[cfg(target_arch = "x86_64")]
    let use_fast = std::arch::is_x86_feature_detected!("pclmulqdq")
        && std::arch::is_x86_feature_detected!("popcnt");
    #[cfg(target_arch = "x86_64")]
    if use_fast {
        // The unchecked word loads in the fast fold rely on every packed row
        // covering all `half` bits (checked by `check_witness_bits` and the
        // relation dimensions).
        for row in w {
            if let Some(words) = row.packed_words() {
                assert!(
                    words.len() * 64 >= half,
                    "packed witness row is shorter than 2^(nu-1) bits"
                );
            }
        }
    }
    let mut compiled: Vec<RoundRel> = (0..t).map(|_| RoundRel::new()).collect();
    let mut flat_scratch: Vec<FlatTerm> = Vec::new();
    let n_threads = rayon::current_num_threads().max(1);
    let chunk = q.div_ceil(n_threads).max(1);
    let n_chunks = q.div_ceil(chunk);
    let mut partial_sums: Vec<Vec<Vec<[U256; 3]>>> = (0..n_chunks)
        .map(|_| (0..t).map(|_| Vec::new()).collect())
        .collect();

    for round in 0..rho {
        // Identify active row pairs `i` where at least one of the three
        // matrices has a non-empty row at `2i` or `2i+1`; compile only those
        // pairs into the persistent compact arenas (capacities reused).
        let check = round == 0 && !unchecked;
        let skip_c = use_c_sums && round > 0;
        for ti in 0..t {
            let orel = &orels[ti];
            let rr = &mut compiled[ti];
            rr.clear();
            let half_rows = orel.eq_row.len() / 2;
            for i in 0..half_rows {
                if !orel.mats[0][2 * i].is_empty()
                    || !orel.mats[0][2 * i + 1].is_empty()
                    || !orel.mats[1][2 * i].is_empty()
                    || !orel.mats[1][2 * i + 1].is_empty()
                    || !orel.mats[2][2 * i].is_empty()
                    || !orel.mats[2][2 * i + 1].is_empty()
                {
                    rr.active.push(i);
                }
            }
            if gf2_caches[ti].is_some() {
                continue;
            }
            rr.stride = if skip_c { 4 } else { 6 };
            let active_len = rr.active.len();
            for slot in 0..active_len {
                let i = rr.active[slot];
                compile_pair_into(
                    &mut rr.fields,
                    &mut rr.bins,
                    slot as u32,
                    i,
                    &orel.mats,
                    half,
                    skip_c,
                    &mut flat_scratch,
                );
            }
        }

        // Precompute round-specific LUTs for any `gf2_caches[ti]`.
        let gf2_luts: Vec<Option<Gf2LutFast>> = (0..t)
            .map(|ti| {
                if gf2_caches[ti].is_some() && round >= 1 {
                    Some(Gf2LutFast::new(
                        &Gf2RoundLut::new(round, &r_row[ti]),
                        &compiled[ti].active,
                    ))
                } else {
                    None
                }
            })
            .collect();

        // Stream each instance `u` across the active row pairs so `w[u]`
        // stays hot in L1/L2 cache; accumulate in unreduced `U256` and
        // multiply by `eq_row` once after the instance reduction. Accumulator
        // buffers are zeroed and reused across rounds (fixed chunk layout).
        for row in partial_sums.iter_mut() {
            for (ti, buf) in row.iter_mut().enumerate() {
                let len = compiled[ti].active.len();
                buf.clear();
                buf.resize(len, [U256::ZERO; 3]);
            }
        }
        partial_sums
            .par_iter_mut()
            .enumerate()
            .for_each(|(ch, acc)| {
                let u_start = ch * chunk;
                let u_end = (u_start + chunk).min(q);
                for u in u_start..u_end {
                    let wu = &w[u];
                    let words_opt = wu.packed_words();
                    let xu: &[K] = if nx == 0 { &[] } else { &x[u] };
                    for (ti, (orel, rr)) in orels.iter().zip(compiled.iter()).enumerate() {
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
                        #[cfg(target_arch = "x86_64")]
                        if let Some(words) = words_opt
                            && use_fast
                        {
                            unsafe {
                                fast_x86::fold_packed_fast(
                                    rr,
                                    words,
                                    xu,
                                    equ,
                                    use_c_sums,
                                    skip_c,
                                    round == 0,
                                    check,
                                    &unsatisfied,
                                    rel_acc,
                                );
                            }
                            continue;
                        }
                        if let Some(words) = words_opt {
                            if !rr.bins.specs.is_empty() {
                                for spec in &rr.bins.specs {
                                    let slot = spec.slot as usize;
                                    rr.bins.accum_slot(
                                        spec,
                                        words,
                                        equ,
                                        use_c_sums && round == 0,
                                        check,
                                        &unsatisfied,
                                        &mut rel_acc[slot],
                                    );
                                }
                            }
                            let fields = &rr.fields;
                            if skip_c {
                                for p in 0..fields.slots.len() {
                                    let base = p * 4;
                                    let rows = &fields.rows[base..base + 4];
                                    let slot = fields.slots[p] as usize;
                                    let a0 = fields.eval_row(&rows[0], words, xu);
                                    let a1 = fields.eval_row(&rows[1], words, xu);
                                    let b0 = fields.eval_row(&rows[2], words, xu);
                                    let b1 = fields.eval_row(&rows[3], words, xu);
                                    let sl = &mut rel_acc[slot];
                                    if !a0.is_zero() && !b0.is_zero() {
                                        let ab0 = a0 * b0;
                                        sl[0] += if ab0.is_one() {
                                            U256::from_k(equ)
                                        } else {
                                            equ.clmul(ab0)
                                        };
                                    }
                                    if !a1.is_zero() && !b1.is_zero() {
                                        let ab1 = a1 * b1;
                                        sl[1] += if ab1.is_one() {
                                            U256::from_k(equ)
                                        } else {
                                            equ.clmul(ab1)
                                        };
                                    }
                                    let da = a0 + a1;
                                    let db = b0 + b1;
                                    if !da.is_zero() && !db.is_zero() {
                                        let p2 = da * db;
                                        sl[2] += if p2.is_one() {
                                            U256::from_k(equ)
                                        } else {
                                            equ.clmul(p2)
                                        };
                                    }
                                }
                            } else {
                                for p in 0..fields.slots.len() {
                                    let base = p * 6;
                                    let rows = &fields.rows[base..base + 6];
                                    let slot = fields.slots[p] as usize;
                                    let a0 = fields.eval_row(&rows[0], words, xu);
                                    let a1 = fields.eval_row(&rows[1], words, xu);
                                    let b0 = fields.eval_row(&rows[2], words, xu);
                                    let b1 = fields.eval_row(&rows[3], words, xu);
                                    let c0 = fields.eval_row(&rows[4], words, xu);
                                    let c1 = fields.eval_row(&rows[5], words, xu);
                                    let p0 = (a0.clmul(b0) + U256::from_k(c0)).reduce();
                                    let p1 = (a1.clmul(b1) + U256::from_k(c1)).reduce();
                                    if check && (!p0.is_zero() || !p1.is_zero()) {
                                        unsatisfied.store(true, Ordering::Relaxed);
                                    }
                                    let p2 = (a0 + a1) * (b0 + b1);
                                    let sl = &mut rel_acc[slot];
                                    if use_c_sums && round == 0 {
                                        if !c0.is_zero() {
                                            sl[0] += if c0.is_one() {
                                                U256::from_k(equ)
                                            } else {
                                                equ.clmul(c0)
                                            };
                                        }
                                        if !c1.is_zero() {
                                            sl[1] += if c1.is_one() {
                                                U256::from_k(equ)
                                            } else {
                                                equ.clmul(c1)
                                            };
                                        }
                                    } else {
                                        if !p0.is_zero() {
                                            sl[0] += if p0.is_one() {
                                                U256::from_k(equ)
                                            } else {
                                                equ.clmul(p0)
                                            };
                                        }
                                        if !p1.is_zero() {
                                            sl[1] += if p1.is_one() {
                                                U256::from_k(equ)
                                            } else {
                                                equ.clmul(p1)
                                            };
                                        }
                                    }
                                    if !p2.is_zero() {
                                        sl[2] += if p2.is_one() {
                                            U256::from_k(equ)
                                        } else {
                                            equ.clmul(p2)
                                        };
                                    }
                                }
                            }
                        } else {
                            for (k_idx, &i) in rr.active.iter().enumerate() {
                                let (r0, r1) = (2 * i, 2 * i + 1);
                                let a0 =
                                    eval_sparse_row_entries(&orel.mats[0][r0], wu, xu, half);
                                let a1 =
                                    eval_sparse_row_entries(&orel.mats[0][r1], wu, xu, half);
                                let b0 =
                                    eval_sparse_row_entries(&orel.mats[1][r0], wu, xu, half);
                                let b1 =
                                    eval_sparse_row_entries(&orel.mats[1][r1], wu, xu, half);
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
                                        eval_sparse_row_entries(&orel.mats[2][r0], wu, xu, half);
                                    let c1 =
                                        eval_sparse_row_entries(&orel.mats[2][r1], wu, xu, half);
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
            });
        if n_chunks > 1 {
            let (first, rest) = partial_sums.split_first_mut().unwrap();
            for src in rest {
                for ti in 0..t {
                    let s = &src[ti];
                    let d = &mut first[ti];
                    for k in 0..d.len() {
                        d[k][0] += s[k][0];
                        d[k][1] += s[k][1];
                        d[k][2] += s[k][2];
                    }
                }
            }
        }
        let pair_sums = &partial_sums[0];

        let mut evs = vec![[K::ZERO; 4]; t];
        for (ti, (orel, rr)) in orels.iter().zip(compiled.iter()).enumerate() {
            if round == 0
                && let Some(p2_vec) = &gf2_round0_p2[ti]
            {
                for &i in &rr.active {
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
            for (k_idx, &i) in rr.active.iter().enumerate() {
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
            transcript.absorb_ks(&label_outer_msg[ti], &msg);
            let r = transcript.challenge_k(&label_outer_row[ti]);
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
    drop(partial_sums);
    drop(compiled);
    drop(flat_scratch);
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
        // Compile the three final folded rows once into the compact arena
        // (no per-row CompiledRow temp Vecs) and evaluate them with the same
        // specialized evaluator used by the row rounds.
        let mut arena = FieldArena::new();
        let mut scratch: Vec<FlatTerm> = Vec::new();
        let mut specs = [RowSpec::empty(); 3];
        for (m, slot) in specs.iter_mut().enumerate() {
            let (rs, _) = compile_row_into(&orel.mats[m][0], half, &mut arena, &mut scratch);
            *slot = rs;
        }
        let eval_col = |entries: &[(usize, K)], rs: &RowSpec| -> Vec<K> {
            if q >= 1 << 12 {
                (0..q)
                    .into_par_iter()
                    .map(|u| {
                        let xu: &[K] = if nx == 0 { &[] } else { &x[u] };
                        eval_row_or_entries(entries, &arena, rs, &w[u], xu, half)
                    })
                    .collect()
            } else {
                (0..q)
                    .map(|u| {
                        let xu: &[K] = if nx == 0 { &[] } else { &x[u] };
                        eval_row_or_entries(entries, &arena, rs, &w[u], xu, half)
                    })
                    .collect()
            }
        };
        tabs.push([
            eq0,
            eval_col(&orel.mats[0][0], &specs[0]),
            eval_col(&orel.mats[1][0], &specs[1]),
            eval_col(&orel.mats[2][0], &specs[2]),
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
            transcript.absorb_ks(&label_outer_msg[ti], &msg);
            msgs[ti].push(msg);
        }
        let r = transcript.challenge_k(&label_outer_inst);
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
        transcript.absorb_ks(&label_outer_final[ti], &finals[ti]);
    }
    let alpha = transcript.challenge_ks(&label_alpha, 3 * t);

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
        &label_inner,
    );
    let r_col: Vec<K> = r_y[..nu - 1].to_vec();
    let v_w = mle_eval(&wfold, &r_col);
    transcript.absorb_k(&label_vw, v_w);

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
                transcript.absorb_k(&label_seg, v);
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
