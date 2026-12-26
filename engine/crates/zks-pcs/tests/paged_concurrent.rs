//! F-48e.4 concurrency invariant: explicit-store PCS commit/open running in
//! two threads must each use their own supplied store, never a process-global
//! store registered/replaced by another thread, and release all tables.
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

struct Case {
    p: LigeritoParams,
    bits: PackedBits,
    r: Vec<K>,
    root: Vec<u8>,
    rs: zks_pcs::RingSwitchProof,
    lig: zks_pcs::LigeritoProof,
    y: K,
}

fn dense_case(n: usize, bits: usize, seed: u64) -> Case {
    let p = LigeritoParams::new(n, vec![3, 2], vec![2, 1], vec![5, 4]);
    let mut rng = Rng(seed);
    let bits_v = rng.packed(1usize << bits);
    let r = rng.ks(bits);
    let mut tr = Transcript::new_default(b"t");
    let (root, st) = lg::commit_stripped(&p, Hasher::Sha256, rsw::pack_packed(&bits_v));
    lg::absorb_setup(&p, &root, &mut tr);
    let (rs, r_s, v, y) = rsw::rs_prove_packed_value(&bits_v, &r, &mut tr);
    let lig = lg::open_owned_repack(&p, Hasher::Sha256, st, &r_s, v, &mut tr, &|| {
        rsw::pack_packed(&bits_v)
    });
    Case {
        p,
        bits: bits_v,
        r,
        root,
        rs,
        lig,
        y,
    }
}

fn run_explicit(store: BlockStore, case: Case) {
    let pcs = BitPCS::new(case.p.clone());
    let mut tr = Transcript::new_default(b"t");
    let (cm, st) = pcs.commit_packed_with_store(Some(&store), &case.bits, &mut tr);
    assert_eq!(
        cm,
        Commitment {
            root: case.root,
            n: case.p.n
        }
    );
    let (y, (rs, lig)) = pcs.open_packed(st, &case.bits, &case.r, &mut tr);
    assert_eq!(y, case.y);
    assert_eq!(rs, case.rs);
    assert_eq!(lig, case.lig);
    let mut tv = Transcript::new_default(b"t");
    pcs.absorb_commitment(&cm, &mut tv);
    pcs.verify(&cm, &case.r, y, &(rs, lig), &mut tv)
        .expect("concurrent explicit-store proof must verify");
    assert_eq!(store.active_tables(), 0, "all tables released");
}

#[test]
fn concurrent_explicit_store_proofs_use_own_stores() {
    let base = std::env::temp_dir().join(format!("zks-pcs-concurrent-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let dirs: Vec<_> = ["a", "b", "global"].iter().map(|d| base.join(d)).collect();
    for d in &dirs {
        std::fs::create_dir_all(d).unwrap();
    }
    let store_a = store_for("store-a", &dirs[0]);
    let store_b = store_for("store-b", &dirs[1]);
    let store_global = store_for("store-global", &dirs[2]);
    // Simulate another thread having registered/replaced the legacy global
    // store; the explicit-store threads must never touch it.
    let old = zks_paged::register_shared_store(store_global.clone());
    assert!(old.is_none());
    assert_eq!(
        zks_paged::shared_store()
            .expect("global store")
            .config()
            .tag,
        "store-global"
    );

    let case_a = dense_case(8, 15, 21);
    let case_b = dense_case(9, 16, 22);
    let h_a = {
        let store = store_a.clone();
        let p = case_a.p.clone();
        let bits = case_a.bits.clone();
        let r = case_a.r.clone();
        let root = case_a.root.clone();
        let rs = case_a.rs.clone();
        let lig = case_a.lig.clone();
        let y = case_a.y;
        std::thread::spawn(move || {
            run_explicit(
                store,
                Case {
                    p,
                    bits,
                    r,
                    root,
                    rs,
                    lig,
                    y,
                },
            )
        })
    };
    let h_b = {
        let store = store_b.clone();
        std::thread::spawn(move || run_explicit(store, case_b))
    };
    h_a.join().expect("thread A explicit-store proof");
    h_b.join().expect("thread B explicit-store proof");

    assert!(store_a.stats().tables_created > 0, "thread A used store A");
    assert!(store_b.stats().tables_created > 0, "thread B used store B");
    assert_eq!(
        store_global.stats().tables_created,
        0,
        "explicit-store proofs must not use the process-global store"
    );
    assert_eq!(store_a.active_tables(), 0);
    assert_eq!(store_b.active_tables(), 0);
    assert_eq!(store_global.active_tables(), 0);

    let cleared = zks_paged::clear_shared_store().expect("global cleared");
    assert_eq!(cleared.config().tag, "store-global");
    drop(cleared);
    drop(store_a);
    drop(store_b);
    drop(store_global);
    let _ = std::fs::remove_dir_all(&base);
}
