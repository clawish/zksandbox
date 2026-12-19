//! V-04b — deterministic seeded runtime semantic-edge fuzz suite. Expectations
//! are independent spec tables/references (annex A.3 oracle, host IEEE f64,
//! u128 arithmetic, Rust UTF-8 scalar rules, annex C.2 messages/§4.3 outcomes).

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::Command;

use zkvm_runtime::faults::TryOutcome;
use zkvm_runtime::math::number_to_string;
use zkvm_runtime::softfloat::*;
use zkvm_runtime::strings::*;
use zkvm_runtime::values::*;
use zkvm_runtime::*;

const SEED: u64 = 0x5630_3442_0000_0002;
const SPEC_R01: &str = "shape mismatch: value does not conform to declared shape";
const SPEC_R02: &str = "array index out of bounds";
const SPEC_R03: &str = "string offset is not on a codepoint boundary";
const SPEC_R08: &str = "cyclic structure in JSON.stringify";
const SPEC_R17: &str = "slot argument is not JSON-shaped";
const SPEC_R21: &str = "JSON nesting depth exceeded";
const SPEC_STEP: &str = "step limit exceeded";
const SPEC_CYCLE: &str = "cycle budget exhausted";
const SPEC_MEMORY: &str = "memory limit exceeded";
const SPEC_ALLOC: &str = "allocation size overflow";
const SPEC_CALL_DEPTH: &str = "call depth limit exceeded";
const SPEC_OUTPUT: &str = "output limit exceeded";
const SPEC_INTERNAL: &str = "runtime internal fault";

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

fn repro(context: &str, detail: &str) -> ! {
    panic!("V04B FAIL context={context} seed={SEED:#018x} detail={detail}");
}

fn json_escape(s: &str) -> String {
    let mut out = String::new();
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            c => out.push(c),
        }
    }
    out
}

fn spec_outcome(status: &str, msg: &str) -> Vec<u8> {
    format!(
        "{{\"status\":\"{status}\",\"error\":{{\"name\":\"Error\",\"message\":\"{}\"}}}}",
        json_escape(msg)
    )
    .into_bytes()
}

fn region(step: u64, mem: u64, cycles: u64) -> Vec<u8> {
    let mut r = Vec::new();
    r.extend_from_slice(&4u64.to_be_bytes());
    r.extend_from_slice(b"art!");
    r.extend_from_slice(&3u64.to_be_bytes());
    r.extend_from_slice(b"inp");
    r.extend_from_slice(&[0x42; 32]);
    r.extend_from_slice(&step.to_be_bytes());
    r.extend_from_slice(&mem.to_be_bytes());
    r.extend_from_slice(&cycles.to_be_bytes());
    r
}

fn fresh(step: u64, mem: u64, cycles: u64) -> Runtime {
    Runtime::enter(&region(step, mem, cycles)).expect("runtime entry")
}

fn count(cats: &mut BTreeMap<&'static str, usize>, k: &'static str, n: usize) {
    *cats.entry(k).or_insert(0) += n;
}

fn canon(bits: u64) -> u64 {
    if f64::from_bits(bits).is_nan() { 0x7FF8_0000_0000_0000 } else { bits }
}

fn expect_outcome(rt: &Runtime, status: Status, msg: &str, context: &str) {
    if rt.status() != status || rt.message() != msg {
        repro(context, &format!("status={:?} msg={:?} expected={:?}/{:?}", rt.status(), rt.message(), status, msg));
    }
    let want = spec_outcome(status.name(), msg);
    if rt.outcome_bytes() != want {
        repro(context, &format!("outcome_hex={} expected_hex={}", hex(&rt.outcome_bytes()), hex(&want)));
    }
}

#[test]
fn v04b_runtime_semantic_fuzz() {
    let mut rng = Rng::new(SEED);
    let mut cats: BTreeMap<&'static str, usize> = BTreeMap::new();

    // ---- softfloat / number edges against independent host-f64 & annex A.3 oracle ----
    let edges: Vec<u64> = vec![
        0x0000_0000_0000_0000, 0x8000_0000_0000_0000,
        0x0000_0000_0000_0001, 0x8000_0000_0000_0001,
        0x000F_FFFF_FFFF_FFFF, 0x0010_0000_0000_0000,
        0x3FF0_0000_0000_0000, 0xBFF0_0000_0000_0000,
        0x3FD3_3333_3333_3333, // 0.3-ish
        0x3FB9_9999_9999_999A, // 0.1
        0x4009_21FB_5444_2D18, 0x4024_0000_0000_0000,
        0x4330_0000_0000_0000, 0x4340_0000_0000_0000,
        0x43E0_0000_0000_0000, 0x44B5_2D02_C7E1_4AF6,
        0x7FEF_FFFF_FFFF_FFFF, 0x7FF0_0000_0000_0000,
        0xFFF0_0000_0000_0000, 0x7FF8_0000_0000_0000,
        0xFFF8_0000_0000_0001, 0x3CAF_B6F1_5158_AB00,
        0x3E7A_D7F2_9ABD_2C00, 0xC314_10B6_F151_58AB,
        0x0000_0000_0000_0002, 0x0000_0000_0000_0003,
    ];
    let mut pair_pool = edges.clone();
    for _ in 0..80 { pair_pool.push(rng.next()); }
    for &a in &edges {
        for &b in &edges {
            let fa = f64::from_bits(a);
            let fb = f64::from_bits(b);
            let checks: [(&str, u64, u64); 5] = [
                ("add", f64_add_bits(a, b), canon((fa + fb).to_bits())),
                ("sub", f64_sub_bits(a, b), canon((fa - fb).to_bits())),
                ("mul", f64_mul_bits(a, b), canon((fa * fb).to_bits())),
                ("div", f64_div_bits(a, b), canon((fa / fb).to_bits())),
                ("rem", f64_rem_bits(a, b), canon((fa % fb).to_bits())),
            ];
            for (op, got, want) in checks {
                if got != want {
                    repro(&format!("softfloat_{op}"), &format!("a={a:#018x} b={b:#018x} got={got:#018x} want={want:#018x}"));
                }
                count(&mut cats, "softfloat_edges", 1);
            }
            let cmps: [(&str, bool, bool); 6] = [
                ("eq", f64_eq_bits(a, b), fa == fb),
                ("ne", f64_ne_bits(a, b), fa != fb),
                ("lt", f64_lt_bits(a, b), fa < fb),
                ("gt", f64_gt_bits(a, b), fa > fb),
                ("le", f64_le_bits(a, b), fa <= fb),
                ("ge", f64_ge_bits(a, b), fa >= fb),
            ];
            for (op, got, want) in cmps {
                if got != want {
                    repro(&format!("softfloat_cmp_{op}"), &format!("a={a:#018x} b={b:#018x} got={got} want={want}"));
                }
                count(&mut cats, "softfloat_edges", 1);
            }
        }
    }
    for a in &pair_pool {
        for b in &pair_pool[..8] {
            let fa = f64::from_bits(*a);
            let fb = f64::from_bits(*b);
            for (op, got, want) in [
                ("add", f64_add_bits(*a, *b), canon((fa + fb).to_bits())),
                ("sub", f64_sub_bits(*a, *b), canon((fa - fb).to_bits())),
                ("mul", f64_mul_bits(*a, *b), canon((fa * fb).to_bits())),
                ("div", f64_div_bits(*a, *b), canon((fa / fb).to_bits())),
                ("rem", f64_rem_bits(*a, *b), canon((fa % fb).to_bits())),
            ] {
                if got != want {
                    repro(&format!("softfloat_random_{op}"), &format!("a={a:#018x} b={b:#018x} got={got:#018x} want={want:#018x}"));
                }
                count(&mut cats, "softfloat_seeded_random", 1);
            }
        }
    }
    // unary ops and number_to_string against the independent Python annex A.3 oracle
    let mut bits_batch = edges.clone();
    for _ in 0..220 { bits_batch.push(rng.next()); }
    let mut bits_path = PathBuf::from(std::env::temp_dir());
    bits_path.push(format!("zkvm-v04-bits-{}.txt", std::process::id()));
    let content = bits_batch.iter().map(|b| format!("{b:016x}")).collect::<Vec<_>>().join("\n") + "\n";
    std::fs::write(&bits_path, content).expect("write bits batch");
    let oracle_path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../compiler/tools/vector-oracle.py");
    let out = Command::new("python3")
        .arg(&oracle_path)
        .arg("--format-bits-file")
        .arg(&bits_path)
        .output()
        .expect("run independent annex A.3 oracle");
    let _ = std::fs::remove_file(&bits_path);
    if !out.status.success() {
        repro("oracle_batch", &String::from_utf8_lossy(&out.stderr));
    }
    let expected_lines: Vec<String> = String::from_utf8(out.stdout).unwrap().lines().map(str::to_string).collect();
    if expected_lines.len() != bits_batch.len() {
        repro("oracle_batch_len", &format!("got={} want={}", expected_lines.len(), bits_batch.len()));
    }
    for (i, (&bits, want)) in bits_batch.iter().zip(expected_lines.iter()).enumerate() {
        let got = number_to_string(f64::from_bits(bits));
        if &got != want {
            repro("number_to_string_oracle", &format!("case={i} bits={bits:#018x} got={got:?} want={want:?}"));
        }
        count(&mut cats, "number_to_string_oracle_sweep", 1);
    }
    for &a in &bits_batch[..edges.len()] {
        let fa = f64::from_bits(a);
        if is_nan_bits(a) {
            if !is_nan_bits(f64_sqrt_bits(a)) { repro("sqrt_nan", &format!("a={a:#018x}")); }
            continue;
        }
        if fa >= 0.0 {
            let got = f64_sqrt_bits(a);
            let want = canon(fa.sqrt().to_bits());
            if got != want { repro("sqrt", &format!("a={a:#018x} got={got:#018x} want={want:#018x}")); }
            count(&mut cats, "softfloat_edges", 1);
        }
        if f64_abs_bits(a) != canon(fa.abs().to_bits())
            || f64_neg_bits(a) != canon((-fa).to_bits())
            || f64_floor_bits(a) != canon(fa.floor().to_bits())
            || f64_ceil_bits(a) != canon(fa.ceil().to_bits())
            || f64_trunc_bits(a) != canon(fa.trunc().to_bits())
        {
            repro("unary_float", &format!("a={a:#018x}"));
        }
        // JS round: NaN/Inf/0/huge unchanged; ties toward +inf; -0 preserved.
        let rref = if fa.is_nan() || fa.is_infinite() || fa == 0.0 || fa.abs() >= 2.0f64.powi(52) {
            fa
        } else {
            let r = (fa + 0.5).floor();
            if r == 0.0 && fa < 0.0 { -0.0 } else { r.copysign(fa) }
        };
        if f64_round_js_bits(a) != canon(rref.to_bits()) {
            repro("round_js", &format!("a={a:#018x}"));
        }
        count(&mut cats, "softfloat_edges", 1);
    }

    // ---- i64 / mul64 / divrem64 boundaries against host u128 arithmetic ----
    let mut uvals: Vec<u64> = vec![0, 1, 2, 3, 5, 7, 10, 100, u64::MAX, u64::MAX - 1, u64::MAX / 2, 1 << 63, (1 << 63) - 1, 0x0123_4567_89AB_CDEF, 0xFEDC_BA98_7654_3210];
    for _ in 0..30 { uvals.push(rng.next()); }
    for &a in &uvals[..24] {
        for &b in &uvals[..12] {
            let prod = (a as u128) * (b as u128);
            let want_mul = (prod as u64, (prod >> 64) as u64);
            if mul64_soft(a, b) != want_mul || mul64_precompile(a, b) != want_mul {
                repro("mul64", &format!("a={a:#018x} b={b:#018x}"));
            }
            let want_div = if b == 0 { None } else { Some((a / b, a % b)) };
            if divrem64_soft(a, b) != want_div || divrem64_precompile(a, b) != want_div {
                repro("divrem64", &format!("a={a:#018x} b={b:#018x}"));
            }
            count(&mut cats, "i64_divrem_boundaries", 1);
        }
    }

    // ---- UTF-8 1–4 byte codepoint limits + byte-boundary slice matrix ----
    let cp_edges: Vec<i64> = vec![-2, -1, 0, 1, 0x7F, 0x80, 0x7FF, 0x800, 0xD7FF, 0xD800, 0xDBFF, 0xDC00, 0xDFFF, 0xE000, 0xFFFD, 0xFFFF, 0x10000, 0x10FFFF, 0x110000, 0x7FFF_FFFF];
    let mut cps = cp_edges.clone();
    for _ in 0..180 { cps.push((rng.next() % 0x110000) as i64); }
    for cp in cps {
        let expected: Option<Vec<u8>> = char::from_u32(cp as u32).filter(|_| cp >= 0).map(|c| c.to_string().into_bytes());
        match (encode_code_point(cp), expected) {
            (Ok(got), Some(want)) => if got != want {
                repro("utf8_encode", &format!("cp={cp:#x} got={} want={}", hex(&got), hex(&want)));
            },
            (Err(StringError::InvalidCodePoint), None) => {}
            (got, want) => repro("utf8_scalar_class", &format!("cp={cp:#x} got={got:?} want={want:?}")),
        }
        count(&mut cats, "utf8_codepoint_limits", 1);
    }
    let sample = "aé€𝄞".as_bytes();
    let mut boundaries = std::collections::BTreeSet::new();
    boundaries.insert(0usize);
    for (i, ch) in "aé€𝄞".char_indices() { boundaries.insert(i + ch.len_utf8()); }
    for start in 0..=sample.len() {
        for end in start..=sample.len() {
            let got = slice_bytes(sample, start as i64, Some(end as i64));
            let expected = if boundaries.contains(&start) && boundaries.contains(&end) {
                Ok(sample[start..end].to_vec())
            } else {
                Err(StringError::StringBoundary)
            };
            if got != expected {
                repro("utf8_slice_matrix", &format!("bytes={} start={start} end={end} got={got:?} want={expected:?}", hex(sample)));
            }
            count(&mut cats, "utf8_byte_boundaries", 1);
        }
    }
    for (i, &b) in sample.iter().enumerate() {
        if byte_at(sample, i as i64) != Some(b) { repro("byte_at", &format!("i={i}")); }
        count(&mut cats, "utf8_byte_boundaries", 1);
    }
    if byte_at(sample, -1).is_some() || byte_at(sample, sample.len() as i64).is_some() {
        repro("byte_at_bounds", &hex(sample));
    }
    if decode_char_at(sample, 2) != Err(StringError::StringBoundary) {
        repro("decode_char_boundary", &hex(sample));
    }

    // ---- arrays + shapes against independent Vec/shape model ----
    for trial in 0..120 {
        let mut rt = fresh(1_000_000, 1 << 22, 10_000_000);
        let mut model: Vec<f64> = (0..rng.below(6)).map(|_| (rng.next() % 1000) as f64).collect();
        let arr = array_new(model.iter().map(|&n| Value::Number(n)).collect());
        for _ in 0..8 {
            match rng.below(5) {
                0 => {
                    let n = (rng.next() % 1000) as f64;
                    array_push(&arr, Value::Number(n));
                    model.push(n);
                }
                1 => {
                    let got = array_pop(&arr).and_then(|v| match v { Value::Number(n) => Some(n), _ => None });
                    let want = model.pop();
                    if got != want { repro("array_pop", &format!("trial={trial} got={got:?} want={want:?}")); }
                }
                2 => {
                    let n = (rng.next() % 1000) as f64;
                    let got = array_shift(&arr).and_then(|v| match v { Value::Number(n) => Some(n), _ => None });
                    let want = if model.is_empty() { None } else { Some(model.remove(0)) };
                    if got != want { repro("array_shift", &format!("trial={trial}")); }
                    let _ = n;
                }
                3 => {
                    let n = (rng.next() % 1000) as f64;
                    let k = rng.below(model.len() + 1);
                    let unshift_vals = vec![Value::Number(n)];
                    array_unshift(&arr, unshift_vals);
                    model.insert(0, n);
                    let _ = k;
                }
                _ => {
                    let idx = rng.below(model.len() + 1);
                    let n = (rng.next() % 1000) as f64;
                    rt.array_set(&arr, idx as i64, Value::Number(n)).unwrap_or_else(|e| repro("array_set_valid", &format!("trial={trial} idx={idx} err={e:?}")));
                    if idx == model.len() { model.push(n); } else { model[idx] = n; }
                }
            }
            let got: Vec<f64> = arr.borrow().iter().map(|v| match v { Value::Number(n) => *n, _ => f64::NAN }).collect();
            if got != model || array_len(&arr) != model.len() {
                repro("array_model", &format!("trial={trial} got={got:?} model={model:?}"));
            }
            count(&mut cats, "arrays_model", 1);
        }
        // bounds matrix against independent rule: valid iff 0 <= idx <= len
        for idx in -3i64..=(model.len() as i64 + 3) {
            let mut rt2 = fresh(1_000_000, 1 << 20, 1_000_000);
            let a = array_new(model.iter().map(|&n| Value::Number(n)).collect());
            let res = rt2.array_set(&a, idx, Value::Number(9.0));
            let valid = idx >= 0 && (idx as usize) <= model.len();
            if valid {
                if res.is_err() { repro("array_bounds_valid", &format!("idx={idx} len={}", model.len())); }
            } else if res != Err(ValueError::ArrayBounds) {
                repro("array_bounds_invalid", &format!("idx={idx} len={} res={res:?}", model.len()));
            }
            count(&mut cats, "arrays_bounds", 1);
        }
        // shape conformance random trial
        let shape_fields = vec![
            ShapeField::required("a", Shape::Number),
            ShapeField::optional("b", Shape::Boolean),
            ShapeField::optional("c", Shape::Number),
        ];
        let shape = Shape::Record(RecordShape::new(shape_fields.clone()));
        let present: Vec<usize> = (0..3).filter(|_| rng.below(2) == 0).collect();
        let mut fields: Vec<(Vec<u8>, Value)> = Vec::new();
        let mut expected_ok = true;
        let mut expected_b = false;
        let mut expected_c = false;
        for i in 0..3 {
            let name = ["a", "b", "c"][i].as_bytes().to_vec();
            if present.contains(&i) {
                let v = match i {
                    0 => if rng.below(4) == 0 { Value::Number(1.0) } else { Value::Bool(true) },
                    1 => if rng.below(4) == 0 { Value::Bool(true) } else { Value::Null },
                    _ => if rng.below(4) == 0 { Value::Number(2.0) } else { Value::Bool(false) },
                };
                let ok_i = match i {
                    0 => matches!(v, Value::Number(_)),
                    1 => matches!(v, Value::Bool(_) | Value::Null),
                    _ => matches!(v, Value::Number(_) | Value::Null),
                };
                if !ok_i { expected_ok = false; }
                if i == 1 { expected_b = true; }
                if i == 2 { expected_c = true; }
                fields.push((name, v));
            } else if i == 0 {
                expected_ok = false;
            }
        }
        if rng.below(8) == 0 {
            fields.push((b"extra".to_vec(), Value::Null));
            expected_ok = false;
        }
        let rec = record_new(fields.clone());
        let got = conform_value(&Value::Record(rec.clone()), &shape);
        if expected_ok {
            if got.is_err() { repro("shape_conform_expected_ok", &format!("trial={trial} fields={fields:?} got={got:?}")); }
            if !present.contains(&1) && !Runtime::object_has_own(&rec, b"b") {
                repro("shape_optional_materialize_b", &format!("trial={trial}"));
            }
            if !present.contains(&2) && !Runtime::object_has_own(&rec, b"c") {
                repro("shape_optional_materialize_c", &format!("trial={trial}"));
            }
        } else if got != Err(ValueError::ShapeMismatch) {
            repro("shape_conform_expected_mismatch", &format!("trial={trial} fields={fields:?} got={got:?}"));
        }
        let _ = (expected_b, expected_c);
        count(&mut cats, "shapes_conformance", 1);
    }

    // ---- canonical JSON depth 64/65, cycles and bad offsets ----
    fn nested(n: usize) -> ArrayRef {
        let mut v = array_new(vec![]);
        for _ in 1..n { v = array_new(vec![Value::Array(v)]); }
        v
    }
    for depth in [0usize, 1, 2, 10, 63, 64] {
        let mut rt = fresh(1_000_000, 1 << 22, 1_000_000);
        let v = nested(depth);
        if rt.json_stringify(&Value::Array(v)).is_err() {
            repro("json_depth_allowed", &format!("depth={depth}"));
        }
        count(&mut cats, "json_depth_64_65", 1);
    }
    {
        let mut rt = fresh(1_000_000, 1 << 22, 1_000_000);
        let v = nested(65);
        let err = rt.json_stringify(&Value::Array(v));
        if err != Err(ValueError::JsonDepth) { repro("json_depth_65", &format!("{err:?}")); }
        expect_outcome(&rt, Status::Uncaught, SPEC_R21, "json_depth_65_outcome");
        count(&mut cats, "json_depth_64_65", 1);
    }
    for trial in 0..12 {
        let mut rt = fresh(1_000_000, 1 << 22, 1_000_000);
        let root = array_new(vec![]);
        let mut cur = root.clone();
        for _ in 0..(1 + trial % 5) {
            let child = array_new(vec![]);
            array_push(&cur, Value::Array(child.clone()));
            cur = child;
        }
        array_push(&cur, Value::Array(root.clone()));
        let err = rt.json_stringify(&Value::Array(root));
        if err != Err(ValueError::CyclicJson) { repro("json_cycle", &format!("trial={trial} err={err:?}")); }
        expect_outcome(&rt, Status::Uncaught, SPEC_R08, "json_cycle_outcome");
        count(&mut cats, "json_cycles", 1);
    }
    let bad_json: [(&str, usize); 8] = [
        ("", 0), ("[1,]", 3), ("{\"a\":}", 5), ("tru", 3), ("01", 1),
        ("\"\\x\"", 2), ("{} x", 3), ("{", 1),
    ];
    for (src, want_off) in bad_json {
        let mut rt = fresh(1_000_000, 1 << 22, 1_000_000);
        let err = rt.json_parse_bytes(src.as_bytes(), &Shape::Number);
        let want = ValueError::InvalidJson(want_off);
        if err.as_ref() != Err(&want) {
            repro("json_bad_offset", &format!("src={src:?} got={err:?} want={want:?}"));
        }
        let msg = format!("invalid JSON at offset {want_off}");
        expect_outcome(&rt, Status::Uncaught, &msg, "json_bad_offset_outcome");
        count(&mut cats, "json_bad_offsets", 1);
    }

    // ---- limits + every reachable annex C.2 fault message / §4.3 outcome ----
    for &step_limit in &[0u64, 1, 2, 7, 63, 1000] {
        let mut rt = fresh(step_limit, 1 << 20, 1_000_000);
        let mut n = 0u64;
        while rt.charge_step() { n += 1; }
        if n != step_limit || rt.steps_used() != step_limit {
            repro("step_limit_count", &format!("limit={step_limit} n={n} used={}", rt.steps_used()));
        }
        expect_outcome(&rt, Status::StepLimit, SPEC_STEP, "step_limit_outcome");
        if rt.finish().exit_code != 5 { repro("step_exit", &format!("{:?}", rt.finish())); }
        count(&mut cats, "limit_step", 1);
    }
    for &cycle_limit in &[0u64, 1, 2, 7, 100, 1000] {
        let mut rt = fresh(1_000_000, 1 << 20, cycle_limit);
        let mut spent = 0u64;
        loop {
            let cost = 1 + (rng.next() % 5);
            if !rt.charge_cycles(cost) { break; }
            spent += cost;
            if spent > cycle_limit { repro("cycle_overrun", &format!("limit={cycle_limit} spent={spent}")); }
        }
        if spent > cycle_limit { repro("cycle_spent", &format!("limit={cycle_limit} spent={spent}")); }
        expect_outcome(&rt, Status::StepLimit, SPEC_CYCLE, "cycle_limit_outcome");
        if rt.finish().exit_code != 5 { repro("cycle_exit", &format!("{:?}", rt.finish())); }
        count(&mut cats, "limit_cycles", 1);
    }
    for &mem_limit in &[1024u64, 2048, 4096, 1 << 20] {
        let mut rt = fresh(1_000_000, mem_limit, 1_000_000);
        let take = mem_limit.saturating_mul(2).max(1);
        if rt.allocate(take, 8).is_ok() { repro("memory_limit_overrun", &format!("limit={mem_limit} take={take}")); }
        expect_outcome(&rt, Status::MemoryLimit, SPEC_MEMORY, "memory_limit_outcome");
        if rt.finish().exit_code != 6 { repro("memory_exit", &format!("{:?}", rt.finish())); }
        count(&mut cats, "limit_memory", 1);
    }
    {
        let mut rt = fresh(1_000_000, 1 << 20, 1_000_000);
        if rt.allocate(u64::MAX, 8).is_ok() { repro("alloc_overflow_accepted", "u64::MAX"); }
        expect_outcome(&rt, Status::MemoryLimit, SPEC_ALLOC, "alloc_overflow_outcome");
        count(&mut cats, "limit_memory", 1);
    }
    for &depth in &[0u32, 1, 2, 7, 64, 1024] {
        let mut rt = Runtime::enter_with_limits(&region(1_000_000, 1 << 20, 1_000_000), u64::MAX, depth).unwrap();
        let mut entered = 0u32;
        while rt.enter_call_frame().is_ok() { entered += 1; if entered > depth + 1 { break; } }
        if entered != depth {
            repro("call_depth_count", &format!("depth={depth} entered={entered}"));
        }
        expect_outcome(&rt, Status::CallDepthLimit, SPEC_CALL_DEPTH, "call_depth_outcome");
        if rt.finish().exit_code != 7 { repro("call_depth_exit", &format!("{:?}", rt.finish())); }
        count(&mut cats, "limit_call_depth", 1);
    }
    for &cap in &[0u64, 1, 5, 50, 100] {
        let mut rt = Runtime::enter_with_limits(&region(1_000_000, 1 << 20, 1_000_000), cap, 1024).unwrap();
        rt.append_output(&vec![b'a'; cap as usize]);
        if rt.status() != Status::Ok || rt.output().len() != cap as usize {
            repro("output_cap_exact", &format!("cap={cap} status={:?}", rt.status()));
        }
        let mut rt = Runtime::enter_with_limits(&region(1_000_000, 1 << 20, 1_000_000), cap, 1024).unwrap();
        rt.append_output(&vec![b'b'; cap as usize + 1]);
        expect_outcome(&rt, Status::OutputLimit, SPEC_OUTPUT, "output_limit_outcome");
        if rt.finish().exit_code != 8 { repro("output_exit", &format!("{:?}", rt.finish())); }
        count(&mut cats, "limit_output", 1);
    }
    {
        let mut rt = fresh(1_000_000, 1 << 20, 1_000_000);
        rt.trip_internal_fault();
        expect_outcome(&rt, Status::InternalFault, SPEC_INTERNAL, "internal_fault_outcome");
        if rt.finish().exit_code != 9 { repro("internal_exit", &format!("{:?}", rt.finish())); }
        count(&mut cats, "limit_internal_fault", 1);
    }
    // Reachable annex C.2 faults byte-exactly.
    {
        let mut rt = fresh(1_000_000, 1 << 20, 1_000_000);
        let e = rt.check_shape(&Value::Number(1.0), &Shape::String).unwrap_err();
        if e != ValueError::ShapeMismatch { repro("fault_r01", &format!("{e:?}")); }
        expect_outcome(&rt, Status::ShapeMismatch, SPEC_R01, "fault_r01_outcome");
        count(&mut cats, "fault_messages", 1);

        let mut rt = fresh(1_000_000, 1 << 20, 1_000_000);
        let arr = array_new(vec![Value::Number(1.0)]);
        let e = rt.array_set(&arr, 5, Value::Number(2.0)).unwrap_err();
        if e != ValueError::ArrayBounds { repro("fault_r02", &format!("{e:?}")); }
        expect_outcome(&rt, Status::ArrayBounds, SPEC_R02, "fault_r02_outcome");
        count(&mut cats, "fault_messages", 1);

        let mut rt = fresh(1_000_000, 1 << 20, 1_000_000);
        let s = rt.alloc_string("é".as_bytes()).unwrap();
        if rt.str_slice(s, 1, None) != Err(StringError::StringBoundary) { repro("fault_r03", "slice"); }
        expect_outcome(&rt, Status::StringBoundary, SPEC_R03, "fault_r03_outcome");
        count(&mut cats, "fault_messages", 1);

        let mut rt = fresh(1_000_000, 1 << 20, 1_000_000);
        let cyc = array_new(vec![]);
        array_push(&cyc, Value::Array(cyc.clone()));
        if rt.json_stringify(&Value::Array(cyc)) != Err(ValueError::CyclicJson) { repro("fault_r08", "cycle"); }
        expect_outcome(&rt, Status::Uncaught, SPEC_R08, "fault_r08_outcome");
        count(&mut cats, "fault_messages", 1);

        let mut rt = fresh(1_000_000, 1 << 20, 1_000_000);
        let bad_arg = rt.alloc_string(b"x").unwrap();
        if rt.call_slot_literal("outbound.request", &[SlotArg::Str(bad_arg)]) != Err(SlotError::ArgNotJsonShaped) {
            repro("fault_r17", "slot");
        }
        expect_outcome(&rt, Status::Uncaught, SPEC_R17, "fault_r17_outcome");
        count(&mut cats, "fault_messages", 1);

        let mut rt = fresh(1_000_000, 1 << 22, 1_000_000);
        let depth = nested(65);
        if rt.json_stringify(&Value::Array(depth)) != Err(ValueError::JsonDepth) { repro("fault_r21", "depth"); }
        expect_outcome(&rt, Status::Uncaught, SPEC_R21, "fault_r21_outcome");
        count(&mut cats, "fault_messages", 1);
    }
    // Catchability split against the annex C.2 table (non-terminal catchable,
    // terminal statuses never converted to caught errors).
    for &(status, trip) in &[
        (Status::StepLimit, 0usize), (Status::MemoryLimit, 1), (Status::CallDepthLimit, 2),
        (Status::OutputLimit, 3), (Status::InternalFault, 4),
    ] {
        let mut rt = fresh(1_000_000, 1 << 20, 1_000_000);
        rt.set_manifest_limits(0, 0);
        let res: Result<(), TryOutcome> = rt.run_try(|rt| {
            match trip {
                0 => rt.trip_step_limit(),
                1 => rt.trip_memory_limit(),
                2 => { rt.enter_call_frame().ok(); }
                3 => rt.trip_output_limit(),
                _ => rt.trip_internal_fault(),
            }
            Ok::<(), ()>(())
        }).map_err(|e| e);
        if res != Err(TryOutcome::Terminal(status)) {
            repro("terminal_catchability", &format!("status={status:?} res={res:?}"));
        }
        count(&mut cats, "fault_catchability", 1);
    }
    for &(name, trigger) in &[("R01", 0usize), ("R02", 1), ("R03", 2)] {
        let mut rt = fresh(1_000_000, 1 << 20, 1_000_000);
        let caught = rt.run_try(|rt| -> Result<(), ()> {
            match trigger {
                0 => { rt.check_shape(&Value::Number(1.0), &Shape::String).map_err(|_| ())?; }
                1 => { let a = array_new(vec![]); rt.array_set(&a, 4, Value::Null).map_err(|_| ())?; }
                _ => { let s = rt.alloc_string("é".as_bytes()).unwrap(); let _ = rt.str_slice(s, 1, None); }
            }
            Ok(())
        });
        let msg = match name {
            "R01" => SPEC_R01, "R02" => SPEC_R02, _ => SPEC_R03,
        };
        match caught {
            Err(TryOutcome::Caught(e)) if e.message == msg && e.name == "Error" => {}
            other => repro(&format!("catch_{name}"), &format!("{other:?}")),
        }
        if rt.status() != Status::Ok || rt.is_halted() {
            repro(&format!("catch_status_{name}"), &format!("{:?}", rt.status()));
        }
        count(&mut cats, "fault_catchability", 1);
    }

    let total: usize = cats.values().sum();
    let summary = cats.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(",");
    println!("V04B PASS seed={SEED:#018x} checks={total} categories={summary}");
}
