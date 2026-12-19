# How the proof works — a plain-language primer

> **Plain-language guide — explanatory, not normative.** If you know how programs and
> hashes work but want to understand what a proof actually proves, start here. The
> normative contract is [`spec/zksandbox.md`](../spec/zksandbox.md) (§3.3 receipts, §3.7
> verification paths, §4.3 execution and metering) and
> [`spec/language/js.md`](../spec/language/js.md). Questions this answers: *what is a
> polynomial? what is a commitment? how can a verifier check without the formula?*

---

## 1. One run is a table

Executing a program produces a **trace**: a table with **T rows** (one per virtual cycle)
and many **columns**. A column is one per-cycle field of the CPU circuit — a bit-vector of
some fixed width:

| group | columns (width in bits) |
|---|---|
| ROM fields | `upc` 32, `rpc` 64, `seq` 32, `tgt` 32, `imm` 64, `kc` 64, `rf` 64 (26 packed flags) |
| register values | `v1`, `v2`, `rdv` — 64 each |
| memory | `rw`, `ridx` — 64 each |
| witnesses | `Bop`, `cin`, `nw`, `AND`, `T0..T2`, `Gs`, `shsrc`, `stc`, `x1..x3`, `m`, `L`, `fl`, `dynu` … |
| state | `S_in`, `S_out` — 256 bits each per 4-cycle SIMD instance |

Two facts about the shape of the table:

- **T is a power of two** (the PCS domain size — see §4). The machine stops at `HALTED`,
  then `run_padded` appends `HALTED` rows until the length is a power of two above the real
  cycle count. Those extra rows are *padding*.
- A **row** is not a polynomial. It is one slice through time: the values of all columns
  at one cycle.

## 2. A column is a polynomial

Take one column — say `upc` — and look at its T values down the table. There is exactly
one polynomial of degree < T that passes through the points `(0, c₀), (1, c₁), …,
(T−1, c_{T−1})`. That polynomial *is* the column, in another form.

Example. Three values `125, 33, 79` at x = 0, 1, 2 fit `P(x) = a x² + b x + c`:

- `P(0) = 125` → c = 125
- `P(1) = a + b + 125 = 33` → a + b = −92
- `P(2) = 4a + 2b + 125 = 79` → 4a + 2b = −46 → 2a + b = −23

Subtract: a = 69, b = −161 → `P(x) = 69x² − 161x + 125`. Check: 125, 33, 79. ✓

In general (Lagrange): `P(x) = Σᵢ vᵢ · Lᵢ(x)` with `Lᵢ(x) = Πⱼ≠ᵢ (x−j)/(i−j)`.

All arithmetic is modulo a large prime (the field `K`); a 32-bit value fits inside a field
element easily, and a negative coefficient like −161 is stored as `p − 161`.

**Why columns, not rows.** The constraints relate *rows* to each other (`upc(t+1) = seq(t)`,
"halted stays halted"), one column at a time. To test a rule between row t and row t+1 you
need the same column at two points — so each column must be a function of t. Columns are
different fields with different widths; a "row polynomial" across column indices would mix
things that have no common meaning. (And a row is just what you get back when you evaluate
every column's polynomial at the same point t.)

**The formula is not smaller than the data.** A degree < T polynomial has T coefficients —
the same count as the column's T values. That is why the proof never ships the formula; it
ships a short **commitment** and opens it at chosen points.

## 3. Commitments

A commitment is a sealed envelope in cryptographic form: publish a short value that fixes
your choice (binding — you cannot change it later), without revealing the choice (hiding —
no one can read it out of the value). Example: publish `SHA-384("42")`; later reveal 42 and
let anyone check the hash.

**Merkle tree.** A commitment to a list:

```
            root           ← the commitment
           /    \
        h(A)    h(B)
        / \      / \
   h(v0) h(v1) h(v2) h(v3)     ← leaves: the values
```

The root is the commitment. An **opening** of one leaf is the value plus its **Merkle
path** — the sibling hashes up the tree. Each path step is left or right, so the path
fixes the leaf's *position*: the leaf order is fixed (leaf i is the value at point i),
and a value from another position would not recompute to the root.

Not every commitment is a Merkle tree. A single hash (`SHA-384(msg)`) is a commitment to
one message (you open it by revealing the message). A **polynomial commitment (PCS)** is a
commitment to a polynomial with a bonus: you can later prove its value at any point the
verifier chooses. Our PCS is **Ligerito** (a Ligero-family scheme; `ligerito` profile in
the image manifest); the backend also pins the 120-bit soundness profile `provable-120`.

## 4. The opening proof

The verifier holds the root, not the polynomial. Given a point x, it wants to be convinced
that `P(x) = y` for some claimed y. The prover sends **y plus an opening proof**.

The check has two layers:

1. **Merkle paths** — the opened entries really are the committed ones.
2. **Algebraic consistency** — the opened entries could come from *one* low-degree
   polynomial.

At toy scale layer 2 is literal fitting. Suppose the prover committed to a list of values
of a degree-≤2 polynomial at x = 0…7. The verifier asks for three points, say x = 1, 3, 5.
The prover returns 2, 10, 26 with paths. The verifier fits a quadratic through those three
points (`x² + 1`), then tests one more opened point — x = 7 → 50 — against it. If the
committed list were not a real low-degree polynomial (or a value were a lie), a random extra
point fails the fit.

The real scheme cannot fit a degree-2^20 polynomial from the opened points, so it **folds
the polynomial level by level** and applies the same "these values must fit a low-degree
polynomial" check at each level:

- view the table as a matrix; a random challenge `ρ` combines the rows (fold arity `k`),
  dropping the polynomial from `n` variables to `n − k`;
- the default schedule for the full machine (T = 2^22, n = 26 variables) is
  **`[5,5,5,5]`**: 26 → 21 → 16 → 11 → 6; the last table is tiny and sent in the clear;
- the verifier samples **177 random positions per level** (rate 1/4) — that is where the
  **120 bits** of soundness come from (`n = 177` gives `(1−δ)^t ≤ 2^-120`; the "120" is a
  security level in bits, not a count of polynomials);
- the prover opens the committed codeword at those positions (value + Merkle path) and
  shows the fold relation; the verifier checks the relations, no formula needed.

**Why a lie is caught.** Two different low-degree polynomials agree on fewer than T
points — in the Reed–Solomon encoding they differ in a large fraction of positions
(`δ ≈ 0.75` for rate 1/4). With `t` independent queries the chance of missing a
disagreement is `(1−δ)^t`; 177 queries ⇒ 2^-120.

**Interaction.** The textbook protocol is multi-round (commit → challenge → queries →
respond). In practice **Fiat–Shamir** derives every challenge by hashing the transcript so
far: the prover plays both sides and sends one **proof blob**; the verifier re-derives the
same challenges by hashing and checks in one pass. No back-and-forth.

**Sizes.** The proof (the seal) grows logarithmically with T: ≈86 KB at T = 2^8 → ≈605 KB at
T = 2^22.

## 5. What the verifier reads

The public instance is four values: `(T, input, output, exit_code)`.

| field | meaning |
|---|---|
| `T` | trace length the proof is over — a power of two (`proof.log_t = log₂ T` is checked). Not the real cycle count (padding included). |
| `input` | the bound input-region bytes (artifact + input + seed + limits, §3.5) |
| `output` | the runtime's claim tuple — `image_id`, hashes, limits, `status`, `steps_used`, outbound digest |
| `exit_code` | `a0` at HALT; our `status` rides on it under a total, injective map (`VR-B7`) |

The verifier checks `T` is a power of two in `[4, 2^40]` and `proof.log_t` matches; it
never learns the exact cycle count (see `spec/zksandbox.md` §3.3, §4.3, §4.3 cost basis).

## 6. Two verification paths — and what you store

1. **Verify by proof** — check the seal against the instance; no re-execution. This is the
   path for a public chain, a third party, an auditor, a future reader.
2. **Verify by re-execution** — rerun the deterministic program on the same input and
   compare `output_hash`, `status`, `steps_used`. Needs no seal.

The seal earns its keep only in path 1. And because the prover is deterministic
(Fiat–Shamir, no RNG), **the seal is recomputable**: a rerun on the same inputs gives the
same proof. So what you retain is the small thing — artifact bytes, `input_bytes`, `seed`
(32 B), the limits, the image — not the seal.

Storage picture: the ledger anchors a single digest; the seal belongs in an evidence
store; retaining every seal for a long interactive session (tens of MB) is a choice, not a
protocol requirement. Old receipts stay valid forever under their image pins
(`spec/zksandbox.md` §2); old images stay pinned so re-proof stays possible.

## 7. The whole running process, end to end

The normative text is `spec/zksandbox.md` §4.3; this is the same pipeline in one place.

```
COMPILE  (publisher side, once per script — no input involved)
  script
    → 1. bundle & prune        pinned bundler, normalized
    → 2. subset check          the language validator (JS-Bn, rule + location)
    → 3. WASM emission         canonical WASM 1.0 MVP + memory64
    → 4. wasm → RV64I          the mapping table (data) → RV64I ELF
  → artifact = magic ‖ ver ‖ meta ‖ payload        artifact_hash = SHA-384(label ‖ bytes)
```

The artifact is self-describing: `meta` names backend, language, `compiler_image`,
`image_id`, `payload_len`, `payload_sha384`. The image (manifest hash `image_id`) pins the
machine (vk), the language profile, the limits, the slot table, the precompiles, the
softfloat and case tables.

```
RUN  (per input: artifact bytes, input_bytes, seed, step_limit, run_memory_limit)
  boundary rejects IO-B1…B5, B7, B8
  → the backend's vCPU executes the artifact's RV64I instructions
        one virtual cycle = one trace row   (an instruction is one cycle,
        except register-amount shifts: 5–6)
  → the runtime counts its own steps:  addi (count) + bgeu (vs step_limit)
        at each wasm-instruction boundary; on reaching the limit → halt,
        status = STEP_LIMIT, outcome document { "status": "STEP_LIMIT" }
  → memory ceiling (run_memory_limit) → MEMORY_LIMIT; frames → CALL_DEPTH_LIMIT;
        output size → OUTPUT_LIMIT; uncaught error → UNCAUGHT
  → the runtime writes the claim tuple into the output region:
        (image_id, artifact_hash, input_hash, step_limit, run_memory_limit,
         max_cycles, output_hash, status, steps_used,
         SHA-384(canonical_json(outbound_requests)))
  → after the run: run_padded appends HALTED rows until the trace length is a
        power of two T (≥ 4) above the real cycle count
```

Nobody in the guest reads a cycle counter — RV64I strict has no CSR and no `rdcycle`
(`0x73` accepts ECALL/EBREAK only) — so the exact cycle count is known only to the prover
(the trace length before padding).

```
PROVE  (after the trace exists)
  trace rows → witness columns → commitments (PCS) → seal
  public statement: (vk digest, T, input, output, exit_code)  +  the seal
```

```
RECEIPT
  { v, image_id, artifact_hash, seal, input_hash, step_limit, run_memory_limit,
    output_hash, steps_used, status, outbound_requests }
  (the ten-field claim tuple is what the seal attests to — §3.3)
```

```
VERIFY
  by proof:          seal + public instance → ACCEPT | REJECT (VR-Bn)     — no re-execution
  by re-execution:   rerun, compare output_hash / status / steps_used     — no seal
```

Who does what: the **host** (outside the spec) loads the image, supplies the run inputs,
runs the prover and consumes receipts; the **backend** is vCPU + prover + verifier; the
**runtime** (the artifact's compiled code plus the image's runtime library) is what
gets proven. Nothing the host supplies is a value in the proof.
