//! F-48e.4 slice-3g: Spartan R1CS relations staged in the proof's own paged
//! store until Virtual Spartan consumes them.
//!
//! `Derived.rels` (~9.4 MiB for the batch program) is built at keygen and only
//! read by Virtual Spartan, after witness, G, commit and both Twist setup
//! phases. Staging its sparse matrix entries as `(row, col, K)` quadruples in
//! bounded chunks frees the dense `Vec<R1CS>` from the peak resident floor;
//! `materialize` rebuilds the exact `R1CS` values before `spartan::prove`.

use zks_paged::{BlockStore, PagedError, PagedTable};
use zks_spartan::r1cs::{RelationField, SparseMatrix, R1CS};

const WORDS_PER_ENTRY: usize = 4;
const CHUNK_ENTRIES: usize = 1 << 12;

fn checked<T>(r: Result<T, PagedError>) -> T {
    r.unwrap_or_else(|e| {
        panic!(
            "out-of-model host failure: zks-paged R1CS staging failed: {e}; no proof and no receipt produced"
        )
    })
}

struct PagedMatrix {
    table: PagedTable<u64>,
    rho: usize,
    nu: usize,
}

pub(crate) struct PagedRels {
    entries: Vec<(RelationField, usize, usize, [PagedMatrix; 3])>,
}

impl PagedRels {
    pub(crate) fn from_rels(store: &BlockStore, rels: &[R1CS]) -> Self {
        let mut entries = Vec::with_capacity(rels.len());
        for s in rels {
            let mut mats = Vec::with_capacity(3);
            for (mi, m) in s.mats().iter().enumerate() {
                let src = m.entries();
                let table =
                    checked(store.table(src.len() * WORDS_PER_ENTRY, &format!("pv-rel-{mi}")));
                let mut buf = Vec::with_capacity(CHUNK_ENTRIES * WORDS_PER_ENTRY);
                let mut start = 0usize;
                for chunk in src.chunks(CHUNK_ENTRIES) {
                    buf.clear();
                    for &(r, c, v) in chunk {
                        let raw = v.value();
                        buf.push(r as u64);
                        buf.push(c as u64);
                        buf.push(raw as u64);
                        buf.push((raw >> 64) as u64);
                    }
                    checked(table.store_range_direct(start, &buf));
                    start += buf.len();
                }
                mats.push(PagedMatrix {
                    table,
                    rho: m.rho,
                    nu: m.nu,
                });
            }
            entries.push((
                s.field,
                s.rho,
                s.nu,
                [mats.remove(0), mats.remove(0), mats.remove(0)],
            ));
        }
        Self { entries }
    }

    pub(crate) fn materialize(&self) -> Vec<R1CS> {
        self.entries
            .iter()
            .map(|(field, rho, nu, mats)| {
                let rebuilt: Vec<SparseMatrix> = mats
                    .iter()
                    .map(|pm| {
                        let n = pm.table.len() / WORDS_PER_ENTRY;
                        let mut out = Vec::with_capacity(n);
                        let mut buf = vec![0u64; CHUNK_ENTRIES * WORDS_PER_ENTRY];
                        let mut start = 0usize;
                        while start < n {
                            let cnt = (n - start).min(CHUNK_ENTRIES);
                            let want = cnt * WORDS_PER_ENTRY;
                            checked(
                                pm.table
                                    .load_range(start * WORDS_PER_ENTRY, &mut buf[..want]),
                            );
                            for w in buf[..want].as_chunks::<WORDS_PER_ENTRY>().0 {
                                let val = (w[2] as u128) | ((w[3] as u128) << 64);
                                out.push((
                                    (w[0] as usize, w[1] as usize),
                                    zks_field::K::from_u128(val),
                                ));
                            }
                            start += cnt;
                        }
                        SparseMatrix::new(pm.rho, pm.nu, out)
                    })
                    .collect();
                let mut it = rebuilt.into_iter();
                R1CS::new(
                    *field,
                    *rho,
                    *nu,
                    it.next().unwrap(),
                    it.next().unwrap(),
                    it.next().unwrap(),
                )
            })
            .collect()
    }

    pub(crate) fn release(self) {
        for (_, _, _, mats) in self.entries {
            for m in mats {
                checked(m.table.release());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zks_field::K;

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
    fn paged_rels_roundtrip_entries_and_release_tables() {
        let entries: Vec<((usize, usize), K)> = (0..(CHUNK_ENTRIES + 7))
            .map(|i| ((i % 17, (i * 7) % 23), K::from_u128(1 + i as u128)))
            .collect();
        let mk = |rho: usize, nu: usize, shift: u128| {
            SparseMatrix::new(
                rho,
                nu,
                entries
                    .iter()
                    .map(|&((r, c), v)| ((r, c), v + K::from_u128(shift)))
                    .collect::<Vec<_>>(),
            )
        };
        let mk_b = |rho: usize, nu: usize, shift: u128| {
            SparseMatrix::new(
                rho,
                nu,
                entries
                    .iter()
                    .map(|&((r, c), v)| ((r, c), K::from_u128((v.value() + shift) & 1)))
                    .collect::<Vec<_>>(),
            )
        };
        let rels = vec![
            R1CS::new(
                RelationField::B,
                5,
                6,
                mk_b(5, 6, 0),
                mk_b(5, 6, 1),
                mk_b(5, 6, 2),
            ),
            R1CS::new(
                RelationField::K,
                5,
                6,
                mk(5, 6, 3),
                mk(5, 6, 4),
                mk(5, 6, 5),
            ),
        ];
        let dir = std::env::temp_dir().join(format!("zks-paged-rels-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let tag = format!("pv-rels-test-{}", std::process::id());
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
        let staged = PagedRels::from_rels(&store, &rels);
        assert_eq!(staged.materialize(), rels);
        staged.release();
        assert_eq!(store.active_tables(), 0);
        assert_eq!(tagged_fd_count(&tag), before);
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
