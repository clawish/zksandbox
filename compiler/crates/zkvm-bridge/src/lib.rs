//! F-04.1: wasm→RV64I mapping table (data) and totality checker.
use std::collections::BTreeMap;
use std::path::PathBuf;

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
