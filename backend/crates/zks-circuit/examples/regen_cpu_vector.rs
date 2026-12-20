// Regenerate reference/vectors/10-cpu/cpu.json for the production c=6 layout (F-26.8).
use std::collections::BTreeMap;
use std::path::PathBuf;
use zks_circuit::circuit::{Params, check, layout, public_inputs, stats, witness};
use zks_isa::bytecode::{COLUMNS, VirtualMachine, expand};
use serde_json::{Map, Value, json};

fn main() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../reference/vectors/10-cpu/cpu.json");
    let old: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let code: BTreeMap<u64, u32> = old["program"]["code"].as_object().unwrap().iter()
        .map(|(k, v)| (u64::from_str_radix(k, 16).unwrap(),
                       u32::from_str_radix(v.as_str().unwrap(), 16).unwrap()))
        .collect();
    let entry = u64::from_str_radix(old["program"]["entry_pc"].as_str().unwrap(), 16).unwrap();
    let p = expand(&code, entry);
    let mut vm = VirtualMachine::new(p.clone(), &BTreeMap::new(), 8);
    let vm = vm.run_padded_with_min(1000, 64).expect("vm");
    let par = Params { ram_log_words: 8, log_cycles: 6 };
    let w = witness(&vm.trace, &par, None);
    let pub_ = public_inputs(&p, vm.exit_code);
    assert!(check(&w, &pub_, &par, Some(&p)));
    let st = stats(&par);
    let rom_head: Vec<Value> = p.rom.iter().take(8).map(|r| {
        let mut m = Map::new();
        for c in COLUMNS {
            let v = r.get(c.name).unwrap();
            if v != 0 {
                m.insert(c.name.to_string(), if v > 9 { json!(format!("0x{v:x}")) } else { json!(v) });
            }
        }
        Value::Object(m)
    }).collect();
    let upc: Map<String, Value> = p.upc_of_pc.iter()
        .map(|(k, v)| (format!("{k:x}"), json!(v))).collect();
    let trace_prefix: Vec<Value> = vm.trace.iter().take(12).map(|r| json!({
        "upc": r.upc, "rd": r.rd, "v1": format!("0x{:x}", r.v1),
        "v2": format!("0x{:x}", r.v2), "rd_val": format!("0x{:x}", r.rd_val),
        "next_upc": r.next_upc
    })).collect();
    let witness_ones: Vec<Value> = w.iter().map(|row| json!(row.iter().filter(|&&b| b).count())).collect();
    let segs: Vec<Value> = layout(&par).iter().map(|s| json!({
        "name": s.name, "log_size": s.log_size, "offset": s.offset,
        "kind": s.kind.as_str(), "owner": s.owner.as_str()
    })).collect();
    let mut root: Map<String, Value> = old.as_object().unwrap().clone();
    root.insert("rom_head".into(), Value::Array(rom_head));
    root.insert("upc_of_pc".into(), Value::Object(upc));
    root.insert("cycles".into(), json!(vm.trace.len()));
    root.insert("exit_code".into(), json!(vm.exit_code));
    root.insert("trace_prefix".into(), Value::Array(trace_prefix));
    root.insert("witness_row_ones".into(), Value::Array(witness_ones));
    root.insert("public".into(), json!({"entry_upc": pub_.entry_upc, "exit_code": pub_.exit_code}));
    root.insert("stats".into(), json!({
        "cycles_per_instance": st.cycles_per_instance, "NW": st.nw, "used_bits": st.used_bits,
        "direct_bits_per_cycle": st.direct_bits_per_cycle,
        "direct_bits_per_instance_state": st.direct_bits_per_instance_state,
        "virtual_bits_per_cycle": st.virtual_bits_per_cycle,
        "s1_rows": st.s1_rows, "s2_rows": st.s2_rows,
        "s1_rows_per_cycle": st.s1_rows_per_cycle, "s2_rows_per_cycle": st.s2_rows_per_cycle,
        "s1_nnz": st.s1_nnz, "s2_nnz": st.s2_nnz
    }));
    root.insert("layout".into(), Value::Array(segs));
    std::fs::write(&path, serde_json::to_string_pretty(&Value::Object(root)).unwrap() + "\n").unwrap();
    println!("wrote {} cycles={} NW={}", path.display(), vm.trace.len(), st.nw);
}
