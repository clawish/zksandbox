#!/usr/bin/env python3
"""F-15c independent from-spec oracle for Annex D.2 `bigint` vectors.

Implements BigInt literals/operators/conversions/faults directly in Python
integers (no lowering, runtime, or JS engine) and emits operation/conversion
calls for the Rust `zkvm-bigint` differential check with `--calls-json`.
"""
from __future__ import annotations
import importlib.util
import json
import math
import re
import struct
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.dont_write_bytecode = True
spec = importlib.util.spec_from_file_location("vector_oracle", HERE / "vector-oracle.py")
vo = importlib.util.module_from_spec(spec); spec.loader.exec_module(vo)

SIGN = 1 << 63
def f2b(x: float) -> int: return struct.unpack('<Q', struct.pack('<d', x))[0]
def b2f(b: int) -> float: return struct.unpack('<d', struct.pack('<Q', b))[0]

class BigVal:
    __slots__ = ('v',)
    def __init__(self, v: int): self.v = int(v)
    def __repr__(self): return f'{self.v}n'
class Undefined: pass
UNDEF = Undefined()
class JsFault(Exception):
    def __init__(self, msg): super().__init__(msg); self.message = msg
class ErrorVal:
    def __init__(self, msg): self.message = msg

def is_num(v): return isinstance(v, float)
def is_big(v): return isinstance(v, BigVal)
def to_number(v):
    if isinstance(v, bool): return 1.0 if v else 0.0
    if is_num(v): return v
    if isinstance(v, BigVal): return big_to_float(v.v)
    if isinstance(v, str): return parse_float_str(v)
    if v is None: return 0.0
    if v is UNDEF: return float('nan')
    raise JsFault('invalid BigInt string')
def parse_float_str(s):
    t = s.strip()
    if t == '': return 0.0
    try: return float(t)
    except Exception: return float('nan')
def big_to_float(v: int) -> float:
    try: return float(v)
    except OverflowError: return float('-inf') if v < 0 else float('inf')
def to_string(v):
    if isinstance(v, str): return v
    if isinstance(v, bool): return 'true' if v else 'false'
    if is_num(v): return vo.format_a3(f2b(v))
    if is_big(v): return str(v.v)
    if v is None: return 'null'
    if v is UNDEF: return 'undefined'
    raise JsFault('unsupported String value')
def to_f64_bits(v):
    if isinstance(v, bool): return f2b(1.0 if v else 0.0)
    if is_num(v): return f2b(v)
    if v is None: return f2b(0.0)
    if v is UNDEF: return 0x7FF8000000000000
    if isinstance(v, str): return f2b(parse_float_str(v))
    if isinstance(v, BigVal): return f2b(big_to_float(v.v))
    raise JsFault('unsupported numeric arg')
def radix_arg(bits: int):
    if bits == 0x7FF8000000000001: return 10
    ex = (bits >> 52) & 0x7FF; fr = bits & ((1 << 52) - 1); neg = bits >> 63
    if ex == 0x7FF:
        return None
    e = ex - 1023
    if e < 0: v = 0
    elif e >= 20: v = -(1 << 60) if neg else (1 << 60)
    else:
        m = fr | (1 << 52)
        v = m << (e - 52) if e >= 52 else m >> (52 - e)
        v = -v if neg else v
    return v if 2 <= v <= 36 else None
DIGITS = '0123456789abcdefghijklmnopqrstuvwxyz'
def to_radix(v: int, radix: int) -> str:
    if v == 0: return '0'
    neg = v < 0; n = -v if neg else v; out = ''
    while n:
        n, r = divmod(n, radix)
        out = DIGITS[r] + out
    return ('-' if neg else '') + out

def parse_bigint_string(s: str):
    t = s.strip(' \t\n\r\x0b\x0c')
    if not t: raise JsFault('invalid BigInt string')
    sign = 1; i = 0
    if t[0] in '+-':
        if t[0] == '-': sign = -1
        i = 1
    if i >= len(t) or any(c < '0' or c > '9' for c in t[i:]):
        raise JsFault('invalid BigInt string')
    return BigVal(sign * int(t[i:]))

def record(calls, method, args, ok_val=None, err=None):
    calls.append({'method': method, 'args': [str(a) for a in args],
                  'status': 'ERR' if err is not None else 'OK',
                  'value': err if err is not None else str(ok_val)})

def big_bin(op, a, b, calls):
    av, bv = a.v, b.v
    method = {'+':'add','-':'sub','*':'mul','/':'div','%':'mod','**':'pow',
              '&':'and','|':'or','^':'xor','<<':'shl','>>':'shr'}[op]
    try:
        if op == '+': r = av + bv
        elif op == '-': r = av - bv
        elif op == '*': r = av * bv
        elif op in ('/', '%'):
            if bv == 0: raise JsFault('division by zero')
            q = abs(av) // abs(bv)
            if (av < 0) != (bv < 0): q = -q
            r = q if op == '/' else av - q * bv
        elif op == '**':
            if bv < 0: raise JsFault('exponent must be non-negative')
            if bv > 100000: raise JsFault('memory limit exceeded')
            r = av ** bv
        elif op == '&': r = av & bv
        elif op == '|': r = av | bv
        elif op == '^': r = av ^ bv
        elif op == '<<':
            if bv >= 0: r = av << bv
            else: r = av >> (-bv)
        elif op == '>>':
            if bv >= 0: r = av >> bv
            else: r = av << (-bv)
        else: raise JsFault('unsupported op')
    except JsFault as e:
        record(calls, method, [av, bv], err=e.message); raise
    record(calls, method, [av, bv], ok_val=r)
    return BigVal(r)

def big_cmp(a: BigVal, b: BigVal, calls):
    c = -1 if a.v < b.v else (1 if a.v > b.v else 0)
    record(calls, 'cmp', [a.v, b.v], ok_val=c)
    return c
def big_cmp_num(a: BigVal, b: float, calls):
    if math.isnan(b): c = 2
    else:
        # exact comparison int vs binary64 Fraction
        from fractions import Fraction
        if math.isinf(b): c = -1 if b > 0 else 1
        else:
            fv = Fraction(b)
            c = -1 if Fraction(a.v) < fv else (1 if Fraction(a.v) > fv else 0)
    record(calls, 'cmpf64', [a.v, f'{f2b(b):016x}'], ok_val=c)
    return c

def eval_binary(op, a, b, calls):
    if op == '+' and (isinstance(a, str) or isinstance(b, str)):
        return to_string(a) + to_string(b)
    if is_big(a) or is_big(b):
        if is_big(a) and is_big(b):
            if op == '>>>': raise JsFault('>>> on a bigint is a compile reject')
            if op in ('+','-','*','/','%','**','&','|','^','<<','>>'):
                return big_bin(op, a, b, calls)
            if op in ('==','===','!=','!==','<','>','<=','>='):
                c = big_cmp(a, b, calls)
                if op in ('==','==='): return c == 0
                if op in ('!=','!=='): return c != 0
                if op == '<': return c < 0
                if op == '>': return c > 0
                if op == '<=': return c <= 0
                return c >= 0
        if op in ('===', '!=='):
            return op == '!=='
        other = b if is_big(a) else a
        if is_num(other) or isinstance(other, bool):
            n = float(other) if not isinstance(other, bool) else (1.0 if other else 0.0)
            big = a if is_big(a) else b
            if op in ('==','!=','<','>','<=','>='):
                c = big_cmp_num(big, n, calls) if is_big(a) else -big_cmp_num(big, n, calls)
                # c is sign(a-b); for number-on-left big_cmp_num(big,num) = sign(big-num), neg implies sign(num-big)
                # For NaN result 2 -> neg -2, still all relations false except !=.
                if op == '==': return c == 0
                if op == '!=': return c != 0
                if op == '<': return c < 0
                if op == '>': return c > 0
                if op == '<=': return c <= 0
                if c == 2 or c == -2: return False
                return c >= 0
        if op in ('+','-','*','/','%','**','&','|','^','<<','>>'):
            record(calls, 'mixerr', [op], err='cannot mix BigInt and other types')
            raise JsFault('cannot mix BigInt and other types')
        raise JsFault('unsupported BigInt comparison')
    if isinstance(a, str) or isinstance(b, str):
        raise JsFault('unsupported string op')
    na, nb = to_number(a), to_number(b)
    if op == '+': return float(na + nb)
    if op == '-': return float(na - nb)
    if op == '*': return float(na * nb)
    if op == '/': return float(na / nb) if nb != 0 else (float('nan') if na == 0 or math.isnan(na) else math.copysign(float('inf'), na * nb))
    if op in ('==','==='): return na == nb
    if op in ('!=','!=='): return na != nb
    if op == '<': return na < nb
    if op == '>': return na > nb
    if op == '<=': return na <= nb
    if op == '>=': return na >= nb
    raise JsFault('unsupported number op')

TOKEN_RE = re.compile(r'''\s*(?:(//[^\n]*|/\*.*?\*/)|("(?:\\.|[^"\\])*")|((?:0[xX][0-9a-fA-F]+|0[oO][0-7]+|0[bB][01]+|\d+)n)|((?:\d+\.\d+|\d+|\.\d+)(?:[eE][+-]?\d+)?)|([A-Za-z_$][A-Za-z0-9_$]*)|(>>>=|===|!==|>>>|<<=|>>=|\*\*=|\+\+|--|\+=|-=|\*=|/=|%=|&=|\|=|\^=|<<|>>|<=|>=|==|!=|\*\*|[(){}\[\],.;:+*/%&|^~<>\-=]))''', re.S)
def tokenize(src):
    out=[]; i=0
    while i < len(src):
        m=TOKEN_RE.match(src,i)
        if not m:
            if src[i:].strip()=='' : break
            raise JsFault(f'unsupported character at {src[i:i+20]!r}')
        i=m.end()
        if m.group(1): continue
        if m.group(2): out.append(('str', json.loads(m.group(2))))
        elif m.group(3):
            raw=m.group(3)[:-1]
            out.append(('big', BigVal(int(raw, 0))))
        elif m.group(4): out.append(('num', float(m.group(4))))
        elif m.group(5): out.append(('id', m.group(5)))
        elif m.group(6): out.append(('p', m.group(6)))
    return out

PREC = {'|':2,'^':3,'&':4,'==':5,'!=':5,'===':5,'!==':5,'<':6,'>':6,'<=':6,'>=':6,
        '<<':7,'>>':7,'>>>':7,'+':8,'-':8,'*':9,'/':9,'%':9,'**':11}
class Parser:
    def __init__(self, toks): self.t=toks; self.i=0
    def peek(self): return self.t[self.i] if self.i < len(self.t) else (None,None)
    def pop(self):
        v=self.peek(); self.i+=1; return v
    def expect(self, val):
        tok=self.pop()
        if tok[1] != val: raise JsFault(f'expected {val}, got {tok}')
    def parse_expr(self, minp=0):
        node = self.parse_unary()
        while True:
            tok=self.peek()
            if tok[0] != 'p' or tok[1] not in PREC: break
            op=tok[1]; prec=PREC[op]
            if prec < minp: break
            self.pop()
            rhs=self.parse_expr(prec if op == '**' else prec+1)
            node=('bin', op, node, rhs)
        if minp == 0:
            tok = self.peek()
            if tok[0] == 'p' and tok[1] in ('=','+=','-=','*=','/=','%=','**=','&=','|=','^=','<<=','>>='):
                self.pop()
                return ('assign', tok[1], node, self.parse_expr(0))
        return node
    def parse_unary(self):
        tok=self.peek()
        if tok[0] == 'p' and tok[1] in ('++','--'):
            self.pop(); return ('update', tok[1], self.parse_unary(), True)
        if tok[0] == 'p' and tok[1] in ('-','+','~'):
            self.pop(); return ('un', tok[1], self.parse_unary())
        if tok == ('id','typeof'):
            self.pop(); return ('un','typeof', self.parse_unary())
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
            elif self.peek() in (('p','++'),('p','--')):
                op=self.pop()[1]; node=('update', op, node, False)
            else: break
        return node
    def parse_primary(self):
        kind,val=self.pop()
        if kind=='big': return ('lit', val)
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
        raise JsFault(f'unexpected token {(kind,val)}')

class Env(dict):
    def __missing__(self,k): raise JsFault(f'unknown variable {k}')

def eval_node(n, env, calls):
    k=n[0]
    if k=='lit': return n[1]
    if k=='var': return env[n[1]]
    if k=='un':
        op=n[1]
        if op=='typeof':
            v=eval_node(n[2], env, calls)
            if is_big(v): return 'bigint'
            if is_num(v): return 'number'
            if isinstance(v,str): return 'string'
            if isinstance(v,bool): return 'boolean'
            if v is UNDEF: return 'undefined'
            if isinstance(v, ErrorVal): return 'object'
            return 'object'
        v=eval_node(n[2], env, calls)
        if op=='-':
            if is_big(v):
                r=-v.v; record(calls, 'neg', [v.v], ok_val=r); return BigVal(r)
            if is_num(v): return -v
            if isinstance(v,bool): return float(-v)
            raise JsFault('unary - needs number')
        if op=='~':
            if is_big(v):
                r=~v.v; record(calls, 'not', [v.v], ok_val=r); return BigVal(r)
            raise JsFault('unsupported ~')
        if op=='+':
            if is_big(v): raise JsFault('unary + on a bigint is a compile reject')
            return float(to_number(v))
    if k=='assign':
        if n[2][0] != 'var': raise JsFault('assignment target not variable')
        name=n[2][1]; op=n[1]; rhs=eval_node(n[3], env, calls)
        if op == '=': env[name]=rhs; return rhs
        cur=env[name]
        bop={'+=':'+','-=':'-','*=':'*','/=':'/','%=':'%','**=':'**','&=':'&','|=':'|','^=':'^','<<=':'<<','>>=':'>>'}[op]
        res=eval_binary(bop, cur, rhs, calls); env[name]=res; return res
    if k=='update':
        if n[2][0] != 'var': raise JsFault('update target not variable')
        name=n[2][1]; old=env[name]
        if not is_big(old): raise JsFault('update needs bigint')
        newv=BigVal(old.v + (1 if n[1]=='++' else -1)); env[name]=newv
        return newv if n[3] else old
    if k=='bin':
        op=n[1]
        # short-circuit not needed for vectors
        a=eval_node(n[2], env, calls)
        if op=='**' and n[3][0]=='un' and n[3][1]=='-' and is_big(eval_node(n[3][2], env, calls)):
            raise JsFault('BigInt exponent must be non-negative (R-14 literal reject)')
        b=eval_node(n[3], env, calls)
        return eval_binary(op, a, b, calls)
    if k=='member':
        obj=eval_node(n[1], env, calls)
        if isinstance(obj, ErrorVal) and n[2]=='message': return obj.message
        return ('method', obj, n[2])
    if k=='call':
        callee, argnodes = n[1], n[2]
        args=[eval_node(x, env, calls) for x in argnodes]
        if callee[0]=='var':
            fn=callee[1]
            if fn=='String':
                return to_string(args[0])
            if fn=='Number':
                v=args[0]
                if is_big(v):
                    bits=f2b(big_to_float(v.v))
                    record(calls, 'tonum', [v.v], ok_val=f'{bits:016x}')
                    return b2f(bits)
                if is_num(v): return v
                if isinstance(v,bool): return 1.0 if v else 0.0
                if isinstance(v,str): return parse_float_str(v)
                raise JsFault('Number conversion unsupported')
            if fn=='BigInt':
                if len(args)!=1: raise JsFault('invalid BigInt string')
                v=args[0]
                if is_big(v): return v
                if isinstance(v,str):
                    try: r=parse_bigint_string(v)
                    except JsFault as e:
                        hx=v.encode().hex() or '-'
                        record(calls,'fromstr',[hx],err=e.message); raise
                    hx=v.encode().hex() or '-'
                    record(calls,'fromstr',[hx],ok_val=r.v); return r
                if v is UNDEF or v is None:
                    record(calls,'fromnum',['7ff8000000000000'],err='invalid BigInt string')
                    raise JsFault('invalid BigInt string')
                if isinstance(v,bool) or is_num(v):
                    nv=1.0 if isinstance(v,bool) else v
                    if not math.isfinite(nv) or not nv.is_integer():
                        record(calls,'fromnum',[f'{f2b(nv):016x}'],err='invalid BigInt string')
                        raise JsFault('invalid BigInt string')
                    r=BigVal(int(nv))
                    record(calls,'fromnum',[f'{f2b(nv):016x}'],ok_val=r.v); return r
                raise JsFault('invalid BigInt string')
            if fn=='JSON':
                raise JsFault('unsupported')
            raise JsFault(f'unknown function {fn}')
        if callee[0]=='member':
            name=callee[2]
            if callee[1][0]=='var' and callee[1][1]=='JSON' and name=='stringify':
                if len(args)!=1: raise JsFault('JSON.stringify arity')
                v=args[0]
                if is_big(v):
                    record(calls,'jsonbig',[v.v],err='cannot serialize a BigInt')
                    raise JsFault('cannot serialize a BigInt')
                raise JsFault('JSON.stringify unsupported')
            obj=eval_node(callee[1], env, calls)
            if is_big(obj):
                if name=='toString':
                    if len(args)>1: raise JsFault('BigInt.toString arity')
                    if not args: rbits=0x7FF8000000000001
                    else:
                        a=args[0]
                        rbits=0x7FF8000000000001 if a is UNDEF else to_f64_bits(a)
                    rad=radix_arg(rbits)
                    if rad is None:
                        record(calls,'tostring',[obj.v, 'bad'],err='radix out of range')
                        raise JsFault('radix out of range')
                    out=to_radix(obj.v, rad)
                    record(calls,'tostring',[obj.v, rad],ok_val=out)
                    return out
                raise JsFault(f'unsupported BigInt method {name}')
            if isinstance(obj, ErrorVal) and name=='message': return obj.message
            raise JsFault(f'unsupported method {name}')
        raise JsFault('unsupported call')
    raise JsFault(f'unsupported node {k}')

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

def eval_statements(src, env, outputs, calls):
    for stmt in split_statements(src):
        stmt=stmt.strip()
        if not stmt: continue
        m=re.match(r'^try\s*\{(.*)\}\s*catch\s*\(\s*([A-Za-z_$][A-Za-z0-9_$]*)\s*\)\s*\{(.*)\}$', stmt, re.S)
        if m:
            try: eval_statements(m.group(1), env, outputs, calls)
            except JsFault as e:
                env[m.group(2)] = ErrorVal(e.message)
                eval_statements(m.group(3), env, outputs, calls)
            continue
        if stmt.startswith('let ') or stmt.startswith('const '):
            _,rest=stmt.split(None,1)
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
    args=sys.argv[1:]; calls_mode=False
    if args and args[0]=='--calls-json': calls_mode=True; args=args[1:]
    if len(args)!=1:
        print('usage: f15-bigint-oracle.py [--calls-json] <script.js>', file=sys.stderr); sys.exit(2)
    out, calls = eval_script(Path(args[0]).read_text())
    if calls_mode:
        print(json.dumps({'output_hex': out.hex(), 'calls': calls}, separators=(',',':')))
    else:
        sys.stdout.buffer.write(out)
