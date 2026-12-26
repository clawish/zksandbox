//! F-48e.4 — bounded CPU witness `w` row source (prover-only).
//!
//! `w` is the packed CPU/SIMD witness matrix: `q = T / 2^c` rows of `NW` bits
//! each (~530 MiB at batch `T=2^20`). Previously `prove_execution` materialized
//! the whole `Vec<PackedBits>` and kept it live through `build_paged_g` and
//! `zks_spartan::spartan::prove`. Here rows are built one chunk at a time from
//! the trace and written into the proof's own `BlockStore` as one
//! `PagedTable<u64>`, and consumers read bounded row slices instead.
//!
//! `PagedWitnessRow` implements `zks_spartan::r1cs::BitRow`, so Spartan's
//! existing `prove` consumes paged rows through `packed_words()` /
//! `for_each_one()` with **zero changes to verifier-shared crates** and
//! byte-identical transcript/proof output. `packed_words()` loads one row
//! into a per-thread bounded buffer (one row per rayon worker).
//!
//! Paged I/O failures are out-of-model host errors (same fatal policy as the
//! paged PCS path), never a guest status.

use std::cell::RefCell;
use std::sync::Arc;

use zks_circuit::circuit::{Params, witness_packed_row_words};
use zks_isa::bytecode::TraceRecord;
use zks_paged::{BlockStore, PagedError, PagedTable};
use zks_spartan::r1cs::BitRow;
use zks_sumcheck::PackedBits;

fn ok<T>(r: Result<T, PagedError>) -> T {
    r.unwrap_or_else(|e| {
        panic!(
            "out-of-model host failure: zks-paged witness-w operation failed: {e}; no proof and no receipt produced"
        )
    })
}

/// Small bit-source trait over dense `Vec<PackedBits>` and paged `w`.
/// Consumers request one row's words into a caller-owned bounded buffer; no
/// whole-`w` accessor is exposed.
pub(crate) trait WitnessRows {
    fn num_rows(&self) -> usize;
    fn row_bits(&self) -> usize;
    fn row_words_len(&self) -> usize;
    fn load_row_words(&self, u: usize, out: &mut [u64]);
    #[cfg_attr(not(test), allow(dead_code))]
    fn row_bit(&self, u: usize, i: usize) -> bool;
}

/// Dense fallback (A<24 / no plan / test-disable).
pub(crate) struct DenseWitnessRows<'a>(pub &'a [PackedBits]);

impl WitnessRows for DenseWitnessRows<'_> {
    fn num_rows(&self) -> usize {
        self.0.len()
    }
    fn row_bits(&self) -> usize {
        self.0.first().map_or(0, PackedBits::len)
    }
    fn row_words_len(&self) -> usize {
        self.0.first().map_or(0, |r| r.words().len())
    }
    fn load_row_words(&self, u: usize, out: &mut [u64]) {
        let src = self.0[u].words();
        assert_eq!(src.len(), out.len(), "witness row word buffer size");
        out.copy_from_slice(src);
    }
    fn row_bit(&self, u: usize, i: usize) -> bool {
        self.0[u].bit(i)
    }
}

/// Paged `w` in the proof's own bounded `BlockStore`.
pub(crate) struct PagedWitnessRows {
    table: Arc<PagedTable<u64>>,
    q: usize,
    bits: usize,
    wpr: usize,
}

impl PagedWitnessRows {
    /// Stream `w` out of `trace` in bounded row chunks. The trace is already
    /// live at this point in `prove_execution` (compact witnesses are built
    /// from it immediately afterwards), so this does not extend trace lifetime.
    pub(crate) fn build(
        store: &BlockStore,
        trace: &[TraceRecord],
        params: &Params,
        exit_code: u64,
    ) -> Self {
        let cc = zks_circuit::circuit::Cols::new(params);
        let n = params.cycles();
        assert!(
            !trace.is_empty() && trace.len().is_multiple_of(n),
            "trace length must be a nonzero multiple of 2^c"
        );
        let q = trace.len() / n;
        let bits = cc.nw;
        let wpr = bits.div_ceil(64);
        let table = Arc::new(ok(store.table(q * wpr, "w-bits")));
        // ~1 MiB row-slab per chunk, capped at 64 rows (bounded fixed buffer).
        let chunk_rows = ((1usize << 20) / (wpr * 8).max(1)).clamp(1, 64);
        let mut buf = vec![0u64; chunk_rows * wpr];
        for start in (0..q).step_by(chunk_rows) {
            let count = (q - start).min(chunk_rows);
            for (k, j) in (start..start + count).enumerate() {
                witness_packed_row_words(
                    trace,
                    j,
                    params,
                    Some(exit_code),
                    &mut buf[k * wpr..(k + 1) * wpr],
                );
            }
            ok(table.store_range(start * wpr, &buf[..count * wpr]));
        }
        PagedWitnessRows { table, q, bits, wpr }
    }

    /// One lightweight `BitRow` handle per instance (q × ~48 B, ~0.8 MiB at
    /// batch), sharing the single paged table via `Arc`.
    pub(crate) fn row_handles(&self) -> Vec<PagedWitnessRow> {
        (0..self.q)
            .map(|row| PagedWitnessRow {
                table: Arc::clone(&self.table),
                row,
                wpr: self.wpr,
                bits: self.bits,
            })
            .collect()
    }
}

impl WitnessRows for PagedWitnessRows {
    fn num_rows(&self) -> usize {
        self.q
    }
    fn row_bits(&self) -> usize {
        self.bits
    }
    fn row_words_len(&self) -> usize {
        self.wpr
    }
    fn load_row_words(&self, u: usize, out: &mut [u64]) {
        assert_eq!(out.len(), self.wpr, "witness row word buffer size");
        ok(self.table.load_range(u * self.wpr, out));
    }
    fn row_bit(&self, u: usize, i: usize) -> bool {
        assert!(i < self.bits, "witness bit index out of range");
        let w = ok(self.table.get(u * self.wpr + i / 64));
        (w >> (i % 64)) & 1 == 1
    }
}

thread_local! {
    /// Bounded per-thread buffer for one `w` row (one row per rayon worker).
    static ROW_WORDS: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
}

/// `BitRow` view onto one paged `w` row. `packed_words()` loads the row into
/// this thread's bounded `ROW_WORDS` buffer; all Spartan/PCS consumers use one
/// row's words within a loop iteration and never hold two rows' word slices
/// simultaneously.
pub(crate) struct PagedWitnessRow {
    table: Arc<PagedTable<u64>>,
    row: usize,
    wpr: usize,
    bits: usize,
}

impl BitRow for PagedWitnessRow {
    fn bit_len(&self) -> usize {
        self.bits
    }

    fn bit(&self, i: usize) -> bool {
        assert!(i < self.bits, "witness bit index out of range");
        let w = ok(self.table.get(self.row * self.wpr + i / 64));
        (w >> (i % 64)) & 1 == 1
    }

    fn packed_words(&self) -> Option<&[u64]> {
        ROW_WORDS.with_borrow_mut(|buf| {
            if buf.len() < self.wpr {
                buf.resize(self.wpr, 0);
            }
            ok(self.table.load_range(self.row * self.wpr, &mut buf[..self.wpr]));
            // SAFETY: `ROW_WORDS` is thread-local and never shrunk/reallocated
            // while returned slices are live; `BitRow` consumers use one row's
            // slice at a time (the next `packed_words()` call on this thread
            // only overwrites the same buffer after the prior slice is dead).
            // The slice's lifetime is tied to `&self` by the trait signature.
            Some(unsafe { std::slice::from_raw_parts(buf.as_ptr(), self.wpr) })
        })
    }

    fn for_each_one<F: FnMut(usize)>(&self, mut f: F) {
        let words = self.packed_words().expect("paged witness row words");
        for (wi, &w) in words.iter().enumerate() {
            let mut m = w;
            while m != 0 {
                let b = m.trailing_zeros() as usize;
                m &= m - 1;
                f(wi * 64 + b);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc as StdArc;
    use zks_circuit::circuit::witness_packed;
    use zks_isa::bytecode::Row;
    use zks_paged::{Config, Policy};
    use zks_spartan::r1cs::{RelationField, R1CS, SparseMatrix};
    use zks_spartan::spartan::prove;
    use zks_transcript::Transcript;

    fn toy_trace() -> (Vec<TraceRecord>, Params) {
        let params = Params { ram_log_words: 4, log_cycles: 2 };
        let mut trace = Vec::new();
        for j in 0..2u64 {
            for t in 0..4u64 {
                trace.push(TraceRecord {
                    rom: StdArc::new(Row::default()),
                    v1: 0x1122_3344_5566_7788u64.wrapping_mul(j + 1).wrapping_add(t),
                    v2: 0x0f0e_0d0c_0b0a_0908u64 ^ (t << 3) ^ (j << 9),
                    rd_val: 0xdead_beef_cafe_0000u64 + t * 7 + j * 13,
                    ram_old: 0x1234_5678_9abc_def0u64 ^ (t * 11 + j * 17),
                    upc: (t % 2) as u32,
                    ram_idx: (t + j) as u32,
                    dynu: 1,
                    next_upc: ((t + 1) % 2) as u32,
                    rs1: (t + 1) as u8,
                    rs2: (t + 2) as u8,
                    rd: (t + 3) as u8,
                });
            }
        }
        (trace, params)
    }

    #[test]
    fn paged_w_matches_dense_bit_for_bit_and_spartan_proof_bytes() {
        let (trace, params) = toy_trace();
        let dense = witness_packed(&trace, &params, Some(7));
        let dir = std::env::temp_dir().join(format!("zks-w-row-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let store = BlockStore::new(Config {
            cache_bytes: 1 << 20,
            block_bytes: 4096,
            prefetch: 0,
            policy: Policy::Clock,
            scratch_dir: dir.clone(),
            tag: "w-rows-test".into(),
        })
        .unwrap();
        let paged = PagedWitnessRows::build(&store, &trace, &params, 7);
        assert_eq!(paged.num_rows(), dense.len());
        assert_eq!(paged.row_bits(), dense[0].len());
        assert_eq!(paged.row_words_len(), dense[0].words().len());
        let mut buf = vec![0u64; paged.row_words_len()];
        for u in 0..dense.len() {
            paged.load_row_words(u, &mut buf);
            assert_eq!(buf.as_slice(), dense[u].words(), "row {u} words");
            for i in 0..dense[u].len() {
                assert_eq!(paged.row_bit(u, i), dense[u].bit(i), "row {u} bit {i}");
            }
        }
        let handles = paged.row_handles();
        for (u, h) in handles.iter().enumerate() {
            assert_eq!(h.packed_words(), Some(dense[u].words()), "BitRow words row {u}");
            let ones: Vec<usize> = {
                let mut v = Vec::new();
                h.for_each_one(|i| v.push(i));
                v
            };
            let want: Vec<usize> = (0..dense[u].len()).filter(|&i| dense[u].bit(i)).collect();
            assert_eq!(ones, want, "for_each_one row {u}");
        }
        // Same Spartan transcript/proof with dense vs paged BitRow handles.
        let rho = 2usize;
        let nu = (paged.row_bits().ilog2() as usize) + 1;
        let mat = || SparseMatrix::new(rho, nu, []);
        let rels = [R1CS::new(RelationField::B, rho, nu, mat(), mat(), mat())];
        let mut tr_dense = Transcript::new(b"w-equivalence-test", zks_transcript::Hasher::Sha256);
        let mut tr_paged = Transcript::new(b"w-equivalence-test", zks_transcript::Hasher::Sha256);
        let sp_dense = prove(&rels, &dense, &[], &mut tr_dense, b"vsp", None, None, None, true);
        let sp_paged = prove(&rels, &handles, &[], &mut tr_paged, b"vsp", None, None, None, true);
        assert_eq!(sp_dense, sp_paged, "Spartan proof bytes must match");
        drop(handles);
        drop(paged);
        assert_eq!(store.active_tables(), 0, "paged w table released");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
