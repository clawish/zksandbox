//! V-02b — runtime conformance test driven entirely by the shared vector loader.
mod support;

use zkvm_runtime::math::number_to_string;
use zkvm_runtime::Status;

#[test]
fn runtime_vectors_match_shared_loader() {
    let mut executed = 0usize;
    for v in support::vectors() {
        match v.coverage_mode.as_str() {
            "runtime" => {
                if v.class == "float-edge" {
                    let value = support::eval_float_vector(v);
                    assert_eq!(Status::Ok.name(), v.expected_status, "float status {}", v.name);
                    let out = number_to_string(value);
                    support::assert_output_hash(v, out.as_bytes());
                } else {
                    let rt = support::execute_vector(v);
                    support::assert_runtime(v, &rt);
                }
                executed += 1;
            }
            "gap" => {
                assert!(!v.coverage_path.as_ref().map_or(false, |p| p.is_empty()));
                assert!(v.coverage_reason.as_ref().map_or(false, |r| !r.is_empty()));
            }
            other => panic!("unexpected coverage mode {other} for {}", v.name),
        }
    }
    assert_eq!(executed, 78, "runtime coverage must execute all mapped vectors");
    assert_eq!(support::vectors().len(), 102);
}

#[test]
fn read_input_and_seed_runtime_bindings_use_loaded_vector_values() {
    let v_in = support::vector("determinism", "determinism-readinput");
    let mut rt = support::runtime_for(v_in);
    let a = rt.read_input().unwrap();
    let b = rt.read_input().unwrap();
    assert_eq!(rt.read_string(a).unwrap(), v_in.input);
    assert_eq!(rt.read_string(b).unwrap(), v_in.input);
    assert_eq!(rt.read_string(a).unwrap(), rt.read_string(b).unwrap());
    let len_hdr = rt.memory().read_bytes(a.ptr, 4).unwrap();
    assert_eq!(len_hdr, (v_in.input.len() as u32).to_le_bytes().to_vec());
    assert_eq!(rt.memory().read_bytes(a.ptr + 4, v_in.input.len() as u64).unwrap(), v_in.input);

    let v_seed = support::vector("slot", "slot-seed-idempotent");
    let mut rt = support::runtime_for(v_seed);
    let s1 = rt.__seed().unwrap();
    let s2 = rt.__seed().unwrap();
    let want_seed = v_seed.seed.iter().map(|b| format!("{b:02x}")).collect::<String>();
    assert_eq!(rt.read_string(s1).unwrap(), want_seed.as_bytes());
    assert_eq!(rt.read_string(s2).unwrap(), want_seed.as_bytes());
}
