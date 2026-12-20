//! Witness layout, the B-relation `s_1` and K-relation `s_2`, witness
//! generation, and the checker. Mirrors
//! `reference/openmagnetar/cpu_circuit.py`; see
//! `docs/spec/10-cpu-circuit.md`.
//!
//! All matrices are sparse: a row is a map `{column: coefficient}` with
//! coefficients in `K` (in `s_1` always `1`). Adding terms is XOR of
//! coefficients (characteristic 2).
//!
//! Column space of one SIMD instance: `z = (w, 1)` with `|w| = NW =
//! 2^13` and `1` at index `NW` (`n_x = 0`, spec 06 §6.1), zero-padded
//! to `2·NW`. State crosses instance boundaries only through the two
//! whole segments `S_in` / `S_out` (spec 06 §6.6, relations (X1)–(X3));
//! the public boundary vectors are [`init_vector`] / [`fin_vector`].

use std::collections::BTreeMap;

use om_field::K;
use om_isa::bytecode::{FLAG_NAMES, Program, Row, TraceRecord};
use om_isa::riscv::M64;
use om_spartan::r1cs::{R1CS, RelationField, SparseMatrix};
use om_spartan::spartan::SegmentKind;
use om_sumcheck::PackedBits;
use rayon::prelude::*;

// ---------------------------------------------------------------------------
// Parameters and layout
// ---------------------------------------------------------------------------

/// Circuit parameters (Python `Params`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Params {
    /// `A`: RAM holds `2^A` 64-bit words. Must satisfy `3 <= A <= 28`.
    pub ram_log_words: u32,
    /// `c`: `2^c` cycles per SIMD instance (2026-12-20(g) production ruling:
    /// `c = 6`, 64 cycles, `NW = 131,072`, 7,680 reserve bits/instance).
    pub log_cycles: u32,
}

impl Default for Params {
    fn default() -> Self {
        Params {
            ram_log_words: 16,
            #[cfg(feature = "p09_w8192")]
            log_cycles: 5,
            #[cfg(all(not(feature = "p09_w8192"), any(feature = "p09_w4096", feature = "p10_w4096_direct")))]
            log_cycles: 6,
            #[cfg(not(any(feature = "p09_w8192", feature = "p09_w4096", feature = "p10_w4096_direct")))]
            log_cycles: 6,
        }
    }
}

impl Params {
    /// Cycles (slots) per SIMD instance.
    pub fn cycles(&self) -> usize {
        1usize << self.log_cycles
    }
}

/// The component a segment's claims are handed to (spec 10.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Owner {
    Mosaic,
    TwistReg,
    TwistRam,
    ShoutBytecode,
    RouterShift,
}

impl Owner {
    /// The Python / vector spelling of this owner.
    pub fn as_str(self) -> &'static str {
        match self {
            Owner::Mosaic => "mosaic",
            Owner::TwistReg => "twist-reg",
            Owner::TwistRam => "twist-ram",
            Owner::ShoutBytecode => "shout-bytecode",
            Owner::RouterShift => "router-shift",
        }
    }

    /// Parse the Python / vector spelling, if it is one of the five.
    pub fn from_name(s: &str) -> Option<Self> {
        Some(match s {
            "mosaic" => Owner::Mosaic,
            "twist-reg" => Owner::TwistReg,
            "twist-ram" => Owner::TwistRam,
            "shout-bytecode" => Owner::ShoutBytecode,
            "router-shift" => Owner::RouterShift,
            _ => return None,
        })
    }
}

/// One aligned power-of-two block of columns of `w` (Python `Segment`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Segment {
    pub name: &'static str,
    /// Per-instance log size; the segment has `2^log_size` columns.
    pub log_size: usize,
    /// Start column inside `w` (a multiple of `2^log_size`).
    pub offset: usize,
    pub kind: SegmentKind,
    pub owner: Owner,
    /// Bits per cycle (a power of two); for `S_in`/`S_out`, bits per
    /// instance.
    pub width: usize,
    pub consumers: &'static str,
}

/// One per-cycle field (or per-instance state segment) before layout
/// (a row of Python's `FIELDS` table).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FieldDef {
    pub name: &'static str,
    /// Bits per cycle (per instance for `S_in`/`S_out`).
    pub width: usize,
    pub kind: SegmentKind,
    pub owner: Owner,
    pub consumers: &'static str,
}

const fn fd(
    name: &'static str,
    width: usize,
    kind: SegmentKind,
    owner: Owner,
    c: &'static str,
) -> FieldDef {
    FieldDef {
        name,
        width,
        kind,
        owner,
        consumers: c,
    }
}

use Owner::{Mosaic, RouterShift, ShoutBytecode, TwistRam, TwistReg};
use SegmentKind::{Direct, Virtual};

/// The 37 fields of the witness layout, in Python `FIELDS` order
/// (spec 10.3): `(name, bits per cycle, kind, owner, consumers)`.
macro_rules! fields_with {
    ($($extra:expr),* $(,)?) => {
        [
// virtual, owned by memory-checking arguments
    fd("v1", 64, Virtual, TwistReg, "rs1 read value"),
    fd("v2", 64, Virtual, TwistReg, "rs2 read value"),
    fd("rdv", 64, Virtual, TwistReg, "rd write value"),
    fd("rw", 64, Virtual, TwistRam, "RAM word read (old word)"),
    fd(
        "ridx",
        64,
        Virtual,
        TwistRam,
        "RAM word index (0 if no access); 64 wide so its Spartan claim shares the point of rw (11)",
    ),
    fd("Y", 64, Virtual, RouterShift, "shift output"),
    // virtual, decoded bytecode fields
    fd("imm", 64, Virtual, ShoutBytecode, ""),
    fd("kc", 64, Virtual, ShoutBytecode, ""),
    fd("rpc", 64, Virtual, ShoutBytecode, ""),
    fd("upc", 32, Virtual, ShoutBytecode, ""),
    fd("seq", 32, Virtual, ShoutBytecode, ""),
    fd("tgt", 32, Virtual, ShoutBytecode, ""),
    fd(
        "rf",
        64,
        Virtual,
        ShoutBytecode,
        "packed ROM flags (FLAG_POS)",
    ),
    fd("Q_lo", 64, Virtual, ShoutBytecode, "router-shift selector"),
    fd("Q_hi", 8, Virtual, ShoutBytecode, "router-shift selector"),
    fd("st_w", 4, Virtual, ShoutBytecode, "router-store selector"),
    // direct
    fd("Bop", 64, Direct, Mosaic, "ALU B operand"),
    fd("cin", 64, Direct, Mosaic, "adder carry-in vector c_0..c_63"),
    fd("nw", 64, Direct, Mosaic, "zero-detect OR chain n_1..n_63"),
    fd("AND", 64, Direct, Mosaic, "bitwise AND"),
    fd(
        "Dw",
        32,
        Direct,
        Mosaic,
        "word sign-extension correction for bits 32..63",
    ),
    fd("T0", 64, Direct, Mosaic, "c_add * S'"),
    fd("T1", 64, Direct, Mosaic, "T0 + e * XOR"),
    fd("T2", 64, Direct, Mosaic, "T1 + g * AND"),
    fd("Gs", 64, Direct, Mosaic, "cond * (S' + Y)"),
    fd(
        "shsrc",
        64,
        Direct,
        Mosaic,
        "router-shift source copy of v1",
    ),
    fd(
        "stc",
        128,
        Direct,
        Mosaic,
        "router-store sources: [old RAM word | store source]",
    ),
    fd(
        "off",
        4,
        Direct,
        Mosaic,
        "low 3 address bits (+1 pad); router-store offset",
    ),
    fd("x1", 64, Direct, Mosaic, "load barrel stage 1"),
    fd("x2", 64, Direct, Mosaic, "load barrel stage 2"),
    fd(
        "x3",
        64,
        Direct,
        Mosaic,
        "load barrel stage 3 = rw >> 8*off",
    ),
    fd("m", 64, Direct, Mosaic, "load: lane-masked extracted word"),
    fd("L", 64, Direct, Mosaic, "load result (zero on non-loads)"),
    fd("fl", 16, Direct, Mosaic, "single-bit witnesses (FL_POS)"),
    fd("dynu", 32, Direct, Mosaic, "dynamic JALR next micro-PC"),
    // precompile gadget witness reserve (120 bits/cycle = 7,680 bits/instance
    // at c=6; committed bits/cycle stays 2,048)
    fd("pw64", 64, Direct, Mosaic, "precompile witness (64 bits)"),
    fd("pw32", 32, Direct, Mosaic, "precompile witness (32 bits)"),
    fd("pw16", 16, Direct, Mosaic, "precompile witness (16 bits)"),
    fd("pw8", 8, Direct, Mosaic, "precompile witness (8 bits)"),
    // per-instance state segments (width is per INSTANCE, not per cycle)
    fd("S_in", 256, Direct, Mosaic, "carry-in state (06 6.6 S_in)"),
    fd(
        "S_out",
        256,
        Direct,
        Mosaic,
        "carry-out state (06 6.6 S_out)",
    ),
            $($extra),*
        ]
    };
}

#[cfg(not(any(feature = "p09_w8192", feature = "p09_w4096", feature = "p10_w4096_direct")))]
pub const FIELDS: [FieldDef; 41] = fields_with!();

#[cfg(feature = "p09_w8192")]
pub const FIELDS: [FieldDef; 50] = fields_with!(
    // P-09 probe-only W=8192 c5 pw capacity fill: +6,136 bits/cycle
    // (existing fields 2,040 + 6,136 = 8,176 fields/cycle + 16 state = 8,192).
    fd("pw_x4096", 4096, Direct, Mosaic, "P-09 probe pw (4096 bits)"),
    fd("pw_x1024", 1024, Direct, Mosaic, "P-09 probe pw (1024 bits)"),
    fd("pw_x512", 512, Direct, Mosaic, "P-09 probe pw (512 bits)"),
    fd("pw_x256", 256, Direct, Mosaic, "P-09 probe pw (256 bits)"),
    fd("pw_x128", 128, Direct, Mosaic, "P-09 probe pw (128 bits)"),
    fd("pw_x64", 64, Direct, Mosaic, "P-09 probe pw (64 bits)"),
    fd("pw_x32", 32, Direct, Mosaic, "P-09 probe pw (32 bits)"),
    fd("pw_x16", 16, Direct, Mosaic, "P-09 probe pw (16 bits)"),
    fd("pw_x8", 8, Direct, Mosaic, "P-09 probe pw (8 bits)"),
);

#[cfg(any(feature = "p09_w4096", feature = "p10_w4096_direct"))]
pub const FIELDS: [FieldDef; 42] = fields_with!(
    fd("pw_x2048", 2048, Direct, Mosaic, "P-09/P-10 probe pw (2048 bits)"),
);

/// The per-instance state segments (Python `INSTANCE_FIELDS`).
pub const INSTANCE_FIELDS: [&str; 2] = ["S_in", "S_out"];

/// Whether `name` is a per-instance state segment.
pub fn is_instance_field(name: &str) -> bool {
    INSTANCE_FIELDS.contains(&name)
}

// State bit positions; `S_in` and `S_out` share the layout (spec 10.9).
// `jt` bit `j` (1..63) sits at `ST_JT + j`.
/// State: micro-PC (bits 0..31).
pub const ST_UPC: usize = 0;
/// State: pending JALR target (bit `j` at `ST_JT + j`).
pub const ST_JT: usize = 32;
/// State: previous cycle was a JALR.
pub const ST_JF: usize = 96;
/// State: halted flag.
pub const ST_HALT: usize = 97;
/// State: exit code (bits 98..161).
pub const ST_EX: usize = 98;

/// Python `FIELD[name]`: the field definition, if it exists.
pub fn field(name: &str) -> Option<&'static FieldDef> {
    FIELDS.iter().find(|f| f.name == name)
}

/// Bit position of a flag in the packed ROM flag word `rf`
/// (Python `FLAG_POS[name]`): the 26 flags in [`FLAG_NAMES`] order,
/// then `bsel0..5`, `ln0..7`, `fill0..7` (48 used bits of 64), then the
/// precompile/probe selector bits 48..63 (48 and 49 are retired/unassigned;
/// `pmul8` is bit 50).
pub fn flag_pos(name: &str) -> Option<usize> {
    if let Some(i) = FLAG_NAMES.iter().position(|&n| n == name) {
        return Some(i);
    }
    let sub = |prefix: &str, count: usize| -> Option<usize> {
        let k: usize = name.strip_prefix(prefix)?.parse().ok()?;
        (k < count).then_some(k)
    };
    if let Some(k) = sub("bsel", 6) {
        return Some(FLAG_NAMES.len() + k);
    }
    if let Some(k) = sub("ln", 8) {
        return Some(FLAG_NAMES.len() + 6 + k);
    }
    if let Some(k) = sub("fill", 8) {
        return Some(FLAG_NAMES.len() + 6 + 8 + k);
    }
    Some(match name {
        // Bits 48 and 49 were the retired legacy multiply precompile flags
        // and are intentionally left unassigned (no layout/wire change).
        "pmul8" => 50,
        #[cfg(any(feature = "p09_w8192", feature = "p09_w4096"))]
        "p09_mul_lo" => 51,
        #[cfg(any(feature = "p09_w8192", feature = "p09_w4096"))]
        "p09_mulw" => 52,
        #[cfg(any(feature = "p09_w8192", feature = "p09_w4096"))]
        "p09_diag8" => 53,
        #[cfg(any(feature = "p09_w8192", feature = "p09_w4096"))]
        "p09_bswap" => 54,
        #[cfg(any(feature = "p09_w8192", feature = "p09_w4096"))]
        "p09_mulhu" => 55,
        #[cfg(any(feature = "p09_w8192", feature = "p09_w4096"))]
        "p09_mulhsu" => 56,
        #[cfg(any(feature = "p09_w8192", feature = "p09_w4096"))]
        "p09_mulh" => 57,
        #[cfg(feature = "p10_w4096_direct")]
        "p10_prod" => 58,
        #[cfg(feature = "p10_w4096_direct")]
        "p10_mulw" => 59,
        #[cfg(feature = "p10_w4096_direct")]
        "p10_low_lh_pack" => 60,
        #[cfg(feature = "p10_w4096_direct")]
        "p10_low_hl_sum" => 61,
        _ => return None,
    })
}

/// The single-bit witnesses of the `fl` segment, in `FL_POS` order.
pub const FL_NAMES: [&str; 16] = [
    "cout", "cond", "p0", "p1", "p2", "p3", "p4", "p5", "u1", "u2", "rdslt", "eqres", "take", "tb",
    "th", "tw",
];

/// Bit position of a single-bit witness in `fl` (Python `FL_POS[name]`).
pub fn fl_pos(name: &str) -> Option<usize> {
    FL_NAMES.iter().position(|&n| n == name)
}

fn fp(name: &str) -> usize {
    flag_pos(name).expect("flag name")
}

fn flp(name: &str) -> usize {
    fl_pos(name).expect("fl name")
}

/// `(segments, used_bits, NW)`: the buddy allocation "sort by
/// descending size, then name, place consecutively"; all sizes are
/// powers of two, so alignment is automatic (spec 10.3).
fn layout_full(params: &Params) -> (Vec<Segment>, usize, usize) {
    let n = params.cycles();
    let size = |f: &FieldDef| {
        if is_instance_field(f.name) {
            f.width
        } else {
            f.width * n
        }
    };
    let mut order: Vec<&FieldDef> = FIELDS.iter().collect();
    order.sort_by(|a, b| size(b).cmp(&size(a)).then(a.name.cmp(b.name)));
    let mut out = Vec::with_capacity(FIELDS.len());
    let mut off = 0usize;
    for f in order {
        let sz = size(f);
        assert!(off.is_multiple_of(sz), "segment {} misaligned", f.name);
        out.push(Segment {
            name: f.name,
            log_size: sz.trailing_zeros() as usize,
            offset: off,
            kind: f.kind,
            owner: f.owner,
            width: f.width,
            consumers: f.consumers,
        });
        off += sz;
    }
    (out, off, off.next_power_of_two())
}

/// The segment layout for `params` (Python `layout`). The order is the
/// segment-id order of `keygen.py`'s `Derived` (it enters the `vk`).
pub fn layout(params: &Params) -> Vec<Segment> {
    layout_full(params).0
}

/// Columns actually covered by segments (Python `used_bits`).
pub fn used_bits(params: &Params) -> usize {
    layout_full(params).1
}

/// `NW = |w|` per SIMD instance, a power of two; `z` has `2·NW` entries
/// (Python `num_w_cols`).
pub fn num_w_cols(params: &Params) -> usize {
    layout_full(params).2
}

/// The segment named `name`, if it exists (Python `_seg`).
pub fn segment(params: &Params, name: &str) -> Option<Segment> {
    layout(params).into_iter().find(|s| s.name == name)
}

/// Column arithmetic over one instance's `w` (Python `_Cols`).
#[derive(Debug, Clone)]
pub struct Cols {
    params: Params,
    /// `NW = |w|`.
    pub nw: usize,
    /// `|z| = 2·NW`.
    pub nz: usize,
    /// Column of the constant `1` (equal to `nw`).
    pub one: usize,
    offsets: BTreeMap<&'static str, usize>,
}

impl Cols {
    pub fn new(params: &Params) -> Cols {
        let nw = num_w_cols(params);
        Cols {
            params: *params,
            nw,
            nz: 2 * nw,
            one: nw,
            offsets: layout(params).iter().map(|s| (s.name, s.offset)).collect(),
        }
    }

    /// The parameters these columns were built for.
    pub fn params(&self) -> &Params {
        &self.params
    }

    /// Start column of segment `field` inside `w`.
    ///
    /// # Panics
    /// On an unknown field name (Python raises `KeyError`).
    pub fn offset(&self, field: &str) -> usize {
        self.offsets[field]
    }

    /// Column of `field`'s bit `bit` in slot `slot` (slot-major:
    /// `offset + slot·width + bit`). For the per-instance state
    /// segments the slot is ignored.
    ///
    /// # Panics
    /// On an unknown field, an out-of-range bit, or (per-cycle fields)
    /// an out-of-range slot, matching Python's `assert`s.
    pub fn c(&self, field: &str, bit: usize, slot: usize) -> usize {
        let w = self::field(field).expect("field name").width;
        assert!(bit < w, "bit out of range for {field}");
        if is_instance_field(field) {
            return self.offsets[field] + bit;
        }
        assert!(slot < self.params.cycles(), "slot out of range");
        self.offsets[field] + slot * w + bit
    }
}

/// A sparse linear form: `{column: coefficient}` (zero entries absent).
pub type SparseRow = BTreeMap<usize, K>;

/// XOR `other` into `acc` (Python `_add` of two forms).
fn add_into(acc: &mut SparseRow, other: &SparseRow) {
    for (&c, &v) in other {
        let e = acc.entry(c).or_insert(K::ZERO);
        *e += v;
        if e.is_zero() {
            acc.remove(&c);
        }
    }
}

/// XOR of any number of sparse linear forms (Python `_add`).
fn add(forms: &[SparseRow]) -> SparseRow {
    let mut r = SparseRow::new();
    for f in forms {
        add_into(&mut r, f);
    }
    r
}

// ---------------------------------------------------------------------------
// 8x8 tile gadget network (pmul8): 64 partial products + 56 carry bits = 120
// witness bits in the pw64/pw32/pw16/pw8 reserve. Sum bits are XOR-linear;
// full-adder carry identity: (a+c)*(b+c) = carry + c for bit-valued forms.
// ---------------------------------------------------------------------------

/// A linear form over the 120 pmul8 witness bits (sorted XOR support).
#[derive(Clone, Debug, PartialEq, Eq)]
struct LinForm(Vec<usize>);

impl LinForm {
    fn one(i: usize) -> Self {
        LinForm(vec![i])
    }
    fn eval(&self, bits: &[bool; 120]) -> bool {
        self.0.iter().fold(false, |acc, &i| acc ^ bits[i])
    }
}

fn lin_xor(a: &LinForm, b: &LinForm) -> LinForm {
    let (mut i, mut j) = (0usize, 0usize);
    let mut out = Vec::with_capacity(a.0.len() + b.0.len());
    while i < a.0.len() && j < b.0.len() {
        match a.0[i].cmp(&b.0[j]) {
            std::cmp::Ordering::Less => {
                out.push(a.0[i]);
                i += 1;
            }
            std::cmp::Ordering::Greater => {
                out.push(b.0[j]);
                j += 1;
            }
            std::cmp::Ordering::Equal => {
                i += 1;
                j += 1;
            }
        }
    }
    out.extend_from_slice(&a.0[i..]);
    out.extend_from_slice(&b.0[j..]);
    LinForm(out)
}

fn lin_xor3(a: &LinForm, b: &LinForm, c: &LinForm) -> LinForm {
    lin_xor(&lin_xor(a, b), c)
}

#[derive(Clone, Debug)]
enum Mul8Adder {
    /// Full adder: inputs a,b,c and carry witness bit index.
    Fa(LinForm, LinForm, LinForm, usize),
    /// Half adder: inputs a,b and carry witness bit index.
    Ha(LinForm, LinForm, usize),
}

#[derive(Clone, Debug)]
struct Mul8Net {
    adders: Vec<Mul8Adder>,
    /// Product bits 0..16 as linear forms.
    product: Vec<LinForm>,
    /// Any final carry above bit 15 (must be zero).
    final_carry: Option<LinForm>,
}

/// Dadda/Wallace reduction of 8x8 partial products to 16 product bits.
/// Deterministic: also used by witness generation.
fn mul8_net() -> Mul8Net {
    let mut cols: Vec<Vec<LinForm>> = vec![Vec::new(); 20];
    for i in 0..8 {
        for j in 0..8 {
            cols[i + j].push(LinForm::one(i * 8 + j));
        }
    }
    let mut next = 64usize;
    let mut adders: Vec<Mul8Adder> = Vec::new();
    // Reduce every column to at most two tokens.
    loop {
        let maxc = cols.iter().map(|v| v.len()).max().unwrap_or(0);
        if maxc <= 2 {
            break;
        }
        let mut newc: Vec<Vec<LinForm>> = vec![Vec::new(); cols.len() + 2];
        for k in 0..cols.len() {
            let mut v = cols[k].clone();
            while v.len() >= 3 {
                let c = v.pop().unwrap();
                let b = v.pop().unwrap();
                let a = v.pop().unwrap();
                let carry = next;
                next += 1;
                let sum = lin_xor3(&a, &b, &c);
                adders.push(Mul8Adder::Fa(a, b, c, carry));
                newc[k].push(sum);
                newc[k + 1].push(LinForm::one(carry));
            }
            for x in v {
                newc[k].push(x);
            }
        }
        cols = newc;
    }
    // Final carry-propagate add across columns 0..16.
    let mut product: Vec<LinForm> = Vec::with_capacity(16);
    let mut carry: Option<LinForm> = None;
    for k in 0..16 {
        let mut inputs = cols.get(k).cloned().unwrap_or_default();
        if let Some(c) = carry.take() {
            inputs.push(c);
        }
        match inputs.len() {
            0 => product.push(LinForm(Vec::new())),
            1 => product.push(inputs.pop().unwrap()),
            2 => {
                let b = inputs.pop().unwrap();
                let a = inputs.pop().unwrap();
                let cv = next;
                next += 1;
                adders.push(Mul8Adder::Ha(a.clone(), b.clone(), cv));
                product.push(lin_xor(&a, &b));
                carry = Some(LinForm::one(cv));
            }
            3 => {
                let c = inputs.pop().unwrap();
                let b = inputs.pop().unwrap();
                let a = inputs.pop().unwrap();
                let cv = next;
                next += 1;
                adders.push(Mul8Adder::Fa(a.clone(), b.clone(), c.clone(), cv));
                product.push(lin_xor3(&a, &b, &c));
                carry = Some(LinForm::one(cv));
            }
            other => panic!("mul8 reduction: {other} inputs in a column"),
        }
    }
    assert!(next <= 120, "mul8 network needs {} witness bits", next);
    Mul8Net {
        adders,
        product,
        final_carry: carry,
    }
}

/// The 120 reserved witness bits for one cycle, from the low bytes of v1/v2.
pub fn mul8_witness(a: u64, b: u64) -> u128 {
    let net = mul8_net();
    let mut bits = [false; 120];
    for i in 0..8 {
        for j in 0..8 {
            bits[i * 8 + j] = ((a >> i) & 1 == 1) && ((b >> j) & 1 == 1);
        }
    }
    for ad in &net.adders {
        match ad {
            Mul8Adder::Fa(x, y, z, c) => {
                let (vx, vy, vz) = (x.eval(&bits), y.eval(&bits), z.eval(&bits));
                bits[*c] = (vx & vy) | (vx & vz) | (vy & vz);
            }
            Mul8Adder::Ha(x, y, c) => {
                bits[*c] = x.eval(&bits) & y.eval(&bits);
            }
        }
    }
    let mut out = 0u128;
    for (i, &b) in bits.iter().enumerate() {
        if b {
            out |= 1u128 << i;
        }
    }
    out
}

#[cfg(all(feature = "p09_w8192", not(feature = "p09_w8192_full")))]
mod p09_low {
    use std::sync::OnceLock;

    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct Form(pub Vec<usize>);

    fn xor2(a: &Form, b: &Form) -> Form {
        let (mut i, mut j) = (0usize, 0usize);
        let mut out = Vec::with_capacity(a.0.len() + b.0.len());
        while i < a.0.len() && j < b.0.len() {
            match a.0[i].cmp(&b.0[j]) {
                std::cmp::Ordering::Less => { out.push(a.0[i]); i += 1; }
                std::cmp::Ordering::Greater => { out.push(b.0[j]); j += 1; }
                std::cmp::Ordering::Equal => { i += 1; j += 1; }
            }
        }
        out.extend_from_slice(&a.0[i..]);
        out.extend_from_slice(&b.0[j..]);
        Form(out)
    }
    fn xor3(a: &Form, b: &Form, c: &Form) -> Form { xor2(&xor2(a, b), c) }
    fn xor_many(fs: &[Form]) -> Form {
        let mut out = Form(Vec::new());
        for f in fs { out = xor2(&out, f); }
        out
    }

    #[derive(Clone, Debug)]
    pub enum Adder {
        Fa(Form, Form, Form, usize),
        Ha(Form, Form, usize),
    }

    #[derive(Clone, Debug)]
    pub struct Net {
        pub partial_desc: Vec<(u8, u8, u8, u8)>,
        pub adders: Vec<Adder>,
        pub product: Vec<Form>,
        pub final_carry: Option<Form>,
        pub partial_bits: usize,
        pub pw_bits: usize,
        pub constraint_rows: usize,
    }

    pub fn net() -> &'static Net {
        static NET: OnceLock<Net> = OnceLock::new();
        NET.get_or_init(build)
    }

    fn build() -> Net {
        let mut cols: Vec<Vec<Form>> = vec![Vec::new(); 64];
        let mut partial_desc = Vec::new();
        let mut next = 0usize;
        for ai in 0..8u8 {
            for bj in 0..8u8 {
                for x in 0..8u8 {
                    for y in 0..8u8 {
                        let wt = 8 * usize::from(ai + bj) + usize::from(x + y);
                        if wt >= 64 { continue; }
                        cols[wt].push(Form(vec![next]));
                        partial_desc.push((ai, bj, x, y));
                        next += 1;
                    }
                }
            }
        }
        let partial_bits = next;
        let mut adders: Vec<Adder> = Vec::new();
        loop {
            let maxc = cols.iter().map(Vec::len).max().unwrap_or(0);
            if maxc <= 2 { break; }
            let mut new: Vec<Vec<Form>> = vec![Vec::new(); cols.len() + 2];
            for (col, forms) in cols.iter().enumerate() {
                let mut v = forms.clone();
                while v.len() >= 3 {
                    let c = v.pop().unwrap();
                    let b = v.pop().unwrap();
                    let a = v.pop().unwrap();
                    let sum = xor3(&a, &b, &c);
                    if col + 1 >= 64 {
                        // Carry out of bit 63 is discarded modulo 2^64.
                        new[col].push(sum);
                        continue;
                    }
                    let carry = next;
                    next += 1;
                    adders.push(Adder::Fa(a, b, c, carry));
                    new[col].push(sum);
                    new[col + 1].push(Form(vec![carry]));
                }
                for f in v { new[col].push(f); }
            }
            cols = new[..64].to_vec();
        }
        let mut product: Vec<Form> = Vec::with_capacity(64);
        let mut carry: Option<Form> = None;
        for k in 0..64usize {
            let mut inputs = if k < cols.len() { cols[k].clone() } else { Vec::new() };
            if let Some(c) = carry.take() { inputs.push(c); }
            if k == 63 {
                product.push(xor_many(&inputs));
                carry = None;
                continue;
            }
            match inputs.len() {
                0 => product.push(Form(Vec::new())),
                1 => product.push(inputs.pop().unwrap()),
                2 => {
                    let b = inputs.pop().unwrap();
                    let a = inputs.pop().unwrap();
                    let cv = next;
                    next += 1;
                    adders.push(Adder::Ha(a.clone(), b.clone(), cv));
                    product.push(xor2(&a, &b));
                    carry = Some(Form(vec![cv]));
                }
                3 => {
                    let c = inputs.pop().unwrap();
                    let b = inputs.pop().unwrap();
                    let a = inputs.pop().unwrap();
                    let cv = next;
                    next += 1;
                    adders.push(Adder::Fa(a.clone(), b.clone(), c.clone(), cv));
                    product.push(xor3(&a, &b, &c));
                    carry = Some(Form(vec![cv]));
                }
                other => panic!("p09 low64 final column {k} has {other} inputs"),
            }
        }
        assert_eq!(partial_bits, 2080);
        assert_eq!(next, 4033);
        assert_eq!(product.len(), 64);
        let constraint_rows = partial_bits + adders.len() + product.len();
        Net { partial_desc, adders, product, final_carry: carry, partial_bits, pw_bits: next, constraint_rows }
    }

    #[inline]
    fn get_bit(bits: &[u64], i: usize) -> bool { (bits[i >> 6] >> (i & 63)) & 1 == 1 }
    #[inline]
    fn set_bit(bits: &mut [u64], i: usize) {
        bits[i >> 6] |= 1u64 << (i & 63);
    }
    fn eval(f: &Form, bits: &[u64]) -> bool {
        let mut acc = false;
        for &i in &f.0 { acc ^= get_bit(bits, i); }
        acc
    }
    /// Compute the 4,033 probe pw witness bits (as 64 words covering the
    /// 4,096-bit `pw_x4096` field) for an unsigned low64 product.
    pub fn witness_words(a: u64, b: u64) -> Vec<u64> {
        let net = net();
        let mut bits = vec![0u64; 64];
        for (idx, &(ai, bj, x, y)) in net.partial_desc.iter().enumerate() {
            let av = (a >> (8 * usize::from(ai) + usize::from(x))) & 1;
            let bv = (b >> (8 * usize::from(bj) + usize::from(y))) & 1;
            if av & bv == 1 { set_bit(&mut bits, idx); }
        }
        for ad in &net.adders {
            match ad {
                Adder::Fa(fa, fb, fc, carry) => {
                    let x = eval(fa, &bits);
                    let y = eval(fb, &bits);
                    let z = eval(fc, &bits);
                    if (x & y) | (x & z) | (y & z) { set_bit(&mut bits, *carry); }
                }
                Adder::Ha(fa, fb, carry) => {
                    if eval(fa, &bits) & eval(fb, &bits) { set_bit(&mut bits, *carry); }
                }
            }
        }
        bits
    }
}

#[cfg(feature = "p09_w4096")]
mod p09_diag {
    use std::sync::OnceLock;

    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct Form(pub Vec<usize>);
    fn xor2(a: &Form, b: &Form) -> Form {
        let (mut i, mut j) = (0usize, 0usize);
        let mut out = Vec::with_capacity(a.0.len() + b.0.len());
        while i < a.0.len() && j < b.0.len() {
            match a.0[i].cmp(&b.0[j]) {
                std::cmp::Ordering::Less => { out.push(a.0[i]); i += 1; }
                std::cmp::Ordering::Greater => { out.push(b.0[j]); j += 1; }
                std::cmp::Ordering::Equal => { i += 1; j += 1; }
            }
        }
        out.extend_from_slice(&a.0[i..]);
        out.extend_from_slice(&b.0[j..]);
        Form(out)
    }
    fn xor3(a: &Form, b: &Form, c: &Form) -> Form { xor2(&xor2(a, b), c) }
    #[derive(Clone, Debug)]
    pub enum Adder {
        Fa(Form, Form, Form, usize),
        Ha(Form, Form, usize),
    }
    #[derive(Clone, Debug)]
    pub struct Net {
        pub partial: Vec<(u8, u8, u8)>, // (lane, i, j) in witness index order
        pub adders: Vec<Adder>,
        pub product: Vec<Form>,
        pub partial_bits: usize,
        pub pw_bits: usize,
        pub constraint_rows: usize,
    }
    pub fn net() -> &'static Net {
        static NET: OnceLock<Net> = OnceLock::new();
        NET.get_or_init(build)
    }
    fn build() -> Net {
        let mut cols: Vec<Vec<Form>> = vec![Vec::new(); 24];
        let mut partial = Vec::new();
        let mut next = 0usize;
        for lane in 0..8u8 {
            for i in 0..8u8 {
                for j in 0..8u8 {
                    let idx = next;
                    next += 1;
                    cols[usize::from(i + j)].push(Form(vec![idx]));
                    partial.push((lane, i, j));
                }
            }
        }
        let partial_bits = next;
        let mut adders: Vec<Adder> = Vec::new();
        loop {
            let maxc = cols.iter().map(Vec::len).max().unwrap_or(0);
            if maxc <= 2 { break; }
            let mut new: Vec<Vec<Form>> = vec![Vec::new(); cols.len() + 2];
            for (col, forms) in cols.iter().enumerate() {
                let mut v = forms.clone();
                while v.len() >= 3 {
                    let c = v.pop().unwrap();
                    let b = v.pop().unwrap();
                    let a = v.pop().unwrap();
                    let sum = xor3(&a, &b, &c);
                    let carry = next;
                    next += 1;
                    adders.push(Adder::Fa(a, b, c, carry));
                    new[col].push(sum);
                    new[col + 1].push(Form(vec![carry]));
                }
                for f in v { new[col].push(f); }
            }
            cols = new;
        }
        let mut product = Vec::with_capacity(19);
        let mut carry: Option<Form> = None;
        for k in 0..19usize {
            let mut inputs = if k < cols.len() { cols[k].clone() } else { Vec::new() };
            if let Some(c) = carry.take() { inputs.push(c); }
            match inputs.len() {
                0 => product.push(Form(Vec::new())),
                1 => product.push(inputs.pop().unwrap()),
                2 => {
                    let b = inputs.pop().unwrap(); let a = inputs.pop().unwrap();
                    let cv = next; next += 1;
                    adders.push(Adder::Ha(a.clone(), b.clone(), cv));
                    product.push(xor2(&a, &b));
                    carry = Some(Form(vec![cv]));
                }
                3 => {
                    let c = inputs.pop().unwrap(); let b = inputs.pop().unwrap(); let a = inputs.pop().unwrap();
                    let cv = next; next += 1;
                    adders.push(Adder::Fa(a.clone(), b.clone(), c.clone(), cv));
                    product.push(xor3(&a, &b, &c));
                    carry = Some(Form(vec![cv]));
                }
                other => panic!("p09 diag column {k} has {other} inputs"),
            }
        }
        assert_eq!(partial_bits, 512);
        assert_eq!(next, 1016);
        assert_eq!(product.len(), 19);
        assert!(carry.is_none(), "unexpected diag final carry");
        let constraint_rows = partial_bits + adders.len() + 19 + 45;
        Net { partial, adders, product, partial_bits, pw_bits: next, constraint_rows }
    }
    #[inline] fn get_bit(bits: &[u64], i: usize) -> bool { (bits[i >> 6] >> (i & 63)) & 1 == 1 }
    #[inline] fn set_bit(bits: &mut [u64], i: usize) { bits[i >> 6] |= 1u64 << (i & 63); }
    fn eval(f: &Form, bits: &[u64]) -> bool {
        let mut acc = false;
        for &i in &f.0 { acc ^= get_bit(bits, i); }
        acc
    }
    pub fn witness_words(a: u64, b: u64) -> Vec<u64> {
        let net = net();
        let mut bits = vec![0u64; 16];
        for (idx, &(lane, i, j)) in net.partial.iter().enumerate() {
            let av = (a >> (8 * usize::from(lane) + usize::from(i))) & 1;
            let bv = (b >> (8 * usize::from(lane) + usize::from(j))) & 1;
            if av & bv == 1 { set_bit(&mut bits, idx); }
        }
        for ad in &net.adders {
            match ad {
                Adder::Fa(fa, fb, fc, carry) => {
                    let x = eval(fa, &bits); let y = eval(fb, &bits); let z = eval(fc, &bits);
                    if (x & y) | (x & z) | (y & z) { set_bit(&mut bits, *carry); }
                }
                Adder::Ha(fa, fb, carry) => {
                    if eval(fa, &bits) & eval(fb, &bits) { set_bit(&mut bits, *carry); }
                }
            }
        }
        bits
    }
}

#[cfg(feature = "p09_w8192_full")]
mod p09_kara {
    //! P-09 W=8192 full-product Karatsuba network (base-18 schoolbook
    //! leaves) with direct signed-high correction. Every partial product and
    //! adder carry is a probe `pw` witness bit; linear forms may also refer to
    //! the two 64-bit inputs and the field constant one.
    use std::sync::OnceLock;

    const CONST: u32 = 128;
    const PW_BASE: u32 = 129;
    const BASE: usize = 18;
    const CAP: usize = 6136;

    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct Form(pub Vec<u32>);

    impl Form {
        fn empty() -> Form { Form(Vec::new()) }
        fn pw(idx: usize) -> Form { Form(vec![PW_BASE + idx as u32]) }
        fn input_v1(i: usize) -> Form { Form(vec![i as u32]) }
        fn input_v2(i: usize) -> Form { Form(vec![64 + i as u32]) }
        fn one() -> Form { Form(vec![CONST]) }
    }

    fn xor_form(a: &Form, b: &Form) -> Form {
        let (mut i, mut j) = (0usize, 0usize);
        let mut out = Vec::with_capacity(a.0.len() + b.0.len());
        while i < a.0.len() && j < b.0.len() {
            match a.0[i].cmp(&b.0[j]) {
                std::cmp::Ordering::Less => { out.push(a.0[i]); i += 1; }
                std::cmp::Ordering::Greater => { out.push(b.0[j]); j += 1; }
                std::cmp::Ordering::Equal => { i += 1; j += 1; }
            }
        }
        out.extend_from_slice(&a.0[i..]);
        out.extend_from_slice(&b.0[j..]);
        Form(out)
    }
    fn xor3(a: &Form, b: &Form, c: &Form) -> Form { xor_form(&xor_form(a, b), c) }
    fn invert(f: &Form) -> Form { xor_form(f, &Form::one()) }

    #[derive(Clone, Debug)]
    pub enum Con {
        And(Form, Form, usize),
        Fa(Form, Form, Form, usize),
        Ha(Form, Form, usize),
    }

    pub struct Net {
        pub cons: Vec<Con>,
        pub pw_bits: usize,
        pub product: Vec<Form>,
        pub high: Vec<Form>,
        pub high_hsu: Vec<Form>,
        pub high_h: Vec<Form>,
    }

    pub fn net() -> &'static Net {
        static NET: OnceLock<Net> = OnceLock::new();
        NET.get_or_init(build)
    }

    struct Builder {
        n: usize,
        cons: Vec<Con>,
    }

    impl Builder {
        fn new() -> Builder { Builder { n: 0, cons: Vec::new() } }

        fn and(&mut self, a: &Form, b: &Form) -> Form {
            if a.0.is_empty() || b.0.is_empty() { return Form::empty(); }
            if a == b { return a.clone(); }
            if a.0.contains(&CONST) || b.0.contains(&CONST) {
                panic!("p09 Karatsuba AND with constant form");
            }
            let idx = self.n;
            self.n += 1;
            self.cons.push(Con::And(a.clone(), b.clone(), idx));
            Form::pw(idx)
        }

        fn half(&mut self, a: &Form, b: &Form) -> (Form, Form) {
            let idx = self.n;
            self.n += 1;
            self.cons.push(Con::Ha(a.clone(), b.clone(), idx));
            (xor_form(a, b), Form::pw(idx))
        }

        fn full(&mut self, a: &Form, b: &Form, c: &Form) -> (Form, Form) {
            let idx = self.n;
            self.n += 1;
            self.cons.push(Con::Fa(a.clone(), b.clone(), c.clone(), idx));
            (xor3(a, b, c), Form::pw(idx))
        }

        fn reduce_cols(&mut self, mut cols: Vec<Vec<Form>>, width: usize) -> Vec<Form> {
            if cols.len() < width { cols.resize_with(width, Vec::new); }
            cols.truncate(width);
            loop {
                let maxc = cols.iter().map(Vec::len).max().unwrap_or(0);
                if maxc <= 2 { break; }
                let mut new_cols: Vec<Vec<Form>> = vec![Vec::new(); width];
                for k in 0..width {
                    let mut v = std::mem::take(&mut cols[k]);
                    while v.len() >= 3 {
                        let c = v.pop().unwrap();
                        let b = v.pop().unwrap();
                        let a = v.pop().unwrap();
                        let (sum, carry) = self.full(&a, &b, &c);
                        new_cols[k].push(sum);
                        if k + 1 < width { new_cols[k + 1].push(carry); }
                    }
                    new_cols[k].extend(v);
                }
                cols = new_cols;
            }
            let mut out = Vec::with_capacity(width);
            let mut carry: Option<Form> = None;
            for k in 0..width {
                let mut ins = std::mem::take(&mut cols[k]);
                if let Some(c) = carry.take() { ins.push(c); }
                match ins.len() {
                    0 => out.push(Form::empty()),
                    1 => out.push(ins.pop().unwrap()),
                    2 => {
                        let b = ins.pop().unwrap();
                        let a = ins.pop().unwrap();
                        let (s, c) = self.half(&a, &b);
                        out.push(s);
                        carry = Some(c);
                    }
                    3 => {
                        let c = ins.pop().unwrap();
                        let b = ins.pop().unwrap();
                        let a = ins.pop().unwrap();
                        let (s, cy) = self.full(&a, &b, &c);
                        out.push(s);
                        carry = Some(cy);
                    }
                    other => panic!("p09 Karatsuba column {k} has {other} tokens"),
                }
            }
            out
        }

        fn add_nums(&mut self, nums: &[Vec<Form>], width: usize) -> Vec<Form> {
            let mut cols: Vec<Vec<Form>> = vec![Vec::new(); width];
            for num in nums {
                for (k, f) in num.iter().enumerate() {
                    if k < width && !f.0.is_empty() { cols[k].push(f.clone()); }
                }
            }
            self.reduce_cols(cols, width)
        }

        fn schoolbook(&mut self, a: &[Form], b: &[Form]) -> Vec<Form> {
            let n = a.len();
            let m = b.len();
            let width = n + m;
            let mut cols: Vec<Vec<Form>> = vec![Vec::new(); width];
            for i in 0..n {
                for j in 0..m {
                    if !a[i].0.is_empty() && !b[j].0.is_empty() {
                        let p = self.and(&a[i], &b[j]);
                        cols[i + j].push(p);
                    }
                }
            }
            self.reduce_cols(cols, width)
        }

        fn karatsuba(&mut self, a: &[Form], b: &[Form]) -> Vec<Form> {
            let mut a = trim(a.to_vec());
            let mut b = trim(b.to_vec());
            if a.len().max(b.len()) <= BASE {
                return self.schoolbook(&a, &b);
            }
            let mut l = a.len().max(b.len());
            if l % 2 == 1 { l += 1; }
            a.resize(l, Form::empty());
            b.resize(l, Form::empty());
            let k = l / 2;
            let a0 = a[..k].to_vec();
            let a1 = a[k..].to_vec();
            let b0 = b[..k].to_vec();
            let b1 = b[k..].to_vec();
            let p0 = self.karatsuba(&a0, &b0);
            let p1 = self.karatsuba(&a1, &b1);
            let sa = self.add_nums(&[a0, a1], k + 1);
            let sb = self.add_nums(&[b0, b1], k + 1);
            let p2 = self.karatsuba(&sa, &sb);
            let width = 2 * l;
            let pad = |x: &[Form]| -> Vec<Form> {
                let mut v = x.to_vec();
                v.resize(width, Form::empty());
                v.truncate(width);
                v
            };
            let notp0: Vec<Form> = pad(&p0).iter().map(invert).collect();
            let notp1: Vec<Form> = pad(&p1).iter().map(invert).collect();
            let mut two = vec![Form::empty(); width];
            if width > 1 { two[1] = Form::one(); }
            let d = self.add_nums(&[pad(&p2), notp0, notp1, two], width);
            let mut shifted_d = vec![Form::empty(); width];
            if k < width {
                shifted_d[k..].clone_from_slice(&d[..width - k]);
            }
            let p1p = pad(&p1);
            let mut shifted_p1 = vec![Form::empty(); width];
            if 2 * k < width {
                shifted_p1[2 * k..].clone_from_slice(&p1p[..width - 2 * k]);
            }
            self.add_nums(&[pad(&p0), shifted_d, shifted_p1], width)
        }
    }

    fn trim(mut x: Vec<Form>) -> Vec<Form> {
        while x.len() > 1 && x.last().unwrap().0.is_empty() { x.pop(); }
        if x.is_empty() { x.push(Form::empty()); }
        x
    }

    fn neg_bits(bits: &[Form]) -> Vec<Form> {
        bits.iter().map(invert).collect()
    }

    fn build() -> Net {
        let mut b = Builder::new();
        let a: Vec<Form> = (0..64).map(Form::input_v1).collect();
        let bb: Vec<Form> = (0..64).map(Form::input_v2).collect();
        let product = b.karatsuba(&a, &bb);
        assert_eq!(product.len(), 128);
        let high = product[64..128].to_vec();
        let c1: Vec<Form> = (0..64).map(|j| b.and(&a[63], &bb[j])).collect();
        let c2: Vec<Form> = (0..64).map(|j| b.and(&bb[63], &a[j])).collect();
        let mut one_num = vec![Form::empty(); 64];
        one_num[0] = Form::one();
        let high_hsu = b.add_nums(&[high.clone(), neg_bits(&c1), one_num.clone()], 64);
        let high_h = b.add_nums(&[high_hsu.clone(), neg_bits(&c2), one_num], 64);
        assert!(b.n <= CAP, "p09 Karatsuba pw bits {} > {CAP}", b.n);
        Net {
            cons: b.cons,
            pw_bits: b.n,
            product,
            high,
            high_hsu,
            high_h,
        }
    }

    fn eval(f: &Form, a: u64, b: u64, bits: &[bool]) -> bool {
        let mut acc = false;
        for &tok in &f.0 {
            if tok < 64 {
                acc ^= ((a >> tok) & 1) == 1;
            } else if tok < 128 {
                acc ^= ((b >> (tok - 64)) & 1) == 1;
            } else if tok == CONST {
                acc ^= true;
            } else {
                acc ^= bits[(tok - PW_BASE) as usize];
            }
        }
        acc
    }

    /// Evaluate all probe pw witnesses for one row.
    pub fn witness_words(a: u64, b: u64) -> Vec<u64> {
        let net = net();
        let mut bits = vec![false; net.pw_bits];
        for con in &net.cons {
            match con {
                Con::And(x, y, out) => {
                    bits[*out] = eval(x, a, b, &bits) & eval(y, a, b, &bits);
                }
                Con::Fa(x, y, z, carry) => {
                    let vx = eval(x, a, b, &bits);
                    let vy = eval(y, a, b, &bits);
                    let vz = eval(z, a, b, &bits);
                    bits[*carry] = (vx & vy) | (vx & vz) | (vy & vz);
                }
                Con::Ha(x, y, carry) => {
                    bits[*carry] = eval(x, a, b, &bits) & eval(y, a, b, &bits);
                }
            }
        }
        let mut words = vec![0u64; 96]; // 6,144 logical pw bits cover the 6,136-bit fill
        for (i, &v) in bits.iter().enumerate() {
            if v { words[i >> 6] |= 1u64 << (i & 63); }
        }
        words
    }
}

#[cfg(feature = "p10_w4096_direct")]
mod p10_gadget {
    //! P-10 probe W=4096 direct multi-slot gadget: one fixed selected-half
    //! 32x32 Karatsuba product network plus 64 selector-mux witnesses and a
    //! 32-bit modular adder. Bit i of row `imm` selects high32 of v1 (i=0)
    //! and high32 of v2 (i=1) for the 32-bit product operands.
    use std::sync::OnceLock;

    const CONST: u32 = 128;
    const PW_BASE: u32 = 129;
    const BASE: usize = 18;
    const CAP: usize = 2048;

    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct Form(pub Vec<u32>);
    impl Form {
        fn empty() -> Form { Form(Vec::new()) }
        fn pw(idx: usize) -> Form { Form(vec![PW_BASE + idx as u32]) }
        fn one() -> Form { Form(vec![CONST]) }
    }
    fn xor_form(a: &Form, b: &Form) -> Form {
        let (mut i, mut j) = (0usize, 0usize);
        let mut out = Vec::with_capacity(a.0.len() + b.0.len());
        while i < a.0.len() && j < b.0.len() {
            match a.0[i].cmp(&b.0[j]) {
                std::cmp::Ordering::Less => { out.push(a.0[i]); i += 1; }
                std::cmp::Ordering::Greater => { out.push(b.0[j]); j += 1; }
                std::cmp::Ordering::Equal => { i += 1; j += 1; }
            }
        }
        out.extend_from_slice(&a.0[i..]);
        out.extend_from_slice(&b.0[j..]);
        Form(out)
    }
    fn xor3(a: &Form, b: &Form, c: &Form) -> Form { xor_form(&xor_form(a, b), c) }
    fn invert(f: &Form) -> Form { xor_form(f, &Form::one()) }

    #[derive(Clone, Debug)]
    pub enum Con {
        MuxA(usize),
        MuxB(usize),
        And(Form, Form, usize),
        Fa(Form, Form, Form, usize),
        Ha(Form, Form, usize),
    }

    pub struct Net {
        pub cons: Vec<Con>,
        pub product: Vec<Form>,
        pub sum: Vec<Form>,
        pub pw_bits: usize,
    }
    pub fn net() -> &'static Net {
        static NET: OnceLock<Net> = OnceLock::new();
        NET.get_or_init(build)
    }

    struct Builder { n: usize, cons: Vec<Con> }
    impl Builder {
        fn new() -> Builder { Builder { n: 0, cons: Vec::new() } }
        fn and(&mut self, a: &Form, b: &Form) -> Form {
            if a.0.is_empty() || b.0.is_empty() { return Form::empty(); }
            if a == b { return a.clone(); }
            if a.0.contains(&CONST) || b.0.contains(&CONST) {
                panic!("p10 AND with constant form");
            }
            let idx = self.n; self.n += 1;
            self.cons.push(Con::And(a.clone(), b.clone(), idx));
            Form::pw(idx)
        }
        fn half(&mut self, a: &Form, b: &Form) -> (Form, Form) {
            let idx = self.n; self.n += 1;
            self.cons.push(Con::Ha(a.clone(), b.clone(), idx));
            (xor_form(a, b), Form::pw(idx))
        }
        fn full(&mut self, a: &Form, b: &Form, c: &Form) -> (Form, Form) {
            let idx = self.n; self.n += 1;
            self.cons.push(Con::Fa(a.clone(), b.clone(), c.clone(), idx));
            (xor3(a, b, c), Form::pw(idx))
        }
        fn reduce_cols(&mut self, mut cols: Vec<Vec<Form>>, width: usize) -> Vec<Form> {
            if cols.len() < width { cols.resize_with(width, Vec::new); }
            cols.truncate(width);
            loop {
                let maxc = cols.iter().map(Vec::len).max().unwrap_or(0);
                if maxc <= 2 { break; }
                let mut new_cols: Vec<Vec<Form>> = vec![Vec::new(); width];
                for k in 0..width {
                    let mut v = std::mem::take(&mut cols[k]);
                    while v.len() >= 3 {
                        let c = v.pop().unwrap();
                        let b = v.pop().unwrap();
                        let a = v.pop().unwrap();
                        let (sum, carry) = self.full(&a, &b, &c);
                        new_cols[k].push(sum);
                        if k + 1 < width { new_cols[k + 1].push(carry); }
                    }
                    new_cols[k].extend(v);
                }
                cols = new_cols;
            }
            let mut out = Vec::with_capacity(width);
            let mut carry: Option<Form> = None;
            for k in 0..width {
                let mut ins = std::mem::take(&mut cols[k]);
                if let Some(c) = carry.take() { ins.push(c); }
                match ins.len() {
                    0 => out.push(Form::empty()),
                    1 => out.push(ins.pop().unwrap()),
                    2 => {
                        let b = ins.pop().unwrap(); let a = ins.pop().unwrap();
                        let (s, c) = self.half(&a, &b);
                        out.push(s); carry = Some(c);
                    }
                    3 => {
                        let c = ins.pop().unwrap(); let b = ins.pop().unwrap(); let a = ins.pop().unwrap();
                        let (s, cy) = self.full(&a, &b, &c);
                        out.push(s); carry = Some(cy);
                    }
                    other => panic!("p10 column {k} has {other} tokens"),
                }
            }
            out
        }
        fn add_nums(&mut self, nums: &[Vec<Form>], width: usize) -> Vec<Form> {
            let mut cols: Vec<Vec<Form>> = vec![Vec::new(); width];
            for num in nums {
                for (k, f) in num.iter().enumerate() {
                    if k < width && !f.0.is_empty() { cols[k].push(f.clone()); }
                }
            }
            self.reduce_cols(cols, width)
        }
        fn schoolbook(&mut self, a: &[Form], b: &[Form]) -> Vec<Form> {
            let n = a.len(); let m = b.len(); let width = n + m;
            let mut cols: Vec<Vec<Form>> = vec![Vec::new(); width];
            for i in 0..n {
                for j in 0..m {
                    if !a[i].0.is_empty() && !b[j].0.is_empty() {
                        let p = self.and(&a[i], &b[j]);
                        cols[i + j].push(p);
                    }
                }
            }
            self.reduce_cols(cols, width)
        }
        fn karatsuba(&mut self, a: &[Form], b: &[Form]) -> Vec<Form> {
            let trim = |x: &[Form]| -> Vec<Form> {
                let mut v = x.to_vec();
                while v.len() > 1 && v.last().unwrap().0.is_empty() { v.pop(); }
                if v.is_empty() { v.push(Form::empty()); }
                v
            };
            let mut a = trim(a); let mut b = trim(b);
            if a.len().max(b.len()) <= BASE { return self.schoolbook(&a, &b); }
            let mut l = a.len().max(b.len());
            if l % 2 == 1 { l += 1; }
            a.resize(l, Form::empty()); b.resize(l, Form::empty());
            let k = l / 2;
            let a0 = a[..k].to_vec(); let a1 = a[k..].to_vec();
            let b0 = b[..k].to_vec(); let b1 = b[k..].to_vec();
            let p0 = self.karatsuba(&a0, &b0);
            let p1 = self.karatsuba(&a1, &b1);
            let sa = self.add_nums(&[a0, a1], k + 1);
            let sb = self.add_nums(&[b0, b1], k + 1);
            let p2 = self.karatsuba(&sa, &sb);
            let width = 2 * l;
            let pad = |x: &[Form]| -> Vec<Form> {
                let mut v = x.to_vec();
                v.resize(width, Form::empty()); v.truncate(width); v
            };
            let notp0: Vec<Form> = pad(&p0).iter().map(invert).collect();
            let notp1: Vec<Form> = pad(&p1).iter().map(invert).collect();
            let mut two = vec![Form::empty(); width];
            if width > 1 { two[1] = Form::one(); }
            let d = self.add_nums(&[pad(&p2), notp0, notp1, two], width);
            let mut shifted_d = vec![Form::empty(); width];
            if k < width { shifted_d[k..].clone_from_slice(&d[..width - k]); }
            let p1p = pad(&p1);
            let mut shifted_p1 = vec![Form::empty(); width];
            if 2 * k < width { shifted_p1[2 * k..].clone_from_slice(&p1p[..width - 2 * k]); }
            self.add_nums(&[pad(&p0), shifted_d, shifted_p1], width)
        }
        fn add32_mod(&mut self, a: &[Form], b: &[Form]) -> Vec<Form> {
            assert_eq!(a.len(), 32); assert_eq!(b.len(), 32);
            let mut out = Vec::with_capacity(32);
            let (s0, mut carry) = self.half(&a[0], &b[0]);
            out.push(s0);
            for k in 1..31 {
                let (s, c) = self.full(&a[k], &b[k], &carry);
                out.push(s); carry = c;
            }
            // Bit 31 discards the carry out of the 32-bit sum.
            out.push(xor3(&a[31], &b[31], &carry));
            out
        }
    }

    fn build() -> Net {
        let mut b = Builder::new();
        // Mux witness allocation 0..64.
        for i in 0..32 { b.n += 1; b.cons.push(Con::MuxA(i)); }
        for j in 0..32 { b.n += 1; b.cons.push(Con::MuxB(j)); }
        // Selected 32-bit operand forms: low bit XOR mux diff.
        let a: Vec<Form> = (0..32).map(|i| Form(vec![i as u32, PW_BASE + i as u32])).collect();
        let bb: Vec<Form> = (0..32).map(|j| Form(vec![64 + j as u32, PW_BASE + 32 + j as u32])).collect();
        let product = b.karatsuba(&a, &bb);
        assert_eq!(product.len(), 64);
        let v1_low: Vec<Form> = (0..32).map(|i| Form(vec![i as u32])).collect();
        let sum = b.add32_mod(&product[..32], &v1_low);
        assert!(b.n <= CAP, "p10 gadget pw bits {} > {CAP}", b.n);
        Net { cons: b.cons, product, sum, pw_bits: b.n }
    }

    fn eval(f: &Form, a: u64, b: u64, bits: &[bool]) -> bool {
        let mut acc = false;
        for &tok in &f.0 {
            if tok < 64 { acc ^= ((a >> tok) & 1) == 1; }
            else if tok < 128 { acc ^= ((b >> (tok - 64)) & 1) == 1; }
            else if tok == CONST { acc ^= true; }
            else { acc ^= bits[(tok - PW_BASE) as usize]; }
        }
        acc
    }

    pub fn witness_words(a: u64, b: u64, imm: u64) -> Vec<u64> {
        let net = net();
        let mut bits = vec![false; net.pw_bits];
        let sel_a = (imm & 1) != 0;
        let sel_b = (imm & 2) != 0;
        for con in &net.cons {
            match con {
                Con::MuxA(i) => {
                    let diff = ((a >> i) & 1) ^ ((a >> (i + 32)) & 1) == 1;
                    bits[*i] = sel_a & diff;
                }
                Con::MuxB(j) => {
                    let diff = ((b >> j) & 1) ^ ((b >> (j + 32)) & 1) == 1;
                    bits[32 + *j] = sel_b & diff;
                }
                Con::And(x, y, out) => {
                    bits[*out] = eval(x, a, b, &bits) & eval(y, a, b, &bits);
                }
                Con::Fa(x, y, z, carry) => {
                    let vx = eval(x, a, b, &bits);
                    let vy = eval(y, a, b, &bits);
                    let vz = eval(z, a, b, &bits);
                    bits[*carry] = (vx & vy) | (vx & vz) | (vy & vz);
                }
                Con::Ha(x, y, carry) => {
                    bits[*carry] = eval(x, a, b, &bits) & eval(y, a, b, &bits);
                }
            }
        }
        let mut words = vec![0u64; 32]; // 2,048 bits
        for (i, &v) in bits.iter().enumerate() {
            if v { words[i >> 6] |= 1u64 << (i & 63); }
        }
        words
    }
}

// ---------------------------------------------------------------------------
// Constraint construction
// ---------------------------------------------------------------------------

/// One base R1CS structure under construction: the three sparse
/// matrices as row lists, plus a tag per row (Python `Structure`).
/// Rows are unpadded; padding to `2^rho` happens in
/// [`Structure::to_r1cs`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Structure {
    /// `"B"` for `s_1`, `"K"` for `s_2`.
    pub name: &'static str,
    pub a: Vec<SparseRow>,
    pub b: Vec<SparseRow>,
    pub c: Vec<SparseRow>,
    pub tags: Vec<&'static str>,
}

impl Structure {
    fn new(name: &'static str) -> Structure {
        Structure {
            name,
            a: Vec::new(),
            b: Vec::new(),
            c: Vec::new(),
            tags: Vec::new(),
        }
    }

    fn push(&mut self, a: SparseRow, b: SparseRow, c: SparseRow, tag: &'static str) {
        self.a.push(a);
        self.b.push(b);
        self.c.push(c);
        self.tags.push(tag);
    }

    /// Number of (unpadded) rows (Python `len(structure)`).
    pub fn len(&self) -> usize {
        self.a.len()
    }

    /// Whether the structure has no rows.
    pub fn is_empty(&self) -> bool {
        self.a.is_empty()
    }

    /// Total non-zero entries over `A`, `B`, `C`.
    pub fn nnz(&self) -> usize {
        [&self.a, &self.b, &self.c]
            .iter()
            .flat_map(|m| m.iter())
            .map(SparseRow::len)
            .sum()
    }

    /// Convert to an `om-spartan` [`R1CS`] padded to `2^rho × 2^nu`
    /// (the `keygen.py` `_matrix` conversion).
    ///
    /// # Panics
    /// If a row or column exceeds `(rho, nu)`, or a `B`-relation entry
    /// is not 0/1.
    pub fn to_r1cs(&self, field: RelationField, rho: usize, nu: usize) -> R1CS {
        let mat = |rows: &[SparseRow]| {
            SparseMatrix::new(
                rho,
                nu,
                rows.iter()
                    .enumerate()
                    .flat_map(|(r, row)| row.iter().map(move |(&c, &v)| ((r, c), v))),
            )
        };
        R1CS::new(field, rho, nu, mat(&self.a), mat(&self.b), mat(&self.c))
    }
}

/// The pair `(s_1, s_2)` as `om-spartan` relations sharing
/// `(rho, nu)`, derived as `keygen.py`'s `Derived` does:
/// `nu = log2(2·NW)`, `rho = ceil(log2(max(len(s_1), len(s_2))))`.
pub fn relations(params: &Params) -> (R1CS, R1CS) {
    let b = build(params);
    let nu = (2 * num_w_cols(params)).trailing_zeros() as usize;
    let max_rows = b.s1.len().max(b.s2.len());
    let rho = (usize::BITS - (max_rows - 1).leading_zeros()) as usize;
    (
        b.s1.to_r1cs(RelationField::B, rho, nu),
        b.s2.to_r1cs(RelationField::K, rho, nu),
    )
}

fn one(c: usize) -> SparseRow {
    SparseRow::from([(c, K::ONE)])
}

/// Row-builder state: column helpers mirroring the closures of
/// Python `_build`.
struct B<'a> {
    cc: &'a Cols,
}

impl B<'_> {
    /// ROM flag column (virtual segment `rf`).
    fn f(&self, name: &str, t: usize) -> SparseRow {
        one(self.cc.c("rf", fp(name), t))
    }
    fn fl(&self, name: &str, t: usize) -> SparseRow {
        one(self.cc.c("fl", flp(name), t))
    }
    fn bitf(&self, field: &str, i: usize, t: usize) -> SparseRow {
        one(self.cc.c(field, i, t))
    }
    /// Linear form of reserved pmul8 witness bit `idx` (0..120).
    fn pw(&self, idx: usize, t: usize) -> SparseRow {
        if idx < 64 {
            self.bitf("pw64", idx, t)
        } else if idx < 96 {
            self.bitf("pw32", idx - 64, t)
        } else if idx < 112 {
            self.bitf("pw16", idx - 96, t)
        } else {
            assert!(idx < 120);
            self.bitf("pw8", idx - 112, t)
        }
    }
    #[cfg(all(feature = "p09_w8192", not(feature = "p09_w8192_full")))]
    fn ppw(&self, idx: usize, t: usize) -> SparseRow {
        assert!(idx < 4033, "P-09 low64 pw index {idx}");
        self.bitf("pw_x4096", idx, t)
    }
    #[cfg(feature = "p09_w4096")]
    fn ppw(&self, idx: usize, t: usize) -> SparseRow {
        assert!(idx < 1016, "P-09 diag pw index {idx}");
        self.bitf("pw_x2048", idx, t)
    }
    #[cfg(feature = "p09_w8192_full")]
    fn ppw_full(&self, idx: usize, t: usize) -> SparseRow {
        let (field, bit) = if idx < 4096 { ("pw_x4096", idx) }
            else if idx < 5120 { ("pw_x1024", idx - 4096) }
            else if idx < 5632 { ("pw_x512", idx - 5120) }
            else if idx < 5888 { ("pw_x256", idx - 5632) }
            else if idx < 6016 { ("pw_x128", idx - 5888) }
            else if idx < 6080 { ("pw_x64", idx - 6016) }
            else if idx < 6112 { ("pw_x32", idx - 6080) }
            else if idx < 6128 { ("pw_x16", idx - 6112) }
            else if idx < 6136 { ("pw_x8", idx - 6128) }
            else { panic!("P-09 full pw index {idx} exceeds 6,136-bit fill"); };
        self.bitf(field, bit, t)
    }
    #[cfg(feature = "p10_w4096_direct")]
    fn ppw10(&self, idx: usize, t: usize) -> SparseRow {
        assert!(idx < 2048, "P-10 pw index {idx}");
        self.bitf("pw_x2048", idx, t)
    }
    #[cfg(feature = "p10_w4096_direct")]
    fn p10form(&self, f: &p10_gadget::Form, t: usize) -> SparseRow {
        let mut out = SparseRow::new();
        for &tok in &f.0 {
            if tok < 64 { add_into(&mut out, &self.bitf("v1", tok as usize, t)); }
            else if tok < 128 { add_into(&mut out, &self.bitf("v2", (tok - 64) as usize, t)); }
            else if tok == 128 { add_into(&mut out, &one(self.cc.one)); }
            else { add_into(&mut out, &self.ppw10((tok - 129) as usize, t)); }
        }
        out
    }
    #[cfg(feature = "p09_w8192_full")]
    fn kform(&self, f: &p09_kara::Form, t: usize) -> SparseRow {
        let mut out = SparseRow::new();
        for &tok in &f.0 {
            if tok < 64 {
                add_into(&mut out, &self.bitf("v1", tok as usize, t));
            } else if tok < 128 {
                add_into(&mut out, &self.bitf("v2", (tok - 64) as usize, t));
            } else if tok == 128 {
                add_into(&mut out, &one(self.cc.one));
            } else {
                add_into(&mut out, &self.ppw_full((tok - 129) as usize, t));
            }
        }
        out
    }
    /// `i`-th adder sum bit (a linear form).
    fn s(&self, i: usize, t: usize) -> SparseRow {
        add(&[
            self.bitf("v1", i, t),
            self.bitf("Bop", i, t),
            self.f("sub", t),
            self.bitf("cin", i, t),
        ])
    }
    /// Packed word `Σ_j β_{pos(j)} · col(field, src(j))` over `js`
    /// (Python `P` with identity `pos`/`src`).
    fn p(&self, field: &str, t: usize, js: impl IntoIterator<Item = usize>) -> SparseRow {
        self.px(field, t, js, |j| j, |j| j)
    }
    fn px(
        &self,
        field: &str,
        t: usize,
        js: impl IntoIterator<Item = usize>,
        pos: impl Fn(usize) -> usize,
        src: impl Fn(usize) -> usize,
    ) -> SparseRow {
        let mut d = SparseRow::new();
        for j in js {
            add_into(
                &mut d,
                &SparseRow::from([(self.cc.c(field, src(j), t), K::from_u128(1u128 << pos(j)))]),
            );
        }
        d
    }
    /// Packed word of linear forms: `Σ_j β_j · fn_(j)` (Python `PF`).
    fn pf(
        &self,
        js: impl IntoIterator<Item = usize>,
        mut fn_: impl FnMut(usize) -> SparseRow,
    ) -> SparseRow {
        let mut d = SparseRow::new();
        for j in js {
            for (c, v) in fn_(j) {
                add_into(
                    &mut d,
                    &SparseRow::from([(c, K::from_u128(1u128 << j) * v)]),
                );
            }
        }
        d
    }
}

/// Everything `_build` produces (Python `_built`): columns and both
/// structures.
#[derive(Debug, Clone)]
pub struct Built {
    pub cols: Cols,
    /// `s_1`, the B relation.
    pub s1: Structure,
    /// `s_2`, the K relation.
    pub s2: Structure,
}

/// Build both relations and the column map (Python `_build`/`_built`;
/// uncached — the structures are small).
///
/// # Panics
/// If `ram_log_words` is outside `3..=28` (Python `assert`).
pub fn build(params: &Params) -> Built {
    let cc = Cols::new(params);
    let a_words = params.ram_log_words as usize;
    assert!((3..=28).contains(&a_words), "A must satisfy 3 <= A <= 28");
    let mut s1 = Structure::new("B");
    let mut s2 = Structure::new("K");
    let one_form = one(cc.one);
    let h = B { cc: &cc };
    let n = params.cycles();

    for t in 0..n {
        let last = t == n - 1;
        // ---------------- B relation ----------------
        for i in 0..64 {
            let cout = if i < 63 {
                h.bitf("cin", i + 1, t)
            } else {
                h.fl("cout", t)
            };
            s1.push(
                add(&[h.bitf("v1", i, t), h.bitf("cin", i, t)]),
                add(&[h.bitf("Bop", i, t), h.f("sub", t), h.bitf("cin", i, t)]),
                add(&[cout, h.bitf("cin", i, t)]),
                "adder-carry",
            );
        }
        // carry-out of bit 63 is c_64 = fl.cout; cin has 64 entries c_0..c_63
        s1.push(
            one_form.clone(),
            add(&[h.bitf("cin", 0, t), h.f("sub", t)]),
            SparseRow::new(),
            "cin0",
        );
        for i in 0..3 {
            s1.push(
                one_form.clone(),
                add(&[h.bitf("off", i, t), h.s(i, t)]),
                SparseRow::new(),
                "off",
            );
        }
        for i in 0..64 {
            s1.push(
                h.bitf("v1", i, t),
                h.bitf("Bop", i, t),
                h.bitf("AND", i, t),
                "and",
            );
        }
        for i in 1..64 {
            let prev = if i == 1 {
                h.s(0, t)
            } else {
                h.bitf("nw", i - 1, t)
            };
            let si = h.s(i, t);
            s1.push(
                si.clone(),
                prev.clone(),
                add(&[h.bitf("nw", i, t), si, prev]),
                "zero-chain",
            );
        }
        for k in 0..6 {
            s1.push(
                h.f(&format!("bsel{k}"), t),
                h.bitf("v2", k, t),
                h.fl(&format!("p{k}"), t),
                "shift-bit",
            );
        }
        let mut cond_form = vec![h.fl("cond", t), h.f("sh_imm", t)];
        for k in 0..6 {
            cond_form.push(h.fl(&format!("p{k}"), t));
        }
        s1.push(one_form.clone(), add(&cond_form), SparseRow::new(), "cond");
        s1.push(
            h.f("f_cmp", t),
            add(&[one_form.clone(), h.fl("cout", t)]),
            h.fl("u1", t),
            "cmp-u1",
        );
        s1.push(
            h.f("f_lts", t),
            add(&[h.bitf("v1", 63, t), h.bitf("Bop", 63, t)]),
            h.fl("u2", t),
            "cmp-u2",
        );
        s1.push(
            h.f("g_slt", t),
            add(&[h.fl("u1", t), h.fl("u2", t)]),
            h.fl("rdslt", t),
            "slt-bit",
        );
        s1.push(
            h.f("f_eq", t),
            add(&[one_form.clone(), h.bitf("nw", 63, t)]),
            h.fl("eqres", t),
            "eq",
        );
        s1.push(
            h.f("br", t),
            add(&[
                h.fl("u1", t),
                h.fl("u2", t),
                h.fl("eqres", t),
                h.f("inv", t),
            ]),
            h.fl("take", t),
            "take",
        );
        for (nm, fg, bi) in [("tb", "ldsb", 7), ("th", "ldsh", 15), ("tw", "ldsw", 31)] {
            s1.push(h.f(fg, t), h.bitf("x3", bi, t), h.fl(nm, t), "load-sign");
        }
        s1.push(h.f("trap", t), one_form.clone(), SparseRow::new(), "trap");
        for (i, fg) in ["a_h", "a_w", "a_d"].iter().enumerate() {
            s1.push(h.f(fg, t), h.s(i, t), SparseRow::new(), "align");
        }
        if !last {
            s1.push(
                h.f("jalr", t),
                add(&[one_form.clone(), h.f("head", t + 1)]),
                SparseRow::new(),
                "jalr-head",
            );
        } else {
            s1.push(
                one_form.clone(),
                add(&[one(cc.c("S_out", ST_JF, 0)), h.f("jalr", t)]),
                SparseRow::new(),
                "jf-out",
            );
            s1.push(
                one_form.clone(),
                add(&[one(cc.c("S_out", ST_HALT, 0)), h.f("halted", t)]),
                SparseRow::new(),
                "halted-out",
            );
        }
        if t == 0 {
            s1.push(
                one(cc.c("S_in", ST_JF, 0)),
                add(&[one_form.clone(), h.f("head", 0)]),
                SparseRow::new(),
                "jf-in-head",
            );
        }

        // ---------------- K relation ----------------
        s2.push(
            h.f("b_imm", t),
            add(&[h.p("imm", t, 0..64), h.p("v2", t, 0..64)]),
            add(&[h.p("Bop", t, 0..64), h.p("v2", t, 0..64)]),
            "bop-mux",
        );
        let s31 = h.s(31, t);
        s2.push(
            h.f("w", t),
            add(&[h.pf(32..64, |j| h.s(j, t)), h.pf(32..64, |_| s31.clone())]),
            h.px("Dw", t, 0..32, |j| j + 32, |j| j),
            "dw",
        );
        let sp = add(&[
            h.pf(0..64, |j| h.s(j, t)),
            h.px("Dw", t, 0..32, |j| j + 32, |j| j),
        ]);
        let x = h.pf(0..64, |j| add(&[h.bitf("v1", j, t), h.bitf("Bop", j, t)]));
        s2.push(h.f("c_add", t), sp.clone(), h.p("T0", t, 0..64), "T0");
        s2.push(
            h.f("e", t),
            x,
            add(&[h.p("T1", t, 0..64), h.p("T0", t, 0..64)]),
            "T1",
        );
        s2.push(
            h.f("g", t),
            h.p("AND", t, 0..64),
            add(&[h.p("T2", t, 0..64), h.p("T1", t, 0..64)]),
            "T2",
        );
        s2.push(
            h.fl("cond", t),
            add(&[sp.clone(), h.p("Y", t, 0..64)]),
            h.p("Gs", t, 0..64),
            "Gs",
        );
        #[allow(unused_mut)]
        let mut special_gate = vec![one_form.clone(), h.f("pmul8", t)];
        #[cfg(feature = "p09_w8192")]
        {
            special_gate.push(h.f("p09_mul_lo", t));
            special_gate.push(h.f("p09_mulw", t));
        }
        #[cfg(feature = "p09_w4096")]
        {
            special_gate.push(h.f("p09_diag8", t));
            special_gate.push(h.f("p09_bswap", t));
        }
        #[cfg(feature = "p09_w8192_full")]
        {
            special_gate.push(h.f("p09_mulhu", t));
            special_gate.push(h.f("p09_mulhsu", t));
            special_gate.push(h.f("p09_mulh", t));
        }
        #[cfg(feature = "p10_w4096_direct")]
        {
            special_gate.push(h.f("p10_prod", t));
            special_gate.push(h.f("p10_mulw", t));
            special_gate.push(h.f("p10_low_lh_pack", t));
            special_gate.push(h.f("p10_low_hl_sum", t));
        }
        s2.push(
            add(&special_gate),
            add(&[
                h.p("rdv", t, 0..64),
                h.p("T2", t, 0..64),
                h.p("Gs", t, 0..64),
                h.p("L", t, 0..64),
                SparseRow::from([(cc.c("fl", flp("rdslt"), t), K::ONE)]),
                h.p("kc", t, 0..64),
            ]),
            SparseRow::new(),
            "rd-val",
        );
        s2.push(
            one_form.clone(),
            add(&[h.p("shsrc", t, 0..64), h.p("v1", t, 0..64)]),
            SparseRow::new(),
            "shsrc-copy",
        );
        s2.push(
            one_form.clone(),
            add(&[h.p("stc", t, 0..64), h.p("rw", t, 0..64)]),
            SparseRow::new(),
            "st-old-copy",
        );
        s2.push(
            one_form.clone(),
            add(&[
                h.px("stc", t, 0..64, |j| j, |j| 64 + j),
                h.p("v2", t, 0..64),
            ]),
            SparseRow::new(),
            "st-src-copy",
        );
        let mut prevx = "rw";
        for (st, sh) in [8usize, 16, 32].into_iter().enumerate() {
            let xs: &'static str = ["x1", "x2", "x3"][st];
            s2.push(
                h.bitf("off", st, t),
                add(&[
                    h.px(prevx, t, 0..64 - sh, |j| j, |j| j + sh),
                    h.p(prevx, t, 0..64),
                ]),
                add(&[h.p(xs, t, 0..64), h.p(prevx, t, 0..64)]),
                "load-barrel",
            );
            prevx = xs;
        }
        for ln in 0..8 {
            let lane = 8 * ln..8 * ln + 8;
            s2.push(
                h.f(&format!("ln{ln}"), t),
                h.p("x3", t, lane.clone()),
                h.p("m", t, lane),
                "load-lane",
            );
        }
        let mut fillw = SparseRow::new();
        for ln in 0..8 {
            add_into(
                &mut fillw,
                &SparseRow::from([(
                    cc.c("rf", fp(&format!("fill{ln}")), t),
                    K::from_u128(0xFFu128 << (8 * ln)),
                )]),
            );
        }
        s2.push(
            add(&[h.fl("tb", t), h.fl("th", t), h.fl("tw", t)]),
            fillw,
            add(&[h.p("L", t, 0..64), h.p("m", t, 0..64)]),
            "load-sign-fill",
        );
        s2.push(
            h.f("mem", t),
            h.pf(0..a_words, |j| h.s(3 + j, t)),
            h.p("ridx", t, 0..a_words),
            "ridx",
        );
        s2.push(
            one_form.clone(),
            h.p("ridx", t, a_words..64),
            SparseRow::new(),
            "ridx-hi",
        );
        let win = add(&[
            h.pf(3 + a_words..31, |j| h.s(j, t)),
            h.pf(31..64, |j| h.s(j, t)),
            SparseRow::from([(cc.one, K::from_u128(1u128 << 31))]),
        ]);
        s2.push(h.f("mem", t), win, SparseRow::new(), "ram-window");
        let nxt_upc = if last {
            h.px("S_out", 0, 0..32, |j| j, |j| ST_UPC + j)
        } else {
            h.p("upc", t + 1, 0..32)
        };
        s2.push(
            h.fl("take", t),
            add(&[h.p("tgt", t, 0..32), h.p("seq", t, 0..32)]),
            add(&[nxt_upc, h.p("seq", t, 0..32), h.p("dynu", t, 0..32)]),
            "upc-next",
        );
        s2.push(
            add(&[one_form.clone(), h.f("jalr", t)]),
            h.p("dynu", t, 0..32),
            SparseRow::new(),
            "dynu-gate",
        );
        if !last {
            s2.push(
                h.f("jalr", t),
                add(&[h.pf(1..64, |j| h.s(j, t)), h.p("rpc", t + 1, 1..64)]),
                SparseRow::new(),
                "jalr-target",
            );
        } else {
            s2.push(
                h.f("jalr", t),
                h.pf(1..64, |j| h.s(j, t)),
                h.px("S_out", 0, 1..64, |j| j, |j| ST_JT + j),
                "jalr-target-out",
            );
        }
        s2.push(
            h.f("halted", t),
            add(&[
                h.p("v1", t, 0..64),
                h.pf(0..64, |j| one(cc.c("S_in", ST_EX + j, 0))),
            ]),
            SparseRow::new(),
            "exit-code",
        );
        s2.push(
            h.f("ecall", t),
            h.p("v2", t, 0..64),
            SparseRow::new(),
            "ecall-a7",
        );

        // ---- pmul8 8x8 tile gadget over the 120-bit per-cycle reserve. ----
        let net = mul8_net();
        let pw_lin = |l: &LinForm| -> SparseRow {
            let forms: Vec<SparseRow> = l.0.iter().map(|&i| h.pw(i, t)).collect();
            add(&forms)
        };
        for i in 0..8 {
            for j in 0..8 {
                s1.push(
                    h.bitf("v1", i, t),
                    h.bitf("v2", j, t),
                    h.pw(i * 8 + j, t),
                    "pmul8-partial",
                );
            }
        }
        for ad in &net.adders {
            match ad {
                Mul8Adder::Fa(x, y, z, c) => {
                    let (rx, ry, rz) = (pw_lin(x), pw_lin(y), pw_lin(z));
                    s1.push(
                        add(&[rx.clone(), rz.clone()]),
                        add(&[ry.clone(), rz.clone()]),
                        add(&[h.pw(*c, t), rz]),
                        "pmul8-fa",
                    );
                }
                Mul8Adder::Ha(x, y, c) => {
                    s1.push(pw_lin(x), pw_lin(y), h.pw(*c, t), "pmul8-ha");
                }
            }
        }
        for (k, pk) in net.product.iter().enumerate() {
            let eq = add(&[pw_lin(pk), h.bitf("rdv", k, t)]);
            s1.push(h.f("pmul8", t), eq, SparseRow::new(), "pmul8-result");
        }
        for k in 16..64 {
            s1.push(
                h.f("pmul8", t),
                h.bitf("rdv", k, t),
                SparseRow::new(),
                "pmul8-hi",
            );
        }
        if let Some(fc) = &net.final_carry {
            s1.push(
                one_form.clone(),
                pw_lin(fc),
                SparseRow::new(),
                "pmul8-top",
            );
        }

        #[cfg(all(feature = "p09_w8192", not(feature = "p09_w8192_full")))]
        {
            let pnet = p09_low::net();
            let ppw_lin = |f: &p09_low::Form| -> SparseRow {
                let forms: Vec<SparseRow> = f.0.iter().map(|&i| h.ppw(i, t)).collect();
                add(&forms)
            };
            for (idx, &(ai, bj, x, y)) in pnet.partial_desc.iter().enumerate() {
                s1.push(
                    h.bitf("v1", 8 * usize::from(ai) + usize::from(x), t),
                    h.bitf("v2", 8 * usize::from(bj) + usize::from(y), t),
                    h.ppw(idx, t),
                    "p09low-partial",
                );
            }
            for ad in &pnet.adders {
                match ad {
                    p09_low::Adder::Fa(x, y, z, c) => {
                        let (rx, ry, rz) = (ppw_lin(x), ppw_lin(y), ppw_lin(z));
                        s1.push(
                            add(&[rx.clone(), rz.clone()]),
                            add(&[ry.clone(), rz.clone()]),
                            add(&[h.ppw(*c, t), rz]),
                            "p09low-fa",
                        );
                    }
                    p09_low::Adder::Ha(x, y, c) => {
                        s1.push(ppw_lin(x), ppw_lin(y), h.ppw(*c, t), "p09low-ha");
                    }
                }
            }
            for (k, pk) in pnet.product.iter().enumerate() {
                let eq = add(&[ppw_lin(pk), h.bitf("rdv", k, t)]);
                s1.push(h.f("p09_mul_lo", t), eq, SparseRow::new(), "p09low-result-lo");
                let pw_form = if k < 32 { &pnet.product[k] } else { &pnet.product[31] };
                let eqw = add(&[ppw_lin(pw_form), h.bitf("rdv", k, t)]);
                s1.push(h.f("p09_mulw", t), eqw, SparseRow::new(), "p09low-result-w");
            }
            let _ = &pnet.final_carry;
        }

        #[cfg(feature = "p09_w8192_full")]
        {
            let knet = p09_kara::net();
            for con in &knet.cons {
                match con {
                    p09_kara::Con::And(x, y, out) => {
                        s1.push(h.kform(x, t), h.kform(y, t), h.ppw_full(*out, t), "p09kara-and");
                    }
                    p09_kara::Con::Fa(x, y, z, carry) => {
                        let (rx, ry, rz) = (h.kform(x, t), h.kform(y, t), h.kform(z, t));
                        s1.push(
                            add(&[rx.clone(), rz.clone()]),
                            add(&[ry.clone(), rz.clone()]),
                            add(&[h.ppw_full(*carry, t), rz]),
                            "p09kara-fa",
                        );
                    }
                    p09_kara::Con::Ha(x, y, carry) => {
                        s1.push(h.kform(x, t), h.kform(y, t), h.ppw_full(*carry, t), "p09kara-ha");
                    }
                }
            }
            for k in 0..64usize {
                let lo = add(&[h.kform(&knet.product[k], t), h.bitf("rdv", k, t)]);
                s1.push(h.f("p09_mul_lo", t), lo, SparseRow::new(), "p09kara-result-lo");
                let wsrc = if k < 32 { &knet.product[k] } else { &knet.product[31] };
                let w = add(&[h.kform(wsrc, t), h.bitf("rdv", k, t)]);
                s1.push(h.f("p09_mulw", t), w, SparseRow::new(), "p09kara-result-w");
                let hu = add(&[h.kform(&knet.high[k], t), h.bitf("rdv", k, t)]);
                s1.push(h.f("p09_mulhu", t), hu, SparseRow::new(), "p09kara-result-hu");
                let hsu = add(&[h.kform(&knet.high_hsu[k], t), h.bitf("rdv", k, t)]);
                s1.push(h.f("p09_mulhsu", t), hsu, SparseRow::new(), "p09kara-result-hsu");
                let hs = add(&[h.kform(&knet.high_h[k], t), h.bitf("rdv", k, t)]);
                s1.push(h.f("p09_mulh", t), hs, SparseRow::new(), "p09kara-result-h");
            }
        }

        #[cfg(feature = "p10_w4096_direct")]
        {
            let net = p10_gadget::net();
            for con in &net.cons {
                match con {
                    p10_gadget::Con::MuxA(i) => {
                        s1.push(
                            h.bitf("imm", 0, t),
                            add(&[h.bitf("v1", *i, t), h.bitf("v1", *i + 32, t)]),
                            h.ppw10(*i, t),
                            "p10-mux-a",
                        );
                    }
                    p10_gadget::Con::MuxB(j) => {
                        s1.push(
                            h.bitf("imm", 1, t),
                            add(&[h.bitf("v2", *j, t), h.bitf("v2", *j + 32, t)]),
                            h.ppw10(32 + *j, t),
                            "p10-mux-b",
                        );
                    }
                    p10_gadget::Con::And(x, y, out) => {
                        s1.push(h.p10form(x, t), h.p10form(y, t), h.ppw10(*out, t), "p10-and");
                    }
                    p10_gadget::Con::Fa(x, y, z, carry) => {
                        let (rx, ry, rz) = (h.p10form(x, t), h.p10form(y, t), h.p10form(z, t));
                        s1.push(
                            add(&[rx.clone(), rz.clone()]),
                            add(&[ry.clone(), rz.clone()]),
                            add(&[h.ppw10(*carry, t), rz]),
                            "p10-fa",
                        );
                    }
                    p10_gadget::Con::Ha(x, y, carry) => {
                        s1.push(h.p10form(x, t), h.p10form(y, t), h.ppw10(*carry, t), "p10-ha");
                    }
                }
            }
            for k in 0..64usize {
                let prod = h.p10form(&net.product[k], t);
                s1.push(
                    h.f("p10_prod", t),
                    add(&[prod.clone(), h.bitf("rdv", k, t)]),
                    SparseRow::new(),
                    "p10-result-prod",
                );
                let wsrc = if k < 32 { prod.clone() } else { h.p10form(&net.product[31], t) };
                s1.push(
                    h.f("p10_mulw", t),
                    add(&[wsrc, h.bitf("rdv", k, t)]),
                    SparseRow::new(),
                    "p10-result-mulw",
                );
                let psrc = if k < 32 { prod } else { h.bitf("v1", k, t) };
                s1.push(
                    h.f("p10_low_lh_pack", t),
                    add(&[psrc, h.bitf("rdv", k, t)]),
                    SparseRow::new(),
                    "p10-result-lh-pack",
                );
                let ssrc = if k < 32 {
                    SparseRow::new()
                } else {
                    h.p10form(&net.sum[k - 32], t)
                };
                s1.push(
                    h.f("p10_low_hl_sum", t),
                    add(&[ssrc, h.bitf("rdv", k, t)]),
                    SparseRow::new(),
                    "p10-result-hl-sum",
                );
            }
        }

        #[cfg(feature = "p09_w4096")]
        {
            let dnet = p09_diag::net();
            let dpw = |f: &p09_diag::Form| -> SparseRow {
                let forms: Vec<SparseRow> = f.0.iter().map(|&i| h.ppw(i, t)).collect();
                add(&forms)
            };
            for (idx, &(lane, i, j)) in dnet.partial.iter().enumerate() {
                s1.push(
                    h.bitf("v1", 8 * usize::from(lane) + usize::from(i), t),
                    h.bitf("v2", 8 * usize::from(lane) + usize::from(j), t),
                    h.ppw(idx, t),
                    "p09diag-partial",
                );
            }
            for ad in &dnet.adders {
                match ad {
                    p09_diag::Adder::Fa(x, y, z, c) => {
                        let (rx, ry, rz) = (dpw(x), dpw(y), dpw(z));
                        s1.push(add(&[rx.clone(), rz.clone()]), add(&[ry.clone(), rz.clone()]), add(&[h.ppw(*c, t), rz]), "p09diag-fa");
                    }
                    p09_diag::Adder::Ha(x, y, c) => {
                        s1.push(dpw(x), dpw(y), h.ppw(*c, t), "p09diag-ha");
                    }
                }
            }
            for k in 0..64usize {
                let prod = if k < 19 { dpw(&dnet.product[k]) } else { SparseRow::new() };
                let eq = add(&[prod, h.bitf("rdv", k, t)]);
                s1.push(h.f("p09_diag8", t), eq, SparseRow::new(), "p09diag-result");
            }
            for i in 0..64usize {
                let byte = i / 8;
                let bit = i % 8;
                let src = 8 * (7 - byte) + bit;
                let eq = add(&[h.bitf("v1", src, t), h.bitf("rdv", i, t)]);
                s1.push(h.f("p09_bswap", t), eq, SparseRow::new(), "p09bswap");
            }
        }
    }
    // Slot-0 / instance-level rows tying S_in / S_out to the cycle fields.
    s2.push(
        one_form.clone(),
        add(&[
            h.px("S_in", 0, 0..32, |j| j, |j| ST_UPC + j),
            h.p("upc", 0, 0..32),
        ]),
        SparseRow::new(),
        "s-in-upc",
    );
    s2.push(
        one(cc.c("S_in", ST_JF, 0)),
        add(&[
            h.px("S_in", 0, 1..64, |j| j, |j| ST_JT + j),
            h.p("rpc", 0, 1..64),
        ]),
        SparseRow::new(),
        "s-in-jalr",
    );
    s2.push(
        one_form,
        add(&[
            h.px("S_out", 0, 0..64, |j| j, |j| ST_EX + j),
            h.px("S_in", 0, 0..64, |j| j, |j| ST_EX + j),
        ]),
        SparseRow::new(),
        "ex-carry",
    );
    Built { cols: cc, s1, s2 }
}

/// The B relation `s_1` (Python `build_s1`).
pub fn build_s1(params: &Params) -> Structure {
    build(params).s1
}

/// The K relation `s_2` (Python `build_s2`).
pub fn build_s2(params: &Params) -> Structure {
    build(params).s2
}

/// The public instance bound through the state segments
/// (Python's `public` dict).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PublicInputs {
    pub entry_upc: u32,
    pub exit_code: u64,
}

/// Public `init` (§6.6 (X2)): entry micro-PC, no pending JALR, not
/// halted, exit code (Python `init_vector`).
pub fn init_vector(public: &PublicInputs) -> Vec<bool> {
    let mut v = vec![false; 256];
    for i in 0..32 {
        v[ST_UPC + i] = (public.entry_upc >> i) & 1 == 1;
    }
    for i in 0..64 {
        v[ST_EX + i] = (public.exit_code >> i) & 1 == 1;
    }
    v
}

/// Public `fin` ((X3)): next micro-PC = `HALTED_UPC` (0), no pending
/// JALR, `halted = 1`, exit code (Python `fin_vector`).
pub fn fin_vector(public: &PublicInputs) -> Vec<bool> {
    let mut v = vec![false; 256];
    v[ST_HALT] = true;
    for i in 0..64 {
        v[ST_EX + i] = (public.exit_code >> i) & 1 == 1;
    }
    v
}

/// Witness size and constraint counts (Python `stats`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stats {
    pub cycles_per_instance: usize,
    pub nw: usize,
    pub used_bits: usize,
    pub direct_bits_per_cycle: usize,
    pub direct_bits_per_instance_state: usize,
    pub virtual_bits_per_cycle: usize,
    pub s1_rows: usize,
    pub s2_rows: usize,
    pub s1_rows_per_cycle: usize,
    pub s2_rows_per_cycle: usize,
    pub s1_nnz: usize,
    pub s2_nnz: usize,
}

/// Python `stats`.
pub fn stats(params: &Params) -> Stats {
    let b = build(params);
    let n = params.cycles();
    let direct = FIELDS
        .iter()
        .filter(|f| f.kind == Direct && !is_instance_field(f.name))
        .map(|f| f.width)
        .sum();
    let virt = FIELDS
        .iter()
        .filter(|f| f.kind == Virtual)
        .map(|f| f.width)
        .sum();
    let direct_inst = FIELDS
        .iter()
        .filter(|f| is_instance_field(f.name))
        .map(|f| f.width)
        .sum();
    Stats {
        cycles_per_instance: n,
        nw: b.cols.nw,
        used_bits: used_bits(params),
        direct_bits_per_cycle: direct,
        direct_bits_per_instance_state: direct_inst,
        virtual_bits_per_cycle: virt,
        s1_rows: b.s1.len(),
        s2_rows: b.s2.len(),
        s1_rows_per_cycle: b.s1.len() / n,
        s2_rows_per_cycle: b.s2.len() / n,
        s1_nnz: b.s1.nnz(),
        s2_nnz: b.s2.nnz(),
    }
}

// ---------------------------------------------------------------------------
// Witness generation
// ---------------------------------------------------------------------------

/// The ROM-owned witness fields of one row (Python `_rom_fields`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RomFields {
    pub imm: u64,
    pub kc: u64,
    pub rpc: u64,
    pub upc: u32,
    pub seq: u32,
    pub tgt: u32,
    /// Packed flag word: bit [`flag_pos`] of each flag.
    pub rf: u64,
    pub q_lo: u64,
    pub q_hi: u8,
    pub st_w: u8,
}

impl RomFields {
    /// The field named `name` as an integer, if it is a ROM field.
    /// Names match the witness segments: `imm kc rpc upc seq tgt rf
    /// Q_lo Q_hi st_w`.
    pub fn get(&self, name: &str) -> Option<u128> {
        Some(u128::from(match name {
            "imm" => self.imm,
            "kc" => self.kc,
            "rpc" => self.rpc,
            "upc" => u64::from(self.upc),
            "seq" => u64::from(self.seq),
            "tgt" => u64::from(self.tgt),
            "rf" => self.rf,
            "Q_lo" => self.q_lo,
            "Q_hi" => u64::from(self.q_hi),
            "st_w" => u64::from(self.st_w),
            _ => return None,
        }))
    }

    /// All ten `(name, value)` pairs, in Python dict order.
    pub fn entries(&self) -> [(&'static str, u128); 10] {
        [
            ("imm", u128::from(self.imm)),
            ("kc", u128::from(self.kc)),
            ("rpc", u128::from(self.rpc)),
            ("upc", u128::from(self.upc)),
            ("seq", u128::from(self.seq)),
            ("tgt", u128::from(self.tgt)),
            ("rf", u128::from(self.rf)),
            ("Q_lo", u128::from(self.q_lo)),
            ("Q_hi", u128::from(self.q_hi)),
            ("st_w", u128::from(self.st_w)),
        ]
    }
}

/// Python `_rom_fields`: pack a ROM row into its witness fields.
#[inline]
pub fn rom_fields(row: &Row) -> RomFields {
    let rf = u64::from(row.head)
        | (u64::from(row.halted) << 1)
        | (u64::from(row.ecall) << 2)
        | (u64::from(row.trap) << 3)
        | (u64::from(row.b_imm) << 4)
        | (u64::from(row.sub) << 5)
        | (u64::from(row.w) << 6)
        | (u64::from(row.c_add) << 7)
        | (u64::from(row.e) << 8)
        | (u64::from(row.g) << 9)
        | (u64::from(row.f_ltu) << 10)
        | (u64::from(row.f_lts) << 11)
        | (u64::from(row.f_cmp) << 12)
        | (u64::from(row.g_slt) << 13)
        | (u64::from(row.f_eq) << 14)
        | (u64::from(row.br) << 15)
        | (u64::from(row.inv) << 16)
        | (u64::from(row.sh_imm) << 17)
        | (u64::from(row.mem) << 18)
        | (u64::from(row.a_h) << 19)
        | (u64::from(row.a_w) << 20)
        | (u64::from(row.a_d) << 21)
        | (u64::from(row.jalr) << 22)
        | (u64::from(row.ldsb) << 23)
        | (u64::from(row.ldsh) << 24)
        | (u64::from(row.ldsw) << 25)
        | (u64::from(row.bsel & 0x3f) << 26)
        | (u64::from(row.ln) << 32)
        | (u64::from(row.fill) << 40)
        | (u64::from(row.pmul8) << 50);
    #[cfg(any(feature = "p09_w8192", feature = "p09_w4096"))]
    let rf = rf
        | (u64::from(row.p09_mul_lo) << 51)
        | (u64::from(row.p09_mulw) << 52)
        | (u64::from(row.p09_diag8) << 53)
        | (u64::from(row.p09_bswap) << 54)
        | (u64::from(row.p09_mulhu) << 55)
        | (u64::from(row.p09_mulhsu) << 56)
        | (u64::from(row.p09_mulh) << 57);
    #[cfg(feature = "p10_w4096_direct")]
    let rf = rf
        | (u64::from(row.p10_prod) << 58)
        | (u64::from(row.p10_mulw) << 59)
        | (u64::from(row.p10_low_lh_pack) << 60)
        | (u64::from(row.p10_low_hl_sum) << 61);
    RomFields {
        imm: row.imm,
        kc: row.kc,
        rpc: row.rpc,
        upc: row.upc,
        seq: row.seq,
        tgt: row.tgt,
        rf,
        q_lo: row.q_lo,
        q_hi: row.q_hi,
        st_w: row.st_w,
    }
}

/// All named field values of one cycle (Python `cycle_fields`): bit
/// `i` of each integer is bit `i` of the field. `dw` holds bits
/// 32..63 of the datapath `Dw` (Python `Dw >> 32`); `stc` is
/// `[old RAM word | store source]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CycleFields {
    pub v1: u64,
    pub v2: u64,
    pub rdv: u64,
    pub rw: u64,
    pub ridx: u64,
    pub y: u64,
    pub bop: u64,
    pub cin: u64,
    pub nw: u64,
    pub and_val: u64,
    /// Bits 32..63 of `dp.dw`, as a 32-bit field.
    pub dw: u32,
    pub t0: u64,
    pub t1: u64,
    pub t2: u64,
    pub gs: u64,
    pub shsrc: u64,
    pub stc: u128,
    pub off: u8,
    pub x1: u64,
    pub x2: u64,
    pub x3: u64,
    pub m: u64,
    pub l: u64,
    /// Packed single-bit witnesses: bit [`fl_pos`] of each.
    pub fl: u16,
    pub dynu: u32,
    pub rom: RomFields,
}

impl CycleFields {
    /// The field named `name` as an integer (witness segment names;
    /// `AND`, `Dw`, `Y`, `L` keep Python's casing), if it is a
    /// per-cycle field.
    pub fn get(&self, name: &str) -> Option<u128> {
        Some(match name {
            "v1" => u128::from(self.v1),
            "v2" => u128::from(self.v2),
            "rdv" => u128::from(self.rdv),
            "rw" => u128::from(self.rw),
            "ridx" => u128::from(self.ridx),
            "Y" => u128::from(self.y),
            "Bop" => u128::from(self.bop),
            "cin" => u128::from(self.cin),
            "nw" => u128::from(self.nw),
            "AND" => u128::from(self.and_val),
            "Dw" => u128::from(self.dw),
            "T0" => u128::from(self.t0),
            "T1" => u128::from(self.t1),
            "T2" => u128::from(self.t2),
            "Gs" => u128::from(self.gs),
            "shsrc" => u128::from(self.shsrc),
            "stc" => self.stc,
            "off" => u128::from(self.off),
            "x1" => u128::from(self.x1),
            "x2" => u128::from(self.x2),
            "x3" => u128::from(self.x3),
            "m" => u128::from(self.m),
            "L" => u128::from(self.l),
            "fl" => u128::from(self.fl),
            "dynu" => u128::from(self.dynu),
            other => return self.rom.get(other),
        })
    }

    /// All 35 per-cycle `(name, value)` pairs, in Python dict order
    /// (datapath fields, then ROM fields).
    pub fn entries(&self) -> Vec<(&'static str, u128)> {
        let mut out: Vec<(&'static str, u128)> = vec![
            ("v1", u128::from(self.v1)),
            ("v2", u128::from(self.v2)),
            ("rdv", u128::from(self.rdv)),
            ("rw", u128::from(self.rw)),
            ("ridx", u128::from(self.ridx)),
            ("Y", u128::from(self.y)),
            ("Bop", u128::from(self.bop)),
            ("cin", u128::from(self.cin)),
            ("nw", u128::from(self.nw)),
            ("AND", u128::from(self.and_val)),
            ("Dw", u128::from(self.dw)),
            ("T0", u128::from(self.t0)),
            ("T1", u128::from(self.t1)),
            ("T2", u128::from(self.t2)),
            ("Gs", u128::from(self.gs)),
            ("shsrc", u128::from(self.shsrc)),
            ("stc", self.stc),
            ("off", u128::from(self.off)),
            ("x1", u128::from(self.x1)),
            ("x2", u128::from(self.x2)),
            ("x3", u128::from(self.x3)),
            ("m", u128::from(self.m)),
            ("L", u128::from(self.l)),
            ("fl", u128::from(self.fl)),
            ("dynu", u128::from(self.dynu)),
        ];
        out.extend(self.rom.entries());
        out
    }
}

/// Python `cycle_fields`.
#[inline]
pub fn cycle_fields(rec: &TraceRecord) -> CycleFields {
    let d = rec.dp();
    let fl = u16::from(d.cout)
        | (u16::from(d.cond) << 1)
        | (u16::from(d.p[0]) << 2)
        | (u16::from(d.p[1]) << 3)
        | (u16::from(d.p[2]) << 4)
        | (u16::from(d.p[3]) << 5)
        | (u16::from(d.p[4]) << 6)
        | (u16::from(d.p[5]) << 7)
        | (u16::from(d.u1) << 8)
        | (u16::from(d.u2) << 9)
        | ((d.rdslt as u16) << 10)
        | ((d.eqres as u16) << 11)
        | (u16::from(d.take) << 12)
        | (u16::from(d.tb) << 13)
        | (u16::from(d.th) << 14)
        | (u16::from(d.tw) << 15);
    CycleFields {
        v1: rec.v1,
        v2: rec.v2,
        rdv: rec.rd_val,
        rw: rec.ram_old,
        ridx: u64::from(rec.ram_idx),
        y: d.y,
        bop: d.bop,
        cin: d.cin,
        nw: d.nw,
        and_val: d.and_val,
        dw: (d.dw >> 32) as u32,
        t0: d.t0,
        t1: d.t1,
        t2: d.t2,
        gs: d.gs,
        shsrc: rec.v1,
        stc: u128::from(rec.ram_old) | (u128::from(rec.v2) << 64),
        off: d.off,
        x1: d.x1,
        x2: d.x2,
        x3: d.x3,
        m: d.m,
        l: d.l,
        fl,
        dynu: rec.dynu,
        rom: rom_fields(&rec.rom),
    }
}

/// State after cycle `k` packed into 4 `u64` words (256 bits).
#[inline]
fn state_out_words(trace: &[TraceRecord], k: usize, exit_code: u64) -> [u64; 4] {
    let rec = &trace[k];
    let row = &rec.rom;
    let jt = if row.jalr { rec.dp().s & !1 & M64 } else { 0 };
    [
        u64::from(rec.next_upc) | (jt << 32),
        (jt >> 32)
            | (u64::from(row.jalr) << 32)
            | (u64::from(row.halted) << 33)
            | (exit_code << 34),
        exit_code >> 30,
        0,
    ]
}

/// State before cycle `k` packed into 4 `u64` words (256 bits).
#[inline]
fn state_in_words(trace: &[TraceRecord], k: usize, exit_code: u64) -> [u64; 4] {
    if k == 0 {
        return [u64::from(trace[0].upc), exit_code << 34, exit_code >> 30, 0];
    }
    state_out_words(trace, k - 1, exit_code)
}

/// `W`: one row (list of `NW` bits) per SIMD instance (Python
/// `witness`). `exit_code` defaults to the value of `a0` read by the
/// final (`HALTED`) cycle.
///
/// # Panics
/// If the trace is empty or its length is not a multiple of
/// `2^log_cycles` (Python `assert`).
pub fn witness(trace: &[TraceRecord], params: &Params, exit_code: Option<u64>) -> Vec<Vec<bool>> {
    witness_packed(trace, params, exit_code)
        .iter()
        .map(|row| row.to_bools())
        .collect()
}

/// [`witness`] with rows in packed form ([`PackedBits`], one bit per
/// witness bit instead of one byte). The bits are identical; the
/// prover consumes this form so a large trace's witness is never
/// expanded.
pub fn witness_packed(
    trace: &[TraceRecord],
    params: &Params,
    exit_code: Option<u64>,
) -> Vec<PackedBits> {
    let cc = Cols::new(params);
    let n = params.cycles();
    let exit_code = exit_code.unwrap_or_else(|| trace.last().map_or(0, |r| r.v1));
    assert!(
        !trace.is_empty() && trace.len().is_multiple_of(n),
        "trace length must be a nonzero multiple of 2^c"
    );

    let o_v1 = cc.offset("v1");
    let o_v2 = cc.offset("v2");
    let o_rdv = cc.offset("rdv");
    let o_rw = cc.offset("rw");
    let o_ridx = cc.offset("ridx");
    let o_y = cc.offset("Y");
    let o_bop = cc.offset("Bop");
    let o_cin = cc.offset("cin");
    let o_nw = cc.offset("nw");
    let o_and = cc.offset("AND");
    let o_dw = cc.offset("Dw");
    let o_t0 = cc.offset("T0");
    let o_t1 = cc.offset("T1");
    let o_t2 = cc.offset("T2");
    let o_gs = cc.offset("Gs");
    let o_shsrc = cc.offset("shsrc");
    let o_stc = cc.offset("stc");
    let o_off = cc.offset("off");
    let o_x1 = cc.offset("x1");
    let o_x2 = cc.offset("x2");
    let o_x3 = cc.offset("x3");
    let o_m = cc.offset("m");
    let o_l = cc.offset("L");
    let o_fl = cc.offset("fl");
    let o_dynu = cc.offset("dynu");
    let o_pw64 = cc.offset("pw64");
    let o_pw32 = cc.offset("pw32");
    let o_pw16 = cc.offset("pw16");
    let o_pw8 = cc.offset("pw8");
    let o_imm = cc.offset("imm");
    let o_kc = cc.offset("kc");
    let o_rpc = cc.offset("rpc");
    let o_upc = cc.offset("upc");
    let o_seq = cc.offset("seq");
    let o_tgt = cc.offset("tgt");
    let o_rf = cc.offset("rf");
    let o_q_lo = cc.offset("Q_lo");
    let o_q_hi = cc.offset("Q_hi");
    let o_st_w = cc.offset("st_w");
    let o_s_in = cc.offset("S_in");
    let o_s_out = cc.offset("S_out");

    #[inline(always)]
    fn put_u64(words: &mut [u64], base_bit: usize, val: u64) {
        words[base_bit / 64] = val;
    }

    #[inline(always)]
    fn put_subword(words: &mut [u64], base_bit: usize, val: u64) {
        words[base_bit / 64] |= val << (base_bit % 64);
    }

    // Instances are independent; build them in parallel (order kept).
    (0..trace.len() / n)
        .into_par_iter()
        .map(|j| {
            let mut w = PackedBits::zero(cc.nw);
            let words = w.words_mut();
            for t in 0..n {
                let cf = cycle_fields(&trace[j * n + t]);
                let t64 = t * 64;
                let t32 = t * 32;
                put_u64(words, o_v1 + t64, cf.v1);
                put_u64(words, o_v2 + t64, cf.v2);
                put_u64(words, o_rdv + t64, cf.rdv);
                put_u64(words, o_rw + t64, cf.rw);
                put_u64(words, o_ridx + t64, cf.ridx);
                put_u64(words, o_y + t64, cf.y);
                put_u64(words, o_bop + t64, cf.bop);
                put_u64(words, o_cin + t64, cf.cin);
                put_u64(words, o_nw + t64, cf.nw);
                put_u64(words, o_and + t64, cf.and_val);
                put_subword(words, o_dw + t32, u64::from(cf.dw));
                put_u64(words, o_t0 + t64, cf.t0);
                put_u64(words, o_t1 + t64, cf.t1);
                put_u64(words, o_t2 + t64, cf.t2);
                put_u64(words, o_gs + t64, cf.gs);
                put_u64(words, o_shsrc + t64, cf.shsrc);
                let stc_wi = (o_stc + t * 128) / 64;
                words[stc_wi] = cf.stc as u64;
                words[stc_wi + 1] = (cf.stc >> 64) as u64;
                put_subword(words, o_off + t * 4, u64::from(cf.off & 0xf));
                put_u64(words, o_x1 + t64, cf.x1);
                put_u64(words, o_x2 + t64, cf.x2);
                put_u64(words, o_x3 + t64, cf.x3);
                put_u64(words, o_m + t64, cf.m);
                put_u64(words, o_l + t64, cf.l);
                put_subword(words, o_fl + t * 16, u64::from(cf.fl));
                put_subword(words, o_dynu + t32, u64::from(cf.dynu));
                put_u64(words, o_imm + t64, cf.rom.imm);
                put_u64(words, o_kc + t64, cf.rom.kc);
                put_u64(words, o_rpc + t64, cf.rom.rpc);
                put_subword(words, o_upc + t32, u64::from(cf.rom.upc));
                put_subword(words, o_seq + t32, u64::from(cf.rom.seq));
                put_subword(words, o_tgt + t32, u64::from(cf.rom.tgt));
                put_u64(words, o_rf + t64, cf.rom.rf);
                put_u64(words, o_q_lo + t64, cf.rom.q_lo);
                put_subword(words, o_q_hi + t * 8, u64::from(cf.rom.q_hi));
                put_subword(words, o_st_w + t * 4, u64::from(cf.rom.st_w & 0xf));
                let m8 = mul8_witness(cf.v1, cf.v2);
                put_u64(words, o_pw64 + t64, m8 as u64);
                put_subword(words, o_pw32 + t * 32, ((m8 >> 64) & 0xffff_ffff) as u64);
                put_subword(words, o_pw16 + t * 16, ((m8 >> 96) & 0xffff) as u64);
                put_subword(words, o_pw8 + t * 8, ((m8 >> 112) & 0xff) as u64);
                #[cfg(all(feature = "p09_w8192", not(feature = "p09_w8192_full")))]
                {
                    let o_probe = cc.offset("pw_x4096");
                    let bits = p09_low::witness_words(cf.v1, cf.v2);
                    for (wi, &word) in bits.iter().enumerate() {
                        put_u64(words, o_probe + t * 4096 + wi * 64, word);
                    }
                }
                #[cfg(feature = "p09_w8192_full")]
                {
                    let bits = p09_kara::witness_words(cf.v1, cf.v2);
                    let fields: [(&str, usize, usize); 9] = [
                        ("pw_x4096", 0, 4096),
                        ("pw_x1024", 4096, 1024),
                        ("pw_x512", 5120, 512),
                        ("pw_x256", 5632, 256),
                        ("pw_x128", 5888, 128),
                        ("pw_x64", 6016, 64),
                        ("pw_x32", 6080, 32),
                        ("pw_x16", 6112, 16),
                        ("pw_x8", 6128, 8),
                    ];
                    for (field, start, width) in fields {
                        let base = cc.offset(field) + t * width;
                        if width >= 64 {
                            for wi in 0..width / 64 {
                                put_u64(words, base + wi * 64, bits[(start / 64) + wi]);
                            }
                        } else {
                            let mut val = 0u64;
                            for i in 0..width {
                                let idx = start + i;
                                if (bits[idx >> 6] >> (idx & 63)) & 1 == 1 {
                                    val |= 1u64 << i;
                                }
                            }
                            put_subword(words, base, val);
                        }
                    }
                }
                #[cfg(feature = "p10_w4096_direct")]
                {
                    let o_probe = cc.offset("pw_x2048");
                    let bits = p10_gadget::witness_words(cf.v1, cf.v2, cf.rom.imm);
                    for (wi, &word) in bits.iter().enumerate() {
                        put_u64(words, o_probe + t * 2048 + wi * 64, word);
                    }
                }
                #[cfg(all(feature = "p09_w4096", not(feature = "p10_w4096_direct")))]
                {
                    let o_probe = cc.offset("pw_x2048");
                    let bits = p09_diag::witness_words(cf.v1, cf.v2);
                    for (wi, &word) in bits.iter().enumerate() {
                        put_u64(words, o_probe + t * 2048 + wi * 64, word);
                    }
                }
            }
            let s_in = state_in_words(trace, j * n, exit_code);
            let s_out = state_out_words(trace, j * n + n - 1, exit_code);
            words[o_s_in / 64..o_s_in / 64 + 4].copy_from_slice(&s_in);
            words[o_s_out / 64..o_s_out / 64 + 4].copy_from_slice(&s_out);
            w
        })
        .collect()
}

/// Python `public_inputs`.
pub fn public_inputs(program: &Program, exit_code: u64) -> PublicInputs {
    PublicInputs {
        entry_upc: program.entry_upc,
        exit_code: exit_code & M64,
    }
}

// ---------------------------------------------------------------------------
// Checker
// ---------------------------------------------------------------------------

/// XOR of the coefficients selected by the bit vector `z`
/// (Python `_dot`).
fn dot(row: &SparseRow, z: &[bool]) -> K {
    let mut acc = K::ZERO;
    for (&c, &v) in row {
        if z[c] {
            acc += v;
        }
    }
    acc
}

/// The violated constraints of `w` (empty means accepted): both
/// relations evaluated directly on every instance, plus (X1)–(X3) of
/// spec 06 §6.6 and, if `program` is given, that the ROM-owned
/// virtual segments equal the ROM row at the claimed micro-PC
/// (Python `violations`).
///
/// # Panics
/// If `w` is empty or a row is shorter than a referenced column
/// (Python raises `IndexError`).
pub fn violations(
    w: &[Vec<bool>],
    public: &PublicInputs,
    params: &Params,
    program: Option<&Program>,
) -> Vec<String> {
    let b = build(params);
    let cc = &b.cols;
    let nw = cc.nw;
    let q = w.len();
    let mut out: Vec<String> = Vec::new();
    let zs: Vec<Vec<bool>> = (0..q)
        .map(|j| {
            let mut z = w[j].clone();
            z.push(true);
            z.resize(2 * nw, false);
            z
        })
        .collect();
    for (j, z) in zs.iter().enumerate() {
        for r in 0..b.s1.len() {
            let (a, bb, c) = (dot(&b.s1.a[r], z), dot(&b.s1.b[r], z), dot(&b.s1.c[r], z));
            if a.value() & bb.value() != c.value() {
                out.push(format!("s1[{j}] row {r} ({})", b.s1.tags[r]));
            }
        }
        for r in 0..b.s2.len() {
            let (a, bb, c) = (dot(&b.s2.a[r], z), dot(&b.s2.b[r], z), dot(&b.s2.c[r], z));
            if a * bb != c {
                out.push(format!("s2[{j}] row {r} ({})", b.s2.tags[r]));
            }
        }
    }
    let st =
        |j: usize, name: &str| -> Vec<bool> { (0..256).map(|i| w[j][cc.c(name, i, 0)]).collect() };
    for j in 1..q {
        if st(j, "S_in") != st(j - 1, "S_out") {
            out.push(format!("X1[{j}]: S_in != previous S_out"));
        }
    }
    if st(0, "S_in") != init_vector(public) {
        out.push("X2: S_in(0) != init".to_string());
    }
    if st(q - 1, "S_out") != fin_vector(public) {
        out.push("X3: S_out(q-1) != fin".to_string());
    }
    if let Some(program) = program {
        let n = params.cycles();
        for (j, _) in w.iter().enumerate() {
            for t in 0..n {
                let get = |name: &str| -> u128 {
                    let width = field(name).expect("field name").width;
                    (0..width)
                        .map(|i| u128::from(w[j][cc.c(name, i, t)]) << i)
                        .fold(0, |acc, x| acc | x)
                };
                let upc = get("upc") as usize;
                if upc >= program.rom.len() {
                    out.push(format!("rom[{j},{t}]: upc out of range"));
                    continue;
                }
                let want = rom_fields(&program.rom[upc]);
                for (name, val) in want.entries() {
                    if get(name) != val {
                        out.push(format!("rom[{j},{t}] {name}"));
                    }
                }
            }
        }
    }
    out
}

/// Whether `w` is accepted (Python `check`).
pub fn check(
    w: &[Vec<bool>],
    public: &PublicInputs,
    params: &Params,
    program: Option<&Program>,
) -> bool {
    violations(w, public, params, program).is_empty()
}

#[cfg(test)]
mod mul8_tests {
    use super::*;

    #[test]
    fn mul8_network_matches_integer_product() {
        let net = mul8_net();
        assert!(net.adders.len() <= 56, "carry count {}", net.adders.len());
        assert_eq!(net.product.len(), 16);
        for a in 0..=255u64 {
            for b in 0..=255u64 {
                let w = mul8_witness(a, b);
                let mut bits = [false; 120];
                for (i, bit) in bits.iter_mut().enumerate() {
                    *bit = (w >> i) & 1 == 1;
                }
                let mut p = 0u64;
                for (k, f) in net.product.iter().enumerate() {
                    if f.eval(&bits) {
                        p |= 1 << k;
                    }
                }
                assert_eq!(p, a * b, "a={a} b={b}");
            }
        }
        println!("mul8 adders: {} (carries), product bits: {}", net.adders.len(), net.product.len());
    }

    fn pmul8_program() -> om_isa::bytecode::Program {
        use om_isa::bytecode::Row;
        om_isa::bytecode::Program {
            rom: vec![
                Row { upc: 0, halted: true, rs1: 10, seq: 0, ..Row::default() },
                Row { upc: 1, trap: true, seq: 1, ..Row::default() },
                Row { upc: 2, rs1: 1, rs2: 2, rd: 3, pmul8: true, seq: 3, ..Row::default() },
                Row { upc: 3, ecall: true, rs1: 10, rs2: 17, seq: 0, ..Row::default() },
            ],
            upc_of_pc: std::collections::BTreeMap::new(),
            entry_pc: 0,
            entry_upc: 2,
            code: std::collections::BTreeMap::new(),
            cycles_of_pc: std::collections::BTreeMap::new(),
        }
    }

    #[test]
    fn pmul8_row_trace_checks_and_rejects_corruption() {
        use om_isa::bytecode::VirtualMachine;
        let params = Params { ram_log_words: 8, log_cycles: 6 };
        let p = pmul8_program();
        for (a, b) in [(0u64, 0u64), (1, 1), (0xff, 0xff), (0x1280, 0x3402), (0xabcd, 0x00ef)] {
            let mut vm = VirtualMachine::new(p.clone(), &std::collections::BTreeMap::new(), 8);
            vm.regs[1] = a;
            vm.regs[2] = b;
            let res = vm.run_padded_with_min(1000, 64).expect("vm");
            let want = (a & 0xff) * (b & 0xff);
            assert_eq!(res.regs[3], want, "a={a:#x} b={b:#x}");
            assert_eq!(res.trace[0].rd_val, want);
            let pub_ = public_inputs(&p, res.exit_code);
            let w = witness(&res.trace, &params, Some(res.exit_code));
            let v = violations(&w, &pub_, &params, Some(&p));
            if !v.is_empty() { println!("violations: {:?}", &v[..v.len().min(4)]); }
            assert!(v.is_empty(), "honest pmul8 witness rejected");
            // corrupt one partial-product bit in the tile slot (slot 2, pw64 bit 0)
            let cc = Cols::new(&params);
            let mut w2 = w.clone();
            let col = cc.c("pw64", 0, 0);
            w2[0][col] = !w2[0][col];
            assert!(!check(&w2, &pub_, &params, Some(&p)), "flipped pw64 bit accepted");
            // corrupt a carry bit (pw32 bit 0, slot 2)
            let mut w3 = w.clone();
            let col = cc.c("pw32", 0, 0);
            w3[0][col] = !w3[0][col];
            assert!(!check(&w3, &pub_, &params, Some(&p)), "flipped carry bit accepted");
            // corrupt product bit rdv bit 0 on the pmul8 row
            let mut w4 = w.clone();
            let col = cc.c("rdv", 0, 0);
            w4[0][col] = !w4[0][col];
            assert!(!check(&w4, &pub_, &params, Some(&p)), "flipped rdv bit accepted");
        }
    }
}
