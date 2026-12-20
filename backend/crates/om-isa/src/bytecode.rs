//! Virtual instruction set, RV64IM -> bytecode-table expansion, and the
//! virtual machine. Mirrors `reference/openmagnetar/bytecode.py`; see
//! `docs/spec/09-isa.md`. A *virtual instruction* is one ROM [`Row`]; the
//! circuit (spec 10) is a fixed datapath steered by the row's columns.
//! [`datapath`] is the single source of truth for per-cycle intermediates.

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::riscv::{Instr, M32, M64, Op, RAM_BASE, Trap, decode, sext};

pub const HALTED_UPC: u32 = 0;
pub const TRAP_UPC: u32 = 1;
/// Virtual register used by multi-cycle expansions.
pub const TEMP_REG: u8 = 32;

/// Shift kinds of CONVENTIONS C7 (Python `KIND` values).
pub mod kind {
    pub const SLL: u8 = 0;
    pub const SRL: u8 = 1;
    pub const SRA: u8 = 2;
    pub const SLLW: u8 = 3;
    pub const SRLW: u8 = 4;
    pub const SRAW: u8 = 5;
    pub const SEXT32: u8 = 6;
    pub const ZEXT32: u8 = 7;
}

/// Python `KIND[name]`.
pub fn kind_of(name: &str) -> Option<u8> {
    Some(match name {
        "SLL" => kind::SLL,
        "SRL" => kind::SRL,
        "SRA" => kind::SRA,
        "SLLW" => kind::SLLW,
        "SRLW" => kind::SRLW,
        "SRAW" => kind::SRAW,
        "SEXT32" => kind::SEXT32,
        "ZEXT32" => kind::ZEXT32,
        _ => return None,
    })
}

/// One ROM column descriptor (Python `Column`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Column {
    pub name: &'static str,
    pub width: u32,
    pub meaning: &'static str,
}

const fn col(name: &'static str, width: u32, meaning: &'static str) -> Column {
    Column {
        name,
        width,
        meaning,
    }
}

/// The 26 one-bit flags, in `FLAG_NAMES` order.
pub const FLAG_NAMES: [&str; 26] = [
    "head", "halted", "ecall", "trap", "b_imm", "sub", "w", "c_add", "e", "g", "f_ltu", "f_lts",
    "f_cmp", "g_slt", "f_eq", "br", "inv", "sh_imm", "mem", "a_h", "a_w", "a_d", "jalr", "ldsb",
    "ldsh", "ldsw",
];

/// The ROM columns in `bytecode.COLUMNS` order (430 bits total). This is
/// also the order in which spec 07 concatenates a read value's columns.
pub const COLUMNS: [Column; 41] = [
    col("upc", 32, "micro-PC of this row (identity column)"),
    col("rpc", 64, "RV64I pc of the instruction this row belongs to"),
    col(
        "rs1",
        6,
        "register read port 1 (6-bit index; virtual regs 32..63)",
    ),
    col("rs2", 6, "register read port 2"),
    col("rd", 6, "register write port (0 = no write)"),
    col(
        "imm",
        64,
        "sign-extended immediate (ALU B operand / address offset)",
    ),
    col(
        "kc",
        64,
        "constant result word (LUI, AUIPC, link address pc+4)",
    ),
    col("seq", 32, "next micro-PC when not taken / not indirect"),
    col("tgt", 32, "next micro-PC when a branch is taken"),
    col(
        "head",
        1,
        "first row of an RV64I instruction (valid JALR/branch target)",
    ),
    col("halted", 1, "HALTED padding row (binds exit code)"),
    col("ecall", 1, "HALT row: requires a7 (rs2 value) = 0"),
    col("trap", 1, "unprovable row: circuit requires trap = 0"),
    col("b_imm", 1, "ALU B operand is imm (else rs2 value)"),
    col("sub", 1, "adder subtracts (B inverted, carry-in 1)"),
    col(
        "w",
        1,
        "sign-extend adder result from bit 31 (ADDW, SUBW, ADDIW, word shift stages)",
    ),
    col("c_add", 1, "result gets adder output S'"),
    col("e", 1, "result gets XOR of operands (XOR, OR)"),
    col("g", 1, "result gets AND of operands (AND, OR)"),
    col("f_ltu", 1, "unsigned compare (SLTU, BLTU, BGEU)"),
    col("f_lts", 1, "signed compare (SLT, BLT, BGE)"),
    col("f_cmp", 1, "f_ltu or f_lts"),
    col(
        "g_slt",
        1,
        "write comparison bit to rd (SLT, SLTU, SLTI, SLTIU)",
    ),
    col("f_eq", 1, "equality test (BEQ, BNE)"),
    col("br", 1, "conditional branch"),
    col("inv", 1, "invert branch condition"),
    col("sh_imm", 1, "static (unconditional) shift"),
    col("mem", 1, "RAM access (load or store)"),
    col("a_h", 1, "access width >= 2 bytes (alignment)"),
    col("a_w", 1, "access width >= 4 bytes"),
    col("a_d", 1, "access width = 8 bytes"),
    col("jalr", 1, "indirect jump: next micro-PC is dynamic"),
    col("ldsb", 1, "signed byte load (sign = extracted bit 7)"),
    col("ldsh", 1, "signed halfword load (bit 15)"),
    col("ldsw", 1, "signed word load (bit 31)"),
    col(
        "bsel",
        6,
        "one-hot: bit of rs2 value that conditions a shift stage (0 = unconditional)",
    ),
    col("ln", 8, "load: byte lanes copied from the extracted word"),
    col("fill", 8, "load: byte lanes filled with the sign bit"),
    col("st_w", 4, "store width one-hot {SB,SH,SW,SD} (router Q_st)"),
    col(
        "Q_lo",
        64,
        "one-hot shift amount (router Q_lo); 0 if no shift",
    ),
    col("Q_hi", 8, "one-hot shift kind (router Q_hi); 0 if no shift"),
];

/// Python `COLUMN_BY_NAME[name]`.
pub fn column_by_name(name: &str) -> Option<&'static Column> {
    COLUMNS.iter().find(|c| c.name == name)
}

/// One bytecode ROM row: a virtual instruction (Python row dict). Vector
/// columns hold bit `i` at bit `i` of the integer, as in Python.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Row {
    pub upc: u32,
    pub rpc: u64,
    pub rs1: u8,
    pub rs2: u8,
    pub rd: u8,
    pub imm: u64,
    pub kc: u64,
    pub seq: u32,
    pub tgt: u32,
    pub head: bool,
    pub halted: bool,
    pub ecall: bool,
    pub trap: bool,
    pub b_imm: bool,
    pub sub: bool,
    pub w: bool,
    pub c_add: bool,
    pub e: bool,
    pub g: bool,
    pub f_ltu: bool,
    pub f_lts: bool,
    pub f_cmp: bool,
    pub g_slt: bool,
    pub f_eq: bool,
    pub br: bool,
    pub inv: bool,
    pub sh_imm: bool,
    pub mem: bool,
    pub a_h: bool,
    pub a_w: bool,
    pub a_d: bool,
    pub jalr: bool,
    pub ldsb: bool,
    pub ldsh: bool,
    pub ldsw: bool,
    /// Precompile 8x8 tile row (rf bit 50): rdv = (v1 & 0xff) * (v2 & 0xff).
    pub pmul8: bool,
    /// P-09 probe direct low64 multiply row (rf bit 51).
    #[cfg(any(feature = "p09_w8192", feature = "p09_w4096"))]
    pub p09_mul_lo: bool,
    /// P-09 probe direct low32 sign-extended multiply row (rf bit 52).
    #[cfg(any(feature = "p09_w8192", feature = "p09_w4096"))]
    pub p09_mulw: bool,
    /// P-09 probe DIAG8 diagonal gadget row (rf bit 53).
    #[cfg(any(feature = "p09_w8192", feature = "p09_w4096"))]
    pub p09_diag8: bool,
    /// P-09 probe byte-reverse row (rf bit 54).
    #[cfg(any(feature = "p09_w8192", feature = "p09_w4096"))]
    pub p09_bswap: bool,
    /// P-09 probe direct unsigned-high multiply row (rf bit 55).
    #[cfg(any(feature = "p09_w8192", feature = "p09_w4096"))]
    pub p09_mulhu: bool,
    /// P-09 probe direct signed-unsigned-high multiply row (rf bit 56).
    #[cfg(any(feature = "p09_w8192", feature = "p09_w4096"))]
    pub p09_mulhsu: bool,
    /// P-09 probe direct signed-signed-high multiply row (rf bit 57).
    #[cfg(any(feature = "p09_w8192", feature = "p09_w4096"))]
    pub p09_mulh: bool,
    /// P-10 probe 32x32 selected-half product row (rf bit 58).
    #[cfg(feature = "p10_w4096_direct")]
    pub p10_prod: bool,
    /// P-10 probe low32 sign-extended product row (rf bit 59).
    #[cfg(feature = "p10_w4096_direct")]
    pub p10_mulw: bool,
    /// P-10 probe packed low-half product + v1 high row (rf bit 60).
    #[cfg(feature = "p10_w4096_direct")]
    pub p10_low_lh_pack: bool,
    /// P-10 probe shifted sum product + v1 low row (rf bit 61).
    #[cfg(feature = "p10_w4096_direct")]
    pub p10_low_hl_sum: bool,
    /// 6-bit one-hot (or zero): which bit of `rs2` conditions a shift stage.
    pub bsel: u8,
    /// Load: byte lanes copied from the extracted word.
    pub ln: u8,
    /// Load: byte lanes filled with the sign.
    pub fill: u8,
    /// Store width one-hot `{SB, SH, SW, SD}`; zero on non-stores.
    pub st_w: u8,
    /// One-hot shift amount 0..63; zero if no shift.
    pub q_lo: u64,
    /// One-hot shift kind 0..7; zero if no shift.
    pub q_hi: u8,
}

impl Row {
    /// The flag named `name` (one of [`FLAG_NAMES`]), if it exists.
    pub fn flag(&self, name: &str) -> Option<bool> {
        Some(match name {
            "head" => self.head,
            "halted" => self.halted,
            "ecall" => self.ecall,
            "trap" => self.trap,
            "b_imm" => self.b_imm,
            "sub" => self.sub,
            "w" => self.w,
            "c_add" => self.c_add,
            "e" => self.e,
            "g" => self.g,
            "f_ltu" => self.f_ltu,
            "f_lts" => self.f_lts,
            "f_cmp" => self.f_cmp,
            "g_slt" => self.g_slt,
            "f_eq" => self.f_eq,
            "br" => self.br,
            "inv" => self.inv,
            "sh_imm" => self.sh_imm,
            "mem" => self.mem,
            "a_h" => self.a_h,
            "a_w" => self.a_w,
            "a_d" => self.a_d,
            "jalr" => self.jalr,
            "ldsb" => self.ldsb,
            "ldsh" => self.ldsh,
            "ldsw" => self.ldsw,
            "pmul8" => self.pmul8,
            #[cfg(any(feature = "p09_w8192", feature = "p09_w4096"))]
            "p09_mul_lo" => self.p09_mul_lo,
            #[cfg(any(feature = "p09_w8192", feature = "p09_w4096"))]
            "p09_mulw" => self.p09_mulw,
            #[cfg(any(feature = "p09_w8192", feature = "p09_w4096"))]
            "p09_diag8" => self.p09_diag8,
            #[cfg(any(feature = "p09_w8192", feature = "p09_w4096"))]
            "p09_bswap" => self.p09_bswap,
            #[cfg(any(feature = "p09_w8192", feature = "p09_w4096"))]
            "p09_mulhu" => self.p09_mulhu,
            #[cfg(any(feature = "p09_w8192", feature = "p09_w4096"))]
            "p09_mulhsu" => self.p09_mulhsu,
            #[cfg(any(feature = "p09_w8192", feature = "p09_w4096"))]
            "p09_mulh" => self.p09_mulh,
            #[cfg(feature = "p10_w4096_direct")]
            "p10_prod" => self.p10_prod,
            #[cfg(feature = "p10_w4096_direct")]
            "p10_mulw" => self.p10_mulw,
            #[cfg(feature = "p10_w4096_direct")]
            "p10_low_lh_pack" => self.p10_low_lh_pack,
            #[cfg(feature = "p10_w4096_direct")]
            "p10_low_hl_sum" => self.p10_low_hl_sum,
            _ => return None,
        })
    }

    /// The column named `name` as an integer (Python `row[name]`), for
    /// Shout table construction by column name. `None` for unknown names.
    pub fn get(&self, name: &str) -> Option<u64> {
        Some(match name {
            "upc" => u64::from(self.upc),
            "rpc" => self.rpc,
            "rs1" => u64::from(self.rs1),
            "rs2" => u64::from(self.rs2),
            "rd" => u64::from(self.rd),
            "imm" => self.imm,
            "kc" => self.kc,
            "seq" => u64::from(self.seq),
            "tgt" => u64::from(self.tgt),
            "bsel" => u64::from(self.bsel),
            "ln" => u64::from(self.ln),
            "fill" => u64::from(self.fill),
            "st_w" => u64::from(self.st_w),
            "Q_lo" => self.q_lo,
            "Q_hi" => u64::from(self.q_hi),
            other => u64::from(self.flag(other)?),
        })
    }

    /// All 41 column values in [`COLUMNS`] order.
    pub fn values(&self) -> [u64; 41] {
        let mut out = [0u64; 41];
        for (i, c) in COLUMNS.iter().enumerate() {
            out[i] = self.get(c.name).expect("COLUMNS name");
        }
        out
    }
}

/// Python `blank_row()`: an all-zero row.
pub fn blank_row() -> Row {
    Row::default()
}

// ---------------------------------------------------------------------------
// Router semantics (C7)
// ---------------------------------------------------------------------------

/// The shift routing semantics of C7 (Python `shift_apply`). Invalid
/// amounts map every output to zero.
///
/// # Panics
/// On `kind > 7`, matching Python's `ValueError`.
pub fn shift_apply(kind: u8, amt: u32, src: u64) -> u64 {
    let lo = src & M32;
    match kind {
        kind::SLL => {
            if amt >= 64 {
                0
            } else {
                src << amt
            }
        }
        kind::SRL => {
            if amt >= 64 {
                0
            } else {
                src >> amt
            }
        }
        kind::SRA => {
            if amt >= 64 {
                if src >> 63 == 1 { M64 } else { 0 }
            } else {
                (src as i64 >> amt) as u64
            }
        }
        kind::SLLW => {
            if amt < 32 {
                sext((src << amt) & M32, 32) as u64
            } else {
                0
            }
        }
        kind::SRLW => {
            if amt < 32 {
                sext(lo >> amt, 32) as u64
            } else {
                0
            }
        }
        kind::SRAW => {
            if amt < 32 {
                (sext(lo, 32) >> amt) as u64
            } else {
                0
            }
        }
        kind::SEXT32 => {
            if amt == 0 {
                sext(lo, 32) as u64
            } else {
                0
            }
        }
        kind::ZEXT32 => {
            if amt == 0 {
                lo
            } else {
                0
            }
        }
        _ => panic!("shift_apply: bad kind {kind}"),
    }
}

/// New RAM word of a store (Python `store_apply`). `width_sel` in 0..3
/// (SB, SH, SW, SD); `off` is the low 3 bits of the byte address.
pub fn store_apply(width_sel: u8, off: u32, old: u64, src: u64) -> u64 {
    assert!(width_sel <= 3, "store_apply: bad width_sel {width_sel}");
    let nb = 1u32 << width_sel;
    let field: u64 = if nb == 8 { M64 } else { (1u64 << (8 * nb)) - 1 };
    let mask = field << (8 * off);
    (old & !mask) | ((src << (8 * off)) & mask)
}

/// Index of the single set bit, or `None` for zero (Python
/// `onehot_index`).
///
/// # Panics
/// If `x` has more than one bit set, matching Python's `assert`.
pub fn onehot_index(x: u64) -> Option<u32> {
    if x == 0 {
        return None;
    }
    assert!(x & (x - 1) == 0, "not one-hot");
    Some(x.trailing_zeros())
}

/// Bit `i` of `x` as 0/1 (Python `bit`).
pub fn bit(x: u64, i: u32) -> u64 {
    (x >> i) & 1
}

/// Byte mask of a lane set (Python `lane_mask`).
pub fn lane_mask(lanes: u8) -> u64 {
    let mut m = 0u64;
    for k in 0..8 {
        if (lanes >> k) & 1 == 1 {
            m |= 0xFFu64 << (8 * k);
        }
    }
    m
}

// ---------------------------------------------------------------------------
// Per-cycle datapath (the semantics the circuit arithmetizes)
// ---------------------------------------------------------------------------

/// All per-cycle datapath intermediates (Python `datapath` dict). Field
/// names are the Python keys in snake_case: `Bop`→`bop`, `S`→`s`,
/// `Dw`→`dw`, `Sp`→`sp`, `X`→`x`, `AND`→`and_val`, `T0..T2`→`t0..t2`,
/// `Y`→`y`, `Gs`→`gs`, `L`→`l`. One-bit values are `bool`; `rdslt` and
/// `eqres` keep Python's integer 0/1 values as `u64` because `rdslt` is
/// XORed into `rdv`. Python's `shift` entry is `(kind, amt)` when both
/// one-hots are present and `None` otherwise (Python can also emit
/// `(None, amt)` for a malformed row with only `Q_lo` set; such rows are
/// never produced by [`expand`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Datapath {
    pub bop: u64,
    pub cin: u64,
    pub cout: bool,
    pub s: u64,
    pub dw: u64,
    pub sp: u64,
    pub x: u64,
    pub and_val: u64,
    pub t0: u64,
    pub t1: u64,
    pub t2: u64,
    pub nw: u64,
    pub eq: bool,
    pub off: u8,
    pub p: [bool; 6],
    pub cond: bool,
    pub y: u64,
    pub gs: u64,
    pub u1: bool,
    pub u2: bool,
    pub cmp: bool,
    pub rdslt: u64,
    pub eqres: u64,
    pub take: bool,
    pub x1: u64,
    pub x2: u64,
    pub x3: u64,
    pub tb: bool,
    pub th: bool,
    pub tw: bool,
    pub m: u64,
    pub l: u64,
    pub rdv: u64,
    pub shift: Option<(u8, u8)>,
}

/// The datapath semantics of one row (spec 9.3; Python `datapath`).
/// `v1 = reg[rs1]`, `v2 = reg[rs2]`, `rw` is the RAM word read.
pub fn datapath(r: &Row, v1: u64, v2: u64, rw: u64) -> Datapath {
    let bop = if r.b_imm { r.imm } else { v2 };
    let bp = bop ^ if r.sub { M64 } else { 0 };
    let mut c = u64::from(r.sub);
    let mut cin = 0u64;
    for i in 0..64 {
        cin |= c << i;
        let (a, b) = (bit(v1, i), bit(bp, i));
        c = (a & b) | (a & c) | (b & c);
    }
    let cout = c == 1;
    let s = v1 ^ bp ^ cin;
    let s31 = bit(s, 31) == 1;
    let dw = if r.w {
        (s ^ if s31 { M64 } else { 0 }) & (M32 << 32)
    } else {
        0
    };
    let sp = s ^ dw;
    let x = v1 ^ bop;
    let and_val = v1 & bop;
    let t0 = if r.c_add { sp } else { 0 };
    let t1 = t0 ^ if r.e { x } else { 0 };
    let t2 = t1 ^ if r.g { and_val } else { 0 };
    let mut nw = 0u64;
    let mut n = bit(s, 0);
    for i in 1..64 {
        n |= bit(s, i);
        nw |= n << i;
    }
    let eq = n == 0;
    let off = (s & 7) as u8;
    let mut p = [false; 6];
    for (k, pk) in p.iter_mut().enumerate() {
        *pk = (r.bsel >> k) & 1 == 1 && bit(v2, k as u32) == 1;
    }
    let mut cond = r.sh_imm;
    for pk in p {
        cond ^= pk;
    }
    let qa = onehot_index(r.q_lo);
    let qk = onehot_index(u64::from(r.q_hi));
    let (y, shift) = match (qa, qk) {
        (Some(a), Some(k)) => (shift_apply(k as u8, a, v1), Some((k as u8, a as u8))),
        _ => (0, None),
    };
    let gs = if cond { sp ^ y } else { 0 };
    let ltu = !cout;
    let u1 = r.f_cmp && ltu;
    let u2 = r.f_lts && (bit(v1, 63) ^ bit(bop, 63) == 1);
    let cmp = u1 ^ u2;
    let rdslt = u64::from(r.g_slt && cmp);
    let eqres = u64::from(r.f_eq && eq);
    let take = r.br && (cmp ^ (eqres == 1) ^ r.inv);
    let x1 = if off & 1 == 1 { rw >> 8 } else { rw };
    let x2 = if off & 2 == 2 { x1 >> 16 } else { x1 };
    let x3 = if off & 4 == 4 { x2 >> 32 } else { x2 };
    let tb = r.ldsb && bit(x3, 7) == 1;
    let th = r.ldsh && bit(x3, 15) == 1;
    let tw = r.ldsw && bit(x3, 31) == 1;
    let m = x3 & lane_mask(r.ln);
    let l = m ^ if tb ^ th ^ tw { lane_mask(r.fill) } else { 0 };
    let rdv = t2 ^ gs ^ l ^ rdslt ^ r.kc;
    Datapath {
        bop,
        cin,
        cout,
        s,
        dw,
        sp,
        x,
        and_val,
        t0,
        t1,
        t2,
        nw,
        eq,
        off,
        p,
        cond,
        y,
        gs,
        u1,
        u2,
        cmp,
        rdslt,
        eqres,
        take,
        x1,
        x2,
        x3,
        tb,
        th,
        tw,
        m,
        l,
        rdv,
        shift,
    }
}

// ---------------------------------------------------------------------------
// Expansion
// ---------------------------------------------------------------------------

/// An expanded program: the bytecode ROM and its derivation data
/// (Python `Program`). The column list is the shared [`COLUMNS`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Program {
    pub rom: Vec<Row>,
    pub upc_of_pc: BTreeMap<u64, u32>,
    pub entry_pc: u64,
    pub entry_upc: u32,
    pub code: BTreeMap<u64, u32>,
    pub cycles_of_pc: BTreeMap<u64, usize>,
}

impl Program {
    /// Python `Program.columns` (always [`COLUMNS`]).
    pub fn columns(&self) -> &'static [Column; 41] {
        &COLUMNS
    }
}

fn imm_alu_base(op: Op) -> Option<Op> {
    Some(match op {
        Op::Addi => Op::Add,
        Op::Slti => Op::Slt,
        Op::Sltiu => Op::Sltu,
        Op::Xori => Op::Xor,
        Op::Ori => Op::Or,
        Op::Andi => Op::And,
        Op::Addiw => Op::Addw,
        _ => return None,
    })
}

fn is_rr_alu(op: Op) -> bool {
    matches!(
        op,
        Op::Add | Op::Sub | Op::Xor | Op::Or | Op::And | Op::Slt | Op::Sltu | Op::Addw | Op::Subw
    )
}

fn shift_imm_kind(op: Op) -> Option<u8> {
    Some(match op {
        Op::Slli => kind::SLL,
        Op::Srli => kind::SRL,
        Op::Srai => kind::SRA,
        Op::Slliw => kind::SLLW,
        Op::Srliw => kind::SRLW,
        Op::Sraiw => kind::SRAW,
        _ => return None,
    })
}

fn shift_reg_kind(op: Op) -> Option<u8> {
    Some(match op {
        Op::Sll => kind::SLL,
        Op::Srl => kind::SRL,
        Op::Sra => kind::SRA,
        Op::Sllw => kind::SLLW,
        Op::Srlw => kind::SRLW,
        Op::Sraw => kind::SRAW,
        _ => return None,
    })
}

fn set_alu_flags(r: &mut Row, op: Op) {
    match op {
        Op::Add | Op::Addw => {
            r.c_add = true;
            r.w = op == Op::Addw;
        }
        Op::Sub | Op::Subw => {
            r.c_add = true;
            r.sub = true;
            r.w = op == Op::Subw;
        }
        Op::Xor => r.e = true,
        Op::Or => {
            r.e = true;
            r.g = true;
        }
        Op::And => r.g = true,
        Op::Slt => {
            r.sub = true;
            r.f_lts = true;
            r.f_cmp = true;
            r.g_slt = true;
        }
        Op::Sltu => {
            r.sub = true;
            r.f_ltu = true;
            r.f_cmp = true;
            r.g_slt = true;
        }
        _ => panic!("_alu_flags: {}", op.name()),
    }
}

/// Sentinel bit for a target local to the current instruction expansion.
pub const LOCAL_TGT_BASE: u32 = 0x8000_0000;

fn enc_r(f7: u32, rs2: u32, rs1: u32, f3: u32, rd: u32) -> u32 {
    (f7 << 25) | (rs2 << 20) | (rs1 << 15) | (f3 << 12) | (rd << 7) | 0x33
}

fn enc_i(imm: u32, rs1: u32, f3: u32, rd: u32, opcode: u32) -> u32 {
    ((imm & 0xfff) << 20) | (rs1 << 15) | (f3 << 12) | (rd << 7) | opcode
}

fn branch_word(rs1: u32, rs2: u32) -> u32 {
    (rs2 << 20) | (rs1 << 15) | 0x63
}

/// One 1-row ordinary instruction expansion. Instruction bits are decoded with
/// placeholder architectural registers (1) and the row's register fields are then
/// patched to the requested (possibly virtual 32..63) registers.
fn ins_row_regs(
    word: u32,
    rs1v: u8,
    rs2v: u8,
    rdv: u8,
    local_tgt: Option<u32>,
) -> (Row, Option<u32>) {
    let i = decode(word);
    let marker = local_tgt.map_or(0, |o| LOCAL_TGT_BASE | o);
    let mut rows = expand_instr_inner(&i, 0, &|_| marker);
    assert_eq!(rows.len(), 1, "macro instruction must be 1 row");
    let (mut r, sq) = rows.pop().unwrap();
    r.rs1 = rs1v;
    r.rs2 = rs2v;
    if rdv != 0 {
        r.rd = rdv;
    }
    (r, sq)
}

/// `addi rd, rs1, imm` with arbitrary virtual register indices.
fn row_addi(rd: u8, rs1: u8, imm: u32, tgt: Option<u32>) -> (Row, Option<u32>) {
    ins_row_regs(enc_i(imm, 1, 0, 1, 0x13), rs1, 0, rd, tgt)
}

// ---------------------------------------------------------------------------
// RV64M macro expansion (F-26.3 functional baseline)
// ---------------------------------------------------------------------------
//
// Every M instruction is expanded through the normal `expand` path into a
// straight-line sequence of virtual rows. The sequence writes only virtual
// registers (32..63) until its final row, which writes the architectural `rd`
// exactly once (or emits one NOP when `rd == 0`). Multiply uses the 8x8
// `pmul8` tile row over the 120-bit pw reserve; divide/remainder uses a
// branchless restoring core. Both are functional baselines; multiply row
// optimization to the F-26.4 target is separate.

/// High-half result register after [`expand_mul_full`]; low-half results stay
/// in the S0 diagonal accumulator.
const MUL_HI: u8 = 33;
/// Scratch for a non-first pmul8 tile before accumulation.
const MUL_TILE_TMP: u8 = 61;

fn row_r(f7: u32, f3: u32, rs1: u8, rs2: u8, rd: u8) -> (Row, Option<u32>) {
    ins_row_regs(enc_r(f7, 1, 1, f3, 1), rs1, rs2, rd, None)
}

fn row_i(f3: u32, imm: u32, rs1: u8, rd: u8) -> (Row, Option<u32>) {
    ins_row_regs(enc_i(imm, 1, f3, 1, 0x13), rs1, 0, rd, None)
}

fn row_slli(rs1: u8, sh: u32, rd: u8) -> (Row, Option<u32>) {
    row_i(1, sh, rs1, rd)
}

fn row_srli(rs1: u8, sh: u32, rd: u8) -> (Row, Option<u32>) {
    row_i(5, sh, rs1, rd)
}

fn row_srai(rs1: u8, sh: u32, rd: u8) -> (Row, Option<u32>) {
    // SRAI funct6 = 010000 occupies imm bits 11..6 (0x400 | shamt).
    row_i(5, 0x400 | sh, rs1, rd)
}

fn row_addiw(rs1: u8, rd: u8) -> (Row, Option<u32>) {
    ins_row_regs(enc_i(0, 1, 0, 1, 0x1B), rs1, 0, rd, None)
}

fn row_pmul8(rs1: u8, rs2: u8, rd: u8) -> (Row, Option<u32>) {
    (
        Row {
            rs1,
            rs2,
            rd,
            pmul8: true,
            ..Row::default()
        },
        None,
    )
}

/// Register layout shared by the byte-tile multiply schedules:
/// A_1..A_7 = 32..38, B_1..B_7 = 39..45, diagonal sums S_0..S_14 = 46..60.
fn mul_a_byte(a: u8, i: u32) -> u8 {
    if i == 0 { a } else { 32 + (i as u8 - 1) }
}
fn mul_b_byte(b: u8, j: u32) -> u8 {
    if j == 0 { b } else { 39 + (j as u8 - 1) }
}
fn mul_s(k: u32) -> u8 {
    46 + k as u8
}

/// Extract byte-shifted copies and compute diagonal sums S_0..S_max_k using
/// pmul8 tiles plus minimum add rows. Only the low `n = max_k + 1` operand
/// bytes (up to 8) participate.
fn expand_mul_diagonals(
    rows: &mut Vec<(Row, Option<u32>)>,
    a: u8,
    b: u8,
    max_k: u32,
) {
    let n = (max_k + 1).min(8);
    for i in 1..=(n - 1).min(7) {
        rows.push(row_srli(a, 8 * i, mul_a_byte(a, i)));
    }
    for j in 1..=(n - 1).min(7) {
        rows.push(row_srli(b, 8 * j, mul_b_byte(b, j)));
    }
    for k in 0..=max_k {
        let i0 = k.saturating_sub(n - 1);
        let i1 = k.min(n - 1);
        let mut first = true;
        for i in i0..=i1 {
            let j = k - i;
            if first {
                rows.push(row_pmul8(mul_a_byte(a, i), mul_b_byte(b, j), mul_s(k)));
                first = false;
            } else {
                rows.push(row_pmul8(mul_a_byte(a, i), mul_b_byte(b, j), MUL_TILE_TMP));
                rows.push(row_r(0, 0, mul_s(k), MUL_TILE_TMP, mul_s(k)));
            }
        }
    }
}

/// Low-half baseline optimized schedule: only diagonals k <= max_k are
/// computed, and the low 64 bits are formed directly as
/// `sum_k S_k << 8k (mod 2^64)` with one shift + one add per diagonal.
/// Result is left in S_0.
fn expand_mul_low(a: u8, b: u8, max_k: u32) -> Vec<(Row, Option<u32>)> {
    let mut rows = Vec::new();
    expand_mul_diagonals(&mut rows, a, b, max_k);
    let lo = mul_s(0);
    let tmp = MUL_TILE_TMP;
    for k in 1..=max_k {
        rows.push(row_slli(mul_s(k), 8 * k, tmp));
        rows.push(row_r(0, 0, lo, tmp, lo));
    }
    rows
}

/// Existing F-26.4 full combine over S_0..S_14 in virtual regs 46..60:
/// returns high half in [`MUL_HI`] (33) and low half in S_0 (46).
fn expand_mul_full_combine(rows: &mut Vec<(Row, Option<u32>)>) {
    let lo = mul_s(0);
    let hi = MUL_HI;
    let tmp = 32u8;
    let carry = 34u8;
    let high_part = 35u8;
    rows.push(row_addi(hi, 0, 0, None));
    for k in 1..=5u32 {
        rows.push(row_slli(mul_s(k), 8 * k, tmp));
        rows.push(row_r(0, 0, lo, tmp, lo));
        rows.push(row_r(0, 3, lo, tmp, carry));
        rows.push(row_r(0, 0, hi, carry, hi));
    }
    for k in 6..=7u32 {
        let sh = 8 * k;
        rows.push(row_slli(mul_s(k), sh, tmp));
        rows.push(row_srli(mul_s(k), 64 - sh, high_part));
        rows.push(row_r(0, 0, lo, tmp, lo));
        rows.push(row_r(0, 3, lo, tmp, carry));
        rows.push(row_r(0, 0, hi, high_part, hi));
        rows.push(row_r(0, 0, hi, carry, hi));
    }
    rows.push(row_r(0, 0, hi, mul_s(8), hi));
    for k in 9..=14u32 {
        rows.push(row_slli(mul_s(k), 8 * (k - 8), tmp));
        rows.push(row_r(0, 0, hi, tmp, hi));
    }
}

/// Full 64x64 -> 128 schedule; returns the row list with the high half in
/// [`MUL_HI`] and low half in S_0.
fn expand_mul_full(a: u8, b: u8) -> Vec<(Row, Option<u32>)> {
    let mut rows = Vec::new();
    expand_mul_diagonals(&mut rows, a, b, 14);
    expand_mul_full_combine(&mut rows);
    rows
}

/// P-09 W=4096 DIAG8 multiply schedule: one bswap row + byte shifts +
/// one 8-lane diagonal gadget row per diagonal. Reuses the existing direct
/// low64 combine or the 46-row full combine.
#[cfg(feature = "p09_w4096")]
fn expand_p09_diag_m(i: &Instr) -> Vec<(Row, Option<u32>)> {
    let (rs1, rs2, rd) = (i.rs1, i.rs2, i.rd);
    let b_rev = 33u8;
    let vtmp = 34u8;
    let mut rows: Vec<(Row, Option<u32>)> = Vec::new();
    rows.push((
        Row {
            rs1: rs2,
            rd: b_rev,
            p09_bswap: true,
            ..Row::default()
        },
        None,
    ));
    let mut add_diag = |rows: &mut Vec<(Row, Option<u32>)>, k: u32| {
        let vreg = if k == 7 {
            b_rev
        } else if k < 7 {
            let sh = 8 * (7 - k);
            rows.push(row_srli(b_rev, sh, vtmp));
            vtmp
        } else {
            let sh = 8 * (k - 7);
            rows.push(row_slli(b_rev, sh, vtmp));
            vtmp
        };
        rows.push((
            Row {
                rs1,
                rs2: vreg,
                rd: mul_s(k),
                p09_diag8: true,
                ..Row::default()
            },
            None,
        ));
    };
    match i.op {
        Op::Mul => {
            for k in 0..=7u32 { add_diag(&mut rows, k); }
            let lo = mul_s(0);
            let tmp = MUL_TILE_TMP;
            for k in 1..=7u32 {
                rows.push(row_slli(mul_s(k), 8 * k, tmp));
                rows.push(row_r(0, 0, lo, tmp, lo));
            }
            rows.push(row_addi(rd, lo, 0, None));
        }
        Op::Mulw => {
            for k in 0..=3u32 { add_diag(&mut rows, k); }
            let lo = mul_s(0);
            let tmp = MUL_TILE_TMP;
            for k in 1..=3u32 {
                rows.push(row_slli(mul_s(k), 8 * k, tmp));
                rows.push(row_r(0, 0, lo, tmp, lo));
            }
            rows.push(row_addiw(lo, rd));
        }
        Op::Mulhu | Op::Mulh | Op::Mulhsu => {
            for k in 0..=14u32 { add_diag(&mut rows, k); }
            expand_mul_full_combine(&mut rows);
            match i.op {
                Op::Mulhu => rows.push(row_addi(rd, MUL_HI, 0, None)),
                Op::Mulhsu => {
                    rows.push(row_srai(rs1, 63, 34));
                    rows.push(row_r(0, 7, 34, rs2, 35));
                    rows.push(row_r(0x20, 0, MUL_HI, 35, MUL_HI));
                    rows.push(row_addi(rd, MUL_HI, 0, None));
                }
                Op::Mulh => {
                    rows.push(row_srai(rs1, 63, 34));
                    rows.push(row_r(0, 7, 34, rs2, 35));
                    rows.push(row_r(0x20, 0, MUL_HI, 35, MUL_HI));
                    rows.push(row_srai(rs2, 63, 34));
                    rows.push(row_r(0, 7, 34, rs1, 35));
                    rows.push(row_r(0x20, 0, MUL_HI, 35, MUL_HI));
                    rows.push(row_addi(rd, MUL_HI, 0, None));
                }
                _ => unreachable!(),
            }
        }
        _ => unreachable!(),
    }
    rows
}

/// Branchless unsigned restoring-division core.
/// Inputs: `q_reg` holds dividend, `d_reg` holds divisor (both preserved only
/// as specified). Outputs: `q_reg` becomes quotient, `r_reg` remainder.
fn expand_udiv_core(
    rows: &mut Vec<(Row, Option<u32>)>,
    q_reg: u8,
    d_reg: u8,
    r_reg: u8,
) {
    let bit = 36u8;
    let carry = 37u8;
    let ge = 38u8;
    let mask = 39u8;
    let tmp = 40u8;
    rows.push(row_addi(r_reg, 0, 0, None)); // r = 0
    for _ in 0..64 {
        rows.push(row_srli(q_reg, 63, bit)); // bit = q >> 63
        rows.push(row_slli(q_reg, 1, q_reg)); // q <<= 1
        rows.push(row_srli(r_reg, 63, carry)); // carry = r >> 63
        rows.push(row_slli(r_reg, 1, r_reg)); // r <<= 1
        rows.push(row_r(0, 6, r_reg, bit, r_reg)); // r |= bit
        rows.push(row_r(0, 3, r_reg, d_reg, tmp)); // tmp = (r < d) (SLTU)
        rows.push(row_i(4, 1, tmp, ge)); // ge = tmp ^ 1 (XORI)
        rows.push(row_r(0, 6, ge, carry, ge)); // ge |= carry
        rows.push(row_r(0x20, 0, 0, ge, mask)); // mask = 0 - ge (SUB)
        rows.push(row_r(0, 7, d_reg, mask, tmp)); // tmp = d & mask (AND)
        rows.push(row_r(0x20, 0, r_reg, tmp, r_reg)); // r -= tmp
        rows.push(row_r(0, 6, q_reg, ge, q_reg)); // q |= ge
    }
}

#[cfg(feature = "p10_w4096_direct")]
fn p10_prod_row(rs1: u8, rs2: u8, rd: u8, sel_a: bool, sel_b: bool) -> (Row, Option<u32>) {
    let imm = u64::from(sel_a) | (u64::from(sel_b) << 1);
    (
        Row {
            rs1,
            rs2,
            rd,
            p10_prod: true,
            imm,
            ..Row::default()
        },
        None,
    )
}

#[cfg(feature = "p10_w4096_direct")]
fn expand_p10_mul(i: &Instr) -> Vec<(Row, Option<u32>)> {
    let (rs1, rs2, rd) = (i.rs1, i.rs2, i.rd);
    let r0 = 32u8; // P00 = A0*B0
    let r1 = 33u8; // low32(A0*B1) | (A1 << 32)
    let r2 = 34u8; // (low32(T1) + low32(A1*B0)) << 32
    vec![
        p10_prod_row(rs1, rs2, r0, false, false),
        (
            Row {
                rs1,
                rs2,
                rd: r1,
                p10_low_lh_pack: true,
                imm: 2,
                ..Row::default()
            },
            None,
        ),
        (
            Row {
                rs1: r1,
                rs2,
                rd: r2,
                p10_low_hl_sum: true,
                imm: 1,
                ..Row::default()
            },
            None,
        ),
        row_r(0, 0, r0, r2, rd),
    ]
}

#[cfg(feature = "p10_w4096_direct")]
fn expand_p10_high_unsigned(i: &Instr, dst: u8) -> Vec<(Row, Option<u32>)> {
    let (rs1, rs2) = (i.rs1, i.rs2);
    let p00 = 32u8;
    let p01 = 33u8;
    let p10 = 34u8;
    let p11 = 35u8;
    let c = 36u8;
    let c64 = 37u8;
    let cshift = 38u8;
    let c64shift = 39u8;
    let t1 = 40u8;
    let t2 = 41u8;
    let clshift = 42u8;
    let lowsum = 43u8;
    let carry = 44u8;
    vec![
        p10_prod_row(rs1, rs2, p00, false, false),
        p10_prod_row(rs1, rs2, p01, false, true),
        p10_prod_row(rs1, rs2, p10, true, false),
        p10_prod_row(rs1, rs2, p11, true, true),
        row_r(0, 0, p01, p10, c),       // C = P01 + P10 (mod 2^64)
        row_r(0, 3, c, p01, c64),       // c64 = (P01 + P10) overflow
        row_srli(c, 32, cshift),        // C >> 32 (low 32 bits)
        row_slli(c64, 32, c64shift),    // overflow bit into high bit 32
        row_r(0, 0, p11, cshift, t1),   // P11 + (C>>32)
        row_r(0, 0, t1, c64shift, t2),  // + overflow contribution
        row_slli(c, 32, clshift),       // (C low32) << 32
        row_r(0, 0, p00, clshift, lowsum),
        row_r(0, 3, lowsum, p00, carry),// carry out of P00 + low-shift
        row_r(0, 0, t2, carry, dst),
    ]
}

#[cfg(feature = "p10_w4096_direct")]
fn expand_p10_high(i: &Instr) -> Vec<(Row, Option<u32>)> {
    let (rs1, rs2, rd) = (i.rs1, i.rs2, i.rd);
    let tmp = 32u8;
    let corr = 33u8;
    match i.op {
        Op::Mulhu => expand_p10_high_unsigned(i, rd),
        Op::Mulhsu => {
            let hi = 45u8;
            let mut rows = expand_p10_high_unsigned(i, hi);
            rows.push(row_srai(rs1, 63, tmp));
            rows.push(row_r(0, 7, tmp, rs2, corr));
            rows.push(row_r(0x20, 0, hi, corr, rd));
            rows
        }
        Op::Mulh => {
            let hi = 45u8;
            let mut rows = expand_p10_high_unsigned(i, hi);
            rows.push(row_srai(rs1, 63, tmp));
            rows.push(row_r(0, 7, tmp, rs2, corr));
            rows.push(row_r(0x20, 0, hi, corr, hi));
            rows.push(row_srai(rs2, 63, tmp));
            rows.push(row_r(0, 7, tmp, rs1, corr));
            rows.push(row_r(0x20, 0, hi, corr, rd));
            rows
        }
        _ => unreachable!(),
    }
}

fn expand_muldiv_m(i: &Instr) -> Vec<(Row, Option<u32>)> {
    let (rs1, rs2, rd) = (i.rs1, i.rs2, i.rd);
    if rd == 0 {
        // Writes to x0 are discarded; keep the one-row NOP convention.
        return vec![(Row::default(), None)];
    }
    let mut rows = match i.op {
        Op::Mul => {
            #[cfg(feature = "p10_w4096_direct")]
            {
                expand_p10_mul(i)
            }
            #[cfg(all(not(feature = "p10_w4096_direct"), feature = "p09_w8192"))]
            {
                vec![(Row { rs1, rs2, rd, p09_mul_lo: true, ..Row::default() }, None)]
            }
            #[cfg(all(not(feature = "p10_w4096_direct"), feature = "p09_w4096"))]
            {
                expand_p09_diag_m(i)
            }
            #[cfg(not(any(feature = "p09_w8192", feature = "p09_w4096", feature = "p10_w4096_direct")))]
            {
                let mut rows = expand_mul_low(rs1, rs2, 7);
                rows.push(row_addi(rd, mul_s(0), 0, None));
                rows
            }
        }
        Op::Mulw => {
            #[cfg(feature = "p10_w4096_direct")]
            {
                vec![(Row { rs1, rs2, rd, p10_mulw: true, imm: 0, ..Row::default() }, None)]
            }
            #[cfg(all(not(feature = "p10_w4096_direct"), feature = "p09_w8192"))]
            {
                vec![(Row { rs1, rs2, rd, p09_mulw: true, ..Row::default() }, None)]
            }
            #[cfg(all(not(feature = "p10_w4096_direct"), feature = "p09_w4096"))]
            {
                expand_p09_diag_m(i)
            }
            #[cfg(not(any(feature = "p09_w8192", feature = "p09_w4096", feature = "p10_w4096_direct")))]
            {
                let mut rows = expand_mul_low(rs1, rs2, 3);
                rows.push(row_addiw(mul_s(0), rd));
                rows
            }
        }
        Op::Mulhu | Op::Mulh | Op::Mulhsu => {
            #[cfg(feature = "p10_w4096_direct")]
            {
                return expand_p10_high(i);
            }
            #[cfg(all(not(feature = "p10_w4096_direct"), feature = "p09_w8192_full"))]
            {
                let row = match i.op {
                    Op::Mulhu => Row { rs1, rs2, rd, p09_mulhu: true, ..Row::default() },
                    Op::Mulhsu => Row { rs1, rs2, rd, p09_mulhsu: true, ..Row::default() },
                    Op::Mulh => Row { rs1, rs2, rd, p09_mulh: true, ..Row::default() },
                    _ => unreachable!(),
                };
                return vec![(row, None)];
            }
            #[cfg(all(not(feature = "p10_w4096_direct"), not(feature = "p09_w8192_full")))]
            {
                #[cfg(feature = "p09_w4096")]
                let mut rows = expand_p09_diag_m(i);
                #[cfg(not(feature = "p09_w4096"))]
                let mut rows = expand_mul_full(rs1, rs2);
                #[cfg(not(feature = "p09_w4096"))]
                {
                    match i.op {
                        Op::Mulhu => rows.push(row_addi(rd, MUL_HI, 0, None)),
                        Op::Mulhsu => {
                            rows.push(row_srai(rs1, 63, 34));
                            rows.push(row_r(0, 7, 34, rs2, 35));
                            rows.push(row_r(0x20, 0, MUL_HI, 35, MUL_HI));
                            rows.push(row_addi(rd, MUL_HI, 0, None));
                        }
                        Op::Mulh => {
                            rows.push(row_srai(rs1, 63, 34));
                            rows.push(row_r(0, 7, 34, rs2, 35));
                            rows.push(row_r(0x20, 0, MUL_HI, 35, MUL_HI));
                            rows.push(row_srai(rs2, 63, 34));
                            rows.push(row_r(0, 7, 34, rs1, 35));
                            rows.push(row_r(0x20, 0, MUL_HI, 35, MUL_HI));
                            rows.push(row_addi(rd, MUL_HI, 0, None));
                        }
                        _ => unreachable!(),
                    }
                }
                rows
            }
        }
        Op::Div | Op::Divu | Op::Rem | Op::Remu | Op::Divw | Op::Divuw | Op::Remw
        | Op::Remuw => {
            let signed = matches!(i.op, Op::Div | Op::Rem | Op::Divw | Op::Remw);
            let word = matches!(
                i.op,
                Op::Divw | Op::Divuw | Op::Remw | Op::Remuw
            );
            let is_rem = matches!(i.op, Op::Rem | Op::Remu | Op::Remw | Op::Remuw);
            let ra = 32u8; // prepared dividend / quotient
            let rb = 33u8; // prepared divisor (also d)
            let rr = 35u8; // remainder
            let mask_a = 41u8;
            let mask_b = 42u8;
            let mask_q = 44u8;
            let tmp = 45u8;
            let mut rows: Vec<(Row, Option<u32>)> = Vec::new();
            if signed {
                if word {
                    rows.push(row_addiw(rs1, ra)); // sext32(rs1)
                    rows.push(row_srai(ra, 63, mask_a));
                    rows.push(row_r(0, 4, ra, mask_a, ra)); // XOR
                    rows.push(row_r(0x20, 0, ra, mask_a, ra)); // SUB -> |a|
                    rows.push(row_addiw(rs2, rb)); // sext32(rs2)
                    rows.push(row_srai(rb, 63, mask_b));
                    rows.push(row_r(0, 4, rb, mask_b, rb));
                    rows.push(row_r(0x20, 0, rb, mask_b, rb));
                } else {
                    rows.push(row_srai(rs1, 63, mask_a));
                    rows.push(row_r(0, 4, rs1, mask_a, ra));
                    rows.push(row_r(0x20, 0, ra, mask_a, ra));
                    rows.push(row_srai(rs2, 63, mask_b));
                    rows.push(row_r(0, 4, rs2, mask_b, rb));
                    rows.push(row_r(0x20, 0, rb, mask_b, rb));
                }
                expand_udiv_core(&mut rows, ra, rb, rr);
                // Signed quotient: negate iff signs differ.
                rows.push(row_r(0, 4, mask_a, mask_b, mask_q));
                rows.push(row_r(0, 4, ra, mask_q, ra));
                rows.push(row_r(0x20, 0, ra, mask_q, ra));
                // Signed remainder follows dividend sign.
                rows.push(row_r(0, 4, rr, mask_a, rr));
                rows.push(row_r(0x20, 0, rr, mask_a, rr));
                // b == 0 edge: quotient all ones, remainder already dividend.
                rows.push(row_i(3, 1, rb, tmp)); // SLTIU tmp, rb, 1
                rows.push(row_r(0x20, 0, 0, tmp, tmp)); // mask = 0 - (b==0)
                rows.push(row_r(0, 6, ra, tmp, ra)); // q |= mask
            } else if word {
                // zero-extend low 32 bits for both operands
                rows.push(row_slli(rs1, 32, ra));
                rows.push(row_srli(ra, 32, ra));
                rows.push(row_slli(rs2, 32, rb));
                rows.push(row_srli(rb, 32, rb));
                expand_udiv_core(&mut rows, ra, rb, rr);
            } else {
                rows.push(row_addi(ra, rs1, 0, None));
                rows.push(row_addi(rb, rs2, 0, None));
                expand_udiv_core(&mut rows, ra, rb, rr);
            }
            let res = if is_rem { rr } else { ra };
            if word {
                rows.push(row_addiw(res, rd)); // sext32 of W result
            } else {
                rows.push(row_addi(rd, res, 0, None));
            }
            rows
        }
        _ => vec![],
    };
    if rows.is_empty() {
        // Defensive; all callers are M ops.
        rows.push((Row::default(), None));
    }
    rows
}

/// Prepare one dividend/divisor operand for the fused `divrempair` macros:
/// W modes select low-32 sign/zero extension, signed modes take magnitude,
/// unsigned modes leave the value unchanged. `wm`/`sm` are all-ones masks.
fn divrempair_prep(
    rows: &mut Vec<(Row, Option<u32>)>,
    rs: u8,
    mag_rd: u8,
    sign_rd: u8,
    wm: u8,
    sm: u8,
) {
    let t = 35u8;
    let zext = 45u8;
    let sext = 46u8;
    let sign32 = 47u8;
    let sign64 = 48u8;
    rows.push(row_slli(rs, 32, t)); // low 32 bits into the high half
    rows.push(row_srli(t, 32, zext)); // zero-extended low32
    rows.push(row_srai(t, 32, sext)); // sign-extended low32
    rows.push(row_srai(sext, 63, sign32)); // word-mode sign mask
    rows.push(row_srai(rs, 63, sign64)); // 64-bit sign mask
    // unsigned_base = rs in 64-bit modes, zext in W modes.
    rows.push(row_r(0, 4, rs, zext, t)); // rs ^ zext
    rows.push(row_r(0, 7, t, wm, t)); // & word mask
    rows.push(row_r(0, 4, rs, t, zext)); // zext <- unsigned_base
    // signed_base = rs in 64-bit modes, sext in W modes (into t).
    rows.push(row_r(0, 4, rs, sext, t)); // rs ^ sext
    rows.push(row_r(0, 7, t, wm, t)); // & word mask
    rows.push(row_r(0, 4, rs, t, t)); // t <- signed_base
    // base = unsigned_base or signed_base according to signed mask.
    rows.push(row_r(0, 4, zext, t, sext)); // sext <- diff
    rows.push(row_r(0, 7, sext, sm, sext)); // & signed mask
    rows.push(row_r(0, 4, zext, sext, zext)); // zext <- base
    // sign = sign64 or sign32 according to word mask, zeroed if unsigned.
    rows.push(row_r(0, 4, sign64, sign32, t));
    rows.push(row_r(0, 7, t, wm, t));
    rows.push(row_r(0, 4, sign64, t, sign32)); // sign = sign64 or sign32
    rows.push(row_r(0, 7, sign32, sm, sign_rd)); // 0 for unsigned modes
    rows.push(row_r(0, 4, zext, sign_rd, zext)); // base ^ sign
    rows.push(row_r(0x20, 0, zext, sign_rd, mag_rd)); // magnitude
}

/// Shared fused div/rem body (F-26.10): one restoring divider core computes
/// quotient + remainder for all four modes; `mode` is `a7 - 7` in 3..6
/// (unsigned 64, signed 64, unsigned W, signed W).
fn expand_divrempair_body(
    mode: u8,
    next_upc: u32,
) -> Vec<(Row, Option<u32>)> {
    let q = 32u8; // prepared dividend -> unsigned quotient
    let d = 33u8; // prepared divisor
    let r = 34u8; // remainder
    let wm = 41u8; // all-ones in unsigned/signed W modes
    let sm = 42u8; // all-ones in signed modes
    let sign_a = 43u8;
    let sign_b = 44u8;
    let mask_q = 49u8;
    let mut rows: Vec<(Row, Option<u32>)> = Vec::new();
    // Mode flags: signed = (mode - 3) & 1; word = mode >= 5.
    rows.push(row_addi(35, mode, u32::MAX - 2, None)); // mode - 3
    rows.push(row_i(7, 1, 35, 35)); // signed bit (0/1)
    rows.push(row_r(0x20, 0, 0, 35, sm)); // 0 - bit -> signed mask
    rows.push(row_i(3, 5, mode, wm)); // 1 if 64-bit mode
    rows.push(row_i(4, 1, wm, wm)); // 1 if W mode
    rows.push(row_r(0x20, 0, 0, wm, wm)); // 0 - bit -> word mask
    // Prepare both operands branchlessly (sext/zext + signed magnitude).
    divrempair_prep(&mut rows, 10, q, sign_a, wm, sm);
    divrempair_prep(&mut rows, 11, d, sign_b, wm, sm);
    // One shared restoring divider core (existing rows only).
    expand_udiv_core(&mut rows, q, d, r);
    // Signed quotient/remainder sign corrections (masks are zero unsigned).
    rows.push(row_r(0, 4, sign_a, sign_b, mask_q));
    rows.push(row_r(0, 4, q, mask_q, q));
    rows.push(row_r(0x20, 0, q, mask_q, q));
    rows.push(row_r(0, 4, r, sign_a, r));
    rows.push(row_r(0x20, 0, r, sign_a, r));
    // Divisor-zero edge: q = all ones; r already holds the dividend.
    rows.push(row_i(3, 1, d, 35)); // d < 1 -> 1 iff divisor == 0
    rows.push(row_r(0x20, 0, 0, 35, 35));
    rows.push(row_r(0, 6, q, 35, q));
    // W-mode result sign extension + final architectural writes a0=q, a1=r.
    for (raw, dst) in [(q, 10u8), (r, 11u8)] {
        rows.push(row_slli(raw, 32, 45));
        rows.push(row_srai(45, 32, 46));
        rows.push(row_r(0, 4, raw, 46, 45));
        rows.push(row_r(0, 7, 45, wm, 45));
        rows.push(row_r(0, 4, raw, 45, dst));
    }
    // The div path precedes the mul path in the inline ECALL expansion.
    if let Some(last) = rows.last_mut() {
        last.1 = Some(next_upc);
    }
    rows
}

/// Expand ECALL in the clean RV64IM target:
/// - `a7 == 0`: HALT (3 executed slots: head, branch, ecall-halt);
/// - `a7 == 7/8/9`: fresh fused multiply-pair `mulpair`
///   (unsigned×unsigned / signed×unsigned / signed×signed high);
/// - `a7 == 10/11/12/13`: fresh fused div/rem pair `divrempair`
///   (unsigned 64 / signed 64 / unsigned W / signed W);
/// - any other `a7` (including retired 1/2 and reserved 3/4/5/6): trap.
///
/// Both pair paths use existing ALU/pmul8 rows only (no new fields/columns).
/// `mulpair` executes 192 slots (5 selector-dispatch + 173 product core + 12
/// branchless sign correction + 2 copies); `divrempair` executes 840 slots
/// (7 dispatch + 40 operand prep + 769 shared divider core + 8 sign/zero
/// correction + 10 W-select/copy). The static ROM expansion is 1029 rows.
fn expand_ecall(next_upc: u32) -> Vec<(Row, Option<u32>)> {
    let div_rows = expand_divrempair_body(62, next_upc);
    let div_len = div_rows.len() as u32;
    let mut rows: Vec<(Row, Option<u32>)> = Vec::new();
    // 0: head; x62 = 7 (fresh selector base).
    rows.push(row_addi(62, 0, 7, None));
    // 1: a7 == 0 -> HALT row 8.
    rows.push(ins_row_regs(branch_word(1, 1), 17, 0, 0, Some(8)));
    // 2: x62 = a7 - 7 (modes 0..6 for selectors 7..13).
    rows.push(row_r(0x20, 0, 17, 62, 62));
    // 3: x63 = (mode < 3) => mulpair selector.
    rows.push(row_i(3, 3, 62, 63));
    // 4: valid mulpair selector -> mul path after the div path; else fallthrough.
    let mul_start = 9 + div_len;
    rows.push((
        Row {
            rs1: 63,
            rs2: 0,
            sub: true,
            br: true,
            f_eq: true,
            inv: true,
            tgt: LOCAL_TGT_BASE | mul_start,
            ..Row::default()
        },
        None,
    ));
    // 5: x63 = (mode < 7) => divrempair selector.
    rows.push(row_i(3, 7, 62, 63));
    // 6: valid divrempair selector -> div path row 9; else fall to trap 7.
    rows.push((
        Row {
            rs1: 63,
            rs2: 0,
            sub: true,
            br: true,
            f_eq: true,
            inv: true,
            tgt: LOCAL_TGT_BASE | 9,
            ..Row::default()
        },
        None,
    ));
    // 7: trap row.
    rows.push((Row { trap: true, ..Row::default() }, None));
    // 8: HALT ecall row (a7 == 0, a0 exit code).
    rows.push((
        Row {
            ecall: true,
            rs1: 10,
            rs2: 17,
            seq: 0,
            ..Row::default()
        },
        Some(HALTED_UPC),
    ));
    // 9..: shared fused div/rem path (ends with explicit seq=next_upc).
    rows.extend(div_rows);
    // Mul path starts after the div path; executes the same 192 slots as F-26.5.
    rows.extend(expand_mulpair_body());
    rows
}

/// Fresh fused mulpair body (selectors a7=7/8/9; mode in x62 0..2, set by
/// the combined ECALL dispatch).
fn expand_mulpair_body() -> Vec<(Row, Option<u32>)> {
    let mut rows: Vec<(Row, Option<u32>)> = Vec::new();
    rows.extend(expand_mul_full(10, 11));
    // Branchless signed-high correction from mode x62 in 0/1/2.
    rows.push(row_srai(10, 63, 32)); // signA
    rows.push(row_r(0, 7, 32, 11, 34)); // cA = signA & y
    rows.push(row_i(3, 1, 62, 35)); // sltiu(mode, 1)
    rows.push(row_addi(36, 35, u32::MAX, None)); // maskA = mode>0 ? -1 : 0
    rows.push(row_r(0, 7, 34, 36, 37)); // corrA
    rows.push(row_r(0x20, 0, 33, 37, 33)); // hi -= corrA
    rows.push(row_srai(11, 63, 38)); // signB
    rows.push(row_r(0, 7, 38, 10, 39)); // cB = signB & x
    rows.push(row_i(3, 2, 62, 40)); // sltiu(mode, 2)
    rows.push(row_addi(41, 40, u32::MAX, None)); // maskB = mode==2 ? -1 : 0
    rows.push(row_r(0, 7, 39, 41, 42)); // corrB
    rows.push(row_r(0x20, 0, 33, 42, 33)); // hi -= corrB
    // Final architectural results: a0=lo, a1=hi.
    rows.push(row_addi(10, 46, 0, None));
    rows.push(row_addi(11, 33, 0, None));
    rows
}

/// Rows paired with an explicit `seq` (Python's `_seq` key), if any.
fn expand_instr_inner(i: &Instr, pc: u64, tgt_upc: &dyn Fn(u64) -> u32) -> Vec<(Row, Option<u32>)> {
    let mut rows: Vec<(Row, Option<u32>)> = Vec::new();
    macro_rules! push {
        ($r:expr) => {
            rows.push(($r, None))
        };
    }
    match i.op {
        Op::Illegal | Op::Ebreak => push!(Row {
            trap: true,
            ..Row::default()
        }),
        Op::Ecall => {
            rows.extend(expand_ecall(tgt_upc(pc.wrapping_add(4))));
        }
        Op::Fence => push!(Row::default()),
        op if op.is_m() => rows.extend(expand_muldiv_m(i)),
        op if imm_alu_base(op).is_some() || is_rr_alu(op) => {
            if i.rd == 0 {
                push!(Row::default());
            } else {
                let mut r = Row {
                    rs1: i.rs1,
                    rd: i.rd,
                    ..Row::default()
                };
                set_alu_flags(&mut r, imm_alu_base(op).unwrap_or(op));
                if imm_alu_base(op).is_some() {
                    r.b_imm = true;
                    r.imm = i.imm as u64;
                } else {
                    r.rs2 = i.rs2;
                }
                push!(r);
            }
        }
        op if shift_imm_kind(op).is_some() => {
            if i.rd == 0 {
                push!(Row::default());
            } else {
                let k = shift_imm_kind(op).expect("shift imm");
                push!(Row {
                    rs1: i.rs1,
                    rd: i.rd,
                    b_imm: true,
                    c_add: true,
                    sh_imm: true,
                    q_lo: 1u64 << (i.imm as u32),
                    q_hi: 1u8 << k,
                    ..Row::default()
                });
            }
        }
        op if shift_reg_kind(op).is_some() => {
            if i.rd == 0 {
                push!(Row::default());
            } else {
                let k = shift_reg_kind(op).expect("shift reg");
                let word = matches!(k, kind::SLLW | kind::SRLW | kind::SRAW);
                let stages = if word { 5 } else { 6 };
                for s in 0..stages {
                    push!(Row {
                        rs1: if s == 0 { i.rs1 } else { TEMP_REG },
                        rs2: i.rs2,
                        rd: if s == stages - 1 { i.rd } else { TEMP_REG },
                        b_imm: true,
                        c_add: true,
                        w: word,
                        bsel: 1u8 << s,
                        q_lo: 1u64 << (1u32 << s),
                        q_hi: 1u8 << k,
                        ..Row::default()
                    });
                }
            }
        }
        Op::Lui => {
            if i.rd != 0 {
                push!(Row {
                    rd: i.rd,
                    kc: i.imm as u64,
                    ..Row::default()
                });
            } else {
                push!(Row::default());
            }
        }
        Op::Auipc => {
            if i.rd != 0 {
                push!(Row {
                    rd: i.rd,
                    kc: pc.wrapping_add(i.imm as u64),
                    ..Row::default()
                });
            } else {
                push!(Row::default());
            }
        }
        Op::Jal => {
            let r = Row {
                rd: i.rd,
                kc: if i.rd != 0 { pc.wrapping_add(4) } else { 0 },
                ..Row::default()
            };
            let t = tgt_upc(pc.wrapping_add(i.imm as u64));
            rows.push((r, Some(t)));
        }
        Op::Jalr => {
            let r = Row {
                rs1: i.rs1,
                rd: i.rd,
                b_imm: true,
                imm: i.imm as u64,
                kc: if i.rd != 0 { pc.wrapping_add(4) } else { 0 },
                jalr: true,
                ..Row::default()
            };
            rows.push((r, Some(0)));
        }
        op if op.is_branch() => {
            let mut r = Row {
                rs1: i.rs1,
                rs2: i.rs2,
                sub: true,
                br: true,
                tgt: tgt_upc(pc.wrapping_add(i.imm as u64)),
                ..Row::default()
            };
            match op {
                Op::Beq => r.f_eq = true,
                Op::Bne => {
                    r.f_eq = true;
                    r.inv = true;
                }
                Op::Blt => {
                    r.f_lts = true;
                    r.f_cmp = true;
                }
                Op::Bge => {
                    r.f_lts = true;
                    r.f_cmp = true;
                    r.inv = true;
                }
                Op::Bltu => {
                    r.f_ltu = true;
                    r.f_cmp = true;
                }
                _ => {
                    r.f_ltu = true;
                    r.f_cmp = true;
                    r.inv = true;
                }
            }
            push!(r);
        }
        op if op.load_info().is_some() => {
            let (nb, sg) = op.load_info().expect("load");
            let ln = if i.rd == 0 {
                0
            } else {
                ((1u16 << nb) - 1) as u8
            };
            let mut r = Row {
                rs1: i.rs1,
                rd: i.rd,
                b_imm: true,
                imm: i.imm as u64,
                mem: true,
                ln,
                fill: if i.rd != 0 && sg { !ln } else { 0 },
                a_h: nb >= 2,
                a_w: nb >= 4,
                a_d: nb == 8,
                ..Row::default()
            };
            if i.rd != 0 && sg {
                match nb {
                    1 => r.ldsb = true,
                    2 => r.ldsh = true,
                    4 => r.ldsw = true,
                    _ => {}
                }
            }
            push!(r);
        }
        op if op.store_info().is_some() => {
            let nb = op.store_info().expect("store");
            push!(Row {
                rs1: i.rs1,
                rs2: i.rs2,
                b_imm: true,
                imm: i.imm as u64,
                mem: true,
                st_w: 1u8 << (nb.trailing_zeros() as u8),
                a_h: nb >= 2,
                a_w: nb >= 4,
                a_d: nb == 8,
                ..Row::default()
            });
        }
        // Python raises AssertionError here; every Op is covered above.
        op => unreachable!("expand_instr: {op:?}"),
    }
    rows
}

/// Rows for one instruction (Python `expand_instr`), spec table 9.4.
/// `tgt_upc(pc)` returns the head micro-PC of an RV64I pc or [`TRAP_UPC`].
/// Rows carry no `upc`/`rpc`/`head`; `seq` holds Python's explicit `_seq`
/// where one exists (JAL target, ECALL→HALTED, JALR→0) and 0 otherwise.
/// [`expand`] fills in the rest.
pub fn expand_instr(i: &Instr, pc: u64, tgt_upc: &dyn Fn(u64) -> u32) -> Vec<Row> {
    expand_instr_inner(i, pc, tgt_upc)
        .into_iter()
        .map(|(mut r, sq)| {
            if let Some(s) = sq {
                r.seq = s;
            }
            r
        })
        .collect()
}

/// Expand a whole code image into a [`Program`] (spec 9.7; Python
/// `expand`). Deterministic in `(code, entry_pc)`: `HALTED = 0`,
/// `TRAP = 1`, then instruction rows in ascending pc, each instruction's
/// rows contiguous.
///
/// # Panics
/// If `entry_pc` is not in `code`, matching Python's `assert`.
pub fn expand(code: &BTreeMap<u64, u32>, entry_pc: u64) -> Program {
    let instrs: BTreeMap<u64, Instr> = code.iter().map(|(&pc, &w)| (pc, decode(w))).collect();
    let counts: BTreeMap<u64, usize> = instrs
        .iter()
        .map(|(&pc, i)| (pc, expand_instr_inner(i, pc, &|_| TRAP_UPC).len()))
        .collect();
    let mut upc_of_pc: BTreeMap<u64, u32> = BTreeMap::new();
    let mut nxt: u32 = 2;
    for &pc in instrs.keys() {
        upc_of_pc.insert(pc, nxt);
        nxt += counts[&pc] as u32;
    }
    let tgt_upc = |p: u64| -> u32 {
        if p.is_multiple_of(4) {
            upc_of_pc.get(&p).copied().unwrap_or(TRAP_UPC)
        } else {
            TRAP_UPC
        }
    };
    let mut rom = vec![
        Row {
            upc: HALTED_UPC,
            halted: true,
            rs1: 10,
            seq: HALTED_UPC,
            ..Row::default()
        },
        Row {
            upc: TRAP_UPC,
            trap: true,
            seq: TRAP_UPC,
            ..Row::default()
        },
    ];
    for (&pc, i) in &instrs {
        let base = rom.len() as u32;
        let rows = expand_instr_inner(i, pc, &tgt_upc);
        let n = rows.len();
        for (k, (mut r, sq)) in rows.into_iter().enumerate() {
            let u = rom.len() as u32;
            r.upc = u;
            r.rpc = pc;
            r.head = k == 0;
            r.seq = match sq {
                Some(s) => s,
                None if k + 1 < n => u + 1,
                None => tgt_upc(pc.wrapping_add(4)),
            };
            if r.tgt & LOCAL_TGT_BASE != 0 {
                r.tgt = base + (r.tgt & !LOCAL_TGT_BASE);
            }
            if r.seq & LOCAL_TGT_BASE != 0 {
                r.seq = base + (r.seq & !LOCAL_TGT_BASE);
            }
            rom.push(r);
        }
    }
    assert_eq!(rom.len() as u32, nxt);
    let &entry_upc = upc_of_pc.get(&entry_pc).expect("entry pc not in code");
    Program {
        rom,
        upc_of_pc,
        entry_pc,
        entry_upc,
        code: code.clone(),
        cycles_of_pc: counts,
    }
}

// ---------------------------------------------------------------------------
// Virtual machine
// ---------------------------------------------------------------------------

/// One executed virtual cycle (Python trace record dict), stored in the
/// compact 64-byte form for execution memory. The full ROM row is shared via
/// `Arc<Row>` (rows live in `Program.rom[upc]`), and all `Datapath`
/// intermediates / route fields are the pure function `datapath(row, v1, v2,
/// ram_old)` recomputed on demand by the witness/prover (identical bits to the
/// values computed during `step`). `dynu` is the dynamic target micro-PC on
/// `JALR` rows and 0 otherwise; `next_upc` is the next micro-PC.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TraceRecord {
    pub rom: Arc<Row>,
    pub v1: u64,
    pub v2: u64,
    pub rd_val: u64,
    pub ram_old: u64,
    pub upc: u32,
    pub ram_idx: u32,
    pub dynu: u32,
    pub next_upc: u32,
    pub rs1: u8,
    pub rs2: u8,
    pub rd: u8,
}

impl TraceRecord {
    /// Recompute the per-cycle datapath intermediates from the shared row and
    /// stored operands (the same pure function used by `step`).
    #[inline]
    pub fn dp(&self) -> Datapath {
        datapath(&self.rom, self.v1, self.v2, self.ram_old)
    }

    /// New RAM word after the cycle's possible store (Python `store_apply`).
    #[inline]
    pub fn ram_new(&self) -> u64 {
        if self.rom.st_w != 0 {
            store_apply(
                onehot_index(u64::from(self.rom.st_w)).expect("st_w one-hot") as u8,
                u32::from(self.dp().off),
                self.ram_old,
                self.v2,
            )
        } else {
            self.ram_old
        }
    }

    #[inline]
    pub fn inc(&self) -> u64 { self.ram_old ^ self.ram_new() }

    #[inline]
    pub fn shift_kind(&self) -> Option<u8> {
        onehot_index(u64::from(self.rom.q_hi)).map(|k| k as u8)
    }

    #[inline]
    pub fn shift_amt(&self) -> Option<u8> {
        onehot_index(self.rom.q_lo).map(|a| a as u8)
    }

    #[inline]
    pub fn shift_src(&self) -> u64 { self.v1 }

    #[inline]
    pub fn shift_out(&self) -> u64 { self.dp().y }

    #[inline]
    pub fn store_width(&self) -> Option<u8> {
        onehot_index(u64::from(self.rom.st_w)).map(|w| w as u8)
    }

    #[inline]
    pub fn store_off(&self) -> u8 { self.dp().off }

    #[inline]
    pub fn store_src(&self) -> u64 { self.v2 }

    #[inline]
    pub fn take(&self) -> bool { self.dp().take }
}

/// Result of a virtual execution (Python `VMResult`). `regs` has 64
/// entries (32 architectural + 32 virtual); `instret` counts RV64I
/// instructions retired (heads executed, HALT included).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VMResult {
    pub exit_code: u64,
    pub regs: [u64; 64],
    pub ram: BTreeMap<usize, u64>,
    pub trace: Vec<TraceRecord>,
    pub instret: u64,
}

/// The virtual machine: executes ROM rows from `entry_upc` until the
/// `HALTED` row (Python `VirtualMachine`).
pub struct VirtualMachine {
    pub program: Program,
    pub ram: BTreeMap<usize, u64>,
    /// `A`: RAM holds `2^A` words.
    pub ram_log_words: u32,
    pub regs: [u64; 64],
    pub upc: u32,
    /// Shared ROM-row Arcs for compact trace records (lazily populated by upc).
    row_arcs: Vec<Option<Arc<Row>>>,
}

impl VirtualMachine {
    pub fn new(program: Program, ram_words: &BTreeMap<usize, u64>, ram_log_words: u32) -> Self {
        let upc = program.entry_upc;
        let row_arcs = vec![None; program.rom.len()];
        VirtualMachine {
            program,
            ram: ram_words
                .iter()
                .filter(|&(_, &v)| v != 0)
                .map(|(&k, &v)| (k, v))
                .collect(),
            ram_log_words,
            regs: [0; 64],
            upc,
            row_arcs,
        }
    }

    /// Run until the `HALTED` row is reached (it is not executed), at
    /// most `max_cycles` virtual cycles.
    pub fn run(&mut self, max_cycles: usize) -> Result<VMResult, Trap> {
        let mut trace: Vec<TraceRecord> = Vec::new();
        let mut instret: u64 = 0;
        loop {
            let row = self.program.rom[self.upc as usize];
            if row.halted {
                break;
            }
            if trace.len() >= max_cycles {
                return Err(Trap::MaxCyclesExceeded);
            }
            instret += u64::from(row.head);
            trace.push(self.step(&row)?);
        }
        Ok(VMResult {
            exit_code: self.regs[10],
            regs: self.regs,
            ram: self.ram.clone(),
            trace,
            instret,
        })
    }

    /// Run to HALT, then append `HALTED` cycles until the trace length
    /// is a power of two >= 4 that exceeds the number of real cycles
    /// (so the final cycle is `HALTED`).
    pub fn run_padded(&mut self, max_cycles: usize) -> Result<VMResult, Trap> {
        self.run_padded_with_min(max_cycles, 4)
    }

    /// Like [`run_padded`] with an explicit minimum padded length
    /// (a power of two — the SIMD instance cycle count `2^c`).
    pub fn run_padded_with_min(
        &mut self,
        max_cycles: usize,
        min_t: usize,
    ) -> Result<VMResult, Trap> {
        let mut res = self.run(max_cycles)?;
        let mut t = min_t.max(4);
        while t < res.trace.len() + 1 {
            t *= 2;
        }
        while res.trace.len() < t {
            let halted = self.program.rom[HALTED_UPC as usize];
            res.trace.push(self.step(&halted)?);
        }
        Ok(res)
    }

    /// Execute one virtual cycle for `row` (Python `VirtualMachine.step`).
    pub fn step(&mut self, row: &Row) -> Result<TraceRecord, Trap> {
        let row = *row;
        if row.trap {
            return Err(Trap::TrapRow);
        }
        let mut v1 = self.regs[row.rs1 as usize];
        let mut v2 = self.regs[row.rs2 as usize];
        if row.rs1 == 0 {
            v1 = 0;
        }
        if row.rs2 == 0 {
            v2 = 0;
        }
        if row.ecall && v2 != 0 {
            return Err(Trap::UnsupportedEcall);
        }
        // RAM read (word 0 when no access). The address is the adder
        // output, which does not depend on the word read.
        let s0 = datapath(&row, v1, v2, 0).s;
        let mut ridx = 0usize;
        if row.mem {
            if (row.a_h && s0 & 1 != 0) || (row.a_w && s0 & 2 != 0) || (row.a_d && s0 & 4 != 0) {
                return Err(Trap::MisalignedAccess { addr: s0 });
            }
            let off = s0.wrapping_sub(RAM_BASE);
            if off >= (8u64 << self.ram_log_words) {
                return Err(Trap::AccessOutOfRange { addr: s0 });
            }
            ridx = (off >> 3) as usize;
        }
        let rw = self.ram.get(&ridx).copied().unwrap_or(0);
        let d = datapath(&row, v1, v2, rw);
        let rdv = if row.pmul8 {
            (v1 & 0xff) * (v2 & 0xff)
        } else {
            #[allow(unused_mut)]
            let mut v = d.rdv;
            #[cfg(feature = "p10_w4096_direct")]
            {
                if row.p10_prod || row.p10_mulw || row.p10_low_lh_pack || row.p10_low_hl_sum {
                    let sel_a = (row.imm & 1) != 0;
                    let sel_b = (row.imm & 2) != 0;
                    let au = if sel_a { v1 >> 32 } else { v1 & M32 };
                    let bv = if sel_b { v2 >> 32 } else { v2 & M32 };
                    let prod = au.wrapping_mul(bv);
                    if row.p10_prod {
                        v = prod;
                    } else if row.p10_mulw {
                        v = sext(prod & M32, 32) as u64;
                    } else if row.p10_low_lh_pack {
                        v = (prod & M32) | (v1 & !M32);
                    } else {
                        let t2 = prod & M32;
                        let t1 = v1 & M32;
                        v = ((t1 + t2) & M32) << 32;
                    }
                }
            }
            #[cfg(feature = "p09_w8192")]
            {
                if row.p09_mul_lo {
                    v = v1.wrapping_mul(v2);
                } else if row.p09_mulw {
                    v = sext(v1.wrapping_mul(v2) & M32, 32) as u64;
                }
            }
            #[cfg(feature = "p09_w4096")]
            {
                if row.p09_diag8 {
                    let mut sum = 0u64;
                    for lane in 0..8u32 {
                        let a = (v1 >> (8 * lane)) & 0xff;
                        let b = (v2 >> (8 * lane)) & 0xff;
                        sum += a * b;
                    }
                    v = sum;
                } else if row.p09_bswap {
                    v = v1.swap_bytes();
                }
            }
            #[cfg(feature = "p09_w8192_full")]
            {
                if row.p09_mulhu {
                    v = crate::riscv::alu(Op::Mulhu, v1, v2);
                } else if row.p09_mulhsu {
                    v = crate::riscv::alu(Op::Mulhsu, v1, v2);
                } else if row.p09_mulh {
                    v = crate::riscv::alu(Op::Mulh, v1, v2);
                }
            }
            v
        };
        let rd = row.rd;
        if rd == 0 {
            assert_eq!(rdv, 0, "x0 write must be zero");
        }
        let new = if row.st_w != 0 {
            store_apply(
                onehot_index(u64::from(row.st_w)).expect("st_w one-hot") as u8,
                u32::from(d.off),
                rw,
                v2,
            )
        } else {
            rw
        };
        if new != 0 {
            self.ram.insert(ridx, new);
        } else {
            self.ram.remove(&ridx);
        }
        self.regs[rd as usize] = rdv;
        self.regs[0] = 0;
        let (dynu, nxt) = if row.jalr {
            let target = d.s & !1;
            let dynu = self
                .program
                .upc_of_pc
                .get(&target)
                .copied()
                .ok_or(Trap::JalrToNonCode { target })?;
            (dynu, dynu)
        } else {
            (0, if d.take { row.tgt } else { row.seq })
        };
        let row_upc = row.upc as usize;
        let rom = if row_upc < self.row_arcs.len() {
            if let Some(a) = &self.row_arcs[row_upc] {
                a.clone()
            } else {
                let a = Arc::new(row);
                self.row_arcs[row_upc] = Some(a.clone());
                a
            }
        } else {
            Arc::new(row)
        };
        let rec = TraceRecord {
            rom,
            v1,
            v2,
            rd_val: rdv,
            ram_old: rw,
            upc: row.upc,
            ram_idx: u32::try_from(ridx).expect("RAM word index fits in u32"),
            dynu: if row.jalr { dynu } else { 0 },
            next_upc: nxt,
            rs1: row.rs1,
            rs2: row.rs2,
            rd,
        };
        self.upc = nxt;
        Ok(rec)
    }
}

/// Expand and run a program to HALT (Python `run_program`).
pub fn run_program(
    code: &BTreeMap<u64, u32>,
    entry_pc: u64,
    ram_words: &BTreeMap<usize, u64>,
    ram_log_words: u32,
    max_cycles: usize,
) -> Result<VMResult, Trap> {
    VirtualMachine::new(expand(code, entry_pc), ram_words, ram_log_words).run(max_cycles)
}

#[cfg(test)]
mod m_macro_tests {
    use super::*;
    use crate::riscv::{Machine, Op, alu};

    // Encoders matching the decoder in tests/common (not imported to keep this
    // module self-contained).
    fn enc_i(imm: u32, rs1: u32, f3: u32, rd: u32, opc: u32) -> u32 {
        ((imm & 0xFFF) << 20) | (rs1 << 15) | (f3 << 12) | (rd << 7) | opc
    }
    fn enc_m(op: u32, f3: u32, f7: u32, rs1: u32, rs2: u32, rd: u32) -> u32 {
        let opc = if op == 0 { 0x33 } else { 0x3B };
        (f7 << 25) | (rs2 << 20) | (rs1 << 15) | (f3 << 12) | (rd << 7) | opc
    }

    fn run_m(op: Op, a: u64, b: u64, rd: u32) -> (VMResult, usize) {
        let (f3, f7, opc) = match op {
            Op::Mul => (0, 1, 0),
            Op::Mulh => (1, 1, 0),
            Op::Mulhsu => (2, 1, 0),
            Op::Mulhu => (3, 1, 0),
            Op::Div => (4, 1, 0),
            Op::Divu => (5, 1, 0),
            Op::Rem => (6, 1, 0),
            Op::Remu => (7, 1, 0),
            Op::Mulw => (0, 1, 1),
            Op::Divw => (4, 1, 1),
            Op::Divuw => (5, 1, 1),
            Op::Remw => (6, 1, 1),
            Op::Remuw => (7, 1, 1),
            _ => unreachable!(),
        };
        let word = enc_m(opc, f3, f7, 5, 6, rd);
        // Avoid helper's broken li64 for now: set regs directly via VM state.
        let mut code = BTreeMap::new();
        code.insert(0, word);
        code.insert(4, enc_i(0, 0, 0, 17, 0x13));
        code.insert(8, 0x0000_0073);
        let p = expand(&code, 0);
        let rows = p.cycles_of_pc[&0];
        let mut vm = VirtualMachine::new(p, &BTreeMap::new(), 16);
        vm.regs[5] = a;
        vm.regs[6] = b;
        vm.regs[17] = 0;
        let r = vm.run(100_000).expect("vm");
        (r, rows)
    }

    #[test]
    fn all_13_ops_semantics_kats_and_row_counts() {
        let ops = [
            Op::Mul, Op::Mulh, Op::Mulhsu, Op::Mulhu,
            Op::Div, Op::Divu, Op::Rem, Op::Remu,
            Op::Mulw, Op::Divw, Op::Divuw, Op::Remw, Op::Remuw,
        ];
        let mut edge = vec![
            0u64, 1, 2, 7, u64::MAX, u64::MAX - 1,
            0x8000_0000_0000_0000, 0x7FFF_FFFF_FFFF_FFFF,
            0x8000_0000, 0x7FFF_FFFF, 0xFFFF_FFFF,
            0x0123_4567_89AB_CDEF, 0xFEDC_BA98_7654_3210,
        ];
        let mut seed = 0x9E37_79B9_7F4A_7C15u64;
        for _ in 0..8 {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            edge.push(seed);
        }
        for op in ops {
            let mut cycles = None;
            for &a in &edge {
                for &b in &edge {
                    let (r, rows) = run_m(op, a, b, 10);
                    if cycles.is_none() { cycles = Some((rows, r.trace.len())); }
                    let want = alu(op, a, b);
                    assert_eq!(r.regs[10], want, "{op:?} a={a:#x} b={b:#x}");
                    assert_eq!(r.regs[0], 0);
                    // architectural inputs preserved
                    assert_eq!(r.regs[5], a);
                    assert_eq!(r.regs[6], b);
                }
            }
            let (rows, trace) = cycles.unwrap();
            println!("{op:?}: rows={rows} min_trace={trace}");
            #[cfg(feature = "p10_w4096_direct")]
            let expected = match op {
                Op::Mul => Some(4),
                Op::Mulw => Some(1),
                Op::Mulhu => Some(14),
                Op::Mulhsu => Some(17),
                Op::Mulh => Some(20),
                _ => None,
            };
            #[cfg(all(not(feature = "p10_w4096_direct"), feature = "p09_w8192_full"))]
            let expected = match op {
                Op::Mul | Op::Mulw | Op::Mulhu | Op::Mulhsu | Op::Mulh => Some(1),
                _ => None,
            };
            #[cfg(all(feature = "p09_w8192", not(feature = "p09_w8192_full")))]
            let expected = match op {
                Op::Mul | Op::Mulw => Some(1),
                _ => None,
            };
            #[cfg(feature = "p09_w4096")]
            let expected = match op {
                Op::Mul => Some(31),
                Op::Mulw => Some(16),
                Op::Mulhu => Some(77),
                Op::Mulhsu => Some(80),
                Op::Mulh => Some(83),
                _ => None,
            };
            #[cfg(not(any(feature = "p09_w8192", feature = "p09_w4096", feature = "p10_w4096_direct")))]
            let expected = match op {
                Op::Mul => Some(93),
                Op::Mulw => Some(29),
                Op::Mulhu => Some(174),
                Op::Mulhsu => Some(177),
                Op::Mulh => Some(180),
                _ => None,
            };
            if let Some(want) = expected {
                assert_eq!(rows, want, "row count for {op:?}");
            } else {
                assert!(rows > 1);
            }
        }
    }

    #[test]
    fn rd_zero_and_alias_preserve_registers() {
        for op in [Op::Mul, Op::Mulhsu, Op::Div, Op::Divuw, Op::Remw] {
            let (_, rows0) = run_m(op, 123, 7, 0);
            assert_eq!(rows0, 1, "{op:?} rd=0 NOP");
            let (r0, _) = run_m(op, 123, 7, 0);
            assert_eq!(r0.regs[0], 0);
            // rd aliases rs1
            let (r1, _) = run_m(op, 0xFFFF_FFFF_FFFF_FFF9, 7, 5);
            assert_eq!(r1.regs[5], alu(op, 0xFFFF_FFFF_FFFF_FFF9, 7));
            // rd aliases rs2
            let (r2, _) = run_m(op, 123, 0x8000_0000_0000_0007, 6);
            assert_eq!(r2.regs[6], alu(op, 123, 0x8000_0000_0000_0007));
        }
    }

    #[test]
    fn mul_and_div_edge_cases_match_reference() {
        for op in [
            Op::Mul, Op::Mulh, Op::Mulhsu, Op::Mulhu, Op::Div, Op::Divu, Op::Rem, Op::Remu,
            Op::Mulw, Op::Divw, Op::Divuw, Op::Remw, Op::Remuw,
        ] {
            for (a, b) in [
                (0u64, 0u64),
                (1, 0),
                (0, 1),
                (u64::MAX, 0),
                (i64::MIN as u64, u64::MAX),
                (i64::MIN as u64, 1),
                (0x8000_0000u64, 0xFFFF_FFFF),
                (i64::MIN as u64, i64::MIN as u64),
            ] {
                let (r, _) = run_m(op, a, b, 10);
                assert_eq!(r.regs[10], alu(op, a, b), "{op:?} {a:#x}/{b:#x}");
            }
        }
    }

    #[test]
    fn ecall_only_a7_zero_halts_others_trap_and_vm_matches_machine() {
        // a7=0 halts with a0 exit code.
        let mut code = BTreeMap::new();
        code.insert(0, enc_i(7, 0, 0, 10, 0x13));
        code.insert(4, enc_i(0, 0, 0, 17, 0x13));
        code.insert(8, 0x0000_0073);
        let p = expand(&code, 0);
        let mut vm = VirtualMachine::new(p, &BTreeMap::new(), 16);
        let r = vm.run(1000).expect("halt");
        assert_eq!(r.exit_code, 7);
        // Unknown/retired/reserved selectors trap; 7..=13 are handled in
        // dedicated KATs below.
        for sel in [1u32, 2, 3, 4, 5, 6, 14, 15, 0xffff_ffff] {
            let mut code = BTreeMap::new();
            code.insert(0, enc_i(sel, 0, 0, 17, 0x13));
            code.insert(4, 0x0000_0073);
            let p = expand(&code, 0);
            let mut vm = VirtualMachine::new(p, &BTreeMap::new(), 16);
            assert_eq!(vm.run(1000).unwrap_err(), Trap::TrapRow, "selector {sel}");
            let m = Machine::new(code, 0, &BTreeMap::new(), 16).run(1000).unwrap_err();
            assert_eq!(m, Trap::UnsupportedEcall);
        }
    }
    #[test]
    fn mulpair_precompile_kats_selectors_traps_and_preservation() {
        // Program: mulpair ECALL; copy a7 to x5 (prove selector preserved);
        // clear a7; HALT.
        let mut code = BTreeMap::new();
        code.insert(0, 0x0000_0073); // ecall
        code.insert(4, enc_i(0, 17, 0, 5, 0x13)); // addi x5, a7, 0
        code.insert(8, enc_i(0, 0, 0, 17, 0x13)); // addi a7, x0, 0
        code.insert(12, 0x0000_0073); // halt ecall
        let p = expand(&code, 0);
        assert_eq!(p.cycles_of_pc[&0], 1029, "static ecall expansion rows");
        let mut edges = vec![
            0u64, 1, 2, 7, 0xff, 0x8000_0000, 0x7fff_ffff, 0xffff_ffff,
            u64::MAX, u64::MAX - 1, 0x8000_0000_0000_0000,
            0x7fff_ffff_ffff_ffff, 0x0123_4567_89ab_cdef, 0xfedc_ba98_7654_3210,
            0xffff_ffff_ffff_fffe, 0x1234_5678_9abc_def0, 0xdead_beef_cafe_babe,
        ];
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        for _ in 0..8 {
            seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17;
            edges.push(seed);
        }
        for &sel in &[7u64, 8, 9] {
            for &a in &edges {
                for &b in &edges[..8] {
                    let (lo, hi) = crate::riscv::mulpair(a, b, sel).unwrap();
                    let (want_lo, want_hi) = match sel {
                        7 => (alu(Op::Mul, a, b), alu(Op::Mulhu, a, b)),
                        8 => (alu(Op::Mul, a, b), alu(Op::Mulhsu, a, b)),
                        _ => (alu(Op::Mul, a, b), alu(Op::Mulh, a, b)),
                    };
                    assert_eq!((lo, hi), (want_lo, want_hi), "ref {sel} {a:#x} {b:#x}");
                    let mut vm = VirtualMachine::new(p.clone(), &BTreeMap::new(), 16);
                    vm.regs[10] = a;
                    vm.regs[11] = b;
                    vm.regs[12] = 0x1234_5678_9abc_def0;
                    vm.regs[3] = 0xdead_beef;
                    vm.regs[17] = sel;
                    let r = vm.run(2000).expect("mulpair ecall");
                    assert_eq!(r.regs[10], want_lo, "lo {sel} {a:#x} {b:#x}");
                    assert_eq!(r.regs[11], want_hi, "hi {sel} {a:#x} {b:#x}");
                    assert_eq!(r.regs[5], sel, "a7 preserved");
                    assert_eq!(r.regs[12], 0x1234_5678_9abc_def0, "a2 preserved");
                    assert_eq!(r.regs[3], 0xdead_beef, "unrelated register preserved");
                    assert_eq!(r.regs[0], 0);
                    if a == 0 && b == 0 {
                        let mulpair_rows = r.trace.iter().filter(|t| t.rom.rpc == 0).count();
                        assert_eq!(mulpair_rows, 192, "executed mulpair trace slots");
                    }
                    let mut m = Machine::new(code.clone(), 0, &BTreeMap::new(), 16);
                    m.regs[10] = a; m.regs[11] = b; m.regs[12] = 0x1234_5678_9abc_def0;
                    m.regs[3] = 0xdead_beef; m.regs[17] = sel;
                    let mr = m.run(1000).expect("machine mulpair ecall");
                    assert_eq!((mr.regs[10], mr.regs[11]), (want_lo, want_hi));
                    assert_eq!(mr.regs[5], sel);
                    assert_eq!(mr.regs[12], 0x1234_5678_9abc_def0);
                    assert_eq!(mr.regs[3], 0xdead_beef);
                }
            }
        }
        // Unknown selectors trap cleanly in both VM (TrapRow) and Machine.
        for sel in [1u64, 2, 3, 4, 5, 6, 14, 15, u64::MAX] {
            let mut m = Machine::new(code.clone(), 0, &BTreeMap::new(), 16);
            m.regs[10] = 3; m.regs[11] = 5; m.regs[17] = sel;
            assert_eq!(m.run(100).unwrap_err(), Trap::UnsupportedEcall, "sel {sel}");
            let mut vm = VirtualMachine::new(p.clone(), &BTreeMap::new(), 16);
            vm.regs[10] = 3; vm.regs[11] = 5; vm.regs[17] = sel;
            assert_eq!(vm.run(100).unwrap_err(), Trap::TrapRow, "sel {sel}");
        }
    }


    #[test]
    fn divrempair_precompile_kats_selectors_traps_and_preservation() {
        // Program: divrempair ECALL; copy a7 to x5 (prove selector preserved);
        // clear a7; HALT.
        let mut code = BTreeMap::new();
        code.insert(0, 0x0000_0073); // ecall
        code.insert(4, enc_i(0, 17, 0, 5, 0x13)); // addi x5, a7, 0
        code.insert(8, enc_i(0, 0, 0, 17, 0x13)); // addi a7, x0, 0
        code.insert(12, 0x0000_0073); // halt ecall
        let p = expand(&code, 0);
        assert_eq!(p.cycles_of_pc[&0], 1029, "static ecall expansion rows");
        let edges = [
            0u64, 1, 2, 7, 0xff, 0x8000_0000, 0x7fff_ffff, 0xffff_ffff,
            u64::MAX, u64::MAX - 1, 0x8000_0000_0000_0000,
            0x7fff_ffff_ffff_ffff, 0x0123_4567_89ab_cdef,
            0xfedc_ba98_7654_3210, 0xffff_ffff_ffff_fffe,
            0x1234_5678_9abc_def0, 0xdead_beef_cafe_babe,
            0x9e37_79b9_7f4a_7c15, 0x1234_5678_8000_0000,
            0x0000_0000_8000_0000, 0x0000_0000_ffff_ffff,
            0xffff_ffff_0000_0000, 0xffff_ffff_7fff_ffff,
        ];
        let b_edges = [
            edges[0], edges[1], edges[2], edges[3], edges[5], edges[6],
            edges[7], edges[8], edges[9], edges[10], edges[11],
            edges[15], edges[17], edges[19], edges[20], edges[21],
        ];
        for &sel in &[10u64, 11, 12, 13] {
            for &a in &edges {
                for &b in &b_edges {
                    let (q, r) = crate::riscv::divrempair(a, b, sel).unwrap();
                    let (want_q, want_r) = match sel {
                        10 => (alu(Op::Divu, a, b), alu(Op::Remu, a, b)),
                        11 => (alu(Op::Div, a, b), alu(Op::Rem, a, b)),
                        12 => (alu(Op::Divuw, a, b), alu(Op::Remuw, a, b)),
                        _ => (alu(Op::Divw, a, b), alu(Op::Remw, a, b)),
                    };
                    assert_eq!((q, r), (want_q, want_r), "ref {sel} {a:#x} {b:#x}");
                    let mut vm = VirtualMachine::new(p.clone(), &BTreeMap::new(), 16);
                    vm.regs[10] = a;
                    vm.regs[11] = b;
                    vm.regs[12] = 0x1234_5678_9abc_def0;
                    vm.regs[3] = 0xdead_beef;
                    vm.regs[17] = sel;
                    let res = vm.run(3000).expect("divrempair ecall");
                    assert_eq!(res.regs[10], want_q, "q {sel} {a:#x} {b:#x}");
                    assert_eq!(res.regs[11], want_r, "r {sel} {a:#x} {b:#x}");
                    assert_eq!(res.regs[5], sel, "a7 preserved");
                    assert_eq!(res.regs[12], 0x1234_5678_9abc_def0, "a2 preserved");
                    assert_eq!(res.regs[3], 0xdead_beef, "unrelated register preserved");
                    assert_eq!(res.regs[0], 0);
                    if a == 0 && b == 0 {
                        let div_rows = res.trace.iter().filter(|t| t.rom.rpc == 0).count();
                        assert_eq!(div_rows, 840, "executed divrempair trace slots");
                    }
                    let mut m = Machine::new(code.clone(), 0, &BTreeMap::new(), 16);
                    m.regs[10] = a;
                    m.regs[11] = b;
                    m.regs[12] = 0x1234_5678_9abc_def0;
                    m.regs[3] = 0xdead_beef;
                    m.regs[17] = sel;
                    let mr = m.run(1000).expect("machine divrempair ecall");
                    assert_eq!((mr.regs[10], mr.regs[11]), (want_q, want_r));
                    assert_eq!(mr.regs[5], sel);
                    assert_eq!(mr.regs[12], 0x1234_5678_9abc_def0);
                    assert_eq!(mr.regs[3], 0xdead_beef);
                }
            }
        }
        // Explicit RV64M edge checks: divide-by-zero and signed overflow.
        for &sel in &[10u64, 11, 12, 13] {
            let want = crate::riscv::divrempair(0x1234_5678_9abc_def0, 0, sel).unwrap();
            if sel == 11 || sel == 10 {
                assert_eq!(want.0, u64::MAX, "div-by-zero q all ones {sel}");
                assert_eq!(want.1, 0x1234_5678_9abc_def0, "div-by-zero r dividend {sel}");
            }
        }
        assert_eq!(
            crate::riscv::divrempair(1u64 << 63, u64::MAX, 11).unwrap(),
            (1u64 << 63, 0),
            "signed 64 overflow"
        );
        assert_eq!(
            crate::riscv::divrempair(0xffff_ffff_8000_0000, u64::MAX, 13).unwrap(),
            (0xffff_ffff_8000_0000, 0),
            "signed W overflow sign-extended"
        );
        assert_eq!(
            crate::riscv::divrempair(u64::MAX, 0, 12).unwrap(),
            (u64::MAX, u64::MAX),
            "unsigned W zero divisor sign-extends low-32 dividend"
        );
        // Unknown selectors trap cleanly in both VM (TrapRow) and Machine.
        for sel in [1u64, 2, 3, 4, 5, 6, 14, 15, u64::MAX] {
            let mut m = Machine::new(code.clone(), 0, &BTreeMap::new(), 16);
            m.regs[10] = 3;
            m.regs[11] = 5;
            m.regs[17] = sel;
            assert_eq!(m.run(100).unwrap_err(), Trap::UnsupportedEcall, "sel {sel}");
            let mut vm = VirtualMachine::new(p.clone(), &BTreeMap::new(), 16);
            vm.regs[10] = 3;
            vm.regs[11] = 5;
            vm.regs[17] = sel;
            assert_eq!(vm.run(100).unwrap_err(), Trap::TrapRow, "sel {sel}");
        }
    }

}
