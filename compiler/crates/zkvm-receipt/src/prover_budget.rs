//! Host-side prover memory budget gate (spec/zksandbox §1.2, outside the receipt).
//!
//! The host memory pool (`ram + scratch` from the host `[memory]` config, or an
//! explicit SDK budget) is an operational capacity limit of the embedding host.
//! It is never committed in a receipt/claim tuple and produces no receipt or
//! status on refusal: refusal is an out-of-model host failure reported before
//! proving.
//!
//! Declared footprint model (recalibrated for F-48 after F-40 tenant
//! housekeeping; conservative against the post-F-40 A=24 measurements):
//!   base host/prover overhead        = 256 MiB
//!   dense 2^A RAM/ROM witness domain = 64 bytes per RAM word
//!   T-linear trace footprint         = 768 bytes per padded cycle
//! At A=24 the dense term is 1 GiB; T=2^20 adds 768 MiB, giving a ~2 GiB
//! estimate versus measured post-F-40 A=24 peaks of ~1.66 GiB manager live /
//! ~2.0 GiB in-memory RSS (credit-transfer: ~1.30 GiB live / ~1.41 GiB RSS).
//! This fits the default `ram=1g + scratch=2g` pool (3 GiB) for the T=2^20
//! credit-transfer-batch example while still refusing genuinely too-small
//! pools. `gate_prover` refuses `(A, T)` whose estimate exceeds the host pool.

use std::fmt;

pub const DEFAULT_BASE_BYTES: u64 = 256 * 1024 * 1024;
pub const DEFAULT_BYTES_PER_RAM_WORD: u64 = 64;
pub const DEFAULT_BYTES_PER_TRACE_CYCLE: u64 = 768;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FootprintModel {
    pub base_bytes: u64,
    pub bytes_per_ram_word: u64,
    pub bytes_per_trace_cycle: u64,
}

impl Default for FootprintModel {
    fn default() -> Self {
        FootprintModel {
            base_bytes: DEFAULT_BASE_BYTES,
            bytes_per_ram_word: DEFAULT_BYTES_PER_RAM_WORD,
            bytes_per_trace_cycle: DEFAULT_BYTES_PER_TRACE_CYCLE,
        }
    }
}

/// Host prover configuration. This type is deliberately not part of `Receipt`
/// or `ClaimTuple`: it is an operational host gate, not a committed value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HostProverConfig {
    pub max_memory_bytes: u64,
    pub model: FootprintModel,
}

impl HostProverConfig {
    pub fn new(max_memory_bytes: u64) -> Self {
        HostProverConfig { max_memory_bytes, model: FootprintModel::default() }
    }
    pub fn with_model(max_memory_bytes: u64, model: FootprintModel) -> Self {
        HostProverConfig { max_memory_bytes, model }
    }

    /// Conservative estimated peak prover footprint for image profile `a`
    /// (`backend.ram_log_words`) and padded trace length `t` (a power of two).
    pub fn estimate_footprint_bytes(&self, a: u32, t: u64) -> Result<u64, ProverGateError> {
        if !(3..=28).contains(&a) {
            return Err(ProverGateError::InvalidProfile {
                message: format!("backend.ram_log_words A={a} outside supported 3..=28"),
            });
        }
        if t == 0 || !t.is_power_of_two() {
            return Err(ProverGateError::InvalidTrace(format!("padded T={t} must be a power of two")));
        }
        let words = 1u128 << a;
        let dense = words
            .checked_mul(self.model.bytes_per_ram_word as u128)
            .ok_or_else(|| ProverGateError::InvalidProfile { message: "dense footprint overflow".into() })?;
        let trace = (t as u128)
            .checked_mul(self.model.bytes_per_trace_cycle as u128)
            .ok_or_else(|| ProverGateError::InvalidTrace("trace footprint overflow".into()))?;
        let total = dense
            .checked_add(trace)
            .and_then(|v| v.checked_add(self.model.base_bytes as u128))
            .ok_or_else(|| ProverGateError::InvalidTrace("total footprint overflow".into()))?;
        u64::try_from(total).map_err(|_| ProverGateError::InvalidTrace("footprint exceeds u64".into()))
    }

    /// Pre-proof gate. Returns admission metadata on success; on budget
    /// exhaustion returns an out-of-model host failure with an explicit log and
    /// no receipt/status.
    pub fn admit(&self, a: u32, t: u64) -> Result<ProverAdmission, ProverGateError> {
        let estimated = self.estimate_footprint_bytes(a, t)?;
        if estimated > self.max_memory_bytes {
            let message = format!(
                "out-of-model host failure: host prover memory budget exceeded before proving: image A={a}, padded T={t}, estimated footprint {estimated} bytes > budget {} bytes; no proof and no receipt produced",
                self.max_memory_bytes
            );
            return Err(ProverGateError::OutOfModelHostFailure {
                a,
                t,
                estimated_bytes: estimated,
                max_memory_bytes: self.max_memory_bytes,
                log: message,
            });
        }
        Ok(ProverAdmission {
            a,
            t,
            estimated_bytes: estimated,
            max_memory_bytes: self.max_memory_bytes,
        })
    }

    /// Largest padded trace length T (power of two, >= 64) that fits the host
    /// budget for image profile `a`; `None` when even the minimum T cannot fit.
    pub fn max_padded_trace(&self, a: u32) -> Option<u64> {
        let mut best = None;
        let mut t = 64u64;
        while let Ok(est) = self.estimate_footprint_bytes(a, t) {
            if est <= self.max_memory_bytes {
                best = Some(t);
            } else {
                break;
            }
            match t.checked_mul(2) {
                Some(next) => t = next,
                None => break,
            }
        }
        best
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProverAdmission {
    pub a: u32,
    pub t: u64,
    pub estimated_bytes: u64,
    #[allow(dead_code)]
    max_memory_bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProverGateError {
    InvalidProfile { message: String },
    InvalidTrace(String),
    OutOfModelHostFailure {
        a: u32,
        t: u64,
        estimated_bytes: u64,
        max_memory_bytes: u64,
        log: String,
    },
}

impl ProverGateError {
    /// True for the pre-proof host failure; such failures produce no receipt or
    /// status and are kept outside the protocol.
    pub fn is_out_of_model_host_failure(&self) -> bool {
        matches!(self, ProverGateError::OutOfModelHostFailure { .. })
    }
    /// Explicit host failure log line for an out-of-model refusal.
    pub fn failure_log(&self) -> String {
        match self {
            ProverGateError::OutOfModelHostFailure { log, .. } => log.clone(),
            ProverGateError::InvalidProfile { message } | ProverGateError::InvalidTrace(message) => {
                format!("out-of-model host failure: {message}")
            }
        }
    }
    /// A refused pre-proof run never has a receipt.
    pub fn receipt(&self) -> Option<()> { None }
}

impl fmt::Display for ProverGateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.failure_log())
    }
}
impl std::error::Error for ProverGateError {}

/// Convenience one-shot gate used by host callers/CLIs.
pub fn gate_prover(a: u32, t: u64, max_memory_bytes: u64) -> Result<ProverAdmission, ProverGateError> {
    HostProverConfig::new(max_memory_bytes).admit(a, t)
}
