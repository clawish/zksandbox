//! The prover (spec §11.5): execution, then commit -> Virtual Spartan
//! -> register Twist -> RAM Twist (final memory) -> shift router ->
//! store router -> bytecode Shout -> Mosaic batching -> ring switching
//! -> Ligerito (or the test-only transparent mock). Mirrors the prover
//! side of `reference/zksref/protocol.py`; the proof type is
//! `zks_format::Proof`.

use std::collections::BTreeMap;
use std::fmt;

use zks_circuit::circuit as cpu;
use zks_elf::{AbiError, encode_region, extract_output};
use zks_format::{PcsMode, PcsProof, Proof, PublicInstance, VerifyingKey};
use zks_isa::bytecode::{TraceRecord, VirtualMachine};
use zks_isa::riscv::Trap;
use zks_memcheck::onehot::AddrComps;
use zks_memcheck::paged::{self, M0Source};
use zks_memcheck::shout::shout_prove_with;
use zks_memcheck::twist::{self as tw, FinalMem, TwistClaims};
use zks_mosaic::{batch_prove_packed, batch_prove_packed_source, place_in_g_packed};
use zks_pcs::pcs::BitPCS;
use zks_router as rt;
use zks_spartan::SegmentKind;
use zks_spartan::spartan::{CrossStep, segment_table_packed};
use zks_sumcheck::{PackedBits, VerificationError};
use zks_transcript::Transcript;

use crate::compact_pages::CompactWitness;
use crate::common::{
    LABEL, absorb_commitment, absorb_statement, m0_words, mosaic_claims, same_point,
    seg_claims, transparent_root_packed,
};
use crate::keygen::{Derived, KeyError, WORD_BITS};
use crate::witness_rows::{DenseWitnessRows, PagedWitnessRows, WitnessRows};

/// Internal host-side trace storage guard (not a guest meter and not a user
/// run input). Host-side `(A,T)` memory admission is separate (F-27.3).
const TRACE_STORAGE_GUARD: usize = 1 << 26;

/// F-48e.3: `m0_list` (2^A u64 words) storage chosen by the F-48e.2 partition.
/// `Pinned` keeps the dense `Vec<u64>` resident (its size is the pinned random
/// window); `AddressSorted` stores it in a bounded `PagedTable<u64>` and all
/// accesses are reordered by ascending key so there is no random-read thrash.
enum M0Storage {
    Pinned(Vec<u64>),
    /// Owned sorted `m0_list` table in the shared store; dropped (and its
    /// backing file released) at the end of the RAM-twist phase.
    Paged(zks_paged::PagedTable<u64>),
}

impl M0Storage {
    fn as_source(&self) -> M0Source<'_> {
        match self {
            M0Storage::Pinned(v) => M0Source::Slice(v),
            M0Storage::Paged(t) => M0Source::Paged(t),
        }
    }
}

/// F-48e.4: `w` (the packed CPU witness) is streamed into the proof's own
/// `BlockStore` when paging is active, so the dense `Vec<PackedBits>` is never
/// materialized on the A>=24 path.
enum WitnessSource {
    Dense(Vec<PackedBits>),
    Paged(PagedWitnessRows),
}

impl WitnessSource {
    fn dense(&self) -> Option<&[PackedBits]> {
        match self {
            WitnessSource::Dense(v) => Some(v),
            WitnessSource::Paged(_) => None,
        }
    }
}

impl WitnessRows for WitnessSource {
    fn num_rows(&self) -> usize {
        match self {
            WitnessSource::Dense(v) => DenseWitnessRows(v).num_rows(),
            WitnessSource::Paged(p) => p.num_rows(),
        }
    }
    fn row_bits(&self) -> usize {
        match self {
            WitnessSource::Dense(v) => DenseWitnessRows(v).row_bits(),
            WitnessSource::Paged(p) => p.row_bits(),
        }
    }
    fn row_words_len(&self) -> usize {
        match self {
            WitnessSource::Dense(v) => DenseWitnessRows(v).row_words_len(),
            WitnessSource::Paged(p) => p.row_words_len(),
        }
    }
    fn load_row_words(&self, u: usize, out: &mut [u64]) {
        match self {
            WitnessSource::Dense(v) => DenseWitnessRows(v).load_row_words(u, out),
            WitnessSource::Paged(p) => p.load_row_words(u, out),
        }
    }
    fn row_bit(&self, u: usize, i: usize) -> bool {
        match self {
            WitnessSource::Dense(v) => DenseWitnessRows(v).row_bit(u, i),
            WitnessSource::Paged(p) => p.row_bit(u, i),
        }
    }
}

fn make_m0_storage(
    ram_a: usize,
    m0: &BTreeMap<usize, u64>,
    paging: Option<&paged::PagingPlan>,
) -> M0Storage {
    if let Some(plan) = paging.filter(|p| p.partition.a == ram_a as u32) {
        if let Some(table) = paged::build_sorted_m0(plan, ram_a as u32, m0) {
            return M0Storage::Paged(table);
        }
    }
    // Zero-initialize the pinned 2^A Vec and write only the sparse `m0`
    // entries (avoids 2^A BTreeMap lookups; identical values).
    let mut pinned = vec![0u64; 1usize << ram_a];
    for (&k, &w) in m0 {
        if k < pinned.len() {
            pinned[k] = w;
        }
    }
    M0Storage::Pinned(pinned)
}

/// F-48e.4: packed committed witness `G`, either the dense fallback
/// (A<24 / no plan / test-disable) or streamed into the proof's own paged
/// store (no flat `PackedBits` allocation).
enum ProverBits {
    Dense(PackedBits),
    Paged(crate::gbits::PagedBits),
}

impl ProverBits {
    fn bit(&self, idx: usize) -> bool {
        match self {
            ProverBits::Dense(bits) => bits.bit(idx),
            ProverBits::Paged(bits) => bits.bit(idx),
        }
    }
    fn to_bools(&self) -> Vec<bool> {
        match self {
            ProverBits::Dense(bits) => bits.to_bools(),
            ProverBits::Paged(bits) => bits.to_bools(),
        }
    }
    fn transparent_root(&self, vk: &VerifyingKey) -> Vec<u8> {
        match self {
            ProverBits::Dense(bits) => transparent_root_packed(vk, bits),
            ProverBits::Paged(bits) => bits.transparent_root(vk),
        }
    }
}

/// A test-only trace mutator (Python `hooks={"trace": fn}`).
pub type TraceHook<'a> = dyn FnMut(&mut Vec<TraceRecord>) + 'a;

/// A prover-side failure (Python raises `ValueError`/`AbiError`/`Trap`
/// or a sub-protocol assert; asserts that indicate a programming error
/// in a sub-crate still panic there, as in the other `zks-*` crates).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProverError {
    /// v1 has no private input (Python `ValueError`).
    PrivateInputNotSupported,
    /// Key derivation failed.
    Key(KeyError),
    /// ABI failure (input too large, non-canonical output region...).
    Abi(AbiError),
    /// Execution trapped.
    Trap(Trap),
    /// An internal claim was inconsistent (should not happen for an
    /// honestly executed trace).
    Verification(VerificationError),
    /// Internal error with a static message.
    Internal(&'static str),
}

impl fmt::Display for ProverError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ProverError::PrivateInputNotSupported => {
                f.write_str("v1 has no private input: the input is public (spec 14.1)")
            }
            ProverError::Key(e) => write!(f, "{e}"),
            ProverError::Abi(e) => write!(f, "{e}"),
            ProverError::Trap(e) => write!(f, "{e}"),
            ProverError::Verification(e) => write!(f, "{e}"),
            ProverError::Internal(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for ProverError {}

impl From<KeyError> for ProverError {
    fn from(e: KeyError) -> ProverError {
        ProverError::Key(e)
    }
}

impl From<AbiError> for ProverError {
    fn from(e: AbiError) -> ProverError {
        ProverError::Abi(e)
    }
}

impl From<Trap> for ProverError {
    fn from(e: Trap) -> ProverError {
        ProverError::Trap(e)
    }
}

impl From<VerificationError> for ProverError {
    fn from(e: VerificationError) -> ProverError {
        ProverError::Verification(e)
    }
}

/// One execution (Python `protocol.Execution`).
#[derive(Clone, Debug)]
pub struct Execution {
    /// The public instance `(T, input, output, exit_code)`.
    pub instance: PublicInstance,
    /// The padded trace, `T` cycles (last one `HALTED`).
    pub trace: Vec<TraceRecord>,
    /// Value of `a0` at `HALT`.
    pub exit_code: u64,
    /// Initial memory `M_0` (sparse).
    pub m0: BTreeMap<usize, u64>,
}

/// Execute the vk's program on `public_input`: build `M_0`, run the
/// virtual machine to `HALT` plus padding, extract the output
/// (Python `execute`). Derives from `vk` internally; use
/// [`execute_with_derived`] to reuse a [`Derived`].
///
/// # Errors
/// Returns [`ProverError`] if `M_0` cannot be built, execution traps
/// or exceeds the internal trace storage guard, or the output region is
/// non-canonical (no proof exists then).
pub fn execute(vk: &VerifyingKey, public_input: &[u8]) -> Result<Execution, ProverError> {
    execute_with_derived(&Derived::new(vk), public_input)
}

/// [`execute`] against a prebuilt [`Derived`].
///
/// # Errors
/// As [`execute`].
pub fn execute_with_derived(
    derived: &Derived,
    public_input: &[u8],
) -> Result<Execution, ProverError> {
    let vk = &derived.vk;
    let m0 = m0_words(vk, public_input)?;
    let mut vm = VirtualMachine::new(derived.program.clone(), &m0, vk.abi.ram_log_words);
    let res = vm.run_padded_with_min(TRACE_STORAGE_GUARD, derived.cpu_params.cycles())?;
    let output = extract_output(&res.ram, &vk.abi)?;
    let t = res.trace.len() as u64;
    Ok(Execution {
        instance: PublicInstance {
            t,
            input: public_input.to_vec(),
            output,
            exit_code: res.exit_code,
        },
        trace: res.trace,
        exit_code: res.exit_code,
        m0,
    })
}

/// Prove, returning just the proof (Python `protocol.prove`).
/// A private input is rejected: v1's input is public (§14.1).
///
/// # Errors
/// As [`prove_instance`], plus
/// [`ProverError::PrivateInputNotSupported`] if `private_input` is
/// `Some`.
pub fn prove(
    vk: &VerifyingKey,
    public_input: &[u8],
    private_input: Option<&[u8]>,
) -> Result<Proof, ProverError> {
    Ok(prove_instance_inner(vk, public_input, private_input, None)?.1)
}

/// Prove, returning `(public instance, proof)` (Python
/// `protocol.prove_instance` without hooks).
///
/// # Errors
/// Returns [`ProverError`] on execution failure, a non-canonical
/// output region, or an inconsistent internal claim.
pub fn prove_instance(
    vk: &VerifyingKey,
    public_input: &[u8],
    private_input: Option<&[u8]>,
) -> Result<(PublicInstance, Proof), ProverError> {
    prove_instance_inner(vk, public_input, private_input, None)
}

/// [`prove_instance`] with a test-only trace mutator (Python
/// `hooks={"trace": fn}`, a cheating prover): the hook runs on the
/// execution trace before witness generation and the Spartan
/// satisfiability check is skipped.
///
/// # Errors
/// As [`prove_instance`].
pub fn prove_instance_with_trace_hook(
    vk: &VerifyingKey,
    public_input: &[u8],
    hook: &mut TraceHook<'_>,
) -> Result<(PublicInstance, Proof), ProverError> {
    prove_instance_inner(vk, public_input, None, Some(hook))
}

fn prove_instance_inner(
    vk: &VerifyingKey,
    public_input: &[u8],
    private_input: Option<&[u8]>,
    mut hook: Option<&mut TraceHook<'_>>,
) -> Result<(PublicInstance, Proof), ProverError> {
    if private_input.is_some() {
        return Err(ProverError::PrivateInputNotSupported);
    }
    let mut derived = Derived::new(vk);
    let ex = execute_with_derived(&derived, public_input)?;
    crate::memtrace::mark("execute");
    prove_execution_impl(&mut derived, StagedExecution::from_execution(ex), &mut hook)
}

/// Prove an already-obtained [`Execution`] (the body of
/// `prove_instance` after `execute`). Exposed so tests (and the
/// cheating-prover hook) can mutate the trace between the phases,
/// exactly as Python's `hooks` do.
///
/// # Errors
/// Returns [`ProverError`] on an inconsistent internal claim or a
/// PCS/derivation failure.
pub fn prove_execution(
    derived: &Derived,
    ex: Execution,
    hook: &mut Option<&mut TraceHook<'_>>,
) -> Result<(PublicInstance, Proof), ProverError> {
    // Backward-compatible borrowed API: the owned path in `zks-sdk` avoids
    // this clone and releases `Derived`/`Execution` fields after last use.
    let mut owned = clone_derived(derived);
    prove_execution_impl(&mut owned, StagedExecution::from_execution(ex), hook)
}

/// Field-wise clone of `Derived` (the verifier-shared struct has no `Clone`);
/// only used by the backward-compatible borrowed [`prove_execution`] API.
fn clone_derived(d: &Derived) -> Derived {
    Derived {
        vk: d.vk.clone(),
        cpu_params: d.cpu_params,
        program: d.program.clone(),
        rom: d.rom.clone(),
        n_rom: d.n_rom,
        rom_a: d.rom_a,
        rom_d: d.rom_d,
        ram_a: d.ram_a,
        ram_d: d.ram_d,
        segments: d.segments.clone(),
        seg_names: d.seg_names.clone(),
        seg_id: d.seg_id.clone(),
        nu: d.nu,
        rho: d.rho,
        rels: d.rels.clone(),
        spartan_segments: d.spartan_segments.clone(),
        r_sh: d.r_sh.clone(),
        r_st: d.r_st.clone(),
        mm: d.mm.clone(),
        rom_fields: d.rom_fields.clone(),
    }
}

/// Owned variant of [`prove_execution`] used by the SDK prover path: takes
/// `Derived` by value so large fields can be released at their last use
/// instead of staying resident through PCS opening. Proof bytes are unchanged.
///
/// # Errors
/// As [`prove_execution`].
/// An execution whose trace is either staged in the proof's single shared
/// `BlockStore` (paged path) or held dense (fallback / test hooks).
pub struct StagedExecution {
    pub instance: PublicInstance,
    pub exit_code: u64,
    pub m0: BTreeMap<usize, u64>,
    pub(crate) dense_trace: Option<Vec<TraceRecord>>,
    pub(crate) paged_trace: Option<crate::paged_trace::PagedTrace>,
    pub(crate) paged_rom: Option<crate::paged_rom::PagedRom>,
    pub(crate) paged_rels: Option<crate::paged_rels::PagedRels>,
}

impl StagedExecution {
    pub(crate) fn from_execution(ex: Execution) -> Self {
        Self {
            instance: ex.instance,
            exit_code: ex.exit_code,
            m0: ex.m0,
            dense_trace: Some(ex.trace),
            paged_trace: None,
            paged_rom: None,
            paged_rels: None,
        }
    }
}

pub fn prove_execution_owned(
    mut derived: Derived,
    ex: Execution,
    hook: &mut Option<&mut TraceHook<'_>>,
) -> Result<(PublicInstance, Proof), ProverError> {
    prove_execution_impl(&mut derived, StagedExecution::from_execution(ex), hook)
}

/// Prove from a staged execution (streamed VM trace + staged ROM/rels).
/// Dense fallback and test hooks keep the original behavior unchanged.
pub fn prove_execution_staged(
    mut derived: Derived,
    staged: StagedExecution,
    hook: &mut Option<&mut TraceHook<'_>>,
) -> Result<(PublicInstance, Proof), ProverError> {
    prove_execution_impl(&mut derived, staged, hook)
}

fn prove_execution_impl(
    derived: &mut Derived,
    staged: StagedExecution,
    hook: &mut Option<&mut TraceHook<'_>>,
) -> Result<(PublicInstance, Proof), ProverError> {
    // F-48e.4 slice-3e: `Derived.program.upc_of_pc` is never read by the
    // prover phases (the VM ran before this function; `public_inputs` reads
    // only `entry_upc`). Destructure `Execution` so its instance/trace/m0
    // can be released independently at their last use with no clones.
    drop(std::mem::take(&mut derived.program.upc_of_pc));
    // F-48e.4 slice-3g: `rom_fields` is only read by the bytecode Shout
    // plan builder (after G, commit, Spartan and both Twist phases).
    // Recompute it from `derived.rom` right before that builder instead of
    // carrying it from keygen through the peak phases.
    drop(std::mem::take(&mut derived.rom_fields));
    let StagedExecution {
        instance: inst,
        exit_code,
        m0,
        dense_trace: mut owned_trace,
        paged_trace,
        paged_rom: staged_rom,
        paged_rels: staged_rels,
    } = staged;
    let (pcs_mode, hasher, output_log_words) = (
        derived.vk.pcs,
        derived.vk.hasher(),
        derived.vk.abi.output_log_words,
    );
    let di = derived.instance(inst.t)?;
    let n = di.n;
    // Resolve the paging plan ONCE for this proof and pass its store/plan
    // explicitly to every paged phase; never re-read the process-global store
    // per phase (another proof with a different A may replace it concurrently).
    let paging = paged::plan(derived.ram_a as u32);
    // F-48e.4 slice-3g: stage `Derived.rom` (shared with `program.rom`) in
    // this proof's single shared store and release the dense Arc until the
    // bytecode Shout plan builder needs it. Dense fallback is untouched.
    let mut paged_rom = staged_rom.or_else(|| {
        paging.as_deref().map(|plan| {
            let staged = crate::paged_rom::PagedRom::from_rows(&plan.store, &derived.rom);
            drop(std::mem::take(&mut derived.rom));
            drop(std::mem::take(&mut derived.program.rom));
            staged
        })
    });
    let mut paged_rels = staged_rels.or_else(|| {
        paging.as_deref().map(|plan| {
            let staged = crate::paged_rels::PagedRels::from_rels(&plan.store, &derived.rels);
            drop(std::mem::take(&mut derived.rels));
            staged
        })
    });
    let unchecked = hook.is_some();
    if let Some(h) = hook.as_deref_mut() {
        if let Some(t) = owned_trace.as_mut() {
            h(t);
        }
    }
    // F-48e.4 slice-3h: on the paged path the dense `Vec<TraceRecord>` and its
    // per-record `Arc<Row>` heap never exist; `PagedTrace` was streamed
    // straight from the VM into this proof's shared store, and `PagedRom`
    // supplies rows on demand through a bounded `Arc<Row>` cache.
    let mut rom_cache = if paged_trace.is_some() {
        paged_rom
            .as_ref()
            .map(|rom| crate::paged_trace::RomRowCache::new(rom, 4096))
    } else {
        None
    };
    let trace = owned_trace.as_deref().unwrap_or(&[]);
    let public = cpu::public_inputs(&derived.program, exit_code);
    let w_source = if let (Some(plan), Some(pt)) = (paging.as_deref(), paged_trace.as_ref()) {
        let cache = rom_cache.as_mut().expect("paged ROM cache");
        WitnessSource::Paged(PagedWitnessRows::build_from_paged(
            &plan.store,
            pt,
            &mut |upc| cache.row(upc),
            &derived.cpu_params,
            exit_code,
        ))
    } else {
        WitnessSource::Dense(cpu::witness_packed(
            trace,
            &derived.cpu_params,
            Some(exit_code),
        ))
    };
    crate::memtrace::mark("witness");
    let ram_a = derived.ram_a;
    let m0_storage = make_m0_storage(ram_a, &m0, paging.as_deref());
    // `m0_storage` owns a copy (pinned Vec or sorted paged table); drop the
    // sparse VM map immediately.
    drop(m0);
    let m0_list = m0_storage.as_source();
    let mut compact = if let (Some(plan), Some(pt)) = (paging.as_deref(), paged_trace.as_ref()) {
        // F-48e.4 slice-3f/3h: stream compact witnesses straight into this proof's
        // single shared store in bounded chunks; no dense O(T) compact witness
        // vector is materialized or retained across phases.
        let cache = rom_cache.as_mut().expect("paged ROM cache");
        CompactWitness::Paged(crate::compact_pages::PagedCompact::stream_from_paged(
            &plan.store,
            pt,
            &mut |upc| cache.row(upc),
            &m0_list,
            &di.reg,
            &di.ram,
            derived.rom_a,
            derived.rom_d,
        ))
    } else {
        let reg_wit = tw::build_witness_lean(
            &di.reg,
            &[0u64; 64],
            vec![
                trace.iter().map(|r| u32::from(r.rs1)).collect(),
                trace.iter().map(|r| u32::from(r.rs2)).collect(),
            ],
            trace.iter().map(|r| u32::from(r.rd)).collect(),
            &trace.iter().map(|r| r.rd_val).collect::<Vec<_>>(),
        );
        let ridx: Vec<u32> = trace.iter().map(|r| r.ram_idx).collect();
        let ram_wit = tw::build_witness_lean_paged(
            &di.ram,
            &m0_list,
            vec![ridx.clone()],
            ridx,
            &trace.iter().map(|r| r.ram_new()).collect::<Vec<_>>(),
        );
        let sh_comps = AddrComps::from_addrs(
            trace.iter().map(|r| r.upc).collect(),
            derived.rom_a,
            derived.rom_d,
        );
        // Compact router witnesses (words and selector bytes per cycle).
        let sh_wit = rt::ShiftCompact {
            src: trace.iter().map(|r| r.shift_src()).collect(),
            amt: trace
                .iter()
                .map(|r| match (r.shift_amt(), r.shift_kind()) {
                    (Some(amt), Some(_)) => amt,
                    _ => rt::NO_ROUTE,
                })
                .collect(),
            kind: trace
                .iter()
                .map(|r| match (r.shift_amt(), r.shift_kind()) {
                    (Some(_), Some(kind)) => kind,
                    _ => rt::NO_ROUTE,
                })
                .collect(),
        };
        // The offset bits are the circuit's `off` segment, defined on
        // every cycle (not only on stores).
        let st_wit = rt::StoreCompact {
            old: trace.iter().map(|r| r.ram_old).collect(),
            src: trace.iter().map(|r| r.store_src()).collect(),
            width: trace
                .iter()
                .map(|r| r.store_width().unwrap_or(rt::NO_ROUTE))
                .collect(),
            off: trace.iter().map(|r| r.store_off()).collect(),
        };
        CompactWitness::from_dense(reg_wit, ram_wit, sh_comps, sh_wit, st_wit)
    };
    // Release any dense trace (fallback/hooks) and the bounded ROM-row cache
    // before G is built; `PagedRom` stays staged until the Shout plan builder.
    drop(owned_trace);
    drop(rom_cache);
    if let Some(pt) = paged_trace {
        pt.release();
    }
    crate::memtrace::mark("component witnesses");

    let g = compact.with_g_inputs(|reg_wit, ram_wit, sh_comps| {
    if let Some(plan) = paging.as_deref() {
            // Stream the committed witness bits directly from the compact witnesses
            // into this proof's shared bounded store (no flat `PackedBits` g and no
            // per-segment temp tables). Sources remain compact and are not cloned;
            // later Spartan/Twist/Shout phases still consume them.
            let paged = crate::gbits::build_paged_g(
                &plan.store,
                &di.layout,
                &di.ids,
                &derived.spartan_segments,
                &w_source,
                reg_wit,
                ram_wit,
                sh_comps,
                di.reg.ell,
                di.ram.ell,
            );
            ProverBits::Paged(paged)
        } else {
            let w = w_source.dense().expect("dense g needs dense w");
            let mut g = PackedBits::zero(1usize << di.layout.ell);
            for (i, sg) in derived.spartan_segments.iter().enumerate() {
                if sg.kind == SegmentKind::Direct {
                    let seg_tab = segment_table_packed(w, sg);
                    place_in_g_packed(&mut g, &di.layout, i as i64, &seg_tab);
                }
            }
            for (x, comps) in [
                ("ra0", &reg_wit.ra[0]),
                ("ra1", &reg_wit.ra[1]),
                ("wa", &reg_wit.wa),
            ] {
                for i in 0..comps.d() {
                    let tab = comps.packed(i);
                    place_in_g_packed(
                        &mut g,
                        &di.layout,
                        di.ids[&format!("twist/reg/{x}/{}", i + 1)],
                        &tab,
                    );
                }
            }
            {
                let tab = reg_wit.inc_packed(di.reg.ell);
                place_in_g_packed(&mut g, &di.layout, di.ids["twist/reg/inc"], &tab);
            }
            for i in 0..ram_wit.ra[0].d() {
                let tab = ram_wit.ra[0].packed(i);
                place_in_g_packed(
                    &mut g,
                    &di.layout,
                    di.ids[&format!("twist/ram/ra0/{}", i + 1)],
                    &tab,
                );
            }
            {
                let tab = ram_wit.inc_packed(di.ram.ell);
                place_in_g_packed(&mut g, &di.layout, di.ids["twist/ram/inc"], &tab);
            }
            for i in 0..sh_comps.d() {
                let tab = sh_comps.packed(i);
                place_in_g_packed(
                    &mut g,
                    &di.layout,
                    di.ids[&format!("shout/bytecode/ra/{}", i + 1)],
                    &tab,
                );
            }
            ProverBits::Dense(g)
        }
    });
    crate::memtrace::mark("build G");

    // Step 1: statement, commitment.
    let mut tr = Transcript::new(LABEL, hasher);
    absorb_statement(&mut tr, &derived.vk, &inst);
    // `absorb_statement` computes `vk.digest()` (encode_vk) here; the code and
    // data images are never read again. Release them before the heavy phases.
    drop(std::mem::take(&mut derived.vk.code));
    drop(std::mem::take(&mut derived.vk.m0_program));
    let (pcs, pcs_state, root) = if pcs_mode == PcsMode::Transparent {
        let root = g.transparent_root(&derived.vk);
        absorb_commitment(&derived.vk, derived, &di, &root, &mut tr)?;
        (None, None, root)
    } else {
        let pcs = BitPCS::with_hasher(derived.ligerito_params(di.ell)?, hasher);
        let (cm, st) = match &g {
            ProverBits::Dense(bits) => pcs.commit_packed_with_store(None, bits, &mut tr),
            ProverBits::Paged(bits) => pcs.commit_packed_source_with_store(
                &paging.as_deref().expect("paged g needs paging plan").store,
                bits,
                &mut tr,
            ),
        };
        let root = cm.root.clone();
        (Some(pcs), Some(st), root)
    };
    crate::memtrace::mark("commit");

    // Step 2: Virtual Spartan.
    if let Some(staged) = paged_rels.as_ref() {
        derived.rels = staged.materialize();
    }
    let cross = CrossStep {
        in_id: derived.seg_id["S_in"],
        out_id: derived.seg_id["S_out"],
        init: cpu::init_vector(&public),
        fin: cpu::fin_vector(&public),
    };
    let (sp_proof, sp_claims) = match &w_source {
        WitnessSource::Dense(w) => zks_spartan::spartan::prove(
            &derived.rels,
            w,
            &[],
            &mut tr,
            b"vsp",
            None,
            Some(&derived.spartan_segments),
            Some(&cross),
            unchecked,
        ),
        WitnessSource::Paged(p) => zks_spartan::spartan::prove(
            &derived.rels,
            &p.row_handles(),
            &[],
            &mut tr,
            b"vsp",
            None,
            Some(&derived.spartan_segments),
            Some(&cross),
            unchecked,
        ),
    };
    drop(w_source);
    // `rels` and `spartan_segments` are only consumed by Virtual Spartan;
    // release before Twist/PCS.
    drop(std::mem::take(&mut derived.rels));
    if let Some(staged) = paged_rels.take() {
        staged.release();
    }
    drop(std::mem::take(&mut derived.spartan_segments));
    crate::memtrace::mark("spartan");
    let (virt, direct, xs) = seg_claims(derived, &sp_claims)?;

    // Step 3: register Twist.
    let (r_o, r_c) = same_point(&virt, &["v1", "v2", "rdv"], 6)?;
    let reg_wit = compact.reg_wit();
    let honest_bits = tw::addr_bit_claims(&di.reg, &reg_wit, &r_c);
    let reg_bits: Vec<_> = honest_bits.iter().flatten().copied().collect();
    let reg_claims = TwistClaims {
        r_o: r_o.clone(),
        r_c: r_c.clone(),
        rv: vec![virt["v1"].value, virt["v2"].value],
        wv: virt["rdv"].value,
        bits: honest_bits,
    };
    let (reg_proof, reg_out) = tw::twist_prove_with_plan(
        &di.reg,
        &[0u64; 64],
        &reg_wit,
        &reg_claims,
        &mut tr,
        b"twist/reg",
        None,
        false,
        paging.as_deref(),
    );
    drop(reg_wit);
    crate::memtrace::mark("register twist");

    // Step 4: RAM Twist with final memory; Inc claim at the Spartan point.
    let (r_or, r_cr) = same_point(&virt, &["rw", "ridx"], 6)?;
    let ram_wit = compact.ram_wit();
    let ram_bits: Vec<_> = ram_wit.ra[0].bit_evals(ram_a, &r_cr);
    let y0 = tw::word_mle_eval(&ram_wit.inc, &r_or, &r_cr);
    tr.absorb_k(b"twist/ram/incwv", y0);
    let ram_claims = TwistClaims {
        r_o: r_or.clone(),
        r_c: r_cr.clone(),
        rv: vec![virt["rw"].value],
        wv: virt["rw"].value + y0,
        bits: vec![ram_bits.clone(), ram_bits.clone()],
    };
    let o = output_log_words;
    let final_mem = FinalMem {
        m: o as usize,
        s_out: derived.mm.output_base >> o,
        words: encode_region(&inst.output, o)?,
    };
    let (ram_proof, ram_out) = tw::twist_prove_m0_with_plan(
        &di.ram,
        &m0_list,
        &ram_wit,
        &ram_claims,
        &mut tr,
        b"twist/ram",
        Some(&final_mem),
        false,
        paging.as_deref(),
    );
    drop((ram_wit, m0_storage));
    crate::memtrace::mark("ram twist");

    // Step 5: routers.
    let (r_oy, r_cy) = same_point(&virt, &["Y"], 6)?;
    let sh_wit = compact.sh_wit();
    let (sh_proof, sh_claims) = rt::shift_prove_compact(
        n,
        &sh_wit,
        &r_oy,
        &r_cy,
        virt["Y"].value,
        &mut tr,
        b"router/shift",
        WORD_BITS,
    );
    drop(sh_wit);
    let st_wit = compact.st_wit();
    let (st_proof, st_claims) = rt::store_prove_compact(
        n,
        &st_wit,
        &r_or,
        &r_cr,
        y0,
        &mut tr,
        b"router/store",
        WORD_BITS,
    );
    drop(st_wit);
    crate::memtrace::mark("routers");

    // Step 6: bytecode Shout.
    let sh_comps = compact.sh_comps();
    if let Some(staged) = paged_rom.as_ref() {
        derived.rom = std::sync::Arc::new(staged.materialize());
        derived.program.rom = derived.rom.clone();
    }
    derived.rom_fields = derived.rom.iter().map(cpu::rom_fields).collect();
    let plan = crate::shout_plan::build_shout_plan(
        derived,
        n,
        &virt,
        &reg_bits,
        &sh_claims,
        &st_claims[1],
        paging.as_deref(),
    )?;
    // Bytecode Shout was the last reader of the ROM and ROM field tables;
    // `derived.rom` and `derived.program.rom` share the same Arc, so release
    // all three now (before Shout sumcheck) instead of after it.
    drop(std::mem::take(&mut derived.rom_fields));
    drop(std::mem::take(&mut derived.rom));
    drop(std::mem::take(&mut derived.program.rom));
    if let Some(staged) = paged_rom.take() {
        staged.release();
    }
    let (shout_proof, shout_claims) = if let Some(p) = paging.as_deref() {
        zks_memcheck::shout::shout_prove_paged_with(
            &plan.params,
            &plan.table,
            &sh_comps,
            &plan.groups,
            &mut tr,
            b"shout/bytecode",
            &p.store,
        )
    } else {
        shout_prove_with(
            &plan.params,
            &plan.table,
            &sh_comps,
            &plan.groups,
            &mut tr,
            b"shout/bytecode",
        )
    };
    drop(sh_comps);
    drop(compact);
    drop(plan);
    if let Some(p) = paging.as_deref() {
        paged::log_stats(p);
    }
    crate::memtrace::mark("shout");

    // Step 7: Mosaic, ring switching, PCS.
    let mclaims = mosaic_claims(
        &di,
        &direct,
        &xs,
        &reg_out,
        &ram_out,
        &r_or,
        &r_cr,
        y0,
        &sh_claims,
        &st_claims,
        &shout_claims,
    );
    if std::env::var_os("ZKS_TRACE_LAYOUT").is_some() {
        eprintln!("ell {} claims {}", di.layout.ell, mclaims.len());
        for pl in &di.layout.placements {
            let off = usize::try_from(pl.offset).expect("layout offset fits usize on this target");
            let nnz = (0..1usize << pl.log_size)
                .filter(|&i| g.bit(off + i))
                .count();
            let nc = mclaims.iter().filter(|c| c.comp_id == pl.comp_id).count();
            eprintln!(
                "  comp {:>4} log {:>2} offset {:#x} claims {nc} nnz {nnz}",
                pl.comp_id, pl.log_size, pl.offset
            );
        }
    }
    let (batch, r_g, v_g) = match &g {
        ProverBits::Dense(bits) => batch_prove_packed(&di.layout, &mclaims, bits, &mut tr),
        ProverBits::Paged(bits) => {
            batch_prove_packed_source(&di.layout, &mclaims, bits, &mut tr)
        }
    };
    crate::memtrace::mark("mosaic batch");
    let pcs_proof = if pcs_mode == PcsMode::Transparent {
        PcsProof::Transparent(g.to_bools())
    } else {
        let pcs = pcs.expect("ligerito pcs built at commit");
        let st = pcs_state.expect("ligerito state from commit");
        let (y, (rs_proof, lig_proof)) = match &g {
            ProverBits::Dense(bits) => pcs.open_packed(st, bits, &r_g, &mut tr),
            ProverBits::Paged(bits) => pcs.open_packed_source(st, bits, &r_g, &mut tr),
        };
        if y != v_g {
            return Err(ProverError::Internal("internal error: G(r_G) != v_G"));
        }
        PcsProof::Ligerito(rs_proof, lig_proof)
    };
    crate::memtrace::mark("pcs open");

    Ok((
        inst,
        Proof {
            log_t: u8::try_from(n).expect("n <= 40"),
            root,
            spartan: sp_proof,
            reg_bits,
            reg: reg_proof,
            ram_bits,
            ram_inc_wv: y0,
            ram: ram_proof,
            shift: sh_proof,
            store: st_proof,
            shout: shout_proof,
            mosaic: batch,
            pcs_proof,
        },
    ))
}
