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
    Command::new(env!("CARGO_BIN_EXE_zks"))
        .args(args)
        .output()
        .expect("spawn zks")
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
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
        vec!["--help"],
        vec!["compile", "--help"],
        vec!["keygen", "--help"],
        vec!["prove", "--help"],
        vec!["verify", "--help"],
        vec!["run", "--help"],
        vec!["doctor", "--help"],
    ] {
        let out = zks(&args);
        assert!(out.status.success(), "{args:?}");
        assert!(stdout(&out).contains("Usage"), "{args:?}");
    }
    let help = stdout(&zks(&["--help"]));
    assert!(help.contains("zks compile"), "{help}");
    assert!(help.contains("zks run"), "{help}");
    let run_help = stdout(&zks(&["run", "--help"]));
    assert!(run_help.contains("--no-prove") && run_help.contains("--input-file"), "{run_help}");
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
fn public_compile_and_run_no_prove_roundtrip_and_suffix_errors() {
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

    // run bundle --no-prove: marked local-only, prints exit code + output bytes, no receipt.
    let out = zks(&["run", bundle_s, "--no-prove", "--input", "ignored-text"]);
    assert!(out.status.success(), "run no-prove: {}", String::from_utf8_lossy(&out.stderr));
    let so = stdout(&out);
    assert!(so.contains("UNPROVEN / LOCAL-ONLY"), "{so}");
    assert!(so.contains("no proof, seal, or receipt"), "{so}");
    assert!(so.contains("exit_code: 0"), "{so}");
    assert!(so.contains("output: 68656c6c6f"), "{so}");

    // compile-on-demand script source also works with --no-prove -n and --input.
    let out = zks(&["run", script, "-n", "--input", "ignored-text"]);
    assert!(out.status.success(), "run script no-prove: {}", String::from_utf8_lossy(&out.stderr));
    let so = stdout(&out);
    assert!(so.contains("script (compiled on demand)"), "{so}");
    assert!(so.contains("output: 68656c6c6f"), "{so}");

    // --no-prove refuses --out and leaves no receipt file.
    let receipt = dir.join("no-receipt.json");
    let out = zks(&["run", bundle_s, "--no-prove", "--out", receipt.to_str().unwrap()]);
    assert!(!out.status.success());
    assert!(!receipt.exists());
    assert!(String::from_utf8_lossy(&out.stderr).contains("no receipt"));

    // exactly one source: both bundle and script is an error.
    let out = zks(&["run", bundle_s, script]);
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("exactly one source"), "{err}");

    // invalid seed hex is a clear usage error.
    let out = zks(&["run", bundle_s, "-n", "--seed-hex", "abc"]);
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

    // --max-memory-bytes has no meaning with --no-prove.
    let out = zks(&["run", bundle_s, "--no-prove", "--max-memory-bytes", "1"]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("applies only when proving"));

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
