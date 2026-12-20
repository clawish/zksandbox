# Archived P-09/P-10 probe circuit code (F-26.11)

Probe-only P-09/P-10 code was extracted from the production crates by F-26.11
so production builds no longer define or compile `p09_w8192`,
`p09_w8192_full`, `p09_w4096`, or `p10_w4096_direct`. Historical P-07–P-10
reports/results remain unchanged under `probes/p07`, `probes/p09/results.json`,
`probes/p10/results.json`, and the historical notes in `spec/notes/`.

## Provenance

- Extraction base commit: `e5bc3f9` (the F-26.11 parent; all probe code below
  existed in production crates at that commit).
- Archived patch: `restore-probe-code.patch` — a reverse diff that re-adds the
  removed probe-only code/tests/example/features to the post-F-26.11 tree.
- Archived copies of the deleted probe tests and example are in this directory:
  `p09_probe.rs`, `p09_probe_w4096.rs`, `p09_probe_w8192_full.rs`,
  `p10_probe.rs`, `p09_stats.rs`.

The patch touches only: `om-isa` (`bytecode.rs`, `Cargo.toml`), `om-format`
(`lib.rs`, `Cargo.toml`), `om-circuit` (`circuit.rs`, `tests/circuit.rs`,
probe tests/example, `Cargo.toml`), `om-protocol` (`keygen.rs`, `Cargo.toml`),
and the feature manifests of `om-prover`, `om-sdk`, `om-verifier`, `om`.

## Reproduction (exact base checkout)

```bash
git worktree add --detach /tmp/zksandbox-p09-p10 e5bc3f9
cd /tmp/zksandbox-p09-p10/backend

cargo test -p om-circuit --features p09_w8192 --test p09_probe
cargo test -p om-circuit --features p09_w4096 --test p09_probe_w4096
cargo test -p om-circuit --features p09_w8192_full --test p09_probe_w8192_full
cargo test -p om-circuit --features p10_w4096_direct --test p10_probe

# Layout/constraint stats for each probe feature:
cargo run -p om-circuit --features p09_w8192 --example p09_stats
cargo run -p om-circuit --features p09_w4096 --example p09_stats
cargo run -p om-circuit --features p09_w8192_full --example p09_stats
cargo run -p om-circuit --features p10_w4096_direct --example p09_stats
```

## Reproduction (restore on top of F-26.11)

Apply the archived patch to a clean F-26.11 tree (with no later edits to the
touched files), run the same commands above, then revert:

```bash
git apply probes/f26.11-p09-p10-circuit/restore-probe-code.patch
# ... run commands from backend/ ...
git apply -R probes/f26.11-p09-p10-circuit/restore-probe-code.patch
```

Archived probe code is not part of any production Cargo feature, build, test,
or manifest after F-26.11.
