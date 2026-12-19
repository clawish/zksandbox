# P-02 — A/T prover-memory sweep evidence

Non-normative probe evidence for `tasks/probe/P-02-tasks.md` (formerly P-1) and
`spec/zksandbox.md` §1.1/§3.1/§3.3/§4.3. Host-side prover budget gate and the
low-A A=20 real seal are already recorded in `spec/notes/v01-evidence.md`; this
note adds the host-limited A/T sweep as far as this machine safely allows.

## Harness and exact commands

Reproducible harness:

```bash
python3 probes/p02-sweep/run_sweep.py --out probes/p02-sweep/results.json
```

The script (raw results in `probes/p02-sweep/results.json`) builds the minimal
RT-6a hello ELF for each iteration count N targeting padded T, keygens per
(A,T) ELF with the pinned `ligerito/provable-120/sha384` profile, and runs the
same command template for each point:

```text
om keygen --elf <hello_nN.elf> --out <vk> --hash sha384 \
  --ram-log-words <A> --input-log-words 12 --output-log-words 8 \
  --pcs ligerito --profile provable-120
om prove --vk <vk> --elf <hello_nN.elf> --input <empty> \
  --out <proof.bin> --instance <inst.bin> --max-cycles <T>
```

Each proof runs under a per-child memory/time safety guard: `/proc/<pid>/VmRSS`
is sampled every 50 ms with a **7 GiB RSS watchdog**, a 300 s wall timeout, and
a host `MemAvailable < 768 MiB` guard. Peak RSS is taken from Linux
`wait4().ru_maxrss` for the exited/killed child (exact), with sampled peak also
recorded. Instance `T` is parsed from `OMIN v1` and asserted equal to the target
T. `N=100/800/1600/3600` produce padded T = 2^15 / 2^18 / 2^19 / 2^20
respectively. No A=28 process is ever started on this host.

### Hardware / memory / swap posture

| Item | Value |
|---|---|
| Host | WSL2 Linux 6.6.87.2-microsoft-standard-WSL2 x86_64 |
| CPU | AMD Ryzen 5 5600U with Radeon Graphics (12 logical CPUs) |
| Physical memory | 12,248,276 KiB total (~11.68 GiB) |
| MemAvailable at sweep start | 10,326,608 KiB (~9.85 GiB) |
| Swap | 8,388,608 KiB total (~8.0 GiB), 8,182,316 KiB free at start |
| `om` binary | `/home/tauora/zksandbox-wsl/backend/target/release/om` |
| `om` sha256 | `c6fafc1e1fa23ce3c4f521026b06ffedc4207bdb8abc68d571680aa4d3b56d8c` |
| Conservative gate budget used in report | 7,516,192,768 bytes (7 GiB) |

Host posture is **constrained for high-A dense proving**: existing evidence in
`images/js-v1-a28/README.md` records A=28 hello `om prove` OOM-killed on this same
12 GiB WSL host (~10.7 GiB anon RSS at kill), and the conservative
`zkvm_receipt::prover_budget` model estimates A=26 at ≥16 GiB even at T=64.
Therefore A=28 is explicitly **not attempted**; A=26 was attempted only under
the 7 GiB OS watchdog so an overrun is killed cleanly without risking a host
OOM kill.

## Sweep results

| A | T | N | gate (7 GiB model) | outcome | peak RSS (MiB / GiB) | wall (s) | proof bytes |
|---:|---:|---:|---|---|---:|---:|---:|
| 16 | 32,768 (2^15) | 100 | ADMITTED | SUCCESS | 225.5 / 0.220 | 3.957 | 327,902 |
| 16 | 262,144 (2^18) | 800 | ADMITTED | SUCCESS | 640.7 / 0.626 | 16.567 | 467,910 |
| 16 | 524,288 (2^19) | 1,600 | ADMITTED | SUCCESS | 1,033.0 / 1.009 | 28.026 | 510,006 |
| 16 | 1,048,576 (2^20) | 3,600 | ADMITTED | SUCCESS | 1,898.2 / 1.854 | 58.669 | 566,534 |
| 20 | 32,768 (2^15) | 100 | ADMITTED | SUCCESS | 290.8 / 0.284 | 6.314 | 332,142 |
| 20 | 262,144 (2^18) | 800 | ADMITTED | SUCCESS | 654.3 / 0.639 | 20.546 | 467,862 |
| 20 | 524,288 (2^19) | 1,600 | ADMITTED | SUCCESS | 1,044.5 / 1.020 | 27.940 | 513,574 |
| 20 | 1,048,576 (2^20) | 3,600 | ADMITTED | SUCCESS | 1,904.5 / 1.860 | 56.273 | 570,470 |
| 24 | 32,768 (2^15) | 100 | ADMITTED | SUCCESS | 2,122.6 / 2.073 | 16.273 | 333,230 |
| 24 | 262,144 (2^18) | 800 | ADMITTED | SUCCESS | 2,335.1 / 2.280 | 27.493 | 469,030 |
| 24 | 524,288 (2^19) | 1,600 | ADMITTED | SUCCESS | 2,463.4 / 2.406 | 39.197 | 512,278 |
| 24 | 1,048,576 (2^20) | 3,600 | ADMITTED | SUCCESS | 2,852.3 / 2.785 | 66.293 | 570,086 |
| 26 | 32,768 (2^15) | 100 | REFUSED | ABORTED_RSS_GUARD_EXCEEDED (>7 GiB) | 7,170.7 / 7.003 | 72.582 | — |
| 26 | 262,144 (2^18) | 800 | REFUSED | ABORTED_RSS_GUARD_EXCEEDED (>7 GiB) | 7,186.0 / 7.018 | 64.416 | — |
| 26 | 524,288 (2^19) | 1,600 | REFUSED | ABORTED_RSS_GUARD_EXCEEDED (>7 GiB) | 7,177.0 / 7.009 | 65.894 | — |
| 26 | 1,048,576 (2^20) | 3,600 | REFUSED | ABORTED_RSS_GUARD_EXCEEDED (>7 GiB) | 7,169.4 / 7.001 | 99.645 | — |
| 28 | 32,768 (2^15) | 100 | REFUSED | NOT_ATTEMPTED_CONSTRAINED_HOST | — | — | — |
| 28 | 262,144 (2^18) | 800 | REFUSED | NOT_ATTEMPTED_CONSTRAINED_HOST | — | — | — |
| 28 | 524,288 (2^19) | 1,600 | REFUSED | NOT_ATTEMPTED_CONSTRAINED_HOST | — | — | — |
| 28 | 1,048,576 (2^20) | 3,600 | REFUSED | NOT_ATTEMPTED_CONSTRAINED_HOST | — | — | — |

`om verify` was not re-run for each sweep proof (verification is not the
measurement target; V-01/V-05 cover verification of real proofs). Proof hashes
and exact per-row stdout/stderr are in `probes/p02-sweep/results.json`.

## Interpretation and recommendation

- A=16/20/24 all succeed across the relevant padded T range (2^15..2^20).
  A=24 is the largest A that completed: at T=2^20 it peaked at **2.785 GiB**
  RSS, **66.3 s** wall, **570,086 B** proof; at production baseline T=2^18 it
  peaked at **2.280 GiB**, **27.5 s**, **469,030 B** proof.
- Comparing A at fixed T=2^20: A=16 (1.854 GiB) and A=20 (1.860 GiB) are
  trace-dominated; A=24 adds ~0.9–1.0 GiB dense-witness overhead but stays
  comfortably within the 7 GiB guard. At T=2^15 the A-dependent dense cost is
  visible (A=24 2.073 GiB vs A=20 0.284 GiB).
- A=26 is refused by the conservative 7 GiB host gate (model estimate ≥16 GiB)
  and in practice crossed the 7 GiB RSS watchdog at every attempted T
  (32,768–1,048,576) before proof completion; no OOM occurred because the
  watchdog killed it. A=28 was not attempted at any T. A=28 is
  unmeasurable on this constrained 12 GiB host and was not attempted.
- **Recommendation:** keep **A=24** as the production image-profile default
  candidate. It supports the 96 MiB image-memory ceiling with measured
  prover peak RSS ≤2.8 GiB at T≤2^20 and ≤2.3 GiB at the T=2^18 baseline,
  while A=26 already exceeds a safe 7 GiB prover footprint on this class of
  host. A=28 remains a high-memory profile only for adequate hosts (≥32 GiB
  recommended). Any change to the production manifest remains an explicit
  spec/image ruling; no manifest/spec profile was changed by this probe.
- **Unmeasurable / environment-limited points (explicit, never counted as
  successes):** A=26 all T (aborted at >7 GiB OS guard / refused by 7 GiB model
  gate) and A=28 all T (not attempted on constrained host). Adequate-machine
  A=26/28 confirmation remains pending for a larger host; it does not change
  the A=24 recommendation for this host class.
