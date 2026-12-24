use zkvm_bridge::emit::emit_i32_module;
use zkvm_wasm::{encode_i64_leb, encode_memory_section, encode_module, encode_u32_leb};

fn module(types: Vec<u8>, funcs: Vec<Vec<u8>>, globals: Option<Vec<u8>>, mem: Option<Vec<u8>>, results: &[u8]) -> Vec<u8> {
    let mut func = encode_u32_leb(funcs.len() as u32);
    for _ in 0..funcs.len() { func.extend_from_slice(&encode_u32_leb(0)); }
    let mut exp = encode_u32_leb(1);
    exp.extend_from_slice(&[4, b'm', b'a', b'i', b'n', 0, 0]);
    let mut code = encode_u32_leb(funcs.len() as u32);
    for body in funcs {
        code.extend_from_slice(&encode_u32_leb(body.len() as u32));
        code.extend_from_slice(&body);
    }
    let _ = results;
    let mut secs: Vec<(u8, Vec<u8>)> = vec![(1, types), (3, func)];
    if let Some(g) = globals { secs.push((6, g)); }
    if let Some(m) = mem { secs.push((5, m)); }
    secs.push((7, exp));
    secs.push((10, code));
    encode_module(&secs).unwrap()
}

fn type0(params: &[u8], results: &[u8]) -> Vec<u8> {
    let mut v = encode_u32_leb(1);
    v.push(0x60);
    v.extend_from_slice(&encode_u32_leb(params.len() as u32));
    v.extend_from_slice(params);
    v.extend_from_slice(&encode_u32_leb(results.len() as u32));
    v.extend_from_slice(results);
    v
}

#[test]
fn emits_control_flow_blocks_loops_branches_if() {
    // locals: one i32
    let mut body = vec![0x01, 0x03, 0x7f];
    // sum 1..5 using block/loop/br_if/if
    body.extend_from_slice(&[
        0x41, 0x00, 0x21, 0x01, // sum=0
        0x41, 0x05, 0x21, 0x02, // n=5
        0x02, 0x40, 0x03, 0x40, // block { loop {
        0x20, 0x02, 0x45, 0x0d, 0x01, // br_if exit if n==0
        0x20, 0x01, 0x20, 0x02, 0x6a, 0x21, 0x01,
        0x20, 0x02, 0x41, 0x01, 0x6b, 0x21, 0x02,
        0x0c, 0x00, 0x0b, 0x0b, // br loop; end; end
        0x20, 0x01, 0x41, 0x0f, 0x46, // sum==15
        0x04, 0x7f, 0x41, 0x01, 0x05, 0x41, 0x00, 0x0b,
        0x0b,
    ]);
    let wasm = module(type0(&[], &[0x7f]), vec![body], None, None, &[]);
    let e = emit_i32_module(&wasm).expect("control emit");
    assert!(e.ops_used.contains(&"block".to_string()));
    assert!(e.ops_used.contains(&"loop".to_string()));
    assert!(e.ops_used.contains(&"br_if".to_string()));
    assert!(e.ops_used.contains(&"if".to_string()));
    assert!(e.asm.contains(".Lzf_0_"), "{}", e.asm);
    assert!(e.asm.contains("beqz t0,"), "{}", e.asm);
    assert!(e.asm.contains("  j .Lzf_0_"), "{}", e.asm);
}

#[test]
fn emits_memory64_load_store_widths_and_grow_ceiling() {
    let mut body = vec![0x00];
    // i64 addr 0; i32 42; i32.store
    body.extend_from_slice(&[0x42, 0x00, 0x41, 0x2a, 0x36, 0x02, 0x00]);
    // i64 addr 8; i64 0x1122334455667788; i64.store offset 8
    body.extend_from_slice(&[0x42, 0x00, 0x42]);
    body.extend_from_slice(&encode_i64_leb(0x1122334455667788));
    body.extend_from_slice(&[0x37, 0x03, 0x08]);
    // i64 addr0; i32.load; memory.size; wrap; add
    body.extend_from_slice(&[0x42, 0x00, 0x28, 0x02, 0x00]);
    body.extend_from_slice(&[0x3f, 0x00, 0xa7, 0x6a]);
    // grow test on separate path? just drop result then return 0? Keep above on stack as return i32.
    body.push(0x0b);
    let mem = encode_memory_section(1, Some(2));
    let wasm = module(type0(&[], &[0x7f]), vec![body], None, Some(mem), &[]);
    let e = emit_i32_module(&wasm).expect("memory64 emit");
    assert!(e.ops_used.contains(&"i32.store".to_string()));
    assert!(e.ops_used.contains(&"i64.store".to_string()));
    assert!(e.ops_used.contains(&"i32.load".to_string()));
    assert!(e.ops_used.contains(&"memory.size".to_string()));
    assert!(e.asm.contains("sw t1, 0(t0)"), "{}", e.asm);
    assert!(e.asm.contains("sd t1, 0(t0)"), "{}", e.asm);
    assert!(e.asm.contains("zf_mem_pages"), "{}", e.asm);
    assert!(e.asm.contains("call wasm_trap"), "{}", e.asm);

    // memory.grow emits ceiling check + trap
    let mut body = vec![0x00];
    body.extend_from_slice(&[0x42, 0x01, 0x40, 0x00, 0x1a, 0x41, 0x00, 0x0b]);
    let mem = encode_memory_section(1, Some(2));
    let wasm = module(type0(&[], &[0x7f]), vec![body], None, Some(mem), &[]);
    let e = emit_i32_module(&wasm).expect("grow emit");
    assert!(e.ops_used.contains(&"memory.grow".to_string()));
    assert!(e.asm.contains("call wasm_trap"), "{}", e.asm);
}

#[test]
fn emits_i64_ops_m_extension_and_softfloat_calls_without_host_fp() {
    let mut body = vec![0x00];
    // i64 6 * 7 == 42
    body.extend_from_slice(&[0x42, 6, 0x42, 7, 0x7e, 0x42, 42, 0x51]);
    // f64 1.5 + 2.5 == 4.0
    body.push(0x44);
    body.extend_from_slice(&1.5f64.to_le_bytes());
    body.push(0x44);
    body.extend_from_slice(&2.5f64.to_le_bytes());
    body.push(0xa0);
    body.push(0x44);
    body.extend_from_slice(&4.0f64.to_le_bytes());
    body.push(0x61);
    body.push(0x6a); // add the two i32 conditions
    body.push(0x0b);
    let wasm = module(type0(&[], &[0x7f]), vec![body], None, None, &[]);
    let e = emit_i32_module(&wasm).expect("i64/f64 emit");
    assert!(e.asm.contains("mul t0, t1, t2"), "{}", e.asm);
    assert!(!e.asm.contains("li a7") && !e.asm.contains("ecall"), "{}", e.asm);
    assert!(e.asm.contains("call wasm_softfloat_f64.add"), "{}", e.asm);
    assert!(e.asm.contains("call wasm_fcmp_f64.eq"), "{}", e.asm);

    // i64 signed div checks zero and INT_MIN/-1 then uses RV64M div
    let mut body = vec![0x00];
    body.extend_from_slice(&[0x42, 7, 0x42, 2, 0x7f, 0x50, 0x0b]);
    let wasm = module(type0(&[], &[0x7f]), vec![body], None, None, &[]);
    let e = emit_i32_module(&wasm).expect("div emit");
    assert!(e.asm.contains("div t0, t1, t2"), "{}", e.asm);
    assert!(!e.asm.contains("li a7") && !e.asm.contains("ecall"), "{}", e.asm);
    assert!(e.asm.contains("call wasm_trap"), "{}", e.asm);

    // conversion calls
    let mut body = vec![0x00];
    body.push(0x44);
    body.extend_from_slice(&3.9f64.to_le_bytes());
    body.push(0xa8); // i32.trunc_f32_s is a8? use aa i32.trunc_f64_s
    body.pop();
    body.push(0xaa);
    body.push(0x0b);
    let wasm = module(type0(&[], &[0x7f]), vec![body], None, None, &[]);
    let e = emit_i32_module(&wasm).expect("conv emit");
    assert!(e.asm.contains("call wasm_conv_i32.trunc_f64_s"), "{}", e.asm);

    // invariant scan: no legacy ECALL precompile or F/D opcodes
    let forbidden = ["ecall", "li a7", "fadd", "fsub", "fmul",
        "fdiv", "fsqrt", "flw", "fld", "fsw", "fsd", "fmadd", "fmsub"];
    for line in e.asm.lines() {
        let l = line.trim();
        for bad in forbidden {
            assert!(!l.starts_with(bad), "forbidden RV64 op emitted: {l}");
        }
    }
}

#[test]
fn emits_globals_and_tee_select_and_drop() {
    // global section: one mutable i64 init 5
    let mut glob = encode_u32_leb(1);
    glob.extend_from_slice(&[0x7e, 0x01, 0x42, 0x05, 0x0b]);
    let mut body = vec![0x01, 0x02, 0x7f];
    // local.tee 1, global.set 0, global.get 0, i32.wrap_i64, i32.const 1, i32.const 1, i32.const 0, select
    body.extend_from_slice(&[0x41, 0x07, 0x22, 0x01, 0x24, 0x00, 0x23, 0x00, 0xa7,
        0x41, 0x01, 0x41, 0x00, 0x1b, 0x6a, 0x0b]);
    let wasm = module(type0(&[], &[0x7f]), vec![body], Some(glob), None, &[]);
    let e = emit_i32_module(&wasm).expect("globals emit");
    assert!(e.asm.contains("zf_globals"), "{}", e.asm);
    assert!(e.ops_used.contains(&"global.set".to_string()));
    assert!(e.ops_used.contains(&"select".to_string()));
}

#[test]
fn emits_lowered_memory64_programs_from_stage3() {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let src = "function fib(n) { if (n < 2) { return n; } return fib(n - 1) + fib(n - 2); }\nlet a = [3,1,2]; a.sort(); let s = JSON.stringify({x: a[0], y: 2}); let t = `v=${String(fib(5))}`;\n";
    let js = std::env::temp_dir().join(format!("zkvm-bridge-lowered-{}.js", std::process::id()));
    let wasm_p = std::env::temp_dir().join(format!("zkvm-bridge-lowered-{}.wasm", std::process::id()));
    std::fs::write(&js, src).unwrap();
    let st = std::process::Command::new("node")
        .arg(root.join("tools/lower/lower.mjs")).arg(&js).arg(&wasm_p)
        .status().unwrap();
    assert!(st.success(), "lower failed");
    let bytes = std::fs::read(&wasm_p).unwrap();
    let _ = std::fs::remove_file(&js);
    let _ = std::fs::remove_file(&wasm_p);
    let e = emit_i32_module(&bytes).expect("emit lowered wasm");
    let e2 = emit_i32_module(&bytes).expect("emit lowered wasm twice");
    assert_eq!(e.asm, e2.asm, "emitted asm must be deterministic");
    assert_eq!(e.ops_used, e2.ops_used);
    assert!(e.asm.contains("call wasm_softfloat_f64"), "lowered float ops should use softfloat");
    assert!(e.asm.contains("call wasm_mem_") || e.asm.contains("lw t0, 0(t0)"), "memory ops present");
    assert!(!e.asm.lines().any(|l| l.trim().starts_with("fmul")));
    // invariant scan: no legacy ECALL precompile or F/D instructions
    let bad = ["ecall", "li a7", "fadd", "fsub",
        "fmul", "fdiv", "fsqrt", "flw", "fld", "fsw", "fsd", "fmadd", "fmsub"];
    for line in e.asm.lines() {
        let l = line.trim();
        for b in bad { assert!(!l.starts_with(b), "forbidden RV64 instruction in lowered emit: {l}"); }
    }
    // artifact-read-once invariant: emitted script code contains no input-region reads
    assert!(!e.asm.contains("__input_base"));
}

#[test]
fn trap_and_slot_abi_v1_are_single_documented_sequences() {
    let t = zkvm_bridge::emit::emit_trap_v1(3);
    assert_eq!(t, "  li a0, 3\n  call wasm_trap\n");
    let s = zkvm_bridge::emit::emit_slot_call_v1("output.write");
    assert_eq!(s, "  call wasm_slot_v1_output.write\n");
    assert!(zkvm_bridge::emit::TRAP_V1_REASONS[3].contains("bounds"));
}


#[test]
fn runtime_abi_emission_has_no_guest_metering_call() {
    // Minimal module importing zkrt_init (activates the runtime-ABI path) and
    // exporting main returning 0; the emitter must not inject zkrt_op or any
    // step/cycle metering call.
    let ty = {
        let mut v = encode_u32_leb(2);
        // type0: (i64,i64,i64,i64)->i32
        v.push(0x60);
        v.extend_from_slice(&encode_u32_leb(4));
        v.extend_from_slice(&[0x7e, 0x7e, 0x7e, 0x7e]);
        v.extend_from_slice(&encode_u32_leb(1));
        v.push(0x7f);
        // type1: ()->i32
        v.push(0x60);
        v.extend_from_slice(&encode_u32_leb(0));
        v.extend_from_slice(&encode_u32_leb(1));
        v.push(0x7f);
        v
    };
    let imp = {
        let mut v = encode_u32_leb(1);
        v.extend_from_slice(&encode_u32_leb(9));
        v.extend_from_slice(b"zksandbox");
        v.extend_from_slice(&encode_u32_leb(9));
        v.extend_from_slice(b"zkrt_init");
        v.push(0x00);
        v.extend_from_slice(&encode_u32_leb(0));
        v
    };
    let func = { let mut v = encode_u32_leb(1); v.extend_from_slice(&encode_u32_leb(1)); v };
    let exp = {
        let mut v = encode_u32_leb(1);
        v.extend_from_slice(&encode_u32_leb(4));
        v.extend_from_slice(b"main");
        v.push(0x00);
        v.extend_from_slice(&encode_u32_leb(1));
        v
    };
    let body = [0x00, 0x41, 0x00, 0x0b];
    let code = {
        let mut v = encode_u32_leb(1);
        v.extend_from_slice(&encode_u32_leb(body.len() as u32));
        v.extend_from_slice(&body);
        v
    };
    let wasm = encode_module(&[(1, ty), (2, imp), (3, func), (7, exp), (10, code)]).unwrap();
    let e = emit_i32_module(&wasm).expect("runtime-abi emit");
    assert!(!e.asm.contains("zkrt_op"), "{}", e.asm);
    assert!(!e.asm.contains("zkrt_steps_used"), "{}", e.asm);
    assert!(!e.asm.contains("zkrt_step_limit"), "{}", e.asm);
    assert!(!e.asm.contains("zkrt_max_cycles"), "{}", e.asm);
}

#[test]
fn runtime_abi_call_preserves_arguments_and_result_across_enter_leave_call() {
    // F-52 regression: `zkrt_enter_call` and `zkrt_leave_call` are Rust
    // extern "C" helpers that may clobber caller-saved a0..a7. Emit a
    // runtime-ABI module whose main calls f0(10.0, 5.0) -> f64 and assert
    // argument loads happen after enter_call and the result store happens
    // before leave_call.
    let mut ty = encode_u32_leb(3);
    ty.push(0x60); ty.extend_from_slice(&encode_u32_leb(4));
    ty.extend_from_slice(&[0x7e, 0x7e, 0x7e, 0x7e]);
    ty.extend_from_slice(&encode_u32_leb(1)); ty.push(0x7f);
    ty.push(0x60); ty.extend_from_slice(&encode_u32_leb(2));
    ty.extend_from_slice(&[0x7c, 0x7c]);
    ty.extend_from_slice(&encode_u32_leb(1)); ty.push(0x7c);
    ty.push(0x60); ty.extend_from_slice(&encode_u32_leb(0));
    ty.extend_from_slice(&encode_u32_leb(1)); ty.push(0x7c);

    let mut imp = encode_u32_leb(1);
    imp.extend_from_slice(&encode_u32_leb(9)); imp.extend_from_slice(b"zksandbox");
    imp.extend_from_slice(&encode_u32_leb(9)); imp.extend_from_slice(b"zkrt_init");
    imp.push(0x00); imp.extend_from_slice(&encode_u32_leb(0));
    let mut func = encode_u32_leb(2);
    func.extend_from_slice(&encode_u32_leb(1));
    func.extend_from_slice(&encode_u32_leb(2));
    let mut exp = encode_u32_leb(1);
    exp.extend_from_slice(&encode_u32_leb(4)); exp.extend_from_slice(b"main");
    exp.push(0x00); exp.extend_from_slice(&encode_u32_leb(2));

    let b0 = vec![0x00, 0x20, 0x00, 0x20, 0x01, 0xa0, 0x0b];
    let mut b1 = vec![0x00];
    b1.push(0x44); b1.extend_from_slice(&10.0f64.to_le_bytes());
    b1.push(0x44); b1.extend_from_slice(&5.0f64.to_le_bytes());
    b1.extend_from_slice(&[0x10, 0x01, 0x0b]);
    let mut code = encode_u32_leb(2);
    code.extend_from_slice(&encode_u32_leb(b0.len() as u32)); code.extend_from_slice(&b0);
    code.extend_from_slice(&encode_u32_leb(b1.len() as u32)); code.extend_from_slice(&b1);

    let wasm = encode_module(&[(1, ty), (2, imp), (3, func), (7, exp), (10, code)]).unwrap();
    let e = emit_i32_module(&wasm).expect("runtime-abi f64 call emit");
    let main = &e.asm[e.asm.find("\nmain:").unwrap_or_else(|| panic!("no main in {}", e.asm))..];
    let pos = |needle: &str| main.find(needle).unwrap_or_else(|| panic!("missing {needle} in {main}"));
    assert!(pos("call zkrt_enter_call") < pos("ld a0,"), "{}", e.asm);
    assert!(pos("ld a0,") < pos("ld a1,"), "{}", e.asm);
    assert!(pos("ld a1,") < pos("call zf_f0"), "{}", e.asm);
    assert!(pos("call zf_f0") < pos("sd a0,"), "{}", e.asm);
    assert!(pos("sd a0,") < pos("call zkrt_leave_call"), "{}", e.asm);
}
