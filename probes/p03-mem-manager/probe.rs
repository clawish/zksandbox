// P-03 small probe: can a host memory manager provide RAM+disk "virtual memory"
// to a client that only uses plain Vec? Throwaway experiment, not production code.
//
// Design: a tenant-side GlobalAlloc that routes large allocations (>= 1 MiB) to
// a host-owned file in /tmp (disk-backed mmap, MAP_SHARED) and small ones to the
// system allocator. The client code below is ordinary Vec code; it never sees
// the placement decision. Run under a cgroup memory cap (e.g. MemoryMax=256M)
// to force the landlord to reclaim dirty file pages to disk while the tenant
// keeps writing/reading a buffer much larger than RAM allowance.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

const PAGE: usize = 4096;
const HDR: usize = 4096;
const THRESHOLD: usize = 1 << 20;
const MAGIC: u64 = 0x5A4B_4D45_4D50_524F; // "ZKME MPRO"

const O_RDWR: i32 = 2;
const O_CREAT: i32 = 0o100;
const O_TRUNC: i32 = 0o1000;

static FILE_ALLOCS: AtomicU64 = AtomicU64::new(0);
static FILE_BYTES: AtomicU64 = AtomicU64::new(0);
static LIVE_BYTES: AtomicU64 = AtomicU64::new(0);
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

extern "C" {
    #[link_name = "open64"]
    fn sys_open(path: *const i8, flags: i32, ...) -> i32;
    fn ftruncate(fd: i32, len: i64) -> i32;
    fn mmap(addr: *mut u8, len: usize, prot: i32, flags: i32, fd: i32, off: i64) -> *mut u8;
    fn munmap(addr: *mut u8, len: usize) -> i32;
    fn close(fd: i32) -> i32;
    fn unlink(path: *const i8) -> i32;
}

#[repr(C)]
struct Header {
    magic: u64,
    map_len: usize,
    fd: i32,
    path_len: usize,
}

const DIR: &str = "/tmp/zksandbox-memprobe";

fn build_path(buf: &mut [u8; 128], id: u64) -> usize {
    let prefix = b"/tmp/zksandbox-memprobe/a";
    let mut n = 0;
    for &b in prefix {
        buf[n] = b;
        n += 1;
    }
    let mut digs = [0u8; 24];
    let mut m = 0;
    let mut x = id;
    loop {
        digs[m] = b'0' + (x % 10) as u8;
        x /= 10;
        m += 1;
        if x == 0 {
            break;
        }
    }
    while m > 0 {
        m -= 1;
        buf[n] = digs[m];
        n += 1;
    }
    for &b in b".bin" {
        buf[n] = b;
        n += 1;
    }
    buf[n] = 0;
    n + 1
}

struct MemManager;

unsafe impl GlobalAlloc for MemManager {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if layout.size() < THRESHOLD || layout.align() > PAGE {
            return System.alloc(layout);
        }
        let total = HDR + layout.size();
        let map_len = (total + PAGE - 1) & !(PAGE - 1);
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let mut path = [0u8; 128];
        let plen = build_path(&mut path, id);
        let fd = sys_open(path.as_ptr() as *const i8, O_RDWR | O_CREAT | O_TRUNC, 0o600);
        if fd < 0 {
            return std::ptr::null_mut();
        }
        if ftruncate(fd, map_len as i64) != 0 {
            close(fd);
            return std::ptr::null_mut();
        }
        let base = mmap(std::ptr::null_mut(), map_len, 3 /* RW */, 1 /* MAP_SHARED */, fd, 0);
        if base as isize == -1 {
            close(fd);
            return std::ptr::null_mut();
        }
        let h = base as *mut Header;
        std::ptr::write(h, Header { magic: MAGIC, map_len, fd, path_len: plen });
        let hp = base.add(std::mem::size_of::<Header>());
        std::ptr::copy_nonoverlapping(path.as_ptr(), hp, plen);

        FILE_ALLOCS.fetch_add(1, Ordering::Relaxed);
        FILE_BYTES.fetch_add(layout.size() as u64, Ordering::Relaxed);
        LIVE_BYTES.fetch_add(layout.size() as u64, Ordering::Relaxed);
        base.add(HDR)
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        if layout.size() < THRESHOLD || layout.align() > PAGE {
            return System.dealloc(ptr, layout);
        }
        let base = ptr.sub(HDR);
        let h = base as *mut Header;
        if (*h).magic != MAGIC {
            return; // not ours; should not happen
        }
        let map_len = (*h).map_len;
        let fd = (*h).fd;
        let plen = (*h).path_len;
        let path_ptr = base.add(std::mem::size_of::<Header>());
        let mut path = [0u8; 128];
        std::ptr::copy_nonoverlapping(path_ptr, path.as_mut_ptr(), plen.min(128));
        close(fd);
        unlink(path.as_ptr() as *const i8);
        munmap(base, map_len);
        LIVE_BYTES.fetch_sub(layout.size() as u64, Ordering::Relaxed);
    }
}

#[global_allocator]
static A: MemManager = MemManager;

fn proc_status_kb(field: &str) -> Option<u64> {
    let s = std::fs::read_to_string("/proc/self/status").ok()?;
    for line in s.lines() {
        if let Some(rest) = line.strip_prefix(field) {
            let v = rest.trim().split_whitespace().next()?;
            return v.parse().ok();
        }
    }
    None
}

fn cgroup_peak_bytes() -> Option<u64> {
    let cg = std::fs::read_to_string("/proc/self/cgroup").ok()?;
    let path = cg.lines().find_map(|l| l.strip_prefix("0::"))?;
    let p = format!("/sys/fs/cgroup{}/memory.peak", path.trim());
    std::fs::read_to_string(p).ok()?.trim().parse().ok()
}

fn cgroup_max() -> Option<String> {
    let cg = std::fs::read_to_string("/proc/self/cgroup").ok()?;
    let path = cg.lines().find_map(|l| l.strip_prefix("0::"))?;
    let p = format!("/sys/fs/cgroup{}/memory.max", path.trim());
    Some(std::fs::read_to_string(p).ok()?.trim().to_string())
}

fn human(b: u64) -> String {
    format!("{:.1} MiB", b as f64 / (1024.0 * 1024.0))
}

fn exercise(nbytes: usize) -> u64 {
    // Plain Vec client logic: no manager type, no placement knowledge.
    let mut v: Vec<u8> = vec![0u8; nbytes];
    for i in 0..v.len() {
        v[i] = (i % 251) as u8;
    }
    let mut sum: u64 = 0;
    for &b in v.iter() {
        sum = sum.wrapping_add(b as u64);
    }
    sum
    // v dropped here -> tenant releases its lease
}

fn main() {
    let _ = std::fs::create_dir_all(DIR);
    let start = Instant::now();
    println!("cgroup.memory.max: {:?}", cgroup_max().unwrap_or_else(|| "?".into()));
    println!("--- phase 1: Vec 1024 MiB ---");
    let sum1 = exercise(1024 * 1024 * 1024);
    println!(
        "checksum1={} peak_rss={} live={} file_allocs={} file_bytes={}",
        sum1,
        proc_status_kb("VmHWM:").map(|k| human(k * 1024)).unwrap_or_default(),
        human(LIVE_BYTES.load(Ordering::Relaxed)),
        FILE_ALLOCS.load(Ordering::Relaxed),
        human(FILE_BYTES.load(Ordering::Relaxed)),
    );
    println!("--- phase 2: Vec 512 MiB (after release) ---");
    let sum2 = exercise(512 * 1024 * 1024);
    println!(
        "checksum2={} peak_rss={} live={} file_allocs={} file_bytes={} cgroup_peak={}",
        sum2,
        proc_status_kb("VmHWM:").map(|k| human(k * 1024)).unwrap_or_default(),
        human(LIVE_BYTES.load(Ordering::Relaxed)),
        FILE_ALLOCS.load(Ordering::Relaxed),
        human(FILE_BYTES.load(Ordering::Relaxed)),
        cgroup_peak_bytes().map(human).unwrap_or_else(|| "?".into()),
    );
    println!("wall={:.2}s", start.elapsed().as_secs_f64());
    // expected checksums: sum over pattern of period 251
    println!("done");
}
