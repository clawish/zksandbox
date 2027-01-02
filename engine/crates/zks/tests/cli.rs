//! CLI integration tests: spawn the real `zks` binary and run the
//! keygen -> prove -> verify roundtrip on temp files (fib guest
//! ELF, test PCS profile), plus the reject and `run` paths.

mod common;

use std::path::PathBuf;
use std::process::{Command, Output};

use sha2::{Digest, Sha256, Sha384};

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
    if !envs.iter().any(|(k, _)| *k == "HOME") {
        let home = std::env::temp_dir().join(format!("zks-cli-home-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&home);
        cmd.env("HOME", home);
    }
    for (k, v) in envs {
        cmd.env(k, v);
    }
    cmd.output().expect("spawn zks")
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn encode_test_bundle(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = b"ZKSBNDL\x01".to_vec();
    out.extend_from_slice(&(entries.len() as u16).to_be_bytes());
    for (name, data) in entries {
        out.extend_from_slice(&(name.len() as u16).to_be_bytes());
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(&(data.len() as u64).to_be_bytes());
        out.extend_from_slice(data);
    }
    out
}

fn test_bundle_entries() -> Vec<(&'static str, Vec<u8>)> {
    vec![
        ("runtime.elf", b"\x7fELF-fake".to_vec()),
        ("manifest.json", b"{\"v\":1}".to_vec()),
        ("vk.bin", b"ZKSV\x01fake".to_vec()),
        ("artifact.bin", b"ZKSBART\x01fake".to_vec()),
    ]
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
    assert!(help.starts_with(&format!("zks {}\n", env!("CARGO_PKG_VERSION"))), "{help}");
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
    let out = zks(&["run", bundle_s, "--max-t", &below, "--out", cap_receipt.to_str().unwrap()]);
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
    let out = zks(&["run", bundle_s, "--max-t", &at, "--out", cap_ok_receipt.to_str().unwrap()]);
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
fn prove_with_invalid_tmpfs_scratch_dir_refuses_without_proof() {
    let shm = std::path::Path::new("/dev/shm");
    if !shm.is_dir() {
        return;
    }
    let dir: PathBuf = std::env::temp_dir().join(format!("zks-cli-budget-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let elf = dir.join("fib.elf");
    let vk = dir.join("vk.bin");
    let proof = dir.join("proof.bin");
    let cfg = dir.join("config.toml");
    std::fs::write(&elf, make_elf(&fib_program())).expect("write elf");
    let tmpfs_dir = shm.join(format!("zks-cli-tmpfs-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmpfs_dir);
    std::fs::write(
        &cfg,
        format!(
            "[memory]\nram = \"1g\"\nscratch = \"1g\"\nscratch_dir = \"{}\"\n",
            tmpfs_dir.display()
        ),
    )
    .expect("write config");
    let (elf, vk, proof, cfg) = (
        elf.to_str().unwrap(),
        vk.to_str().unwrap(),
        proof.to_str().unwrap(),
        cfg.to_str().unwrap(),
    );
    let mut args = vec!["keygen", "--elf", elf, "--out", vk, "--profile", "test"];
    args.extend(ABI);
    let out = zks(&args);
    assert!(out.status.success(), "keygen: {}", stdout(&out));
    let out = zks(&[
        "prove", "--vk", vk, "--elf", elf, "--out", proof, "--config", cfg,
    ]);
    assert!(!out.status.success(), "tmpfs scratch dir must refuse");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("out-of-model host failure"), "{stderr}");
    assert!(stderr.contains("tmpfs"), "{stderr}");
    assert!(stderr.contains("no proof and no receipt produced"), "{stderr}");
    assert!(!std::path::Path::new(proof).exists(), "refused prove must not write proof");
    let _ = std::fs::remove_dir_all(&tmpfs_dir);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn prove_with_too_small_pool_refuses_cleanly_before_proof() {
    let dir: PathBuf = std::env::temp_dir().join(format!("zks-cli-pool-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let elf = dir.join("fib.elf");
    let vk = dir.join("vk.bin");
    let proof = dir.join("proof.bin");
    let receipt = dir.join("receipt.json");
    std::fs::write(&elf, make_elf(&fib_program())).expect("write elf");
    let (elf, vk, proof) = (elf.to_str().unwrap(), vk.to_str().unwrap(), proof.to_str().unwrap());
    let mut args = vec!["keygen", "--elf", elf, "--out", vk, "--profile", "test"];
    args.extend(ABI);
    assert!(zks(&args).status.success(), "keygen");

    // Raw prove with a pool far below the A=4/T=64 estimate (~256 MiB) refuses
    // after tracing and before proving, with no proof file.
    let out = zks(&[
        "prove", "--vk", vk, "--elf", elf, "--out", proof,
        "--ram", "32m", "--scratch", "0",
    ]);
    assert!(!out.status.success(), "tiny pool must refuse before proof");
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("out-of-model host failure"), "{err}");
    assert!(err.contains("host memory pool too small"), "{err}");
    assert!(err.contains("no proof and no receipt produced"), "{err}");
    assert!(!std::path::Path::new(proof).exists(), "refused prove must not write proof");

    // The same pool admits a smaller A=4/T=64 only if capacity >= estimate;
    // public `run` with a tiny pool refuses before proving and writes no receipt.
    let bundle = repo_root().join("examples/echo");
    let out = zks(&[
        "run",
        bundle.join("script.js").to_str().unwrap(),
        "--input-file",
        bundle.join("input.txt").to_str().unwrap(),
        "--ram", "32m", "--scratch", "0",
        "--out", receipt.to_str().unwrap(),
    ]);
    assert!(!out.status.success(), "tiny pool run must refuse");
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("host memory pool too small") || err.contains("out-of-model host failure"), "{err}");
    assert!(!receipt.exists(), "refused run must not write a receipt");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn host_memory_config_proof_identity_stats_and_doctor() {
    let dir: PathBuf = std::env::temp_dir().join(format!(
        "zks-cli-hostmem-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let elf = dir.join("fib.elf");
    let vk = dir.join("vk.bin");
    let proof_a = dir.join("a.proof");
    let proof_b = dir.join("b.proof");
    let inst_b = dir.join("b.inst");
    std::fs::write(&elf, make_elf(&fib_program())).expect("write elf");
    let (elf, vk, a, b, inst) = (
        elf.to_str().unwrap(),
        vk.to_str().unwrap(),
        proof_a.to_str().unwrap(),
        proof_b.to_str().unwrap(),
        inst_b.to_str().unwrap(),
    );
    let mut args = vec!["keygen", "--elf", elf, "--out", vk, "--profile", "test"];
    args.extend(ABI);
    assert!(zks(&args).status.success(), "keygen");

    // Defaults (ram=1g, scratch=2g) prove and verify.
    let out = zks(&["prove", "--vk", vk, "--elf", elf, "--out", a]);
    assert!(out.status.success(), "prove defaults: {}", String::from_utf8_lossy(&out.stderr));
    let a_bytes = std::fs::read(&proof_a).expect("proof a");

    // Pure RAM (scratch=0) is byte-identical and reports live anon accounting.
    let out = zks(&[
        "prove", "--vk", vk, "--elf", elf, "--out", b, "--instance", inst,
        "--ram", "512m", "--scratch", "0", "--memory-stats",
    ]);
    assert!(out.status.success(), "prove pure RAM: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(a_bytes, std::fs::read(&proof_b).expect("proof b"));
    assert!(zks(&["verify", "--vk", vk, "--instance", inst, "--proof", b])
        .status
        .success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("[host-memory] ram_bytes=536870912 scratch_bytes=0"), "{err}");
    assert!(err.contains("pool_capacity_bytes=536870912"), "{err}");
    assert!(err.contains("anon_allocs=") && err.contains("anon_live_bytes="), "{err}");
    assert!(err.contains("anon_peak_live_bytes=") && err.contains("anon_failures="), "{err}");
    assert!(err.contains("budget_bytes=570425344"), "{err}");
    assert!(err.contains("accounted_bytes=") && err.contains("peak_accounted_bytes="), "{err}");
    assert!(
        !err.contains("file_allocs=")
            && !err.contains("ram_live_bytes=")
            && !err.contains(" live_bytes=")
            && !err.contains(" failures="),
        "no inert legacy counter tokens: {err}"
    );

    // Doctor reports effective config/source, scratch free/pool capacity and
    // live anonymous-mmap accounting.
    let out = zks(&[
        "doctor", "--ram", "512m", "--scratch", "1g",
    ]);
    assert!(
        out.status.success(),
        "doctor: {}{}",
        stdout(&out),
        String::from_utf8_lossy(&out.stderr)
    );
    let so = stdout(&out);
    assert!(so.contains("memory config: ram=512.00 MiB (536870912 bytes, source=flag --ram)"), "{so}");
    assert!(so.contains("memory config: scratch=1.00 GiB (1073741824 bytes, source=flag --scratch)"), "{so}");
    assert!(so.contains("memory config: scratch_dir=") && so.contains("source=default"), "{so}");
    assert!(so.contains("memory pool capacity: "), "{so}");
    assert!(so.contains("host memory manager: PASS"), "{so}");
    assert!(so.contains("pool_capacity_bytes=") && so.contains("anon_allocs=") && so.contains("anon_live_bytes="), "{so}");
    assert!(so.contains("anon_peak_live_bytes=") && so.contains("anon_failures="), "{so}");
    assert!(so.contains("budget_bytes=570425344"), "{so}");
    assert!(so.contains("accounted_bytes=") && so.contains("peak_accounted_bytes="), "{so}");
    assert!(
        !so.contains("file_allocs=")
            && !so.contains("ram_live_bytes=")
            && !so.contains("scratch_live_bytes=")
            && !so.contains(" live_bytes=")
            && !so.contains(" failures="),
        "no inert legacy counter tokens: {so}"
    );

    // A tmpfs scratch dir is refused clearly by doctor (nonzero, FAIL).
    let shm = std::path::Path::new("/dev/shm");
    if shm.is_dir() {
        let tmpfs_dir = shm.join(format!("zks-cli-tmpfs-doc-{}", std::process::id()));
        let cfg = dir.join("tmpfs.toml");
        std::fs::write(
            &cfg,
            format!(
                "[memory]\nram = \"1g\"\nscratch = \"1g\"\nscratch_dir = \"{}\"\n",
                tmpfs_dir.display()
            ),
        )
        .unwrap();
        let out = zks(&["doctor", "--config", cfg.to_str().unwrap()]);
        assert!(!out.status.success(), "tmpfs doctor must fail");
        let so = stdout(&out);
        assert!(so.contains("memory fit: FAIL") && so.contains("tmpfs"), "{so}");
        let _ = std::fs::remove_dir_all(&tmpfs_dir);
    }

    let _ = std::fs::remove_dir_all(&dir);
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
        ("bad-section", "[bogus]\nram = \"1g\"\n", "unsupported section"),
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


#[test]
fn f49_malformed_bundles_and_member_magics_reject_cleanly() {
    let dir: PathBuf = std::env::temp_dir().join(format!("zks-cli-f49b-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    // Raw framing malformations.
    let mut raw: Vec<(&str, Vec<u8>)> = vec![
        ("empty", Vec::new()),
        ("magic_only", b"ZKSBNDL\x01".to_vec()),
        ("count_zero", b"ZKSBNDL\x01\x00\x00".to_vec()),
        ("count_three", b"ZKSBNDL\x01\x00\x03".to_vec()),
        ("bad_magic", b"NOTBNDL!\x01\x00\x00".to_vec()),
    ];
    let base = encode_test_bundle(&[
        ("runtime.elf", b"\x7fELF-fake"),
        ("manifest.json", b"{}"),
        ("vk.bin", b"ZKSV\x01fake"),
        ("artifact.bin", b"ZKSBART\x01fake"),
    ]);
    let mut trailing = base.clone();
    trailing.push(0);
    raw.push(("trailing", trailing));
    let mut huge = base.clone();
    // Last entry length field: replace with u64::MAX.
    let n = huge.len();
    huge[n - 16..n - 8].copy_from_slice(&u64::MAX.to_be_bytes());
    raw.push(("huge_len", huge));

    // Member-level malformations (framing/member magic).
    let mut bad_manifest = test_bundle_entries();
    bad_manifest[1].1 = b"not-an-object".to_vec();
    raw.push(("json_member_not_object", encode_test_bundle(&bad_manifest.iter().map(|(a, b)| (*a, b.as_slice())).collect::<Vec<_>>())));
    let mut bad_runtime = test_bundle_entries();
    bad_runtime[0].1 = b"NOPE".to_vec();
    raw.push(("runtime_bad_magic", encode_test_bundle(&bad_runtime.iter().map(|(a, b)| (*a, b.as_slice())).collect::<Vec<_>>())));
    let mut bad_vk = test_bundle_entries();
    bad_vk[2].1 = b"NOPE".to_vec();
    raw.push(("vk_bad_magic", encode_test_bundle(&bad_vk.iter().map(|(a, b)| (*a, b.as_slice())).collect::<Vec<_>>())));
    let mut bad_art = test_bundle_entries();
    bad_art[3].1 = b"NOPE".to_vec();
    raw.push(("artifact_bad_magic", encode_test_bundle(&bad_art.iter().map(|(a, b)| (*a, b.as_slice())).collect::<Vec<_>>())));
    let mut bad_name = test_bundle_entries();
    bad_name[1].0 = "manifest.js";
    raw.push(("wrong_entry_name", encode_test_bundle(&bad_name.iter().map(|(a, b)| (*a, b.as_slice())).collect::<Vec<_>>())));
    // Valid member magics but manifest lacks backend -> validate_bundle reject.
    let minimal = encode_test_bundle(&[
        ("runtime.elf", b"\x7fELF-fake"),
        ("manifest.json", b"{}"),
        ("vk.bin", b"ZKSV\x01fake"),
        ("artifact.bin", b"ZKSBART\x01fake"),
    ]);
    raw.push(("empty_manifest_object", minimal));

    for (i, (name, bytes)) in raw.iter().enumerate() {
        let path = dir.join(format!("case-{name}-{i}.zks"));
        let proof = dir.join(format!("case-{name}-{i}.proof"));
        std::fs::write(&path, bytes).unwrap();
        let out = zks(&[
            "prove",
            path.to_str().unwrap(),
            "--out",
            proof.to_str().unwrap(),
        ]);
        assert!(!out.status.success(), "malformed bundle {name} must reject");
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(err.contains("error:"), "{name}: {err}");
        assert!(!proof.exists(), "{name}: refused bundle must not write proof");
        assert!(stdout(&out).is_empty(), "{name}: no proof summary");
    }
    let _ = std::fs::remove_dir_all(&dir);
}


fn f47_sha256(bytes: &[u8]) -> String {
    let d = Sha256::digest(bytes);
    d.iter().map(|b| format!("{b:02x}")).collect()
}

fn f47_sha384(bytes: &[u8]) -> String {
    let d = Sha384::digest(bytes);
    d.iter().map(|b| format!("{b:02x}")).collect()
}

fn f47_encode_sorted_entries(entries: &std::collections::BTreeMap<String, Vec<u8>>) -> Vec<u8> {
    let mut out = b"ZKSIMG01".to_vec();
    out.extend_from_slice(&(entries.len() as u32).to_be_bytes());
    for (name, data) in entries {
        out.extend_from_slice(&(name.len() as u16).to_be_bytes());
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(&(data.len() as u64).to_be_bytes());
        out.extend_from_slice(data);
    }
    out
}

/// Create a local fake index + fake image bundle (using the real v01 A=20
/// fixture as the fixed build output of a fake recipe). No network involved.
fn f47_fake_index_and_bundle(dir: &std::path::Path, tag: &str) -> (PathBuf, PathBuf) {
    let manifest = f49_fixture("v01/manifest.json");
    let artifact = f49_fixture("v01/artifact.bin");
    let elf = f49_artifact_payload(&artifact);
    let manifest_json: serde_json::Value = serde_json::from_slice(&manifest).unwrap();
    let vk_hex = manifest_json["backend"]["verifying_key"].as_str().unwrap();
    let vk = zkvm_receipt::hash::hex_decode(vk_hex).unwrap();
    let image_id = f47_sha384(&[b"zksandbox/image/v1\x00".as_slice(), &manifest].concat());
    let artifact_hash = f47_sha384(&[b"zksandbox/artifact/v1\x00".as_slice(), &artifact].concat());
    let mut entries = std::collections::BTreeMap::new();
    entries.insert("manifest.json".into(), manifest.clone());
    entries.insert("vk.bin".into(), vk.clone());
    entries.insert("runtime.elf".into(), elf.clone());
    entries.insert("artifact.bin".into(), artifact.clone());
    let build_sh = format!(
        "#!/usr/bin/env bash\nset -euo pipefail\nDIR=\"$(cd \"$(dirname \"$0\")\" && pwd)\"\nOUT=\"$1\"\nmkdir -p \"$OUT\"\ncp \"$DIR/manifest.json\" \"$OUT/manifest.json\"\ncp \"$DIR/vk.bin\" \"$OUT/vk.bin\"\ncp \"$DIR/runtime.elf\" \"$OUT/runtime.elf\"\ncp \"$DIR/artifact.bin\" \"$OUT/artifact.bin\"\n"
    );
    entries.insert("recipe/build.sh".into(), build_sh.into_bytes());
    entries.insert("recipe/manifest.json".into(), manifest.clone());
    entries.insert("recipe/vk.bin".into(), vk.clone());
    entries.insert("recipe/runtime.elf".into(), elf.clone());
    entries.insert("recipe/artifact.bin".into(), artifact.clone());

    let bundle = f47_encode_sorted_entries(&entries);
    let bundle_path = dir.join(format!("{tag}.zksimg"));
    std::fs::write(&bundle_path, &bundle).unwrap();
    let bundle_name = bundle_path.file_name().unwrap().to_str().unwrap();
    let doc = serde_json::json!({
        "schema": 1,
        "images": [{
            "image": "js-v1",
            "version": "js-v1@0.1.0",
            "tag": "image-js-v1-0.1.0",
            "image_id": image_id,
            "manifest_sha256": f47_sha256(&manifest),
            "elf_sha256": f47_sha256(&elf),
            "vk_sha256": f47_sha256(&vk),
            "artifact_hash": artifact_hash,
            "language": "js",
            "bundle_url": bundle_name,
            "bundle_sha256": f47_sha256(&bundle),
            "bundle_bytes": bundle.len(),
            "source_commit": "0".repeat(40),
            "date": "2026-12-24"
        }]
    });
    let index_path = dir.join("official-images.json");
    std::fs::write(&index_path, serde_json::to_string_pretty(&doc).unwrap()).unwrap();
    (index_path, bundle_path)
}

fn f49_fixture(name: &str) -> Vec<u8> {
    std::fs::read(repo_root().join("verifier/fixtures").join(name)).unwrap()
}

fn f49_artifact_payload(artifact: &[u8]) -> Vec<u8> {
    let meta_len = u16::from_be_bytes([artifact[10], artifact[11]]) as usize;
    artifact[12 + meta_len..].to_vec()
}

fn f49_manifest_field(manifest: &[u8], key: &str) -> String {
    let json = zkvm_receipt::canonical::parse_canonical(manifest).unwrap();
    let mut cur = &json;
    for part in key.split('.') {
        cur = cur.get(part).unwrap();
    }
    cur.as_str().unwrap().to_string()
}

fn f49_replace_manifest_field(manifest: &[u8], old: &str, new: &str) -> Vec<u8> {
    let text = String::from_utf8(manifest.to_vec()).unwrap();
    let pos = text.find(old).unwrap_or_else(|| panic!("missing {:?}", old));
    let mut out = text[..pos].to_string();
    out.push_str(new);
    out.push_str(&text[pos + old.len()..]);
    out.into_bytes()
}

/// Build a syntactically valid fixture bundle whose manifest has been mutated,
/// with the artifact meta image_id updated so validation reaches the manifest
/// schema/limits checks (rather than failing on the artifact image_id pairing).
fn f49_bundle_with_manifest(old_manifest: &[u8], new_manifest: &[u8]) -> Vec<u8> {
    let old_id = zkvm_receipt::hash::hex_encode(&zkvm_receipt::hash::image_id(old_manifest));
    let new_id = zkvm_receipt::hash::hex_encode(&zkvm_receipt::hash::image_id(new_manifest));
    let artifact = f49_fixture("v01/artifact.bin");
    let old_id_b = old_id.as_bytes();
    let new_id_b = new_id.as_bytes();
    let mut replaced = Vec::with_capacity(artifact.len());
    let mut pos = 0;
    let mut found = false;
    while pos < artifact.len() {
        if artifact[pos..].starts_with(old_id_b) {
            replaced.extend_from_slice(new_id_b);
            pos += old_id_b.len();
            found = true;
        } else {
            replaced.push(artifact[pos]);
            pos += 1;
        }
    }
    assert!(found, "fixture artifact meta has old image_id");
    let runtime = f49_artifact_payload(&replaced);
    let vk_hex = f49_manifest_field(new_manifest, "backend.verifying_key");
    let vk = zkvm_receipt::hash::hex_decode(&vk_hex).unwrap();
    encode_test_bundle(&[
        ("runtime.elf", &runtime),
        ("manifest.json", new_manifest),
        ("vk.bin", &vk),
        ("artifact.bin", &replaced),
    ])
}

#[test]
fn f49_bundle_manifest_schema_limits_and_input_boundary_are_enforced() {
    let dir: PathBuf = std::env::temp_dir().join(format!("zks-cli-f49c-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let manifest = f49_fixture("v01/manifest.json");

    // A valid fixture bundle still passes the strengthened validation.
    let valid_bundle = f49_bundle_with_manifest(&manifest, &manifest);
    let valid_path = dir.join("valid.zks");
    std::fs::write(&valid_path, &valid_bundle).unwrap();
    let out = zks(&["prerun", valid_path.to_str().unwrap()]);
    assert!(
        out.status.success(),
        "valid fixture bundle must prerun: {}{}",
        stdout(&out),
        String::from_utf8_lossy(&out.stderr)
    );

    // Malformed manifests that previously slipped through validation now
    // reject before execution/proving/receipt, with no output artifacts.
    let manifest_cases = [
        (
            "\"v\":1",
            "\"v\":2",
            "v must be 1",
        ),
        (
            "\"max_image_memory_bytes\":4194304",
            "\"max_image_memory_bytes\":0",
            "must be positive",
        ),
        (
            "\"max_call_depth\":1024",
            "\"max_call_depth\":4294967296",
            "max_call_depth exceeds u32",
        ),
        (
            "\"ram_log_words\":20",
            "\"ram_log_words\":21",
            "disagrees with vk A=20",
        ),
        (
            "\"output.write\"",
            "\"evil.write\"",
            "closed v1 slot table",
        ),
        (
            "\"precompiles\":[]",
            "\"precompiles\":[\"evil\"]",
            "allowed RV64IM menu",
        ),
        (
            "\"max_artifact_bytes\":16777216",
            "\"max_artifact_bytes\":1",
            "max_artifact_bytes",
        ),
    ];
    for (i, (old, new, needle)) in manifest_cases.iter().enumerate() {
        let mutated = f49_replace_manifest_field(&manifest, old, new);
        let bundle = f49_bundle_with_manifest(&manifest, &mutated);
        let bpath = dir.join(format!("bad-{i}.zks"));
        let proof = dir.join(format!("bad-{i}.proof"));
        std::fs::write(&bpath, &bundle).unwrap();
        let out = zks(&[
            "prove",
            bpath.to_str().unwrap(),
            "--out",
            proof.to_str().unwrap(),
        ]);
        assert!(!out.status.success(), "case {i} {needle} must reject");
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(err.contains(needle), "case {i}: expected {needle:?}, got {err}");
        assert!(!proof.exists(), "case {i}: refused bundle wrote proof");
    }

    // max_input_bytes is enforced at the public boundary (IO-B6) before trace/prove.
    let mutated = f49_replace_manifest_field(&manifest, "\"max_input_bytes\":16777216", "\"max_input_bytes\":4");
    let bundle = f49_bundle_with_manifest(&manifest, &mutated);
    let bpath = dir.join("small-input.zks");
    let input = dir.join("input.bin");
    let proof = dir.join("small-input.proof");
    let receipt = dir.join("small-input.receipt.json");
    std::fs::write(&bpath, &bundle).unwrap();
    std::fs::write(&input, b"hello").unwrap();
    let out = zks(&[
        "prove",
        bpath.to_str().unwrap(),
        "--input-file",
        input.to_str().unwrap(),
        "--out",
        proof.to_str().unwrap(),
    ]);
    assert!(!out.status.success(), "oversized input must reject");
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("IO-B6") && err.contains("max_input_bytes"), "{err}");
    assert!(!proof.exists());
    let out = zks(&[
        "run",
        bpath.to_str().unwrap(),
        "--input-file",
        input.to_str().unwrap(),
        "--out",
        receipt.to_str().unwrap(),
    ]);
    assert!(!out.status.success(), "oversized input run must reject");
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("IO-B6") && err.contains("max_input_bytes"), "{err}");
    assert!(!receipt.exists());

    let _ = std::fs::remove_dir_all(&dir);
}


#[test]
fn f47_image_commands_list_add_info_use_remove_fake_index() {
    let base: PathBuf = std::env::temp_dir().join(format!("zks-cli-f47b-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let home = base.join("home");
    let work = base.join("work");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&work).unwrap();
    let (index, _bundle) = f47_fake_index_and_bundle(&work, "fake-image");
    let index_s = index.to_str().unwrap().to_string();
    let home_s = home.to_str().unwrap().to_string();
    let envs = [("HOME", home_s.as_str())];

    // list works offline from the fake index before install.
    let out = zks_in(&work, &["image", "list", "--index", &index_s], &envs);
    assert!(out.status.success(), "list: {}", String::from_utf8_lossy(&out.stderr));
    let so = stdout(&out);
    assert!(so.contains("default: bundled js-v1"), "{so}");
    assert!(so.contains("js-v1@0.1.0"), "{so}");
    assert!(so.contains("language=js"), "{so}");
    assert!(so.contains("installed=no"), "{so}");
    assert!(so.contains("default=no"), "{so}");

    // add verifies hashes and installs under ~/.zksandbox/images/js-v1/0.1.0.
    let out = zks_in(&work, &["image", "add", "js-v1@0.1.0", "--index", &index_s], &envs);
    assert!(out.status.success(), "add: {}", String::from_utf8_lossy(&out.stderr));
    let so = stdout(&out);
    assert!(so.contains("installed: js-v1@0.1.0"), "{so}");
    let installed = home.join(".zksandbox/images/js-v1/0.1.0");
    assert!(installed.join("image.json").is_file());
    assert!(installed.join("recipe/build.sh").is_file());
    assert!(installed.join("manifest.json").is_file());

    // info inspects index + installed cache.
    let out = zks_in(&work, &["image", "info", "js-v1@0.1.0", "--index", &index_s], &envs);
    assert!(out.status.success(), "info: {}", String::from_utf8_lossy(&out.stderr));
    let so = stdout(&out);
    assert!(so.contains("image: js-v1"), "{so}");
    assert!(so.contains("version: js-v1@0.1.0"), "{so}");
    assert!(so.contains("image_id: "), "{so}");
    assert!(so.contains("installed: yes"), "{so}");
    assert!(so.contains("default: no"), "{so}");

    // use selects the installed image in user config [image] default.
    let out = zks_in(&work, &["image", "use", "js-v1@0.1.0"], &envs);
    assert!(out.status.success(), "use: {}", String::from_utf8_lossy(&out.stderr));
    assert!(stdout(&out).contains("default image: js-v1@0.1.0"));
    let cfg = home.join(".zksandbox/config.toml");
    let text = std::fs::read_to_string(&cfg).unwrap();
    assert!(text.contains("[image]") && text.contains("default = \"js-v1@0.1.0\""), "{text}");

    let out = zks_in(&work, &["image", "list", "--index", &index_s], &envs);
    let so = stdout(&out);
    assert!(so.contains("default: js-v1@0.1.0 (config)"), "{so}");
    assert!(so.contains("installed=yes"), "{so}");
    assert!(so.contains("default=yes"), "{so}");

    // Unknown image/version is a clear error.
    let out = zks_in(&work, &["image", "add", "js-v1@9.9.9", "--index", &index_s], &envs);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("unknown image/version"));

    // Bad bundle hash is refused with no install side effect.
    let bad_dir = base.join("badhash");
    let bad_home = base.join("bad-home");
    std::fs::create_dir_all(&bad_dir).unwrap();
    std::fs::create_dir_all(&bad_home).unwrap();
    let bad_home_s = bad_home.to_str().unwrap().to_string();
    let bad_envs = [("HOME", bad_home_s.as_str())];
    let (bad_index, _) = f47_fake_index_and_bundle(&bad_dir, "bad");
    let bad_text = std::fs::read_to_string(&bad_index).unwrap().replace(
        &f47_sha256(&std::fs::read(bad_dir.join("bad.zksimg")).unwrap()),
        &"0".repeat(64),
    );
    std::fs::write(&bad_index, bad_text).unwrap();
    let out = zks_in(&work, &["image", "add", "js-v1@0.1.0", "--index", bad_index.to_str().unwrap()], &bad_envs);
    assert!(!out.status.success(), "bad bundle hash must fail");
    assert!(String::from_utf8_lossy(&out.stderr).contains("sha256 mismatch"));
    assert!(!bad_home.join(".zksandbox/images/js-v1/0.1.0").exists());

    // Offline mode refuses an HTTP bundle but local fake list/info still work.
    let remote_dir = base.join("remote");
    std::fs::create_dir_all(&remote_dir).unwrap();
    let (remote_index, _) = f47_fake_index_and_bundle(&remote_dir, "remote");
    let txt = std::fs::read_to_string(&remote_index).unwrap().replace(
        "remote.zksimg",
        "https://example.invalid/remote.zksimg",
    );
    std::fs::write(&remote_index, txt).unwrap();
    let out = zks_in(&work, &["image", "list", "--index", remote_index.to_str().unwrap(), "--offline"], &envs);
    assert!(out.status.success());
    let offline_home = base.join("offline-home");
    std::fs::create_dir_all(&offline_home).unwrap();
    let offline_home_s = offline_home.to_str().unwrap().to_string();
    let offline_envs = [("HOME", offline_home_s.as_str())];
    let out = zks_in(&work, &["image", "add", "js-v1@0.1.0", "--index", remote_index.to_str().unwrap(), "--offline"], &offline_envs);
    assert!(!out.status.success(), "offline add must fail: {}{}", stdout(&out), String::from_utf8_lossy(&out.stderr));
    assert!(!offline_home.join(".zksandbox/images/js-v1/0.1.0").exists());
    assert!(String::from_utf8_lossy(&out.stderr).contains("offline"));

    // Corrupt cache: info fails, list reports corrupt, remove repairs/removes.
    std::fs::write(installed.join("manifest.json"), b"corrupted").unwrap();
    let out = zks_in(&work, &["image", "info", "js-v1@0.1.0", "--index", &index_s], &envs);
    assert!(!out.status.success(), "corrupt cache info must fail");
    let so = stdout(&out);
    assert!(so.contains("installed: corrupt"), "{so}");
    let out = zks_in(&work, &["image", "list", "--index", &index_s], &envs);
    assert!(stdout(&out).contains("installed=corrupt"));
    let out = zks_in(&work, &["image", "remove", "js-v1@0.1.0"], &envs);
    assert!(out.status.success(), "remove corrupt: {}", String::from_utf8_lossy(&out.stderr));
    assert!(!installed.exists());
    let out = zks_in(&work, &["image", "remove", "js-v1@0.1.0"], &envs);
    assert!(!out.status.success(), "removing absent image must fail");

    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn f47_fake_index_e2e_add_use_compile_prove_verify_remove() {
    let base: PathBuf = std::env::temp_dir().join(format!("zks-cli-f47e2e-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let home = base.join("home");
    let work = base.join("work");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&work).unwrap();
    let (index, _bundle) = f47_fake_index_and_bundle(&work, "fake-image");
    let index_s = index.to_str().unwrap().to_string();
    let home_s = home.to_str().unwrap().to_string();
    let repo_s = repo_root().to_str().unwrap().to_string();
    let envs = [
        ("HOME", home_s.as_str()),
        ("ZKS_ROOT", repo_s.as_str()),
        ("RAYON_NUM_THREADS", "1"),
        ("MALLOC_ARENA_MAX", "1"),
    ];
    let script = work.join("hello.js");
    std::fs::write(&script, "__call(\"output.write\", [\"hello\"]);\n").unwrap();

    // add + use fake official image from local index.
    let out = zks_in(&work, &["image", "add", "js-v1@0.1.0", "--index", &index_s], &envs);
    assert!(out.status.success(), "add: {}", String::from_utf8_lossy(&out.stderr));
    let out = zks_in(&work, &["image", "use", "js-v1@0.1.0"], &envs);
    assert!(out.status.success(), "use: {}", String::from_utf8_lossy(&out.stderr));

    // compile on demand with the installed default image (no --image flag).
    let bundle = work.join("hello.zks");
    let out = zks_in(
        &work,
        &["compile", "hello.js", "-o", bundle.to_str().unwrap()],
        &envs,
    );
    assert!(
        out.status.success(),
        "compile installed image: {}{}",
        stdout(&out),
        String::from_utf8_lossy(&out.stderr)
    );
    let so = stdout(&out);
    assert!(so.contains("profile: js-v1@0.1.0"), "{so}");
    assert!(
        so.contains("image_id: 54594194588dbd46f9c66cb831a8bc1d5cbf693efa09a0bb8d46450a91d39671d39f1e9dca94dc008d1beb125f7d36a4"),
        "{so}"
    );
    assert!(bundle.is_file());

    // explicit --image name@release also selects installed image.
    let bundle2 = work.join("hello2.zks");
    let out = zks_in(
        &work,
        &[
            "compile",
            "hello.js",
            "-o",
            bundle2.to_str().unwrap(),
            "--image",
            "js-v1@0.1.0",
        ],
        &envs,
    );
    assert!(out.status.success(), "explicit installed image: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(std::fs::read(&bundle).unwrap(), std::fs::read(&bundle2).unwrap());

    // prove + verify using the installed image's verified vk.
    let proof = work.join("hello.proof");
    let inst = work.join("hello.instance");
    let out = zks_in(
        &work,
        &[
            "prove",
            bundle.to_str().unwrap(),
            "--image",
            "js-v1@0.1.0",
            "--out",
            proof.to_str().unwrap(),
            "--instance",
            inst.to_str().unwrap(),
        ],
        &envs,
    );
    assert!(
        out.status.success(),
        "prove bundle: {}{}",
        stdout(&out),
        String::from_utf8_lossy(&out.stderr)
    );
    let vk = home.join(".zksandbox/images/js-v1/0.1.0/vk.bin");
    let out = zks_in(
        &work,
        &[
            "verify",
            "--vk",
            vk.to_str().unwrap(),
            "--instance",
            inst.to_str().unwrap(),
            "--proof",
            proof.to_str().unwrap(),
        ],
        &envs,
    );
    assert!(out.status.success(), "verify: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(stdout(&out).trim(), "OK");

    // run/prove script.js compile-on-demand also routes through selected image.
    let ondemand_receipt = work.join("ondemand.json");
    let out = zks_in(
        &work,
        &[
            "run",
            "hello.js",
            "--out",
            ondemand_receipt.to_str().unwrap(),
        ],
        &envs,
    );
    assert!(
        out.status.success(),
        "run script with selected image: {}{}",
        stdout(&out),
        String::from_utf8_lossy(&out.stderr)
    );
    let so = stdout(&out);
    assert!(so.contains("image_id: 54594194"), "{so}");
    assert!(so.contains("verify: OK"), "{so}");
    assert!(ondemand_receipt.is_file());

    // corrupt cache blocks compile with a clear error (no silent fallback).
    let installed = home.join(".zksandbox/images/js-v1/0.1.0");
    let saved = std::fs::read(installed.join("manifest.json")).unwrap();
    std::fs::write(installed.join("manifest.json"), b"corrupt").unwrap();
    let bad_bundle = work.join("should-not-exist.zks");
    let out = zks_in(
        &work,
        &["compile", "hello.js", "-o", bad_bundle.to_str().unwrap()],
        &envs,
    );
    assert!(!out.status.success(), "corrupt installed image must block compile");
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("corrupt installed image"), "{err}");
    assert!(!bad_bundle.exists());
    // `image add` repairs a corrupt installed cache.
    let out = zks_in(&work, &["image", "add", "js-v1@0.1.0", "--index", &index_s], &envs);
    assert!(out.status.success(), "repair add: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(std::fs::read(installed.join("manifest.json")).unwrap(), saved);

    // remove clears selection and installed bytes.
    let out = zks_in(&work, &["image", "remove", "js-v1@0.1.0"], &envs);
    assert!(out.status.success(), "remove: {}", String::from_utf8_lossy(&out.stderr));
    let so = stdout(&out);
    assert!(so.contains("removed: js-v1@0.1.0"), "{so}");
    assert!(so.contains("default image: bundled js-v1"), "{so}");
    assert!(!installed.exists());
    let cfg = std::fs::read_to_string(home.join(".zksandbox/config.toml")).unwrap();
    assert!(!cfg.contains("default = \"js-v1@0.1.0\""), "{cfg}");
    let out = zks_in(&work, &["image", "list", "--index", &index_s], &envs);
    let so = stdout(&out);
    assert!(so.contains("default: bundled js-v1"), "{so}");
    assert!(so.contains("installed=no"), "{so}");

    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn doctor_recommended_min_pool_warns_without_failing() {
    let base: PathBuf = std::env::temp_dir().join(format!(
        "zks-cli-f51-doctor-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&base);
    let home = base.join("home");
    let cwd = base.join("cwd");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&cwd).unwrap();
    let home_s = home.to_str().unwrap().to_string();
    let repo_s = repo_root().to_str().unwrap().to_string();
    let envs = [("HOME", home_s.as_str()), ("ZKS_ROOT", repo_s.as_str())];

    // Default pool 1g + 2g passes and shows the derived recommended minimum.
    let out = zks_in(&cwd, &["doctor"], &envs);
    assert!(out.status.success(), "doctor default: {}", String::from_utf8_lossy(&out.stderr));
    let so = stdout(&out);
    assert!(so.contains("memory fit: PASS"), "{so}");
    assert!(so.contains("recommended minimum ~1.30 GiB for image js-v1 (A=24, padded T=65536)"), "{so}");
    assert!(!so.contains("memory fit: WARN"), "{so}");

    // Small pool: non-fatal WARN (exit 0, overall PASS with warnings).
    let out = zks_in(&cwd, &["doctor", "--ram", "32m", "--scratch", "0"], &envs);
    assert!(out.status.success(), "doctor small pool must not fail: {}", String::from_utf8_lossy(&out.stderr));
    let so = stdout(&out);
    assert!(so.contains("memory fit: WARN"), "{so}");
    assert!(so.contains("pool 32.00 MiB"), "{so}");
    assert!(so.contains("recommended minimum ~1.30 GiB for image js-v1 (A=24, padded T=65536)"), "{so}");
    assert!(so.contains("runs may refuse before proving"), "{so}");
    assert!(so.contains("increase [memory] ram/scratch"), "{so}");
    assert!(so.contains("result: PASS"), "{so}");
    assert!(!so.contains("result: FAIL"), "{so}");
    assert!(so.contains("host memory manager: PASS"), "{so}");

    // 512m RAM with no scratch is likewise below the derived minimum (WARN).
    let out = zks_in(&cwd, &["doctor", "--ram", "512m", "--scratch", "0"], &envs);
    assert!(out.status.success(), "doctor 512m pure RAM: {}", String::from_utf8_lossy(&out.stderr));
    let so = stdout(&out);
    assert!(so.contains("memory fit: WARN") && so.contains("recommended minimum ~1.30 GiB"), "{so}");

    // 512m + 1g = 1.50 GiB is above the derived ~1.30 GiB minimum (PASS).
    let out = zks_in(&cwd, &["doctor", "--ram", "512m", "--scratch", "1g"], &envs);
    assert!(out.status.success(), "doctor 512m+1g: {}", String::from_utf8_lossy(&out.stderr));
    let so = stdout(&out);
    assert!(so.contains("memory fit: PASS") && so.contains("recommended minimum ~1.30 GiB"), "{so}");

    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn f48e2_doctor_partition_and_ram_partition_admission_refusal() {
    let base = std::env::temp_dir().join(format!("zks-cli-f48e2-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let cwd = base.join("cwd");
    std::fs::create_dir_all(&cwd).unwrap();
    let home_s = base.join("home").to_str().unwrap().to_string();
    let repo_s = repo_root().to_str().unwrap().to_string();
    let envs = [("HOME", home_s.as_str()), ("ZKS_ROOT", repo_s.as_str())];

    // Default 1g RAM: target partition PASS, hard resident cap PASS after the
    // 8 GB box confirmation closed F-48e.6.
    let out = zks_in(&cwd, &["doctor"], &envs);
    assert!(out.status.success(), "doctor default: {}", String::from_utf8_lossy(&out.stderr));
    let so = stdout(&out);
    assert!(so.contains("budget partition: PASS ram=1.00 GiB"), "{so}");
    assert!(so.contains("fixed floor 192.00 MiB + pinned m0_list window 128.00 MiB + cache/streams 704.00 MiB"), "{so}");
    assert!(so.contains("twist 469.33 MiB + other 234.67 MiB"), "{so}");
    assert!(so.contains("minimum ram 384.00 MiB"), "{so}");
    assert!(so.contains("hard resident cap: PASS"), "{so}");
    assert!(!so.contains("hard resident cap: WARN"), "{so}");
    assert!(so.contains("ram is the total process resident-memory budget for A=24 CT/batch"), "{so}");
    assert!(so.contains("every tracked allocation is reserved against ram + 32 MiB"), "{so}");
    assert!(so.contains("aborts at runtime with an explicit memory-cap error"), "{so}");
    assert!(so.contains("OS page cache for paged I/O is outside ram"), "{so}");
    assert!(so.contains("one shared cache - twist/m0 figures are virtual telemetry partitions"), "{so}");
    assert!(so.contains("result: PASS"), "{so}");

    // 256 MiB RAM: F-48e.4 address-sorted m0_list mode fits (no pinned window;
    // 16 MiB m0 streaming cache + 48 MiB twist cache, one shared 64 MiB cache).
    let out = zks_in(&cwd, &["doctor", "--ram", "256m", "--scratch", "2g"], &envs);
    assert!(out.status.success(), "doctor 256m: {}", String::from_utf8_lossy(&out.stderr));
    let so = stdout(&out);
    assert!(so.contains("budget partition: PASS ram=256.00 MiB (A=24, access=address-sorted)"), "{so}");
    assert!(so.contains("pinned m0_list window 0 B + cache/streams 64.00 MiB"), "{so}");
    assert!(so.contains("twist 48.00 MiB + m0 sorted stream 16.00 MiB"), "{so}");
    assert!(so.contains("one shared cache - twist/m0 figures are virtual telemetry partitions"), "{so}");
    assert!(so.contains("minimum ram 256.00 MiB"), "{so}");

    // 128 MiB RAM is below the F-48e.4 address-sorted minimum (256 MiB): WARN.
    let out = zks_in(&cwd, &["doctor", "--ram", "128m", "--scratch", "2g"], &envs);
    assert!(out.status.success(), "doctor 128m must not fail: {}", String::from_utf8_lossy(&out.stderr));
    let so = stdout(&out);
    assert!(so.contains("budget partition: WARN"), "{so}");
    assert!(so.contains("below minimum 256.00 MiB"), "{so}");
    assert!(so.contains("increase [memory] ram or reduce RAM needs"), "{so}");
    assert!(so.contains("address-sorted mode (pinned m0_list mode needs 384.00 MiB)"), "{so}");

    // Config precedence: project config 768m, exact --config 256m, --ram 384m
    // wins over all of them (partition reflects the effective RAM).
    std::fs::create_dir_all(cwd.join(".zksandbox")).unwrap();
    std::fs::write(cwd.join(".zksandbox/config.toml"), "[memory]\nram = \"768m\"\n").unwrap();
    let explicit = base.join("explicit.toml");
    std::fs::write(&explicit, "[memory]\nram = \"256m\"\n").unwrap();
    let out = zks_in(&cwd, &["doctor", "--config", explicit.to_str().unwrap()], &envs);
    assert!(out.status.success(), "doctor --config: {}", String::from_utf8_lossy(&out.stderr));
    assert!(stdout(&out).contains("budget partition: PASS ram=256.00 MiB"), "{}", stdout(&out));
    let out = zks_in(
        &cwd,
        &["doctor", "--config", explicit.to_str().unwrap(), "--ram", "384m"],
        &envs,
    );
    assert!(out.status.success(), "doctor --ram override: {}", String::from_utf8_lossy(&out.stderr));
    assert!(stdout(&out).contains("budget partition: PASS ram=384.00 MiB"), "{}", stdout(&out));

    // Admission refusal: tiny RAM but enough disk scratch for the legacy
    // footprint estimate; the F-48e.2 RAM partition gate refuses cleanly
    // before proving with no receipt.
    let receipt = cwd.join("refused-receipt.json");
    let out = zks_in(
        &cwd,
        &[
            "run",
            repo_root().join("examples/echo/script.js").to_str().unwrap(),
            "--ram", "64m", "--scratch", "2g",
            "--out", receipt.to_str().unwrap(),
        ],
        &envs,
    );
    assert!(!out.status.success(), "tiny RAM partition must refuse");
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("ram partition too small"), "{err}");
    assert!(err.contains("no proof and no receipt produced"), "{err}");
    assert!(!receipt.exists(), "refused run must not write a receipt");

    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn f48e6_over_budget_prove_aborts_with_memory_cap_error_and_no_proof() {
    // The deterministic cap override is compiled into debug builds only
    // (release `zks` always enforces `ram + 32 MiB` from the resolved config).
    if !cfg!(debug_assertions) {
        return;
    }
    let dir: PathBuf = std::env::temp_dir().join(format!("zks-cli-memcap-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let elf = dir.join("fib.elf");
    let vk = dir.join("vk.bin");
    let proof = dir.join("proof.bin");
    let inst = dir.join("inst.bin");
    let receipt = dir.join("receipt.json");
    std::fs::write(&elf, make_elf(&fib_program())).expect("write elf");
    let (elf_s, vk_s, proof_s, inst_s) = (
        elf.to_str().unwrap(),
        vk.to_str().unwrap(),
        proof.to_str().unwrap(),
        inst.to_str().unwrap(),
    );
    let mut args = vec!["keygen", "--elf", elf_s, "--out", vk_s, "--profile", "test"];
    args.extend(ABI);
    let out = zks(&args);
    assert!(out.status.success(), "keygen: {}", stdout(&out));

    // 4 MiB cap: above process startup accounting, below both the process
    // baseline RSS and what even the tiny A=4/T=64 proof needs, so the abort
    // happens at runtime during proving with the explicit memory-cap error
    // and no output files.
    const CAP: u64 = 4 << 20;
    let cap = CAP.to_string();
    let out = zks_env(
        &[
            "prove", "--vk", vk_s, "--elf", elf_s, "--out", proof_s,
            "--instance", inst_s, "--ram", "512m", "--scratch", "0",
        ],
        &[("ZKS_TEST_MEMORY_CAP_BYTES", &cap)],
    );
    assert!(!out.status.success(), "over-budget prove must exit non-zero");
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("out-of-model host failure: [memory] ram memory cap exceeded"),
        "{err}"
    );
    assert!(err.contains("ram=536870912 bytes"), "{err}");
    assert!(err.contains(&format!("budget={CAP} bytes")), "{err}");
    assert!(err.contains("test budget override"), "{err}");
    assert!(err.contains("no proof and no receipt produced"), "{err}");
    assert!(!proof.exists(), "aborted prove must not write a proof");
    assert!(!inst.exists(), "aborted prove must not write an instance");

    // `zks run` proves through the same guard: an over-budget run writes no
    // receipt.
    let bundle = repo_root().join("examples/echo");
    let out = zks_env(
        &[
            "run",
            bundle.join("script.js").to_str().unwrap(),
            "--input-file",
            bundle.join("input.txt").to_str().unwrap(),
            "--ram", "512m", "--scratch", "0",
            "--out", receipt.to_str().unwrap(),
        ],
        &[("ZKS_TEST_MEMORY_CAP_BYTES", &cap)],
    );
    assert!(!out.status.success(), "over-budget run must exit non-zero");
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("out-of-model host failure: [memory] ram memory cap exceeded"),
        "{err}"
    );
    assert!(!receipt.exists(), "aborted run must not write a receipt");

    let _ = std::fs::remove_dir_all(&dir);
}

// ---- F-53: optional wall-clock timeout for host run/prove/prerun ----

fn f53_assert_timeout_abort(out: &Output, secs: u64) {
    assert_eq!(
        out.status.code(),
        Some(124),
        "expected timeout exit 124; status={:?} stdout={} stderr={}",
        out.status,
        stdout(out),
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&out.stderr).trim(),
        format!("error: host run timed out after {secs}s; no proof and no receipt produced")
    );
}

fn f53_scratch_files(dir: &std::path::Path, out: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).expect("scratch dir exists") {
        let entry = entry.unwrap();
        let path = entry.path();
        if path.is_dir() {
            f53_scratch_files(&path, out);
        } else {
            out.push(path.to_string_lossy().into_owned());
        }
    }
}

fn f53_scratch_is_clean(dir: &std::path::Path) {
    let mut leftovers = Vec::new();
    f53_scratch_files(dir, &mut leftovers);
    assert!(leftovers.is_empty(), "scratch files left after timeout: {leftovers:?}");
}

#[test]
fn f53_timeout_aborts_run_prove_prerun_without_outputs_and_clean_scratch() {
    // Config-file timeout = 1s; CT execution/proving is far longer than 1s on
    // every supported host, so the watchdog fires during host computation.
    let base: PathBuf = std::env::temp_dir().join(format!("zks-cli-f53-abort-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let home = base.join("home");
    let scratch = base.join("scratch");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&scratch).unwrap();
    let cfg = base.join("timeout.toml");
    std::fs::write(
        &cfg,
        format!(
            "[memory]\nram = \"1g\"\nscratch = \"256m\"\nscratch_dir = \"{}\"\n[run]\ntimeout = \"1s\"\n",
            scratch.display()
        ),
    )
    .unwrap();
    let repo = repo_root();
    let home_s = home.to_str().unwrap().to_string();
    let repo_s = repo.to_str().unwrap().to_string();
    let envs = [("HOME", home_s.as_str()), ("ZKS_ROOT", repo_s.as_str())];
    let cfg_s = cfg.to_str().unwrap();
    let script = "examples/credit-transfer/script.js";
    let input = "examples/credit-transfer/input.json";
    // Batch script has T=2^20 (~2.5s of release tracing), so a 1s watchdog
    // fires deterministically during in-process prerun execution.
    let batch_script = "examples/credit-transfer-batch/script.js";
    let batch_input = "examples/credit-transfer-batch/input.json";
    let proof = base.join("proof.bin");
    let inst = base.join("instance.bin");
    let receipt = base.join("receipt.json");
    let (proof_s, inst_s, receipt_s) = (
        proof.to_str().unwrap(),
        inst.to_str().unwrap(),
        receipt.to_str().unwrap(),
    );

    let cases: [(&str, Vec<&str>); 3] = [
        (
            "prove",
            vec!["prove", script, "--input-file", input, "--config", cfg_s, "--out", proof_s, "--instance", inst_s],
        ),
        (
            "run",
            vec!["run", script, "--input-file", input, "--config", cfg_s, "--out", receipt_s],
        ),
        (
            "prerun",
            vec!["prerun", batch_script, "--input-file", batch_input, "--config", cfg_s],
        ),
    ];
    for (name, args) in cases {
        let out = zks_in(&repo, &args, &envs);
        f53_assert_timeout_abort(&out, 1);
        assert!(!proof.exists() && !inst.exists() && !receipt.exists(), "{name} left output files");
        f53_scratch_is_clean(&scratch);
    }

    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn f53_timeout_precedence_zero_disables_and_doctor() {
    let base: PathBuf = std::env::temp_dir().join(format!("zks-cli-f53-config-{}", std::process::id()));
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

    // Default 300s.
    let out = zks_in(&sub, &["doctor"], &envs);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let so = stdout(&out);
    assert!(so.contains("run timeout: 300s (source=default;"), "{so}");
    assert!(so.contains("not applied to verify"), "{so}");

    // User config < project config < --config < --timeout.
    std::fs::create_dir_all(home.join(".zksandbox")).unwrap();
    std::fs::write(home.join(".zksandbox/config.toml"), "[run]\ntimeout = \"2m\"\n").unwrap();
    let so = stdout(&zks_in(&sub, &["doctor"], &envs));
    assert!(so.contains("run timeout: 120s (source=file "), "{so}");

    std::fs::create_dir_all(proj.join(".zksandbox")).unwrap();
    std::fs::write(proj.join(".zksandbox/config.toml"), "[run]\ntimeout = \"45s\"\n").unwrap();
    let so = stdout(&zks_in(&sub, &["doctor"], &envs));
    assert!(so.contains("run timeout: 45s (source=file "), "{so}");
    assert!(so.contains("/proj/.zksandbox/config.toml"), "{so}");

    let explicit = base.join("explicit.toml");
    std::fs::write(&explicit, "[run]\ntimeout = \"10s\"\n").unwrap();
    let explicit_s = explicit.to_str().unwrap();
    let so = stdout(&zks_in(&sub, &["doctor", "--config", explicit_s], &envs));
    assert!(so.contains("run timeout: 10s (source=file "), "{so}");
    let so = stdout(&zks_in(&sub, &["doctor", "--config", explicit_s, "--timeout", "7s"], &envs));
    assert!(so.contains("run timeout: 7s (source=flag --timeout"), "{so}");
    let so = stdout(&zks_in(&sub, &["doctor", "--timeout", "0"], &envs));
    assert!(so.contains("run timeout: 0s (disabled) (source=flag --timeout"), "{so}");
    let disabled = base.join("disabled.toml");
    std::fs::write(&disabled, "[run]\ntimeout = \"0\"\n").unwrap();
    let so = stdout(&zks_in(&sub, &["doctor", "--config", disabled.to_str().unwrap()], &envs));
    assert!(so.contains("run timeout: 0s (disabled) (source=file "), "{so}");

    // zks init template includes [run] timeout and is valid.
    let init_cwd = base.join("init-cwd");
    std::fs::create_dir_all(&init_cwd).unwrap();
    let out = zks_in(&init_cwd, &["init"], &envs);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(stdout(&out).contains("[run] timeout=300s"), "{}", stdout(&out));
    let template = std::fs::read_to_string(init_cwd.join(".zksandbox/config.toml")).unwrap();
    assert!(template.contains("[run]\n# timeout = \"300s\""), "{template}");
    let so = stdout(&zks_in(&init_cwd, &["doctor"], &envs));
    assert!(so.contains("run timeout: 300s (source=default;"), "{so}");

    // Malformed durations and config keys fail clearly.
    for (name, body, needle) in [
        ("bad-unit", "[run]\ntimeout = \"1x\"\n", "invalid duration"),
        ("bad-neg", "[run]\ntimeout = \"-5s\"\n", "invalid duration"),
        ("unquoted", "[run]\ntimeout = 300\n", "expected a quoted string"),
        ("bad-key", "[run]\ntimeouts = \"1s\"\n", "unknown key"),
        ("dup-key", "[run]\ntimeout = \"1s\"\ntimeout = \"2s\"\n", "duplicate key"),
        ("dup-section", "[run]\ntimeout = \"1s\"\n[run]\ntimeout = \"2s\"\n", "duplicate [run]"),
    ] {
        let p = base.join(format!("{name}.toml"));
        std::fs::write(&p, body).unwrap();
        let out = zks_in(&sub, &["doctor", "--config", p.to_str().unwrap()], &envs);
        assert!(!out.status.success(), "{name} must fail");
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(err.contains(needle), "{name}: {err}");
    }
    let out = zks_in(&sub, &["doctor", "--timeout", "1x"], &envs);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("invalid --timeout"));

    // Functional precedence: --timeout 0 disables a 1s config timeout;
    // --timeout 1s overrides a 0 config (batch prerun traces ~2.5s in release).
    let batch_script = "examples/credit-transfer-batch/script.js";
    let batch_input = "examples/credit-transfer-batch/input.json";
    let out = zks_in(
        &repo,
        &["prerun", batch_script, "--input-file", batch_input, "--config", &cfg_s_of(&base, "one.toml", "[run]\ntimeout = \"1s\"\n"), "--timeout", "0"],
        &envs,
    );
    assert!(out.status.success(), "--timeout 0 must disable config timeout: {}", String::from_utf8_lossy(&out.stderr));
    assert!(stdout(&out).contains("PRERUN / NO PROOF"), "{}", stdout(&out));
    let out = zks_in(
        &repo,
        &["prerun", batch_script, "--input-file", batch_input, "--config", disabled.to_str().unwrap(), "--timeout", "1s"],
        &envs,
    );
    f53_assert_timeout_abort(&out, 1);

    let _ = std::fs::remove_dir_all(&base);
}

fn cfg_s_of(base: &std::path::Path, name: &str, body: &str) -> String {
    let p = base.join(name);
    std::fs::write(&p, body).unwrap();
    p.to_str().unwrap().to_string()
}

#[test]
fn f53_normal_timeout_keeps_pinned_proof_and_verify_unaffected() {
    let dir: PathBuf = std::env::temp_dir().join(format!("zks-cli-f53-identity-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let repo = repo_root();
    let home = dir.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let home_s = home.to_str().unwrap().to_string();
    let repo_s = repo.to_str().unwrap().to_string();
    let envs = [("HOME", home_s.as_str()), ("ZKS_ROOT", repo_s.as_str())];
    let script = "examples/echo/script.js";
    let input = "examples/echo/input.txt";
    let vk = repo.join("examples/echo/echo.vk");
    let p_timeout = dir.join("timeout.proof");
    let i_timeout = dir.join("timeout.inst");
    let p_disabled = dir.join("disabled.proof");
    let i_disabled = dir.join("disabled.inst");

    let out = zks_in(
        &repo,
        &["prove", script, "--input-file", input, "--timeout", "300s",
          "--out", p_timeout.to_str().unwrap(), "--instance", i_timeout.to_str().unwrap()],
        &envs,
    );
    assert!(out.status.success(), "prove --timeout 300s: {}", String::from_utf8_lossy(&out.stderr));
    let out = zks_in(
        &repo,
        &["prove", script, "--input-file", input, "--timeout", "0",
          "--out", p_disabled.to_str().unwrap(), "--instance", i_disabled.to_str().unwrap()],
        &envs,
    );
    assert!(out.status.success(), "prove --timeout 0: {}", String::from_utf8_lossy(&out.stderr));
    let a = std::fs::read(&p_timeout).unwrap();
    let b = std::fs::read(&p_disabled).unwrap();
    assert_eq!(a, b, "timeout must not alter proof bytes");
    let sha = sha2::Sha256::digest(&a);
    let mut hex = String::new();
    for byte in sha {
        hex.push_str(&format!("{byte:02x}"));
    }
    assert_eq!(
        hex,
        "f02980aaca0952f51a87820eacd479b5face24e34040b136a921a2fc532d3a54",
        "echo pinned proof changed"
    );
    let out = zks_in(
        &repo,
        &["verify", "--vk", vk.to_str().unwrap(),
          "--instance", i_timeout.to_str().unwrap(), "--proof", p_timeout.to_str().unwrap()],
        &envs,
    );
    assert!(out.status.success() && stdout(&out).trim() == "OK", "verify: {}", stdout(&out));
    // `zks verify` has no wall-clock timeout and rejects --timeout.
    let out = zks_in(
        &repo,
        &["verify", "--vk", vk.to_str().unwrap(),
          "--instance", i_timeout.to_str().unwrap(), "--proof", p_timeout.to_str().unwrap(),
          "--timeout", "1s"],
        &envs,
    );
    assert!(!out.status.success(), "verify must not accept --timeout");
    // `zks run` with an active timeout verifies and derives a receipt.
    let receipt = dir.join("receipt.json");
    let out = zks_in(
        &repo,
        &["run", script, "--input-file", input, "--timeout", "300s",
          "--out", receipt.to_str().unwrap()],
        &envs,
    );
    assert!(out.status.success(), "run --timeout 300s: {}", String::from_utf8_lossy(&out.stderr));
    let so = stdout(&out);
    assert!(so.contains("verify: OK") && so.contains("status: OK"), "{so}");
    assert!(receipt.is_file(), "run must write receipt");

    let _ = std::fs::remove_dir_all(&dir);
}

// ---- F-48e.7: `zks run` hard cap includes in-process verifier pages ----

fn f48e7_scratch_leftovers(dir: &std::path::Path) -> Vec<String> {
    if !dir.exists() {
        return Vec::new();
    }
    std::fs::read_dir(dir)
        .expect("scratch dir")
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with("zks-paged-"))
        .collect()
}

#[test]
fn f48e7_run_cap_charges_in_process_verifier_pages() {
    // Deterministic A=20 js-v1-a20 fixture: real proof/receipt, small enough
    // for a full `zks run` under 256m/512m so the verifier-boundary success
    // path is exercised at both budgets. The CT A=24 overrun at these budgets
    // is covered by compiler/tools/f48e7-run-cap-gate.mjs on the release CLI.
    let dir: PathBuf = std::env::temp_dir().join(format!("zks-cli-f48e7-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let manifest = f49_fixture("v01/manifest.json");
    let bundle = f49_bundle_with_manifest(&manifest, &manifest);
    let bundle_path = dir.join("v01.zks");
    std::fs::write(&bundle_path, &bundle).expect("write v01 bundle");
    let bundle_s = bundle_path.to_str().unwrap();
    let seed_hex = "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f";
    // Pinned v01 proof hash (verifier/fixtures/v01/receipt.json seal).
    let v01_seal_sha256 = "4dc1db4f951bd4fbb2f15438aa1929120d3ac85c8ea1eee05377a628dce1fcd3";
    let expected = zkvm_receipt::hash::hex_decode(v01_seal_sha256).unwrap();

    for ram in ["256m", "512m"] {
        let scratch = dir.join(format!("scratch-{ram}"));
        std::fs::create_dir_all(&scratch).unwrap();
        let cfg = dir.join(format!("{ram}.toml"));
        std::fs::write(
            &cfg,
            format!("[memory]\nram = \"{ram}\"\nscratch = \"2g\"\nscratch_dir = \"{}\"\n", scratch.display()),
        )
        .unwrap();
        let receipt = dir.join(format!("{ram}.receipt.json"));
        let out = zks(&[
            "run", bundle_s,
            "--input", "V-01 input",
            "--seed-hex", seed_hex,
            "--config", cfg.to_str().unwrap(),
            "--ram", ram, "--scratch", "2g",
            "--out", receipt.to_str().unwrap(),
        ]);
        assert!(out.status.success(), "under-budget run at {ram}: {}", String::from_utf8_lossy(&out.stderr));
        let so = stdout(&out);
        assert!(so.contains("verify: OK") && so.contains("status: OK"), "{so}");
        let rec_text = std::fs::read_to_string(&receipt).expect("receipt written");
        let rec: serde_json::Value = serde_json::from_str(&rec_text).expect("canonical receipt JSON");
        let seal = rec["seal"].as_str().expect("receipt seal");
        assert_eq!(Sha256::digest(zkvm_receipt::hash::hex_decode(seal).unwrap()).to_vec(), expected);
        assert!(f48e7_scratch_leftovers(&scratch).is_empty(), "clean scratch at {ram}");
    }

    // Deterministic over-budget `zks run` at both budgets using the debug-only
    // cap override: verifier pages are charged at the verify boundary and the
    // process aborts with the explicit memory-cap error and no receipt.
    if cfg!(debug_assertions) {
        const CAP: u64 = 16 << 20;
        let cap = CAP.to_string();
        for ram in ["256m", "512m"] {
            let scratch = dir.join(format!("over-scratch-{ram}"));
            std::fs::create_dir_all(&scratch).unwrap();
            let cfg = dir.join(format!("over-{ram}.toml"));
            std::fs::write(
                &cfg,
                format!("[memory]\nram = \"{ram}\"\nscratch = \"2g\"\nscratch_dir = \"{}\"\n", scratch.display()),
            )
            .unwrap();
            let receipt = dir.join(format!("over-{ram}.receipt.json"));
            let out = zks_env(
                &[
                    "run", bundle_s,
                    "--input", "V-01 input",
                    "--seed-hex", seed_hex,
                    "--config", cfg.to_str().unwrap(),
                    "--ram", ram, "--scratch", "2g",
                    "--out", receipt.to_str().unwrap(),
                ],
                &[("ZKS_TEST_MEMORY_CAP_BYTES", &cap)],
            );
            assert!(!out.status.success(), "over-budget run at {ram} must exit non-zero");
            let err = String::from_utf8_lossy(&out.stderr);
            assert!(err.contains("out-of-model host failure: [memory] ram memory cap exceeded"), "{err}");
            assert!(err.contains("no proof and no receipt produced"), "{err}");
            assert!(!receipt.exists(), "aborted run must not write a receipt");
            assert!(f48e7_scratch_leftovers(&scratch).is_empty(), "clean scratch after abort");
        }
    }

    let _ = std::fs::remove_dir_all(&dir);
}
