//! F-04.2 (numeric i32 slice): decode a straight-line i32 WASM module and
//! emit RV64IM assembly compatible with the om guest runtime.
//! Supported: i32.const/add/sub/mul/and/or/xor/shl/shr_s/shr_u, local.get/set/tee,
//! call, return, end. (No control flow, memory, floats yet.)

pub struct Emitted {
    pub asm: String,
    pub ops_used: Vec<String>,
}

fn uleb(buf: &[u8], p: &mut usize) -> Result<u32, String> {
    let mut r = 0u32; let mut s = 0u32;
    loop {
        if *p >= buf.len() { return Err("truncated uleb".into()); }
        let b = buf[*p]; *p += 1;
        r |= u32::from(b & 0x7f) << s;
        if b & 0x80 == 0 { return Ok(r); }
        s += 7;
        if s > 28 { return Err("uleb too long".into()); }
    }
}
fn sleb(buf: &[u8], p: &mut usize) -> Result<i64, String> {
    let mut r = 0i64; let mut s = 0u32;
    loop {
        if *p >= buf.len() { return Err("truncated sleb".into()); }
        let b = buf[*p]; *p += 1;
        r |= i64::from(b & 0x7f) << s; s += 7;
        if b & 0x80 == 0 {
            if s < 64 && b & 0x40 != 0 { r |= !0i64 << s; }
            return Ok(r);
        }
        if s > 63 { return Err("sleb too long".into()); }
    }
}

struct Func {
    type_idx: usize,
    locals: u32,
    body: Vec<u8>,
}

struct Module {
    types: Vec<(Vec<u8>, Vec<u8>)>, // params, results (valtype bytes)
    funcs: Vec<Func>,
    exports: Vec<(String, u8, u32)>,
}

fn parse(bytes: &[u8]) -> Result<Module, String> {
    if bytes.len() < 8 || &bytes[0..4] != b"\0asm" || bytes[4..8] != [1, 0, 0, 0] {
        return Err("bad wasm header".into());
    }
    let mut p = 8usize;
    let mut types = Vec::new();
    let mut type_idxs: Vec<usize> = Vec::new();
    let mut exports = Vec::new();
    let mut func_bodies: Vec<(u32, Vec<u8>)> = Vec::new();
    while p < bytes.len() {
        let id = bytes[p]; p += 1;
        let len = uleb(bytes, &mut p)? as usize;
        if p + len > bytes.len() { return Err("section overrun".into()); }
        let sec = &bytes[p..p + len];
        p += len;
        let mut q = 0usize;
        match id {
            1 => {
                let n = uleb(sec, &mut q)?;
                for _ in 0..n {
                    if sec.get(q) != Some(&0x60) { return Err("bad functype".into()); }
                    q += 1;
                    let np = uleb(sec, &mut q)? as usize;
                    let params = sec[q..q + np].to_vec(); q += np;
                    let nr = uleb(sec, &mut q)? as usize;
                    let results = sec[q..q + nr].to_vec(); q += nr;
                    types.push((params, results));
                }
            }
            3 => {
                let n = uleb(sec, &mut q)?;
                for _ in 0..n { type_idxs.push(uleb(sec, &mut q)? as usize); }
            }
            7 => {
                let n = uleb(sec, &mut q)?;
                for _ in 0..n {
                    let nl = uleb(sec, &mut q)? as usize;
                    let name = String::from_utf8_lossy(&sec[q..q + nl]).to_string(); q += nl;
                    let kind = sec[q]; q += 1;
                    let idx = uleb(sec, &mut q)?;
                    exports.push((name, kind, idx));
                }
            }
            10 => {
                let n = uleb(sec, &mut q)?;
                for _ in 0..n {
                    let sz = uleb(sec, &mut q)? as usize;
                    let body = sec[q..q + sz].to_vec(); q += sz;
                    let mut r = 0usize;
                    let nl = uleb(&body, &mut r)?;
                    let mut locals = 0u32;
                    for _ in 0..nl {
                        let c = uleb(&body, &mut r)?;
                        let _vt = body[r]; r += 1;
                        locals += c;
                    }
                    func_bodies.push((locals, body[r..].to_vec()));
                }
            }
            _ => {}
        }
    }
    if type_idxs.len() != func_bodies.len() {
        return Err("function/code section mismatch".into());
    }
    let funcs = type_idxs.into_iter().zip(func_bodies).map(|(type_idx, (locals, body))| Func { type_idx, locals, body }).collect();
    Ok(Module { types, funcs, exports })
}

fn sym(idx: usize, module: &Module) -> String {
    for (name, kind, i) in &module.exports {
        if *kind == 0 && *i as usize == idx && name == "main" {
            return "main".to_string();
        }
    }
    format!("zf_f{idx}")
}

fn load_slot(out: &mut String, t: &str, off: i64) {
    out.push_str(&format!("  ld {}, {}(sp)\n", t, off));
}
fn store_slot(out: &mut String, t: &str, off: i64) {
    out.push_str(&format!("  sd {}, {}(sp)\n", t, off));
}

fn emit_i32_module_fast(bytes: &[u8]) -> Result<Emitted, String> {
    let m = parse(bytes)?;
    // Reject any non-i32 function type for this slice.
    for (params, results) in &m.types {
        if params.iter().any(|t| *t != 0x7f) || results.iter().any(|t| *t != 0x7f) {
            return Err("only i32 functions supported in this bridge slice".into());
        }
    }
    let mut asm = String::new();
    let mut ops_used: Vec<String> = Vec::new();
    asm.push_str(".text\n");
    for (fi, f) in m.funcs.iter().enumerate() {
        let (params, results) = &m.types[f.type_idx];
        let nparams = params.len();
        if nparams > 8 { return Err("too many params".into()); }
        let nlocals = nparams + f.locals as usize;
        // max operand stack depth + op decoding
        let mut ops: Vec<(u8, Option<i64>, Option<u32>, Option<u32>)> = Vec::new();
        let mut p = 0usize;
        let body = &f.body;
        while p < body.len() {
            let op = body[p]; p += 1;
            let item = match op {
                0x0b => (op, None, None, None),
                0x0f => (op, None, None, None),
                0x1a => (op, None, None, None),
                0x20 | 0x21 => { let i = uleb(body, &mut p)?; (op, None, Some(i), None) }
                0x10 => { let i = uleb(body, &mut p)?; (op, None, Some(i), None) }
                0x41 => { let v = sleb(body, &mut p)?; (op, Some(v), None, None) }
                0x01 => (op, None, None, None), // nop
                0x45 => (op, None, None, None), // i32.eqz
                0x28 | 0x36 => { // i32.load / i32.store: align, offset
                    let _align = uleb(body, &mut p)?;
                    let off = uleb(body, &mut p)?;
                    (op, None, None, Some(off))
                }
                0x46 | 0x47 | 0x48 | 0x49 | 0x4a | 0x4b | 0x4c | 0x4d | 0x4e | 0x4f | 0x6a | 0x6b | 0x6c | 0x71 | 0x72 | 0x73 | 0x74 | 0x75 | 0x76 => (op, None, None, None),
                other => return Err(format!("opcode 0x{other:02x} not supported by emitter slice")),
            };
            ops.push(item);
        }
        // stack depth simulation for frame size
        let mut depth: i64 = 0;
        let mut max_depth: i64 = 0;
        for (op, _, arg, _) in &ops {
            match op {
                0x20 => depth += 1,                 // local.get
                0x21 => depth -= 1,                 // local.set
                0x41 => depth += 1,                 // i32.const
                0x10 => { let callee = arg.unwrap() as usize; let (cp, cr) = &m.types[m.funcs[callee].type_idx]; depth -= cp.len() as i64; depth += cr.len() as i64; }
                0x1a => depth -= 1,
                0x28 => { /* load: pop addr push val, net 0 */ }
                0x36 => depth -= 2,
                0x0f => { if !results.is_empty() { depth -= 1; } }
                0x0b => {}
                _ => { depth -= 1; depth += 1; }    // binary ops
            }
            if depth < 0 { return Err("stack underflow in wasm body".into()); }
            max_depth = max_depth.max(depth);
        }
        let frame = ((nlocals + max_depth as usize + 1) * 8) as i64;
        let ra_off = ((nlocals + max_depth as usize) * 8) as i64;
        let slot_off = |idx: usize, local: bool| -> i64 { ((if local { idx } else { nlocals + idx }) * 8) as i64 };
        let label = sym(fi, &m);
        asm.push_str(&format!(".globl {label}\n{label}:\n", label = label));
        asm.push_str(&format!("  addi sp, sp, -{}\n", frame));
        // save return address (functions may call others)
        asm.push_str(&format!("  sd ra, {}(sp)\n", ra_off));
        // store params from a0..a{n-1} into local slots
        for i in 0..nparams {
            store_slot(&mut asm, &format!("a{}", i), slot_off(i, true));
        }
        let mut depth = 0usize;
        for (op, imm, arg, memarg) in &ops {
            match op {
                0x0b => break,
                0x01 => { ops_used.push("nop".into()); } // nop: no instructions
                0x0f => { // return
                    if !results.is_empty() && depth > 0 {
                        load_slot(&mut asm, "t0", slot_off(depth - 1, false));
                        asm.push_str("  mv a0, t0\n");
                        depth -= 1;
                    }
                    asm.push_str(&format!("  ld ra, {}(sp)\n  addi sp, sp, {}\n  ret\n", ra_off, frame));
                }
                0x1a => { depth -= 1; } // drop
                0x45 => {
                    depth -= 1;
                    load_slot(&mut asm, "t1", slot_off(depth, false));
                    asm.push_str("  seqz t0, t1\n");
                    store_slot(&mut asm, "t0", slot_off(depth, false));
                    depth += 1;
                    ops_used.push("i32.eqz".into());
                }
                0x20 => {
                    let idx = arg.unwrap() as usize;
                    load_slot(&mut asm, "t0", slot_off(idx, true));
                    store_slot(&mut asm, "t0", slot_off(depth, false));
                    depth += 1;
                    ops_used.push("local.get".into());
                }
                0x21 => {
                    let idx = arg.unwrap() as usize;
                    depth -= 1;
                    load_slot(&mut asm, "t0", slot_off(depth, false));
                    store_slot(&mut asm, "t0", slot_off(idx, true));
                    ops_used.push("local.set".into());
                }
                0x41 => {
                    asm.push_str(&format!("  li t0, {}\n", imm.unwrap()));
                    store_slot(&mut asm, "t0", slot_off(depth, false));
                    depth += 1;
                    ops_used.push("i32.const".into());
                }
                0x10 => {
                    let callee = arg.unwrap() as usize;
                    let (cp, cr) = &m.types[m.funcs[callee].type_idx];
                    let n = cp.len();
                    if n > 8 { return Err("too many call args".into()); }
                    for i in 0..n {
                        load_slot(&mut asm, &format!("a{}", i), slot_off(depth - n + i, false));
                    }
                    asm.push_str(&format!("  call {}\n", sym(callee, &m)));
                    depth -= n;
                    if !cr.is_empty() {
                        store_slot(&mut asm, "a0", slot_off(depth, false));
                        depth += 1;
                    }
                    ops_used.push("call".into());
                }
                0x28 => {
                    // i32.load: pop addr, add base, lw
                    depth -= 1;
                    load_slot(&mut asm, "t0", slot_off(depth, false));
                    let off = memarg.unwrap_or(0);
                    if off != 0 { asm.push_str(&format!("  li t2, {}\n  add t0, t0, t2\n", off)); }
                    asm.push_str("  li t2, 1\n  slli t2, t2, 31\n  add t0, t0, t2\n");
                    asm.push_str("  lw t0, 0(t0)\n");
                    store_slot(&mut asm, "t0", slot_off(depth, false));
                    depth += 1;
                    ops_used.push("i32.load".into());
                }
                0x36 => {
                    // i32.store: stack [addr, value]
                    depth -= 1;
                    load_slot(&mut asm, "t1", slot_off(depth, false)); // value
                    depth -= 1;
                    load_slot(&mut asm, "t0", slot_off(depth, false)); // addr
                    let off = memarg.unwrap_or(0);
                    if off != 0 { asm.push_str(&format!("  li t2, {}\n  add t0, t0, t2\n", off)); }
                    asm.push_str("  li t2, 1\n  slli t2, t2, 31\n  add t0, t0, t2\n");
                    asm.push_str("  sw t1, 0(t0)\n");
                    ops_used.push("i32.store".into());
                }
                0x46 | 0x47 | 0x48 | 0x49 | 0x4a | 0x4b | 0x4c | 0x4d | 0x4e | 0x4f => {
                    depth -= 1;
                    load_slot(&mut asm, "t2", slot_off(depth, false));
                    depth -= 1;
                    load_slot(&mut asm, "t1", slot_off(depth, false));
                    let name = match op {
                        0x46 => { asm.push_str("  xor t0, t1, t2\n  seqz t0, t0\n"); "i32.eq" }
                        0x47 => { asm.push_str("  xor t0, t1, t2\n  snez t0, t0\n"); "i32.ne" }
                        0x48 => { asm.push_str("  slt t0, t1, t2\n"); "i32.lt_s" }
                        0x49 => { asm.push_str("  sltu t0, t1, t2\n"); "i32.lt_u" }
                        0x4a => { asm.push_str("  slt t0, t2, t1\n"); "i32.gt_s" }
                        0x4b => { asm.push_str("  sltu t0, t2, t1\n"); "i32.gt_u" }
                        0x4c => { asm.push_str("  slt t0, t2, t1\n  xori t0, t0, 1\n"); "i32.le_s" }
                        0x4d => { asm.push_str("  sltu t0, t2, t1\n  xori t0, t0, 1\n"); "i32.le_u" }
                        0x4e => { asm.push_str("  slt t0, t1, t2\n  xori t0, t0, 1\n"); "i32.ge_s" }
                        _ => { asm.push_str("  sltu t0, t1, t2\n  xori t0, t0, 1\n"); "i32.ge_u" }
                    };
                    store_slot(&mut asm, "t0", slot_off(depth, false));
                    depth += 1;
                    ops_used.push(name.into());
                }
                0x6a | 0x6b | 0x6c | 0x71 | 0x72 | 0x73 | 0x74 | 0x75 | 0x76 => {
                    // binary: pop b then a
                    depth -= 1;
                    load_slot(&mut asm, "t2", slot_off(depth, false)); // b at top
                    depth -= 1;
                    load_slot(&mut asm, "t1", slot_off(depth, false)); // a
                    let name = match op {
                        0x6a => { asm.push_str("  addw t0, t1, t2\n"); "i32.add" }
                        0x6b => { asm.push_str("  subw t0, t1, t2\n"); "i32.sub" }
                        0x6c => {
                            asm.push_str("  mulw t0, t1, t2\n");
                            "i32.mul"
                        }
                        0x71 => { asm.push_str("  and t0, t1, t2\n  slli t0, t0, 32\n  srai t0, t0, 32\n"); "i32.and" }
                        0x72 => { asm.push_str("  or t0, t1, t2\n  slli t0, t0, 32\n  srai t0, t0, 32\n"); "i32.or" }
                        0x73 => { asm.push_str("  xor t0, t1, t2\n  slli t0, t0, 32\n  srai t0, t0, 32\n"); "i32.xor" }
                        0x74 => { asm.push_str("  sllw t0, t1, t2\n"); "i32.shl" }
                        0x75 => { asm.push_str("  sraw t0, t1, t2\n"); "i32.shr_s" }
                        0x76 => { asm.push_str("  srlw t0, t1, t2\n"); "i32.shr_u" }
                        _ => unreachable!(),
                    };
                    store_slot(&mut asm, "t0", slot_off(depth, false));
                    depth += 1;
                    ops_used.push(name.into());
                }
                other => return Err(format!("opcode 0x{other:02x} unsupported")),
            }
        }
        // fallthrough end: default return
        if !results.is_empty() && depth > 0 {
            load_slot(&mut asm, "t0", slot_off(depth - 1, false));
            asm.push_str("  mv a0, t0\n");
        } else {
            asm.push_str("  li a0, 0\n");
        }
        asm.push_str(&format!("  ld ra, {}(sp)\n  addi sp, sp, {}\n  ret\n", ra_off, frame));
    }
    ops_used.sort(); ops_used.dedup();
    Ok(Emitted { asm, ops_used })
}

/// Public entry point: use the fast straight-line i32 emitter when the module
/// fits its old slice, otherwise fall back to the generic MVP+memory64 emitter.
pub fn emit_i32_module(bytes: &[u8]) -> Result<Emitted, String> {
    match emit_i32_module_fast(bytes) {
        Ok(e) => Ok(Emitted {
            asm: crate::peephole::peephole_glue_mul(&e.asm),
            ops_used: e.ops_used,
        }),
        Err(_) => {
            let (asm, ops_used, _entry) = crate::generic::emit_generic(bytes)?;
            Ok(Emitted {
                asm: crate::peephole::peephole_glue_mul(&asm),
                ops_used,
            })
        }
    }
}

/// F-04.2f — trap ABI v1 reason codes (passed in a0 to `wasm_trap`).
pub const TRAP_V1_REASONS: &[&str] = &[
    "unreachable",              // 0
    "integer divide by zero",   // 1
    "integer overflow",         // 2
    "out of bounds memory access", // 3
    "invalid conversion",       // 4
    "memory limit exceeded",    // 5
    "call depth limit exceeded",// 6
    "indirect call unsupported",// 7
];

/// Emit the single versioned trap sequence (v1): reason code in a0, then call.
pub fn emit_trap_v1(reason_code: i32) -> String {
    format!("  li a0, {}\n  call wasm_trap\n", reason_code)
}

/// Emit the single versioned slot-call sequence (v1): arguments are already in
/// a0/a1, the runtime symbol is `wasm_slot_v1_<name>`, result returns in a0.
pub fn emit_slot_call_v1(slot_symbol: &str) -> String {
    format!("  call wasm_slot_v1_{}\n", slot_symbol)
}
