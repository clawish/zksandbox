//! F-48e.1 acceptance tests for the maintained `zks-paged` store.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use zks_paged::{BlockStore, Config, PagedError, Policy, Stats};

static DIR_SEQ: AtomicU64 = AtomicU64::new(0);

fn test_config(tag: &str, cache_blocks: usize, block_bytes: usize, prefetch: usize, policy: Policy) -> Config {
    let dir = std::env::temp_dir().join(format!(
        "zks-paged-unit-{tag}-{}-{}",
        std::process::id(),
        DIR_SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    Config {
        cache_bytes: cache_blocks * block_bytes,
        block_bytes,
        prefetch,
        policy,
        scratch_dir: dir,
        tag: tag.into(),
    }
}

fn cleanup(cfg: &Config) {
    let _ = std::fs::remove_dir_all(&cfg.scratch_dir);
}

fn dir_entries(cfg: &Config) -> Vec<PathBuf> {
    match std::fs::read_dir(&cfg.scratch_dir) {
        Ok(rd) => rd.flatten().map(|e| e.path()).collect(),
        Err(_) => Vec::new(),
    }
}

#[test]
fn defaults_match_p11_baseline() {
    let cfg = Config::default();
    assert_eq!(cfg.block_bytes, 256 << 10);
    assert_eq!(cfg.prefetch, 2);
    assert_eq!(cfg.policy, Policy::Clock);
    assert_eq!(cfg.cache_bytes, 256 << 20);
    assert!(cfg.scratch_dir.ends_with("zks-paged"));
}

#[test]
fn random_and_sequential_roundtrip_matches_vec() {
    let cfg = test_config("roundtrip", 4, 4096, 2, Policy::Clock);
    let store = BlockStore::new(cfg.clone()).unwrap();
    let n = 40_000;
    let mut expected = vec![0u64; n];
    let t = store.table::<u64>(n, "t").unwrap();
    for i in 0..n {
        let v = (i as u64).wrapping_mul(1_000_003) ^ 0x5a5a;
        t.set(i, v).unwrap();
        expected[i] = v;
    }
    for i in (0..n).rev() {
        assert_eq!(t.get(i).unwrap(), expected[i]);
    }
    let mut buf = vec![0u64; 3333];
    t.load_range(12345, &mut buf).unwrap();
    assert_eq!(&buf[..], &expected[12345..12345 + 3333]);
    t.store_range(7000, &[11, 22, 33]).unwrap();
    expected[7000..7003].copy_from_slice(&[11, 22, 33]);
    assert_eq!(t.get(7001).unwrap(), 22);
    cleanup(&cfg);
}

#[test]
fn fold_matches_in_place_vec_for_clock_and_lru() {
    for (name, policy) in [("clock", Policy::Clock), ("lru", Policy::Lru)] {
        let cfg = test_config(&format!("fold-{name}"), 8, 4096, 2, policy);
        let store = BlockStore::new(cfg.clone()).unwrap();
        let n = 1 << 16;
        let mut t = store.table::<u64>(n, "fold").unwrap();
        let init: Vec<u64> = (0..n).map(|i| (i as u64 * 17 + 3) % 1000).collect();
        t.store_range(0, &init).unwrap();
        let mut expected = init;
        let chal = 7u64;
        let f = |a: u64, b: u64| a.wrapping_add(chal.wrapping_mul(a.wrapping_add(b)));
        for _ in 0..16 {
            for i in 0..expected.len() / 2 {
                expected[i] = f(expected[2 * i], expected[2 * i + 1]);
            }
            expected.truncate(expected.len() / 2);
            t.fold_in_place_with(f).unwrap();
            assert_eq!(t.len(), expected.len());
        }
        let mut got = vec![0u64; 1];
        t.load_range(0, &mut got).unwrap();
        assert_eq!(got[0], expected[0]);
        cleanup(&cfg);
    }
}

#[test]
fn cache_budget_is_bounded_and_stats_populated() {
    let cfg = test_config("budget", 4, 4096, 1, Policy::Clock);
    let store = BlockStore::new(cfg.clone()).unwrap();
    assert_eq!(store.capacity_blocks(), 4);
    let n = 1 << 16;
    let t = store.table::<u64>(n, "stream").unwrap();
    let data: Vec<u64> = (0..n).map(|i| i as u64).collect();
    t.store_range(0, &data).unwrap();
    let mut got = vec![0u64; n];
    t.load_range(0, &mut got).unwrap();
    assert_eq!(got, data);
    let s = store.stats();
    assert!(s.bytes_read > 0 && s.bytes_written > 0);
    assert!(s.hits > 0 && s.misses > 0);
    assert!(s.evictions > 0 && s.dirty_writebacks > 0);
    assert!(s.prefetch_issues > 0);
    assert!(s.hit_rate() > 0.0 && s.hit_rate() < 1.0);
    assert!(store.cached_blocks() <= 4);
    let line = store.try_stats_line().unwrap();
    assert!(line.starts_with("[zks-paged] "));
    assert!(line.contains("cache_bytes=16384"));
    assert!(line.contains("capacity_blocks=4"));
    cleanup(&cfg);
}

#[test]
fn budget_alignment_and_range_refusals_are_clean_errors() {
    let cfg = test_config("refusal", 4, 4096, 2, Policy::Clock);
    let bad_budget = Config { cache_bytes: 4096, ..cfg.clone() };
    assert!(matches!(BlockStore::new(bad_budget), Err(PagedError::Budget { .. })));
    let bad_block = Config { block_bytes: 3000, ..cfg.clone() };
    assert!(matches!(BlockStore::new(bad_block), Err(PagedError::Refusal { .. })));
    let zero_block = Config { block_bytes: 0, ..cfg.clone() };
    assert!(matches!(BlockStore::new(zero_block), Err(PagedError::Refusal { .. })));

    let store = BlockStore::new(cfg.clone()).unwrap();
    assert!(matches!(store.table::<[u8; 3000]>(10, "bad-elem"), Err(PagedError::Refusal { .. })));
    #[allow(dead_code)]
    #[repr(align(128))]
    #[derive(Clone, Copy)]
    struct OverAligned(u8);
    assert!(matches!(store.table::<OverAligned>(10, "bad-align"), Err(PagedError::Refusal { .. })));
    assert!(matches!(store.table::<u64>(usize::MAX, "overflow"), Err(PagedError::Refusal { .. })));

    let t = store.table::<u64>(64, "range").unwrap();
    assert!(matches!(t.set(64, 1), Err(PagedError::Refusal { .. })));
    assert!(matches!(t.get(64), Err(PagedError::Refusal { .. })));
    assert!(matches!(t.load_range(60, &mut [0u64; 5]), Err(PagedError::Refusal { .. })));
    let mut odd = store.table::<u64>(3, "odd").unwrap();
    assert!(matches!(odd.fold_in_place_with(|a, b| a + b), Err(PagedError::Refusal { .. })));
    cleanup(&cfg);
}

#[test]
fn backing_files_unlinked_at_open_and_no_leftovers_after_drop() {
    let cfg = test_config("leftovers", 4, 4096, 2, Policy::Clock);
    let store = BlockStore::new(cfg.clone()).unwrap();
    let a = store.table::<u64>(100_000, "hist").unwrap();
    let b = store.table::<u64>(100_000, "vtab").unwrap();
    // Files are unlinked immediately; the fd owns the storage.
    assert_eq!(dir_entries(&cfg).len(), 0);
    a.set(99_999, 12345).unwrap();
    assert_eq!(b.get(0).unwrap(), 0);
    drop(a);
    drop(b);
    drop(store);
    assert_eq!(dir_entries(&cfg).len(), 0);
    cleanup(&cfg);
}

#[test]
fn reopen_and_cleanup_in_same_scratch_dir() {
    let cfg = test_config("reopen", 4, 4096, 2, Policy::Clock);
    {
        let store = BlockStore::new(cfg.clone()).unwrap();
        let t = store.table::<u64>(1024, "twist").unwrap();
        t.store_range(0, &[7u64; 1024]).unwrap();
        assert_eq!(t.get(1023).unwrap(), 7);
    }
    assert_eq!(dir_entries(&cfg).len(), 0);
    {
        let store = BlockStore::new(cfg.clone()).unwrap();
        let t = store.table::<u64>(1024, "twist").unwrap();
        // Unlinked files are process-local: no persistence is claimed.
        assert_eq!(t.get(0).unwrap(), 0);
        assert_eq!(dir_entries(&cfg).len(), 0);
    }
    assert_eq!(dir_entries(&cfg).len(), 0);
    cleanup(&cfg);
}

#[test]
fn crash_safe_temp_naming_never_clobbers_preexisting_files() {
    let cfg = test_config("crash", 4, 4096, 2, Policy::Clock);
    let store = BlockStore::new(cfg.clone()).unwrap();
    let sentinel = cfg.scratch_dir.join(format!(
        "zks-paged-{}-0-crashsentinel-999999.bin",
        std::process::id()
    ));
    std::fs::write(&sentinel, b"do-not-clobber").unwrap();
    for tag in ["crashsentinel", "../escape", "a/b\\c"] {
        let t = store.table::<u64>(32, tag).unwrap();
        t.set(0, 42).unwrap();
        assert_eq!(t.get(0).unwrap(), 42);
    }
    assert_eq!(std::fs::read(&sentinel).unwrap(), b"do-not-clobber");
    let files = dir_entries(&cfg);
    assert_eq!(files.len(), 1, "only the pre-existing sentinel remains: {files:?}");
    drop(store);
    cleanup(&cfg);
}

#[test]
fn deterministic_repeated_access_has_identical_stats_and_values() {
    let run = || {
        let cfg = test_config("deterministic", 4, 4096, 2, Policy::Clock);
        let store = BlockStore::new(cfg.clone()).unwrap();
        let t = store.table::<u64>(4096, "t").unwrap();
        for i in 0..4096 {
            t.set(i, (i as u64) * 13 + 1).unwrap();
        }
        let mut x = 0x1234_5678_9abc_def0u64;
        let mut sum = 0u64;
        for _ in 0..500 {
            x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            sum = sum.wrapping_add(t.get(((x >> 40) as usize) & 4095).unwrap());
        }
        let out = (sum, store.stats(), store.cached_blocks());
        cleanup(&cfg);
        out
    };
    let a = run();
    let b = run();
    assert_eq!(a, b);
}

#[test]
fn m0_random_access_needs_pinned_window() {
    // Scaled P-11 `m0_list` model: 2^15 u64 = 256 KiB = 64 blocks of 4 KiB;
    // sequential build followed by T pseudo-random reads. With a 4-block cache
    // the random phase thrashes; with a >=64-block window (pinned or sufficiently
    // large cache) every block stays resident and no random-phase reads occur.
    // F-48e.2/.3 must therefore pin a >=128 MiB random window at A=24 or
    // reorder random accesses by address before using small caches.
    let n = 1usize << 15;
    let eb = 4usize << 10;
    let run = |cache_blocks: usize| {
        let cfg = test_config(&format!("m0-{cache_blocks}"), cache_blocks, eb, 2, Policy::Clock);
        let store = BlockStore::new(cfg.clone()).unwrap();
        let t = store.table::<u64>(n, "m0").unwrap();
        let data: Vec<u64> = (0..n).map(|i| i as u64).collect();
        t.store_range(0, &data).unwrap();
        let before = store.stats();
        let mut x = 0x1234_5678_9abc_def0u64;
        let mut sum = 0u64;
        for _ in 0..2048 {
            x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let idx = ((x >> 40) as usize) & (n - 1);
            sum = sum.wrapping_add(t.get(idx).unwrap());
        }
        let after = store.stats();
        let out = (sum, after.bytes_read - before.bytes_read, after.hits - before.hits);
        cleanup(&cfg);
        out
    };
    let (small_sum, small_read, small_hits) = run(4);
    let (window_sum, window_read, window_hits) = run(n / (eb / 8));
    assert_eq!(small_sum, window_sum);
    assert!(small_read > (n as u64 * 8) * 4, "small cache should thrash: {small_read}");
    assert_eq!(window_read, 0, "full window should serve all random reads from cache");
    assert_eq!(window_hits, 2048);
    assert!(small_hits < 2048);
}

#[test]
fn stats_type_is_copy_plain_and_reproducible() {
    let s = Stats::default();
    assert_eq!(s.hit_rate(), 0.0);
    let c = s;
    assert_eq!(c, s);
}

#[test]
fn config_and_stats_name_cache_bytes_not_total_ram() {
    let cfg = test_config("cache-name", 4, 4096, 2, Policy::Clock);
    let dbg = format!("{cfg:?}");
    assert!(dbg.contains("cache_bytes:") && !dbg.contains("ram_budget"), "{dbg}");
    let store = BlockStore::new(cfg.clone()).unwrap();
    let line = store.try_stats_line().unwrap();
    assert!(line.contains("cache_bytes=16384") && !line.contains("ram_budget"), "{line}");
    assert!(store.capacity_blocks() * cfg.block_bytes <= cfg.cache_bytes);
    cleanup(&cfg);
}
