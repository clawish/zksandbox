//! F-48e.4 slice-3f: compact prover witnesses staged in the proof's own paged
//! store and materialized only for the phase that consumes them.
//!
//! The five compact witness structures (`TwistWitness` for register and RAM
//! Twist, `AddrComps` for bytecode Shout, `ShiftCompact`, `StoreCompact`) are
//! O(T) in total (68.6 MiB at T=2^20), but each is consumed by only one or two
//! sequential phases. Keeping all of them dense from `component witnesses`
//! through `pcs open` inflates the entry live floor. `PagedCompact::stream_from_trace`
//! writes each underlying `Vec<u8/u32/u64>` straight from the trace into a
//! `PagedTable` of the single shared `BlockStore` (unlinked backing files,
//! bounded cache) in bounded chunks, then reloads only the structure needed by
//! the current phase. Dense fallback keeps the original builder unchanged.

use std::collections::HashMap;

use zks_isa::bytecode::TraceRecord;
use zks_memcheck::onehot::AddrComps;
use zks_memcheck::paged::{self, M0Source};
use zks_memcheck::twist::{TwistParams, TwistWitness};
use zks_paged::{BlockStore, PagedError, PagedTable};
use zks_router as rt;

const STREAM_CHUNK: usize = 1 << 14;

fn checked<T>(r: Result<T, PagedError>) -> T {
    r.unwrap_or_else(|e| {
        panic!(
            "out-of-model host failure: zks-paged compact witness operation failed: {e}; no proof and no receipt produced"
        )
    })
}

/// One compact witness `Vec<T>` staged in the proof's paged store.
struct PagedVec<T: Copy + Send + Sync + 'static> {
    table: PagedTable<T>,
}

impl<T: Copy + Default + Send + Sync + 'static> PagedVec<T> {
    fn new(store: &BlockStore, len: usize, tag: &str) -> Self {
        Self {
            table: checked(store.table(len, tag)),
        }
    }

    fn store_range(&self, start: usize, data: &[T]) {
        checked(self.table.store_range(start, data));
    }

    fn load(&self) -> Vec<T> {
        let mut out = vec![T::default(); self.table.len()];
        checked(self.table.load_range(0, &mut out));
        out
    }
}

/// All compact witness vectors of one proof, staged in its shared store.
pub(crate) struct PagedCompact {
    reg_ra: Vec<PagedVec<u32>>,
    reg_wa: PagedVec<u32>,
    reg_inc: PagedVec<u64>,
    ram_ra: Vec<PagedVec<u32>>,
    ram_wa: PagedVec<u32>,
    ram_inc: PagedVec<u64>,
    sh_addrs: PagedVec<u32>,
    sh_src: PagedVec<u64>,
    sh_amt: PagedVec<u8>,
    sh_kind: PagedVec<u8>,
    st_old: PagedVec<u64>,
    st_src: PagedVec<u64>,
    st_width: PagedVec<u8>,
    st_off: PagedVec<u8>,
    reg_a: usize,
    reg_d: usize,
    ram_a: usize,
    ram_d: usize,
    sh_a: usize,
    sh_d: usize,
}

impl PagedCompact {
    /// Stream every compact witness straight from a dense `trace` into `store`
    /// (dense-vs-paged equivalence tests); production uses `stream_from_paged`.
    /// The register/r AM `Inc` replay matches `tw::build_witness_lean` /
    /// `tw::build_witness_lean_paged`.
    #[cfg(test)]
    pub(crate) fn stream_from_trace(
        store: &BlockStore,
        trace: &[TraceRecord],
        m0: &M0Source<'_>,
        di_reg: &TwistParams,
        di_ram: &TwistParams,
        rom_a: usize,
        rom_d: usize,
    ) -> Self {
        Self::stream_from_chunks(
            store,
            trace.len(),
            m0,
            di_reg,
            di_ram,
            rom_a,
            rom_d,
            &mut |chunk, f| {
                for start in (0..trace.len()).step_by(chunk) {
                    let end = (start + chunk).min(trace.len());
                    f(start, &trace[start..end]);
                }
            },
        )
    }

    /// Same witnesses, streamed from the proof's paged trace without a dense
    /// `Vec<TraceRecord>` resident. `row_of` resolves each record's `Arc<Row>`
    /// from a bounded cache over the staged `PagedRom`.
    pub(crate) fn stream_from_paged(
        store: &BlockStore,
        trace: &crate::paged_trace::PagedTrace,
        row_of: &mut impl FnMut(u32) -> std::sync::Arc<zks_isa::bytecode::Row>,
        m0: &M0Source<'_>,
        di_reg: &TwistParams,
        di_ram: &TwistParams,
        rom_a: usize,
        rom_d: usize,
    ) -> Self {
        Self::stream_from_chunks(
            store,
            trace.len(),
            m0,
            di_reg,
            di_ram,
            rom_a,
            rom_d,
            &mut |chunk, f| trace.for_each_chunk(chunk, row_of, f),
        )
    }

    fn stream_from_chunks(
        store: &BlockStore,
        t: usize,
        m0: &M0Source<'_>,
        di_reg: &TwistParams,
        di_ram: &TwistParams,
        rom_a: usize,
        rom_d: usize,
        visit_chunks: &mut dyn FnMut(usize, &mut dyn FnMut(usize, &[TraceRecord])),
    ) -> Self {
        assert_eq!(di_reg.p, 2, "paged compact witness expects 2 register reads");
        assert_eq!(di_ram.p, 1, "paged compact witness expects 1 RAM read");
        let cw = Self {
            reg_ra: (0..2)
                .map(|i| PagedVec::new(store, t, &format!("cw-reg-ra{i}")))
                .collect(),
            reg_wa: PagedVec::new(store, t, "cw-reg-wa"),
            reg_inc: PagedVec::new(store, t, "cw-reg-inc"),
            ram_ra: vec![PagedVec::new(store, t, "cw-ram-ra0")],
            ram_wa: PagedVec::new(store, t, "cw-ram-wa"),
            ram_inc: PagedVec::new(store, t, "cw-ram-inc"),
            sh_addrs: PagedVec::new(store, t, "cw-sh-addrs"),
            sh_src: PagedVec::new(store, t, "cw-sh-src"),
            sh_amt: PagedVec::new(store, t, "cw-sh-amt"),
            sh_kind: PagedVec::new(store, t, "cw-sh-kind"),
            st_old: PagedVec::new(store, t, "cw-st-old"),
            st_src: PagedVec::new(store, t, "cw-st-src"),
            st_width: PagedVec::new(store, t, "cw-st-width"),
            st_off: PagedVec::new(store, t, "cw-st-off"),
            reg_a: di_reg.a,
            reg_d: di_reg.d,
            ram_a: di_ram.a,
            ram_d: di_ram.d,
            sh_a: rom_a,
            sh_d: rom_d,
        };

        // Register Twist: m0 = [0; 2^reg_a], per-cycle replay of rd_val.
        let mut reg_state = vec![0u64; 1usize << di_reg.a];
        // RAM Twist: load only the initial words of touched addresses in
        // ascending key order (same as `build_witness_lean_paged`).
        let mut keys: Vec<u32> = Vec::new();
        visit_chunks(STREAM_CHUNK, &mut |_, chunk| {
            keys.extend(chunk.iter().map(|r| r.ram_idx));
        });
        keys.sort_unstable();
        keys.dedup();
        let mut ram_state: HashMap<u32, u64> = HashMap::with_capacity(keys.len());
        paged::for_each_word_in_key_order(m0, &keys, |k, w| {
            ram_state.insert(k, w);
        });
        drop(keys);

        let (mut ra0, mut ra1, mut rwa, mut rinc) = (
            Vec::with_capacity(STREAM_CHUNK),
            Vec::with_capacity(STREAM_CHUNK),
            Vec::with_capacity(STREAM_CHUNK),
            Vec::with_capacity(STREAM_CHUNK),
        );
        let (mut a0, mut awa, mut ainc) = (
            Vec::with_capacity(STREAM_CHUNK),
            Vec::with_capacity(STREAM_CHUNK),
            Vec::with_capacity(STREAM_CHUNK),
        );
        let (mut sh_a_buf, mut sh_src, mut sh_amt, mut sh_kind) = (
            Vec::with_capacity(STREAM_CHUNK),
            Vec::with_capacity(STREAM_CHUNK),
            Vec::with_capacity(STREAM_CHUNK),
            Vec::with_capacity(STREAM_CHUNK),
        );
        let (mut st_old, mut st_src, mut st_width, mut st_off) = (
            Vec::with_capacity(STREAM_CHUNK),
            Vec::with_capacity(STREAM_CHUNK),
            Vec::with_capacity(STREAM_CHUNK),
            Vec::with_capacity(STREAM_CHUNK),
        );
        visit_chunks(STREAM_CHUNK, &mut |start, chunk| {
            ra0.clear();
            ra1.clear();
            rwa.clear();
            rinc.clear();
            a0.clear();
            awa.clear();
            ainc.clear();
            sh_a_buf.clear();
            sh_src.clear();
            sh_amt.clear();
            sh_kind.clear();
            st_old.clear();
            st_src.clear();
            st_width.clear();
            st_off.clear();
            for r in chunk {
                // Register Twist
                let k = usize::from(r.rs1);
                ra0.push(k as u32);
                ra1.push(u32::from(r.rs2));
                let wk = usize::from(r.rd);
                rwa.push(wk as u32);
                rinc.push(reg_state[wk] ^ r.rd_val);
                reg_state[wk] = r.rd_val;
                // RAM Twist
                let rk = r.ram_idx;
                a0.push(rk);
                awa.push(rk);
                let old = ram_state[&rk];
                let new_word = r.ram_new();
                ainc.push(old ^ new_word);
                ram_state.insert(rk, new_word);
                // Bytecode Shout + routers
                sh_a_buf.push(r.upc);
                sh_src.push(r.shift_src());
                sh_amt.push(match (r.shift_amt(), r.shift_kind()) {
                    (Some(amt), Some(_)) => amt,
                    _ => rt::NO_ROUTE,
                });
                sh_kind.push(match (r.shift_amt(), r.shift_kind()) {
                    (Some(_), Some(kind)) => kind,
                    _ => rt::NO_ROUTE,
                });
                st_old.push(r.ram_old);
                st_src.push(r.store_src());
                st_width.push(r.store_width().unwrap_or(rt::NO_ROUTE));
                st_off.push(r.store_off());
            }
            cw.reg_ra[0].store_range(start, &ra0);
            cw.reg_ra[1].store_range(start, &ra1);
            cw.reg_wa.store_range(start, &rwa);
            cw.reg_inc.store_range(start, &rinc);
            cw.ram_ra[0].store_range(start, &a0);
            cw.ram_wa.store_range(start, &awa);
            cw.ram_inc.store_range(start, &ainc);
            cw.sh_addrs.store_range(start, &sh_a_buf);
            cw.sh_src.store_range(start, &sh_src);
            cw.sh_amt.store_range(start, &sh_amt);
            cw.sh_kind.store_range(start, &sh_kind);
            cw.st_old.store_range(start, &st_old);
            cw.st_src.store_range(start, &st_src);
            cw.st_width.store_range(start, &st_width);
            cw.st_off.store_range(start, &st_off);
        });
        cw
    }

    pub(crate) fn reg_wit(&self) -> TwistWitness {
        TwistWitness {
            ra: self
                .reg_ra
                .iter()
                .map(|t| AddrComps::from_addrs(t.load(), self.reg_a, self.reg_d))
                .collect(),
            wa: AddrComps::from_addrs(self.reg_wa.load(), self.reg_a, self.reg_d),
            inc: self.reg_inc.load(),
        }
    }

    pub(crate) fn ram_wit(&self) -> TwistWitness {
        TwistWitness {
            ra: self
                .ram_ra
                .iter()
                .map(|t| AddrComps::from_addrs(t.load(), self.ram_a, self.ram_d))
                .collect(),
            wa: AddrComps::from_addrs(self.ram_wa.load(), self.ram_a, self.ram_d),
            inc: self.ram_inc.load(),
        }
    }

    pub(crate) fn sh_comps(&self) -> AddrComps {
        AddrComps::from_addrs(self.sh_addrs.load(), self.sh_a, self.sh_d)
    }

    pub(crate) fn sh_wit(&self) -> rt::ShiftCompact {
        rt::ShiftCompact {
            src: self.sh_src.load(),
            amt: self.sh_amt.load(),
            kind: self.sh_kind.load(),
        }
    }

    pub(crate) fn st_wit(&self) -> rt::StoreCompact {
        rt::StoreCompact {
            old: self.st_old.load(),
            src: self.st_src.load(),
            width: self.st_width.load(),
            off: self.st_off.load(),
        }
    }
}

/// Phase-on-demand access to the compact witnesses, preserving the dense
/// fallback unchanged (values are moved, never cloned).
pub(crate) enum CompactWitness {
    Dense {
        reg_wit: Option<TwistWitness>,
        ram_wit: Option<TwistWitness>,
        sh_comps: Option<AddrComps>,
        sh_wit: Option<rt::ShiftCompact>,
        st_wit: Option<rt::StoreCompact>,
    },
    Paged(PagedCompact),
}

impl CompactWitness {
    pub(crate) fn from_dense(
        reg_wit: TwistWitness,
        ram_wit: TwistWitness,
        sh_comps: AddrComps,
        sh_wit: rt::ShiftCompact,
        st_wit: rt::StoreCompact,
    ) -> Self {
        Self::Dense {
            reg_wit: Some(reg_wit),
            ram_wit: Some(ram_wit),
            sh_comps: Some(sh_comps),
            sh_wit: Some(sh_wit),
            st_wit: Some(st_wit),
        }
    }

    /// Run `f` with the three compact witnesses needed to build `G`. In the
    /// paged path only these three are materialized (40 MiB at T=2^20) and
    /// released immediately; in the dense path they are borrowed in place.
    pub(crate) fn with_g_inputs<R>(
        &mut self,
        f: impl FnOnce(&TwistWitness, &TwistWitness, &AddrComps) -> R,
    ) -> R {
        match self {
            Self::Dense {
                reg_wit,
                ram_wit,
                sh_comps,
                ..
            } => f(
                reg_wit.as_ref().expect("reg_wit missing"),
                ram_wit.as_ref().expect("ram_wit missing"),
                sh_comps.as_ref().expect("sh_comps missing"),
            ),
            Self::Paged(p) => {
                let (reg_wit, ram_wit, sh_comps) = (p.reg_wit(), p.ram_wit(), p.sh_comps());
                let out = f(&reg_wit, &ram_wit, &sh_comps);
                drop((reg_wit, ram_wit, sh_comps));
                out
            }
        }
    }

    pub(crate) fn reg_wit(&mut self) -> TwistWitness {
        match self {
            Self::Dense { reg_wit, .. } => reg_wit.take().expect("reg_wit already consumed"),
            Self::Paged(p) => p.reg_wit(),
        }
    }

    pub(crate) fn ram_wit(&mut self) -> TwistWitness {
        match self {
            Self::Dense { ram_wit, .. } => ram_wit.take().expect("ram_wit already consumed"),
            Self::Paged(p) => p.ram_wit(),
        }
    }

    pub(crate) fn sh_comps(&mut self) -> AddrComps {
        match self {
            Self::Dense { sh_comps, .. } => sh_comps.take().expect("sh_comps already consumed"),
            Self::Paged(p) => p.sh_comps(),
        }
    }

    pub(crate) fn sh_wit(&mut self) -> rt::ShiftCompact {
        match self {
            Self::Dense { sh_wit, .. } => sh_wit.take().expect("sh_wit already consumed"),
            Self::Paged(p) => p.sh_wit(),
        }
    }

    pub(crate) fn st_wit(&mut self) -> rt::StoreCompact {
        match self {
            Self::Dense { st_wit, .. } => st_wit.take().expect("st_wit already consumed"),
            Self::Paged(p) => p.st_wit(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zks_format::{decode_instance, decode_vk};
    use zks_isa::bytecode::TraceRecord;
    use zks_memcheck::twist as tw;
    use zks_paged::{Config, Policy};

    const ECHO_VK: &[u8] = include_bytes!("../../../../examples/echo/echo.vk");
    const ECHO_INSTANCE: &[u8] = include_bytes!("../../../../examples/echo/echo.instance");

    fn open_fds() -> usize {
        std::fs::read_dir("/proc/self/fd")
            .expect("/proc/self/fd available on Linux")
            .count()
    }

    #[test]
    fn streamed_compact_witnesses_match_dense_builders() {
        let vk = decode_vk(ECHO_VK).expect("echo vk parses");
        let inst = decode_instance(ECHO_INSTANCE).expect("echo instance parses");
        let (derived, ex) = crate::derived_and_execute_lean(&vk, &inst.input).expect("echo run");
        let di = derived.instance(ex.instance.t).expect("echo instance");
        // Remap RAM addresses into a tiny initial memory and take a slice that
        // spans STREAM_CHUNK, so both the replay logic and chunk boundaries are
        // checked against the original dense compact witness builders.
        let trace: Vec<TraceRecord> = ex
            .trace
            .iter()
            .take(20_000)
            .enumerate()
            .map(|(j, r)| {
                let mut c = r.clone();
                c.ram_idx = (j % 32) as u32;
                c
            })
            .collect();
        let m0_words = vec![0u64; 32];
        let m0 = M0Source::Slice(&m0_words);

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
            &m0,
            vec![ridx.clone()],
            ridx,
            &trace.iter().map(|r| r.ram_new()).collect::<Vec<_>>(),
        );
        let sh_comps = AddrComps::from_addrs(
            trace.iter().map(|r| r.upc).collect(),
            derived.rom_a,
            derived.rom_d,
        );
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
        let st_wit = rt::StoreCompact {
            old: trace.iter().map(|r| r.ram_old).collect(),
            src: trace.iter().map(|r| r.store_src()).collect(),
            width: trace
                .iter()
                .map(|r| r.store_width().unwrap_or(rt::NO_ROUTE))
                .collect(),
            off: trace.iter().map(|r| r.store_off()).collect(),
        };

        let dir = std::env::temp_dir().join(format!("zks-cw-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = BlockStore::new(Config {
            cache_bytes: 8 << 20,
            block_bytes: 256 << 10,
            prefetch: 0,
            policy: Policy::Clock,
            scratch_dir: dir.clone(),
            tag: "cw-test".into(),
        })
        .expect("small proof-owned store");
        let fds_before = open_fds();
        let compact = PagedCompact::stream_from_trace(
            &store,
            &trace,
            &m0,
            &di.reg,
            &di.ram,
            derived.rom_a,
            derived.rom_d,
        );
        assert_eq!(compact.reg_wit(), reg_wit);
        assert_eq!(compact.ram_wit(), ram_wit);
        assert_eq!(compact.sh_comps(), sh_comps);
        assert_eq!(compact.sh_wit(), sh_wit);
        assert_eq!(compact.st_wit(), st_wit);
        drop(compact);
        assert_eq!(store.active_tables(), 0, "all compact witness tables released");
        assert_eq!(open_fds(), fds_before, "no backing fd leaked");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
