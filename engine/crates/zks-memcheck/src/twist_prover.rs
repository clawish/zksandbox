//! BinaryTwist (spec 07 §7.5–7.7). Mirrors
//! `reference/zksref/twist.py` byte for byte in its transcript
//! interaction.
//!
//! Address component tables: see [`crate::onehot`]. Inc table: index
//! `o + 2^ell * j`. Memory `M0` table: index `k + 2^a * o` (`k` low, C2).
//! Words are `u64`s (`2^ell <= 64` bits used, `ell <= 6` in v1).

use std::collections::HashMap;

use zks_field::K;
#[cfg(feature = "prover")]
use crate::paged::{self, M0Source};
use zks_sumcheck::{
    PackedBits, SumcheckProof, VerificationError, bind_low_in_place, eq_eval,
    interpolate_eval, mle_eval_bits, sumcheck_init, sumcheck_verify,
};
use zks_transcript::Transcript;
use rayon::prelude::*;

use crate::f56_prover::{
    f56_onehot_prove as onehot_prove, f56_virt_prove as virt_prove,
    sumcheck_prove_rows_profiled as sumcheck_prove_rows,
};
use crate::lazy::{SplitEq, SplitLt, WordEval, eq_weighted_sum};
use crate::onehot::PAR_THRESHOLD;
use crate::onehot::{
    AddrComps, EvalClaim, OneHotProof, VirtGroup, VirtProof, VirtTerm, bits_of, onehot_verify,
    virt_verify,
};
use crate::sublabel;

/// Parameters of one BinaryTwist instance.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TwistParams {
    pub name: String,
    /// Memory has `2^a` cells.
    pub a: usize,
    /// Number of address components, `d | a`.
    pub d: usize,
    /// Reads per cycle (then one write).
    pub p: usize,
    /// `T = 2^n` cycles.
    pub n: usize,
    /// Words have `2^ell` bits (default 6 in Python).
    pub ell: usize,
}

impl TwistParams {
    /// Parameters with the Python default `ell = 6`.
    pub fn new(name: &str, a: usize, d: usize, p: usize, n: usize) -> Self {
        TwistParams {
            name: name.to_string(),
            a,
            d,
            p,
            n,
            ell: 6,
        }
    }
}

/// The input claims of one BinaryTwist instance, all at the common
/// value point `r_o` and cycle point `r_c`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TwistClaims {
    /// `K^ell`.
    pub r_o: Vec<K>,
    /// `K^n`.
    pub r_c: Vec<K>,
    /// `p` claimed values `rv_s~(r_o, r_c)`.
    pub rv: Vec<K>,
    /// `wv~(r_o, r_c)`.
    pub wv: K,
    /// `bits[x][t]`: address bit `t` of address `x` (`x < p` reads,
    /// `x = p` write) at `r_c`.
    pub bits: Vec<Vec<K>>,
}

/// Final-memory claim spec (spec 07 §7.6, C6).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FinalMem {
    /// Output region has `2^m` words.
    pub m: usize,
    /// High `(a - m)` bits of the region's first word index.
    pub s_out: usize,
    /// `2^m` public output words.
    pub words: Vec<u64>,
}

/// The committed witness of one BinaryTwist instance, in the compact
/// form of spec 07 §7.10: the address components as one address per
/// cycle (or arbitrary bit tables, for cheating-prover tests), and the
/// `Inc` table as one word per cycle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TwistWitness {
    /// `ra[s]`: the `d` components of read `s`.
    pub ra: Vec<AddrComps>,
    /// The `d` components of the write address.
    pub wa: AddrComps,
    /// `inc[j]`: the increment word of cycle `j`; the committed `Inc`
    /// table is bit `o` of `inc[j]` at index `o + 2^ell * j`, `o <
    /// 2^ell` (higher bits are ignored).
    pub inc: Vec<u64>,
}

impl TwistWitness {
    /// The `Inc` bit table, index `o + 2^ell * j` (as [`word_table`]).
    pub fn inc_table(&self, ell: usize) -> Vec<bool> {
        word_table(&self.inc, ell)
    }

    /// The `Inc` bit table, packed.
    pub fn inc_packed(&self, ell: usize) -> PackedBits {
        if ell == 6 {
            return PackedBits::from_words(self.inc.clone(), self.inc.len() * 64);
        }
        let l = 1usize << ell;
        let mut out = PackedBits::zero(self.inc.len() * l);
        for (j, &w) in self.inc.iter().enumerate() {
            let mut w = if l >= 64 { w } else { w & ((1u64 << l) - 1) };
            while w != 0 {
                let o = w.trailing_zeros() as usize;
                out.set(o + l * j);
                w &= w - 1;
            }
        }
        out
    }
}

/// Proof of one BinaryTwist instance.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TwistProof {
    pub rw: SumcheckProof,
    /// `[ra_0..ra_{p-1}, wa, V, I]`.
    pub rw_evals: Vec<K>,
    pub val: SumcheckProof,
    /// `[wa~(r_k, s), Inc~(r_o, s)]`.
    pub val_evals: Vec<K>,
    pub fin: Option<SumcheckProof>,
    pub fin_evals: Option<Vec<K>>,
    pub inc_extra: Option<K>,
    pub virt: Option<VirtProof>,
    pub onehot: OneHotProof,
}

/// Output of one BinaryTwist instance: the evaluation claims on
/// committed polynomials (spec 07 §7.5 step 9, in order) and the
/// optional Inc-at-a-random-point claim (§7.7, also the last entry of
/// `claims` when present).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TwistOutput {
    pub claims: Vec<EvalClaim>,
    pub inc_extra: Option<EvalClaim>,
}

/// The honest values computed by [`build_witness`] (Python's `info`
/// dict).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TwistInfo {
    /// `rv[s][j]`: word read by read `s` in cycle `j`.
    pub rv: Vec<Vec<u64>>,
    /// `wv[j]`: word written in cycle `j`.
    pub wv: Vec<u64>,
    /// `inc[j]`: XOR of old and new content of the written cell.
    pub inc: Vec<u64>,
    /// Memory state after the last cycle (Python key `"final"`).
    pub final_state: Vec<u64>,
    /// `reads[s][j]`: address of read `s` in cycle `j`.
    pub reads: Vec<Vec<usize>>,
    /// `writes[j]`: address written in cycle `j`.
    pub writes: Vec<usize>,
}

// ----------------------------------------------------------------- helpers

/// MLE of `LT(x, y) = [x < y]` (C2 order, `x_1` = LSB): `O(n)` field
/// operations. `LT~(x,y) = Σ_i (1 + x_i) y_i Π_{m > i} (1 + x_m + y_m)`.
///
/// # Panics
/// Panics if `x` and `y` have different lengths (indexing, as in
/// Python's `range(len(x))` against `y[i]`).
pub fn lt_eval(x: &[K], y: &[K]) -> K {
    let (mut acc, mut suffix) = (K::ZERO, K::ONE);
    for i in (0..x.len()).rev() {
        acc += (K::ONE + x[i]) * y[i] * suffix;
        suffix *= K::ONE + x[i] + y[i];
    }
    acc
}

/// The table `j ↦ LT~(bits(j), y)` of length `2^len(y)`.
pub fn lt_table(y: &[K]) -> Vec<K> {
    let n = y.len();
    let size = 1usize << n;
    if size >= PAR_THRESHOLD {
        (0..size)
            .into_par_iter()
            .map(|j| lt_eval(&bits_of(j as u64, n), y))
            .collect()
    } else {
        (0..size)
            .map(|j| lt_eval(&bits_of(j as u64, n), y))
            .collect()
    }
}

/// All component names in one-hot order: reads `0..p-1` each with
/// components `1..d`, then the write components `1..d`.
pub fn comp_names_tw(params: &TwistParams) -> Vec<String> {
    let mut nm = Vec::with_capacity((params.p + 1) * params.d);
    for s in 0..params.p {
        nm.extend((0..params.d).map(|i| format!("{}/ra{}/{}", params.name, s, i + 1)));
    }
    nm.extend((0..params.d).map(|i| format!("{}/wa/{}", params.name, i + 1)));
    nm
}

/// Bit table of a list of words, index `o + 2^ell * j` (bit `o` of
/// `words[j]`).
pub fn word_table(words: &[u64], ell: usize) -> Vec<bool> {
    let l = 1usize << ell;
    let total = words.len() * l;
    let at = |idx: usize| (words[idx / l] >> (idx % l)) & 1 == 1;
    if total >= PAR_THRESHOLD {
        (0..total).into_par_iter().map(at).collect()
    } else {
        (0..total).map(at).collect()
    }
}

/// From an access trace (`reads[s][j]`, `writes[j]`, `new_words[j]`)
/// build the witness and the honest values, replaying memory starting
/// from `m0` (one word per cell).
pub fn build_witness(
    params: &TwistParams,
    m0: &[u64],
    reads: &[Vec<usize>],
    writes: &[usize],
    new_words: &[u64],
) -> (TwistWitness, TwistInfo) {
    let (p, n) = (params.p, params.n);
    let t = 1usize << n;
    let mut state = m0.to_vec();
    let mut rv = vec![vec![0u64; t]; p];
    let (mut wv, mut inc) = (vec![0u64; t], vec![0u64; t]);
    for j in 0..t {
        for s in 0..p {
            rv[s][j] = state[reads[s][j]];
        }
        let old = state[writes[j]];
        inc[j] = old ^ new_words[j];
        state[writes[j]] = new_words[j];
        wv[j] = new_words[j];
    }
    let to32 = |v: &[usize]| -> Vec<u32> {
        v.iter()
            .map(|&x| u32::try_from(x).expect("address fits in u32"))
            .collect()
    };
    let wit = build_witness_lean(
        params,
        m0,
        reads.iter().map(|r| to32(r)).collect(),
        to32(writes),
        new_words,
    );
    debug_assert_eq!(wit.inc, inc);
    let info = TwistInfo {
        rv,
        wv,
        inc,
        final_state: state,
        reads: reads.to_vec(),
        writes: writes.to_vec(),
    };
    (wit, info)
}

/// The witness alone (no honest-value side tables): what the prover
/// commits to. `reads[s][j]` and `writes[j]` are word addresses below
/// `2^a`, moved into the witness.
///
/// # Panics
/// Panics if a sequence does not have `2^n` entries or an address is
/// out of range.
pub fn build_witness_lean(
    params: &TwistParams,
    m0: &[u64],
    reads: Vec<Vec<u32>>,
    writes: Vec<u32>,
    new_words: &[u64],
) -> TwistWitness {
    let (a, d, p, n) = (params.a, params.d, params.p, params.n);
    let t = 1usize << n;
    assert!(
        reads.len() == p && reads.iter().all(|r| r.len() == t),
        "build_witness: need p read sequences of 2^n addresses"
    );
    assert!(
        writes.len() == t && new_words.len() == t,
        "build_witness: need 2^n writes"
    );
    let mut state = m0.to_vec();
    let mut inc = vec![0u64; t];
    for j in 0..t {
        let k = writes[j] as usize;
        inc[j] = state[k] ^ new_words[j];
        state[k] = new_words[j];
    }
    TwistWitness {
        ra: reads
            .into_iter()
            .map(|r| AddrComps::from_addrs(r, a, d))
            .collect(),
        wa: AddrComps::from_addrs(writes, a, d),
        inc,
    }
}

/// F-48e.3: address-sorted/chunked `m0_list` witness builder for paged `m0`.
/// Reads the touched initial words in ascending key order and replays writes
/// over that sparse map. Used for the pinned `Slice` source too (F-48e.4):
/// cloning the whole `2^A` `m0_list` into a dense state Vec is avoided, so the
/// pinned window is not duplicated in RAM.
pub fn build_witness_lean_paged(
    params: &TwistParams,
    m0: &M0Source<'_>,
    reads: Vec<Vec<u32>>,
    writes: Vec<u32>,
    new_words: &[u64],
) -> TwistWitness {
    let (a, d, p, n) = (params.a, params.d, params.p, params.n);
    let t = 1usize << n;
    assert!(
        reads.len() == p && reads.iter().all(|r| r.len() == t),
        "build_witness_lean_paged: need p read sequences of 2^n addresses"
    );
    assert!(
        writes.len() == t && new_words.len() == t,
        "build_witness_lean_paged: need 2^n writes"
    );
    let mut keys: Vec<u32> = writes.clone();
    keys.sort_unstable();
    keys.dedup();
    let mut state: HashMap<u32, u64> = HashMap::with_capacity(keys.len());
    paged::for_each_word_in_key_order(m0, &keys, |k, w| {
        state.insert(k, w);
    });
    let mut inc = vec![0u64; t];
    for (j, &k) in writes.iter().enumerate() {
        let old = state.get(&k).copied().expect("paged m0 word loaded");
        inc[j] = old ^ new_words[j];
        state.insert(k, new_words[j]);
    }
    TwistWitness {
        ra: reads
            .into_iter()
            .map(|r| AddrComps::from_addrs(r, a, d))
            .collect(),
        wa: AddrComps::from_addrs(writes, a, d),
        inc,
    }
}

/// `MLE(word_table(words, ell))(r_o ‖ r_c)` (`ell = len(r_o)`), in
/// `O(T)` without the `2^ell · T` table.
pub fn word_mle_eval(words: &[u64], r_o: &[K], r_c: &[K]) -> K {
    assert_eq!(words.len(), 1usize << r_c.len(), "word_mle_eval: length");
    let we = WordEval::new(r_o);
    eq_weighted_sum(r_c, &|j| we.eval(words[j]))
}

/// The address-bit claims `bits[x][t] = f_t~(r_c)` of every access
/// (`x < p` reads, `x = p` the write), as in [`honest_claims`].
pub fn addr_bit_claims(params: &TwistParams, wit: &TwistWitness, r_c: &[K]) -> Vec<Vec<K>> {
    wit.ra
        .iter()
        .chain(std::iter::once(&wit.wa))
        .map(|c| c.bit_evals(params.a, r_c))
        .collect()
}

/// The honest input claims at `(r_o, r_c)` for the values in `info`.
pub fn honest_claims(params: &TwistParams, info: &TwistInfo, r_o: &[K], r_c: &[K]) -> TwistClaims {
    let (a, p) = (params.a, params.p);
    let rv: Vec<K> = (0..p)
        .map(|s| word_mle_eval(&info.rv[s], r_o, r_c))
        .collect();
    let wv = word_mle_eval(&info.wv, r_o, r_c);
    let mut addrs: Vec<&Vec<usize>> = info.reads.iter().collect();
    addrs.push(&info.writes);
    let bits: Vec<Vec<K>> = (0..=p)
        .map(|x| crate::lazy::addr_bit_evals(a, r_c, &|j| addrs[x][j]))
        .collect();
    TwistClaims {
        r_o: r_o.to_vec(),
        r_c: r_c.to_vec(),
        rv,
        wv,
        bits,
    }
}

/// The `M_0` bit table, index `k + 2^a * o` (bit `o` of `m0[k]`).
pub fn m0_table(m0: &[u64], a: usize, ell: usize) -> Vec<bool> {
    let rows = m0.len().min(1usize << a);
    if rows == 0 {
        return Vec::new();
    }
    let total = rows << ell;
    let at = |idx: usize| (m0[idx % rows] >> (idx / rows)) & 1 == 1;
    if total >= PAR_THRESHOLD {
        (0..total).into_par_iter().map(at).collect()
    } else {
        (0..total).map(at).collect()
    }
}

/// The output-region bit table, index `k_low + 2^m * o` (bit `o` of
/// `words[k_low]`), where `2^m = words.len()`.
pub fn out_table(words: &[u64], ell: usize) -> Vec<bool> {
    if words.is_empty() {
        return Vec::new();
    }
    let total = words.len() << ell;
    let at = |idx: usize| (words[idx % words.len()] >> (idx / words.len())) & 1 == 1;
    if total >= PAR_THRESHOLD {
        (0..total).into_par_iter().map(at).collect()
    } else {
        (0..total).map(at).collect()
    }
}

fn absorb(tr: &mut Transcript, label: &[u8], c: &TwistClaims) {
    tr.absorb_ks(&sublabel(label, b"/point_o"), &c.r_o);
    tr.absorb_ks(&sublabel(label, b"/point_c"), &c.r_c);
    tr.absorb_ks(&sublabel(label, b"/rv"), &c.rv);
    tr.absorb_k(&sublabel(label, b"/wv"), c.wv);
    let flat: Vec<K> = c.bits.iter().flatten().copied().collect();
    tr.absorb_ks(&sublabel(label, b"/bits"), &flat);
}

fn coeffs(tr: &mut Transcript, label: &[u8], p: usize, a: usize) -> (Vec<K>, Vec<Vec<K>>, Vec<K>) {
    let (mut alpha0, mut alphas) = (Vec::with_capacity(p + 1), Vec::with_capacity(p + 1));
    for _ in 0..=p {
        alpha0.push(tr.challenge_nonzero_k(&sublabel(label, b"/alpha0")));
        alphas.push(tr.challenge_ks(&sublabel(label, b"/alpha"), a));
    }
    let beta = tr.challenge_ks(&sublabel(label, b"/beta"), p + 1);
    (alpha0, alphas, beta)
}


/// Table layout: `[eq, V, I, ra_0..ra_p, phi_0..phi_p]`.

fn s_out_bits(final_mem: &FinalMem, a: usize) -> Vec<K> {
    bits_of(final_mem.s_out as u64, a - final_mem.m)
}

#[allow(clippy::too_many_arguments)]
fn groups(
    params: &TwistParams,
    has_final: bool,
    r_k: &[K],
    r_j: &[K],
    rw_ev: &[K],
    s_v: &[K],
    val_ev: &[K],
    r_kf: Option<&[K]>,
    s_f: Option<&[K]>,
    fin_ev: Option<&[K]>,
) -> Vec<VirtGroup> {
    let (p, d) = (params.p, params.d);
    let nm = comp_names_tw(params);
    let mut groups = Vec::new();
    for s in 0..p {
        groups.push(VirtGroup {
            names: nm[s * d..(s + 1) * d].to_vec(),
            r_k: r_k.to_vec(),
            terms: vec![VirtTerm {
                cyc: r_j.to_vec(),
                value: rw_ev[s],
            }],
        });
    }
    groups.push(VirtGroup {
        names: nm[p * d..].to_vec(),
        r_k: r_k.to_vec(),
        terms: vec![
            VirtTerm {
                cyc: r_j.to_vec(),
                value: rw_ev[p],
            },
            VirtTerm {
                cyc: s_v.to_vec(),
                value: val_ev[0],
            },
        ],
    });
    if has_final {
        groups.push(VirtGroup {
            names: nm[p * d..].to_vec(),
            r_k: r_kf.expect("final group needs r_kf").to_vec(),
            terms: vec![VirtTerm {
                cyc: s_f.expect("final group needs s_f").to_vec(),
                value: fin_ev.expect("final group needs fin_evals")[0],
            }],
        });
    }
    groups
}

#[allow(clippy::too_many_arguments)]
fn inc_claims(
    params: &TwistParams,
    claims: &TwistClaims,
    r_j: &[K],
    rw_ev: &[K],
    s_v: &[K],
    val_ev: &[K],
    r_of: Option<&[K]>,
    s_f: Option<&[K]>,
    fin_ev: Option<&[K]>,
) -> Vec<EvalClaim> {
    let nm = format!("{}/inc", params.name);
    let pt = |pre: &[K], post: &[K]| {
        let mut v = pre.to_vec();
        v.extend_from_slice(post);
        v
    };
    let mut out = vec![
        EvalClaim {
            poly: nm.clone(),
            point: pt(&claims.r_o, r_j),
            value: *rw_ev.last().expect("rw_evals nonempty"),
        },
        EvalClaim {
            poly: nm.clone(),
            point: pt(&claims.r_o, s_v),
            value: val_ev[1],
        },
    ];
    if let Some(fin_ev) = fin_ev {
        out.push(EvalClaim {
            poly: nm,
            point: pt(
                r_of.expect("final inc claim needs r_of"),
                s_f.expect("final inc claim needs s_f"),
            ),
            value: fin_ev[1],
        });
    }
    out
}

// -----------------------------------------------------------------
// Sparse rw prover (spec 07 §7.10, informative). Same transcript and
// proof bytes as the dense definition in §7.5; only the prover's
// internal representation differs.
//
// The dense prover materialises tables of size `T * 2^a`. Here the
// first `n` sum-check rounds (cycle variables) work on one sparse
// group per remaining cycle suffix. A group stores, per access `x`,
// the sparse support of the bound one-hot table `ra_x` (at most one
// address per original cycle in the group) and the scalar
// `A = sum_k ra_x(k) V(k)`, where `V` is the bound value table;
// `sum_k ra_x(k) Phi_x(k)` and `sum_k ra_x(k)` are recomputed from the
// support. Binding two sibling groups needs the cross term
// `sum_k ra_L(k) V_R(k) + ra_R(k) V_L(k)`, where `V` of a group at an
// arbitrary address is recomputed from that address's write list:
// the state of a cell is constant between its writes, and the
// eq-weight of a constant segment is a difference of prefix sums of
// the bound cycle eq table. Round 1 reads the per-cycle data directly
// (no groups are built); later rounds keep the groups in flat CSR
// arrays. After the cycle rounds, one group remains and the last `a`
// rounds run densely on tables of size `2^a` only.

/// Per-address write lists (CSR, group order) with the eq-weighted average
/// value `v_avg` of the cell on that group and the value `v_after` of the
/// cell right after that group's last cycle. Bound in-place after each cycle
/// sum-check round so `v_group` is always a single binary search with zero
/// inner loops over writes.
pub(super) struct WriteLog {
    /// CSR prefix offsets per ACTIVE cell (`off[ai]..off[ai+1]` for
    /// `active[ai]`), length `active.len() + 1`. Indexing by active-cell
    /// ordinal instead of address avoids `2^a`-sized dense arrays.
    off: Vec<u32>,
    /// Cells with at least one write, in ascending order.
    pub(super) active: Vec<u32>,
    /// `M_0` field value for each active cell (same order as `active`).
    base: Vec<K>,
    /// Current number of groups for each active cell.
    len: Vec<u32>,
    grp: Vec<u32>,
    v_avg: Vec<K>,
    v_after: Vec<K>,
    /// Address-sorted preloaded `M_0~` values for paged `m0_list` (F-48e.3);
    /// `None` for the pinned dense `&[u64]` window.
    sorted_eval: Option<SortedEval>,
}

/// Compact sorted key/value table for preloaded `M_0~` values (20 B per
/// entry instead of a hash table's bucket + control-byte overhead).
struct SortedEval {
    keys: Vec<u32>,
    vals: Vec<K>,
}

impl SortedEval {
    #[inline]
    fn get(&self, k: u32) -> Option<K> {
        self.keys
            .binary_search(&k)
            .ok()
            .map(|i| self.vals[i])
    }
}

impl WriteLog {
    /// Builds the initial (cycle-level) write log along with `(aval0, inc_val)`:
    /// `aval0[j * np + x]` is the `Val~` of cell `addrs[x][j]` just before
    /// cycle `j`, and `inc_val[j] = we.eval(inc[j])`.
    fn new(m0: &M0Source<'_>, addrs: &[&[u32]], inc: &[u64], we: &WordEval) -> (Self, Vec<K>, Vec<K>) {
        let nk = m0.len();
        let np = addrs.len();
        let writes = addrs[np - 1];
        let t = writes.len();
        // F-48e.3: when `m0_list` is paged (no pinned window), read it once in
        // ascending key order into a sparse evaluated map instead of T random
        // `m0[a]` reads (which thrashed at 34 GB in the P-11 access model).
        let sorted_eval = if matches!(m0, M0Source::Paged(_)) {
            let keys = paged::sorted_unique_addresses(addrs);
            let mut vals = Vec::with_capacity(keys.len());
            paged::for_each_word_in_key_order(m0, &keys, |_, w| vals.push(we.eval(w)));
            Some(SortedEval { keys, vals })
        } else {
            None
        };
        let m0_eval = |k: usize| -> K {
            sorted_eval
                .as_ref()
                .and_then(|m| m.get(k as u32))
                .unwrap_or_else(|| we.eval(m0.get(k)))
        };
        // Sort a compact copy of write addresses (t u32 words, not 2^a):
        // unique sorted cells become `active`, run lengths give `len`, and
        // prefix sums over active cells give the CSR offsets.
        let mut sorted_w = writes.to_vec();
        sorted_w.sort_unstable();
        let mut active: Vec<u32> = Vec::new();
        let mut len: Vec<u32> = Vec::new();
        let mut off: Vec<u32> = vec![0u32];
        let mut i = 0usize;
        while i < sorted_w.len() {
            let k = sorted_w[i];
            let mut j = i + 1;
            while j < sorted_w.len() && sorted_w[j] == k {
                j += 1;
            }
            active.push(k);
            let cnt = (j - i) as u32;
            len.push(cnt);
            off.push(off[active.len() - 1] + cnt);
            i = j;
        }
        drop(sorted_w);
        let base: Vec<K> = if t >= PAR_THRESHOLD {
            active
                .par_iter()
                .map(|&k| m0_eval(k as usize))
                .collect()
        } else {
            active.iter().map(|&k| m0_eval(k as usize)).collect()
        };
        let mut pos: Vec<u32> = off[..active.len()].to_vec();
        let eval = |w: &u64| we.eval(*w);
        let inc_val: Vec<K> = if t + nk >= PAR_THRESHOLD {
            inc.par_iter().map(eval).collect()
        } else {
            inc.iter().map(eval).collect()
        };
        let mut grp = vec![0u32; t];
        let mut v_avg = vec![K::ZERO; t];
        let mut v_after = vec![K::ZERO; t];
        let mut aval0 = vec![K::ZERO; t * np];
        // Only cells actually written need overrides; all other cells keep
        // the initial `M_0` value (computed on demand, not cloned densely).
        let mut cur: HashMap<usize, K> = HashMap::new();
        for (j, &k_u32) in writes.iter().enumerate() {
            let base_a = j * np;
            for (x, ad) in addrs.iter().enumerate() {
                let a = ad[j] as usize;
                aval0[base_a + x] = cur.get(&a).copied().unwrap_or_else(|| m0_eval(a));
            }
            let k = k_u32 as usize;
            let before = cur.get(&k).copied().unwrap_or_else(|| m0_eval(k));
            let after = before + inc_val[j];
            cur.insert(k, after);
            let ai = active
                .binary_search(&k_u32)
                .expect("every write address is in active");
            let idx = pos[ai] as usize;
            pos[ai] += 1;
            grp[idx] = u32::try_from(j).expect("T fits in u32");
            v_avg[idx] = before;
            v_after[idx] = after;
        }
        (
            WriteLog {
                off,
                active,
                base,
                len,
                grp,
                v_avg,
                v_after,
                sorted_eval,
            },
            aval0,
            inc_val,
        )
    }

    /// `V~(k)` of group `g` for an active cell index.
    #[inline]
    pub(super) fn v_group_active(&self, ai: usize, g: usize) -> K {
        let lo = self.off[ai] as usize;
        let hi = lo + self.len[ai] as usize;
        let g32 = g as u32;
        let idx = self.grp[lo..hi].partition_point(|&c| c < g32);
        if lo + idx < hi && self.grp[lo + idx] == g32 {
            self.v_avg[lo + idx]
        } else if idx == 0 {
            self.base[ai]
        } else {
            self.v_after[lo + idx - 1]
        }
    }

    /// `V~(k)` of group `g` for any cell `k` (untouched cells use `M_0`).
    #[inline]
    fn v_group(&self, k: usize, g: usize, m0: &M0Source<'_>, we: &WordEval) -> K {
        match self.active.binary_search(&(k as u32)) {
            Ok(ai) => self.v_group_active(ai, g),
            Err(_) => self
                .sorted_eval
                .as_ref()
                .and_then(|m| m.get(k as u32))
                .unwrap_or_else(|| we.eval(m0.get(k))),
        }
    }

    /// Bind the low cycle variable of all write segments with challenge `chal`.
    fn bind(&mut self, chal: K) {
        let (c0, c1) = (K::ONE + chal, chal);
        for ai in 0..self.active.len() {
            let lo = self.off[ai] as usize;
            let n_k = self.len[ai] as usize;
            if n_k == 0 {
                continue;
            }
            let mut prev_after = self.base[ai];
            let mut r_idx = 0usize;
            let mut w_idx = 0usize;
            while r_idx < n_k {
                let g0 = self.grp[lo + r_idx];
                let m = g0 >> 1;
                let gl = m << 1;
                let gr = gl | 1;
                let (avg_l, after_l) = if g0 == gl {
                    let a = self.v_avg[lo + r_idx];
                    let f = self.v_after[lo + r_idx];
                    r_idx += 1;
                    (a, f)
                } else {
                    (prev_after, prev_after)
                };
                let (avg_r, after_r) = if r_idx < n_k && self.grp[lo + r_idx] == gr {
                    let a = self.v_avg[lo + r_idx];
                    let f = self.v_after[lo + r_idx];
                    r_idx += 1;
                    (a, f)
                } else {
                    (after_l, after_l)
                };
                self.grp[lo + w_idx] = m;
                self.v_avg[lo + w_idx] = c0 * avg_l + c1 * avg_r;
                self.v_after[lo + w_idx] = after_r;
                prev_after = after_r;
                w_idx += 1;
            }
            self.len[ai] = w_idx as u32;
        }
    }
}

/// Read-only group-value view shared by dense and paged write logs
/// (address-round initialization needs `active` and `v_group_active(ai, 0)`).
#[cfg(feature = "prover")]
pub(super) trait LogGroups {
    fn active(&self) -> &[u32];
    fn v_group_active(&self, ai: usize, g: usize) -> K;
    fn v_group(&self, k: usize, g: usize, m0: &M0Source<'_>, we: &WordEval) -> K;
}

#[cfg(feature = "prover")]
impl LogGroups for WriteLog {
    fn active(&self) -> &[u32] {
        &self.active
    }
    fn v_group_active(&self, ai: usize, g: usize) -> K {
        WriteLog::v_group_active(self, ai, g)
    }
    fn v_group(&self, k: usize, g: usize, m0: &M0Source<'_>, we: &WordEval) -> K {
        WriteLog::v_group(self, k, g, m0, we)
    }
}

/// F-48e.4 slice-3c: paged `WriteLog` for the register-twist cycle rounds.
///
/// The three `T`-linear arrays `grp` (`u32`, 4 B·T), `v_avg` and `v_after`
/// (`K`, 16 B·T each) live as `PagedTable`s in the proof's own
/// `PagingPlan.store` across the cycle rounds and the address rounds (for
/// A == plan.A, the address-round setup consumes `active`/`v_group_active`
/// and drops the log before the address-round loop; for A < plan.A, e.g.
/// register twist A=6 with an A=24 plan, the dense address rounds consume it
/// and drop it on return). They are released when the twist function returns,
/// not before the address rounds. Only `grp_scratch` (4 MiB at T=2^20) stays
/// transiently resident for binary search during the cycle rounds;
/// `v_avg`/`v_after` are accessed by bounded paged reads and never
/// materialised as dense `Vec<K>`s. No 2^A-sized dense `addr_to_ai` table is
/// built either: `active_index` binary-searches the sorted `active` keys.
/// Dense fallback (no plan / test-disable) keeps the original `WriteLog`
/// untouched.
#[cfg(feature = "prover")]
pub(super) struct PagedWriteLog {
    off: Vec<u32>,
    active: Vec<u32>,
    base: Vec<K>,
    len: Vec<u32>,
    grp: zks_paged::PagedTable<u32>,
    v_avg: zks_paged::PagedTable<K>,
    v_after: zks_paged::PagedTable<K>,
    /// Transient binary-search scratch for `grp` (logical length shrinks with
    /// each `bind`); refreshed from the paged table at the start/end of `bind`.
    grp_scratch: Vec<u32>,
    sorted_eval: Option<SortedEval>,
}

#[cfg(feature = "prover")]
impl PagedWriteLog {
    fn new(
        plan: &paged::PagingPlan,
        m0: &M0Source<'_>,
        addrs: &[&[u32]],
        inc: &[u64],
        we: &WordEval,
    ) -> Self {
        let np = addrs.len();
        let writes = addrs[np - 1];
        let t = writes.len();
        let sorted_eval = if matches!(m0, M0Source::Paged(_)) {
            let keys = paged::sorted_unique_addresses(addrs);
            let mut vals = Vec::with_capacity(keys.len());
            paged::for_each_word_in_key_order(m0, &keys, |_, w| vals.push(we.eval(w)));
            Some(SortedEval { keys, vals })
        } else {
            None
        };
        let m0_eval = |k: usize| -> K {
            sorted_eval
                .as_ref()
                .and_then(|m| m.get(k as u32))
                .unwrap_or_else(|| we.eval(m0.get(k)))
        };
        // F-56: build CSR slots in ascending (active-cell, cycle) order and
        // fill the paged `v_avg`/`v_after` tables with sequential bulk stores
        // instead of one locked `set` (and one `active` binary search) per
        // write. Per-cell write order is ascending cycle in both forms, so
        // the values and slots are identical.
        let mut order: Vec<u64> = Vec::with_capacity(t);
        for (j, &k) in writes.iter().enumerate() {
            order.push((u64::from(k) << 32) | (j as u64));
        }
        order.sort_unstable();
        let mut active: Vec<u32> = Vec::new();
        let mut len: Vec<u32> = Vec::new();
        let mut off: Vec<u32> = vec![0u32];
        let mut i = 0usize;
        while i < order.len() {
            let k = (order[i] >> 32) as u32;
            let mut j = i + 1;
            while j < order.len() && (order[j] >> 32) as u32 == k {
                j += 1;
            }
            active.push(k);
            let cnt = (j - i) as u32;
            len.push(cnt);
            off.push(off[active.len() - 1] + cnt);
            i = j;
        }
        let base: Vec<K> = active.iter().map(|&k| m0_eval(k as usize)).collect();

        let grp: zks_paged::PagedTable<u32> =
            paged::checked(plan.store.table(t, "tw-grp"), "tw-grp table");
        let v_avg: zks_paged::PagedTable<K> =
            paged::checked(plan.store.table(t, "tw-v-avg"), "tw-v-avg table");
        let v_after: zks_paged::PagedTable<K> =
            paged::checked(plan.store.table(t, "tw-v-after"), "tw-v-after table");
        let mut grp_scratch = vec![0u32; t];
        const FLUSH: usize = 1 << 14;
        let mut va_buf: Vec<K> = Vec::with_capacity(FLUSH);
        let mut vf_buf: Vec<K> = Vec::with_capacity(FLUSH);
        let mut flush_start = 0usize;
        let mut slot = 0usize;
        let mut cur_ai: Option<usize> = None;
        let mut cur = K::ZERO;
        for &key in &order {
            let k = (key >> 32) as u32;
            let j = (key & 0xffff_ffff) as usize;
            match cur_ai {
                Some(a) if active[a] == k => {}
                _ => {
                    let next = cur_ai.map_or(0, |a| a + 1);
                    debug_assert_eq!(active[next], k);
                    cur = base[next];
                    cur_ai = Some(next);
                }
            }
            let before = cur;
            let after = before + we.eval(inc[j]);
            cur = after;
            grp_scratch[slot] = u32::try_from(j).expect("T fits in u32");
            va_buf.push(before);
            vf_buf.push(after);
            slot += 1;
            if va_buf.len() == FLUSH {
                paged::checked(
                    v_avg.store_range(flush_start, &va_buf),
                    "tw-v-avg store_range",
                );
                paged::checked(
                    v_after.store_range(flush_start, &vf_buf),
                    "tw-v-after store_range",
                );
                flush_start += va_buf.len();
                va_buf.clear();
                vf_buf.clear();
            }
        }
        debug_assert_eq!(slot, t);
        if !va_buf.is_empty() {
            paged::checked(
                v_avg.store_range(flush_start, &va_buf),
                "tw-v-avg store_range",
            );
            paged::checked(
                v_after.store_range(flush_start, &vf_buf),
                "tw-v-after store_range",
            );
        }
        drop(order);
        paged::checked(grp.store_range(0, &grp_scratch), "tw-grp store_range");
        PagedWriteLog {
            off,
            active,
            base,
            len,
            grp,
            v_avg,
            v_after,
            grp_scratch,
            sorted_eval,
        }
    }

    #[inline]
    fn active_index(&self, k: u32) -> Option<usize> {
        self.active.binary_search(&k).ok()
    }

    #[inline]
    fn val_before(&self, k: u32, cur_cell: &[K], m0: &M0Source<'_>, we: &WordEval) -> K {
        match self.active_index(k) {
            Some(ai) => cur_cell[ai],
            None => self
                .sorted_eval
                .as_ref()
                .and_then(|m| m.get(k))
                .unwrap_or_else(|| we.eval(m0.get(k as usize))),
        }
    }

    #[inline]
    fn apply_write(&self, k: u32, inc: K, cur_cell: &mut [K]) {
        if let Some(ai) = self.active_index(k) {
            cur_cell[ai] += inc;
        }
    }

    fn refresh_grp(&mut self) {
        let n = self.grp.len();
        self.grp_scratch.resize(n, 0);
        paged::checked(
            self.grp.load_range(0, &mut self.grp_scratch[..n]),
            "tw-grp load_range",
        );
    }

    /// Fold the low cycle variable of all write segments with challenge `chal`
    /// (same algebra as `WriteLog::bind`, on paged arrays).
    fn bind(&mut self, chal: K) {
        let (c0, c1) = (K::ONE + chal, chal);
        // F-48e.4 slice-3g: compact in bounded chunks with separate input and
        // output buffers, so a hot address with many writes never forces two
        // `n_k`-sized `Vec<K>` allocations. Chunk boundaries never split a
        // `(gl, gr)` pair: if the boundary lands right after an even `gl`,
        // step back so `gl` starts the next chunk with its `gr`. Each chunk
        // shrinks (`done <= cnt`), so cumulative output offset `w_total <=
        // r_start` and storing to `[lo + w_total, ..]` cannot overwrite inputs
        // of later chunks (`[lo + r_end, ..)`).
        const CHUNK: usize = 1 << 14;
        let mut g_in: Vec<u32> = Vec::new();
        let mut av_in: Vec<K> = Vec::new();
        let mut af_in: Vec<K> = Vec::new();
        let mut g_out: Vec<u32> = Vec::new();
        let mut av_out: Vec<K> = Vec::new();
        let mut af_out: Vec<K> = Vec::new();
        for ai in 0..self.active.len() {
            let lo = self.off[ai] as usize;
            let n_k = self.len[ai] as usize;
            if n_k == 0 {
                continue;
            }
            let mut prev_after = self.base[ai];
            let mut w_total = 0usize;
            let mut r_start = 0usize;
            while r_start < n_k {
                let mut r_end = (r_start + CHUNK).min(n_k);
                if r_end < n_k && (self.grp_scratch[lo + r_end - 1] & 1) == 0 {
                    r_end -= 1;
                }
                let cnt = r_end - r_start;
                g_in.clear();
                g_in.extend_from_slice(&self.grp_scratch[lo + r_start..lo + r_end]);
                av_in.resize(cnt, K::ZERO);
                af_in.resize(cnt, K::ZERO);
                paged::checked(
                    self.v_avg.load_range(lo + r_start, &mut av_in[..cnt]),
                    "tw-v-avg load_range",
                );
                paged::checked(
                    self.v_after.load_range(lo + r_start, &mut af_in[..cnt]),
                    "tw-v-after load_range",
                );
                g_out.clear();
                av_out.clear();
                af_out.clear();
                let mut r_idx = 0usize;
                while r_idx < cnt {
                    let m = g_in[r_idx] >> 1;
                    let gl = m << 1;
                    let gr = gl | 1;
                    let (avg_l, after_l) = if g_in[r_idx] == gl {
                        let a = av_in[r_idx];
                        let f = af_in[r_idx];
                        r_idx += 1;
                        (a, f)
                    } else {
                        (prev_after, prev_after)
                    };
                    let (avg_r, after_r) = if r_idx < cnt && g_in[r_idx] == gr {
                        let a = av_in[r_idx];
                        let f = af_in[r_idx];
                        r_idx += 1;
                        (a, f)
                    } else {
                        (after_l, after_l)
                    };
                    g_out.push(m);
                    av_out.push(c0 * avg_l + c1 * avg_r);
                    af_out.push(after_r);
                    prev_after = after_r;
                }
                let done = g_out.len();
                paged::checked(
                    self.grp.store_range(lo + w_total, &g_out),
                    "tw-grp store_range",
                );
                paged::checked(
                    self.v_avg.store_range(lo + w_total, &av_out),
                    "tw-v-avg store_range",
                );
                paged::checked(
                    self.v_after.store_range(lo + w_total, &af_out),
                    "tw-v-after store_range",
                );
                w_total += done;
                r_start = r_end;
            }
            self.len[ai] = w_total as u32;
        }
        self.refresh_grp();
    }

    /// Stream the first cycle round (r=0) directly from the write/current-value
    /// state: no `aval0` (T·np·16 B), no `inc_val` (T·16 B), no T-sized `eq`,
    /// and no full-round `crosses` (F-48e.4 slice-3i: written in bounded chunks
    /// to the proof's shared paged store). Returns the four round evaluations.
    #[allow(clippy::too_many_arguments)]
    fn stream_cycle0(
        &self,
        addrs: &[&[u32]],
        inc: &[u64],
        ie: &WordEval,
        eqc: &SplitEq,
        phis: &[PhiEval],
        beta: &[K],
        ts: &[K],
        m0: &M0Source<'_>,
        np: usize,
        crosses: &zks_paged::PagedTable<K>,
    ) -> [K; 4] {
        let t = addrs[np - 1].len();
        let half = t / 2;
        let p = np - 1;
        let bp = beta[p];
        let t_consts: Vec<(K, K, K, K, K)> = ts[2..]
            .iter()
            .map(|&tv| {
                let (c0, c1) = (K::ONE + tv, tv);
                (c0, c1, c0 * c0, c1 * c1, c0 * c1)
            })
            .collect();
        let mut ev = [K::ZERO; 4];
        let mut cur_cell = self.base.clone();
        const CHUNK: usize = 1 << 14;
        let mut cx = Vec::with_capacity(CHUNK * np);
        let mut vl = vec![K::ZERO; np];
        let mut vr = vec![K::ZERO; np];
        let mut start = 0usize;
        while start < half {
            let end = (start + CHUNK).min(half);
            cx.clear();
            for m in start..end {
                let (gl, gr) = (2 * m, 2 * m + 1);
                let (eql, eqr) = (eqc.at(gl), eqc.at(gr));
                let (il, ir) = (ie.eval(inc[gl]), ie.eval(inc[gr]));
                let (w_l, w_r) = (addrs[p][gl], addrs[p][gr]);
                for x in 0..np {
                    vl[x] = self.val_before(addrs[x][gl], &cur_cell, m0, ie);
                }
                self.apply_write(w_l, il, &mut cur_cell);
                for x in 0..np {
                    vr[x] = self.val_before(addrs[x][gr], &cur_cell, m0, ie);
                }
                self.apply_write(w_r, ir, &mut cur_cell);
                let (mut al_sum, mut ar_sum, mut ac_sum) = (K::ZERO, K::ZERO, K::ZERO);
                let (mut bl_sum, mut br_sum) = (K::ZERO, K::ZERO);
                for x in 0..np {
                    let (k_l, k_r) = (addrs[x][gl], addrs[x][gr]);
                    let mut cross = vl[x] + vr[x];
                    if k_l == w_l {
                        cross += il;
                    }
                    if k_r == w_l {
                        cross += il;
                    }
                    cx.push(cross);
                    let bx = beta[x];
                    al_sum += bx * vl[x];
                    ar_sum += bx * vr[x];
                    ac_sum += bx * cross;
                    bl_sum += bx * phis[x].eval(k_l as usize);
                    br_sum += bx * phis[x].eval(k_r as usize);
                }
                ev[0] += eql * (al_sum + bl_sum + bp * il);
                ev[1] += eqr * (ar_sum + br_sum + bp * ir);
                for (slot, &(c0, c1, c00, c11, c01)) in ev[2..].iter_mut().zip(&t_consts) {
                    let eq_t = c0 * eql + c1 * eqr;
                    let a_t = c00 * al_sum + c11 * ar_sum + c01 * ac_sum;
                    let b_t = c0 * bl_sum + c1 * br_sum;
                    let i_t = bp * (c0 * il + c1 * ir);
                    *slot += eq_t * (a_t + b_t + i_t);
                }
            }
            paged::checked(
                crosses.store_range(start * np, &cx),
                "tw-crosses store_range",
            );
            start = end;
        }
        ev
    }

    /// Fold r=0 into the r=1 paged CSR view by streaming `Val~` again (no
    /// `aval0` and no dense `crosses`/`eq`/`inc`/`aval`/CSR arrays).
    #[allow(clippy::too_many_arguments)]
    fn stream_cycle0_bind(
        &self,
        addrs: &[&[u32]],
        inc: &[u64],
        ie: &WordEval,
        eqc: &SplitEq,
        m0: &M0Source<'_>,
        np: usize,
        plan: &paged::PagingPlan,
        crosses: &zks_paged::PagedTable<K>,
        chal: K,
    ) -> PagedCsrView {
        let t = addrs[np - 1].len();
        let half = t / 2;
        let p = np - 1;
        let (c0, c1) = (K::ONE + chal, chal);
        let eq: zks_paged::PagedTable<K> =
            paged::checked(plan.store.table(half, "tw-rv-eq"), "tw-rv-eq table");
        let inc_t: zks_paged::PagedTable<K> =
            paged::checked(plan.store.table(half, "tw-rv-inc"), "tw-rv-inc table");
        let aval: zks_paged::PagedTable<K> = paged::checked(
            plan.store.table(half * np, "tw-rv-aval"),
            "tw-rv-aval table",
        );
        const CHUNK: usize = 1 << 14;
        let mut cur_cell = self.base.clone();
        let mut cx = Vec::with_capacity(CHUNK * np);
        let mut eq_v = Vec::with_capacity(CHUNK);
        let mut inc_v = Vec::with_capacity(CHUNK);
        let mut av = Vec::with_capacity(CHUNK * np);
        let mut vl = vec![K::ZERO; np];
        let mut vr = vec![K::ZERO; np];
        let (c00, c11, c01) = (c0 * c0, c1 * c1, c0 * c1);
        let mut start = 0usize;
        while start < half {
            let end = (start + CHUNK).min(half);
            let cnt = end - start;
            cx.resize(cnt * np, K::ZERO);
            paged::checked(
                crosses.load_range(start * np, &mut cx),
                "tw-crosses load_range",
            );
            eq_v.clear();
            inc_v.clear();
            av.clear();
            for m in start..end {
                let (gl, gr) = (2 * m, 2 * m + 1);
                let (il, ir) = (ie.eval(inc[gl]), ie.eval(inc[gr]));
                eq_v.push(c0 * eqc.at(gl) + c1 * eqc.at(gr));
                inc_v.push(c0 * il + c1 * ir);
                for x in 0..np {
                    vl[x] = self.val_before(addrs[x][gl], &cur_cell, m0, ie);
                }
                self.apply_write(addrs[p][gl], il, &mut cur_cell);
                for x in 0..np {
                    vr[x] = self.val_before(addrs[x][gr], &cur_cell, m0, ie);
                }
                self.apply_write(addrs[p][gr], ir, &mut cur_cell);
                for x in 0..np {
                    let i = (m - start) * np + x;
                    av.push(c00 * vl[x] + c11 * vr[x] + c01 * cx[i]);
                }
            }
            paged::checked(eq.store_range(start, &eq_v), "tw-rv-eq store_range");
            paged::checked(inc_t.store_range(start, &inc_v), "tw-rv-inc store_range");
            paged::checked(aval.store_range(start * np, &av), "tw-rv-aval store_range");
            start = end;
        }
        let (off, keys, vals, key_base) = paged_bind_csr(
            plan,
            half,
            np,
            "tw-rv",
            |m0, m1, x| {
                (m0..m1)
                    .map(|m| {
                        merged_len(
                            &addrs[x][2 * m..2 * m + 1],
                            &addrs[x][2 * m + 1..2 * m + 2],
                        )
                    })
                    .collect()
            },
            |m0, m1, x, local_off, ks, vs| {
                for j in 0..m1 - m0 {
                    let m = m0 + j;
                    let (a, b) = (local_off[j] as usize, local_off[j + 1] as usize);
                    merge_into(
                        &addrs[x][2 * m..2 * m + 1],
                        None,
                        &addrs[x][2 * m + 1..2 * m + 2],
                        None,
                        c0,
                        c1,
                        &mut ks[a..b],
                        &mut vs[a..b],
                    );
                }
            },
        );
        PagedCsrView {
            g: half,
            np,
            eq,
            inc: inc_t,
            aval,
            off,
            keys,
            vals,
            key_base,
        }
    }
}

#[cfg(feature = "prover")]
impl LogGroups for PagedWriteLog {
    fn active(&self) -> &[u32] {
        &self.active
    }
    fn v_group_active(&self, ai: usize, g: usize) -> K {
        let lo = self.off[ai] as usize;
        let hi = lo + self.len[ai] as usize;
        let g32 = g as u32;
        let idx = self.grp_scratch[lo..hi].partition_point(|&c| c < g32);
        if lo + idx < hi && self.grp_scratch[lo + idx] == g32 {
            paged::checked(self.v_avg.get(lo + idx), "tw-v-avg get")
        } else if idx == 0 {
            self.base[ai]
        } else {
            paged::checked(self.v_after.get(lo + idx - 1), "tw-v-after get")
        }
    }
    fn v_group(&self, k: usize, g: usize, m0: &M0Source<'_>, we: &WordEval) -> K {
        match self.active.binary_search(&(k as u32)) {
            Ok(ai) => LogGroups::v_group_active(self, ai, g),
            Err(_) => self
                .sorted_eval
                .as_ref()
                .and_then(|m| m.get(k as u32))
                .unwrap_or_else(|| we.eval(m0.get(k))),
        }
    }
}

/// F-48e.4 slice-3i: paged counterpart of `RwView::Csr` for the paged cycle
/// rounds. Every group array and CSR list lives in the proof's single shared
/// `BlockStore`, so neither `crosses` nor `eq`/`inc`/`aval`/CSR arrays are
/// materialised densely at any round.
struct PagedCsrView {
    /// Number of bound cycle groups.
    g: usize,
    np: usize,
    eq: zks_paged::PagedTable<K>,
    inc: zks_paged::PagedTable<K>,
    aval: zks_paged::PagedTable<K>,
    /// Flat `[np][g+1]` prefix sums; access `x` starts at `x * (g + 1)`.
    off: zks_paged::PagedTable<u32>,
    /// Concatenated per-access CSR keys/vals; access `x` starts at `key_base[x]`.
    keys: zks_paged::PagedTable<u32>,
    vals: zks_paged::PagedTable<K>,
    key_base: Vec<usize>,
}

/// Rebuild a halved CSR view into fresh paged `off`/`keys`/`vals` tables using
/// bounded pair chunks. `chunk_lens(m0, m1, x)` returns the new group lengths
/// for pairs `[m0, m1)` of access `x`; `fill_chunk(m0, m1, x, local_off, ks, vs)`
/// fills the corresponding key/value slice (`local_off[j]..local_off[j+1]` is
/// pair `m0 + j`).
#[allow(clippy::too_many_arguments)]
fn paged_bind_csr(
    plan: &paged::PagingPlan,
    half: usize,
    np: usize,
    tag: &str,
    mut chunk_lens: impl FnMut(usize, usize, usize) -> Vec<usize>,
    mut fill_chunk: impl FnMut(usize, usize, usize, &[u32], &mut [u32], &mut [K]),
) -> (
    zks_paged::PagedTable<u32>,
    zks_paged::PagedTable<u32>,
    zks_paged::PagedTable<K>,
    Vec<usize>,
) {
    let off_t: zks_paged::PagedTable<u32> = paged::checked(
        plan.store.table(np * (half + 1), &format!("tw-{tag}-off")),
        "tw-rv-off table",
    );
    const OFF_CHUNK: usize = 1 << 12;
    let mut totals = Vec::with_capacity(np);
    for x in 0..np {
        let mut acc = 0usize;
        let mut m0 = 0usize;
        while m0 < half {
            let m1 = (m0 + OFF_CHUNK).min(half);
            let lens = chunk_lens(m0, m1, x);
            debug_assert_eq!(lens.len(), m1 - m0);
            let mut buf = Vec::with_capacity(m1 - m0);
            for &len in &lens {
                acc += len;
                buf.push(acc as u32);
            }
            paged::checked(
                off_t.store_range(x * (half + 1) + m0 + 1, &buf),
                "tw-rv-off store_range",
            );
            m0 = m1;
        }
        totals.push(acc);
    }
    let mut key_base = Vec::with_capacity(np + 1);
    let mut total = 0usize;
    for &t in &totals {
        key_base.push(total);
        total += t;
    }
    key_base.push(total);
    let keys: zks_paged::PagedTable<u32> = paged::checked(
        plan.store.table(total, &format!("tw-{tag}-keys")),
        "tw-rv-keys table",
    );
    let vals: zks_paged::PagedTable<K> = paged::checked(
        plan.store.table(total, &format!("tw-{tag}-vals")),
        "tw-rv-vals table",
    );
    const FILL_CHUNK: usize = 1 << 10;
    for x in 0..np {
        let mut m0 = 0usize;
        while m0 < half {
            let m1 = (m0 + FILL_CHUNK).min(half);
            let mut ob = vec![0u32; m1 - m0 + 1];
            paged::checked(
                off_t.load_range(x * (half + 1) + m0, &mut ob),
                "tw-rv-off load_range",
            );
            let base_off = ob[0] as usize;
            for v in &mut ob {
                *v -= base_off as u32;
            }
            let sz = ob[m1 - m0] as usize;
            if sz > 0 {
                let mut ks = vec![0u32; sz];
                let mut vs = vec![K::ZERO; sz];
                fill_chunk(m0, m1, x, &ob, &mut ks, &mut vs);
                paged::checked(
                    keys.store_range(key_base[x] + base_off, &ks),
                    "tw-rv-keys store_range",
                );
                paged::checked(
                    vals.store_range(key_base[x] + base_off, &vs),
                    "tw-rv-vals store_range",
                );
            }
            m0 = m1;
        }
    }
    (off_t, keys, vals, key_base)
}

impl PagedCsrView {
    /// Evaluate one cycle round in bounded pair chunks, streaming `crosses`
    /// into the shared paged store and returning the four sum-check evals.
    #[allow(clippy::too_many_arguments)]
    fn eval_round(
        &self,
        log: &PagedWriteLog,
        m0: &M0Source<'_>,
        ie: &WordEval,
        phis: &[PhiEval],
        beta: &[K],
        ts: &[K],
        crosses: &zks_paged::PagedTable<K>,
    ) -> [K; 4] {
        const CHUNK: usize = 1 << 12;
        let np = self.np;
        let p = np - 1;
        let bp = beta[p];
        let t_consts: Vec<(K, K, K, K, K)> = ts[2..]
            .iter()
            .map(|&tv| {
                let (c0, c1) = (K::ONE + tv, tv);
                (c0, c1, c0 * c0, c1 * c1, c0 * c1)
            })
            .collect();
        let ranges: Vec<(usize, usize)> = (0..self.g / 2)
            .step_by(CHUNK)
            .map(|start| (start, (start + CHUNK).min(self.g / 2)))
            .collect();
        let add4 = |mut a: [K; 4], b: [K; 4]| {
            for (x, y) in a.iter_mut().zip(b) {
                *x += y;
            }
            a
        };
        // F-56: run the paged scan sequentially. Every chunk load/store and
        // every `LogGroups::v_group` lookup takes the shared `BlockStore`
        // lock, so rayon parallelism here serialized on that lock and
        // measurably slowed the default-thread path (batch eval 2.0s -> 5.4s
        // single vs default threads). Sequential is faster and deterministic.
        ranges
            .into_iter()
            .map(|(start, end)| {
                let (g0, g1) = (2 * start, 2 * end);
                let mut eq_buf = vec![K::ZERO; g1 - g0];
                let mut inc_buf = vec![K::ZERO; g1 - g0];
                let mut aval_buf = vec![K::ZERO; (g1 - g0) * np];
                paged::checked(self.eq.load_range(g0, &mut eq_buf), "tw-rv-eq load_range");
                paged::checked(
                    self.inc.load_range(g0, &mut inc_buf),
                    "tw-rv-inc load_range",
                );
                paged::checked(
                    self.aval.load_range(g0 * np, &mut aval_buf),
                    "tw-rv-aval load_range",
                );
                struct XChunk {
                    ob: Vec<u32>,
                    ks: Vec<u32>,
                    vs: Vec<K>,
                }
                let mut xs = Vec::with_capacity(np);
                for x in 0..np {
                    let mut ob = vec![0u32; g1 - g0 + 1];
                    paged::checked(
                        self.off.load_range(x * (self.g + 1) + g0, &mut ob),
                        "tw-rv-off load_range",
                    );
                    let lo = self.key_base[x] + ob[0] as usize;
                    let hi = self.key_base[x] + ob[g1 - g0] as usize;
                    let mut ks = vec![0u32; hi - lo];
                    let mut vs = vec![K::ZERO; hi - lo];
                    if hi > lo {
                        paged::checked(self.keys.load_range(lo, &mut ks), "tw-rv-keys load_range");
                        paged::checked(self.vals.load_range(lo, &mut vs), "tw-rv-vals load_range");
                    }
                    let base = ob[0];
                    for v in &mut ob {
                        *v -= base;
                    }
                    xs.push(XChunk { ob, ks, vs });
                }
                let mut cx = vec![K::ZERO; (end - start) * np];
                let mut ev = [K::ZERO; 4];
                for m in start..end {
                    let j = m - start;
                    let (eql, eqr) = (eq_buf[2 * j], eq_buf[2 * j + 1]);
                    let (il, ir) = (inc_buf[2 * j], inc_buf[2 * j + 1]);
                    let (gl, gr) = (2 * m, 2 * m + 1);
                    let (mut al_sum, mut ar_sum, mut ac_sum) = (K::ZERO, K::ZERO, K::ZERO);
                    let (mut bl_sum, mut br_sum) = (K::ZERO, K::ZERO);
                    let (mut sl, mut sr) = (K::ZERO, K::ZERO);
                    for x in 0..np {
                        let xc = &xs[x];
                        let (lo, mid, hi) = (
                            xc.ob[2 * j] as usize,
                            xc.ob[2 * j + 1] as usize,
                            xc.ob[2 * j + 2] as usize,
                        );
                        let mut cross = K::ZERO;
                        let (mut bl_x, mut br_x) = (K::ZERO, K::ZERO);
                        for i in lo..mid {
                            let k = xc.ks[i];
                            let v = xc.vs[i];
                            cross += v * LogGroups::v_group(log, k as usize, gr, m0, ie);
                            bl_x += v * phis[x].eval(k as usize);
                            if x == p {
                                sl += v;
                            }
                        }
                        for i in mid..hi {
                            let k = xc.ks[i];
                            let v = xc.vs[i];
                            cross += v * LogGroups::v_group(log, k as usize, gl, m0, ie);
                            br_x += v * phis[x].eval(k as usize);
                            if x == p {
                                sr += v;
                            }
                        }
                        cx[j * np + x] = cross;
                        let bx = beta[x];
                        al_sum += bx * aval_buf[2 * j * np + x];
                        ar_sum += bx * aval_buf[(2 * j + 1) * np + x];
                        ac_sum += bx * cross;
                        bl_sum += bx * bl_x;
                        br_sum += bx * br_x;
                    }
                    ev[0] += eql * (al_sum + bl_sum + bp * il * sl);
                    ev[1] += eqr * (ar_sum + br_sum + bp * ir * sr);
                    for (slot, &(c0, c1, c00, c11, c01)) in ev[2..].iter_mut().zip(&t_consts) {
                        let eq_t = c0 * eql + c1 * eqr;
                        let a_t = c00 * al_sum + c11 * ar_sum + c01 * ac_sum;
                        let b_t = c0 * bl_sum + c1 * br_sum;
                        let i_t = bp * (c0 * il + c1 * ir) * (c0 * sl + c1 * sr);
                        *slot += eq_t * (a_t + b_t + i_t);
                    }
                }
                paged::checked(
                    crosses.store_range(start * np, &cx),
                    "tw-crosses store_range",
                );
                ev
            })
            .fold([K::ZERO; 4], |a, b| add4(a, b))
    }

    /// Bind `crosses` with `chal`, folding `eq`/`inc`/`aval` in place and
    /// rebuilding the halved CSR tables in bounded chunks.
    fn bind(
        &mut self,
        plan: &paged::PagingPlan,
        crosses: &zks_paged::PagedTable<K>,
        chal: K,
    ) {
        let full = self.g;
        let half = full / 2;
        let np = self.np;
        let (c0, c1) = (K::ONE + chal, chal);
        let (c00, c11, c01) = (c0 * c0, c1 * c1, c0 * c1);
        const CHUNK: usize = 1 << 12;
        let mut start = 0usize;
        while start < half {
            let end = (start + CHUNK).min(half);
            let (g0, g1) = (2 * start, 2 * end);
            let mut eq_in = vec![K::ZERO; g1 - g0];
            let mut inc_in = vec![K::ZERO; g1 - g0];
            let mut av_in = vec![K::ZERO; (g1 - g0) * np];
            let mut cx = vec![K::ZERO; (end - start) * np];
            paged::checked(self.eq.load_range(g0, &mut eq_in), "tw-rv-eq load_range");
            paged::checked(self.inc.load_range(g0, &mut inc_in), "tw-rv-inc load_range");
            paged::checked(
                self.aval.load_range(g0 * np, &mut av_in),
                "tw-rv-aval load_range",
            );
            paged::checked(
                crosses.load_range(start * np, &mut cx),
                "tw-crosses load_range",
            );
            let mut eq_out = Vec::with_capacity(end - start);
            let mut inc_out = Vec::with_capacity(end - start);
            let mut av_out = Vec::with_capacity((end - start) * np);
            for m in start..end {
                let j = m - start;
                eq_out.push(c0 * eq_in[2 * j] + c1 * eq_in[2 * j + 1]);
                inc_out.push(c0 * inc_in[2 * j] + c1 * inc_in[2 * j + 1]);
                for x in 0..np {
                    av_out.push(
                        c00 * av_in[2 * j * np + x]
                            + c11 * av_in[(2 * j + 1) * np + x]
                            + c01 * cx[j * np + x],
                    );
                }
            }
            paged::checked(
                self.eq.store_range(start, &eq_out),
                "tw-rv-eq store_range",
            );
            paged::checked(
                self.inc.store_range(start, &inc_out),
                "tw-rv-inc store_range",
            );
            paged::checked(
                self.aval.store_range(start * np, &av_out),
                "tw-rv-aval store_range",
            );
            start = end;
        }
        let old_g = self.g;
        let old_off = self.off.clone();
        let old_keys = self.keys.clone();
        let old_vals = self.vals.clone();
        let old_key_base = self.key_base.clone();
        let (new_off, new_keys, new_vals, new_key_base) = paged_bind_csr(
            plan,
            half,
            np,
            "tw-rv",
            |m0, m1, x| {
                let (g0, g1) = (2 * m0, 2 * m1);
                let mut ob = vec![0u32; g1 - g0 + 1];
                paged::checked(
                    old_off.load_range(x * (old_g + 1) + g0, &mut ob),
                    "tw-rv-off load_range",
                );
                let lo = old_key_base[x] + ob[0] as usize;
                let hi = old_key_base[x] + ob[g1 - g0] as usize;
                let mut ks = vec![0u32; hi - lo];
                if hi > lo {
                    paged::checked(
                        old_keys.load_range(lo, &mut ks),
                        "tw-rv-keys load_range",
                    );
                }
                let base = ob[0];
                (0..m1 - m0)
                    .map(|j| {
                        let (a, b, c) = (
                            (ob[2 * j] - base) as usize,
                            (ob[2 * j + 1] - base) as usize,
                            (ob[2 * j + 2] - base) as usize,
                        );
                        merged_len(&ks[a..b], &ks[b..c])
                    })
                    .collect()
            },
            |m0, m1, x, local_off, out_ks, out_vs| {
                let (g0, g1) = (2 * m0, 2 * m1);
                let mut ob = vec![0u32; g1 - g0 + 1];
                paged::checked(
                    old_off.load_range(x * (old_g + 1) + g0, &mut ob),
                    "tw-rv-off load_range",
                );
                let lo = old_key_base[x] + ob[0] as usize;
                let hi = old_key_base[x] + ob[g1 - g0] as usize;
                let mut ks = vec![0u32; hi - lo];
                let mut vs = vec![K::ZERO; hi - lo];
                if hi > lo {
                    paged::checked(
                        old_keys.load_range(lo, &mut ks),
                        "tw-rv-keys load_range",
                    );
                    paged::checked(
                        old_vals.load_range(lo, &mut vs),
                        "tw-rv-vals load_range",
                    );
                }
                let base = ob[0];
                for j in 0..m1 - m0 {
                    let (a, b, c) = (
                        (ob[2 * j] - base) as usize,
                        (ob[2 * j + 1] - base) as usize,
                        (ob[2 * j + 2] - base) as usize,
                    );
                    let (na, nb) = (local_off[j] as usize, local_off[j + 1] as usize);
                    merge_into(
                        &ks[a..b],
                        Some(&vs[a..b]),
                        &ks[b..c],
                        Some(&vs[b..c]),
                        c0,
                        c1,
                        &mut out_ks[na..nb],
                        &mut out_vs[na..nb],
                    );
                }
            },
        );
        self.g = half;
        self.off = new_off;
        self.keys = new_keys;
        self.vals = new_vals;
        self.key_base = new_key_base;
    }

    /// Test-only dense dump of every array for element-for-element comparison
    /// against the dense `RwView::Csr` path.
    #[cfg(test)]
    fn to_dense(&self) -> RwView<'static> {
        let mut eq = vec![K::ZERO; self.g];
        let mut inc = vec![K::ZERO; self.g];
        let mut aval = vec![K::ZERO; self.g * self.np];
        paged::checked(self.eq.load_range(0, &mut eq), "tw-rv-eq load_range");
        paged::checked(self.inc.load_range(0, &mut inc), "tw-rv-inc load_range");
        paged::checked(
            self.aval.load_range(0, &mut aval),
            "tw-rv-aval load_range",
        );
        let mut off = Vec::with_capacity(self.np);
        let mut keys = Vec::with_capacity(self.np);
        let mut vals = Vec::with_capacity(self.np);
        for x in 0..self.np {
            let mut o = vec![0u32; self.g + 1];
            paged::checked(
                self.off.load_range(x * (self.g + 1), &mut o),
                "tw-rv-off load_range",
            );
            let lo = self.key_base[x];
            let len = o[self.g] as usize;
            let mut ks = vec![0u32; len];
            let mut vs = vec![K::ZERO; len];
            if len > 0 {
                paged::checked(self.keys.load_range(lo, &mut ks), "tw-rv-keys load_range");
                paged::checked(self.vals.load_range(lo, &mut vs), "tw-rv-vals load_range");
            }
            off.push(o.into_iter().map(|v| v as usize).collect());
            keys.push(ks);
            vals.push(vs);
        }
        RwView::Csr {
            eq,
            inc,
            aval,
            off,
            keys,
            vals,
        }
    }

    /// Materialise the final single-group view for the address rounds and
    /// release every paged view table.
    fn finalize(self) -> RwView<'static> {
        assert_eq!(self.g, 1, "PagedCsrView::finalize expects one group");
        let mut eq = [K::ZERO; 1];
        let mut inc = [K::ZERO; 1];
        let mut aval = vec![K::ZERO; self.np];
        paged::checked(self.eq.load_range(0, &mut eq), "tw-rv-eq load_range");
        paged::checked(self.inc.load_range(0, &mut inc), "tw-rv-inc load_range");
        paged::checked(self.aval.load_range(0, &mut aval), "tw-rv-aval load_range");
        let np = self.np;
        let mut off = Vec::with_capacity(np);
        let mut keys = Vec::with_capacity(np);
        let mut vals = Vec::with_capacity(np);
        for x in 0..np {
            let mut o = [0u32; 2];
            paged::checked(
                self.off.load_range(x * 2, &mut o),
                "tw-rv-off load_range",
            );
            let mut ks = vec![0u32; o[1] as usize];
            let mut vs = vec![K::ZERO; o[1] as usize];
            let lo = self.key_base[x];
            if o[1] > 0 {
                paged::checked(
                    self.keys.load_range(lo, &mut ks),
                    "tw-rv-keys load_range",
                );
                paged::checked(
                    self.vals.load_range(lo, &mut vs),
                    "tw-rv-vals load_range",
                );
            }
            off.push(vec![o[0] as usize, o[1] as usize]);
            keys.push(ks);
            vals.push(vs);
        }
        RwView::Csr {
            eq: eq.to_vec(),
            inc: inc.to_vec(),
            aval,
            off,
            keys,
            vals,
        }
    }
}

/// The remaining cycle groups of the rw sum-check.
pub(super) enum RwView<'a> {
    /// Before the first binding: one group per cycle, read from the
    /// per-cycle data.
    Cycles {
        addrs: &'a [&'a [u32]],
        inc_val: Vec<K>,
        aval0: Vec<K>,
        eqc: SplitEq,
    },
    /// Bound groups: per group `eq`, `inc`, `A_x` (`aval[g * (p+1) +
    /// x]`), and per access a CSR list of `(address, ra)` sorted by
    /// address.
    Csr {
        eq: Vec<K>,
        inc: Vec<K>,
        aval: Vec<K>,
        off: Vec<Vec<usize>>,
        keys: Vec<Vec<u32>>,
        vals: Vec<Vec<K>>,
    },
}

impl RwView<'_> {
    fn len(&self) -> usize {
        match self {
            RwView::Cycles { inc_val, .. } => inc_val.len(),
            RwView::Csr { eq, .. } => eq.len(),
        }
    }

    #[inline]
    pub(super) fn eq(&self, g: usize) -> K {
        match self {
            RwView::Cycles { eqc, .. } => eqc.at(g),
            RwView::Csr { eq, .. } => eq[g],
        }
    }

    #[inline]
    pub(super) fn inc(&self, g: usize) -> K {
        match self {
            RwView::Cycles { inc_val, .. } => inc_val[g],
            RwView::Csr { inc, .. } => inc[g],
        }
    }

    #[inline]
    fn aval(&self, g: usize, x: usize, np: usize) -> K {
        match self {
            RwView::Cycles { aval0, .. } => aval0[g * np + x],
            RwView::Csr { aval, .. } => aval[g * np + x],
        }
    }

    /// Support of group `g`, access `x`: keys and values (`None`: all
    /// values are one).
    #[inline]
    pub(super) fn entries(&self, g: usize, x: usize) -> (&[u32], Option<&[K]>) {
        match self {
            RwView::Cycles { addrs, .. } => (&addrs[x][g..g + 1], None),
            RwView::Csr {
                off, keys, vals, ..
            } => {
                let (lo, hi) = (off[x][g], off[x][g + 1]);
                (&keys[x][lo..hi], Some(&vals[x][lo..hi]))
            }
        }
    }
}

#[inline]
pub(super) fn entry_val(vals: Option<&[K]>, i: usize) -> K {
    vals.map_or(K::ONE, |v| v[i])
}

/// Number of distinct keys in two sorted lists.
fn merged_len(l: &[u32], r: &[u32]) -> usize {
    let (mut i, mut j, mut c) = (0, 0, 0);
    while i < l.len() && j < r.len() {
        match l[i].cmp(&r[j]) {
            core::cmp::Ordering::Less => i += 1,
            core::cmp::Ordering::Greater => j += 1,
            core::cmp::Ordering::Equal => {
                i += 1;
                j += 1;
            }
        }
        c += 1;
    }
    c + (l.len() - i) + (r.len() - j)
}

/// Merge two sorted `(address, value)` lists with coefficients into
/// `keys`/`vals` (exactly `merged_len` slots).
#[allow(clippy::too_many_arguments)]
fn merge_into(
    lk: &[u32],
    lv: Option<&[K]>,
    rk: &[u32],
    rv: Option<&[K]>,
    c0: K,
    c1: K,
    keys: &mut [u32],
    vals: &mut [K],
) {
    let (mut i, mut j, mut o) = (0, 0, 0);
    while i < lk.len() || j < rk.len() {
        let take_l = j >= rk.len() || (i < lk.len() && lk[i] <= rk[j]);
        let take_r = i >= lk.len() || (j < rk.len() && rk[j] <= lk[i]);
        let mut v = K::ZERO;
        let k = if take_l { lk[i] } else { rk[j] };
        if take_l {
            v += c0 * entry_val(lv, i);
            i += 1;
        }
        if take_r {
            v += c1 * entry_val(rv, j);
            j += 1;
        }
        keys[o] = k;
        vals[o] = v;
        o += 1;
    }
    debug_assert_eq!(o, keys.len());
}

/// Pairs per parallel work item when building the next CSR view.
const BIND_CHUNK: usize = 1 << 10;

/// Bind the sibling groups of `view` at `chal` into the next CSR view.
fn rw_bind(view: &RwView<'_>, crosses: &[K], np: usize, chal: K) -> RwView<'static> {
    let half = view.len() / 2;
    let (c0, c1) = (K::ONE + chal, chal);
    let par = view.len() >= PAR_THRESHOLD;
    let mut eq = vec![K::ZERO; half];
    let mut inc = vec![K::ZERO; half];
    let mut aval = vec![K::ZERO; half * np];
    let scal = |(m, (e, (ic, av))): (usize, (&mut K, (&mut K, &mut [K])))| {
        *e = c0 * view.eq(2 * m) + c1 * view.eq(2 * m + 1);
        *ic = c0 * view.inc(2 * m) + c1 * view.inc(2 * m + 1);
        for (x, slot) in av.iter_mut().enumerate() {
            *slot = c0 * c0 * view.aval(2 * m, x, np)
                + c1 * c1 * view.aval(2 * m + 1, x, np)
                + c0 * c1 * crosses[m * np + x];
        }
    };
    if par {
        eq.par_iter_mut()
            .zip(inc.par_iter_mut().zip(aval.par_chunks_mut(np)))
            .enumerate()
            .for_each(scal);
    } else {
        eq.iter_mut()
            .zip(inc.iter_mut().zip(aval.chunks_mut(np)))
            .enumerate()
            .for_each(scal);
    }
    let (mut offs, mut keys_all, mut vals_all) = (Vec::new(), Vec::new(), Vec::new());
    for x in 0..np {
        // Exact sizes first, then fill disjoint chunks in parallel.
        let mut off = vec![0usize; half + 1];
        let count = |(m, c): (usize, &mut usize)| {
            *c = merged_len(view.entries(2 * m, x).0, view.entries(2 * m + 1, x).0);
        };
        if par {
            off[1..].par_iter_mut().enumerate().for_each(count);
        } else {
            off[1..].iter_mut().enumerate().for_each(count);
        }
        for m in 0..half {
            off[m + 1] += off[m];
        }
        let total = off[half];
        let mut keys = vec![0u32; total];
        let mut vals = vec![K::ZERO; total];
        let mut pieces: Vec<(usize, &mut [u32], &mut [K])> = Vec::new();
        let (mut krest, mut vrest) = (&mut keys[..], &mut vals[..]);
        let mut m0 = 0;
        while m0 < half {
            let m1 = (m0 + BIND_CHUNK).min(half);
            let sz = off[m1] - off[m0];
            let (kh, kt) = krest.split_at_mut(sz);
            let (vh, vt) = vrest.split_at_mut(sz);
            pieces.push((m0, kh, vh));
            krest = kt;
            vrest = vt;
            m0 = m1;
        }
        let fill = |(m0, ks, vs): (usize, &mut [u32], &mut [K])| {
            let m1 = (m0 + BIND_CHUNK).min(half);
            let base = off[m0];
            for m in m0..m1 {
                let (lk, lv) = view.entries(2 * m, x);
                let (rk, rv) = view.entries(2 * m + 1, x);
                let (a, b) = (off[m] - base, off[m + 1] - base);
                merge_into(lk, lv, rk, rv, c0, c1, &mut ks[a..b], &mut vs[a..b]);
            }
        };
        if par {
            pieces.into_par_iter().for_each(fill);
        } else {
            pieces.into_iter().for_each(fill);
        }
        offs.push(off);
        keys_all.push(keys);
        vals_all.push(vals);
    }
    RwView::Csr {
        eq,
        inc,
        aval,
        off: offs,
        keys: keys_all,
        vals: vals_all,
    }
}

#[cfg(feature = "prover")]
#[allow(clippy::type_complexity)]
fn bind_csr(
    half: usize,
    np: usize,
    par: bool,
    len_of: impl Fn(usize, usize) -> usize + Sync,
    fill: impl Fn(usize, usize, &mut [u32], &mut [K]) + Sync,
) -> (Vec<Vec<usize>>, Vec<Vec<u32>>, Vec<Vec<K>>) {
    let (mut offs, mut keys_all, mut vals_all) = (Vec::new(), Vec::new(), Vec::new());
    for x in 0..np {
        let mut off = vec![0usize; half + 1];
        let count = |(m, c): (usize, &mut usize)| {
            *c = len_of(m, x);
        };
        if par {
            off[1..].par_iter_mut().enumerate().for_each(count);
        } else {
            off[1..].iter_mut().enumerate().for_each(count);
        }
        for m in 0..half {
            off[m + 1] += off[m];
        }
        let total = off[half];
        let mut keys = vec![0u32; total];
        let mut vals = vec![K::ZERO; total];
        let mut pieces: Vec<(usize, &mut [u32], &mut [K])> = Vec::new();
        let (mut krest, mut vrest) = (&mut keys[..], &mut vals[..]);
        let mut m0 = 0;
        while m0 < half {
            let m1 = (m0 + BIND_CHUNK).min(half);
            let sz = off[m1] - off[m0];
            let (kh, kt) = krest.split_at_mut(sz);
            let (vh, vt) = vrest.split_at_mut(sz);
            pieces.push((m0, kh, vh));
            krest = kt;
            vrest = vt;
            m0 = m1;
        }
        let piece_fill = |(m0, ks, vs): (usize, &mut [u32], &mut [K])| {
            let m1 = (m0 + BIND_CHUNK).min(half);
            let base = off[m0];
            for m in m0..m1 {
                let (a, b) = (off[m] - base, off[m + 1] - base);
                fill(m, x, &mut ks[a..b], &mut vs[a..b]);
            }
        };
        if par {
            pieces.into_par_iter().for_each(piece_fill);
        } else {
            pieces.into_iter().for_each(piece_fill);
        }
        offs.push(off);
        keys_all.push(keys);
        vals_all.push(vals);
    }
    (offs, keys_all, vals_all)
}

/// F-48e.4 slice-3c (+ scope fix): paged cycle rounds for any Twist instance
/// when an explicit `PagingPlan` is active. Address rounds are paged only when
/// `plan.partition.a == a` (A=24 RAM twist); smaller instances such as
/// register twist A=6 take the dense address rounds over their tiny 2^A space.
/// The no-plan dense path below is unchanged.
#[cfg(feature = "prover")]
#[allow(clippy::too_many_arguments)]
pub(super) fn rw_sumcheck_cycle_rounds_paged(
    plan: &paged::PagingPlan,
    params: &TwistParams,
    m0: &M0Source<'_>,
    m0_sparse: Option<&[(u32, u64)]>,
    wit: &TwistWitness,
    claims: &TwistClaims,
    alpha0: &[K],
    alphas: &[Vec<K>],
    beta: &[K],
    transcript: &mut Transcript,
    label: &[u8],
) -> (SumcheckProof, Vec<K>, Vec<K>) {
    let (a, n, p) = (params.a, params.n, params.p);
    let twist_t0 = std::time::Instant::now();
    let np = p + 1;
    let nk = 1usize << a;
    assert_eq!(m0.len(), nk, "paged twist: m0 must have 2^a words");
    let addr_cows: Vec<std::borrow::Cow<'_, [u32]>> = wit
        .ra
        .iter()
        .chain(std::iter::once(&wit.wa))
        .map(|c| c.addrs())
        .collect();
    let addrs: Vec<&[u32]> = addr_cows.iter().map(|c| &c[..]).collect();
    let ie = WordEval::new(&claims.r_o);
    let phis: Vec<PhiEval> = (0..np)
        .map(|x| PhiEval::new(alpha0[x], &alphas[x][..a]))
        .collect();
    let eqc = SplitEq::new(&claims.r_c);
    let ts: Vec<K> = (0..4).map(|k| K::t(k as u128)).collect();
    let msg_label = sublabel(label, b"/msg");
    let chal_label = sublabel(label, b"/chal");
    let (mut msgs, mut rs): (Vec<Vec<K>>, Vec<K>) = (Vec::new(), Vec::new());

    let profile = std::env::var_os("ZKS_TWIST_PROFILE").is_some();
    let log_t0 = std::time::Instant::now();
    let mut log = PagedWriteLog::new(plan, m0, &addrs, &wit.inc, &ie);
    let writelog_s = log_t0.elapsed().as_secs_f64();
    let view: RwView<'static>;
    let mut cur: K;
    let mut cycle0_s = 0.0f64;
    let mut cycle0_bind_s = 0.0f64;
    let mut eval_s = 0.0f64;
    let mut pbind_s = 0.0f64;
    let mut logbind_s = 0.0f64;
    let mut finalize_s = 0.0f64;
    if n == 0 {
        let mut aval = vec![K::ZERO; np];
        let cur_cell = log.base.clone();
        for x in 0..np {
            aval[x] = log.val_before(addrs[x][0], &cur_cell, m0, &ie);
        }
        let (off, keys, vals) = bind_csr(1, np, false, |_, _| 1, |_, x, ks, vs| {
            ks[0] = addrs[x][0];
            vs[0] = K::ONE;
        });
        view = RwView::Csr {
            eq: vec![eqc.at(0)],
            inc: vec![ie.eval(wit.inc[0])],
            aval,
            off,
            keys,
            vals,
        };
        let mut inner = beta[p] * view.inc(0);
        for x in 0..np {
            let (ks, vs) = view.entries(0, x);
            let mut b = K::ZERO;
            for (i, &k) in ks.iter().enumerate() {
                b += entry_val(vs, i) * phis[x].eval(k as usize);
            }
            inner += beta[x] * (view.aval(0, x, np) + b);
        }
        cur = view.eq(0) * inner;
        sumcheck_init(transcript, label, cur, a, 3);
    } else {
        // F-48e.4 slice-3i: one `crosses` table in the proof's shared store,
        // overwritten each round in bounded pair chunks (never a dense
        // half·np·16 B allocation).
        let crosses: zks_paged::PagedTable<K> = paged::checked(
            plan.store.table((1usize << (n - 1)) * np, "tw-crosses"),
            "tw-crosses table",
        );
        let r0_t0 = std::time::Instant::now();
        let ev = log.stream_cycle0(
            &addrs, &wit.inc, &ie, &eqc, &phis, beta, &ts, m0, np, &crosses,
        );
        cycle0_s = r0_t0.elapsed().as_secs_f64();
        cur = ev[0] + ev[1];
        sumcheck_init(transcript, label, cur, n + a, 3);
        let mut msg = vec![ev[0]];
        msg.extend_from_slice(&ev[2..]);
        transcript.absorb_ks(&msg_label, &msg);
        let chal = transcript.challenge_k(&chal_label);
        msgs.push(msg);
        rs.push(chal);
        cur = interpolate_eval(&ev, chal);
        let r0b_t0 = std::time::Instant::now();
        let mut pview = log.stream_cycle0_bind(
            &addrs, &wit.inc, &ie, &eqc, m0, np, plan, &crosses, chal,
        );
        cycle0_bind_s = r0b_t0.elapsed().as_secs_f64();
        let lb_t0 = std::time::Instant::now();
        log.bind(chal);
        logbind_s += lb_t0.elapsed().as_secs_f64();
        for _r in 1..n {
            let ev_t0 = std::time::Instant::now();
            let ev = pview.eval_round(&log, m0, &ie, &phis, beta, &ts, &crosses);
            eval_s += ev_t0.elapsed().as_secs_f64();
            assert_eq!(
                ev[0] + ev[1],
                cur,
                "claim inconsistent with tables (g(0)+g(1) != claim)"
            );
            let mut msg = vec![ev[0]];
            msg.extend_from_slice(&ev[2..]);
            transcript.absorb_ks(&msg_label, &msg);
            let chal = transcript.challenge_k(&chal_label);
            msgs.push(msg);
            rs.push(chal);
            cur = interpolate_eval(&ev, chal);
            let pb_t0 = std::time::Instant::now();
            pview.bind(plan, &crosses, chal);
            pbind_s += pb_t0.elapsed().as_secs_f64();
            let lb_t0 = std::time::Instant::now();
            log.bind(chal);
            logbind_s += lb_t0.elapsed().as_secs_f64();
        }
        drop(crosses);
        let fin_t0 = std::time::Instant::now();
        view = pview.finalize();
        finalize_s = fin_t0.elapsed().as_secs_f64();
    }
    let addr_t0 = std::time::Instant::now();
    let out = address_rounds_dispatch(
        Some(plan),
        a,
        np,
        alpha0,
        alphas,
        beta,
        m0,
        m0_sparse,
        &claims.r_o,
        view,
        log,
        transcript,
        &msg_label,
        &chal_label,
        &mut msgs,
        &mut rs,
        cur,
    );
    if profile {
        eprintln!(
            "[f55-twist] a={a} paged_cycle_rounds_s={:.4} address_rounds_s={:.4}",
            addr_t0.duration_since(twist_t0).as_secs_f64(),
            addr_t0.elapsed().as_secs_f64()
        );
        eprintln!(
            "[f56-twist] a={a} writelog_s={writelog_s:.4} cycle0_s={cycle0_s:.4} cycle0_bind_s={cycle0_bind_s:.4} eval_s={eval_s:.4} pbind_s={pbind_s:.4} logbind_s={logbind_s:.4} finalize_s={finalize_s:.4}"
        );
    }
    out
}

/// Bounded dense/paged tail, used by the density guard fallback and small
/// profiles (`a < 24`, register Twist).
#[allow(clippy::too_many_arguments)]
fn run_dense_address_rounds(
    plan: Option<&paged::PagingPlan>,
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
    cur: K,
) -> (SumcheckProof, Vec<K>, Vec<K>) {
    if let Some(plan) = plan.filter(|p| p.partition.a == a as u32) {
        paged::rw_sumcheck_address_rounds(
            plan,
            a,
            np,
            alpha0,
            alphas,
            beta,
            m0,
            witness_r_o,
            view,
            log,
            transcript,
            msg_label,
            chal_label,
            msgs,
            rs,
            cur,
        )
    } else {
        // A < plan.A (e.g. register twist A=6 with the A=24 plan): the cycle
        // temporaries are paged, but 2^A is tiny, so the dense address rounds
        // finish this instance without allocating hist/vtab in the store.
        let ie = WordEval::new(witness_r_o);
        rw_sumcheck_address_rounds_dense(
            a,
            np,
            alpha0,
            alphas,
            beta,
            m0,
            &ie,
            view,
            log,
            transcript,
            msg_label,
            chal_label,
            std::mem::take(msgs),
            std::mem::take(rs),
            cur,
        )
    }
}

/// F-55 production policy: sparse address rounds for `a >= 24` when the
/// density guard passes; bounded dense/paged fallback otherwise. `m0_sparse`
/// (ascending nonzero `M_0` words from the caller) seeds sparse `vtab`
/// directly; `None` uses the bounded chunked scan for raw-ELF callers.
#[allow(clippy::too_many_arguments)]
fn address_rounds_dispatch(
    plan: Option<&paged::PagingPlan>,
    a: usize,
    np: usize,
    alpha0: &[K],
    alphas: &[Vec<K>],
    beta: &[K],
    m0: &M0Source<'_>,
    m0_sparse: Option<&[(u32, u64)]>,
    witness_r_o: &[K],
    view: RwView<'_>,
    log: impl LogGroups,
    transcript: &mut Transcript,
    msg_label: &[u8],
    chal_label: &[u8],
    msgs: &mut Vec<Vec<K>>,
    rs: &mut Vec<K>,
    cur: K,
) -> (SumcheckProof, Vec<K>, Vec<K>) {
    use crate::twist_sparse as ts;
    let mut fallback = |view, log| {
        run_dense_address_rounds(
            plan, a, np, alpha0, alphas, beta, m0, witness_r_o, view, log, transcript, msg_label,
            chal_label, msgs, rs, cur,
        )
    };
    let profile = std::env::var_os("ZKS_TWIST_PROFILE").is_some();
    if a < ts::SPARSE_MIN_A || ts::dense_forced() {
        if profile {
            eprintln!("[f55-twist] a={a} policy=dense (small profile or test switch)");
        }
        return fallback(view, log);
    }
    let setup_t0 = std::time::Instant::now();
    let ie_t0 = std::time::Instant::now();
    let ie = WordEval::new(witness_r_o);
    let word_eval_s = ie_t0.elapsed().as_secs_f64();
    let hist_t0 = std::time::Instant::now();
    let tables = ts::initial_hist_tables(&view, np);
    let hist_init_s = hist_t0.elapsed().as_secs_f64();
    let pairs_t0 = std::time::Instant::now();
    let active_pairs = ts::round0_active_pairs(&tables);
    let pairs_s = pairs_t0.elapsed().as_secs_f64();
    let guard_t0 = std::time::Instant::now();
    let guard_ok = ts::density_guard_passes(a, active_pairs);
    let guard_s = guard_t0.elapsed().as_secs_f64();
    if !guard_ok {
        if profile {
            eprintln!("[f55-twist] a={a} policy=fallback density active_pairs={active_pairs} half={}", 1usize << (a - 1));
            eprintln!("[f56-twist] a={a} sparse_setup guard=0 word_eval_s={word_eval_s:.4} hist_init_s={hist_init_s:.4} pairs_s={pairs_s:.4} guard_s={guard_s:.4}");
        }
        return fallback(view, log);
    }
    let vtab_t0 = std::time::Instant::now();
    let vtab_opt = ts::build_initial_vtab(m0, m0_sparse, &ie, &log);
    let vtab_s = vtab_t0.elapsed().as_secs_f64();
    let Some(vtab) = vtab_opt else {
        if profile {
            eprintln!("[f55-twist] a={a} policy=fallback vtab_support_cap");
            eprintln!("[f56-twist] a={a} sparse_setup guard=1 vtab=cap word_eval_s={word_eval_s:.4} hist_init_s={hist_init_s:.4} pairs_s={pairs_s:.4} guard_s={guard_s:.4} vtab_s={vtab_s:.4}");
        }
        return fallback(view, log);
    };
    let (eq0, inc0) = (view.eq(0), view.inc(0));
    drop(view);
    drop(log);
    let setup_s = setup_t0.elapsed().as_secs_f64();
    if profile {
        eprintln!("[f55-twist] a={a} policy=sparse active_pairs={active_pairs} setup_s={setup_s:.4} init_vtab={}", vtab.len());
        eprintln!("[f56-twist] a={a} sparse_setup guard=1 word_eval_s={word_eval_s:.4} hist_init_s={hist_init_s:.4} pairs_s={pairs_s:.4} guard_s={guard_s:.4} vtab_s={vtab_s:.4}");
    }
    ts::rw_sumcheck_address_rounds_sparse(
        a, np, alpha0, alphas, beta, eq0, inc0, tables, vtab, transcript, msg_label, chal_label,
        msgs, rs, cur, setup_s,
    )
}

/// The sparse rw sum-check of `twist_prove`. Returns the same triple
/// as `sumcheck_prove` on the dense tables of §7.5: proof, all
/// challenges (`r_j` then `r_k`), and the table MLEs at the point.
#[allow(clippy::too_many_arguments)]
/// Evaluation of an affine Boolean-cube function
/// `base + Σ_t coefs[t] · bit_t(k)`, using one 256-entry table per byte.
pub(super) struct PhiEval {
    base: K,
    tabs: Vec<[K; 256]>,
    nbytes: usize,
}

impl PhiEval {
    pub(super) fn new(base: K, coefs: &[K]) -> Self {
        let nbytes = coefs.len().div_ceil(8);
        let mut tabs = vec![[K::ZERO; 256]; nbytes];
        for (b, tab) in tabs.iter_mut().enumerate() {
            for v in 1..256usize {
                let low = v & (v - 1);
                let bit = v.trailing_zeros() as usize;
                let idx = 8 * b + bit;
                tab[v] = tab[low] + if idx < coefs.len() { coefs[idx] } else { K::ZERO };
            }
        }
        PhiEval {
            base,
            tabs,
            nbytes,
        }
    }

    /// Reuse this `PhiEval`'s byte tables across rounds (F-55 avoids
    /// per-round allocations in sparse address rounds).
    pub(super) fn reset(&mut self, base: K, coefs: &[K]) {
        self.base = base;
        let nbytes = coefs.len().div_ceil(8);
        self.nbytes = nbytes;
        if self.tabs.len() < nbytes {
            self.tabs.resize(nbytes, [K::ZERO; 256]);
        }
        for (b, tab) in self.tabs[..nbytes].iter_mut().enumerate() {
            tab[0] = K::ZERO;
            for v in 1..256usize {
                let low = v & (v - 1);
                let bit = v.trailing_zeros() as usize;
                let idx = 8 * b + bit;
                tab[v] = tab[low] + if idx < coefs.len() { coefs[idx] } else { K::ZERO };
            }
        }
    }

    #[inline]
    pub(super) fn eval(&self, k: usize) -> K {
        let mut v = self.base;
        for b in 0..self.nbytes {
            v += self.tabs[b][(k >> (8 * b)) & 0xff];
        }
        v
    }
}

/// Dense in-memory address rounds: the original `rw_sumcheck_sparse` tail.
/// Used on the no-plan dense path and, since F-48e.4 slice-3c fix, after the
/// paged cycle rounds when the Twist instance's `A` is smaller than the
/// active plan's `A` (register twist A=6 with an A=24 plan, where the 2^A
/// address space is tiny and never needs paged `hist`/`vtab`).
#[allow(clippy::too_many_arguments)]
fn rw_sumcheck_address_rounds_dense(
    a: usize,
    np: usize,
    alpha0: &[K],
    alphas: &[Vec<K>],
    beta: &[K],
    m0: &M0Source<'_>,
    ie: &WordEval,
    view: RwView<'_>,
    log: impl LogGroups,
    transcript: &mut Transcript,
    msg_label: &[u8],
    chal_label: &[u8],
    mut msgs: Vec<Vec<K>>,
    mut rs: Vec<K>,
    mut cur: K,
) -> (SumcheckProof, Vec<K>, Vec<K>) {
    let (nk, p) = (1usize << a, np - 1);
    // Address rounds: materialize only the two sparse-derived tables
    // (address histograms and the bound write-value table); constants and
    // affine `phi` tables are evaluated directly during each round.
    let mut hist: Vec<Vec<K>> = vec![vec![K::ZERO; nk]; np];
    for (x, h) in hist.iter_mut().enumerate() {
        let (ks, vs) = view.entries(0, x);
        for (i, &k) in ks.iter().enumerate() {
            h[k as usize] += entry_val(vs, i);
        }
    }
    let (eq0, inc0) = (view.eq(0), view.inc(0));
    drop(view);
    let mut vtab: Vec<K> = vec![K::ZERO; nk];
    m0.eval_all(ie, &mut vtab);
    for (ai, &k) in log.active().iter().enumerate() {
        vtab[k as usize] = log.v_group_active(ai, 0);
    }
    drop(log);
    let mut tables = hist;
    let mut phi_const: Vec<K> = (0..np).map(|x| alpha0[x]).collect();
    let mut phi_coefs: Vec<Vec<K>> = (0..np).map(|x| alphas[x][..a].to_vec()).collect();
    let ts: Vec<K> = (0..4).map(|k| K::t(k as u128)).collect();
    for round in 0..a {
        let remaining = a - round;
        let half = 1usize << (remaining - 1);
        let luts: Vec<PhiEval> = (0..np)
            .map(|x| PhiEval::new(phi_const[x], &phi_coefs[x][1..]))
            .collect();
        let alow: Vec<K> = (0..np).map(|x| phi_coefs[x][0]).collect();
        let pair = |i: usize, hlo: &mut [K], hhi: &mut [K], phi: &mut [K]| -> [K; 4] {
            let (lo, hi) = (2 * i, 2 * i + 1);
            for x in 0..np {
                hlo[x] = tables[x][lo];
                hhi[x] = tables[x][hi];
                phi[x] = luts[x].eval(i);
            }
            let v0 = vtab[lo];
            let dv = v0 + vtab[hi];
            let mut vals = [K::ZERO; 4];
            for (t, &tv) in ts.iter().enumerate() {
                let vt = v0 + tv * dv;
                let mut acc = K::ZERO;
                for x in 0..np {
                    let ht = hlo[x] + tv * (hlo[x] + hhi[x]);
                    let ph = phi[x] + tv * alow[x];
                    acc += beta[x] * ht * (vt + ph);
                }
                let hp = hlo[p] + tv * (hlo[p] + hhi[p]);
                acc += beta[p] * hp * inc0;
                vals[t] = eq0 * acc;
            }
            vals
        };
        let ev: [K; 4] = if (1usize << remaining) >= PAR_THRESHOLD {
            (0..half)
                .into_par_iter()
                .with_min_len(1024)
                .fold(
                    || {
                        (
                            [K::ZERO; 4],
                            vec![K::ZERO; np],
                            vec![K::ZERO; np],
                            vec![K::ZERO; np],
                        )
                    },
                    |(mut acc, mut hlo, mut hhi, mut phi), i| {
                        let v = pair(i, &mut hlo, &mut hhi, &mut phi);
                        for (a, b) in acc.iter_mut().zip(v) {
                            *a += b;
                        }
                        (acc, hlo, hhi, phi)
                    },
                )
                .reduce(
                    || ([K::ZERO; 4], Vec::new(), Vec::new(), Vec::new()),
                    |(mut a, _, _, _), (b, _, _, _)| {
                        for (x, y) in a.iter_mut().zip(b) {
                            *x += y;
                        }
                        (a, Vec::new(), Vec::new(), Vec::new())
                    },
                )
                .0
        } else {
            let (mut acc, mut hlo, mut hhi, mut phi) = (
                [K::ZERO; 4],
                vec![K::ZERO; np],
                vec![K::ZERO; np],
                vec![K::ZERO; np],
            );
            for i in 0..half {
                let v = pair(i, &mut hlo, &mut hhi, &mut phi);
                for (a, b) in acc.iter_mut().zip(v) {
                    *a += b;
                }
            }
            acc
        };
        assert_eq!(
            ev[0] + ev[1],
            cur,
            "claim inconsistent with tables (g(0)+g(1) != claim)"
        );
        let mut msg = vec![ev[0]];
        msg.extend_from_slice(&ev[2..]);
        transcript.absorb_ks(msg_label, &msg);
        let chal = transcript.challenge_k(chal_label);
        msgs.push(msg);
        rs.push(chal);
        cur = interpolate_eval(&ev, chal);
        for tb in &mut tables {
            bind_low_in_place(tb, chal);
        }
        bind_low_in_place(&mut vtab, chal);
        for x in 0..np {
            let low = phi_coefs[x][0];
            phi_const[x] += chal * low;
            phi_coefs[x].remove(0);
        }
    }
    let vtab_mle = vtab[0];
    let hist_mles: Vec<K> = tables.iter().map(|tb| tb[0]).collect();
    let mut mles = Vec::with_capacity(3 + np);
    mles.push(eq0);
    mles.push(vtab_mle);
    mles.push(inc0);
    mles.extend(hist_mles);
    (SumcheckProof { round_msgs: msgs }, rs, mles)
}

#[allow(clippy::too_many_arguments)]
fn rw_sumcheck_sparse(
    params: &TwistParams,
    m0: &M0Source<'_>,
    m0_sparse: Option<&[(u32, u64)]>,
    wit: &TwistWitness,
    claims: &TwistClaims,
    alpha0: &[K],
    alphas: &[Vec<K>],
    beta: &[K],
    transcript: &mut Transcript,
    label: &[u8],
    paging: Option<&paged::PagingPlan>,
) -> (SumcheckProof, Vec<K>, Vec<K>) {
    let (a, p, n) = (params.a, params.p, params.n);
    let (nk, _t, np) = (1usize << a, 1usize << n, params.p + 1);
    assert_eq!(m0.len(), nk, "twist_prove: m0 must have 2^a words");

    // F-48e.4 slice-3c (+ scope fix): paged cycle-round path for both register
    // twist (A=6) and RAM twist (A=24) whenever the proof's explicit paging
    // plan is active (`paged::plan` already enforces the A>=24/test-disable
    // rule). Enter before constructing `WriteLog` so `aval0`/`inc_val`/`grp`/
    // `v_avg`/`v_after` are never materialised densely and the transcript
    // starts from the same state as the dense path. The no-plan dense fallback
    // below is unchanged.
    #[cfg(feature = "prover")]
    if let Some(plan) = paging {
        return rw_sumcheck_cycle_rounds_paged(
            plan, params, m0, m0_sparse, wit, claims, alpha0, alphas, beta, transcript, label,
        );
    }

    // Address of every access in every cycle (`p` is the write).
    let addr_cows: Vec<std::borrow::Cow<'_, [u32]>> = wit
        .ra
        .iter()
        .chain(std::iter::once(&wit.wa))
        .map(|c| c.addrs())
        .collect();
    let addrs: Vec<&[u32]> = addr_cows.iter().map(|c| &c[..]).collect();
    let ie = WordEval::new(&claims.r_o);
    let (mut log, aval0, inc_val) = WriteLog::new(m0, &addrs, &wit.inc, &ie);
    let phis: Vec<PhiEval> = (0..np)
        .map(|x| PhiEval::new(alpha0[x], &alphas[x][..a]))
        .collect();

    let mut view = RwView::Cycles {
        addrs: &addrs,
        inc_val,
        aval0,
        eqc: SplitEq::new(&claims.r_c),
    };
    let msg_label = sublabel(label, b"/msg");
    let chal_label = sublabel(label, b"/chal");
    let (mut msgs, mut rs): (Vec<Vec<K>>, Vec<K>) = (Vec::new(), Vec::new());
    let mut cur = K::ZERO;
    let ts: Vec<K> = (0..4).map(|k| K::t(k as u128)).collect();

    if n == 0 {
        // No cycle rounds: the claim is the single group's total.
        let mut inner = beta[p] * view.inc(0);
        for x in 0..np {
            let (ks, vs) = view.entries(0, x);
            let mut b = K::ZERO;
            for (i, &k) in ks.iter().enumerate() {
                b += entry_val(vs, i) * phis[x].eval(k as usize);
            }
            inner += beta[x] * (view.aval(0, x, np) + b);
        }
        cur = view.eq(0) * inner;
        sumcheck_init(transcript, label, cur, a, 3);
    }

    // Cycle rounds over the sparse groups.
    for r in 0..n {
        let half = view.len() / 2;
        let par = view.len() >= PAR_THRESHOLD;
        let mut crosses = vec![K::ZERO; half * np];
        // Per pair: cross terms (stored for the binding) and the
        // contribution to the round evaluations.
        let pair = |mut ev: [K; 4], (m, cx): (usize, &mut [K])| -> [K; 4] {
            let (gl, gr) = (2 * m, 2 * m + 1);
            let (eql, eqr) = (view.eq(gl), view.eq(gr));
            let (il, ir) = (view.inc(gl), view.inc(gr));
            let (mut al_sum, mut ar_sum, mut ac_sum) = (K::ZERO, K::ZERO, K::ZERO);
            let (mut bl_sum, mut br_sum) = (K::ZERO, K::ZERO);
            let (mut sl, mut sr) = (K::ZERO, K::ZERO);
            if r == 0 {
                let w_l = addrs[p][gl];
                for x in 0..np {
                    let k_l = addrs[x][gl];
                    let k_r = addrs[x][gr];
                    let v_l = view.aval(gl, x, np);
                    let v_r = view.aval(gr, x, np);
                    let mut cross = v_l + v_r;
                    if k_l == w_l {
                        cross += il;
                    }
                    if k_r == w_l {
                        cross += il;
                    }
                    cx[x] = cross;
                    let bx = beta[x];
                    al_sum += bx * v_l;
                    ar_sum += bx * v_r;
                    ac_sum += bx * cross;
                    bl_sum += bx * phis[x].eval(k_l as usize);
                    br_sum += bx * phis[x].eval(k_r as usize);
                }
                sl = K::ONE;
                sr = K::ONE;
            } else {
                for x in 0..np {
                    let (lk, lv) = view.entries(gl, x);
                    let (rk, rv) = view.entries(gr, x);
                    let mut cross = K::ZERO;
                    let (mut bl_x, mut br_x) = (K::ZERO, K::ZERO);
                    for (i, &k) in lk.iter().enumerate() {
                        let v = entry_val(lv, i);
                        cross += v * log.v_group(k as usize, gr, m0, &ie);
                        bl_x += v * phis[x].eval(k as usize);
                        if x == p {
                            sl += v;
                        }
                    }
                    for (i, &k) in rk.iter().enumerate() {
                        let v = entry_val(rv, i);
                        cross += v * log.v_group(k as usize, gl, m0, &ie);
                        br_x += v * phis[x].eval(k as usize);
                        if x == p {
                            sr += v;
                        }
                    }
                    cx[x] = cross;
                    let bx = beta[x];
                    al_sum += bx * view.aval(gl, x, np);
                    ar_sum += bx * view.aval(gr, x, np);
                    ac_sum += bx * cross;
                    bl_sum += bx * bl_x;
                    br_sum += bx * br_x;
                }
            }
            let bp = beta[p];
            ev[0] += eql * (al_sum + bl_sum + bp * il * sl);
            ev[1] += eqr * (ar_sum + br_sum + bp * ir * sr);
            for (slot, &tv) in ev[2..].iter_mut().zip(&ts[2..]) {
                let (c0, c1) = (K::ONE + tv, tv);
                let eq_t = c0 * eql + c1 * eqr;
                let a_t = c0 * c0 * al_sum + c1 * c1 * ar_sum + c0 * c1 * ac_sum;
                let b_t = c0 * bl_sum + c1 * br_sum;
                let i_t = bp * (c0 * il + c1 * ir) * (c0 * sl + c1 * sr);
                *slot += eq_t * (a_t + b_t + i_t);
            }
            ev
        };
        let add4 = |mut a: [K; 4], b: [K; 4]| {
            for (x, y) in a.iter_mut().zip(b) {
                *x += y;
            }
            a
        };
        let ev: [K; 4] = if par {
            crosses
                .par_chunks_mut(np)
                .enumerate()
                .fold(|| [K::ZERO; 4], pair)
                .reduce(|| [K::ZERO; 4], add4)
        } else {
            crosses.chunks_mut(np).enumerate().fold([K::ZERO; 4], pair)
        };
        if r == 0 {
            cur = ev[0] + ev[1];
            sumcheck_init(transcript, label, cur, n + a, 3);
        }
        assert_eq!(
            ev[0] + ev[1],
            cur,
            "claim inconsistent with tables (g(0)+g(1) != claim)"
        );
        let mut msg = vec![ev[0]];
        msg.extend_from_slice(&ev[2..]);
        transcript.absorb_ks(&msg_label, &msg);
        let chal = transcript.challenge_k(&chal_label);
        msgs.push(msg);
        rs.push(chal);
        cur = interpolate_eval(&ev, chal);
        let next = rw_bind(&view, &crosses, np, chal);
        drop(crosses);
        view = next;
        log.bind(chal);
    }

    // F-55 production policy (density-guarded sparse for a >= 24, bounded
    // dense fallback otherwise). Small profiles (register Twist a=6) stay on
    // the dense/in-memory path. Proof polynomial and messages unchanged.
    address_rounds_dispatch(
        None,
        a,
        np,
        alpha0,
        alphas,
        beta,
        m0,
        m0_sparse,
        &claims.r_o,
        view,
        log,
        transcript,
        &msg_label,
        &chal_label,
        &mut msgs,
        &mut rs,
        cur,
    )
}

/// Prove one BinaryTwist instance (spec 07 §7.5), with the optional
/// final-memory claim (§7.6) and Inc-at-a-random-point output (§7.7).
///
/// Every sum-check runs on per-cycle data (addresses and `Inc` words)
/// without full-length tables (§7.10); the bytes are those of the
/// dense definition.
#[allow(clippy::too_many_arguments)]
pub fn twist_prove(
    params: &TwistParams,
    m0: &[u64],
    wit: &TwistWitness,
    claims: &TwistClaims,
    transcript: &mut Transcript,
    label: &[u8],
    final_mem: Option<&FinalMem>,
    inc_extra_flag: bool,
) -> (TwistProof, TwistOutput) {
    let paging = paged::plan(params.a as u32);
    twist_prove_m0_with_plan(
        params, &M0Source::Slice(m0), wit, claims, transcript, label, final_mem,
        inc_extra_flag, paging.as_deref(),
    )
}

/// [`twist_prove`] with the calling proof's own paging plan (no global lookup).
#[allow(clippy::too_many_arguments)]
pub fn twist_prove_with_plan(
    params: &TwistParams,
    m0: &[u64],
    wit: &TwistWitness,
    claims: &TwistClaims,
    transcript: &mut Transcript,
    label: &[u8],
    final_mem: Option<&FinalMem>,
    inc_extra_flag: bool,
    paging: Option<&paged::PagingPlan>,
) -> (TwistProof, TwistOutput) {
    twist_prove_m0_with_plan(
        params, &M0Source::Slice(m0), wit, claims, transcript, label, final_mem,
        inc_extra_flag, paging,
    )
}

/// Same as [`twist_prove`] with a paged or pinned `m0_list` source (F-48e.3).
#[allow(clippy::too_many_arguments)]
pub fn twist_prove_m0(
    params: &TwistParams,
    m0: &M0Source<'_>,
    wit: &TwistWitness,
    claims: &TwistClaims,
    transcript: &mut Transcript,
    label: &[u8],
    final_mem: Option<&FinalMem>,
    inc_extra_flag: bool,
) -> (TwistProof, TwistOutput) {
    let paging = paged::plan(params.a as u32);
    twist_prove_m0_with_plan(
        params, m0, wit, claims, transcript, label, final_mem, inc_extra_flag, paging.as_deref(),
    )
}

/// [`twist_prove_m0`] with the calling proof's own paging plan (no global lookup).
#[allow(clippy::too_many_arguments)]
pub fn twist_prove_m0_with_plan(
    params: &TwistParams,
    m0: &M0Source<'_>,
    wit: &TwistWitness,
    claims: &TwistClaims,
    transcript: &mut Transcript,
    label: &[u8],
    final_mem: Option<&FinalMem>,
    inc_extra_flag: bool,
    paging: Option<&paged::PagingPlan>,
) -> (TwistProof, TwistOutput) {
    twist_prove_m0_with_sparse_plan(
        params, m0, None, wit, claims, transcript, label, final_mem, inc_extra_flag, paging,
    )
}

/// [`twist_prove_m0_with_plan`] with the caller's ascending nonzero `M_0`
/// words for direct sparse `vtab` seeding (F-55); `None` uses the bounded
/// chunked scan. Proof bytes are identical either way.
#[allow(clippy::too_many_arguments)]
pub fn twist_prove_m0_with_sparse_plan(
    params: &TwistParams,
    m0: &M0Source<'_>,
    m0_sparse: Option<&[(u32, u64)]>,
    wit: &TwistWitness,
    claims: &TwistClaims,
    transcript: &mut Transcript,
    label: &[u8],
    final_mem: Option<&FinalMem>,
    inc_extra_flag: bool,
    paging: Option<&paged::PagingPlan>,
) -> (TwistProof, TwistOutput) {
    let (a, d, p, n, ell) = (params.a, params.d, params.p, params.n, params.ell);
    let nk = 1usize << a;
    assert_eq!(wit.inc.len(), 1usize << n, "twist_prove: Inc length");
    absorb(transcript, label, claims);
    let (alpha0, alphas, beta) = coeffs(transcript, label, p, a);
    assert_eq!(m0.len(), nk, "twist_prove: m0 must have 2^a words");
    // The rw sum-check runs sparsely (§7.10): no `T * 2^a` tables.
    let profile = std::env::var_os("ZKS_TWIST_PROFILE").is_some();
    let rw_t0 = std::time::Instant::now();
    let (rw, r, mles) = rw_sumcheck_sparse(
        params,
        m0,
        m0_sparse,
        wit,
        claims,
        &alpha0,
        &alphas,
        &beta,
        transcript,
        &sublabel(label, b"/rw"),
        paging,
    );
    let rw_total_s = rw_t0.elapsed().as_secs_f64();
    let (r_j, r_k) = (r[..n].to_vec(), r[n..].to_vec());
    let mut rw_ev: Vec<K> = (0..=p).map(|x| mles[3 + x]).collect();
    rw_ev.push(mles[1]);
    rw_ev.push(mles[2]);
    transcript.absorb_ks(&sublabel(label, b"/rw/evals"), &rw_ev);

    // Val evaluation: tables `LT~(j, r_j)`, `eq(r_k, wa(j))`,
    // `Inc~(r_o, j)`, evaluated per cycle.
    let writes_addr = wit.wa.addrs();
    let ie = WordEval::new(&claims.r_o);
    {
        let val_t0 = std::time::Instant::now();
        let (lt, ek) = (SplitLt::new(&r_j), SplitEq::new(&r_k));
        let row = |j: usize, out: &mut [K]| {
            out[0] = lt.at(j);
            out[1] = ek.at(writes_addr[j] as usize);
            out[2] = ie.eval(wit.inc[j]);
        };
        let mul3 = |v: &[K]| v[0] * v[1] * v[2];
        let (_, val, s_v, mles) =
            sumcheck_prove_rows(n, 3, &row, &mul3, 3, transcript, &sublabel(label, b"/val"));
        let val_ev = vec![mles[1], mles[2]];
        transcript.absorb_ks(&sublabel(label, b"/val/evals"), &val_ev);
        let val_s = val_t0.elapsed().as_secs_f64();
        if profile {
            eprintln!("[f56-twist] a={a} rw_total_s={rw_total_s:.4} val_s={val_s:.4}");
        }
        twist_prove_tail(
            params,
            wit,
            claims,
            transcript,
            label,
            final_mem,
            inc_extra_flag,
            &writes_addr,
            (rw, rw_ev, r_j, r_k),
            (val, val_ev, s_v),
            (d, ell),
        )
    }
}

/// The steps of [`twist_prove`] after the Val sum-check: final memory,
/// `Inc` at a random point, virtualization and the one-hot check.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn twist_prove_tail(
    params: &TwistParams,
    wit: &TwistWitness,
    claims: &TwistClaims,
    transcript: &mut Transcript,
    label: &[u8],
    final_mem: Option<&FinalMem>,
    inc_extra_flag: bool,
    writes_addr: &[u32],
    (rw, rw_ev, r_j, r_k): (SumcheckProof, Vec<K>, Vec<K>, Vec<K>),
    (val, val_ev, s_v): (SumcheckProof, Vec<K>, Vec<K>),
    (d, ell): (usize, usize),
) -> (TwistProof, TwistOutput) {
    let (a, n) = (params.a, params.n);
    let profile = std::env::var_os("ZKS_TWIST_PROFILE").is_some();
    // Final memory
    let (mut fin, mut fin_ev) = (None, None);
    let (mut r_kf, mut s_f, mut r_of) = (None, None, None);
    let mut fin_s = 0.0f64;
    if let Some(final_mem) = final_mem {
        let fin_t0 = std::time::Instant::now();
        let r_low = transcript.challenge_ks(&sublabel(label, b"/fin/r_low"), final_mem.m);
        let rof = transcript.challenge_ks(&sublabel(label, b"/fin/r_o"), ell);
        let mut rkf = r_low;
        rkf.extend(s_out_bits(final_mem, a));
        let (ekf, ief) = (SplitEq::new(&rkf), WordEval::new(&rof));
        let row = |j: usize, out: &mut [K]| {
            out[0] = ekf.at(writes_addr[j] as usize);
            out[1] = ief.eval(wit.inc[j]);
        };
        let mul2 = |v: &[K]| v[0] * v[1];
        let (_, fin_sc, sf, mles) =
            sumcheck_prove_rows(n, 2, &row, &mul2, 2, transcript, &sublabel(label, b"/fin"));
        let fev = vec![mles[0], mles[1]];
        transcript.absorb_ks(&sublabel(label, b"/fin/evals"), &fev);
        fin = Some(fin_sc);
        fin_ev = Some(fev);
        r_kf = Some(rkf);
        s_f = Some(sf);
        r_of = Some(rof);
        fin_s = fin_t0.elapsed().as_secs_f64();
    }

    let (mut extra, mut extra_claim) = (None, None);
    if inc_extra_flag {
        let xo = transcript.challenge_ks(&sublabel(label, b"/incx/o"), ell);
        let xc = transcript.challenge_ks(&sublabel(label, b"/incx/c"), n);
        let value = word_mle_eval(&wit.inc, &xo, &xc);
        let mut pt = xo;
        pt.extend_from_slice(&xc);
        transcript.absorb_k(&sublabel(label, b"/incx/val"), value);
        extra = Some(value);
        extra_claim = Some(EvalClaim {
            poly: format!("{}/inc", params.name),
            point: pt,
            value,
        });
    }

    let virt_t0 = std::time::Instant::now();
    let grps = groups(
        params,
        final_mem.is_some(),
        &r_k,
        &r_j,
        &rw_ev,
        &s_v,
        &val_ev,
        r_kf.as_deref(),
        s_f.as_deref(),
        fin_ev.as_deref(),
    );
    let mut comps_per_group: Vec<&AddrComps> = wit.ra.iter().collect();
    comps_per_group.push(&wit.wa);
    if final_mem.is_some() {
        comps_per_group.push(&wit.wa);
    }
    let (vproof, mut out_claims) = virt_prove(
        &grps,
        &comps_per_group,
        a,
        d,
        n,
        transcript,
        &sublabel(label, b"/virt"),
    );
    let virt_s = virt_t0.elapsed().as_secs_f64();
    let onehot_t0 = std::time::Instant::now();
    let mut all_comps: Vec<&AddrComps> = wit.ra.iter().collect();
    all_comps.push(&wit.wa);
    let (oproof, oclaims) = onehot_prove(
        &all_comps,
        &comp_names_tw(params),
        a / d,
        n,
        transcript,
        &sublabel(label, b"/onehot"),
    );
    let onehot_s = onehot_t0.elapsed().as_secs_f64();
    if profile {
        eprintln!("[f56-twist] a={a} tail fin_s={fin_s:.4} virt_s={virt_s:.4} onehot_s={onehot_s:.4}");
    }
    out_claims.extend(oclaims);
    out_claims.extend(inc_claims(
        params,
        claims,
        &r_j,
        &rw_ev,
        &s_v,
        &val_ev,
        r_of.as_deref(),
        s_f.as_deref(),
        fin_ev.as_deref(),
    ));
    if let Some(ec) = &extra_claim {
        out_claims.push(ec.clone());
    }
    let out = TwistOutput {
        claims: out_claims,
        inc_extra: extra_claim,
    };
    (
        TwistProof {
            rw,
            rw_evals: rw_ev,
            val,
            val_evals: val_ev,
            fin,
            fin_evals: fin_ev,
            inc_extra: extra,
            virt: vproof,
            onehot: oproof,
        },
        out,
    )
}

/// Verify one BinaryTwist instance, returning its output claims.
/// `m0_eval(point)` must return `M0~(point)` for
/// `point = r_k ‖ r_o` (`a + ell` coordinates).
///
/// # Errors
/// Returns [`VerificationError`] on malformed claims or proof, a proof
/// whose shape does not match the instance, or any failing check.
#[allow(clippy::too_many_arguments)]
pub fn twist_verify(
    params: &TwistParams,
    m0_eval: &dyn Fn(&[K]) -> K,
    claims: &TwistClaims,
    proof: &TwistProof,
    transcript: &mut Transcript,
    label: &[u8],
    final_mem: Option<&FinalMem>,
    inc_extra_flag: bool,
) -> Result<TwistOutput, VerificationError> {
    let (a, d, p, n, ell) = (params.a, params.d, params.p, params.n, params.ell);
    if claims.rv.len() != p
        || claims.bits.len() != p + 1
        || claims.r_o.len() != ell
        || claims.r_c.len() != n
        || claims.bits.iter().any(|b| b.len() != a)
    {
        return Err(VerificationError::new("twist: malformed claims"));
    }
    if proof.rw_evals.len() != p + 3 || proof.val_evals.len() != 2 {
        return Err(VerificationError::new("twist: malformed proof"));
    }
    if final_mem.is_none() != proof.fin.is_none() || inc_extra_flag != proof.inc_extra.is_some() {
        return Err(VerificationError::new(
            "twist: proof shape does not match instance",
        ));
    }
    absorb(transcript, label, claims);
    let (alpha0, alphas, beta) = coeffs(transcript, label, p, a);
    let mut claim = K::ZERO;
    for x in 0..=p {
        let v = if x < p { claims.rv[x] } else { claims.wv };
        let mut t_acc = v + alpha0[x];
        for (&al, &f) in alphas[x].iter().zip(&claims.bits[x]) {
            t_acc += al * f;
        }
        claim += beta[x] * t_acc;
    }
    let (r, expected) = sumcheck_verify(
        claim,
        n + a,
        3,
        &proof.rw,
        transcript,
        &sublabel(label, b"/rw"),
    )?;
    let (r_j, r_k) = (r[..n].to_vec(), r[n..].to_vec());
    let ev = &proof.rw_evals;
    transcript.absorb_ks(&sublabel(label, b"/rw/evals"), ev);
    let (big_v, big_i) = (ev[p + 1], ev[p + 2]);
    let mut acc = K::ZERO;
    for x in 0..=p {
        let mut phi = alpha0[x];
        for (&al, &rk) in alphas[x].iter().zip(&r_k) {
            phi += al * rk;
        }
        acc += beta[x] * ev[x] * (big_v + phi);
    }
    acc += beta[p] * ev[p] * big_i;
    if eq_eval(&claims.r_c, &r_j) * acc != expected {
        return Err(VerificationError::new("twist: read/write check failed"));
    }

    let mut m0_pt = r_k.clone();
    m0_pt.extend_from_slice(&claims.r_o);
    let claim = big_v + m0_eval(&m0_pt);
    let (s_v, expected) = sumcheck_verify(
        claim,
        n,
        3,
        &proof.val,
        transcript,
        &sublabel(label, b"/val"),
    )?;
    transcript.absorb_ks(&sublabel(label, b"/val/evals"), &proof.val_evals);
    if lt_eval(&s_v, &r_j) * proof.val_evals[0] * proof.val_evals[1] != expected {
        return Err(VerificationError::new("twist: val check failed"));
    }

    let (mut r_kf, mut s_f, mut r_of, mut fin_ev) = (None, None, None, None);
    if let Some(final_mem) = final_mem {
        if final_mem.words.len() != 1usize << final_mem.m
            || final_mem.s_out >= 1usize << (a - final_mem.m)
        {
            return Err(VerificationError::new("twist: bad final-memory spec"));
        }
        let r_low = transcript.challenge_ks(&sublabel(label, b"/fin/r_low"), final_mem.m);
        let rof = transcript.challenge_ks(&sublabel(label, b"/fin/r_o"), ell);
        let mut rkf = r_low.clone();
        rkf.extend(s_out_bits(final_mem, a));
        let mut out_pt = r_low;
        out_pt.extend_from_slice(&rof);
        let mut m0_pt = rkf.clone();
        m0_pt.extend_from_slice(&rof);
        let claim = mle_eval_bits(&out_table(&final_mem.words, ell), &out_pt) + m0_eval(&m0_pt);
        let fin_sc = proof
            .fin
            .as_ref()
            .ok_or_else(|| VerificationError::new("twist: proof shape does not match instance"))?;
        let (sf, expected) =
            sumcheck_verify(claim, n, 2, fin_sc, transcript, &sublabel(label, b"/fin"))?;
        let fev = proof
            .fin_evals
            .as_ref()
            .ok_or_else(|| VerificationError::new("twist: malformed final evals"))?;
        if fev.len() != 2 {
            return Err(VerificationError::new("twist: malformed final evals"));
        }
        transcript.absorb_ks(&sublabel(label, b"/fin/evals"), fev);
        if fev[0] * fev[1] != expected {
            return Err(VerificationError::new("twist: final-memory check failed"));
        }
        fin_ev = Some(fev.clone());
        r_kf = Some(rkf);
        s_f = Some(sf);
        r_of = Some(rof);
    }

    let mut extra_claim = None;
    if inc_extra_flag {
        let xo = transcript.challenge_ks(&sublabel(label, b"/incx/o"), ell);
        let xc = transcript.challenge_ks(&sublabel(label, b"/incx/c"), n);
        let value = proof
            .inc_extra
            .ok_or_else(|| VerificationError::new("twist: proof shape does not match instance"))?;
        transcript.absorb_k(&sublabel(label, b"/incx/val"), value);
        let mut pt = xo;
        pt.extend_from_slice(&xc);
        extra_claim = Some(EvalClaim {
            poly: format!("{}/inc", params.name),
            point: pt,
            value,
        });
    }

    let grps = groups(
        params,
        final_mem.is_some(),
        &r_k,
        &r_j,
        ev,
        &s_v,
        &proof.val_evals,
        r_kf.as_deref(),
        s_f.as_deref(),
        fin_ev.as_deref(),
    );
    let mut out_claims = virt_verify(
        &grps,
        a,
        d,
        n,
        proof.virt.as_ref(),
        transcript,
        &sublabel(label, b"/virt"),
    )?;
    let oclaims = onehot_verify(
        &comp_names_tw(params),
        a / d,
        n,
        &proof.onehot,
        transcript,
        &sublabel(label, b"/onehot"),
    )?;
    out_claims.extend(oclaims);
    out_claims.extend(inc_claims(
        params,
        claims,
        &r_j,
        ev,
        &s_v,
        &proof.val_evals,
        r_of.as_deref(),
        s_f.as_deref(),
        fin_ev.as_deref(),
    ));
    if let Some(ec) = &extra_claim {
        out_claims.push(ec.clone());
    }
    Ok(TwistOutput {
        claims: out_claims,
        inc_extra: extra_claim,
    })
}

#[cfg(test)]
mod active_csr_tests {

    #[test]
    fn active_indexed_csr_offsets_and_positions_match_dense_model() {
        // Mirror the CSR construction arithmetic in WriteLog::new on a
        // pseudo-random write stream and compare against the dense nk model.
        let nk = 4096usize;
        let t = 1024usize;
        let writes: Vec<u32> = (0..t)
            .map(|j| (((j * 37) ^ (j >> 3)) % 53) as u32)
            .collect();
        // Dense reference.
        let mut counts = vec![0u32; nk];
        for &k in &writes {
            counts[k as usize] += 1;
        }
        let mut dense_off = vec![0u32; nk + 1];
        for k in 0..nk {
            dense_off[k + 1] = dense_off[k] + counts[k];
        }
        // Active-indexed build (identical algorithm to WriteLog::new).
        let mut sorted_w = writes.clone();
        sorted_w.sort_unstable();
        let mut active = Vec::new();
        let mut off = vec![0u32];
        let mut i = 0usize;
        while i < sorted_w.len() {
            let k = sorted_w[i];
            let mut j = i + 1;
            while j < sorted_w.len() && sorted_w[j] == k {
                j += 1;
            }
            active.push(k);
            off.push(off[active.len() - 1] + (j - i) as u32);
            i = j;
        }
        assert_eq!(active.len() + 1, off.len());
        let mut pos: Vec<u32> = off[..active.len()].to_vec();
        let mut got_groups: Vec<Vec<u32>> = vec![Vec::new(); active.len()];
        for (j, &k) in writes.iter().enumerate() {
            let ai = active.binary_search(&k).unwrap();
            got_groups[ai].push(j as u32);
            pos[ai] += 1;
        }
        for (ai, &k) in active.iter().enumerate() {
            let dlo = dense_off[k as usize] as usize;
            let dhi = dense_off[k as usize + 1] as usize;
            let alo = off[ai] as usize;
            let ahi = off[ai + 1] as usize;
            assert_eq!(ahi - alo, dhi - dlo);
            assert_eq!(got_groups[ai].len(), dhi - dlo);
        }
        let _ = t;
    }
}

/// F-48e.4 slice-3c differential tests: the paged register-twist cycle-round
/// path must produce proof bytes identical to the dense fallback, release all
/// `PagedTable`s in the proof's own `PagingPlan.store`, and leave no open fds.
#[cfg(all(test, feature = "prover"))]
mod paged_cycle_rounds_tests {
    use super::*;
    use crate::paged::{self, PagingPlan};
    use zkvm_receipt::prover_budget::{RamBudgetPartition, RandomAccessMode};

    static NEXT_TEST_ID: std::sync::atomic::AtomicU64 =
        std::sync::atomic::AtomicU64::new(1);

    /// Count backing fds belonging to this test's own unlinked `BlockStore`
    /// files. Tagging makes the count immune to other tests running in
    /// parallel in the same process.
    #[cfg(target_os = "linux")]
    fn tagged_fd_count(tag: &str) -> usize {
        std::fs::read_dir("/proc/self/fd")
            .map(|entries| {
                entries
                    .flatten()
                    .filter(|e| {
                        std::fs::read_link(e.path())
                            .map(|t| t.to_string_lossy().contains(tag))
                            .unwrap_or(false)
                    })
                    .count()
            })
            .unwrap_or(0)
    }
    #[cfg(not(target_os = "linux"))]
    fn tagged_fd_count(_tag: &str) -> usize {
        0
    }

    fn small_case(
        a: usize,
        d: usize,
        p: usize,
        n: usize,
        seed: u64,
    ) -> (TwistParams, Vec<u64>, TwistWitness, TwistInfo, TwistClaims) {
        let params = TwistParams::new("twist/reg", a, d, p, n);
        let nk = 1usize << a;
        let t = 1usize << n;
        let m0: Vec<u64> = (0..nk)
            .map(|k| {
                (k as u64)
                    .wrapping_mul(0x9e37_79b9_7f4a_7c15)
                    .wrapping_add(seed)
            })
            .collect();
        let mix = |i: usize, j: usize| -> usize {
            ((((i as u64 * 37 + j as u64 * 13 + seed)
                .wrapping_mul(0xbf58_476d_1ce4_e5b9))
                >> 17) as usize)
                % nk
        };
        let reads: Vec<Vec<usize>> = (0..p)
            .map(|s| (0..t).map(|j| mix(s, j)).collect())
            .collect();
        let writes: Vec<usize> = (0..t).map(|j| mix(p, j)).collect();
        let new_words: Vec<u64> = (0..t)
            .map(|j| {
                m0[writes[j]]
                    ^ (0x55aa_0000u64
                        .wrapping_add(j as u64 * 7)
                        .wrapping_add(seed))
            })
            .collect();
        let (wit, info) = build_witness(&params, &m0, &reads, &writes, &new_words);
        let r_o: Vec<K> = (0..6)
            .map(|i| K::from_u128((i as u64 + 3 + seed) as u128))
            .collect();
        let r_c: Vec<K> = (0..n)
            .map(|i| K::from_u128((i as u64 + 11 + seed) as u128))
            .collect();
        let claims = honest_claims(&params, &info, &r_o, &r_c);
        (params, m0, wit, info, claims)
    }

    fn test_plan(
        a: u32,
        cache_bytes: u64,
        mode: RandomAccessMode,
    ) -> (PagingPlan, std::path::PathBuf, String) {
        let id = NEXT_TEST_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let tag = format!("twist-3c-test-{}-{id}", std::process::id());
        let dir = std::env::temp_dir().join(format!("zks-3c-cycle-test-{id}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let store = zks_paged::BlockStore::new(zks_paged::Config {
            cache_bytes: cache_bytes as usize,
            block_bytes: 4096,
            prefetch: 0,
            policy: zks_paged::Policy::Clock,
            scratch_dir: dir.clone(),
            tag: tag.clone(),
        })
        .unwrap();
        let partition = RamBudgetPartition::new(1 << 30, a, mode);
        let plan = PagingPlan {
            mode,
            partition,
            store,
            twist_cache_bytes: cache_bytes,
            m0_cache_bytes: 0,
        };
        (plan, dir, tag)
    }

    #[test]
    fn paged_full_twist_prove_matches_dense_byte_for_byte() {
        let _guard = crate::paged::tests::PAGED_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        // All shapes satisfy d | a and a >= d (AddrComps).
        for (a, d, p, n, seed) in [
            (6usize, 2usize, 2usize, 4usize, 3u64),
            (6, 3, 1, 5, 11),
            (4, 2, 1, 0, 5),
        ] {
            let (params, m0, wit, _info, claims) = small_case(a, d, p, n, seed);
            let mut tr_d = Transcript::new(b"3c-full-test", zks_transcript::Hasher::Sha256);
            let mut tr_p = Transcript::new(b"3c-full-test", zks_transcript::Hasher::Sha256);
            let d_out = twist_prove(
                &params,
                &m0,
                &wit,
                &claims,
                &mut tr_d,
                b"twist/test",
                None,
                false,
            );
            let (plan, dir, tag) = test_plan(params.a as u32, 1 << 18, RandomAccessMode::Pinned);
            let p_out = twist_prove_with_plan(
                &params,
                &m0,
                &wit,
                &claims,
                &mut tr_p,
                b"twist/test",
                None,
                false,
                Some(&plan),
            );
            assert_eq!(d_out.0, p_out.0, "proof mismatch a={a} p={p} n={n}");
            assert_eq!(d_out.1, p_out.1, "claims mismatch a={a} p={p} n={n}");
            assert_eq!(plan.store.active_tables(), 0, "paged tables not released");
            assert_eq!(tagged_fd_count(&tag), 0, "backing fds still open");
            drop(plan);
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn paged_write_log_bind_matches_dense() {
        let _guard = crate::paged::tests::PAGED_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let (params, m0, wit, _info, claims) = small_case(4, 2, 2, 4, 1);
        let ie = WordEval::new(&claims.r_o);
        let np = params.p + 1;
        let addr_cows: Vec<std::borrow::Cow<'_, [u32]>> = wit
            .ra
            .iter()
            .chain(std::iter::once(&wit.wa))
            .map(|c| c.addrs())
            .collect();
        let addrs: Vec<&[u32]> = addr_cows.iter().map(|c| &c[..]).collect();
        let (mut dense, _, _) = WriteLog::new(&M0Source::Slice(&m0), &addrs, &wit.inc, &ie);
        let (plan, dir, tag) = test_plan(params.a as u32, 1 << 18, RandomAccessMode::Pinned);
        let mut paged = PagedWriteLog::new(&plan, &M0Source::Slice(&m0), &addrs, &wit.inc, &ie);
        assert_eq!(dense.active, paged.active);
        assert_eq!(dense.off, paged.off);
        assert_eq!(dense.len, paged.len);
        assert_eq!(dense.base, paged.base);
        for idx in 0..wit.inc.len() {
            assert_eq!(dense.grp[idx], paged.grp_scratch[idx], "pre-bind grp idx={idx}");
            assert_eq!(
                dense.v_avg[idx],
                paged.v_avg.get(idx).unwrap(),
                "pre-bind v_avg idx={idx}"
            );
            assert_eq!(
                dense.v_after[idx],
                paged.v_after.get(idx).unwrap(),
                "pre-bind v_after idx={idx}"
            );
        }
        for ai in 0..dense.active.len() {
            for g in 0..wit.inc.len() {
                assert_eq!(
                    dense.v_group_active(ai, g),
                    paged.v_group_active(ai, g),
                    "pre-bind ai={ai} g={g}"
                );
            }
        }
        let mut tr = Transcript::new(b"3c-rw-test", zks_transcript::Hasher::Sha256);
        let _ = coeffs(&mut tr, b"twist/test", params.p, params.a);
        let crosses = paged::checked(
            plan.store.table((wit.inc.len() / 2) * np, "tw-crosses-test"),
            "tw-crosses test table",
        );
        let _ = paged.stream_cycle0(
            &addrs,
            &wit.inc,
            &ie,
            &SplitEq::new(&claims.r_c),
            &(0..np)
                .map(|_| PhiEval::new(K::ZERO, &[K::ONE; 4]))
                .collect::<Vec<_>>(),
            &vec![K::ONE; np],
            &[K::ZERO; 4],
            &M0Source::Slice(&m0),
            np,
            &crosses,
        );
        drop(crosses);
        let chal = tr.challenge_k(&sublabel(b"twist/test", b"/chal"));
        dense.bind(chal);
        paged.bind(chal);
        assert_eq!(dense.len, paged.len, "post-bind len");
        for ai in 0..dense.active.len() {
            let lo = dense.off[ai] as usize;
            let hi = lo + dense.len[ai] as usize;
            for idx in lo..hi {
                assert_eq!(dense.grp[idx], paged.grp_scratch[idx], "post-bind grp idx={idx}");
                assert_eq!(
                    dense.v_avg[idx],
                    paged.v_avg.get(idx).unwrap(),
                    "post-bind v_avg idx={idx}"
                );
                assert_eq!(
                    dense.v_after[idx],
                    paged.v_after.get(idx).unwrap(),
                    "post-bind v_after idx={idx}"
                );
            }
            for g in 0..wit.inc.len() / 2 {
                assert_eq!(
                    dense.v_group_active(ai, g),
                    paged.v_group_active(ai, g),
                    "post-bind ai={ai} g={g}"
                );
            }
        }
        drop(paged);
        assert_eq!(plan.store.active_tables(), 0);
        assert_eq!(tagged_fd_count(&tag), 0, "backing fds still open");
        drop(plan);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn paged_write_log_bind_chunk_boundaries_match_dense() {
        let _guard = crate::paged::tests::PAGED_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        // One hot address with > 2 chunks of writes so every bind crosses a
        // CHUNK boundary, including boundaries landing right after an even
        // (`gl`) group marker. Multiple binds shrink `len` each round.
        const T: usize = (1 << 14) * 2 + 7;
        let m0 = vec![7u64; 4];
        let mut state = 0x9e3779b97f4a7c15u64;
        let mut writes = Vec::with_capacity(T);
        let mut inc = Vec::with_capacity(T);
        for _ in 0..T {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            writes.push(if (state >> 33).is_multiple_of(10) { 1 } else { 0 });
            inc.push((state >> 40) & 0xffff);
        }
        let ie = WordEval::new(&[K::ONE; 4]);
        let addrs: [&[u32]; 2] = [&writes, &writes];
        let (mut dense, _, _) = WriteLog::new(&M0Source::Slice(&m0), &addrs, &inc, &ie);
        let (plan, dir, tag) = test_plan(4, 1 << 20, RandomAccessMode::Pinned);
        let mut paged = PagedWriteLog::new(&plan, &M0Source::Slice(&m0), &addrs, &inc, &ie);
        assert_eq!(dense.active, paged.active);
        assert_eq!(dense.off, paged.off);
        assert_eq!(dense.len, paged.len);
        for round in 0..4 {
            let chal = K::from_u128(3 + round as u128);
            dense.bind(chal);
            paged.bind(chal);
            assert_eq!(dense.len, paged.len, "round {round} post-bind len");
            for ai in 0..dense.active.len() {
                let lo = dense.off[ai] as usize;
                let hi = lo + dense.len[ai] as usize;
                for idx in lo..hi {
                    assert_eq!(dense.grp[idx], paged.grp_scratch[idx], "round {round} grp idx={idx}");
                    assert_eq!(
                        dense.v_avg[idx],
                        paged.v_avg.get(idx).unwrap(),
                        "round {round} v_avg idx={idx}"
                    );
                    assert_eq!(
                        dense.v_after[idx],
                        paged.v_after.get(idx).unwrap(),
                        "round {round} v_after idx={idx}"
                    );
                }
            }
        }
        drop(paged);
        assert_eq!(plan.store.active_tables(), 0, "paged tables not released");
        assert_eq!(tagged_fd_count(&tag), 0, "backing fds still open");
        drop(plan);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn paged_cycle_rounds_match_dense_byte_for_byte() {
        let _guard = crate::paged::tests::PAGED_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        for (a, p, n, seed) in [(4usize, 2usize, 4usize, 1u64), (6, 2, 6, 7), (8, 1, 5, 19)] {
            let (params, m0, wit, _info, claims) = small_case(a, 2, p, n, seed);
            let mut tr_dense = Transcript::new(b"3c-rw-test", zks_transcript::Hasher::Sha256);
            let mut tr_paged = Transcript::new(b"3c-rw-test", zks_transcript::Hasher::Sha256);
            let (alpha0, alphas, beta) = coeffs(&mut tr_dense, b"twist/test", p, a);
            let (alpha0p, alphasp, betap) = coeffs(&mut tr_paged, b"twist/test", p, a);
            assert_eq!((alpha0.clone(), alphas.clone(), beta.clone()), (alpha0p, alphasp, betap));
            let dense = rw_sumcheck_sparse(
                &params,
                &M0Source::Slice(&m0),
                None,
                &wit,
                &claims,
                &alpha0,
                &alphas,
                &beta,
                &mut tr_dense,
                b"twist/test/rw",
                None,
            );
            let (plan, dir, tag) = test_plan(a as u32, 1 << 18, RandomAccessMode::Pinned);
            let paged = rw_sumcheck_cycle_rounds_paged(
                &plan,
                &params,
                &M0Source::Slice(&m0),
                None,
                &wit,
                &claims,
                &alpha0,
                &alphas,
                &beta,
                &mut tr_paged,
                b"twist/test/rw",
            );
            assert_eq!(dense, paged, "a={a} p={p} n={n} seed={seed}");
            assert_eq!(plan.store.active_tables(), 0, "all paged tables released");
            assert_eq!(tagged_fd_count(&tag), 0, "backing fds still open");
            drop(plan);
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn paged_cycle_rounds_with_paged_m0_matches_dense() {
        let _guard = crate::paged::tests::PAGED_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let (params, m0, wit, _info, claims) = small_case(6, 2, 2, 4, 23);
        let mut tr_dense = Transcript::new(b"3c-m0-test", zks_transcript::Hasher::Sha256);
        let mut tr_paged = Transcript::new(b"3c-m0-test", zks_transcript::Hasher::Sha256);
        let (alpha0, alphas, beta) = coeffs(&mut tr_dense, b"twist/test", params.p, params.a);
        let (alpha0p, alphasp, betap) = coeffs(&mut tr_paged, b"twist/test", params.p, params.a);
        assert_eq!((alpha0.clone(), alphas.clone(), beta.clone()), (alpha0p, alphasp, betap));
        let dense = rw_sumcheck_sparse(
            &params,
            &M0Source::Slice(&m0),
            None,
            &wit,
            &claims,
            &alpha0,
            &alphas,
            &beta,
            &mut tr_dense,
            b"twist/test/rw",
            None,
        );
        let (plan, dir, tag) = test_plan(params.a as u32, 1 << 18, RandomAccessMode::AddressSorted);
        let map: std::collections::BTreeMap<usize, u64> =
            m0.iter().copied().enumerate().collect();
        let m0_tab = paged::build_sorted_m0(&plan, params.a as u32, &map).unwrap();
        let paged_out = rw_sumcheck_cycle_rounds_paged(
            &plan,
            &params,
            &M0Source::Paged(&m0_tab),
            None,
            &wit,
            &claims,
            &alpha0,
            &alphas,
            &beta,
            &mut tr_paged,
            b"twist/test/rw",
        );
        assert_eq!(dense, paged_out, "paged m0 path");
        assert_eq!(plan.store.active_tables(), 1, "only sorted m0 remains active");
        drop(m0_tab);
        assert_eq!(plan.store.active_tables(), 0, "all paged tables released");
        assert_eq!(tagged_fd_count(&tag), 0, "backing fds still open");
        drop(plan);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn register_twist_with_a24_plan_uses_paged_cycle_rounds_dense_address_rounds() {
        let _guard = crate::paged::tests::PAGED_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        // Production passes the A=24 RAM-budget plan into REG_A=6 twist too.
        // The cycle temporaries must be paged there while the 2^6 address
        // rounds stay dense (3 cycle tables, no hist/vtab tables).
        for (d, p, n, seed) in [(2usize, 2usize, 4usize, 3u64), (3, 1, 5, 11), (2, 1, 0, 5)] {
            let a = 6usize;
            let (params, m0, wit, _info, claims) = small_case(a, d, p, n, seed);
            let mut tr_d = Transcript::new(b"3c-reg-a24-test", zks_transcript::Hasher::Sha256);
            let mut tr_p = Transcript::new(b"3c-reg-a24-test", zks_transcript::Hasher::Sha256);
            let d_out = twist_prove(
                &params,
                &m0,
                &wit,
                &claims,
                &mut tr_d,
                b"twist/test",
                None,
                false,
            );
            let (plan, dir, tag) = test_plan(24, 1 << 18, RandomAccessMode::Pinned);
            let created_before = plan.store.stats().tables_created;
            let p_out = twist_prove_with_plan(
                &params,
                &m0,
                &wit,
                &claims,
                &mut tr_p,
                b"twist/test",
                None,
                false,
                Some(&plan),
            );
            assert_eq!(d_out.0, p_out.0, "proof mismatch a=6 p={p} n={n}");
            assert_eq!(d_out.1, p_out.1, "claims mismatch a=6 p={p} n={n}");
            let created = plan.store.stats().tables_created - created_before;
            // 3 write-log tables + 1 crosses + 3 eq/inc/aval + 3 CSR tables
            // per bind round (r=0 plus n-1 cycle rounds): no hist/vtab because
            // A=6 takes the dense address rounds.
            let expect = if n == 0 { 3 } else { 7 + 3 * n as u64 };
            assert_eq!(
                created, expect,
                "a=6 with A=24 plan must use paged cycle tables and dense address rounds"
            );
            assert!(plan.store.stats().element_writes > 0, "paged cycle tables used");
            assert_eq!(plan.store.active_tables(), 0, "paged tables released");
            assert_eq!(tagged_fd_count(&tag), 0, "backing fds still open");
            drop(plan);
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn paged_crosses_and_csr_view_match_dense_element_for_element() {
        use std::borrow::Cow;
        let _guard = crate::paged::tests::PAGED_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let (a, p, n, seed) = (4usize, 2usize, 4usize, 23u64);
        let (_params, m0, wit, _info, claims) = small_case(a, 2, p, n, seed);
        let np = p + 1;
        let addr_cows: Vec<Cow<'_, [u32]>> = wit
            .ra
            .iter()
            .chain(std::iter::once(&wit.wa))
            .map(|c| c.addrs())
            .collect();
        let addrs: Vec<&[u32]> = addr_cows.iter().map(|c| &c[..]).collect();
        let ie = WordEval::new(&claims.r_o);
        let phis: Vec<PhiEval> = (0..np)
            .map(|x| {
                PhiEval::new(
                    beta_val(x + 1),
                    &(0..a).map(|i| beta_val(x + 10 + i)).collect::<Vec<_>>(),
                )
            })
            .collect();
        let beta: Vec<K> = (0..np).map(|x| beta_val(x + 20)).collect();
        let ts: Vec<K> = (0..4).map(|k| K::t(k as u128)).collect();
        let eqc = SplitEq::new(&claims.r_c);
        let (mut dense_log, aval0, inc_val) =
            WriteLog::new(&M0Source::Slice(&m0), &addrs, &wit.inc, &ie);
        let (plan, dir, tag) = test_plan(a as u32, 1 << 18, RandomAccessMode::Pinned);
        let mut paged_log = PagedWriteLog::new(&plan, &M0Source::Slice(&m0), &addrs, &wit.inc, &ie);
        let half0 = wit.inc.len() / 2;
        let crosses: zks_paged::PagedTable<K> = paged::checked(
            plan.store.table(half0 * np, "tw-crosses-elem-test"),
            "tw-crosses elem test",
        );
        let _ = paged_log.stream_cycle0(
            &addrs, &wit.inc, &ie, &eqc, &phis, &beta, &ts, &M0Source::Slice(&m0), np, &crosses,
        );
        let mut crosses0 = vec![K::ZERO; half0 * np];
        paged::checked(crosses.load_range(0, &mut crosses0), "crosses load");
        for m in 0..half0 {
            let (gl, gr) = (2 * m, 2 * m + 1);
            let w_l = addrs[np - 1][gl];
            let il = inc_val[gl];
            for x in 0..np {
                let mut want = aval0[gl * np + x] + aval0[gr * np + x];
                if addrs[x][gl] == w_l {
                    want += il;
                }
                if addrs[x][gr] == w_l {
                    want += il;
                }
                assert_eq!(crosses0[m * np + x], want, "r0 crosses m={m} x={x}");
            }
        }
        let mut tr = Transcript::new(b"3i-elem-test", zks_transcript::Hasher::Sha256);
        sumcheck_init(&mut tr, b"twist/elem", K::ONE, n + a, 3);
        let chal0 = tr.challenge_k(&sublabel(b"twist/elem", b"/chal"));
        dense_log.bind(chal0);
        let dense_view = rw_bind(
            &RwView::Cycles {
                addrs: &addrs,
                inc_val: inc_val.clone(),
                aval0: aval0.clone(),
                eqc: SplitEq::new(&claims.r_c),
            },
            &crosses0,
            np,
            chal0,
        );
        let mut paged_view = paged_log.stream_cycle0_bind(
            &addrs, &wit.inc, &ie, &eqc, &M0Source::Slice(&m0), np, &plan, &crosses, chal0,
        );
        assert_csr_equal(&dense_view, &paged_view.to_dense(), "r0 bind");
        paged_log.bind(chal0);
        // r=1 round: compare evals, paged crosses and the bound CSR view.
        let half1 = dense_view.len() / 2;
        let mut dense_crosses1 = vec![K::ZERO; half1 * np];
        let mut dense_ev = [K::ZERO; 4];
        for m in 0..half1 {
            let (gl, gr) = (2 * m, 2 * m + 1);
            let (eql, eqr) = (dense_view.eq(gl), dense_view.eq(gr));
            let (il, ir) = (dense_view.inc(gl), dense_view.inc(gr));
            let (mut al, mut ar, mut ac) = (K::ZERO, K::ZERO, K::ZERO);
            let (mut bl, mut br) = (K::ZERO, K::ZERO);
            let (mut sl, mut sr) = (K::ZERO, K::ZERO);
            for x in 0..np {
                let (lk, lv) = dense_view.entries(gl, x);
                let (rk, rv) = dense_view.entries(gr, x);
                let mut cross = K::ZERO;
                let (mut bl_x, mut br_x) = (K::ZERO, K::ZERO);
                for (i, &k) in lk.iter().enumerate() {
                    let v = entry_val(lv, i);
                    cross += v * dense_log.v_group(k as usize, gr, &M0Source::Slice(&m0), &ie);
                    bl_x += v * phis[x].eval(k as usize);
                    if x == p { sl += v; }
                }
                for (i, &k) in rk.iter().enumerate() {
                    let v = entry_val(rv, i);
                    cross += v * dense_log.v_group(k as usize, gl, &M0Source::Slice(&m0), &ie);
                    br_x += v * phis[x].eval(k as usize);
                    if x == p { sr += v; }
                }
                dense_crosses1[m * np + x] = cross;
                let bx = beta[x];
                al += bx * dense_view.aval(gl, x, np);
                ar += bx * dense_view.aval(gr, x, np);
                ac += bx * cross;
                bl += bx * bl_x;
                br += bx * br_x;
            }
            let bp = beta[p];
            dense_ev[0] += eql * (al + bl + bp * il * sl);
            dense_ev[1] += eqr * (ar + br + bp * ir * sr);
            for (slot, &tv) in dense_ev[2..].iter_mut().zip(&ts[2..]) {
                let (c0, c1) = (K::ONE + tv, tv);
                *slot += (c0 * eql + c1 * eqr)
                    * (c0 * c0 * al + c1 * c1 * ar + c0 * c1 * ac + c0 * bl + c1 * br
                        + bp * (c0 * il + c1 * ir) * (c0 * sl + c1 * sr));
            }
        }
        let paged_ev = paged_view.eval_round(
            &paged_log, &M0Source::Slice(&m0), &ie, &phis, &beta, &ts, &crosses,
        );
        assert_eq!(paged_ev, dense_ev, "r=1 evals");
        let mut got_crosses1 = vec![K::ZERO; half1 * np];
        paged::checked(crosses.load_range(0, &mut got_crosses1), "crosses load");
        assert_eq!(got_crosses1, dense_crosses1, "r=1 crosses element-for-element");
        let chal1 = tr.challenge_k(&sublabel(b"twist/elem", b"/chal"));
        let dense_view1 = rw_bind(&dense_view, &dense_crosses1, np, chal1);
        dense_log.bind(chal1);
        paged_view.bind(&plan, &crosses, chal1);
        paged_log.bind(chal1);
        assert_csr_equal(&dense_view1, &paged_view.to_dense(), "r1 bind");
        for ai in 0..dense_log.active.len() {
            for g in [0usize, 1, half1 / 2] {
                assert_eq!(
                    dense_log.v_group_active(ai, g),
                    paged_log.v_group_active(ai, g),
                    "post-bind v_group_active ai={ai} g={g}"
                );
            }
        }
        drop(crosses);
        drop(paged_view);
        drop(paged_log);
        assert_eq!(plan.store.active_tables(), 0, "paged tables released");
        assert_eq!(tagged_fd_count(&tag), 0, "backing fds still open");
        drop(plan);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// F-55: compare the production sparse address-round evaluator directly
    /// against the dense evaluator on the same honest claim (n=0, mixed
    /// nonzero/duplicate/cancelling writes), including `sparse m0` seeding.
    #[test]
    fn f55_sparse_address_rounds_match_dense_directly() {
        use crate::twist_sparse as ts;
        let (params, m0, wit, _info, claims) = small_case(10, 2, 2, 0, 17);
        let (a, p) = (params.a, params.p);
        let np = p + 1;
        let mut tr_dense = Transcript::new(b"f55-direct", zks_transcript::Hasher::Sha256);
        let mut tr_sparse = Transcript::new(b"f55-direct", zks_transcript::Hasher::Sha256);
        let (alpha0, alphas, beta) = coeffs(&mut tr_dense, b"twist/test", p, a);
        let (alpha0s, alphass, betas) = coeffs(&mut tr_sparse, b"twist/test", p, a);
        let addr_cows: Vec<std::borrow::Cow<'_, [u32]>> = wit
            .ra
            .iter()
            .chain(std::iter::once(&wit.wa))
            .map(|c| c.addrs())
            .collect();
        let addrs: Vec<&[u32]> = addr_cows.iter().map(|c| &c[..]).collect();
        let ie = WordEval::new(&claims.r_o);
        let phis: Vec<PhiEval> = (0..np)
            .map(|x| PhiEval::new(alpha0[x], &alphas[x][..a]))
            .collect();
        fn init_view<'s>(
            m0: &M0Source<'_>,
            addrs: &'s [&'s [u32]],
            wit: &TwistWitness,
            claims: &TwistClaims,
            ie: &WordEval,
            beta: &[K],
            phis: &[PhiEval],
            np: usize,
        ) -> (WriteLog, RwView<'s>, K) {
            let p = np - 1;
            let (log, aval0, inc_val) = WriteLog::new(m0, addrs, &wit.inc, ie);
            let view = RwView::Cycles {
                addrs,
                inc_val,
                aval0,
                eqc: SplitEq::new(&claims.r_c),
            };
            let mut cur = beta[p] * view.inc(0);
            for x in 0..np {
                let (ks, vs) = view.entries(0, x);
                let mut b = K::ZERO;
                for (i, &k) in ks.iter().enumerate() {
                    b += entry_val(vs, i) * phis[x].eval(k as usize);
                }
                cur += beta[x] * (view.aval(0, x, np) + b);
            }
            cur = view.eq(0) * cur;
            (log, view, cur)
        }
        let (log, view, cur) =
            init_view(&M0Source::Slice(&m0), &addrs, &wit, &claims, &ie, &beta, &phis, np);
        sumcheck_init(&mut tr_dense, b"twist/test/rw", cur, a, 3);
        sumcheck_init(&mut tr_sparse, b"twist/test/rw", cur, a, 3);
        let msg_label = sublabel(b"twist/test/rw", b"/msg");
        let chal_label = sublabel(b"twist/test/rw", b"/chal");
        let dense = rw_sumcheck_address_rounds_dense(
            a, np, &alpha0, &alphas, &beta, &M0Source::Slice(&m0), &ie, view, log,
            &mut tr_dense, &msg_label, &chal_label, Vec::new(), Vec::new(), cur,
        );
        let (log2, view2, _) =
            init_view(&M0Source::Slice(&m0), &addrs, &wit, &claims, &ie, &beta, &phis, np);
        let tables = ts::initial_hist_tables(&view2, np);
        let m0_sparse: Vec<(u32, u64)> = m0
            .iter()
            .enumerate()
            .filter(|&(_, &w)| w != 0)
            .map(|(k, &w)| (k as u32, w))
            .collect();
        let vtab = ts::build_initial_vtab(
            &M0Source::Slice(&m0), Some(&m0_sparse), &ie, &log2,
        )
        .unwrap();
        let vtab_chunked = ts::build_initial_vtab(&M0Source::Slice(&m0), None, &ie, &log2).unwrap();
        assert_eq!(vtab.keys, vtab_chunked.keys);
        assert_eq!(vtab.vals, vtab_chunked.vals);
        let (eq0, inc0) = (view2.eq(0), view2.inc(0));
        drop((view2, log2));
        let sparse = ts::rw_sumcheck_address_rounds_sparse(
            a, np, &alpha0s, &alphass, &betas, eq0, inc0, tables, vtab,
            &mut tr_sparse, &msg_label, &chal_label, &mut Vec::new(), &mut Vec::new(), cur, 0.0,
        );
        assert_eq!(dense, sparse, "sparse evaluator must equal dense");
    }

    /// F-55: all-zero `hist` (zero reads/writes/inc/M_0) and `n=0` mixed
    /// cases, forced sparse vs forced dense, plus repeated proofs.
    #[test]
    fn f55_all_zero_hist_n0_and_repeated_proofs() {
        use crate::twist_sparse as ts;
        for &(n, zero_all) in &[(0usize, true), (0usize, false), (5usize, true)] {
            let (a, d, p, ell) = (10usize, 2usize, 2usize, 6usize);
            let nk = 1usize << a;
            let t = 1usize << n;
            let mut m0 = vec![0u64; nk];
            if !zero_all {
                m0[3] = 17;
                m0[7] = 31;
            }
            let reads = vec![vec![0usize; t]; p];
            let writes = vec![0usize; t];
            let new_words = vec![if zero_all { 0u64 } else { 17u64 }; t];
            let params = TwistParams {
                name: format!("f55-zero-n{n}-{zero_all}"),
                a, d, p, n, ell,
            };
            let (wit, info) = build_witness(&params, &m0, &reads, &writes, &new_words);
            let r_o: Vec<K> = (0..ell).map(|i| K::from_u128(i as u128 * 5 + 1)).collect();
            let r_c: Vec<K> = (0..n).map(|i| K::from_u128(i as u128 * 9 + 2)).collect();
            let claims = honest_claims(&params, &info, &r_o, &r_c);
            let fin_words = (0..4).map(|i| info.final_state[i]).collect();
            let fin = FinalMem { m: 2, s_out: 0, words: fin_words };
            let mut proofs = Vec::new();
            for round in 0..2 {
                let force = if round == 0 { Some(false) } else { Some(true) };
                let mut tr = Transcript::new_default(b"f55-zero");
                let (proof, out) = ts::with_forced(force, || {
                    twist_prove_m0(
                        &params, &M0Source::Slice(&m0), &wit, &claims, &mut tr,
                        b"T", Some(&fin), true,
                    )
                });
                let m0_bit = m0_table(&m0, a, ell);
                let m0_eval = |pt: &[K]| mle_eval_bits(&m0_bit, pt);
                let verified = twist_verify(
                    &params, &m0_eval, &claims, &proof,
                    &mut Transcript::new_default(b"f55-zero"), b"T", Some(&fin), true,
                )
                .expect("twist verify");
                assert_eq!(verified, out);
                proofs.push(proof);
            }
            assert_eq!(proofs[0], proofs[1], "sparse/dense mismatch for n={n} zero_all={zero_all}");
        }
    }

    fn beta_val(i: usize) -> K {
        K::from_u128((i as u128) * 0x9e37_79b9_7f4a_7c15 + 3)
    }

    fn assert_csr_equal(dense: &RwView<'_>, paged: &RwView<'_>, ctx: &str) {
        match (dense, paged) {
            (
                RwView::Csr { eq: deq, inc: dinc, aval: dav, off: doff, keys: dk, vals: dv },
                RwView::Csr { eq: peq, inc: pinc, aval: pav, off: poff, keys: pk, vals: pv },
            ) => {
                assert_eq!(deq, peq, "{ctx} eq");
                assert_eq!(dinc, pinc, "{ctx} inc");
                assert_eq!(dav, pav, "{ctx} aval");
                assert_eq!(doff, poff, "{ctx} off");
                assert_eq!(dk, pk, "{ctx} keys");
                assert_eq!(dv, pv, "{ctx} vals");
            }
            _ => panic!("{ctx}: expected Csr views"),
        }
    }
}
