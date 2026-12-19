#!/usr/bin/env python3
"""F-14b independent from-spec oracle for Annex D.1 Map/Set vectors.

Evaluates a small declarative subset of the vector scripts with the Annex D.1
surface (array-returning keys/values/entries, SameValueZero, insertion order)
directly in Python.  It does not use the lowering, the runtime library, or a
JS engine.  Only the constructs used by oracle:true map-set vectors are parsed.
"""
from __future__ import annotations
import importlib.util
import json
import re
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("vector_oracle", HERE / "vector-oracle.py")
vo = importlib.util.module_from_spec(spec)
spec.loader.exec_module(vo)

class UndefinedType: pass
UNDEF = UndefinedType()
class MapObj:
    def __init__(self, entries=()):
        self.entries = []  # [key, value] (key original canonicalized -0? Annex SameValueZero; NaN stored NaN)
        for k, v in entries: self.set(k, v)
    def _find(self, k):
        if not is_primitive(k): raise JsError("map key must be a primitive")
        for i, (ek, _) in enumerate(self.entries):
            if svz_eq(ek, k): return i
        return -1
    def set(self, k, v):
        if not is_primitive(k): raise JsError("map key must be a primitive")
        i = self._find(k)
        if i >= 0: self.entries[i][1] = v
        else: self.entries.append([k, v])
        return self
    def get(self, k):
        i = self._find(k)
        return self.entries[i][1] if i >= 0 else UNDEF
    def has(self, k): return self._find(k) >= 0
    def delete(self, k):
        i = self._find(k)
        if i < 0: return False
        self.entries.pop(i); return True
    def clear(self): self.entries.clear(); return UNDEF
    def keys(self): return [k for k, _ in self.entries]
    def values(self): return [v for _, v in self.entries]
    def entries_arr(self): return [[k, v] for k, v in self.entries]
class SetObj:
    def __init__(self, values=()):
        self.entries = []
        for v in values: self.add(v)
    def _find(self, v):
        if not is_primitive(v): raise JsError("map key must be a primitive")
        for i, e in enumerate(self.entries):
            if svz_eq(e, v): return i
        return -1
    def add(self, v):
        if not is_primitive(v): raise JsError("map key must be a primitive")
        if self._find(v) < 0: self.entries.append(v)
        return self
    def has(self, v): return self._find(v) >= 0
    def delete(self, v):
        i = self._find(v)
        if i < 0: return False
        self.entries.pop(i); return True
    def clear(self): self.entries.clear(); return UNDEF
    def values(self): return list(self.entries)
class JsError(Exception): pass

def is_primitive(v):
    return v is None or v is UNDEF or isinstance(v, (bool, int, float, str))
def is_num(v): return isinstance(v, (int, float)) and not isinstance(v, bool)
def is_nan(v): return is_num(v) and v != v
def svz_eq(a, b):
    if is_nan(a) and is_nan(b): return True
    if is_num(a) and is_num(b): return a == b  # +0 == -0
    if type(a) is not type(b): return False
    return a == b

def num_to_str(v):
    x = float(v)
    bits = vo.f2b(x)
    return vo.format_a3(bits)

def to_string(v):
    if v is UNDEF: return "undefined"
    if v is None: return "null"
    if isinstance(v, bool): return "true" if v else "false"
    if is_num(v): return num_to_str(v)
    if isinstance(v, str): return v
    if isinstance(v, list): return ",".join("" if x is None or x is UNDEF else to_string(x) for x in v)
    raise JsError("String(Map/Set) unsupported")

def json_stringify(v):
    if isinstance(v, (MapObj, SetObj)): raise JsError("shape mismatch: value does not conform to declared shape")
    if v is UNDEF or is_nan(v): return "null"
    if v is None: return "null"
    if isinstance(v, bool): return "true" if v else "false"
    if is_num(v):
        if v == float("inf") or v == float("-inf"): return "null"
        return num_to_str(v)
    if isinstance(v, str):
        return json.dumps(v, ensure_ascii=False, separators=(",", ":"))
    if isinstance(v, list):
        return "[" + ",".join(json_stringify(x) for x in v) + "]"
    raise JsError("JSON stringify unsupported value")

TOKEN_RE = re.compile(r'''\s*(?:(//[^\n]*|/\*.*?\*/)|("(?:\\.|[^"\\])*")|(-?(?:\d+\.\d+|\d+|\.\d+)(?:[eE][+-]?\d+)?)|([A-Za-z_$][A-Za-z0-9_$]*)|([(){}\[\],.;:+\-]))''', re.S)

def tokenize(src):
    out=[]; i=0
    while i < len(src):
        m=TOKEN_RE.match(src,i)
        if not m:
            if src[i:].strip()=='' : break
            raise JsError(f"unsupported character at {src[i:i+20]!r}")
        i=m.end()
        if m.group(1): continue
        if m.group(2): out.append(('str', json.loads(m.group(2))))
        elif m.group(3):
            t=m.group(3)
            out.append(('num', float(t) if any(c in t for c in '.eE') or t.endswith('.') else int(t)))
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
        if tok[1] != val: raise JsError(f"expected {val}, got {tok}")
    def parse_expr(self):
        node=self.parse_unary()
        while self.peek()==('p','+'):
            self.pop(); rhs=self.parse_unary(); node=('bin','+',node,rhs)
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
            elif self.peek()==('p','['):
                self.pop(); idx=self.parse_expr(); self.expect(']'); node=('index', node, idx)
            else: break
        return node
    def parse_primary(self):
        tok=self.pop()
        kind,val=tok
        if kind=='num': return ('lit', val)
        if kind=='str': return ('lit', val)
        if kind=='id':
            if val=='true': return ('lit', True)
            if val=='false': return ('lit', False)
            if val=='null': return ('lit', None)
            if val=='undefined': return ('lit', UNDEF)
            if val=='new':
                cls=self.pop()[1]; self.expect('('); args=[]
                if self.peek()!=('p',')'):
                    args.append(self.parse_expr())
                    while self.peek()==('p',','):
                        self.pop(); args.append(self.parse_expr())
                self.expect(')')
                return ('new', cls, args)
            return ('var', val)
        if kind=='p' and val=='[':
            els=[]
            if self.peek()!=('p',']'):
                els.append(self.parse_expr())
                while self.peek()==('p',','):
                    self.pop(); els.append(self.parse_expr())
            self.expect(']'); return ('array', els)
        if kind=='p' and val=='(':
            e=self.parse_expr(); self.expect(')'); return e
        raise JsError(f"unexpected token {tok}")

class Env(dict):
    def __missing__(self,k):
        raise JsError(f"unknown variable {k}")

def eval_node(n, env, out):
    k=n[0]
    if k=='lit': return n[1]
    if k=='var':
        name=n[1]
        if name=='NaN': return float('nan')
        if name=='Infinity': return float('inf')
        return env[name]
    if k=='array': return [eval_node(x, env, out) for x in n[1]]
    if k=='neg':
        v=eval_node(n[1], env, out); return -v
    if k=='bin':
        a=eval_node(n[2], env, out); b=eval_node(n[3], env, out)
        if n[1]=='+':
            if isinstance(a,str) or isinstance(b,str): return to_string(a)+to_string(b)
            return a+b
        raise JsError("unsupported binary op")
    if k=='new':
        cls,args=n[1],n[2]
        if cls=='Map':
            if not args: return MapObj()
            arr=eval_node(args[0], env, out)
            if not isinstance(arr, list): raise JsError("Map entries must be array")
            entries=[]
            for pair in arr:
                if not isinstance(pair, list) or len(pair)!=2: raise JsError("Map entry must be [k,v]")
                entries.append((pair[0], pair[1]))
            return MapObj(entries)
        if cls=='Set':
            if not args: return SetObj()
            arr=eval_node(args[0], env, out)
            if not isinstance(arr, list): raise JsError("Set values must be array")
            return SetObj(arr)
        raise JsError(f"unsupported constructor {cls}")
    if k=='member':
        obj=eval_node(n[1], env, out); name=n[2]
        if isinstance(obj,(MapObj,SetObj)) and name=='size': return len(obj.entries)
        if isinstance(obj,list) and name=='length': return len(obj)
        return ('method', obj, name)
    if k=='index':
        arr=eval_node(n[1], env, out); idx=eval_node(n[2], env, out)
        if not isinstance(arr,list): raise JsError("index on non-array")
        i=int(idx)
        return arr[i] if 0 <= i < len(arr) else UNDEF
    if k=='call':
        callee=n[1]; args=[eval_node(a, env, out) for a in n[2]]
        if callee[0]=='var':
            fn=callee[1]
            if fn=='String': return to_string(args[0])
            if fn=='__call':
                # __call('output.write',[expr]) requires AST arg literal array; handled specially
                raise JsError("__call only as statement")
            if fn=='JSON': raise JsError("unsupported JSON call")
            raise JsError(f"unknown function {fn}")
        if callee[0]=='member':
            name=callee[2]
            if callee[1][0]=='var' and callee[1][1]=='JSON' and name=='stringify':
                return json_stringify(args[0])
            obj=eval_node(callee[1], env, out)
            if isinstance(obj, MapObj):
                if name=='set': return obj.set(args[0], args[1])
                if name=='get': return obj.get(args[0])
                if name=='has': return obj.has(args[0])
                if name=='delete': return obj.delete(args[0])
                if name=='clear': return obj.clear()
                if name=='keys': return obj.keys()
                if name=='values': return obj.values()
                if name=='entries': return obj.entries_arr()
            if isinstance(obj, SetObj):
                if name=='add': return obj.add(args[0])
                if name=='has': return obj.has(args[0])
                if name=='delete': return obj.delete(args[0])
                if name=='clear': return obj.clear()
                if name=='values': return obj.values()
            raise JsError(f"unsupported method {name}")
        raise JsError("unsupported call")
    raise JsError(f"unsupported node {k}")

def split_statements(src):
    # line-oriented split on top-level semicolons (oracle scripts are simple)
    out=[]; cur=''; depth=0; ins=None; esc=False
    for ch in src:
        if ins:
            cur+=ch
            if esc: esc=False
            elif ch=='\\': esc=True
            elif ch==ins: ins=None
            continue
        if ch in '"\'': ins=ch; cur+=ch; continue
        if ch in '([{': depth+=1
        elif ch in ')]}': depth-=1
        if ch==';' and depth==0:
            if cur.strip(): out.append(cur.strip())
            cur=''
        else: cur+=ch
    if cur.strip(): out.append(cur.strip())
    return out

def accept_output_arg(arg_node, env, out_exprs):
    if arg_node[0] != 'array' or len(arg_node[1]) != 1:
        raise JsError("output.write expects [expr]")
    val = eval_node(arg_node[1][0], env, out_exprs)
    out_exprs.append(to_string(val))

def eval_script(src):
    env=Env(); outputs=[]
    for stmt in split_statements(src):
        stmt=stmt.strip()
        if not stmt or stmt.startswith('//'): continue
        if stmt.startswith('let ') or stmt.startswith('const '):
            kind, rest = stmt.split(None,1)
            m=re.match(r'([A-Za-z_$][A-Za-z0-9_$]*)\s*=\s*(.*)$', rest, re.S)
            if not m: raise JsError(f"bad declaration {stmt}")
            env[m.group(1)] = eval_node(Parser(tokenize(m.group(2))).parse_expr(), env, outputs)
            continue
        # assignment name = expr
        m=re.match(r'([A-Za-z_$][A-Za-z0-9_$]*)\s*=\s*(.*)$', stmt, re.S)
        if m:
            env[m.group(1)] = eval_node(Parser(tokenize(m.group(2))).parse_expr(), env, outputs)
            continue
        # __call("output.write",[expr])
        m=re.match(r'__call\s*\(\s*"output\.write"\s*,\s*\[(.*)\]\s*\)$', stmt, re.S)
        if m:
            expr=Parser(tokenize(m.group(1))).parse_expr()
            outputs.append(to_string(eval_node(expr, env, outputs)))
            continue
        # expression statement: method calls e.g. m.set(...); chain
        p=Parser(tokenize(stmt))
        eval_node(p.parse_expr(), env, outputs)
    return "".join(outputs).encode('utf-8')

if __name__ == '__main__':
    if len(sys.argv) != 2:
        print("usage: f14-map-set-oracle.py <script.js>", file=sys.stderr); sys.exit(2)
    sys.stdout.buffer.write(eval_script(Path(sys.argv[1]).read_text()))
