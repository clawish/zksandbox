//! Prover-side bytecode Shout plan builder. Mirrors `zks_protocol::common::ShoutPlan::new`
//! but reserves exact table-column sizes before filling, avoiding the
//! reallocate-and-copy growth from the verifier-shared builder (which stays
//! byte-compatible for the pinned verifier wasm).

use std::collections::BTreeMap;

use zks_circuit::circuit as cpu;
use zks_field::K;
use zks_memcheck::onehot::EvalClaim;
use zks_memcheck::shout::{ShoutClaims, ShoutParams};
use zks_mosaic::Claim;
use zks_protocol::common::{REG_IDX_COLS, ShoutPlan};
use zks_protocol::keygen::Derived;
use zks_sumcheck::{VerificationError, eq_table};

use zks_protocol::keygen::REG_A;

pub(crate) fn build_shout_plan(
    derived: &Derived,
    n: usize,
    virt: &BTreeMap<&'static str, Claim>,
    reg_bits: &[K],
    sh_claims: &[EvalClaim],
    st_q: &EvalClaim,
) -> Result<ShoutPlan, VerificationError> {
        let (n_rom, rows) = (derived.n_rom, 1usize << derived.rom_a);
        let mut table: Vec<Vec<K>> = Vec::new();
        for nm in REG_IDX_COLS {
            for t in 0..REG_A {
                let mut col: Vec<K> = Vec::with_capacity(rows);
                col.extend((0..n_rom).map(|k| {
                    K::from_bit((derived.rom[k].get(nm).expect("index column") >> t) & 1 == 1)
                }));
                col.resize(rows, K::ZERO);
                table.push(col);
            }
        }
        let mut groups: Vec<ShoutClaims> = Vec::new();

        // One derived column D_{field,rho}; returns its index.
        let derived_col = |table: &mut Vec<Vec<K>>,
                           field_name: &str,
                           rho: &[K]|
         -> Result<usize, VerificationError> {
            let eq = eq_table(rho);
            let width = cpu::field(field_name).expect("ROM field name").width;
            if eq.len() != width {
                return Err(VerificationError::new("bad selector point length"));
            }
            let mut col: Vec<K> = Vec::with_capacity(rows);
            col.extend((0..n_rom).map(|k| {
                let (mut v, mut acc, mut o) = (
                    derived.rom_fields[k]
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
            }));
            col.resize(rows, K::ZERO);
            table.push(col);
            Ok(table.len() - 1)
        };

        // A Spartan-owned group: fields share a width (hence `ol`) and
        // must share their cycle point.
        let spartan_group = |table: &mut Vec<Vec<K>>,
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
        let router_group = |table: &mut Vec<Vec<K>>,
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

        Ok(ShoutPlan {
            table,
            groups,
            params: ShoutParams {
                name: "shout/bytecode".to_string(),
                a: derived.rom_a,
                d: derived.rom_d,
                n,
            },
        })
    }
