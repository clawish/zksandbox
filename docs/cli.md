# zks CLI — quickstart and command reference

> User guide. Normative CLI contract: [`../spec/zksandbox.md`](../spec/zksandbox.md) §4.4.
> No receipt-format, circuit/layout, manifest-schema, image-ID or `backend.id` change is part of the CLI.

The host binary is `zks` (built from `engine/` with `cargo build --release -p zks`).
It provides the public **compile once, run with proof by default** flow and keeps the
raw backend verbs as an escape hatch. The binary makes no network calls except an explicit `zks image add` of an
http(s) image bundle (local/file bundles and all other commands work offline).
Running `zks` with no arguments prints the same usage as `zks --help` (stdout, exit 0).

## Quickstart

From the repository root:

```sh
# 1. Build the host CLI (once)
(cd engine && cargo build --release -p zks)
export PATH="$PWD/engine/target/release:$PATH"

# 2. Compile a JavaScript script into a reusable bundle
cat > hello.js <<'JS'
__call("output.write", ["hello"]);
JS
zks compile hello.js -o hello.zks

# 3. Real local execution/trace only: prints result and exact padded T, no proof or receipt
zks prerun hello.zks

# 4. Real default flow: execute -> prove -> verify -> canonical receipt
zks run hello.zks --out hello.receipt.json

# Or compile and run a script on demand, and cap the proof cost
zks prerun hello.js --input "some UTF-8 text"
zks run hello.js --input "some UTF-8 text" --seed-hex "$(printf '00%.0s' {1..32})" --max-t 8192
```

`zks run` with a `.zks` bundle or `.js` script executes, proves, and verifies by default.
Use `zks prerun` when you want the real execution result and its exact padded trace length
`T` without a proof; use `zks run --max-t <n>` to refuse proving when that cost is above
your limit. (`zks run` does not accept `--no-prove`; use `prerun`.)

## Updating and uninstalling

The CLI is distributed through npm; there are no `zks update` or `zks uninstall` subcommands.

```sh
npm install -g @zksandbox/cli@latest   # upgrade to the latest release
zks --version
npm uninstall -g @zksandbox/cli        # remove
```

## Public commands

### `zks compile <script.js> -o <bundle.zks> [--image <profile|name@release>] [--config <path>]`

Compiles a JavaScript script with the selected runtime image profile through the existing
AOT pipeline (script -> canonical WASM -> RV64IM ELF + runtime staticlib -> keygen ->
artifact). By default it uses `--image` if supplied, else `[image] default` from the host
config (see below), else the bundled `js-v1` profile (A=24, RV64IM/c6). Current RV64IM
profiles under `images/` are selectable by directory name (`js-v1`, `js-v1-a20`,
`js-v1-bigint`, `js-v1-libm`, `js-v1-map-set`, `js-v1-number-formats`); an installed
official image is selected as `name@release` (for example `js-v1@0.1.1`). Historical RV64I
profiles such as `js-v1-a28` are rejected with a clear error. Extension rules are enforced
by the profile's lowering/manifest recipe (for example, BigInt requires the
`js-v1-bigint` profile).

`-o`/`--out` is required. The output suffix must be `.zks` (or an unknown/no suffix; a known
scheme suffix such as `.json`/`.elf` is rejected as an output mismatch). `--config <path>`
selects the config file used for `[image] default`. The compiler prints `profile`,
`image_id`, `artifact_hash`, `bundle_bytes`, and the deterministic entry list.

Plain local builds use whatever compiler/linker is available (`clang-20`, else `clang`) and
produce a valid custom image with its own `image_id`, `vk` and proof bytes — no toolchain
warning or refusal. The official reference image record (`images/OFFICIAL_IMAGES.md`,
`images/official-images.json`; current `js-v1@0.1.1`, tag `image-js-v1-0.1.1`,
`image_id=4004b3f9…e28a`) uses the exact pinned toolchain in
`compiler/toolchain-versions.json` (`OFFICIAL_IMAGE_BUILD=1`) and is attached to its
GitHub release tag by the publish workflow. Compare your `zks compile` output /
`receipt.image_id` against that record; a custom image verifies with the `vk` emitted
with its own bundle.

### `zks prerun <bundle.zks | script.js> [options]`

Real local execution/trace before proving — the cost-preview path. Accepts exactly one
source (a `.zks` bundle or `.js` script compiled on demand with `--image`, default
`js-v1`) and the same input/seed options as `run`:

| option | meaning |
|---|---|
| `--input <text>` | UTF-8 text bytes for `readInput()` (default: empty) |
| `--input-file <path>` | raw input bytes from a file; any suffix is allowed |
| `--seed-hex <64hex>` | 32-byte seed (64 hex chars; default: 32 zero bytes) |
| `--image <profile\|name@release>` | image profile or installed image used when compiling a script source (default: `[image] default`, else bundled `js-v1`) |
| `--config <path>` | host memory config file (default: nearest project `.zksandbox/config.toml` > `~/.zksandbox/config.toml` > defaults) |
| `--ram <size>` | per-run RAM budget override (e.g. `1g`, `512m`; bytes or `k`/`m`/`g`) |
| `--scratch <size>` | per-run disk scratch budget override (`0` = pure RAM) |
| `--timeout <duration\|0>` | host wall-clock timeout (default `300s` from `[run] timeout`; `0` disables; e.g. `300s`, `5m`, `1h`) |
| `--memory-stats` | print one `[host-memory]` accounting line at exit |
| `--help` | command help |

`prerun` executes and traces the script, then prints source, `image_id`, `status`,
`exit_code`, the exact padded trace length **`T`**, output length and output hex, under the
banner `PRERUN / NO PROOF — executed locally; no proof, seal, or receipt produced`. It is
not an estimate — the script actually runs — and it calls no prover, writes no proof, and
never emits a receipt. `--max-t` and `--out` are rejected (those belong to `run`).
`--config`, `--ram`, `--scratch`, `--timeout`, and `--memory-stats` select the host config. Input `--input` and `--input-file` are mutually exclusive.

### `zks run <bundle.zks | script.js> [options]`

Accepts **exactly one** source: a `.zks` bundle or a `.js` script (compiled on demand with
`--image`, default `js-v1`). Supplying both (two positional paths) is a usage error.
Supplying an `.elf` as a source is rejected with a hint to use raw `zks run --elf` for
local execution or `zks compile` first.

Default flow: load bundle -> execute -> prove -> verify the proof -> derive the canonical
v2 receipt natively -> verify receipt fields/rules -> print summary and receipt (or write it
with `--out <receipt.json>`). No guest claim tuple is trusted; no host cost fields are used.

| option | meaning |
|---|---|
| `--input <text>` | UTF-8 text bytes for `readInput()` (default: empty) |
| `--input-file <path>` | raw input bytes from a file; any suffix is allowed |
| `--seed-hex <64hex>` | 32-byte seed (64 hex chars; default: 32 zero bytes) |
| `--image <profile\|name@release>` | image profile or installed image used when compiling a script source (default: `[image] default`, else bundled `js-v1`; bundles carry their own image) |
| `--config <path>` | host memory config file (default: nearest project `.zksandbox/config.toml` > `~/.zksandbox/config.toml` > defaults) |
| `--ram <size>` | per-run RAM budget override (e.g. `1g`, `512m`; bytes or `k`/`m`/`g`) |
| `--scratch <size>` | per-run disk scratch budget override (`0` = pure RAM) |
| `--timeout <duration\|0>` | host wall-clock timeout (default `300s` from `[run] timeout`; `0` disables; not applied to `zks verify`) |
| `--memory-stats` | print one `[host-memory]` accounting line at exit |
| `--max-t <n>` | maximum allowed padded trace length `T` (positive integer): after tracing, if `T > n`, `run` refuses before proving with a clear error and writes no proof/receipt; omitted means no explicit cap |
| `--out <receipt.json>` | write the canonical receipt JSON (`.json` expected; known mismatched suffix rejected) |
| `--help` | command help |

`--input` and `--input-file` are mutually exclusive. `--out` is rejected with `prerun`;
no file can be mistaken for a receipt. `run --max-t` refusal happens after trace and before
prove, so it leaves no proof or receipt file behind.

Default run summary includes: source kind, `image_id`, `status`, `exit_code`, public padded
`T`, `proof_bytes`, `verify: OK`, output length/hex, `output_hash`, and either
`receipt_out: <path>` (with `--out`) or `receipt: <canonical JSON>` (without `--out`).
The receipt is the exact nine-field canonical v2 format (`v,image_id,artifact_hash,seal,
input_hash,run_memory_limit,output_hash,status,outbound_requests`).

### `zks --version` / `zks -V`

Prints the CLI version (`zks 0.3.1`) and exits 0; bare `zks` and `zks --help`
also print the version line before usage. The version matches the
`@zksandbox/cli` package version.

### `zks prove <bundle.zks | script.js> [public input options] --out <proof> [--instance <inst>]`

Public proof-only path: same source/sniffing, input (`--input`/`--input-file`), `--seed-hex`,
and `--image` rules as `zks run` (script compile uses `--image` or `[image] default`;
bundles carry their own image); the same host config flags (`--config`, `--ram`,
`--scratch`, `--timeout`, `--memory-stats`) apply, and admission uses the configured `[memory]` pool.
Produces the raw `ZKSP` proof and optional `ZKSI` public instance without deriving a receipt. This is useful for inspection or external verification;
`zks run` is the normal user path and verifies the proof for you.

### `zks init [--global]`

Writes an optional commented host config template: `./.zksandbox/config.toml` by
default, or `~/.zksandbox/config.toml` with `--global`. It never overwrites an
existing file and is never required — zero config uses the defaults
(`[memory] ram=1g`, `scratch=2g`, `scratch_dir=~/.zksandbox/tmp`; `[run] timeout=300s`). Use
`--config <path>`, `--ram <size>`, `--scratch <size>`, or `--timeout <duration|0>` to override per run.
The template also shows a commented optional `[image] default = "js-v1@0.1.1"`
selection for an image installed with `zks image add` (`zks image use`).

### `zks image <list|add|info|use|remove> [options]` (0.3, F-47)

npm/rustup-like host image manager over the official image index
`images/official-images.json` (packaged at `assets/images/official-images.json`
in the npm package). It operates on host-level image bundles and never checks or
downloads anything for custom/local builds. The bundled `js-v1` profile stays
the offline default; no other command touches the network.

Installed images live under `~/.zksandbox/images/<image>/<release>/`
(`manifest.json`, `vk.bin`, `runtime.elf`, `artifact.bin`, `image.json`
metadata with recipe hashes, and the profile `recipe/`). `zks image add`
downloads a canonical `ZKSIMG01` bundle, verifies the manifest sha256,
`image_id`, ELF sha256, vk sha256, `artifact_hash`, artifact meta/payload
consistency and optional `bundle_sha256`/`bundle_bytes` against the index
entry, then installs atomically. A corrupt installed cache is rejected on
`info`/`use`/compile; `add` repairs it and `remove` can remove it.

| command | meaning |
|---|---|
| `zks image list [--index <path>] [--offline]` | list official index entries with `image_id`, language, size, installed/default status; shows `default: bundled js-v1` or the selected `name@release`; works offline |
| `zks image info <name[@version]> [--index <path>] [--offline]` | show index fields, hashes, bundle URL and installed path/default/integrity status (works for not-yet-installed entries) |
| `zks image add <name[@version]> [--index <path>] [--offline]` | fetch/verify/install an image bundle from its release asset or local/file URL; bad hash/unknown spec/network/offline/corrupt bundle fail clearly |
| `zks image use <name[@version]>` | require a valid installed image and write `[image] default = "<name>@<release>"` in `~/.zksandbox/config.toml` |
| `zks image remove <name[@version]>` | remove an installed image (also clears `[image] default` in the user config when it matches) |

- **Image lookup:** `zks compile`, `zks run`, `zks prove`, `zks prerun` for a
  `.js` source use `--image <profile|name@release>` first, then
  `[image] default` from config (`--config` > project
  `.zksandbox/config.toml` > `~/.zksandbox/config.toml` > none), then bundled
  `js-v1`. Bundles carry their own manifest/vk/artifact/runtime and are never
  rewritten by image selection. `zks verify --vk ...` uses the supplied key and
  works for proofs from any selected/installed image.
- **Index override/offline:** `--index <path>` or `ZKS_IMAGE_INDEX` points at a
  local index (tests use a local fake index + local bundle; no network). A
  missing `bundle_url` derives the GitHub release asset
  `<tag>/<tag>.zksimg` (override base with `ZKS_IMAGE_BASE_URL`). `--offline`
  or `ZKS_IMAGE_OFFLINE=1` refuses http(s) fetches with a clear error while
  local `file://`/path bundles still work. `image list`/`info`/`use`/`remove`
  never fetch network resources.
- **No protocol change:** installed images only provide runtime image recipes
  and their manifest/vk/artifact reference assets; receipts/proofs still pin
  the produced `image_id`, imports never enter a receipt, and custom/local
  builds are neither checked against nor forced through the official registry.

### `zks doctor [--config <path>] [--ram <size>] [--scratch <size>] [--timeout <duration|0>] [--memory-stats]`

Read-only environment check — runs no proof and writes nothing. Reports:
host memory total/available and cgroup memory headroom if present; the
effective host config (`ram`, `scratch`, `scratch_dir`, `run timeout` and each value's
source: flag, config file or default); scratch free space, effective pool
capacity `ram + min(scratch, scratch_free)` (or `ram` for pure RAM), and
live anonymous-mmap allocator counters (`anon_allocs`, `anon_live_bytes`,
`anon_peak_live_bytes`, `anon_failures`); the `js-v1` image profile; and the
script-compile toolchain (`node`, `clang-20`, `cargo`, `rustc`), with
`PASS`/`WARN`/`FAIL` lines and a nonzero exit if a blocking check fails. A
scratch directory on tmpfs (or an unreadable/uncreatable directory) fails
clearly.

`zks run`/`prove`/`prerun` use the same host memory config and refuse before
work starts if the configured scratch directory is unusable. Admission accepts
runs that fit the configured `ram + scratch` pool; a too-small pool refuses
cleanly as an out-of-model host failure with no proof, instance or receipt.
There is no separate prover memory budget flag; use `--ram`/`--scratch` or a
config file.

**Host memory manager (0.2, F-48 — configured by `[memory]`).** The host memory
manager is always part of the host: `[memory] ram` and `scratch` are host-only
budgets (never part of a receipt) used for pre-proof admission, the
RAM-partition/`cache_bytes` model, and the directory backing explicit paged
tables. Allocations at or above an internal 1 MiB threshold are served by direct
anonymous `MAP_PRIVATE | MAP_ANONYMOUS` mappings with `mremap(MREMAP_MAYMOVE)`
on resize; smaller allocations stay on the system heap. Clients allocate
ordinary memory and never see placement. Earlier phases stay live while later
phases run (trace is retained into proving; peaks stack, no phase reset), and
large working tables live in the proof-owned bounded `zks-paged` store. This
host pool is separate from the guest's attested `run_memory_limit`: host
capacity never raises the guest limit. Configure two host budgets in a
`.zksandbox/config.toml` file (project) or `~/.zksandbox/config.toml` (user), or
with `--config <path>`:

```toml
[memory]
ram = "1g"          # RAM budget (default 1g)
scratch = "2g"      # disk scratch budget (default 2g; 0 = pure RAM)
# scratch_dir = "~/.zksandbox/tmp"   # default; must be on a real disk (not tmpfs)

[run]
# timeout = "300s"  # host wall-clock timeout (default 300s; "0" disables)
```

- **Precedence:** `--config <path>` > nearest project `.zksandbox/config.toml` >
  `~/.zksandbox/config.toml` > defaults. `--ram <size>` and `--scratch <size>`
  override per run (sizes accept `k`/`m`/`g` or bytes). The same config file may
  carry an optional `[image] default = "js-v1@0.1.1"` image selection (F-47);
  `--image` overrides it per command.
- **Run timeout (F-53):** `[run] timeout = "300s"` (default **300s**, `"0"`/`0`
  disables; decimal seconds or an integer with `s`/`m`/`h` suffix) and
  `--timeout <duration|0>` on `run`/`prove`/`prerun` bound wall-clock time for
  in-process host execution + proving. Precedence: `--timeout` > config file >
  default 300s. On expiry the host stops as an **out-of-model host failure**
  (`error: host run timed out after <n>s; no proof and no receipt produced`,
  exit 124); no guest status, no partial proof/instance/receipt, scratch files
  are unlinked at open and left clean. The watchdog is armed only around
  in-process host computation (not during script compilation subprocesses or
  verification). `--max-t` remains the deterministic cost cap; `zks verify`
  has no timeout. Successful proofs/receipts, `T`, placement determinism and
  guest semantics are unchanged.
- **Zero config works:** no init needed; defaults are `ram=1g`, `scratch=2g`,
  `[run] timeout=300s`.
  **Low-memory example:** `ram=512m`, `scratch=2g` (still enough for the current
  examples; documented as a profile, not a fixed mode).
- **`zks init`** (optional) writes a commented `.zksandbox/config.toml`
  template; `zks init --global` writes `~/.zksandbox/config.toml`. It is never
  required and never auto-runs.
- **`zks doctor`** prints the effective `ram`, `scratch`, `scratch_dir`,
  `run timeout`, the source (flag/file/default), scratch free space, pool capacity, the F-48e.4
  `ram` budget partition (`fixed floor 192 MiB + pinned m0_list window 8*2^A
  for A in 21..=28 (128 MiB at A=24; A<=20 folded into the floor; A>28
  refused) + cache/streams >= 64 MiB (32 MiB twist + 32 MiB other)`; the
  twist/m0 split shown is a virtual telemetry partition over one shared
  cache), the effective access mode, `hard resident cap: PASS` (for A=24
  CT/batch, `ram` is the total process resident-memory cap: every tracked
  allocation is reserved against `ram` + the documented 32 MiB fixed allowance
  before allocating and paged cache buffers are charged, actual RSS/VmHWM is
  sampled at phase marks and allocation checkpoints, and an over-budget run
  aborts with an explicit memory-cap error naming `ram` and the budget, exits
  non-zero, and writes no proof/instance/receipt; peak RSS/VmHWM <= `ram` + 32 MiB; OS page cache for
  paged I/O is outside `ram`; no cgroup required). Under F-48e.7 the same hard
  cap covers `zks run`: free allocator arena pages are released after proving,
  then the in-process verifier's resident pages are charged/accounted and
  checked at the `zks run` verify boundary before any receipt is written. So
  `zks run` needs enough `ram` for proving **plus** in-process verification
  (measured A=24 CT verifier alone peaks ~671 MiB RSS; `--ram 1g` succeeds,
  while `--ram 256m`/`512m` cleanly refuse `zks run` with the explicit
  memory-cap error even though `zks prove` succeeds at those budgets and
  standalone `zks verify` has no host cap), a derived
  recommended minimum pool for the active/default image (footprint model at
  the smallest padded `T`), and live anonymous-mmap allocator and
  resident-budget counters (`anon_*`, `budget_bytes`, `accounted_bytes`,
  `peak_accounted_bytes`).
  At A=24 the pinned mode needs
  `ram >= 1 GiB` (pinned window 128 MiB + 192 MiB floor + 64 MiB streams);
  below that (minimum `ram` 256 MiB) F-48e.4 switches `m0_list` to
  address-sorted/chunked paging with no pinned window (16 MiB `m0` streaming
  cache + 48 MiB twist cache at 256 MiB). If `ram + scratch` is below the
  recommended minimum, or `ram` is below the active partition minimum, it
  prints a non-fatal WARN (sizes + hint to increase `[memory] ram` or reduce
  RAM needs); runs may refuse before proving, and that admission refusal
  remains the hard gate (a warning only, since future smaller images may
  legitimately use smaller pools).
- **No manager env flags:** retired legacy environment variables have no
  effect; the manager is always part of the host. `scratch=0` selects pure RAM
  with no explicit paged backing (byte-identical proofs).
- **Admission:** a run is admitted when it fits `ram + scratch` **and** `ram`
  can hold the active partition (fixed floor + pinned random window when it
  fits + minimum streams; otherwise the address-sorted minimum of fixed floor
  + streams, 256 MiB at A=24); disk `scratch` cannot back a resident pinned
  window. A genuinely too-small pool or RAM partition refuses cleanly as an
  out-of-model host failure (no proof, instance or receipt).
- **F-48e bounded paging (A>=24; current production):** the dense A=24 twist
  tables (768 MiB) are paged through `zks-paged` (`PagedTable<K>`, 256 KiB
  blocks, CLOCK, prefetch 2) with `cache_bytes` derived from the `ram`
  partition (`ram - 192 MiB floor - pinned window`), never a fixed 256 MiB
  default. `m0_list` stays resident (128 MiB pinned window) when `ram >= 1
  GiB`; otherwise it is paged and read address-sorted (no 34 GB random-read
  thrash). All paged tables share ONE bounded store/cache across phases,
  including the 31 Shout plan columns (paged instead of a dense 496 MiB
  table); `twist_cache_bytes` / `m0_cache_bytes` are **virtual telemetry
  partitions** of that single shared `cache_streams` cache, not separate
  caches. Table backing files/cache slots are released at phase end (twist,
  sorted `m0_list`, Shout columns) and the store reuses table slots across
  proofs. `ZKS_PAGED_STATS=1` prints the `[zks-paged]` mode/cache/stats lines
  (after the RAM twist and after Shout). Since F-55 the production A>=24 RAM
  Twist uses density-guarded sparse address rounds (seeded from sparse `m0`
  entries), so the 768 MiB `hist`/`vtab` tables are normally not created;
  the bounded paged `hist`/`vtab` path remains as the density-guard fallback
  (high-touch guests / uniform dense `M_0`), and small profiles (register
  Twist a=6) stay dense/in-memory. All paged tables still share the one
  bounded store/cache. A/B comparison of sparse vs forced-dense address
  rounds is available only in `test-policy-switch` builds
  (`ZKS_FORCE_DENSE_ADDRESS_ROUNDS=1`); release builds have no env kill
  switch. `ZKS_TWIST_PROFILE=1` and `ZKS_SPARSE_STATS=1` (`[f55-twist]`)
  print informational setup/address-round/cycle-round timings. At F-48e.5
  close all large
  prover tables for A=24 CT/batch (dense twist `hist`/`vtab`, sorted
  `m0_list`, trace/`w`/`g`, Shout plan columns, PCS and Twist cycle-round
  temporaries) are paged or streamed, and the legacy file-backed allocator
  spill is retired. The T=2^23 default gc script still has dense prover
  temporaries that exceed the cap; under F-48e.6 it is refused cleanly with
  the explicit memory-cap error and no proof. On the
  8 GB box, Option C peak RSS/VmHWM stayed <= `ram` + 32 MiB at
  `ram=256/448/512 MiB` for A=24 credit-transfer and batch (`T=2^20`), with
  byte-identical proofs (`0e70358d…fe9985` / `6dab3860…38ea`) and
  `zks verify OK`.
- **`ram` semantics (F-48e, closed 2026-12-30 with F-48e.6 runtime
  enforcement):** for A=24 CT/batch, `ram` is the total process
  resident-memory budget (bounded paging cache + non-paged live data + fixed
  floor, with a pinned random-access window where required): peak RSS/VmHWM
  <= `ram` + documented fixed allowance (32 MiB in the A/B gate), never
  OOM/exit 137. Every tracked allocation (global allocator, all sizes) is
  reserved against `ram + 32 MiB` before allocating, and every `zks-paged`
  cache buffer is charged; actual process RSS/VmHWM is also sampled at phase
  marks and allocation checkpoints.
  When the budget would be exceeded the process aborts with an explicit
  `[memory] ram memory cap exceeded` error naming `ram` and the budget, exits
  non-zero, and writes no proof/instance/receipt. OS page cache for
  file-backed paging I/O is kernel-managed/reclaimable and outside `ram`;
  `scratch` is disk capacity for paging backing; a host cgroup is optional
  hardening, not required. `zks doctor` prints the effective mode/partition,
  derived admission minimum, live anonymous-mmap/budget counters and
  `hard resident cap: PASS`; it warns when the pool is below the derived
  admission minimum. Honest residuals: OS page cache for `pread`/`pwrite` is
  outside `ram`; wall time and wall ratios are informational only (no
  wall-time bound; optimization deferred to F-56/F-57); the Windows file-ext
  path is left to F-42. The explicit-paging crate uses `cache_bytes` for the
  cache portion so it is never confused with total `ram`. On the 8 GB box the
  default gc script proof (T=2^23) still exceeds the cap at `512m/10g` and
  `1g/10g`; under F-48e.6 it ends in `clean_refusal`, status 1, 195.52 / 189.65 s
  (wall informational), RSS 521.2 / 935.1 MiB, `accounted=572072675` /
  `1107299578` against budgets `570425344` / `1107296256` (`requested=33554432`
  / `262144`), no proof/instance, scratch empty, gate 4/4 at both settings.
  The warning/refusal is the accepted outcome; the default script's RAM
  requirement remains a separate owner decision (script optimization deferred).

### Raw backend escape hatch (kept, not confused with public flow)

These low-level commands remain available for development, fixtures, and raw ELF work:

```text
zks keygen --elf <guest.elf> --out <vk.vk> [keygen options]
zks prove  --vk <vk.vk> --elf <guest.elf> --out <proof.proof> [--input <file.bin>] [--instance <inst.instance>] [--config <path>] [--ram <size>] [--scratch <size>] [--timeout <duration|0>]
zks run    --elf <guest.elf> [--input <file.bin>] [--hash ...] [--ram-log-words ...] [--input-log-words ...] [--output-log-words ...]
```

These verbs take a raw ELF and a separately generated verifying key instead of a
`.zks` bundle or `.js` script, so they bypass the public frontend and bundle format.
`zks verify --vk <vk.vk> --instance <inst.instance> --proof <proof.proof>` (documented
above) is the only verify form: it checks proofs from either flow and is not repeated
in this list.

Raw `--elf` mode executes without proving and prints the legacy `exit_code` / `output_len` /
`output` hex summary. Raw `prove`/`keygen` keep their original output and accept
`--input <file.bin>` as raw bytes (any suffix for raw user input). `--help` is available at
every level.

## File suffixes and magic sniffing

Suffixes are cosmetic and **content magic decides**:

| suffix | kind | magic / rule |
|---|---|---|
| `.elf` | guest ELF | `\x7fELF` |
| `.zks` | compiled bundle | `ZKSBNDL\x01` (see below) |
| `.vk` | verifying key | `ZKSV\x01` |
| `.proof` | proof / seal | `ZKSP\x01` |
| `.instance` | public instance | `ZKSI\x01` |
| `.artifact` | packaged artifact | `ZKSBART\x01` |
| `.region` | bound input region | §3.5 layout whose embedded artifact has `ZKSBART\x01` |
| `.json` | manifest / receipt | JSON object (`{...}`) |
| `.js` | JavaScript script | UTF-8 text (no binary magic) |

- Known suffixes must agree with the sniffed content; a mismatch is rejected with a clear
  `suffix/magic mismatch for <path>: .<ext> names ... but content is ...` error.
- Unknown or absent suffixes are allowed for inputs where the command expects that kind
  (for example raw `--input` and `--input-file` user data may use any suffix), and for
  outputs (e.g. `/tmp/proof.bin`); known mismatched output suffixes are rejected.
- `zks run` decides bundle vs script by magic, then checks the suffix agreement.

## `.zks` bundle format (deterministic)

A `.zks` bundle is a simple big-endian archive with no timestamps or host paths:

```text
magic       = "ZKSBNDL\x01"                         (8 bytes)
entry_count = u16be(4)
entries     = repeated in this exact order:
                u16be(len(name)) || name_utf8 || u64be(len(data)) || data
names       = "runtime.elf", "manifest.json", "vk.bin", "artifact.bin"
```

The entries are deterministic names: `runtime.elf` (ELF guest executable including the
compiled script and runtime ABI), `manifest.json` (canonical image manifest; its
`backend.verifying_key` equals `vk.bin`), `vk.bin` (`ZKSV\x01` verifying key) and
`artifact.bin` (`ZKSBART\x01` packaged §3.2 artifact whose payload is `runtime.elf`).
`zks run`/`prove` validate the strict bundle layout, member magics, manifest image_id,
artifact metadata, vk profile (`ligerito`/`provable-120`/`sha384`), and that `runtime.elf`
matches the artifact payload before execution. Compilation of the same script/profile is
byte-deterministic.

## Full in-proof example: credit-transfer

[`examples/credit-transfer/script.js`](../examples/credit-transfer/script.js) parses a ledger
with an `array-of<record{ id: string, balance: number }>` shape, validates and
applies a transfer in-guest, writes the updated accounts JSON, and emits one
one-way `outbound.request` declaration:

```sh
zks compile examples/credit-transfer/script.js -o /tmp/credit-transfer.zks
zks prerun /tmp/credit-transfer.zks --input-file examples/credit-transfer/input.json
zks run /tmp/credit-transfer.zks --input-file examples/credit-transfer/input.json \
  --out /tmp/credit-transfer-receipt.json
```

With the shipped `examples/credit-transfer/input.json` (alice=100, bob=40,
amount=25), `prerun` prints
`[{"id":"alice","balance":75},{"id":"bob","balance":65},{"id":"carol","balance":7}]`.
The default `run` proves and verifies that execution; the receipt's
`outbound_requests` is the SHA-384 digest of the canonical
`[{"kind":"credit-transfer","from":"alice","to":"bob","amount":25}]`.

## Exit codes and errors

- `0` — command succeeded (for `prerun`, execution completed and the run's runtime
  `exit_code`/`status` and `T` are printed; proof/verify failures return nonzero).
- `1` — operational failure (compile pipeline error, bundle/source content/suffix mismatch,
  prove/verify/receipt failure, I/O error).
- `2` — usage error (missing/duplicate source, conflicting options, unknown profile/option,
  invalid seed/input flag, mismatched output suffix).

Errors go to stderr; successful summaries go to stdout. `prerun` never emits a receipt,
and `run` never prints a receipt unless the proof verified and all receipt rules passed.
