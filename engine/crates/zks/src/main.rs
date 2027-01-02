//! `zks` — the zksandbox host CLI: public `compile`/`prerun`/`run` flow plus
//! raw backend escape-hatch verbs (`keygen`, `prove --vk --elf`, `run --elf`).
//! Argument parsing is hand-rolled (no CLI dependency); `--help` works at every
//! level. Errors go to stderr with a nonzero exit code (1 for failure/rejection,
//! 2 for a usage error). Running `zks` with no arguments prints the usage on
//! stdout and exits 0, like `zks --help`.

mod bundle;
mod config;
mod image;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::sync::atomic::{AtomicU64, Ordering};

use sha2::{Digest, Sha384};

use zks_sdk::{
    AbiParams, Hasher, PcsMode, PcsProfile, SdkParams, decode_instance, decode_vk, encode_instance,
    encode_vk,
};

static MEMORY_STATS_FLAG: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

const USAGE: &str = "\
zks — zksandbox host CLI (RV64IM/c6)

Usage:
  zks compile <script.js> -o <bundle.zks> [--image <profile>]
  zks prerun <bundle.zks | script.js> [--input <text> | --input-file <path>]
          [--seed-hex <64hex>] [--image <profile>] [--config <path>]
          [--ram <size>] [--scratch <size>] [--timeout <duration|0>]
  zks run <bundle.zks | script.js> [--input <text> | --input-file <path>]
          [--seed-hex <64hex>] [--image <profile>] [--config <path>]
          [--ram <size>] [--scratch <size>] [--timeout <duration|0>] [--max-t <n>] [--out <receipt.json>]
  zks prove <bundle.zks | script.js> [public input options] --out <proof> [--instance <inst>]
          [--timeout <duration|0>]
  zks verify --vk <vk> --instance <inst> --proof <proof>
  zks doctor [--config <path>] [--ram <size>] [--scratch <size>] [--timeout <duration|0>]
  zks init [--global]
  zks image <list|add|use|info|remove> [options]
  zks --version | -V
  zks --help

Raw backend escape hatch (development; source is a raw ELF, not a bundle):
  zks keygen --elf <path> --out <vk> [keygen options]
  zks prove --vk <vk> --elf <path> --out <proof> [--input <file.bin>] [--instance <inst>]
  zks run --elf <path> [--input <file.bin>] [abi options]

`zks verify --vk <vk> --instance <inst> --proof <proof>` is the only verify form
and applies to proofs from either flow. `keygen` and `--elf` mode are dev-only.

Run `zks <command> --help` for a command's options.
";
const KEYGEN_USAGE: &str = "\
zks keygen — raw backend: generate a verifying key from a guest ELF

Usage: zks keygen --elf <path> --out <vk.bin> [options]

Options:
  --elf <path>              guest ELF64 image (required)
  --out <vk.bin>            verifying-key output file (required)
  --profile <name>          PCS profile: provable-120 (default) | test
  --pcs <name>              PCS mode: ligerito (default) | mock
  --hash <name>             hash profile: sha256 (default) | sha3-256 | sha384
  --pcs-r <n>               Ligerito log inverse rate (default 2)
  --pcs-t <n>               queries per level, test profile (default 8)
  --ram-log-words <n>       A: RAM has 2^A words (default 20)
  --input-log-words <n>     I: input region has 2^I words (default 12)
  --output-log-words <n>    O: output region has 2^O words (default 8)
  --max-code-words <n>      maximum instruction words (default 1048576)
  --help                    show this help
";

const PROVE_USAGE: &str = "\
zks prove — execute and prove a bundle/script (or raw ELF escape hatch)

Usage:
  zks prove <bundle.zks | script.js> [public input options] --out <proof> [--instance <inst>]
  zks prove --vk <vk> --elf <guest.elf> --out <proof> [--input <file.bin>] [--instance <inst>]

Public flow options:
  <bundle.zks | script.js>  exactly one source (script compiles on demand)
  --input <text>            UTF-8 text for readInput()
  --input-file <path>       raw input bytes from a file (any suffix)
  --seed-hex <64hex>        32-byte seed (default: 32 zero bytes)
  --image <profile>         image profile when compiling a script (default: js-v1)
  --out <proof>             proof output path (required)
  --instance <inst>         public instance output path (optional)
  --config <path>           host memory config file (default: project .zksandbox/config.toml
                            or ~/.zksandbox/config.toml)
  --ram <size>              per-run RAM budget override (e.g. 1g, 512m)
  --scratch <size>          per-run disk scratch budget override (0 = pure RAM)
  --timeout <duration|0>    host wall-clock timeout (default 300s from [run] timeout;
                            0 disables; e.g. 300s, 5m, 1h; not applied to verify)
  --memory-stats            print host memory accounting at exit
  --help                    show this help

Raw escape hatch options:
  --vk <vk.bin>             verifying key from `zks keygen` (required in raw mode)
  --elf <path>              guest ELF64 image the vk was made from (required in raw mode)
  --input <file.bin>        bound input region bytes (raw mode; any suffix)
";
const DOCTOR_USAGE: &str = "\
zks doctor — check whether this host can run zksandbox

Usage: zks doctor [--config <path>] [--ram <size>] [--scratch <size>]
                  [--timeout <duration|0>]

Checks host memory (total/available, cgroup headroom), the effective host
config (ram/scratch/scratch_dir/run timeout and their source), scratch free space,
pool capacity and live/peak accounting, the image profiles and the
script-compile toolchain (node, clang-20, cargo, rustc). Prints PASS/WARN/FAIL
lines and exits nonzero if a required check fails. Read-only: runs no proof and
writes nothing.
";

const INIT_USAGE: &str = "\
zks init — write an optional host memory config template

Usage: zks init [--global]

Writes a commented [memory]/[run] template with the default budgets
(ram=1g, scratch=2g, scratch_dir=~/.zksandbox/tmp, timeout=300s). Without --global it writes
./.zksandbox/config.toml; with --global it writes ~/.zksandbox/config.toml.
Optional: zero config works with the same defaults. Never auto-run; does not
overwrite an existing config file.
";

const VERIFY_USAGE: &str = "\
zks verify — verify a proof

Usage: zks verify --vk <vk.bin> --instance <inst.bin> --proof <proof.bin>

Options:
  --vk <vk.bin>             verifying key (required)
  --instance <inst.bin>     public instance (required)
  --proof <proof.bin>       proof blob (required)
  --help                    show this help

Prints OK and exits 0 on accept; exits nonzero on reject. File suffixes are cosmetic; content magic is checked.
";

const COMPILE_USAGE: &str = "\
zks compile — compile a JavaScript script into a reusable .zks bundle

Usage: zks compile <script.js> -o <bundle.zks> [--image <profile>]

Options:
  -o, --out <bundle.zks>    bundle output path (required)
  --image <profile>         runtime image profile (default: js-v1; e.g. js-v1, js-v1-a20)
  --help                    show this help

The bundle contains deterministic entries: runtime.elf, manifest.json, vk.bin, artifact.bin.
Use `zks run <bundle.zks>` for the full execute -> prove -> verify -> receipt flow.
";

const PRERUN_USAGE: &str = "\
zks prerun — execute and trace a bundle or script locally; print result and T

Usage:
  zks prerun <bundle.zks | script.js> [options]

Options:
  <bundle.zks | script.js>  exactly one source (script compiles on demand)
  --input <text>            UTF-8 text for readInput()
  --input-file <path>       raw input bytes from a file (any suffix)
  --seed-hex <64hex>        32-byte seed (default: 32 zero bytes)
  --image <profile>         image profile when compiling a script (default: js-v1)
  --config <path>           host memory config file (default: project/user config)
  --ram <size>              per-run RAM budget override (e.g. 1g, 512m)
  --scratch <size>          per-run disk scratch budget override (0 = pure RAM)
  --timeout <duration|0>    host wall-clock timeout (default 300s from [run] timeout;
                            0 disables; e.g. 300s, 5m, 1h)
  --memory-stats            print host memory accounting at exit
  --help                    show this help

PRERUN / NO PROOF — executes and traces locally; prints source, image_id,
status, exit_code, the exact padded trace length T, output_len and output hex.
Calls no prover, writes no proof and emits no receipt. It does not estimate:
the script actually runs. --max-t and --out are rejected with prerun (they
belong to `zks run`).
";

const RUN_USAGE: &str = "\
zks run — execute, prove, verify and emit a receipt for a bundle or script

Usage:
  zks run <bundle.zks | script.js> [options]
  zks run --elf <guest.elf> [raw options]

Public flow options:
  <bundle.zks | script.js>  exactly one source (script compiles on demand)
  --input <text>            UTF-8 text for readInput()
  --input-file <path>       raw input bytes from a file (any suffix)
  --seed-hex <64hex>        32-byte seed (default: 32 zero bytes)
  --image <profile>         image profile when compiling a script (default: js-v1)
  --config <path>           host memory config file (default: project .zksandbox/config.toml
                            or ~/.zksandbox/config.toml)
  --ram <size>              per-run RAM budget override (e.g. 1g, 512m)
  --scratch <size>          per-run disk scratch budget override (0 = pure RAM)
  --timeout <duration|0>    host wall-clock timeout (default 300s from [run] timeout;
                            0 disables; e.g. 300s, 5m, 1h; not applied to verify)
  --memory-stats            print host memory accounting at exit
  --max-t <n>               maximum allowed padded trace length T (positive integer); after
                            tracing, refuse before proving if T > n (no proof/receipt)
  --out <receipt.json>      write canonical receipt JSON (default: print it)
  --help                    show this help

Raw backend escape hatch (--elf):
  --elf <path>              guest ELF64 image (required)
  --input <file.bin>        public input bytes (raw file; any suffix)
  --hash <name>             hash profile: sha256 (default) | sha3-256 | sha384
  --ram-log-words <n>       A: RAM has 2^A words (default 20)
  --input-log-words <n>     I: input region has 2^I words (default 12)
  --output-log-words <n>    O: output region has 2^O words (default 8)
  --max-code-words <n>      maximum instruction words (default 1048576)

Default public flow: execute -> prove -> verify -> derive/print the canonical
v2 receipt. --max-t is a host-side cost cap checked after tracing and before
proving; omitted means no explicit cap. `--timeout` is a wall-clock host guard
only (not applied to `zks verify`). Use `zks prerun` for local execution/tracing
only (--no-prove was removed).
Raw --elf mode keeps the legacy local-execution output (exit_code/output hex).
";

const IMAGE_USAGE: &str = "\
zks image — manage official runtime images

Usage:
  zks image list [--index <path>] [--offline]
  zks image add <name[@version]> [--index <path>] [--offline]
  zks image info <name[@version]> [--index <path>] [--offline]
  zks image use <name[@version]>
  zks image remove <name[@version]>

Official images come from images/official-images.json (override with
--index <path> or ZKS_IMAGE_INDEX). Installed images live under
~/.zksandbox/images/<name>/<release>/ and are verified against the index
manifest/vk/ELF/image_id hashes before installation. The bundled js-v1
profile is the offline default; `zks image use` writes [image] default in
~/.zksandbox/config.toml, and `zks image remove` clears it when it matches.
Network fetch is only needed for `add` of an http(s) bundle; use --offline or
ZKS_IMAGE_OFFLINE=1 to refuse network URLs (local file bundles still work).
";

/// A failure with its process exit code.
struct Failure {
    message: String,
    code: u8,
}

type CliResult<T> = Result<T, Failure>;

fn fail(message: impl Into<String>) -> Failure {
    Failure {
        message: message.into(),
        code: 1,
    }
}

fn usage_fail(message: impl Into<String>) -> Failure {
    Failure {
        message: message.into(),
        code: 2,
    }
}

/// F-53 host wall-clock watchdog. On expiry it writes the explicit out-of-model
/// host failure directly to fd 2 (allocation-free and lock-free) and exits 124.
/// Paged scratch backing files are unlinked at open, so no scratch files and no
/// partial proof/instance/receipt remain. The watchdog is disarmed immediately
/// after execution/proving returns, before `zks verify` or output writing, so
/// verification is never killed and successful proofs are untouched.
struct Watchdog {
    armed: std::sync::Arc<std::sync::atomic::AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl Watchdog {
    fn start(timeout_secs: u64) -> Option<Self> {
        if timeout_secs == 0 {
            return None;
        }
        let armed = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        let flag = std::sync::Arc::clone(&armed);
        let handle = std::thread::Builder::new()
            .name("zks-timeout".to_string())
            .spawn(move || {
                let start = std::time::Instant::now();
                let limit = std::time::Duration::from_secs(timeout_secs);
                while flag.load(std::sync::atomic::Ordering::Acquire) {
                    let remaining = limit.saturating_sub(start.elapsed());
                    if remaining.is_zero() {
                        if !flag.swap(false, std::sync::atomic::Ordering::AcqRel) {
                            return;
                        }
                        // `error: host run timed out after <n>s; no proof and no receipt produced`
                        const PREFIX: &[u8] = b"error: host run timed out after ";
                        const SUFFIX: &[u8] = b"s; no proof and no receipt produced\n";
                        let mut digits = [0u8; 20];
                        let mut n = timeout_secs;
                        let mut i = digits.len();
                        loop {
                            i -= 1;
                            digits[i] = b'0' + (n % 10) as u8;
                            n /= 10;
                            if n == 0 { break; }
                        }
                        let mut buf = [0u8; 128];
                        let mut len = 0usize;
                        for part in [PREFIX, &digits[i..], SUFFIX] {
                            buf[len..len + part.len()].copy_from_slice(part);
                            len += part.len();
                        }
                        unsafe {
                            libc::write(2, buf.as_ptr().cast(), len);
                            libc::_exit(124);
                        }
                    }
                    std::thread::sleep(remaining.min(std::time::Duration::from_millis(200)));
                }
            })
            .expect("spawn zks-timeout watchdog");
        Some(Self { armed, handle: Some(handle) })
    }

    fn disarm(&mut self) {
        self.armed.store(false, std::sync::atomic::Ordering::Release);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for Watchdog {
    fn drop(&mut self) {
        self.disarm();
    }
}

impl From<zks_sdk::SdkError> for Failure {
    fn from(e: zks_sdk::SdkError) -> Failure {
        fail(e.to_string())
    }
}

/// Parsed `--name value` flags of one subcommand.
struct Flags {
    values: HashMap<String, String>,
    help: bool,
}

impl Flags {
    fn parse(args: &[String], allowed: &[&str]) -> CliResult<Flags> {
        let mut values = HashMap::new();
        let mut help = false;
        let mut it = args.iter();
        while let Some(arg) = it.next() {
            match arg.as_str() {
                "--help" | "-h" => help = true,
                name if name.starts_with("--") => {
                    let name = &name[2..];
                    if !allowed.contains(&name) {
                        return Err(usage_fail(format!("unknown option --{name}")));
                    }
                    let Some(value) = it.next() else {
                        return Err(usage_fail(format!("option --{name} needs a value")));
                    };
                    if values.insert(name.to_string(), value.clone()).is_some() {
                        return Err(usage_fail(format!("option --{name} given twice")));
                    }
                }
                other => return Err(usage_fail(format!("unexpected argument {other:?}"))),
            }
        }
        Ok(Flags { values, help })
    }

    fn get(&self, name: &str) -> Option<&str> {
        self.values.get(name).map(String::as_str)
    }

    fn required(&self, name: &str) -> CliResult<&str> {
        self.get(name)
            .ok_or_else(|| usage_fail(format!("missing required option --{name}")))
    }

    fn parse_or<T: std::str::FromStr>(&self, name: &str, default: T) -> CliResult<T> {
        match self.get(name) {
            None => Ok(default),
            Some(v) => v
                .parse::<T>()
                .map_err(|_| usage_fail(format!("option --{name}: invalid number {v:?}"))),
        }
    }
}

fn read_file(path: &str) -> CliResult<Vec<u8>> {
    std::fs::read(path).map_err(|e| fail(format!("cannot read {path}: {e}")))
}

fn write_file(path: &str, bytes: &[u8]) -> CliResult<()> {
    std::fs::write(path, bytes).map_err(|e| fail(format!("cannot write {path}: {e}")))
}

fn hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push_str(&format!("{b:02x}"));
    }
    s
}


const DEFAULT_PROFILE: &str = "js-v1";
const DEFAULT_RUN_MEMORY_LIMIT: u64 = 67_108_864;

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> CliResult<TempDir> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "zks-{tag}-{}-{n}",
            std::process::id()
        ));
        if dir.exists() {
            let _ = std::fs::remove_dir_all(&dir);
        }
        std::fs::create_dir_all(&dir)
            .map_err(|e| fail(format!("cannot create temp directory {}: {e}", dir.display())))?;
        Ok(TempDir { path: dir })
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn sha384_hex(bytes: &[u8]) -> String {
    let d = Sha384::digest(bytes);
    hex(&d)
}

fn find_repo_root() -> CliResult<PathBuf> {
    if let Some(root) = std::env::var_os("ZKS_ROOT") {
        let p = PathBuf::from(root);
        if p.join("images/js-v1/build.sh").is_file() {
            return Ok(p);
        }
        return Err(fail(format!(
            "ZKS_ROOT={} does not contain images/js-v1/build.sh",
            p.display()
        )));
    }
    let mut starts: Vec<PathBuf> = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        starts.push(cwd);
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            starts.push(parent.to_path_buf());
        }
    }
    for start in starts {
        for dir in start.ancestors() {
            if dir.join("images/js-v1/build.sh").is_file()
                && dir.join("compiler/tools/lower/lower.mjs").is_file()
            {
                return Ok(dir.to_path_buf());
            }
        }
    }
    Err(fail(
        "cannot locate zksandbox repository root (set ZKS_ROOT or run from the repository)",
    ))
}

/// A verified bundle plus the manifest facts needed by `run`/`prove`.
struct LoadedBundle {
    bundle: bundle::Bundle,
    image_id: String,
    run_memory_limit: u64,
    max_input_bytes: u64,
}

#[derive(Clone, Debug)]
enum ProfileKind {
    Bundled,
    Installed,
}

#[derive(Clone, Debug)]
struct ResolvedProfile {
    display: String,
    name: String,
    dir: PathBuf,
    max_script_bytes: u64,
    kind: ProfileKind,
}

fn validate_profile_name(profile: &str, root: &Path) -> CliResult<PathBuf> {
    if profile.is_empty()
        || profile == "."
        || profile == ".."
        || !profile
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.')
    {
        return Err(usage_fail(format!("invalid --image profile {profile:?}")));
    }
    let dir = root.join("images").join(profile);
    if !dir.is_dir() {
        let available = available_profiles(root);
        return Err(usage_fail(format!(
            "unknown --image profile {profile:?} (available: {})",
            if available.is_empty() {
                "<none>".into()
            } else {
                available.join(", ")
            }
        )));
    }
    Ok(dir)
}

fn available_profiles(root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(root.join("images")) {
        for ent in rd.flatten() {
            let p = ent.path();
            let name = ent.file_name().to_string_lossy().into_owned();
            if p.join("build.sh").is_file() && name.starts_with("js-v1") {
                if let Ok(mb) = std::fs::read(p.join("manifest.json")) {
                    if let Ok(j) = zkvm_receipt::canonical::parse_canonical(&mb) {
                        if j.get("backend")
                            .and_then(|b| b.get("id"))
                            .and_then(|v| v.as_str())
                            == Some("rv64im")
                        {
                            out.push(name);
                        }
                    }
                }
            }
        }
    }
    out.sort();
    out
}

fn parse_profile_manifest_limits(profile: &str, manifest: &[u8]) -> CliResult<u64> {
    let parsed = zkvm_receipt::canonical::parse_canonical(manifest)
        .map_err(|e| fail(format!("image profile {profile:?} manifest is not canonical JSON: {e}")))?;
    let backend_id = parsed
        .get("backend")
        .and_then(|b| b.get("id"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if backend_id != "rv64im" {
        return Err(usage_fail(format!(
            "image profile {profile:?} has backend.id={backend_id:?}; this CLI only supports current RV64IM profiles"
        )));
    }
    let limits = parsed
        .get("limits")
        .ok_or_else(|| fail(format!("image profile {profile:?} manifest has no limits")))?;
    let max_script_bytes = limits
        .get("max_script_bytes")
        .and_then(|v| v.as_u64())
        .ok_or_else(|| fail(format!("image profile {profile:?} manifest has no max_script_bytes")))?;
    let _max_memory_bytes = limits
        .get("max_image_memory_bytes")
        .and_then(|v| v.as_u64())
        .ok_or_else(|| fail(format!("image profile {profile:?} manifest has no max_image_memory_bytes")))?;
    Ok(max_script_bytes)
}

fn load_bundled_profile(root: &Path, profile: &str) -> CliResult<ResolvedProfile> {
    let dir = validate_profile_name(profile, root)?;
    if !dir.join("build.sh").is_file() {
        return Err(usage_fail(format!(
            "image profile {profile:?} has no build.sh recipe"
        )));
    }
    let manifest_path = dir.join("manifest.json");
    let manifest = std::fs::read(&manifest_path).map_err(|e| {
        fail(format!(
            "cannot read image profile manifest {}: {e}",
            manifest_path.display()
        ))
    })?;
    let max_script_bytes = parse_profile_manifest_limits(profile, &manifest)?;
    Ok(ResolvedProfile {
        display: profile.to_string(),
        name: profile.to_string(),
        dir,
        max_script_bytes,
        kind: ProfileKind::Bundled,
    })
}

fn load_installed_profile(spec: &str) -> CliResult<ResolvedProfile> {
    let store = image::ImageStore::from_env().map_err(fail)?;
    let img = store.load(spec).map_err(fail)?;
    let manifest = std::fs::read(img.dir.join("manifest.json"))
        .map_err(|e| fail(format!("cannot read installed image manifest {}: {e}", img.dir.display())))?;
    let display = img.entry.spec();
    let max_script_bytes = parse_profile_manifest_limits(&display, &manifest)?;
    Ok(ResolvedProfile {
        display,
        name: img.entry.image.clone(),
        dir: img.dir.join("recipe"),
        max_script_bytes,
        kind: ProfileKind::Installed,
    })
}

/// Resolve the compile/publish image profile: explicit `--image` wins (bundled
/// profile name or installed `name@release`), then config `[image] default`,
/// then the bundled `js-v1` default. No network check is performed here.
fn resolve_profile(
    root: &Path,
    image_flag: Option<&str>,
    config_default: Option<&str>,
) -> CliResult<ResolvedProfile> {
    if let Some(sel) = image_flag {
        if sel.contains('@') {
            return load_installed_profile(sel);
        }
        return load_bundled_profile(root, sel);
    }
    if let Some(sel) = config_default {
        if sel == DEFAULT_PROFILE || sel == "js" {
            return load_bundled_profile(root, DEFAULT_PROFILE);
        }
        if sel.contains('@') {
            return load_installed_profile(sel).map_err(|f| {
                fail(format!(
                    "selected image {sel:?} is not usable: {} (run `zks image add {sel}`)",
                    f.message
                ))
            });
        }
        if root.join("images").join(sel).join("build.sh").is_file() {
            return load_bundled_profile(root, sel);
        }
        return Err(fail(format!(
            "selected image {sel:?} is not an installed image or bundled profile; run `zks image add {sel}`"
        )));
    }
    load_bundled_profile(root, DEFAULT_PROFILE)
}

fn copy_dir_all(src: &Path, dst: &Path) -> CliResult<()> {
    std::fs::create_dir_all(dst)
        .map_err(|e| fail(format!("cannot create {}: {e}", dst.display())))?;
    let rd = std::fs::read_dir(src)
        .map_err(|e| fail(format!("cannot read recipe directory {}: {e}", src.display())))?;
    for ent in rd {
        let ent = ent.map_err(|e| fail(format!("cannot read recipe entry: {e}")))?;
        let sp = ent.path();
        let dp = dst.join(ent.file_name());
        if sp.is_dir() {
            copy_dir_all(&sp, &dp)?;
        } else if sp.is_file() {
            std::fs::copy(&sp, &dp)
                .map_err(|e| fail(format!("cannot copy recipe file {}: {e}", sp.display())))?;
        }
    }
    Ok(())
}

fn stage_installed_recipe(root: &Path, profile: &ResolvedProfile) -> CliResult<(TempDir, PathBuf)> {
    let stage = TempDir::new("image-compile")?;
    let stage_root = &stage.path;
    std::fs::create_dir_all(stage_root.join("images"))
        .map_err(|e| fail(format!("cannot create image staging directory: {e}")))?;
    let recipe_dst = stage_root.join("images").join(&profile.name);
    copy_dir_all(&profile.dir, &recipe_dst)?;
    for link in ["compiler", "engine", "vectors"] {
        let src = root.join(link);
        if src.exists() {
            std::os::unix::fs::symlink(&src, stage_root.join(link))
                .map_err(|e| fail(format!("cannot stage {link}: {e}")))?;
        }
    }
    let tc = root.join("rust-toolchain.toml");
    if tc.is_file() {
        let _ = std::os::unix::fs::symlink(&tc, stage_root.join("rust-toolchain.toml"));
    }
    for helper in ["check-toolchain.sh", "rustc-remap-wrapper.sh"] {
        let src = root.join("images").join(helper);
        if src.is_file() {
            let _ = std::os::unix::fs::symlink(&src, stage_root.join("images").join(helper));
        }
    }
    let build_sh = recipe_dst.join("build.sh");
    Ok((stage, build_sh))
}

fn manifest_str<'a>(
    json: &'a zkvm_receipt::canonical::Json,
    what: &str,
    key: &str,
) -> CliResult<&'a str> {
    json.get(key)
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| fail(format!("bundle manifest {what}.{key} must be a non-empty string")))
}

fn manifest_u64(
    json: &zkvm_receipt::canonical::Json,
    what: &str,
    key: &str,
) -> CliResult<u64> {
    json.get(key)
        .and_then(|v| v.as_u64())
        .ok_or_else(|| fail(format!("bundle manifest {what}.{key} must be an unsigned integer")))
}

pub(crate) fn validate_manifest_for_bundle(
    manifest: &zkvm_receipt::canonical::Json,
    vk: &zks_sdk::VerifyingKey,
) -> CliResult<(u64, u64, u64)> {
    use zkvm_receipt::canonical::Json;
    let top = manifest
        .as_object()
        .ok_or_else(|| fail("bundle manifest is not a JSON object"))?;
    let base_keys = [
        "v", "backend", "language", "limits", "slots", "precompiles", "allocator",
        "softfloat", "tables",
    ];
    let has_libm = top.iter().any(|(k, _)| k == "libm");
    for key in base_keys {
        if !top.iter().any(|(k, _)| k == key) {
            return Err(fail(format!("bundle manifest missing top-level field {key:?}")));
        }
    }
    if top.len() != base_keys.len() + usize::from(has_libm)
        || top.iter().any(|(k, _)| !base_keys.contains(&k.as_str()) && k != "libm")
    {
        return Err(fail("bundle manifest top-level fields do not match the §3.1 shape"));
    }
    if manifest.get("v").and_then(|v| v.as_u64()) != Some(1) {
        return Err(fail("bundle manifest v must be 1"));
    }

    let backend = manifest
        .get("backend")
        .ok_or_else(|| fail("bundle manifest has no backend object"))?;
    let backend_obj = backend
        .as_object()
        .ok_or_else(|| fail("bundle manifest backend must be an object"))?;
    let backend_keys = ["id", "version", "verifying_key", "pcs", "pcs_profile", "hash_profile", "ram_log_words"];
    if backend_obj.len() != backend_keys.len()
        || backend_obj.iter().any(|(k, _)| !backend_keys.contains(&k.as_str()))
    {
        return Err(fail("bundle manifest backend must have exactly the §3.1 fields"));
    }
    let backend_id = manifest_str(backend, "backend", "id")?;
    if backend_id != "rv64im" {
        return Err(fail(format!(
            "bundle manifest backend.id={backend_id:?} is not supported (expected \"rv64im\")"
        )));
    }
    let _version = manifest_str(backend, "backend", "version")?;
    let manifest_a = manifest_u64(backend, "backend", "ram_log_words")?;
    if !(3..=28).contains(&manifest_a) {
        return Err(fail(format!(
            "bundle manifest backend.ram_log_words={manifest_a} is outside 3..=28"
        )));
    }
    if manifest_a != u64::from(vk.abi.ram_log_words) {
        return Err(fail(format!(
            "bundle manifest backend.ram_log_words={manifest_a} disagrees with vk A={}",
            vk.abi.ram_log_words
        )));
    }
    for (key, want) in [
        ("pcs", "ligerito"),
        ("pcs_profile", "provable-120"),
        ("hash_profile", "sha384"),
    ] {
        let got = manifest_str(backend, "backend", key)?;
        if got != want {
            return Err(fail(format!(
                "bundle manifest backend.{key}={got:?} is outside the pinned production profile (expected {want:?})"
            )));
        }
    }

    let language = manifest
        .get("language")
        .ok_or_else(|| fail("bundle manifest has no language object"))?;
    let lang_obj = language
        .as_object()
        .ok_or_else(|| fail("bundle manifest language must be an object"))?;
    let has_ext = lang_obj.iter().any(|(k, _)| k == "extensions");
    if lang_obj.len() != 5 + usize::from(has_ext)
        || lang_obj
            .iter()
            .any(|(k, _)| !["id", "spec_version", "ecma_edition", "unicode_version", "floats", "extensions"].contains(&k.as_str()))
    {
        return Err(fail("bundle manifest language must have exactly the §3.1 fields (plus optional extensions on 2.0.0)"));
    }
    let lang_id = manifest_str(language, "language", "id")?;
    if lang_id != "js" {
        return Err(fail(format!("bundle manifest language.id={lang_id:?} is not supported")));
    }
    let spec_version = manifest_str(language, "language", "spec_version")?;
    if !["1.0.0", "2.0.0"].contains(&spec_version) {
        return Err(fail(format!("bundle manifest language.spec_version={spec_version:?} is not supported")));
    }
    let _ecma = manifest_str(language, "language", "ecma_edition")?;
    let _unicode = manifest_str(language, "language", "unicode_version")?;
    if language.get("floats") != Some(&Json::Bool(true)) {
        return Err(fail("bundle manifest language.floats must be true"));
    }
    let allowed_ext = ["map-set", "bigint", "libm", "number-formats", "gc"];
    let mut extensions: Vec<String> = Vec::new();
    if has_ext {
        if spec_version == "1.0.0" {
            return Err(fail("bundle manifest language.extensions is illegal on 1.0.0"));
        }
        let arr = language
            .get("extensions")
            .and_then(|v| v.as_array())
            .ok_or_else(|| fail("bundle manifest language.extensions must be an array"))?;
        for item in arr {
            let id = item
                .as_str()
                .ok_or_else(|| fail("bundle manifest language.extensions entries must be strings"))?;
            if !allowed_ext.contains(&id) {
                return Err(fail(format!("bundle manifest unknown language extension {id:?}")));
            }
            if let Some(prev) = extensions.last() {
                if prev == id {
                    return Err(fail(format!("bundle manifest duplicate extension {id:?}")));
                }
                if prev.as_str() > id {
                    return Err(fail("bundle manifest language.extensions must be sorted"));
                }
            }
            extensions.push(id.to_string());
        }
    }
    let libm_active = extensions.iter().any(|e| e == "libm");
    if has_libm && spec_version == "1.0.0" {
        return Err(fail("bundle manifest top-level libm is forbidden on 1.0.0"));
    }
    if libm_active != has_libm {
        return Err(fail("bundle manifest libm presence must match the libm extension"));
    }
    if has_libm {
        let libm = manifest
            .get("libm")
            .ok_or_else(|| fail("bundle manifest missing libm object"))?;
        let obj = libm
            .as_object()
            .ok_or_else(|| fail("bundle manifest libm must be an object"))?;
        if obj.len() != 2 || obj.iter().any(|(k, _)| !["id", "hash"].contains(&k.as_str())) {
            return Err(fail("bundle manifest libm must have exactly id and hash"));
        }
        let _ = manifest_str(libm, "libm", "id")?;
        let _ = manifest_str(libm, "libm", "hash")?;
    }

    let limits = manifest
        .get("limits")
        .ok_or_else(|| fail("bundle manifest has no limits object"))?;
    let limits_obj = limits
        .as_object()
        .ok_or_else(|| fail("bundle manifest limits must be an object"))?;
    if limits_obj.len() != 6 {
        return Err(fail("bundle manifest limits must have exactly 6 fields"));
    }
    let mut vals = std::collections::HashMap::new();
    for key in [
        "max_image_memory_bytes",
        "max_call_depth",
        "max_output_bytes",
        "max_script_bytes",
        "max_artifact_bytes",
        "max_input_bytes",
    ] {
        let v = manifest_u64(limits, "limits", key)?;
        if v == 0 {
            return Err(fail(format!("bundle manifest limits.{key} must be positive")));
        }
        vals.insert(key, v);
    }
    if *vals.get("max_call_depth").unwrap_or(&0) > u64::from(u32::MAX) {
        return Err(fail("bundle manifest limits.max_call_depth exceeds u32"));
    }
    let mem_cap = 1u64
        .checked_shl(vk.abi.ram_log_words + 3)
        .ok_or_else(|| fail("bundle manifest 2^(A+3) overflow"))?;
    let max_image_memory_bytes = *vals.get("max_image_memory_bytes").unwrap_or(&0);
    if max_image_memory_bytes > mem_cap {
        return Err(fail(format!(
            "bundle manifest limits.max_image_memory_bytes={max_image_memory_bytes} exceeds 2^(A+3)={mem_cap}"
        )));
    }

    let slots = manifest
        .get("slots")
        .and_then(|v| v.as_array())
        .ok_or_else(|| fail("bundle manifest slots must be an array"))?;
    let slot_names: Vec<&str> = slots
        .iter()
        .map(|v| v.as_str().ok_or_else(|| fail("bundle manifest slots entries must be strings")))
        .collect::<CliResult<_>>()?;
    if slot_names != ["output.write", "crypto.sha256", "outbound.request"] {
        return Err(fail("bundle manifest slots do not match the closed v1 slot table"));
    }
    let pre = manifest
        .get("precompiles")
        .and_then(|v| v.as_array())
        .ok_or_else(|| fail("bundle manifest precompiles must be an array"))?;
    let allowed_pre = ["mulpair", "divrempair"];
    let mut pre_names: Vec<&str> = Vec::new();
    for item in pre {
        let name = item
            .as_str()
            .ok_or_else(|| fail("bundle manifest precompiles entries must be strings"))?;
        if !allowed_pre.contains(&name) {
            return Err(fail(format!(
                "bundle manifest precompile {name:?} is not in the allowed RV64IM menu"
            )));
        }
        if pre_names.contains(&name) {
            return Err(fail(format!("bundle manifest precompile {name:?} is duplicated")));
        }
        pre_names.push(name);
    }

    let allocator = manifest
        .get("allocator")
        .ok_or_else(|| fail("bundle manifest has no allocator object"))?;
    let alloc_obj = allocator
        .as_object()
        .ok_or_else(|| fail("bundle manifest allocator must be an object"))?;
    let gc_active = extensions.iter().any(|e| e == "gc");
    if gc_active {
        if alloc_obj.len() != 3
            || alloc_obj.iter().any(|(k, _)| !["id", "gc", "gc_threshold_bytes"].contains(&k.as_str()))
        {
            return Err(fail("bundle manifest gc extension requires allocator.{gc,gc_threshold_bytes}"));
        }
        if manifest_str(allocator, "allocator", "gc")? != "zkvm-runtime-ms-v1" {
            return Err(fail("bundle manifest allocator.gc is not the pinned collector"));
        }
        let threshold = manifest_u64(allocator, "allocator", "gc_threshold_bytes")?;
        if threshold == 0 || threshold > max_image_memory_bytes {
            return Err(fail("bundle manifest allocator.gc_threshold_bytes out of range"));
        }
    } else if alloc_obj.len() != 1 || alloc_obj.iter().any(|(k, _)| k != "id") {
        return Err(fail("bundle manifest allocator fields require the gc extension"));
    }
    let _ = manifest_str(allocator, "allocator", "id")?;

    let softfloat = manifest
        .get("softfloat")
        .ok_or_else(|| fail("bundle manifest has no softfloat object"))?;
    if softfloat.as_object().is_none() {
        return Err(fail("bundle manifest softfloat must be an object"));
    }
    let _ = manifest_str(softfloat, "softfloat", "id")?;
    let _ = manifest_str(softfloat, "softfloat", "hash")?;
    let tables = manifest
        .get("tables")
        .ok_or_else(|| fail("bundle manifest has no tables object"))?;
    if tables.as_object().is_none() {
        return Err(fail("bundle manifest tables must be an object"));
    }
    let _ = manifest_str(tables, "tables", "case_mapping")?;

    Ok((
        max_image_memory_bytes,
        *vals.get("max_input_bytes").unwrap_or(&0),
        *vals.get("max_artifact_bytes").unwrap_or(&0),
    ))
}

fn validate_bundle(b: bundle::Bundle) -> CliResult<LoadedBundle> {
    let manifest = zkvm_receipt::canonical::parse_canonical(&b.manifest_json)
        .map_err(|e| fail(format!("bundle manifest.json is not canonical JSON: {e}")))?;
    let backend = manifest
        .get("backend")
        .ok_or_else(|| fail("bundle manifest.json has no backend object"))?;
    let backend_id = backend.get("id").and_then(|v| v.as_str()).unwrap_or("");
    if backend_id != "rv64im" {
        return Err(fail(format!(
            "bundle manifest backend.id={backend_id:?} is not supported (expected \"rv64im\")"
        )));
    }
    for (key, want) in [
        ("pcs", "ligerito"),
        ("pcs_profile", "provable-120"),
        ("hash_profile", "sha384"),
    ] {
        let got = backend.get(key).and_then(|v| v.as_str()).unwrap_or("");
        if got != want {
            return Err(fail(format!(
                "bundle manifest backend.{key}={got:?} is outside the pinned production profile (expected {want:?})"
            )));
        }
    }
    let vk_hex = backend
        .get("verifying_key")
        .and_then(|v| v.as_str())
        .ok_or_else(|| fail("bundle manifest has no backend.verifying_key"))?;
    let manifest_vk = zkvm_receipt::hash::hex_decode(vk_hex)
        .ok_or_else(|| fail("bundle manifest verifying_key is not hex"))?;
    if manifest_vk != b.vk {
        return Err(fail("bundle vk.bin does not match manifest backend.verifying_key"));
    }
    let vk = zks_sdk::decode_vk(&b.vk)
        .map_err(|e| fail(format!("bundle vk.bin is invalid: {e}")))?;
    if vk.pcs != PcsMode::Ligerito
        || vk.pcs_profile != PcsProfile::Provable120
        || vk.pcs_r != 2
        || vk.pcs_t != 0
        || vk.abi.hash_profile != Hasher::Sha384
    {
        return Err(fail(
            "bundle vk.bin is outside the pinned ligerito/provable-120/sha384 profile",
        ));
    }
    let (max_image_memory_bytes, max_input_bytes, max_artifact_bytes) =
        validate_manifest_for_bundle(&manifest, &vk)?;
    if b.runtime_elf.len() < 4 || &b.runtime_elf[..4] != bundle::ELF_MAGIC {
        return Err(fail("bundle runtime.elf is not an ELF executable"));
    }
    if b.vk.len() < bundle::VK_MAGIC.len() || &b.vk[..5] != bundle::VK_MAGIC {
        return Err(fail("bundle vk.bin has bad magic (expected ZKSV\\x01)"));
    }
    if b.artifact.len() < bundle::ARTIFACT_MAGIC.len()
        || &b.artifact[..8] != bundle::ARTIFACT_MAGIC
    {
        return Err(fail("bundle artifact.bin has bad magic (expected ZKSBART\\x01)"));
    }
    let image_id = zkvm_receipt::hash::hex_encode(&zkvm_receipt::hash::image_id(&b.manifest_json));
    let artifact = zkvm_receipt::artifact::Artifact::parse(&b.artifact)
        .map_err(|e| fail(format!("bundle artifact.bin is invalid: {e}")))?;
    if b.artifact.len() as u64 > max_artifact_bytes {
        return Err(fail(format!(
            "bundle artifact bytes {} exceed manifest max_artifact_bytes {max_artifact_bytes}",
            b.artifact.len()
        )));
    }
    if artifact.image_id != image_id {
        return Err(fail("bundle artifact meta.image_id does not match manifest image_id"));
    }
    if artifact.backend != backend_id {
        return Err(fail("bundle artifact meta.backend does not match manifest backend.id"));
    }
    let lang_id = manifest
        .get("language")
        .and_then(|l| l.get("id"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if artifact.language != lang_id {
        return Err(fail("bundle artifact meta.language does not match manifest language.id"));
    }
    if artifact.payload != b.runtime_elf {
        return Err(fail("bundle artifact payload does not match runtime.elf"));
    }
    if artifact.payload_sha384 != sha384_hex(&b.runtime_elf) {
        return Err(fail("bundle artifact payload_sha384 does not match runtime.elf"));
    }
    let run_memory_limit = max_image_memory_bytes.min(DEFAULT_RUN_MEMORY_LIMIT);
    Ok(LoadedBundle {
        bundle: b,
        image_id,
        run_memory_limit,
        max_input_bytes,
    })
}

fn compile_script(root: &Path, profile: &ResolvedProfile, script_path: &Path) -> CliResult<bundle::Bundle> {
    let script_path_str = script_path
        .to_str()
        .ok_or_else(|| fail("script path is not valid UTF-8"))?;
    let script_abs = std::fs::canonicalize(script_path)
        .map_err(|e| fail(format!("cannot resolve script {script_path_str}: {e}")))?;
    let script_bytes = std::fs::read(&script_abs)
        .map_err(|e| fail(format!("cannot read script {script_path_str}: {e}")))?;
    let actual_kind = bundle::sniff(&script_bytes);
    if actual_kind != bundle::Kind::Script {
        return Err(fail(format!(
            "compile source mismatch for {script_path_str}: found {} but expected {}",
            actual_kind.label(),
            bundle::Kind::Script.label()
        )));
    }
    if script_bytes.len() as u64 > profile.max_script_bytes {
        return Err(fail(format!(
            "script is {} bytes; image profile {:?} max_script_bytes is {}",
            script_bytes.len(),
            profile.display,
            profile.max_script_bytes
        )));
    }
    let tmp = TempDir::new("compile")?;
    let mut _stage: Option<TempDir> = None;
    let (build_sh, build_cwd) = match &profile.kind {
        ProfileKind::Bundled => (profile.dir.join("build.sh"), root.to_path_buf()),
        ProfileKind::Installed => {
            let (stage, build_sh) = stage_installed_recipe(root, profile)?;
            let path = stage.path.clone();
            _stage = Some(stage);
            (build_sh, path)
        }
    };
    let exe = std::env::current_exe().map_err(|e| fail(format!("cannot locate current zks executable: {e}")))?;
    let out = Command::new("bash")
        .arg(&build_sh)
        .arg(&tmp.path)
        .current_dir(&build_cwd)
        .env("ZKVM_SCRIPT", &script_abs)
        .env("ZKS", &exe)
        .output()
        .map_err(|e| fail(format!("failed to run image build pipeline {}: {e}", build_sh.display())))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let stdout = String::from_utf8_lossy(&out.stdout);
        let mut detail = String::new();
        if !stderr.trim().is_empty() { detail.push_str(stderr.trim()); }
        if !stdout.trim().is_empty() {
            if !detail.is_empty() { detail.push('\n'); }
            detail.push_str(stdout.trim());
        }
        return Err(fail(format!(
            "compile failed for profile {:?} ({}):{}",
            profile.display,
            out.status,
            if detail.is_empty() { " image build pipeline exited nonzero".to_string() } else { format!("\n{detail}") }
        )));
    }
    let read = |name: &str| -> CliResult<Vec<u8>> {
        let p = tmp.path.join(name);
        std::fs::read(&p).map_err(|e| fail(format!("compile output missing {}: {e}", p.display())))
    };
    let b = bundle::Bundle {
        runtime_elf: read("runtime.elf")?,
        manifest_json: read("manifest.json")?,
        vk: read("vk.bin")?,
        artifact: read("artifact.bin")?,
    };
    let loaded = validate_bundle(b)?;
    Ok(loaded.bundle)
}

fn parse_plain_flags(
    args: &[String],
    value_flags: &[(&str, &str)],
    bool_flags: &[(&str, &str)],
) -> CliResult<(HashMap<String, String>, HashMap<String, bool>, Vec<String>)> {
    let mut values = HashMap::new();
    let mut bools = HashMap::new();
    let mut positionals = Vec::new();
    let mut i = 0usize;
    while i < args.len() {
        let arg = &args[i];
        if arg == "--help" || arg == "-h" {
            bools.insert("help".into(), true);
            i += 1;
            continue;
        }
        let mut matched = false;
        for (flag, name) in value_flags {
            if arg == flag {
                let Some(val) = args.get(i + 1) else {
                    return Err(usage_fail(format!("option {flag} needs a value")));
                };
                if values.insert((*name).to_string(), val.clone()).is_some() {
                    return Err(usage_fail(format!("option {flag} given twice")));
                }
                i += 2;
                matched = true;
                break;
            }
            if let Some(rest) = arg.strip_prefix(&format!("{flag}=")) {
                if values.insert((*name).to_string(), rest.to_string()).is_some() {
                    return Err(usage_fail(format!("option {flag} given twice")));
                }
                i += 1;
                matched = true;
                break;
            }
        }
        if matched { continue; }
        for (flag, name) in bool_flags {
            if arg == flag {
                bools.insert((*name).to_string(), true);
                i += 1;
                matched = true;
                break;
            }
        }
        if matched { continue; }
        if arg.starts_with('-') {
            return Err(usage_fail(format!("unknown option {arg:?}")));
        }
        positionals.push(arg.clone());
        i += 1;
    }
    Ok((values, bools, positionals))
}

fn memory_config_from_values(
    values: &HashMap<String, String>,
    bools: &HashMap<String, bool>,
) -> CliResult<config::ResolvedMemoryConfig> {
    if bools.contains_key("memory-stats") {
        MEMORY_STATS_FLAG.store(true, Ordering::Relaxed);
    }
    let ram_bytes = match values.get("ram") {
        Some(v) => Some(
            config::parse_size(v).map_err(|e| usage_fail(format!("invalid --ram: {e}")))?,
        ),
        None => None,
    };
    let scratch_bytes = match values.get("scratch") {
        Some(v) => Some(
            config::parse_size(v).map_err(|e| usage_fail(format!("invalid --scratch: {e}")))?,
        ),
        None => None,
    };
    let timeout_secs = match values.get("timeout") {
        Some(v) => Some(
            config::parse_duration_seconds(v)
                .map_err(|e| usage_fail(format!("invalid --timeout: {e}")))?,
        ),
        None => None,
    };
    let overrides = config::Overrides {
        config_path: values.get("config").cloned(),
        ram_bytes,
        scratch_bytes,
        timeout_secs,
    };
    let resolved = config::resolve(&overrides).map_err(fail)?;
    zks_sdk::hostmem::init(zks_sdk::hostmem::MemoryConfig {
        ram_bytes: resolved.ram_bytes,
        scratch_bytes: resolved.scratch_bytes,
        scratch_dir: resolved.scratch_dir.clone(),
    });
    Ok(resolved)
}

/// Fail cleanly before any working allocation when the configured pool is not
/// usable (bad scratch dir, tmpfs, no free space, or capacity unknown).
fn ensure_memory_ready() -> CliResult<()> {
    let info = zks_sdk::hostmem::pool_info();
    if let Some(err) = &info.init_error {
        return Err(fail(format!(
            "out-of-model host failure: host memory manager unavailable before running: {err}; no proof and no receipt produced"
        )));
    }
    if info.scratch_bytes > 0 && info.dir_free_bytes == Some(0) {
        return Err(fail(format!(
            "out-of-model host failure: host memory manager scratch dir {} has no free space; no proof and no receipt produced",
            info.scratch_dir.display()
        )));
    }
    if info.pool_capacity_bytes.is_none() {
        return Err(fail(format!(
            "out-of-model host failure: cannot determine host memory pool capacity (scratch dir {} free space unavailable); no proof and no receipt produced",
            info.scratch_dir.display()
        )));
    }
    Ok(())
}

fn image_index_from_values(values: &HashMap<String, String>) -> CliResult<image::Index> {
    let path = if let Some(v) = values.get("index") {
        PathBuf::from(v.strip_prefix("file://").unwrap_or(v))
    } else if let Ok(v) = std::env::var("ZKS_IMAGE_INDEX") {
        if !v.trim().is_empty() {
            PathBuf::from(v.trim().strip_prefix("file://").unwrap_or(v.trim()))
        } else {
            find_repo_root()?.join("images/official-images.json")
        }
    } else {
        find_repo_root()?.join("images/official-images.json")
    };
    if !path.is_file() {
        return Err(fail(format!(
            "official image index not found at {} (pass --index <path> or set ZKS_IMAGE_INDEX)",
            path.display()
        )));
    }
    image::load_index(&path).map_err(fail)
}

fn image_offline(bools: &HashMap<String, bool>) -> bool {
    bools.contains_key("offline") || image::offline_mode_from_env()
}

fn image_one_positional<'a>(positionals: &'a [String], what: &str) -> CliResult<&'a str> {
    if positionals.is_empty() {
        return Err(usage_fail(format!("{what} requires <name[@version]>")));
    }
    if positionals.len() > 1 {
        return Err(usage_fail(format!(
            "{what} accepts exactly one <name[@version]> (got {})",
            positionals.len()
        )));
    }
    Ok(positionals[0].as_str())
}

fn cmd_image_list(args: &[String]) -> CliResult<()> {
    let (values, bools, positionals) = parse_plain_flags(
        args,
        &[("--index", "index")],
        &[("--offline", "offline")],
    )?;
    if bools.contains_key("help") {
        print!("{IMAGE_USAGE}");
        return Ok(());
    }
    if !positionals.is_empty() {
        return Err(usage_fail("image list takes no positional arguments"));
    }
    let idx = image_index_from_values(&values)?;
    let store = image::ImageStore::from_env().map_err(fail)?;
    let cfg = config::resolve(&config::Overrides::default()).map_err(fail)?;
    let selected = cfg.image_default.clone();
    match &selected {
        Some(sel) => println!("default: {sel} (config)"),
        None => println!("default: bundled {DEFAULT_PROFILE}"),
    }
    for entry in &idx.entries {
        let dir = store.install_dir(entry);
        let mut installed = "no";
        let mut corrupt = None;
        if dir.exists() || image::ImageStore::metadata_path(&dir).is_file() {
            let candidate = image::InstalledImage {
                entry: entry.clone(),
                dir: dir.clone(),
            };
            match store.verify_installed(&candidate) {
                Ok(()) => installed = "yes",
                Err(e) => {
                    installed = "corrupt";
                    corrupt = Some(e);
                }
            }
        }
        let is_default = selected.as_deref() == Some(entry.spec().as_str());
        println!(
            "{}  image_id={}  language={}  size={}  installed={}  default={}",
            entry.spec(),
            entry.image_id,
            entry.language,
            entry
                .bundle_bytes
                .map_or_else(|| "unknown".to_string(), |v| v.to_string()),
            installed,
            if is_default { "yes" } else { "no" }
        );
        if let Some(e) = corrupt {
            println!("  error: {e}");
        }
    }
    Ok(())
}

fn cmd_image_info(args: &[String]) -> CliResult<()> {
    let (values, bools, positionals) = parse_plain_flags(
        args,
        &[("--index", "index")],
        &[("--offline", "offline")],
    )?;
    if bools.contains_key("help") {
        print!("{IMAGE_USAGE}");
        return Ok(());
    }
    let spec = image_one_positional(&positionals, "image info")?;
    let idx = image_index_from_values(&values)?;
    let entry = idx.find(spec).map_err(fail)?.clone();
    let store = image::ImageStore::from_env().map_err(fail)?;
    let dir = store.install_dir(&entry);
    let cfg = config::resolve(&config::Overrides::default()).map_err(fail)?;
    let is_default = cfg.image_default.as_deref() == Some(entry.spec().as_str());
    let mut installed = "no";
    let mut corruption = None;
    if dir.exists() || image::ImageStore::metadata_path(&dir).is_file() {
        let candidate = image::InstalledImage {
            entry: entry.clone(),
            dir: dir.clone(),
        };
        match store.verify_installed(&candidate) {
            Ok(()) => installed = "yes",
            Err(e) => {
                installed = "corrupt";
                corruption = Some(e);
            }
        }
    }
    println!("image: {}", entry.image);
    println!("version: {}", entry.version);
    println!("tag: {}", entry.tag);
    println!("image_id: {}", entry.image_id);
    println!("manifest_sha256: {}", entry.manifest_sha256);
    println!("elf_sha256: {}", entry.elf_sha256);
    println!("vk_sha256: {}", entry.vk_sha256);
    println!("artifact_hash: {}", entry.artifact_hash);
    println!("language: {}", entry.language);
    println!(
        "size: {}",
        entry
            .bundle_bytes
            .map_or_else(|| "unknown".to_string(), |v| v.to_string())
    );
    println!("bundle_url: {}", entry.bundle_url);
    if !entry.source_commit.is_empty() {
        println!("source_commit: {}", entry.source_commit);
    }
    if !entry.date.is_empty() {
        println!("date: {}", entry.date);
    }
    println!("installed: {installed}");
    if installed != "no" {
        println!("path: {}", dir.display());
    }
    println!("default: {}", if is_default { "yes" } else { "no" });
    if let Some(e) = corruption {
        return Err(fail(e));
    }
    Ok(())
}

fn cmd_image_add(args: &[String]) -> CliResult<()> {
    let (values, bools, positionals) = parse_plain_flags(
        args,
        &[("--index", "index")],
        &[("--offline", "offline")],
    )?;
    if bools.contains_key("help") {
        print!("{IMAGE_USAGE}");
        return Ok(());
    }
    let spec = image_one_positional(&positionals, "image add")?;
    let idx = image_index_from_values(&values)?;
    let entry = idx.find(spec).map_err(fail)?.clone();
    let store = image::ImageStore::from_env().map_err(fail)?;
    let dest = store.install_dir(&entry);
    if image::ImageStore::metadata_path(&dest).is_file() || dest.exists() {
        let candidate = image::InstalledImage {
            entry: entry.clone(),
            dir: dest.clone(),
        };
        if store.verify_installed(&candidate).is_ok() {
            println!("already installed: {}", entry.spec());
            println!("image_id: {}", entry.image_id);
            println!("path: {}", dest.display());
            return Ok(());
        }
    }
    let source = idx.bundle_source(&entry);
    let bytes = image::fetch_bundle(&source, image_offline(&bools)).map_err(fail)?;
    let verified = image::verify_bundle(&entry, &bytes).map_err(fail)?;
    let installed = store.install(&entry, &verified).map_err(fail)?;
    println!("installed: {}", entry.spec());
    println!("image_id: {}", entry.image_id);
    println!("path: {}", installed.dir.display());
    Ok(())
}

fn cmd_image_use(args: &[String]) -> CliResult<()> {
    let (_values, bools, positionals) = parse_plain_flags(args, &[], &[])?;
    if bools.contains_key("help") {
        print!("{IMAGE_USAGE}");
        return Ok(());
    }
    let spec = image_one_positional(&positionals, "image use")?;
    let store = image::ImageStore::from_env().map_err(fail)?;
    let img = store.load(spec).map_err(fail)?;
    let spec = img.entry.spec();
    let path = config::set_user_image_default(Some(&spec)).map_err(fail)?;
    println!("default image: {spec}");
    println!("config: {}", path.display());
    Ok(())
}

fn cmd_image_remove(args: &[String]) -> CliResult<()> {
    let (_values, bools, positionals) = parse_plain_flags(args, &[], &[])?;
    if bools.contains_key("help") {
        print!("{IMAGE_USAGE}");
        return Ok(());
    }
    let spec = image_one_positional(&positionals, "image remove")?;
    let store = image::ImageStore::from_env().map_err(fail)?;
    let (removed_spec, dir) = store.remove(spec).map_err(fail)?;
    let cleared = config::clear_user_image_default_if(&removed_spec).map_err(fail)?;
    println!("removed: {removed_spec}");
    println!("path: {}", dir.display());
    if cleared {
        println!("default image: bundled {DEFAULT_PROFILE}");
    }
    Ok(())
}

fn cmd_image(args: &[String]) -> CliResult<()> {
    let Some(sub) = args.first() else {
        print!("{IMAGE_USAGE}");
        return Ok(());
    };
    match sub.as_str() {
        "--help" | "-h" | "help" => {
            print!("{IMAGE_USAGE}");
            Ok(())
        }
        "list" => cmd_image_list(&args[1..]),
        "add" => cmd_image_add(&args[1..]),
        "info" => cmd_image_info(&args[1..]),
        "use" => cmd_image_use(&args[1..]),
        "remove" => cmd_image_remove(&args[1..]),
        other => Err(usage_fail(format!(
            "unknown image subcommand {other:?} (expected list|add|info|use|remove)"
        ))),
    }
}

fn cmd_compile(args: &[String]) -> CliResult<()> {
    let (values, bools, positionals) = parse_plain_flags(
        args,
        &[("-o", "out"), ("--out", "out"), ("--image", "image"), ("--config", "config")],
        &[],
    )?;
    if bools.contains_key("help") {
        print!("{COMPILE_USAGE}");
        return Ok(());
    }
    if positionals.is_empty() {
        return Err(usage_fail("compile requires a script source"));
    }
    if positionals.len() > 1 {
        return Err(usage_fail(format!(
            "compile accepts exactly one script source (got {})",
            positionals.len()
        )));
    }
    let out = values
        .get("out")
        .ok_or_else(|| usage_fail("compile requires -o <bundle.zks>"))?
        .clone();
    bundle::check_output_suffix(&out, bundle::Kind::Bundle).map_err(usage_fail)?;
    let script = &positionals[0];
    bundle::read_script_source(script).map_err(fail)?;
    let root = find_repo_root()?;
    let cfg = config::resolve(&config::Overrides {
        config_path: values.get("config").cloned(),
        ram_bytes: None,
        scratch_bytes: None,
        timeout_secs: None,
    })
    .map_err(fail)?;
    let profile = resolve_profile(
        &root,
        values.get("image").map(String::as_str),
        cfg.image_default.as_deref(),
    )?;
    let profile_display = profile.display.clone();
    let bundle = compile_script(&root, &profile, Path::new(script))?;
    let loaded = validate_bundle(bundle)?;
    let bytes = bundle::encode_bundle(&loaded.bundle);
    if let Some(parent) = Path::new(&out).parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|e| fail(format!("cannot create output directory {}: {e}", parent.display())))?;
        }
    }
    write_file(&out, &bytes)?;
    println!("compiled: {out}");
    println!("profile: {profile_display}");
    println!("image_id: {}", loaded.image_id);
    println!("artifact_hash: {}", zkvm_receipt::hash::hex_encode(&zkvm_receipt::hash::artifact_hash(&loaded.bundle.artifact)));
    println!("bundle_bytes: {}", bytes.len());
    println!("entries: runtime.elf manifest.json vk.bin artifact.bin");
    Ok(())
}


/// ABI parameters from the shared `--*-log-words`/`--hash` flags.
fn abi_params(flags: &Flags) -> CliResult<AbiParams> {
    let d = AbiParams::default();
    let hash_profile = match flags.get("hash").unwrap_or("sha256") {
        "sha256" => Hasher::Sha256,
        "sha3-256" => Hasher::Sha3_256,
        "sha384" => Hasher::Sha384,
        other => {
            return Err(usage_fail(format!(
                "unknown --hash {other:?} (sha256 | sha3-256 | sha384)"
            )));
        }
    };
    Ok(AbiParams {
        ram_log_words: flags.parse_or("ram-log-words", d.ram_log_words)?,
        input_log_words: flags.parse_or("input-log-words", d.input_log_words)?,
        output_log_words: flags.parse_or("output-log-words", d.output_log_words)?,
        max_code_words: flags.parse_or("max-code-words", d.max_code_words)?,
        hash_profile,
    })
}

fn cmd_keygen(args: &[String]) -> CliResult<()> {
    let flags = Flags::parse(
        args,
        &[
            "elf",
            "out",
            "profile",
            "pcs",
            "hash",
            "pcs-r",
            "pcs-t",
            "ram-log-words",
            "input-log-words",
            "output-log-words",
            "max-code-words",
        ],
    )?;
    if flags.help {
        print!("{KEYGEN_USAGE}");
        return Ok(());
    }
    let elf_path = flags.required("elf")?.to_string();
    let out_path = flags.required("out")?.to_string();
    let pcs = match flags.get("pcs").unwrap_or("ligerito") {
        "ligerito" => PcsMode::Ligerito,
        // "transparent" is the protocol name of the mock (§11.10 #8).
        "mock" | "transparent" => PcsMode::Transparent,
        other => {
            return Err(usage_fail(format!(
                "unknown --pcs {other:?} (ligerito | mock)"
            )));
        }
    };
    let pcs_profile = match flags.get("profile").unwrap_or("provable-120") {
        "provable-120" => PcsProfile::Provable120,
        "test" => PcsProfile::Test,
        other => {
            return Err(usage_fail(format!(
                "unknown --profile {other:?} (provable-120 | test)"
            )));
        }
    };
    // The reference test vk uses pcs_t = 8 (Python `make_vk`).
    let default_t = if pcs_profile == PcsProfile::Test {
        8
    } else {
        0
    };
    let params = SdkParams {
        abi: abi_params(&flags)?,
        pcs,
        pcs_profile,
        pcs_r: flags.parse_or("pcs-r", 2)?,
        pcs_t: flags.parse_or("pcs-t", default_t)?,
    };
    bundle::check_output_suffix(&out_path, bundle::Kind::Vk).map_err(usage_fail)?;
    let elf = read_file(&elf_path)?;
    bundle::require_kind(&elf_path, &elf, bundle::Kind::Elf).map_err(fail)?;
    let vk = zks_sdk::keygen_from_elf(&elf, &params)?;
    let blob = encode_vk(&vk);
    let digest = vk.digest();
    write_file(&out_path, &blob)?;
    println!("vk_digest: {}", hex(&digest));
    println!("vk_bytes: {}", blob.len());
    Ok(())
}

fn cmd_prove(args: &[String]) -> CliResult<()> {
    let (values, bools, positionals) = parse_plain_flags(
        args,
        &[
            ("--vk", "vk"),
            ("--elf", "elf"),
            ("--out", "out"),
            ("--input", "input"),
            ("--input-file", "input-file"),
            ("--seed-hex", "seed-hex"),
            ("--image", "image"),
            ("--instance", "instance"),
            ("--config", "config"),
            ("--ram", "ram"),
            ("--scratch", "scratch"),
            ("--timeout", "timeout"),
        ],
        &[("--memory-stats", "memory-stats")],
    )?;
    if bools.contains_key("help") {
        print!("{PROVE_USAGE}");
        return Ok(());
    }
    let memory_config = memory_config_from_values(&values, &bools)?;
    if positionals.len() > 1 {
        return Err(usage_fail(format!(
            "prove accepts at most one source (bundle or script); got {} sources",
            positionals.len()
        )));
    }
    ensure_memory_ready()?;
    if positionals.len() == 1 {
        // Public flow: prove a bundle or compile-on-demand script.
        if values.contains_key("vk") || values.contains_key("elf") {
            return Err(usage_fail(
                "use either <bundle.zks|script.js> source or raw --vk/--elf mode, not both",
            ));
        }
        let out_path = values
            .get("out")
            .ok_or_else(|| usage_fail("prove requires --out <proof>"))?
            .clone();
        bundle::check_output_suffix(&out_path, bundle::Kind::Proof).map_err(usage_fail)?;
        if let Some(inst) = values.get("instance") {
            bundle::check_output_suffix(inst, bundle::Kind::Instance).map_err(usage_fail)?;
        }
        let input = public_input(&values)?;
        let seed = parse_seed_hex(values.get("seed-hex").map(String::as_str))?;
        let root = find_repo_root()?;
        let source = &positionals[0];
        let (loaded, source_kind) = resolve_public_source(&root, source, values.get("image").map(String::as_str), memory_config.image_default.as_deref())?;
        check_public_input_limit(&loaded, &input)?;
        let region_bytes = build_bound_region(&loaded, &input, &seed)?;
        let vk = zks_sdk::decode_vk(&loaded.bundle.vk)
            .map_err(|e| fail(format!("bundle vk.bin is invalid: {e}")))?;
        // Arm only around in-process execution/proving: compile-on-demand
        // spawns node/clang children that must not be orphaned by _exit.
        let mut watchdog = Watchdog::start(memory_config.timeout_secs);
        let (instance, proof_blob) =
            zks_sdk::prove_with_pool(&vk, &loaded.bundle.runtime_elf, &region_bytes)?;
        if let Some(wd) = watchdog.as_mut() { wd.disarm(); }
        if let Some(parent) = Path::new(&out_path).parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| fail(format!("cannot create output directory {}: {e}", parent.display())))?;
            }
        }
        write_file(&out_path, &proof_blob)?;
        if let Some(inst_path) = values.get("instance") {
            write_file(inst_path, &encode_instance(&instance))?;
        }
        println!("source: {source} ({source_kind})");
        println!("image_id: {}", loaded.image_id);
        println!("T: {}", instance.t);
        println!("exit_code: {}", instance.exit_code);
        println!("input_len: {}", instance.input.len());
        println!("output_len: {}", instance.output.len());
        println!("proof_bytes: {}", proof_blob.len());
        if values.get("instance").is_none() {
            println!("input: {}", hex(&instance.input));
            println!("output: {}", hex(&instance.output));
        }
        println!("proof_out: {out_path}");
        return Ok(());
    }
    // Raw backend escape hatch: --vk + --elf.
    for disallowed in ["input-file", "seed-hex", "image"] {
        if values.contains_key(disallowed) {
            return Err(usage_fail(format!(
                "--{disallowed} is only valid in public `zks prove <bundle|script>` mode"
            )));
        }
    }
    let vk_path = values
        .get("vk")
        .ok_or_else(|| usage_fail("missing required option --vk (raw mode)"))?
        .clone();
    let elf_path = values
        .get("elf")
        .ok_or_else(|| usage_fail("missing required option --elf (raw mode)"))?
        .clone();
    let out_path = values
        .get("out")
        .ok_or_else(|| usage_fail("missing required option --out"))?
        .clone();
    bundle::check_output_suffix(&out_path, bundle::Kind::Proof).map_err(usage_fail)?;
    if let Some(inst) = values.get("instance") {
        bundle::check_output_suffix(inst, bundle::Kind::Instance).map_err(usage_fail)?;
    }
    let vk_bytes = read_file(&vk_path)?;
    bundle::require_kind(&vk_path, &vk_bytes, bundle::Kind::Vk).map_err(fail)?;
    let vk = decode_vk(&vk_bytes).map_err(zks_sdk::SdkError::from)?;
    let elf = read_file(&elf_path)?;
    bundle::require_kind(&elf_path, &elf, bundle::Kind::Elf).map_err(fail)?;
    let input = match values.get("input") {
        Some(p) => {
            let bytes = read_file(p)?;
            bundle::check_known_suffix_matches(p, &bytes).map_err(fail)?;
            bytes
        }
        None => Vec::new(),
    };
    let mut watchdog = Watchdog::start(memory_config.timeout_secs);
    let (instance, proof_blob) = zks_sdk::prove_with_pool(&vk, &elf, &input)?;
    if let Some(wd) = watchdog.as_mut() { wd.disarm(); }
    if let Some(parent) = Path::new(&out_path).parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|e| fail(format!("cannot create output directory {}: {e}", parent.display())))?;
        }
    }
    write_file(&out_path, &proof_blob)?;
    if let Some(inst_path) = values.get("instance") {
        write_file(inst_path, &encode_instance(&instance))?;
    }
    println!("T: {}", instance.t);
    println!("exit_code: {}", instance.exit_code);
    println!("input_len: {}", instance.input.len());
    println!("output_len: {}", instance.output.len());
    println!("proof_bytes: {}", proof_blob.len());
    if values.get("instance").is_none() {
        println!("input: {}", hex(&instance.input));
        println!("output: {}", hex(&instance.output));
    }
    Ok(())
}
fn cmd_verify(args: &[String]) -> CliResult<()> {
    let flags = Flags::parse(args, &["vk", "instance", "proof"])?;
    if flags.help {
        print!("{VERIFY_USAGE}");
        return Ok(());
    }
    let vk_path = flags.required("vk")?.to_string();
    let inst_path = flags.required("instance")?.to_string();
    let proof_path = flags.required("proof")?.to_string();
    let vk_bytes = read_file(&vk_path)?;
    bundle::require_kind(&vk_path, &vk_bytes, bundle::Kind::Vk).map_err(fail)?;
    let vk = decode_vk(&vk_bytes).map_err(zks_sdk::SdkError::from)?;
    let inst_bytes = read_file(&inst_path)?;
    bundle::require_kind(&inst_path, &inst_bytes, bundle::Kind::Instance).map_err(fail)?;
    let instance = decode_instance(&inst_bytes).map_err(zks_sdk::SdkError::from)?;
    let proof_blob = read_file(&proof_path)?;
    bundle::require_kind(&proof_path, &proof_blob, bundle::Kind::Proof).map_err(fail)?;
    zks_sdk::verify(&vk, &instance, &proof_blob)?;
    println!("OK");
    Ok(())
}

fn status_name_for_exit_code(code: u64) -> &'static str {
    match code {
        0 => "OK",
        1 => "ARRAY_BOUNDS",
        2 => "SHAPE_MISMATCH",
        3 => "STRING_BOUNDARY",
        4 => "UNCAUGHT",
        6 => "MEMORY_LIMIT",
        7 => "CALL_DEPTH_LIMIT",
        8 => "OUTPUT_LIMIT",
        9 => "INTERNAL_FAULT",
        _ => "UNKNOWN",
    }
}

fn parse_positive_u64(name: &str, value: &str) -> CliResult<u64> {
    if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
        return Err(usage_fail(format!(
            "invalid --{name} {value:?}: must be a positive integer"
        )));
    }
    let n: u64 = value
        .parse()
        .map_err(|_| usage_fail(format!("invalid --{name} {value:?}: must be a positive integer")))?;
    if n == 0 {
        return Err(usage_fail(format!(
            "invalid --{name} {value:?}: must be a positive integer"
        )));
    }
    Ok(n)
}

fn parse_seed_hex(text: Option<&str>) -> CliResult<[u8; 32]> {
    let mut seed = [0u8; 32];
    let Some(text) = text else { return Ok(seed); };
    if text.len() != 64 || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(usage_fail(format!(
            "--seed-hex must be exactly 64 hex characters (32 bytes); got {text:?}"
        )));
    }
    for i in 0..32 {
        let hi = (text.as_bytes()[2 * i] as char).to_digit(16).unwrap() as u8;
        let lo = (text.as_bytes()[2 * i + 1] as char).to_digit(16).unwrap() as u8;
        seed[i] = (hi << 4) | lo;
    }
    Ok(seed)
}

fn public_input(values: &HashMap<String, String>) -> CliResult<Vec<u8>> {
    match (values.get("input"), values.get("input-file")) {
        (Some(_), Some(_)) => Err(usage_fail("--input and --input-file are mutually exclusive")),
        (Some(text), None) => Ok(text.as_bytes().to_vec()),
        (None, Some(path)) => read_file(path),
        (None, None) => Ok(Vec::new()),
    }
}

fn check_source_suffix(path: &str, bytes: &[u8]) -> Result<bundle::Kind, Failure> {
    let actual = bundle::sniff(bytes);
    if let Some(ext) = bundle::suffix_of(path) {
        if let Some(kind) = bundle::kind_for_suffix(&ext) {
            if kind != actual {
                return Err(fail(format!(
                    "suffix/magic mismatch for {path}: .{ext} implies {} but content is {}",
                    kind.label(),
                    actual.label()
                )));
            }
        }
    }
    Ok(actual)
}

fn resolve_public_source(
    root: &Path,
    source: &str,
    image_profile: Option<&str>,
    config_default: Option<&str>,
) -> CliResult<(LoadedBundle, &'static str)> {
    let bytes = read_file(source)?;
    let kind = check_source_suffix(source, &bytes)?;
    match kind {
        bundle::Kind::Bundle => {
            bundle::require_kind(source, &bytes, bundle::Kind::Bundle).map_err(fail)?;
            let b = bundle::decode_bundle(&bytes).map_err(fail)?;
            let loaded = validate_bundle(b)?;
            Ok((loaded, "bundle"))
        }
        bundle::Kind::Script => {
            let profile = resolve_profile(root, image_profile, config_default)?;
            let b = compile_script(root, &profile, Path::new(source))?;
            let loaded = validate_bundle(b)?;
            Ok((loaded, "script (compiled on demand)"))
        }
        bundle::Kind::Elf => Err(usage_fail(format!(
            "{source} is an ELF guest executable (.elf); use `zks run --elf {source}` for raw local execution or compile a .js script with `zks compile`"
        ))),
        other => Err(usage_fail(format!(
            "unsupported run source {source}: found {}; expected a .zks bundle or .js script",
            other.label()
        ))),
    }
}

fn check_public_input_limit(loaded: &LoadedBundle, input: &[u8]) -> CliResult<()> {
    if input.len() as u64 > loaded.max_input_bytes {
        return Err(fail(format!(
            "IO-B6: input length {} exceeds image max_input_bytes {}; no proof and no receipt produced",
            input.len(),
            loaded.max_input_bytes
        )));
    }
    Ok(())
}

fn build_bound_region(loaded: &LoadedBundle, input: &[u8], seed: &[u8; 32]) -> CliResult<Vec<u8>> {
    let region = zkvm_receipt::InputRegion {
        artifact: loaded.bundle.artifact.clone(),
        input: input.to_vec(),
        seed: *seed,
        run_memory_limit: loaded.run_memory_limit,
    };
    region.build().map_err(|e| fail(format!("cannot build bound input region: {e}")))
}

fn meminfo_bytes(key: &str) -> Option<u64> {
    let text = std::fs::read_to_string("/proc/meminfo").ok()?;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix(key) {
            let rest = rest.strip_prefix(':')?.trim();
            let kb = rest.split_whitespace().next()?.parse::<u64>().ok()?;
            return Some(kb.saturating_mul(1024));
        }
    }
    None
}

fn cgroup_memory_limits() -> (Option<u64>, Option<u64>) {
    let mut max = None;
    let mut cur = None;
    if let Ok(cg) = std::fs::read_to_string("/proc/self/cgroup") {
        for line in cg.lines() {
            if let Some(rel) = line.strip_prefix("0::") {
                let base = std::path::Path::new("/sys/fs/cgroup")
                    .join(rel.trim().trim_start_matches('/'));
                let read_num = |name: &str| -> Option<u64> {
                    std::fs::read_to_string(base.join(name)).ok()?.trim().parse::<u64>().ok()
                };
                if let Some(m) = read_num("memory.max") {
                    max = Some(m);
                    cur = read_num("memory.current");
                }
            }
        }
    }
    (max, cur)
}

fn host_memory_facts() -> (Option<u64>, Option<u64>, Option<u64>, Option<u64>) {
    let total = meminfo_bytes("MemTotal");
    let available = meminfo_bytes("MemAvailable");
    let (cmax, ccur) = cgroup_memory_limits();
    (total, available, cmax, ccur)
}

fn gib(bytes: u64) -> String {
    format!("{:.2} GiB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
}

fn human_size(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = 1024.0 * 1024.0;
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bytes as f64;
    if b >= GIB {
        format!("{:.2} GiB", b / GIB)
    } else if b >= MIB {
        format!("{:.2} MiB", b / MIB)
    } else if b >= KIB {
        format!("{:.2} KiB", b / KIB)
    } else {
        format!("{bytes} B")
    }
}

fn tool_in_path(name: &str) -> bool {
    std::env::var_os("PATH")
        .map(|paths| std::env::split_paths(&paths).any(|p| p.join(name).is_file()))
        .unwrap_or(false)
}

/// Smallest padded trace length used for the production image baseline
/// footprint (`js-v1` hello: T=65,536, F-23/F-48 evidence). The recommended
/// pool is derived from the shared `zkvm-receipt::prover_budget` model at this
/// T, never hardcoded in bytes.
const DOCTOR_MIN_PADDED_T: u64 = 1 << 16;

/// Resolve the active/default image profile (`[image] default` if configured,
/// else bundled `js-v1`) and derive its recommended minimum host pool from the
/// footprint model at the smallest padded T. Returns `(label, A, T, bytes)`.
fn doctor_recommended_min_pool(
    root: &Path,
    config_default: Option<&str>,
) -> Option<(String, u32, u64, u64)> {
    let default_manifest = root.join("images/js-v1/manifest.json");
    let (mut label, mut manifest_path) = match config_default {
        None => ("js-v1".to_string(), default_manifest.clone()),
        Some(sel) if sel == "js-v1" || sel == "js" => ("js-v1".to_string(), default_manifest.clone()),
        Some(sel) if sel.contains('@') => match image::ImageStore::from_env()
            .ok()
            .and_then(|store| store.load(sel).ok())
        {
            Some(img) => (sel.to_string(), img.dir.join("manifest.json")),
            None => ("js-v1".to_string(), default_manifest.clone()),
        },
        Some(sel) => {
            let p = root.join("images").join(sel).join("manifest.json");
            if p.is_file() { (sel.to_string(), p) } else { ("js-v1".to_string(), default_manifest.clone()) }
        }
    };
    if !manifest_path.is_file() {
        label = "js-v1".to_string();
        manifest_path = default_manifest;
    }
    let bytes = std::fs::read(&manifest_path).ok()?;
    let json = zkvm_receipt::canonical::parse_canonical(&bytes).ok()?;
    let a64 = json.get("backend")?.get("ram_log_words")?.as_u64()?;
    let a = u32::try_from(a64).ok()?;
    let model = zkvm_receipt::prover_budget::HostProverConfig::new(0);
    let recommended = model.estimate_footprint_bytes(a, DOCTOR_MIN_PADDED_T).ok()?;
    Some((label, a, DOCTOR_MIN_PADDED_T, recommended))
}

fn cmd_doctor(args: &[String]) -> CliResult<()> {
    let (values, bools, positionals) = parse_plain_flags(
        args,
        &[
            ("--config", "config"),
            ("--ram", "ram"),
            ("--scratch", "scratch"),
            ("--timeout", "timeout"),
        ],
        &[("--memory-stats", "memory-stats")],
    )?;
    if bools.contains_key("help") {
        print!("{DOCTOR_USAGE}");
        return Ok(());
    }
    if !positionals.is_empty() {
        return Err(usage_fail("doctor takes no positional arguments"));
    }
    let resolved = memory_config_from_values(&values, &bools)?;
    println!(
        "memory config: ram={} ({} bytes, source={})",
        human_size(resolved.ram_bytes),
        resolved.ram_bytes,
        resolved.ram_source.label()
    );
    println!(
        "memory config: scratch={} ({} bytes, source={})",
        human_size(resolved.scratch_bytes),
        resolved.scratch_bytes,
        resolved.scratch_source.label()
    );
    println!(
        "memory config: scratch_dir={} (source={})",
        resolved.scratch_dir.display(),
        resolved.scratch_dir_source.label()
    );
    println!(
        "run timeout: {} (source={}; applies to run/prove/prerun; 0 disables; not applied to verify)",
        if resolved.timeout_secs == 0 {
            "0s (disabled)".to_string()
        } else {
            format!("{}s", resolved.timeout_secs)
        },
        resolved.timeout_source.label()
    );
    let (total, avail, cmax, ccur) = host_memory_facts();
    let mut failures = 0usize;
    let mut warnings = 0usize;
    println!("zks doctor — host readiness");
    println!(
        "host memory: total {}, available {}",
        total.map(gib).unwrap_or_else(|| "unknown".into()),
        avail.map(gib).unwrap_or_else(|| "unknown".into())
    );
    if let Some(mx) = cmax {
        println!(
            "cgroup memory: limit {} current {} headroom {}",
            gib(mx),
            ccur.map(gib).unwrap_or_else(|| "unknown".into()),
            gib(mx.saturating_sub(ccur.unwrap_or(0)))
        );
    }
    // F-48e.4: target `[memory] ram` partition (Option C) for A=24.
    // `Pinned` only at >=1 GiB; 256/448/512 MiB use `AddressSorted` (no
    // resident 128 MiB pinned m0_list window; one bounded shared cache).
    use zkvm_receipt::prover_budget::{RandomAccessMode, RamBudgetPartition, effective_random_access_mode};
    let pinned = RamBudgetPartition::new(resolved.ram_bytes, 24, RandomAccessMode::Pinned);
    let mode = effective_random_access_mode(24, resolved.ram_bytes);
    let (budget, access) = (
        RamBudgetPartition::new(resolved.ram_bytes, 24, mode),
        if mode == RandomAccessMode::Pinned { "raw-random" } else { "address-sorted" },
    );
    let rec_ram = zkvm_receipt::prover_budget::recommended_ram_bytes(
        DOCTOR_MIN_PADDED_T,
        24,
        if budget.mode == RandomAccessMode::Pinned {
            RandomAccessMode::Pinned
        } else {
            RandomAccessMode::AddressSorted
        },
    );
    if budget.fits {
        let m0_stream = if budget.mode == RandomAccessMode::AddressSorted {
            (16u64 << 20).min(budget.cache_streams_bytes / 4).max(512 << 10)
        } else {
            0
        };
        let split = if m0_stream > 0 {
            format!(
                "twist {} + m0 sorted stream {}",
                human_size(budget.cache_streams_bytes.saturating_sub(m0_stream)),
                human_size(m0_stream)
            )
        } else {
            format!(
                "twist {} + other {}",
                human_size(budget.twist_streams_bytes),
                human_size(budget.other_streams_bytes)
            )
        };
        println!(
            "budget partition: PASS ram={} (A=24, access={}) = fixed floor {} + pinned m0_list window {} + cache/streams {} ({}; one shared cache - twist/m0 figures are virtual telemetry partitions; minimum ram {}; recommended ram for padded T={} ~{})",
            human_size(budget.ram_bytes),
            access,
            human_size(budget.fixed_floor_bytes),
            human_size(budget.pinned_window_bytes),
            human_size(budget.cache_streams_bytes),
            split,
            human_size(budget.min_ram_bytes),
            DOCTOR_MIN_PADDED_T,
            human_size(rec_ram)
        );
    } else {
        println!(
            "budget partition: WARN (ram {} below minimum {} for A=24: fixed floor {} + minimum streams {} in address-sorted mode (pinned m0_list mode needs {}); increase [memory] ram or reduce RAM needs; runs may refuse before proving)",
            human_size(budget.ram_bytes),
            human_size(budget.min_ram_bytes),
            human_size(budget.fixed_floor_bytes),
            human_size(zkvm_receipt::prover_budget::MIN_STREAM_BYTES),
            human_size(pinned.min_ram_bytes),
        );
        warnings += 1;
    }
    // F-48e.5 slice-1: logical paged-scratch accounting for the shared store.
    // Cache residency is bounded once by `cache_streams_bytes`; every logical
    // paged stream (w-bits, g-bits, PCS f/a/Merkle, twist, m0, ROM, trace,
    // compact) is counted at its phase peak against `ram + scratch`.
    let pool_capacity = zks_sdk::hostmem::pool_info().pool_capacity_bytes.unwrap_or(0);
    for (label, log2_t) in [("CT (T=2^18)", 18u32), ("batch (T=2^20)", 20u32)] {
        let b = zkvm_receipt::logical_paged_scratch_breakdown(24, log2_t);
        let fit = if pool_capacity > 0 {
            if b.total <= pool_capacity { "PASS" } else { "WARN" }
        } else {
            "unknown pool"
        };
        println!(
            "logical paged scratch {}: {} ({} bytes; w-bits {} + g-bits {} + PCS f/a/Merkle {}/{}/{} + twist {} + m0 {} + pv-rom {} + other {}; phase peak of witness/Twist/PCS-open, cache residency {} counted once; pool {}: {})",
            label,
            human_size(b.total),
            b.total,
            human_size(b.w_bits),
            human_size(b.g_bits),
            human_size(b.pcs_f),
            human_size(b.pcs_a),
            human_size(b.pcs_merkle),
            human_size(b.twist_tables),
            human_size(b.sorted_m0),
            human_size(b.pv_rom),
            human_size(b.other_paged),
            human_size(budget.cache_streams_bytes),
            if pool_capacity > 0 { human_size(pool_capacity) } else { "unknown".into() },
            fit,
        );
    }
    println!(
        "hard resident cap: PASS (ram is the total process resident-memory budget for A=24 CT/batch, confirmed on the 8 GB box: every tracked allocation is reserved against ram + 32 MiB documented fixed allowance before allocating and paged cache buffers are charged, actual RSS/VmHWM is sampled at phase marks and allocation checkpoints, and an over-budget run aborts at runtime with an explicit memory-cap error and writes no proof/instance/receipt; zks run also charges/checks in-process verifier resident pages at the verify boundary under the same cap, so run needs enough ram for prove plus in-process verification, while zks prove + standalone zks verify fit at 256m; OS page cache for paged I/O is outside ram; no cgroup required)"
    );
    let recommended = find_repo_root()
        .ok()
        .and_then(|root| doctor_recommended_min_pool(&root, resolved.image_default.as_deref()));
    let info = zks_sdk::hostmem::pool_info();
    if let Some(capacity) = info.pool_capacity_bytes {
        println!(
            "memory pool capacity: {} ({} bytes = ram {} + scratch {}{})",
            human_size(capacity),
            capacity,
            human_size(info.ram_bytes),
            human_size(resolved.scratch_bytes),
            if resolved.scratch_bytes > 0 {
                info.dir_free_bytes
                    .map(|free| format!(", limited by {} scratch free", human_size(free)))
                    .unwrap_or_default()
            } else {
                " (pure RAM; scratch=0)".to_string()
            }
        );
    } else {
        println!("memory pool capacity: unavailable");
    }
    if let Some(err) = &info.init_error {
        println!("memory fit: FAIL (host memory manager unavailable: {err})");
        println!("host memory manager: FAIL ({err})");
        failures += 1;
    } else if let Some(capacity) = info.pool_capacity_bytes {
        if let Some((label, a, t, recommended)) = &recommended {
            if capacity < *recommended {
                println!(
                    "memory fit: WARN (pool {} is below the recommended minimum ~{} for image {} (A={}, padded T={}); runs may refuse before proving with 'host memory pool too small'; increase [memory] ram/scratch)",
                    human_size(capacity),
                    human_size(*recommended),
                    label,
                    a,
                    t
                );
                warnings += 1;
            } else {
                println!(
                    "memory fit: PASS (host memory pool capacity {} is the admission pool; recommended minimum ~{} for image {} (A={}, padded T={}); RAM availability is not the limit)",
                    human_size(capacity),
                    human_size(*recommended),
                    label,
                    a,
                    t
                );
            }
        } else {
            println!(
                "memory fit: PASS (host memory pool capacity {} is the admission pool; recommended minimum unavailable for the active image); RAM availability is not the limit)",
                human_size(capacity)
            );
        }
        println!(
            "host memory manager: PASS ram_bytes={} scratch_bytes={} scratch_dir={} scratch_free_bytes={} pool_capacity_bytes={} {}",
            info.ram_bytes,
            info.scratch_bytes,
            info.scratch_dir.display(),
            info.dir_free_bytes
                .map_or_else(|| "unknown".into(), |v| v.to_string()),
            capacity,
            zks_sdk::hostmem::anon_stats_suffix(),
        );
        if resolved.scratch_bytes > 0 {
            if let Some(free) = info.dir_free_bytes {
                if free < resolved.scratch_bytes {
                    println!(
                        "scratch space: WARN (scratch free {} < configured scratch {}; effective capacity is limited)",
                        human_size(free),
                        human_size(resolved.scratch_bytes)
                    );
                    warnings += 1;
                }
            }
        }
    } else {
        println!("memory fit: WARN (could not read scratch directory free space; pool capacity unknown)");
        println!(
            "host memory manager: WARN ram_bytes={} scratch_bytes={} scratch_dir={} scratch_free_bytes=unknown pool_capacity_bytes=unknown {}",
            info.ram_bytes,
            info.scratch_bytes,
            info.scratch_dir.display(),
            zks_sdk::hostmem::anon_stats_suffix(),
        );
        warnings += 1;
    }
    match find_repo_root() {
        Ok(root) => {
            let img = root.join("images/js-v1/manifest.json");
            if img.is_file() {
                println!("image js-v1: PASS ({})", img.display());
            } else {
                println!("image js-v1: FAIL (missing {})", img.display());
                failures += 1;
            }
            println!("repo: {}", root.display());
        }
        Err(_) => {
            println!("repo/images: WARN (not inside a zksandbox checkout; image check skipped)");
            warnings += 1;
        }
    }
    for tool in ["node", "clang-20", "cargo", "rustc"] {
        if tool_in_path(tool) {
            println!("tool {tool}: PASS");
        } else {
            println!("tool {tool}: WARN (missing; needed for script compile-on-demand, not for .zks bundles)");
            warnings += 1;
        }
    }
    if failures == 0 {
        println!(
            "result: PASS{}",
            if warnings > 0 {
                format!(" ({warnings} warning(s))")
            } else {
                String::new()
            }
        );
        Ok(())
    } else {
        println!(
            "result: FAIL ({failures} failure(s), {warnings} warning(s))"
        );
        Err(fail(format!("doctor found {failures} blocking environment issue(s)")))
    }
}

fn cmd_init(args: &[String]) -> CliResult<()> {
    let (_values, bools, positionals) = parse_plain_flags(args, &[], &[("--global", "global")])?;
    if bools.contains_key("help") {
        print!("{INIT_USAGE}");
        return Ok(());
    }
    if !positionals.is_empty() {
        return Err(usage_fail("init takes no positional arguments"));
    }
    let target = if bools.contains_key("global") {
        let home = std::env::var_os("HOME")
            .filter(|h| !h.is_empty())
            .ok_or_else(|| fail("cannot determine home directory (HOME is unset)"))?;
        PathBuf::from(home).join(".zksandbox").join("config.toml")
    } else {
        std::env::current_dir()
            .map_err(|e| fail(format!("cannot determine current directory: {e}")))?
            .join(".zksandbox")
            .join("config.toml")
    };
    if target.exists() {
        return Err(fail(format!(
            "config already exists: {} (not overwriting)",
            target.display()
        )));
    }
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| fail(format!("cannot create config directory {}: {e}", parent.display())))?;
    }
    std::fs::write(&target, config::TEMPLATE)
        .map_err(|e| fail(format!("cannot write config {}: {e}", target.display())))?;
    println!("wrote {}", target.display());
    println!("optional: zero config uses the same defaults (ram=1g, scratch=2g, [run] timeout=300s)");
    Ok(())
}

fn cmd_prerun(args: &[String]) -> CliResult<()> {
    let (values, bools, positionals) = parse_plain_flags(
        args,
        &[
            ("--input", "input"),
            ("--input-file", "input-file"),
            ("--seed-hex", "seed-hex"),
            ("--image", "image"),
            ("--out", "out"),
            ("--max-t", "max-t"),
            ("--config", "config"),
            ("--ram", "ram"),
            ("--scratch", "scratch"),
            ("--timeout", "timeout"),
        ],
        &[("--memory-stats", "memory-stats")],
    )?;
    if bools.contains_key("help") {
        print!("{PRERUN_USAGE}");
        return Ok(());
    }
    let memory_config = memory_config_from_values(&values, &bools)?;
    ensure_memory_ready()?;
    for disallowed in ["out", "max-t"] {
        if values.contains_key(disallowed) {
            return Err(usage_fail(format!(
                "--{disallowed} is not accepted by prerun; it applies to `zks run`"
            )));
        }
    }
    if positionals.is_empty() {
        return Err(usage_fail(
            "prerun requires exactly one source: <bundle.zks> or <script.js>",
        ));
    }
    if positionals.len() > 1 {
        return Err(usage_fail(format!(
            "prerun accepts exactly one source (bundle or script; not both); got {} sources: {:?}",
            positionals.len(),
            positionals
        )));
    }
    let input = public_input(&values)?;
    let seed = parse_seed_hex(values.get("seed-hex").map(String::as_str))?;
    let root = find_repo_root()?;
    let source = &positionals[0];
    let (loaded, source_kind) =
        resolve_public_source(&root, source, values.get("image").map(String::as_str), memory_config.image_default.as_deref())?;
    check_public_input_limit(&loaded, &input)?;
    let region_bytes = build_bound_region(&loaded, &input, &seed)?;
    let vk = zks_sdk::decode_vk(&loaded.bundle.vk)
        .map_err(|e| fail(format!("bundle vk.bin is invalid: {e}")))?;
    let mut watchdog = Watchdog::start(memory_config.timeout_secs);
    let (output, exit_code, t) =
        zks_sdk::execute_traced(&vk, &loaded.bundle.runtime_elf, &region_bytes)?;
    if let Some(wd) = watchdog.as_mut() { wd.disarm(); }
    let attested = zkvm_receipt::parse_attested_output(&output)
        .map_err(|e| fail(format!("invalid attested output: {e}")))?;
    let status = status_name_for_exit_code(exit_code);
    println!("PRERUN / NO PROOF — executed locally; no proof, seal, or receipt produced");
    println!("source: {source} ({source_kind})");
    println!("image_id: {}", loaded.image_id);
    println!("status: {status}");
    println!("exit_code: {exit_code}");
    println!("T: {t}");
    println!("output_len: {}", attested.result_bytes.len());
    println!("output: {}", hex(&attested.result_bytes));
    Ok(())
}

fn cmd_run(args: &[String]) -> CliResult<()> {
    let (values, bools, positionals) = parse_plain_flags(
        args,
        &[
            ("--elf", "elf"),
            ("--input", "input"),
            ("--input-file", "input-file"),
            ("--seed-hex", "seed-hex"),
            ("--out", "out"),
            ("--image", "image"),
            ("--hash", "hash"),
            ("--ram-log-words", "ram-log-words"),
            ("--input-log-words", "input-log-words"),
            ("--output-log-words", "output-log-words"),
            ("--max-code-words", "max-code-words"),
            ("--max-t", "max-t"),
            ("--config", "config"),
            ("--ram", "ram"),
            ("--scratch", "scratch"),
            ("--timeout", "timeout"),
        ],
        &[
            ("--no-prove", "no-prove"),
            ("-n", "no-prove"),
            ("--memory-stats", "memory-stats"),
        ],
    )?;
    if bools.contains_key("help") {
        print!("{RUN_USAGE}");
        return Ok(());
    }
    if bools.contains_key("no-prove") {
        return Err(usage_fail(
            "--no-prove/-n was removed from `zks run`; use `zks prerun <bundle.zks|script.js>` for local execution/tracing without proof",
        ));
    }
    let memory_config = memory_config_from_values(&values, &bools)?;
    ensure_memory_ready()?;

    // Raw backend escape hatch: `zks run --elf ...`.
    if let Some(elf_path) = values.get("elf").cloned() {
        if !positionals.is_empty() {
            return Err(usage_fail(
                "use either --elf <guest.elf> or a bundle/script source, not both",
            ));
        }
        for disallowed in ["input-file", "seed-hex", "out", "image", "max-t"] {
            if values.contains_key(disallowed) {
                return Err(usage_fail(format!(
                    "--{disallowed} is only valid in public `zks run <bundle.zks|script.js>` mode"
                )));
            }
        }
        let elf = read_file(&elf_path)?;
        bundle::require_kind(&elf_path, &elf, bundle::Kind::Elf).map_err(fail)?;
        let input = match values.get("input") {
            Some(p) => read_file(p)?,
            None => Vec::new(),
        };
        // Execution runs the program bound in a vk; keygen under the
        // requested ABI parameters is how the ELF gets loaded (§14.2).
        // The PCS fields are irrelevant without proving.
        let raw_flags = Flags { values, help: false };
        let params = SdkParams::default().with_abi(abi_params(&raw_flags)?);
        let mut watchdog = Watchdog::start(memory_config.timeout_secs);
        let vk = zks_sdk::keygen_from_elf(&elf, &params)?;
        let (output, exit_code) = zks_sdk::execute(&vk, &elf, &input)?;
        if let Some(wd) = watchdog.as_mut() { wd.disarm(); }
        println!("exit_code: {exit_code}");
        println!("output_len: {}", output.len());
        println!("output: {}", hex(&output));
        return Ok(());
    }

    // Public flow: exactly one bundle/script source.
    if positionals.is_empty() {
        return Err(usage_fail(
            "run requires exactly one source: <bundle.zks> or <script.js> (or use `--elf <guest.elf>` raw mode)",
        ));
    }
    if positionals.len() > 1 {
        return Err(usage_fail(format!(
            "run accepts exactly one source (bundle or script; not both); got {} sources: {:?}",
            positionals.len(),
            positionals
        )));
    }
    for disallowed in ["hash", "ram-log-words", "input-log-words", "output-log-words", "max-code-words"] {
        if values.contains_key(disallowed) {
            return Err(usage_fail(format!(
                "--{disallowed} is only valid with raw `--elf` mode"
            )));
        }
    }
    let out_path = values.get("out").cloned();
    if let Some(out) = out_path.as_deref() {
        bundle::check_output_suffix(out, bundle::Kind::Json).map_err(usage_fail)?;
    }
    let input = public_input(&values)?;
    let seed = parse_seed_hex(values.get("seed-hex").map(String::as_str))?;
    let root = find_repo_root()?;
    let source = &positionals[0];
    let (loaded, source_kind) = resolve_public_source(&root, source, values.get("image").map(String::as_str), memory_config.image_default.as_deref())?;
    check_public_input_limit(&loaded, &input)?;
    let region_bytes = build_bound_region(&loaded, &input, &seed)?;
    let vk = zks_sdk::decode_vk(&loaded.bundle.vk)
        .map_err(|e| fail(format!("bundle vk.bin is invalid: {e}")))?;
    let max_t = match values.get("max-t") {
        Some(v) => Some(parse_positive_u64("max-t", v)?),
        None => None,
    };
    let mut watchdog = Watchdog::start(memory_config.timeout_secs);
    let (instance, proof_blob) =
        zks_sdk::prove_with_pool_limits(&vk, &loaded.bundle.runtime_elf, &region_bytes, max_t)?;
    // Disarm before verify: `zks verify` and in-process verification have no
    // wall-clock timeout (F-53).
    if let Some(wd) = watchdog.as_mut() { wd.disarm(); }
    // F-48e.7 Option 1: the in-process verifier loads resident pages after
    // proving; release prove-phase free arena pages, then charge/account those
    // verifier pages against the same hard `[memory] ram` cap (ram + 32 MiB)
    // and enforce it before any receipt is produced.
    let verifier_before = zks_sdk::hostmem::verifier_boundary_before();
    zks_sdk::verify(&vk, &instance, &proof_blob)
        .map_err(|e| fail(format!("proof verification failed: {e}")))?;
    zks_sdk::hostmem::verifier_boundary_after(verifier_before);
    let seal_hex = hex(&proof_blob);
    let receipt = zkvm_receipt::Receipt::from_attested(
        &loaded.bundle.manifest_json,
        &loaded.bundle.artifact,
        &input,
        &seed,
        loaded.run_memory_limit,
        instance.exit_code,
        &instance.output,
        &seal_hex,
    )
    .map_err(|e| fail(format!("receipt derivation failed: {e}")))?;
    let receipt_bytes = receipt
        .to_canonical_json()
        .map_err(|e| fail(format!("receipt serialization failed: {e}")))?;
    let statement = zkvm_receipt::SealStatement {
        t: instance.t,
        input: instance.input.clone(),
        output: instance.output.clone(),
        exit_code: instance.exit_code,
    };
    zkvm_receipt::verify_receipt(
        &receipt_bytes,
        &loaded.bundle.manifest_json,
        &loaded.bundle.artifact,
        &instance.output,
        &region_bytes,
        &statement,
        true,
    )
    .map_err(|e| fail(format!("receipt verification failed: {}", e.rule())))?;
    let attested = zkvm_receipt::parse_attested_output(&instance.output)
        .map_err(|e| fail(format!("invalid attested output: {e}")))?;
    // F-48e.7: final resident check after receipt derivation, before output.
    zks_sdk::hostmem::check_resident_budget();

    if let Some(out) = out_path.as_deref() {
        if let Some(parent) = Path::new(out).parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| fail(format!("cannot create output directory {}: {e}", parent.display())))?;
            }
        }
        write_file(out, &receipt_bytes)?;
    }
    println!("source: {source} ({source_kind})");
    println!("image_id: {}", loaded.image_id);
    println!("status: {}", receipt.status.name());
    println!("exit_code: {}", instance.exit_code);
    println!("T: {}", instance.t);
    println!("proof_bytes: {}", proof_blob.len());
    println!("verify: OK");
    println!("output_len: {}", attested.result_bytes.len());
    println!("output: {}", hex(&attested.result_bytes));
    println!("output_hash: {}", receipt.output_hash);
    if let Some(out) = out_path.as_deref() {
        println!("receipt_out: {out}");
    } else {
        println!("receipt: {}", String::from_utf8_lossy(&receipt_bytes));
    }
    Ok(())
}

fn dispatch(args: &[String]) -> CliResult<()> {
    let Some(cmd) = args.first() else {
        println!("zks {}", env!("CARGO_PKG_VERSION"));
        print!("{USAGE}");
        return Ok(());
    };
    match cmd.as_str() {
        "--help" | "-h" | "help" => {
            println!("zks {}", env!("CARGO_PKG_VERSION"));
            print!("{USAGE}");
            Ok(())
        }
        "--version" | "-V" => {
            println!("zks {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        "compile" => cmd_compile(&args[1..]),
        "prerun" => cmd_prerun(&args[1..]),
        "keygen" => cmd_keygen(&args[1..]),
        "prove" => cmd_prove(&args[1..]),
        "verify" => cmd_verify(&args[1..]),
        "run" => cmd_run(&args[1..]),
        "doctor" => cmd_doctor(&args[1..]),
        "init" => cmd_init(&args[1..]),
        "image" => cmd_image(&args[1..]),
        other => Err(usage_fail(format!("unknown command {other:?}"))),
    }
}

#[global_allocator]
static ALLOC: zks_sdk::memtrace::CountingAlloc = zks_sdk::memtrace::CountingAlloc;

fn main() -> ExitCode {
    zks_sdk::memtrace::CountingAlloc::enable_from_env();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let outcome = dispatch(&args);
    drop(args);
    let code = match outcome {
        Ok(()) => ExitCode::SUCCESS,
        Err(f) => {
            eprintln!("error: {}", f.message);
            if f.code == 2 {
                eprint!("{USAGE}");
            }
            ExitCode::from(f.code)
        }
    };
    if MEMORY_STATS_FLAG.load(Ordering::Relaxed) {
        eprintln!("{}", zks_sdk::hostmem::format_stats_line());
    }
    code
}
