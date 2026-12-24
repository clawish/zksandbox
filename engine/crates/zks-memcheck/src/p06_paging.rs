//! P-06 probe: feature-gated (`p06-paging`) explicit bounded paging of the
//! dense A=24 address-round tables (`hist`, `vtab`) in `rw_sumcheck_sparse`.
//!
//! Neither this module nor `p06-blockstore` is compiled into the default
//! production binary. It replaces the three dense `Vec<K>` tables (768 MiB at
//! A=24) with `PagedTable<K>` backed by unlinked ordinary files and a bounded
//! CLOCK/LRU cache of `pread`/`pwrite` buffers. All field arithmetic, the
//! transcript, and the emitted proof bytes are identical to the in-memory path.
//!
//! Configuration (probe-only env vars, read once):
//!   ZKS_P06_RAM=<bytes|Nm>   cache budget (default 256m)
//!   ZKS_P06_BLOCK=<bytes|Nk> block size      (default 256k)
//!   ZKS_P06_PREFETCH=<n>     sequential prefetch depth (default 2)
//!   ZKS_P06_POLICY=clock|lru (default clock)
//!   ZKS_P06_DIR=<path>       backing file dir (default ~/.zksandbox/tmp/p06)
//!   ZKS_P06_STATS=1          print [p06-blockstore] stats line to stderr

use std::path::PathBuf;
use std::sync::OnceLock;

use p06_blockstore::{BlockStore, Config, Policy};
use zks_field::K;
use zks_sumcheck::interpolate_eval;

use crate::lazy::WordEval;
use crate::twist::{PhiEval, RwView, WriteLog, entry_val};
use zks_sumcheck::SumcheckProof;
use zks_transcript::Transcript;

fn parse_size(s: &str) -> usize {
    let s = s.trim().to_ascii_lowercase();
    let digits: String = s.chars().take_while(|c| c.is_ascii_digit()).collect();
    let n: usize = digits.parse().unwrap_or(0);
    let suffix = &s[digits.len()..];
    match suffix {
        "" | "b" => n,
        "k" | "kb" => n << 10,
        "m" | "mb" => n << 20,
        "g" | "gb" => n << 30,
        _ => n,
    }
}

pub fn store() -> &'static BlockStore {
    static STORE: OnceLock<BlockStore> = OnceLock::new();
    STORE.get_or_init(|| {
        let ram = std::env::var("ZKS_P06_RAM").map(|v| parse_size(&v)).unwrap_or(256 << 20);
        let block = std::env::var("ZKS_P06_BLOCK").map(|v| parse_size(&v)).unwrap_or(256 << 10);
        let prefetch = std::env::var("ZKS_P06_PREFETCH")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(2);
        let policy = match std::env::var("ZKS_P06_POLICY").as_deref() {
            Ok("lru") => Policy::Lru,
            _ => Policy::Clock,
        };
        let dir = std::env::var("ZKS_P06_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|_| {
                PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| "/tmp".into()))
                    .join(".zksandbox/tmp/p06")
            });
        let cfg = Config {
            ram_budget: ram,
            block_bytes: block,
            prefetch,
            policy,
            dir,
            tag: "p06".into(),
        };
        eprintln!(
            "[p06-init] ram_budget={} block_bytes={} prefetch={} policy={:?} dir={}",
            cfg.ram_budget, cfg.block_bytes, cfg.prefetch, cfg.policy, cfg.dir.display()
        );
        BlockStore::new(cfg)
    })
}

/// Paged replacement for the address rounds of `rw_sumcheck_sparse`.
/// Returns the same `(SumcheckProof, challenges, table MLEs)` triple.
#[allow(clippy::too_many_arguments)]
pub fn rw_sumcheck_address_rounds(
    a: usize,
    np: usize,
    alpha0: &[K],
    alphas: &[Vec<K>],
    beta: &[K],
    m0: &[u64],
    witness_r_o: &[K],
    view: &RwView<'_>,
    log: &WriteLog,
    transcript: &mut Transcript,
    msg_label: &[u8],
    chal_label: &[u8],
    msgs: &mut Vec<Vec<K>>,
    rs: &mut Vec<K>,
    mut cur: K,
) -> (SumcheckProof, Vec<K>, Vec<K>) {
    let p = np - 1;
    let nk = 1usize << a;
    assert_eq!(m0.len(), nk, "p06: m0 length");

    let store = store();
    let mut tables: Vec<p06_blockstore::PagedTable<K>> =
        (0..np).map(|x| store.table(nk, &format!("hist{x}"))).collect();
    let mut vtab: p06_blockstore::PagedTable<K> = store.table(nk, "vtab");

    // Sequential initialization of vtab from M_0 (one chunk at a time), then
    // sequential override of active cells in ascending key order.
    let ie = WordEval::new(witness_r_o);
    let chunk = (store.config().block_bytes / std::mem::size_of::<K>()).min(1 << 14);
    let mut buf = vec![K::ZERO; chunk];
    let mut start = 0usize;
    while start < nk {
        let n = (nk - start).min(chunk);
        for j in 0..n {
            buf[j] = ie.eval(m0[start + j]);
        }
        vtab.store_range(start, &buf[..n]);
        start += n;
    }
    for (ai, &k) in log.active.iter().enumerate() {
        vtab.set(k as usize, log.v_group_active(ai, 0));
    }
    // hist starts zero-filled (sparse file); active entries are in ascending
    // key order from both WriteLog and the per-cycle counting sort.
    for (x, h) in tables.iter_mut().enumerate() {
        let (ks, vs) = view.entries(0, x);
        for (i, &k) in ks.iter().enumerate() {
            h.set(k as usize, h.get(k as usize) + entry_val(vs, i));
        }
    }
    let (eq0, inc0) = (view.eq(0), view.inc(0));

    let mut phi_const: Vec<K> = (0..np).map(|x| alpha0[x]).collect();
    let mut phi_coefs: Vec<Vec<K>> = (0..np).map(|x| alphas[x][..a].to_vec()).collect();
    let ts: Vec<K> = (0..4).map(|k| K::t(k as u128)).collect();
    // Each pair (2i, 2i+1) consumes two consecutive elements; scan in chunks
    // of `2 * scan_chunk` elements so every load is strictly sequential.
    let scan_chunk = (store.config().block_bytes / std::mem::size_of::<K>())
        .min(1 << 14)
        .max(2);
    let mut h_buf = vec![K::ZERO; np * scan_chunk * 2];
    let mut v_buf = vec![K::ZERO; scan_chunk * 2];
    let mut phi_buf = vec![K::ZERO; np];

    for round in 0..a {
        let remaining = a - round;
        let half = 1usize << (remaining - 1);
        let luts: Vec<PhiEval> = (0..np)
            .map(|x| PhiEval::new(phi_const[x], &phi_coefs[x][1..]))
            .collect();
        let alow: Vec<K> = (0..np).map(|x| phi_coefs[x][0]).collect();

        let mut ev = [K::ZERO; 4];
        let mut i0 = 0usize;
        while i0 < half {
            let count = (half - i0).min(scan_chunk);
            let lo = 2 * i0;
            vtab.load_range(lo, &mut v_buf[..2 * count]);
            for x in 0..np {
                tables[x].load_range(
                    lo,
                    &mut h_buf[x * scan_chunk * 2..x * scan_chunk * 2 + 2 * count],
                );
            }
            for j in 0..count {
                let v0 = v_buf[2 * j];
                let dv = v0 + v_buf[2 * j + 1];
                for x in 0..np {
                    phi_buf[x] = luts[x].eval(i0 + j);
                }
                let mut vals = [K::ZERO; 4];
                for (t, &tv) in ts.iter().enumerate() {
                    let vt = v0 + tv * dv;
                    let mut acc = K::ZERO;
                    for x in 0..np {
                        let hl = h_buf[x * scan_chunk * 2 + 2 * j];
                        let hh = h_buf[x * scan_chunk * 2 + 2 * j + 1];
                        let ht = hl + tv * (hl + hh);
                        let ph = phi_buf[x] + tv * alow[x];
                        acc += beta[x] * ht * (vt + ph);
                    }
                    let hp = h_buf[p * scan_chunk * 2 + 2 * j]
                        + tv * (h_buf[p * scan_chunk * 2 + 2 * j]
                            + h_buf[p * scan_chunk * 2 + 2 * j + 1]);
                    acc += beta[p] * hp * inc0;
                    vals[t] = eq0 * acc;
                }
                for k in 0..4 {
                    ev[k] += vals[k];
                }
            }
            i0 += count;
        }
        assert_eq!(ev[0] + ev[1], cur, "claim inconsistent with tables (g(0)+g(1) != claim)");
        let mut msg = vec![ev[0]];
        msg.extend_from_slice(&ev[2..]);
        transcript.absorb_ks(msg_label, &msg);
        let chal = transcript.challenge_k(chal_label);
        msgs.push(msg);
        rs.push(chal);
        cur = interpolate_eval(&ev, chal);

        let binder = |a: K, b: K| a + chal * (a + b);
        for tb in &mut tables {
            tb.fold_in_place_with(binder);
        }
        vtab.fold_in_place_with(binder);
        for x in 0..np {
            let low = phi_coefs[x][0];
            phi_const[x] += chal * low;
            phi_coefs[x].remove(0);
        }
    }
    let mut mles = Vec::with_capacity(3 + np);
    mles.push(eq0);
    mles.push(vtab.get(0));
    mles.push(inc0);
    for tb in &tables {
        mles.push(tb.get(0));
    }
    if std::env::var_os("ZKS_P06_STATS").is_some() {
        eprintln!("{}", store.stats_line());
    }
    (SumcheckProof { round_msgs: std::mem::take(msgs) }, std::mem::take(rs), mles)
}
