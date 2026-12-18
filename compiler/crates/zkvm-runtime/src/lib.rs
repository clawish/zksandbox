//! F-RT — deterministic runtime library (RT-1: entry, memory64 ABI, meters, status).
#![cfg_attr(not(test), no_std)]
extern crate alloc;

use alloc::string::String;
use alloc::vec::Vec;
use alloc::format;

pub mod cycle;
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
    artifact: Vec<u8>,
    input: Vec<u8>,
    seed: [u8; 32],
    step_limit: u64,
    run_memory_limit: u64,
    max_cycles: u64,
}

impl Step0 {
    /// Parse the normative u64be input-region layout at step 0. All bytes are
    /// copied out of `region`; the runtime never reads the input region again.
    pub fn parse(region: &[u8]) -> Result<Self, EntryError> {
        let mut pos = 0usize;
        let artifact_len = read_u64be(region, &mut pos).ok_or(EntryError::TruncatedArtifactLength)?;
        let remaining = (region.len() - pos) as u64;
        if artifact_len > remaining { return Err(EntryError::TruncatedArtifact); }
        let artifact_len = usize::try_from(artifact_len).map_err(|_| EntryError::SizeOverflow)?;
        let artifact = region[pos..pos + artifact_len].to_vec();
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
            artifact, input, seed,
            step_limit: limits[0],
            run_memory_limit: limits[1],
            max_cycles: limits[2],
        })
    }

    pub fn artifact(&self) -> &[u8] { &self.artifact }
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
}

impl Memory64 {
    pub fn new(limit: u64) -> Self {
        Memory64 { bytes: Vec::new(), limit, heap_ptr: HEAP_START }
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
        if start < self.bytes.len() {
            let avail = (self.bytes.len() - start).min(out.len());
            out[..avail].copy_from_slice(&self.bytes[start..start + avail]);
        }
        Ok(out)
    }
    pub fn write_bytes(&mut self, addr: u64, data: &[u8]) -> Result<(), MemoryError> {
        let (start, end) = self.range(addr, data.len() as u64)?;
        if self.bytes.len() < end { self.bytes.resize(end, 0); }
        self.bytes[start..end].copy_from_slice(data);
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
        })
    }
    pub fn step0(&self) -> &Step0 { &self.step0 }
    pub fn artifact(&self) -> &[u8] { self.step0.artifact() }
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

    fn halt_internal(&mut self, status: Status, message: &str) {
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

    /// Append program output bytes (used by output.write in RT-2).
    pub fn append_output(&mut self, bytes: &[u8]) {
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

/// Convenience runtime entry matching the artifact-side entry symbol.
pub fn runtime_entry(input_region: &[u8]) -> Result<Runtime, EntryError> {
    Runtime::enter(input_region)
}
