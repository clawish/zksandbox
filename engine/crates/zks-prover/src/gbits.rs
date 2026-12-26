//! F-48e.4 streaming packed witness `g` in the proof's own paged store.
//!
//! Builds the `2^ell`-bit committed witness segment-by-segment in ascending
//! layout-offset order through a 128-bit carry buffer (explicit zero-fill for
//! gaps/padding), so the flat `PackedBits` `g` and per-segment temporary bit
//! tables are never materialized. The bit content/order, layout offsets,
//! transcript and proof bytes are identical to the dense builder.
//!
//! Paged I/O failures are out-of-model host errors (same fatal policy as the
//! paged PCS path), never a guest status.

use std::collections::BTreeMap;

use zks_format::VerifyingKey;
use zks_memcheck::onehot::AddrComps;
use zks_memcheck::twist::TwistWitness;
use zks_mosaic::Layout;
use zks_paged::{BlockStore, PagedError, PagedTable};
use zks_spartan::SegmentKind;
use zks_spartan::spartan::Segment;
use zks_sumcheck::BitSource;

use crate::witness_rows::WitnessRows;

fn ok<T>(r: Result<T, PagedError>) -> T {
    r.unwrap_or_else(|e| {
        panic!(
            "out-of-model host failure: zks-paged witness-g operation failed: {e}; no proof and no receipt produced"
        )
    })
}

/// Paged packed witness `g` in the proof's own `BlockStore`.
pub(crate) struct PagedBits {
    table: PagedTable<u64>,
    bits: usize,
}

impl PagedBits {
    pub(crate) fn bit(&self, idx: usize) -> bool {
        assert!(idx < self.bits, "PagedBits: index out of range");
        let w = ok(self.table.get(idx / 64));
        (w >> (idx % 64)) & 1 == 1
    }

    pub(crate) fn to_bools(&self) -> Vec<bool> {
        let mut out = vec![false; self.bits];
        let mut buf = vec![0u64; 4096];
        let mut wi = 0usize;
        while wi * 64 < self.bits {
            let n = ((self.bits.div_ceil(64) - wi).min(buf.len())).max(1);
            BitSource::read_words(self, wi, &mut buf[..n]);
            for (k, &w) in buf[..n].iter().enumerate() {
                let mut m = w;
                while m != 0 {
                    let b = m.trailing_zeros() as usize;
                    m &= m - 1;
                    let idx = (wi + k) * 64 + b;
                    if idx < self.bits {
                        out[idx] = true;
                    }
                }
            }
            wi += n;
        }
        out
    }

    pub(crate) fn transparent_root(&self, vk: &VerifyingKey) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(self.bits.div_ceil(8));
        let mut buf = vec![0u64; 4096];
        let total_words = self.bits.div_ceil(64);
        let mut wi = 0usize;
        while wi < total_words {
            let n = (total_words - wi).min(buf.len());
            BitSource::read_words(self, wi, &mut buf[..n]);
            for &w in &buf[..n] {
                bytes.extend_from_slice(&w.to_le_bytes());
            }
            wi += n;
        }
        bytes.truncate(self.bits.div_ceil(8));
        let mut preimage = b"zksandbox/transparent-G/v1".to_vec();
        preimage.extend_from_slice(&bytes);
        vk.hasher().digest(&preimage)
    }
}

impl BitSource for PagedBits {
    fn bit_len(&self) -> usize {
        self.bits
    }

    fn bit(&self, idx: usize) -> bool {
        PagedBits::bit(self, idx)
    }

    fn read_words(&self, start: usize, out: &mut [u64]) {
        out.fill(0);
        let total_words = self.bits.div_ceil(64);
        if start >= total_words || out.is_empty() {
            return;
        }
        let n = (total_words - start).min(out.len());
        ok(self.table.load_range(start, &mut out[..n]));
        if start + n == total_words {
            let rem = self.bits % 64;
            if rem != 0 {
                out[n - 1] &= (1u64 << rem) - 1;
            }
        }
    }
}

struct Writer<'a> {
    store: &'a BlockStore,
    table: PagedTable<u64>,
    acc: u128,
    acc_bits: usize,
    bit_pos: usize,
    flushed_words: usize,
    buf: Vec<u64>,
    chunk_words: usize,
}

impl<'a> Writer<'a> {
    fn new(store: &'a BlockStore, total_bits: usize, tag: &str) -> Self {
        let total_words = total_bits.div_ceil(64);
        let table: PagedTable<u64> = ok(store.table(total_words, tag));
        let chunk_words = (store.config().block_bytes / std::mem::size_of::<u64>()).max(1);
        Writer {
            store,
            table,
            acc: 0,
            acc_bits: 0,
            bit_pos: 0,
            flushed_words: 0,
            buf: Vec::with_capacity(chunk_words),
            chunk_words,
        }
    }

    fn push_word(&mut self, w: u64) {
        self.buf.push(w);
        if self.buf.len() == self.chunk_words {
            self.flush();
        }
    }

    fn flush(&mut self) {
        if self.buf.is_empty() {
            return;
        }
        let n = self.buf.len();
        ok(self.table.store_range(self.flushed_words, &self.buf[..n]));
        self.flushed_words += n;
        self.buf.clear();
    }

    /// Append the low `n` bits of `val` (LSB-first; `n <= 64`).
    fn append_bits(&mut self, val: u64, n: usize) {
        if n == 0 {
            return;
        }
        debug_assert!(n <= 64);
        let v = if n == 64 {
            val
        } else {
            val & ((1u64 << n) - 1)
        };
        if self.acc_bits == 0 && n == 64 {
            self.push_word(v);
            self.bit_pos += 64;
            return;
        }
        self.acc |= (v as u128) << self.acc_bits;
        self.acc_bits += n;
        self.bit_pos += n;
        while self.acc_bits >= 64 {
            self.push_word(self.acc as u64);
            self.acc >>= 64;
            self.acc_bits -= 64;
        }
    }

    fn append_zeros(&mut self, mut n: usize) {
        while n >= 64 {
            self.append_bits(0, 64);
            n -= 64;
        }
        if n > 0 {
            self.append_bits(0, n);
        }
    }

    fn zero_to(&mut self, off: usize) {
        assert!(
            off >= self.bit_pos,
            "segments must be in ascending offset order"
        );
        self.append_zeros(off - self.bit_pos);
    }

    fn append_packed_range(&mut self, words: &[u64], start: usize, len: usize) {
        let mut pos = start;
        let mut rem = len;
        while rem > 0 {
            let take = rem.min(64);
            let wi = pos / 64;
            let sh = pos % 64;
            let mut v = if wi < words.len() { words[wi] >> sh } else { 0 };
            if sh != 0 && sh + take > 64 && wi + 1 < words.len() {
                v |= words[wi + 1] << (64 - sh);
            }
            if take < 64 {
                v &= (1u64 << take) - 1;
            }
            self.append_bits(v, take);
            pos += take;
            rem -= take;
        }
    }

    fn append_direct_segment(&mut self, w: &dyn WitnessRows, sg: &Segment) {
        let start = sg.block << sg.log_cols;
        let n = 1usize << sg.log_cols;
        assert!(start + n <= w.row_bits(), "direct segment exceeds witness row");
        let wpr = w.row_words_len();
        // ~1 MiB bounded row slab: one paged `load_range` per chunk instead
        // of one per row (same row bits, same writer order).
        let chunk_rows = ((1usize << 20) / (wpr * 8).max(1)).clamp(1, 64);
        let mut buf = vec![0u64; chunk_rows * wpr];
        for base in (0..w.num_rows()).step_by(chunk_rows) {
            let count = (w.num_rows() - base).min(chunk_rows);
            w.load_rows_words(base, &mut buf[..count * wpr]);
            for k in 0..count {
                self.append_packed_range(&buf[k * wpr..(k + 1) * wpr], start, n);
            }
        }
    }

    fn append_one_hot_block(&mut self, nu: usize, ch: usize) {
        if nu <= 64 {
            self.append_bits(1u64 << ch, nu);
            return;
        }
        let mut off = 0usize;
        while off < nu {
            let take = (nu - off).min(64);
            let v = if ch >= off && ch < off + take {
                1u64 << (ch - off)
            } else {
                0
            };
            self.append_bits(v, take);
            off += take;
        }
    }

    fn append_addr_component(&mut self, comps: &AddrComps, i: usize) {
        match comps {
            AddrComps::Addrs { addrs, a, d } => {
                let ac = a / d;
                let nu = 1usize << ac;
                let mask = nu - 1;
                let shift = i * ac;
                for &ad in addrs {
                    let ch = ((ad as usize) >> shift) & mask;
                    self.append_one_hot_block(nu, ch);
                }
            }
            AddrComps::Bits { tables, ac: _ } => {
                let tb = &tables[i];
                for chunk in tb.chunks(64) {
                    let mut v = 0u64;
                    for (b, &bit) in chunk.iter().enumerate() {
                        if bit {
                            v |= 1u64 << b;
                        }
                    }
                    self.append_bits(v, chunk.len());
                }
            }
        }
    }

    fn append_inc(&mut self, inc: &[u64], ell: usize) {
        let l = 1usize << ell;
        if l <= 64 {
            let mask = if l == 64 { u64::MAX } else { (1u64 << l) - 1 };
            for &w in inc {
                self.append_bits(w & mask, l);
            }
        } else {
            for &w in inc {
                self.append_bits(w, 64);
                self.append_zeros(l - 64);
            }
        }
    }

    fn finish(mut self, total_bits: usize) -> PagedBits {
        assert!(total_bits >= self.bit_pos);
        self.append_zeros(total_bits - self.bit_pos);
        assert_eq!(self.bit_pos, total_bits);
        if self.acc_bits > 0 {
            self.push_word(self.acc as u64);
            self.acc = 0;
            self.acc_bits = 0;
        }
        self.flush();
        assert_eq!(self.flushed_words, total_bits.div_ceil(64));
        let _ = self.store;
        PagedBits {
            table: self.table,
            bits: total_bits,
        }
    }
}

struct Job {
    offset: usize,
    log_size: usize,
    kind: JobKind,
}

enum JobKind {
    Direct(usize),
    RegRa(usize, usize),
    RegWa(usize),
    RegInc,
    RamRa(usize),
    RamInc,
    ShoutRa(usize),
}

#[allow(clippy::too_many_arguments)]
fn push_job(layout: &Layout, comp_id: i64, kind: JobKind, jobs: &mut Vec<Job>) {
    let p = layout
        .placements
        .iter()
        .find(|p| p.comp_id == comp_id)
        .unwrap_or_else(|| panic!("paged g: unknown component {comp_id}"));
    jobs.push(Job {
        offset: usize::try_from(p.offset).expect("layout offset fits usize on this target"),
        log_size: p.log_size,
        kind,
    });
}

/// Stream all committed segments of `G` into `store` in ascending layout
/// offset order (same bits/offsets as the dense `build G` + `place_in_g_packed`
/// loops), zero-filling gaps and padding.
#[allow(clippy::too_many_arguments)]
pub(crate) fn build_paged_g(
    store: &BlockStore,
    layout: &Layout,
    ids: &BTreeMap<String, i64>,
    spartan_segments: &[Segment],
    w: &dyn WitnessRows,
    reg_wit: &TwistWitness,
    ram_wit: &TwistWitness,
    sh_comps: &AddrComps,
    reg_ell: usize,
    ram_ell: usize,
) -> PagedBits {
    let total_bits = 1usize << layout.ell;
    let mut jobs: Vec<Job> = Vec::new();
    for (i, sg) in spartan_segments.iter().enumerate() {
        if sg.kind == SegmentKind::Direct {
            push_job(layout, i as i64, JobKind::Direct(i), &mut jobs);
        }
    }
    for (xi, comps) in [&reg_wit.ra[0], &reg_wit.ra[1], &reg_wit.wa]
        .into_iter()
        .enumerate()
    {
        for i in 0..comps.d() {
            let name = if xi == 0 {
                format!("twist/reg/ra0/{}", i + 1)
            } else if xi == 1 {
                format!("twist/reg/ra1/{}", i + 1)
            } else {
                format!("twist/reg/wa/{}", i + 1)
            };
            let kind = if xi == 2 {
                JobKind::RegWa(i)
            } else {
                JobKind::RegRa(xi, i)
            };
            push_job(layout, ids[&name], kind, &mut jobs);
        }
    }
    push_job(layout, ids["twist/reg/inc"], JobKind::RegInc, &mut jobs);
    for i in 0..ram_wit.ra[0].d() {
        let name = format!("twist/ram/ra0/{}", i + 1);
        push_job(layout, ids[&name], JobKind::RamRa(i), &mut jobs);
    }
    push_job(layout, ids["twist/ram/inc"], JobKind::RamInc, &mut jobs);
    for i in 0..sh_comps.d() {
        let name = format!("shout/bytecode/ra/{}", i + 1);
        push_job(layout, ids[&name], JobKind::ShoutRa(i), &mut jobs);
    }
    jobs.sort_by_key(|j| j.offset);

    let mut wr = Writer::new(store, total_bits, "g-bits");
    for job in jobs {
        wr.zero_to(job.offset);
        let start = wr.bit_pos;
        match job.kind {
            JobKind::Direct(i) => wr.append_direct_segment(w, &spartan_segments[i]),
            JobKind::RegRa(xi, i) => {
                let comps = if xi == 0 {
                    &reg_wit.ra[0]
                } else {
                    &reg_wit.ra[1]
                };
                wr.append_addr_component(comps, i);
            }
            JobKind::RegWa(i) => wr.append_addr_component(&reg_wit.wa, i),
            JobKind::RegInc => wr.append_inc(&reg_wit.inc, reg_ell),
            JobKind::RamRa(i) => wr.append_addr_component(&ram_wit.ra[0], i),
            JobKind::RamInc => wr.append_inc(&ram_wit.inc, ram_ell),
            JobKind::ShoutRa(i) => wr.append_addr_component(sh_comps, i),
        }
        let expected = 1usize << job.log_size;
        assert_eq!(
            wr.bit_pos - start,
            expected,
            "paged g: segment length mismatch at offset {} (log_size {})",
            job.offset,
            job.log_size
        );
    }
    wr.finish(total_bits)
}

#[cfg(test)]
mod tests {
    use super::*;
    use zks_paged::{Config, Policy};
    use zks_sumcheck::{BitSource, PackedBits};

    #[test]
    fn paged_bits_writer_carry_gaps_and_source_match_packed_bits() {
        let dir = std::env::temp_dir().join(format!("zks-gbits-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let store = BlockStore::new(Config {
            cache_bytes: 16 * 4096,
            block_bytes: 4096,
            prefetch: 0,
            policy: Policy::Clock,
            scratch_dir: dir.clone(),
            tag: "gbits-test".into(),
        })
        .unwrap();
        let total = 700usize;
        let mut wr = Writer::new(&store, total, "g-bits");
        // Append crossing 64-bit boundaries, an explicit zero gap, then more bits.
        wr.append_bits(0b1011, 4);
        wr.append_zeros(65);
        wr.append_bits(0xdead_beef_cafe_f00d, 64);
        wr.zero_to(300);
        wr.append_bits(0x1234_5678_9abc_def0, 37);
        let bits = wr.finish(total);
        let mut expected = PackedBits::zero(total);
        for i in 0..4 {
            if (0b1011u64 >> i) & 1 == 1 {
                expected.set(i);
            }
        }
        let start = 69usize;
        for i in 0..64 {
            if (0xdead_beef_cafe_f00du64 >> i) & 1 == 1 {
                expected.set(start + i);
            }
        }
        for i in 0..37 {
            if (0x1234_5678_9abc_def0u64 >> i) & 1 == 1 {
                expected.set(300 + i);
            }
        }
        assert_eq!(bits.bit_len(), total);
        assert_eq!(bits.to_bools(), expected.to_bools());
        for i in 0..total {
            assert_eq!(bits.bit(i), expected.bit(i), "bit {i}");
        }
        let mut got = vec![0u64; total.div_ceil(64)];
        let mut want = vec![0u64; total.div_ceil(64)];
        BitSource::read_words(&bits, 0, &mut got);
        expected.read_words(0, &mut want);
        assert_eq!(got, want);
        drop(bits);
        assert_eq!(store.active_tables(), 0);
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn pb(len: usize, seed: u64) -> PackedBits {
        let mut x = seed;
        let words = (0..len.div_ceil(64))
            .map(|_| {
                x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                x
            })
            .collect();
        PackedBits::from_words(words, len)
    }

    #[test]
    fn build_paged_g_matches_dense_place_in_g_packed_toy_layout() {
        use zks_mosaic::{place_in_g_packed, Layout, Placement};
        use zks_spartan::spartan::{segment_table_packed, Segment};
        use zks_spartan::SegmentKind;

        let dir = std::env::temp_dir().join(format!("zks-gbits-equiv-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let store = BlockStore::new(Config {
            cache_bytes: 64 * 4096,
            block_bytes: 4096,
            prefetch: 0,
            policy: Policy::Clock,
            scratch_dir: dir.clone(),
            tag: "gbits-equiv".into(),
        })
        .unwrap();

        let ell = 10usize;
        let total = 1usize << ell;
        // Direct segments: 4 rows x 8 bits (32 bits) and 4 rows x 4 bits at
        // block 3 (start bit 12, 16 bits).
        let w: Vec<PackedBits> = (0..4).map(|r| pb(32, 0x100 + r)).collect();
        let spartan_segments = vec![
            Segment { seg_id: 0, kind: SegmentKind::Direct, log_cols: 3, block: 0 },
            Segment { seg_id: 1, kind: SegmentKind::Direct, log_cols: 2, block: 3 },
        ];

        // Twist reg: ra0 Addrs, ra1 Bits, wa Addrs; each d=2, ac=2, cycles=8
        // -> 32 bits per component; inc ell=3 -> 8*8 = 64 bits.
        let reg_ra0 = AddrComps::from_addrs(vec![0, 5, 9, 15, 2, 14, 7, 11], 4, 2);
        let reg_ra1 = AddrComps::Bits {
            tables: vec![
                (0..32).map(|j| (j * 7 + 1) % 3 == 0).collect(),
                (0..32).map(|j| (j * 5 + 2) % 4 == 0).collect(),
            ],
            ac: 2,
        };
        let reg_wa = AddrComps::from_addrs(vec![15, 0, 8, 4, 12, 3, 6, 10], 4, 2);
        let reg_wit = TwistWitness {
            ra: vec![reg_ra0, reg_ra1],
            wa: reg_wa,
            inc: vec![0x1, 0x80, 0x55, 0xaa, 0x0f, 0xf0, 0x33, 0xcc],
        };

        // RAM ra0 uses the Bits variant (d=2, ac=2, cycles=8); inc 64 bits.
        let ram_ra0 = AddrComps::Bits {
            tables: vec![
                (0..32).map(|j| (j * 3 + 5) % 5 == 0).collect(),
                (0..32).map(|j| (j * 11 + 2) % 7 == 0).collect(),
            ],
            ac: 2,
        };
        let ram_wit = TwistWitness {
            ra: vec![ram_ra0],
            wa: AddrComps::Bits { tables: vec![vec![false; 32], vec![false; 32]], ac: 2 },
            inc: vec![0xdead, 0xbeef, 0x0, 0xffff, 0x1234, 0x5678, 0x9abc, 0xdef0],
        };

        // Shout: Addrs a=6, d=3 -> ac=2, 3 components x 32 bits.
        let sh_comps =
            AddrComps::from_addrs(vec![1, 33, 17, 63, 8, 24, 40, 56], 6, 3);

        let reg_ell = 3usize;
        let ram_ell = 3usize;

        // Segment placement with non-trivial gaps and trailing padding; offsets
        // are deliberately not all naturally aligned for tiny segments.
        let mut ids: BTreeMap<String, i64> = BTreeMap::new();
        let mut placements: Vec<Placement> = Vec::new();
        let mut add = |comp_id: i64, log_size: usize, offset: usize| {
            placements.push(Placement {
                comp_id,
                log_size,
                offset: offset as u64,
                suffix: offset >> log_size,
            });
        };
        // Direct comp 0 (32b @0), comp 1 (16b @39, gap 7).
        add(0, 5, 0);
        add(1, 4, 39);
        // reg ra0 comps 2,3 (32b each, gaps 5/3).
        add(2, 5, 60);
        add(3, 5, 95);
        ids.insert("twist/reg/ra0/1".into(), 2);
        ids.insert("twist/reg/ra0/2".into(), 3);
        // reg ra1 comps 4,5 (gaps 9/1).
        add(4, 5, 136);
        add(5, 5, 169);
        ids.insert("twist/reg/ra1/1".into(), 4);
        ids.insert("twist/reg/ra1/2".into(), 5);
        // reg wa comps 6,7 (gaps 2/5).
        add(6, 5, 203);
        add(7, 5, 240);
        ids.insert("twist/reg/wa/1".into(), 6);
        ids.insert("twist/reg/wa/2".into(), 7);
        // reg inc comp 8 (64b, gap 11).
        add(8, 6, 283);
        ids.insert("twist/reg/inc".into(), 8);
        // ram ra0 comps 9,10 (gaps 4/6).
        add(9, 5, 351);
        add(10, 5, 389);
        ids.insert("twist/ram/ra0/1".into(), 9);
        ids.insert("twist/ram/ra0/2".into(), 10);
        // ram inc comp 11 (64b, gap 3).
        add(11, 6, 424);
        ids.insert("twist/ram/inc".into(), 11);
        // shout comps 12,13,14 (gaps 7/1/5); ends at 597, trailing pad 427 bits.
        add(12, 5, 495);
        add(13, 5, 528);
        add(14, 5, 565);
        ids.insert("shout/bytecode/ra/1".into(), 12);
        ids.insert("shout/bytecode/ra/2".into(), 13);
        ids.insert("shout/bytecode/ra/3".into(), 14);

        let layout = Layout { ell, placements };

        // Dense reference: exact dense build-G loops.
        let mut dense = PackedBits::zero(total);
        for (i, sg) in spartan_segments.iter().enumerate() {
            if sg.kind == SegmentKind::Direct {
                let tab = segment_table_packed(&w, sg);
                place_in_g_packed(&mut dense, &layout, i as i64, &tab);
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
                    &mut dense,
                    &layout,
                    ids[&format!("twist/reg/{x}/{}", i + 1)],
                    &tab,
                );
            }
        }
        {
            let tab = reg_wit.inc_packed(reg_ell);
            place_in_g_packed(&mut dense, &layout, ids["twist/reg/inc"], &tab);
        }
        for i in 0..ram_wit.ra[0].d() {
            let tab = ram_wit.ra[0].packed(i);
            place_in_g_packed(
                &mut dense,
                &layout,
                ids[&format!("twist/ram/ra0/{}", i + 1)],
                &tab,
            );
        }
        {
            let tab = ram_wit.inc_packed(ram_ell);
            place_in_g_packed(&mut dense, &layout, ids["twist/ram/inc"], &tab);
        }
        for i in 0..sh_comps.d() {
            let tab = sh_comps.packed(i);
            place_in_g_packed(
                &mut dense,
                &layout,
                ids[&format!("shout/bytecode/ra/{}", i + 1)],
                &tab,
            );
        }

        // Paged streamed builder using the same layout/sources.
        let paged = build_paged_g(
            &store,
            &layout,
            &ids,
            &spartan_segments,
            &crate::witness_rows::DenseWitnessRows(&w),
            &reg_wit,
            &ram_wit,
            &sh_comps,
            reg_ell,
            ram_ell,
        );
        assert_eq!(paged.bit_len(), total);
        for i in 0..total {
            assert_eq!(paged.bit(i), dense.bit(i), "bit {i} differs");
        }
        let mut got = vec![0u64; total / 64];
        BitSource::read_words(&paged, 0, &mut got);
        assert_eq!(got, dense.words(), "word-level paged witness differs");
        drop(paged);
        assert_eq!(store.active_tables(), 0, "paged g table released on drop");
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

}
