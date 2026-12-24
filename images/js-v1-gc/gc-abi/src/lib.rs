//! F-16d — AOT script-heap GC bridge for the 2.0.0 `gc` image.
//! Separate from the shared v1 runtime-abi staticlib so v1 images stay
//! byte-identical; linked only by images/js-v1-gc/build.sh.
#![no_std]

use core::alloc::{GlobalAlloc, Layout};
use core::cell::UnsafeCell;
use core::ptr::addr_of_mut;
use zkvm_gc::{RawGc, WordReader};

const GUEST_MEM_BASE: u64 = 0x8000_0000;
const RUST_HEAP_START: usize = 0x8400_0000;
const RUST_HEAP_END: usize = 0x8700_0000;
struct BumpAlloc;
static mut GC_RUST_HEAP_NEXT: usize = RUST_HEAP_START;
unsafe impl GlobalAlloc for BumpAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let align = layout.align();
        let next = addr_of_mut!(GC_RUST_HEAP_NEXT);
        let cur = (*next + align - 1) & !(align - 1);
        let end = cur.checked_add(layout.size()).unwrap_or(usize::MAX);
        if end > RUST_HEAP_END { return core::ptr::null_mut(); }
        *next = end;
        cur as *mut u8
    }
    unsafe fn dealloc(&self, _ptr: *mut u8, _layout: Layout) {}
}
#[global_allocator]
static GC_ALLOC: BumpAlloc = BumpAlloc;

extern "C" { fn wasm_trap(code: u64) -> !; }
#[panic_handler]
fn panic(_info: &core::panic::PanicInfo) -> ! {
    unsafe { wasm_trap(254) }
}

struct GcSlot(UnsafeCell<Option<RawGc>>);
unsafe impl Sync for GcSlot {}
static RAW_GC: GcSlot = GcSlot(UnsafeCell::new(None));

struct GuestMem;
impl WordReader for GuestMem {
    fn read_word(&self, addr: u64) -> Option<u64> {
        let full = GUEST_MEM_BASE.checked_add(addr)?;
        let ptr = full as *const u8;
        let mut b = [0u8; 8];
        unsafe { core::ptr::copy_nonoverlapping(ptr, b.as_mut_ptr(), 8); }
        Some(u64::from_le_bytes(b))
    }
}

extern "C" {
    fn zkrt_memory_limit_fault() -> i32;
}

#[no_mangle]
pub extern "C" fn zkrt_gc_init(threshold_bytes: u64, max_image_memory_bytes: u64, run_memory_limit: u64) {
    unsafe {
        *RAW_GC.0.get() = Some(RawGc::new(threshold_bytes, max_image_memory_bytes, run_memory_limit));
    }
}

#[no_mangle]
pub extern "C" fn zkrt_gc_alloc(size: u64, data_off: u64, slots: u64, root_top: u64) -> u64 {
    let gc = unsafe { (*RAW_GC.0.get()).as_mut() };
    let Some(gc) = gc else {
        unsafe { zkrt_memory_limit_fault(); }
        return 0;
    };
    match gc.alloc(&GuestMem, size, data_off, slots, root_top) {
        Ok(addr) => addr,
        Err(_) => {
            unsafe { zkrt_memory_limit_fault(); }
            0
        }
    }
}
