//! F-48e.6: a single request exceeding the remaining budget aborts with the
//! explicit memory-cap error BEFORE the OS allocation is attempted. The child
//! branch asks for 128 TiB (beyond x86-64 user address space), so a regression
//! to charge-after-allocate would hit `fatal_allocation_failure` instead.

#![cfg(target_os = "linux")]

use std::alloc::Layout;
use zks_prover::hostmem::{self, MemoryConfig};
use zks_prover::memtrace::CountingAlloc;

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

const CHILD: &str = "ZKS_TEST_OVER_BUDGET_CHILD";
const REQUEST: usize = 1usize << 47;

#[test]
fn oversized_single_request_aborts_with_memory_cap_error_before_allocating() {
    if std::env::var_os(CHILD).is_some() {
        let mut scratch = std::env::temp_dir();
        scratch.push("zks-over-budget-reservation");
        hostmem::init(MemoryConfig {
            ram_bytes: 64 << 20,
            scratch_bytes: 0,
            scratch_dir: scratch,
        });
        let layout = Layout::from_size_align(REQUEST, 1).unwrap();
        let p = unsafe { std::alloc::alloc(layout) };
        assert!(
            p.is_null(),
            "over-budget request must abort before allocation"
        );
        unsafe { std::alloc::dealloc(p, layout) };
        return;
    }

    let exe = std::env::current_exe().expect("current test executable");
    let out = std::process::Command::new(exe)
        .arg("--exact")
        .arg("oversized_single_request_aborts_with_memory_cap_error_before_allocating")
        .env(CHILD, "1")
        .output()
        .expect("spawn child test process");
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "over-budget request must exit non-zero: {err}");
    assert!(
        err.contains("out-of-model host failure: [memory] ram memory cap exceeded (allocation)"),
        "{err}"
    );
    assert!(err.contains("ram=67108864 bytes"), "{err}");
    assert!(err.contains("budget=100663296 bytes"), "{err}");
    assert!(err.contains("requested=140737488355328 bytes"), "{err}");
    assert!(
        !err.contains("host memory manager could not satisfy an allocation"),
        "must abort before OS allocation is attempted: {err}"
    );
}
