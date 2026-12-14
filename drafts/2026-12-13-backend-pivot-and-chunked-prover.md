# Discussion Draft: Backend Pivot, Receipt Design and the Chunked-Prover Direction

> **Status:** DRAFT for review — to be reviewed by the code agent (2026-12-13), then ruled on by Allan before any spec edit lands.
>
> ---
> ## ⚠️ STATUS: APPLIED / SUPERSEDED IN PART (added 2026-12-14 17:50)
>
> This draft was **ruled on and largely applied**; it is now a historical record, not a
> pending proposal. Read it with `spec/zksandbox.md` and `spec/WORK-ORDER.md` as the sources of
> truth. Specifically:
>
> - **Applied:** the backend pivot (open-magnetar is the proving backend), the receipt
>   consequences, the guest→interpreter rename (§7, applied 12-13 20:18), the precompile menu
>   (§3.6, ruled 12-14 00:47).
> - **Superseded:** §8.4's M-extension trade and the F-04m trigger — **12-13 23:42: multiply and
>   divide become precompiles; the M extension is not planned.** Do not re-open F-04m from this file.
> - **Stale paths:** every `guests/NOTES.md` reference is now **`probes/NOTES.md`**.
>   `guests/NOTES.md` no longer exists.
> - **Stale target:** `js.md:42` is now "RV64I strict (no M)", not RV32IM.
> - **⑦ F-00 re-read: DONE.** Ran twice on 12-14. Allan ruled **outcome (a)** at 14:54 —
>   v1 ships `floats: true`; (b1)/(b2) declined on language grounds. The F-00 arithmetic half is
>   measured and oracle-verified. **Still owed: a working f64 `numberToString`** — an anchored
>   draft exists at `probes/f00-numeric/fmt2.c` (6/14 named cases pass); see the probe README.
> - **Open questions that are genuinely still open:** Q10 (out-of-core proving), and F-04p
>   (blocked on OQ 13 — answered 12-14 in `docs/oq13-gadget-decode.md`; the precompiles
>   themselves do not exist yet).
> **Authors:** conversation record — Allan (direction, questions, decisions), Arche (verification, measurements, drafting). Nebula's F-VS output is the evidence base (`guests/NOTES.md`, commits 54486f7 / e849a48 / 19e86ab).
> **Sources of truth:** `spec/zksandbox.md`, `spec/language/js.md`, `spec/WORK-ORDER.md`, `guests/NOTES.md` §1–§8. Where this draft and a spec conflict, the spec wins until an amendment below is approved.

---

## 0. One-paragraph summary

Phase-0 gates are effectively done: F-VS executed (Nebula, verified independently by Arche on a second machine — every load-bearing claim reproduced byte-exact or within machine noise) and F-00's measurement inputs exist. The evidence forces a backend pivot: **zkDTVM is demoted to execute/reference role; open-magnetar becomes the proving backend** for the stated constraint ("any ordinary computer can be a node"). This draft (a) records that decision and its seven receipt consequences, (b) proposes the WORK-ORDER amendments needed before Phase 1 continues, and (c) captures the v2 "chunked/recursive prover" direction that emerged from the 12-12 evening design discussion — correctly identified as proof-carrying-data / recursive composition, to be named and gated, not silently adopted. It also records (d) a terminology amendment: rename the product "guest" → **interpreter** (§7), added 12-13 after the host/guest teaching arc.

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
| `image_id` | `= vk.digest()` (proven directly) | one fixed interpreter; artifact arrives as input → **stable image_id across runs** |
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
| ① | `gas_used` semantics | (a) interpreter-self-counted step count, committed in the bound claim tuple (provable, exact, ≈2 cycles/step) · (b) demote to unauthenticated operational metadata | **RULED (a)** — Allan, 2026-12-13 22:31: "need self count". Applied to spec/zksandbox.md §1.1/§3.3, js.md §4.1/§4.3, WORK-ORDER F-RT. |
| ② | Receipt carries artifact | state "receipt + program" in §3.3 explicitly (pointer or inline bytes) | **settled by measurement + already in spec** (inline artifact; review §2) |
| ③ | `T` reporting | prohibit T-as-gas language; T may appear only as ceiling metadata | **settled** — spec says steps/cycles; `T` is a ceiling, never reported |
| ④ | Limit statuses | guest self-enforces budgets; backend `--max-cycles` set above guest limit; status committed in-guest | **settled + already in spec** — interpreter self-enforces; backend trap is outside the receipt model |
| ⑤ | Backend profile pin | Ligerito + Provable-120 mandatory at boundary; `test_profile` unreachable | **RULED adopt** — Allan, 2026-12-13 23:09 ("proveable 120 is fine"). Applied: manifest `backend` gains `pcs`/`pcs_profile`/`hash_profile`; new reject `IO-B8`; `test` (≈5 bits) and `conjectured-100` unreachable. |
| ⑥ | Hash profile | SHA-256 (~85-bit PQ under BHT) vs SHA-384 (~128-bit) | **RULED SHA-384** — Allan, 2026-12-13 23:09 ("sha384 ok"). Applied as `hash_profile: sha384` in the manifest pin. The module's *own* commitment hashes (§3.4) stay SHA-256 for now — spec open question 15, a separate wire decision. |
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
7. **Terminology rename guest → interpreter per §7** — folds into the F-04/F-05/F-RT row rewrites above; no wire change.

---

## 6. Open questions for the reviewer (agent)

1. Do you concur with the §2 mapping table — especially `status` via exit_code channel rather than output-committed bytes? Any argument for committing status in output *as well* (e.g. to bind status to the outcome document hash)?
2. For ②: do you see a reason to prefer inline artifact bytes over pointer+hash at our expected artifact sizes, or vice versa? State the size threshold you'd design to.
3. Any objection to pinning SHA-384 as the boundary default (⑥) even if it costs verifier time — or do you argue for SHA-256 + explicit acceptance of ~85-bit PQ margin for v1?
4. The step-counting interpreter (§2.4) adds per-step bookkeeping cost inside the guest. Estimate the cycle overhead per JS operation; flag if it threatens the §7.6 cost envelope.
5. For §4: identify the earliest point in Phase 1/2 where the block-boundary design would constrain the interpreter's architecture (so v2 doesn't force a rewrite later). If the answer is "the step counter is enough, no other constraint," say so explicitly.
6. Anything in NOTES.md §8.5/§8.6 (footguns, out-of-scope list) you believe must move into v1 scope instead?

**Reviewer output expected:** a written response per question (agree / disagree + reason), a cycle-cost estimate for (4), and a list of any spec sections you believe the amendments above would contradict. No code changes from this review; spec edits wait for Allan's rulings.

## 7. Terminology amendment: rename the product guest → **interpreter** (added 2026-12-13 09:45)

> **Status: APPLIED 2026-12-13 20:18** (Allan's GO). Landed in `spec/zksandbox.md` (incl. a new §2
> glossary: interpreter / host / backend / probe), `spec/language/js.md`, `spec/WORK-ORDER.md`,
> `README.md`; directory split done — `guests/` → `probes/` (instruments), product images now
> `images/<image>/`. The agent review's Q7 findings were folded in: the js.md target line and the
> `gas_used` comment landed in the same commit as the ISA change, and the WORK-ORDER lines the
> review found missing (141, 142, 165, CLI synopsis 64) are covered. This section is kept as the
> decision record; the edit list below is historical.

**Origin.** Allan, 12-13 09:45, after the host/guest/vCPU teaching arc (12-13 morning, three rounds across two conversations) kept tripping on the same ambiguity: the module's guest is **one specific program forever**, so the generic zkVM word "guest" fails the standing scope rule (a name must bound its scope, 10-05). Ruling direction: give the product a specific name and keep the generic word out of product docs. Candidates weighed: **vinterpreter** (rejected — invented compound; the "v" needs a glossary to decode, recreating the confusion it is meant to kill) and **translator** (rejected — names the wrong component: the translator in our stack is the off-module toolchain, `compiler/crates`; the renamed program *executes*, it does not convert). Arche's recommendation, adopted as the working proposal: **interpreter** — plain, exact, needs no explanation.

### 7.1 Decisions proposed

1. **Product term: interpreter.** The fixed program the image carries that executes artifact bytes. "Guest" is retired as a product term in all spec and user-facing material.
2. **"guest" survives in exactly two narrow roles:**
   - a **glossary field-alias** (one line) so upstream zkVM literature stays readable — the interpreter plays the role other projects call "guest" (RISC Zero, SP1, zkDTVM, Magnetar all use host/guest in the field sense);
   - the **generic term for backend-validation instruments** that are not interpreters: the F-VS micro-guest (`fvs.elf`, arithmetic), the difftest soundness probes, upstream workload ELFs. Generic word for generic instruments; specific word for the product.
3. **Upstream-named material keeps upstream's terms** — e.g. `guests/NOTES.md` §1 rows "Host Rust / Guest Rust" describe zkDTVM's own toolchain naming. We rename our words, not other people's docs.
4. **What does NOT change:** `host`, `backend`, VM/vCPU (all keep field meaning — the 12-13 teaching arc concluded these are correct as-is); the wire name `image_id` and the manifest tag `zksandbox/image/v1\0` (the image bundle concept is untouched — this is a pure terminology pass, **zero wire change**); receipt field names; dated draft documents (historical records are not retro-edited).

### 7.2 Spec edit list (execute only after Allan confirms the term)

**zksandbox.md** (20 occurrences):
- §0 tagline "Proof backends … (first: zkDTVM)" unchanged; §1 "Owns" row: guest images → interpreter images.
- §2: "before any guest code runs" → "before any interpreter code runs"; backends table row: "guest machines" → reworded around the interpreter image; "guest `image_id`" → "interpreter `image_id`"; `gas_limit` row "guest instructions" → "interpreter instructions".
- §2 NEW glossary block (three sentences, from the 12-13 discussion):
  > *interpreter — the fixed program carried by the image that executes artifact bytes; the module's proven core. (Field alias: guest.)*
  > *host — the unproven program outside the boundary that loads the image, supplies inputs, fills hostcall slots, consumes receipts. Outside this spec entirely.*
  > *backend — the swappable zkVM machinery (vCPU + prover + verifier) the interpreter runs on.*
- §3 heading "Guest Images, Artifacts & Receipts" → "Interpreter Images, …"; §3.1 likewise; §3.3 `image_id` comment ("which guest bundle ran") and `gas_used` comment ("retired guest instructions"); §3.3 intro "reaches the guest"; §3.5 hostcall ABI prose ("A guest calls `__call`", pure/commit/declaration slot sentences, "value ever re-enters the guest", "floats are guest-side") and the VR-B6 wording ("guest-side floats").
- §5.2 factory note "`image_id` pins the guest" → "pins the interpreter"; §6 open item 8 "first guest build" → "first interpreter build".
- Changelog: add 2026-12-13 entry — terminology rename guest → interpreter + glossary block; rationale recorded (module's guest is a single fixed program; scope rule).

**language/js.md** (11 occurrences; spec version bumps per its rule):
- §1 target line "RV32IM guest via the AOT pipeline" → "RV32IM interpreter build via the AOT pipeline" (RV64-successor note likewise).
- "in the guest" → "in the interpreter" (decimal-arithmetic cost note §… toFixed/toPrecision, UTF-8 boundary-reject note, outbound one-way note, JS-B17 row).
- annex gas row "retired guest instructions" → "retired interpreter instructions"; open item 8 "guest manifest" → "interpreter manifest".

**WORK-ORDER.md:**
- F-RT row: "Guest runtime library" → "Interpreter runtime library" (it is a component OF the interpreter — definitely renamed).
- F-05 row: "guest manifest" → "interpreter manifest"; path `guests/<image>/manifest.json` → `images/<image>/manifest.json` (see directory item); "CI-reproducible guest build" → "interpreter build".
- Phase-2 heading "the guest and the module" → "the interpreter and the module"; acceptance lines `zksandbox guest info` → `zksandbox image info` (CLI subcommand rename, ×2).
- F-VS row: "run in a zkDTVM guest" **stays** — the micro-program is a validation instrument, not the interpreter (role 2 above). `guests/NOTES.md` references update per the directory decision.

**architecture.svg:** text "guest bundle · image_id" → "interpreter bundle · image_id".

**Directory move — the one item needing Allan's explicit nod (it churns PR paths):** propose `guests/` → split: product images to `images/<image>/` (F-05 path), backend-validation instruments (`f-vs/`, `difftest/`) to `probes/`, `NOTES.md` → `probes/NOTES.md`. Rationale: today the directory is pure instruments, but F-05 is about to put the product interpreter image inside it — one directory holding the product and its test fixtures violates the same scope rule. Cheap now (git mv + ~8 path references, no downstream consumers yet); churn grows every week. Arche's lean: rename in the same amendment commit.

### 7.3 Reviewer + sequencing

- Reviewer: add to the §6 question set — (7) does the rename contradict any spec section or create ambiguity with `image_id`, the manifest tag, or `language/js.md` cross-references? Expected answer: none (pure terminology, no wire change), but verify §3.5's slot prose and the §5.2 factory section read correctly after the sweep.
- Allan: confirm **interpreter** as the term + nod on the directory split.
- Execution: single amendment commit riding the same pass as the §2–§5 amendments (zksandbox.md + language/js.md + WORK-ORDER.md + architecture.svg + optional git mv). No separate PR, no separate spec version beyond each file's own bump rule.

## 8. Prover residency: the worked numbers and what is actually reducible (added 2026-12-13 11:12)

**Origin.** Allan, 12-13 11:12, from the worked example (7,000-cycle run × 15 iterations = 105,000 cycles → "105k rows × 1 KiB ≈ 100 MB — can each row be reduced?"). The example is right in shape; this section fixes the constant, names the real lever, and adds the reviewer question about the underlying constants.

### 8.1 The corrected arithmetic (measured anchors from NOTES §6)

- 105,000 cycles pads to **T = 2^17 = 131,072 rows** (power-of-two padding, `run_padded`); NOTES measured **230 MiB peak RSS** at 2^17 — consistent with the constant.
- The constant is **≈ 1.6–1.85 KiB per cycle** (NOTES §6: "prover memory is linear in T … the only thing that scales"), NOT ~1 KiB. It is the prover's **amortized working memory per cycle**: trace columns (registers, memory checks — 16 B GF(2¹²⁸) field elements, dozens per row) + commitment trees over them + sumcheck/NTT intermediates. Proof *bytes* are size-independent (~390–600 KB across 2^17→2^22) — memory is the only scaling dimension.
- Corrected block model: "a block packs a few rows" is backwards — a block packs **2^14–2^17 rows** (fewer multiplies chain-link overhead). The unit that shrinks under chunking is **residency** (rows alive at once), not row size.

### 8.2 The three levers and their verdicts

| Lever | What it touches | Verdict |
|---|---|---|
| **L1 — fewer rows resident** (chunked blocks, §4/F-06b) | our orchestration only | ✅ **the real lever**; already named in §4, gated on F-06b |
| **L2 — fewer columns per row** (CPU-circuit redesign) | Magnetar `om-circuit`/`om-mosaic` → new vk | possible on `harden`, bounded upside, not scheduled |
| **L3 — smaller field elements** (< GF(2¹²⁸)) | the security profile itself | ❌ off-limits — 16 B/element is the Provable-120 floor |

**L1 worked table (block size 2^14, resident ≈ 16,384 × 1.7 KiB ≈ 27 MiB):**

| Run | Monolithic (today) | Chunked 2^14 |
|---|---|---|
| 105k cycles (Allan's example) | 230 MiB — fits a laptop | ~27 MiB per block |
| 1M cycles | ~1.7 GiB — tight | ~27 MiB per block |
| 4M cycles (2^22) | 6.4 GiB — fails ordinary machines | ~55 MiB per block |

Non-lever recorded for completeness: the `test` profile has lower query budget (less memory) but is unsound by its own docs; boundary pin (§3 ruling ⑤) already rejects it.

### 8.3 Reviewer question (adds to §6 set)

**Q8 — can the per-cycle constant be improved, and by how much?** Sources of the 1.6–1.85 KiB/cycle: (i) trace columns per row in `cpu_circuit` (spec 10: per-cycle widths 64/32/16/8/4/128 bits + 512-bit per-instance state at `c=2`, NW = 8192 bits/instance, currently **0% padding at c=2** — the packing is already tight); (ii) commitment trees + NTT/sumcheck intermediates (PCS-side, scales with row count not row width). Reviewer asked to: (a) decompose the constant into trace-vs-PCS shares (measure or estimate — which half dominates?); (b) state whether any **column reduction** in the CPU circuit is realistic on `harden` without breaking the vk/security profile, with an estimated ceiling (Arche's prior: 20–40% at best, treating it as fork work, not Phase-1 scope); (c) confirm L3 is closed (GF(2¹²⁸) is the profile floor) or name a concrete smaller-field alternative with its security analysis. Expected conclusion: residency (L1) is the lever that ships; L2 is a bounded harden-branch item; L3 closed.

### 8.4 ISA question — RV64IM vs RV64I (updated 12-13 12:27 after Allan's pushback; supersedes the 11:20 "M excluded by design" framing)

Allan asked 11:20: "we need modify circuit anyway to be rv64im?" — initial answer was no (circuit stays untouched in Phase 1). **Allan pushed back 11:45: the M trade is real** — M buys ~500× cycle reduction per multiply (soft-mul ≈ 522 cycles 64×64, table-driven ≈ 260, vs 1–2 cycles native), and the circuit cost is mostly one-time. The subsequent arithmetic: the trade is **conditional** — f64-heavy `floats: true` workloads are an estimated 30–60% multiply cycles (f64 op ≈ 1.5–3k cycles, mostly soft-mul), where M cuts total T ≈ 10× → prover memory ≈ 10× (linear in T), annihilating the +15%/cycle constant that M's wider datapath adds (product bits + quotient/remainder ≈ +128 columns; at 0% padding today this likely bumps instance width); typical string/JSON/control-flow scripts multiply rarely, where M saves nothing and costs the constant + fork risk on an unaudited backend.

> **SUPERSEDED 2026-12-13 23:42.** Allan ruled: 64×64 multiply and divide become **backend
> precompiles** (per-use components in the committed table), and the **M extension is not
> planned**. One image, cost proportional to actual multiply use — so the dual-image
> A/B dispatch below is unnecessary (no precheck, no second image, no deployment skew).
> The blocking question moved to the gadget: can a custom opcode be decoded with **no** new
> per-cycle column? Zero headroom cuts both ways — one added bit is itself a 2× step.
> Recorded in zksandbox.md §3.5 and open question 13. The section below is kept as the
> decision record of the path not taken.

**F-04m proposal (dual-image dynamic dispatch) — Allan 12:08–12:27, refined by Arche:**

| | Image A (RV64I build) | Image B (RV64IM build) |
|---|---|---|
| interpreter compiled to | strict RV64I, soft-mul libcalls | RV64IM, native mul/div |
| runs on backend | Magnetar RV64I (as measured) | M-fork backend (F-04m) |
| receipts | verify forever under own pin | verify forever under own pin |

**Dispatch rule — compile-time static mul-reachability (Allan 12:16, refined 12:17):** at compile time, the toolchain checks the **compiled artifact** (post-lowering — never JS source text, where `*` hides inside coercion, `Math.imul`, `%`, property-hash paths) against a **static reachability map of the interpreter** (we own the interpreter, so the set of interpreter paths that lower to `mul`/`div` machine ops is known exactly). Decision: **any reachable mul-path → image B; else image A; unsure → B (conservative)** — false positives cost a bigger trace, false negatives are structurally impossible. Profiling (publisher test-run, count soft-mul share) is kept as the escape hatch for ambiguous cases, not the primary rule. Choice of static over profiled: free, deterministic, reproducible, no test-run needed.

**Receipt semantics (already supported, zero spec invention):** `image_id` pins the bundle; the bundle manifest names `backend: {id, version, verifying_key}` — which names the machine type. RV64I and RV64IM receipts coexist forever under their own pins; no migration ever (§2 swap line). **Deployment skew is the accepted cost:** A-receipts verify on every RV64I-capable verifier; B-receipts verify only where the M backend is admitted, until deployment catches up.

**Sequencing:** Phase 1 ships RV64I only (no circuit work on the critical path). The ⑦ F-00 re-read gains an **M-vs-soft decision table**: for each floats outcome (b1)/(b2), compute the projected multiply-cycle share of typical workloads' T. **Trigger to open F-04m: multiply-cycle share > ~15–20% of typical f64 workloads' T** → build image B on the fork `harden` branch as a numbered option with cost estimate (circuit rows, +constant, unaudited-backend risk). Step-counter/block-boundary work (§4) is unaffected either way.

### 8.5 Reviewer questions (adds to §6 set)

**Q9 — stress-test the F-04m dispatch design:** (a) is compile-time static mul-reachability sound as stated (artifact scan + interpreter path map + conservative fallback B), or is there a class of script where the map misses a mul path? (b) does the M datapath actually bump the instance width past NW=8192 at c=2 (0% padding today), or can M ops pack into the existing width — decide whether the per-cycle constant is +15% or lower? (c) deployment skew: any verifier-side coordination needed before B-receipts are checkable network-wide (module build admission process), or is it purely per-verifier optional? (d) confirm the ⑦ decision-table design (multiply-cycle share threshold 15–20%) is the right gate for opening F-04m, or propose the correct metric.

> **ANSWERED by the 12-13 review** (`drafts/2026-12-13-agent-review-of-backend-pivot.md` §9): the analysis is *opcode-gated reachability over the interpreter's handler table* (the artifact is bytecode, so there is no `mul` to scan for), sound if the handler table is static and the closure covers error/allocator/hostcall paths; M is a **2× step** (8704 → NW 16384), not +15%; break-even is **f > 50%**, not 15–20%. Superseded numbers; kept as the question record.

### 8.6 Q10 — out-of-core proving: can the per-T memory wall be moved to disk? (added 2026-12-13 20:18, Allan's GO)

**Origin.** Allan, 12-13 15:29: "the out-of-core rows saving is important, otherwise the smart app is almost useless — can't run even a little complicated script." The measured decomposition (§8.1 and the review's §8.1) says peak RSS is ~92% **PCS opening** at 1,495 B/cycle, and memory is the only dimension that scales with T (proof bytes are logarithmic). Chunked proving (§4, F-06b) bounds memory but multiplies evidence bytes (N × ~600 KB) and needs a recursion circuit that does not exist. **Out-of-core monolithic proving is the one path that could give both edges: one proof (evidence-optimal) with disk-bounded RAM.**

**What is known.** The prover today is fully in-memory: `om-prover/src/prove.rs` collects trace columns into `Vec<>`s (`trace: Vec<TraceRecord>`, `m0_list`, `ridx`, `reg_bits`…) and there is no mmap / spill / streaming path in `om-prover` or `om-pcs` (checked 2026-12-13). Structural reason for optimism: upstream advertises **L2-tiled column-major coset NTTs**, i.e. the hot transforms already operate tile-by-tile per column — the shape that can in principle be made disk-backed (load one column/tile, transform, write back).

**Q10 for the code agent — measure, do not estimate:**
(a) **Feasibility:** can the witness → `build G` → `commit` → `pcs open` phases run disk-backed (mmap or explicit spill) on the fork as it stands, or does the PCS opening require random access across all columns at once? Name the phase that blocks it, if any.
(b) **Achievable peak RSS:** with spilling, what does peak RSS become as a function of T — tile-size + Merkle material, or something still ∝ T? A concrete T=2^22 figure (today: 6.39 GiB).
(c) **Wall-clock penalty:** prove time at T=2^22 with spilling vs the 94.7 s in-memory baseline. If the opening becomes I/O-bound, say so and give the number.
(d) **Verdict:** if peak-RAM reduction is ≥ 5× for < 2× wall clock, out-of-core monolithic beats chunking for v1 and F-06b becomes the fallback for the extreme end only. Otherwise chunking stays the v2 story.
(e) **Disk requirement:** peak scratch size, and whether it is safe to assume on an "ordinary computer" (the constraint the whole design serves).

This question is **the gate** for whether §4 (chunked proving) is needed at all. Until it is answered, the residency story has two open candidates and the cheaper one is unmeasured.

---

*Draft written 2026-12-13 00:40 (Arche), from the 12-12 evening discussion + verified F-VS evidence; §7 added 09:45 (terminology ruling — **applied 20:18**), §8 added 11:12 (residency numbers + Q8), §8.4 revised 12:27 (F-04m dual-image dispatch per Allan's M-trade pushback + static-dispatch design), §8.6 Q10 added 20:18 (out-of-core proving, Allan's GO). Q8/Q9 answered by the 12-13 review. **23:42: F-04m superseded** — multiply/divide become precompiles, M not planned. **12-14 00:47: the precompile menu is ruled and written up as zksandbox.md §3.6** (Tier 1 mul64/divrem64, Tier 2 sha256_compress/extend, Tier 3 deferred; four design rules incl. the no-per-cycle-widening gate; manifest `precompiles`; WORK-ORDER F-04p). Open for the next agent pass: **Q10** (out-of-core), the **decode question** (OQ 13, now §3.6 design rule 2), and F-00 (ruling ⑦, not yet run).*
