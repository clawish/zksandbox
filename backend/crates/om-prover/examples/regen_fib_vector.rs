// Regenerate reference/vectors/11-12/fib_ligerito_test.json using the
// vendored c=6 backend (Rust generator route for F-04p.7).
use std::collections::BTreeMap;
use std::path::PathBuf;

use om_elf::Params;
use om_format::{PcsMode, PcsProfile, encode_instance, encode_proof, encode_vk};
use om_prover::{Derived, keygen, prove_instance};
use om_transcript::Hasher;
use serde_json::{Map, Value, json};

fn hex_bytes(s: &str) -> Vec<u8> {
    (0..s.len() / 2)
        .map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).expect("hex"))
        .collect()
}
fn to_hex(b: &[u8]) -> String { b.iter().map(|x| format!("{x:02x}")).collect() }

fn main() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../reference/vectors/11-12/fib_ligerito_test.json");
    let old: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let code: BTreeMap<u64, u32> = old["program"]["code"].as_object().unwrap().iter()
        .map(|(k, w)| (u64::from_str_radix(k, 16).unwrap(),
                       u32::from_str_radix(w.as_str().unwrap(), 16).unwrap()))
        .collect();
    let entry = u64::from_str_radix(old["program"]["entry_pc"].as_str().unwrap(), 16).unwrap();
    let abi = Params {
        ram_log_words: old["abi"]["A"].as_u64().unwrap() as u32,
        input_log_words: old["abi"]["I"].as_u64().unwrap() as u32,
        output_log_words: old["abi"]["O"].as_u64().unwrap() as u32,
        max_code_words: old["abi"]["max_code"].as_u64().unwrap(),
        hash_profile: Hasher::Sha256,
    };
    let vk = keygen(
        code.clone(), entry, BTreeMap::new(), abi, PcsMode::Ligerito, PcsProfile::Test,
        old["pcs"]["r"].as_u64().unwrap() as u8,
        old["pcs"]["t"].as_u64().unwrap() as u32,
    ).expect("keygen");
    let (inst, proof) = prove_instance(&vk, b"", None).expect("prove");
    let blob = encode_proof(&vk, &proof);
    let derived = Derived::new(&vk);
    let di = derived.instance(inst.t).expect("instance");
    let mut root: Map<String, Value> = old.as_object().unwrap().clone();
    root.insert("vk_hex".into(), json!(to_hex(&encode_vk(&vk))));
    root.insert("vk_digest".into(), json!(to_hex(&vk.digest())));
    root.insert("instance_hex".into(), json!(to_hex(&encode_instance(&inst))));
    root.insert("T".into(), json!(inst.t));
    root.insert("exit_code".into(), json!(inst.exit_code));
    root.insert("output_hex".into(), json!(to_hex(&inst.output)));
    root.insert("proof_hex".into(), json!(to_hex(&blob)));
    root.insert("proof_bytes".into(), json!(blob.len()));
    root.insert("ell".into(), json!(di.ell));
    root.insert("components".into(), json!(di.layout.placements.len()));
    let out = Value::Object(root);
    let text = serde_json::to_string_pretty(&out).unwrap();
    std::fs::write(&path, text + "\n").unwrap();
    let _ = hex_bytes;
    println!("wrote {} proof_bytes={} ell={} components={} T={}",
             path.display(), blob.len(), di.ell, di.layout.placements.len(), inst.t);
}
