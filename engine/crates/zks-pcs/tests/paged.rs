//! F-48e.4 paged PCS equivalence: with an explicitly supplied `zks-paged`
//! store, `BitPCS::commit_packed_with_store` / `open_packed` must produce
//! byte-identical roots and proofs to the dense path, release every backing
//! table, and use only the caller's store (never a process-global one).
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

fn store_for(tag: &str, dir: &std::path::Path) -> BlockStore {
    BlockStore::new(Config {
        cache_bytes: 1 << 20,
        block_bytes: 64 << 10,
        prefetch: 0,
        policy: Policy::Clock,
        scratch_dir: dir.to_path_buf(),
        tag: tag.into(),
    })
    .unwrap()
}

fn run_pair_explicit(store: &BlockStore, n: usize, bits: usize, seed: u64) {
    let p = LigeritoParams::new(n, vec![3, 2], vec![2, 1], vec![5, 4]);
    let mut rng = Rng(seed);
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
    let (cm_p, st_p) = pcs.commit_packed_with_store(Some(store), &bits_v, &mut tr_p);
    assert_eq!(
        cm_p,
        Commitment { root: root_d, n },
        "explicit-store paged root differs from dense"
    );
    let (y_p, pf_p) = pcs.open_packed(st_p, &bits_v, &r, &mut tr_p);
    assert_eq!(y_p, y_d);
    assert_eq!(pf_p.0, rs_d);
    assert_eq!(pf_p.1, lig_d);
    let mut tv = Transcript::new_default(b"t");
    pcs.absorb_commitment(&cm_p, &mut tv);
    pcs.verify(&cm_p, &r, y_p, &pf_p, &mut tv)
        .expect("explicit-store paged proof must verify");
    assert_eq!(
        store.active_tables(),
        0,
        "explicit-store PCS tables released"
    );
}

#[test]
fn paged_pcs_uses_only_explicit_store_and_releases_tables() {
    let base = std::env::temp_dir().join(format!("zks-pcs-paged-test-{}", std::process::id()));
    let dir_a = base.join("a");
    let dir_b = base.join("b");
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&dir_a).unwrap();
    std::fs::create_dir_all(&dir_b).unwrap();

    let store_a = store_for("store-a", &dir_a);
    let store_b = store_for("store-b", &dir_b);

    // Small multi-level case, then the larger `r_hi >= 14` ring-switch branch.
    run_pair_explicit(&store_b, 8, 15, 7);
    run_pair_explicit(&store_b, 14, 21, 9);
    assert!(
        store_b.stats().tables_created > 0,
        "PCS must have used store B"
    );
    assert_eq!(store_a.stats().tables_created, 0);
    assert_eq!(store_a.active_tables(), 0);
    assert_eq!(store_b.active_tables(), 0);

    // A second proof on a different explicit store uses only its own store.
    let b_created = store_b.stats().tables_created;
    run_pair_explicit(&store_a, 8, 15, 11);
    assert!(
        store_a.stats().tables_created > 0,
        "PCS must create tables in its own store A"
    );
    assert_eq!(
        store_b.stats().tables_created,
        b_created,
        "PCS must not touch another proof's store B"
    );
    assert_eq!(store_a.active_tables(), 0);
    assert_eq!(store_b.active_tables(), 0);

    drop(store_a);
    drop(store_b);
    let _ = std::fs::remove_dir_all(&base);
}
