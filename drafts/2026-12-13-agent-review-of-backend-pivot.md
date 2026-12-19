# Review: Backend Pivot, Receipt Design and the Chunked-Prover Direction

> **Status:** review response to `drafts/2026-12-13-backend-pivot-and-chunked-prover.md`.
> **Reviewer:** Nebula (code agent), 2026-12-13.
> **Scope:** answers §6 Q1–Q6, §7.3 item 7, §8.3 Q8, §8.5 Q9. No code changes; no spec edits. Rulings stay with Allan.
> **Pin:** `nebularen/open-magnetar` @ `harden` (`febfc0e` + `ed123f2`). Prover, verifier and circuit unmodified.
>
> ---
> ## ⚠️ RESOLVED SINCE THIS REVIEW (added 2026-12-14 17:50)
>
> This is a dated 12-13 conversation record and is kept verbatim. Two of its findings have
> since been **applied in-tree**, and the code agent's 12-14 14:40 reply cited both as still
> open — so do not re-raise them from this file:
>
> | This review says | Reality now |
> |---|---|
> | `language/js.md:42` reads "Target: RV32IM guest" and contradicts the §5 F-04 amendment | **fixed** — `js.md:42` now reads "**Target:** RV64I strict (no M)" |
> | `guests/NOTES.md` (path) | **renamed** to `probes/NOTES.md` (12-13 ruling: `guests/` → `probes/`); `guests/NOTES.md` no longer exists |
> | §8.4/§7 M-extension gate (`f > 50%`) | **superseded 12-13 23:42** — multiply/divide become precompiles (zksandbox.md §3.6 Tier 1 `mul64`/`divrem64`); the M extension is NOT planned, F-04m closed |
> | ⑦ P-01 re-read "not yet run" | **run twice on 12-14**; outcome (a) ruled by Allan 14:54. Arithmetic half measured 107–1,688 cyc/op, oracle 30/30 + 315/315 |
>
> **The M-trade analysis here is now historical** — its numbers remain correct measurements,
> but the decision it gated (build an M image?) was answered differently (precompiles).
> **The f64 cost estimates ("1.5–3k cycles per f64 op") were an estimate, stated as such**;
> measured reality is 107–1,688, the bottom of that range.
> **Evidence:** every number below was measured on this pin today or read out of the source at the cited line. The measurement method is in §11.

---

## 0. Answers at a glance

| Q | Verdict | Headline |
|---|---|---|
| Q1 `status` via `exit_code` | **Concur, with a verifier rule** | One channel only. Duplicating status in `output` creates a consistency obligation nothing enforces. |
| Q2 inline vs pointer+hash | **Inline, no pointer** | Pointer is a transport optimisation, not a capability: the artifact must sit in `input`, which is capped by `I` — and `I` is inside `program_digest`. §3.3's own rationale for `artifact_hash` is defeated by the pivot and must be amended. |
| Q3 SHA-384 default | **Pin SHA-384** | Measured: +19.3% proof bytes, +3.7% prover peak, **no** prove or verify time penalty. The cost is small and bounded. |
| Q4 step-counter cost | **≈2 cycles/step ≈ 5–10%** | Measured cycle model: ≈1.0–1.1 cycles per RV64I instruction. Counter is `addi` + `bgeu`. |
| Q5 block-boundary constraint | **Step counter is necessary, NOT sufficient** | The binding constraint is that the interpreter must snapshot/resume its *complete* state at an arbitrary step boundary. Three design rules follow, all free to adopt now. |
| Q6 §8.5/§8.6 → v1 | **Four items move** | `vk` in the verification material; `image_id` must not be `vk.digest()`; `memtrace` in the reproduction procedure; `execute` is load-bearing. |
| Q7 rename | **No wire conflict, two real problems** | js.md's `RV32IM` target contradicts the §5 F-04 amendment; the `gas_used` comment change is semantic, not terminological. |
| Q8 constant reducibility | **PCS dominates (92%); L2 pays zero** | Both `NW` and `G`'s `ell` are power-of-two roundings with **0% padding today**. A 20% column cut saves exactly nothing. L2 is closed at c=2, not "20–40%". |
| Q9 F-04m stress test | **Sound if opcode-gated; the cost model is wrong** | M is a **2× memory step**, not +15% — there is zero column headroom at c=2. Break-even on multiply-cycle share is **f > 50%**, not 15–20%. |

Two findings change decisions the draft has already made: **Q9(b)** (M costs 2×, not +15%) and **Q8(b)** (column reduction pays zero). Both are arithmetic on the existing layout, not estimates.

---

## 1. Q1 — `status` via the `exit_code` channel

**Concur.** `exit_code` is in the statement (`absorb_statement` absorbs `stmt/exit` as u64le), it costs no output bytes, and a non-zero exit verifies (measured: exit-7 guest produces a verifying proof, `exit_code` visible in the `OMIN` instance). `status` is exactly the kind of small total enum that belongs there.

**On the sub-question — is there a case for committing status in `output` as well?** There is one, but it argues for a *verifier rule*, not a second statement field. `zksandbox.md` §3.3 says a non-`OK` run carries an outcome document whose `status` must equal the receipt's. That outcome document lives in `output_bytes`, so status is *already* implicitly inside `output`. If it is also in `exit_code`, there are two channels for one value and nothing enforces agreement.

So: **`exit_code` is the authoritative channel; the outcome document carries status for the consumer; a new `VR-*` rule requires `decode(exit_code) == outcome_document.status` whenever a non-`OK` outcome document is present.** The check is a byte comparison and closes the gap without a second binding.

Two constraints the mapping must state, neither of which the draft mentions:

1. **The status→exit_code map must be total and injective, and the verifier must reject exit codes outside the status image.** `exit_code` is a free `u64`; a prover can claim any value. Without a `VR-*` rule pinning `exit_code ∈ image(status)`, the receipt's `status` field is unverifiable as an enum.
2. **Backend-level limit statuses cannot exist in a verified receipt.** `Trap::MaxCyclesExceeded` yields no instance and no proof. The receipt's `status` enum (`GAS_LIMIT | MEMORY_LIMIT | FRAME_LIMIT | OUTPUT_LIMIT`) is fine *only* because all four are guest-reachable. But §3.3's opening sentence — "Every execution that reaches the guest produces a receipt" — needs a carve-out: a backend trap is outside the receipt model, not a receipt with a limit status. Ruling ④ handles this by setting `--max-cycles` above the guest limit; the spec sentence should say so.

**Precision fix on the §2 table.** The row "`output_hash` — derived from bound `output`" is wrong as written. If `output` is the canonical claim-tuple encoding (which the same row requires), then `output_hash` is a *field inside* `output`, not something derived from it — and `receipt.output_hash ≠ H(instance.output)`. A verifier implementer would get this backwards. It should read "read out of the bound claim tuple".

---

## 2. Q2 — inline artifact bytes vs pointer+hash

**Inline. No pointer variant in v1.** Three reasons, in increasing weight.

**(a) Pointer+hash does not lift the size ceiling.** Magnetar has no private input, so the artifact must sit in the guest-visible `input` region, which is capped at `2^I × 8` bytes. `I` is part of the ABI `Params`, and `Params` feeds `program_digest` (`om-elf/src/abi.rs:322`) — so raising the ceiling changes image identity. A pointer shrinks the *receipt*; it does not make a larger artifact runnable. The real rule is: **pick `I` once at image-definition time to cover the largest artifact you intend to support, state the ceiling in the manifest, and reject oversized artifacts at the boundary (a new `IO-B*` reject).** With the default `I=12` the ceiling is 32 KiB; the measurements in this review used `I=14` → 128 KiB.

**(b) A pointer contradicts §3.3's stated goal.** The spec argues for `artifact_hash` precisely so that "a verifier cannot [be] shipped the artifact", enabling "self-contained millisecond verification". A pointer reintroduces exactly the fetch-and-hope dependency that rationale exists to avoid. A receipt that cannot be verified because the artifact is gone is strictly worse than a large receipt.

**(c) The receipt is already dominated by the proof.** At T=2^19 the proof is 429,990 B (sha256) or 512,854 B (sha384). A 64 KiB inline artifact adds 12–15% to that. The threshold where pointer+hash starts paying is well above any v1 artifact size.

**Threshold I would design to: inline up to the image's input ceiling, full stop.** If a future artifact class genuinely exceeds it, the answer is a bigger `I` on a new image, not a pointer on this one.

**A consequence the draft does not connect.** The pivot *defeats §3.3's rationale for `artifact_hash`*. With Magnetar the verifier needs the artifact bytes anyway, because they are inside `instance.input` and the statement binds `input`. So `artifact_hash` no longer buys artifact-free verification — it is now a redundancy check, not an enabler. The spec sentence must be amended rather than left standing; the draft notes the new constraint in §2 but does not propagate it back to §3.3.

---

## 3. Q3 — SHA-256 vs SHA-384 at the boundary

**Pin SHA-384.** Measured at T=2^19 (`probe.elf`, `A=16, I=14, O=14`, `provable-120`, `ligerito`), same input, same vk shape:

| | sha256 | sha384 | Δ |
|---|---|---|---|
| vk | 2,818 B | 2,818 B | — |
| proof | 429,990 B | 512,854 B | **+19.3%** |
| prove wall | 10.67 s | 10.47 s | none (within noise) |
| prove peak RSS | 879,024 kB | 911,260 kB | **+3.7%** |
| verify wall | 0.19 s | 0.15 s | none |
| verify peak RSS | 24,656 kB | 24,692 kB | none |

The cost is **+19% proof bytes and +3.7% prover memory, with no measurable time cost on either side**. Verifier time is unchanged, which is the property that matters most — verification is the cheap path the whole design rests on. Buying ~128-bit post-quantum instead of ~85-bit for +83 KB on a ~430 KB proof is a good trade.

The only argument for SHA-256 is receipt size, and +19% is not decisive against a security margin. There is no argument from verifier cost, because there isn't one.

**One thing to settle before the pin is written down: the hash choice propagates into image identity.** `program_digest` is computed as `p.hash_profile.digest(&preimage)` (`om-elf/src/abi.rs:346`) — the profile is not in the preimage, but it selects the hash function, so the digest *value* changes with the profile. Switching ⑥ later therefore changes every `program_digest` and every `vk_digest`. That is honest (a new hash is a new machine) but it must be a one-time decision, not something to "re-pin later".

---

## 4. Q4 — step-counting overhead

**Calibration (measured, not estimated).** `--max-cycles` is a trap threshold, so bisecting on it gives exact cycle counts:

| probe mode | n=1000 | n=20000 | marginal |
|---|---|---|---|
| 0 (spin: load/add/shift/store loop) | 15,123 | 300,123 | **15.0 cycles/iteration** |
| 1 (software 64×64 multiply) | 522,127 | 10,440,127 | **522.0 cycles/multiply** |

Fixed startup is ~125 cycles in both. The 522 figure in NOTES §7 is confirmed exactly. `522 / 64 = 8.16` cycles per inner iteration of a shift-and-add loop whose body is ~8 instructions, and the mode-0 loop is 15 cycles for a ~14-instruction body — both give **≈1.0–1.1 cycles per RV64I instruction**.

**The counter costs 2 instructions.** A register-resident step counter with a budget check is `addi counter, counter, 1` + `bgeu counter, limit, halt` — 2 instructions, **≈2 cycles per interpreter step**.

**Overhead estimate: 5–10%.** A bytecode dispatch in RV64I (no M, no hardware multiply) is typically 15–40 instructions including operand fetch, decode, bounds check, table dispatch and the operation itself — i.e. ~15–40 cycles. Adding 2 cycles is **5–13%**, call it **5–10%** with a 2-cycle floor.

**This does not threaten the §7.6 cost envelope**, and the reason is structural: the counter is paid per *interpreter step*, which is exactly the quantity `gas_used` is supposed to report. It is not overhead on top of gas — it *is* gas accounting. Two refinements if the number ever matters:

- **Batched check.** Increment every step (1 cycle), compare every 64 steps (+2/64). Cost drops to ~1.03 cycles/step, at the price of a bounded, deterministic overshoot of up to 63 steps. The overshoot is fine for *gas reporting* (the counter is still exact) but makes the *budget* fuzzy — a run could exceed `gas_limit` by 63 steps. Only worth it if `gas_limit` is defined as a soft bound, which it is not today.
- **Register residency.** Keep the counter in a register and spill to RAM only at block boundaries. Never touch memory per step.

**Recommendation: exact per-step check, 2 cycles.** It is 5–10%, it is exact, and §4's block boundaries reuse the same counter — so the cost is not purely for gas.

---

## 5. Q5 — earliest point where block boundaries constrain the interpreter

**The step counter is necessary but not sufficient.** The binding constraint is different, and it is cheap to honour now and expensive to retrofit:

> **The interpreter must be able to snapshot its complete state at an arbitrary step boundary and resume from it exactly.**

Four design rules follow. All four are free to adopt in Phase 1 because none of them require code that v1 would not write anyway:

1. **All mutable state lives in guest RAM.** No host-side shadow state, no allocator bookkeeping outside the guest's own memory. This is already implied by the runner/prover split, but it must be stated, because §4.1's "allocator freedom" is compatible with chunking *only* if all allocator state is in guest RAM. Freedom of strategy, not freedom to keep state outside the boundary.
2. **Hostcalls are atomic with respect to step boundaries.** A block boundary must never fall inside a hostcall sequence, or pending-hostcall state becomes part of the snapshot. The v1 ABI makes this easy: declarations are one-way and no response re-enters the guest, so a hostcall has no mid-flight state to carry. **Keep it that way** — a v2 hostcall that returns a value would break this.
3. **The artifact is read into RAM once, at step 0, and never re-read from `input`.** Otherwise every block's `input` must carry the full artifact, making per-block instances O(artifact size) and the chain's public data O(N × artifact).
4. **The snapshot is a fixed-size commitment** — registers + RAM commitment + step counter + pending state. Uniform block proofs require a uniform snapshot shape. Variable-size snapshots would force the chain to be heterogeneous.

**What would force a rewrite later:** any of the four above being violated. In particular, a v2 hostcall that returns a value into the guest, or an allocator that keeps state host-side.

**What does not need deciding now:** the block size, the chain topology, and the recursion circuit. Those are F-06b. The four rules above are the whole v1 obligation.

---

## 6. Q6 — what must move from §8.5/§8.6 into v1 scope

Four items. Two are corrections to the draft, two are scope changes.

**(a) `vk` must be in the verification material — the draft's §2 is wrong as written.** §2 says a Magnetar-backed receipt must be "self-describing: receipt + artifact bytes". The verifier actually needs `(vk_blob, instance_blob, proof_blob)` — `verify_bytes` has exactly that signature. Measured vk size for the probe image at `A=16, I=14, O=14` is **2,818 B**, not a 32-byte digest. §8.4's manifest field (`backend: {id, version, verifying_key}`) half-covers this; §2's self-describing claim does not.

**(b) `image_id` must not be `vk.digest()`.** This is the one place I think the draft's §2 mapping is actively harmful, for a concrete reason: **`vk.digest()` does not bind the language profile, the limits, or the tables** — `encode_vk` covers `abi`, `code`, `entry_pc`, `m0_program` and the PCS parameters, and nothing else. But `zksandbox.md` §3.3's own comment says `image_id` "pins machine + language profile + limits + tables". Setting `image_id = vk.digest()` would silently weaken `image_id` below what the spec promises.

The spec already defines it correctly: `image_id = SHA-256("zksandbox/image/v1\0" ‖ manifest_bytes)` (WORK-ORDER F-05), where the manifest carries the language profile, limits and tables *and* names the backend and vk. Keep that. The manifest naming the vk means a profile change produces a new `image_id` — which is correct, since old receipts must verify against the old vk and a new vk is a new machine.

For completeness, what each digest actually covers on this pin:

| | covers | changes when |
|---|---|---|
| `program_digest` | ABI shape (`A`,`I`,`O`,`max_code_words`), `entry_pc`, code, non-zero RAM init | image, ABI shape, **or hash profile** (the profile selects the hash function) |
| `vk_digest` | `encode_vk`: all of the above **plus** `pcs`, `pcs_profile`, `pcs_r`, `pcs_t` | any of the above, or any PCS parameter |

So `program_digest` already decouples image identity from ruling ⑤ (PCS pin) but not from ruling ⑥ (hash) or from `A`/`I`/`O`.

**(c) `memtrace` must be part of the F-05b reproduction procedure, not out of scope.** §8.6 lists it as out of scope for the backend *interface* — correct, it is a diagnostic. But it is the only instrument that makes the residency claims checkable, it is already built (`OM_TRACE=1`, plus `CountingAlloc` installed in the `om` CLI at `crates/om/src/main.rs:385`), and Q8's entire answer depends on it. "6.4 GiB at 2^22" is not reproducible as a *decomposition* without it. It costs nothing to require it in the reproduction procedure.

**(d) The `execute` family is load-bearing, not optional.** §8.6 lists it as out of scope for the prover interface, which is right. But the project's stated goal is "any ordinary computer can be a node", and the runner is the ordinary-computer path — a millisecond native/wasm execution with no proving. It should be a first-class v1 deliverable, not an afterthought to the prover interface. F-05c already lists `execute` in the wrapper surface; the point is that it must not be treated as a convenience.

---

## 7. Q7 — does the guest → interpreter rename contradict anything?

**No wire conflict. Two real problems, one of which is a contradiction inside the draft.**

**Verified clean:**
- Occurrence counts match the draft exactly: `zksandbox.md` 20, `language/js.md` 11.
- `image_id` and the manifest tag `zksandbox/image/v1\0` are untouched. The bundle concept is unchanged; the rename is to the program inside it.
- §5.2's "`image_id` pins the guest" → "pins the interpreter" is a slight narrowing (per §3.3's own comment it pins the *bundle*, which includes machine + language profile + limits + tables). Recommend "pins the interpreter image" to keep it exact.
- The F-VS row's "run in a zkDTVM guest" correctly stays — the micro-program is a validation instrument, not the product.
- `probes/NOTES.md` §1's "Host Rust / Guest Rust" correctly keeps upstream's terms. (Note: if the directory split moves the file to `probes/NOTES.md`, the path in the draft's own decision 3 becomes stale.)

**Problem 1 — the terminology pass contradicts the §5 F-04 amendment.** `language/js.md:42` reads "**Target:** RV32IM guest via the AOT pipeline". §7.2's edit list turns this into "RV32IM interpreter build via the AOT pipeline". But §5 amendment 2 moves F-04 to **RV64I (strict, no M)**. Applying §7.2 as written would leave `js.md` declaring a target ISA that the F-04 amendment has just replaced. These must land in the same commit, with the target line rewritten to RV64I, or the two amendments contradict each other in-tree.

**Problem 2 — the `gas_used` comment change is semantic, not terminological.** §7.2 lists `gas_used`'s comment ("retired guest instructions" → "retired interpreter instructions") and `gas_limit`'s row ("positive integer, guest instructions") as pure renames under a "zero wire change" claim. The wire name is unchanged, but ruling ① changes what the field *means*: from retired machine instructions to a self-counted interpreter step count. If the terminology pass lands before ruling ①, the comments will carry the old semantics under the new name. Sequence ruling ① first, or write the new comment text in the same pass.

**The spot that reads worst after the sweep** (the draft asks for this specifically): §3.5's "**A guest calls `__call(name, args)`**". The caller is the *artifact*; the interpreter is the mechanism that issues the call on its behalf. "An interpreter calls `__call`" is mechanically true but loses the fact that the artifact chose the slot — which is the whole point of the closed named-slot table. Recommend wording that names both: the artifact selects the slot, the interpreter issues it.

**WORK-ORDER edit list is incomplete.** The draft's list covers F-RT, F-05, the Phase-2 heading, the CLI subcommand and F-VS. It misses lines 141, 142 and 165 — "The guest image build requires the zkDTVM toolchain at the version pinned in `guests/<image>/`", and "F-05b acceptance … the guest build runs in" — plus the CLI synopsis at line 64 (`zksandbox check|compile|run|verify|vectors|guest`). All are product-term uses.

---

## 8. Q8 — can the per-cycle constant be improved?

### 8.1 (a) Trace vs PCS: PCS dominates decisively

`om-prover` ships an opt-in phase tracer (`OM_TRACE=1`, with `CountingAlloc` installed in the `om` CLI). It reports peak heap *within* each phase, so the phases can be compared directly. Measured on `probe.elf` at three trace lengths:

| phase | T=2^14 | T=2^19 | T=2^22 | **B/cycle** (2^19→2^22) |
|---|---|---|---|---|
| execute | 7.4 | 193.4 | 1537.4 | 384 |
| witness | 11.4 | 325.2 | 2593.2 | 648 |
| component witnesses | 13.0 | 359.7 | 2865.7 | 716 |
| build G | 11.2 | 303.7 | 2417.7 | 604 |
| commit | 21.0 | 583.8 | 4657.8 | 1164 |
| spartan | 21.1 | 404.7 | 3218.7 | 804 |
| register twist | 14.4 | 336.6 | 2691.2 | 673 |
| ram twist | 18.3 | 305.0 | 2404.6 | 600 |
| routers | 12.9 | 216.5 | 1702.3 | 425 |
| shout | 10.4 | 215.7 | 1714.0 | 428 |
| mosaic batch | 13.1 | 226.8 | 1801.8 | 450 |
| **pcs open** | 28.8 | 753.8 | **5985.8** | **1495** |
| *RSS peak (whole process)* | *47.3* | *858.4* | *6554.0* | ***1627*** |

(MiB; B/cycle computed from the 2^19→2^22 delta, ΔT = 3,670,016. The 2^14→2^19 delta gives the same constants to within 0.1%, so the scaling is linear across 8 doublings.)

**Answer: the Ligerito opening dominates, and it is not close.** The peak is set by `pcs open` at **1,495 B/cycle — 92% of the 1,627 B/cycle marginal RSS**. The committed data it opens is far smaller:

- CPU-circuit witness `w`: **256 B/cycle**, analytic and confirmed. `stats()` gives `NW = 8192` bits per instance, `cycles_per_instance = 4`, so 2048 bits/cycle = 256 B/cycle. The `build G` phase (604 B/cycle) is `w` + `G` + transients, consistent with `w` and `G` both at 256 B/cycle.
- `G` itself: **256 B/cycle**, exactly `NW × T / 8` — 2^30 bits at T=2^19, i.e. `ell = 30` with **zero padding**.
- Host-side `TraceRecord` vector: 384 B/cycle, freed before `G` is built (`prove.rs` drops it explicitly), so it overlaps rather than adds.

**The PCS opening costs ~5.8× the size of the data it opens.** That is the NTT/sumcheck working set over GF(2^128) (16 B per field element). Fixed overhead is ~21 MiB, so essentially the whole figure is marginal.

This inverts the intuition in the draft's §8.1, which attributes the constant to "trace columns + commitment trees". The trace columns are 16% of it.

### 8.2 (b) Column reduction: the payoff is quantised, and today it is zero

**Arche's prior of "20–40% at best" is wrong in kind, not in degree.** Two independent power-of-two roundings sit between the column count and the memory:

1. `num_w_cols = used_bits.next_power_of_two()` (`om-circuit/src/circuit.rs:329`). Measured `used_bits = 8192`, `NW = 8192` — **0% padding, and therefore zero headroom**.
2. `Layout.ell = max(ceil_log2(Σ 2^log_size), max log_size, ell_min)` (`om-mosaic/src/mosaic.rs:119`). Measured `G` = exactly 2^30 bits at T=2^19 — **also 0% padding**.

Consequence: **a 20% column reduction changes neither `NW` nor `ell`, and saves exactly zero bytes.** `used_bits` would fall to ~6554, which still rounds up to 8192; `G`'s content would fall to ~0.8 × 2^30, which is still above 2^29, so `ell` stays 30. The first quantum of payoff requires cutting the total column count by **more than 50%** — at c=2, from 1920 bits/cycle to ≤1024.

That is not a tuning exercise; it is a different circuit. **L2 is closed at c=2.** The correct framing for the roadmap is not "bounded upside, not scheduled" but "no payoff below a 50% column cut, which is a redesign".

The same quantisation applies in the other direction and is the reason Q9(b) comes out the way it does: **one extra bit per cycle doubles prover memory.**

For completeness, where the columns actually go at c=2 (from `FIELDS`, summing to exactly 8192 bits/instance):

- direct per-cycle 1108 bits (largest: `stc` 128, then nine 64-bit ALU/shift/load segments)
- virtual per-cycle 812 bits (largest: six 64-bit values `v1 v2 rdv rw ridx Y`, then the ShoutBytecode decode fields)
- per-instance state 512 bits (`S_in` 256 + `S_out` 256)

### 8.3 (c) L3: closed as a decision, but it is a trade, not a wall

`params.py` pins `FIELD_BITS = 128`, `TARGET = 120`. GF(2^128) is the floor *for a 120-bit security target*, and the field size enters the PCS constant directly — 16 B per element is most of the 1,495 B/cycle.

So the honest statement is sharper than "off-limits": **the constant scales roughly linearly with field size, and halving the field roughly halves the constant and roughly halves the security margin.** GF(2^64) would give ~60-bit security. Whether that is acceptable is a spec decision about the security target, not a tuning knob — and it is the one lever that would move the constant by a large factor. It should stay closed for v1, but it should be recorded as a *trade* rather than a physical limit, because it is the only lever that is not quantised.

---

## 9. Q9 — stress-testing the F-04m dispatch design

### (a) Is compile-time static mul-reachability sound as stated?

**The frame is wrong; the sound version is opcode-gated reachability, and it is sound under one checkable condition.**

The draft says the toolchain scans "the compiled artifact (post-lowering)". But the artifact is **bytecode for a fixed interpreter**, not machine code — it contains no `mul` instructions to find. What decides whether a multiply executes is *which interpreter handlers the artifact's opcode set can reach*. So the analysis is:

> artifact opcode set → handler set (via the dispatch table) → transitive closure over the interpreter call graph → does any `mul`/`div` site appear?

This is sound if and only if **the interpreter's dispatch table is statically enumerable**. That is a property of the interpreter, checkable once, not a per-script risk. Failure classes, in decreasing likelihood:

1. **Dispatch not statically enumerable** — a handler table built at runtime, or indexed by a computed value the analysis cannot resolve. This is the only genuine soundness hole, and it is fixable by construction (a `static` handler table).
2. **Data-driven paths** — a handler whose multiply is reachable only for certain operand values (a number-to-string routine, a hash probe, a size-class computation). Opcode-level reachability is conservative here, so this lands in B. Correct.
3. **Compiler-inserted multiplies** in the interpreter binary — struct offsets, strength reduction. These sit in fixed basic blocks and are covered by the call-graph closure. Correct.
4. **Hostcall handlers** — must be included in the closure. Easy to forget; state it.
5. **Artifact data treated as code** (a regex, a format string). Covered as long as the opcode that carries it is in the set.

**Verdict: sound, provided (i) the handler table is static, (ii) the closure includes error, allocator and hostcall paths, (iii) every `mul`/`div` site in the interpreter binary is in scope, (iv) the fallback is B.**

**But the cost asymmetry in the draft is backwards.** "Unsure → B" is described as costing "a bigger trace". Per (b), B costs **2× memory and ~2× prove time**. False positives are not cheap, and a conservative rule on a large ambiguous class would be expensive. The fallback should stay B — soundness first — but the *expected* cost of the rule needs recomputing, and the ambiguous class should be made small by construction (static dispatch table), not tolerated.

### (b) Does M bump the instance width past NW=8192?

**Yes — and it is a 2× step, not +15%.** At c=2 there is exactly zero headroom:

```
today:  per-cycle 1108 + 812 = 1920 bits
        used_bits = 1920 × 4 + 512 = 8192   →  NW = 8192   (0% padding)

with M: per-cycle 1920 + 128 = 2048 bits
        used_bits = 2048 × 4 + 512 = 8704   →  NW = 16384  (2×)
```

`G` doubles, `pcs open` doubles, and peak RSS and prove time roughly double. **Any** addition that pushes `used_bits` above 8192 does this — even one extra bit per cycle (8196 → 16384). The "+15%/cycle constant" in §8.4 is not the operative quantity; the power-of-two rounding is.

**Raising `c` does not rescue it.** Bits per cycle stays at 2048 iff `cols ≤ 2048 − 512/2^c`. With M's `cols = 2048` that requires `512/2^c ≤ 0` — impossible at any `c`. The 512-bit instance state always needs `512/2^c` bits/cycle of the budget, and M's +128 consumes all of it. Headroom without M is 128 − 512/2^c bits/cycle: 0 at c=2, 64 at c=3, 96 at c=4, 120 at c=6, 126 at c=8 — never reaching 128.

**The only way to avoid the 2× step is to free ≥128 bits/cycle of existing columns.** Candidates, each with a stated reason for its current width:

- `ridx` 64 → 16 bits (a RAM index for `A=16` needs 16). Frees 48 bits/cycle. But the source comment says it is deliberately 64 wide "so its Spartan claim shares the point of `rw`" — narrowing it breaks a claim-point sharing optimisation.
- `Q_lo` 64 (router-shift selector) / `Q_hi` 8 — possibly narrowable, needs investigation.
- `stc` 128 (router-store sources) — could be 64 if the store path shared the load barrel stages `x1/x2/x3/m`.

Freeing 128 bits/cycle is conceivable but every candidate costs something. **F-04m is a circuit redesign on `harden`, not a parameter change** — and `c` is fixed at 2 by spec 10.2, so raising it is also fork work.

### (c) Deployment skew

**Not purely per-verifier optional — it is a code dependency.** A B receipt's vk differs (different `NW` → different `vk_digest`), and M support is a circuit change in the fork. A verifier running upstream `open-magnetar` cannot verify B receipts at all, regardless of policy. So:

- The manifest names the backend build; a verifier **must reject** a receipt whose backend it cannot run, with a distinct error — not fail with a generic verification failure. This is a new `VR-*` rule.
- "Admitted" must mean "has the M verifier and the B vk", not "has been told to accept B".
- The draft's "deployment skew is the accepted cost" is right, but the failure mode must be legible: an ordinary verifier handed a B receipt should say *wrong backend*, not *invalid proof*.

### (d) Is a 15–20% multiply-cycle share the right gate?

**No. The break-even is f > 50%.** Given (b), M doubles the per-cycle cost, so it pays only if the trace-length reduction more than halves the work. With `f` = fraction of cycles spent in software multiply, and the measured 522 cycles per 64×64 multiply dropping to ~1–2 with native `mul`:

```
monolithic:  T × c
with M:      2 × T(1 − f) × c        (multiply cycles ≈ vanish)

M wins  ⟺  2(1 − f) < 1  ⟺  f > 0.5
```

So the gate should be **f > 50%**, not 15–20%. This matters because §8.4's own estimate for f64-heavy `floats: true` workloads is "30–60% multiply cycles". At the low end of that range M is a **net loss** (2 × 0.7 = 1.4× the cost); only at the top does it win (2 × 0.4 = 0.8×). The ⑦ decision table should therefore not treat M as a likely win for f64 workloads — it should compute `f` per outcome and only open F-04m where `f > 0.5` with margin, since M also adds constraints (more `s1`/`s2` rows), pushing the real bar slightly above 50%.

A better metric than "multiply-cycle share" is **projected total cost ratio** `2(1 − f)` directly, since it is the quantity the decision turns on.

---

## 10. Spec sections the proposed amendments contradict

Listed as requested. Each is a place where the draft's amendments, if applied as written, would leave the tree inconsistent.

1. **`zksandbox.md` §3.3, "What the seal covers."** "A backend whose seal commits to a different tuple is **not conformant**." Magnetar's statement is `(vk_digest, T, input, output, exit_code)` — a different shape carrying the same information. The sentence must change from "commits to the same tuple" to "attests to the same tuple", or the chosen backend is non-conformant by the spec's own wording.
2. **`zksandbox.md` §3.3, the `artifact_hash` rationale.** "a verifier … would have to be shipped the artifact to do so, defeating self-contained millisecond verification." The pivot makes shipping the artifact mandatory (it is inside `instance.input`). The rationale is defeated and must be rewritten, not just the constraint added.
3. **`zksandbox.md` §3.3, "Every execution that reaches the guest produces a receipt."** Needs a carve-out for backend traps: `Trap::MaxCyclesExceeded` produces no proof, so it is outside the receipt model rather than a limit status.
4. **`zksandbox.md` §3.3, the `output_hash` definition.** If `output` must be the canonical claim-tuple encoding, then `receipt.output_hash` is read out of `output`, not derived from it. The §2 mapping row and §3.3/§3.4 must agree on which bytes `output_hash` covers.
5. **`zksandbox.md` §3.3 `image_id` comment vs draft §2.** The comment says `image_id` pins "machine + language profile + limits + tables"; the draft sets `image_id = vk.digest()`, which binds none of the language profile, limits or tables. See §6(b).
6. **`language/js.md:42` vs §5 amendment 2.** "Target: RV32IM guest" vs F-04 → RV64I. See §7 problem 1.
7. **`zksandbox.md` §3.3 `gas_used` comment vs ruling ①.** "retired guest instructions" → a self-counted step count is a semantic change, not a rename. See §7 problem 2.
8. **`zksandbox.md` §8 (Versioning & Rotation), backend admission.** "Backends are **added** when: … audited (for third-party proof systems: audit or equivalent public validation)." open-magnetar is unaudited research code and the draft says so. Whatever the ruling, this sentence and the Phase-0 closure note must not imply the backend is admitted under the existing rule without saying what "or equivalent public validation" is being relied on.

---

## 11. Measurement method

Everything above is reproducible from `nebularen/open-magnetar` @ `harden` with no source changes.

**Circuit statistics** — `reference/openmagnetar/cpu_circuit.py::stats()` (the Python reference the Rust mirrors), called with default `Params` (`ram_log_words=16`, `log_cycles=2`):

```
NW = 8192, cycles_per_instance = 4, used_bits = 8192
direct_bits_per_cycle = 1108, virtual_bits_per_cycle = 812,
direct_bits_per_instance_state = 512
s1_rows = 862 (215/cycle), s2_rows = 123 (30/cycle),
s1_nnz = 5750, s2_nnz = 16089
```

**Phase memory** — `OM_TRACE=1 om prove …`. The prover ships `memtrace::mark()` at each phase boundary; the `om` CLI installs `CountingAlloc` as its global allocator (`crates/om/src/main.rs:385`), so each line reports peak heap *within* that phase plus process peak RSS. No instrumentation was added.

**Exact cycle counts** — `--max-cycles` is a trap threshold, not a padding budget (`run_padded` pads to the smallest power of two exceeding the real count; confirmed earlier: `fib(19)` gives `T=256` and a byte-identical proof at `--max-cycles` 256, 4096 and 1048576). Bisecting on the threshold with `om run` therefore yields the exact cycle count, which `om run` does not print.

**Hash profile cost** — same input and vk shape, `--hash sha256` vs `--hash sha384`, `/usr/bin/time -f "%es %MkB"`.

**Machine** — Ubuntu 24.04 (WSL2), AMD Ryzen 5 5600U, 6C/12T, 11 GiB, no GPU. Same host as NOTES §7.1.
