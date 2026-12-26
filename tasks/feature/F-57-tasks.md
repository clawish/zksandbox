# F-57 — PCS (Ligerito) commit/open performance

**Status:** OPEN backlog (owner 2026-12-26). **Order:** after F-55/F-56 or when
owner prioritizes; coordinate with F-48e.4 memory migration (PCS open/commit is
the batch peak). **Type:** feature/optimization; no proof, transcript, receipt,
T, image, wire, PCS profile (`ligerito`/`provable-120`/`sha384`) or verifier
change.

Context: after P-12 sparse Twist, PCS open/commit is the next dominant prover
phase (old P-03 profile: CT `pcs open` ~3.0 s out of 44 s; F-48e.4 stage 1
reports batch process peak ~2.2 GiB dominated by PCS-open heap ~1.9 GiB).
PCS commits to the packed witness `g`, **not** the Twist `hist`/`vtab` tables,
so sparse Twist does not reduce PCS work. Working note:
[`../../spec/notes/prover-speed-levers-2026-12-26.md`](../../spec/notes/prover-speed-levers-2026-12-26.md);
PCS technique reference: `engine/docs/spec/04-pcs.md` §4.4–4.8.

## Job

1. **Profile first** on the box (echo, CT T=262,144, batch T=2^20) with
   `ZKS_TRACE=1` + temporary timers for `commit_packed`/`commit_stripped`
   (pack, NTT encode, leaf/SHA-384 hashing, Merkle tree) and
   `open_packed`/`open_inner_repack` (ring switch/repack0, per-level sumcheck,
   folded-level NTT/hash/commit, query columns + Merkle multi-path, dense
   copies/allocations, final polynomial). Record RSS at each sub-step.
2. **Low-risk implementation fixes:** eliminate/clone-free `f.clone()`,
   `f_next.clone()`, `columns_consuming` copies, reuse buffers; avoid
   recomputing/re-encoding columns where the protocol allows; batch/chunk leaf
   hashing and Merkle construction (keep SHA-384 output identical); use
   existing rayon paths more consistently; check `RAYON_NUM_THREADS=1` vs
   default proof hashes are byte-identical.
3. **Deeper CPU optimization:** parallel/batched NTT and SHA-384/Merkle
   (SHA-NI/vectorized SHA if available), cache-friendly column blocks, field
   arithmetic improvements where NTT/sumcheck are hot; no change to parameters
   `(n, ks, rs, ts, gs)`, transcript labels, query sampling, or proof bytes.
4. **Coordinate with F-48e.4 memory work:** large PCS `Vec<K>`/Merkle tables and
   temporaries should use the shared `zks-paged` store / streaming budget when
   that is ready; do not create a second cache or duplicate F-48e migration
   work. Streaming the flat packed witness `g` (segment stream into the shared
   store, drop sources, stream `eq(r_G, offset)` evaluations) is owned by
   F-48e.4 as a memory change, not by F-57; if F-57's pack/repack or buffer
   reuse touches the same path, coordinate so proof bytes stay identical and
   the two changes do not duplicate each other. Keep the hard-cap claim owned
   by F-48e.5.
5. **GPU is out of scope** (F-43 separate); no protocol change to reduce proof
   size/parameters inside F-57.

## Acceptance

- Baseline + after timings (sub-step + total wall, peak RSS, p50/p95 if
  feasible) on the same box for echo, CT and batch; honest host statement.
- Proof bytes byte-identical to CT `0e70358d…fe9985` (467,670 B), batch
  `6dab3860…38ea` (569,414 B), echo baseline; `zks verify`/`zks run` OK.
- vector 102/102, GC gate PASS, V-05 mandatory 11/11, verifier wasm
  `3e1f19c3…` unchanged, no profile/vk/image change.
- Profile evidence and optimizations gated/measured; update spec/notes/docs and
  TASKS/PLAN; report honest gains/limits (likely ~1.5–3× implementation-level,
  not a guaranteed 10×).
