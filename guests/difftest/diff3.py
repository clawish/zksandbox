#!/usr/bin/env python3
"""Minimal RV64I encoder + ELF64 writer + differential-test driver.

Generates small RV64I programs as raw instruction words, wraps them in a
minimal ELF64 (one PT_LOAD at 0x10000000, no sections), and runs them
through three independent implementations:

  1. open-magnetar   `om run --elf`            (Rust, Lulzx/open-magnetar)
  2. idrees2516      `magnetar-difftest <bin>` (Rust, idrees2516/magnetar)
  3. rv64i_ref.py    a from-spec interpreter   (Python, written here)

No assembler, no toolchain: the encodings come from the RISC-V spec.
"""
import os
import struct
import subprocess
import sys

OM = os.path.expanduser("~/mag/open-magnetar/target/release/om")
IDR = os.path.expanduser("~/mag/magnetar2/target/release/magnetar-difftest")
REF = sys.argv[1] if len(sys.argv) > 1 else "/mnt/c/Users/allre/AppData/Local/Temp/difftest/rv64i_ref.py"
WORK = "/tmp/dt"


# ---------------------------------------------------------------- encoder
def _r(op, rd, f3, rs1, rs2, f7):
    return (f7 << 25) | (rs2 << 20) | (rs1 << 15) | (f3 << 12) | (rd << 7) | op


def _i(op, rd, f3, rs1, imm):
    return ((imm & 0xFFF) << 20) | (rs1 << 15) | (f3 << 12) | (rd << 7) | op


def addi(rd, rs1, imm):  return _i(0x13, rd, 0x0, rs1, imm)
def slli(rd, rs1, sh):   return _i(0x13, rd, 0x1, rs1, sh)
def srli(rd, rs1, sh):   return _i(0x13, rd, 0x5, rs1, sh)
def srai(rd, rs1, sh):   return _i(0x13, rd, 0x5, rs1, sh | 0x400)
def lui(rd, imm20):      return ((imm20 & 0xFFFFF) << 12) | (rd << 7) | 0x37


def add(rd, a, b):  return _r(0x33, rd, 0x0, a, b, 0x00)
def sub(rd, a, b):  return _r(0x33, rd, 0x0, a, b, 0x20)
def sll(rd, a, b):  return _r(0x33, rd, 0x1, a, b, 0x00)
def slt(rd, a, b):  return _r(0x33, rd, 0x2, a, b, 0x00)
def sltu(rd, a, b): return _r(0x33, rd, 0x3, a, b, 0x00)
def xor(rd, a, b):  return _r(0x33, rd, 0x4, a, b, 0x00)
def srl(rd, a, b):  return _r(0x33, rd, 0x5, a, b, 0x00)
def sra(rd, a, b):  return _r(0x33, rd, 0x5, a, b, 0x20)
def or_(rd, a, b):  return _r(0x33, rd, 0x6, a, b, 0x00)
def and_(rd, a, b): return _r(0x33, rd, 0x7, a, b, 0x00)

ECALL = 0x00000073


def _b(f3, rs1, rs2, off):
    """Branch with a byte offset (must be even)."""
    assert off % 2 == 0
    imm = off & 0x1FFF
    return (((imm >> 12) & 1) << 31) | (((imm >> 5) & 0x3F) << 25) \
        | (rs2 << 20) | (rs1 << 15) | (f3 << 12) \
        | (((imm >> 1) & 0xF) << 8) | (((imm >> 11) & 1) << 7) | 0x63


def beq(a, b, off):  return _b(0x0, a, b, off)
def bne(a, b, off):  return _b(0x1, a, b, off)
def blt(a, b, off):  return _b(0x4, a, b, off)
def bge(a, b, off):  return _b(0x5, a, b, off)
def bltu(a, b, off): return _b(0x6, a, b, off)
def bgeu(a, b, off): return _b(0x7, a, b, off)


# ---------------------------------------------------------------- ELF
def write_elf(path, words, base=0x10000000):
    code = b"".join(struct.pack("<I", w) for w in words)
    ehsize, phentsize = 64, 56
    phoff = ehsize
    code_off = ehsize + phentsize
    ident = b"\x7fELF" + bytes([2, 1, 1, 0]) + b"\x00" * 8
    eh = ident + struct.pack(
        "<HHIQQQIHHHHHH",
        2,          # e_type = ET_EXEC
        243,        # e_machine = EM_RISCV
        1,          # e_version
        base,       # e_entry
        phoff,      # e_phoff
        0,          # e_shoff
        0,          # e_flags
        ehsize, phentsize, 1, 64, 0, 0,
    )
    ph = struct.pack(
        "<IIQQQQQQ",
        1,              # p_type = PT_LOAD
        5,              # p_flags = R|X
        code_off,       # p_offset
        base, base,     # p_vaddr, p_paddr
        len(code), len(code),
        8,              # p_align
    )
    with open(path, "wb") as f:
        f.write(eh + ph + code)


# ---------------------------------------------------------------- driver
def run_case(name, words, expect=None):
    os.makedirs(WORK, exist_ok=True)
    binp = os.path.join(WORK, name + ".bin")
    elfp = os.path.join(WORK, name + ".elf")
    with open(binp, "wb") as f:
        f.write(b"".join(struct.pack("<I", w) for w in words))
    write_elf(elfp, words)

    res = {}

    # 1. open-magnetar
    try:
        p = subprocess.run(
            [OM, "run", "--elf", elfp, "--ram-log-words", "16",
             "--input-log-words", "14", "--output-log-words", "14",
             "--max-cycles", "100000"],
            capture_output=True, text=True, timeout=120)
        out = p.stdout + p.stderr
        for line in out.splitlines():
            if line.startswith("exit_code:"):
                res["om"] = int(line.split(":")[1].strip())
                break
        else:
            res["om"] = "ERR " + (out.strip().splitlines() or ["?"])[-1][:60]
    except Exception as e:
        res["om"] = "EXC %s" % e

    # 2. idrees2516
    try:
        p = subprocess.run([IDR, binp, "100000"],
                           capture_output=True, text=True, timeout=120)
        out = p.stdout + p.stderr
        for line in out.splitlines():
            if line.startswith("a0 = "):
                res["idrees"] = int(line.split("=")[1].strip(), 16)
                break
        else:
            res["idrees"] = "ERR " + (out.strip().splitlines() or ["?"])[-1][:60]
    except Exception as e:
        res["idrees"] = "EXC %s" % e

    # 3. independent Python reference
    try:
        p = subprocess.run([sys.executable, REF, binp],
                           capture_output=True, text=True, timeout=120)
        out = p.stdout + p.stderr
        for line in out.splitlines():
            if line.startswith("a0 = "):
                res["pyref"] = int(line.split("=")[1].strip(), 16)
                break
        else:
            res["pyref"] = "ERR " + (out.strip().splitlines() or ["?"])[-1][:60]
    except Exception as e:
        res["pyref"] = "EXC %s" % e

    def fmt(v):
        return "0x%016x" % v if isinstance(v, int) else str(v)

    vals = [v for v in res.values() if isinstance(v, int)]
    agree = len(set(vals)) == 1 and len(vals) == 3
    mark = "OK " if agree else "DIFF"
    print("%-4s %-22s om=%-20s idrees=%-20s pyref=%-20s" %
          (mark, name, fmt(res["om"]), fmt(res["idrees"]), fmt(res["pyref"])))
    if expect is not None and res.get("pyref") != expect:
        print("     !! python reference disagrees with hand-computed "
              "expectation %s" % fmt(expect))
    return agree, res


HALT = [addi(17, 0, 0), ECALL]


def branch(cond, a, b):
    """A branch case that actually discriminates taken from not-taken.

    x10 is preset to 42, then the branch skips exactly one instruction that
    would overwrite x10 with 111. Taken leaves 42; not-taken yields 111.

    An earlier version of this suite branched over two writes and then fell
    through to a shared trailing `addi x10, 42`, so taken and not-taken ended
    with the same a0 -- a branch that never fires would have passed every
    branch case. The cases below cannot be passed that way.
    """
    return [addi(10, 0, 42), addi(1, 0, a), addi(2, 0, b),
            cond(1, 2, 8),          # +8 bytes == skip the next instruction
            addi(10, 0, 111)] + HALT


TAKEN, NOT_TAKEN = 42, 111

CASES = [
    ("addi",            [addi(10, 0, 42)] + HALT, 42),
    ("add",             [addi(1, 0, 5), addi(2, 0, 7), add(10, 1, 2)] + HALT, 12),
    ("sub",             [addi(1, 0, 5), addi(2, 0, 7), sub(10, 1, 2)] + HALT,
                        (5 - 7) & ((1 << 64) - 1)),
    ("xor_or_and",      [addi(1, 0, 0x0F0), addi(2, 0, 0x00F),
                         xor(3, 1, 2), or_(4, 1, 2), and_(5, 1, 2),
                         add(10, 3, 4), add(10, 10, 5)] + HALT,
                        (0x0F0 ^ 0x00F) + (0x0F0 | 0x00F) + (0x0F0 & 0x00F)),
    ("slli",            [addi(1, 0, 5), slli(10, 1, 4)] + HALT, 80),
    ("srli",            [addi(1, 0, 0x100), srli(10, 1, 4)] + HALT, 0x10),
    ("srai_neg",        [addi(1, 0, -16), srai(10, 1, 2)] + HALT, (-4) & ((1 << 64) - 1)),
    ("lui_signext",     [lui(1, 0xDEADC), addi(10, 1, -1)] + HALT,
                        0xFFFFFFFFDEADBFFF),
    ("sll_reg",         [addi(1, 0, 3), addi(2, 0, 1), sll(10, 1, 2)] + HALT, 6),
    ("srl_reg",         [addi(1, 0, 0x100), addi(2, 0, 4), srl(10, 1, 2)] + HALT, 0x10),
    ("sra_reg_neg",     [addi(1, 0, -16), addi(2, 0, 2), sra(10, 1, 2)] + HALT,
                        (-4) & ((1 << 64) - 1)),
    ("slt_signed",      [addi(1, 0, -1), addi(2, 0, 1), slt(10, 1, 2)] + HALT, 1),
    ("sltu_unsigned",   [addi(1, 0, -1), addi(2, 0, 1), sltu(10, 1, 2)] + HALT, 0),

    ("beq_taken",       branch(beq,  5,  5), TAKEN),
    ("beq_nottaken",    branch(beq,  5,  6), NOT_TAKEN),
    ("bne_taken",       branch(bne,  5,  6), TAKEN),
    ("bne_nottaken",    branch(bne,  5,  5), NOT_TAKEN),
    ("blt_taken",       branch(blt, -1,  1), TAKEN),
    ("blt_nottaken",    branch(blt,  1, -1), NOT_TAKEN),
    ("bltu_taken",      branch(bltu, 1, -1), TAKEN),
    ("bltu_nottaken",   branch(bltu, -1, 1), NOT_TAKEN),
    ("bge_taken",       branch(bge,  5,  5), TAKEN),
    ("bge_nottaken",    branch(bge, -1,  1), NOT_TAKEN),
    ("bgeu_taken",      branch(bgeu, -1, 1), TAKEN),
    ("bgeu_nottaken",   branch(bgeu, 1, -1), NOT_TAKEN),

    ("loop_backward",   [addi(1, 0, 0), addi(2, 0, 10), addi(10, 0, 0),
                         add(10, 10, 1), addi(1, 1, 1), blt(1, 2, -8)] + HALT, 45),
]


def main():
    print("%-4s %-22s %s" % ("", "case", "a0 (x10) at halt"))
    print("-" * 92)
    results = []
    for name, words, expect in CASES:
        ok, _ = run_case(name, words, expect)
        results.append((name, ok))

    print("-" * 92)
    bad = [n for n, ok in results if not ok]
    print("agree: %d/%d" % (len(results) - len(bad), len(results)))
    if bad:
        print("divergent: %s" % ", ".join(bad))
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
