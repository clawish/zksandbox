//! F-48e.6: allocations made before `hostmem::init` / `budget::configure` are
//! charged while inactive, so freeing them afterwards cannot underflow the
//! process-wide resident accounting (debug assert in debug, undercount in release).

#![cfg(target_os = "linux")]

use zks_paged::budget;
use zks_prover::hostmem::{self, MemoryConfig};
use zks_prover::memtrace::CountingAlloc;

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

// Below the 1 MiB anonymous-mmap allocator threshold (typical startup heap
// block): routed through `System` before AND after configure, so only the
// budget accounting is under test here.
const PRE_INIT_LEN: usize = 256 << 10;

#[test]
fn pre_init_allocation_freed_after_configure_does_not_underflow() {
    // Process-startup allocation, before the host memory manager is installed.
    let pre: Vec<u8> = vec![0x5a; PRE_INIT_LEN];
    let before_configure = budget::accounted_bytes();
    assert!(
        before_configure >= PRE_INIT_LEN as u64,
        "pre-init allocation must be charged while inactive: accounted={before_configure}"
    );

    hostmem::init(MemoryConfig {
        ram_bytes: 128 << 20,
        scratch_bytes: 0,
        scratch_dir: std::env::temp_dir(),
    });
    assert!(budget::is_active());
    let after_init = budget::accounted_bytes();
    assert!(
        after_init >= before_configure,
        "configure must not reset pre-init accounting: before={before_configure} after={after_init}"
    );

    let expected = after_init
        .checked_sub(PRE_INIT_LEN as u64)
        .expect("pre-init block must be accounted for before release");
    drop(pre);
    assert_eq!(
        budget::accounted_bytes(),
        expected,
        "freeing a pre-init block after configure must balance exactly"
    );
}
