//! Host-side memory manager for the `zks` host (F-48, 0.2.0).
//!
//! The host memory manager is always part of the host: it owns one working pool
//! made of two budgets, both host-only and never part of a receipt:
//!
//! * `ram` — RAM budget (default 1g);
//! * `scratch` — explicit disk scratch budget (default 2g; `0` = pure RAM).
//!
//! F-48e.4 default: allocations at or above an internal 1 MiB threshold are
//! served by direct anonymous `MAP_PRIVATE | MAP_ANONYMOUS` mappings with
//! `mremap(MREMAP_MAYMOVE)` on resize, never `MAP_SHARED` scratch spill and
//! never double-reserving `ram` alongside the explicit paged store cache.
//! Smaller allocations stay on the normal system heap and are counted by
//! `memtrace::CountingAlloc` and covered by the fixed floor in the budget
//! model. The explicit paging tables (witness, twist, Shout, PCS, Merkle) are
//! the bounded working set; `scratch` is an admission and explicit-paging
//! budget, not an allocator spill target. The `Manager` validates the scratch
//! directory, tmpfs and free space for `pool_info`/admission/doctor; live
//! allocator telemetry is reported by `anon_*` counters only.

use std::alloc::{GlobalAlloc, Layout, System};
use std::ffi::CString;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

/// Internal anonymous-mmap allocation threshold (1 MiB). Not part of
/// the F-48 host config interface (which has only `ram`, `scratch`,
/// `scratch_dir`).
pub const THRESHOLD_BYTES: usize = 1 << 20;

const HEADER_RESERVE: usize = 64;
/// Header magic for an anonymous RAM-pool mapping.
#[cfg(target_os = "linux")]
const ANON_MAGIC: u64 = 0x5A4B_414E_4F4E_3031; // "ZKANON01"

#[repr(C)]
struct BigHeader {
    magic: u64,
    size: u64,
    map_len: u64,
    base: *mut u8,
    _pad: [u8; 24],
}

const _: () = assert!(std::mem::size_of::<BigHeader>() <= HEADER_RESERVE);
const _: () = assert!(HEADER_RESERVE % 16 == 0);

/// Host memory configuration: the two budgets plus the scratch directory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemoryConfig {
    pub ram_bytes: u64,
    pub scratch_bytes: u64,
    pub scratch_dir: PathBuf,
}

/// Manager/pool view used by `zks doctor` and admission.
#[derive(Clone, Debug)]
pub struct PoolInfo {
    pub ram_bytes: u64,
    pub scratch_bytes: u64,
    pub scratch_dir: PathBuf,
    pub dir_free_bytes: Option<u64>,
    /// Effective pool capacity: `ram + min(scratch, scratch_free)` when
    /// scratch is enabled, or `ram` for pure RAM (`scratch = 0`); `None` if
    /// the manager cannot determine capacity (e.g. scratch dir error).
    pub pool_capacity_bytes: Option<u64>,
    pub init_error: Option<String>,
}

struct Manager {
    dir: PathBuf,
    ram_budget: u64,
    scratch_budget: u64,
    init_error: Option<String>,
}

impl Manager {
    fn new(config: MemoryConfig) -> Self {
        let dir = config.scratch_dir;
        let mut init_error: Option<String> = None;
        if config.ram_bytes == 0 {
            init_error = Some("ram budget must be greater than 0".to_string());
        }
        if init_error.is_none() && config.scratch_bytes > 0 {
            if !dir_bytes_safe(&dir) {
                init_error = Some(format!("scratch directory path too long: {}", dir.display()));
            } else if !dir.is_dir() {
                match fs::DirBuilder::new().recursive(true).create(&dir) {
                    Ok(()) => {}
                    Err(e) => {
                        init_error = Some(format!("cannot create {}: {e}", dir.display()));
                    }
                }
            }
            if init_error.is_none() {
                if let Err(e) = check_scratch_filesystem(&dir) {
                    init_error = Some(e);
                }
            }
            if init_error.is_none() && scratch_free_bytes(&dir) == Some(0) {
                init_error = Some(format!("scratch directory {} has no free space", dir.display()));
            }
        }
        Manager {
            dir,
            ram_budget: config.ram_bytes,
            scratch_budget: config.scratch_bytes,
            init_error,
        }
    }

    fn dir_free_bytes(&self) -> Option<u64> {
        if self.init_error.is_some() || self.scratch_budget == 0 {
            return None;
        }
        scratch_free_bytes(&self.dir)
    }

    fn pool_info(&self) -> PoolInfo {
        let dir_free_bytes = self.dir_free_bytes();
        let pool_capacity_bytes = if self.init_error.is_some() {
            None
        } else if self.scratch_budget == 0 {
            Some(self.ram_budget)
        } else {
            match dir_free_bytes {
                Some(free) => Some(
                    self.ram_budget
                        .saturating_add(self.scratch_budget.min(free)),
                ),
                None => None,
            }
        };
        PoolInfo {
            ram_bytes: self.ram_budget,
            scratch_bytes: self.scratch_budget,
            scratch_dir: self.dir.clone(),
            dir_free_bytes,
            pool_capacity_bytes,
            init_error: self.init_error.clone(),
        }
    }
}

fn dir_bytes_safe(path: &Path) -> bool {
    path.to_string_lossy().len() + 80 < 512
}

fn scratch_free_bytes(dir: &Path) -> Option<u64> {
    let c = CString::new(dir.to_string_lossy().as_bytes()).ok()?;
    #[cfg(unix)]
    {
        // SAFETY: `c` is a valid NUL-terminated path and `statvfs` is zeroed.
        unsafe {
            let mut stat: libc::statvfs = std::mem::zeroed();
            if libc::statvfs(c.as_ptr(), &mut stat) != 0 {
                return None;
            }
            let block = u64::try_from(stat.f_frsize).ok().filter(|&v| v > 0)?;
            let avail = u64::try_from(stat.f_bavail).ok()?;
            Some(avail.saturating_mul(block))
        }
    }
    #[cfg(not(unix))]
    {
        let _ = c;
        None
    }
}

#[cfg(target_os = "linux")]
fn check_scratch_filesystem(dir: &Path) -> Result<(), String> {
    const TMPFS_MAGIC: i64 = 0x0102_1994;
    const RAMFS_MAGIC: i64 = 0x8584_58f6;
    let c = CString::new(dir.to_string_lossy().as_bytes())
        .map_err(|_| format!("scratch directory path is not valid UTF-8/C string: {}", dir.display()))?;
    // SAFETY: `c` is a valid NUL-terminated path and `statfs` is zeroed.
    let f_type = unsafe {
        let mut st: libc::statfs = std::mem::zeroed();
        if libc::statfs(c.as_ptr(), &mut st) != 0 {
            return Err(format!(
                "cannot stat scratch directory {}: {}",
                dir.display(),
                std::io::Error::last_os_error()
            ));
        }
        st.f_type as i64
    };
    if f_type == TMPFS_MAGIC || f_type == RAMFS_MAGIC {
        return Err(format!(
            "scratch directory {} is on tmpfs/ramfs; choose a real disk (not tmpfs)",
            dir.display()
        ));
    }
    Ok(())
}

#[cfg(not(target_os = "linux"))]
fn check_scratch_filesystem(_dir: &Path) -> Result<(), String> {
    Ok(())
}

#[cfg(unix)]
fn page_size() -> usize {
    let p = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    if p > 0 { p as usize } else { 4096 }
}

#[cfg(not(unix))]
fn page_size() -> usize {
    4096
}

static GLOBAL: OnceLock<Manager> = OnceLock::new();

/// Initialize the process-wide manager with the resolved host config. Must be
/// called before the first managed allocation (the CLI resolves config in
/// every memory-using command; idempotent).
pub fn init(config: MemoryConfig) {
    // F-48e.3: host-derived bounded paging config for the migrated twist/m0
    // tables. `ram_bytes` is the F-48e.2 total resident budget; the partition
    // constants derive cache_bytes and the pinned window from it.
    // Process-global and first-call-wins (documented on `configure_prover`):
    // a multi-config process must start fresh rather than reconfigure.
    let ram_bytes = config.ram_bytes;
    let _ = zks_paged::configure_prover(zks_paged::ProverPagingConfig {
        ram_bytes,
        scratch_dir: config.scratch_dir.clone(),
    });
    if GLOBAL.set(Manager::new(config)).is_ok() {
        // F-48e.6: install the runtime resident-memory budget for every
        // allocation (global allocator) and paged cache buffer.
        zks_paged::budget::configure(ram_bytes);
        #[cfg(debug_assertions)]
        if let Ok(v) = std::env::var("ZKS_TEST_MEMORY_CAP_BYTES") {
            if let Ok(cap) = v.trim().parse::<u64>() {
                zks_paged::budget::set_budget_for_test(cap);
            }
        }
    }
}

fn global() -> Option<&'static Manager> {
    GLOBAL.get()
}

/// Whether the process-wide host memory manager has been initialized.
pub fn is_active() -> bool {
    global().is_some()
}

/// Pool view for the configured host memory budgets.
pub fn pool_info() -> PoolInfo {
    match global() {
        Some(m) => m.pool_info(),
        None => Manager::new(MemoryConfig {
            ram_bytes: 0,
            scratch_bytes: 0,
            scratch_dir: PathBuf::new(),
        })
        .pool_info(),
    }
}

/// F-48e.6: re-check the process resident-memory budget (actual RSS/VmHWM)
/// before a proof or receipt is returned; aborts with the explicit memory-cap
/// error if the peak exceeded `ram` plus the fixed allowance.
pub fn check_resident_budget() {
    zks_paged::budget::check_rss();
}

/// F-48e.7 Option 1: call immediately before in-process verification in
/// `zks run`. Releases prove-phase free allocator arena pages (Linux glibc)
/// and snapshots resident vs accounted bytes so the verifier's own pages can
/// be charged at [`verifier_boundary_after`].
pub fn verifier_boundary_before() -> zks_paged::budget::ResidentSnapshot {
    zks_paged::budget::release_free_arena_pages();
    zks_paged::budget::resident_snapshot()
}

/// F-48e.7 Option 1: call immediately after in-process verification in
/// `zks run`, before receipt derivation/output. Charges the unaccounted
/// in-process verifier resident pages against `ram` and enforces the same
/// hard `ram + 32 MiB` cap as `zks prove`; aborts non-zero with the explicit
/// memory-cap error and no receipt if the pages do not fit.
pub fn verifier_boundary_after(before: zks_paged::budget::ResidentSnapshot) {
    zks_paged::budget::account_verifier_resident(before);
}

/// Live anonymous-mmap allocator counters for CLI diagnostics/tests.
pub fn anon_stats_suffix() -> String {
    format!(
        "anon_allocs={} anon_live_bytes={} anon_peak_live_bytes={} anon_failures={} {}",
        ANON_ALLOCS.load(Ordering::Relaxed),
        ANON_LIVE.load(Ordering::Relaxed),
        ANON_PEAK.load(Ordering::Relaxed),
        ANON_FAILURES.load(Ordering::Relaxed),
        zks_paged::budget::stats_suffix(),
    )
}

/// One-line accounting report for CLI diagnostics/tests: configured budgets
/// plus live anonymous-mmap allocator counters (no inert legacy fields).
pub fn format_stats_line() -> String {
    let info = pool_info();
    format!(
        "[host-memory] ram_bytes={} scratch_bytes={} scratch_dir={} scratch_free_bytes={} pool_capacity_bytes={} {}",
        info.ram_bytes,
        info.scratch_bytes,
        info.scratch_dir.display(),
        info.dir_free_bytes
            .map_or_else(|| "unknown".to_string(), |v| v.to_string()),
        info.pool_capacity_bytes
            .map_or_else(|| "unknown".to_string(), |v| v.to_string()),
        anon_stats_suffix(),
    )
}

/// Clean out-of-model exit when a global allocation fails after admission.
/// Writes a fixed message with `write(2)` (no allocation) and exits 1; the CLI
/// has not written any proof/instance/receipt yet at that point.
pub(crate) fn fatal_allocation_failure() -> ! {
    const MSG: &[u8] = b"out-of-model host failure: host memory manager could not satisfy an allocation (anonymous-mmap or system heap allocation failed); no proof and no receipt produced\n";
    #[cfg(unix)]
    unsafe {
        let _ = libc::write(2, MSG.as_ptr() as *const libc::c_void, MSG.len());
        libc::_exit(1);
    }
    #[cfg(not(unix))]
    {
        std::process::exit(1);
    }
}

#[cfg(target_os = "linux")]
static ANON_ALLOCS: AtomicU64 = AtomicU64::new(0);
#[cfg(target_os = "linux")]
static ANON_LIVE: AtomicU64 = AtomicU64::new(0);
#[cfg(target_os = "linux")]
static ANON_PEAK: AtomicU64 = AtomicU64::new(0);
#[cfg(target_os = "linux")]
static ANON_FAILURES: AtomicU64 = AtomicU64::new(0);

/// True only after `init` installed the F-48e.4 default anonymous-mmap
/// allocator. Commands that never call `init` (e.g. `zks keygen`) keep all
/// allocations on `System`; their >=1 MiB `mmap` pointers have no `BigHeader`,
/// so `dealloc_global`/`realloc_global` must never read one here.
fn anon_enabled() -> bool {
    global().is_some()
}

#[cfg(target_os = "linux")]
fn anon_map_len(size: usize, align: usize) -> Option<usize> {
    let page = page_size();
    let span = HEADER_RESERVE.checked_add(align.checked_sub(1)?)?.checked_add(size)?;
    let len = span.checked_add(page - 1)? & !(page - 1);
    (len > 0).then_some(len)
}

#[cfg(target_os = "linux")]
unsafe fn anon_alloc(layout: Layout, _zeroed: bool) -> *mut u8 {
    let size = layout.size();
    let align = layout.align().max(1);
    let Some(map_len) = anon_map_len(size, align) else {
        ANON_FAILURES.fetch_add(1, Ordering::Relaxed);
        return std::ptr::null_mut();
    };
    // SAFETY: anonymous private mapping; fd is ignored (-1). Fresh anonymous
    // pages are zero-filled, so both zeroed and non-zeroed callers are served.
    let mapped = unsafe {
        libc::mmap(
            std::ptr::null_mut(),
            map_len,
            libc::PROT_READ | libc::PROT_WRITE,
            libc::MAP_PRIVATE | libc::MAP_ANONYMOUS,
            -1,
            0,
        )
    };
    if mapped == libc::MAP_FAILED {
        ANON_FAILURES.fetch_add(1, Ordering::Relaxed);
        return std::ptr::null_mut();
    }
    let base = mapped as *mut u8;
    let base_addr = base as usize;
    let p_addr = (base_addr + HEADER_RESERVE + align - 1) & !(align - 1);
    let header_addr = p_addr - HEADER_RESERVE;
    if header_addr < base_addr || p_addr + size > base_addr + map_len {
        unsafe { libc::munmap(mapped, map_len) };
        ANON_FAILURES.fetch_add(1, Ordering::Relaxed);
        return std::ptr::null_mut();
    }
    unsafe {
        std::ptr::write(
            header_addr as *mut BigHeader,
            BigHeader {
                magic: ANON_MAGIC,
                size: size as u64,
                map_len: map_len as u64,
                base,
                _pad: [0; 24],
            },
        );
    }
    ANON_ALLOCS.fetch_add(1, Ordering::Relaxed);
    let live = ANON_LIVE.fetch_add(size as u64, Ordering::Relaxed) + size as u64;
    ANON_PEAK.fetch_max(live, Ordering::Relaxed);
    p_addr as *mut u8
}

#[cfg(target_os = "linux")]
unsafe fn anon_dealloc(ptr: *mut u8) {
    unsafe {
        let header = ptr.sub(HEADER_RESERVE) as *mut BigHeader;
        let h = std::ptr::read(header);
        debug_assert_eq!(h.magic, ANON_MAGIC);
        ANON_LIVE.fetch_sub(h.size, Ordering::Relaxed);
        libc::munmap(h.base as *mut libc::c_void, h.map_len as usize);
    }
}

#[cfg(target_os = "linux")]
unsafe fn anon_realloc(ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
    unsafe {
        let header = ptr.sub(HEADER_RESERVE) as *mut BigHeader;
        let h = std::ptr::read(header);
        debug_assert_eq!(h.magic, ANON_MAGIC);
        if layout.align() <= page_size() {
            if let Some(new_map_len) = anon_map_len(new_size, layout.align().max(1)) {
                // SAFETY: `h.base`/`h.map_len` name a live anonymous mapping owned by us.
                let moved = libc::mremap(
                    h.base as *mut libc::c_void,
                    h.map_len as usize,
                    new_map_len,
                    libc::MREMAP_MAYMOVE,
                );
                if moved != libc::MAP_FAILED {
                    let new_base = moved as *mut u8;
                    let offset = ptr.offset_from(h.base) as usize;
                    let new_ptr = new_base.add(offset);
                    let old_size = h.size;
                    ANON_LIVE.fetch_sub(old_size, Ordering::Relaxed);
                    let live = ANON_LIVE.fetch_add(new_size as u64, Ordering::Relaxed) + new_size as u64;
                    ANON_PEAK.fetch_max(live, Ordering::Relaxed);
                    std::ptr::write(
                        new_ptr.sub(HEADER_RESERVE) as *mut BigHeader,
                        BigHeader {
                            magic: ANON_MAGIC,
                            size: new_size as u64,
                            map_len: new_map_len as u64,
                            base: new_base,
                            _pad: [0; 24],
                        },
                    );
                    return new_ptr;
                }
            }
        }
        // Fallback: allocate-copy-unmap (also covers align > page size).
        let Ok(new_layout) = Layout::from_size_align(new_size, layout.align()) else {
            ANON_FAILURES.fetch_add(1, Ordering::Relaxed);
            return std::ptr::null_mut();
        };
        let np = anon_alloc(new_layout, false);
        if np.is_null() {
            return np;
        }
        std::ptr::copy_nonoverlapping(ptr, np, (h.size as usize).min(new_size));
        anon_dealloc(ptr);
        np
    }
}

/// Internal allocator hooks used by [`super::memtrace::CountingAlloc`].
pub(crate) unsafe fn alloc_global(layout: Layout, zeroed: bool) -> *mut u8 {
    if anon_enabled() && layout.size() >= THRESHOLD_BYTES {
        #[cfg(target_os = "linux")]
        {
            return unsafe { anon_alloc(layout, zeroed) };
        }
    }
    unsafe {
        if zeroed {
            System.alloc_zeroed(layout)
        } else {
            System.alloc(layout)
        }
    }
}

pub(crate) unsafe fn dealloc_global(ptr: *mut u8, layout: Layout) {
    if anon_enabled() && layout.size() >= THRESHOLD_BYTES {
        #[cfg(target_os = "linux")]
        {
            unsafe {
                let header = ptr.sub(HEADER_RESERVE) as *const BigHeader;
                if (*header).magic == ANON_MAGIC {
                    anon_dealloc(ptr);
                    return;
                }
            }
        }
    }
    unsafe { System.dealloc(ptr, layout) };
}

pub(crate) unsafe fn realloc_global(ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
    let old_big = layout.size() >= THRESHOLD_BYTES;
    let new_big = new_size >= THRESHOLD_BYTES;
    if anon_enabled() {
        #[cfg(target_os = "linux")]
        {
            if old_big {
                let is_anon = unsafe {
                    (*(ptr.sub(HEADER_RESERVE) as *const BigHeader)).magic == ANON_MAGIC
                };
                if is_anon && new_big {
                    return unsafe { anon_realloc(ptr, layout, new_size) };
                }
                if is_anon {
                    // Big -> small: System allocation, then release mapping.
                    let Ok(nl) = Layout::from_size_align(new_size, layout.align()) else {
                        return std::ptr::null_mut();
                    };
                    let np = unsafe { System.alloc(nl) };
                    if !np.is_null() {
                        unsafe {
                            std::ptr::copy_nonoverlapping(ptr, np, new_size);
                            anon_dealloc(ptr);
                        }
                    }
                    return np;
                }
            }
            if new_big {
                // Small -> big (or non-anon big block): System allocation
                // copied into a fresh anonymous mapping.
                let Ok(nl) = Layout::from_size_align(new_size, layout.align()) else {
                    return std::ptr::null_mut();
                };
                let np = unsafe { anon_alloc(nl, false) };
                if !np.is_null() {
                    unsafe {
                        std::ptr::copy_nonoverlapping(ptr, np, layout.size().min(new_size));
                        System.dealloc(ptr, layout);
                    }
                }
                return np;
            }
        }
    }
    unsafe { System.realloc(ptr, layout, new_size) }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(target_os = "linux")]
    use std::sync::Mutex;
    use std::sync::atomic::AtomicU64;

    // Serialize tests that assert exact global anon_* counter deltas.
    #[cfg(target_os = "linux")]
    static ANON_TEST_LOCK: Mutex<()> = Mutex::new(());
    static NEXT_TEST: AtomicU64 = AtomicU64::new(0);

    fn temp_dir(tag: &str) -> PathBuf {
        let n = NEXT_TEST.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("zks-hostmem-test-{}-{tag}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    fn manager(tag: &str, ram: u64, scratch: u64) -> (Manager, PathBuf) {
        let dir = temp_dir(tag);
        (
            Manager::new(MemoryConfig {
                ram_bytes: ram,
                scratch_bytes: scratch,
                scratch_dir: dir.clone(),
            }),
            dir,
        )
    }

    const MIB: u64 = 1 << 20;

    fn write_pattern(ptr: *mut u8, len: usize) {
        for i in 0..len {
            unsafe { *ptr.add(i) = (i % 251) as u8 };
        }
    }

    fn check_pattern(ptr: *mut u8, len: usize) {
        for i in 0..len {
            let got = unsafe { *ptr.add(i) };
            assert_eq!(got, (i % 251) as u8, "byte {i}");
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn system_big_hooks_without_init_do_not_read_header() {
        // Commands that never call `hostmem::init` (e.g. `zks keygen`) allocate
        // >=1 MiB via glibc mmap. Realloc/free must pass through System without
        // inspecting a BigHeader before the pointer (unmapped page -> SIGSEGV).
        if global().is_some() {
            return;
        }
        unsafe {
            let l = Layout::from_size_align(2 * MIB as usize, 64).unwrap();
            let p = System.alloc(l);
            assert!(!p.is_null());
            write_pattern(p, 4096);
            let q = realloc_global(p, l, 3 * MIB as usize);
            assert!(!q.is_null());
            check_pattern(q, 4096);
            dealloc_global(q, Layout::from_size_align(3 * MIB as usize, 64).unwrap());
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn anon_alloc_zeroed_alignment_accounting_and_drop() {
        let _guard = ANON_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let base_live = ANON_LIVE.load(Ordering::Relaxed);
        let base_allocs = ANON_ALLOCS.load(Ordering::Relaxed);
        unsafe {
            let size = 2 * MIB as usize + 37;
            let l = Layout::from_size_align(size, 64).unwrap();
            let p = anon_alloc(l, true);
            assert!(!p.is_null());
            assert_eq!((p as usize) % 64, 0);
            for i in 0..size {
                assert_eq!(*p.add(i), 0, "fresh anon mmap must be zeroed");
            }
            assert_eq!(ANON_ALLOCS.load(Ordering::Relaxed), base_allocs + 1);
            assert_eq!(ANON_LIVE.load(Ordering::Relaxed), base_live + size as u64);
            write_pattern(p, 4096);
            anon_dealloc(p);
            assert_eq!(ANON_LIVE.load(Ordering::Relaxed), base_live);
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn anon_realloc_mremap_grow_shrink_and_big_to_small() {
        let _guard = ANON_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let base_live = ANON_LIVE.load(Ordering::Relaxed);
        let base_allocs = ANON_ALLOCS.load(Ordering::Relaxed);
        unsafe {
            let l0 = Layout::from_size_align(2 * MIB as usize, 64).unwrap();
            let p = anon_alloc(l0, false);
            assert!(!p.is_null());
            write_pattern(p, 8192);

            // mremap growth (align <= page size): no extra anon allocation.
            let q = anon_realloc(p, l0, 8 * MIB as usize);
            assert!(!q.is_null());
            check_pattern(q, 8192);
            assert_eq!(ANON_ALLOCS.load(Ordering::Relaxed), base_allocs + 1);
            assert_eq!(ANON_LIVE.load(Ordering::Relaxed), base_live + 8 * MIB);

            // mremap shrink back down inside the big allocation class.
            let l1 = Layout::from_size_align(8 * MIB as usize, 64).unwrap();
            let r = anon_realloc(q, l1, 3 * MIB as usize);
            assert!(!r.is_null());
            check_pattern(r, 8192);
            assert_eq!(ANON_ALLOCS.load(Ordering::Relaxed), base_allocs + 1);
            assert_eq!(ANON_LIVE.load(Ordering::Relaxed), base_live + 3 * MIB);

            // Big -> small shrinks the same mapping in place via mremap.
            let l2 = Layout::from_size_align(3 * MIB as usize, 64).unwrap();
            let s = anon_realloc(r, l2, 4096);
            assert!(!s.is_null());
            check_pattern(s, 4096);
            assert_eq!(ANON_ALLOCS.load(Ordering::Relaxed), base_allocs + 1);
            let sh = std::ptr::read(s.sub(HEADER_RESERVE) as *const BigHeader);
            assert_eq!(sh.size, 4096);
            assert_eq!(ANON_LIVE.load(Ordering::Relaxed), base_live + sh.size);
            anon_dealloc(s);
            assert_eq!(ANON_LIVE.load(Ordering::Relaxed), base_live);
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn anon_realloc_over_page_alignment_falls_back_to_copy() {
        let _guard = ANON_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let base_live = ANON_LIVE.load(Ordering::Relaxed);
        let base_allocs = ANON_ALLOCS.load(Ordering::Relaxed);
        unsafe {
            let l0 = Layout::from_size_align(2 * MIB as usize, 8192).unwrap();
            let p = anon_alloc(l0, true);
            assert_eq!((p as usize) % 8192, 0);
            write_pattern(p, 4096);
            let q = anon_realloc(p, l0, 4 * MIB as usize);
            assert!(!q.is_null());
            assert_eq!((q as usize) % 8192, 0);
            check_pattern(q, 4096);
            assert_eq!(ANON_ALLOCS.load(Ordering::Relaxed), base_allocs + 2);
            assert_eq!(ANON_LIVE.load(Ordering::Relaxed), base_live + 4 * MIB);
            anon_dealloc(q);
            assert_eq!(ANON_LIVE.load(Ordering::Relaxed), base_live);
        }
    }

    #[test]
    fn pure_ram_pool_info_checks_ram_and_no_scratch_dir() {
        let (m, dir) = manager("pure-ram", 4 * MIB, 0);
        let info = m.pool_info();
        assert_eq!(info.pool_capacity_bytes, Some(4 * MIB));
        assert_eq!(info.dir_free_bytes, None);
        assert_eq!(info.init_error, None);
        assert!(!dir.exists(), "scratch=0 must not create a scratch dir");
        let _ = fs::remove_dir_all(&dir);
        let (bad, _) = manager("zero-ram", 0, 0);
        assert!(bad.pool_info().init_error.is_some());
        assert_eq!(bad.pool_info().pool_capacity_bytes, None);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn tmpfs_scratch_dir_is_refused_clearly() {
        let shm = PathBuf::from("/dev/shm");
        if !shm.is_dir() {
            return;
        }
        let dir = shm.join(format!("zks-hostmem-tmpfs-{}", std::process::id()));
        let m = Manager::new(MemoryConfig {
            ram_bytes: MIB,
            scratch_bytes: MIB,
            scratch_dir: dir.clone(),
        });
        let info = m.pool_info();
        let err = info.init_error.expect("tmpfs must be refused");
        assert!(err.contains("tmpfs"), "{err}");
        assert_eq!(info.pool_capacity_bytes, None);
        let _ = fs::remove_dir_all(&dir);
    }
}
