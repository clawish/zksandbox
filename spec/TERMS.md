# TERMS.md — Normative Glossary

> **Purpose:** one vocabulary across `zksandbox.md`, `language/js.md`, the toolchain and the
> backend. If a term is used in another sense, that is a defect. **Taxonomy** classifies
> hierarchies; this file is terminology.

| Term | Definition |
|---|---|
| **Compiler / toolchain** | The off-module AOT factory: `script → bundle → subset-check → WASM → RV64I ELF → artifact`. Runs before a run, seed-independent, pinned by `compiler_image`. |
| **Runtime library** | The fixed support code linked into every program for an image: builtins, string/JSON/array helpers, softfloat, slot implementations (no guest step/cycle counter). Pinned in the image manifest (`softfloat`, `tables`, `allocator`, `slots`, `precompiles`). |
| **Runtime image** | The fixed bundle of backend + language profile + runtime library, pinned by `image_id` (the manifest hash). The spec previously called this an **interpreter image**; **interpreter** is retired as a product term to avoid implying runtime interpretation of source. |
| **Image ceiling** | Policy limits fixed in the runtime image manifest. For memory: `limits.max_image_memory_bytes`, the maximum runtime linear memory any run of this image may request. |
| **Runtime** | The program the module proves: the artifact's compiled script together with the runtime image's fixed runtime library, executing on the backend during proving. What zkVM documentation generically calls the **guest**; backend ABI docs may keep "guest". **Interpreter** is a deprecated alias — do not use it for new text. |
| **Artifact** | The immutable compiled-script byte string produced by the toolchain: `magic || format_version || meta || payload`, where `payload` is the RV64I ELF. Pinned by `artifact_hash`. |
| **Run / executed run** | One backend execution of `artifact + input_bytes + seed` under a runtime image, with `run_memory_limit`. Produces a receipt when it reaches the runtime. Cost is the proof's public padded trace `T`; host admits `(A,T)` before proving. |
| **Backend** | The swappable zkVM machinery: vCPU + circuit + prover + verifier. Executes the runtime's RV64I instructions during proving and produces the seal. |
| **Backend RAM / `ram_log_words`** | Circuit RAM capacity: `2^A` words × 8 bytes per word; word `w` at `RAM_BASE + 8·w`. `A = ram_log_words` is a keygen/vk parameter. The v1 circuit bounds `3 ≤ A ≤ 28` (2 GiB at A=28). |
| **Runtime memory** | The runtime's linear memory (wasm memory64): where the compiled script's heap, arrays, strings, stack and runtime state live. Bounded by image `max_image_memory_bytes` and per-run `run_memory_limit`. Not artifact size and not prover RAM. |
| **Prover** | The proof-generation machinery (inside the backend). It executes/witnesses the backend trace and produces the seal; it is not the JS semantic engine. |
| **Proof / seal** | The cryptographic proof result attested by the backend, carried as `seal` in the receipt. Execution happens during proving — not "inside the proof". |
| **Receipt** | The stable result contract: `{v, image_id, artifact_hash, seal, input_hash, run_memory_limit, output_hash, status, outbound_requests}`. |
| **Run limits** | Per-run `run_memory_limit` (≤ `max_image_memory_bytes`), supplied at the boundary and committed in the receipt; enforced inside the runtime. `step_limit`/`max_cycles`/`steps_used` are removed (2026-12-20(e)); proof cost is public padded `T`. |
| **Host watchdog** | Operational-only timeout/config (e.g. `max_runout_time`). Stops a run/prover externally; never a language status or receipt field; reported out-of-band. |
| **Prover memory** | Host RAM used by the prover (≈1.6–1.85 KiB per padded cycle T). Operational measurement, not a protocol field. |
| **Prover scratch** | The prover's explicit disk-backed working store for out-of-core proving (witness rows, commitment tables, PCS openings), measured by peak size and wall-clock cost. The plain name; "disk" is only its location. **OS swap is not this**: kernel paging is outside the model and is never a mechanism the module relies on. |
| **Host memory manager** | The host-side layer that supplies prover/runtime memory as one pool over RAM + disk (placement, eviction, capacity). Clients allocate and free ordinary memory (`Vec`) and never see placement; the manager owns the physical store and its lifetimes. "Spill" is a verb (an allocation was spilled), not a component name; "scratch manager" is wrong. Distinct from **prover scratch**: that is the store; the manager is the layer that provides it. Term adopted 2026-12-23 from P-03. |
