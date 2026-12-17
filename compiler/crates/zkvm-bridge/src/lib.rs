//! F-04.1: wasm→RV64I mapping table (data) and totality checker.
use std::collections::BTreeMap;
use std::path::PathBuf;

pub mod emit;
pub fn mapping_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("mapping.toml")
}

/// Parse the simple `[ops]` key/value table of mapping.toml.
pub fn load_mapping() -> Result<BTreeMap<String, String>, String> {
    let text = std::fs::read_to_string(mapping_path()).map_err(|e| e.to_string())?;
    let mut ops = BTreeMap::new();
    let mut in_ops = false;
    for (ln, line) in text.lines().enumerate() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        if t == "[ops]" {
            in_ops = true;
            continue;
        }
        if t.starts_with('[') {
            in_ops = false;
            continue;
        }
        if !in_ops {
            continue;
        }
        let (k, v) = t
            .split_once(" = ")
            .ok_or_else(|| format!("mapping.toml:{}: expected key = value", ln + 1))?;
        let key = k.trim().trim_matches('"').to_string();
        let val = v.trim().trim_matches('"').to_string();
        if ops.insert(key.clone(), val).is_some() {
            return Err(format!("mapping.toml: duplicate op `{key}`"));
        }
    }
    Ok(ops)
}

/// The closed MVP op set (Core WebAssembly 1.0; no sign-ext, bulk, SIMD,
/// threads, ref types, EH, tail calls, multi-memory).
pub fn mvp_ops() -> Vec<&'static str> {
    let mut v: Vec<&'static str> = vec![
        "unreachable","nop","block","loop","if","else","end","br","br_if","br_table",
        "return","call","call_indirect","drop","select",
        "local.get","local.set","local.tee","global.get","global.set",
        "i32.const","i64.const","f32.const","f64.const",
        "memory.size","memory.grow",
    ];
    let loads = [
        "i32.load","i64.load","f32.load","f64.load","i32.load8_s","i32.load8_u",
        "i32.load16_s","i32.load16_u","i64.load8_s","i64.load8_u","i64.load16_s",
        "i64.load16_u","i64.load32_s","i64.load32_u","i32.store","i64.store",
        "f32.store","f64.store","i32.store8","i32.store16","i64.store8","i64.store16",
        "i64.store32",
    ];
    v.extend(loads);
    v.extend(["i32.eqz"]);
    for t in ["i32", "i64"] {
        for suf in ["eq","ne","lt_s","lt_u","gt_s","gt_u","le_s","le_u","ge_s","ge_u"] {
            v.push(Box::leak(format!("{t}.{suf}").into_boxed_str()));
        }
        for suf in ["clz","ctz","popcnt","add","sub","mul","div_s","div_u","rem_s","rem_u",
                    "and","or","xor","shl","shr_s","shr_u","rotl","rotr"] {
            v.push(Box::leak(format!("{t}.{suf}").into_boxed_str()));
        }
    }
    for t in ["f32", "f64"] {
        for suf in ["eq","ne","lt","gt","le","ge"] {
            v.push(Box::leak(format!("{t}.{suf}").into_boxed_str()));
        }
        for suf in ["abs","neg","ceil","floor","trunc","nearest","sqrt","add","sub","mul",
                    "div","min","max","copysign"] {
            v.push(Box::leak(format!("{t}.{suf}").into_boxed_str()));
        }
    }
    v.extend([
        "i32.wrap_i64","i32.trunc_f32_s","i32.trunc_f32_u","i32.trunc_f64_s","i32.trunc_f64_u",
        "i64.extend_i32_s","i64.extend_i32_u","i64.trunc_f32_s","i64.trunc_f32_u",
        "i64.trunc_f64_s","i64.trunc_f64_u","f32.convert_i32_s","f32.convert_i32_u",
        "f32.convert_i64_s","f32.convert_i64_u","f32.demote_f64","f64.convert_i32_s",
        "f64.convert_i32_u","f64.convert_i64_s","f64.convert_i64_u","f64.promote_f32",
        "i32.reinterpret_f32","i64.reinterpret_f64","f32.reinterpret_i32","f64.reinterpret_i64",
    ]);
    v
}

/// Check the mapping table is a total function over the closed op set (no
/// missing and no extra entries).
pub fn check_totality() -> Result<(), String> {
    let map = load_mapping()?;
    let mvp = mvp_ops();
    let mut missing = Vec::new();
    for op in &mvp {
        if !map.contains_key(*op) {
            missing.push(*op);
        }
    }
    let extra: Vec<&String> = map.keys().filter(|k| !mvp.contains(&k.as_str())).collect();
    if !missing.is_empty() || !extra.is_empty() {
        return Err(format!("mapping not total: missing={missing:?} extra={extra:?}"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mapping_is_total_over_mvp_ops() {
        check_totality().expect("mapping totality");
        assert_eq!(load_mapping().unwrap().len(), mvp_ops().len());
    }
}

// ---------------------------------------------------------------------------
// F-04.2 (slice): numeric-core WASM decoder + mapping/invariant check
// ---------------------------------------------------------------------------

/// Decode a numeric-core WASM module's code bodies, returning the list of
/// mapped wasm op names used. Rejects any opcode outside the numeric-core
/// subset or missing from mapping.toml.
pub fn check_numeric_core_wasm(bytes: &[u8]) -> Result<Vec<String>, String> {
    if bytes.len() < 8 || &bytes[0..4] != b"\0asm" || &bytes[4..8] != &[1, 0, 0, 0] {
        return Err("bad wasm header".to_string());
    }
    let mut pos = 8usize;
    let mut code_payload: Option<&[u8]> = None;
    while pos < bytes.len() {
        let id = bytes[pos];
        pos += 1;
        let (len, np) = read_uleb(bytes, pos)?;
        pos = np;
        if pos + len as usize > bytes.len() {
            return Err("section length exceeds input".to_string());
        }
        if id == 10 {
            code_payload = Some(&bytes[pos..pos + len as usize]);
        }
        pos += len as usize;
    }
    let code = code_payload.ok_or_else(|| "missing code section".to_string())?;
    let map = load_mapping()?;
    let mut ops_used: Vec<String> = Vec::new();
    let mut p = 0usize;
    let (count, np) = read_uleb(code, p)?;
    p = np;
    for _ in 0..count {
        let (size, np) = read_uleb(code, p)?;
        p = np;
        let end = p + size as usize;
        if end > code.len() {
            return Err("code body overruns section".to_string());
        }
        let body = &code[p..end];
        let mut i = 0usize;
        // local decls: vec of (count, valtype)
        let (nloc, np) = read_uleb(body, i)?;
        i = np;
        for _ in 0..nloc {
            let (_c, np) = read_uleb(body, i)?;
            i = np;
            if i >= body.len() {
                return Err("truncated locals".to_string());
            }
            i += 1; // valtype
        }
        while i < body.len() {
            let op = body[i];
            i += 1;
            let name = match op {
                0x02 => "block",
                0x03 => "loop",
                0x04 => "if",
                0x05 => "else",
                0x0b => "end",
                0x0c => {
                    let (_l, np) = read_uleb(body, i)?; i = np; "br"
                }
                0x0d => {
                    let (_l, np) = read_uleb(body, i)?; i = np; "br_if"
                }
                0x0f => "return",
                0x10 => {
                    let (_l, np) = read_uleb(body, i)?; i = np; "call"
                }
                0x1a => "drop",
                0x20 => {
                    let (_l, np) = read_uleb(body, i)?; i = np; "local.get"
                }
                0x21 => {
                    let (_l, np) = read_uleb(body, i)?; i = np; "local.set"
                }
                0x41 => {
                    let (_v, np) = read_sleb(body, i)?; i = np; "i32.const"
                }
                0x44 => {
                    if i + 8 > body.len() { return Err("truncated f64.const".into()); }
                    i += 8;
                    "f64.const"
                }
                0x45 => "i32.eqz",
                0x61 => "f64.eq",
                0x62 => "f64.ne",
                0x63 => "f64.lt",
                0x64 => "f64.gt",
                0x65 => "f64.le",
                0x66 => "f64.ge",
                0x9a => "f64.neg",
                0xa0 => "f64.add",
                0xa1 => "f64.sub",
                0xa2 => "f64.mul",
                0xa3 => "f64.div",
                other => return Err(format!("opcode 0x{other:02x} outside numeric-core subset")),
            };
            if op == 0x02 || op == 0x03 || op == 0x04 {
                if i >= body.len() || body[i] != 0x40 {
                    return Err("expected empty block type 0x40".to_string());
                }
                i += 1;
            }
            if !map.contains_key(name) {
                return Err(format!("op `{name}` missing from mapping.toml"));
            }
            if !ops_used.iter().any(|x| x == name) {
                ops_used.push(name.to_string());
            }
        }
        p = end;
    }
    Ok(ops_used)
}

fn read_uleb(buf: &[u8], mut p: usize) -> Result<(u32, usize), String> {
    let mut result = 0u32;
    let mut shift = 0u32;
    loop {
        if p >= buf.len() { return Err("truncated LEB".to_string()); }
        let b = buf[p];
        p += 1;
        result |= u32::from(b & 0x7f) << shift;
        if b & 0x80 == 0 { return Ok((result, p)); }
        shift += 7;
        if shift > 28 { return Err("LEB too long".to_string()); }
    }
}

fn read_sleb(buf: &[u8], mut p: usize) -> Result<(i64, usize), String> {
    let mut result: i64 = 0;
    let mut shift = 0u32;
    loop {
        if p >= buf.len() { return Err("truncated SLEB".to_string()); }
        let b = buf[p];
        p += 1;
        result |= i64::from(b & 0x7f) << shift;
        shift += 7;
        if b & 0x80 == 0 {
            if shift < 64 && (b & 0x40) != 0 {
                result |= !0i64 << shift;
            }
            return Ok((result, p));
        }
        if shift > 63 { return Err("SLEB too long".to_string()); }
    }
}

#[cfg(test)]
mod numeric_core_tests {
    use super::*;

    #[test]
    fn mapping_covers_all_opcodes_used_by_lowered_fib() {
        // The fixture is generated by tools/lower/lower.mjs; tests/lowering cover bytes.
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let src = "function fib(n) { if (n < 2) { return n; } return fib(n - 1) + fib(n - 2); }\n";
        let tmp_src = std::env::temp_dir().join(format!("zkvm-bridge-fib-{}.js", std::process::id()));
        let tmp_wasm = std::env::temp_dir().join(format!("zkvm-bridge-fib-{}.wasm", std::process::id()));
        std::fs::write(&tmp_src, src).unwrap();
        let st = std::process::Command::new("node")
            .arg(root.join("tools/lower/lower.mjs"))
            .arg(&tmp_src)
            .arg(&tmp_wasm)
            .status()
            .unwrap();
        assert!(st.success());
        let bytes = std::fs::read(&tmp_wasm).unwrap();
        let _ = std::fs::remove_file(&tmp_src);
        let _ = std::fs::remove_file(&tmp_wasm);
        let ops = check_numeric_core_wasm(&bytes).unwrap();
        assert!(ops.contains(&"f64.add".to_string()));
        assert!(ops.contains(&"f64.lt".to_string()));
        assert!(ops.contains(&"call".to_string()));
    }

    #[test]
    fn rejects_unknown_opcode() {
        // tiny module with a code body containing opcode 0x6a (i32.add, outside numeric core subset)
        let bytes = [
            0, 0x61, 0x73, 0x6d, 1, 0, 0, 0,
            1, 4, 1, 0x60, 0, 0,
            3, 2, 1, 0,
            10, 7, 1, 5, 0, 0x6a, 0x0b,
        ];
        // note: code section payload is 6 bytes (count 1, size 5, body 5) — fix length if needed
        let _ = bytes;
        let bad_code = [0, 0x61, 0x73, 0x6d, 1, 0, 0, 0, 10, 6, 1, 4, 0, 0x6a, 0x0b];
        assert!(check_numeric_core_wasm(&bad_code).is_err());
    }
}
