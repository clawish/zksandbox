//! F-48e.4 paged PCS equivalence: with a shared `zks-paged` store registered,
//! `BitPCS::commit_packed` / `open_packed` must produce byte-identical roots
//! and proofs to the dense path, and release every backing table.
#![cfg(feature = "paged")]

use zks_field::K;
use zks_paged::{BlockStore, Config, Policy};
use zks_pcs::ligerito::{self as lg, LigeritoParams};
use zks_pcs::ring_switch as rsw;
use zks_pcs::{BitPCS, Commitment};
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

fn run_pair(n: usize, bits: usize, seed: u64) {
    // n = packed variable count (ell = n + 7), λ=2, two levels, reps=2 on
    // level 0 (exercises folds, encoding, padded Merkle layers and paged
    // ring-switch tables).
    let p = LigeritoParams::new(n, vec![3, 2], vec![2, 1], vec![5, 4]);
    let mut rng = Rng(seed);
    let bits_v = rng.packed(1usize << bits);
    let r = rng.ks(bits);

    // Dense reference (unchanged pre-F-48e.4 path, called directly).
    let mut tr_d = Transcript::new_default(b"t");
    let (root_d, st_d) = lg::commit_stripped(&p, Hasher::Sha256, rsw::pack_packed(&bits_v));
    lg::absorb_setup(&p, &root_d, &mut tr_d);
    let (rs_d, r_s_d, v_d, y_d) = rsw::rs_prove_packed_value(&bits_v, &r, &mut tr_d);
    let lig_d = lg::open_owned_repack(&p, Hasher::Sha256, st_d, &r_s_d, v_d, &mut tr_d, &|| {
        rsw::pack_packed(&bits_v)
    });

    // Paged path through the shared store.
    let key = Commitment {
        root: root_d.clone(),
        n,
    };
    let pcs = BitPCS::new(p.clone());
    let mut tr_p = Transcript::new_default(b"t");
    let (cm_p, st_p) = pcs.commit_packed(&bits_v, &mut tr_p);
    assert_eq!(cm_p, key, "paged commit root differs from dense");
    let (y_p, pf_p) = pcs.open_packed(st_p, &bits_v, &r, &mut tr_p);
    assert_eq!(y_p, y_d, "paged opening value differs");
    assert_eq!(pf_p.0, rs_d, "paged ring-switch proof differs");
    assert_eq!(pf_p.1, lig_d, "paged Ligerito proof differs");

    // Verifier accepts the paged proof on a fresh transcript.
    let mut tv = Transcript::new_default(b"t");
    pcs.absorb_commitment(&cm_p, &mut tv);
    pcs.verify(&cm_p, &r, y_p, &pf_p, &mut tv)
        .expect("paged proof must verify");
}

#[test]
fn paged_pcs_matches_dense_and_releases_tables() {
    let dir = std::env::temp_dir().join(format!("zks-pcs-paged-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let store = BlockStore::new(Config {
        cache_bytes: 1 << 20,
        block_bytes: 64 << 10,
        prefetch: 0,
        policy: Policy::Clock,
        scratch_dir: dir,
        tag: "pcs-test".into(),
    })
    .unwrap();
    assert!(zks_paged::register_shared_store(store.clone()));

    // Small multi-level case.
    run_pair(8, 15, 7);
    assert_eq!(store.active_tables(), 0, "all paged PCS tables released");

    // Larger case exercising the `r_hi >= 14` ring-switch LUT branch and more
    // NTT stages (bits = 2^21 = 2 MiB of packed bits, still fast in tests).
    run_pair(14, 21, 9);
    assert_eq!(store.active_tables(), 0, "all paged PCS tables released");
    assert!(store.stats().tables_created > 0);

    let dir = store.config().scratch_dir;
    drop(store);
    let _ = std::fs::remove_dir_all(&dir);
}
