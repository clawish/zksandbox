//! F-48e.4 slice-3g: bytecode ROM rows staged in the proof's own paged store.
//!
//! `Derived.rom` (`Arc<Vec<Row>>`, ~38 MiB for the batch program) is only read
//! by the bytecode Shout plan builder, which runs after G, commit, Spartan and
//! both Twist phases. Holding it dense from keygen through those phases adds
//! ~38 MiB to the resident floor. `PagedRom` streams each row's 41 `COLUMNS`
//! values plus `pmul8` into a `PagedTable<u64>` in bounded chunks, releases the
//! dense `Arc` for the peak phases, and materializes the rows only for the
//! Shout plan builder. Dense fallback (no plan) keeps `Derived.rom` untouched.

use zks_isa::bytecode::{Row, COLUMNS};
use zks_paged::{BlockStore, PagedError, PagedTable};

const WORDS_PER_ROW: usize = COLUMNS.len() + 1;
const CHUNK_ROWS: usize = 1 << 12;

fn checked<T>(r: Result<T, PagedError>) -> T {
    r.unwrap_or_else(|e| {
        panic!(
            "out-of-model host failure: zks-paged ROM staging failed: {e}; no proof and no receipt produced"
        )
    })
}

pub(crate) struct PagedRom {
    table: PagedTable<u64>,
}

impl PagedRom {
    pub(crate) fn from_rows(store: &BlockStore, rows: &[Row]) -> Self {
        let table = checked(store.table(rows.len() * WORDS_PER_ROW, "pv-rom"));
        let mut buf = Vec::with_capacity(CHUNK_ROWS * WORDS_PER_ROW);
        let mut start = 0usize;
        for chunk in rows.chunks(CHUNK_ROWS) {
            buf.clear();
            for row in chunk {
                buf.extend_from_slice(&row.values());
                buf.push(u64::from(row.pmul8));
            }
            checked(table.store_range_direct(start, &buf));
            start += buf.len();
        }
        Self { table }
    }

    /// Load one ROM row by its `upc` index (bounded single-row read).
    pub(crate) fn load_row(&self, upc: usize) -> Row {
        let start = upc * WORDS_PER_ROW;
        assert!(start + WORDS_PER_ROW <= self.table.len(), "ROM upc out of range");
        let mut buf = [0u64; WORDS_PER_ROW];
        checked(self.table.load_range(start, &mut buf));
        row_from_words(&buf)
    }

    pub(crate) fn materialize(&self) -> Vec<Row> {
        let n_rows = self.table.len() / WORDS_PER_ROW;
        let mut out = Vec::with_capacity(n_rows);
        let mut buf = vec![0u64; CHUNK_ROWS * WORDS_PER_ROW];
        let mut start = 0usize;
        while start < n_rows {
            let n = (n_rows - start).min(CHUNK_ROWS);
            let want = n * WORDS_PER_ROW;
            checked(
                self.table
                    .load_range(start * WORDS_PER_ROW, &mut buf[..want]),
            );
            for words in buf[..want].as_chunks::<WORDS_PER_ROW>().0 {
                out.push(row_from_words(words));
            }
            start += n;
        }
        out
    }

    pub(crate) fn release(self) {
        checked(self.table.release());
    }
}

/// Inverse of `Row::values()` (in `COLUMNS` order) plus the trailing `pmul8`.
fn row_from_words(v: &[u64]) -> Row {
    assert_eq!(v.len(), WORDS_PER_ROW);
    let flag = |i: usize| v[i] != 0;
    Row {
        upc: v[0] as u32,
        rpc: v[1],
        rs1: v[2] as u8,
        rs2: v[3] as u8,
        rd: v[4] as u8,
        imm: v[5],
        kc: v[6],
        seq: v[7] as u32,
        tgt: v[8] as u32,
        head: flag(9),
        halted: flag(10),
        ecall: flag(11),
        trap: flag(12),
        b_imm: flag(13),
        sub: flag(14),
        w: flag(15),
        c_add: flag(16),
        e: flag(17),
        g: flag(18),
        f_ltu: flag(19),
        f_lts: flag(20),
        f_cmp: flag(21),
        g_slt: flag(22),
        f_eq: flag(23),
        br: flag(24),
        inv: flag(25),
        sh_imm: flag(26),
        mem: flag(27),
        a_h: flag(28),
        a_w: flag(29),
        a_d: flag(30),
        jalr: flag(31),
        ldsb: flag(32),
        ldsh: flag(33),
        ldsw: flag(34),
        bsel: v[35] as u8,
        ln: v[36] as u8,
        fill: v[37] as u8,
        st_w: v[38] as u8,
        q_lo: v[39],
        q_hi: v[40] as u8,
        pmul8: flag(41),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tagged_fd_count(tag: &str) -> usize {
        std::fs::read_dir("/proc/self/fd")
            .map(|d| {
                d.flatten()
                    .filter(|e| {
                        std::fs::read_link(e.path())
                            .map(|p| p.to_string_lossy().contains(tag))
                            .unwrap_or(false)
                    })
                    .count()
            })
            .unwrap_or(0)
    }

    #[test]
    fn paged_rom_roundtrips_all_row_fields_and_releases_tables() {
        const N: usize = (1 << 12) + 3;
        let rows: Vec<Row> = (0..N)
            .map(|i| Row {
                upc: i as u32,
                rpc: (i as u64) * 7,
                rs1: (i % 63) as u8,
                rs2: ((i / 3) % 63) as u8,
                rd: (i % 32) as u8,
                imm: 0xdead_beef_cafe_0000u64 ^ (i as u64),
                kc: (i as u64) << 3,
                seq: (i as u32) + 1,
                tgt: (i as u32) * 2,
                head: i % 2 == 0,
                halted: i % 3 == 0,
                ecall: i % 5 == 0,
                trap: i % 7 == 0,
                b_imm: i % 11 == 0,
                sub: i % 13 == 0,
                w: i % 17 == 0,
                c_add: i % 19 == 0,
                e: i % 23 == 0,
                g: i % 29 == 0,
                f_ltu: i % 31 == 0,
                f_lts: i % 37 == 0,
                f_cmp: i % 41 == 0,
                g_slt: i % 43 == 0,
                f_eq: i % 47 == 0,
                br: i % 53 == 0,
                inv: i % 59 == 0,
                sh_imm: i % 61 == 0,
                mem: i % 67 == 0,
                a_h: i % 71 == 0,
                a_w: i % 73 == 0,
                a_d: i % 79 == 0,
                jalr: i % 83 == 0,
                ldsb: i % 89 == 0,
                ldsh: i % 97 == 0,
                ldsw: i % 101 == 0,
                bsel: (i % 64) as u8,
                ln: (i % 256) as u8,
                fill: (i % 256) as u8,
                st_w: (i % 16) as u8,
                q_lo: (i as u64) << 5,
                q_hi: (i % 256) as u8,
                pmul8: i % 103 == 0,
            })
            .collect();
        let dir = std::env::temp_dir().join(format!("zks-paged-rom-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let tag = format!("pv-rom-test-{}", std::process::id());
        let store = BlockStore::new(zks_paged::Config {
            cache_bytes: 1 << 20,
            block_bytes: 4096,
            prefetch: 0,
            policy: zks_paged::Policy::Clock,
            scratch_dir: dir.clone(),
            tag: tag.clone(),
        })
        .unwrap();
        let before = tagged_fd_count(&tag);
        let staged = PagedRom::from_rows(&store, &rows);
        assert_eq!(staged.materialize(), rows);
        staged.release();
        assert_eq!(store.active_tables(), 0);
        assert_eq!(tagged_fd_count(&tag), before);
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
