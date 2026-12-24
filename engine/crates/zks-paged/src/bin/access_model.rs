//! F-48e.1 maintained access-pattern bench: synthetic access-pattern replay on the bounded block store.
//!
//! Replays the loop shapes of the largest prover tables (derived from
//! `engine/crates/zks-prover/src/prove.rs`, `zks-memcheck/src/twist_prover.rs`
//! and F-40 footprints) at A=24, T=262,144. This is *not* the real prover: it
//! isolates access locality / block size / cache fraction per table shape.
//! The real proof byte-identity measurements come from `bench.py`.

use zks_paged::{BlockStore, Config, Policy, Stats};
use std::path::PathBuf;

fn config(cache_mib: usize, block_kib: usize, prefetch: usize, tag: &str) -> Config {
    Config {
        cache_bytes: cache_mib << 20,
        block_bytes: block_kib << 10,
        prefetch,
        policy: Policy::Clock,
        scratch_dir: PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| "/tmp".into()))
            .join(format!(".zksandbox/tmp/zks-paged-model-{tag}")),
        tag: tag.into(),
    }
}

fn report(tag: &str, s: &Stats, t0: std::time::Instant) {
    println!(
        "{}\t{}\t{}\t{}\t{:.4}\t{}\t{}\t{}\t{:.2}",
        tag,
        s.bytes_read,
        s.bytes_written,
        s.hits,
        s.hit_rate(),
        s.prefetch_hits,
        s.evictions,
        s.dirty_writebacks,
        t0.elapsed().as_secs_f64(),
    );
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let cache_mib: usize = args.get(1).map(|s| s.parse().unwrap()).unwrap_or(256);
    let block_kib: usize = args.get(2).map(|s| s.parse().unwrap()).unwrap_or(256);
    let prefetch: usize = args.get(3).map(|s| s.parse().unwrap()).unwrap_or(2);
    println!("tag\tbytes_read\tbytes_written\thits\thit_rate\tprefetch_hits\tevictions\tdirty_writebacks\twall_s");

    // 1. Execution trace: T=262,144 × 64 B = 16 MiB; written sequentially,
    //    then scanned twice sequentially by witness builders.
    {
        let store = BlockStore::new(config(cache_mib, block_kib, prefetch, "trace")).unwrap();
        let n = 262_144 * 8; // 8 u64 = 64 B per cycle
        let t = store.table::<u64>(n, "trace").unwrap();
        let chunk = 4096;
        let mut buf = vec![0u64; chunk];
        let mut off = 0;
        while off < n {
            let k = (n - off).min(chunk);
            for j in 0..k { buf[j] = (off + j) as u64; }
            t.store_range(off, &buf[..k]).unwrap();
            off += k;
        }
        let t0 = std::time::Instant::now();
        for _ in 0..2 {
            let mut off = 0;
            while off < n {
                let k = (n - off).min(chunk);
                t.load_range(off, &mut buf[..k]).unwrap();
                off += k;
            }
        }
        report("trace_seq_2pass", &store.stats(), t0);
    }

    // 2. Dense M_0 / state: 2^24 × 8 B = 128 MiB; sequential build, then
    //    T pseudo-random address reads, then one sequential pass.
    {
        let store = BlockStore::new(config(cache_mib, block_kib, prefetch, "m0")).unwrap();
        let n = 1usize << 24;
        let t = store.table::<u64>(n, "m0").unwrap();
        let chunk = 8192;
        let mut buf = vec![0u64; chunk];
        let mut off = 0;
        while off < n {
            let k = (n - off).min(chunk);
            for j in 0..k { buf[j] = (off + j) as u64; }
            t.store_range(off, &buf[..k]).unwrap();
            off += k;
        }
        let t0 = std::time::Instant::now();
        let mut x = 0x1234_5678_9abc_def0u64;
        for _ in 0..262_144 {
            x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let _ = t.get((x >> 40) as usize).unwrap();
        }
        report("m0_random_T_reads", &store.stats(), t0);
    }

    // 3. Component witness / Spartan outer table: 64 MiB, 18 sequential
    //    bind_low fold rounds (same shape as fold_in_place_with).
    {
        let store = BlockStore::new(config(cache_mib, block_kib, prefetch, "witness")).unwrap();
        let n = 8usize << 20; // 64 MiB of u64
        let mut t = store.table::<u64>(n, "w").unwrap();
        let chunk = 8192;
        let mut buf = vec![0u64; chunk];
        let mut off = 0;
        while off < n {
            let k = (n - off).min(chunk);
            for j in 0..k { buf[j] = (off + j) as u64; }
            t.store_range(off, &buf[..k]).unwrap();
            off += k;
        }
        let t0 = std::time::Instant::now();
        for _ in 0..18 {
            t.fold_in_place_with(|a, b| a.wrapping_add(7 * a.wrapping_add(b))).unwrap();
        }
        report("witness_bind_low_18r", &store.stats(), t0);
    }

    // 4. Dense twist address tables: 3 × 2^24 × 2 u64 = 768 MiB (same byte
    //    volume as 3 × 256 MiB K tables), sequential init + 24 rounds of
    //    pair scan and bind_low fold.
    {
        let store = BlockStore::new(config(cache_mib, block_kib, prefetch, "twist")).unwrap();
        let n = 1usize << 24; // 128 MiB per u64 table, 3 tables = 384 MiB
        let mut hist0 = store.table::<u64>(n, "h0").unwrap();
        let mut hist1 = store.table::<u64>(n, "h1").unwrap();
        let mut vtab = store.table::<u64>(n, "v").unwrap();
        // Sparse active writes (T=262,144 keys, ascending).
        let mut x = 0x1234_5678_9abc_def0u64;
        let mut keys: Vec<usize> = (0..262_144).map(|_| {
            x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((x >> 40) as usize) & (n - 1)
        }).collect();
        keys.sort_unstable();
        let t0 = std::time::Instant::now();
        for &k in &keys {
            hist0.set(k, 1).unwrap();
        }
        for &k in &keys.iter().rev().copied().collect::<Vec<_>>() { hist1.set(k, 1).unwrap(); }
        let chunk = 4096;
        let mut buf = vec![0u64; chunk];
        let mut buf2 = vec![0u64; chunk * 2];
        for off in (0..n).step_by(chunk) {
            let k = (n - off).min(chunk);
            for j in 0..k { buf[j] = (off + j) as u64; }
            vtab.store_range(off, &buf[..k]).unwrap();
        }
        for _ in 0..24 {
            let half = vtab.len() / 2;
            let mut i0 = 0;
            while i0 < half {
                let c = (half - i0).min(chunk);
                vtab.load_range(2 * i0, &mut buf2[..2 * c]).unwrap();
                hist0.load_range(2 * i0, &mut buf[..c]).unwrap();
                hist1.load_range(2 * i0 + 1, &mut buf[..c]).unwrap();
                i0 += c;
            }
            hist0.fold_in_place_with(|a, b| a.wrapping_add(7 * a.wrapping_add(b))).unwrap();
            hist1.fold_in_place_with(|a, b| a.wrapping_add(7 * a.wrapping_add(b))).unwrap();
            vtab.fold_in_place_with(|a, b| a.wrapping_add(7 * a.wrapping_add(b))).unwrap();
        }
        report("twist_3x128m_24r", &store.stats(), t0);
    }
}
