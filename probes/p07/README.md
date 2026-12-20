# P-07 probe guest sources and inputs

`p07_bench.c` is the heavy workload guest used for the P-07/P-08 layout-width
comparison (`spec/notes/p07-width-layout-probe.md`,
`spec/notes/layout-instance-comparison.md`). It reads 16-byte little-endian
input: `mode: u64 || n: u64`.

| mode | workload | inputs |
|---|---|---|
| 0 | tiny one-step | `m0.in` |
| 1 | text/byte-mix, no M | `m1.in` (100), `m1big.in` (3200) |
| 2 | dense ALU, no M | `m2.in` (100), `m2big.in` (3200) |
| 3 | multiply-heavy: `mul` + `mulhu` per iter | `m3.in` (20), `m3big.in` (160) |
| 4 | numberToString-like: `mul` + `divu` per iter | `m4.in` (10), `m4big.in` (40) |

Build recipe (same shape as `probes/p09/build_guests.sh`): clang-20
`--target=riscv64 -march=rv64im -mabi=lp64 -mcmodel=medany -mno-relax -O2
-nostdlib -ffreestanding -fno-pic -fno-builtin`, `-Ibackend/guest`, with the
guest `rt/start.S`/`verifier/fixtures/start.S` entry and link script, A=20,
I=12, O=8, `--max-code-words=1048576`, profile `provable-120`/sha384/ligerito.
The guest writes one u64 output (`om_write_u64`), exit code 0.

Stored proof numbers are probe-time build values; later VM changes shift exact
proof bytes (T/cycles and outputs unchanged). Results are in
`spec/notes/p07-width-layout-probe.md` and `probes/p07/layout_results.json`.
