//! F-48e.4 dense fallback under `feature = "paged"`: when NO shared
//! `zks-paged` store is registered, `BitPCS::commit_packed` / `open_packed`
//! must use the unchanged dense path and produce byte-identical roots,
//! ring-switch proof and Ligerito proof to the direct dense functions, and
//! verify. This is a separate integration-test binary (fresh process) so no
//! other test can install a shared store first.
#![cfg(feature = "paged")]

use zks_field::K;
use zks_pcs::ligerito::{self as lg, LigeritoParams};
use zks_pcs::ring_switch as rsw;
use zks_pcs::{BitPCS, BitStatePacked, Commitment};
use zks_sumcheck::PackedBits;
use zks_transcript::{Hasher, Transcript};

struct Rng(u64);
impl Rng {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    fn ks(&mut self, n: usize) -> Vec<K> {
        (0..n)
            .map(|_| K::from_u128(self.next_u64() as u128))
            .collect()
    }
    fn packed(&mut self, bits: usize) -> PackedBits {
        let words = (0..bits.div_ceil(64))
            .map(|_| self.next_u64() & self.next_u64())
            .collect();
        PackedBits::from_words(words, bits)
    }
}

#[test]
fn paged_feature_without_shared_store_falls_back_to_dense_bytes() {
    // Fresh test binary: no shared store may be registered here.
    assert!(zks_paged::shared_store().is_none());
    let n = 8usize;
    let bits = 15usize;
    let p = LigeritoParams::new(n, vec![3, 2], vec![2, 1], vec![5, 4]);
    let mut rng = Rng(7);
    let bits_v = rng.packed(1usize << bits);
    let r = rng.ks(bits);

    let mut tr_d = Transcript::new_default(b"t");
    let (root_d, st_d) = lg::commit_stripped(&p, Hasher::Sha256, rsw::pack_packed(&bits_v));
    lg::absorb_setup(&p, &root_d, &mut tr_d);
    let (rs_d, r_s_d, v_d, y_d) = rsw::rs_prove_packed_value(&bits_v, &r, &mut tr_d);
    let lig_d = lg::open_owned_repack(&p, Hasher::Sha256, st_d, &r_s_d, v_d, &mut tr_d, &|| {
        rsw::pack_packed(&bits_v)
    });

    let pcs = BitPCS::new(p.clone());
    let mut tr_p = Transcript::new_default(b"t");
    let (cm_p, st_p) = pcs.commit_packed(&bits_v, &mut tr_p);
    assert_eq!(
        cm_p,
        Commitment {
            root: root_d.clone(),
            n
        },
        "fallback commit root differs from dense"
    );
    assert!(
        matches!(st_p, BitStatePacked::Dense(ref ld) if ld.f.is_empty() && ld.cw.is_empty()),
        "without a shared store, feature=paged must return the dense stripped state"
    );
    let (y_p, pf_p) = pcs.open_packed(st_p, &bits_v, &r, &mut tr_p);
    assert_eq!(y_p, y_d);
    assert_eq!(
        pf_p.0, rs_d,
        "fallback ring-switch proof differs from dense"
    );
    assert_eq!(pf_p.1, lig_d, "fallback Ligerito proof differs from dense");

    let mut tv = Transcript::new_default(b"t");
    pcs.absorb_commitment(&cm_p, &mut tv);
    pcs.verify(&cm_p, &r, y_p, &pf_p, &mut tv)
        .expect("fallback proof must verify");
    assert!(zks_paged::shared_store().is_none());
}
