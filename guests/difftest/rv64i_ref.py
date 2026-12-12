#!/usr/bin/env python3
"""Minimal independent RV64I interpreter -- a third implementation for the
differential test. Deliberately written from the RISC-V spec, sharing no code
with either Rust implementation, and covering only the instructions the
difftest program uses.

Usage: rv64i_ref.py <words.bin>      (raw little-endian u32 instruction words)
Prints: a0 (x10) at halt, plus the full register file.
"""
import struct
import sys

M64 = (1 << 64) - 1
M32 = (1 << 32) - 1


def sx(v, bits):
    """Sign-extend the low `bits` of v to a Python int."""
    sign = 1 << (bits - 1)
    return (v & (sign - 1)) - (v & sign)


def u64(v):
    return v & M64


def main():
    data = open(sys.argv[1], "rb").read()
    words = list(struct.unpack("<%dI" % (len(data) // 4), data))

    regs = [0] * 32
    pc = 0
    steps = 0

    while True:
        if pc >= len(words):
            raise SystemExit("pc %d ran off the end of the program" % pc)
        if steps > 1_000_000:
            raise SystemExit("step limit exceeded")
        steps += 1

        inst = words[pc]
        opcode = inst & 0x7F
        rd = (inst >> 7) & 0x1F
        funct3 = (inst >> 12) & 0x7
        rs1 = (inst >> 15) & 0x1F
        rs2 = (inst >> 20) & 0x1F
        funct7 = (inst >> 25) & 0x7F

        a = regs[rs1]
        b = regs[rs2]
        next_pc = pc + 1
        write = None

        if opcode == 0x37:  # LUI
            write = u64(sx(inst & 0xFFFFF000, 32))

        elif opcode == 0x17:  # AUIPC
            write = u64((pc * 4) + sx(inst & 0xFFFFF000, 32))

        elif opcode == 0x13:  # OP-IMM
            imm = sx(inst >> 20, 12)
            shamt = (inst >> 20) & 0x3F
            if funct3 == 0x0:    # ADDI
                write = u64(a + imm)
            elif funct3 == 0x2:  # SLTI
                write = 1 if sx(a, 64) < imm else 0
            elif funct3 == 0x3:  # SLTIU
                write = 1 if a < u64(imm) else 0
            elif funct3 == 0x4:  # XORI
                write = u64(a ^ u64(imm))
            elif funct3 == 0x6:  # ORI
                write = u64(a | u64(imm))
            elif funct3 == 0x7:  # ANDI
                write = u64(a & u64(imm))
            elif funct3 == 0x1:  # SLLI
                write = u64(a << shamt)
            elif funct3 == 0x5:
                if (inst >> 26) == 0x00:    # SRLI
                    write = a >> shamt
                elif (inst >> 26) == 0x10:  # SRAI
                    write = u64(sx(a, 64) >> shamt)
                else:
                    raise SystemExit("bad shift-imm funct7")
            else:
                raise SystemExit("bad OP-IMM funct3 %d" % funct3)

        elif opcode == 0x33:  # OP
            shamt = b & 0x3F
            if funct3 == 0x0:
                write = u64(a - b) if funct7 == 0x20 else u64(a + b)
            elif funct3 == 0x1:  # SLL
                write = u64(a << shamt)
            elif funct3 == 0x2:  # SLT
                write = 1 if sx(a, 64) < sx(b, 64) else 0
            elif funct3 == 0x3:  # SLTU
                write = 1 if a < b else 0
            elif funct3 == 0x4:  # XOR
                write = u64(a ^ b)
            elif funct3 == 0x5:
                if funct7 == 0x00:    # SRL
                    write = a >> shamt
                elif funct7 == 0x20:  # SRA
                    write = u64(sx(a, 64) >> shamt)
                else:
                    raise SystemExit("bad shift funct7")
            elif funct3 == 0x6:  # OR
                write = u64(a | b)
            elif funct3 == 0x7:  # AND
                write = u64(a & b)
            else:
                raise SystemExit("bad OP funct3 %d" % funct3)

        elif opcode == 0x1B:  # OP-IMM-32
            imm = sx(inst >> 20, 12)
            shamt = (inst >> 20) & 0x1F
            if funct3 == 0x0:    # ADDIW
                write = u64(sx((a + imm) & M32, 32))
            elif funct3 == 0x1:  # SLLIW
                write = u64(sx((a << shamt) & M32, 32))
            elif funct3 == 0x5:
                if (inst >> 25) == 0x00:    # SRLIW
                    write = u64(sx((a & M32) >> shamt, 32))
                elif (inst >> 25) == 0x20:  # SRAIW
                    write = u64(sx(sx(a & M32, 32) >> shamt, 32))
                else:
                    raise SystemExit("bad shift-imm-32 funct7")
            else:
                raise SystemExit("bad OP-IMM-32 funct3 %d" % funct3)

        elif opcode == 0x3B:  # OP-32
            shamt = b & 0x1F
            if funct3 == 0x0:
                if funct7 == 0x00:    # ADDW
                    write = u64(sx((a + b) & M32, 32))
                elif funct7 == 0x20:  # SUBW
                    write = u64(sx((a - b) & M32, 32))
                else:
                    raise SystemExit("bad OP-32 add/sub funct7")
            elif funct3 == 0x1:  # SLLW
                write = u64(sx((a << shamt) & M32, 32))
            elif funct3 == 0x5:
                if funct7 == 0x00:    # SRLW
                    write = u64(sx((a & M32) >> shamt, 32))
                elif funct7 == 0x20:  # SRAW
                    write = u64(sx(sx(a & M32, 32) >> shamt, 32))
                else:
                    raise SystemExit("bad OP-32 shift funct7")
            else:
                raise SystemExit("bad OP-32 funct3 %d" % funct3)

        elif opcode == 0x63:  # BRANCH
            imm = (((inst >> 31) & 1) << 12) | (((inst >> 7) & 1) << 11) \
                | (((inst >> 25) & 0x3F) << 5) | (((inst >> 8) & 0xF) << 1)
            imm = sx(imm, 13)
            if funct3 == 0x0:    # BEQ
                taken = a == b
            elif funct3 == 0x1:  # BNE
                taken = a != b
            elif funct3 == 0x4:  # BLT
                taken = sx(a, 64) < sx(b, 64)
            elif funct3 == 0x5:  # BGE
                taken = sx(a, 64) >= sx(b, 64)
            elif funct3 == 0x6:  # BLTU
                taken = a < b
            elif funct3 == 0x7:  # BGEU
                taken = a >= b
            else:
                raise SystemExit("bad BRANCH funct3 %d" % funct3)
            if taken:
                next_pc = pc + imm // 4

        elif opcode == 0x6F:  # JAL
            imm = (((inst >> 31) & 1) << 20) | (((inst >> 12) & 0xFF) << 12) \
                | (((inst >> 20) & 1) << 11) | (((inst >> 21) & 0x3FF) << 1)
            imm = sx(imm, 21)
            write = u64((pc + 1) * 4)
            next_pc = pc + imm // 4

        elif opcode == 0x67:  # JALR
            imm = sx(inst >> 20, 12)
            target = (u64(a + imm) & ~1) // 4
            write = u64((pc + 1) * 4)
            next_pc = target

        elif opcode == 0x73:  # SYSTEM: ECALL / EBREAK halt
            break

        else:
            raise SystemExit("unsupported opcode 0x%02x at pc %d" % (opcode, pc))

        if write is not None and rd != 0:
            regs[rd] = write
        regs[0] = 0
        pc = next_pc

    print("a0 = 0x%016x" % regs[10])
    print("steps = %d" % steps)
    for i in range(32):
        print("x%-2d = 0x%016x" % (i, regs[i]))


if __name__ == "__main__":
    main()
