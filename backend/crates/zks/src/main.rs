//! `zks` — the zksandbox host CLI: `keygen`, `prove`, `verify`
//! and `run` over `zks-sdk`. Argument parsing is hand-rolled (no CLI
//! dependency): every flag is `--name value`; `--help` works at every
//! level. Errors go to stderr with a nonzero exit code (1 for a
//! failure/rejection, 2 for a usage error).

mod bundle;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::sync::atomic::{AtomicU64, Ordering};

use sha2::{Digest, Sha384};

use zks_sdk::{
    AbiParams, Hasher, PcsMode, PcsProfile, SdkParams, decode_instance, decode_vk, encode_instance,
    encode_vk,
};

const USAGE: &str = "\
zks — zksandbox backend host tool (RV64IM/c6)

Usage:
  zks keygen --elf <path> --out <vk.bin> [keygen options]
  zks prove  --vk <vk.bin> --elf <path> --out <proof.bin> [--input <file.bin>] [--instance <inst.bin>]
  zks verify --vk <vk.bin> --instance <inst.bin> --proof <proof.bin>
  zks run    --elf <path> [--input <file.bin>] [abi options]
  zks --help

Run `zks <command> --help` for a command's options.
";

const KEYGEN_USAGE: &str = "\
zks keygen — generate a verifying key from a guest ELF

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
zks prove — execute a guest ELF and prove the execution

Usage: zks prove --vk <vk.bin> --elf <path> --out <proof.bin> [options]

Options:
  --vk <vk.bin>             verifying key from `zks keygen` (required)
  --elf <path>              guest ELF64 image the vk was made from (required)
  --out <proof.bin>         proof output file (required)
  --input <file.bin>        public input bytes (default: empty)
  --instance <inst.bin>     public-instance output file (default: print fields only)
  --max-memory-bytes <n>    host prover memory budget (out-of-model refusal before proof)
  --help                    show this help
";

const VERIFY_USAGE: &str = "\
zks verify — verify a proof

Usage: zks verify --vk <vk.bin> --instance <inst.bin> --proof <proof.bin>

Options:
  --vk <vk.bin>             verifying key (required)
  --instance <inst.bin>     public instance (required)
  --proof <proof.bin>       proof blob (required)
  --help                    show this help

Prints OK and exits 0 on accept; exits nonzero on reject.
";

const RUN_USAGE: &str = "\
zks run — execute a guest ELF without proving

Usage: zks run --elf <path> [options]

Options:
  --elf <path>              guest ELF64 image (required)
  --input <file.bin>        public input bytes (default: empty)
  --hash <name>             hash profile: sha256 (default) | sha3-256 | sha384
  --ram-log-words <n>       A: RAM has 2^A words (default 20)
  --input-log-words <n>     I: input region has 2^I words (default 12)
  --output-log-words <n>    O: output region has 2^O words (default 8)
  --max-code-words <n>      maximum instruction words (default 1048576)
  --help                    show this help

The ABI options must match the layout the guest was built for, as in
`zks keygen`; they select the memory map the ELF is loaded under.
Prints the exit code and the output as hex.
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
    max_script_bytes: u64,
    max_memory_bytes: u64,
    run_memory_limit: u64,
}

#[derive(Clone, Copy, Debug)]
struct ProfileInfo {
    max_script_bytes: u64,
    max_memory_bytes: u64,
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
    let max_memory_bytes = limits
        .get("max_image_memory_bytes")
        .and_then(|v| v.as_u64())
        .ok_or_else(|| fail(format!("image profile {profile:?} manifest has no max_image_memory_bytes")))?;
    Ok(ProfileInfo {
        max_script_bytes,
        max_memory_bytes,
    })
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
    let max_script_bytes = limits
        .get("max_script_bytes")
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    let run_memory_limit = max_memory_bytes.min(DEFAULT_RUN_MEMORY_LIMIT);
    Ok(LoadedBundle {
        bundle: b,
        image_id,
        max_script_bytes,
        max_memory_bytes,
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
    let elf = read_file(&elf_path)?;
    let vk = zks_sdk::keygen_from_elf(&elf, &params)?;
    let blob = encode_vk(&vk);
    let digest = vk.digest();
    write_file(&out_path, &blob)?;
    println!("vk_digest: {}", hex(&digest));
    println!("vk_bytes: {}", blob.len());
    Ok(())
}

fn cmd_prove(args: &[String]) -> CliResult<()> {
    let flags = Flags::parse(
        args,
        &["vk", "elf", "out", "input", "instance", "max-memory-bytes"],
    )?;
    if flags.help {
        print!("{PROVE_USAGE}");
        return Ok(());
    }
    let vk_path = flags.required("vk")?.to_string();
    let elf_path = flags.required("elf")?.to_string();
    let out_path = flags.required("out")?.to_string();
    let vk = decode_vk(&read_file(&vk_path)?).map_err(zks_sdk::SdkError::from)?;
    let elf = read_file(&elf_path)?;
    let input = match flags.get("input") {
        Some(p) => read_file(p)?,
        None => Vec::new(),
    };
    let (instance, proof_blob) = match flags.get("max-memory-bytes") {
        Some(v) => {
            let max_memory_bytes: u64 = v.parse().map_err(|_| usage_fail("invalid --max-memory-bytes"))?;
            zks_sdk::prove_with_budget(&vk, &elf, &input, max_memory_bytes)?
        }
        None => zks_sdk::prove(&vk, &elf, &input)?,
    };
    write_file(&out_path, &proof_blob)?;
    if let Some(inst_path) = flags.get("instance") {
        write_file(inst_path, &encode_instance(&instance))?;
    }
    println!("T: {}", instance.t);
    println!("exit_code: {}", instance.exit_code);
    println!("input_len: {}", instance.input.len());
    println!("output_len: {}", instance.output.len());
    println!("proof_bytes: {}", proof_blob.len());
    if flags.get("instance").is_none() {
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
    let vk = decode_vk(&read_file(flags.required("vk")?)?).map_err(zks_sdk::SdkError::from)?;
    let instance = decode_instance(&read_file(flags.required("instance")?)?)
        .map_err(zks_sdk::SdkError::from)?;
    let proof_blob = read_file(flags.required("proof")?)?;
    zks_sdk::verify(&vk, &instance, &proof_blob)?;
    println!("OK");
    Ok(())
}

fn cmd_run(args: &[String]) -> CliResult<()> {
    let flags = Flags::parse(
        args,
        &[
            "elf",
            "input",
            "hash",
            "ram-log-words",
            "input-log-words",
            "output-log-words",
            "max-code-words",
        ],
    )?;
    if flags.help {
        print!("{RUN_USAGE}");
        return Ok(());
    }
    let elf = read_file(flags.required("elf")?)?;
    let input = match flags.get("input") {
        Some(p) => read_file(p)?,
        None => Vec::new(),
    };
    // Execution runs the program bound in a vk; keygen under the
    // requested ABI parameters is how the ELF gets loaded (§14.2).
    // The PCS fields are irrelevant without proving.
    let params = SdkParams::default().with_abi(abi_params(&flags)?);
    let vk = zks_sdk::keygen_from_elf(&elf, &params)?;
    let (output, exit_code) = zks_sdk::execute(&vk, &elf, &input)?;
    println!("exit_code: {exit_code}");
    println!("output_len: {}", output.len());
    println!("output: {}", hex(&output));
    Ok(())
}

fn dispatch(args: &[String]) -> CliResult<()> {
    let Some(cmd) = args.first() else {
        return Err(usage_fail("missing command"));
    };
    match cmd.as_str() {
        "--help" | "-h" | "help" => {
            print!("{USAGE}");
            Ok(())
        }
        "compile" => cmd_compile(&args[1..]),
        "keygen" => cmd_keygen(&args[1..]),
        "prove" => cmd_prove(&args[1..]),
        "verify" => cmd_verify(&args[1..]),
        "run" => cmd_run(&args[1..]),
        other => Err(usage_fail(format!("unknown command {other:?}"))),
    }
}

#[global_allocator]
static ALLOC: zks_sdk::memtrace::CountingAlloc = zks_sdk::memtrace::CountingAlloc;

fn main() -> ExitCode {
    zks_sdk::memtrace::CountingAlloc::enable_from_env();
    let args: Vec<String> = std::env::args().skip(1).collect();
    match dispatch(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(f) => {
            eprintln!("error: {}", f.message);
            if f.code == 2 {
                eprint!("{USAGE}");
            }
            ExitCode::from(f.code)
        }
    }
}
