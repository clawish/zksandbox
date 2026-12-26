//! Prover-side bytecode Shout plan builder. Mirrors `zks_protocol::common::ShoutPlan::new`
//! but reserves exact table-column sizes before filling, avoiding the
//! reallocate-and-copy growth from the verifier-shared builder (which stays
//! byte-compatible for the pinned verifier wasm).

use std::collections::BTreeMap;

use zks_circuit::circuit as cpu;
use zks_field::K;
use zks_memcheck::onehot::EvalClaim;
use zks_memcheck::paged::{PagedShoutTable, PagingPlan};
use zks_memcheck::shout::{ShoutClaims, ShoutParams, ShoutTable};
use zks_mosaic::Claim;
use zks_protocol::common::REG_IDX_COLS;
use zks_protocol::keygen::Derived;
use zks_sumcheck::{VerificationError, eq_table};

use zks_protocol::keygen::REG_A;

/// Prover-side Shout plan: the shared `ShoutParams`/`ShoutClaims` plus the
/// column table, either dense (small profiles / A<24) or in the shared bounded
/// `zks-paged` store (F-48e.4).
pub(crate) struct ProverShoutPlan {
    pub table: ShoutTableData,
    pub groups: Vec<ShoutClaims>,
    pub params: ShoutParams,
}

pub(crate) enum ShoutTableData {
    Dense(Vec<Vec<K>>),
    Paged(PagedShoutTable),
}

impl ShoutTable for ShoutTableData {
    fn ncols(&self) -> usize {
        match self {
            ShoutTableData::Dense(v) => v.ncols(),
            ShoutTableData::Paged(p) => p.ncols(),
        }
    }
    fn rows(&self) -> usize {
        match self {
            ShoutTableData::Dense(v) => v.rows(),
            ShoutTableData::Paged(p) => p.rows(),
        }
    }
    fn load_col_range(&self, h: usize, start: usize, out: &mut [K]) {
        match self {
            ShoutTableData::Dense(v) => v.load_col_range(h, start, out),
            ShoutTableData::Paged(p) => p.load_col_range(h, start, out),
        }
    }
}

/// Column sink: dense `Vec<Vec<K>>` or the shared paged Shout table. `add_col`
/// builds each column sequentially in bounded chunks, so paging never
/// materializes a dense `2^rom_a` column.
struct TableBuilder<'a> {
    paging: Option<&'a PagingPlan>,
    rows: usize,
    dense: Vec<Vec<K>>,
    paged: PagedShoutTable,
}

impl<'a> TableBuilder<'a> {
    fn new(rows: usize, paging: Option<&'a PagingPlan>) -> Self {
        TableBuilder { paging, rows, dense: Vec::new(), paged: PagedShoutTable::new() }
    }
    fn ncols(&self) -> usize {
        if self.paging.is_some() { self.paged.ncols() } else { self.dense.len() }
    }
    fn add_col(&mut self, values: impl Fn(usize) -> K) {
        match self.paging {
            Some(plan) => self.paged.add_column(plan, self.rows, values),
            None => {
                let mut col = Vec::with_capacity(self.rows);
                for k in 0..self.rows {
                    col.push(values(k));
                }
                self.dense.push(col);
            }
        }
    }
    fn finish(self) -> ShoutTableData {
        if self.paging.is_some() {
            ShoutTableData::Paged(self.paged)
        } else {
            ShoutTableData::Dense(self.dense)
        }
    }
}

pub(crate) fn build_shout_plan(
    derived: &Derived,
    n: usize,
    virt: &BTreeMap<&'static str, Claim>,
    reg_bits: &[K],
    sh_claims: &[EvalClaim],
    st_q: &EvalClaim,
    paging: Option<&PagingPlan>,
) -> Result<ProverShoutPlan, VerificationError> {
        let (n_rom, rows) = (derived.n_rom, 1usize << derived.rom_a);
        let mut table = TableBuilder::new(rows, paging);
        for nm in REG_IDX_COLS {
            for t in 0..REG_A {
                table.add_col(|k| {
                    if k < n_rom {
                        K::from_bit((derived.program.rom[k].get(nm).expect("index column") >> t) & 1 == 1)
                    } else {
                        K::ZERO
                    }
                });
            }
        }
        let mut groups: Vec<ShoutClaims> = Vec::new();

        // One derived column D_{field,rho}; returns its index.
        let derived_col = |table: &mut TableBuilder<'_>,
                           field_name: &str,
                           rho: &[K]|
         -> Result<usize, VerificationError> {
            let eq = eq_table(rho);
            let width = cpu::field(field_name).expect("ROM field name").width;
            if eq.len() != width {
                return Err(VerificationError::new("bad selector point length"));
            }
            let idx = table.ncols();
            table.add_col(|k| {
                if k >= n_rom {
                    return K::ZERO;
                }
                let (mut v, mut acc, mut o) = (
                    cpu::rom_fields(&derived.program.rom[k])
                        .get(field_name)
                        .expect("ROM field name"),
                    0u128,
                    0usize,
                );
                while v != 0 {
                    if v & 1 == 1 {
                        acc ^= eq[o].value();
                    }
                    v >>= 1;
                    o += 1;
                }
                K::from_u128(acc)
            });
            Ok(idx)
        };

        // A Spartan-owned group: fields share a width (hence `ol`) and
        // must share their cycle point.
        let spartan_group = |table: &mut TableBuilder<'_>,
                             groups: &mut Vec<ShoutClaims>,
                             fields: &[&str],
                             pre_cols: &[usize],
                             pre_rv: &[K]|
         -> Result<(), VerificationError> {
            let ol = cpu::field(fields[0])
                .expect("field name")
                .width
                .trailing_zeros() as usize;
            let mut pts: Vec<&Vec<K>> = Vec::with_capacity(fields.len());
            for f in fields {
                pts.push(
                    &virt
                        .get(f)
                        .ok_or_else(|| VerificationError::new("missing virtual claim"))?
                        .point,
                );
            }
            if pts.iter().any(|p| p[ol..] != pts[0][ol..]) {
                return Err(VerificationError::new(
                    "shout group at different cycle points",
                ));
            }
            let (mut cols, mut rv) = (pre_cols.to_vec(), pre_rv.to_vec());
            for f in fields {
                let cl = &virt[*f];
                cols.push(derived_col(table, f, &cl.point[..ol])?);
                rv.push(cl.value);
            }
            let c = pts[0][ol..].to_vec();
            if c.len() != n {
                return Err(VerificationError::new("bad cycle point length"));
            }
            groups.push(ShoutClaims {
                r_c: c,
                cols,
                rv,
                bits: None,
            });
            Ok(())
        };

        let idx_cols: Vec<usize> = (0..18).collect();
        spartan_group(
            &mut table,
            &mut groups,
            &["imm", "kc", "rpc", "rf", "Q_lo"],
            &idx_cols,
            reg_bits,
        )?;
        spartan_group(&mut table, &mut groups, &["upc", "seq", "tgt"], &[], &[])?;
        spartan_group(&mut table, &mut groups, &["Q_hi"], &[], &[])?;
        spartan_group(&mut table, &mut groups, &["st_w"], &[], &[])?;

        let (qlo, qhi) = (&sh_claims[1], &sh_claims[2]);
        let router_group = |table: &mut TableBuilder<'_>,
                            groups: &mut Vec<ShoutClaims>,
                            c: &[K],
                            specs: &[(&str, &[K], K)]|
         -> Result<(), VerificationError> {
            let (mut cols, mut rv) = (Vec::new(), Vec::new());
            for &(f, rho, val) in specs {
                cols.push(derived_col(table, f, rho)?);
                rv.push(val);
            }
            if c.len() != n {
                return Err(VerificationError::new("bad cycle point length"));
            }
            groups.push(ShoutClaims {
                r_c: c.to_vec(),
                cols,
                rv,
                bits: None,
            });
            Ok(())
        };
        router_group(
            &mut table,
            &mut groups,
            &qlo.point[6..],
            &[
                ("Q_lo", &qlo.point[..6], qlo.value),
                ("Q_hi", &qhi.point[..3], qhi.value),
            ],
        )?;
        router_group(
            &mut table,
            &mut groups,
            &st_q.point[2..],
            &[("st_w", &st_q.point[..2], st_q.value)],
        )?;

        Ok(ProverShoutPlan {
            table: table.finish(),
            groups,
            params: ShoutParams {
                name: "shout/bytecode".to_string(),
                a: derived.rom_a,
                d: derived.rom_d,
                n,
            },
        })
    }
