//! F-48e.4 slice-3e: owned `Derived`/`Execution` drop path with the proof's
//! own paged store. Checks proof-byte equality against the dense reference
//! path, `active_tables() == 0` after proving, and no leaked backing fds.

#![cfg(target_os = "linux")]

use zks_format::{decode_instance, decode_vk, encode_proof};
use zks_prover::{derived_and_execute_lean, hostmem, prove_execution_owned, prove_instance};

const ECHO_VK: &[u8] = include_bytes!("../../../../examples/echo/echo.vk");
const ECHO_INSTANCE: &[u8] = include_bytes!("../../../../examples/echo/echo.instance");
const MIB: u64 = 1 << 20;

fn open_fds() -> usize {
    std::fs::read_dir("/proc/self/fd")
        .expect("/proc/self/fd available on Linux")
        .count()
}

#[test]
fn owned_drop_path_matches_dense_proof_releases_tables_and_fds() {
    let tmp = std::env::temp_dir().join(format!("zks-3e-owned-drop-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    hostmem::init(hostmem::MemoryConfig {
        ram_bytes: 512 * MIB,
        scratch_bytes: 2 * MIB,
        scratch_dir: tmp.clone(),
    });

    let vk = decode_vk(ECHO_VK).expect("embedded echo VK parses");
    let inst = decode_instance(ECHO_INSTANCE).expect("embedded echo instance parses");
    // A=24 activates the proof's own bounded paging plan (cache 320 MiB).
    assert_eq!(vk.abi.ram_log_words, 24);
    let plan = zks_memcheck::paged::plan(vk.abi.ram_log_words as u32)
        .expect("A=24 paging plan active");
    let store = plan.store.clone();
    assert_eq!(store.active_tables(), 0);

    let fds_before = open_fds();
    let (derived, ex) = derived_and_execute_lean(&vk, &inst.input).expect("lean execution");
    let (instance, proof) = prove_execution_owned(derived, ex, &mut None).expect("owned proof");
    assert_eq!(instance, inst);
    assert_eq!(store.active_tables(), 0, "all paged tables released after proof");
    assert_eq!(open_fds(), fds_before, "no paged backing fd leaked by owned proof");

    // Dense reference path (Derived::new + execute_with_derived, no drops)
    // must emit identical proof bytes.
    let (dense_inst, dense_proof) = prove_instance(&vk, &inst.input, None).expect("dense proof");
    assert_eq!(dense_inst, inst);
    assert_eq!(
        encode_proof(&vk, &proof),
        encode_proof(&vk, &dense_proof),
        "owned drop path must not change proof bytes"
    );
    assert_eq!(store.active_tables(), 0);
    assert_eq!(open_fds(), fds_before, "no paged backing fd leaked by dense proof");
    let _ = std::fs::remove_dir_all(&tmp);
}
