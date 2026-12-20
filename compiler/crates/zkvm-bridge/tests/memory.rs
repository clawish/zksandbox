use zkvm_bridge::emit::emit_i32_module;
use zkvm_wasm::{encode_module, encode_u32_leb};

fn store_load_module() -> Vec<u8> {
    let mut ty = Vec::new();
    ty.extend_from_slice(&encode_u32_leb(1));
    ty.push(0x60); ty.extend_from_slice(&encode_u32_leb(0)); ty.extend_from_slice(&encode_u32_leb(1)); ty.push(0x7f);
    let mut func = Vec::new();
    func.extend_from_slice(&encode_u32_leb(1)); func.extend_from_slice(&encode_u32_leb(0));
    let mut exp = Vec::new();
    exp.extend_from_slice(&encode_u32_leb(1));
    exp.extend_from_slice(&encode_u32_leb(4)); exp.extend_from_slice(b"main");
    exp.push(0x00); exp.extend_from_slice(&encode_u32_leb(0));
    let mut mem = Vec::new();
    mem.extend_from_slice(&encode_u32_leb(1)); // one memory
    mem.push(0x00); mem.extend_from_slice(&encode_u32_leb(1)); // min 1 page
    let body = vec![0x00, 0x41, 0x00, 0x41, 0x2a, 0x36, 0x02, 0x00, 0x41, 0x00, 0x28, 0x02, 0x00, 0x0b];
    let mut code = Vec::new();
    code.extend_from_slice(&encode_u32_leb(1));
    code.extend_from_slice(&encode_u32_leb(body.len() as u32));
    code.extend_from_slice(&body);
    encode_module(&[(1, ty), (3, func), (5, mem), (7, exp), (10, code)]).unwrap()
}

#[test]
fn emitted_memory_store_load_runs_in_om_and_matches_node() {
    let wasm = store_load_module();
    let e = emit_i32_module(&wasm).expect("emit");
    assert!(e.ops_used.contains(&"i32.store".to_string()));
    assert!(e.ops_used.contains(&"i32.load".to_string()));
    assert!(e.asm.contains("sw t1, 0(t0)"));
    // Node reference
    let wp = std::env::temp_dir().join(format!("zkvm-mem-{}.wasm", std::process::id()));
    std::fs::write(&wp, &wasm).unwrap();
    let js = format!("const fs=require('fs');WebAssembly.instantiate(fs.readFileSync('{}')).then(({{instance}})=>{{console.log(instance.exports.main());}});", wp.display());
    let out = std::process::Command::new("node").arg("-e").arg(&js).output().unwrap();
    let _ = std::fs::remove_file(&wp);
    assert!(out.status.success());
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "42");
    // Optional local ELF differential
    let backend_dir = std::path::PathBuf::from(std::env::var("ZKS_BACKEND_DIR").unwrap_or_else(|_| format!("{}/../../../backend", env!("CARGO_MANIFEST_DIR"))));
    if std::process::Command::new("clang-20").arg("--version").output().is_err() || !backend_dir.join("target/release/zks").exists() {
        return;
    }
    let asm_path = std::env::temp_dir().join(format!("zkvm-mem-{}.s", std::process::id()));
    let elf_path = std::env::temp_dir().join(format!("zkvm-mem-{}.elf", std::process::id()));
    std::fs::write(&asm_path, &e.asm).unwrap();
    let ram = 2147483648usize; let inw = 57344usize; let outw = 61440usize;
    let st = std::process::Command::new("clang-20")
        .args(["--target=riscv64","-march=rv64im","-mabi=lp64","-mcmodel=medany","-mno-relax","-O2","-nostdlib","-ffreestanding","-fno-pic","-fno-builtin","-fuse-ld=lld","-nostdlib","-static"])
        .arg(format!("-Wl,-T,{}", backend_dir.join("guest/link.ld").display()))
        .args(["-Wl,-e,_start"])
        .arg(format!("-Wl,--defsym=__stack_top={}", ram + 8*inw))
        .arg(format!("-Wl,--defsym=__input_base={}", ram + 8*inw))
        .arg(format!("-Wl,--defsym=__output_base={}", ram + 8*outw))
        .args(["-Wl,--defsym=__stack_size=65536"])
        .arg(backend_dir.join("guest/rt/start.S")).arg(&asm_path).arg("-o").arg(&elf_path)
        .status().unwrap();
    assert!(st.success());
    let run = std::process::Command::new(backend_dir.join("target/release/zks"))
        .args(["run","--elf"]).arg(&elf_path)
        .args(["--ram-log-words","16","--input-log-words","12","--output-log-words","8"])
        .output().unwrap();
    let _ = std::fs::remove_file(&asm_path);
    let _ = std::fs::remove_file(&elf_path);
    let so = String::from_utf8_lossy(&run.stdout);
    assert!(so.contains("exit_code: 42"), "{so}");
}
