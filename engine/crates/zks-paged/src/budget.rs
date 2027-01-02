//! F-48e.6 — process-wide resident-memory budget enforcement for `[memory] ram`.
//!
//! `ram` is the total process resident-memory cap: every tracked live
//! allocation (all sizes routed through the host global allocator) plus every
//! resident `zks-paged` cache buffer is charged against `ram` plus the
//! documented fixed allowance (32 MiB). When a charge would exceed the budget,
//! the process aborts immediately with an explicit memory-cap error naming
//! `ram` and the budget, exits non-zero, and never writes a proof/instance/
//! receipt (the host writes outputs only after proving returns). Actual
//! process RSS/VmHWM is also sampled at phase marks and allocation
//! checkpoints so untracked resident memory (freed allocator arena pages,
//! stacks, binary mappings) cannot silently exceed the cap.
//!
//! OS page cache for paged I/O (`pread`/`pwrite`) is kernel-managed and
//! outside this budget; `scratch` is disk capacity; no cgroup is used.

use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};

/// Documented fixed allowance on top of `[memory] ram` (matches the F-48e.5
/// A/B gate's `--allowance-mib 32` and the doctor/CLI contract).
pub const FIXED_ALLOWANCE_BYTES: u64 = 32 << 20;

static ACTIVE: AtomicBool = AtomicBool::new(false);
static RAM_BYTES: AtomicU64 = AtomicU64::new(0);
static BUDGET_BYTES: AtomicU64 = AtomicU64::new(0);
static ACCOUNTED: AtomicI64 = AtomicI64::new(0);
static PEAK_ACCOUNTED: AtomicU64 = AtomicU64::new(0);
static NEXT_RSS_CHECK: AtomicU64 = AtomicU64::new(0);
/// Debug-only marker: budget was overridden by the deterministic test hook.
static TEST_OVERRIDE: AtomicBool = AtomicBool::new(false);

/// Bytes sampled between automatic RSS checks during allocation charging.
const RSS_CHECK_STEP: u64 = 8 << 20;

/// Install the process-wide resident budget from the resolved `[memory] ram`.
/// Idempotent in effect (last configured values win for a process that
/// reconfigures); the CLI calls this once from `hostmem::init`. Does **not**
/// reset `ACCOUNTED`: allocations made during process startup before `init`
/// were already charged (see [`charge`]), so their later frees balance exactly.
pub fn configure(ram_bytes: u64) {
    let budget = ram_bytes.saturating_add(FIXED_ALLOWANCE_BYTES);
    RAM_BYTES.store(ram_bytes, Ordering::Relaxed);
    BUDGET_BYTES.store(budget, Ordering::Relaxed);
    NEXT_RSS_CHECK.store(0, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Release);
    let cur = accounted_bytes();
    if cur > budget {
        fatal_cap(cur, 0, "pre-init resident accounting");
    }
}

/// True once `configure` installed a budget.
pub fn is_active() -> bool {
    ACTIVE.load(Ordering::Acquire)
}

pub fn ram_bytes() -> u64 {
    RAM_BYTES.load(Ordering::Relaxed)
}

pub fn allowance_bytes() -> u64 {
    FIXED_ALLOWANCE_BYTES
}

/// Total resident budget: `ram + FIXED_ALLOWANCE_BYTES`.
pub fn budget_bytes() -> u64 {
    BUDGET_BYTES.load(Ordering::Relaxed)
}

/// Currently accounted live bytes (tracked allocations + paged cache buffers).
pub fn accounted_bytes() -> u64 {
    let v = ACCOUNTED.load(Ordering::Relaxed);
    if v > 0 { v as u64 } else { 0 }
}

/// Peak accounted live bytes over the process lifetime.
pub fn peak_accounted_bytes() -> u64 {
    PEAK_ACCOUNTED.load(Ordering::Relaxed)
}

/// Test-only (debug builds): lower/override the resident budget so a
/// deterministic over-budget CLI test can exercise the runtime abort path
/// without a multi-gigabyte proof. Not compiled into release binaries.
#[cfg(debug_assertions)]
pub fn set_budget_for_test(cap_bytes: u64) {
    TEST_OVERRIDE.store(true, Ordering::Relaxed);
    BUDGET_BYTES.store(cap_bytes, Ordering::Relaxed);
    ACTIVE.store(true, Ordering::Release);
    let cur = accounted_bytes();
    if cur > cap_bytes {
        fatal_cap(cur, 0, "test budget override");
    }
}

/// Reserve `delta` bytes of resident memory against the budget. Called from
/// the global allocator **before** allocating and from `zks-paged` cache-buffer
/// allocation. `ACCOUNTED` is always accumulated from process start (even
/// while `ACTIVE == false`) so `release` of pre-`configure` allocations cannot
/// underflow; enforcement applies once `ACTIVE`. Aborts non-zero with the
/// explicit memory-cap error when the budget would be exceeded.
pub fn charge(delta: u64) {
    if delta == 0 {
        return;
    }
    let prev = ACCOUNTED.fetch_add(delta as i64, Ordering::Relaxed);
    let new = prev.saturating_add(delta as i64);
    let new_u = if new > 0 { new as u64 } else { 0 };
    PEAK_ACCOUNTED.fetch_max(new_u, Ordering::Relaxed);
    if !ACTIVE.load(Ordering::Acquire) {
        return;
    }
    let budget = BUDGET_BYTES.load(Ordering::Relaxed);
    if new_u > budget {
        fatal_cap(new_u, delta, "allocation");
    }
    maybe_check_rss(new_u);
}

/// Release `delta` bytes previously charged.
pub fn release(delta: u64) {
    if delta == 0 {
        return;
    }
    let prev = ACCOUNTED.fetch_sub(delta as i64, Ordering::Relaxed);
    debug_assert!(
        prev >= delta as i64,
        "memory budget accounting underflow: prev={prev} delta={delta}"
    );
}

/// Adjust accounting for a successful reallocation from `old` to `new`.
pub fn adjust(old: u64, new: u64) {
    if new > old {
        charge(new - old);
    } else if old > new {
        release(old - new);
    }
}

/// Check the actual process RSS/VmHWM against the budget. Called at phase
/// marks (and periodically from `charge`), so a completed proof cannot have a
/// peak RSS above the budget even if some resident pages escaped allocation
/// accounting.
pub fn check_rss() {
    if !ACTIVE.load(Ordering::Acquire) {
        return;
    }
    let budget = BUDGET_BYTES.load(Ordering::Relaxed);
    let cur = current_rss_bytes();
    let peak = peak_rss_bytes();
    if cur > budget || peak > budget {
        fatal_rss(cur, peak);
    }
}

/// One-line diagnostics for `zks doctor` / `--memory-stats` / tests.
pub fn stats_suffix() -> String {
    format!(
        "budget_bytes={} accounted_bytes={} peak_accounted_bytes={}",
        budget_bytes(),
        accounted_bytes(),
        peak_accounted_bytes(),
    )
}

/// Snapshot of actual resident pages vs charged bytes at a phase boundary.
#[derive(Clone, Copy, Debug)]
pub struct ResidentSnapshot {
    pub rss_bytes: u64,
    pub accounted_bytes: u64,
}

/// Release free allocator arena pages back to the OS before the in-process
/// verifier loads its own pages (`zks run` verify boundary, F-48e.7). Host-side
/// only: never affects proof, instance, receipt or `T` bytes.
pub fn release_free_arena_pages() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    unsafe {
        libc::malloc_trim(0);
    }
}

/// Take a resident/accounted snapshot at the `zks run` verify boundary.
pub fn resident_snapshot() -> ResidentSnapshot {
    ResidentSnapshot {
        rss_bytes: current_rss_bytes(),
        accounted_bytes: accounted_bytes(),
    }
}

/// F-48e.7 Option 1: charge the unaccounted in-process verifier resident pages
/// (`rss - accounted` delta across verification) against the same hard
/// `[memory] ram` budget, then enforce `ram + 32 MiB` before any receipt is
/// produced. The caller invokes this at the `zks run` verify boundary; if the
/// verifier's pages cannot fit, `charge`/`check_rss` abort with the explicit
/// `[memory] ram memory cap exceeded` error and no receipt is written.
pub fn account_verifier_resident(before: ResidentSnapshot) {
    let after = resident_snapshot();
    let before_residual = before.rss_bytes.saturating_sub(before.accounted_bytes);
    let after_residual = after.rss_bytes.saturating_sub(after.accounted_bytes);
    let delta = after_residual.saturating_sub(before_residual);
    charge(delta);
    check_rss();
}

fn maybe_check_rss(accounted: u64) {
    let next = NEXT_RSS_CHECK.load(Ordering::Relaxed);
    if accounted < next {
        return;
    }
    let new_next = (accounted / RSS_CHECK_STEP + 1).saturating_mul(RSS_CHECK_STEP);
    if NEXT_RSS_CHECK
        .compare_exchange(next, new_next, Ordering::Relaxed, Ordering::Relaxed)
        .is_ok()
    {
        check_rss();
    }
}

fn current_rss_bytes() -> u64 {
    #[cfg(target_os = "linux")]
    {
        // Read /proc/self/statm with raw syscalls (no allocation in the
        // allocator charge path): field 2 is resident pages.
        const PATH: &[u8] = b"/proc/self/statm\0";
        let fd = unsafe {
            libc::open(PATH.as_ptr() as *const libc::c_char, libc::O_RDONLY | libc::O_CLOEXEC)
        };
        if fd < 0 {
            return 0;
        }
        let mut buf = [0u8; 128];
        let n = unsafe {
            libc::read(fd, buf.as_mut_ptr() as *mut libc::c_void, buf.len())
        };
        unsafe { libc::close(fd) };
        if n <= 0 {
            return 0;
        }
        let buf = &buf[..n as usize];
        let mut fields = buf
            .split(|&b| b == b' ' || b == b'\n' || b == b'\t')
            .filter(|s| !s.is_empty());
        let _size = fields.next();
        let Some(res) = fields.next() else {
            return 0;
        };
        let mut pages: u64 = 0;
        for &b in res {
            if !b.is_ascii_digit() {
                return 0;
            }
            pages = pages.saturating_mul(10).saturating_add(u64::from(b - b'0'));
        }
        let p = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
        let page = if p > 0 { p as u64 } else { 4096 };
        pages.saturating_mul(page)
    }
    #[cfg(not(target_os = "linux"))]
    {
        0
    }
}

fn peak_rss_bytes() -> u64 {
    #[cfg(unix)]
    {
        let mut ru: libc::rusage = unsafe { std::mem::zeroed() };
        if unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut ru) } != 0 {
            return 0;
        }
        let raw = ru.ru_maxrss.max(0) as u64;
        if cfg!(target_os = "macos") { raw } else { raw.saturating_mul(1024) }
    }
    #[cfg(not(unix))]
    {
        0
    }
}

#[cfg(unix)]
fn write_all(fd: i32, mut bytes: &[u8]) {
    while !bytes.is_empty() {
        let n = unsafe {
            libc::write(fd, bytes.as_ptr() as *const libc::c_void, bytes.len())
        };
        if n <= 0 {
            return;
        }
        bytes = &bytes[n as usize..];
    }
}

#[cfg(not(unix))]
fn write_all(_fd: i32, bytes: &[u8]) {
    let _ = std::io::Write::write_all(&mut std::io::stderr(), bytes);
}

#[cfg(unix)]
fn exit_now() -> ! {
    unsafe { libc::_exit(1) }
}

#[cfg(not(unix))]
fn exit_now() -> ! {
    std::process::exit(1)
}

fn write_u64(fd: i32, mut v: u64) {
    let mut buf = [0u8; 20];
    let mut i = buf.len();
    loop {
        i -= 1;
        buf[i] = b'0' + (v % 10) as u8;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    write_all(fd, &buf[i..]);
}

/// Abort with an explicit memory-cap error naming `ram` and the budget. No
/// allocation is performed here (safe from inside the global allocator).
pub(crate) fn fatal_cap(accounted: u64, requested: u64, what: &str) -> ! {
    let ram = RAM_BYTES.load(Ordering::Relaxed);
    let budget = BUDGET_BYTES.load(Ordering::Relaxed);
    write_all(
        2,
        b"out-of-model host failure: [memory] ram memory cap exceeded (",
    );
    write_all(2, what.as_bytes());
    write_all(2, b"): ram=");
    write_u64(2, ram);
    write_all(2, b" bytes, budget=");
    write_u64(2, budget);
    if TEST_OVERRIDE.load(Ordering::Relaxed) {
        write_all(2, b" bytes (test budget override), accounted=");
    } else {
        write_all(2, b" bytes (ram + ");
        write_u64(2, FIXED_ALLOWANCE_BYTES);
        write_all(2, b" bytes fixed allowance), accounted=");
    }
    write_u64(2, accounted);
    write_all(2, b" bytes, requested=");
    write_u64(2, requested);
    write_all(2, b" bytes; no proof and no receipt produced\n");
    exit_now();
}

fn fatal_rss(current: u64, peak: u64) -> ! {
    let ram = RAM_BYTES.load(Ordering::Relaxed);
    let budget = BUDGET_BYTES.load(Ordering::Relaxed);
    let fields = [
        (&b"ram"[..], ram),
        (&b"budget"[..], budget),
        (&b"resident_rss"[..], current),
        (&b"peak_rss"[..], peak),
        (&b"accounted"[..], accounted_bytes()),
    ];
    write_all(
        2,
        b"out-of-model host failure: [memory] ram memory cap exceeded (resident RSS): ",
    );
    for (i, (label, value)) in fields.iter().enumerate() {
        if i > 0 {
            write_all(2, b", ");
        }
        write_all(2, label);
        write_u64(2, *value);
        write_all(2, b" bytes");
    }
    if TEST_OVERRIDE.load(Ordering::Relaxed) {
        write_all(2, b" (budget = test budget override)");
    } else {
        write_all(2, b" (budget = ram + ");
        write_u64(2, FIXED_ALLOWANCE_BYTES);
        write_all(2, b" bytes fixed allowance)");
    }
    write_all(2, b"; no proof and no receipt produced\n");
    exit_now()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pre_init_allocation_freed_after_configure_does_not_underflow() {
        // In this unit-test binary `ACTIVE` is false until `configure` below.
        // Startup allocations are charged while inactive so their later
        // release after `configure` balances exactly (debug_assert catches
        // any underflow, and the exact accounting assertion catches it in
        // release too).
        let base = accounted_bytes();
        charge(2 << 20);
        assert_eq!(accounted_bytes(), base + (2 << 20));
        configure(1 << 30);
        assert_eq!(accounted_bytes(), base + (2 << 20));
        release(2 << 20);
        assert_eq!(accounted_bytes(), base);
    }

    #[test]
    fn accounting_charge_adjust_release_and_stats_suffix() {
        let p0 = peak_accounted_bytes();
        charge(4096);
        adjust(4096, 8192);
        assert!(peak_accounted_bytes() >= p0.max(8192));
        adjust(8192, 1024);
        release(1024);
        let s = stats_suffix();
        assert!(s.contains("budget_bytes="), "{s}");
        assert!(s.contains("accounted_bytes="), "{s}");
        assert!(s.contains("peak_accounted_bytes="), "{s}");
        assert_eq!(FIXED_ALLOWANCE_BYTES, 32 << 20);
    }
}
