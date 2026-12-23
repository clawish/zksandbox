//! `zks` — the zksandbox host CLI: public `compile`/`prerun`/`run` flow plus
//! raw backend escape-hatch verbs (`keygen`, `prove --vk --elf`, `run --elf`).
//! Argument parsing is hand-rolled (no CLI dependency); `--help` works at every
//! level. Errors go to stderr with a nonzero exit code (1 for failure/rejection,
//! 2 for a usage error). Running `zks` with no arguments prints the usage on
//! stdout and exits 0, like `zks --help`.

mod bundle;
mod config;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::sync::atomic::{AtomicU64, Ordering};

use sha2::{Digest, Sha384};

use zks_sdk::{
    AbiParams, Hasher, PcsMode, PcsProfile, SdkParams, decode_instance, decode_vk, encode_instance,
    encode_vk,
};

const DEFAULT_PROVER_MAX_MEMORY_BYTES: u64 = 5 * 1024 * 1024 * 1024;

static MEMORY_STATS_FLAG: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

const USAGE: &str = "\
zks — zksandbox host CLI (RV64IM/c6)

Usage:
  zks compile <script.js> -o <bundle.zks> [--image <profile>]
  zks prerun <bundle.zks | script.js> [--input <text> | --input-file <path>]
          [--seed-hex <64hex>] [--image <profile>] [--config <path>]
          [--ram <size>] [--scratch <size>]
  zks run <bundle.zks | script.js> [--input <text> | --input-file <path>]
          [--seed-hex <64hex>] [--image <profile>] [--config <path>]
          [--ram <size>] [--scratch <size>] [--max-t <n>] [--out <receipt.json>]
  zks prove <bundle.zks | script.js> [public input options] --out <proof> [--instance <inst>]
  zks verify --vk <vk> --instance <inst> --proof <proof>
  zks doctor [--config <path>] [--ram <size>] [--scratch <size>]
  zks init [--global]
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

Checks host memory (total/available, cgroup headroom), the effective host
memory config (ram/scratch/scratch_dir and their source), scratch free space,
pool capacity and live/peak accounting, the image profiles and the
script-compile toolchain (node, clang-20, cargo, rustc). Prints PASS/WARN/FAIL
lines and exits nonzero if a required check fails. Read-only: runs no proof and
writes nothing.
";

const INIT_USAGE: &str = "\
zks init — write an optional host memory config template

Usage: zks init [--global]

Writes a commented [memory] template with the default budgets (ram=1g,
scratch=2g, scratch_dir=~/.zksandbox/tmp). Without --global it writes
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
proving; omitted means no explicit cap. Use `zks prerun` for local
execution/tracing only (--no-prove was removed).
Raw --elf mode keeps the legacy local-execution output (exit_code/output hex).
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
}

#[derive(Clone, Copy, Debug)]
struct ProfileInfo {
    max_script_bytes: u64,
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

fn load_profile(root: &Path, profile: &str) -> CliResult<ProfileInfo> {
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
    let parsed = zkvm_receipt::canonical::parse_canonical(&manifest)
        .map_err(|e| fail(format!("image profile {profile:?} manifest is not canonical JSON: {e}")))?;
    let backend_id = parsed
        .get("backend")
        .and_then(|b| b.get("id"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if backend_id != "rv64im" {
        return Err(usage_fail(format!(
            "image profile {profile:?} has backend.id={backend_id:?}; this CLI only supports current RV64IM profiles ({})",
            available_profiles(root).join(", ")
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
    Ok(ProfileInfo { max_script_bytes })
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
    let limits = manifest
        .get("limits")
        .ok_or_else(|| fail("bundle manifest has no limits"))?;
    let max_memory_bytes = limits
        .get("max_image_memory_bytes")
        .and_then(|v| v.as_u64())
        .ok_or_else(|| fail("bundle manifest has no max_image_memory_bytes"))?;
    let run_memory_limit = max_memory_bytes.min(DEFAULT_RUN_MEMORY_LIMIT);
    Ok(LoadedBundle {
        bundle: b,
        image_id,
        run_memory_limit,
    })
}

fn compile_script(root: &Path, profile: &str, script_path: &Path) -> CliResult<bundle::Bundle> {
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
    let info = load_profile(root, profile)?;
    if script_bytes.len() as u64 > info.max_script_bytes {
        return Err(fail(format!(
            "script is {} bytes; image profile {profile:?} max_script_bytes is {}",
            script_bytes.len(),
            info.max_script_bytes
        )));
    }
    let tmp = TempDir::new("compile")?;
    let build_sh = root.join("images").join(profile).join("build.sh");
    let exe = std::env::current_exe().map_err(|e| fail(format!("cannot locate current zks executable: {e}")))?;
    let out = Command::new("bash")
        .arg(&build_sh)
        .arg(&tmp.path)
        .current_dir(root)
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
            "compile failed for profile {profile:?} ({}):{}",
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
    let overrides = config::Overrides {
        config_path: values.get("config").cloned(),
        ram_bytes,
        scratch_bytes,
    };
    config::resolve(&overrides).map_err(fail)
}

fn cmd_compile(args: &[String]) -> CliResult<()> {
    let (values, bools, positionals) = parse_plain_flags(
        args,
        &[("-o", "out"), ("--out", "out"), ("--image", "image")],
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
    let profile = values.get("image").map(String::as_str).unwrap_or(DEFAULT_PROFILE);
    bundle::check_output_suffix(&out, bundle::Kind::Bundle).map_err(usage_fail)?;
    let script = &positionals[0];
    bundle::read_script_source(script).map_err(fail)?;
    let root = find_repo_root()?;
    let bundle = compile_script(&root, profile, Path::new(script))?;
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
    println!("profile: {profile}");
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
            ("--max-memory-bytes", "max-memory-bytes"),
            ("--config", "config"),
            ("--ram", "ram"),
            ("--scratch", "scratch"),
        ],
        &[("--memory-stats", "memory-stats")],
    )?;
    if bools.contains_key("help") {
        print!("{PROVE_USAGE}");
        return Ok(());
    }
    let _memory_config = memory_config_from_values(&values, &bools)?;
    if positionals.len() > 1 {
        return Err(usage_fail(format!(
            "prove accepts at most one source (bundle or script); got {} sources",
            positionals.len()
        )));
    }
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
        let (loaded, source_kind) = resolve_public_source(&root, source, values.get("image").map(String::as_str))?;
        let region_bytes = build_bound_region(&loaded, &input, &seed)?;
        let vk = zks_sdk::decode_vk(&loaded.bundle.vk)
            .map_err(|e| fail(format!("bundle vk.bin is invalid: {e}")))?;
        let explicit_budget = match values.get("max-memory-bytes") {
            Some(v) => Some(v.parse::<u64>().map_err(|_| usage_fail("invalid --max-memory-bytes"))?),
            None => None,
        };
        let manager_on = zks_sdk::hostmem::is_enabled();
        let (instance, proof_blob) = if manager_on {
            let budget = explicit_budget.unwrap_or(DEFAULT_PROVER_MAX_MEMORY_BYTES);
            preflight_host_memory(vk.abi.ram_log_words, budget)?;
            zks_sdk::prove_with_budget(&vk, &loaded.bundle.runtime_elf, &region_bytes, budget)?
        } else {
            match explicit_budget {
                Some(max_memory_bytes) => zks_sdk::prove_with_budget(
                    &vk,
                    &loaded.bundle.runtime_elf,
                    &region_bytes,
                    max_memory_bytes,
                )?,
                None => zks_sdk::prove(&vk, &loaded.bundle.runtime_elf, &region_bytes)?,
            }
        };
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
    let explicit_budget = match values.get("max-memory-bytes") {
        Some(v) => Some(v.parse::<u64>().map_err(|_| usage_fail("invalid --max-memory-bytes"))?),
        None => None,
    };
    let manager_on = zks_sdk::hostmem::is_enabled();
    let (instance, proof_blob) = if manager_on {
        let budget = explicit_budget.unwrap_or(DEFAULT_PROVER_MAX_MEMORY_BYTES);
        preflight_host_memory(vk.abi.ram_log_words, budget)?;
        zks_sdk::prove_with_budget(&vk, &elf, &input, budget)?
    } else {
        match explicit_budget {
            Some(max_memory_bytes) => zks_sdk::prove_with_budget(&vk, &elf, &input, max_memory_bytes)?,
            None => zks_sdk::prove(&vk, &elf, &input)?,
        }
    };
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
            let profile = image_profile.unwrap_or(DEFAULT_PROFILE);
            let b = compile_script(root, profile, Path::new(source))?;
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

fn host_available_memory() -> Option<u64> {
    let (_, avail, cmax, ccur) = host_memory_facts();
    let mut out = avail;
    if let (Some(mx), Some(cu)) = (cmax, ccur) {
        let head = mx.saturating_sub(cu);
        out = Some(out.map_or(head, |a| a.min(head)));
    }
    out
}

/// Pre-trace manager-aware admission check for CLI paths: refuses cleanly
/// before execution/proving if even the minimum padded trace cannot fit the
/// configured host memory pool. With the manager off this is a no-op.
fn preflight_host_memory(a: u32, max_memory_bytes: u64) -> CliResult<()> {
    if !zks_sdk::hostmem::is_enabled() {
        return Ok(());
    }
    let info = zks_sdk::hostmem::pool_info(max_memory_bytes);
    if let Some(err) = &info.init_error {
        return Err(fail(format!(
            "out-of-model host failure: host memory manager unavailable before proving: {err}; no proof and no receipt produced"
        )));
    }
    if info.dir_free_bytes == Some(0) {
        return Err(fail(format!(
            "out-of-model host failure: host memory manager scratch dir {} has no free space; no proof and no receipt produced",
            info.dir.display()
        )));
    }
    zks_sdk::preflight_memory_budget(a, 64, max_memory_bytes)
        .map_err(|e| fail(e.to_string()))?;
    let available = info.dir_free_bytes.unwrap_or(0).saturating_add(max_memory_bytes);
    let capacity = info
        .cap_bytes
        .map_or(available, |c| c.min(available));
    if capacity < max_memory_bytes {
        return Err(fail(format!(
            "host memory insufficient: manager pool capacity {} < required {}; not starting (scratch dir {} free, cap {:?})",
            gib(capacity),
            gib(max_memory_bytes),
            info.dir.display(),
            info.cap_bytes
        )));
    }
    Ok(())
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

fn cmd_doctor(args: &[String]) -> CliResult<()> {
    let (values, bools, positionals) = parse_plain_flags(
        args,
        &[
            ("--max-memory-bytes", "max-memory-bytes"),
            ("--config", "config"),
            ("--ram", "ram"),
            ("--scratch", "scratch"),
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
    let explicit = match values.get("max-memory-bytes") {
        Some(v) => Some(v.parse::<u64>().map_err(|_| usage_fail("invalid --max-memory-bytes"))?),
        None => None,
    };
    let required = explicit.unwrap_or(DEFAULT_PROVER_MAX_MEMORY_BYTES);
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
        "memory pool capacity: {} ({} bytes = ram {} + scratch {})",
        human_size(resolved.ram_bytes.saturating_add(resolved.scratch_bytes)),
        resolved.ram_bytes.saturating_add(resolved.scratch_bytes),
        human_size(resolved.ram_bytes),
        human_size(resolved.scratch_bytes)
    );
    let (total, avail, cmax, ccur) = host_memory_facts();
    let mut failures = 0usize;
    let mut warnings = 0usize;
    println!("zks doctor — host readiness");
    println!("host memory: total {}, available {}", total.map(gib).unwrap_or_else(|| "unknown".into()), avail.map(gib).unwrap_or_else(|| "unknown".into()));
    if let Some(mx) = cmax {
        println!("cgroup memory: limit {} current {} headroom {}", gib(mx), ccur.map(gib).unwrap_or_else(|| "unknown".into()), gib(mx.saturating_sub(ccur.unwrap_or(0))));
    }
    println!("prover budget: {} ({})", gib(required), if explicit.is_some() { "--max-memory-bytes" } else { "default" });
    let minfo = zks_sdk::hostmem::pool_info(required);
    if minfo.enabled {
        if let Some(err) = &minfo.init_error {
            // The memory-manager check below records the blocking failure.
            println!("memory fit: FAIL (host memory manager unavailable: {err})");
        } else if let Some(capacity) = minfo.pool_capacity_bytes {
            if capacity >= required {
                println!(
                    "memory fit: PASS (host memory pool capacity {} >= required {}; RAM availability is not the limit)",
                    gib(capacity), gib(required)
                );
            } else {
                println!(
                    "memory fit: FAIL (host memory pool capacity {} < required {}); not enough managed pool to start a proof",
                    gib(capacity), gib(required)
                );
                failures += 1;
            }
        } else {
            // The memory-manager check below records the warning.
            println!("memory fit: WARN (host memory manager pool capacity unknown; --max-memory-bytes is unchecked)");
        }
    } else {
        let effective = host_available_memory();
        if let Some(av) = effective {
            if av >= required {
                println!("memory fit: PASS (available >= required)");
            } else {
                println!("memory fit: FAIL (available {} < required {}); not enough host memory to start a proof", gib(av), gib(required));
                failures += 1;
            }
        } else {
            println!("memory fit: WARN (could not read host memory; --max-memory-bytes is unchecked)");
            warnings += 1;
        }
    }
    if minfo.enabled {
        println!(
            "host memory manager: ON dir={} threshold_bytes={} cap_bytes={} scratch_free_bytes={} pool_capacity_bytes={} file_allocs={} live_bytes={} peak_live_bytes={} failures={}",
            minfo.dir.display(),
            minfo.threshold_bytes,
            minfo.cap_bytes.map_or_else(|| "none".into(), |v| v.to_string()),
            minfo.dir_free_bytes.map_or_else(|| "unknown".into(), |v| v.to_string()),
            minfo.pool_capacity_bytes.map_or_else(|| "unknown".into(), |v| v.to_string()),
            minfo.stats.file_allocs,
            minfo.stats.live_bytes,
            minfo.stats.peak_live_bytes,
            minfo.stats.failures,
        );
        if let Some(err) = &minfo.init_error {
            println!("memory manager: FAIL ({err})");
            failures += 1;
        } else if let Some(free) = minfo.dir_free_bytes {
            let capacity = minfo.pool_capacity_bytes.unwrap_or(0);
            if let Some(cap) = minfo.cap_bytes {
                println!(
                    "memory manager: PASS (pool capacity {} = min(cap {}, scratch free {} + prover budget {}); scratch dir {} is headroom-bounded)",
                    gib(capacity), gib(cap), gib(free), gib(required), minfo.dir.display()
                );
            } else {
                println!(
                    "memory manager: PASS (pool capacity {} = scratch free {} + prover budget {}; scratch dir {})",
                    gib(capacity), gib(free), gib(required), minfo.dir.display()
                );
            }
        } else {
            println!("memory manager: WARN (cannot read scratch directory free space; pool capacity unknown)");
            warnings += 1;
        }
    } else {
        println!("host memory manager: OFF (set ZKS_HOST_MEMORY_MANAGER=1; scratch dir/free/cap/pool capacity reported when on)");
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
        println!("result: PASS{}", if warnings > 0 { format!(" ({warnings} warning(s))") } else { String::new() });
        Ok(())
    } else {
        println!("result: FAIL ({failures} failure(s), {warnings} warning(s))");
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
    println!("optional: zero config uses the same defaults (ram=1g, scratch=2g)");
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
            ("--max-memory-bytes", "max-memory-bytes"),
            ("--config", "config"),
            ("--ram", "ram"),
            ("--scratch", "scratch"),
        ],
        &[("--memory-stats", "memory-stats")],
    )?;
    if bools.contains_key("help") {
        print!("{PRERUN_USAGE}");
        return Ok(());
    }
    let _memory_config = memory_config_from_values(&values, &bools)?;
    for disallowed in ["out", "max-t", "max-memory-bytes"] {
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
        resolve_public_source(&root, source, values.get("image").map(String::as_str))?;
    let region_bytes = build_bound_region(&loaded, &input, &seed)?;
    let vk = zks_sdk::decode_vk(&loaded.bundle.vk)
        .map_err(|e| fail(format!("bundle vk.bin is invalid: {e}")))?;
    let (output, exit_code, t) =
        zks_sdk::execute_traced(&vk, &loaded.bundle.runtime_elf, &region_bytes)?;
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
            ("--max-memory-bytes", "max-memory-bytes"),
            ("--max-t", "max-t"),
            ("--config", "config"),
            ("--ram", "ram"),
            ("--scratch", "scratch"),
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
    let _memory_config = memory_config_from_values(&values, &bools)?;

    // Raw backend escape hatch: `zks run --elf ...`.
    if let Some(elf_path) = values.get("elf").cloned() {
        if !positionals.is_empty() {
            return Err(usage_fail(
                "use either --elf <guest.elf> or a bundle/script source, not both",
            ));
        }
        for disallowed in ["input-file", "seed-hex", "out", "image", "max-memory-bytes", "max-t"] {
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
        let vk = zks_sdk::keygen_from_elf(&elf, &params)?;
        let (output, exit_code) = zks_sdk::execute(&vk, &elf, &input)?;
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
    let (loaded, source_kind) = resolve_public_source(&root, source, values.get("image").map(String::as_str))?;
    let region_bytes = build_bound_region(&loaded, &input, &seed)?;
    let vk = zks_sdk::decode_vk(&loaded.bundle.vk)
        .map_err(|e| fail(format!("bundle vk.bin is invalid: {e}")))?;
    let explicit_budget = match values.get("max-memory-bytes") {
        Some(v) => Some(v.parse::<u64>().map_err(|_| usage_fail("invalid --max-memory-bytes"))?),
        None => None,
    };
    let max_t = match values.get("max-t") {
        Some(v) => Some(parse_positive_u64("max-t", v)?),
        None => None,
    };
    let required = explicit_budget.unwrap_or(DEFAULT_PROVER_MAX_MEMORY_BYTES);
    let manager_on = zks_sdk::hostmem::is_enabled();
    if manager_on {
        preflight_host_memory(vk.abi.ram_log_words, required)?;
    } else if let Some(avail) = host_available_memory() {
        if avail < required {
            return Err(fail(format!(
                "host memory insufficient: available {} < required {}; not starting (see `zks doctor`, free memory, or pass --max-memory-bytes <n>)",
                gib(avail), gib(required)
            )));
        }
    }

    let (instance, proof_blob) = if manager_on {
        zks_sdk::prove_with_limits(
            &vk,
            &loaded.bundle.runtime_elf,
            &region_bytes,
            max_t,
            required,
        )?
    } else {
        match max_t {
            Some(cap) => {
                zks_sdk::prove_with_max_t(&vk, &loaded.bundle.runtime_elf, &region_bytes, cap)?
            }
            None => zks_sdk::prove(&vk, &loaded.bundle.runtime_elf, &region_bytes)?,
        }
    };
    zks_sdk::verify(&vk, &instance, &proof_blob)
        .map_err(|e| fail(format!("proof verification failed: {e}")))?;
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
        print!("{USAGE}");
        return Ok(());
    };
    match cmd.as_str() {
        "--help" | "-h" | "help" => {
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
    if MEMORY_STATS_FLAG.load(Ordering::Relaxed) || zks_sdk::hostmem::stats_requested() {
        eprintln!("{}", zks_sdk::hostmem::format_stats_line());
    }
    code
}
