//! F-04.2 b–f: generic MVP+memory64 WASM -> RV64I-strict emitter.
//! Emits a simple stack-machine lowering over a fixed frame of 8-byte slots.
//! No M/F/D instructions are emitted: mul/div/rem go through the ECALL
//! precompile ABI, and all float arithmetic/conversions go through the pinned
//! `wasm_softfloat_*` / `wasm_conv_*` / `wasm_fcmp_*` runtime symbols.

const MEM_BASE: i64 = 0x8000_0000;
const MAX_PAGES: u64 = 262_144; // 16 GiB reference ceiling

#[derive(Clone, Debug)]
struct Instr {
    op: u8,
    s: i64,
    u: u64,
    u2: u32,
    vec: Vec<u32>,
    bt: i64, // -1 void, otherwise valtype byte or type index encoded +0x100
}

#[derive(Clone, Debug)]
struct Type {
    params: Vec<u8>,
    results: Vec<u8>,
}

#[derive(Clone, Debug)]
struct Func {
    type_idx: usize,
    nlocals: usize,
    instrs: Vec<Instr>,
}

#[derive(Clone, Debug)]
struct GlobalDef {
    init: i64,
}

#[derive(Clone, Debug)]
struct Module {
    types: Vec<Type>,
    imports: Vec<(String, usize)>, // (field name, type index) for function imports
    funcs: Vec<Func>,
    exports: Vec<(String, u8, u32)>,
    globals: Vec<GlobalDef>,
    mem_min: u64,
    mem_max: Option<u64>,
}

fn uleb(buf: &[u8], p: &mut usize) -> Result<u32, String> {
    let mut r = 0u32;
    let mut s = 0u32;
    loop {
        if *p >= buf.len() { return Err("truncated uleb".into()); }
        let b = buf[*p]; *p += 1;
        r |= u32::from(b & 0x7f) << s;
        if b & 0x80 == 0 { return Ok(r); }
        s += 7;
        if s > 28 { return Err("uleb too long".into()); }
    }
}
fn uleb64(buf: &[u8], p: &mut usize) -> Result<u64, String> {
    let mut r = 0u64;
    let mut s = 0u32;
    loop {
        if *p >= buf.len() { return Err("truncated uleb64".into()); }
        let b = buf[*p]; *p += 1;
        r |= u64::from(b & 0x7f) << s;
        if b & 0x80 == 0 { return Ok(r); }
        s += 7;
        if s > 63 { return Err("uleb64 too long".into()); }
    }
}
fn sleb(buf: &[u8], p: &mut usize) -> Result<i64, String> {
    let mut r = 0i64;
    let mut s = 0u32;
    loop {
        if *p >= buf.len() { return Err("truncated sleb".into()); }
        let b = buf[*p]; *p += 1;
        r |= i64::from(b & 0x7f) << s;
        s += 7;
        if b & 0x80 == 0 {
            if s < 64 && b & 0x40 != 0 { r |= !0i64 << s; }
            return Ok(r);
        }
        if s > 63 { return Err("sleb too long".into()); }
    }
}

fn decode_blocktype(body: &[u8], p: &mut usize) -> Result<i64, String> {
    if *p >= body.len() { return Err("truncated blocktype".into()); }
    let b = body[*p];
    match b {
        0x40 => { *p += 1; Ok(-1) }
        0x7f | 0x7e | 0x7d | 0x7c => { *p += 1; Ok(b as i64) }
        _ => {
            let idx = sleb(body, p)?;
            if idx < 0 { return Err("bad blocktype".into()); }
            Ok(0x100 + idx)
        }
    }
}

fn decode_body(body: &[u8], nparams: usize) -> Result<(usize, Vec<Instr>), String> {
    let mut p = 0usize;
    let nl = uleb(body, &mut p)? as usize;
    let mut nlocals = nparams;
    for _ in 0..nl {
        let c = uleb(body, &mut p)? as usize;
        if p >= body.len() { return Err("truncated locals".into()); }
        let _vt = body[p]; p += 1;
        nlocals += c;
    }
    let mut out = Vec::new();
    while p < body.len() {
        let op = body[p]; p += 1;
        let mut ins = Instr { op, s: 0, u: 0, u2: 0, vec: Vec::new(), bt: -1 };
        match op {
            0x00 | 0x01 | 0x05 | 0x0b | 0x0f | 0x1a | 0x1b | 0x45..=0xbf => {}
            0x02 | 0x03 | 0x04 => { ins.bt = decode_blocktype(body, &mut p)?; }
            0x0c | 0x0d | 0x10 => { ins.u = u64::from(uleb(body, &mut p)?); }
            0x0e => {
                let n = uleb(body, &mut p)? as usize;
                for _ in 0..n { ins.vec.push(uleb(body, &mut p)?); }
                ins.u = u64::from(uleb(body, &mut p)?); // default last
            }
            0x11 => {
                ins.u = u64::from(uleb(body, &mut p)?);
                ins.u2 = uleb(body, &mut p)?;
                ins.vec.push(ins.u2);
            }
            0x20..=0x24 => { ins.u = u64::from(uleb(body, &mut p)?); }
            0x28..=0x3e => {
                ins.u2 = uleb(body, &mut p)?; // align
                ins.u = uleb64(body, &mut p)?; // u64 offset
            }
            0x3f | 0x40 => { ins.u = u64::from(uleb(body, &mut p)?); }
            0x41 | 0x42 => { ins.s = sleb(body, &mut p)?; }
            0x43 => {
                if p + 4 > body.len() { return Err("truncated f32.const".into()); }
                let bits = u32::from_le_bytes(body[p..p + 4].try_into().unwrap());
                ins.s = i64::from(bits as i32);
                p += 4;
            }
            0x44 => {
                if p + 8 > body.len() { return Err("truncated f64.const".into()); }
                ins.s = i64::from_le_bytes(body[p..p + 8].try_into().unwrap());
                p += 8;
            }
            other => return Err(format!("generic emitter: unsupported opcode 0x{other:02x}")),
        }
        out.push(ins);
    }
    Ok((nlocals, out))
}

fn parse(bytes: &[u8]) -> Result<Module, String> {
    if bytes.len() < 8 || &bytes[0..4] != b"\0asm" || bytes[4..8] != [1, 0, 0, 0] {
        return Err("bad wasm header".into());
    }
    let mut p = 8usize;
    let mut types = Vec::new();
    let mut imports: Vec<(String, usize)> = Vec::new();
    let mut type_idxs: Vec<usize> = Vec::new();
    let mut exports = Vec::new();
    let mut globals = Vec::new();
    let mut bodies: Vec<(usize, Vec<Instr>)> = Vec::new();
    let mut mem_min = 0u64;
    let mut mem_max = None;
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
                    types.push(Type { params, results });
                }
            }
            2 => {
                let n = uleb(sec, &mut q)?;
                for _ in 0..n {
                    let ml = uleb(sec, &mut q)? as usize;
                    let module = String::from_utf8_lossy(&sec[q..q + ml]).to_string(); q += ml;
                    if module != "zksandbox" { return Err(format!("unsupported import module {module}")); }
                    let nl = uleb(sec, &mut q)? as usize;
                    let name = String::from_utf8_lossy(&sec[q..q + nl]).to_string(); q += nl;
                    let kind = sec[q]; q += 1;
                    if kind != 0 { return Err("unsupported non-function import".into()); }
                    let tidx = uleb(sec, &mut q)? as usize;
                    imports.push((name, tidx));
                }
            }
            3 => {
                let n = uleb(sec, &mut q)?;
                for _ in 0..n { type_idxs.push(uleb(sec, &mut q)? as usize); }
            }
            5 => {
                let n = uleb(sec, &mut q)?;
                if n > 1 { return Err("multi-memory unsupported".into()); }
                for _ in 0..n {
                    let flag = sec[q]; q += 1;
                    if flag & 0x04 == 0 { return Err("IO-B10 memory32 rejected".into()); }
                    mem_min = uleb64(sec, &mut q)?;
                    if flag & 1 != 0 { mem_max = Some(uleb64(sec, &mut q)?); }
                }
            }
            6 => {
                let n = uleb(sec, &mut q)?;
                for _ in 0..n {
                    let _vt = sec[q]; q += 1;
                    let _mut = sec[q]; q += 1;
                    let op = sec[q]; q += 1;
                    let init = match op {
                        0x41 | 0x42 => sleb(sec, &mut q)?,
                        0x43 => { let b = u32::from_le_bytes(sec[q..q + 4].try_into().unwrap()); q += 4; i64::from(b as i32) }
                        0x44 => { let b = i64::from_le_bytes(sec[q..q + 8].try_into().unwrap()); q += 8; b }
                        _ => return Err("unsupported global init expr".into()),
                    };
                    if sec.get(q) != Some(&0x0b) { return Err("bad global init end".into()); }
                    q += 1;
                    globals.push(GlobalDef { init });
                }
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
                if type_idxs.len() != n as usize { return Err("function/code mismatch".into()); }
                let mut decoded: Vec<(usize, Vec<Instr>)> = Vec::new();
                for i in 0..n as usize {
                    let sz = uleb(sec, &mut q)? as usize;
                    let body = &sec[q..q + sz]; q += sz;
                    let tidx = type_idxs[i];
                    let nparams = types.get(tidx).map(|t| t.params.len()).unwrap_or(0);
                    let (nl, instrs) = decode_body(body, nparams)?;
                    decoded.push((nl, instrs));
                }
                bodies = decoded;
            }
            _ => {}
        }
    }
    if type_idxs.len() != bodies.len() { return Err("function/code mismatch".into()); }
    let funcs = type_idxs.into_iter().zip(bodies).map(|(type_idx, (nlocals, instrs))| Func { type_idx, nlocals, instrs }).collect();
    Ok(Module { types, imports, funcs, exports, globals, mem_min, mem_max })
}

fn sym(idx: usize, m: &Module) -> String {
    let wasm_idx = idx + m.imports.len();
    for (name, kind, i) in &m.exports {
        if *kind == 0 && *i as usize == wasm_idx && name == "main" { return "main".to_string(); }
    }
    format!("zf_f{idx}")
}

fn import_sym(name: &str) -> String { name.to_string() }

fn canonical_f64_bits(bits: i64) -> i64 {
    let u = bits as u64;
    let exp = (u >> 52) & 0x7ff;
    let frac = u & 0x000f_ffff_ffff_ffff;
    if exp == 0x7ff && frac != 0 { 0x7ff8_0000_0000_0000u64 as i64 } else { bits }
}
fn canonical_f32_bits(bits: i32) -> i32 {
    let u = bits as u32;
    let exp = (u >> 23) & 0xff;
    let frac = u & 0x007f_ffff;
    if exp == 0xff && frac != 0 { 0x7fc0_0000u32 as i32 } else { bits }
}

fn block_nres(bt: i64, m: &Module) -> Result<usize, String> {
    if bt == -1 { return Ok(0); }
    if bt >= 0x100 {
        let idx = (bt - 0x100) as usize;
        let t = m.types.get(idx).ok_or("bad block type index")?;
        if t.params.len() != 0 || t.results.len() > 1 { return Err("multi-value blocks unsupported".into()); }
        return Ok(t.results.len());
    }
    Ok(1)
}

fn stack_effect(ins: &Instr, m: &Module) -> (i32, i32) {
    let op = ins.op;
    match op {
        0x41 | 0x42 | 0x43 | 0x44 | 0x20 | 0x23 | 0x3f => (0, 1),
        0x21 | 0x22 | 0x24 | 0x1a | 0x0d | 0x0e | 0x0c | 0x0f | 0x00 | 0x02 | 0x03 | 0x05 | 0x0b | 0x01 => {
            if op == 0x0d || op == 0x0e { (1, 0) } else if op == 0x22 { (1, 1) } else { (0, 0) }
        }
        0x04 => (1, 0),
        0x10 => {
            let idx = ins.u as usize;
            if idx < m.imports.len() {
                let t = &m.types[m.imports[idx].1];
                (t.params.len() as i32, t.results.len() as i32)
            } else if idx - m.imports.len() < m.funcs.len() {
                let t = &m.types[m.funcs[idx - m.imports.len()].type_idx];
                (t.params.len() as i32, t.results.len() as i32)
            } else { (0, 0) }
        }
        0x11 => (1, 0),
        0x28..=0x3e => {
            if op >= 0x36 { (2, 0) } else { (1, 1) }
        }
        0x40 => (1, 1),
        0x1b => (3, 1),
        0x45 | 0x50 | 0x67 | 0x68 | 0x69 | 0x79 | 0x7a | 0x7b | 0x8b..=0x91 | 0x99..=0x9f | 0xa7..=0xbf => (1, 1),
        0x46..=0x4f | 0x51..=0x66 | 0x6a..=0x78 | 0x7c..=0x8a | 0x92..=0x98 | 0xa0..=0xa6 => (2, 1),
        _ => (0, 0),
    }
}

fn max_stack(m: &Module, f: &Func) -> i64 {
    let mut depth: i64 = 0;
    let mut maxd: i64 = 0;
    let mut frames: Vec<(usize, i64)> = Vec::new();
    for ins in &f.instrs {
        let op = ins.op;
        match op {
            0x02 | 0x03 | 0x04 => {
                if op == 0x04 { depth = (depth - 1).max(0); }
                let nr = block_nres(ins.bt, m).unwrap_or(0) as i64;
                frames.push((nr as usize, depth));
            }
            0x05 => { if let Some(&(_, h)) = frames.last() { depth = h; } }
            0x0b => {
                if let Some((nr, h)) = frames.pop() { depth = h + nr as i64; }
            }
            0x0f | 0x00 => { depth = 0; }
            _ => {
                let (pops, pushes) = stack_effect(ins, m);
                depth = (depth - i64::from(pops)).max(0) + i64::from(pushes);
            }
        }
        maxd = maxd.max(depth);
    }
    maxd.max(1)
}

fn fits_imm12(v: i64) -> bool { (-2048..=2047).contains(&v) }
fn emit_ld_sp(out: &mut String, reg: &str, off: i64) {
    if fits_imm12(off) {
        out.push_str(&format!("  ld {}, {}(sp)\n", reg, off));
    } else {
        out.push_str(&format!("  li t5, {}\n  add t5, sp, t5\n  ld {}, 0(t5)\n", off, reg));
    }
}
fn emit_sd_sp(out: &mut String, reg: &str, off: i64) {
    if fits_imm12(off) {
        out.push_str(&format!("  sd {}, {}(sp)\n", reg, off));
    } else {
        out.push_str(&format!("  li t5, {}\n  add t5, sp, t5\n  sd {}, 0(t5)\n", off, reg));
    }
}
fn emit_sp_add(out: &mut String, delta: i64) {
    if fits_imm12(delta) {
        out.push_str(&format!("  addi sp, sp, {}\n", delta));
    } else {
        out.push_str(&format!("  li t5, {}\n  add sp, sp, t5\n", delta));
    }
}

pub(crate) fn emit_generic(bytes: &[u8]) -> Result<(String, Vec<String>, String), String> {
    let m = parse(bytes)?;
    let mut asm = String::new();
    let mut ops_used: Vec<String> = Vec::new();
    let runtime_abi = m.imports.iter().any(|(n, _)| n.starts_with("zkrt_"));
    let max_pages = m.mem_max.map(|x| x.min(MAX_PAGES)).unwrap_or(MAX_PAGES);
    // globals in .data
    asm.push_str(".data\n");
    if !m.globals.is_empty() {
        asm.push_str(".align 3\nzf_globals:\n");
        for g in &m.globals { asm.push_str(&format!("  .quad {}\n", g.init)); }
    }
    asm.push_str(&format!(".globl zf_mem_pages\n.align 3\nzf_mem_pages:\n  .quad {}\n", m.mem_min));
    asm.push_str(".text\n");
    for (fi, f) in m.funcs.iter().enumerate() {
        let ty = &m.types[f.type_idx];
        if ty.params.len() > 8 { return Err("too many params".into()); }
        if ty.results.len() > 1 { return Err("multi-value returns unsupported".into()); }
        let nparams = ty.params.len();
        let nlocals = f.nlocals;
        let maxd = max_stack(&m, f) as usize;
        let frame = (((nlocals + maxd + 1) * 8) + 15) & !15;
        let ra_off = ((nlocals + maxd) * 8) as i64;
        let slot = |idx: usize| -> i64 { (idx * 8) as i64 };
        let st = |depth: usize| -> i64 { ((nlocals + depth) * 8) as i64 };
        let label = sym(fi, &m);
        asm.push_str(&format!(".globl {label}\n{label}:\n", label = label));
        emit_sp_add(&mut asm, -(frame as i64));
        emit_sd_sp(&mut asm, "ra", ra_off);
        for i in 0..nparams {
            emit_sd_sp(&mut asm, &format!("a{}", i), slot(i));
        }
        #[derive(Clone)]
        struct Frame { kind: u8, height: usize, nres: usize, label_start: String, label_end: String, outer_dead: bool, seen_else: bool }
        let mut frames: Vec<Frame> = Vec::new();
        let mut depth: usize = 0;
        let mut dead = false;
        let mut lbl_id = 0usize;
        let mut next_label = || { lbl_id += 1; format!(".Lzf_{}_{}", fi, lbl_id) };
        let load_slot = |out: &mut String, reg: &str, off: i64| { emit_ld_sp(out, reg, off); };
        let load_stack = |out: &mut String, reg: &str, depth_idx: usize| { emit_ld_sp(out, reg, st(depth_idx)); };
        let store_stack = |out: &mut String, reg: &str, depth_idx: usize| { emit_sd_sp(out, reg, st(depth_idx)); };
        let trap = |out: &mut String, code: i32| {
            out.push_str(&format!("  li a0, {}\n  call wasm_trap\n", code));
        };
        let mut i = 0usize;
        while i < f.instrs.len() {
            let ins = &f.instrs[i];
            i += 1;
            let op = ins.op;
            if !dead || matches!(op, 0x05 | 0x0b) {
                ops_used.push(op_name(op).to_string());
            }
            if runtime_abi && !dead {
                let cost = zkvm_runtime::cycle_cost(op_name(op));
                asm.push_str(&format!("  li a0, {}\n  call zkrt_op\n  bnez a0, 1f\n  li a0, 0\n", cost));
                emit_ld_sp(&mut asm, "ra", ra_off);
                emit_sp_add(&mut asm, frame as i64);
                asm.push_str("  ret\n1:\n");
            }
            // control instructions are processed even while dead
            match op {
                0x02 | 0x03 | 0x04 => {
                    let outer_dead = dead;
                    if op == 0x04 {
                        if !dead {
                            depth = depth.saturating_sub(1);
                            load_stack(&mut asm, "t0", depth);
                        }
                    }
                    let nr = block_nres(ins.bt, &m)?;
                    let ls = next_label();
                    let le = next_label();
                    if !outer_dead {
                        if op == 0x04 {
                            asm.push_str(&format!("  beqz t0, {}\n", ls));
                        } else if op == 0x03 {
                            asm.push_str(&format!("{}:\n", ls));
                        }
                    }
                    frames.push(Frame { kind: op, height: depth, nres: nr, label_start: ls, label_end: le, outer_dead, seen_else: false });
                }
                0x05 => {
                    let fr = frames.last_mut().ok_or("else without if")?;
                    if fr.kind != 0x04 { return Err("else outside if".into()); }
                    if !fr.outer_dead {
                        asm.push_str(&format!("  j {}\n{}:\n", fr.label_end, fr.label_start));
                    }
                    fr.seen_else = true;
                    dead = fr.outer_dead;
                    depth = fr.height;
                }
                0x0b => {
                    if let Some(fr) = frames.pop() {
                        if !fr.outer_dead {
                            if fr.kind == 0x04 {
                                if !fr.seen_else { asm.push_str(&format!("{}:\n", fr.label_start)); }
                                asm.push_str(&format!("{}:\n", fr.label_end));
                            } else {
                                asm.push_str(&format!("{}:\n", fr.label_end));
                            }
                        }
                        dead = fr.outer_dead;
                        depth = fr.height + fr.nres;
                    } else {
                        // function end
                        if !dead {
                            if !ty.results.is_empty() && depth > 0 {
                                load_stack(&mut asm, "t0", depth - 1);
                                asm.push_str("  mv a0, t0\n");
                            } else {
                                asm.push_str("  li a0, 0\n");
                            }
                        }
                        emit_ld_sp(&mut asm, "ra", ra_off);
                        emit_sp_add(&mut asm, frame as i64);
                        asm.push_str("  ret\n");
                    }
                }
                0x0c | 0x0d | 0x0e => {
                    if dead { continue; }
                    if op == 0x0d || op == 0x0e {
                        depth = depth.saturating_sub(1);
                        load_stack(&mut asm, "t3", depth);
                    }
                    let mut targets: Vec<usize> = Vec::new();
                    if op == 0x0e {
                        for &t in &ins.vec { targets.push(t as usize); }
                        targets.push(ins.u as usize);
                    } else {
                        targets.push(ins.u as usize);
                    }
                    let emit_br_target_slot = |out: &mut String, asm_frames: &Vec<Frame>, target_depth: usize| -> Result<(), String> {
                        if target_depth >= asm_frames.len() { return Err("br depth out of range".into()); }
                        let tf = &asm_frames[asm_frames.len() - 1 - target_depth];
                        let (lbl, arity) = if tf.kind == 0x03 { (tf.label_start.clone(), 0) } else { (tf.label_end.clone(), tf.nres) };
                        if arity > 0 {
                            // load top result then store at target height slot
                            load_stack(out, "t4", depth - arity);
                            emit_sd_sp(out, "t4", st(tf.height));
                        }
                        if op == 0x0e {
                            // compare chain handled outside; emit jmp to label
                            out.push_str(&format!("  j {}\n", lbl));
                        } else if op == 0x0d {
                            out.push_str(&format!("  j {}\n", lbl));
                        } else {
                            out.push_str(&format!("  j {}\n", lbl));
                        }
                        Ok(())
                    };
                    if op == 0x0e {
                        for (k, &td) in targets.iter().enumerate().take(targets.len() - 1) {
                            let nxt = next_label();
                            asm.push_str(&format!("  li t4, {}\n  bne t3, t4, {}\n", k, nxt));
                            emit_br_target_slot(&mut asm, &frames, td)?;
                            asm.push_str(&format!("{}:\n", nxt));
                        }
                        emit_br_target_slot(&mut asm, &frames, *targets.last().unwrap())?;
                        dead = true;
                    } else if op == 0x0d {
                        let skip = next_label();
                        asm.push_str(&format!("  beqz t3, {}\n", skip));
                        // if target is loop arity 0 no result copy; if block result copy only taken
                        let td = targets[0];
                        let tf = frames.get(frames.len().wrapping_sub(1 + td)).ok_or("br_if depth out of range")?;
                        let (lbl, arity) = if tf.kind == 0x03 { (tf.label_start.clone(), 0) } else { (tf.label_end.clone(), tf.nres) };
                        if arity > 0 {
                            load_stack(&mut asm, "t4", depth - arity);
                            emit_sd_sp(&mut asm, "t4", st(tf.height));
                        }
                        asm.push_str(&format!("  j {}\n{}:\n", lbl, skip));
                    } else {
                        emit_br_target_slot(&mut asm, &frames, targets[0])?;
                        dead = true;
                    }
                }
                0x0f => {
                    if !dead {
                        if !ty.results.is_empty() && depth > 0 {
                            load_stack(&mut asm, "t0", depth - 1);
                            asm.push_str("  mv a0, t0\n");
                        } else {
                            asm.push_str("  li a0, 0\n");
                        }
                        emit_ld_sp(&mut asm, "ra", ra_off);
                        emit_sp_add(&mut asm, frame as i64);
                        asm.push_str("  ret\n");
                        dead = true;
                    }
                }
                0x00 => { if !dead { trap(&mut asm, 0); dead = true; } }
                0x01 => {}
                _ => {
                    if dead { continue; }
                    match op {
                        0x1a => { depth = depth.saturating_sub(1); }
                        0x1b => {
                            depth = depth.saturating_sub(3);
                            load_stack(&mut asm, "t0", depth + 2); // condition
                            load_stack(&mut asm, "t1", depth);
                            load_stack(&mut asm, "t2", depth + 1);
                            asm.push_str("  bnez t0, 1f\n  mv t1, t2\n1:\n");
                            store_stack(&mut asm, "t1", depth);
                            depth += 1;
                        }
                        0x20 => {
                            let idx = ins.u as usize;
                            if idx >= nlocals { return Err("local index out of range".into()); }
                            load_slot(&mut asm, "t0", slot(idx));
                            store_stack(&mut asm, "t0", depth);
                            depth += 1;
                        }
                        0x21 => {
                            depth = depth.saturating_sub(1);
                            load_stack(&mut asm, "t0", depth);
                            let idx = ins.u as usize;
                            if idx >= nlocals { return Err("local index out of range".into()); }
                            emit_sd_sp(&mut asm, "t0", slot(idx));
                        }
                        0x22 => {
                            let idx = ins.u as usize;
                            if idx >= nlocals { return Err("local index out of range".into()); }
                            load_stack(&mut asm, "t0", depth - 1);
                            emit_sd_sp(&mut asm, "t0", slot(idx));
                        }
                        0x23 => {
                            let idx = ins.u as usize;
                            if idx >= m.globals.len() { return Err("global index out of range".into()); }
                            asm.push_str(&format!("  la t0, zf_globals\n  addi t0, t0, {}\n  ld t0, 0(t0)\n", idx * 8));
                            store_stack(&mut asm, "t0", depth);
                            depth += 1;
                        }
                        0x24 => {
                            depth = depth.saturating_sub(1);
                            load_stack(&mut asm, "t0", depth);
                            let idx = ins.u as usize;
                            if idx >= m.globals.len() { return Err("global index out of range".into()); }
                            asm.push_str(&format!("  la t1, zf_globals\n  addi t1, t1, {}\n  sd t0, 0(t1)\n", idx * 8));
                        }
                        0x41 => {
                            asm.push_str(&format!("  li t0, {}\n", ins.s));
                            store_stack(&mut asm, "t0", depth);
                            depth += 1;
                        }
                        0x42 => {
                            asm.push_str(&format!("  li t0, {}\n", ins.s));
                            store_stack(&mut asm, "t0", depth);
                            depth += 1;
                        }
                        0x43 => {
                            let b = canonical_f32_bits(ins.s as i32);
                            asm.push_str(&format!("  li t0, {}\n", b as u32));
                            store_stack(&mut asm, "t0", depth);
                            depth += 1;
                        }
                        0x44 => {
                            let b = canonical_f64_bits(ins.s);
                            asm.push_str(&format!("  li t0, {}\n", b));
                            store_stack(&mut asm, "t0", depth);
                            depth += 1;
                        }
                        0x10 => {
                            let callee = ins.u as usize;
                            let is_import = callee < m.imports.len();
                            let (ct, symname) = if is_import {
                                let (name, tidx) = &m.imports[callee];
                                (&m.types[*tidx], import_sym(name))
                            } else {
                                let di = callee - m.imports.len();
                                if di >= m.funcs.len() { return Err("call index out of range".into()); }
                                (&m.types[m.funcs[di].type_idx], sym(di, &m))
                            };
                            if ct.params.len() > 8 || ct.results.len() > 1 { return Err("call arity unsupported".into()); }
                            let n = ct.params.len();
                            depth = depth.saturating_sub(n);
                            for k in 0..n {
                                load_stack(&mut asm, &format!("a{}", k), depth + k);
                            }
                            if runtime_abi && !is_import {
                                asm.push_str("  call zkrt_enter_call\n  bnez a0, 1f\n  li a0, 0\n");
                                emit_ld_sp(&mut asm, "ra", ra_off);
                                emit_sp_add(&mut asm, frame as i64);
                                asm.push_str("  ret\n1:\n");
                            }
                            asm.push_str(&format!("  call {}\n", symname));
                            if runtime_abi && !is_import {
                                asm.push_str("  call zkrt_leave_call\n");
                            }
                            if !ct.results.is_empty() {
                                store_stack(&mut asm, "a0", depth);
                                depth += 1;
                            }
                        }
                        0x11 => { trap(&mut asm, 7); dead = true; }
                        0x28..=0x3e => {
                            let is_store = op >= 0x36;
                            let width: i64 = match op {
                                0x28 | 0x2a | 0x34 | 0x36 | 0x38 | 0x3e => 4,
                                0x29 | 0x2b | 0x35 | 0x37 | 0x39 => 8,
                                0x2c | 0x2d | 0x3a | 0x3c => 1,
                                0x2e | 0x2f | 0x3b | 0x3d => 2,
                                0x30 | 0x31 | 0x32 | 0x33 => 1, // i64 load8/16/32 handled width below
                                _ => 4,
                            };
                            let width = match op {
                                0x30 | 0x31 => 1,
                                0x32 | 0x33 => 2,
                                _ => width,
                            };
                            let off = ins.u as i64;
                            if is_store {
                                depth = depth.saturating_sub(2);
                                load_stack(&mut asm, "t1", depth + 1); // value
                                load_stack(&mut asm, "t0", depth);     // addr
                            } else {
                                depth = depth.saturating_sub(1);
                                load_stack(&mut asm, "t0", depth);
                            }
                            asm.push_str(&format!("  li t2, {}\n  add t0, t0, t2\n  li t2, {}\n  add t0, t0, t2\n", MEM_BASE, off));
                            // bounds check: MEM_BASE <= t0 and t0+width <= MEM_BASE + pages*65536
                            if runtime_abi {
                                let fail = format!(".Lzf_memfail_{}_{}", fi, i);
                                asm.push_str(&format!("  li t2, {}\n  la t4, zf_mem_pages\n  ld t4, 0(t4)\n  slli t4, t4, 16\n  add t4, t4, t2\n  addi t3, t0, {}\n  bltu t0, t2, {}\n  bltu t4, t3, {}\n", MEM_BASE, width, fail, fail));
                                // handled below after mnemonic by jumping ok/fail labels
                            } else {
                                asm.push_str(&format!("  li t2, {}\n  la t4, zf_mem_pages\n  ld t4, 0(t4)\n  slli t4, t4, 16\n  add t4, t4, t2\n  addi t3, t0, {}\n  bltu t0, t2, 1f\n  bltu t4, t3, 1f\n", MEM_BASE, width));
                            }
                            // Wasm loads/stores are unaligned-safe in the runtime
                            // ABI integration path (bytewise assembly/extraction so
                            // RV64I never takes a misaligned-traffic trap); the
                            // default emit path keeps its existing mnemonics.
                            if runtime_abi {
                                let seq = if is_store {
                                    let bytes = width as usize;
                                    let mut q = String::new();
                                    for k in 0..bytes {
                                        q.push_str(&format!("  sb t1, {}(t0)\n", k));
                                        if k + 1 < bytes { q.push_str("  srli t1, t1, 8\n"); }
                                    }
                                    q
                                } else {
                                    let bytes = width as usize;
                                    let signed = matches!(op, 0x28 | 0x2c | 0x2e | 0x30 | 0x32 | 0x34);
                                    let mut q = String::new();
                                    if bytes == 1 {
                                        q.push_str(if signed { "  lb t0, 0(t0)\n" } else { "  lbu t0, 0(t0)\n" });
                                    } else {
                                        q.push_str("  mv t5, t0\n  li t0, 0\n");
                                        for k in 0..bytes {
                                            q.push_str(&format!("  lbu t2, {}(t5)\n", k));
                                            if k > 0 { q.push_str(&format!("  slli t2, t2, {}\n", 8 * k)); }
                                            q.push_str("  or t0, t0, t2\n");
                                        }
                                        if signed && bytes < 8 {
                                            let sh = 64 - 8 * bytes;
                                            q.push_str(&format!("  slli t0, t0, {}\n  srai t0, t0, {}\n", sh, sh));
                                        }
                                    }
                                    q
                                };
                                let fail = format!(".Lzf_memfail_{}_{}", fi, i);
                                let ok = format!(".Lzf_memok_{}_{}", fi, i);
                                asm.push_str(&format!("{}  j {}\n{}:\n  call zkrt_memory_limit_fault\n  li a0, 0\n", seq, ok, fail));
                                emit_ld_sp(&mut asm, "ra", ra_off);
                                emit_sp_add(&mut asm, frame as i64);
                                asm.push_str(&format!("  ret\n{}:\n", ok));
                            } else {
                                let mnem = match op {
                                    0x28 => "lw t0, 0(t0)\n  addiw t0, t0, 0",
                                    0x29 => "ld t0, 0(t0)",
                                    0x2a => "lwu t0, 0(t0)",
                                    0x2b => "ld t0, 0(t0)",
                                    0x2c => "lb t0, 0(t0)\n  addiw t0, t0, 0",
                                    0x2d => "lbu t0, 0(t0)",
                                    0x2e => "lh t0, 0(t0)\n  addiw t0, t0, 0",
                                    0x2f => "lhu t0, 0(t0)",
                                    0x30 => "lb t0, 0(t0)",
                                    0x31 => "lbu t0, 0(t0)",
                                    0x32 => "lh t0, 0(t0)",
                                    0x33 => "lhu t0, 0(t0)",
                                    0x34 => "lwu t0, 0(t0)",
                                    0x35 => "ld t0, 0(t0)",
                                    0x36 => "sw t1, 0(t0)",
                                    0x37 => "sd t1, 0(t0)",
                                    0x38 => "sw t1, 0(t0)",
                                    0x39 => "sd t1, 0(t0)",
                                    0x3a => "sb t1, 0(t0)",
                                    0x3b => "sh t1, 0(t0)",
                                    0x3c => "sb t1, 0(t0)",
                                    0x3d => "sh t1, 0(t0)",
                                    0x3e => "sw t1, 0(t0)",
                                    _ => "nop",
                                };
                                asm.push_str(&format!("  {}\n  j 2f\n1:\n", mnem));
                                trap(&mut asm, 3);
                                asm.push_str("2:\n");
                            }
                            if !is_store { store_stack(&mut asm, "t0", depth); depth += 1; }
                        }
                        0x3f => {
                            asm.push_str("  la t0, zf_mem_pages\n  ld t0, 0(t0)\n");
                            store_stack(&mut asm, "t0", depth);
                            depth += 1;
                        }
                        0x40 => {
                            depth = depth.saturating_sub(1);
                            load_stack(&mut asm, "t0", depth); // delta
                            asm.push_str(&format!("  la t1, zf_mem_pages\n  ld t2, 0(t1)\n  add t3, t2, t0\n  li t4, {}\n  bltu t4, t3, 1f\n  sd t3, 0(t1)\n  mv t0, t2\n  j 2f\n1:\n", max_pages));
                            // For memory.grow at ceiling spec says defined MEMORY_LIMIT outcome; emit trap
                            // after leaving old size? We trap per F-04.2c.
                            trap(&mut asm, 5);
                            asm.push_str("2:\n");
                            store_stack(&mut asm, "t0", depth);
                            depth += 1;
                        }
                        0x45 => {
                            depth = depth.saturating_sub(1);
                            load_stack(&mut asm, "t1", depth);
                            asm.push_str("  seqz t0, t1\n");
                            store_stack(&mut asm, "t0", depth);
                            depth += 1;
                        }
                        0x50 => {
                            depth = depth.saturating_sub(1);
                            load_stack(&mut asm, "t1", depth);
                            asm.push_str("  seqz t0, t1\n");
                            store_stack(&mut asm, "t0", depth);
                            depth += 1;
                        }
                        // i32 comparisons
                        0x46..=0x4f => {
                            depth = depth.saturating_sub(2);
                            load_stack(&mut asm, "t1", depth);
                            load_stack(&mut asm, "t2", depth + 1);
                            match op {
                                0x46 => asm.push_str("  xor t0, t1, t2\n  seqz t0, t0\n"),
                                0x47 => asm.push_str("  xor t0, t1, t2\n  snez t0, t0\n"),
                                0x48 => asm.push_str("  slt t0, t1, t2\n"),
                                0x49 => asm.push_str("  li t3, 1\n  slli t3, t3, 32\n  addi t3, t3, -1\n  and t1, t1, t3\n  and t2, t2, t3\n  sltu t0, t1, t2\n"),
                                0x4a => asm.push_str("  slt t0, t2, t1\n"),
                                0x4b => asm.push_str("  li t3, 1\n  slli t3, t3, 32\n  addi t3, t3, -1\n  and t1, t1, t3\n  and t2, t2, t3\n  sltu t0, t2, t1\n"),
                                0x4c => asm.push_str("  slt t0, t2, t1\n  xori t0, t0, 1\n"),
                                0x4d => asm.push_str("  li t3, 1\n  slli t3, t3, 32\n  addi t3, t3, -1\n  and t1, t1, t3\n  and t2, t2, t3\n  sltu t0, t2, t1\n  xori t0, t0, 1\n"),
                                0x4e => asm.push_str("  slt t0, t1, t2\n  xori t0, t0, 1\n"),
                                _ => asm.push_str("  li t3, 1\n  slli t3, t3, 32\n  addi t3, t3, -1\n  and t1, t1, t3\n  and t2, t2, t3\n  sltu t0, t1, t2\n  xori t0, t0, 1\n"),
                            }
                            store_stack(&mut asm, "t0", depth);
                            depth += 1;
                        }
                        // i64 comparisons
                        0x51..=0x5a => {
                            depth = depth.saturating_sub(2);
                            load_stack(&mut asm, "t1", depth);
                            load_stack(&mut asm, "t2", depth + 1);
                            match op {
                                0x51 => asm.push_str("  xor t0, t1, t2\n  seqz t0, t0\n"),
                                0x52 => asm.push_str("  xor t0, t1, t2\n  snez t0, t0\n"),
                                0x53 => asm.push_str("  slt t0, t1, t2\n"),
                                0x54 => asm.push_str("  sltu t0, t1, t2\n"),
                                0x55 => asm.push_str("  slt t0, t2, t1\n"),
                                0x56 => asm.push_str("  sltu t0, t2, t1\n"),
                                0x57 => asm.push_str("  slt t0, t2, t1\n  xori t0, t0, 1\n"),
                                0x58 => asm.push_str("  sltu t0, t2, t1\n  xori t0, t0, 1\n"),
                                0x59 => asm.push_str("  slt t0, t1, t2\n  xori t0, t0, 1\n"),
                                _ => asm.push_str("  sltu t0, t1, t2\n  xori t0, t0, 1\n"),
                            }
                            store_stack(&mut asm, "t0", depth);
                            depth += 1;
                        }
                        // float comparisons call runtime
                        0x5b..=0x66 => {
                            depth = depth.saturating_sub(2);
                            load_stack(&mut asm, "a0", depth);
                            load_stack(&mut asm, "a1", depth + 1);
                            let suffix = match op {
                                0x5b | 0x61 => "eq", 0x5c | 0x62 => "ne", 0x5d | 0x63 => "lt",
                                0x5e | 0x64 => "gt", 0x5f | 0x65 => "le",
                                _ => "ge",
                            };
                            let kind = if op <= 0x60 { "f32" } else { "f64" };
                            asm.push_str(&format!("  call wasm_fcmp_{}.{}\n", kind, suffix));
                            store_stack(&mut asm, "a0", depth);
                            depth += 1;
                        }
                        // i32 unary bit ops
                        0x67..=0x69 => {
                            depth = depth.saturating_sub(1);
                            load_stack(&mut asm, "a0", depth);
                            let nm = match op { 0x67 => "i32.clz", 0x68 => "i32.ctz", _ => "i32.popcnt" };
                            asm.push_str(&format!("  call wasm_bit_{}\n", nm));
                            store_stack(&mut asm, "a0", depth);
                            depth += 1;
                        }
                        // i32 binary ops
                        0x6a..=0x78 => {
                            depth = depth.saturating_sub(2);
                            load_stack(&mut asm, "t1", depth);
                            load_stack(&mut asm, "t2", depth + 1);
                            match op {
                                0x6a => asm.push_str("  addw t0, t1, t2\n"),
                                0x6b => asm.push_str("  subw t0, t1, t2\n"),
                                0x6c => asm.push_str("  mv a0, t1\n  mv a1, t2\n  li a7, 1\n  ecall\n  slli t0, a0, 32\n  srai t0, t0, 32\n"),
                                0x6d | 0x6e | 0x6f | 0x70 => {
                                    // div/rem: trap checks then unsigned/signed helpers
                                    let signed = matches!(op, 0x6d | 0x6f);
                                    let rem = matches!(op, 0x6f | 0x70);
                                    asm.push_str("  beqz t2, 3f\n");
                                    if signed {
                                        // trap INT_MIN / -1
                                        asm.push_str(&format!("  li t3, {}\n  bne t1, t3, 4f\n  li t4, -1\n  bne t2, t4, 4f\n", i32::MIN));
                                        if rem { asm.push_str("  li t0, 0\n  j 5f\n"); }
                                        else { asm.push_str("  j 3f\n"); }
                                        asm.push_str("4:\n");
                                        // abs(t1) sign, abs(t2)
                                        asm.push_str("  srai t3, t1, 31\n  xor t4, t1, t3\n  sub t4, t4, t3\n  srai t5, t2, 31\n  xor t6, t2, t5\n  sub a2, t6, t5\n  mv a0, t4\n  mv a1, a2\n  li a7, 2\n  ecall\n");
                                        if rem {
                                            // remainder sign follows dividend t1 sign
                                            asm.push_str("  srai t3, t1, 31\n  xor a0, a1, t3\n  sub a0, a0, t3\n  mv t0, a0\n");
                                        } else {
                                            asm.push_str("  xor t3, t1, t2\n  srai t3, t3, 31\n  xor a0, a0, t3\n  sub a0, a0, t3\n  mv t0, a0\n");
                                        }
                                    } else {
                                        // unsigned 32: zero-extend operands
                                        asm.push_str("  slli t1, t1, 32\n  srli t1, t1, 32\n  slli t2, t2, 32\n  srli t2, t2, 32\n  mv a0, t1\n  mv a1, t2\n  li a7, 2\n  ecall\n");
                                        asm.push_str(if rem { "  mv t0, a1\n" } else { "  mv t0, a0\n" });
                                    }
                                    asm.push_str("  slli t0, t0, 32\n  srai t0, t0, 32\n  j 5f\n3:\n");
                                    trap(&mut asm, 1);
                                    asm.push_str("5:\n");
                                }
                                0x71 => asm.push_str("  and t0, t1, t2\n  slli t0, t0, 32\n  srai t0, t0, 32\n"),
                                0x72 => asm.push_str("  or t0, t1, t2\n  slli t0, t0, 32\n  srai t0, t0, 32\n"),
                                0x73 => asm.push_str("  xor t0, t1, t2\n  slli t0, t0, 32\n  srai t0, t0, 32\n"),
                                0x74 => asm.push_str("  sllw t0, t1, t2\n"),
                                0x75 => asm.push_str("  sraw t0, t1, t2\n"),
                                0x76 => asm.push_str("  srlw t0, t1, t2\n"),
                                0x77 => asm.push_str("  andi t2, t2, 31\n  li t3, 32\n  sub t3, t3, t2\n  sllw t0, t1, t2\n  srlw t3, t1, t3\n  or t0, t0, t3\n"),
                                0x78 => asm.push_str("  andi t2, t2, 31\n  li t3, 32\n  sub t3, t3, t2\n  srlw t0, t1, t2\n  sllw t3, t1, t3\n  or t0, t0, t3\n"),
                                _ => {}
                            }
                            store_stack(&mut asm, "t0", depth);
                            depth += 1;
                        }
                        // i64 unary bit ops
                        0x79..=0x7b => {
                            depth = depth.saturating_sub(1);
                            load_stack(&mut asm, "a0", depth);
                            let nm = match op { 0x79 => "i64.clz", 0x7a => "i64.ctz", _ => "i64.popcnt" };
                            asm.push_str(&format!("  call wasm_bit_{}\n", nm));
                            store_stack(&mut asm, "a0", depth);
                            depth += 1;
                        }
                        // i64 binary ops
                        0x7c..=0x8a => {
                            depth = depth.saturating_sub(2);
                            load_stack(&mut asm, "t1", depth);
                            load_stack(&mut asm, "t2", depth + 1);
                            match op {
                                0x7c => asm.push_str("  add t0, t1, t2\n"),
                                0x7d => asm.push_str("  sub t0, t1, t2\n"),
                                0x7e => asm.push_str("  mv a0, t1\n  mv a1, t2\n  li a7, 1\n  ecall\n  mv t0, a0\n"),
                                0x7f | 0x80 | 0x81 | 0x82 => {
                                    let signed = matches!(op, 0x7f | 0x81);
                                    let rem = matches!(op, 0x81 | 0x82);
                                    asm.push_str("  beqz t2, 3f\n");
                                    if signed {
                                        asm.push_str("  li t3, -9223372036854775808\n  bne t1, t3, 4f\n  li t4, -1\n  bne t2, t4, 4f\n");
                                        if rem { asm.push_str("  li t0, 0\n  j 5f\n"); } else { asm.push_str("  j 3f\n"); }
                                        asm.push_str("4:\n  srai t3, t1, 63\n  xor t4, t1, t3\n  sub t4, t4, t3\n  srai t5, t2, 63\n  xor t6, t2, t5\n  sub a2, t6, t5\n  mv a0, t4\n  mv a1, a2\n  li a7, 2\n  ecall\n");
                                        if rem {
                                            asm.push_str("  srai t3, t1, 63\n  xor a0, a1, t3\n  sub a0, a0, t3\n  mv t0, a0\n");
                                        } else {
                                            asm.push_str("  xor t3, t1, t2\n  srai t3, t3, 63\n  xor a0, a0, t3\n  sub a0, a0, t3\n  mv t0, a0\n");
                                        }
                                    } else {
                                        asm.push_str("  mv a0, t1\n  mv a1, t2\n  li a7, 2\n  ecall\n");
                                        asm.push_str(if rem { "  mv t0, a1\n" } else { "  mv t0, a0\n" });
                                    }
                                    asm.push_str("  j 5f\n3:\n");
                                    trap(&mut asm, 1);
                                    asm.push_str("5:\n");
                                }
                                0x83 => asm.push_str("  and t0, t1, t2\n"),
                                0x84 => asm.push_str("  or t0, t1, t2\n"),
                                0x85 => asm.push_str("  xor t0, t1, t2\n"),
                                0x86 => asm.push_str("  sll t0, t1, t2\n"),
                                0x87 => asm.push_str("  sra t0, t1, t2\n"),
                                0x88 => asm.push_str("  srl t0, t1, t2\n"),
                                0x89 => asm.push_str("  andi t2, t2, 63\n  li t3, 64\n  sub t3, t3, t2\n  sll t0, t1, t2\n  srl t3, t1, t3\n  or t0, t0, t3\n"),
                                0x8a => asm.push_str("  andi t2, t2, 63\n  li t3, 64\n  sub t3, t3, t2\n  srl t0, t1, t2\n  sll t3, t1, t3\n  or t0, t0, t3\n"),
                                _ => {}
                            }
                            store_stack(&mut asm, "t0", depth);
                            depth += 1;
                        }
                        // f32 unary/binary
                        0x8b..=0x98 => {
                            let unary = op <= 0x91;
                            let name = f_op_name(op, true);
                            if unary {
                                depth = depth.saturating_sub(1);
                                load_stack(&mut asm, "a0", depth);
                            } else {
                                depth = depth.saturating_sub(2);
                                load_stack(&mut asm, "a0", depth);
                                load_stack(&mut asm, "a1", depth + 1);
                            }
                            asm.push_str(&format!("  call wasm_softfloat_{}\n", name));
                            store_stack(&mut asm, "a0", depth);
                            depth += 1;
                        }
                        // f64 unary/binary
                        0x99..=0xa6 => {
                            let unary = op <= 0x9f;
                            let name = f_op_name(op, false);
                            if unary {
                                depth = depth.saturating_sub(1);
                                load_stack(&mut asm, "a0", depth);
                            } else {
                                depth = depth.saturating_sub(2);
                                load_stack(&mut asm, "a0", depth);
                                load_stack(&mut asm, "a1", depth + 1);
                            }
                            asm.push_str(&format!("  call wasm_softfloat_{}\n", name));
                            store_stack(&mut asm, "a0", depth);
                            depth += 1;
                        }
                        // conversions / reinterprets
                        0xa7..=0xbf => {
                            depth = depth.saturating_sub(1);
                            load_stack(&mut asm, "t1", depth);
                            match op {
                                0xa7 => asm.push_str("  addiw t0, t1, 0\n"),
                                0xac => asm.push_str("  mv t0, t1\n"),
                                0xad => asm.push_str("  slli t0, t1, 32\n  srli t0, t0, 32\n"),
                                0xbc => asm.push_str("  addiw t0, t1, 0\n"),
                                0xbd => asm.push_str("  mv t0, t1\n"),
                                0xbe => asm.push_str("  mv t0, t1\n"),
                                0xbf => asm.push_str("  mv t0, t1\n"),
                                _ => {
                                    let nm = op_name(op);
                                    asm.push_str(&format!("  mv a0, t1\n  call wasm_conv_{}\n  mv t0, a0\n", nm));
                                }
                            }
                            store_stack(&mut asm, "t0", depth);
                            depth += 1;
                        }
                        _ => return Err(format!("generic emitter: unhandled opcode 0x{op:02x}")),
                    }
                }
            }
        }
        // if function body ended without 0x0b (malformed) synthesize exit
        if !asm.trim_end().ends_with("ret") {
            asm.push_str("  li a0, 0\n");
            emit_ld_sp(&mut asm, "ra", ra_off);
            emit_sp_add(&mut asm, frame as i64);
            asm.push_str("  ret\n");
        }
    }
    ops_used.sort(); ops_used.dedup();
    Ok((asm, ops_used, sym(0, &m)))
}

fn op_name(op: u8) -> &'static str {
    match op {
        0x00 => "unreachable",
        0x01 => "nop",
        0x02 => "block",
        0x03 => "loop",
        0x04 => "if",
        0x05 => "else",
        0x0b => "end",
        0x0c => "br",
        0x0d => "br_if",
        0x0e => "br_table",
        0x0f => "return",
        0x10 => "call",
        0x11 => "call_indirect",
        0x1a => "drop",
        0x1b => "select",
        0x20 => "local.get",
        0x21 => "local.set",
        0x22 => "local.tee",
        0x23 => "global.get",
        0x24 => "global.set",
        0x28 => "i32.load",
        0x29 => "i64.load",
        0x2a => "f32.load",
        0x2b => "f64.load",
        0x2c => "i32.load8_s",
        0x2d => "i32.load8_u",
        0x2e => "i32.load16_s",
        0x2f => "i32.load16_u",
        0x30 => "i64.load8_s",
        0x31 => "i64.load8_u",
        0x32 => "i64.load16_s",
        0x33 => "i64.load16_u",
        0x34 => "i64.load32_s",
        0x35 => "i64.load32_u",
        0x36 => "i32.store",
        0x37 => "i64.store",
        0x38 => "f32.store",
        0x39 => "f64.store",
        0x3a => "i32.store8",
        0x3b => "i32.store16",
        0x3c => "i64.store8",
        0x3d => "i64.store16",
        0x3e => "i64.store32",
        0x3f => "memory.size",
        0x40 => "memory.grow",
        0x41 => "i32.const",
        0x42 => "i64.const",
        0x43 => "f32.const",
        0x44 => "f64.const",
        0x45 => "i32.eqz",
        0x46 => "i32.eq",
        0x47 => "i32.ne",
        0x48 => "i32.lt_s",
        0x49 => "i32.lt_u",
        0x4a => "i32.gt_s",
        0x4b => "i32.gt_u",
        0x4c => "i32.le_s",
        0x4d => "i32.le_u",
        0x4e => "i32.ge_s",
        0x4f => "i32.ge_u",
        0x50 => "i64.eqz",
        0x51 => "i64.eq",
        0x52 => "i64.ne",
        0x53 => "i64.lt_s",
        0x54 => "i64.lt_u",
        0x55 => "i64.gt_s",
        0x56 => "i64.gt_u",
        0x57 => "i64.le_s",
        0x58 => "i64.le_u",
        0x59 => "i64.ge_s",
        0x5a => "i64.ge_u",
        0x5b => "f32.eq",
        0x5c => "f32.ne",
        0x5d => "f32.lt",
        0x5e => "f32.gt",
        0x5f => "f32.le",
        0x60 => "f32.ge",
        0x61 => "f64.eq",
        0x62 => "f64.ne",
        0x63 => "f64.lt",
        0x64 => "f64.gt",
        0x65 => "f64.le",
        0x66 => "f64.ge",
        0x67 => "i32.clz",
        0x68 => "i32.ctz",
        0x69 => "i32.popcnt",
        0x6a => "i32.add",
        0x6b => "i32.sub",
        0x6c => "i32.mul",
        0x6d => "i32.div_s",
        0x6e => "i32.div_u",
        0x6f => "i32.rem_s",
        0x70 => "i32.rem_u",
        0x71 => "i32.and",
        0x72 => "i32.or",
        0x73 => "i32.xor",
        0x74 => "i32.shl",
        0x75 => "i32.shr_s",
        0x76 => "i32.shr_u",
        0x77 => "i32.rotl",
        0x78 => "i32.rotr",
        0x79 => "i64.clz",
        0x7a => "i64.ctz",
        0x7b => "i64.popcnt",
        0x7c => "i64.add",
        0x7d => "i64.sub",
        0x7e => "i64.mul",
        0x7f => "i64.div_s",
        0x80 => "i64.div_u",
        0x81 => "i64.rem_s",
        0x82 => "i64.rem_u",
        0x83 => "i64.and",
        0x84 => "i64.or",
        0x85 => "i64.xor",
        0x86 => "i64.shl",
        0x87 => "i64.shr_s",
        0x88 => "i64.shr_u",
        0x89 => "i64.rotl",
        0x8a => "i64.rotr",
        0x8b => "f32.abs",
        0x8c => "f32.neg",
        0x8d => "f32.ceil",
        0x8e => "f32.floor",
        0x8f => "f32.trunc",
        0x90 => "f32.nearest",
        0x91 => "f32.sqrt",
        0x92 => "f32.add",
        0x93 => "f32.sub",
        0x94 => "f32.mul",
        0x95 => "f32.div",
        0x96 => "f32.min",
        0x97 => "f32.max",
        0x98 => "f32.copysign",
        0x99 => "f64.abs",
        0x9a => "f64.neg",
        0x9b => "f64.ceil",
        0x9c => "f64.floor",
        0x9d => "f64.trunc",
        0x9e => "f64.nearest",
        0x9f => "f64.sqrt",
        0xa0 => "f64.add",
        0xa1 => "f64.sub",
        0xa2 => "f64.mul",
        0xa3 => "f64.div",
        0xa4 => "f64.min",
        0xa5 => "f64.max",
        0xa6 => "f64.copysign",
        0xa7 => "i32.wrap_i64",
        0xa8 => "i32.trunc_f32_s",
        0xa9 => "i32.trunc_f32_u",
        0xaa => "i32.trunc_f64_s",
        0xab => "i32.trunc_f64_u",
        0xac => "i64.extend_i32_s",
        0xad => "i64.extend_i32_u",
        0xae => "i64.trunc_f32_s",
        0xaf => "i64.trunc_f32_u",
        0xb0 => "i64.trunc_f64_s",
        0xb1 => "i64.trunc_f64_u",
        0xb2 => "f32.convert_i32_s",
        0xb3 => "f32.convert_i32_u",
        0xb4 => "f32.convert_i64_s",
        0xb5 => "f32.convert_i64_u",
        0xb6 => "f32.demote_f64",
        0xb7 => "f64.convert_i32_s",
        0xb8 => "f64.convert_i32_u",
        0xb9 => "f64.convert_i64_s",
        0xba => "f64.convert_i64_u",
        0xbb => "f64.promote_f32",
        0xbc => "i32.reinterpret_f32",
        0xbd => "i64.reinterpret_f64",
        0xbe => "f32.reinterpret_i32",
        0xbf => "f64.reinterpret_i64",
        _ => "wasm.op",
    }
}
fn f_op_name(op: u8, f32: bool) -> &'static str {
    if f32 {
        match op {
            0x8b => "f32.abs", 0x8c => "f32.neg", 0x8d => "f32.ceil", 0x8e => "f32.floor",
            0x8f => "f32.trunc", 0x90 => "f32.nearest", 0x91 => "f32.sqrt", 0x92 => "f32.add",
            0x93 => "f32.sub", 0x94 => "f32.mul", 0x95 => "f32.div", 0x96 => "f32.min",
            0x97 => "f32.max", _ => "f32.copysign",
        }
    } else {
        match op {
            0x99 => "f64.abs", 0x9a => "f64.neg", 0x9b => "f64.ceil", 0x9c => "f64.floor",
            0x9d => "f64.trunc", 0x9e => "f64.nearest", 0x9f => "f64.sqrt", 0xa0 => "f64.add",
            0xa1 => "f64.sub", 0xa2 => "f64.mul", 0xa3 => "f64.div", 0xa4 => "f64.min",
            0xa5 => "f64.max", _ => "f64.copysign",
        }
    }
}
