# F-45 — cross-host build determinism (F-44 finding; prerequisite for F-05b)

**Status:** DONE 2026-12-23 — evidence `spec/notes/f45-build-determinism.md`; F-05b remains gated.
**Type:** determinism bug/fix. No wire, receipt, circuit, proof-format, verifier,
or manifest-schema change intended; the contract is that the *same* source +
pinned recipe produces the same bytes on any host.

## Job

Find and fix why a clean build of the same commit produces different image/vk/proof
bytes on different hosts. F-44 exposed it concretely; it also means the proof hashes
in F-25/F-40/F-44 evidence are host-local (see the host-build caveats already added
to those notes).

## Evidence (2026-12-23)

- Same commit `f25e841` / example `examples/credit-transfer-batch/script.js`:
  - agent host (12 GiB WSL): bundle 20,139,175 B, `image_id` `81d30536…`, vk
    `9e1d3179…` (5,488,798 B), proof 569,142 B `8cc3689c…`.
  - 8 GB box: bundle 20,139,527 B, `image_id` `6d5e7e43…`, vk `4be0206d…`
    (5,488,894 B), proof 571,414 B `32e1d161…`.
  - Behaviour is the same on both (T=1,048,576, output identical, off/on proofs
    identical within the host, `zks verify` OK against the bundle's own vk; box:
    off 115.96 s/2,002 MiB, on @512 MiB 194.18 s/512.5 MiB).
- Earlier echo/ct bundles also differed by ~352 B across the same two hosts
  (box sha `20b901c1…` vs agent `c7f4210f…`); agent-host proofs were
  `ebf66424…`/`9d0871ad…` vs box `4fb1f9c9…`/`c5bcc3db…`. After the F-25 fix-up
  the notes list the box hashes, so current tables mix hosts — fix by making the
  build deterministic and then aligning all evidence on one declared host (or
  label per host).

## Read first

- `images/js-v1/build.sh` (image/ELF/vk/manifest build, panic-path remap, link
  layout, clang/lld usage), `images/js-v1/runtime-abi/`, `packages/cli/scripts/`
  (`build-binary.sh`, `stage-assets.sh`), `engine/crates/zks/src/main.rs` compile
  path (`zks compile`), `compiler/tools/lower/lower.mjs`, bundle format
  (`bundle.rs`), `spec/zksandbox.md` §3.1/§8, `tasks/feature/F-05b-tasks.md`
- `spec/notes/f44-large-example.md`, `spec/notes/f25-host-memory-manager.md`,
  `spec/notes/f40-tenant-housekeeping.md`, `probes/p03-mem-manager/`

## First diagnose (F-45a, report before changing)

1. Confirm which bytes differ: manifest/image_id, ELF, vk, artifact, bundle
   padding. Compare the two hosts' bundle entries/tool versions (`clang --version`,
   `ld.lld --version`, `rustc --version`, `rust-src` presence, node/python
   versions, env vars, checkout paths).
2. Test candidates on one host first: two checkout paths (e.g. `/workspace/zksandbox`
   vs `/tmp/zks-copy`), `TMPDIR`, `PWD`/`RUSTFLAGS`; check whether absolute paths get
   embedded (debug/path strings, `compiler_image`, clang `-fdebug-*`, linker
   build-id, `__DATE__`, HashMap ordering, etc.). Use `cmp`/diffs, not guesses.
3. Report the exact root cause and the smallest fix; if the cause is in the gated
   backend-fork core (OQ 5), stop and report instead of widening scope.

## Deliverables

- [x] **F-45a — diagnosis note** (`spec/notes/f45-build-determinism.md`): diff
      table host A vs host B, root cause, and the candidate fix (or the gate
      blocker if it's in the fork core).
- [x] **F-45b — fix**: make a clean build of the same commit byte-identical across
      hosts/checkout paths (bundle bytes, `image_id`, vk, proof for a fixed
      example), with a test/script that checks it; no wire/receipt/proof change.
      If toolchain pinning is the cause, pin the exact missing component/version in
      the build recipe/CI (this is also input to F-05b).
- [x] **F-45c — evidence alignment**: after the fix, regenerate/report one
      declared-host table for F-25/F-40/F-44 (or label each host's hashes clearly);
      remove the mixed-host hash ambiguity; update TASKS/PLAN/caveats. Verify
      `zks verify` OK and run `cargo test --release --offline -p zks --test cli`,
      `node compiler/tools/vector-runner.mjs`, V-05 gate.

## Constraints

- No wire/receipt/circuit/layout/manifest-schema/verifier change; tracked image
  pins stay; do not fake/hand-copy hashes across hosts.
- Do not weaken the F-05b gate; if the fix is fork-core, report and leave F-05b
  gated. Use the 8 GB box for heavy builds/proofs and sleep it after.

## Acceptance

A fresh clean build at the fixed commit on two hosts (or two unrelated checkout
paths on the test host plus the second host) yields identical bundle/image_id/vk
and identical proof bytes for a fixed example, with `zks verify` OK; evidence tables
have no mixed-host hashes; diagnosis + commands recorded.
