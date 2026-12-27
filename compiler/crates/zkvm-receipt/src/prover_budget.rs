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

// ---- F-48e.2: `[memory] ram` budget partition (Option C) ------------------
//
// `ram` is the target **total process resident** budget of a future fully
// paged prover (F-48e.4/.5), not just the `zks-paged::Config.cache_bytes`
// portion. Partition of `ram = X`:
//
//   X = fixed_floor + pinned_random_window + cache_streams
//   fixed_floor          = 16 MiB  (non-paged fixed/metadata overhead target;
//                                   also covers m0_list for A<=20)
//   pinned_random_window = 8 * 2^A bytes for A in 21..=28 under raw random
//                          access (m0_list is Vec<u64> of 2^A entries,
//                          engine/crates/zks-prover/src/prove.rs), 0 for A<=20
//                          or planned address-sorted/chunked access
//   cache_streams        = X - fixed_floor - pinned_random_window
//                        >= 64 MiB twist + 48 MiB witness/commit/PCS streams
//   twist_streams        = clamp(2/3 * cache_streams, 64 MiB, cache_streams - 48 MiB)
//   other_streams        = cache_streams - twist_streams
//
// At A=24 raw random access this gives a 256 MiB baseline
// (16 + 128 + 64 twist + 48 other), matching P-11; the recommended `ram` for
// larger padded traces grows 48 MiB per trace-log2 step above 2^16, so
// T=2^20 recommends 448 MiB. Profiles A>28 are outside the F-48e.2 model
// (refused explicitly rather than understated). Until F-48e.4/.5 the current
// F-48 manager is interim and `ram` is NOT advertised as a hard total RSS cap;
// these constants define the target partition used by admission checks and
// `zks doctor`.

pub const MIB: u64 = 1 << 20;
pub const FIXED_FLOOR_BYTES: u64 = 192 * MIB;
pub const M0_ELEM_BYTES: u64 = 8;
/// m0_list for A<=20 is <=8 MiB and folded into the fixed floor.
pub const M0_PINNED_MIN_A: u32 = 21;
/// Highest image profile modelled by the F-48e.2 partition (matches
/// `HostProverConfig::estimate_footprint_bytes`). A>28 is refused, not clamped.
pub const MAX_MODELLED_A: u32 = 28;
pub const M0_PINNED_WINDOW_A24_BYTES: u64 = (1u64 << 24) * M0_ELEM_BYTES; // 128 MiB
pub const MIN_TWIST_STREAM_BYTES: u64 = 32 * MIB;
pub const MIN_OTHER_STREAMS_BYTES: u64 = 32 * MIB;
pub const MIN_STREAM_BYTES: u64 = MIN_TWIST_STREAM_BYTES + MIN_OTHER_STREAMS_BYTES;
pub const BASELINE_RAM_BYTES: u64 = FIXED_FLOOR_BYTES + M0_PINNED_WINDOW_A24_BYTES + MIN_STREAM_BYTES;
pub const RECOMMENDED_T_LOG2_BASE: u32 = 16;
pub const RECOMMENDED_BYTES_PER_T_LOG2: u64 = 48 * MIB;

/// How the `m0_list` random-access working set is served.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RandomAccessMode {
    /// Raw random access to `m0_list` (needs a pinned `8 * 2^A` window; 128 MiB at A=24).
    Pinned,
    /// Planned address-sorted/chunked access (no pinned window required).
    /// Not available yet: F-48e.3 will choose it with measurements.
    AddressSorted,
}

/// Pinned random-access window required for image profile `a` under `mode`:
/// `8 * 2^A` bytes (`m0_list: Vec<u64>` of `2^A` entries) for A in 21..=28,
/// folded into `FIXED_FLOOR_BYTES` for A<=20, 0 for planned address-sorted
/// access. Returns `u64::MAX` for unsupported A>28 so callers refuse rather
/// than silently understate the window; `check_admission` reports an explicit
/// invalid-profile error for that case.
pub fn pinned_window_bytes(a: u32, mode: RandomAccessMode) -> u64 {
    if mode == RandomAccessMode::AddressSorted {
        return 0;
    }
    if a <= M0_PINNED_MIN_A.saturating_sub(1) {
        return 0;
    }
    if a > MAX_MODELLED_A {
        return u64::MAX;
    }
    // a in 21..=28: 8 * 2^A <= 2 GiB, fits u64 without overflow.
    (1u64 << a) * M0_ELEM_BYTES
}

/// Recommended target `ram` for padded trace length `t` (power of two) and
/// access `mode`. `a` must be <= `MAX_MODELLED_A`; unsupported profiles yield
/// `u64::MAX`. At A=24 pinned, T=2^16 -> 256 MiB and T=2^20 -> 448 MiB
/// (P-11 baseline and large-trace headroom); at A=28 pinned, T=2^16 -> 2176 MiB.
/// All additions saturate; a non-power-of-two `t` is a caller precondition
/// violation (debug-asserted) and deterministically treated as T=2^64.
pub fn recommended_ram_bytes(t: u64, a: u32, mode: RandomAccessMode) -> u64 {
    debug_assert!(t.is_power_of_two(), "recommended_ram_bytes requires power-of-two t");
    let pinned = pinned_window_bytes(a, mode);
    if pinned == u64::MAX {
        return u64::MAX;
    }
    let log2 = if t.is_power_of_two() { t.trailing_zeros() } else { 64 };
    let extra = (log2.saturating_sub(RECOMMENDED_T_LOG2_BASE) as u64)
        .saturating_mul(RECOMMENDED_BYTES_PER_T_LOG2);
    FIXED_FLOOR_BYTES
        .saturating_add(pinned)
        .saturating_add(MIN_STREAM_BYTES)
        .saturating_add(extra)
}

/// Concrete partition of a `[memory] ram = X` budget under `mode`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RamBudgetPartition {
    pub ram_bytes: u64,
    pub a: u32,
    pub mode: RandomAccessMode,
    pub fixed_floor_bytes: u64,
    pub pinned_window_bytes: u64,
    /// Total bounded `zks-paged::Config.cache_bytes` available for streams.
    pub cache_streams_bytes: u64,
    pub twist_streams_bytes: u64,
    pub other_streams_bytes: u64,
    pub min_ram_bytes: u64,
    pub fits: bool,
}

impl RamBudgetPartition {
    pub fn new(ram_bytes: u64, a: u32, mode: RandomAccessMode) -> Self {
        let pinned = pinned_window_bytes(a, mode);
        let unsupported = pinned == u64::MAX;
        let min_ram = FIXED_FLOOR_BYTES.saturating_add(pinned).saturating_add(MIN_STREAM_BYTES);
        let cache_streams = ram_bytes.saturating_sub(FIXED_FLOOR_BYTES.saturating_add(pinned));
        let fits = !unsupported && ram_bytes >= min_ram;
        let twist = if fits {
            let proportional = (cache_streams / 3).saturating_mul(2);
            proportional
                .max(MIN_TWIST_STREAM_BYTES)
                .min(cache_streams.saturating_sub(MIN_OTHER_STREAMS_BYTES))
        } else {
            0
        };
        RamBudgetPartition {
            ram_bytes,
            a,
            mode,
            fixed_floor_bytes: FIXED_FLOOR_BYTES,
            pinned_window_bytes: pinned,
            cache_streams_bytes: cache_streams,
            twist_streams_bytes: twist,
            other_streams_bytes: cache_streams.saturating_sub(twist),
            min_ram_bytes: min_ram,
            fits,
        }
    }

    /// Pre-proof RAM-partition check. Refusal is an out-of-model host failure
    /// with no proof/receipt; `scratch` is disk backing and cannot satisfy a
    /// pinned resident window or streaming cache. Invalid `t` or an
    /// unsupported profile is reported as an input-validation error, not a
    /// budget refusal. Address-sorted/chunked access is planned (F-48e.3) and
    /// not available yet.
    pub fn check_admission(&self, t: u64) -> Result<(), ProverGateError> {
        if t == 0 || !t.is_power_of_two() {
            return Err(ProverGateError::InvalidTrace(format!(
                "F-48e.2 ram budget partition admission requires a positive power-of-two padded T, got T={t}"
            )));
        }
        if self.a > MAX_MODELLED_A {
            return Err(ProverGateError::InvalidProfile {
                message: format!(
                    "image A={} is above the F-48e.2 ram budget model (A<= {}); use a smaller image profile",
                    self.a, MAX_MODELLED_A
                ),
            });
        }
        if self.fits {
            return Ok(());
        }
        let message = format!(
            "out-of-model host failure: [memory] ram partition too small before proving: ram={} bytes (A={}, padded T={}) < required {} bytes (fixed floor {} + pinned m0_list window {} + minimum streams {}); increase [memory] ram or reduce RAM needs; no proof and no receipt produced",
            self.ram_bytes, self.a, t, self.min_ram_bytes, self.fixed_floor_bytes,
            self.pinned_window_bytes, MIN_STREAM_BYTES,
        );
        Err(ProverGateError::OutOfModelHostFailure {
            a: self.a,
            t,
            estimated_bytes: self.min_ram_bytes,
            max_memory_bytes: self.ram_bytes,
            log: message,
        })
    }
}

// ---- F-48e.4 mode selection (appended: no line shift in wasm tree) --------

/// `Pinned` `m0_list` is only used when `ram` can also hold the non-paged
/// fixed floor, the pinned window and the shared cache with headroom (1 GiB).
/// Below this, `AddressSorted` keeps the 128 MiB `m0_list` in the bounded
/// shared store (one cache, no resident pinned window) on 256/448/512 MiB.
pub const PINNED_MODE_MIN_RAM_BYTES: u64 = 1 << 30;

/// Shared mode decision for admission (`zks-sdk`), paging plan
/// (`zks-memcheck::paged`) and `zks doctor`. Returns `RandomAccessMode::Pinned`
/// only at >= `PINNED_MODE_MIN_RAM_BYTES` where the pinned window fits;
/// otherwise `AddressSorted` (admission checks its separate partition).
pub fn effective_random_access_mode(a: u32, ram_bytes: u64) -> RandomAccessMode {
    let pinned = RamBudgetPartition::new(ram_bytes, a, RandomAccessMode::Pinned);
    if ram_bytes >= PINNED_MODE_MIN_RAM_BYTES && pinned.fits {
        RandomAccessMode::Pinned
    } else {
        RandomAccessMode::AddressSorted
    }
}

/// Logical paged scratch checklist (F-48e.5): the coexisting streams in the
/// one shared store. Cache residency is bounded by `cache_streams_bytes`, but
/// admission/doctor must not count only one stream. All figures are logical
/// upper bounds at padded `t = 2^log2_t` and image profile `a`.
pub fn logical_paged_scratch_bytes(a: u32, log2_t: u32) -> u64 {
    let log2_t = log2_t.clamp(6, 40);
    let a = a.min(MAX_MODELLED_A);
    let t = 1u64 << log2_t;
    // w-bits: q rows * 2048 u64 (q = t / 64), 8 bytes/word.
    let w_bits = (t / 64).saturating_mul(2048 * 8);
    // g-bits, PCS level-0 packed f: 1 << log2_t bits / 8 and 1 << a K words.
    // For A=24 and T=2^20: 256 MiB (w) + 128 MiB (g) + 256 MiB (f).
    let g_bits = t / 8;
    let pcs_f = (1u64 << a) * 16;
    // PCS Merkle layers are ~48 B/digest over 2^(a+1) leaves, bounded by
    // ~2x the leaf level; level >=1 stays small dense.
    let merkle = (1u64 << a) * 48 * 2;
    w_bits.saturating_add(g_bits).saturating_add(pcs_f).saturating_add(merkle)
}
