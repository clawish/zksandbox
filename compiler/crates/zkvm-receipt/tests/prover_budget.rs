use zkvm_receipt::prover_budget::*;

#[test]
fn low_a_hello_proof_fits_host_budget_and_a28_is_refused_pre_proof() {
    // F-48 recalibrated model: base 256 MiB + 64 B/RAM word + 768 B/trace cycle.
    // A=20/T=1024 estimates 320.75 MiB and fits a 1 GiB host budget.
    let cfg = HostProverConfig::new(1_073_741_824);
    let adm = cfg.admit(20, 1024).expect("A=20/T=1024 must fit 1 GiB");
    assert_eq!(adm.a, 20);
    assert_eq!(adm.t, 1024);
    assert_eq!(
        adm.estimated_bytes,
        256 * 1024 * 1024 + ((1u64 << 20) * 64) + 1024 * 768
    );
    assert!(adm.estimated_bytes < 1_073_741_824);
    // The A=24 T=2^20 credit-transfer-batch estimate is 2 GiB: admitted by
    // the default ram=1g + scratch=2g pool (3 GiB), refused by a 1 GiB pool.
    let batch_est = HostProverConfig::new(3 * 1024 * 1024 * 1024)
        .estimate_footprint_bytes(24, 1 << 20)
        .unwrap();
    assert_eq!(batch_est, 2 * 1024 * 1024 * 1024);
    assert!(HostProverConfig::new(3 * 1024 * 1024 * 1024).admit(24, 1 << 20).is_ok());
    assert!(HostProverConfig::new(1024 * 1024 * 1024).admit(24, 1 << 20).is_err());

    // A=28 at a 12 GiB host cap is refused before proving, with explicit
    // out-of-model log and no receipt/status.
    let cfg12 = HostProverConfig::new(12 * 1024 * 1024 * 1024);
    let err = cfg12.admit(28, 1024).unwrap_err();
    assert!(err.is_out_of_model_host_failure());
    let log = err.failure_log();
    assert!(log.starts_with("out-of-model host failure: host prover memory budget exceeded before proving:"), "{log}");
    assert!(log.contains("A=28"));
    assert!(log.contains("padded T=1024"));
    assert!(log.contains("no proof and no receipt produced"));
    assert_eq!(err.receipt(), None);
    // Host config is outside receipt/claim fields (compile-time shape check by
    // construction: Receipt has no max_memory_bytes field; only receipt source).
    let receipt_fields = zkvm_receipt::Receipt {
        v: 2,
        image_id: "x".into(),
        artifact_hash: "x".into(),
        seal: "00".into(),
        input_hash: "x".into(),
        run_memory_limit: 1,
        output_hash: "x".into(),
        status: zkvm_runtime::Status::Ok,
        outbound_requests: "00".repeat(48),
    };
    let json = String::from_utf8(receipt_fields.to_canonical_json().unwrap()).unwrap();
    assert!(!json.contains("max_memory_bytes"));
    assert!(!json.contains("prover"));
}

#[test]
fn footprint_monotonic_and_trace_budget_selection() {
    let cfg = HostProverConfig::new(1_073_741_824);
    let f16 = cfg.estimate_footprint_bytes(16, 64).unwrap();
    let f20 = cfg.estimate_footprint_bytes(20, 64).unwrap();
    assert!(f20 > f16);
    assert_eq!(f20 - f16, (1u64 << 20) * 64 - (1u64 << 16) * 64);
    assert_eq!(cfg.estimate_footprint_bytes(2, 64).unwrap_err().is_out_of_model_host_failure(), false);
    assert_eq!(cfg.estimate_footprint_bytes(20, 100).unwrap_err().is_out_of_model_host_failure(), false);
    let t = cfg.max_padded_trace(20).unwrap();
    assert!(t >= 64 && t.is_power_of_two());
    assert!(cfg.admit(20, t).is_ok());
    let tiny = HostProverConfig::new(1024 * 1024);
    assert_eq!(tiny.max_padded_trace(20), None);
    assert!(tiny.admit(20, 64).unwrap_err().is_out_of_model_host_failure());
    let max_cycles_self = cfg.max_padded_trace(28);
    assert_eq!(max_cycles_self, None, "A=28 does not fit 1 GiB");
}

#[test]
fn f48e2_ram_budget_partition_formulas_and_refusals() {
    use zkvm_receipt::prover_budget::RandomAccessMode;
    use zkvm_receipt::prover_budget::{
        BASELINE_RAM_BYTES, FIXED_FLOOR_BYTES, M0_PINNED_WINDOW_A24_BYTES, MIN_OTHER_STREAMS_BYTES,
        MIN_STREAM_BYTES, MIN_TWIST_STREAM_BYTES,
    };
    assert_eq!(BASELINE_RAM_BYTES, 256 * MIB);
    assert_eq!(FIXED_FLOOR_BYTES, 16 * MIB);
    assert_eq!(M0_PINNED_WINDOW_A24_BYTES, 128 * MIB);
    assert_eq!(MIN_TWIST_STREAM_BYTES, 64 * MIB);
    assert_eq!(MIN_OTHER_STREAMS_BYTES, 48 * MIB);
    assert_eq!(MIN_STREAM_BYTES, 112 * MIB);

    // P-11 baseline A=24 raw random: 16 + 128 + 64 twist + 48 other = 256 MiB.
    let base = RamBudgetPartition::new(BASELINE_RAM_BYTES, 24, RandomAccessMode::Pinned);
    assert!(base.fits);
    assert_eq!(base.min_ram_bytes, BASELINE_RAM_BYTES);
    assert_eq!(base.fixed_floor_bytes, 16 * MIB);
    assert_eq!(base.pinned_window_bytes, 128 * MIB);
    assert_eq!(base.cache_streams_bytes, 112 * MIB);
    assert_eq!(base.twist_streams_bytes, 64 * MIB);
    assert_eq!(base.other_streams_bytes, 48 * MIB);
    assert_eq!(base.fixed_floor_bytes + base.pinned_window_bytes + base.cache_streams_bytes, base.ram_bytes);
    assert_eq!(base.twist_streams_bytes + base.other_streams_bytes, base.cache_streams_bytes);
    assert!(base.check_admission(1 << 16).is_ok());

    // Address-sorted access removes the 128 MiB pinned window; minimum 128 MiB.
    let sorted = RamBudgetPartition::new(128 * MIB, 24, RandomAccessMode::AddressSorted);
    assert!(sorted.fits);
    assert_eq!(sorted.pinned_window_bytes, 0);
    assert_eq!(sorted.min_ram_bytes, 128 * MIB);
    assert_eq!(sorted.cache_streams_bytes, 112 * MIB);

    // Recommended ram: 256 MiB at T=2^16 and 448 MiB at T=2^20 (P-11 range).
    assert_eq!(recommended_ram_bytes(1 << 16, 24, RandomAccessMode::Pinned), 256 * MIB);
    assert_eq!(recommended_ram_bytes(1 << 20, 24, RandomAccessMode::Pinned), 448 * MIB);
    assert_eq!(recommended_ram_bytes(1 << 20, 24, RandomAccessMode::AddressSorted), 320 * MIB);

    // Scaling at 448 MiB / 1 GiB stays within twist/other minimums and sums exactly.
    for ram in [448 * MIB, 512 * MIB, 1 << 30] {
        let p = RamBudgetPartition::new(ram, 24, RandomAccessMode::Pinned);
        assert!(p.fits);
        assert!(p.twist_streams_bytes >= MIN_TWIST_STREAM_BYTES);
        assert!(p.other_streams_bytes >= MIN_OTHER_STREAMS_BYTES);
        assert_eq!(p.fixed_floor_bytes + p.pinned_window_bytes + p.cache_streams_bytes, ram);
        assert_eq!(p.twist_streams_bytes + p.other_streams_bytes, p.cache_streams_bytes);
    }

    // Too-small RAM refuses cleanly regardless of scratch (disk cannot host a
    // pinned resident window or streaming cache), with out-of-model log.
    let bad = RamBudgetPartition::new(128 * MIB, 24, RandomAccessMode::Pinned);
    assert!(!bad.fits);
    let err = bad.check_admission(1 << 16).unwrap_err();
    assert!(err.is_out_of_model_host_failure());
    let log = err.failure_log();
    assert!(log.contains("ram partition too small"), "{log}");
    assert!(log.contains("address-sorted/chunked access"), "{log}");
    assert!(log.contains("no proof and no receipt produced"), "{log}");
    assert_eq!(err.receipt(), None);
}
