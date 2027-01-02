//! F-58 slices 2–4 — bit-identical equivalence of the relation-specialized
//! prover (`spartan::f58_prover::prove`) with the generic prover
//! (`spartan::prove`) on synthetic packed / unpacked and public-input cases.

use zks_field::K;
use zks_spartan::r1cs::{R1CS, RelationField, SparseMatrix};
use zks_spartan::spartan::{f58_prover::prove as specialized_prove, prove as generic_prove, verify};
use zks_sumcheck::PackedBits;
use zks_transcript::Transcript;

fn mk_relation(
    rows: Vec<(Vec<(usize, K)>, Vec<(usize, K)>, Vec<(usize, K)>)>,
    field: RelationField,
    rho: usize,
    nu: usize,
) -> R1CS {
    let mut a = Vec::new();
    let mut b = Vec::new();
    let mut c = Vec::new();
    for (r, (ar, br, cr)) in rows.into_iter().enumerate() {
        for (col, v) in ar {
            a.push(((r, col), v));
        }
        for (col, v) in br {
            b.push(((r, col), v));
        }
        for (col, v) in cr {
            c.push(((r, col), v));
        }
    }
    R1CS::new(
        field,
        rho,
        nu,
        SparseMatrix::new(rho, nu, a),
        SparseMatrix::new(rho, nu, b),
        SparseMatrix::new(rho, nu, c),
    )
}

fn bits(seed: u64, len: usize) -> Vec<bool> {
    (0..len)
        .map(|j| ((seed.wrapping_mul(6364136223846793005) >> (j % 63)) ^ (j as u64 * 17)) & 3 == 0)
        .collect()
}

fn eval_form(w: &[bool], entries: &[(usize, K)]) -> K {
    entries.iter().fold(K::ZERO, |acc, &(col, coef)| {
        acc + if w[col] { coef } else { K::ZERO }
    })
}

fn check_equivalence(rho: usize, nu: usize, q: usize, packed: bool, nx: usize, unchecked: bool) {
    let half = 1usize << (nu - 1);
    let n_rows = 1usize << rho;
    let w0 = bits(0x5eed + rho as u64, half);
    let zero_col = w0.iter().position(|&b| !b).expect("zero witness bit");
    let w: Vec<Vec<bool>> = (0..q).map(|_| w0.clone()).collect();
    let x: Vec<Vec<K>> = (0..q)
        .map(|u| (0..nx).map(|j| K::from_u128(if j == 0 { 1 } else { (u * 13 + j + 1) as u128 })).collect())
        .collect();

    let mut rows = Vec::with_capacity(n_rows);
    for r in 0..n_rows {
        let j = (r * 3 + 1) % half;
        let k = (r * 5 + 2) % half;
        // Structured A: geometric run, scaled run, single-bit terms, no-op.
        let mut ar: Vec<(usize, K)> = vec![(j, K::ONE), (j, K::ZERO)];
        for t in 0..4usize {
            ar.push(((j + t) % half, K::from_u128(1u128 << t)));
        }
        ar.push((k, K::from_u128(0x1234_5678_9abc_def0)));
        ar.sort_by_key(|&(c, _)| c);
        ar.dedup_by_key(|&mut (c, _)| c);

        // Pure GF(2) B row with duplicate columns merged by sparse_rows.
        let br: Vec<(usize, K)> = vec![
            (k, K::ONE),
            ((k + 7) % half, K::ONE),
        ];
        let av = eval_form(&w0, &ar);
        let bv = eval_form(&w0, &br);
        // Constant column `half` holds 1, so `A(z) * B(z) + C(z) = 0`.
        // Zero-valued witness column with a non-GF(2) coefficient keeps the
        // field relation's `C` rows on the exact K branch (C value unchanged).
        let mut cr = vec![(half, av * bv), (zero_col, K::from_u128(3))];
        cr.sort_by_key(|&(c, _)| c);
        rows.push((ar, br, cr));
    }
    let rel_bin = mk_relation(
        rows.iter()
            .map(|(ar, br, _)| {
                let ar_bin: Vec<(usize, K)> = ar
                    .iter()
                    .filter(|&&(_, v)| v.is_one() || v.is_zero())
                    .copied()
                    .collect();
                let br_bin: Vec<(usize, K)> = br
                    .iter()
                    .filter(|&&(_, v)| v.is_one() || v.is_zero())
                    .copied()
                    .collect();
                let av_par = eval_form(&w0, &ar_bin).value().count_ones() & 1;
                let bv_par = eval_form(&w0, &br_bin).value().count_ones() & 1;
                let cv = K::from_bit((av_par & bv_par) != 0);
                (ar_bin, br_bin, vec![(half, cv), (zero_col, K::from_u128(1))])
            })
            .collect(),
        RelationField::B,
        rho,
        nu,
    );
    let rel_fld = mk_relation(rows, RelationField::K, rho, nu);
    let rels = [rel_bin, rel_fld];
    let names_vec = vec![b"bin".to_vec(), b"fld".to_vec()];
    let names = Some(names_vec.as_slice());

    let mut tr1 = Transcript::new_default(b"f58-equiv");
    let mut tr2 = Transcript::new_default(b"f58-equiv");
    let (p1, cl1) = if packed {
        let wp: Vec<PackedBits> = w.iter().map(|r| PackedBits::from_bools(r)).collect();
        generic_prove(&rels, &wp, &x, &mut tr1, b"vsp", names, None, None, unchecked)
    } else {
        generic_prove(&rels, &w, &x, &mut tr1, b"vsp", names, None, None, unchecked)
    };
    let (p2, cl2) = if packed {
        let wp: Vec<PackedBits> = w.iter().map(|r| PackedBits::from_bools(r)).collect();
        specialized_prove(&rels, &wp, &x, &mut tr2, b"vsp", names, None, None, unchecked)
    } else {
        specialized_prove(&rels, &w, &x, &mut tr2, b"vsp", names, None, None, unchecked)
    };
    assert_eq!(p1, p2);
    assert_eq!(cl1, cl2);
    if !unchecked {
        let mut tv = Transcript::new_default(b"f58-equiv");
        verify(&rels, q.trailing_zeros() as usize, &x, &p2, &mut tv, b"vsp", names, None, None)
            .expect("specialized proof must verify");
    }
}

#[test]
fn gf2_cache_path_packed_equivalence() {
    // rho = 7 -> Gf2RelCache / Gf2LutFast (Round1, Round2, ByteLut).
    check_equivalence(7, 8, 4, true, 0, false);
}

#[test]
fn folded_rows_packed_equivalence() {
    // rho = 11 (> 10) -> SpecRow fast path, no GF(2) round cache.
    check_equivalence(11, 8, 4, true, 0, false);
}

#[test]
fn public_inputs_and_unpacked_equivalence() {
    check_equivalence(7, 8, 4, false, 2, false);
    check_equivalence(11, 8, 4, false, 2, false);
}

#[test]
fn unchecked_path_equivalence() {
    check_equivalence(11, 8, 4, true, 2, true);
}

#[test]
fn small_rho_and_multichunk_equivalence() {
    // rho = 1 -> use_c_sums round 0 + final-row column tables; small nu.
    check_equivalence(1, 4, 4, true, 0, false);
    // Larger q exercises multi-chunk reduction; q=8 checks the unchecked
    // packed fast path, q=16 the checked packed path with use_c_sums.
    check_equivalence(11, 8, 8, true, 0, true);
    check_equivalence(11, 8, 16, true, 0, false);
}
