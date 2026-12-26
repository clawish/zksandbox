//! F-48e.4 — bounded paging of the level-0 Ligerito PCS prover tables.
//!
//! Feature-gated (`paged`): enabled by `zks-prover`, never in the verifier
//! build. When a shared `zks-paged` store is registered (A>=24 paging active),
//! the large level-0 tables (`pack_packed`, `eq_table`, `a_table`, sumcheck
//! binding, the coset NTT encode and the Merkle layers) live in that single
//! bounded store instead of 256 MiB heap `Vec`s. All arithmetic, transcript
//! messages and proof bytes are identical to the dense path; levels >= 1 are
//! small and stay dense.

use rayon::prelude::*;
use std::collections::BTreeSet;

use zks_field::K;
use zks_paged::{BlockStore, PagedError, PagedTable};
use zks_sumcheck::{
    BitSource, SumcheckProof, eq_table, interpolate_eval, sumcheck_init, sumcheck_round_evals_mul2,
};
use zks_transcript::{Hasher, Transcript};

use crate::ligerito::{
    LevelData, LevelOpening, LigeritoParams, LigeritoProof, fold_table, sample_indices,
};
use crate::merkle::{self, Digest, MerkleTree};
use crate::ntt;
use crate::ring_switch::{KAPPA, RingSwitchProof, transpose_bits};

/// Dense level tables at least this large use rayon (same as ligerito).
const PAR_THRESHOLD: usize = 1 << 14;

/// Checked-store shim for the infallible PCS prover surface.
///
/// Paged I/O, cache-lock, space or budget errors are out-of-model host
/// failures (documented in `spec/notes/p11-explicit-paging.md` §"Paged I/O
/// failure policy"): the `BitPCS`/PCS trait methods cannot return a
/// `PagedError`, so this aborts the prover before any proof or receipt is
/// emitted, matching `zks-memcheck::paged::checked`. Propagating `Result`
/// through the top-level prove path is tracked as a follow-up; it cannot
/// leave a partial proof on disk because the CLI writes only after prove
/// returns.
fn ok<T>(r: Result<T, PagedError>) -> T {
    r.unwrap_or_else(|e| {
        panic!(
            "out-of-model host failure: zks-paged PCS operation failed: {e}; no proof and no receipt produced"
        )
    })
}

fn sublabel(label: &[u8], suffix: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(label.len() + suffix.len());
    out.extend_from_slice(label);
    out.extend_from_slice(suffix);
    out
}

/// Element chunk that fits one cache block (`block_bytes / 16`).
fn chunk_elems(store: &BlockStore) -> usize {
    (store.config().block_bytes / std::mem::size_of::<K>()).max(1)
}

// ---------------------------------------------------------------- Merkle tree

/// Bounded paged Merkle tree: every layer is a `PagedTable<u8>` in the shared
/// store (leaves first, root last), with the exact layering/padding of
/// [`MerkleTree`].
pub struct PagedTree {
    num_leaves: usize,
    dsz: usize,
    layers: Vec<PagedTable<u8>>,
}

impl std::fmt::Debug for PagedTree {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PagedTree")
            .field("num_leaves", &self.num_leaves)
            .field("dsz", &self.dsz)
            .field("layers", &self.layers.len())
            .finish()
    }
}

impl PagedTree {
    fn build(store: &BlockStore, h: Hasher, leaves: PagedTable<u8>, num_leaves: usize) -> Self {
        let dsz = h.digest_size();
        assert!(num_leaves >= 1, "a Merkle tree needs at least one leaf");
        let depth = merkle::tree_depth(num_leaves);
        let padded = 1usize << depth;
        let mut layer0 = leaves;
        if padded > num_leaves {
            // Pad to the next power of two with empty hashes.
            let padded_tab: PagedTable<u8> = ok(store.table(padded * dsz, "pcs-leaves-pad"));
            let chunk = 16384usize.min(num_leaves * dsz);
            let mut buf = vec![0u8; chunk];
            let mut off = 0usize;
            while off < num_leaves * dsz {
                let n = (num_leaves * dsz - off).min(chunk);
                ok(layer0.load_range(off, &mut buf[..n]));
                ok(padded_tab.store_range(off, &buf[..n]));
                off += n;
            }
            let empty = merkle::empty_hash(h);
            let mut eoff = num_leaves * dsz;
            let total = padded * dsz;
            while eoff < total {
                let n = (total - eoff).min(empty.len() * 4096);
                let copies = n.div_ceil(empty.len());
                let mut ebuf = Vec::with_capacity(copies * empty.len());
                for _ in 0..copies {
                    ebuf.extend_from_slice(&empty);
                }
                ok(padded_tab.store_range(eoff, &ebuf[..n]));
                eoff += n;
            }
            drop(layer0);
            layer0 = padded_tab;
        }
        let mut layers = vec![layer0];
        let mut cur_nodes = padded;
        let chunk_nodes = 4096usize;
        while cur_nodes > 1 {
            let next_nodes = cur_nodes / 2;
            let next: PagedTable<u8> = ok(store.table(next_nodes * dsz, "pcs-node"));
            let mut prev_buf = vec![0u8; chunk_nodes * 2 * dsz];
            let mut next_buf = vec![0u8; chunk_nodes * dsz];
            let prev = layers.last().expect("layers");
            let mut off = 0usize;
            while off < next_nodes {
                let n = (next_nodes - off).min(chunk_nodes);
                ok(prev.load_range(off * 2 * dsz, &mut prev_buf[..n * 2 * dsz]));
                next_buf[..n * dsz]
                    .par_chunks_mut(dsz)
                    .enumerate()
                    .for_each(|(j, out)| {
                        let pair = &prev_buf[j * 2 * dsz..(j + 1) * 2 * dsz];
                        merkle::hash_node_into(h, &pair[..dsz], &pair[dsz..], out);
                    });
                ok(next.store_range(off * dsz, &next_buf[..n * dsz]));
                off += n;
            }
            layers.push(next);
            cur_nodes = next_nodes;
        }
        PagedTree {
            num_leaves,
            dsz,
            layers,
        }
    }

    pub fn num_leaves(&self) -> usize {
        self.num_leaves
    }

    pub fn root(&self) -> Digest {
        let mut out = vec![0u8; self.dsz];
        ok(self.layers.last().expect("layers").load_range(0, &mut out));
        out
    }

    /// Deduplicated multi-path for strictly ascending `indices`.
    pub fn open(&self, indices: &[usize]) -> Result<Vec<Digest>, zks_sumcheck::VerificationError> {
        merkle::check_indices(indices, self.num_leaves)?;
        let dsz = self.dsz;
        let mut auth = Vec::new();
        let mut cur: Vec<usize> = indices.to_vec();
        for lvl in 0..self.layers.len() - 1 {
            let layer = &self.layers[lvl];
            let s: BTreeSet<usize> = cur.iter().copied().collect();
            for &i in &cur {
                let sib = i ^ 1;
                if !s.contains(&sib) {
                    let mut buf = vec![0u8; dsz];
                    ok(layer.load_range(sib * dsz, &mut buf));
                    auth.push(buf);
                }
            }
            let next: BTreeSet<usize> = cur.iter().map(|&i| i >> 1).collect();
            cur = next.into_iter().collect();
        }
        Ok(auth)
    }
}

/// Prover state of the paged packed path: level-0 parameters, the paged
/// Merkle tree and the shared store handle.
pub struct PagedLevel0 {
    pub store: BlockStore,
    pub k: usize,
    pub r: usize,
    pub tree: PagedTree,
}

impl std::fmt::Debug for PagedLevel0 {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PagedLevel0")
            .field("k", &self.k)
            .field("r", &self.r)
            .field("tree", &self.tree)
            .finish()
    }
}

// ------------------------------------------------------------ table builders

/// Streaming `eq_table(r)` into a paged table (same index order/values as
/// `zks_sumcheck::eq_table`; only small split tables `lo`/`hi` are dense).
pub(crate) fn eq_table_paged(store: &BlockStore, r: &[K], tag: &str) -> PagedTable<K> {
    let n = r.len();
    let nk = 1usize << n;
    let tab: PagedTable<K> = ok(store.table(nk, tag));
    if n == 0 {
        ok(tab.set(0, K::ONE));
        return tab;
    }
    if nk < (1 << 14) || n < 4 {
        ok(tab.store_range(0, &eq_table(r)));
        return tab;
    }
    let h = (n / 2).clamp(2, 13);
    let lo = eq_table(&r[..h]);
    let hi = eq_table(&r[h..]);
    let lo_len = 1usize << h;
    let mut buf = vec![K::ZERO; lo_len];
    for (v_hi, &h_val) in hi.iter().enumerate() {
        for (dst, &lv) in buf.iter_mut().zip(&lo) {
            *dst = lv * h_val;
        }
        ok(tab.store_range(v_hi * lo_len, &buf));
    }
    tab
}

/// `pack_packed(bits)` into a paged table (word pairs → `K`, sequential).
fn write_packed_into(store: &BlockStore, bits: &dyn BitSource, tab: &PagedTable<K>) {
    let bit_len = bits.bit_len();
    assert!(
        bit_len.is_multiple_of(crate::ring_switch::W),
        "bit vector length must be a multiple of 128"
    );
    let n = bit_len / crate::ring_switch::W;
    assert_eq!(tab.len(), n, "pack_packed_paged: table length mismatch");
    let chunk = chunk_elems(store).min(n.max(1));
    let mut kbuf = vec![K::ZERO; chunk];
    let mut wbuf = vec![0u64; 2 * chunk];
    let mut idx = 0usize;
    while idx < n {
        let m = (n - idx).min(chunk);
        bits.read_words(2 * idx, &mut wbuf[..2 * m]);
        for j in 0..m {
            let lo = u128::from(wbuf[2 * j]);
            let hi = u128::from(wbuf[2 * j + 1]);
            kbuf[j] = K::from_u128(lo | (hi << 64));
        }
        ok(tab.store_range(idx, &kbuf[..m]));
        idx += m;
    }
}

pub(crate) fn pack_packed_paged(
    store: &BlockStore,
    bits: &dyn BitSource,
    tag: &str,
) -> PagedTable<K> {
    let bit_len = bits.bit_len();
    assert!(
        bit_len.is_multiple_of(crate::ring_switch::W),
        "bit vector length must be a multiple of 128"
    );
    let n = bit_len / crate::ring_switch::W;
    let tab: PagedTable<K> = ok(store.table(n, tag));
    write_packed_into(store, bits, &tab);
    tab
}

/// `pack_packed` partial evaluations streamed from any [`BitSource`] (paged
/// witness `g` or dense bits): same s_j values as
/// `ring_switch::partial_evals_packed`, reading whole hi-blocks sequentially in
/// bounded chunks (bit 128*v+j with eq split lo*hi).
fn partial_evals_source(bits: &dyn BitSource, r_hi: &[K]) -> Vec<K> {
    let bit_len = bits.bit_len();
    assert!(
        bit_len.is_multiple_of(crate::ring_switch::W),
        "bit vector length must be a multiple of 128"
    );
    let blocks = bit_len / crate::ring_switch::W;
    assert_eq!(blocks, 1usize << r_hi.len(), "partial_evals_source: length");
    let h = r_hi.len() / 2;
    let (lo, hi) = (eq_table(&r_hi[..h]), eq_table(&r_hi[h..]));
    let lo_len = 1usize << h;
    let mut acc = [0u128; crate::ring_switch::W];
    let chunk_v = 4096usize.min(lo_len).max(1);
    let mut wbuf = vec![0u64; 2 * chunk_v];
    for (vh, &hv) in hi.iter().enumerate() {
        let mut local = [0u128; crate::ring_switch::W];
        let v_base = vh * lo_len;
        let mut vl0 = 0usize;
        while vl0 < lo_len {
            let m = (lo_len - vl0).min(chunk_v);
            bits.read_words(2 * (v_base + vl0), &mut wbuf[..2 * m]);
            for j in 0..m {
                let (w0, w1) = (wbuf[2 * j], wbuf[2 * j + 1]);
                if (w0 | w1) == 0 {
                    continue;
                }
                let e = lo[vl0 + j].value();
                let mut m0 = w0;
                while m0 != 0 {
                    let b = m0.trailing_zeros() as usize;
                    m0 &= m0 - 1;
                    local[b] ^= e;
                }
                let mut m1 = w1;
                while m1 != 0 {
                    let b = m1.trailing_zeros() as usize;
                    m1 &= m1 - 1;
                    local[64 + b] ^= e;
                }
            }
            vl0 += m;
        }
        for i in 0..crate::ring_switch::W {
            if local[i] != 0 {
                acc[i] ^= (K::from_u128(local[i]) * hv).value();
            }
        }
    }
    acc.into_iter().map(K::from_u128).collect()
}

/// Streaming `a_table(r_hi, rho)` into a paged table (same arithmetic as
/// `zks_pcs::ring_switch::a_table`).
fn a_table_paged(store: &BlockStore, r_hi: &[K], rho: &[K]) -> PagedTable<K> {
    let er: Vec<u128> = eq_table(rho).iter().map(|e| e.value()).collect();
    let mut base_lut = [[0u128; 256]; 16];
    for (byte_idx, table) in base_lut.iter_mut().enumerate() {
        for b in 1..256usize {
            let bit = b.trailing_zeros() as usize;
            let idx = 8 * byte_idx + bit;
            let val = if idx < er.len() { er[idx] } else { 0 };
            table[b] = table[b & (b - 1)] ^ val;
        }
    }
    let eval_l = |z: u128| -> u128 {
        let bytes = z.to_le_bytes();
        let mut acc = 0u128;
        for (byte_idx, &b) in bytes.iter().enumerate() {
            acc ^= base_lut[byte_idx][b as usize];
        }
        acc
    };
    let n = 1usize << r_hi.len();
    let tab: PagedTable<K> = ok(store.table(n, "pcs-a"));
    if r_hi.len() >= 14 {
        let h_lo = (r_hi.len() - 6).clamp(10, 18);
        let lo = eq_table(&r_hi[..h_lo]);
        let hi = eq_table(&r_hi[h_lo..]);
        let lo_len = 1usize << h_lo;
        let mut out = vec![K::ZERO; lo_len];
        for (v_hi, &y) in hi.iter().enumerate() {
            let mut lut_y = [[0u128; 256]; 16];
            for (byte_idx, table) in lut_y.iter_mut().enumerate() {
                let mut basis = [0u128; 8];
                for (bit, b_val) in basis.iter_mut().enumerate() {
                    let k = 8 * byte_idx + bit;
                    let prod = (K::from_u128(1u128 << k) * y).value();
                    *b_val = eval_l(prod);
                }
                for b in 1..256usize {
                    let bit = b.trailing_zeros() as usize;
                    table[b] = table[b & (b - 1)] ^ basis[bit];
                }
            }
            for (dst, &x) in out.iter_mut().zip(&lo) {
                let bytes = x.value().to_le_bytes();
                let mut acc = 0u128;
                for (byte_idx, &b) in bytes.iter().enumerate() {
                    acc ^= lut_y[byte_idx][b as usize];
                }
                *dst = K::from_u128(acc);
            }
            ok(tab.store_range(v_hi * lo_len, &out));
        }
        return tab;
    }
    let h = r_hi.len() / 2;
    let (lo, hi) = (eq_table(&r_hi[..h]), eq_table(&r_hi[h..]));
    let mask = (1usize << h) - 1;
    let chunk = chunk_elems(store).min(n.max(1));
    let mut buf = vec![K::ZERO; chunk];
    let mut off = 0usize;
    while off < n {
        let m = (n - off).min(chunk);
        for j in 0..m {
            let v = off + j;
            buf[j] = K::from_u128(eval_l((lo[v & mask] * hi[v >> h]).value()));
        }
        ok(tab.store_range(off, &buf[..m]));
        off += m;
    }
    tab
}

// ------------------------------------------------------------- paged sumcheck

fn round_evals_mul2_paged(
    store: &BlockStore,
    a: &PagedTable<K>,
    b: &PagedTable<K>,
    len: usize,
) -> [K; 3] {
    let half = len / 2;
    let pairs = (chunk_elems(store) / 2).max(1);
    let mut abuf = vec![K::ZERO; pairs * 2];
    let mut bbuf = vec![K::ZERO; pairs * 2];
    let mut acc = [K::ZERO; 3];
    let mut i = 0usize;
    while i < half {
        let n = (half - i).min(pairs);
        ok(a.load_range(2 * i, &mut abuf[..2 * n]));
        ok(b.load_range(2 * i, &mut bbuf[..2 * n]));
        let ev = sumcheck_round_evals_mul2(&abuf[..2 * n], &bbuf[..2 * n]);
        for k in 0..3 {
            acc[k] += ev[k];
        }
        i += n;
    }
    acc
}

fn bind_low_paged(store: &BlockStore, tab: &PagedTable<K>, len: usize, r: K) {
    assert!(len.is_multiple_of(2), "bind_low: table length must be even");
    let half = len / 2;
    let pairs = (chunk_elems(store) / 2).max(1);
    let mut buf = vec![K::ZERO; pairs * 2];
    let mut out = vec![K::ZERO; pairs];
    let mut i = 0usize;
    while i < half {
        let n = (half - i).min(pairs);
        ok(tab.load_range(2 * i, &mut buf[..2 * n]));
        for j in 0..n {
            let (a, b) = (buf[2 * j], buf[2 * j + 1]);
            out[j] = a + r * (a + b);
        }
        ok(tab.store_range(i, &out[..n]));
        i += n;
    }
}

/// `sumcheck_prove_rounds` for two paged tables with the degree-2 product
/// combine (`v[0] * v[1]`), binding `rounds` low variables in place. Returns
/// `(proof, challenges, bound_a, bound_b, new_len)`; the bound tables have
/// `new_len = len >> rounds` valid leading entries. Transcript identical to
/// `zks_sumcheck::sumcheck_prove_rounds`.
#[allow(clippy::too_many_arguments)]
fn sumcheck_prove_rounds_mul2_paged(
    store: &BlockStore,
    a: PagedTable<K>,
    b: PagedTable<K>,
    len: usize,
    claim: K,
    rounds: usize,
    tr: &mut Transcript,
    label: &[u8],
) -> (SumcheckProof, Vec<K>, PagedTable<K>, PagedTable<K>, usize) {
    assert!(
        len.is_power_of_two(),
        "tables must have power-of-two length"
    );
    assert!(
        rounds <= len.trailing_zeros() as usize,
        "more rounds than table variables"
    );
    sumcheck_init(tr, label, claim, rounds, 2);
    let msg_label = sublabel(label, b"/msg");
    let chal_label = sublabel(label, b"/chal");
    let mut msgs = Vec::with_capacity(rounds);
    let mut rs = Vec::with_capacity(rounds);
    let mut cur = claim;
    let mut cur_len = len;
    for _ in 0..rounds {
        let ev = round_evals_mul2_paged(store, &a, &b, cur_len);
        assert_eq!(
            ev[0] + ev[1],
            cur,
            "claim inconsistent with tables (g(0)+g(1) != claim)"
        );
        let msg = vec![ev[0], ev[2]];
        tr.absorb_ks(&msg_label, &msg);
        let r = tr.challenge_k(&chal_label);
        msgs.push(msg);
        rs.push(r);
        cur = interpolate_eval(&ev, r);
        bind_low_paged(store, &a, cur_len, r);
        bind_low_paged(store, &b, cur_len, r);
        cur_len /= 2;
    }
    (SumcheckProof { round_msgs: msgs }, rs, a, b, cur_len)
}

// ---------------------------------------------------------------- ring switch

/// Paged counterpart of `ring_switch::rs_prove_packed_value`: identical s, y,
/// transcript and proof; ring-switch `p` and `a` tables live in the shared
/// store and the sumcheck streams over them.
pub(crate) fn rs_prove_packed_value_paged(
    store: &BlockStore,
    bits: &dyn BitSource,
    r: &[K],
    tr: &mut Transcript,
) -> (RingSwitchProof, Vec<K>, K, K) {
    let ell = r.len();
    assert!(
        ell > KAPPA && bits.bit_len() == 1usize << ell,
        "need ell >= 8 and 2^ell bits"
    );
    let s = partial_evals_source(bits, &r[KAPPA..]);
    let y = eq_table(&r[..KAPPA])
        .iter()
        .zip(&s)
        .fold(K::ZERO, |acc, (&e, &sj)| acc + e * sj);
    tr.absorb_ks(b"rs/point", r);
    tr.absorb_k(b"rs/value", y);
    tr.absorb_ks(b"rs/s", &s);
    let rho = tr.challenge_ks(b"rs/rho", KAPPA);
    let c = transpose_bits(&s);
    let target = eq_table(&rho)
        .iter()
        .zip(&c)
        .fold(K::ZERO, |acc, (&e, &ci)| acc + e * ci);
    let p = pack_packed_paged(store, bits, "pcs-rs-p");
    let a = a_table_paged(store, &r[KAPPA..], &rho);
    let n = 1usize << (ell - KAPPA);
    let (proof, r_s, p_tab, a_tab, final_len) =
        sumcheck_prove_rounds_mul2_paged(store, p, a, n, target, ell - KAPPA, tr, b"rs/sumcheck");
    assert_eq!(final_len, 1);
    let v = ok(p_tab.get(0));
    let _ = ok(a_tab.get(0));
    (RingSwitchProof { s, sumcheck: proof }, r_s, v, y)
}

// -------------------------------------------------------------- NTT + commit

/// In-place additive NTT of one coset on a paged column-major `rows × cols`
/// table (`buf[row + rows * q]`). Equivalent to `ntt::encode_coset_col_major`
/// stage by stage, streaming cache-block chunks through the paged table.
fn encode_coset_paged(
    store: &BlockStore,
    tab: &PagedTable<K>,
    rows: usize,
    cols: usize,
    log_rate: usize,
    coset: usize,
) {
    assert!(
        rows.is_power_of_two() && cols.is_power_of_two() && tab.len() == rows * cols,
        "encode_coset_paged: dimensions must be powers of two matching table length"
    );
    let mu = cols.trailing_zeros() as usize;
    if mu == 0 {
        return;
    }
    let m = mu + log_rate;
    let wh = ntt::wh_table_paged(m);
    let t_cosets: Vec<u128> = (0..mu)
        .map(|i| {
            let mut t = 0u128;
            for d_hi in 0..log_rate {
                if (coset >> d_hi) & 1 == 1 {
                    t ^= wh[i][mu + d_hi].value();
                }
            }
            t
        })
        .collect();
    let block_elems = chunk_elems(store);
    for i in (0..mu).rev() {
        let half = (1usize << i) * rows;
        let blocks = 1usize << (mu - 1 - i);
        let tk_of = |c: usize| -> K {
            let mut t = t_cosets[i];
            for d_lo in 0..(mu - 1 - i) {
                if (c >> d_lo) & 1 == 1 {
                    t ^= wh[i][i + 1 + d_lo].value();
                }
            }
            K::from_u128(t)
        };
        if 2 * half <= block_elems {
            let per_chunk = (block_elems / (2 * half)).max(1);
            let mut buf = vec![K::ZERO; per_chunk * 2 * half];
            let mut c0 = 0usize;
            while c0 < blocks {
                let nb = (blocks - c0).min(per_chunk);
                let elems = nb * 2 * half;
                ok(tab.load_range(c0 * 2 * half, &mut buf[..elems]));
                for b in 0..nb {
                    let tk = tk_of(c0 + b);
                    let block = &mut buf[b * 2 * half..(b + 1) * 2 * half];
                    let (lo, hi) = block.split_at_mut(half);
                    if tk == K::ZERO {
                        for (l, h) in lo.iter().zip(hi.iter_mut()) {
                            *h += *l;
                        }
                    } else {
                        for (l, h) in lo.iter_mut().zip(hi.iter_mut()) {
                            let new_lo = *l + tk * *h;
                            *l = new_lo;
                            *h += new_lo;
                        }
                    }
                }
                ok(tab.store_range(c0 * 2 * half, &buf[..elems]));
                c0 += nb;
            }
        } else {
            let chunk = block_elems.min(half).max(1);
            let mut lobuf = vec![K::ZERO; chunk];
            let mut hibuf = vec![K::ZERO; chunk];
            for c in 0..blocks {
                let tk = tk_of(c);
                let base = 2 * c * half;
                let mut off = 0usize;
                while off < half {
                    let n = (half - off).min(chunk);
                    ok(tab.load_range(base + off, &mut lobuf[..n]));
                    ok(tab.load_range(base + half + off, &mut hibuf[..n]));
                    if tk == K::ZERO {
                        for j in 0..n {
                            hibuf[j] += lobuf[j];
                        }
                    } else {
                        for j in 0..n {
                            let new_lo = lobuf[j] + tk * hibuf[j];
                            lobuf[j] = new_lo;
                            hibuf[j] += new_lo;
                        }
                    }
                    ok(tab.store_range(base + off, &lobuf[..n]));
                    ok(tab.store_range(base + half + off, &hibuf[..n]));
                    off += n;
                }
            }
        }
    }
}

fn hash_col_slice_into_local(h: Hasher, col: &[K], out: &mut [u8]) {
    if col.len() <= 64 {
        let mut buf = [0u8; 64 * 16];
        for (i, x) in col.iter().enumerate() {
            buf[16 * i..16 * (i + 1)].copy_from_slice(&x.to_bytes());
        }
        merkle::hash_leaf_into(h, &buf[..16 * col.len()], out);
    } else {
        let mut bytes = Vec::with_capacity(16 * col.len());
        for x in col {
            bytes.extend_from_slice(&x.to_bytes());
        }
        merkle::hash_leaf_into(h, &bytes, out);
    }
}

/// Dense stripped level commit for an arbitrary `(k, r)` (levels >= 1 in the
/// paged open path; equivalent to `ligerito::commit_stripped` at level 0).
fn commit_stripped_level(h: Hasher, table: Vec<K>, k: usize, r: usize) -> (Digest, LevelData) {
    let rows = 1usize << k;
    let cols = table.len() / rows;
    let num_cosets = 1usize << r;
    let n_cw = cols << r;
    let dsz = h.digest_size();
    let mut flat_leaves = vec![0u8; n_cw * dsz];
    let mut owned = table;
    let mut buf = if num_cosets > 1 {
        vec![K::ZERO; owned.len()]
    } else {
        Vec::new()
    };
    for coset in 0..num_cosets {
        let slice: &mut [K] = if coset + 1 < num_cosets {
            buf.copy_from_slice(&owned);
            &mut buf
        } else {
            drop(std::mem::take(&mut buf));
            &mut owned
        };
        ntt::encode_coset_col_major(slice, rows, cols, r, coset);
        let coset_out = &mut flat_leaves[coset * cols * dsz..(coset + 1) * cols * dsz];
        coset_out
            .par_chunks_mut(dsz)
            .zip(slice.par_chunks(rows))
            .for_each(|(out, col)| hash_col_slice_into_local(h, col, out));
    }
    drop(owned);
    let tree = MerkleTree::from_flat_leaf_hashes(h, n_cw, flat_leaves);
    let root = tree.root();
    (
        root,
        LevelData {
            f: Vec::new(),
            k,
            r,
            cw: Vec::new(),
            tree,
        },
    )
}

/// Streaming `fold_table` over a paged level table (`er` length `2^k` small).
fn fold_table_paged(
    store: &BlockStore,
    tab: &PagedTable<K>,
    f_len: usize,
    k: usize,
    rho: &[K],
) -> Vec<K> {
    let rows = 1usize << k;
    let er = eq_table(rho);
    let cols = f_len / rows;
    let cols_per_chunk = (chunk_elems(store) / rows).max(1);
    let mut buf = vec![K::ZERO; cols_per_chunk * rows];
    let mut out = vec![K::ZERO; cols];
    let mut c0 = 0usize;
    while c0 < cols {
        let n = (cols - c0).min(cols_per_chunk);
        ok(tab.load_range(c0 * rows, &mut buf[..n * rows]));
        for j in 0..n {
            let mut acc = K::ZERO;
            for (&e, &x) in er.iter().zip(&buf[j * rows..(j + 1) * rows]) {
                acc += e * x;
            }
            out[c0 + j] = acc;
        }
        c0 += n;
    }
    out
}

/// Streaming `columns_consuming` (stripped level): for each active coset, pack
/// a fresh paged level-0 table from `bits`, encode that coset, and extract the
/// queried columns. Only the queried small columns are returned.
fn columns_consuming_paged(
    store: &BlockStore,
    k: usize,
    r: usize,
    num_leaves: usize,
    qs: &[usize],
    bits: &dyn BitSource,
) -> Vec<Vec<K>> {
    let rows = 1usize << k;
    let f_len = bits.bit_len() / crate::ring_switch::W;
    let cols = f_len / rows;
    assert_eq!(
        num_leaves,
        cols << r,
        "columns_consuming_paged: table size does not match the tree"
    );
    let active: Vec<usize> = (0..(1usize << r))
        .filter(|&coset| {
            let (q_lo, q_hi) = (coset * cols, (coset + 1) * cols);
            qs.iter().any(|&q| q >= q_lo && q < q_hi)
        })
        .collect();
    let mut out = vec![Vec::new(); qs.len()];
    if active.is_empty() {
        return out;
    }
    // Reuse one paged f table across active cosets: refill it with the packed
    // bits before each coset encode instead of creating/dropping a fresh table
    // and backing fd per coset.
    let f: PagedTable<K> = ok(store.table(f_len, "pcs-cols-f"));
    for coset in active {
        let (q_lo, q_hi) = (coset * cols, (coset + 1) * cols);
        write_packed_into(store, bits, &f);
        encode_coset_paged(store, &f, rows, cols, r, coset);
        for (slot, &q) in out.iter_mut().zip(qs) {
            if q >= q_lo && q < q_hi {
                let q_local = q - q_lo;
                let mut col = vec![K::ZERO; rows];
                ok(f.load_range(q_local * rows, &mut col));
                *slot = col;
            }
        }
    }
    drop(f);
    out
}

/// Paged level-0 commit: pack `bits` and run the coset encode + column hashing
/// into paged leaf/merkle layers in the shared store. Returns the identical
/// root and the paged level-0 state.
pub(crate) fn commit_packed_paged(
    store: &BlockStore,
    p: &LigeritoParams,
    h: Hasher,
    bits: &dyn BitSource,
) -> (Digest, PagedLevel0) {
    assert_eq!(
        bits.bit_len(),
        1usize << (p.n + KAPPA),
        "BitPCS: bit vector length does not match params"
    );
    let (k, r) = (p.ks[0], p.rs[0]);
    let rows = 1usize << k;
    let cols = (1usize << p.n) / rows;
    let num_cosets = 1usize << r;
    let n_cw = cols << r;
    let dsz = h.digest_size();
    let leaves: PagedTable<u8> = ok(store.table(n_cw * dsz, "pcs-leaves"));
    let cols_per_chunk = (chunk_elems(store) / rows).max(1);
    let mut cbuf = vec![K::ZERO; cols_per_chunk * rows];
    let mut hbuf = vec![0u8; cols_per_chunk * dsz];
    // One paged f table refilled per coset (no per-coset table/fd churn).
    let f: PagedTable<K> = ok(store.table(1usize << p.n, "pcs-f"));
    for coset in 0..num_cosets {
        write_packed_into(store, bits, &f);
        encode_coset_paged(store, &f, rows, cols, r, coset);
        let mut q0 = 0usize;
        while q0 < cols {
            let nq = (cols - q0).min(cols_per_chunk);
            ok(f.load_range(q0 * rows, &mut cbuf[..nq * rows]));
            hbuf[..nq * dsz]
                .par_chunks_mut(dsz)
                .enumerate()
                .for_each(|(j, out)| {
                    hash_col_slice_into_local(h, &cbuf[j * rows..(j + 1) * rows], out);
                });
            ok(leaves.store_range((coset * cols + q0) * dsz, &hbuf[..nq * dsz]));
            q0 += nq;
        }
    }
    drop(f);
    let tree = PagedTree::build(store, h, leaves, n_cw);
    let root = tree.root();
    (
        root,
        PagedLevel0 {
            store: store.clone(),
            k,
            r,
            tree,
        },
    )
}

/// Paged level-0 open: identical transcript/proof to `open_owned_repack` with
/// the level-0 `f`, `b`, sumcheck and encode/merkle work streamed through the
/// shared store; levels >= 1 use the dense (small) computations.
#[allow(clippy::too_many_arguments, clippy::needless_range_loop)]
pub(crate) fn open_paged(
    p: &LigeritoParams,
    h: Hasher,
    store: &BlockStore,
    st: PagedLevel0,
    r: &[K],
    y: K,
    tr: &mut Transcript,
    bits: &dyn BitSource,
) -> LigeritoProof {
    assert_eq!(r.len(), p.n, "point has wrong length");
    tr.absorb_ks(b"pcs/point", r);
    tr.absorb_k(b"pcs/value", y);
    let mut c = y;
    let (mut roots, mut scs, mut ops) = (Vec::new(), Vec::new(), Vec::new());
    let mut final_poly = Vec::new();

    // ---- level 0 (paged) ----
    let (k, reps, s, m) = (p.ks[0], p.reps(0), p.sbits(0), p.m_i(0));
    let f_len = 1usize << p.n;
    let cols0 = f_len >> k;
    let b_tab = eq_table_paged(store, r, "pcs-eq");
    let f_tab = pack_packed_paged(store, bits, "pcs-f0");
    let (proof, rho, f_bound, b_bound, bound_len) =
        sumcheck_prove_rounds_mul2_paged(store, f_tab, b_tab, f_len, c, k, tr, b"pcs/sumcheck");
    scs.push(proof);
    assert_eq!(bound_len, cols0, "level-0 bound width mismatch");
    // cp = <g, bp> and the dense leading row slices g (f-side) / bp (b-side).
    let mut cp = K::ZERO;
    let mut g = vec![K::ZERO; cols0];
    let mut bp = vec![K::ZERO; cols0];
    let chunk = chunk_elems(store).min(cols0.max(1));
    let mut fb = vec![K::ZERO; chunk];
    let mut bb = vec![K::ZERO; chunk];
    let mut off = 0usize;
    while off < cols0 {
        let n = (cols0 - off).min(chunk);
        ok(f_bound.load_range(off, &mut fb[..n]));
        ok(b_bound.load_range(off, &mut bb[..n]));
        for j in 0..n {
            cp += fb[j] * bb[j];
        }
        g[off..off + n].copy_from_slice(&fb[..n]);
        bp[off..off + n].copy_from_slice(&bb[..n]);
        off += n;
    }
    drop(f_bound);
    drop(b_bound);
    // Fresh paged original f for folds (the sumcheck consumed the first copy).
    let f_after = pack_packed_paged(store, bits, "pcs-f0b");
    let mut rhos = vec![rho];
    for _ in 1..reps {
        rhos.push(tr.challenge_ks(b"pcs/fold", k));
    }
    let mut f_next = g;
    for rj in &rhos[1..] {
        f_next.extend(fold_table_paged(store, &f_after, f_len, k, rj));
    }
    drop(f_after);
    f_next.resize(1 << (m + s), K::ZERO);
    let last0 = p.levels() == 1;
    let mut nxt_opt = if last0 {
        tr.absorb_ks(b"pcs/final", &f_next);
        None
    } else {
        let (root, nxt) = commit_stripped_level(h, f_next.clone(), p.ks[1], p.rs[1]);
        roots.push(root.clone());
        tr.absorb_bytes(b"pcs/root", &root);
        Some(nxt)
    };
    let idx = sample_indices(tr, p.log_codeword(0), p.ts[0]);
    let cols_data = columns_consuming_paged(store, st.k, st.r, st.tree.num_leaves(), &idx, bits);
    ops.push(LevelOpening {
        columns: cols_data.clone(),
        auth: st.tree.open(&idx).expect("sampled indices are valid"),
    });
    let flat: Vec<K> = cols_data.iter().flatten().copied().collect();
    tr.absorb_ks(b"pcs/cols", &flat);
    if last0 {
        return LigeritoProof {
            roots,
            sumchecks: scs,
            openings: ops,
            final_poly: f_next,
        };
    }
    let betas: Vec<K> = (0..reps).map(|_| tr.challenge_k(b"pcs/beta")).collect();
    let ers: Vec<Vec<K>> = rhos.iter().map(|rj| eq_table(rj)).collect();
    c = cp;
    let mut b_next = bp;
    b_next.resize(1 << (m + s), K::ZERO);
    let off_b = 1 << m;
    let split_rows = ntt::split_basis_rows(&idx, m, p.log_codeword(0));
    let lo_len = 1usize << (m / 2);
    for j in 0..reps {
        let mut pw = K::ONE;
        let mut pws = Vec::with_capacity(idx.len());
        for col in &cols_data {
            pw *= betas[j];
            pws.push(pw);
            let vq = ers[j]
                .iter()
                .zip(col)
                .fold(K::ZERO, |acc, (&e, &x)| acc + e * x);
            c += pw * vq;
        }
        let dst = &mut b_next[j * off_b..(j + 1) * off_b];
        if off_b >= PAR_THRESHOLD {
            dst.par_chunks_mut(lo_len)
                .enumerate()
                .for_each(|(u_hi, chunk)| {
                    for ((lo_q, hi_q), &pw_q) in split_rows.iter().zip(&pws) {
                        let coeff = pw_q * hi_q[u_hi];
                        for (slot, &l) in chunk.iter_mut().zip(lo_q) {
                            *slot += coeff * l;
                        }
                    }
                });
        } else {
            for (u_hi, chunk) in dst.chunks_mut(lo_len).enumerate() {
                for ((lo_q, hi_q), &pw_q) in split_rows.iter().zip(&pws) {
                    let coeff = pw_q * hi_q[u_hi];
                    for (slot, &l) in chunk.iter_mut().zip(lo_q) {
                        *slot += coeff * l;
                    }
                }
            }
        }
    }
    drop(st);
    let mut f = f_next;
    let mut b = b_next;
    let mut ld = nxt_opt
        .take()
        .expect("non-final level commits the next level");

    // ---- levels >= 1 (dense, small) ----
    for i in 1..p.levels() {
        let (k, reps, s, m) = (p.ks[i], p.reps(i), p.sbits(i), p.m_i(i));
        let cols = f.len() >> k;
        let f_sc = f.clone();
        let (proof, rho, mut fin) = zks_sumcheck::sumcheck_prove_rounds(
            c,
            vec![f_sc, std::mem::take(&mut b)],
            &|v: &[K]| v[0] * v[1],
            2,
            k,
            tr,
            b"pcs/sumcheck",
        );
        scs.push(proof);
        let bp = fin.pop().expect("b table");
        let g = fin.pop().expect("f table");
        debug_assert_eq!(g.len(), cols);
        let cp = g.iter().zip(&bp).fold(K::ZERO, |acc, (&x, &z)| acc + x * z);
        let mut rhos = vec![rho];
        for _ in 1..reps {
            rhos.push(tr.challenge_ks(b"pcs/fold", k));
        }
        let mut f_next = g;
        for rj in &rhos[1..] {
            f_next.extend(fold_table(&f, k, rj));
        }
        f_next.resize(1 << (m + s), K::ZERO);
        let last = i == p.levels() - 1;
        let nxt = if last {
            tr.absorb_ks(b"pcs/final", &f_next);
            None
        } else {
            let (root, nxt) = commit_stripped_level(h, f_next.clone(), p.ks[i + 1], p.rs[i + 1]);
            roots.push(root.clone());
            tr.absorb_bytes(b"pcs/root", &root);
            Some(nxt)
        };
        let idx = sample_indices(tr, p.log_codeword(i), p.ts[i]);
        let cols_data = ld.columns(&idx, &f);
        ops.push(LevelOpening {
            columns: cols_data.clone(),
            auth: ld.tree.open(&idx).expect("sampled indices are valid"),
        });
        let flat: Vec<K> = cols_data.iter().flatten().copied().collect();
        tr.absorb_ks(b"pcs/cols", &flat);
        if last {
            final_poly = f_next;
            break;
        }
        let betas: Vec<K> = (0..reps).map(|_| tr.challenge_k(b"pcs/beta")).collect();
        let ers: Vec<Vec<K>> = rhos.iter().map(|rj| eq_table(rj)).collect();
        c = cp;
        let mut b_next = bp;
        b_next.resize(1 << (m + s), K::ZERO);
        let off = 1 << m;
        let split_rows = ntt::split_basis_rows(&idx, m, p.log_codeword(i));
        let lo_len = 1usize << (m / 2);
        for j in 0..reps {
            let mut pw = K::ONE;
            let mut pws = Vec::with_capacity(idx.len());
            for col in &cols_data {
                pw *= betas[j];
                pws.push(pw);
                let vq = ers[j]
                    .iter()
                    .zip(col)
                    .fold(K::ZERO, |acc, (&e, &x)| acc + e * x);
                c += pw * vq;
            }
            let dst = &mut b_next[j * off..(j + 1) * off];
            if off >= PAR_THRESHOLD {
                dst.par_chunks_mut(lo_len)
                    .enumerate()
                    .for_each(|(u_hi, chunk)| {
                        for ((lo_q, hi_q), &pw_q) in split_rows.iter().zip(&pws) {
                            let coeff = pw_q * hi_q[u_hi];
                            for (slot, &l) in chunk.iter_mut().zip(lo_q) {
                                *slot += coeff * l;
                            }
                        }
                    });
            } else {
                for (u_hi, chunk) in dst.chunks_mut(lo_len).enumerate() {
                    for ((lo_q, hi_q), &pw_q) in split_rows.iter().zip(&pws) {
                        let coeff = pw_q * hi_q[u_hi];
                        for (slot, &l) in chunk.iter_mut().zip(lo_q) {
                            *slot += coeff * l;
                        }
                    }
                }
            }
        }
        b = b_next;
        f = f_next;
        ld = nxt.expect("non-final level commits the next level");
    }
    LigeritoProof {
        roots,
        sumchecks: scs,
        openings: ops,
        final_poly,
    }
}
