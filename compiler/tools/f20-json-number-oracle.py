#!/usr/bin/env python3
"""F-20a independent oracle for canonical JSON number serialization vectors.

Evaluates a tiny straight-line script subset (numeric lets + output.write with
string concatenation and JSON.stringify of numeric/primitive literals) using
exact binary64 inputs and annex A.3 `vector-oracle.format_a3` (Python exact
rational shortest-roundtrip formatter).  No lowering/runtime/JS engine is used.
"""
from __future__ import annotations
import ast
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

def f2b(x: float) -> int: return struct.unpack('<Q', struct.pack('<d', x))[0]

class Undefined: pass
UNDEF = Undefined()

def eval_numeric(expr: str, env):
    tree = ast.parse(expr.strip(), mode='eval')
    def ev(n):
        if isinstance(n, ast.Expression): return ev(n.body)
        if isinstance(n, ast.Constant) and isinstance(n.value, (int, float)) and not isinstance(n.value, bool):
            return float(n.value)
        if isinstance(n, ast.Name):
            if n.id in env: return env[n.id]
            if n.id == 'NaN': return float('nan')
            if n.id == 'Infinity': return float('inf')
            raise ValueError(f'unknown var {n.id}')
        if isinstance(n, ast.UnaryOp) and isinstance(n.op, (ast.UAdd, ast.USub)):
            v = ev(n.operand); return v if isinstance(n.op, ast.UAdd) else -v
        if isinstance(n, ast.BinOp):
            a, b = ev(n.left), ev(n.right)
            if isinstance(n.op, ast.Add): return a + b
            if isinstance(n.op, ast.Sub): return a - b
            if isinstance(n.op, ast.Mult): return a * b
            if isinstance(n.op, ast.Div): return a / b if b != 0 else (float('nan') if a == 0 else math.copysign(float('inf'), a * b))
            if isinstance(n.op, ast.Mod): return math.fmod(a, b)
            raise ValueError('unsupported op')
        raise ValueError(f'unsupported numeric expr {ast.dump(n)}')
    return ev(tree)

def split_top_plus(s: str):
    parts=[]; cur=''; depth=0; ins=None; esc=False; i=0
    while i < len(s):
        ch=s[i]
        if ins:
            cur+=ch
            if esc: esc=False
            elif ch=='\\': esc=True
            elif ch==ins: ins=None
            i+=1; continue
        if ch in '"\'': ins=ch; cur+=ch; i+=1; continue
        if ch in '([{': depth+=1
        elif ch in ')]}': depth-=1
        if ch=='+' and depth==0:
            parts.append(cur.strip()); cur=''
        else: cur+=ch
        i+=1
    if cur.strip(): parts.append(cur.strip())
    return parts

def js_json_string(s: str) -> str:
    out='"'
    for ch in s:
        cp=ord(ch)
        if ch=='"': out+='\\"'
        elif ch=='\\': out+='\\\\'
        elif cp==8: out+='\\b'
        elif cp==12: out+='\\f'
        elif cp==10: out+='\\n'
        elif cp==13: out+='\\r'
        elif cp==9: out+='\\t'
        elif cp<0x20: out+=f'\\u{cp:04x}'
        else: out+=ch
    return out+'"'

def json_value(v):
    if isinstance(v, float):
        if not math.isfinite(v): return 'null'
        return vo.format_a3(f2b(v))
    if isinstance(v, str): return js_json_string(v)
    if isinstance(v, bool): return 'true' if v else 'false'
    if v is None: return 'null'
    raise ValueError('unsupported JSON value')

def eval_json_stringify(arg: str, env):
    t=arg.strip()
    if (t.startswith('"') and t.endswith('"')) or (t.startswith("'") and t.endswith("'")):
        lit=json.loads(t) if t.startswith('"') else t[1:-1]
        return js_json_string(lit)
    if t=='true' or t=='false' or t=='null':
        return t
    return json_value(eval_numeric(t, env))

def eval_output_expr(expr: str, env):
    out=''
    for term in split_top_plus(expr):
        m=re.fullmatch(r'JSON\s*\.\s*stringify\s*\((.*)\)', term, re.S)
        if m:
            out += eval_json_stringify(m.group(1), env)
            continue
        m=re.fullmatch(r'"((?:\\.|[^"\\])*)"', term, re.S)
        if m:
            out += json.loads('"'+m.group(1)+'"')
            continue
        # plain numeric to_string (not used by vectors)
        raise ValueError(f'unsupported output term {term!r}')
    return out

def eval_script(src: str) -> bytes:
    env={}; outputs=[]
    for raw in src.split(';'):
        st=raw.strip()
        if not st: continue
        m=re.match(r'^(?:let|const)\s+([A-Za-z_$][A-Za-z0-9_$]*)\s*=\s*(.*)$', st, re.S)
        if m:
            expr=m.group(2)
            if (expr.strip().startswith('"') and expr.strip().endswith('"')):
                env[m.group(1)] = json.loads(expr.strip())
            else:
                env[m.group(1)] = eval_numeric(expr, env)
            continue
        m=re.match(r'^__call\s*\(\s*"output\.write"\s*,\s*\[(.*)\]\s*\)$', st, re.S)
        if m:
            outputs.append(eval_output_expr(m.group(1), env))
            continue
        raise ValueError(f'unsupported statement {st!r}')
    return ''.join(outputs).encode('utf-8')

if __name__ == '__main__':
    if len(sys.argv)!=2:
        print('usage: f20-json-number-oracle.py <script.js>', file=sys.stderr); sys.exit(2)
    sys.stdout.buffer.write(eval_script(Path(sys.argv[1]).read_text()))
