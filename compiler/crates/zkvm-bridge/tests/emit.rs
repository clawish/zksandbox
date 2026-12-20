use zkvm_bridge::emit::emit_i32_module;
use zkvm_wasm::{encode_module, encode_u32_leb};

fn tiny_i32_module() -> Vec<u8> {
    // types: (i32,i32)->i32 ; ()->i32
    let mut ty = Vec::new();
    ty.extend_from_slice(&encode_u32_leb(2));
    ty.push(0x60); ty.extend_from_slice(&encode_u32_leb(2)); ty.push(0x7f); ty.push(0x7f);
    ty.extend_from_slice(&encode_u32_leb(1)); ty.push(0x7f);
    ty.push(0x60); ty.extend_from_slice(&encode_u32_leb(0)); ty.extend_from_slice(&encode_u32_leb(1)); ty.push(0x7f);
    // funcs: [0,1]
    let mut func = Vec::new();
    func.extend_from_slice(&encode_u32_leb(2));
    func.extend_from_slice(&encode_u32_leb(0));
    func.extend_from_slice(&encode_u32_leb(1));
    // exports: main -> func1
    let mut exp = Vec::new();
    exp.extend_from_slice(&encode_u32_leb(1));
    exp.extend_from_slice(&encode_u32_leb(4)); exp.extend_from_slice(b"main");
    exp.push(0x00); exp.extend_from_slice(&encode_u32_leb(1));
    // code: f0 add(a,b); f1 main = call add(40,2)
    let b0 = vec![0x00, 0x20, 0x00, 0x20, 0x01, 0x6a, 0x0b];
    let b1 = vec![0x00, 0x41, 0x28, 0x41, 0x02, 0x10, 0x00, 0x0b];
    let mut code = Vec::new();
    code.extend_from_slice(&encode_u32_leb(2));
    code.extend_from_slice(&encode_u32_leb(b0.len() as u32)); code.extend_from_slice(&b0);
    code.extend_from_slice(&encode_u32_leb(b1.len() as u32)); code.extend_from_slice(&b1);
    encode_module(&[(1, ty), (3, func), (7, exp), (10, code)]).unwrap()
}

#[test]
fn emits_rv64im_assembly_for_i32_module() {
    let wasm = tiny_i32_module();
    let e = emit_i32_module(&wasm).expect("emit");
    assert!(e.asm.contains("addw t0, t1, t2"), "{}", e.asm);
    assert!(e.asm.contains("call zf_f0"), "{}", e.asm);
    assert!(e.ops_used.contains(&"i32.add".to_string()));
    assert!(!e.asm.contains("fadd") && !e.asm.contains("mulw"));
    let path = std::env::temp_dir().join(format!("zkvm-emitted-{}.s", std::process::id()));
    std::fs::write(&path, &e.asm).unwrap();
    println!("EMITTED_ASM={}", path.display());
}

#[test]
fn differential_i32_bridge_elf_matches_wasm_in_node() {
    // Reference result from Node WebAssembly.
    let wasm = tiny_i32_module();
    let wasm_path = std::env::temp_dir().join(format!("zkvm-bridge-ref-{}.wasm", std::process::id()));
    std::fs::write(&wasm_path, &wasm).unwrap();
    let js = format!(
        "const fs=require('fs');WebAssembly.instantiate(fs.readFileSync('{}')).then(({{instance}})=>{{console.log(instance.exports.main());}}).catch(e=>{{console.error(e);process.exit(2)}});",
        wasm_path.display()
    );
    let out = std::process::Command::new("node").arg("-e").arg(&js).output().unwrap();
    let _ = std::fs::remove_file(&wasm_path);
    assert!(out.status.success());
    let reference: i32 = String::from_utf8_lossy(&out.stdout).trim().parse().unwrap();
    assert_eq!(reference, 42);

    // Optional local end-to-end: requires clang-20 + the zks backend guest runtime and zks binary.
    let backend_dir = std::path::PathBuf::from(std::env::var("ZKS_BACKEND_DIR").unwrap_or_else(|_| format!("{}/../../../backend", env!("CARGO_MANIFEST_DIR"))));
    let clang = std::process::Command::new("clang-20").arg("--version").output();
    let zks = backend_dir.join("target/release/zks");
    if clang.is_err() || !zks.exists() || !backend_dir.join("guest/link.ld").exists() {
        eprintln!("skipping bridge ELF differential (clang-20/zks backend not available)");
        return;
    }
    let wasm2 = tiny_i32_module();
    let e = emit_i32_module(&wasm2).unwrap();
    let asm_path = std::env::temp_dir().join(format!("zkvm-bridge-diff-{}.s", std::process::id()));
    let elf_path = std::env::temp_dir().join(format!("zkvm-bridge-diff-{}.elf", std::process::id()));
    std::fs::write(&asm_path, &e.asm).unwrap();
    let ram = 2147483648usize;
    let inw = 57344usize;
    let outw = 61440usize;
    let status = std::process::Command::new("clang-20")
        .args(["--target=riscv64", "-march=rv64im", "-mabi=lp64", "-mcmodel=medany", "-mno-relax", "-O2",
               "-nostdlib", "-ffreestanding", "-fno-pic", "-fno-builtin", "-fuse-ld=lld", "-nostdlib", "-static"])
        .arg(format!("-Wl,-T,{}", backend_dir.join("guest/link.ld").display()))
        .args(["-Wl,-e,_start"])
        .arg(format!("-Wl,--defsym=__stack_top={}", ram + 8 * inw))
        .arg(format!("-Wl,--defsym=__input_base={}", ram + 8 * inw))
        .arg(format!("-Wl,--defsym=__output_base={}", ram + 8 * outw))
        .args(["-Wl,--defsym=__stack_size=65536"])
        .arg(backend_dir.join("guest/rt/start.S"))
        .arg(&asm_path)
        .arg("-o").arg(&elf_path)
        .status().unwrap();
    assert!(status.success(), "clang link failed");
    let run = std::process::Command::new(&zks)
        .args(["run", "--elf"]).arg(&elf_path)
        .args(["--ram-log-words", "16", "--input-log-words", "12", "--output-log-words", "8"])
        .output().unwrap();
    let _ = std::fs::remove_file(&asm_path);
    let _ = std::fs::remove_file(&elf_path);
    let so = String::from_utf8_lossy(&run.stdout);
    assert!(so.contains(&format!("exit_code: {}", reference)), "zks run output: {so}");
}

#[test]
fn i32_comparisons_emit_and_match_reference() {
    use zkvm_wasm::{encode_module, encode_u32_leb};
    let mut ty = Vec::new();
    ty.extend_from_slice(&encode_u32_leb(1)); ty.push(0x60); ty.extend_from_slice(&encode_u32_leb(0)); ty.extend_from_slice(&encode_u32_leb(1)); ty.push(0x7f);
    let mut func = Vec::new(); func.extend_from_slice(&encode_u32_leb(1)); func.extend_from_slice(&encode_u32_leb(0));
    let mut exp = Vec::new(); exp.extend_from_slice(&encode_u32_leb(1)); exp.extend_from_slice(&encode_u32_leb(4)); exp.extend_from_slice(b"main"); exp.push(0); exp.extend_from_slice(&encode_u32_leb(0));
    // main: (3 < 5) == 1 ? Build: i32.const 3; i32.const 5; i32.lt_s; i32.const 1; i32.eq
    let body = vec![0x00, 0x41, 0x03, 0x41, 0x05, 0x48, 0x41, 0x01, 0x46, 0x0b];
    let mut code = Vec::new(); code.extend_from_slice(&encode_u32_leb(1)); code.extend_from_slice(&encode_u32_leb(body.len() as u32)); code.extend_from_slice(&body);
    let wasm = encode_module(&[(1, ty), (3, func), (7, exp), (10, code)]).unwrap();
    let e = emit_i32_module(&wasm).unwrap();
    assert!(e.ops_used.contains(&"i32.lt_s".to_string()));
    assert!(e.ops_used.contains(&"i32.eq".to_string()));
    let p = std::env::temp_dir().join(format!("zkvm-cmp-{}.wasm", std::process::id()));
    std::fs::write(&p, &wasm).unwrap();
    let js = format!("const fs=require('fs');WebAssembly.instantiate(fs.readFileSync('{}')).then(({{instance}})=>{{console.log(instance.exports.main());}});", p.display());
    let out = std::process::Command::new("node").arg("-e").arg(js).output().unwrap();
    let _ = std::fs::remove_file(&p);
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "1");
}
