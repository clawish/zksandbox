//! CLI integration tests: spawn the real `zks` binary and run the
//! keygen -> prove -> verify roundtrip on temp files (fib guest
//! ELF, test PCS profile), plus the reject and `run` paths.

mod common;

use std::path::PathBuf;
use std::process::{Command, Output};

use common::*;

/// Fibonacci by pairs (Python `fib_program`); output 13, exit 0,
/// for A=4, I=O=1 (output region at byte offsets 112/120).
fn fib_program() -> Vec<u32> {
    let mut p = vec![
        addi(1, 0, 1),
        slli(1, 1, 31),
        addi(3, 0, 1),
        addi(4, 0, 3),
        add(2, 2, 3),
        add(3, 3, 2),
        addi(4, 4, -1),
        bne(4, 0, -12),
        addi(5, 0, 8),
        sd(5, 1, 112),
        sd(3, 1, 120),
        addi(10, 0, 0),
    ];
    p.extend(halt());
    p
}

const TEXT: u64 = 0x1000_0000;

/// Minimal ELF64 with one R|X PT_LOAD code segment at `TEXT`
/// (simplified from the `zks-elf` tests' `make_elf`).
fn make_elf(instrs: &[u32]) -> Vec<u8> {
    let data: Vec<u8> = instrs.iter().flat_map(|w| w.to_le_bytes()).collect();
    let (ehsize, phsize) = (64u64, 56u64);
    let off = ehsize + phsize;
    let mut e = b"\x7fELF".to_vec();
    e.extend_from_slice(&[2, 1, 1, 0]);
    e.extend_from_slice(&[0u8; 8]);
    e.extend_from_slice(&2u16.to_le_bytes()); // ET_EXEC
    e.extend_from_slice(&243u16.to_le_bytes()); // EM_RISCV
    e.extend_from_slice(&1u32.to_le_bytes());
    e.extend_from_slice(&TEXT.to_le_bytes());
    e.extend_from_slice(&ehsize.to_le_bytes());
    e.extend_from_slice(&0u64.to_le_bytes());
    e.extend_from_slice(&0u32.to_le_bytes());
    e.extend_from_slice(&64u16.to_le_bytes());
    e.extend_from_slice(&56u16.to_le_bytes());
    e.extend_from_slice(&1u16.to_le_bytes());
    e.extend_from_slice(&64u16.to_le_bytes());
    e.extend_from_slice(&0u16.to_le_bytes());
    e.extend_from_slice(&0u16.to_le_bytes());
    e.extend_from_slice(&1u32.to_le_bytes()); // PT_LOAD
    e.extend_from_slice(&5u32.to_le_bytes()); // R|X
    e.extend_from_slice(&off.to_le_bytes());
    e.extend_from_slice(&TEXT.to_le_bytes());
    e.extend_from_slice(&TEXT.to_le_bytes());
    e.extend_from_slice(&(data.len() as u64).to_le_bytes());
    e.extend_from_slice(&(data.len() as u64).to_le_bytes());
    e.extend_from_slice(&8u64.to_le_bytes());
    e.extend_from_slice(&data);
    e
}

fn zks(args: &[&str]) -> Output {
    zks_env(args, &[])
}

fn zks_env(args: &[&str], envs: &[(&str, &str)]) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_zks"));
    cmd.args(args);
    for (k, v) in envs {
        cmd.env(k, v);
    }
    cmd.output().expect("spawn zks")
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn zks_in(cwd: &std::path::Path, args: &[&str], envs: &[(&str, &str)]) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_zks"));
    cmd.current_dir(cwd);
    cmd.args(args);
    for (k, v) in envs {
        cmd.env(k, v);
    }
    cmd.output().expect("spawn zks")
}

/// ABI flags matching the fib guest's layout (A=4, I=O=1).
const ABI: &[&str] = &[
    "--ram-log-words",
    "4",
    "--input-log-words",
    "1",
    "--output-log-words",
    "1",
    "--max-code-words",
    "256",
];

#[test]
fn keygen_prove_verify_roundtrip_and_run() {
    let dir: PathBuf = std::env::temp_dir().join(format!("zks-cli-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let elf = dir.join("fib.elf");
    let vk = dir.join("vk.bin");
    let proof = dir.join("proof.bin");
    let inst = dir.join("inst.bin");
    std::fs::write(&elf, make_elf(&fib_program())).expect("write elf");
    let (elf, vk, proof, inst) = (
        elf.to_str().unwrap(),
        vk.to_str().unwrap(),
        proof.to_str().unwrap(),
        inst.to_str().unwrap(),
    );

    // keygen (test PCS profile for speed).
    let mut args = vec!["keygen", "--elf", elf, "--out", vk, "--profile", "test"];
    args.extend(ABI);
    let out = zks(&args);
    assert!(out.status.success(), "keygen: {}", stdout(&out));
    assert!(stdout(&out).contains("vk_digest: "), "{}", stdout(&out));
    assert!(stdout(&out).contains("vk_bytes: "), "{}", stdout(&out));

    // prove.
    let out = zks(&[
        "prove",
        "--vk",
        vk,
        "--elf",
        elf,
        "--out",
        proof,
        "--instance",
        inst,
    ]);
    assert!(out.status.success(), "prove: {}", stdout(&out));
    let s = stdout(&out);
    assert!(s.contains("T: 64"), "{s}");
    assert!(s.contains("exit_code: 0"), "{s}");
    assert!(s.contains("output_len: 8"), "{s}");
    assert!(s.contains("proof_bytes: "), "{s}");

    // verify accepts.
    let out = zks(&["verify", "--vk", vk, "--instance", inst, "--proof", proof]);
    assert!(out.status.success(), "verify");
    assert_eq!(stdout(&out).trim(), "OK");

    // A flipped proof byte rejects with a nonzero exit.
    let mut bad = std::fs::read(proof).expect("read proof");
    let n = bad.len();
    bad[n - 1] ^= 1;
    std::fs::write(proof, &bad).expect("write bad proof");
    let out = zks(&["verify", "--vk", vk, "--instance", inst, "--proof", proof]);
    assert!(!out.status.success(), "tampered proof must reject");
    assert!(!out.stderr.is_empty(), "rejection must explain on stderr");

    // run executes only and reports exit code 0 + output 13.
    let mut args = vec!["run", "--elf", elf];
    args.extend(ABI);
    let out = zks(&args);
    assert!(out.status.success(), "run: {}", stdout(&out));
    let s = stdout(&out);
    assert!(s.contains("exit_code: 0"), "{s}");
    assert!(s.contains("output: 0d00000000000000"), "{s}");

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn help_and_usage_errors() {
    for args in [
        vec![],
        vec!["--help"],
        vec!["compile", "--help"],
        vec!["prerun", "--help"],
        vec!["keygen", "--help"],
        vec!["prove", "--help"],
        vec!["verify", "--help"],
        vec!["run", "--help"],
        vec!["doctor", "--help"],
        vec!["init", "--help"],
    ] {
        let out = zks(&args);
        assert!(out.status.success(), "{args:?}");
        assert!(stdout(&out).contains("Usage"), "{args:?}");
    }
    for flag in ["--version", "-V"] {
        let out = zks(&[flag]);
        assert!(out.status.success(), "{flag}: {}", String::from_utf8_lossy(&out.stderr));
        let so = stdout(&out);
        assert!(so.trim().starts_with("zks "), "{so}");
        assert!(so.contains(env!("CARGO_PKG_VERSION")), "{so}");
    }
    let help = stdout(&zks(&["--help"]));
    assert!(help.contains("zks compile"), "{help}");
    assert!(help.contains("zks prerun"), "{help}");
    assert!(help.contains("zks run"), "{help}");
    // `zks verify` is the single verify form; do not list it twice (public + raw).
    assert_eq!(help.matches("\n  zks verify ").count(), 1, "{help}");
    // Bare `zks` behaves like `zks --help`: usage on stdout, exit 0.
    let bare = zks(&[]);
    assert!(bare.status.success(), "{}", String::from_utf8_lossy(&bare.stderr));
    assert_eq!(stdout(&bare), help);
    let prerun_help = stdout(&zks(&["prerun", "--help"]));
    assert!(prerun_help.contains("PRERUN / NO PROOF") && prerun_help.contains("does not estimate"), "{prerun_help}");
    let run_help = stdout(&zks(&["run", "--help"]));
    assert!(run_help.contains("--max-t") && run_help.contains("--input-file"), "{run_help}");
    // Unknown command / missing required option: nonzero, on stderr.
    let out = zks(&["frobnicate"]);
    assert!(!out.status.success());
    let out = zks(&["verify", "--vk", "x"]);
    assert!(!out.status.success());
    // Missing file: nonzero.
    let out = zks(&["run", "--elf", "/nonexistent/zks-test.elf"]);
    assert!(!out.status.success());
}


fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..").canonicalize().unwrap()
}

#[test]
fn public_compile_prerun_and_suffix_errors() {
    let dir: PathBuf = std::env::temp_dir().join(format!("zks-cli-public-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let script_src = repo_root().join("vectors/string/string-ascii-hello/script.js");
    let script = script_src.to_str().unwrap();
    let bundle = dir.join("hello.zks");
    let bundle_s = bundle.to_str().unwrap();

    // compile default profile js-v1 -> deterministic .zks bundle.
    let out = zks(&["compile", script, "-o", bundle_s]);
    assert!(out.status.success(), "compile: {}{}", stdout(&out), String::from_utf8_lossy(&out.stderr));
    let so = stdout(&out);
    assert!(so.contains("compiled: "), "{so}");
    assert!(so.contains("image_id: "), "{so}");
    let bytes = std::fs::read(&bundle).expect("bundle");
    assert!(bytes.starts_with(b"ZKSBNDL\x01"), "bundle magic");
    // deterministic compile produces the same bundle bytes.
    let bundle2 = dir.join("hello2.zks");
    let out2 = zks(&["compile", script, "-o", bundle2.to_str().unwrap()]);
    assert!(out2.status.success(), "compile2: {}", String::from_utf8_lossy(&out2.stderr));
    assert_eq!(bytes, std::fs::read(&bundle2).expect("bundle2"), "bundle must be deterministic");

    // prerun bundle: real local execute/trace, prints banner, fields, exact padded T,
    // output bytes; no proof, seal, or receipt.
    let out = zks(&["prerun", bundle_s, "--input", "ignored-text"]);
    assert!(out.status.success(), "prerun: {}", String::from_utf8_lossy(&out.stderr));
    let so = stdout(&out);
    assert!(so.contains("PRERUN / NO PROOF — executed locally; no proof, seal, or receipt produced"), "{so}");
    assert!(so.contains("source: ") && so.contains("(bundle)"), "{so}");
    assert!(so.contains("image_id: "), "{so}");
    assert!(so.contains("status: OK"), "{so}");
    assert!(so.contains("exit_code: 0"), "{so}");
    let t_line = so.lines().find(|l| l.starts_with("T: ")).expect("prerun must print T");
    let t: u64 = t_line[3..].parse().expect("T must be an integer");
    assert!(t > 0 && t.is_power_of_two(), "padded T must be a power of two, got {t}");
    assert!(so.contains("output_len: 5"), "{so}");
    assert!(so.contains("output: 68656c6c6f"), "{so}");
    assert!(!so.contains("proof_bytes:"), "{so}");
    assert!(!so.contains("receipt:") && !so.contains("receipt_out:"), "{so}");

    // compile-on-demand script source also works with prerun and --input.
    let out = zks(&["prerun", script, "--input", "ignored-text"]);
    assert!(out.status.success(), "prerun script: {}", String::from_utf8_lossy(&out.stderr));
    let so = stdout(&out);
    assert!(so.contains("script (compiled on demand)"), "{so}");
    assert!(so.contains("output: 68656c6c6f"), "{so}");

    // run no longer accepts --no-prove/-n (usage error pointing at prerun).
    for flag in ["--no-prove", "-n"] {
        let receipt = dir.join("removed-flag-receipt.json");
        let out = zks(&["run", bundle_s, flag, "--out", receipt.to_str().unwrap()]);
        assert!(!out.status.success(), "run {flag} must be a usage error");
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(err.contains("prerun") && err.contains("removed"), "{err}");
        assert!(!receipt.exists(), "rejected run must not write a receipt");
    }

    // prerun rejects run-only options and writes nothing.
    let receipt = dir.join("prerun-receipt.json");
    for (flag, val) in [
        ("--out", receipt.to_str().unwrap()),
        ("--max-t", "64"),
        ("--max-memory-bytes", "1"),
    ] {
        let out = zks(&["prerun", bundle_s, flag, val]);
        assert!(!out.status.success(), "prerun {flag} must be rejected");
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(err.contains("not accepted by prerun"), "{err}");
        assert!(!receipt.exists(), "rejected prerun must not write a receipt");
    }

    // run --max-t: invalid values are usage errors and write nothing.
    for bad in ["0", "abc", "-1"] {
        let receipt = dir.join("bad-max-t-receipt.json");
        let out = zks(&["run", bundle_s, "--max-t", bad, "--out", receipt.to_str().unwrap()]);
        assert!(!out.status.success(), "--max-t {bad} must be rejected");
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(err.contains("invalid --max-t") && err.contains("positive integer"), "{err}");
        assert!(!receipt.exists(), "invalid --max-t must not write a receipt");
    }

    // run --max-t below actual padded T refuses after trace, before proving,
    // with the exact clear error and no receipt/out file.
    let cap_receipt = dir.join("max-t-refused.json");
    let below = (t - 1).to_string();
    let out = zks(&["run", bundle_s, "--max-t", &below, "--max-memory-bytes", "2147483648", "--out", cap_receipt.to_str().unwrap()]);
    assert!(!out.status.success(), "T > --max-t must refuse before proving");
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains(&format!(
            "error: padded trace length T={t} exceeds --max-t={below}; not proving"
        )),
        "{err}"
    );
    assert!(!cap_receipt.exists(), "refused run --max-t must not write a receipt");
    assert!(!stdout(&out).contains("receipt"), "refused run must not print a receipt");

    // run --max-t at actual T proves, verifies, and emits the canonical receipt.
    let cap_ok_receipt = dir.join("max-t-ok.json");
    let at = t.to_string();
    let out = zks(&["run", bundle_s, "--max-t", &at, "--max-memory-bytes", "2147483648", "--out", cap_ok_receipt.to_str().unwrap()]);
    assert!(
        out.status.success(),
        "run --max-t at actual T must succeed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let so = stdout(&out);
    assert!(so.contains(&format!("T: {t}")), "{so}");
    assert!(so.contains("verify: OK"), "{so}");
    assert!(so.contains("receipt_out: "), "{so}");
    assert!(cap_ok_receipt.is_file(), "successful run must write --out receipt");
    let receipt_json = std::fs::read_to_string(&cap_ok_receipt).expect("read receipt");
    assert!(receipt_json.contains("\"v\":2") || receipt_json.contains("\"v\": 2"), "{receipt_json}");

    // exactly one source: both bundle and script is an error.
    let out = zks(&["run", bundle_s, script]);
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("exactly one source"), "{err}");

    // invalid seed hex is a clear usage error.
    let out = zks(&["run", bundle_s, "--seed-hex", "abc"]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("64 hex"));

    // public run preflight refuses before starting when the required host
    // memory budget exceeds the host's available memory, with no receipt file.
    let budget_receipt = dir.join("budget-refused.json");
    let out = zks(&["run", bundle_s, "--max-memory-bytes", "999999999999999", "--out", budget_receipt.to_str().unwrap()]);
    assert!(!out.status.success(), "huge memory requirement must refuse before starting");
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("host memory insufficient"), "{err}");
    assert!(!budget_receipt.exists(), "refused run must not write a receipt");
    assert!(!stdout(&out).contains("image_id:"), "refused run must not start executing");

    // suffix/magic mismatches are rejected clearly (script named .zks; output named .json for bundle).
    let fake_zks = dir.join("not-a-bundle.zks");
    std::fs::write(&fake_zks, b"let x = 1;\n").unwrap();
    let out = zks(&["compile", fake_zks.to_str().unwrap(), "-o", dir.join("x.zks").to_str().unwrap()]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("suffix/magic mismatch"));
    let out = zks(&["compile", script, "-o", dir.join("bad.json").to_str().unwrap()]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("output suffix mismatch"));

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn prove_with_insufficient_host_memory_refuses_pre_proof_without_receipt() {
    let dir: PathBuf = std::env::temp_dir().join(format!("zks-cli-budget-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let elf = dir.join("fib.elf");
    let vk = dir.join("vk.bin");
    let proof = dir.join("proof.bin");
    std::fs::write(&elf, make_elf(&fib_program())).expect("write elf");
    let (elf, vk, proof) = (elf.to_str().unwrap(), vk.to_str().unwrap(), proof.to_str().unwrap());
    let mut args = vec!["keygen", "--elf", elf, "--out", vk, "--profile", "test"];
    args.extend(ABI);
    let out = zks(&args);
    assert!(out.status.success(), "keygen: {}", stdout(&out));
    let out = zks(&[
        "prove", "--vk", vk, "--elf", elf, "--out", proof,
        "--max-memory-bytes", "1",
    ]);
    assert!(!out.status.success(), "tiny budget must refuse before proof");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("out-of-model host failure"), "{stderr}");
    assert!(stderr.contains("no proof and no receipt produced"), "{stderr}");
    assert!(!std::path::Path::new(proof).exists(), "refused prove must not write proof");
    std::fs::remove_dir_all(&dir).ok();
}


#[test]
fn host_memory_manager_proof_identity_stats_doctor_and_pool_refusal() {
    let dir: PathBuf = std::env::temp_dir().join(format!(
        "zks-cli-hostmem-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let spill = dir.join("spill");
    let elf = dir.join("fib.elf");
    let vk = dir.join("vk.bin");
    let proof_off = dir.join("off.proof");
    let proof_on = dir.join("on.proof");
    let inst_on = dir.join("on.inst");
    std::fs::write(&elf, make_elf(&fib_program())).expect("write elf");
    let (elf, vk, off, on, inst) = (
        elf.to_str().unwrap(),
        vk.to_str().unwrap(),
        proof_off.to_str().unwrap(),
        proof_on.to_str().unwrap(),
        inst_on.to_str().unwrap(),
    );
    let mut args = vec!["keygen", "--elf", elf, "--out", vk, "--profile", "test"];
    args.extend(ABI);
    assert!(zks(&args).status.success(), "keygen");

    // Manager off (default) baseline proof.
    let out = zks(&["prove", "--vk", vk, "--elf", elf, "--out", off]);
    assert!(out.status.success(), "prove off: {}", String::from_utf8_lossy(&out.stderr));
    let off_bytes = std::fs::read(&proof_off).expect("off proof");

    // Manager on with a small spill threshold: proof bytes must be identical,
    // stats line reports file-backed traffic, scratch dir is empty afterward.
    let spill_s = spill.to_str().unwrap();
    let envs = [
        ("ZKS_HOST_MEMORY_MANAGER", "1"),
        ("ZKS_HOST_MEMORY_DIR", spill_s),
        ("ZKS_HOST_MEMORY_THRESHOLD_BYTES", "1024"),
        ("ZKS_HOST_MEMORY_STATS", "1"),
    ];
    let out = zks_env(
        &[
            "prove", "--vk", vk, "--elf", elf, "--out", on, "--instance", inst,
        ],
        &envs,
    );
    assert!(
        out.status.success(),
        "prove on: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(off_bytes, std::fs::read(&proof_on).expect("on proof"));
    assert!(zks(&["verify", "--vk", vk, "--instance", inst, "--proof", on])
        .status
        .success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("[host-memory] enabled=true"), "{err}");
    let allocs = err
        .split("file_allocs=")
        .nth(1)
        .and_then(|s| s.split_whitespace().next())
        .and_then(|s| s.parse::<u64>().ok())
        .expect("file_allocs in stats");
    assert!(allocs > 0, "manager should spill eligible allocations: {err}");
    assert!(err.contains("peak_live_bytes="), "{err}");
    assert_eq!(std::fs::read_dir(&spill).unwrap().count(), 0, "scratch files unlinked");

    // Doctor reports effective config/pool capacity and keeps PASS. Give a
    // budget larger than host RAM so the memory-fit check must use the
    // manager pool rather than RAM availability (and does not race with other
    // tests consuming host memory).
    let out = zks_env(
        &["doctor", "--max-memory-bytes", "1099511627776"],
        &envs,
    );
    assert!(out.status.success(), "doctor on: {}", String::from_utf8_lossy(&out.stderr));
    let so = stdout(&out);
    assert!(so.contains("host memory manager: ON"), "{so}");
    assert!(so.contains("pool_capacity_bytes="), "{so}");
    assert!(so.contains("memory fit: PASS (host memory pool capacity"), "{so}");
    assert!(so.contains("memory manager: PASS"), "{so}");

    // With the manager on, a cap below the required budget fails memory fit.
    let out = zks_env(
        &["doctor", "--max-memory-bytes", "2097152"],
        &[
            ("ZKS_HOST_MEMORY_MANAGER", "1"),
            ("ZKS_HOST_MEMORY_DIR", spill_s),
            ("ZKS_HOST_MEMORY_CAP_BYTES", "1048576"),
        ],
    );
    assert!(!out.status.success(), "capped doctor must fail");
    let so = stdout(&out);
    assert!(so.contains("memory fit: FAIL (host memory pool capacity"), "{so}");

    // Pool cap refusal is an out-of-model host failure with no proof file.
    let capped = dir.join("capped.proof");
    let out = zks_env(
        &[
            "prove",
            "--vk",
            vk,
            "--elf",
            elf,
            "--out",
            capped.to_str().unwrap(),
        ],
        &[
            ("ZKS_HOST_MEMORY_MANAGER", "1"),
            ("ZKS_HOST_MEMORY_DIR", spill_s),
            ("ZKS_HOST_MEMORY_CAP_BYTES", "1048576"),
        ],
    );
    assert!(!out.status.success(), "pool cap must refuse");
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("out-of-model host failure"), "{err}");
    assert!(err.contains("no proof and no receipt produced"), "{err}");
    assert!(!capped.exists(), "refused proof must not be written");

    std::fs::remove_dir_all(&dir).ok();
}


#[test]
fn memory_config_precedence_init_sizes_and_malformed() {
    let base: PathBuf = std::env::temp_dir().join(format!(
        "zks-cli-f48a-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&base);
    let home = base.join("home");
    let proj = base.join("proj");
    let sub = proj.join("sub");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&sub).unwrap();
    let repo = repo_root();
    let home_s = home.to_str().unwrap().to_string();
    let repo_s = repo.to_str().unwrap().to_string();
    let envs = [("HOME", home_s.as_str()), ("ZKS_ROOT", repo_s.as_str())];

    // Zero config: defaults work silently, no init needed.
    let out = zks_in(&sub, &["doctor"], &envs);
    assert!(out.status.success(), "doctor zero-config: {}", String::from_utf8_lossy(&out.stderr));
    let so = stdout(&out);
    assert!(so.contains("ram=1.00 GiB (1073741824 bytes, source=default)"), "{so}");
    assert!(so.contains("scratch=2.00 GiB (2147483648 bytes, source=default)"), "{so}");
    assert!(so.contains(&format!("scratch_dir={} (source=default)", home.join(".zksandbox/tmp").display())), "{so}");

    // User config.
    std::fs::create_dir_all(home.join(".zksandbox")).unwrap();
    let user_cfg = home.join(".zksandbox/config.toml");
    std::fs::write(
        &user_cfg,
        format!(
            "[memory]\nram = \"512m\"\nscratch = \"1g\"\nscratch_dir = \"{}\"\n",
            home.join("user-scratch").display()
        ),
    )
    .unwrap();
    let out = zks_in(&sub, &["doctor"], &envs);
    assert!(out.status.success(), "doctor user: {}", String::from_utf8_lossy(&out.stderr));
    let so = stdout(&out);
    assert!(so.contains("ram=512.00 MiB (536870912 bytes, source=file "), "{so}");
    assert!(so.contains("scratch=1.00 GiB (1073741824 bytes, source=file "), "{so}");
    assert!(so.contains(&format!("scratch_dir={} (source=file ", home.join("user-scratch").display())), "{so}");

    // Project config wins over user config (nearest ancestor of cwd).
    std::fs::create_dir_all(proj.join(".zksandbox")).unwrap();
    let project_cfg = proj.join(".zksandbox/config.toml");
    std::fs::write(&project_cfg, "[memory]\nram = \"768m\"\n").unwrap();
    let out = zks_in(&sub, &["doctor"], &envs);
    assert!(out.status.success(), "doctor project: {}", String::from_utf8_lossy(&out.stderr));
    let so = stdout(&out);
    assert!(so.contains("ram=768.00 MiB (805306368 bytes, source=file "), "{so}");
    assert!(so.contains("scratch=2.00 GiB (2147483648 bytes, source=default)"), "{so}");

    // Explicit --config wins over project, and --ram/--scratch override it.
    let explicit_cfg = base.join("explicit.toml");
    std::fs::write(&explicit_cfg, "[memory]\nram = \"256m\"\nscratch = \"64m\"\n").unwrap();
    let out = zks_in(
        &sub,
        &[
            "doctor",
            "--config",
            explicit_cfg.to_str().unwrap(),
            "--ram",
            "128m",
            "--scratch",
            "0",
        ],
        &envs,
    );
    assert!(out.status.success(), "doctor explicit: {}", String::from_utf8_lossy(&out.stderr));
    let so = stdout(&out);
    assert!(so.contains("ram=128.00 MiB (134217728 bytes, source=flag --ram)"), "{so}");
    assert!(so.contains("scratch=0 B (0 bytes, source=flag --scratch)"), "{so}");

    // Malformed config files and bad flag sizes fail clearly.
    for (name, body, needle) in [
        ("bad-size", "[memory]\nram = \"1x\"\n", "invalid config"),
        ("bad-key", "[memory]\nrams = \"1g\"\n", "unknown key"),
        ("bad-ram0", "[memory]\nram = \"0\"\n", "ram must be greater than 0"),
        ("bad-syntax", "[memory]\nram = 1g\n", "expected a quoted string"),
        ("bad-section", "[image]\nram = \"1g\"\n", "unsupported section"),
    ] {
        let p = base.join(format!("{name}.toml"));
        std::fs::write(&p, body).unwrap();
        let out = zks_in(&base, &["doctor", "--config", p.to_str().unwrap()], &envs);
        assert!(!out.status.success(), "{name} must fail");
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(err.contains(needle), "{name}: {err}");
    }
    let out = zks_in(&base, &["doctor", "--ram", "1x"], &envs);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("invalid --ram"));
    let out = zks_in(&base, &["doctor", "--config", base.join("missing.toml").to_str().unwrap()], &envs);
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("cannot read --config"), "{err}");

    // zks init writes the template, refuses overwrite; --global targets HOME.
    let init_cwd = base.join("init-cwd");
    std::fs::create_dir_all(&init_cwd).unwrap();
    let out = zks_in(&init_cwd, &["init"], &envs);
    assert!(out.status.success(), "init: {}", String::from_utf8_lossy(&out.stderr));
    let written = init_cwd.join(".zksandbox/config.toml");
    let template = std::fs::read_to_string(&written).expect("template written");
    assert!(template.contains("[memory]") && template.contains("ram = \"1g\""), "{template}");
    assert!(template.contains("scratch = \"2g\"") && template.contains("scratch_dir = \"~/.zksandbox/tmp\""), "{template}");
    let out = zks_in(&init_cwd, &["init"], &envs);
    assert!(!out.status.success(), "init must not overwrite");
    assert!(std::fs::read_to_string(&written).unwrap() == template);
    // Template is valid and resolves to the documented defaults.
    let out = zks_in(&init_cwd, &["doctor"], &envs);
    assert!(out.status.success(), "doctor after init: {}", String::from_utf8_lossy(&out.stderr));
    let so = stdout(&out);
    assert!(so.contains("ram=1.00 GiB (1073741824 bytes, source=default)"), "{so}");

    let global_cwd = base.join("global-cwd");
    let home_global = base.join("home-global");
    std::fs::create_dir_all(&global_cwd).unwrap();
    std::fs::create_dir_all(&home_global).unwrap();
    let home_global_s = home_global.to_str().unwrap().to_string();
    let global_envs = [("HOME", home_global_s.as_str()), ("ZKS_ROOT", repo_s.as_str())];
    let out = zks_in(&global_cwd, &["init", "--global"], &global_envs);
    assert!(out.status.success(), "init global: {}", String::from_utf8_lossy(&out.stderr));
    assert!(home_global.join(".zksandbox/config.toml").is_file());

    let _ = std::fs::remove_dir_all(&base);
}
