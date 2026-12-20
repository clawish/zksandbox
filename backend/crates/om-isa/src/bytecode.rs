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
    /// Precompile `mul64` result row (rf bit 48). Not set on ordinary rows.
    pub pmul: bool,
    /// Precompile `mul64` high-half phase row (rf bit 49).
    pub pmul_hi: bool,
    /// Precompile 8x8 tile row (rf bit 50): rdv = (v1 & 0xff) * (v2 & 0xff).
    pub pmul8: bool,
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
            "pmul" => self.pmul,
            "pmul_hi" => self.pmul_hi,
            "pmul8" => self.pmul8,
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

/// Expand ECALL: a7==0 -> HALT row; a7==1 -> mul64 macro rows;
/// a7==2 -> divrem64 macro rows (divisor x11==0 traps); else TRAP.
fn expand_ecall(next_upc: u32) -> Vec<(Row, Option<u32>)> {
    // ---- mul64 macro rows (existing c=6 pmul8 implementation) ----------------
    let mut mul_rows: Vec<(Row, Option<u32>)> = Vec::new();
    let a_limb = |i: u32| -> u8 { if i == 0 { 10 } else { (48 + i) as u8 } };
    let b_limb = |j: u32| -> u8 { if j == 0 { 11 } else { (56 + j - 1) as u8 } };
    for i in 1..8 {
        mul_rows.push(ins_row_regs(enc_i(8 * i, 1, 5, 1, 0x13), 10, 0, a_limb(i), None));
    }
    for j in 1..8 {
        mul_rows.push(ins_row_regs(enc_i(8 * j, 1, 5, 1, 0x13), 11, 0, b_limb(j), None));
    }
    for k in 0..15u32 {
        let i0 = if k > 7 { k - 7 } else { 0 };
        let i1 = k.min(7);
        let mut first = true;
        for i in i0..=i1 {
            let j = k - i;
            let a = a_limb(i);
            let b = b_limb(j);
            if first {
                mul_rows.push((
                    Row { rs1: a, rs2: b, rd: (33 + k) as u8, pmul8: true, ..Row::default() },
                    None,
                ));
                first = false;
            } else {
                mul_rows.push((
                    Row { rs1: a, rs2: b, rd: 32, pmul8: true, ..Row::default() },
                    None,
                ));
                mul_rows.push(ins_row_regs(enc_r(0, 1, 1, 0, 1), (33 + k) as u8, 32, (33 + k) as u8, None));
            }
        }
    }
    mul_rows.push(row_addi(10, 47, 0, None));
    mul_rows.push(row_addi(11, 0, 0, None));
    for k in (0..14u32).rev() {
        mul_rows.push(ins_row_regs(enc_i(8, 1, 1, 1, 0x13), 11, 0, 11, None));
        mul_rows.push(ins_row_regs(enc_i(56, 1, 5, 1, 0x13), 10, 0, 48, None));
        mul_rows.push(ins_row_regs(enc_r(0, 1, 1, 6, 1), 11, 48, 11, None));
        mul_rows.push(ins_row_regs(enc_i(8, 1, 1, 1, 0x13), 10, 0, 10, None));
        mul_rows.push(ins_row_regs(enc_r(0, 1, 1, 0, 1), 10, (33 + k) as u8, 10, None));
        mul_rows.push(ins_row_regs(enc_r(0, 1, 1, 3, 1), 10, (33 + k) as u8, 50, None));
        mul_rows.push(ins_row_regs(enc_r(0, 1, 1, 0, 1), 11, 50, 11, None));
    }

    // ---- divrem64 macro rows (unsigned 64-bit, a7=2) ------------------------
    // Virtual registers: x33=q, x34=d, x35=r, x36=bit, x37=carry, x38=ge,
    // x39=mask, x40=tmp.  Restoring division, 64 branchless iterations.
    let mut div_rows: Vec<(Row, Option<u32>)> = Vec::new();
    let row_r = |f7: u32, f3: u32, rs1: u8, rs2: u8, rd: u8| -> (Row, Option<u32>) {
        ins_row_regs(enc_r(f7, 1, 1, f3, 1), rs1, rs2, rd, None)
    };
    let row_shift = |f3: u32, rs1: u8, sh: u32, rd: u8| -> (Row, Option<u32>) {
        ins_row_regs(enc_i(sh, 1, f3, 1, 0x13), rs1, 0, rd, None)
    };
    div_rows.push(row_addi(33, 10, 0, None)); // q = a0
    div_rows.push(row_addi(34, 11, 0, None)); // d = a1
    div_rows.push(row_addi(35, 0, 0, None));  // r = 0
    for _ in 0..64 {
        div_rows.push(row_shift(5, 33, 63, 36)); // bit = q >> 63
        div_rows.push(row_shift(1, 33, 1, 33));  // q <<= 1
        div_rows.push(row_shift(5, 35, 63, 37)); // carry = r >> 63
        div_rows.push(row_shift(1, 35, 1, 35));  // r <<= 1
        div_rows.push(row_r(0, 6, 35, 36, 35));  // r |= bit
        div_rows.push(row_r(0, 3, 35, 34, 40));  // tmp = r < d (sltu)
        div_rows.push(ins_row_regs(enc_i(1, 1, 4, 1, 0x13), 40, 0, 38, None)); // ge = tmp ^ 1 (xori)
        div_rows.push(row_r(0, 6, 38, 37, 38));  // ge |= carry
        div_rows.push(row_r(0x20, 0, 0, 38, 39)); // mask = 0 - ge (sub)
        div_rows.push(row_r(0, 7, 34, 39, 40));  // tmp = d & mask
        div_rows.push(row_r(0x20, 0, 35, 40, 35)); // r -= tmp (sub)
        div_rows.push(row_r(0, 6, 33, 38, 33));  // q |= ge
    }
    // write a0 = q, a1 = r; the last row explicitly returns to the next RV
    // instruction (not into mul rows, which follow in this expansion).
    div_rows.push(row_addi(10, 33, 0, None));
    let mut tail = row_addi(11, 35, 0, None);
    tail.1 = Some(next_upc);
    div_rows.push(tail);

    // ---- header / dispatch layout ------------------------------------------
    // 0 addi x32=1; 1 beq a7,x0,HALT; 2 beq a7,x32,MUL;
    // 3 addi x33=2; 4 beq a7,x33,DIV_CHECK; 5 trap; 6 HALT;
    // 7 beq a1,x0,trap; 8.. div rows; .. mul rows (last overall)
    const HALT_IDX: u32 = 6;
    const DIV_CHECK_IDX: u32 = 7;
    const TRAP_IDX: u32 = 5;
    let mul_idx = (8 + div_rows.len()) as u32;
    let mut rows: Vec<(Row, Option<u32>)> = Vec::new();
    rows.push(row_addi(32, 0, 1, None));
    rows.push(ins_row_regs(branch_word(1, 1), 17, 0, 0, Some(HALT_IDX)));
    rows.push(ins_row_regs(branch_word(1, 1), 17, 32, 0, Some(mul_idx)));
    rows.push(row_addi(33, 0, 2, None));
    rows.push(ins_row_regs(branch_word(1, 1), 17, 33, 0, Some(DIV_CHECK_IDX)));
    rows.push((Row { trap: true, ..Row::default() }, None));
    rows.push((Row { ecall: true, rs1: 10, rs2: 17, seq: 0, ..Row::default() }, Some(HALTED_UPC)));
    rows.push(ins_row_regs(branch_word(1, 1), 11, 0, 0, Some(TRAP_IDX)));
    assert_eq!(rows.len() as u32, DIV_CHECK_IDX + 1);
    assert_eq!(rows.len() as u32 + div_rows.len() as u32, mul_idx);
    rows.extend(div_rows);
    rows.extend(mul_rows);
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
            d.rdv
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
mod mul64_macro_tests {
    use super::*;

    fn run_macro(a: u64, b: u64) -> VMResult {
        // addi x10,x0,a ; addi x11,x0,b ; addi x17,x0,1 ; ecall ; addi x17,x0,0 ; ecall
        let mut code = BTreeMap::new();
        code.insert(0u64, enc_i((a & 0x7ff) as u32, 0, 0, 10, 0x13));
        code.insert(4, enc_i((b & 0x7ff) as u32, 0, 0, 11, 0x13));
        code.insert(8, enc_i(1, 0, 0, 17, 0x13));
        code.insert(12, 0x0000_0073);
        code.insert(16, enc_i(0, 0, 0, 17, 0x13));
        code.insert(20, 0x0000_0073);
        let p = expand(&code, 0);
        let mut vm = VirtualMachine::new(p, &BTreeMap::new(), 16);
        vm.run_padded_with_min(10_000, 64).expect("vm")
    }

    #[test]
    fn ecall_a7_1_computes_mul64_small() {
        let r = run_macro(300, 400);
        assert_eq!(r.regs[10], 120_000);
        assert_eq!(r.regs[11], 0);
    }

    fn run_macro_regs(a: u64, b: u64) -> VMResult {
        // Program: ecall (at pc0, expects a7=1) ; addi x17,x0,0 ; ecall (halt at pc8)
        let mut code = BTreeMap::new();
        code.insert(0u64, 0x0000_0073);
        code.insert(4, enc_i(0, 0, 0, 17, 0x13));
        code.insert(8, 0x0000_0073);
        let p = expand(&code, 0);
        let entry = p.upc_of_pc[&0];
        let mut vm = VirtualMachine::new(p, &BTreeMap::new(), 20);
        vm.regs[10] = a;
        vm.regs[11] = b;
        vm.regs[17] = 1;
        vm.upc = entry;
        vm.run(100_000).expect("vm")
    }

    #[test]
    fn ecall_a7_1_mul64_kats() {
        let mut cases: Vec<(u64, u64)> = vec![
            (0, 0), (1, 0), (0, 1), (1, 1),
            (u64::MAX, u64::MAX), (u64::MAX, 2),
            (0x8000_0000_0000_0000, 2),
            (0xffff_ffff, 0x1_0000_0001),
            (0x0123_4567_89ab_cdef, 0xfedc_ba98_7654_3210),
        ];
        let mut s = 0x9e37_79b9_7f4a_7c15u64;
        for _ in 0..24 {
            s ^= s << 13; s ^= s >> 7; s ^= s << 17;
            let a = s;
            s ^= s << 13; s ^= s >> 7; s ^= s << 17;
            cases.push((a, s));
        }
        let mut printed = false;
        for (a, b) in cases {
            let r = run_macro_regs(a, b);
            if !printed { println!("mul64 KAT trace cycles = {}", r.trace.len()); printed = true; }
            let want = u128::from(a) * u128::from(b);
            assert_eq!(r.regs[10], want as u64, "lo a={a:#x} b={b:#x}");
            assert_eq!(r.regs[11], (want >> 64) as u64, "hi a={a:#x} b={b:#x}");
        }
    }

    #[test]
    fn ecall_a7_1_computes_mul64_high_half() {
        // x10 = x11 = 2^40 -> product = 2^80 => lo = 0, hi = 2^16
        let mut code = BTreeMap::new();
        code.insert(0u64, enc_i(1, 0, 0, 10, 0x13)); // addi x10,x0,1
        code.insert(4, enc_i(40, 10, 1, 10, 0x13)); // slli x10,x10,40
        code.insert(8, enc_i(1, 0, 0, 11, 0x13)); // addi x11,x0,1
        code.insert(12, enc_i(40, 11, 1, 11, 0x13)); // slli x11,x11,40
        code.insert(16, enc_i(1, 0, 0, 17, 0x13)); // a7=1
        code.insert(20, 0x0000_0073); // ecall
        code.insert(24, enc_i(0, 0, 0, 17, 0x13));
        code.insert(28, 0x0000_0073);
        let p = expand(&code, 0);
        let mut vm = VirtualMachine::new(p, &BTreeMap::new(), 16);
        let r = vm.run_padded_with_min(10_000, 64).expect("vm");
        assert_eq!(r.regs[10], 0);
        assert_eq!(r.regs[11], 1 << 16);
    }

    #[test]
    fn ecall_a7_0_still_halts() {
        let mut code = BTreeMap::new();
        code.insert(0u64, enc_i(7, 0, 0, 10, 0x13)); // a0=7
        code.insert(4, enc_i(0, 0, 0, 17, 0x13)); // a7=0
        code.insert(8, 0x0000_0073); // ecall
        let p = expand(&code, 0);
        let mut vm = VirtualMachine::new(p, &BTreeMap::new(), 16);
        let r = vm.run(10_000).expect("halt");
        assert_eq!(r.exit_code, 7);
    }

    #[test]
    fn ecall_unknown_selector_traps() {
        let mut code = BTreeMap::new();
        code.insert(0u64, enc_i(3, 0, 0, 17, 0x13)); // a7=3
        code.insert(4, 0x0000_0073);
        let p = expand(&code, 0);
        let mut vm = VirtualMachine::new(p, &BTreeMap::new(), 16);
        assert_eq!(vm.run(1000).unwrap_err(), Trap::TrapRow);
    }
}


#[cfg(test)]
mod divrem64_macro_tests {
    use super::*;

    fn run_div(a: u64, b: u64) -> Result<VMResult, Trap> {
        let mut code = BTreeMap::new();
        code.insert(0u64, 0x0000_0073); // ecall a7=2
        code.insert(4, enc_i(0, 0, 0, 17, 0x13));
        code.insert(8, 0x0000_0073); // halt
        let p = expand(&code, 0);
        let entry = p.upc_of_pc[&0];
        let mut vm = VirtualMachine::new(p, &BTreeMap::new(), 16);
        vm.regs[10] = a;
        vm.regs[11] = b;
        vm.regs[17] = 2;
        vm.upc = entry;
        vm.run(20_000)
    }

    #[test]
    fn ecall_a7_2_divrem64_kats_and_cycles() {
        let mut cases: Vec<(u64, u64)> = vec![
            (0, 0), (1, 1), (1, 2), (2, 1), (u64::MAX, 1), (u64::MAX, u64::MAX),
            (u64::MAX, 2), (1000, 8), (0x8000_0000_0000_0000, 2),
            (0xffff_ffff_ffff_ffff, 0x1_0000_0001),
        ];
        // (0,0) traps separately; use divisor 1 for zero dividend here
        cases[0] = (0, 1);
        let mut s = 0x1234_5678_9abc_def1u64;
        for _ in 0..24 {
            s ^= s << 13; s ^= s >> 7; s ^= s << 17;
            let a = s;
            s ^= s << 13; s ^= s >> 7; s ^= s << 17;
            let b = s.max(1);
            cases.push((a, b));
        }
        let mut cycles = 0usize;
        for (a, b) in cases {
            let r = run_div(a, b).expect("divrem64 vm");
            if cycles == 0 { cycles = r.trace.len(); println!("divrem64 KAT trace cycles = {}", r.trace.len()); }
            assert_eq!(r.regs[10], a / b, "q a={a:#x} b={b:#x}");
            assert_eq!(r.regs[11], a % b, "r a={a:#x} b={b:#x}");
        }
        assert!(cycles > 0 && cycles <= 1200, "divrem64 cycles = {cycles}");
    }

    #[test]
    fn ecall_a7_2_divisor_zero_traps() {
        assert_eq!(run_div(42, 0).unwrap_err(), Trap::TrapRow);
        assert_eq!(run_div(0, 0).unwrap_err(), Trap::TrapRow);
    }

    #[test]
    fn ecall_a7_2_preserves_selector_and_other_regs() {
        let mut code = BTreeMap::new();
        code.insert(0u64, 0x0000_0073); // ecall a7=2
        code.insert(4, enc_i(0, 17, 0, 20, 0x13)); // addi x20, x17, 0 (capture selector)
        code.insert(8, enc_i(0, 0, 0, 17, 0x13));  // a7=0
        code.insert(12, 0x0000_0073);              // halt
        let p = expand(&code, 0);
        let entry = p.upc_of_pc[&0];
        let mut vm = VirtualMachine::new(p, &BTreeMap::new(), 20);
        vm.regs[10] = 100;
        vm.regs[11] = 7;
        vm.regs[12] = 0xdead_beef;
        vm.regs[17] = 2;
        vm.upc = entry;
        let r = vm.run(20_000).unwrap();
        assert_eq!(r.regs[20], 2, "a7 selector must be left unchanged");
        assert_eq!(r.regs[12], 0xdead_beef, "x12 must not be clobbered");
        assert_eq!(r.regs[10], 14);
        assert_eq!(r.regs[11], 2);
        for i in [1usize, 2, 3, 4, 5, 6, 7, 8, 9, 13, 14, 15, 16, 18, 19] {
            assert_eq!(r.regs[i], 0, "x{i} clobbered");
        }
    }
}
