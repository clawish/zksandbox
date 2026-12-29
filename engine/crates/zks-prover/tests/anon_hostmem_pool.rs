//! F-48e.5: modern anonymous-mmap global allocator path with `CountingAlloc`
//! installed. Exercises small/big threshold crossings, >1 MiB zeroed,
//! mremap growth/shrink and drop, and checks `anon_*` accounting returns to
//! baseline. Replaces the retired legacy hostmem pool regression test.

#![cfg(target_os = "linux")]

use zks_prover::hostmem;
use zks_prover::memtrace::CountingAlloc;

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

const MIB: usize = 1 << 20;

fn token(line: &str, key: &str) -> u64 {
    let needle = format!("{key}=");
    let start = line.find(&needle).unwrap_or_else(|| panic!("missing {key} in {line}"));
    let rest = &line[start + needle.len()..];
    let end = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
    rest[..end].parse().unwrap_or_else(|_| panic!("bad {key} in {line}"))
}

#[test]
fn anon_global_allocator_crosses_threshold_and_returns_to_baseline() {
    let tmp = std::env::temp_dir().join(format!("zks-anon-hostmem-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    hostmem::init(hostmem::MemoryConfig {
        ram_bytes: 32 * MIB as u64,
        scratch_bytes: 64 * MIB as u64,
        scratch_dir: tmp.clone(),
    });
    assert!(hostmem::is_active());
    let stats_line = hostmem::format_stats_line();
    assert!(stats_line.contains("pool_capacity_bytes="), "{stats_line}");
    assert_eq!(token(&stats_line, "anon_allocs"), 0, "{stats_line}");
    assert_eq!(token(&stats_line, "anon_failures"), 0, "{stats_line}");
    assert!(
        !stats_line.contains("file_allocs=")
            && !stats_line.contains("ram_allocs=")
            && !stats_line.contains(" live_bytes=")
            && !stats_line.contains(" failures="),
        "no inert legacy counter tokens: {stats_line}"
    );
    let base_live = token(&stats_line, "anon_live_bytes");

    // >1 MiB zeroed allocation uses anonymous mmap through CountingAlloc.
    let mut big: Vec<u8> = vec![0; 8 * MIB + 17];
    assert!(big.iter().all(|&b| b == 0));
    for (i, b) in big.iter_mut().enumerate() {
        *b = (i % 251) as u8;
    }
    let line = hostmem::format_stats_line();
    assert!(token(&line, "anon_allocs") >= 1, "{line}");
    assert_eq!(token(&line, "anon_live_bytes"), base_live + big.len() as u64, "{line}");

    // mremap growth within the big class preserves contents (Vec::reserve_exact
    // on a Vec whose capacity is below the threshold crosses to anonymous).
    let saved = big[..4096].to_vec();
    big.reserve_exact(16 * MIB - big.len());
    big.resize(16 * MIB, 0x5a);
    assert_eq!(&big[..4096], &saved[..]);
    let line = hostmem::format_stats_line();
    assert_eq!(token(&line, "anon_live_bytes"), base_live + (16 * MIB) as u64, "{line}");

    // Big -> small crossing releases the mapping to the system heap.
    big.truncate(4096);
    big.shrink_to_fit();
    let line = hostmem::format_stats_line();
    assert!(token(&line, "anon_live_bytes") <= base_live, "{line}");

    // Small -> big crossing allocates a fresh anonymous mapping.
    let mut small: Vec<u8> = Vec::with_capacity(512);
    small.extend_from_slice(&saved);
    small.reserve_exact(4 * MIB - small.len());
    small.resize(4 * MIB, 0);
    assert_eq!(&small[..4096], &saved[..]);
    let line = hostmem::format_stats_line();
    assert_eq!(token(&line, "anon_live_bytes"), base_live + (4 * MIB) as u64, "{line}");

    drop(small);
    let line = hostmem::format_stats_line();
    assert!(token(&line, "anon_live_bytes") <= base_live, "{line}");
    assert_eq!(token(&line, "anon_failures"), 0, "{line}");
    assert!(!line.contains(" failures="), "no inert failure token: {line}");
    let _ = std::fs::remove_dir_all(&tmp);
}
