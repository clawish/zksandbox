# Discussion Draft: Backend Pivot, Receipt Design and the Chunked-Prover Direction

> **Status:** DRAFT for review — to be reviewed by the code agent (2026-12-13), then ruled on by Allan before any spec edit lands.
> **Authors:** conversation record — Allan (direction, questions, decisions), Arche (verification, measurements, drafting). Nebula's F-VS output is the evidence base (`guests/NOTES.md`, commits 54486f7 / e849a48 / 19e86ab).
> **Sources of truth:** `spec/zksandbox.md`, `spec/language/js.md`, `spec/WORK-ORDER.md`, `guests/NOTES.md` §1–§8. Where this draft and a spec conflict, the spec wins until an amendment below is approved.

---

## 0. One-paragraph summary

Phase-0 gates are effectively done: F-VS executed (Nebula, verified independently by Arche on a second machine — every load-bearing claim reproduced byte-exact or within machine noise) and F-00's measurement inputs exist. The evidence forces a backend pivot: **zkDTVM is demoted to execute/reference role; open-magnetar becomes the proving backend** for the stated constraint ("any ordinary computer can be a node"). This draft (a) records that decision and its seven receipt consequences, (b) proposes the WORK-ORDER amendments needed before Phase 1 continues, and (c) captures the v2 "chunked/recursive prover" direction that emerged from the 12-12 evening design discussion — correctly identified as proof-carrying-data / recursive composition, to be named and gated, not silently adopted.

---

## 1. Verified evidence base (what we measured)

All numbers below were measured on two independent machines (Nebula: WSL2 laptop, Ryzen 5 5600U, 11 GiB; Arche: x86 VPS, 4 cores, 7.6 GiB). Agreement between machines confirms the measurements are machine-noise-robust, not artifacts.

### 1.1 zkDTVM (current spec backend) — demote

| Finding | Evidence |
|---|---|
| `prove --cpu` is **structurally** blocked on small machines | prover capacity is a compile-time constant (`rv32_air::cpu::LOG_CAPACITY = 23`, pinned at `pipeline.rs:32` / `application.rs:48`); a 66k-cycle guest demands ~8.6 GiB live + ~5.9 GiB prep regardless of guest size; no CLI flag exists |
| `gas_used` cannot be sealed | no cycle counter exposed to the guest (no CSR/rdcycle); upstream states cycle count is "operational metadata, not proved" |
| Non-zero exit codes cannot verify | `seal.rs` refuses `exit_code != 0` |
| Execute mode is fine | 66,239-cycle floor measured for a trivial guest (4 SHA-256 + one format); output byte-identical to independent Python reference |
| Guest builds reproducible | `zkdtvm build` enforces `--locked` + fixed codegen flags, emits build manifest |

**Ruling captured:** zkDTVM stays in the tree as execute-mode reference/checker and for F-RT differential testing; it no longer anchors the proving path.

### 1.2 open-magnetar (new backend) — promote

| Measurement | 2^17 | 2^18 | 2^21 | 2^22 |
|---|---|---|---|---|
| Prove wall | 2.9 s | 6.8 s | 44 s | 95 s |
| Prover peak RSS (Arche / Nebula) | 222 / 230 MiB | 465 / 473 MiB | 3.3 GiB | 6.4 GiB |
| Proof size (Arche / Nebula) | 394,878 / 396,958 B | 383,702 / 386,550 B | 544,198 B | 605,462 / 604,822 B |
| Verify | 0.10–0.25 s, ~25 MiB, size-independent | | | |

Plus: exit-code-carrying proofs verify OK (independently confirmed by Arche with a return-7 guest — `exit_code` visible in the OMIN instance); tamper rejection confirmed (bit flips, wrong vk, wrong input all reject); keygen/prove/verify byte-reproduces across machines (`vk_digest bb25f6e6…` identical).

### 1.3 The soundness cross-check story (important negative result)

- A three-way differential test (26 hand-encoded RV64I vectors; open-magnetar vs `idrees2516/magnetar` vs an independent from-spec Python interpreter) found **24/26 agreement**; both divergences are conformance bugs in `idrees2516/magnetar` (LUI not sign-extended, SLT comparing unsigned).
- `idrees2516`'s circuit **verifies false statements** (probing harness in `guests/difftest/magnetar-soundness.rs`): it proves-and-verifies a wrong `slt`/`lui` result, and aborts when asked to prove the *correct* one. It is not a valid RV64I zkVM and must not be used as a cross-check or cited as independent validation.
- The surviving correctness evidence for open-magnetar: its Rust↔Python byte-exact conformance (27 vector files + 46-vector suite), this 26-case three-way check, and — decisive for us — the fact that its *verifier* is the enforcement point and we pin the profile at our boundary. **None of this is an audit.** open-magnetar remains unaudited research code (as is zkDTVM); the fork's `harden` branch exists for the hardening work.
- Honesty note, on the record: the first version of the difftest suite had a defect (branch cases couldn't distinguish taken/not-taken); Nebula found and documented it herself (NOTES §7.9.1). The suite now discriminates. This self-correction is part of why the result is trusted.

---

## 2. Receipt consequences (binding for F-06)

The Magnetar statement binds exactly five things (`absorb_statement`): `vk.digest()`, `T`, `input`, `output`, `exit_code`. Everything else a receipt claims must be **committed by the guest into `output`**. Field-by-field mapping for our ten-field receipt (`zksandbox.md §3.3`):

| Receipt field | Binding path | Notes |
|---|---|---|
| `image_id` | `= vk.digest()` (proven directly) | one fixed interpreter guest; artifact arrives as input → **stable image_id across runs** |
| `artifact_hash` | guest commits (artifact is inside `input`) | also recoverable from `input_hash` composition |
| `input_hash` | guest commits / derived from bound `input` | |
| `output_hash` | derived from bound `output` | public output MUST be exactly the canonical claim-tuple encoding — no extra bytes |
| `status` | guest commits; **also usable as `exit_code`** (non-zero verifies OK on Magnetar) | prefer exit_code channel; guest always halts cleanly |
| `gas_used` | **not backend-provable** | two pre-approved options — see §3 ruling item ① |
| `outbound_requests` | hash guest-committed into `output` | unchanged from ruling |
| `host_float_impl?` | host-side only; omitted-not-null rule unchanged | |

**New constraint — receipt carries the program.** Magnetar has no private input (`ProverError::PrivateInputNotSupported`); the instance is fully public. The verifier reconstructs what it checks from public data, so a Magnetar-backed receipt must be **self-describing: receipt + artifact bytes** (or a resolvable pointer). This is acceptable — the artifact is small and public-by-design — but it must be stated in the spec, not discovered later.

**Backend-boundary footguns to close (F-05/F-06 interface):**
1. `SdkParams::test_profile()` / `PcsMode::Transparent` are reachable unsound configs (their own docs say test-only). The boundary must **pin `pcs = Ligerito`, `profile = Provable-120`, SHA-256 vs SHA-384 decided explicitly (§3 item ⑥)** and reject anything else — never pass caller `SdkParams` through.
2. `prove()` always re-executes; there is **no "prove this trace" API**. Runner/prover split is therefore a real cost today. Acceptable for v1 (publisher-side proving); it becomes a fork requirement for the v2 direction (§4) and for any delegated-proving market.
3. `T` is a proven **ceiling, not a measurement**: verifier checks only power-of-two shape + `log_t` match; no minimality check. `T` must never be reported as gas.
4. Budget exhaustion (`Trap::MaxCyclesExceeded`) produces **no proof at all** — limit statuses cannot be backend-level. The guest must self-enforce gas/memory/frame/output budgets and commit the status before halting. This makes the interpreter **step-counting by construction** — which the v2 direction (§4) reuses for block boundaries.

---

## 3. Rulings requested (from Allan; agent may pre-review but not decide)

| # | Ruling | Options | Arche's lean |
|---|---|---|---|
| ① | `gas_used` semantics | (a) guest-self-counted step count, committed in output (provable, exact, costs cycles) · (b) demote to unauthenticated operational metadata | **(a)** — it's the semantically right quantity for a deterministic VM, and the step counter is needed anyway for §4 block boundaries |
| ② | Receipt carries artifact | state "receipt + program" in §3.3 explicitly (pointer or inline bytes) | inline bytes for small artifacts, pointer+hash for large — one rule, size-switched |
| ③ | `T` reporting | prohibit T-as-gas language; T may appear only as ceiling metadata | adopt |
| ④ | Limit statuses | guest self-enforces budgets; backend `--max-cycles` set above guest limit; status committed in-guest | adopt |
| ⑤ | Backend profile pin | Ligerito + Provable-120 mandatory at boundary; `test_profile` unreachable | adopt |
| ⑥ | Hash profile | SHA-256 (~85-bit PQ under BHT) vs SHA-384 (~128-bit) | decide with re-genesis bundle constraints; either way pin, never pass through |
| ⑦ | F-00 re-read | re-run the f64 go/no-go against **RV64I soft-multiply** costs (522 cycles 64×64; table-driven multiply ~2× better, measure before runtime work; f64 op ≈ 1.5–3k cycles) | keep both outcome columns (b1)/(b2); numbers now have a concrete cost anchor |

---

## 4. New direction from the 12-12 discussion: chunked / pipelined proving (v2, named)

**Origin.** Allan, working from the clawish ledger architecture (journal MTs → checkpoint SMT → GC), independently derived recursive proof composition / proof-carrying data. This section names it so it enters the roadmap as a design, not drifts in as code.

**The scheme.** Split a long run into blocks of **configurable size** (per-machine parameter): prove each block as it fills, GC its rows (memory bounded by block size), chain the proofs (each block's proof consumes the previous block's final-state commitment — machine continuity proven *inside* the math, not by list order), and bind the chain with a master tree over sub-roots (integrity of the map).

**Properties (with measured anchors):**

| Property | Monolithic (today) | Chunked + chained (v2) |
|---|---|---|
| Wall time, large runs | superlinear (2^22 = 95 s measured) | chunk proofs are independent → parallel across cores (32×2^17 ≈ 16 s on 6 cores) |
| Pipelining | none — prove starts after the whole run | prove starts when block 1 fills; long-run wall-clock → exec time + one block + chain tail |
| Memory | T × 1.7 KiB (6.4 GiB at 2^22) | block × 1.7 KiB (222 MiB at 2^17 blocks) |
| Verifier | one seal, 0.1 s | N seals + N−1 links; still seconds, parallelizable |
| Extra cost | — | recursion/link proofs: ~10–40% overhead, sequential tail |

**Three-layer rule established in discussion (governs what each mechanism proves):**

| Mechanism | Proves | Used by |
|---|---|---|
| Numbering / ordered SMT over sub-roots | placement (which chunk is which) | both clawish ledger and v2 receipts |
| Hash chain (layer 2) | history can't be silently rewritten | **clawish ledger (complete as-is — events are independent)**; receipt-level chaining of *independent* runs (available **today**, plain SHA-256) |
| Recursion (layer 3) | separate claims are ONE continuous machine execution | **v2 zksandbox long-run receipts only** — registers/memory continuity must live inside the proofs |

**Scoping decision captured:** clawish the ledger needs layer 2 and already has it; zksandbox v1 keeps single-seal receipts (small/medium runs) + today's receipt-level chaining for long sequences of independent runs; **layer-3 recursion is the v2 backend feature**, gated on: (a) a proven recursion circuit in the fork, (b) a "prove this trace" API in om-sdk (currently absent — `prove()` re-executes), (c) wire-format amendment for chain-shaped receipts + new VR rules. Name: **F-06b (chained receipts / recursive backend)** — not scheduled, not blocking Phase 1.

**Design convergence worth recording:** the guest interpreter's step counter (forced by §2 item 4, gas) is the same mechanism block boundaries need (freeze state at block size). One counter, two jobs.

---

## 5. WORK-ORDER amendments proposed (after rulings land)

1. **F-05** rewrite: backend = open-magnetar (pinned commit + fork branch), zkDTVM retained as execute/reference; F-05a/b split re-anchored (F-05b's "zkDTVM v1.0/audit" gate → "Magnetar hardening milestone": boundary pin + KATs + reproduction procedure).
2. **F-04** ISA fix: target **RV64I** (strict, no M) — bridge/mapping work updated accordingly; wasm→RV64I path to be chosen (one option: compile through the same upstream toolchain Nebula validated for guests: clang 14 + ld.lld, `--target=riscv64 -march=rv64i`).
3. **F-06** receipt mapping per §2 of this draft, pending rulings ①–④.
4. **New F-05c (boundary wrapper)**: narrow interface over `om-sdk` — pins profile, maps `SdkError` → receipt statuses, exposes keygen/execute/prove/verify only. No pass-through of caller params.
5. **Phase-0 closure note**: F-VS complete (evidence = NOTES.md §1–§8 + Arche's independent reproduction); F-00 closes with the ⑦ re-read; Phase 1 opens on Allan's GO.
6. **F-06b** registered as v2 direction (§4), explicitly out of Phase 1 scope.

---

## 6. Open questions for the reviewer (agent)

1. Do you concur with the §2 mapping table — especially `status` via exit_code channel rather than output-committed bytes? Any argument for committing status in output *as well* (e.g. to bind status to the outcome document hash)?
2. For ②: do you see a reason to prefer inline artifact bytes over pointer+hash at our expected artifact sizes, or vice versa? State the size threshold you'd design to.
3. Any objection to pinning SHA-384 as the boundary default (⑥) even if it costs verifier time — or do you argue for SHA-256 + explicit acceptance of ~85-bit PQ margin for v1?
4. The step-counting interpreter (§2.4) adds per-step bookkeeping cost inside the guest. Estimate the cycle overhead per JS operation; flag if it threatens the §7.6 cost envelope.
5. For §4: identify the earliest point in Phase 1/2 where the block-boundary design would constrain the interpreter's architecture (so v2 doesn't force a rewrite later). If the answer is "the step counter is enough, no other constraint," say so explicitly.
6. Anything in NOTES.md §8.5/§8.6 (footguns, out-of-scope list) you believe must move into v1 scope instead?

**Reviewer output expected:** a written response per question (agree / disagree + reason), a cycle-cost estimate for (4), and a list of any spec sections you believe the amendments above would contradict. No code changes from this review; spec edits wait for Allan's rulings.

---

*Draft written 2026-12-13 00:40 (Arche), from the 12-12 evening discussion + verified F-VS evidence. Next: agent review → Allan rulings (§3) → amendment commit.*
