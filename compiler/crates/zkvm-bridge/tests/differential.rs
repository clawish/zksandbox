//! F-04.3: differential fixtures against Node/V8 WebAssembly reference.
//! The ELF leg is optional locally (requires clang-20 + om-fork + om binary);
//! the WASM reference leg and bridge invariant checks always run.
use zkvm_bridge::emit::emit_i32_module;
use zkvm_wasm::{encode_i64_leb, encode_memory_section, encode_module, encode_u32_leb};

fn t0(params: &[u8], results: &[u8]) -> Vec<u8> {
    let mut v = encode_u32_leb(1); v.push(0x60);
    v.extend_from_slice(&encode_u32_leb(params.len() as u32)); v.extend_from_slice(params);
    v.extend_from_slice(&encode_u32_leb(results.len() as u32)); v.extend_from_slice(results);
    v
}
fn module(body: Vec<u8>, result: u8, mem: Option<Vec<u8>>) -> Vec<u8> {
    let types = t0(&[], &[result]);
    let func = [1u8, 0];
    let mut exp = encode_u32_leb(1);
    exp.extend_from_slice(&[4, b'm', b'a', b'i', b'n', 0, 0]);
    let mut code = encode_u32_leb(1);
    code.extend_from_slice(&encode_u32_leb(body.len() as u32));
    code.extend_from_slice(&body);
    let mut secs = vec![(1, types), (3, func.to_vec())];
    if let Some(m) = mem { secs.push((5, m)); }
    secs.push((7, exp)); secs.push((10, code));
    encode_module(&secs).unwrap()
}
fn node_ref(wasm: &[u8], tag: &str) -> String {
    let p = std::env::temp_dir().join(format!("zkvm-diff-{}-{tag}.wasm", std::process::id()));
    std::fs::write(&p, wasm).unwrap();
    let js = format!("const fs=require('fs');WebAssembly.instantiate(fs.readFileSync('{}')).then(({{instance}})=>{{try{{console.log(instance.exports.main());}}catch(e){{console.log('TRAP:'+e.name);}}}});", p.display());
    let out = std::process::Command::new("node").arg("-e").arg(js).output().unwrap();
    let _ = std::fs::remove_file(&p);
    assert!(out.status.success(), "node failed: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}
fn maybe_elf_compare(wasm: &[u8], expected: &str, tag: &str, stub_trap: bool) {
    let om_fork = std::path::PathBuf::from(std::env::var("OM_FORK_DIR").unwrap_or_else(|_| format!("{}/../../../backend", env!("CARGO_MANIFEST_DIR"))));
    let ok_clang = std::process::Command::new("clang-20").arg("--version").output().is_ok();
    if !ok_clang || !om_fork.join("target/release/om").exists() || !om_fork.join("guest/link.ld").exists() {
        eprintln!("skipping ELF leg for {tag}: clang-20/om-fork not available");
        return;
    }
    let e = emit_i32_module(wasm).unwrap();
    let asm = std::env::temp_dir().join(format!("zkvm-diff-{}-{tag}.s", std::process::id()));
    let elf = std::env::temp_dir().join(format!("zkvm-diff-{}-{tag}.elf", std::process::id()));
    let mut asm_text = e.asm.clone();
    if stub_trap {
        asm_text.push_str("\n.globl wasm_trap\nwasm_trap:\n  li a0, 255\n  ecall\n");
    }
    std::fs::write(&asm, &asm_text).unwrap();
    let ram = 2147483648usize; let inw = 57344usize; let outw = 61440usize;
    let rt_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("runtime");
    let need_softfloat = e.asm.contains("wasm_softfloat_") || e.asm.contains("wasm_fcmp_");
    let mut cmd = std::process::Command::new("clang-20");
    cmd.args(["--target=riscv64","-march=rv64i","-mabi=lp64","-mcmodel=medany","-mno-relax","-O2","-nostdlib","-ffreestanding","-fno-pic","-fno-builtin","-fuse-ld=lld","-static"])
        .arg(format!("-Wl,-T,{}", om_fork.join("guest/link.ld").display()))
        .args(["-Wl,-e,_start"])
        .arg(format!("-Wl,--defsym=__stack_top={}", ram + 8*inw))
        .arg(format!("-Wl,--defsym=__input_base={}", ram + 8*inw))
        .arg(format!("-Wl,--defsym=__output_base={}", ram + 8*outw))
        .args(["-Wl,--defsym=__stack_size=65536"])
        .arg(om_fork.join("guest/rt/start.S"));
    if need_softfloat {
        cmd.arg(rt_dir.join("softint.S"))
           .arg(rt_dir.join("softfloat.c"))
           .arg(rt_dir.join("softfloat_wrappers.c"))
           .arg(rt_dir.join("softfloat_symbols.S"));
    }
    cmd.arg(&asm).arg("-o").arg(&elf);
    let st = cmd.status().unwrap();
    assert!(st.success(), "clang link failed for {tag}");
    let run = std::process::Command::new(om_fork.join("target/release/om"))
        .args(["run","--elf"]).arg(&elf)
        .args(["--ram-log-words","16","--input-log-words","12","--output-log-words","8"])
        .output().unwrap();
    let _ = std::fs::remove_file(&asm); let _ = std::fs::remove_file(&elf);
    let so = String::from_utf8_lossy(&run.stdout);
    assert!(so.contains(&format!("exit_code: {}", expected)), "{tag}: {so}");
}

#[test]
fn differential_fixtures_match_node_wasm_reference() {
    // i64 mul/div
    let mut b = vec![0x00];
    b.push(0x42); b.extend_from_slice(&encode_i64_leb(100)); b.extend_from_slice(&[0x42, 7, 0x7f]); // 100/7 = 14
    b.extend_from_slice(&[0x42, 14, 0x51]); // ==14 -> i32 1
    b.push(0x0b);
    let w = module(b, 0x7f, None);
    assert_eq!(node_ref(&w, "i64div"), "1");
    let e = emit_i32_module(&w).unwrap();
    assert!(e.asm.contains("li a7, 2"), "{}", e.asm);
    maybe_elf_compare(&w, "1", "i64div", true);

    // f64 add/cmp
    let mut b = vec![0x00, 0x44];
    b.extend_from_slice(&1.5f64.to_le_bytes());
    b.push(0x44); b.extend_from_slice(&2.5f64.to_le_bytes());
    b.push(0xa0); b.push(0x44); b.extend_from_slice(&4.0f64.to_le_bytes());
    b.push(0x61); b.push(0x0b);
    let w = module(b, 0x7f, None);
    assert_eq!(node_ref(&w, "f64add"), "1");
    let e = emit_i32_module(&w).unwrap();
    assert!(e.asm.contains("call wasm_softfloat_f64.add"));
    maybe_elf_compare(&w, "1", "f64add", true);

    // memory64 store/load + memory.size
    let mut b = vec![0x00];
    b.push(0x42); b.extend_from_slice(&encode_i64_leb(0x1000)); b.extend_from_slice(&[0x41, 42, 0x36, 0x02, 0x00]);
    b.push(0x42); b.extend_from_slice(&encode_i64_leb(0x1000)); b.extend_from_slice(&[0x28, 0x02, 0x00, 0x3f, 0x00, 0xa7, 0x6a, 0x0b]);
    let w = module(b, 0x7f, Some(encode_memory_section(1, None)));
    assert_eq!(node_ref(&w, "mem64"), "43");
    let e = emit_i32_module(&w).unwrap();
    assert!(e.asm.contains("sw t1, 0(t0)"));
    maybe_elf_compare(&w, "43", "mem64", true);

    // trap case: divide by zero
    let mut b = vec![0x00];
    b.extend_from_slice(&[0x42, 1, 0x42, 0, 0x7f, 0x50, 0x0b]);
    let w = module(b, 0x7f, None);
    assert!(node_ref(&w, "div0").starts_with("TRAP:"));
    let e = emit_i32_module(&w).unwrap();
    assert!(e.asm.contains("call wasm_trap"));
}
