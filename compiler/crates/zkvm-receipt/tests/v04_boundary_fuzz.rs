//! V-04a — deterministic seeded boundary fuzz suite for the public boundary
//! parsers/loaders: bound input region, §3.2 artifact envelope, canonical
//! manifest/receipt byte shapes. Failures print the fixed seed + reproducer hex.

use std::collections::BTreeMap;
use std::panic::{catch_unwind, AssertUnwindSafe};

use zkvm_receipt::artifact::{Artifact, ArtifactError};
use zkvm_receipt::canonical::{self, CanonError};
use zkvm_receipt::region::{InputRegion, RegionError};
use zkvm_receipt::Receipt;
use zkvm_runtime::Step0;

const SEED: u64 = 0x5630_3441_0000_0001;

struct Rng(u64);
impl Rng {
    fn new(seed: u64) -> Self { Rng(seed) }
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: usize) -> usize { (self.next() as usize) % n }
    fn bytes(&mut self, n: usize) -> Vec<u8> { (0..n).map(|_| self.next() as u8).collect() }
}

fn hex(bytes: &[u8]) -> String {
    const H: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        s.push(H[(b >> 4) as usize] as char);
        s.push(H[(b & 15) as usize] as char);
    }
    s
}

fn repro(context: &str, bytes: &[u8]) -> ! {
    panic!("V04A FAIL context={context} seed={SEED:#018x} bytes_hex={}", hex(bytes));
}

fn valid_region() -> Vec<u8> {
    InputRegion {
        artifact: b"ZKSBART\x01-test-artifact".to_vec(),
        input: b"input-bytes".to_vec(),
        seed: [0x5a; 32],
        step_limit: 10_000,
        run_memory_limit: 1 << 20,
        max_cycles: 1_000_000,
    }
    .build()
    .unwrap()
}

fn meta_bytes(payload_len: u64) -> Vec<u8> {
    let d = "00".repeat(48);
    format!(
        "{{\"backend\":\"rv64i\",\"language\":\"js\",\"compiler_image\":\"{d}\",\"image_id\":\"{d}\",\"payload_len\":{payload_len},\"payload_sha384\":\"{d}\"}}"
    )
    .into_bytes()
}

fn build_artifact(meta: &[u8], payload: &[u8]) -> Vec<u8> {
    let mut a = Vec::new();
    a.extend_from_slice(b"ZKSBART\x01");
    a.extend_from_slice(&1u16.to_be_bytes());
    a.extend_from_slice(&(meta.len() as u16).to_be_bytes());
    a.extend_from_slice(meta);
    a.extend_from_slice(payload);
    a
}

fn valid_artifact() -> Vec<u8> {
    let payload = b"fixture-payload-bytes";
    let meta = meta_bytes(payload.len() as u64);
    build_artifact(&meta, payload)
}

fn valid_receipt() -> Vec<u8> {
    let d = "00".repeat(48);
    format!(
        "{{\"v\":1,\"image_id\":\"{d}\",\"artifact_hash\":\"{d}\",\"seal\":\"c0ffee\",\"input_hash\":\"{d}\",\"step_limit\":100,\"run_memory_limit\":200,\"max_cycles\":300,\"output_hash\":\"{d}\",\"steps_used\":1,\"status\":\"OK\",\"outbound_requests\":\"562109b054cb4428fc53607b107c0acdf91de434b990a0295f516ef2aad79efc902238944e76d42f21bcf710bfa4c554\"}}"
    )
    .into_bytes()
}

fn count(cats: &mut BTreeMap<&'static str, usize>, k: &'static str, n: usize) {
    *cats.entry(k).or_insert(0) += n;
}

#[test]
fn v04a_boundary_fuzz() {
    let mut rng = Rng::new(SEED);
    let mut cats: BTreeMap<&'static str, usize> = BTreeMap::new();

    // ---- bound input region (both the runtime Step0 and receipt InputRegion parsers) ----
    let region = valid_region();
    for cut in 0..region.len() {
        let prefix = &region[..cut];
        let r1 = catch_unwind(AssertUnwindSafe(|| InputRegion::parse(prefix)));
        let r2 = catch_unwind(AssertUnwindSafe(|| Step0::parse(prefix)));
        match (r1, r2) {
            (Ok(Err(_)), Ok(Err(_))) => {}
            other => repro(&format!("region_prefix cut={cut} outcome={other:?}"), prefix),
        }
        count(&mut cats, "region_truncation", 1);
    }
    for extra in 1..=8 {
        let mut b = region.clone();
        b.extend(rng.bytes(extra));
        if InputRegion::parse(&b) != Err(RegionError::TrailingBytes)
            || Step0::parse(&b) != Err(zkvm_runtime::EntryError::TrailingBytes)
        {
            repro(&format!("region_trailing extra={extra}"), &b);
        }
        count(&mut cats, "region_trailing", 1);
    }
    // Huge/overflow length fields must reject without allocation/panic.
    for field in ["artifact_len", "input_len"] {
        for val in [u64::MAX, u64::MAX - 1, (region.len() as u64) + 1, 0x8000_0000_0000_0000] {
            for runtime in [false, true] {
                let mut b = region.clone();
                let off = if field == "artifact_len" { 0 } else { 8 + 24 };
                b[off..off + 8].copy_from_slice(&val.to_be_bytes());
                let ok = if runtime {
                    catch_unwind(AssertUnwindSafe(|| Step0::parse(&b))).map(|r| r.is_err()).unwrap_or(false)
                } else {
                    catch_unwind(AssertUnwindSafe(|| InputRegion::parse(&b))).map(|r| r.is_err()).unwrap_or(false)
                };
                if !ok { repro(&format!("region_huge field={field} val={val:#x} runtime={runtime}"), &b); }
                count(&mut cats, "region_huge_lengths", 1);
            }
        }
    }
    // Boundary offsets: empty/boundary artifact and input lengths + every truncated seed/limit byte.
    for (alen, ilen) in [(0usize, 0usize), (0, 1), (1, 0), (1, 1), (7, 13), (31, 0)] {
        let r = InputRegion {
            artifact: vec![0xAB; alen],
            input: vec![0xCD; ilen],
            seed: [0x11; 32],
            step_limit: u64::MAX,
            run_memory_limit: 0,
            max_cycles: 1,
        };
        let b = r.build().unwrap();
        let p = InputRegion::parse(&b).unwrap_or_else(|e| repro(&format!("region_boundary parse {e}"), &b));
        if p != r || Step0::parse(&b).is_err() && !(alen == 0 && ilen == 0 && false) {
            // Step0 accepts the same layout.
            if Step0::parse(&b).is_err() { repro(&format!("region_boundary step0 alen={alen} ilen={ilen}"), &b); }
        }
        count(&mut cats, "region_boundary_offsets", 1);
    }
    // Truncated seed (1..31 bytes available) and truncated limits (each of final 24 bytes).
    let seed_start = region.len() - 24 - 32;
    for cut in seed_start..region.len() - 24 {
        let b = &region[..cut];
        if InputRegion::parse(b).is_ok() || Step0::parse(b).is_ok() {
            repro(&format!("region_trunc_seed cut={cut}"), b);
        }
        count(&mut cats, "region_truncation", 1);
    }
    for cut in region.len() - 24 + 1..region.len() {
        let b = &region[..cut];
        if InputRegion::parse(b).is_ok() || Step0::parse(b).is_ok() {
            repro(&format!("region_trunc_limits cut={cut}"), b);
        }
        count(&mut cats, "region_truncation", 1);
    }

    // ---- §3.2 artifact envelope + metadata ----
    let art = valid_artifact();
    let parsed = Artifact::parse(&art).unwrap_or_else(|e| repro(&format!("artifact_valid {e}"), &art));
    if parsed.payload != b"fixture-payload-bytes" || parsed.format_version != 1 {
        repro("artifact_valid fields", &art);
    }
    count(&mut cats, "artifact_valid", 1);
    for cut in 0..art.len() {
        let b = &art[..cut];
        if Artifact::parse(b).is_ok() { repro(&format!("artifact_prefix cut={cut}"), b); }
        count(&mut cats, "artifact_truncation", 1);
    }
    for extra in 1..=4 {
        let mut b = art.clone();
        b.extend(rng.bytes(extra));
        if Artifact::parse(&b).is_ok() { repro(&format!("artifact_trailing extra={extra}"), &b); }
        count(&mut cats, "artifact_trailing", 1);
    }
    // Header/magic/version/meta-length boundaries.
    let cases: Vec<(&str, Vec<u8>)> = vec![
        ("bad_magic", { let mut b = art.clone(); b[0] ^= 1; b }),
        ("bad_version_0", { let mut b = art.clone(); b[8..10].copy_from_slice(&0u16.to_be_bytes()); b }),
        ("bad_version_2", { let mut b = art.clone(); b[8..10].copy_from_slice(&2u16.to_be_bytes()); b }),
        ("meta_len_huge", { let mut b = art.clone(); b[10..12].copy_from_slice(&u16::MAX.to_be_bytes()); b }),
        ("meta_len_zero", { let mut b = art.clone(); b[10..12].copy_from_slice(&0u16.to_be_bytes()); b }),
    ];
    for (name, b) in cases {
        match catch_unwind(AssertUnwindSafe(|| Artifact::parse(&b))) {
            Ok(Err(_)) => {}
            other => repro(&format!("artifact_case {name} outcome={other:?}"), &b),
        }
        count(&mut cats, "artifact_header_meta_len", 1);
    }
    // Malformed meta variants.
    let mut bad_metas: Vec<(&str, Vec<u8>)> = Vec::new();
    bad_metas.push(("invalid_utf8", vec![0xff, 0xfe, 0xfd]));
    bad_metas.push(("not_json", b"not-json".to_vec()));
    bad_metas.push(("whitespace", {
        let mut m = meta_bytes(21);
        m.insert(0, b' ');
        m
    }));
    bad_metas.push(("missing_field", {
        let d = "00".repeat(48);
        format!("{{\"backend\":\"rv64i\",\"language\":\"js\",\"compiler_image\":\"{d}\",\"image_id\":\"{d}\",\"payload_len\":21}}").into_bytes()
    }));
    bad_metas.push(("extra_field", {
        let mut m = meta_bytes(21);
        let pos = m.len() - 1;
        m.splice(pos..pos, b",\"extra\":1".iter().copied());
        m
    }));
    bad_metas.push(("bad_language", {
        let d = "00".repeat(48);
        format!("{{\"backend\":\"rv64i\",\"language\":\"py\",\"compiler_image\":\"{d}\",\"image_id\":\"{d}\",\"payload_len\":21,\"payload_sha384\":\"{d}\"}}").into_bytes()
    }));
    bad_metas.push(("short_digest", {
        let d = "00".repeat(47);
        format!("{{\"backend\":\"rv64i\",\"language\":\"js\",\"compiler_image\":\"{d}\",\"image_id\":\"{d}\",\"payload_len\":21,\"payload_sha384\":\"{d}\"}}").into_bytes()
    }));
    bad_metas.push(("upper_hex", {
        let d = "AA".repeat(48);
        format!("{{\"backend\":\"rv64i\",\"language\":\"js\",\"compiler_image\":\"{d}\",\"image_id\":\"{d}\",\"payload_len\":21,\"payload_sha384\":\"{d}\"}}").into_bytes()
    }));
    bad_metas.push(("payload_len_mismatch", meta_bytes(20)));
    let mut huge_meta = meta_bytes(21);
    let huge_pos = huge_meta.windows(15).position(|w| w == b"\"payload_len\":2").unwrap() + 14;
    huge_meta.splice(huge_pos..huge_pos + 2, "18446744073709551615".bytes());
    bad_metas.push(("payload_len_u64_max", huge_meta));
    bad_metas.push(("payload_len_negative", {
        let d = "00".repeat(48);
        format!("{{\"backend\":\"rv64i\",\"language\":\"js\",\"compiler_image\":\"{d}\",\"image_id\":\"{d}\",\"payload_len\":-1,\"payload_sha384\":\"{d}\"}}").into_bytes()
    }));
    bad_metas.push(("empty_backend", {
        let d = "00".repeat(48);
        format!("{{\"backend\":\"\",\"language\":\"js\",\"compiler_image\":\"{d}\",\"image_id\":\"{d}\",\"payload_len\":21,\"payload_sha384\":\"{d}\"}}").into_bytes()
    }));
    for (name, meta) in bad_metas {
        for payload in [b"fixture-payload-bytes".as_slice(), b"".as_slice()] {
            let b = build_artifact(&meta, payload);
            match catch_unwind(AssertUnwindSafe(|| Artifact::parse(&b))) {
                Ok(Err(_)) => {}
                other => repro(&format!("artifact_bad_meta {name} outcome={other:?}"), &b),
            }
            count(&mut cats, "artifact_malformed_meta", 1);
        }
    }
    // Seeded random byte mutations of the header+meta region (payload_len/payload intact).
    let meta_end = 12 + u16::from_be_bytes([art[10], art[11]]) as usize;
    for trial in 0..300 {
        let mut b = art.clone();
        let flips = 1 + rng.below(4);
        for _ in 0..flips {
            let pos = rng.below(meta_end);
            b[pos] ^= 1u8 << rng.below(8);
        }
        let r1 = catch_unwind(AssertUnwindSafe(|| Artifact::parse(&b)));
        let r2 = catch_unwind(AssertUnwindSafe(|| Artifact::parse(&b)));
        if r1.is_err() || r2.is_err() || r1.as_ref().unwrap() != r2.as_ref().unwrap() {
            repro(&format!("artifact_mutation trial={trial}"), &b);
        }
        if let Ok(Ok(a)) = &r1 {
            if a.payload != b"fixture-payload-bytes" && a.payload_len as usize != a.payload.len() {
                repro(&format!("artifact_mutation accepted inconsistent trial={trial}"), &b);
            }
        }
        count(&mut cats, "artifact_seeded_mutation", 1);
    }
    // Oversized declared meta_len must reject regardless of actual buffer.
    let mut truncated_meta = build_artifact(&meta_bytes(21), b"fixture-payload-bytes");
    truncated_meta[10..12].copy_from_slice(&0xFFFFu16.to_be_bytes());
    if !matches!(Artifact::parse(&truncated_meta), Err(ArtifactError::TruncatedMeta { .. })) {
        repro("artifact_meta_oversized", &truncated_meta);
    }
    count(&mut cats, "artifact_malformed_meta", 1);

    // ---- receipt / canonical manifest-facing byte shapes ----
    let receipt = valid_receipt();
    let r = Receipt::parse_canonical(&receipt).unwrap_or_else(|e| repro(&format!("receipt_valid {e}"), &receipt));
    if r.v != 1 || r.status != zkvm_runtime::Status::Ok { repro("receipt_valid fields", &receipt); }
    count(&mut cats, "receipt_valid", 1);
    for cut in 0..receipt.len() {
        let b = &receipt[..cut];
        if Receipt::parse_canonical(b).is_ok() { repro(&format!("receipt_prefix cut={cut}"), b); }
        count(&mut cats, "receipt_truncation", 1);
    }
    let mut trailing = receipt.clone();
    trailing.push(b'\n');
    if !matches!(Receipt::parse_canonical(&trailing), Err(zkvm_receipt::ParseError::Canon(CanonError::TrailingBytes(_)))) {
        repro("receipt_trailing", &trailing);
    }
    count(&mut cats, "receipt_trailing", 1);
    let text = String::from_utf8(receipt.clone()).unwrap();
    let malformed: Vec<(&str, Vec<u8>)> = vec![
        ("invalid_utf8", vec![0xff, 0x80, 0x00]),
        ("whitespace", text.replacen(':', ": ", 1).into_bytes()),
        ("upper_hex", text.replacen("\"c0ffee\"", "\"C0FFEE\"", 1).into_bytes()),
        ("extra_field", text.replacen("\"v\":1", "\"v\":1,\"extra\":1", 1).into_bytes()),
        ("missing_status", text.replacen(",\"status\":\"OK\"", "", 1).into_bytes()),
        ("bad_status", text.replacen("\"OK\"", "\"NOT_A_STATUS\"", 1).into_bytes()),
        ("outbound_object", text.replacen("\"outbound_requests\":\"562109b054cb4428fc53607b107c0acdf91de434b990a0295f516ef2aad79efc902238944e76d42f21bcf710bfa4c554\"", "\"outbound_requests\":{}", 1).into_bytes()),
        ("outbound_nonobj_elem", text.replacen("\"outbound_requests\":\"562109b054cb4428fc53607b107c0acdf91de434b990a0295f516ef2aad79efc902238944e76d42f21bcf710bfa4c554\"", "\"outbound_requests\":[1]", 1).into_bytes()),
        ("huge_steps", text.replacen("\"steps_used\":1", &format!("\"steps_used\":{}", "9".repeat(200)), 1).into_bytes()),
        ("overflow_steps", text.replacen("\"steps_used\":1", "\"steps_used\":18446744073709551616", 1).into_bytes()),
    ];
    for (name, b) in malformed {
        match catch_unwind(AssertUnwindSafe(|| Receipt::parse_canonical(&b))) {
            Ok(Err(_)) => {}
            other => repro(&format!("receipt_malformed {name} outcome={other:?}"), &b),
        }
        count(&mut cats, "receipt_malformed", 1);
    }
    for trial in 0..300 {
        let mut b = receipt.clone();
        let flips = 1 + rng.below(4);
        for _ in 0..flips {
            let pos = rng.below(b.len());
            b[pos] ^= 1u8 << rng.below(8);
        }
        let r1 = catch_unwind(AssertUnwindSafe(|| Receipt::parse_canonical(&b)));
        let r2 = catch_unwind(AssertUnwindSafe(|| Receipt::parse_canonical(&b)));
        if r1.is_err() || r2.is_err() || r1.as_ref().unwrap() != r2.as_ref().unwrap() {
            repro(&format!("receipt_mutation trial={trial}"), &b);
        }
        count(&mut cats, "receipt_seeded_mutation", 1);
    }
    // Canonical manifest-facing parser: truncation/trailing/mutations of the
    // shipped A=20 manifest JSON must reject cleanly, never panic.
    let manifest = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../images/js-v1-a20/manifest.json"
    ))
    .unwrap();
    if canonical::parse_canonical(&manifest).is_err() { repro("manifest_valid", &manifest); }
    count(&mut cats, "manifest_valid", 1);
    let mut cuts: Vec<usize> = (0..manifest.len().min(96)).collect();
    cuts.extend((0..manifest.len()).step_by(97));
    cuts.push(manifest.len());
    cuts.sort_unstable();
    cuts.dedup();
    for cut in cuts {
        let b = &manifest[..cut];
        if cut < manifest.len() && canonical::parse_canonical(b).is_ok() {
            repro(&format!("manifest_prefix cut={cut}"), b);
        }
        count(&mut cats, "manifest_truncation", 1);
    }
    let mut mtrail = manifest.clone();
    mtrail.push(b' ');
    if canonical::parse_canonical(&mtrail).is_ok() { repro("manifest_trailing", &mtrail); }
    count(&mut cats, "manifest_trailing", 1);
    for trial in 0..120 {
        let mut b = manifest.clone();
        let flips = 1 + rng.below(3);
        for _ in 0..flips {
            let pos = rng.below(b.len());
            b[pos] ^= 1u8 << rng.below(8);
        }
        let r1 = catch_unwind(AssertUnwindSafe(|| canonical::parse_canonical(&b)));
        let r2 = catch_unwind(AssertUnwindSafe(|| canonical::parse_canonical(&b)));
        if r1.is_err() || r2.is_err() || r1.as_ref().unwrap() != r2.as_ref().unwrap() {
            repro(&format!("manifest_mutation trial={trial}"), &b);
        }
        count(&mut cats, "manifest_seeded_mutation", 1);
    }

    let total: usize = cats.values().sum();
    let summary = cats.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(",");
    println!("V04A PASS seed={SEED:#018x} cases={total} categories={summary}");
}
