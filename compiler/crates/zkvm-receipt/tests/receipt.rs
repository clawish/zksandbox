use zkvm_receipt::*;
use zkvm_runtime::*;

const MANIFEST: &[u8] = br#"{"v":1,"backend":{"id":"rv64i","pcs":"ligerito","pcs_profile":"provable-120","hash_profile":"sha384","ram_log_words":28}}"#;
const SEAL: &str = "c0ffee";

fn region_bytes(artifact: &[u8], input: &[u8], seed: [u8; 32], mem: u64) -> Vec<u8> {
    InputRegion {
        artifact: artifact.to_vec(),
        input: input.to_vec(),
        seed,
        run_memory_limit: mem,
    }
    .build()
    .unwrap()
}

fn fresh_rt(mem: u64) -> (Runtime, Vec<u8>) {
    let region = region_bytes(b"artifact", b"in", [0xab; 32], mem);
    (Runtime::enter(&region).unwrap(), region)
}

struct Fixture {
    region: Vec<u8>,
    receipt: Receipt,
    receipt_bytes: Vec<u8>,
    output_bytes: Vec<u8>,
    statement: SealStatement,
}

fn fixture_ok_with_outbound() -> Fixture {
    let (mut rt, region) = fresh_rt(65536);
    let x = rt.alloc_string(b"x").unwrap();
    let obj = SlotArg::Object(vec![
        (b"b".to_vec(), SlotArg::Number(2.0)),
        (b"a".to_vec(), SlotArg::Str(x)),
    ]);
    rt.call_slot_literal("outbound.request", &[obj]).unwrap();
    let out = rt.alloc_string(b"out").unwrap();
    rt.output_write(out).unwrap();
    let receipt = Receipt::from_runtime(&rt, MANIFEST, b"artifact", SEAL).unwrap();
    let receipt_bytes = receipt.to_canonical_json().unwrap();
    let output_bytes = rt.attested_output();
    let statement = SealStatement {
        t: 64,
        input: region.clone(),
        output: output_bytes.clone(),
        exit_code: 0,
    };
    Fixture { region, receipt, receipt_bytes, output_bytes, statement }
}

#[test]
fn hash_commitments_use_domain_separation_and_sha384() {
    let seed = [0xab; 32];
    assert_eq!(
        hash::hex_encode(&hash::image_id(b"manifest")),
        "c9ff87053001d68e4ff3b3275cba1f0678e2b187abd503315cc4ff6a3337272342c5ac47b44fa602489dbb7714775be5"
    );
    assert_eq!(
        hash::hex_encode(&hash::artifact_hash(b"artifact")),
        "4cd535d67b84e7f30804cc9e41c10e3ad90496ef1ab9d3c3d546afb01e215b93d4239820f0f822b520be3edae3ebb43c"
    );
    assert_eq!(
        hash::hex_encode(&hash::input_hash(b"in", &seed)),
        "ec2692af46a5d44ad5653d839aa98ae8ceb72b931c36704618d5e381b43bfdd6b8da6c7746398a7fb26c798f01adc69e"
    );
    assert_eq!(
        hash::hex_encode(&hash::output_hash(b"out")),
        "a013594ab5a74f650ec85bf9facc655cf7ea91d2f784b4ebea9356040982bb8ad1899cf495768c1274302423e739e60d"
    );
    assert_eq!(
        hash::hex_encode(&hash::outbound_requests_digest(b"[]")),
        "562109b054cb4428fc53607b107c0acdf91de434b990a0295f516ef2aad79efc902238944e76d42f21bcf710bfa4c554"
    );
    // Labels are distinct: same bytes cannot collide across commitment types.
    assert_ne!(hash::artifact_hash(b"x"), hash::output_hash(b"x"));
}

#[test]
fn input_region_roundtrip_and_strict_parse() {
    let region = region_bytes(b"art", b"input", [7; 32], 20);
    let parsed = InputRegion::parse(&region).unwrap();
    assert_eq!(parsed.artifact, b"art");
    assert_eq!(parsed.input, b"input");
    assert_eq!(parsed.seed, [7; 32]);
    assert_eq!(parsed.run_memory_limit, 20);
    assert_eq!(parsed.build().unwrap(), region);
    for cut in 0..region.len() {
        assert!(InputRegion::parse(&region[..cut]).is_err(), "prefix {cut} accepted");
    }
    let mut trailing = region.clone();
    trailing.push(0);
    assert_eq!(InputRegion::parse(&trailing), Err(RegionError::TrailingBytes));
}

#[test]
fn receipt_fields_serialize_in_creation_order_and_roundtrip() {
    let fx = fixture_ok_with_outbound();
    let text = std::str::from_utf8(&fx.receipt_bytes).unwrap();
    let keys = [
        "\"v\":2",
        "\"image_id\":",
        "\"artifact_hash\":",
        "\"seal\":",
        "\"input_hash\":",
        "\"run_memory_limit\":",
        "\"output_hash\":",
        "\"status\":",
        "\"outbound_requests\":",
    ];
    let mut last = 0;
    for key in keys {
        let at = text.find(key).unwrap_or_else(|| panic!("missing {key}"));
        assert!(at >= last, "key {key} out of creation order");
        last = at;
    }
    let expected_digest = hash::hex_encode(&hash::outbound_requests_digest(
        br#"[{"b":2,"a":"x"}]"#,
    ));
    assert!(text.contains(&format!("\"outbound_requests\":\"{expected_digest}\"")));
    let parsed = Receipt::parse_canonical(&fx.receipt_bytes).unwrap();
    assert_eq!(parsed, fx.receipt);
    assert_eq!(parsed.to_canonical_json().unwrap(), fx.receipt_bytes);
    assert_eq!(parsed.status, Status::Ok);
    assert_eq!(parsed.seal, SEAL);
    // image_id is the manifest hash, not anything derived from the vk/seal.
    assert_eq!(
        parsed.image_id,
        hash::hex_encode(&hash::image_id(MANIFEST))
    );
    assert_eq!(parsed.outbound_requests, expected_digest);
    let att = parse_attested_output(&fx.statement.output).unwrap();
    assert_eq!(att.outbound_bytes, br#"[{"b":2,"a":"x"}]"#);
    assert_eq!(att.result_bytes, b"out");
}

#[test]
fn canonical_receipt_parser_rejects_noncanonical_and_bad_schema() {
    let fx = fixture_ok_with_outbound();
    let text = String::from_utf8(fx.receipt_bytes.clone()).unwrap();
    // Whitespace is non-canonical.
    let spaced = text.replacen(":", ": ", 1);
    assert!(matches!(
        Receipt::parse_canonical(spaced.as_bytes()),
        Err(ParseError::Canon(_))
    ));
    // Trailing bytes rejected.
    let mut trailing = fx.receipt_bytes.clone();
    trailing.push(b'\n');
    assert!(matches!(
        Receipt::parse_canonical(&trailing),
        Err(ParseError::Canon(canonical::CanonError::TrailingBytes(_)))
    ));
    // Reordered fields rejected by the receipt schema.
    let reordered = text.replacen(
        "\"v\":2,\"image_id\":",
        "\"image_id\":\"x\",\"v\":2,\"ignored\":",
        1,
    );
    assert!(Receipt::parse_canonical(reordered.as_bytes()).is_err());
    // Upper-case seal hex is non-canonical.
    let uppercase = text.replacen("\"c0ffee\"", "\"C0FFEE\"", 1);
    assert!(Receipt::parse_canonical(uppercase.as_bytes()).is_err());
    let mut r = fx.receipt.clone();
    r.outbound_requests = "zz".to_string();
    assert!(r.validate().is_err());
    let bad_ob = String::from_utf8(fx.receipt_bytes.clone()).unwrap().replacen(
        &format!("\"outbound_requests\":\"{}\"", fx.receipt.outbound_requests),
        "\"outbound_requests\":{}",
        1,
    );
    assert!(matches!(
        Receipt::parse_canonical(bad_ob.as_bytes()),
        Err(ParseError::Outbound(_))
    ));
    let mut changed = fx.receipt_bytes.clone();
    let needle = format!("\"run_memory_limit\":{}", fx.receipt.run_memory_limit);
    let at = text.find(&needle).unwrap();
    changed.drain(at..at + needle.len());
    changed.splice(at..at, b"\"run_memory_limit_extra\":0".iter().copied());
    assert!(Receipt::parse_canonical(&changed).is_err());
}

#[test]
fn every_status_produces_a_verifiable_receipt_including_internal_fault() {
    for status in Status::ALL {
        let (mut rt, region) = fresh_rt(65536);
        if status == Status::Ok {
            let out = rt.alloc_string(b"ok-output").unwrap();
            rt.output_write(out).unwrap();
        } else {
            let msg = if status == Status::Uncaught {
                "boom"
            } else {
                default_message(status)
            };
            rt.halt(status, msg);
        }
        let outcome = rt.finish();
        assert_eq!(outcome.exit_code, status.exit_code());
        let receipt = Receipt::from_runtime(&rt, MANIFEST, b"artifact", SEAL).unwrap();
        assert_eq!(receipt.status, status);
        let bytes = receipt.to_canonical_json().unwrap();
        let parsed = Receipt::parse_canonical(&bytes).unwrap();
        assert_eq!(parsed, receipt);
        let attested = rt.attested_output();
        let statement = SealStatement {
            t: 64,
            input: region.clone(),
            output: attested.clone(),
            exit_code: outcome.exit_code,
        };
        let verified = verify_receipt(
            &bytes,
            MANIFEST,
            b"artifact",
            &attested,
            &region_bytes(b"artifact", b"in", [0xab; 32], 65536),
            &statement,
            true,
        )
        .unwrap_or_else(|e| panic!("{status:?} rejected: {e}"));
        assert_eq!(verified.status, status);
    }
}

#[test]
fn exit_code_map_is_total_and_injective_over_all_nine_statuses() {
    let mut seen = std::collections::BTreeSet::new();
    let codes = [0u64, 1, 2, 3, 4, 6, 7, 8, 9];
    for (i, s) in Status::ALL.iter().enumerate() {
        assert_eq!(s.exit_code(), codes[i]);
        assert!(seen.insert(s.exit_code()));
        assert_eq!(Status::from_exit_code(s.exit_code()), Some(*s));
    }
    assert_eq!(seen.len(), 9);
    assert_eq!(Status::from_exit_code(5), None);
    assert_eq!(Status::from_exit_code(10), None);
    assert_eq!(Status::from_exit_code(u64::MAX), None);
}

#[test]
fn verifier_rejects_each_vr_rule() {
    let fx = fixture_ok_with_outbound();
    // Sanity: the honest fixture verifies.
    verify_receipt(
        &fx.receipt_bytes,
        MANIFEST,
        b"artifact",
        &fx.output_bytes,
        &fx.region,
        &fx.statement,
        true,
    )
    .unwrap();

    // VR-B1 seal does not validate.
    let e = verify_receipt(
        &fx.receipt_bytes,
        MANIFEST,
        b"artifact",
        &fx.output_bytes,
        &fx.region,
        &fx.statement,
        false,
    )
    .unwrap_err();
    assert_eq!(e.rule(), "VR-B1");

    // VR-B2 statement claim/output mismatch.
    let mut bad_statement = fx.statement.clone();
    bad_statement.output.push(b' ');
    let e = verify_receipt(
        &fx.receipt_bytes,
        MANIFEST,
        b"artifact",
        &fx.output_bytes,
        &fx.region,
        &bad_statement,
        true,
    )
    .unwrap_err();
    assert_eq!(e.rule(), "VR-B2");

    // VR-B3 image_id is not the manifest hash (e.g. some other digest).
    let mut bad_image = fx.receipt.clone();
    bad_image.image_id = hash::hex_encode(&hash::artifact_hash(b"not-the-manifest"));
    let bad_image_bytes = bad_image.to_canonical_json().unwrap();
    let e = verify_receipt(
        &bad_image_bytes,
        MANIFEST,
        b"artifact",
        &fx.output_bytes,
        &fx.region,
        &fx.statement,
        true,
    )
    .unwrap_err();
    assert_eq!(e.rule(), "VR-B3");

    // VR-B4 unsupported receipt v.
    let mut bad_v = fx.receipt.clone();
    bad_v.v = 1;
    let bad_v_bytes = bad_v.to_canonical_json().unwrap();
    let e = verify_receipt(
        &bad_v_bytes,
        MANIFEST,
        b"artifact",
        &fx.output_bytes,
        &fx.region,
        &fx.statement,
        true,
    )
    .unwrap_err();
    assert_eq!(e.rule(), "VR-B4");

    // VR-B5 malformed outbound_requests / outbound_bytes canonical JSON.
    let v5_bytes = String::from_utf8(fx.receipt_bytes.clone())
        .unwrap()
        .replacen(
            &format!("\"outbound_requests\":\"{}\"", fx.receipt.outbound_requests),
            "\"outbound_requests\":{}",
            1,
        )
        .into_bytes();
    let e = verify_receipt(
        &v5_bytes,
        MANIFEST,
        b"artifact",
        &fx.output_bytes,
        &fx.region,
        &fx.statement,
        true,
    )
    .unwrap_err();
    assert_eq!(e.rule(), "VR-B5");

    // VR-B6 supplied attested-output result bytes do not hash to output_hash.
    let att = parse_attested_output(&fx.output_bytes).unwrap();
    let wrong_att = encode_attested_output(&att.outbound_bytes, b"wrong-output");
    let e = verify_receipt(
        &fx.receipt_bytes,
        MANIFEST,
        b"artifact",
        &wrong_att,
        &fx.region,
        &fx.statement,
        true,
    )
    .unwrap_err();
    assert_eq!(e.rule(), "VR-B6");

    // VR-B5 non-canonical outbound bytes inside the attested envelope.
    let bad_att = encode_attested_output(b"{}", b"out");
    let mut bad_ob_receipt = fx.receipt.clone();
    bad_ob_receipt.outbound_requests =
        hash::hex_encode(&hash::outbound_requests_digest(b"{}"));
    let bad_ob_receipt_bytes = bad_ob_receipt.to_canonical_json().unwrap();
    let bad_ob_statement = SealStatement {
        t: 64,
        input: fx.region.clone(),
        output: bad_att.clone(),
        exit_code: 0,
    };
    let e = verify_receipt(
        &bad_ob_receipt_bytes,
        MANIFEST,
        b"artifact",
        &bad_att,
        &fx.region,
        &bad_ob_statement,
        true,
    )
    .unwrap_err();
    assert_eq!(e.rule(), "VR-B5");

    // VR-B9 malformed attested output (truncated header / overrun).
    for bad in [vec![], vec![0u8; 7], {
        let mut b = encode_attested_output(b"[]", b"out");
        b[0..8].copy_from_slice(&99u64.to_be_bytes());
        b
    }] {
        let e = verify_receipt(
            &fx.receipt_bytes,
            MANIFEST,
            b"artifact",
            &bad,
            &fx.region,
            &fx.statement,
            true,
        )
        .unwrap_err();
        assert_eq!(e.rule(), "VR-B9");
    }

    // VR-B7 exit_code outside the status image.
    let mut bad_exit = fx.statement.clone();
    bad_exit.exit_code = 10;
    let e = verify_receipt(
        &fx.receipt_bytes,
        MANIFEST,
        b"artifact",
        &fx.output_bytes,
        &fx.region,
        &bad_exit,
        true,
    )
    .unwrap_err();
    assert_eq!(e.rule(), "VR-B7");
    assert_eq!(e, VerifyError::ExitCodeOutOfImage(10));

    // VR-B7 non-OK outcome document status disagrees with receipt status.
    let (mut rt, region) = fresh_rt(65536);
    rt.halt(Status::Uncaught, "boom");
    let attested = rt.attested_output();
    let att = parse_attested_output(&attested).unwrap();
    let fake_outcome = br#"{"status":"ARRAY_BOUNDS","error":{"name":"Error","message":"array index out of bounds"}}"#;
    let fake_att = encode_attested_output(&att.outbound_bytes, fake_outcome);
    let mismatch = Receipt::from_attested(
        MANIFEST, b"artifact", b"in", &[0xab; 32], 65536, 4, &fake_att, SEAL,
    )
    .unwrap();
    let mismatch_bytes = mismatch.to_canonical_json().unwrap();
    let statement = SealStatement {
        t: 64,
        input: region.clone(),
        output: fake_att.clone(),
        exit_code: 4,
    };
    let e = verify_receipt(
        &mismatch_bytes,
        MANIFEST,
        b"artifact",
        &fake_att,
        &region,
        &statement,
        true,
    )
    .unwrap_err();
    assert_eq!(e.rule(), "VR-B7");
    assert!(matches!(e, VerifyError::OutcomeStatusMismatch { .. }));

    // VR-B8 limits disagree with the bound input region.
    let bad_region = region_bytes(b"artifact", b"in", [0xab; 32], 65537);
    let mut bad_stmt = fx.statement.clone();
    bad_stmt.input = bad_region.clone();
    let e = verify_receipt(
        &fx.receipt_bytes,
        MANIFEST,
        b"artifact",
        &fx.output_bytes,
        &bad_region,
        &bad_stmt,
        true,
    )
    .unwrap_err();
    assert_eq!(e.rule(), "VR-B8");
    // Also catch a disagreement on the region run_memory_limit.
    let mut tampered = fx.region.clone();
    let n = tampered.len();
    tampered[n - 1] ^= 1;
    let e = verify_receipt(
        &fx.receipt_bytes,
        MANIFEST,
        b"artifact",
        &fx.output_bytes,
        &tampered,
        &fx.statement,
        true,
    )
    .unwrap_err();
    assert_eq!(e.rule(), "VR-B8");
    // Supplied artifact must match the artifact inside the bound region.
    let e = verify_receipt(
        &fx.receipt_bytes,
        MANIFEST,
        b"different-artifact",
        &fx.output_bytes,
        &fx.region,
        &fx.statement,
        true,
    )
    .unwrap_err();
    assert_eq!(e.rule(), "VR-B2");
}


#[test]
fn optional_t_policy_uses_statement_t_and_refuses_over_cap() {
    let fx = fixture_ok_with_outbound();
    // No policy accepts; exact cap accepts; lower cap refuses POLICY-T.
    assert!(verify_receipt_with_policy(
        &fx.receipt_bytes, MANIFEST, b"artifact", &fx.output_bytes, &fx.region,
        &fx.statement, true, Some(64)
    ).is_ok());
    let e = verify_receipt_with_policy(
        &fx.receipt_bytes, MANIFEST, b"artifact", &fx.output_bytes, &fx.region,
        &fx.statement, true, Some(32)
    ).unwrap_err();
    assert_eq!(e.rule(), "POLICY-T");
    assert!(matches!(e, VerifyError::TraceTooLarge { t: 64, max_t: 32 }));
}
