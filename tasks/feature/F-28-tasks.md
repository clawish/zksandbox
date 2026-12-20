# F-28 — backend host-tool naming + RV64IM surface alignment (later)

**Status:** DONE 2026-12-21 — owner naming ruling 2026-12-21 executed; evidence `spec/notes/f28-naming-cleanup.md` (slices F-28a–F-28d complete; no protocol/layout/wire change).
**Done summary:** renamed all 17 backend crates `om-*`→`zks-*` and binary `om`→`zks` (no alias), updated Cargo deps/imports/locks, scripts, CI, tests, image/verifier/compiler tools, env vars (`ZKS`, `ZKS_TRACE`, `ZKS_BACKEND_DIR`), guest example API/header/target and Python reference package (`zksref`), removed upstream `repository` metadata, rewrote `backend/README.md`/`zks --help`/root README/docs for RV64IM/c6; image rebuilds unchanged (A24 `f7bd2387…`/`fcd900df…`, A20 `c0fc137c…`/`201ea1a9…`); deterministic verifier wasm refreshed to 756,088 B sha256 `72ac32a9…`; protocol IDs/test labels/historical lineage preserved; verification in note.

**Owner ruling (2026-12-21):** rename the backend engine crate family `om-*`
→ **`zks-*`** and the host binary `om` → **`zks`** (`zks keygen|prove|verify|run`).
Standalone project: do **not** mix Clawish/claw branding into these names.
Keep compiler/runtime crates `zkvm-*` unchanged. Keep open-magnetar lineage
only in LICENSE/NOTICE/provenance/changelog, not in identifiers. Ruling
recorded; execute after the first RV64IM image lands (after F-26.6).
**Type:** feature (naming/docs/CLI surface; no proof-circuit/layout/wire change).
**Read first:** `README.md`; `backend/README.md`; `spec/zksandbox.md` §3.6 and
backend identity notes; `backend/crates/om/src/main.rs` (CLI usage/help);
`tasks/feature/F-26-tasks.md` (RV64IM/c6 changes); `images/js-v1/build.sh`
and `images/*/build.sh`, `test_*` scripts; `.github/workflows/`.

## Job

Clean up the stale backend naming and RV64I documentation left after the
RV64IM/c6 fork. The current host binary is `om` ("Open Magnetar host tool")
and `backend/README.md` still describes strict RV64I, although the current
`backend/target/release/om` is the RV64IM backend (`backend.id="rv64im"`,
v0.2.0, c6 layout, all 13 M ops macro-expanded).

This is a surface/naming feature task, not a protocol or proof change. It runs
later; for now everything continues to invoke `om`.

**Owner ruling needed first:** final user-facing CLI/binary name (for example
`zksandbox`, `zs`, or keep `om` with corrected help/docs), whether to rename
the internal `om-*` Rust crates/packages, whether to keep an `om` compatibility
alias during transition, and whether the old help/README strings must change
everywhere or only active surfaces. Record the ruling at the top of the task
when started.

## Scope

1. **Audit active naming.** List every active occurrence of `om`,
   `open-magnetar`, "Open Magnetar host tool", and "strict RV64I" in code,
   README/help, build scripts, image scripts, tests, CI and user-facing docs.
   Distinguish:
   - active user-facing/tool names to update;
   - protocol/backend IDs that must stay (`backend.id="rv64im"`, legacy
     `"rv64i"` pins, image manifests, receipt fields);
   - historical/legal/lineage references that must stay (LICENSE/NOTICE,
     provenance, changelog rows, open-magnetar attribution).
2. **RV64IM documentation alignment.** Update `backend/README.md`,
   `om --help`/usage text, backend overview docs and image READMEs so they
   describe the current RV64IM/c6 backend truthfully instead of strict RV64I.
   Keep historical rv64i image documentation accurate.
3. **Rename implementation (if ruled).** Rename the CLI binary/crate and any
   approved `om-*` crates/docs; update every call site:
   - `images/*/build.sh`, `package.py`, test scripts;
   - `compiler/**` tools and docs referencing `om`;
   - `backend/crates/**` binary/package names, tests, generated examples;
   - CI workflows, READMEs, task examples, scripts.
   Do not blind find/replace; keep lineage/provenance/historical references.
   Add a transition alias/shim only if the owner ruling asks for one.
4. **Compatibility and reproducibility.** Renaming the host tool must not
   change proof semantics, layouts, vk bytes, image IDs, artifact hashes, or
   receipt formats. Verify:
   - image rebuilds produce the same manifest/image_id/ELF/payload hashes as
     before (or explicitly report any unavoidable difference and obtain
     ruling);
   - deterministic verifier build and V-05 release gate behavior;
   - current `om`-invoking tests still pass (or updated invocations pass);
   - old pinned `rv64i` image artifacts remain valid and parse under their
     pinned paths;
   - `backend.id`/wire fields/limits are unchanged.
5. **Documentation/report.** Record the chosen names, audit list, renamed
   surfaces, kept historical/lineage references, compatibility alias decision,
   and verification evidence in `spec/notes/f28-naming-cleanup.md`.

## Slices

- **F-28a — audit + docs/help truthfulness (independent of final name).**
  Fix stale "strict RV64I"/"Open Magnetar host tool" active strings without
  renaming yet; list target rename map and wait for owner ruling if needed.
- **F-28b — CLI/binary rename** per owner ruling; update all invocations and
  tests; keep alias if requested.
- **F-28c — optional internal crate/package rename** per ruling; update
  Cargo names/imports/docs; verify reproducibility.
- **F-28d — verification/report:** run full relevant gates, record image/ELF/
  proof identity checks and grep audit; write note and update tasks.

## Constraints

- Use `om` unchanged until this task is explicitly started.
- No protocol/layout/circuit/spec-behavior change; no change to
  `backend.id="rv64im"`, manifests/receipt wire format, or historical
  open-magnetar lineage/license/attribution.
- Do not rewrite historical changelog rows/dates or pinned old artifacts to
  the new name.
- Preserve reproducibility; report any byte changes before merging.
