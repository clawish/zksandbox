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
        BASELINE_RAM_BYTES, FIXED_FLOOR_BYTES, MAX_MODELLED_A, M0_ELEM_BYTES,
        M0_PINNED_WINDOW_A24_BYTES, MIN_OTHER_STREAMS_BYTES, MIN_STREAM_BYTES,
        MIN_TWIST_STREAM_BYTES, effective_random_access_mode, logical_paged_scratch_bytes,
    };
    assert_eq!(BASELINE_RAM_BYTES, 384 * MIB);
    assert_eq!(FIXED_FLOOR_BYTES, 192 * MIB);
    assert_eq!(M0_ELEM_BYTES, 8);
    assert_eq!(M0_PINNED_WINDOW_A24_BYTES, 128 * MIB);
    assert_eq!(MIN_TWIST_STREAM_BYTES, 32 * MIB);
    assert_eq!(MIN_OTHER_STREAMS_BYTES, 32 * MIB);
    assert_eq!(MIN_STREAM_BYTES, 64 * MIB);

    // F-48e.4 baseline A=24 raw random: 192 floor + 128 pinned + 64 streams
    // (32 twist + 32 other) = 384 MiB.
    let base = RamBudgetPartition::new(BASELINE_RAM_BYTES, 24, RandomAccessMode::Pinned);
    assert!(base.fits);
    assert_eq!(base.min_ram_bytes, BASELINE_RAM_BYTES);
    assert_eq!(base.fixed_floor_bytes, 192 * MIB);
    assert_eq!(base.pinned_window_bytes, 128 * MIB);
    assert_eq!(base.cache_streams_bytes, 64 * MIB);
    assert_eq!(base.twist_streams_bytes, 32 * MIB);
    assert_eq!(base.other_streams_bytes, 32 * MIB);
    assert_eq!(base.fixed_floor_bytes + base.pinned_window_bytes + base.cache_streams_bytes, base.ram_bytes);
    assert_eq!(base.twist_streams_bytes + base.other_streams_bytes, base.cache_streams_bytes);
    assert!(base.check_admission(1 << 16).is_ok());

    // Pinned window = 8 * 2^A for A in 21..=28; A<=20 folded into fixed floor.
    let rows: &[(u32, u64)] = &[
        (20, 0),
        (22, 32 * MIB),
        (23, 64 * MIB),
        (24, 128 * MIB),
        (25, 256 * MIB),
        (28, 2 * 1024 * MIB),
    ];
    for &(a, want_pinned) in rows {
        assert_eq!(pinned_window_bytes(a, RandomAccessMode::Pinned), want_pinned, "A={a}");
        assert_eq!(pinned_window_bytes(a, RandomAccessMode::AddressSorted), 0, "A={a}");
        let min_ram = FIXED_FLOOR_BYTES + want_pinned + MIN_STREAM_BYTES;
        let p = RamBudgetPartition::new(min_ram, a, RandomAccessMode::Pinned);
        assert!(p.fits, "A={a}");
        assert_eq!(p.min_ram_bytes, min_ram, "A={a}");
        assert!(p.check_admission(1 << 16).is_ok(), "A={a}");
        assert_eq!(
            recommended_ram_bytes(1 << 16, a, RandomAccessMode::Pinned),
            min_ram,
            "A={a} T=2^16"
        );
        assert!(RamBudgetPartition::new(min_ram - 1, a, RandomAccessMode::Pinned)
            .check_admission(1 << 16)
            .is_err(), "A={a} one byte short must refuse");
    }
    assert_eq!(recommended_ram_bytes(1 << 20, 24, RandomAccessMode::Pinned), 576 * MIB);
    assert_eq!(recommended_ram_bytes(1 << 20, 24, RandomAccessMode::AddressSorted), 448 * MIB);
    assert_eq!(recommended_ram_bytes(1 << 20, 28, RandomAccessMode::Pinned), 2496 * MIB);

    // Address-sorted access removes the pinned window; minimum 256 MiB.
    let sorted = RamBudgetPartition::new(256 * MIB, 24, RandomAccessMode::AddressSorted);
    assert!(sorted.fits);
    assert_eq!(sorted.pinned_window_bytes, 0);
    assert_eq!(sorted.min_ram_bytes, 256 * MIB);
    assert_eq!(sorted.cache_streams_bytes, 64 * MIB);

    // F-48e.4 mode selection: pinned only at >=1 GiB.
    assert_eq!(effective_random_access_mode(24, 512 * MIB), RandomAccessMode::AddressSorted);
    assert_eq!(effective_random_access_mode(24, 1 << 30), RandomAccessMode::Pinned);
    // F-48e.5 exact derived logical paged scratch (A=24, CT T=2^18 / batch T=2^20).
    // Verified against `active_logical_bytes` telemetry on real proofs
    // (CT 1,265,369,088 B; batch 1,652,293,632 B at ram=256m/scratch=2g).
    let ct = zkvm_receipt::logical_paged_scratch_breakdown(24, 18);
    assert_eq!((ct.ell, ct.p_n), (29, 22));
    assert_eq!(ct.w_bits, 64 * MIB);
    assert_eq!(ct.g_bits, 64 * MIB);
    assert_eq!(ct.pcs_f, 64 * MIB);
    assert_eq!(ct.pcs_a, 64 * MIB);
    assert_eq!(ct.pcs_merkle, 96 * MIB);
    assert_eq!(ct.twist_tables, 768 * MIB);
    assert_eq!(ct.sorted_m0, 128 * MIB);
    assert_eq!(ct.pv_rom, 501_444 * 42 * 8);
    assert_eq!(ct.other_paged, 34 * MIB);
    assert_eq!(logical_paged_scratch_bytes(24, 18), 1_311_433_024);
    let batch = zkvm_receipt::logical_paged_scratch_breakdown(24, 20);
    assert_eq!((batch.ell, batch.p_n), (31, 24));
    assert_eq!(batch.w_bits, 256 * MIB);
    assert_eq!(batch.g_bits, 256 * MIB);
    assert_eq!(batch.pcs_f, 256 * MIB);
    assert_eq!(batch.pcs_a, 256 * MIB);
    assert_eq!(batch.pcs_merkle, 192 * MIB);
    assert_eq!(batch.twist_tables, 768 * MIB);
    assert_eq!(batch.sorted_m0, 128 * MIB);
    assert_eq!(batch.pv_rom, 501_444 * 42 * 8);
    assert_eq!(batch.other_paged, 136 * MIB);
    assert_eq!(logical_paged_scratch_bytes(24, 20), 1_720_377_664);

    // Scaling stays within twist/other minimums and sums exactly.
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
    assert!(log.contains("increase [memory] ram or reduce RAM needs"), "{log}");
    assert!(!log.contains("address-sorted/chunked access"), "{log}");
    assert!(log.contains("no proof and no receipt produced"), "{log}");
    assert_eq!(err.receipt(), None);

    // Non-power-of-two T and unsupported A>28 are input-validation errors,
    // not RAM-partition budget refusals.
    let invalid_t = bad.check_admission(100).unwrap_err();
    assert!(!invalid_t.is_out_of_model_host_failure());
    assert!(invalid_t.failure_log().contains("power-of-two padded T"), "{}", invalid_t.failure_log());
    let high_a = RamBudgetPartition::new(8 << 30, MAX_MODELLED_A + 1, RandomAccessMode::Pinned);
    assert!(!high_a.fits);
    let invalid_a = high_a.check_admission(1 << 16).unwrap_err();
    assert!(!invalid_a.is_out_of_model_host_failure());
    assert!(invalid_a.failure_log().contains("above the F-48e.2 ram budget model"), "{}", invalid_a.failure_log());
    assert_eq!(recommended_ram_bytes(1 << 16, MAX_MODELLED_A + 1, RandomAccessMode::Pinned), u64::MAX);
}

#[test]
fn logical_paged_scratch_admission_fits_gate_pool_and_refuses_gc_decision() {
    use zkvm_receipt::check_logical_scratch_admission;
    let pool = 256 * MIB + 2 * (1u64 << 30); // --ram 256m --scratch 2g
    let ct = check_logical_scratch_admission(24, 1 << 18, pool, 256 * MIB).unwrap();
    assert_eq!(ct.total, 1_311_433_024);
    assert_eq!(ct.cache_streams_bytes, 64 * MIB);
    let batch = check_logical_scratch_admission(24, 1 << 20, pool, 256 * MIB).unwrap();
    assert_eq!(batch.total, 1_720_377_664);
    let gc = check_logical_scratch_admission(24, 1 << 23, pool, 256 * MIB).unwrap_err();
    assert!(gc.is_out_of_model_host_failure());
    assert!(gc.failure_log().contains("logical paged scratch too large"));
    assert!(gc.failure_log().contains("no proof and no receipt produced"));
    assert!(gc.failure_log().contains("w-bits"));
    assert!(gc.failure_log().contains("g-bits"));
    assert!(gc.failure_log().contains("pcs-f"));
}
