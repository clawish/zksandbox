# F-13 — Tier-2 precompiles (0.2.x backlog)

**Status:** parked 0.2.x. **Type:** feature.

## Job

Add the Tier-2 precompile menu entries from spec §3.6 — `sha256_compress`,
`sha256_extend`, and `keccak_permute` on demand — per the pre-written ABI in
§9.2.3 as closed, image-pinned, runtime-internal precompiles with KATs,
measured cycle costs and proof coverage. Tier-1 `mul64`/`divrem64` remain the
current product path.

## Read first

- `spec/zksandbox.md` §3.6, §9.2.1, §9.2.3, §8; `spec/notes/mul64-design.md`, `spec/notes/oq13-gadget-decode.md`
- `tasks/feature/F-04p-tasks.md`; backend fork/precompile code

## Deliverables

- [ ] Implement against the pre-written requirements (`spec/zksandbox.md`
      §9.2.3): selectors `a7=3/4/5`, buffer ABI, runtime-internal rule and witness
      reserve are fixed there; report a contradiction instead of changing them.
- [ ] Each entry implemented independently: gadget/opcode/selector semantics,
      KAT vectors, measured cycles per call, proof smoke, manifest menu update.
- [ ] Evidence/tests and TASKS/PLAN updates; no manifest mutation for an entry
      not fully qualified.

## Do

- [ ] Implement `sha256_compress` and `sha256_extend` under the closed menu and
      prove their circuit/row behavior; add `keccak_permute` only if a workload
      demands it.
- [ ] Verify soft vs precompile byte-identity and measure cycles/size impact.
- [ ] Update `precompiles` list and image manifest only for qualified entries.

## Constraints

- No speculative widening; stay within §3.6 design rules and approved layout.
- Each feature separately accepted/KAT-tested; no catch-all gadget.
- No A=28 proving on a constrained host.

## Acceptance

Every shipped Tier-2 entry has KATs, measured cost, proof smoke, manifest
listing, and the required spec design record; unqualified entries stay out.
