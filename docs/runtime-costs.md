# Runtime startup / cycles-per-step measurement (F-04.4)

Status: **BLOCKED in this workspace (2026-12-18)** — the measurement requires the
backend fork checkout (`OM_FORK_DIR`, default `<repo>/backend` (vendored fork)), its
release `om` binary, and a RISC-V guest toolchain (`clang-20` / `clang-14` +
`ld.lld`). None are present in this WSL checkout, so no numbers are fabricated.

## Method (reproducible on a builder with the pinned toolchain)

1. Build/check the runtime image with the fork's pinned guest toolchain and
   `om` (`target/release/om`). Build a hello-world artifact whose output region
   records a step marker at the first script step.
2. Run the T=minimum fixture and the N-step fixture with the fork's phase/cycle
   tracer (`OM_TRACE=1`):
   ```bash
   OM_TRACE=1 om run --elf hello.elf \
     --ram-log-words 16 --input-log-words 12 --output-log-words 8
   ```
3. Record the trace length (cycles) for:
   - startup: `cycles(N=0)` — cycles before the first script step;
   - steps: `(cycles(N=max) - cycles(N=0)) / N` — cycles per runtime step.
4. Paste raw trace excerpts, padded `T`, peak RSS, and the two derived numbers
   here.

## Current blocker

`clang-20` (and `lld`) are now installed user-locally at
`~/.local/llvm20` with a wrapper at `~/.local/bin/clang-20`, and the base
upstream `harden` checkout is vendored at `<repo>/backend` (snapshot `f0d2e5c`; upstream base `ed123f2`)
(`ed123f2`, `target/release/om`). Simple bridge ELF differentials run locally.
What is still missing is the F-RT runtime image/hello artifact and the writer's
local fork commits (c=6/pmul8/mul64/divrem64) for a real startup/step
measurement; numbers remain pending that runtime artifact.
