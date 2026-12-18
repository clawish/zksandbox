# Runtime startup / cycles-per-step measurement (F-04.4)

Status: **BLOCKED on the F-RT runtime image/hello artifact (2026-12-18)** — `clang-20` + `ld.lld` and vendored `backend/` with built `backend/target/release/om` are present; the remaining requirement is the compiled runtime image/hello artifact (F-RT) to measure, so no numbers are fabricated.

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

`clang-20` (and `lld`) are installed user-locally at `~/.local/llvm20`
(`~/.local/bin/clang-20`); the vendored fork (`backend/`, c=6/pmul8/mul64/divrem64)
is built at `backend/target/release/om`. Simple bridge ELF differentials run
locally and pass. The F-RT runtime image/hello artifact is still needed for the
real startup/step measurement; numbers remain pending that artifact.
