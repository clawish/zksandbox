//! F-RT — deterministic runtime library (RT-1: entry, memory64 ABI, meters, status).
#![cfg_attr(not(test), no_std)]
extern crate alloc;

use alloc::string::String;
use alloc::vec::Vec;
use alloc::format;
use core::cmp::Ordering;

pub mod case_tables;
pub mod cycle;
pub mod faults;
pub mod math;
pub mod sha256;
pub mod softfloat;
pub mod strings;
pub mod values;
pub use cycle::{cycle_cost, CYCLE_COST_TABLE, DEFAULT_CYCLE_COST};

// ---------------------------------------------------------------------------
// Status / exit code / outcomes
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Ok,
    ArrayBounds,
    ShapeMismatch,
    StringBoundary,
    Uncaught,
    StepLimit,
    MemoryLimit,
    CallDepthLimit,
    OutputLimit,
    InternalFault,
}

impl Status {
    pub const ALL: [Status; 10] = [
        Status::Ok, Status::ArrayBounds, Status::ShapeMismatch, Status::StringBoundary,
        Status::Uncaught, Status::StepLimit, Status::MemoryLimit, Status::CallDepthLimit,
        Status::OutputLimit, Status::InternalFault,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Status::Ok => "OK",
            Status::ArrayBounds => "ARRAY_BOUNDS",
            Status::ShapeMismatch => "SHAPE_MISMATCH",
            Status::StringBoundary => "STRING_BOUNDARY",
            Status::Uncaught => "UNCAUGHT",
            Status::StepLimit => "STEP_LIMIT",
            Status::MemoryLimit => "MEMORY_LIMIT",
            Status::CallDepthLimit => "CALL_DEPTH_LIMIT",
            Status::OutputLimit => "OUTPUT_LIMIT",
            Status::InternalFault => "INTERNAL_FAULT",
        }
    }
    /// Total, injective exit-code map (zksandbox §3.3): enum order 0..9.
    pub fn exit_code(self) -> u64 {
        match self {
            Status::Ok => 0, Status::ArrayBounds => 1, Status::ShapeMismatch => 2,
            Status::StringBoundary => 3, Status::Uncaught => 4, Status::StepLimit => 5,
            Status::MemoryLimit => 6, Status::CallDepthLimit => 7, Status::OutputLimit => 8,
            Status::InternalFault => 9,
        }
    }
    pub fn from_exit_code(code: u64) -> Option<Status> {
        Status::ALL.iter().copied().find(|s| s.exit_code() == code)
    }
    pub fn is_catchable(self) -> bool {
        matches!(self, Status::ArrayBounds | Status::ShapeMismatch | Status::StringBoundary)
    }
}

pub const MSG_STEP_LIMIT: &str = "step limit exceeded";
pub const MSG_CYCLE_BUDGET: &str = "cycle budget exhausted";
pub const MSG_MEMORY_LIMIT: &str = "memory limit exceeded";
pub const MSG_ALLOC_SIZE_OVERFLOW: &str = "allocation size overflow";
pub const MSG_ARRAY_BOUNDS: &str = "array index out of bounds";
pub const MSG_SHAPE_MISMATCH: &str = "shape mismatch: value does not conform to declared shape";
pub const MSG_STRING_BOUNDARY: &str = "string offset is not on a codepoint boundary";
pub const MSG_CALL_DEPTH_LIMIT: &str = "call depth limit exceeded";
pub const MSG_OUTPUT_LIMIT: &str = "output limit exceeded";
pub const MSG_INTERNAL_FAULT: &str = "runtime internal fault";
pub const MSG_R17: &str = "slot argument is not JSON-shaped";
pub const MSG_R08: &str = "cyclic structure in JSON.stringify";
pub const MSG_R21: &str = "JSON nesting depth exceeded";
pub const MSG_R09_PREFIX: &str = "invalid JSON at offset ";

pub fn default_message(status: Status) -> &'static str {
    match status {
        Status::Ok => "",
        Status::ArrayBounds => MSG_ARRAY_BOUNDS,
        Status::ShapeMismatch => MSG_SHAPE_MISMATCH,
        Status::StringBoundary => MSG_STRING_BOUNDARY,
        Status::Uncaught => "uncaught error",
        Status::StepLimit => MSG_STEP_LIMIT,
        Status::MemoryLimit => MSG_MEMORY_LIMIT,
        Status::CallDepthLimit => MSG_CALL_DEPTH_LIMIT,
        Status::OutputLimit => MSG_OUTPUT_LIMIT,
        Status::InternalFault => MSG_INTERNAL_FAULT,
    }
}

/// Canonical ECMAScript-style JSON string escaping (raw UTF-8 for non-ASCII).
pub fn push_json_string(out: &mut String, s: &str) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

/// Canonical minimal outcome document: `{"status":...,"error":{"name":"Error","message":...}}`.
pub fn outcome_document(status: Status, message: &str) -> Vec<u8> {
    let mut s = String::new();
    s.push_str("{\"status\":");
    push_json_string(&mut s, status.name());
    s.push_str(",\"error\":{\"name\":\"Error\",\"message\":");
    push_json_string(&mut s, message);
    s.push_str("}}");
    s.into_bytes()
}

// ---------------------------------------------------------------------------
// Step-0 input-region parsing
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EntryError {
    TruncatedArtifactLength,
    TruncatedArtifact,
    TruncatedInputLength,
    TruncatedInput,
    TruncatedSeed,
    TruncatedLimits,
    SizeOverflow,
    TrailingBytes,
}

fn read_u64be(region: &[u8], pos: &mut usize) -> Option<u64> {
    let end = pos.checked_add(8)?;
    if end > region.len() { return None; }
    let mut b = [0u8; 8];
    b.copy_from_slice(&region[*pos..end]);
    *pos = end;
    Some(u64::from_be_bytes(b))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step0 {
    input: Vec<u8>,
    seed: [u8; 32],
    step_limit: u64,
    run_memory_limit: u64,
    max_cycles: u64,
}

impl Step0 {
    /// Parse the normative u64be input-region layout at step 0. The artifact
    /// field is validated by length and ignored (the guest does not hash or
    /// read artifact bytes, §3.3.1); input/seed/limits are copied out.
    pub fn parse(region: &[u8]) -> Result<Self, EntryError> {
        let mut pos = 0usize;
        let artifact_len = read_u64be(region, &mut pos).ok_or(EntryError::TruncatedArtifactLength)?;
        let remaining = (region.len() - pos) as u64;
        if artifact_len > remaining { return Err(EntryError::TruncatedArtifact); }
        let artifact_len = usize::try_from(artifact_len).map_err(|_| EntryError::SizeOverflow)?;
        pos += artifact_len;

        let input_len = read_u64be(region, &mut pos).ok_or(EntryError::TruncatedInputLength)?;
        let remaining = (region.len() - pos) as u64;
        if input_len > remaining { return Err(EntryError::TruncatedInput); }
        let input_len = usize::try_from(input_len).map_err(|_| EntryError::SizeOverflow)?;
        let input = region[pos..pos + input_len].to_vec();
        pos += input_len;

        if region.len() - pos < 32 { return Err(EntryError::TruncatedSeed); }
        let mut seed = [0u8; 32];
        seed.copy_from_slice(&region[pos..pos + 32]);
        pos += 32;

        let mut limits = [0u64; 3];
        for slot in &mut limits {
            *slot = read_u64be(region, &mut pos).ok_or(EntryError::TruncatedLimits)?;
        }
        if pos != region.len() { return Err(EntryError::TrailingBytes); }
        Ok(Step0 {
            input, seed,
            step_limit: limits[0],
            run_memory_limit: limits[1],
            max_cycles: limits[2],
        })
    }

    pub fn input(&self) -> &[u8] { &self.input }
    pub fn seed(&self) -> &[u8; 32] { &self.seed }
    pub fn step_limit(&self) -> u64 { self.step_limit }
    pub fn run_memory_limit(&self) -> u64 { self.run_memory_limit }
    pub fn max_cycles(&self) -> u64 { self.max_cycles }
    pub fn seed_hex(&self) -> String {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let mut s = String::with_capacity(64);
        for b in self.seed {
            s.push(HEX[(b >> 4) as usize] as char);
            s.push(HEX[(b & 0xf) as usize] as char);
        }
        s
    }
}

// ---------------------------------------------------------------------------
// Deterministic memory64 + bump allocator
// ---------------------------------------------------------------------------

pub const HEAP_START: u64 = 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemoryError {
    LimitExceeded,
    SizeOverflow,
    ReservedAddress,
    OutOfBounds,
    InvalidAlignment,
}

#[derive(Clone, Debug)]
pub struct Memory64 {
    bytes: Vec<u8>,
    limit: u64,
    heap_ptr: u64,
    /// When set, reads/writes target guest linear memory at `external_base + addr`
    /// instead of the host-side Vec (used by the RV64I runtime image ABI).
    external_base: Option<u64>,
}

impl Memory64 {
    pub fn new(limit: u64) -> Self {
        Memory64 { bytes: Vec::new(), limit, heap_ptr: HEAP_START, external_base: None }
    }

    /// Memory64 backed by existing guest linear memory at `base` (A=24 bridge
    /// arena `0x80000000`); allocations still use the same deterministic bump
    /// allocator and `run_memory_limit` ceiling.
    pub fn new_external(base: u64, limit: u64) -> Self {
        Memory64 { bytes: Vec::new(), limit, heap_ptr: HEAP_START, external_base: Some(base) }
    }
    pub fn limit(&self) -> u64 { self.limit }
    pub fn heap_ptr(&self) -> u64 { self.heap_ptr }

    /// Deterministic bump allocation, 8-byte default alignment; address 0 is reserved.
    pub fn alloc(&mut self, size: u64, align: u64) -> Result<u64, MemoryError> {
        if align == 0 || !align.is_power_of_two() { return Err(MemoryError::InvalidAlignment); }
        let mask = align - 1;
        let aligned = self.heap_ptr.checked_add(mask).ok_or(MemoryError::SizeOverflow)? & !mask;
        let end = aligned.checked_add(size).ok_or(MemoryError::SizeOverflow)?;
        if usize::try_from(end).is_err() { return Err(MemoryError::SizeOverflow); }
        if end > self.limit { return Err(MemoryError::LimitExceeded); }
        if aligned == 0 { return Err(MemoryError::ReservedAddress); }
        self.heap_ptr = end;
        Ok(aligned)
    }

    fn range(&self, addr: u64, len: u64) -> Result<(usize, usize), MemoryError> {
        if addr == 0 { return Err(MemoryError::ReservedAddress); }
        let end = addr.checked_add(len).ok_or(MemoryError::OutOfBounds)?;
        if end > self.limit { return Err(MemoryError::OutOfBounds); }
        let start = usize::try_from(addr).map_err(|_| MemoryError::OutOfBounds)?;
        let end = usize::try_from(end).map_err(|_| MemoryError::OutOfBounds)?;
        Ok((start, end))
    }

    pub fn read_bytes(&self, addr: u64, len: u64) -> Result<Vec<u8>, MemoryError> {
        let (start, end) = self.range(addr, len)?;
        let mut out = alloc::vec![0u8; end - start];
        if let Some(base) = self.external_base {
            let src = base.checked_add(start as u64).ok_or(MemoryError::OutOfBounds)? as *const u8;
            unsafe { core::ptr::copy_nonoverlapping(src, out.as_mut_ptr(), end - start); }
        } else if start < self.bytes.len() {
            let avail = (self.bytes.len() - start).min(out.len());
            out[..avail].copy_from_slice(&self.bytes[start..start + avail]);
        }
        Ok(out)
    }
    pub fn write_bytes(&mut self, addr: u64, data: &[u8]) -> Result<(), MemoryError> {
        let (start, end) = self.range(addr, data.len() as u64)?;
        if let Some(base) = self.external_base {
            let dst = base.checked_add(start as u64).ok_or(MemoryError::OutOfBounds)? as *mut u8;
            unsafe { core::ptr::copy_nonoverlapping(data.as_ptr(), dst, data.len()); }
        } else {
            if self.bytes.len() < end { self.bytes.resize(end, 0); }
            self.bytes[start..end].copy_from_slice(data);
        }
        Ok(())
    }
    pub fn read_u8(&self, addr: u64) -> Result<u8, MemoryError> {
        Ok(self.read_bytes(addr, 1)?[0])
    }
    pub fn write_u8(&mut self, addr: u64, v: u8) -> Result<(), MemoryError> {
        self.write_bytes(addr, &[v])
    }
}

// ---------------------------------------------------------------------------
// Runtime entry, meters, outcome skeleton
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub status: Status,
    pub exit_code: u64,
    pub steps_used: u64,
    pub cycles_used: u64,
    pub output: Vec<u8>,
}

#[derive(Clone, Debug)]
pub struct Runtime {
    step0: Step0,
    memory: Memory64,
    steps_used: u64,
    cycles_used: u64,
    status: Status,
    message: String,
    halted: bool,
    output: Vec<u8>,
    outbound_requests: Vec<Vec<u8>>,
    max_output_bytes: u64,
    max_call_depth: u32,
    call_depth: u32,
}

impl Runtime {
    /// Runtime entry: reads and parses the entire input region at step 0, copies
    /// artifact/input/seed/limits into runtime state, and initializes memory64.
    pub fn enter(region: &[u8]) -> Result<Self, EntryError> {
        let step0 = Step0::parse(region)?;
        let memory = Memory64::new(step0.run_memory_limit());
        Ok(Runtime {
            step0, memory, steps_used: 0, cycles_used: 0,
            status: Status::Ok, message: String::new(), halted: false, output: Vec::new(),
            outbound_requests: Vec::new(),
            max_output_bytes: u64::MAX,
            max_call_depth: 1024,
            call_depth: 0,
        })
    }

    /// Construct a runtime with manifest-level limits (not part of the fixed
    /// input-region layout; the image manifest supplies these policy ceilings).
    pub fn enter_with_limits(
        region: &[u8],
        max_output_bytes: u64,
        max_call_depth: u32,
    ) -> Result<Self, EntryError> {
        let mut rt = Self::enter(region)?;
        rt.max_output_bytes = max_output_bytes;
        rt.max_call_depth = max_call_depth;
        Ok(rt)
    }

    /// Runtime entry backed by existing RV64I guest linear memory for Memory64
    /// strings/values (F-12 production image ABI). Region is parsed once here.
    pub fn enter_with_limits_external(
        region: &[u8],
        mem_base: u64,
        max_output_bytes: u64,
        max_call_depth: u32,
    ) -> Result<Self, EntryError> {
        let mut rt = Self::enter_with_limits(region, max_output_bytes, max_call_depth)?;
        rt.memory = Memory64::new_external(mem_base, rt.step0.run_memory_limit());
        Ok(rt)
    }

    pub fn set_manifest_limits(&mut self, max_output_bytes: u64, max_call_depth: u32) {
        self.max_output_bytes = max_output_bytes;
        self.max_call_depth = max_call_depth;
    }

    pub fn max_output_bytes(&self) -> u64 { self.max_output_bytes }
    pub fn max_call_depth(&self) -> u32 { self.max_call_depth }
    pub fn call_depth(&self) -> u32 { self.call_depth }
    pub fn step0(&self) -> &Step0 { &self.step0 }
    pub fn input(&self) -> &[u8] { self.step0.input() }
    pub fn seed(&self) -> &[u8; 32] { self.step0.seed() }
    pub fn seed_hex(&self) -> String { self.step0.seed_hex() }
    pub fn step_limit(&self) -> u64 { self.step0.step_limit() }
    pub fn run_memory_limit(&self) -> u64 { self.step0.run_memory_limit() }
    pub fn max_cycles(&self) -> u64 { self.step0.max_cycles() }
    pub fn memory(&self) -> &Memory64 { &self.memory }
    pub fn memory_mut(&mut self) -> &mut Memory64 { &mut self.memory }
    pub fn status(&self) -> Status { self.status }
    pub fn message(&self) -> &str { &self.message }
    pub fn is_halted(&self) -> bool { self.halted }
    pub fn steps_used(&self) -> u64 { self.steps_used }
    pub fn cycles_used(&self) -> u64 { self.cycles_used }

    pub(crate) fn halt_internal(&mut self, status: Status, message: &str) {
        if !self.halted {
            self.status = status;
            self.message = String::from(message);
            self.halted = true;
        }
    }
    pub fn halt(&mut self, status: Status, message: &str) {
        self.halt_internal(status, message);
    }

    /// Charge one wasm-instruction boundary; returns false if this boundary is
    /// refused because `step_limit` has been reached (halts STEP_LIMIT).
    pub fn charge_step(&mut self) -> bool {
        if self.halted { return false; }
        if self.steps_used >= self.step_limit() {
            self.halt_internal(Status::StepLimit, MSG_STEP_LIMIT);
            return false;
        }
        self.steps_used += 1;
        true
    }

    /// Charge conservative cycles; if this charge would exceed `max_cycles`,
    /// halt cleanly with STEP_LIMIT / "cycle budget exhausted".
    pub fn charge_cycles(&mut self, cost: u64) -> bool {
        if self.halted { return false; }
        let limit = self.max_cycles();
        if self.cycles_used > limit || cost > limit - self.cycles_used {
            self.halt_internal(Status::StepLimit, MSG_CYCLE_BUDGET);
            return false;
        }
        self.cycles_used += cost;
        true
    }
    pub fn charge_op(&mut self, op: &str) -> bool {
        self.charge_cycles(cycle_cost(op))
    }
    /// Convenience: charge both a step boundary and the pinned op cycle cost.
    pub fn charge_op_boundary(&mut self, op: &str) -> bool {
        if !self.charge_step() { return false; }
        self.charge_op(op)
    }

    /// Allocate from the deterministic heap; failures halt with the pinned
    /// MEMORY_LIMIT / INTERNAL_FAULT outcome.
    pub fn allocate(&mut self, size: u64, align: u64) -> Result<u64, ()> {
        if self.halted { return Err(()); }
        match self.memory.alloc(size, align) {
            Ok(addr) => Ok(addr),
            Err(MemoryError::LimitExceeded) => {
                self.halt_internal(Status::MemoryLimit, MSG_MEMORY_LIMIT); Err(())
            }
            Err(MemoryError::SizeOverflow) | Err(MemoryError::InvalidAlignment) => {
                self.halt_internal(Status::MemoryLimit, MSG_ALLOC_SIZE_OVERFLOW); Err(())
            }
            Err(MemoryError::ReservedAddress) | Err(MemoryError::OutOfBounds) => {
                self.halt_internal(Status::InternalFault, MSG_INTERNAL_FAULT); Err(())
            }
        }
    }

    /// Append program output bytes (used by output.write in RT-2). Enforces
    /// the manifest `max_output_bytes` ceiling (OUTPUT_LIMIT / "output limit exceeded").
    pub fn append_output(&mut self, bytes: &[u8]) {
        if self.halted {
            return;
        }
        let next = self.output.len() as u64 + bytes.len() as u64;
        if next > self.max_output_bytes {
            self.halt_internal(Status::OutputLimit, MSG_OUTPUT_LIMIT);
            return;
        }
        self.output.extend_from_slice(bytes);
    }
    pub fn output(&self) -> &[u8] { &self.output }
    pub fn outcome_bytes(&self) -> Vec<u8> {
        if self.status == Status::Ok {
            self.output.clone()
        } else {
            outcome_document(self.status, &self.message)
        }
    }
    /// Canonical JSON array of outbound declarations (`[]` when none), §3.3.1.
    pub fn outbound_json(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.push(b'[');
        for (i, item) in self.outbound_requests.iter().enumerate() {
            if i > 0 { out.push(b','); }
            out.extend_from_slice(item);
        }
        out.push(b']');
        out
    }
    /// Minimal binary attested output (§3.3.1):
    /// `u64be(steps_used) || u64be(outbound_len) || outbound_bytes || result_bytes`.
    pub fn attested_output(&self) -> Vec<u8> {
        let outbound = self.outbound_json();
        let result = self.outcome_bytes();
        let mut out = Vec::with_capacity(16 + outbound.len() + result.len());
        out.extend_from_slice(&self.steps_used.to_be_bytes());
        out.extend_from_slice(&(outbound.len() as u64).to_be_bytes());
        out.extend_from_slice(&outbound);
        out.extend_from_slice(&result);
        out
    }
    pub fn finish(&self) -> Outcome {
        Outcome {
            status: self.status,
            exit_code: self.status.exit_code(),
            steps_used: self.steps_used,
            cycles_used: self.cycles_used,
            output: self.outcome_bytes(),
        }
    }
}

// ---------------------------------------------------------------------------
// RT-2 — I/O, slots, JSON-shaped slot arguments
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StringRef {
    pub ptr: u64,
    pub len: u32,
}

/// JSON-shaped slot argument. Strings are runtime-memory references (`StringRef`).
#[derive(Clone, Debug, PartialEq)]
pub enum SlotArg {
    Null,
    Bool(bool),
    Number(f64),
    Str(StringRef),
    Array(Vec<SlotArg>),
    Object(Vec<(Vec<u8>, SlotArg)>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotReturn {
    Undefined,
    Str(StringRef),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotError {
    UnknownSlot,
    ArgNotJsonShaped,
    AllocationFailed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotName { OutputWrite, CryptoSha256, OutboundRequest }

impl SlotName {
    pub fn from_literal(name: &str) -> Option<SlotName> {
        match name {
            "output.write" => Some(SlotName::OutputWrite),
            "crypto.sha256" => Some(SlotName::CryptoSha256),
            "outbound.request" => Some(SlotName::OutboundRequest),
            _ => None,
        }
    }
}

impl Runtime {
    /// Allocate a runtime string `[u32 LE byte length][UTF-8 bytes]` in memory64.
    pub fn alloc_string(&mut self, bytes: &[u8]) -> Result<StringRef, ()> {
        let len = u32::try_from(bytes.len()).map_err(|_| {
            self.halt_internal(Status::MemoryLimit, MSG_ALLOC_SIZE_OVERFLOW);
        })?;
        let ptr = self.allocate(4 + bytes.len() as u64, 8)?;
        let mut hdr = [0u8; 4];
        hdr.copy_from_slice(&len.to_le_bytes());
        self.memory.write_bytes(ptr, &hdr).map_err(|_| {
            self.halt_internal(Status::InternalFault, MSG_INTERNAL_FAULT);
        })?;
        self.memory.write_bytes(ptr + 4, bytes).map_err(|_| {
            self.halt_internal(Status::InternalFault, MSG_INTERNAL_FAULT);
        })?;
        Ok(StringRef { ptr, len })
    }

    pub fn read_string(&self, s: StringRef) -> Result<Vec<u8>, MemoryError> {
        let hdr = self.memory.read_bytes(s.ptr, 4)?;
        let len = u32::from_le_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]);
        self.memory.read_bytes(s.ptr + 4, u64::from(len))
    }

    /// `readInput(): string` — copy step-0 input bytes into runtime memory.
    pub fn read_input(&mut self) -> Result<StringRef, ()> {
        let bytes = self.step0.input().to_vec();
        self.alloc_string(&bytes)
    }

    /// `__seed(): string` — 64 lowercase hex chars, raw and idempotent.
    pub fn __seed(&mut self) -> Result<StringRef, ()> {
        let hex = self.step0.seed_hex();
        self.alloc_string(hex.as_bytes())
    }

    /// Direct commit slot.
    pub fn output_write(&mut self, s: StringRef) -> Result<(), SlotError> {
        let bytes = self.read_string(s).map_err(|_| SlotError::ArgNotJsonShaped)?;
        if core::str::from_utf8(&bytes).is_err() {
            return self.arg_not_shaped();
        }
        self.append_output(&bytes);
        Ok(())
    }

    /// Pure digest slot; returns runtime-memory string of 64 lowercase hex chars.
    pub fn crypto_sha256(&mut self, s: StringRef) -> Result<StringRef, SlotError> {
        let bytes = self.read_string(s).map_err(|_| SlotError::ArgNotJsonShaped)?;
        let hex = sha256::sha256_hex(&bytes);
        self.alloc_string(&hex).map_err(|_| SlotError::AllocationFailed)
    }

    fn arg_not_shaped<T>(&mut self) -> Result<T, SlotError> {
        self.halt(Status::Uncaught, MSG_R17);
        Err(SlotError::ArgNotJsonShaped)
    }

    fn json_shape_ok(&self, arg: &SlotArg, depth: usize) -> bool {
        if depth > 64 { return false; }
        match arg {
            SlotArg::Null | SlotArg::Bool(_) => true,
            SlotArg::Number(n) => n.is_finite(),
            SlotArg::Str(s) => {
                let Ok(bytes) = self.read_string(*s) else { return false; };
                core::str::from_utf8(&bytes).is_ok()
            }
            SlotArg::Array(xs) => xs.iter().all(|x| self.json_shape_ok(x, depth + 1)),
            SlotArg::Object(ps) => ps.iter().all(|(k, v)| {
                core::str::from_utf8(k).is_ok() && self.json_shape_ok(v, depth + 1)
            }),
        }
    }

    fn json_number(n: f64, out: &mut String) {
        if n == 0.0 { out.push('0'); return; }
        let neg = n < 0.0;
        let x = if neg { -n } else { n };
        if x.is_finite() && x <= 9_007_199_254_740_992.0 {
            let ip = x as u64;
            if (ip as f64) == x {
                if neg { out.push('-'); }
                let mut digits = [0u8; 20];
                let mut k = 0usize;
                let mut v = ip;
                while v > 0 {
                    digits[k] = b'0' + (v % 10) as u8;
                    v /= 10;
                    k += 1;
                }
                for i in (0..k).rev() { out.push(digits[i] as char); }
                return;
            }
        }
        out.push_str(&crate::math::number_to_string_bits(n.to_bits()));
    }

    fn json_write(&self, arg: &SlotArg, out: &mut String, depth: usize) -> bool {
        if depth > 64 { return false; }
        match arg {
            SlotArg::Null => out.push_str("null"),
            SlotArg::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            SlotArg::Number(n) => { if !n.is_finite() { return false; } Self::json_number(*n, out); },
            SlotArg::Str(s) => {
                let Ok(bytes) = self.read_string(*s) else { return false; };
                let Ok(text) = core::str::from_utf8(&bytes) else { return false; };
                push_json_string(out, text);
            }
            SlotArg::Array(xs) => {
                out.push('[');
                for (i, x) in xs.iter().enumerate() {
                    if i > 0 { out.push(','); }
                    if !self.json_write(x, out, depth + 1) { return false; }
                }
                out.push(']');
            }
            SlotArg::Object(ps) => {
                // canonical OwnPropertyKeys order: integer-like keys ascending,
                // then remaining keys in creation order.
                let mut order: Vec<usize> = (0..ps.len()).collect();
                let is_int_key = |k: &[u8]| -> Option<u64> {
                    let s = core::str::from_utf8(k).ok()?;
                    if s.is_empty() || (s.len() > 1 && s.starts_with('0')) { return None; }
                    if !s.bytes().all(|b| b.is_ascii_digit()) { return None; }
                    let n: u64 = s.parse().ok()?;
                    (n <= 0xffff_fffe).then_some(n)
                };
                order.sort_by(|&a, &b| {
                    let ka = is_int_key(&ps[a].0);
                    let kb = is_int_key(&ps[b].0);
                    match (ka, kb) {
                        (Some(x), Some(y)) => x.cmp(&y),
                        (Some(_), None) => core::cmp::Ordering::Less,
                        (None, Some(_)) => core::cmp::Ordering::Greater,
                        (None, None) => Ordering::Equal,
                    }
                });
                out.push('{');
                for (i, &idx) in order.iter().enumerate() {
                    if i > 0 { out.push(','); }
                    let (k, v) = &ps[idx];
                    let Ok(ks) = core::str::from_utf8(k) else { return false; };
                    push_json_string(out, ks);
                    out.push(':');
                    if !self.json_write(v, out, depth + 1) { return false; }
                }
                out.push('}');
            }
        }
        true
    }

    /// F-20 lightweight slot helpers (same JSON-shape/R-17 checks as the
    /// literal slot table) so the production ABI need not retain the generic
    /// canonical-JSON serializer machinery.
    pub fn output_write_checked(&mut self, s: StringRef) -> Result<(), SlotError> {
        if !self.json_shape_ok(&SlotArg::Str(s), 0) { return self.arg_not_shaped(); }
        self.output_write(s)
    }

    pub fn crypto_sha256_checked(&mut self, s: StringRef) -> Result<StringRef, SlotError> {
        if !self.json_shape_ok(&SlotArg::Str(s), 0) { return self.arg_not_shaped(); }
        self.crypto_sha256(s)
    }

    /// Declaration slot: validate JSON-shaped arg (object per slot table),
    /// serialize canonically, and append in call order.
    pub fn outbound_request(&mut self, arg: &SlotArg) -> Result<(), SlotError> {
        if !self.json_shape_ok(arg, 0) { return self.arg_not_shaped(); }
        if !matches!(arg, SlotArg::Object(_)) { return self.arg_not_shaped(); }
        let mut s = String::new();
        if !self.json_write(arg, &mut s, 0) { return self.arg_not_shaped(); }
        self.outbound_requests.push(s.into_bytes());
        Ok(())
    }

    /// F-20b: validate a parsed outbound argument and store the already
    /// canonical JSON bytes from lowering (one serialization pass).  Shape,
    /// size/depth and R-17 behavior are unchanged.
    pub fn outbound_request_canonical(&mut self, arg: &SlotArg, canonical: &[u8]) -> Result<(), SlotError> {
        if !self.json_shape_ok(arg, 0) { return self.arg_not_shaped(); }
        if !matches!(arg, SlotArg::Object(_)) { return self.arg_not_shaped(); }
        self.outbound_requests.push(canonical.to_vec());
        Ok(())
    }

    pub fn outbound_requests(&self) -> &[Vec<u8>] { &self.outbound_requests }

    /// Literal-only `__call` dispatch against the closed three-slot table.
    pub fn call_literal(&mut self, slot: SlotName, args: &[SlotArg]) -> Result<SlotReturn, SlotError> {
        if self.halted { return Err(SlotError::ArgNotJsonShaped); }
        if !args.iter().all(|a| self.json_shape_ok(a, 0)) {
            return self.arg_not_shaped();
        }
        if args.len() != 1 { return self.arg_not_shaped(); }
        match slot {
            SlotName::OutputWrite => {
                let SlotArg::Str(s) = args[0] else { return self.arg_not_shaped(); };
                self.output_write(s)?;
                Ok(SlotReturn::Undefined)
            }
            SlotName::CryptoSha256 => {
                let SlotArg::Str(s) = args[0] else { return self.arg_not_shaped(); };
                Ok(SlotReturn::Str(self.crypto_sha256(s)?))
            }
            SlotName::OutboundRequest => {
                self.outbound_request(&args[0])?;
                Ok(SlotReturn::Undefined)
            }
        }
    }

    /// Resolve a literal slot name against the closed table then dispatch.
    /// Non-listed names are the compile-time JS-B19 reject (`UnknownSlot`).
    pub fn call_slot_literal(&mut self, name: &str, args: &[SlotArg]) -> Result<SlotReturn, SlotError> {
        let Some(slot) = SlotName::from_literal(name) else { return Err(SlotError::UnknownSlot); };
        self.call_literal(slot, args)
    }
}

/// Convenience runtime entry matching the artifact-side entry symbol.
pub fn runtime_entry(input_region: &[u8]) -> Result<Runtime, EntryError> {
    Runtime::enter(input_region)
}
