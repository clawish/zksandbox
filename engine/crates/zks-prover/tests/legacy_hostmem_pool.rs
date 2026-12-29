//! F-48e.5 regression: `ZKS_HOSTMEM_LEGACY_POOL=1` (the documented F-40
//! mmap+cgroup A/B reference path) must route >=1 MiB allocations, reallocs
//! and deallocs through the same global Manager. Before the fix, `alloc_global`
//! used `System` while `dealloc_global`/`realloc_global` used the Manager, so
//! a `zks prove` with the legacy env var hung at 0% CPU in futex_wait.
//!
//! The allocation sequence runs in a child process with the env var set before
//! process start (legacy_pool_enabled caches it in a OnceLock) and with
//! `CountingAlloc` installed as the global allocator, exactly as in the `zks`
//! CLI. The parent bounds the child with a timeout so a regression fails
//! cleanly instead of hanging CI.

#![cfg(target_os = "linux")]

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use zks_prover::hostmem::{self, MemoryConfig};
use zks_prover::memtrace::CountingAlloc;

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

const MIB: usize = 1 << 20;
const CHILD_MARKER: &str = "F48E5_LEGACY_HOSTMEM_CHILD";
const OK_MARKER: &str = "LEGACY_HOSTMEM_OK";

fn temp_dir() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("zks-legacy-hostmem-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn write_pattern(buf: &mut [u8]) {
    for (i, b) in buf.iter_mut().enumerate() {
        *b = (i % 251) as u8;
    }
}

fn check_pattern(buf: &[u8]) {
    for (i, &b) in buf.iter().enumerate() {
        assert_eq!(b, (i % 251) as u8, "pattern mismatch at byte {i}");
    }
}

#[test]
fn legacy_pool_global_allocator_roundtrip() {
    if std::env::var_os(CHILD_MARKER).is_none() {
        let mut child = Command::new(std::env::current_exe().expect("test exe path"))
            .args(["--exact", "legacy_pool_global_allocator_roundtrip", "--nocapture"])
            .env(CHILD_MARKER, "1")
            .env("ZKS_HOSTMEM_LEGACY_POOL", "1")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn legacy hostmem child");
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            match child.try_wait().expect("poll legacy hostmem child") {
                Some(_) => break,
                None if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(100)),
                None => {
                    let _ = child.kill();
                    let _ = child.wait();
                    panic!("legacy hostmem child hung (futex_wait regression); killed after 60s");
                }
            }
        }
        let out = child.wait_with_output().expect("collect legacy hostmem child output");
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            out.status.success(),
            "legacy hostmem child failed: status={}\nstdout:\n{}\nstderr:\n{}",
            out.status,
            stdout,
            stderr
        );
        assert!(
            stdout.contains(OK_MARKER),
            "legacy hostmem child did not report completion:\n{stdout}\n{stderr}"
        );
        print!("{stdout}");
        return;
    }

    // Child: env var was present at process start, so legacy_pool_enabled() is
    // true and hostmem::init installs the F-40 Manager as the global backend.
    assert!(std::env::var_os("ZKS_HOSTMEM_LEGACY_POOL").is_some());
    let dir = temp_dir();
    hostmem::init(MemoryConfig {
        ram_bytes: (32 * MIB) as u64,
        scratch_bytes: (64 * MIB) as u64,
        scratch_dir: dir.clone(),
    });
    assert!(hostmem::is_active(), "legacy Manager must be active");
    let baseline = hostmem::stats();
    assert_eq!(baseline.live_bytes, 0, "baseline manager accounting must be zero");

    // 1) Zeroed 8 MiB: fresh mmap (RAM kind), then write a pattern in place.
    let mut a = vec![0u8; 8 * MIB];
    assert!(a.iter().all(|&b| b == 0), "zeroed allocation must be zero-filled");
    write_pattern(&mut a);

    // 2) Grow 8 -> 24 MiB (realloc); old bytes must survive.
    a.resize(24 * MIB, 0xAB);
    check_pattern(&a[..8 * MIB]);

    // 3) Non-zeroed 16 MiB: exceeds the 32 MiB RAM budget once added to a,
    //    so it exercises file-backed scratch (MAP_SHARED) allocation too.
    let mut b = Vec::with_capacity(16 * MIB);
    let seed: Vec<u8> = (0..251u8).collect();
    while b.len() < 16 * MIB {
        b.extend_from_slice(&seed);
    }
    b.truncate(16 * MIB);
    write_pattern(&mut b);
    check_pattern(&b);
    assert!(hostmem::stats().file_allocs >= 1, "expected scratch spill under legacy pool");

    // 4) Grow 16 -> 32 MiB (realloc on a scratch-backed block).
    b.resize(32 * MIB, 0x5A);
    check_pattern(&b[..16 * MIB]);

    // 5) Shrink 24 -> 4 MiB (in-place managed shrink), then cross the 1 MiB
    //    threshold down to 512 bytes (big -> System) and back up (small -> big).
    a.truncate(4 * MIB);
    a.shrink_to_fit();
    check_pattern(&a);
    a.resize(512, 0);
    a.shrink_to_fit();
    check_pattern(&a);
    let mut c = a.to_vec();
    c.reserve_exact(8 * MIB - c.len());
    c.resize(8 * MIB, 0x3C);
    check_pattern(&c[..512]);

    drop(a);
    drop(b);
    drop(c);

    let final_stats = hostmem::stats();
    assert_eq!(final_stats.live_bytes, baseline.live_bytes, "manager accounting must return to baseline");
    assert_eq!(final_stats.ram_live_bytes, 0);
    assert_eq!(final_stats.scratch_live_bytes, 0);
    assert_eq!(final_stats.failures, 0, "no managed allocation failures expected");
    assert!(final_stats.ram_allocs + final_stats.file_allocs >= 2);

    println!(
        "{OK_MARKER} ram_allocs={} file_allocs={} peak_live_bytes={} live_bytes={}",
        final_stats.ram_allocs,
        final_stats.file_allocs,
        final_stats.peak_live_bytes,
        final_stats.live_bytes
    );
    let mut out = std::io::stdout().lock();
    let _ = out.flush();
    let _ = std::fs::remove_dir_all(&dir);
}
