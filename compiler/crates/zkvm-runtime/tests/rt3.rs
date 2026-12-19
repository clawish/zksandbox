mod support;

use zkvm_runtime::strings::*;
use zkvm_runtime::*;

fn region(artifact: &[u8], input: &[u8], seed: [u8; 32], step: u64, mem: u64, cycles: u64) -> Vec<u8> {
    let mut r = Vec::new();
    r.extend_from_slice(&(artifact.len() as u64).to_be_bytes());
    r.extend_from_slice(artifact);
    r.extend_from_slice(&(input.len() as u64).to_be_bytes());
    r.extend_from_slice(input);
    r.extend_from_slice(&seed);
    r.extend_from_slice(&step.to_be_bytes());
    r.extend_from_slice(&mem.to_be_bytes());
    r.extend_from_slice(&cycles.to_be_bytes());
    r
}

fn rt(mem: u64) -> Runtime {
    Runtime::enter(&region(b"art", b"", [0; 32], 1000, mem, 1_000_000)).unwrap()
}

fn alloc(rt: &mut Runtime, s: &str) -> StringRef {
    rt.alloc_string(s.as_bytes()).unwrap()
}

fn text(rt: &Runtime, s: StringRef) -> String {
    String::from_utf8(rt.read_string(s).unwrap()).unwrap()
}

#[test]
fn vector_string_families_runtime_level_byte_exact() {
    let vectors = support::vectors_in_class("string");
    assert_eq!(vectors.len(), 17);
    for v in vectors {
        let rt = support::execute_vector(v);
        support::assert_runtime(v, &rt);
    }
}

#[test]
fn slice_substring_enforce_dynamic_codepoint_boundary_and_byte_exact_ranges() {
    let mut rt = rt(1 << 20);
    let s = alloc(&mut rt, "aé€𝄞b");
    // byte layout: a(1) é(2) €(3) 𝄞(4) b(1) => boundaries 0,1,3,6,10,11

    let x = rt.str_slice(s, 1, Some(6)).unwrap(); assert_eq!(text(&rt, x), "é€");
    let x = rt.str_slice(s, -10, Some(-1)).unwrap(); assert_eq!(text(&rt, x), "é€𝄞");
    let x = rt.str_slice(s, 6, Some(3)).unwrap(); assert_eq!(text(&rt, x), "");
    let x = rt.str_substring(s, 10, Some(1)).unwrap(); assert_eq!(text(&rt, x), "é€𝄞");
    let x = rt.str_substring(s, -5, Some(999)).unwrap(); assert_eq!(text(&rt, x), "aé€𝄞b");
    assert_eq!(rt.str_substring(s, 8, Some(1)), Err(StringError::StringBoundary));

    // Dynamic misalignment through raw primitives.
    assert_eq!(slice_bytes("é".as_bytes(), 1, None), Err(StringError::StringBoundary));
    assert_eq!(substring_bytes("é".as_bytes(), 0, Some(1)), Err(StringError::StringBoundary));
    assert_eq!(slice_bytes("€".as_bytes(), 0, Some(2)), Err(StringError::StringBoundary));


}

#[test]
fn split_empty_separator_is_string_boundary_and_parts_are_byte_exact() {
    let mut rt = rt(1 << 20);
    let s = alloc(&mut rt, "a€b€");
    let sep = alloc(&mut rt, "€");
    let parts = rt.str_split(s, sep).unwrap();
    let got: Vec<String> = parts.iter().map(|p| text(&rt, *p)).collect();
    assert_eq!(got, vec!["a", "b", ""]);

    // `"".split(",")` -> [""]; `"a,b,".split(",")` -> ["a","b",""]
    assert_eq!(split_bytes(b"", b",").unwrap(), vec![b"".to_vec()]);
    assert_eq!(
        split_bytes(b"a,b,", b",").unwrap(),
        vec![b"a".to_vec(), b"b".to_vec(), b"".to_vec()]
    );

    let empty = alloc(&mut rt, "");
    let ab = alloc(&mut rt, "a,b");
    let parts = rt.str_split(ab, empty).unwrap_or_default();
    assert!(parts.is_empty());
    assert_eq!(rt.status(), Status::StringBoundary);
    assert_eq!(rt.message(), MSG_STRING_BOUNDARY);
    assert_eq!(split_bytes(b"a,b", b""), Err(StringError::StringBoundary));

    // Constant empty separator stays a lowering compile reject; runtime-level
    // dynamic form is the pinned STRING_BOUNDARY fault above.
}

#[test]
fn replace_dollar_patterns_and_empty_pattern_follow_string_algorithm() {
    // $$, $&, $`, $', literal $1 (no capture groups).
    assert_eq!(
        replace_bytes(b"abc", b"b", b"$$-$&-$`-$'-$1"),
        Ok(b"a$-b-a-c-$1c".to_vec())
    );
    assert_eq!(
        replace_all_bytes(b"a-b-c", b"-", b"[$&]"),
        Ok(b"a[-]b[-]c".to_vec())
    );
    // $` / $' expand from the original input for each match.
    assert_eq!(
        replace_all_bytes(b"ab", b"a", b"<$`|$&|$'>"),
        Ok(b"<|a|b>b".to_vec())
    );
    assert_eq!(replace_bytes(b"abc", b"x", b"y"), Ok(b"abc".to_vec()));
    // Empty patterns match only at codepoint boundaries, never inside UTF-8.
    assert_eq!(replace_bytes(b"ab", b"", b"-"), Ok(b"-ab".to_vec()));
    assert_eq!(replace_all_bytes(b"ab", b"", b"-"), Ok(b"-a-b-".to_vec()));
    assert_eq!(
        replace_all_bytes("é".as_bytes(), b"", b"-"),
        Ok("-é-".as_bytes().to_vec())
    );
    // Multibyte search and replacement.
    assert_eq!(
        replace_all_bytes("aé€é".as_bytes(), "é".as_bytes(), "€".as_bytes()),
        Ok("a€€€".as_bytes().to_vec())
    );

}

#[test]
fn trim_methods_cover_exact_ecmascript_whitespace_codepoints() {
    let ws = [
        '\u{0009}', '\u{000A}', '\u{000B}', '\u{000C}', '\u{000D}', '\u{0020}',
        '\u{00A0}', '\u{1680}', '\u{2000}', '\u{2005}', '\u{200A}', '\u{2028}',
        '\u{2029}', '\u{202F}', '\u{205F}', '\u{3000}', '\u{FEFF}',
    ];
    let mut all_ws = String::new();
    for c in ws { all_ws.push(c); }
    assert!(is_ecmascript_whitespace(0xFEFF));
    assert!(!is_ecmascript_whitespace(0x0085)); // NEL is not ECMAScript whitespace
    assert!(!is_ecmascript_whitespace('a' as u32));

    for w in ws {
        let s = format!("{w}hi{w}");
        assert_eq!(trim_bytes(s.as_bytes()).unwrap(), b"hi", "trim U+{:04X}", w as u32);
        assert_eq!(trim_start_bytes(s.as_bytes()).unwrap(), format!("hi{w}").as_bytes());
        assert_eq!(trim_end_bytes(s.as_bytes()).unwrap(), format!("{w}hi").as_bytes());
    }
    assert_eq!(trim_bytes(b" \t\n ").unwrap(), b"");
    assert_eq!(trim_bytes("\u{0085}hi\u{0085}".as_bytes()).unwrap(), "\u{0085}hi\u{0085}".as_bytes());

    let mut rt = rt(1 << 20);
    let a = alloc(&mut rt, " \u{3000}hi\t");
    let x = rt.str_trim_start(a).unwrap(); assert_eq!(text(&rt, x), "hi\t");
    let x = rt.str_trim_end(a).unwrap(); assert_eq!(text(&rt, x), " \u{3000}hi");
    let x = rt.str_trim(a).unwrap(); assert_eq!(text(&rt, x), "hi");
}

#[test]
fn repeat_pad_at_and_code_point_at() {
    let mut rt = rt(1 << 20);
    let s = alloc(&mut rt, "ab");
    let x = rt.str_repeat(s, 0).unwrap(); assert_eq!(text(&rt, x), "");
    let x = rt.str_repeat(s, 2).unwrap(); assert_eq!(text(&rt, x), "abab");

    let pad = alloc(&mut rt, "xy");
    let x = rt.str_pad_start(s, 6, Some(pad)).unwrap(); assert_eq!(text(&rt, x), "xyxyab");
    let x = rt.str_pad_end(s, 5, None).unwrap(); assert_eq!(text(&rt, x), "ab   ");
    let x = rt.str_pad_end(s, 1, Some(pad)).unwrap(); assert_eq!(text(&rt, x), "ab");
    // Multibyte padding must not split a codepoint.
    let euro = alloc(&mut rt, "€");
    let padded = rt.str_pad_start(s, 9, Some(euro)).unwrap();
    assert_eq!(text(&rt, padded), "€€ab");
    assert_eq!(rt.str_len(padded).unwrap(), 8);
    assert_eq!(pad_start_bytes("é".as_bytes(), 5, "€".as_bytes()).unwrap(), "€é".as_bytes());

    // at() over byte offsets; negative counts from end, no continuation split.
    let multi = alloc(&mut rt, "aé€𝄞");
    // lengths 1,2,3,4 => boundaries 0,1,3,6,10; last byte index 9
    assert_eq!(rt.str_at(multi, 0).unwrap(), Some(b'a'));
    assert_eq!(rt.str_at(multi, 1).unwrap(), Some(0xC3));
    assert_eq!(rt.str_at(multi, -4).unwrap(), Some(0xF0)); // index 6, start of 𝄞
    assert_eq!(rt.str_at(multi, 11).unwrap(), None);
    assert_eq!(rt.str_at(multi, -11).unwrap(), None);
    assert_eq!(rt.str_at(multi, 2), Err(StringError::StringBoundary)); // continuation

    // codePointAt() requires codepoint alignment and returns scalar values.
    assert_eq!(rt.str_code_point_at(multi, 0).unwrap(), Some('a' as u32));
    assert_eq!(rt.str_code_point_at(multi, 1).unwrap(), Some('é' as u32));
    assert_eq!(rt.str_code_point_at(multi, 3).unwrap(), Some('€' as u32));
    assert_eq!(rt.str_code_point_at(multi, 6).unwrap(), Some('𝄞' as u32));
    assert_eq!(rt.str_code_point_at(multi, 10).unwrap(), None);
    assert_eq!(rt.str_code_point_at(multi, -1).unwrap(), None);
    assert_eq!(rt.str_code_point_at(multi, 7), Err(StringError::StringBoundary));
}

#[test]
fn search_positions_starts_ends_concat_and_identity() {
    // indexOf / lastIndexOf positions and empty needle semantics.
    assert_eq!(index_of_bytes(b"abcabc", b"bc", 0), Ok(1));
    assert_eq!(index_of_bytes(b"abcabc", b"bc", 2), Ok(4));
    assert_eq!(index_of_bytes(b"abcabc", b"bc", 5), Ok(-1));
    assert_eq!(index_of_bytes(b"abc", b"", 2), Ok(2));
    assert_eq!(index_of_bytes(b"abc", b"", 99), Ok(3));
    assert_eq!(last_index_of_bytes(b"abcabc", b"bc", 6), Ok(4));
    assert_eq!(last_index_of_bytes(b"abcabc", b"bc", 3), Ok(1));
    assert_eq!(last_index_of_bytes(b"abcabc", b"bc", 0), Ok(-1));
    assert_eq!(last_index_of_bytes(b"abc", b"", 2), Ok(2));
    assert_eq!(includes_bytes("a€b".as_bytes(), "€".as_bytes(), 0), Ok(true));
    assert_eq!(includes_bytes("a€b".as_bytes(), "€".as_bytes(), 2), Ok(false));

    // startsWith / endsWith optional positions.
    assert!(starts_with_bytes(b"hello", b"ell", Some(1)).unwrap());
    assert!(!starts_with_bytes(b"hello", b"ell", Some(2)).unwrap());
    assert!(ends_with_bytes(b"hello", b"ell", Some(4)).unwrap());
    assert!(!ends_with_bytes(b"hello", b"ell", Some(5)).unwrap());
    assert!(starts_with_bytes(b"abc", b"", Some(99)).unwrap());
    assert!(ends_with_bytes(b"abc", b"", Some(-1)).unwrap());

    let mut rt = rt(1 << 20);
    let s = alloc(&mut rt, "hello");
    let h = alloc(&mut rt, "h");
    let l = alloc(&mut rt, "l");
    let ts = rt.str_to_string(s).unwrap();
    let vo = rt.str_value_of(s).unwrap();
    assert_eq!(text(&rt, ts), "hello");
    assert_eq!(text(&rt, vo), "hello");
    let cat = rt.str_concat(s, &[h, l]).unwrap();
    assert_eq!(text(&rt, cat), "hellohl");
}

#[test]
fn from_code_point_and_pinned_unicode_case_tables() {
    assert_eq!(from_code_points(&[0x61, 0xE9, 0x20AC, 0x1D11E]).unwrap(), "aé€𝄞".as_bytes());
    assert_eq!(encode_code_point(0x61).unwrap(), b"a".to_vec());
    assert_eq!(encode_code_point(0xD800), Err(StringError::InvalidCodePoint));
    assert_eq!(encode_code_point(0x110000), Err(StringError::InvalidCodePoint));
    assert_eq!(encode_code_point(-1), Err(StringError::InvalidCodePoint));

    let mut rt = rt(1 << 20);
    let fp = rt.string_from_code_points(&[0x61, 0xE9, 0x20AC, 0x1D11E]).unwrap();
    assert_eq!(text(&rt, fp), "aé€𝄞");
    let one = rt.string_from_code_point(0x1F600).unwrap();
    assert_eq!(text(&rt, one), "😀");
    assert_eq!(rt.string_from_code_point(0xD800), Err(StringError::InvalidCodePoint));

    // Annex B.4 known answers plus Final_Sigma context cases.
    let cases_upper = [("straße", "STRASSE"), ("abc", "ABC")];
    for (inp, want) in cases_upper {
        assert_eq!(to_upper(inp).unwrap(), want, "upper {inp:?}");
    }
    let cases_lower = [
        ("Σ", "σ"),
        ("ΣΣ", "σς"),
        ("Σ.", "σ."),
        ("ΣΑ", "σα"),
        ("ΟΣ", "ος"),
    ];
    for (inp, want) in cases_lower {
        let got = to_lower(inp).unwrap();
        assert_eq!(got, want, "lower {inp:?}");
        assert_eq!(got.as_bytes().len(), want.as_bytes().len());
    }
    assert!(is_cased('A' as u32));
    assert!(is_case_ignorable('.' as u32));

    // Manifest pin matches embedded table hash/version.
    let manifest = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tables/manifest.unicode.json"
    ))
    .unwrap();
    assert!(manifest.contains(&format!("\"unicode_version\": \"{CASE_UNICODE_VERSION}\"")));
    assert!(manifest.contains(&format!("\"case_mapping\": \"{CASE_MAPPING_HASH}\"")));
    assert_eq!(CASE_UNICODE_VERSION, "15.0.0");
    assert_eq!(CASE_MAPPING_HASH.len(), 96);
}
