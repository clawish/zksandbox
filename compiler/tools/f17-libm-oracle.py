#!/usr/bin/env python3
"""F-17b independent from-spec oracle for the released libm subset (`Math.cbrt`,
`Math.hypot`).  Uses exact Python integers/Fractions only; no runtime, lowering,
libm, or JS engine.  Emits every Math call's binary64 argument/result bits for
the Rust differential check with `--calls-json`."""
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

SIGN = 1 << 63
INF = 0x7FF0000000000000
NAN = 0x7FF8000000000000
FRAC = (1 << 52) - 1

def f2b(x: float) -> int:
    return struct.unpack('<Q', struct.pack('<d', x))[0]
def b2f(b: int) -> float:
    return struct.unpack('<d', struct.pack('<Q', b))[0]
def mag_val(mag: int) -> Fraction:
    ex = (mag >> 52) & 0x7FF; fr = mag & FRAC
    if ex == 0: return Fraction(fr) * (Fraction(2) ** -1074)
    return Fraction(fr | (1 << 52)) * (Fraction(2) ** (ex - 1075))

def root_round(x: Fraction, power: int) -> int:
    """Correctly rounded positive binary64 magnitude of x^(1/power), ties even."""
    lo, hi = 0, INF
    def le_value(c: int) -> bool:
        if c == INF: return True
        if c == 0: return False
        return x <= mag_val(c) ** power
    while lo + 1 < hi:
        mid = (lo + hi) // 2
        if le_value(mid): hi = mid
        else: lo = mid
    if hi == INF:
        threshold = Fraction((1 << 54) - 1) * (Fraction(2) ** 970)
        rhs = threshold ** power
    else:
        mv = (mag_val(lo) + mag_val(hi)) / 2 if lo > 0 else mag_val(hi) / 2
        rhs = mv ** power
    if x < rhs: return lo
    if x > rhs: return hi
    return lo if (lo & 1) == 0 else hi

def py_cbrt(bits: int) -> int:
    ex = (bits >> 52) & 0x7FF; fr = bits & FRAC
    if ex == 0x7FF:
        return NAN if fr else bits
    if (bits & ~SIGN) == 0:
        return bits
    neg = bits & SIGN
    r = root_round(mag_val(bits & ~SIGN), 3)
    return (neg | r) if r else r

def py_hypot(args: list[int]) -> int:
    has_inf = has_nan = False
    total = Fraction(0)
    for bits in args:
        if (bits >> 52) & 0x7FF == 0x7FF:
            if bits & FRAC: has_nan = True
            else: has_inf = True
        elif (bits & ~SIGN) != 0:
            v = mag_val(bits & ~SIGN)
            total += v * v
    if has_inf: return INF
    if has_nan: return NAN
    if total == 0: return 0
    return root_round(total, 2)

def to_string(v):
    if isinstance(v, str): return v
    if isinstance(v, bool): return 'true' if v else 'false'
    if isinstance(v, (int, float)):
        return vo.format_a3(f2b(float(v)))
    raise ValueError(f'unsupported value {v!r}')

TOKEN_RE = re.compile(r'''\s*(?:(//[^\n]*|/\*.*?\*/)|("(?:\\.|[^"\\])*")|(-?(?:\d+\.\d+|\d+|\.\d+)(?:[eE][+-]?\d+)?)|([A-Za-z_$][A-Za-z0-9_$]*)|([(),.;+\-]))''', re.S)
def tokenize(src: str):
    out=[]; i=0
    while i < len(src):
        m=TOKEN_RE.match(src,i)
        if not m:
            if src[i:].strip()=='' : break
            raise ValueError(f'unsupported character at {src[i:i+20]!r}')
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
        if tok[1] != val: raise ValueError(f'expected {val}, got {tok}')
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
            if val=='undefined': return ('lit', float('nan'))
            if val=='NaN': return ('lit', float('nan'))
            if val=='Infinity': return ('lit', float('inf'))
            return ('var', val)
        if kind=='p' and val=='(':
            e=self.parse_expr(); self.expect(')'); return e
        raise ValueError(f'unexpected token {(kind,val)}')

class Env(dict):
    def __missing__(self,k): raise ValueError(f'unknown variable {k}')

def eval_node(n, env, calls):
    k=n[0]
    if k=='lit': return n[1]
    if k=='var': return env[n[1]]
    if k=='neg':
        v=eval_node(n[1], env, calls)
        if isinstance(v,(int,float)) and not isinstance(v,bool): return -float(v)
        raise ValueError('unary - needs number')
    if k=='member':
        return ('method', eval_node(n[1], env, calls), n[2])
    if k=='bin':
        a=eval_node(n[2], env, calls); b=eval_node(n[3], env, calls)
        if n[1]=='+' and (isinstance(a,str) or isinstance(b,str)):
            return to_string(a)+to_string(b)
        raise ValueError('unsupported binary op')
    if k=='call':
        callee=n[1]
        if callee[0]=='var' and callee[1]=='String':
            args=[eval_node(a, env, calls) for a in n[2]]
            if len(args)!=1: raise ValueError('String arity')
            return to_string(args[0])
        if callee[0]=='member' and callee[1][0]=='var' and callee[1][1]=='Math':
            method=callee[2]
            args=[eval_node(a, env, calls) for a in n[2]]
            for a in args:
                if not isinstance(a,(int,float)) or isinstance(a,bool):
                    raise ValueError('libm arguments must be numbers')
            bits=[f2b(float(a)) for a in args]
            if method=='cbrt':
                if len(bits)!=1: raise ValueError('cbrt arity')
                r=py_cbrt(bits[0])
            elif method=='hypot':
                r=py_hypot(bits)
            else:
                raise ValueError(f'unreleased Math.{method}')
            calls.append({'method':method,'args':[f'{x:016x}' for x in bits],'result':f'{r:016x}'})
            return b2f(r)
        raise ValueError('unsupported call')
    raise ValueError(f'unsupported node {k}')

def split_statements(src):
    out=[]; cur=''; depth=0; ins=None; esc=False; i=0
    while i<len(src):
        ch=src[i]
        if ins:
            cur+=ch
            if esc: esc=False
            elif ch=='\\': esc=True
            elif ch==ins: ins=None
            i+=1; continue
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

def eval_script(src):
    env=Env(); outputs=[]; calls=[]
    for stmt in split_statements(src):
        stmt=stmt.strip()
        if not stmt or stmt.startswith('//'): continue
        if stmt.startswith('let ') or stmt.startswith('const '):
            _, rest = stmt.split(None,1)
            m=re.match(r'([A-Za-z_$][A-Za-z0-9_$]*)\s*=\s*(.*)$', rest, re.S)
            if not m: raise ValueError(f'bad declaration {stmt}')
            env[m.group(1)] = eval_node(Parser(tokenize(m.group(2))).parse_expr(), env, calls)
            continue
        m=re.match(r'([A-Za-z_$][A-Za-z0-9_$]*)\s*=\s*(.*)$', stmt, re.S)
        if m and not stmt.startswith('__call'):
            env[m.group(1)] = eval_node(Parser(tokenize(m.group(2))).parse_expr(), env, calls)
            continue
        m=re.match(r'__call\s*\(\s*"output\.write"\s*,\s*\[(.*)\]\s*\)$', stmt, re.S)
        if m:
            expr=Parser(tokenize(m.group(1))).parse_expr()
            val=eval_node(expr, env, calls)
            outputs.append(to_string(val))
            continue
        eval_node(Parser(tokenize(stmt)).parse_expr(), env, calls)
    return ''.join(outputs).encode('utf-8'), calls

if __name__ == '__main__':
    args=sys.argv[1:]
    calls_mode=False
    if args and args[0]=='--calls-json': calls_mode=True; args=args[1:]
    if len(args)!=1:
        print('usage: f17-libm-oracle.py [--calls-json] <script.js>', file=sys.stderr); sys.exit(2)
    out, calls = eval_script(Path(args[0]).read_text())
    if calls_mode:
        print(json.dumps({'output_hex': out.hex(), 'calls': calls}, separators=(',',':')))
    else:
        sys.stdout.buffer.write(out)
