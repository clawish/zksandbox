//! F-12 RV64I runtime-image ABI over the real `zkvm-runtime` library.
//!
//! Compiled as a no_std staticlib for riscv64-none-elf and linked into the
//! production A=24 image. The image's bridge linear memory is shared with
//! `zkvm_runtime::Memory64` via `enter_with_limits_external(..., 0x8000_0000)`.
#![no_std]

extern crate alloc;

use core::alloc::{GlobalAlloc, Layout};
use core::panic::PanicInfo;
use core::ptr::addr_of_mut;
use zkvm_runtime::*;

const GUEST_MEM_BASE: u64 = 0x8000_0000;
const RUST_HEAP_START: usize = 0x8700_0000;
const RUST_HEAP_END: usize = 0x8780_0000;

struct BumpAlloc;
static mut RUST_HEAP_NEXT: usize = RUST_HEAP_START;

unsafe impl GlobalAlloc for BumpAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let align = layout.align();
        let next = addr_of_mut!(RUST_HEAP_NEXT);
        let cur = (*next + align - 1) & !(align - 1);
        let end = cur.checked_add(layout.size()).unwrap_or(usize::MAX);
        if end > RUST_HEAP_END {
            return core::ptr::null_mut();
        }
        *next = end;
        cur as *mut u8
    }
    unsafe fn dealloc(&self, _ptr: *mut u8, _layout: Layout) {}
}

#[global_allocator]
static ALLOC: BumpAlloc = BumpAlloc;

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    // A panic is an internal invariant fault; halt cleanly via the guest trap
    // stub (outside the normal status model).
    extern "C" { fn wasm_trap(code: u64) -> !; }
    unsafe { wasm_trap(255) }
}

struct RuntimeSlot(core::cell::UnsafeCell<Option<Runtime>>);
unsafe impl Sync for RuntimeSlot {}
static RT: RuntimeSlot = RuntimeSlot(core::cell::UnsafeCell::new(None));

fn rt() -> Option<&'static mut Runtime> {
    unsafe { (*RT.0.get()).as_mut() }
}

fn guest_u32(ptr: u64) -> u32 {
    unsafe { core::ptr::read_unaligned((GUEST_MEM_BASE + ptr) as *const u32) }
}

fn sref_from_guest(ptr: u64) -> StringRef {
    StringRef { ptr, len: guest_u32(ptr) }
}

#[no_mangle]
pub extern "C" fn zkrt_init(region_ptr: *const u8, region_len: u64, max_output: u64, max_depth: u64) -> i32 {
    let region = unsafe { core::slice::from_raw_parts(region_ptr, region_len as usize) };
    match Runtime::enter_with_limits_external(region, GUEST_MEM_BASE, max_output, max_depth as u32) {
        Ok(r) => {
            unsafe { *RT.0.get() = Some(r); }
            1
        }
        Err(_) => 0,
    }
}

/// Charge one wasm-instruction boundary step plus conservative cycle cost.
/// Returns 1 if execution may continue, 0 if a limit halted the runtime.
#[no_mangle]
pub extern "C" fn zkrt_op(cost: u64) -> i32 {
    let Some(r) = rt() else { return 0; };
    if !r.charge_step() { return 0; }
    if !r.charge_cycles(cost) { return 0; }
    1
}

#[no_mangle]
pub extern "C" fn zkrt_enter_call() -> i32 {
    let Some(r) = rt() else { return 0; };
    r.enter_call_frame().is_ok() as i32
}

#[no_mangle]
pub extern "C" fn zkrt_leave_call() {
    if let Some(r) = rt() { r.leave_call_frame(); }
}

#[no_mangle]
pub extern "C" fn zkrt_memory_limit_fault() -> i32 {
    if let Some(r) = rt() { r.halt(Status::MemoryLimit, "memory limit exceeded"); }
    0
}

#[no_mangle]
pub extern "C" fn zkrt_read_input() -> u64 {
    match rt().and_then(|r| r.read_input().ok()) {
        Some(s) => s.ptr,
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn zkrt_seed() -> u64 {
    match rt().and_then(|r| r.__seed().ok()) {
        Some(s) => s.ptr,
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn zkrt_output_write(ptr: u64) -> i32 {
    let Some(r) = rt() else { return 0; };
    let s = sref_from_guest(ptr);
    match r.call_slot_literal("output.write", &[SlotArg::Str(s)]) {
        Ok(_) if !r.is_halted() => 1,
        _ => 0,
    }
}

#[no_mangle]
pub extern "C" fn zkrt_sha256(ptr: u64) -> u64 {
    let Some(r) = rt() else { return 0; };
    let s = sref_from_guest(ptr);
    match r.call_slot_literal("crypto.sha256", &[SlotArg::Str(s)]) {
        Ok(SlotReturn::Str(s)) => s.ptr,
        _ => 0,
    }
}

/// Minimal canonical-JSON object parser for outbound.request arguments.
fn parse_outbound_json(bytes: &[u8], rt: &mut Runtime) -> Option<SlotArg> {
    struct P<'a> { b: &'a [u8], i: usize, rt: &'a mut Runtime }
    impl<'a> P<'a> {
        fn ws(&mut self) { while self.i < self.b.len() && self.b[self.i].is_ascii_whitespace() { self.i += 1; } }
        fn value(&mut self, depth: usize) -> Option<SlotArg> {
            if depth > 64 { return None; }
            self.ws();
            let c = *self.b.get(self.i)?;
            match c {
                b'{' => {
                    self.i += 1; self.ws();
                    let mut out = alloc::vec::Vec::new();
                    if self.b.get(self.i) == Some(&b'}') { self.i += 1; return Some(SlotArg::Object(out)); }
                    loop {
                        self.ws();
                        let key = self.string()?;
                        self.ws();
                        if self.b.get(self.i) != Some(&b':') { return None; }
                        self.i += 1;
                        let val = self.value(depth + 1)?;
                        out.push((key, val));
                        self.ws();
                        match self.b.get(self.i) {
                            Some(b',') => { self.i += 1; }
                            Some(b'}') => { self.i += 1; return Some(SlotArg::Object(out)); }
                            _ => return None,
                        }
                    }
                }
                b'[' => {
                    self.i += 1; self.ws();
                    let mut out = alloc::vec::Vec::new();
                    if self.b.get(self.i) == Some(&b']') { self.i += 1; return Some(SlotArg::Array(out)); }
                    loop {
                        out.push(self.value(depth + 1)?);
                        self.ws();
                        match self.b.get(self.i) {
                            Some(b',') => { self.i += 1; }
                            Some(b']') => { self.i += 1; return Some(SlotArg::Array(out)); }
                            _ => return None,
                        }
                    }
                }
                b'"' => {
                    let s = self.string()?;
                    let sr = self.rt.alloc_string(&s).ok()?;
                    Some(SlotArg::Str(sr))
                }
                b't' => { if self.b[self.i..].starts_with(b"true") { self.i += 4; Some(SlotArg::Bool(true)) } else { None } }
                b'f' => { if self.b[self.i..].starts_with(b"false") { self.i += 5; Some(SlotArg::Bool(false)) } else { None } }
                b'n' => { if self.b[self.i..].starts_with(b"null") { self.i += 4; Some(SlotArg::Null) } else { None } }
                b'-' | b'0'..=b'9' => {
                    let start = self.i;
                    while self.i < self.b.len() {
                        let x = self.b[self.i];
                        if x.is_ascii_digit() || matches!(x, b'-'|b'+'|b'.'|b'e'|b'E') { self.i += 1; } else { break; }
                    }
                    let s = core::str::from_utf8(&self.b[start..self.i]).ok()?;
                    let n: f64 = s.parse().ok()?;
                    if !n.is_finite() { return None; }
                    Some(SlotArg::Number(n))
                }
                _ => None,
            }
        }
        fn string(&mut self) -> Option<alloc::vec::Vec<u8>> {
            if self.b.get(self.i) != Some(&b'"') { return None; }
            self.i += 1;
            let mut out = alloc::vec::Vec::new();
            while self.i < self.b.len() {
                let c = self.b[self.i]; self.i += 1;
                if c == b'"' { return Some(out); }
                if c == b'\\' {
                    let e = *self.b.get(self.i)?; self.i += 1;
                    match e {
                        b'"' => out.push(b'"'),
                        b'\\' => out.push(b'\\'),
                        b'/' => out.push(b'/'),
                        b'b' => out.push(0x08),
                        b'f' => out.push(0x0c),
                        b'n' => out.push(b'\n'),
                        b'r' => out.push(b'\r'),
                        b't' => out.push(b'\t'),
                        b'u' => {
                            if self.i + 4 > self.b.len() { return None; }
                            let h = core::str::from_utf8(&self.b[self.i..self.i + 4]).ok()?;
                            let cp = u32::from_str_radix(h, 16).ok()?;
                            self.i += 4;
                            let ch = char::from_u32(cp)?;
                            let mut buf = [0u8; 4];
                            out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                        }
                        _ => return None,
                    }
                } else {
                    // Raw UTF-8 bytes pass through unchanged.
                    out.push(c);
                }
            }
            None
        }
    }
    let mut p = P { b: bytes, i: 0, rt };
    let v = p.value(0)?;
    let used = p.i;
    if used != bytes.len() { return None; }
    if !matches!(v, SlotArg::Object(_)) { return None; }
    Some(v)
}

#[no_mangle]
pub extern "C" fn zkrt_outbound_request(ptr: u64) -> i32 {
    let Some(r) = rt() else { return 0; };
    let len = guest_u32(ptr) as u64;
    let bytes = unsafe {
        core::slice::from_raw_parts((GUEST_MEM_BASE + ptr + 4) as *const u8, len as usize)
    };
    let Some(arg) = parse_outbound_json(bytes, r) else { return 0; };
    match r.call_slot_literal("outbound.request", &[arg]) {
        Ok(_) if !r.is_halted() => 1,
        _ => 0,
    }
}

#[no_mangle]
pub extern "C" fn zkrt_status_code() -> u64 {
    match rt() { Some(r) => r.status().exit_code(), None => 9 }
}

#[no_mangle]
pub extern "C" fn zkrt_steps_used() -> u64 {
    match rt() { Some(r) => r.steps_used(), None => 0 }
}

#[no_mangle]
pub extern "C" fn zkrt_cycles_used() -> u64 {
    match rt() { Some(r) => r.cycles_used(), None => 0 }
}

#[no_mangle]
pub extern "C" fn zkrt_output_ptr() -> *const u8 {
    match rt() {
        Some(r) => {
            let bytes = r.outcome_bytes();
            let boxed = bytes.into_boxed_slice();
            let ptr = boxed.as_ptr();
            core::mem::forget(boxed);
            ptr
        }
        None => core::ptr::null(),
    }
}

#[no_mangle]
pub extern "C" fn zkrt_output_len() -> u64 {
    match rt() { Some(r) => r.outcome_bytes().len() as u64, None => 0 }
}

#[no_mangle]
pub extern "C" fn zkrt_artifact_ptr() -> *const u8 { rt().map(|r| r.artifact().as_ptr()).unwrap_or(core::ptr::null()) }
#[no_mangle]
pub extern "C" fn zkrt_artifact_len() -> u64 { rt().map(|r| r.artifact().len() as u64).unwrap_or(0) }
#[no_mangle]
pub extern "C" fn zkrt_input_ptr() -> *const u8 { rt().map(|r| r.input().as_ptr()).unwrap_or(core::ptr::null()) }
#[no_mangle]
pub extern "C" fn zkrt_input_len() -> u64 { rt().map(|r| r.input().len() as u64).unwrap_or(0) }
#[no_mangle]
pub extern "C" fn zkrt_seed_ptr() -> *const u8 { rt().map(|r| r.seed().as_ptr()).unwrap_or(core::ptr::null()) }
#[no_mangle]
pub extern "C" fn zkrt_step_limit() -> u64 { rt().map(|r| r.step_limit()).unwrap_or(0) }
#[no_mangle]
pub extern "C" fn zkrt_run_memory_limit() -> u64 { rt().map(|r| r.run_memory_limit()).unwrap_or(0) }
#[no_mangle]
pub extern "C" fn zkrt_max_cycles() -> u64 { rt().map(|r| r.max_cycles()).unwrap_or(0) }

#[no_mangle]
pub extern "C" fn zkrt_outbound_json_ptr() -> *const u8 {
    let Some(r) = rt() else { return core::ptr::null(); };
    let mut buf = alloc::vec::Vec::new();
    buf.push(b'[');
    for (i, item) in r.outbound_requests().iter().enumerate() {
        if i > 0 { buf.push(b','); }
        buf.extend_from_slice(item);
    }
    buf.push(b']');
    let boxed = buf.into_boxed_slice();
    let ptr = boxed.as_ptr();
    core::mem::forget(boxed);
    ptr
}

#[no_mangle]
pub extern "C" fn zkrt_outbound_json_len() -> u64 {
    let Some(r) = rt() else { return 0; };
    let mut n = 2u64;
    for (i, item) in r.outbound_requests().iter().enumerate() {
        n += item.len() as u64;
        if i > 0 { n += 1; }
    }
    n
}

/* F-12 bridge softfloat/conversion ABI backed by zkvm-runtime::softfloat. */
use zkvm_runtime::softfloat::*;
#[no_mangle] pub extern "C" fn zkrt_f64_abs(a: u64) -> u64 { f64_abs_bits(a) }
#[no_mangle] pub extern "C" fn zkrt_f64_neg(a: u64) -> u64 { f64_neg_bits(a) }
#[no_mangle] pub extern "C" fn zkrt_f64_ceil(a: u64) -> u64 { f64_ceil_bits(a) }
#[no_mangle] pub extern "C" fn zkrt_f64_floor(a: u64) -> u64 { f64_floor_bits(a) }
#[no_mangle] pub extern "C" fn zkrt_f64_trunc(a: u64) -> u64 { f64_trunc_bits(a) }
#[no_mangle] pub extern "C" fn zkrt_f64_nearest(a: u64) -> u64 { f64_nearest_bits(a) }
#[no_mangle] pub extern "C" fn zkrt_f64_min(a: u64, b: u64) -> u64 { f64_min_bits(a, b) }
#[no_mangle] pub extern "C" fn zkrt_f64_max(a: u64, b: u64) -> u64 { f64_max_bits(a, b) }
#[no_mangle] pub extern "C" fn zkrt_f64_copysign(a: u64, b: u64) -> u64 { f64_copysign_bits(a, b) }
#[no_mangle] pub extern "C" fn zkrt_f64_convert_i32_s(x: i64) -> u64 { f64_from_i32_bits(x as i32) }
#[no_mangle] pub extern "C" fn zkrt_f64_convert_i32_u(x: i64) -> u64 { f64_from_u32_bits(x as u32) }
#[no_mangle] pub extern "C" fn zkrt_f64_convert_i64_s(x: i64) -> u64 { f64_from_i64_bits(x) }
#[no_mangle] pub extern "C" fn zkrt_f64_convert_i64_u(x: i64) -> u64 { f64_from_u64_bits(x as u64) }
#[no_mangle] pub extern "C" fn zkrt_i32_trunc_f64_s(a: u64) -> i64 { f64_to_i32_trunc_s(a).map(|x| x as i64).unwrap_or(i32::MIN as i64) }
#[no_mangle] pub extern "C" fn zkrt_i32_trunc_f64_u(a: u64) -> i64 { f64_to_i32_trunc_u(a).map(|x| x as i64).unwrap_or(0) }
#[no_mangle] pub extern "C" fn zkrt_i64_trunc_f64_s(a: u64) -> i64 { f64_to_i64_trunc_s(a).unwrap_or(i64::MIN) }
#[no_mangle] pub extern "C" fn zkrt_i64_trunc_f64_u(a: u64) -> i64 { f64_to_i64_trunc_u(a).map(|x| x as i64).unwrap_or(0) }
/* F-18 runtime number-formats ABI (number-formats image only). */
static NUM_FORMAT_ERR: core::sync::atomic::AtomicI32 = core::sync::atomic::AtomicI32::new(0);

/// Conservative worst-case deterministic charge for one exact conversion call
/// (digit/limb-count bound from Annex D.4; independent of the input value).
const NUM_FORMAT_STEPS: u64 = 256;
const NUM_FORMAT_CYCLES: u64 = 400_000;

fn num_format_charge(r: &mut Runtime) -> bool {
    for _ in 0..NUM_FORMAT_STEPS {
        if !r.charge_step() { return false; }
    }
    r.charge_cycles(NUM_FORMAT_CYCLES)
}

fn num_format_finish(r: &mut Runtime, res: Result<alloc::string::String, zkvm_number_formats::NumFormatError>) -> u64 {
    match res {
        Ok(s) => {
            NUM_FORMAT_ERR.store(0, core::sync::atomic::Ordering::Relaxed);
            match r.alloc_string(s.as_bytes()) {
                Ok(sr) => sr.ptr,
                Err(()) => 0,
            }
        }
        Err(e) => {
            NUM_FORMAT_ERR.store(e.code(), core::sync::atomic::Ordering::Relaxed);
            0
        }
    }
}

#[no_mangle]
pub extern "C" fn zkrt_num_fixed(x_bits: u64, arg_bits: u64) -> u64 {
    let Some(r) = rt() else { return 0; };
    if !num_format_charge(r) { return 0; }
    let res = zkvm_number_formats::to_fixed_bits(x_bits, arg_bits);
    num_format_finish(r, res)
}

#[no_mangle]
pub extern "C" fn zkrt_num_precision(x_bits: u64, arg_bits: u64) -> u64 {
    let Some(r) = rt() else { return 0; };
    if !num_format_charge(r) { return 0; }
    let res = zkvm_number_formats::to_precision_bits(x_bits, arg_bits);
    num_format_finish(r, res)
}

#[no_mangle]
pub extern "C" fn zkrt_num_exponential(x_bits: u64, arg_bits: u64) -> u64 {
    let Some(r) = rt() else { return 0; };
    if !num_format_charge(r) { return 0; }
    let res = zkvm_number_formats::to_exponential_bits(x_bits, arg_bits);
    num_format_finish(r, res)
}

#[no_mangle]
pub extern "C" fn zkrt_num_radix(x_bits: u64, radix_bits: u64) -> u64 {
    let Some(r) = rt() else { return 0; };
    if !num_format_charge(r) { return 0; }
    let res = zkvm_number_formats::to_radix_bits(x_bits, radix_bits);
    num_format_finish(r, res)
}

#[no_mangle]
pub extern "C" fn zkrt_num_error_code() -> i32 {
    NUM_FORMAT_ERR.load(core::sync::atomic::Ordering::Relaxed)
}
