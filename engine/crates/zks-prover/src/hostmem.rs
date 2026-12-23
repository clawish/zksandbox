//! Host-side memory manager for the `zks` CLI prover (F-25, 0.2.0).
//!
//! When enabled, allocations at or above a host-configured threshold are served
//! from a file-backed `mmap(MAP_SHARED)` mapping in a host-configured scratch
//! directory (RAM+disk pool), while smaller allocations stay on the system heap.
//! Clients still allocate/free ordinary Rust `Vec` memory and never observe
//! placement; proof bytes are unchanged.
//!
//! The manager is **off by default** (`ZKS_HOST_MEMORY_MANAGER` unset/0), in
//! which case [`super::memtrace::CountingAlloc`] forwards to `System` exactly as
//! before. Configuration environment names:
//!
//! | env | meaning |
//! |---|---|
//! | `ZKS_HOST_MEMORY_MANAGER=1` | enable the manager |
//! | `ZKS_HOST_MEMORY_DIR=<path>` | scratch directory (default `<temp>/zksandbox-host-memory`) |
//! | `ZKS_HOST_MEMORY_THRESHOLD_BYTES=<n>` | file-backed threshold (default 1 MiB) |
//! | `ZKS_HOST_MEMORY_CAP_BYTES=<n>` | optional pool cap (live managed bytes / admission capacity) |
//! | `ZKS_HOST_MEMORY_STATS=1` | print one `[host-memory]` accounting line at CLI exit |
//!
//! Scratch files are unlinked immediately after `mmap` (so freeing/exit releases
//! the space), and no file path is retained in client-visible state. As
//! documented in `spec/TERMS.md`, this is a host memory manager backed by prover
//! scratch storage, not OS swap or a guest/protocol field.

use std::alloc::{GlobalAlloc, Layout, System};
use std::ffi::CString;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

/// Environment variable enabling the manager (`1|true|yes|on`; default off).
pub const ENV_ENABLE: &str = "ZKS_HOST_MEMORY_MANAGER";
/// Environment variable selecting the file-backed scratch directory.
pub const ENV_DIR: &str = "ZKS_HOST_MEMORY_DIR";
/// Environment variable setting the file-backed allocation threshold in bytes.
pub const ENV_THRESHOLD: &str = "ZKS_HOST_MEMORY_THRESHOLD_BYTES";
/// Optional pool cap in bytes (admission capacity and live managed-byte limit).
pub const ENV_CAP: &str = "ZKS_HOST_MEMORY_CAP_BYTES";
/// Environment variable enabling the exit accounting line.
pub const ENV_STATS: &str = "ZKS_HOST_MEMORY_STATS";
/// Default file-backed allocation threshold (1 MiB, matching the P-03 probe).
pub const DEFAULT_THRESHOLD_BYTES: usize = 1 << 20;
/// Default scratch directory name under the OS temp directory.
pub const DEFAULT_DIR_NAME: &str = "zksandbox-host-memory";

const HEADER_RESERVE: usize = 64;
const BIG_MAGIC: u64 = 0x5A4B_484F_53544D_21; // "ZKHOSTM!"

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

/// Manager configuration snapshot.
#[derive(Clone, Debug)]
pub struct ManagerConfig {
    pub enabled: bool,
    pub dir: PathBuf,
    pub threshold_bytes: usize,
    pub cap_bytes: Option<u64>,
    pub init_error: Option<String>,
}

/// Manager accounting snapshot (only file-backed allocations are counted here;
/// total heap live/peak remains in [`super::memtrace`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ManagerStats {
    /// Number of file-backed mappings created.
    pub file_allocs: u64,
    /// Cumulative requested bytes of file-backed mappings created.
    pub file_bytes: u64,
    /// Currently live requested bytes of file-backed mappings.
    pub live_bytes: u64,
    /// Peak live requested bytes of file-backed mappings.
    pub peak_live_bytes: u64,
    /// Big-allocation failures (I/O, pool cap, or scratch dir error).
    pub failures: u64,
    /// Failures specifically due to `ZKS_HOST_MEMORY_CAP_BYTES`.
    pub cap_refusals: u64,
    /// Big allocations that stayed on the system heap (alignment/size edge).
    pub system_fallbacks: u64,
}

/// Manager/pool view used by `zks doctor` and admission.
#[derive(Clone, Debug)]
pub struct PoolInfo {
    pub enabled: bool,
    pub dir: PathBuf,
    pub threshold_bytes: usize,
    pub cap_bytes: Option<u64>,
    pub dir_free_bytes: Option<u64>,
    pub ram_budget_bytes: u64,
    /// Effective pool capacity: `min(disk_free + ram_budget, cap)` (or
    /// `disk_free + ram_budget` without a cap); `None` if the manager cannot
    /// determine capacity (e.g. scratch dir error).
    pub pool_capacity_bytes: Option<u64>,
    pub init_error: Option<String>,
    pub stats: ManagerStats,
}

struct Manager {
    enabled: bool,
    dir: PathBuf,
    dir_bytes: Vec<u8>,
    threshold: usize,
    cap: Option<u64>,
    init_error: Option<String>,
    file_allocs: AtomicU64,
    file_bytes: AtomicU64,
    live: AtomicU64,
    peak: AtomicU64,
    failures: AtomicU64,
    cap_refusals: AtomicU64,
    system_fallbacks: AtomicU64,
}

impl Manager {
    fn disabled() -> Self {
        Manager::with_config(false, PathBuf::new(), DEFAULT_THRESHOLD_BYTES, None, None)
    }

    fn with_config(
        enabled: bool,
        dir: PathBuf,
        threshold: usize,
        cap: Option<u64>,
        init_error: Option<String>,
    ) -> Self {
        let dir_bytes = dir.to_string_lossy().as_bytes().to_vec();
        Manager {
            enabled,
            dir,
            dir_bytes,
            threshold: threshold.max(1),
            cap,
            init_error,
            file_allocs: AtomicU64::new(0),
            file_bytes: AtomicU64::new(0),
            live: AtomicU64::new(0),
            peak: AtomicU64::new(0),
            failures: AtomicU64::new(0),
            cap_refusals: AtomicU64::new(0),
            system_fallbacks: AtomicU64::new(0),
        }
    }

    fn from_env() -> Self {
        if !env_flag(ENV_ENABLE) {
            return Manager::disabled();
        }
        let dir = std::env::var_os(ENV_DIR)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| std::env::temp_dir().join(DEFAULT_DIR_NAME));
        let threshold = match std::env::var(ENV_THRESHOLD) {
            Ok(v) => match v.trim().parse::<usize>() {
                Ok(n) if n > 0 => n,
                _ => {
                    return Manager::with_config(
                        true,
                        dir.clone(),
                        DEFAULT_THRESHOLD_BYTES,
                        None,
                        Some(format!("invalid {ENV_THRESHOLD}={v:?}")),
                    );
                }
            },
            Err(_) => DEFAULT_THRESHOLD_BYTES,
        };
        let cap = match std::env::var(ENV_CAP) {
            Ok(v) if !v.trim().is_empty() => match v.trim().parse::<u64>() {
                Ok(n) => Some(n),
                Err(_) => {
                    return Manager::with_config(
                        true,
                        dir.clone(),
                        threshold,
                        None,
                        Some(format!("invalid {ENV_CAP}={v:?}")),
                    );
                }
            },
            _ => None,
        };
        let init_error = if dir_bytes_safe(&dir) {
            match fs::DirBuilder::new().recursive(true).create(&dir) {
                Ok(()) => None,
                Err(e) => Some(format!("cannot create {}: {e}", dir.display())),
            }
        } else {
            Some(format!(
                "scratch directory path too long: {}",
                dir.display()
            ))
        };
        Manager::with_config(true, dir, threshold, cap, init_error)
    }

    fn stats(&self) -> ManagerStats {
        ManagerStats {
            file_allocs: self.file_allocs.load(Ordering::Relaxed),
            file_bytes: self.file_bytes.load(Ordering::Relaxed),
            live_bytes: self.live.load(Ordering::Relaxed),
            peak_live_bytes: self.peak.load(Ordering::Relaxed),
            failures: self.failures.load(Ordering::Relaxed),
            cap_refusals: self.cap_refusals.load(Ordering::Relaxed),
            system_fallbacks: self.system_fallbacks.load(Ordering::Relaxed),
        }
    }

    fn config(&self) -> ManagerConfig {
        ManagerConfig {
            enabled: self.enabled,
            dir: self.dir.clone(),
            threshold_bytes: self.threshold,
            cap_bytes: self.cap,
            init_error: self.init_error.clone(),
        }
    }

    fn dir_free_bytes(&self) -> Option<u64> {
        if self.init_error.is_some() || self.dir_bytes.is_empty() {
            return None;
        }
        let c = CString::new(self.dir_bytes.clone()).ok()?;
        #[cfg(unix)]
        {
            // SAFETY: `c` is a valid NUL-terminated path and `stat` is zeroed.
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

    fn pool_info(&self, ram_budget_bytes: u64) -> PoolInfo {
        let dir_free_bytes = self.dir_free_bytes();
        let pool_capacity_bytes = if !self.enabled || self.init_error.is_some() {
            None
        } else {
            match dir_free_bytes {
                Some(free) => {
                    let sum = free.saturating_add(ram_budget_bytes);
                    Some(self.cap.map_or(sum, |c| c.min(sum)))
                }
                None => self.cap,
            }
        };
        PoolInfo {
            enabled: self.enabled,
            dir: self.dir.clone(),
            threshold_bytes: self.threshold,
            cap_bytes: self.cap,
            dir_free_bytes,
            ram_budget_bytes,
            pool_capacity_bytes,
            init_error: self.init_error.clone(),
            stats: self.stats(),
        }
    }

    fn try_reserve(&self, size: u64) -> bool {
        if let Some(cap) = self.cap {
            let mut cur = self.live.load(Ordering::Relaxed);
            loop {
                let Some(next) = cur.checked_add(size) else {
                    self.note_failure(true);
                    return false;
                };
                if next > cap {
                    self.note_failure(true);
                    return false;
                }
                match self.live.compare_exchange_weak(
                    cur,
                    next,
                    Ordering::AcqRel,
                    Ordering::Relaxed,
                ) {
                    Ok(_) => return true,
                    Err(actual) => cur = actual,
                }
            }
        }
        self.live.fetch_add(size, Ordering::Relaxed);
        true
    }

    fn release(&self, size: u64) {
        self.live.fetch_sub(size, Ordering::Relaxed);
    }

    fn note_failure(&self, cap: bool) {
        self.failures.fetch_add(1, Ordering::Relaxed);
        if cap {
            self.cap_refusals.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn note_peak(&self) {
        let live = self.live.load(Ordering::Relaxed);
        let mut peak = self.peak.load(Ordering::Relaxed);
        while live > peak {
            match self
                .peak
                .compare_exchange_weak(peak, live, Ordering::Relaxed, Ordering::Relaxed)
            {
                Ok(_) => break,
                Err(actual) => peak = actual,
            }
        }
    }

    unsafe fn alloc(&self, layout: Layout, zeroed: bool) -> *mut u8 {
        if !self.enabled || layout.size() < self.threshold {
            // SAFETY: forwarded unchanged to the system allocator.
            return unsafe {
                if zeroed {
                    System.alloc_zeroed(layout)
                } else {
                    System.alloc(layout)
                }
            };
        }
        if self.init_error.is_some() {
            self.note_failure(false);
            return std::ptr::null_mut();
        }
        // SAFETY: `layout` is a valid Rust layout and the returned pointer is
        // either null or a fresh mapping owned by this manager.
        unsafe { self.alloc_big(layout) }
    }

    unsafe fn alloc_big(&self, layout: Layout) -> *mut u8 {
        let size = layout.size() as u64;
        if !self.try_reserve(size) {
            return std::ptr::null_mut();
        }
        match self.create_mapping(layout) {
            Some(ptr) => {
                self.file_allocs.fetch_add(1, Ordering::Relaxed);
                self.file_bytes.fetch_add(size, Ordering::Relaxed);
                self.note_peak();
                ptr
            }
            None => {
                self.release(size);
                self.note_failure(false);
                std::ptr::null_mut()
            }
        }
    }

    fn create_mapping(&self, layout: Layout) -> Option<*mut u8> {
        let size = layout.size();
        let align = layout.align().max(1);
        let page = page_size();
        // Conservative upper bound for the aligned offset inside the mapping.
        let span = HEADER_RESERVE
            .checked_add(align.checked_sub(1)?)?
            .checked_add(size)?;
        let map_len = span.checked_add(page - 1)? & !(page - 1);
        if map_len == 0 {
            return None;
        }
        let mut path = [0u8; 512];
        self.build_path(&mut path)?;
        // SAFETY: `path` is NUL-terminated; flags/mode are valid POSIX values.
        let fd = unsafe {
            libc::open(
                path.as_ptr() as *const libc::c_char,
                libc::O_RDWR | libc::O_CREAT | libc::O_TRUNC | libc::O_CLOEXEC,
                0o600,
            )
        };
        if fd < 0 {
            return None;
        }
        // SAFETY: `fd` is an open file descriptor; ftruncate length fits off_t.
        if unsafe { libc::ftruncate(fd, map_len as libc::off_t) } != 0 {
            // SAFETY: `fd` is open.
            unsafe {
                libc::close(fd);
                libc::unlink(path.as_ptr() as *const libc::c_char);
            }
            return None;
        }
        // SAFETY: anonymous-looking file-backed shared mapping; fd is valid.
        let mapped = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                map_len,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                fd,
                0,
            )
        };
        // SAFETY: close is valid regardless of mmap result.
        unsafe {
            libc::close(fd);
            // Unlink immediately: the mapping owns the storage; free/exit releases it.
            libc::unlink(path.as_ptr() as *const libc::c_char);
        }
        if mapped == libc::MAP_FAILED {
            return None;
        }
        let base = mapped as *mut u8;
        let base_addr = base as usize;
        let p_addr = base_addr.checked_add(HEADER_RESERVE)?;
        let p_addr = p_addr.checked_add(align - 1)? & !(align - 1);
        let header_addr = p_addr.checked_sub(HEADER_RESERVE)?;
        if header_addr < base_addr || p_addr.checked_add(size)? > base_addr.checked_add(map_len)? {
            // SAFETY: mapping is owned and no client pointer escaped.
            unsafe {
                libc::munmap(mapped, map_len);
            }
            return None;
        }
        let header = header_addr as *mut BigHeader;
        // SAFETY: header lies inside the writable mapping and is aligned.
        unsafe {
            std::ptr::write(
                header,
                BigHeader {
                    magic: BIG_MAGIC,
                    size: size as u64,
                    map_len: map_len as u64,
                    base,
                    _pad: [0; 24],
                },
            );
        }
        Some(p_addr as *mut u8)
    }

    fn build_path(&self, out: &mut [u8; 512]) -> Option<usize> {
        let prefix = &self.dir_bytes;
        let need = prefix.len() + 1 + 16 + 20 + 1 + 20 + 4 + 1;
        if need > out.len() {
            return None;
        }
        let mut n = 0usize;
        out[..prefix.len()].copy_from_slice(prefix);
        n += prefix.len();
        out[n] = b'/';
        n += 1;
        fn append(out: &mut [u8; 512], n: &mut usize, s: &[u8]) {
            out[*n..*n + s.len()].copy_from_slice(s);
            *n += s.len();
        }
        append(out, &mut n, b"zks-hostmem-");
        push_dec(out, &mut n, std::process::id() as u64);
        append(out, &mut n, b"-");
        static NEXT: AtomicU64 = AtomicU64::new(1);
        push_dec(out, &mut n, NEXT.fetch_add(1, Ordering::Relaxed));
        append(out, &mut n, b".bin\0");
        Some(n)
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        if !self.enabled || layout.size() < self.threshold {
            // SAFETY: forwarded unchanged to the system allocator.
            unsafe { System.dealloc(ptr, layout) };
            return;
        }
        // SAFETY: large allocation path returned ptr with our header before it.
        unsafe {
            let header = ptr.sub(HEADER_RESERVE) as *mut BigHeader;
            let h = std::ptr::read(header);
            if h.magic != BIG_MAGIC {
                System.dealloc(ptr, layout);
                return;
            }
            let _ = libc::munmap(h.base as *mut libc::c_void, h.map_len as usize);
            self.release(h.size);
        }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        if !self.enabled || layout.size() < self.threshold {
            // Old allocation is a system heap allocation.
            if !self.enabled || new_size < self.threshold {
                // SAFETY: forwarded unchanged to the system allocator.
                return unsafe { System.realloc(ptr, layout, new_size) };
            }
            let new_layout = match Layout::from_size_align(new_size, layout.align()) {
                Ok(l) => l,
                Err(_) => return std::ptr::null_mut(),
            };
            // SAFETY: new layout is valid; manager allocation path.
            let np = unsafe { self.alloc(new_layout, false) };
            if np.is_null() {
                return np;
            }
            // SAFETY: both ranges are valid; copy the overlapping prefix.
            unsafe {
                std::ptr::copy_nonoverlapping(ptr, np, layout.size().min(new_size));
                System.dealloc(ptr, layout);
            }
            return np;
        }
        // Old allocation is file-backed (big).
        // SAFETY: header lies before ptr for this big allocation.
        let header = unsafe { ptr.sub(HEADER_RESERVE) as *mut BigHeader };
        let h = unsafe { std::ptr::read(header) };
        if h.magic != BIG_MAGIC {
            // SAFETY: unexpected mismatch; preserve safety by delegating.
            return unsafe { System.realloc(ptr, layout, new_size) };
        }
        if new_size >= self.threshold {
            let offset = unsafe { ptr.offset_from(h.base) } as u64;
            let map_len = h.map_len;
            if offset
                .checked_add(new_size as u64)
                .is_some_and(|end| end <= map_len)
            {
                let old = h.size;
                let new_sz = new_size as u64;
                if new_sz > old {
                    let delta = new_sz - old;
                    if !self.try_reserve(delta) {
                        return std::ptr::null_mut();
                    }
                } else if old > new_sz {
                    self.release(old - new_sz);
                }
                let mut nh = h;
                nh.size = new_sz;
                // SAFETY: header is inside the still-live mapping.
                unsafe { std::ptr::write(header, nh) };
                self.note_peak();
                return ptr;
            }
        }
        let new_layout = match Layout::from_size_align(new_size, layout.align()) {
            Ok(l) => l,
            Err(_) => return std::ptr::null_mut(),
        };
        let new_big = new_size >= self.threshold;
        // SAFETY: validate/allocate new storage while old is intact.
        let np = unsafe {
            if new_big {
                self.alloc(new_layout, false)
            } else {
                System.alloc(new_layout)
            }
        };
        if np.is_null() {
            return np;
        }
        // SAFETY: both storage regions are valid; copy min length, then free old.
        unsafe {
            std::ptr::copy_nonoverlapping(ptr, np, (h.size as usize).min(new_size));
            let old_layout = Layout::from_size_align_unchecked(h.size as usize, layout.align());
            self.dealloc(ptr, old_layout);
        }
        np
    }
}

fn push_dec(buf: &mut [u8; 512], n: &mut usize, mut v: u64) {
    let mut digs = [0u8; 24];
    let mut m = 0;
    loop {
        digs[m] = b'0' + (v % 10) as u8;
        v /= 10;
        m += 1;
        if v == 0 {
            break;
        }
    }
    while m > 0 {
        m -= 1;
        buf[*n] = digs[m];
        *n += 1;
    }
}

fn env_flag(name: &str) -> bool {
    std::env::var(name)
        .map(|v| matches!(v.to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on"))
        .unwrap_or(false)
}

fn dir_bytes_safe(path: &Path) -> bool {
    path.to_string_lossy().len() + 80 < 512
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

impl Manager {
    /// Initialize the process-wide manager from the environment (idempotent).
    pub fn init_global() {
        let _ = GLOBAL.set(Manager::from_env());
    }
}

/// Initialize the process-wide manager from the environment (idempotent;
/// call before the first prover allocation).
pub fn init_from_env() {
    Manager::init_global();
}

fn global() -> Option<&'static Manager> {
    GLOBAL.get()
}

/// Whether the process-wide host memory manager is enabled.
pub fn is_enabled() -> bool {
    global().is_some_and(|m| m.enabled)
}

/// Whether `ZKS_HOST_MEMORY_STATS=1` requests the exit accounting line.
pub fn stats_requested() -> bool {
    env_flag(ENV_STATS)
}

/// Configuration snapshot of the process-wide manager.
pub fn config() -> Option<ManagerConfig> {
    global().map(Manager::config)
}

/// Accounting snapshot of the process-wide manager.
pub fn stats() -> ManagerStats {
    global().map(Manager::stats).unwrap_or_default()
}

/// Pool view for `ram_budget_bytes` (free scratch space + RAM budget,
/// bounded by the optional cap).
pub fn pool_info(ram_budget_bytes: u64) -> PoolInfo {
    match global() {
        Some(m) => m.pool_info(ram_budget_bytes),
        None => Manager::disabled().pool_info(ram_budget_bytes),
    }
}

/// One-line accounting report for CLI diagnostics/tests.
pub fn format_stats_line() -> String {
    let info = pool_info(0);
    let s = info.stats;
    format!(
        "[host-memory] enabled={} dir={} threshold_bytes={} cap={} free_bytes={} file_allocs={} file_bytes={} live_bytes={} peak_live_bytes={} failures={} cap_refusals={} system_fallbacks={}",
        info.enabled,
        info.dir.display(),
        info.threshold_bytes,
        info.cap_bytes
            .map_or_else(|| "none".to_string(), |v| v.to_string()),
        info.dir_free_bytes
            .map_or_else(|| "unknown".to_string(), |v| v.to_string()),
        s.file_allocs,
        s.file_bytes,
        s.live_bytes,
        s.peak_live_bytes,
        s.failures,
        s.cap_refusals,
        s.system_fallbacks,
    )
}

/// Clean out-of-model exit when a global manager-backed allocation fails
/// (pool cap or scratch I/O) after admission. Writes a fixed message with
/// `write(2)` (no allocation) and exits 1; the CLI has not written any
/// proof/instance/receipt yet at that point. Unit tests on `Manager` itself
/// still see `null`/`None` and never take this path.
pub(crate) fn fatal_allocation_failure() -> ! {
    const MSG: &[u8] = b"out-of-model host failure: host memory manager could not satisfy an allocation (pool cap or scratch I/O); no proof and no receipt produced\n";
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

/// Internal allocator hooks used by [`super::memtrace::CountingAlloc`].
pub(crate) unsafe fn alloc_global(layout: Layout, zeroed: bool) -> *mut u8 {
    match global() {
        Some(m) => unsafe { m.alloc(layout, zeroed) },
        None => unsafe {
            if zeroed {
                System.alloc_zeroed(layout)
            } else {
                System.alloc(layout)
            }
        },
    }
}

pub(crate) unsafe fn dealloc_global(ptr: *mut u8, layout: Layout) {
    match global() {
        Some(m) => unsafe { m.dealloc(ptr, layout) },
        None => unsafe { System.dealloc(ptr, layout) },
    }
}

pub(crate) unsafe fn realloc_global(ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
    match global() {
        Some(m) => unsafe { m.realloc(ptr, layout, new_size) },
        None => unsafe { System.realloc(ptr, layout, new_size) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU64;

    static NEXT_TEST: AtomicU64 = AtomicU64::new(0);

    fn temp_dir(tag: &str) -> PathBuf {
        let n = NEXT_TEST.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("zks-hostmem-test-{}-{tag}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    fn manager(tag: &str, enabled: bool, threshold: usize, cap: Option<u64>) -> (Manager, PathBuf) {
        let dir = temp_dir(tag);
        let init_error = if enabled {
            fs::create_dir_all(&dir).unwrap();
            None
        } else {
            None
        };
        (
            Manager::with_config(enabled, dir.clone(), threshold, cap, init_error),
            dir,
        )
    }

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

    #[test]
    fn default_off_forwards_to_system_and_leaves_stats_empty() {
        let (m, dir) = manager("off", false, DEFAULT_THRESHOLD_BYTES, None);
        unsafe {
            let layout = Layout::from_size_align(2 << 20, 64).unwrap();
            let p = m.alloc(layout, false);
            assert!(!p.is_null());
            assert_eq!((p as usize) % 64, 0);
            write_pattern(p, layout.size());
            check_pattern(p, layout.size());
            let q = m.realloc(p, layout, 3 << 20);
            assert!(!q.is_null());
            check_pattern(q, layout.size());
            let l2 = Layout::from_size_align(3 << 20, 64).unwrap();
            m.dealloc(q, l2);
        }
        let s = m.stats();
        assert_eq!(s, ManagerStats::default());
        assert!(!dir.exists());
    }

    #[test]
    fn big_alloc_free_realloc_alignment_and_unlink() {
        let (m, dir) = manager("roundtrip", true, 4096, None);
        unsafe {
            let layout = Layout::from_size_align(1 << 20, 64).unwrap();
            let p = m.alloc(layout, false);
            assert!(!p.is_null());
            assert_eq!((p as usize) % 64, 0);
            // File is unlinked at mmap: scratch dir stays empty while mapping is live.
            assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
            write_pattern(p, layout.size());

            // Grow beyond the old mapping; content preserved and old file released.
            let q = m.realloc(p, layout, 2 << 20);
            assert!(!q.is_null());
            check_pattern(q, layout.size());
            let l2 = Layout::from_size_align(2 << 20, 64).unwrap();
            assert_eq!(m.stats().live_bytes, 2 << 20);
            // Realloc allocates the new mapping before releasing the old one.
            assert_eq!(m.stats().peak_live_bytes, (3 << 20) as u64);
            assert_eq!(m.stats().file_allocs, 2);

            // Shrink in place above threshold.
            let r = m.realloc(q, l2, 8192);
            assert!(!r.is_null());
            check_pattern(r, 8192);
            assert_eq!(m.stats().live_bytes, 8192);
            let l3 = Layout::from_size_align(8192, 64).unwrap();

            // Big -> small crosses back to the system heap.
            let s = m.realloc(r, l3, 512);
            assert!(!s.is_null());
            check_pattern(s, 512);
            assert_eq!(m.stats().live_bytes, 0);
            let l4 = Layout::from_size_align(512, 64).unwrap();
            // Small -> big transitions from the system heap to a file mapping.
            let sb = Layout::from_size_align(512, 64).unwrap();
            let small = m.alloc(sb, false);
            assert!(!small.is_null());
            write_pattern(small, 512);
            let big_from_small = m.realloc(small, sb, 8192);
            assert!(!big_from_small.is_null());
            check_pattern(big_from_small, 512);
            let lb = Layout::from_size_align(8192, 64).unwrap();
            assert_eq!(m.stats().live_bytes, 8192);
            m.dealloc(big_from_small, lb);
            assert_eq!(m.stats().live_bytes, 0);
            m.dealloc(s, l4);
            assert_eq!(m.stats().live_bytes, 0);

            // Large aligned layout stays file-backed and actually aligned.
            let aligned = Layout::from_size_align(1 << 20, 8192).unwrap();
            let a = m.alloc(aligned, true);
            assert!(!a.is_null());
            assert_eq!((a as usize) % 8192, 0);
            // Fresh file mapping is zero-filled.
            assert_eq!(*a, 0);
            assert_eq!(*a.add(aligned.size() - 1), 0);
            write_pattern(a, aligned.size());
            check_pattern(a, aligned.size());
            m.dealloc(a, aligned);
            assert_eq!(m.stats().live_bytes, 0);
            assert!(m.stats().file_allocs >= 3);
            assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn cap_refuses_cleanly_and_recovers_after_free() {
        let cap = 12_000u64;
        let (m, dir) = manager("cap", true, 4096, Some(cap));
        unsafe {
            let l1 = Layout::from_size_align(8_000, 8).unwrap();
            let p = m.alloc(l1, false);
            assert!(!p.is_null());
            write_pattern(p, 8_000);
            assert_eq!(m.stats().live_bytes, 8_000);

            let l2 = Layout::from_size_align(8_000, 8).unwrap();
            let q = m.alloc(l2, false);
            assert!(q.is_null(), "pool cap must refuse an over-cap allocation");
            assert!(m.stats().cap_refusals >= 1);
            assert_eq!(m.stats().live_bytes, 8_000);

            m.dealloc(p, l1);
            assert_eq!(m.stats().live_bytes, 0);
            let r = m.alloc(l2, false);
            assert!(!r.is_null(), "freed capacity is reusable");
            m.dealloc(r, l2);
            assert_eq!(m.stats().live_bytes, 0);
        }
        let info = m.pool_info(1 << 20);
        assert_eq!(info.pool_capacity_bytes, Some(cap));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn small_allocations_stay_on_system_heap() {
        let (m, dir) = manager("small", true, 4096, Some(1));
        unsafe {
            let small = Layout::from_size_align(64, 8).unwrap();
            let p = m.alloc(small, false);
            assert!(!p.is_null());
            write_pattern(p, 64);
            let q = m.realloc(p, small, 128);
            assert!(!q.is_null());
            check_pattern(q, 64);
            let l2 = Layout::from_size_align(128, 8).unwrap();
            m.dealloc(q, l2);
        }
        assert_eq!(m.stats().file_allocs, 0);
        assert_eq!(m.stats().live_bytes, 0);
        let _ = fs::remove_dir_all(&dir);
    }
}
