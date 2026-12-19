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

## Activation note

Precompiles do not use a `language.extensions` id: an image exposes them by listing
qualified entries in the manifest `precompiles` array (closed, image-pinned,
§3.6). The image is a new 0.2.x image (`image_id` changes); v1 (`1.0.0`) images and
their menus stay untouched. Tier-1 selectors `a7=1/2` and HALT `a7=0` stay as
ruled in `spec/notes/mul64-design.md`; §9.2.3 fixes Tier-2 selectors/ABI.
Requires the 2.0.0 manifest support from F-14a if the image activates any language
extension; a precompile-only image can remain a 1.0.0 manifest with an extended
`precompiles` list.

## Deliverables (three slices, one commit each, pushed to origin/develop)

- [ ] **F-13a — `sha256_compress` (a7=3).** Circuit gadget + selector dispatch +
      buffer ABI per §9.2.3; FIPS 180-4 KAT vectors; measured cycles/call; witness
      within the 7,680 bits/instance reserve; proof smoke.
- [ ] **F-13b — `sha256_extend` (a7=4).** Message-schedule expansion gadget/ABI
      per §9.2.3; KATs vs host SHA-256 schedule; measured cycles/call; proof smoke.
- [ ] **F-13c — runtime wiring + manifest + evidence.** `crypto.sha256` uses the
      qualified pair internally with byte-identical output; add qualified names to
      `precompiles` in a new image manifest; soft-vs-precompile identity tests;
      evidence note `spec/notes/f13-tier2-precompiles.md`; TASKS/PLAN updates.
      `keccak_permute` (a7=5) only if a workload/slot rule asks for it.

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
