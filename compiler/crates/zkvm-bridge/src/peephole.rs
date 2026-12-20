//! F-26.5/F-26.10 compiler peepholes: emit the fresh fused pair precompiles
//! (`mulpair` selectors `a7 = 7/8/9`, `divrempair` selectors `a7 = 10..13`)
//! for exact canonical multiply-pair / divide-remainder-pair sequences, and
//! leave everything else as baseline RV64M instructions.
//!
//! Canonical multiply triple (no label/directive inside):
//! ```text
//!   mul  t, a0, a1       # t = low64(a0 * a1); t must not alias a0/a1/x0/sp
//!   mulh<u|su|h> a1, a0, a1   # high half into RISC-V 128-bit return register a1
//!   mv   a0, t           # low half into a0 (or `addi a0, t, 0`)
//! ```
//! Canonical divide/remainder triple (same register/hazard shape):
//! ```text
//!   div<u|w|uw> t, a0, a1       # quotient temp
//!   rem<u|w|uw> a1, a0, a1      # matching remainder into a1
//!   mv   a0, t                  # quotient into a0 (or `addi a0, t, 0`)
//! ```
//! Matching requires the exact same two source registers (`a0`, `a1`) and the
//! matching width/signedness pair (`div`+`rem`, `divu`+`remu`, `divw`+`remw`,
//! `divuw`+`remuw`). The first destination must be a safe temporary that does
//! not alias `a0`/`a1`/`x0`/`sp`; aliasing/partial/mixed/reversed sequences do
//! not match and remain baseline RV64M. The replacement uses the fresh ABI
//! (`a0=x`, `a1=y`, results in `a0=a1` registers) and preserves all original
//! registers, including the temporary's final value and the original `a7`
//! selector value.

const MULPAIR_U: &str = "7";
const MULPAIR_SU: &str = "8";
const MULPAIR_SS: &str = "9";
const DIVREMPAIR_U: &str = "10";
const DIVREMPAIR_S: &str = "11";
const DIVREMPAIR_UW: &str = "12";
const DIVREMPAIR_SW: &str = "13";

fn trim_eol(line: &str) -> &str {
    line.trim_end_matches(['\n', '\r'])
}

fn parse_instr(line: &str) -> Option<(&str, Vec<&str>)> {
    let s = trim_eol(line).trim();
    if s.is_empty() || s.starts_with('.') || s.contains(':') || s.contains('#') {
        return None;
    }
    let mut it = s.splitn(2, char::is_whitespace);
    let mnem = it.next()?;
    let rest = it.next()?.trim();
    if rest.is_empty() {
        return None;
    }
    let ops: Vec<&str> = rest.split(',').map(str::trim).collect();
    if ops.iter().any(|o| o.is_empty()) {
        return None;
    }
    Some((mnem, ops))
}

fn safe_temp(r: &str) -> bool {
    !matches!(r, "a0" | "a1" | "x0" | "zero" | "sp" | "x2")
        && !r.starts_with('$')
}

fn rewrite_canonical_pairs(asm: &str, selector_for: impl Fn(&str, &str) -> Option<&'static str>) -> String {
    let lines: Vec<&str> = asm.split_inclusive('\n').collect();
    let mut out = String::with_capacity(asm.len());
    let mut i = 0usize;
    while i < lines.len() {
        if i + 2 < lines.len() {
            if let (Some((m1, o1)), Some((m2, o2)), Some((m3, o3))) =
                (parse_instr(lines[i]), parse_instr(lines[i + 1]), parse_instr(lines[i + 2]))
            {
                let is_low_move = (m3 == "mv" && o3.len() == 2)
                    || (m3 == "addi" && o3.len() == 3 && o3[2] == "0");
                let selector = selector_for(m1, m2);
                if selector.is_some()
                    && o1.len() == 3
                    && o1[1] == "a0"
                    && o1[2] == "a1"
                    && safe_temp(o1[0])
                    && o2.len() == 3
                    && o2[0] == "a1"
                    && o2[1] == "a0"
                    && o2[2] == "a1"
                    && is_low_move
                    && o3[0] == "a0"
                    && o3[1] == o1[0]
                {
                    let t = o1[0];
                    let sel = selector.unwrap();
                    if t == "a7" {
                        // Original pair clobbers a7 with the result; the
                        // selector value need not be preserved in that case.
                        out.push_str(&format!("  li a7, {sel}\n  ecall\n  mv a7, a0\n"));
                    } else {
                        // Save the original a7 in the original result
                        // temporary, restore it after the ECALL, then leave
                        // the temporary with its original final result value.
                        out.push_str(&format!(
                            "  mv {t}, a7\n  li a7, {sel}\n  ecall\n  mv a7, {t}\n  mv {t}, a0\n"
                        ));
                    }
                    i += 3;
                    continue;
                }
            }
        }
        out.push_str(lines[i]);
        i += 1;
    }
    out
}

/// Transform exact canonical `mul` + `mulh*` + low-move triples into the fresh
/// `mulpair` ECALL ABI. Non-matching text is returned byte-for-byte.
pub fn peephole_mulpair(asm: &str) -> String {
    rewrite_canonical_pairs(asm, |m1, m2| {
        if m1 != "mul" {
            return None;
        }
        match m2 {
            "mulhu" => Some(MULPAIR_U),
            "mulhsu" => Some(MULPAIR_SU),
            "mulh" => Some(MULPAIR_SS),
            _ => None,
        }
    })
}

/// Transform exact canonical matching `div*` + `rem*` + low-move triples into
/// the fresh `divrempair` ECALL ABI. Non-matching text is returned byte-for-byte.
pub fn peephole_divrempair(asm: &str) -> String {
    rewrite_canonical_pairs(asm, |m1, m2| {
        match (m1, m2) {
            ("divu", "remu") => Some(DIVREMPAIR_U),
            ("div", "rem") => Some(DIVREMPAIR_S),
            ("divuw", "remuw") => Some(DIVREMPAIR_UW),
            ("divw", "remw") => Some(DIVREMPAIR_SW),
            _ => None,
        }
    })
}

/// Apply both canonical pair peepholes to emitted assembly.
pub fn peephole_pairs(asm: &str) -> String {
    peephole_divrempair(&peephole_mulpair(asm))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transforms_all_three_mulpair_modes_only_for_exact_canonical_triples() {
        for (hi, sel) in [("mulhu", "7"), ("mulhsu", "8"), ("mulh", "9")] {
            let src = format!(
                "  addi sp, sp, -16\n  mv t0, a7\n  mul t0, a0, a1\n  {hi} a1, a0, a1\n  mv a0, t0\n  ret\n"
            );
            let got = peephole_mulpair(&src);
            assert!(got.contains(&format!(
                "  mv t0, a7\n  li a7, {sel}\n  ecall\n  mv a7, t0\n  mv t0, a0\n"
            )), "{hi}: {got}");
            assert!(!got.contains(&format!("{hi} a1")));
            assert!(got.contains("  mv t0, a7\n"), "original prelude preserved");
        }
        let src = "  mul a2, a0, a1\n  mulhu a1, a0, a1\n  addi a0, a2, 0\n";
        let got = peephole_mulpair(src);
        assert!(got.contains("li a7, 7\n  ecall"));
        assert!(got.contains("mv a2, a0"));
        assert!(!got.contains("mulhu"));
    }

    #[test]
    fn mulpair_a7_temp_clobber_is_handled_without_saving_selector() {
        let src = "  mul a7, a0, a1\n  mulh a1, a0, a1\n  mv a0, a7\n";
        let got = peephole_mulpair(src);
        assert_eq!(got, "  li a7, 9\n  ecall\n  mv a7, a0\n");
    }

    #[test]
    fn rejects_mulpair_alias_hazards_partial_and_wrong_sign_or_shape() {
        let bad = [
            // Low destination aliases a source; second mulh would read new a0.
            "  mul a0, a0, a1\n  mulhu a1, a0, a1\n  mv a0, a0\n",
            "  mul a1, a0, a1\n  mulhu a1, a0, a1\n  mv a0, a1\n",
            // Wrong source order / different sources.
            "  mul a2, a1, a0\n  mulhu a1, a1, a0\n  mv a0, a2\n",
            "  mul a2, a0, a1\n  mulh a1, a1, a0\n  mv a0, a2\n",
            // Wrong high destination, wrong low move, partial pairs.
            "  mul a2, a0, a1\n  mulhu a2, a0, a1\n  mv a0, a2\n",
            "  mul a2, a0, a1\n  mulhu a1, a0, a1\n  mv a1, a7\n",
            "  mul a2, a0, a1\n  mulhu a1, a0, a1\n",
            "  mulhu a1, a0, a1\n  mul a2, a0, a1\n  mv a0, a2\n",
            "  mulw a2, a0, a1\n  mulhu a1, a0, a1\n  mv a0, a2\n",
            "  mul a2, a0, a1\n  mulhu a1, a0, a1\n  ecall\n",
            // Label/directive inside breaks adjacency.
            "  mul a2, a0, a1\n.Lx:\n  mulhu a1, a0, a1\n  mv a0, a2\n",
        ];
        for src in bad {
            assert_eq!(peephole_mulpair(src), src, "must not transform: {src}");
        }
    }

    #[test]
    fn transforms_all_four_divrempair_modes_only_for_exact_canonical_triples() {
        for (div, rem, sel) in [
            ("divu", "remu", "10"),
            ("div", "rem", "11"),
            ("divuw", "remuw", "12"),
            ("divw", "remw", "13"),
        ] {
            let src = format!(
                "  addi sp, sp, -16\n  mv t0, a7\n  {div} t0, a0, a1\n  {rem} a1, a0, a1\n  mv a0, t0\n  ret\n"
            );
            let got = peephole_divrempair(&src);
            assert!(got.contains(&format!(
                "  mv t0, a7\n  li a7, {sel}\n  ecall\n  mv a7, t0\n  mv t0, a0\n"
            )), "{div}/{rem}: {got}");
            assert!(!got.contains(&format!("{rem} a1")));
            assert!(!got.contains(&format!("{div} t0")));
            assert!(got.contains("  mv t0, a7\n"), "original prelude preserved");
            let alt = format!("  {div} a2, a0, a1\n  {rem} a1, a0, a1\n  addi a0, a2, 0\n");
            let got_alt = peephole_divrempair(&alt);
            assert!(got_alt.contains(&format!("li a7, {sel}\n  ecall")));
            assert!(got_alt.contains("mv a2, a0"));
        }
        // Both peepholes compose without changing ordinary code.
        let src = "  div t0, a0, a1\n  rem a1, a0, a1\n  mv a0, t0\n  mul t1, a0, a1\n  mulhu a1, a0, a1\n  mv a0, t1\n";
        let got = peephole_pairs(src);
        assert!(got.contains("li a7, 11"));
        assert!(got.contains("li a7, 7"));
        assert_eq!(got.matches("ecall").count(), 2);
    }

    #[test]
    fn divrempair_a7_temp_clobber_is_handled_without_saving_selector() {
        for (div, rem, sel) in [
            ("divu", "remu", "10"),
            ("div", "rem", "11"),
            ("divuw", "remuw", "12"),
            ("divw", "remw", "13"),
        ] {
            let src = format!("  {div} a7, a0, a1\n  {rem} a1, a0, a1\n  mv a0, a7\n");
            let got = peephole_divrempair(&src);
            assert_eq!(got, format!("  li a7, {sel}\n  ecall\n  mv a7, a0\n"));
        }
    }

    #[test]
    fn rejects_divrempair_alias_hazards_partial_and_mismatched_pairs() {
        let bad = [
            // First destination aliases a source input.
            "  div a0, a0, a1\n  rem a1, a0, a1\n  mv a0, a0\n",
            "  div a0, a0, a1\n  rem a1, a0, a1\n  addi a0, a0, 0\n",
            "  divu a1, a0, a1\n  remu a1, a0, a1\n  mv a0, a1\n",
            // Mismatched width/signedness or unrelated ops.
            "  div a2, a0, a1\n  remu a1, a0, a1\n  mv a0, a2\n",
            "  divu a2, a0, a1\n  rem a1, a0, a1\n  mv a0, a2\n",
            "  divw a2, a0, a1\n  remw a1, a0, a1\n  addi a2, a2, 0\n",
            "  div a2, a0, a1\n  remw a1, a0, a1\n  mv a0, a2\n",
            "  divuw a2, a0, a1\n  remuw a1, a0, a1\n  ecall\n",
            // Wrong source operands/order/destination/move.
            "  div a2, a1, a0\n  rem a1, a1, a0\n  mv a0, a2\n",
            "  div a2, a0, a1\n  rem a1, a1, a0\n  mv a0, a2\n",
            "  div a2, a0, a1\n  rem a2, a0, a1\n  mv a0, a2\n",
            "  div a2, a0, a1\n  rem a1, a0, a1\n  mv a1, a7\n",
            // Partial pairs, reversed order, extra/different op, label inside.
            "  div a2, a0, a1\n  rem a1, a0, a1\n",
            "  remu a1, a0, a1\n  divu a2, a0, a1\n  mv a0, a2\n",
            "  divu a2, a0, a1\n  rem a1, a0, a1\n  mv a0, a2\n",
            "  mul a2, a0, a1\n  mulh a1, a0, a1\n  mv a0, a2\n",
            "  divu a2, a0, a1\n.Lx:\n  remu a1, a0, a1\n  mv a0, a2\n",
            // Safe temp cannot be x0/sp.
            "  div x0, a0, a1\n  rem x0, a0, a1\n  mv a0, x0\n",
            "  div sp, a0, a1\n  rem sp, a0, a1\n  mv a0, sp\n",
        ];
        for src in bad {
            assert_eq!(peephole_divrempair(src), src, "must not transform: {src}");
        }
    }
}
