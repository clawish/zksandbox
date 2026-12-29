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
//! `mremap(MREMAP_MAYMOVE)` on resize (never `MAP_SHARED` scratch spill and
//! without double-reserving the `ram` budget alongside the explicit paged
//! store cache). Smaller allocations stay on the normal system heap and are
//! counted by `memtrace::CountingAlloc` and covered by the fixed floor in the
//! budget model. The explicit paging tables (witness, twist, Shout, PCS,
//! Merkle) are the bounded working set; `scratch` remains an admission and
//! explicit-paging budget, not an allocator spill target.
//!
//! Legacy F-48 pool placement (including `MAP_SHARED` spill above `ram`) is
//! retained only for explicit legacy opt-in via `ZKS_HOSTMEM_LEGACY_POOL=1` in
//! the process environment and for `Manager` unit tests. The F-48 admission
//! footprint check, tmpfs scratch refusal, and `Manager` accounting API are
//! unchanged.

use std::alloc::{GlobalAlloc, Layout, System};
use std::ffi::CString;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

/// Internal file-backed / managed allocation threshold (1 MiB). Not part of
/// the F-48 host config interface (which has only `ram`, `scratch`,
/// `scratch_dir`).
pub const THRESHOLD_BYTES: usize = 1 << 20;

const HEADER_RESERVE: usize = 64;
/// Header magic for an anonymous RAM-pool mapping.
const RAM_MAGIC: u64 = 0x5A4B_5241_4D21_3032; // "ZK RAM!02"
/// Header magic for a file-backed scratch mapping.
const FILE_MAGIC: u64 = 0x5A4B_484F_53544D_21; // "ZKHOSTM!"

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

/// Manager accounting snapshot. Only managed allocations (>= 1 MiB) are
/// counted here; total heap live/peak remains in [`super::memtrace`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ManagerStats {
    /// Number of anonymous RAM-pool mappings created.
    pub ram_allocs: u64,
    /// Cumulative requested bytes of RAM-pool mappings created.
    pub ram_bytes: u64,
    /// Currently live requested bytes of RAM-pool mappings.
    pub ram_live_bytes: u64,
    /// Peak live requested bytes of RAM-pool mappings.
    pub ram_peak_live_bytes: u64,
    /// Number of file-backed scratch mappings created.
    pub file_allocs: u64,
    /// Cumulative requested bytes of file-backed scratch mappings created.
    pub file_bytes: u64,
    /// Currently live requested bytes of file-backed scratch mappings.
    pub scratch_live_bytes: u64,
    /// Peak live requested bytes of file-backed scratch mappings.
    pub scratch_peak_live_bytes: u64,
    /// Currently live managed bytes (RAM + scratch).
    pub live_bytes: u64,
    /// Peak live managed bytes (RAM + scratch).
    pub peak_live_bytes: u64,
    /// Managed-allocation failures (pool budget, scratch I/O, invalid dir).
    pub failures: u64,
    /// Failures due to `ram + scratch` pool capacity exhaustion.
    pub cap_refusals: u64,
    /// Big allocations that stayed on the system heap (alignment/size edge).
    pub system_fallbacks: u64,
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
    pub stats: ManagerStats,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Ram,
    Scratch,
}

struct Manager {
    dir: PathBuf,
    dir_bytes: Vec<u8>,
    ram_budget: u64,
    scratch_budget: u64,
    init_error: Option<String>,
    ram_live: AtomicU64,
    ram_peak: AtomicU64,
    ram_allocs: AtomicU64,
    ram_total: AtomicU64,
    scratch_live: AtomicU64,
    scratch_peak: AtomicU64,
    scratch_allocs: AtomicU64,
    scratch_total: AtomicU64,
    live: AtomicU64,
    peak: AtomicU64,
    failures: AtomicU64,
    cap_refusals: AtomicU64,
    system_fallbacks: AtomicU64,
}

impl Manager {
    fn new(config: MemoryConfig) -> Self {
        let dir = config.scratch_dir;
        let dir_bytes = dir.to_string_lossy().as_bytes().to_vec();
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
            dir_bytes,
            ram_budget: config.ram_bytes,
            scratch_budget: config.scratch_bytes,
            init_error,
            ram_live: AtomicU64::new(0),
            ram_peak: AtomicU64::new(0),
            ram_allocs: AtomicU64::new(0),
            ram_total: AtomicU64::new(0),
            scratch_live: AtomicU64::new(0),
            scratch_peak: AtomicU64::new(0),
            scratch_allocs: AtomicU64::new(0),
            scratch_total: AtomicU64::new(0),
            live: AtomicU64::new(0),
            peak: AtomicU64::new(0),
            failures: AtomicU64::new(0),
            cap_refusals: AtomicU64::new(0),
            system_fallbacks: AtomicU64::new(0),
        }
    }

    fn stats(&self) -> ManagerStats {
        ManagerStats {
            ram_allocs: self.ram_allocs.load(Ordering::Relaxed),
            ram_bytes: self.ram_total.load(Ordering::Relaxed),
            ram_live_bytes: self.ram_live.load(Ordering::Relaxed),
            ram_peak_live_bytes: self.ram_peak.load(Ordering::Relaxed),
            file_allocs: self.scratch_allocs.load(Ordering::Relaxed),
            file_bytes: self.scratch_total.load(Ordering::Relaxed),
            scratch_live_bytes: self.scratch_live.load(Ordering::Relaxed),
            scratch_peak_live_bytes: self.scratch_peak.load(Ordering::Relaxed),
            live_bytes: self.live.load(Ordering::Relaxed),
            peak_live_bytes: self.peak.load(Ordering::Relaxed),
            failures: self.failures.load(Ordering::Relaxed),
            cap_refusals: self.cap_refusals.load(Ordering::Relaxed),
            system_fallbacks: self.system_fallbacks.load(Ordering::Relaxed),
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
            stats: self.stats(),
        }
    }

    fn try_reserve_category(live: &AtomicU64, budget: u64, size: u64) -> bool {
        let mut cur = live.load(Ordering::Relaxed);
        loop {
            let Some(next) = cur.checked_add(size) else {
                return false;
            };
            if next > budget {
                return false;
            }
            match live.compare_exchange_weak(cur, next, Ordering::AcqRel, Ordering::Relaxed) {
                Ok(_) => return true,
                Err(actual) => cur = actual,
            }
        }
    }

    fn reserve_ram(&self, size: u64) -> bool {
        Self::try_reserve_category(&self.ram_live, self.ram_budget, size)
    }

    fn reserve_scratch(&self, size: u64) -> bool {
        if self.scratch_budget == 0 {
            return false;
        }
        Self::try_reserve_category(&self.scratch_live, self.scratch_budget, size)
    }

    fn release(&self, kind: Kind, size: u64) {
        match kind {
            Kind::Ram => {
                self.ram_live.fetch_sub(size, Ordering::Relaxed);
            }
            Kind::Scratch => {
                self.scratch_live.fetch_sub(size, Ordering::Relaxed);
            }
        }
        self.live.fetch_sub(size, Ordering::Relaxed);
    }

    fn note_peak(&self, kind: Kind) {
        let total = self.live.load(Ordering::Relaxed);
        let mut peak = self.peak.load(Ordering::Relaxed);
        while total > peak {
            match self
                .peak
                .compare_exchange_weak(peak, total, Ordering::Relaxed, Ordering::Relaxed)
            {
                Ok(_) => break,
                Err(actual) => peak = actual,
            }
        }
        let (live, peak_atomic) = match kind {
            Kind::Ram => (&self.ram_live, &self.ram_peak),
            Kind::Scratch => (&self.scratch_live, &self.scratch_peak),
        };
        let live = live.load(Ordering::Relaxed);
        let mut peak = peak_atomic.load(Ordering::Relaxed);
        while live > peak {
            match peak_atomic.compare_exchange_weak(
                peak,
                live,
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(_) => break,
                Err(actual) => peak = actual,
            }
        }
    }

    fn note_failure(&self, cap: bool) {
        self.failures.fetch_add(1, Ordering::Relaxed);
        if cap {
            self.cap_refusals.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn choose_kind(&self, size: u64) -> Option<Kind> {
        // Prefer the RAM budget while it fits; spill to file-backed scratch
        // when RAM is exhausted or disabled? (scratch=0 means pure RAM, so a
        // too-large allocation is simply refused).
        if self.reserve_ram(size) {
            self.live.fetch_add(size, Ordering::Relaxed);
            return Some(Kind::Ram);
        }
        if self.scratch_budget == 0 {
            return None;
        }
        let free_ok = self
            .dir_free_bytes()
            .is_some_and(|free| free >= size);
        if !free_ok {
            return None;
        }
        if self.reserve_scratch(size) {
            self.live.fetch_add(size, Ordering::Relaxed);
            return Some(Kind::Scratch);
        }
        None
    }

    unsafe fn alloc(&self, layout: Layout, zeroed: bool) -> *mut u8 {
        if layout.size() < THRESHOLD_BYTES {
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
        let Some(kind) = self.choose_kind(layout.size() as u64) else {
            self.note_failure(true);
            return std::ptr::null_mut();
        };
        match self.create_mapping(layout, kind) {
            Some(ptr) => {
                let size = layout.size() as u64;
                match kind {
                    Kind::Ram => {
                        self.ram_allocs.fetch_add(1, Ordering::Relaxed);
                        self.ram_total.fetch_add(size, Ordering::Relaxed);
                    }
                    Kind::Scratch => {
                        self.scratch_allocs.fetch_add(1, Ordering::Relaxed);
                        self.scratch_total.fetch_add(size, Ordering::Relaxed);
                    }
                }
                self.note_peak(kind);
                ptr
            }
            None => {
                self.release(kind, layout.size() as u64);
                self.note_failure(false);
                std::ptr::null_mut()
            }
        }
    }

    fn create_mapping(&self, layout: Layout, kind: Kind) -> Option<*mut u8> {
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
        let mapped = match kind {
            Kind::Scratch => {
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
                // SAFETY: file-backed shared mapping; fd is valid.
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
                mapped
            }
            Kind::Ram => {
                // SAFETY: anonymous private mapping; fd is ignored (-1).
                unsafe {
                    libc::mmap(
                        std::ptr::null_mut(),
                        map_len,
                        libc::PROT_READ | libc::PROT_WRITE,
                        libc::MAP_PRIVATE | libc::MAP_ANONYMOUS,
                        -1,
                        0,
                    )
                }
            }
        };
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
        let magic = match kind {
            Kind::Ram => RAM_MAGIC,
            Kind::Scratch => FILE_MAGIC,
        };
        // SAFETY: header lies inside the writable mapping and is aligned.
        unsafe {
            std::ptr::write(
                header,
                BigHeader {
                    magic,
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
        let need = prefix.len() + 1 + 15 + 20 + 1 + 20 + 4 + 1;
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
        if layout.size() < THRESHOLD_BYTES {
            // SAFETY: forwarded unchanged to the system allocator.
            unsafe { System.dealloc(ptr, layout) };
            return;
        }
        // SAFETY: large allocation path returned ptr with our header before it.
        unsafe {
            let header = ptr.sub(HEADER_RESERVE) as *mut BigHeader;
            let h = std::ptr::read(header);
            let kind = match h.magic {
                RAM_MAGIC => Kind::Ram,
                FILE_MAGIC => Kind::Scratch,
                _ => {
                    System.dealloc(ptr, layout);
                    return;
                }
            };
            libc::munmap(h.base as *mut libc::c_void, h.map_len as usize);
            self.release(kind, h.size);
        }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        if layout.size() < THRESHOLD_BYTES {
            // Old allocation is a system heap allocation.
            if new_size < THRESHOLD_BYTES {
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
            // SAFETY: both spans are valid; copy the overlapping prefix.
            unsafe {
                std::ptr::copy_nonoverlapping(ptr, np, layout.size().min(new_size));
                System.dealloc(ptr, layout);
            }
            return np;
        }
        // Old allocation is managed (big); inspect its header.
        // SAFETY: header lies before ptr for this managed allocation.
        let header = unsafe { ptr.sub(HEADER_RESERVE) as *mut BigHeader };
        let h = unsafe { std::ptr::read(header) };
        let kind = match h.magic {
            RAM_MAGIC => Kind::Ram,
            FILE_MAGIC => Kind::Scratch,
            _ => {
                // SAFETY: unexpected mismatch; preserve safety by delegating.
                return unsafe { System.realloc(ptr, layout, new_size) };
            }
        };
        if new_size >= THRESHOLD_BYTES {
            // Try in-place growth/shrink when the new size fits the mapping.
            // SAFETY: ptr is inside the mapping at a known offset from base.
            let offset = unsafe { ptr.offset_from(h.base) } as u64;
            if offset
                .checked_add(new_size as u64)
                .is_some_and(|end| end <= h.map_len)
            {
                let old = h.size;
                let new_sz = new_size as u64;
                if new_sz > old {
                    let delta = new_sz - old;
                    let reserved = match kind {
                        Kind::Ram => self.reserve_ram(delta),
                        Kind::Scratch => {
                            let free_ok = self
                                .dir_free_bytes()
                                .is_some_and(|free| free >= delta);
                            free_ok && self.reserve_scratch(delta)
                        }
                    };
                    if !reserved {
                        self.note_failure(true);
                        return std::ptr::null_mut();
                    }
                    self.live.fetch_add(delta, Ordering::Relaxed);
                } else if old > new_sz {
                    self.release(kind, old - new_sz);
                }
                let mut nh = h;
                nh.size = new_sz;
                // SAFETY: header is inside the still-live mapping.
                unsafe { std::ptr::write(header, nh) };
                if new_sz > old {
                    // Extend cumulative requested accounting for growth too.
                    match kind {
                        Kind::Ram => {
                            self.ram_total.fetch_add(new_sz - old, Ordering::Relaxed);
                        }
                        Kind::Scratch => {
                            self.scratch_total
                                .fetch_add(new_sz - old, Ordering::Relaxed);
                        }
                    }
                }
                self.note_peak(kind);
                return ptr;
            }
        }
        let new_layout = match Layout::from_size_align(new_size, layout.align()) {
            Ok(l) => l,
            Err(_) => return std::ptr::null_mut(),
        };
        let new_big = new_size >= THRESHOLD_BYTES;
        // SAFETY: allocate new storage while old is intact.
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
    let _ = zks_paged::configure_prover(zks_paged::ProverPagingConfig {
        ram_bytes: config.ram_bytes,
        scratch_dir: config.scratch_dir.clone(),
    });
    let _ = GLOBAL.set(Manager::new(config));
}

fn global() -> Option<&'static Manager> {
    GLOBAL.get()
}

/// Whether the process-wide host memory manager has been initialized.
pub fn is_active() -> bool {
    global().is_some()
}

/// Accounting snapshot of the process-wide manager.
pub fn stats() -> ManagerStats {
    global().map(Manager::stats).unwrap_or_default()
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

/// One-line accounting report for CLI diagnostics/tests.
pub fn format_stats_line() -> String {
    let info = pool_info();
    let s = info.stats;
    format!(
        "[host-memory] ram_bytes={} scratch_bytes={} scratch_dir={} scratch_free_bytes={} pool_capacity_bytes={} ram_allocs={} ram_bytes_total={} ram_live_bytes={} ram_peak_live_bytes={} file_allocs={} file_bytes={} scratch_live_bytes={} scratch_peak_live_bytes={} live_bytes={} peak_live_bytes={} failures={} cap_refusals={} system_fallbacks={}",
        info.ram_bytes,
        info.scratch_bytes,
        info.scratch_dir.display(),
        info.dir_free_bytes
            .map_or_else(|| "unknown".to_string(), |v| v.to_string()),
        info.pool_capacity_bytes
            .map_or_else(|| "unknown".to_string(), |v| v.to_string()),
        s.ram_allocs,
        s.ram_bytes,
        s.ram_live_bytes,
        s.ram_peak_live_bytes,
        s.file_allocs,
        s.file_bytes,
        s.scratch_live_bytes,
        s.scratch_peak_live_bytes,
        s.live_bytes,
        s.peak_live_bytes,
        s.failures,
        s.cap_refusals,
        s.system_fallbacks,
    ) + &format!(
        " anon_allocs={} anon_live_bytes={} anon_peak_live_bytes={} anon_failures={}",
        ANON_ALLOCS.load(Ordering::Relaxed),
        ANON_LIVE.load(Ordering::Relaxed),
        ANON_PEAK.load(Ordering::Relaxed),
        ANON_FAILURES.load(Ordering::Relaxed),
    )
}

/// Clean out-of-model exit when a global manager-backed allocation fails
/// (pool capacity, scratch I/O, or invalid scratch dir) after admission.
/// Writes a fixed message with `write(2)` (no allocation) and exits 1; the CLI
/// has not written any proof/instance/receipt yet at that point. Unit tests on
/// `Manager` itself still see `null` and never take this path.
pub(crate) fn fatal_allocation_failure() -> ! {
    const MSG: &[u8] = b"out-of-model host failure: host memory manager could not satisfy an allocation (ram+scratch pool exhausted or scratch I/O); no proof and no receipt produced\n";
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

/// Header magic for an F-48e.4 default anonymous mapping.
#[cfg(target_os = "linux")]
const ANON_MAGIC: u64 = 0x5A4B_414E_4F4E_3031; // "ZKANON01"

#[cfg(target_os = "linux")]
static ANON_ALLOCS: AtomicU64 = AtomicU64::new(0);
#[cfg(target_os = "linux")]
static ANON_LIVE: AtomicU64 = AtomicU64::new(0);
#[cfg(target_os = "linux")]
static ANON_PEAK: AtomicU64 = AtomicU64::new(0);
#[cfg(target_os = "linux")]
static ANON_FAILURES: AtomicU64 = AtomicU64::new(0);

fn legacy_pool_enabled() -> bool {
    static LEGACY: OnceLock<bool> = OnceLock::new();
    *LEGACY.get_or_init(|| {
        // Must not allocate here: `std::env::var_os` allocates through the
        // process global allocator, which re-enters `legacy_pool_enabled()` via
        // `alloc_global`/`anon_enabled` while this OnceLock is initializing,
        // self-deadlocking in futex_wait (0% CPU) with the legacy env set.
        #[cfg(unix)]
        {
            const KEY: &[u8] = b"ZKS_HOSTMEM_LEGACY_POOL\0";
            // SAFETY: KEY is a valid NUL-terminated C string; getenv returns a
            // borrowed pointer to the environment without allocating.
            unsafe { !libc::getenv(KEY.as_ptr() as *const libc::c_char).is_null() }
        }
        #[cfg(not(unix))]
        {
            std::env::var_os("ZKS_HOSTMEM_LEGACY_POOL").is_some()
        }
    })
}

/// True only after `init` installed the F-48e.4 default anonymous-mmap
/// allocator. Commands that never call `init` (e.g. `zks keygen`) keep all
/// allocations on `System`; their >=1 MiB `mmap` pointers have no `BigHeader`,
/// so `dealloc_global`/`realloc_global` must never read one here.
fn anon_enabled() -> bool {
    global().is_some() && !legacy_pool_enabled()
}

#[cfg(target_os = "linux")]
fn anon_map_len(size: usize, align: usize) -> Option<usize> {
    let page = page_size();
    let span = HEADER_RESERVE.checked_add(align.checked_sub(1)?)?.checked_add(size)?;
    let len = span.checked_add(page - 1)? & !(page - 1);
    (len > 0).then_some(len)
}

#[cfg(target_os = "linux")]
unsafe fn anon_alloc(layout: Layout, zeroed: bool) -> *mut u8 {
    let size = layout.size();
    let align = layout.align().max(1);
    let Some(map_len) = anon_map_len(size, align) else {
        ANON_FAILURES.fetch_add(1, Ordering::Relaxed);
        return std::ptr::null_mut();
    };
    // SAFETY: anonymous private mapping; fd is ignored (-1).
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
    if !zeroed {
        // Pages from a fresh anonymous mmap are already zero; non-zeroed
        // callers simply skip any extra initialization either way.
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
    // Legacy F-40 opt-in: dealloc_global/realloc_global already route through
    // the global Manager when this env var is set, so alloc_global must use the
    // same Manager (it forwards <1 MiB to System internally). Otherwise large
    // blocks come from System while their free/realloc reads a BigHeader from
    // the Manager path, corrupting accounting or hanging in futex_wait.
    if legacy_pool_enabled() {
        if let Some(m) = global() {
            return unsafe { m.alloc(layout, zeroed) };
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
    if legacy_pool_enabled() {
        if let Some(m) = global() {
            unsafe { m.dealloc(ptr, layout) };
            return;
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
                // Small -> big (or legacy big block without ANON_MAGIC).
                let Ok(nl) = Layout::from_size_align(new_size, layout.align()) else {
                    return std::ptr::null_mut();
                };
                let np = unsafe { anon_alloc(nl, false) };
                if !np.is_null() {
                    unsafe {
                        std::ptr::copy_nonoverlapping(ptr, np, layout.size().min(new_size));
                        if legacy_pool_enabled() {
                            if let Some(m) = global() {
                                m.dealloc(ptr, layout);
                                return np;
                            }
                        }
                        System.dealloc(ptr, layout);
                    }
                }
                return np;
            }
        }
    }
    if legacy_pool_enabled() {
        if let Some(m) = global() {
            return unsafe { m.realloc(ptr, layout, new_size) };
        }
    }
    unsafe { System.realloc(ptr, layout, new_size) }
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
    fn default_anon_hooks_roundtrip_alignment_and_realloc() {
        assert!(!legacy_pool_enabled(), "test environment must not opt into legacy pool");
        unsafe {
            let l = Layout::from_size_align(2 * MIB as usize + 37, 64).unwrap();
            let p = alloc_global(l, true);
            assert!(!p.is_null());
            assert_eq!((p as usize) % 64, 0);
            for i in 0..(2 * MIB as usize + 37) {
                assert_eq!(*p.add(i), 0, "fresh anon mmap must be zeroed");
            }
            write_pattern(p, 4096);
            let q = realloc_global(p, l, 6 * MIB as usize);
            assert!(!q.is_null());
            assert_eq!((q as usize) % 64, 0);
            check_pattern(q, 4096);
            let lq = Layout::from_size_align(6 * MIB as usize, 64).unwrap();
            // Big -> small crosses to the system heap.
            let r = realloc_global(q, lq, 4096);
            assert!(!r.is_null());
            check_pattern(r, 4096);
            dealloc_global(r, Layout::from_size_align(4096, 64).unwrap());
            // Small -> big crosses to anonymous mapping.
            let small_l = Layout::from_size_align(4096, 64).unwrap();
            let sp = alloc_global(small_l, false);
            assert!(!sp.is_null());
            write_pattern(sp, 4096);
            let bp = realloc_global(sp, small_l, 3 * MIB as usize);
            assert!(!bp.is_null());
            assert_eq!((bp as usize) % 64, 0);
            check_pattern(bp, 4096);
            dealloc_global(bp, Layout::from_size_align(3 * MIB as usize, 64).unwrap());
        }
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
    fn pure_ram_scratch_zero_disables_spilling_and_refuses_over_budget() {
        let (m, dir) = manager("pure-ram", 4 * MIB, 0);
        unsafe {
            let l1 = Layout::from_size_align(2 * MIB as usize, 64).unwrap();
            let p = m.alloc(l1, false);
            assert!(!p.is_null());
            assert_eq!((p as usize) % 64, 0);
            write_pattern(p, l1.size());
            check_pattern(p, l1.size());
            let l2 = Layout::from_size_align(MIB as usize, 64).unwrap();
            let q = m.alloc(l2, false);
            assert!(!q.is_null());
            assert_eq!(m.stats().ram_live_bytes, 3 * MIB);
            assert_eq!(m.stats().file_allocs, 0);
            assert_eq!(m.stats().scratch_live_bytes, 0);

            // Over the RAM budget with scratch=0: clean null refusal.
            let l3 = Layout::from_size_align(2 * MIB as usize, 64).unwrap();
            let r = m.alloc(l3, false);
            assert!(r.is_null(), "pure RAM must refuse above ram budget");
            assert!(m.stats().cap_refusals >= 1);
            assert_eq!(m.stats().live_bytes, 3 * MIB);

            m.dealloc(p, l1);
            assert_eq!(m.stats().live_bytes, MIB);
            let r2 = m.alloc(l3, false);
            assert!(!r2.is_null(), "freed RAM budget is reusable");
            m.dealloc(r2, l3);
            m.dealloc(q, l2);
            assert_eq!(m.stats().live_bytes, 0);
        }
        assert!(!dir.exists(), "scratch=0 must not create a scratch dir");
        let info = m.pool_info();
        assert_eq!(info.pool_capacity_bytes, Some(4 * MIB));
        assert_eq!(info.init_error, None);
    }

    #[test]
    fn spills_to_file_backed_scratch_above_ram_budget_and_unlinks() {
        let (m, dir) = manager("spill", 2 * MIB, 4 * MIB);
        let p1;
        let p2;
        unsafe {
            let l1 = Layout::from_size_align(MIB as usize, 64).unwrap();
            p1 = m.alloc(l1, false);
            assert!(!p1.is_null());
            assert_eq!(m.stats().ram_live_bytes, MIB);
            assert_eq!(m.stats().file_allocs, 0);

            // This exceeds the 2 MiB RAM budget, so it spills to scratch.
            let l2 = Layout::from_size_align(2 * MIB as usize, 64).unwrap();
            p2 = m.alloc(l2, false);
            assert!(!p2.is_null());
            assert_eq!((p2 as usize) % 64, 0);
            write_pattern(p1, l1.size());
            write_pattern(p2, l2.size());
            check_pattern(p1, l1.size());
            check_pattern(p2, l2.size());
            let s = m.stats();
            assert_eq!(s.ram_live_bytes, MIB);
            assert_eq!(s.scratch_live_bytes, 2 * MIB);
            assert_eq!(s.file_allocs, 1);
            assert_eq!(s.live_bytes, 3 * MIB);
            assert!(s.peak_live_bytes >= 3 * MIB);
            assert_eq!(fs::read_dir(&dir).unwrap().count(), 0, "scratch file unlinked at mmap");

            m.dealloc(p1, l1);
            m.dealloc(p2, l2);
            assert_eq!(m.stats().live_bytes, 0);
            assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
        }
        let info = m.pool_info();
        assert_eq!(info.init_error, None);
        assert!(info.pool_capacity_bytes.unwrap() >= 2 * MIB);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn big_alloc_free_realloc_alignment_and_unlink() {
        let (m, dir) = manager("roundtrip", 8 * MIB, 8 * MIB);
        unsafe {
            let layout = Layout::from_size_align(MIB as usize, 64).unwrap();
            let p = m.alloc(layout, false);
            assert!(!p.is_null());
            assert_eq!((p as usize) % 64, 0);
            assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
            write_pattern(p, layout.size());

            // Grow beyond the old mapping; content preserved and old block released.
            let q = m.realloc(p, layout, 2 * MIB as usize);
            assert!(!q.is_null());
            check_pattern(q, layout.size());
            let l2 = Layout::from_size_align(2 * MIB as usize, 64).unwrap();
            assert_eq!(m.stats().live_bytes, 2 * MIB);

            // Shrink below threshold crosses back to the system heap.
            let r = m.realloc(q, l2, 512);
            assert!(!r.is_null());
            check_pattern(r, 512);
            assert_eq!(m.stats().live_bytes, 0);
            let l4 = Layout::from_size_align(512, 64).unwrap();
            m.dealloc(r, l4);

            // Small -> big transitions from the system heap to the manager.
            let small_layout = Layout::from_size_align(512, 64).unwrap();
            let small = System.alloc(small_layout);
            assert!(!small.is_null());
            write_pattern(small, 512);
            let big_from_small = m.realloc(small, small_layout, MIB as usize);
            assert!(!big_from_small.is_null());
            check_pattern(big_from_small, 512);
            let lb = Layout::from_size_align(MIB as usize, 64).unwrap();
            assert_eq!(m.stats().live_bytes, MIB);
            m.dealloc(big_from_small, lb);
            assert_eq!(m.stats().live_bytes, 0);

            // Large aligned layout is file/RAM managed and actually aligned.
            let aligned = Layout::from_size_align(MIB as usize, 8192).unwrap();
            let a = m.alloc(aligned, true);
            assert!(!a.is_null());
            assert_eq!((a as usize) % 8192, 0);
            assert_eq!(*a, 0);
            assert_eq!(*a.add(aligned.size() - 1), 0);
            write_pattern(a, aligned.size());
            check_pattern(a, aligned.size());
            m.dealloc(a, aligned);
            assert_eq!(m.stats().live_bytes, 0);
            assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn pool_exhaustion_refuses_cleanly_and_recovers_after_free() {
        let (m, dir) = manager("cap", MIB, MIB);
        unsafe {
            let l1 = Layout::from_size_align(MIB as usize, 8).unwrap();
            let p = m.alloc(l1, false);
            assert!(!p.is_null());
            write_pattern(p, l1.size());
            assert_eq!(m.stats().live_bytes, MIB);

            let l2 = Layout::from_size_align(MIB as usize, 8).unwrap();
            let q = m.alloc(l2, false);
            assert!(!q.is_null(), "spills into the 1 MiB scratch budget");
            assert_eq!(m.stats().scratch_live_bytes, MIB);
            let l3 = Layout::from_size_align(MIB as usize, 8).unwrap();
            let r = m.alloc(l3, false);
            assert!(r.is_null(), "ram+scratch budget must refuse over-cap allocation");
            assert!(m.stats().cap_refusals >= 1);

            m.dealloc(p, l1);
            let r = m.alloc(l3, false);
            assert!(!r.is_null(), "freed RAM capacity is reusable");
            m.dealloc(r, l3);
            m.dealloc(q, l2);
            assert_eq!(m.stats().live_bytes, 0);
        }
        let info = m.pool_info();
        assert!(info.pool_capacity_bytes.unwrap() >= 2 * MIB);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn small_allocations_stay_on_system_heap() {
        let (m, dir) = manager("small", MIB, MIB);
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
        assert_eq!(m.stats().ram_allocs, 0);
        assert_eq!(m.stats().live_bytes, 0);
        let _ = fs::remove_dir_all(&dir);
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
        // Even a permitted RAM allocation fails while the configured scratch
        // dir is invalid; the error is reported as an out-of-model failure by
        // the CLI rather than writing to tmpfs.
        let l = Layout::from_size_align(MIB as usize, 64).unwrap();
        unsafe {
            assert!(m.alloc(l, false).is_null());
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_shared_spill_is_opt_in_only_not_a_default_bound() {
        if std::env::var_os("ZKS_HOSTMEM_LEGACY_POOL").is_some() {
            return;
        }
        assert!(!legacy_pool_enabled(), "default builds never enable the legacy pool");
        // Without `init` (keygen-like commands), the global hooks keep all
        // allocations on `System` and never read a `BigHeader`.
        assert!(!anon_enabled());
    }
}
