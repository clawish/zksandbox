//! F-26.5 compiler peephole: emit the fresh `glue_mul` fused multiply-pair
//! precompile (`ecall` with selector `a7 = 7/8/9`) for an exact canonical
//! three-instruction multiply-pair sequence, and leave everything else as
//! baseline RV64M instructions.
//!
//! Matched sequence (exact register/source shape; no label or directive inside):
//! ```text
//!   mul  t, a0, a1       # t = low64(a0 * a1); t must not alias a0/a1/x0/sp
//!   mulh<u|su|h> a1, a0, a1   # high half into RISC-V 128-bit return register a1
//!   mv   a0, t           # low half into a0 (or `addi a0, t, 0`)
//! ```
//! The order is required by sequential register semantics: the first `mul`
//! must write a temporary that is not a source operand, otherwise the second
//! high-half instruction would read a clobbered input. The replacement uses
//! the fresh ABI (`a0=x`, `a1=y`, `a0=lo`, `a1=hi`, selector in `a7`) and
//! preserves the original registers, including the temporary's final low
//! value and the original `a7` selector value. `mulh` maps to selector 9
//! (signed×signed), `mulhsu` to 8 (signed `a0` × unsigned `a1`), and `mulhu`
//! to 7 (unsigned×unsigned). Partial pairs, mixed source registers, wrong
//! order, `mulw`, divide/remainder, and source/destination aliasing hazards do
//! not match and remain baseline instructions.

const GLUE_MUL_U: &str = "7";
const GLUE_MUL_SU: &str = "8";
const GLUE_MUL_SS: &str = "9";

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

/// Transform exact canonical `mul` + `mulh*` + low-move triples into the
/// fresh `glue_mul` ECALL ABI. Non-matching text is returned byte-for-byte.
pub fn peephole_glue_mul(asm: &str) -> String {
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
                let selector = match m2 {
                    "mulhu" => Some(GLUE_MUL_U),
                    "mulhsu" => Some(GLUE_MUL_SU),
                    "mulh" => Some(GLUE_MUL_SS),
                    _ => None,
                };
                if m1 == "mul"
                    && o1.len() == 3
                    && o1[1] == "a0"
                    && o1[2] == "a1"
                    && safe_temp(o1[0])
                    && selector.is_some()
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
                        // Original pair clobbers a7 with the low result; the
                        // selector value need not be preserved in that case.
                        out.push_str(&format!(
                            "  li a7, {sel}\n  ecall\n  mv a7, a0\n"
                        ));
                    } else {
                        // Save the original a7 in the original low-result
                        // temporary, restore it after the ECALL, then leave
                        // the temporary with its original final low value.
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transforms_all_three_modes_only_for_exact_canonical_triples() {
        for (hi, sel) in [("mulhu", "7"), ("mulhsu", "8"), ("mulh", "9")] {
            let src = format!(
                "  addi sp, sp, -16\n  mv t0, a7\n  mul t0, a0, a1\n  {hi} a1, a0, a1\n  mv a0, t0\n  ret\n"
            );
            let got = peephole_glue_mul(&src);
            assert!(got.contains(&format!(
                "  mv t0, a7\n  li a7, {sel}\n  ecall\n  mv a7, t0\n  mv t0, a0\n"
            )), "{hi}: {got}");
            assert!(!got.contains(&format!("{hi} a1")));
            assert!(got.contains("  mv t0, a7\n"), "original prelude preserved");
        }
        let src = "  mul a2, a0, a1\n  mulhu a1, a0, a1\n  addi a0, a2, 0\n";
        let got = peephole_glue_mul(src);
        assert!(got.contains("li a7, 7\n  ecall"));
        assert!(got.contains("mv a2, a0"));
        assert!(!got.contains("mulhu"));
    }

    #[test]
    fn a7_temp_clobber_is_handled_without_saving_selector() {
        let src = "  mul a7, a0, a1\n  mulh a1, a0, a1\n  mv a0, a7\n";
        let got = peephole_glue_mul(src);
        assert_eq!(got, "  li a7, 9\n  ecall\n  mv a7, a0\n");
    }

    #[test]
    fn rejects_alias_hazards_partial_and_wrong_sign_or_shape() {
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
            assert_eq!(peephole_glue_mul(src), src, "must not transform: {src}");
        }
    }
}
