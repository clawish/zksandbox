#!/usr/bin/env python3
"""F-18c independent from-spec oracle for Annex D.4 `number-formats` vectors.

Implements exact `toFixed` (A.4), `toPrecision`, `toExponential`, and exact
shortest round-trip radix `toString` directly with Python Fractions / integer
arithmetic.  It does not use lowering, the runtime library, or a JS engine.
With `--calls-json` it also emits every conversion call (binary64 operand/arg
bits + expected result or pinned fault message) for the Rust differential check.
"""
from __future__ import annotations
import importlib.util
import json
import math
import re
import struct
import sys
from fractions import Fraction
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.dont_write_bytecode = True
spec = importlib.util.spec_from_file_location("vector_oracle", HERE / "vector-oracle.py")
vo = importlib.util.module_from_spec(spec)
spec.loader.exec_module(vo)

SENTINEL = 0x7FF8000000000001

class UndefinedType: pass
UNDEF = UndefinedType()
class JsFault(Exception):
    def __init__(self, message): super().__init__(message); self.message = message
class ErrorVal:
    def __init__(self, message): self.message = message

def f2b(x: float) -> int:
    return struct.unpack('<Q', struct.pack('<d', x))[0]
def b2f(b: int) -> float:
    return struct.unpack('<d', struct.pack('<Q', b))[0]

def special(bits: int):
    ex = (bits >> 52) & 0x7FF; fr = bits & ((1 << 52) - 1)
    if ex != 0x7FF: return None
    return "NaN" if fr else ("-Infinity" if bits >> 63 else "Infinity")
def is_zero(bits: int) -> bool:
    return ((bits >> 52) & 0x7FF) == 0 and (bits & ((1 << 52) - 1)) == 0
def exact_parts(bits: int) -> Fraction:
    ex = (bits >> 52) & 0x7FF; fr = bits & ((1 << 52) - 1); neg = bits >> 63
    if ex == 0: m, e = fr, -1074
    else: m, e = fr | (1 << 52), ex - 1075
    v = Fraction(m) * (Fraction(2) ** e)
    return -v if neg else v

def arg_int_bits(bits: int):
    # ToIntegerOrInfinity of a binary64 number; sentinel denotes undefined (0 here).
    if bits == SENTINEL: return 0
    ex = (bits >> 52) & 0x7FF; fr = bits & ((1 << 52) - 1); neg = bits >> 63
    if ex == 0x7FF:
        if fr != 0: return 0
        return None
    e = ex - 1023
    if e < 0: return 0
    m = fr | (1 << 52)
    if e >= 20: return -(1 << 60) if neg else (1 << 60)
    v = m << (e - 52) if e >= 52 else m >> (52 - e)
    return -v if neg else v

def accumulate_scale(absval: Fraction, scale: int) -> Fraction:
    return absval * (Fraction(10) ** scale) if scale >= 0 else absval / (Fraction(10) ** (-scale))
def round_scaled_half_up(absval: Fraction, scale: int) -> int:
    y = accumulate_scale(absval, scale)
    q = y.numerator // y.denominator
    if y - q >= Fraction(1, 2): q += 1
    return q
def floor_log10(v: Fraction) -> int:
    e = len(str(v.numerator)) - len(str(v.denominator))
    def p10(i): return Fraction(10) ** i if i >= 0 else Fraction(1, 10 ** (-i))
    while v < p10(e): e -= 1
    while v >= p10(e + 1): e += 1
    return e

def py_to_fixed(bits: int, argb: int):
    f = arg_int_bits(argb)
    if f is None or f < 0 or f > 100:
        return ('ERR', 'toFixed digits out of range')
    sp = special(bits)
    if sp: return ('OK', sp)
    if is_zero(bits): return ('OK', '0' if f == 0 else '0.' + '0' * f)
    x = exact_parts(bits); neg = x < 0; av = abs(x)
    if av >= 10 ** 21: return ('OK', vo.format_a3(bits))
    n = round_scaled_half_up(av, f)
    ds = str(n)
    if f > 0:
        ds = ds.rjust(f + 1, '0')
        out = ds[:-f] + '.' + ds[-f:]
    else:
        out = ds
    return ('OK', ('-' if neg else '') + out)

def py_to_exponential(bits: int, argb: int):
    sp = special(bits)
    if sp: return ('OK', sp)
    f = arg_int_bits(argb)
    if f is None or f < 0 or f > 100:
        return ('ERR', 'precision out of range')
    if is_zero(bits):
        return ('OK', '0' + (('.' + '0' * f) if f > 0 else '') + 'e+0')
    x = exact_parts(bits); neg = x < 0; av = abs(x)
    e = floor_log10(av)
    n = round_scaled_half_up(av, f - e)
    ds = str(n)
    if len(ds) > f + 1:
        e += 1; ds = '1' + '0' * f
    else:
        ds = ds.rjust(f + 1, '0')
    m = ds[0] + (('.' + ds[1:]) if f > 0 else '')
    return ('OK', ('-' if neg else '') + m + 'e' + ('+' if e >= 0 else '-') + str(abs(e)))

def py_to_precision(bits: int, argb: int):
    if argb == SENTINEL:
        return ('OK', vo.format_a3(bits))
    sp = special(bits)
    if sp: return ('OK', sp)
    p = arg_int_bits(argb)
    if p is None or p < 1 or p > 100:
        return ('ERR', 'precision out of range')
    if is_zero(bits):
        return ('OK', '0' if p == 1 else '0.' + '0' * (p - 1))
    x = exact_parts(bits); neg = x < 0; av = abs(x)
    e = floor_log10(av)
    n = round_scaled_half_up(av, p - 1 - e)
    ds = str(n)
    if len(ds) > p:
        ds = ds[:p]; e += 1
    else:
        ds = ds.rjust(p, '0')
    if e < -6 or e >= p:
        m = ds[0] + (('.' + ds[1:]) if p > 1 else '')
        out = m + 'e' + ('+' if e >= 0 else '-') + str(abs(e))
    elif e == p - 1:
        out = ds
    elif e >= 0:
        out = ds[:e + 1] + '.' + ds[e + 1:]
    else:
        out = '0.' + '0' * (-e - 1) + ds
    return ('OK', ('-' if neg else '') + out)

def mag_val(mag: int) -> Fraction:
    ex = (mag >> 52) & 0x7FF; fr = mag & ((1 << 52) - 1)
    if ex == 0: return Fraction(fr) * (Fraction(2) ** -1074)
    return Fraction(fr | (1 << 52)) * (Fraction(2) ** (ex - 1075))

def py_to_radix(bits: int, argb: int):
    if argb == SENTINEL:
        r = 10
    else:
        r = arg_int_bits(argb)
        if r is None or r < 2 or r > 36:
            return ('ERR', 'radix out of range')
    if r == 10: return ('OK', vo.format_a3(bits))
    sp = special(bits)
    if sp: return ('OK', sp)
    if is_zero(bits): return ('OK', '0')
    neg = bits >> 63; mag = bits & ((1 << 63) - 1)
    x = mag_val(mag)
    prev = mag - 1 if mag > 1 else 0
    lower = (x + mag_val(prev)) / 2 if mag > 1 else x / 2
    if ((mag + 1) >> 52) & 0x7FF == 0x7FF:
        ex = (mag >> 52) & 0x7FF
        upper = x + (Fraction(2) ** (ex - 1075)) / 2
    else:
        upper = (x + mag_val(mag + 1)) / 2
    even = (mag & 1) == 0
    def ok(v):
        return (lower <= v <= upper) if even else (lower < v < upper)
    # n with r^(n-1) <= x < r^n
    e2 = _floor_log2(x)
    n = (e2 * 256) // _LOG2_Q8[r - 2] + 1
    while Fraction(r) ** (n - 1) > x: n -= 1
    while Fraction(r) ** n <= x: n += 1
    for k in range(1, 160):
        y = x * (Fraction(r) ** (k - n))
        lo = y.numerator // y.denominator
        cands = []
        for s in (lo, lo + 1):
            if s < r ** (k - 1) or s >= r ** k: continue
            v = Fraction(s) * (Fraction(r) ** (n - k))
            if ok(v): cands.append((s, v))
        if cands:
            if len(cands) == 2:
                # exact closest to x; tie -> even s (ECMAScript Note 2)
                d0 = abs(cands[0][1] - x); d1 = abs(cands[1][1] - x)
                if d0 == d1: best = cands[0] if cands[0][0] % 2 == 0 else cands[1]
                else: best = cands[0] if d0 < d1 else cands[1]
            else:
                best = cands[0]
            s = best[0]
            ds = ''
            while s:
                ds = '0123456789abcdefghijklmnopqrstuvwxyz'[s % r] + ds; s //= r
            ds = ds.rjust(k, '0')
            if n <= 0: out = '0.' + '0' * (-n) + ds
            elif n >= k: out = ds + '0' * (n - k)
            else: out = ds[:n] + '.' + ds[n:]
            return ('OK', ('-' if neg else '') + out)
    raise AssertionError('no shortest radix representation')

_LOG2_Q8 = [256,406,512,594,662,719,768,812,850,886,918,947,975,1000,1024,1046,1068,1087,1106,1124,1142,1158,1174,1189,1203,1217,1231,1244,1256,1268,1280,1291,1302,1313,1324]
def _floor_log2(x: Fraction) -> int:
    n, d = x.numerator, x.denominator
    e = n.bit_length() - d.bit_length()
    if Fraction(2) ** e > x: e -= 1
    if Fraction(2) ** (e + 1) <= x: e += 1
    return e

def to_number(v):
    if v is UNDEF: return float('nan')
    if v is None: return 0.0
    if isinstance(v, bool): return 1.0 if v else 0.0
    if isinstance(v, (int, float)): return float(v)
    if isinstance(v, str): return float(v.strip()) if v.strip() else 0.0
    raise JsFault('number conversion unsupported')

def to_arg_bits(v):
    if v is UNDEF: return SENTINEL
    if v is None: return f2b(0.0)
    if isinstance(v, bool): return f2b(1.0 if v else 0.0)
    if isinstance(v, (int, float)): return f2b(float(v))
    raise JsFault('unsupported numeric argument')
def to_string(v):
    if v is UNDEF: return 'undefined'
    if v is None: return 'null'
    if isinstance(v, bool): return 'true' if v else 'false'
    if isinstance(v, (int, float)): return vo.format_a3(f2b(float(v)))
    if isinstance(v, str): return v
    raise JsFault('unsupported String value')

TOKEN_RE = re.compile(r'''\s*(?:(//[^\n]*|/\*.*?\*/)|("(?:\\.|[^"\\])*")|(-?(?:\d+\.\d+|\d+|\.\d+)(?:[eE][+-]?\d+)?)|([A-Za-z_$][A-Za-z0-9_$]*)|([(){}\[\],.;:+\-]))''', re.S)
def tokenize(src):
    out=[]; i=0
    while i < len(src):
        m=TOKEN_RE.match(src,i)
        if not m:
            if src[i:].strip()=='': break
            raise JsFault(f"unsupported character at {src[i:i+20]!r}")
        i=m.end()
        if m.group(1): continue
        if m.group(2): out.append(('str', json.loads(m.group(2))))
        elif m.group(3): out.append(('num', float(m.group(3))))
        elif m.group(4): out.append(('id', m.group(4)))
        elif m.group(5): out.append(('p', m.group(5)))
    return out

class Parser:
    def __init__(self, toks): self.t=toks; self.i=0
    def peek(self): return self.t[self.i] if self.i < len(self.t) else (None,None)
    def pop(self):
        v=self.peek(); self.i+=1; return v
    def expect(self, val):
        tok=self.pop()
        if tok[1] != val: raise JsFault(f"expected {val}, got {tok}")
    def parse_expr(self):
        node=self.parse_unary()
        while self.peek()==('p','+'):
            self.pop(); node=('bin','+',node,self.parse_unary())
        return node
    def parse_unary(self):
        if self.peek()==('p','-'):
            self.pop(); return ('neg', self.parse_unary())
        return self.parse_postfix()
    def parse_postfix(self):
        node=self.parse_primary()
        while True:
            if self.peek()==('p','.'):
                self.pop(); name=self.pop()[1]; node=('member', node, name)
            elif self.peek()==('p','('):
                self.pop(); args=[]
                if self.peek()!=('p',')'):
                    args.append(self.parse_expr())
                    while self.peek()==('p',','):
                        self.pop(); args.append(self.parse_expr())
                self.expect(')'); node=('call', node, args)
            else: break
        return node
    def parse_primary(self):
        kind,val=self.pop()
        if kind=='num': return ('lit', val)
        if kind=='str': return ('lit', val)
        if kind=='id':
            if val=='true': return ('lit', True)
            if val=='false': return ('lit', False)
            if val=='null': return ('lit', None)
            if val=='undefined': return ('lit', UNDEF)
            if val=='NaN': return ('lit', float('nan'))
            if val=='Infinity': return ('lit', float('inf'))
            return ('var', val)
        if kind=='p' and val=='(':
            e=self.parse_expr(); self.expect(')'); return e
        if kind=='p' and val=='[':
            els=[]
            if self.peek()!=('p',']'):
                els.append(self.parse_expr())
                while self.peek()==('p',','):
                    self.pop(); els.append(self.parse_expr())
            self.expect(']'); return ('array', els)
        raise JsFault(f"unexpected token {(kind,val)}")

class Env(dict):
    def __missing__(self,k): raise JsFault(f"unknown variable {k}")

def eval_node(n, env, calls):
    k=n[0]
    if k=='lit': return n[1]
    if k=='var': return env[n[1]]
    if k=='array': return [eval_node(x, env, calls) for x in n[1]]
    if k=='neg':
        v=eval_node(n[1], env, calls)
        if isinstance(v,(int,float)) and not isinstance(v,bool): return -float(v)
        raise JsFault('unary - needs number')
    if k=='bin':
        a=eval_node(n[2], env, calls); b=eval_node(n[3], env, calls)
        if n[1]=='+':
            if isinstance(a,str) or isinstance(b,str): return to_string(a)+to_string(b)
            return float(to_number(a))+float(to_number(b))
        raise JsFault('unsupported binary op')
    if k=='member':
        obj=eval_node(n[1], env, calls); name=n[2]
        if isinstance(obj, ErrorVal) and name=='message': return obj.message
        return ('method', obj, name)
    if k=='call':
        callee=n[1]
        if callee[0]=='member':
            name=callee[2]
            obj=eval_node(callee[1], env, calls)
            args=[eval_node(a, env, calls) for a in n[2]]
            if not isinstance(obj,(int,float)) or isinstance(obj,bool):
                raise JsFault(f'number method {name} on non-number')
            xbits=f2b(float(obj))
            if not args: argb=SENTINEL
            else:
                a=args[0]
                argb=SENTINEL if a is UNDEF else to_arg_bits(a)
            if name=='toFixed': res=py_to_fixed(xbits,argb)
            elif name=='toPrecision': res=py_to_precision(xbits,argb)
            elif name=='toExponential': res=py_to_exponential(xbits,argb)
            elif name=='toString': res=py_to_radix(xbits,argb)
            else: raise JsFault(f'unsupported method {name}')
            calls.append({'method':name,'x':f'{xbits:016x}','arg':f'{argb:016x}',
                          'status':res[0],'value':res[1]})
            if res[0]=='ERR': raise JsFault(res[1])
            return res[1]
        raise JsFault('unsupported call')
    raise JsFault(f'unsupported node {k}')

def split_statements(src):
    out=[]; cur=''; depth=0; ins=None; esc=False; comment=False; line=False
    i=0
    while i < len(src):
        ch=src[i]
        if line:
            cur+=ch
            if ch=='\n': line=False
            i+=1; continue
        if comment:
            cur+=ch
            if src.startswith('*/',i): cur+='/' ; i+=2; comment=False
            else: i+=1
            continue
        if ins:
            cur+=ch
            if esc: esc=False
            elif ch=='\\': esc=True
            elif ch==ins: ins=None
            i+=1; continue
        if ch=='/' and src.startswith('//',i): cur+='//'; line=True; i+=2; continue
        if ch=='/' and src.startswith('/*',i): cur+='/*'; comment=True; i+=2; continue
        if ch in '"\'': ins=ch; cur+=ch; i+=1; continue
        if ch in '([{': depth+=1
        elif ch in ')]}': depth-=1
        if ch==';' and depth==0:
            if cur.strip(): out.append(cur.strip())
            cur=''
        else: cur+=ch
        i+=1
    if cur.strip(): out.append(cur.strip())
    return out

def eval_statements(src, env, outputs, calls):
    for stmt in split_statements(src):
        stmt=stmt.strip()
        if not stmt: continue
        m=re.match(r'^try\s*\{(.*)\}\s*catch\s*\(\s*([A-Za-z_$][A-Za-z0-9_$]*)\s*\)\s*\{(.*)\}$', stmt, re.S)
        if m:
            try:
                eval_statements(m.group(1), env, outputs, calls)
            except JsFault as e:
                env[m.group(2)]=ErrorVal(e.message)
                eval_statements(m.group(3), env, outputs, calls)
            continue
        if stmt.startswith('let ') or stmt.startswith('const '):
            _, rest = stmt.split(None,1)
            m=re.match(r'([A-Za-z_$][A-Za-z0-9_$]*)\s*=\s*(.*)$', rest, re.S)
            if not m: raise JsFault(f'bad declaration {stmt}')
            env[m.group(1)] = eval_node(Parser(tokenize(m.group(2))).parse_expr(), env, calls)
            continue
        m=re.match(r'([A-Za-z_$][A-Za-z0-9_$]*)\s*=\s*(.*)$', stmt, re.S)
        if m and not stmt.startswith('__call'):
            env[m.group(1)] = eval_node(Parser(tokenize(m.group(2))).parse_expr(), env, calls)
            continue
        m=re.match(r'__call\s*\(\s*"output\.write"\s*,\s*\[(.*)\]\s*\)$', stmt, re.S)
        if m:
            expr=Parser(tokenize(m.group(1))).parse_expr()
            outputs.append(to_string(eval_node(expr, env, calls)))
            continue
        eval_node(Parser(tokenize(stmt)).parse_expr(), env, calls)

def eval_script(src):
    env=Env(); outputs=[]; calls=[]
    eval_statements(src, env, outputs, calls)
    return ''.join(outputs).encode('utf-8'), calls

if __name__ == '__main__':
    args=sys.argv[1:]
    calls_mode=False
    if args and args[0]=='--calls-json': calls_mode=True; args=args[1:]
    if len(args)!=1:
        print('usage: f18-number-formats-oracle.py [--calls-json] <script.js>', file=sys.stderr); sys.exit(2)
    out, calls = eval_script(Path(args[0]).read_text())
    if calls_mode:
        print(json.dumps({'output_hex': out.hex(), 'calls': calls}, separators=(',',':')))
    else:
        sys.stdout.buffer.write(out)
