#!/usr/bin/env node
// F-03.2: minimal PJS AST -> canonical WASM (MVP) lowering, numeric core.
// Covers: function declarations (f64 params/result), const/let numeric locals,
// number literals, + - * / comparisons, if/else, while, return, calls, assignment.
import fs from 'node:fs';
import * as acorn from '../parser/node_modules/acorn/dist/acorn.mjs';

const [entry, out] = process.argv.slice(2);
if (!entry || !out) { console.error('usage: lower.mjs <script.js> <out.wasm>'); process.exit(2); }

function fail(msg) { console.error(`lower error: ${msg}`); process.exit(1); }
const src = fs.readFileSync(entry, 'utf8');
let ast;
try { ast = acorn.parse(src, { ecmaVersion: 'latest', sourceType: 'script', locations: true }); }
catch (e) { fail(`syntax: ${e.message}`); }

// ---- LEB / sections -------------------------------------------------------
function uleb(v) {
  v = v >>> 0; const out = [];
  do { let b = v & 0x7f; v >>>= 7; if (v) b |= 0x80; out.push(b); } while (v);
  return out;
}
function sleb(v) {
  v = v | 0; const out = [];
  while (true) {
    const b = v & 0x7f; v >>= 7;
    const sign = b & 0x40;
    const done = (v === 0 && !sign) || (v === -1 && sign);
    out.push(done ? b : (b | 0x80));
    if (done) break;
  }
  return out;
}
function uleb64(v) {
  let x = typeof v === 'bigint' ? v : BigInt(v);
  const out = [];
  do { let b = Number(x & 0x7fn); x >>= 7n; if (x) b |= 0x80; out.push(b); } while (x);
  return out;
}
function sleb64(v) {
  let x = typeof v === 'bigint' ? v : BigInt(v);
  const out = [];
  while (true) {
    const b = Number(x & 0x7fn); x >>= 7n;
    const sign = b & 0x40;
    const done = (x === 0n && !sign) || (x === -1n && sign);
    out.push(done ? b : (b | 0x80));
    if (done) break;
  }
  return out;
}
const I64 = (v) => [0x42, ...sleb64(v)];
const I64_ADD = 0x7c, I64_SUB = 0x7d, I64_MUL = 0x7e, I64_SHL = 0x86;
const I64_EXT = 0xac;
function f64bytes(x) { const b = Buffer.alloc(8); b.writeDoubleLE(x); return [...b]; }
function str(s) { const b = Buffer.from(s, 'utf8'); return [...uleb(b.length), ...b]; }
function section(id, payload) { return [id, ...uleb(payload.length), ...payload]; }

// ---- compiler state -------------------------------------------------------
const ARRAY_CB_ARITY = { map: 3, filter: 3, forEach: 3, some: 3, every: 3, find: 3, findIndex: 3, reduce: 4 };
const callbackFuncs = new Map(); // callback AST node -> synthetic function entry
const funcs = []; // {name, node, paramTypes, typeKey, synthetic?}
const funcIndex = new Map();
let syntheticCounter = 0;

function scanCallbacks(node) {
  if (!node || typeof node !== 'object') return;
  if (Array.isArray(node)) { for (const x of node) scanCallbacks(x); return; }
  if (node.type === 'CallExpression' && node.callee && node.callee.type === 'MemberExpression' &&
      !node.callee.computed && node.callee.property && node.callee.property.type === 'Identifier') {
    const method = node.callee.property.name;
    const arity = ARRAY_CB_ARITY[method];
    if (arity) {
      const cbArg = method === 'reduce' ? node.arguments[0] : node.arguments[0];
      if (cbArg && (cbArg.type === 'ArrowFunctionExpression' || cbArg.type === 'FunctionExpression')) {
        if (cbArg.async || cbArg.generator) fail(`${method} callback cannot be async/generator`);
        // Normalize params to exactly `arity` identifiers.
        const params = [];
        const paramTypes = [];
        const provided = cbArg.params || [];
        if (provided.length > arity) fail(`${method} callback has too many parameters`);
        for (let i = 0; i < arity; i++) {
          const src = provided[i];
          let name;
          if (src) {
            if (src.type !== 'Identifier') fail(`${method} callback parameters must be identifiers`);
            name = src.name;
          } else {
            name = `__cbarg${syntheticCounter}_${i}`;
          }
          params.push({ type: 'Identifier', name });
          paramTypes.push(i === arity - 1 ? 'array' : 'f64');
        }
        let body;
        if (cbArg.body.type === 'BlockStatement') body = cbArg.body;
        else body = { type: 'BlockStatement', body: [{ type: 'ReturnStatement', argument: cbArg.body }] };
        const synthNode = {
          type: 'FunctionDeclaration',
          id: { type: 'Identifier', name: `__callback_${syntheticCounter}` },
          params,
          body,
          _paramTypes: paramTypes,
        };
        const name = synthNode.id.name;
        const entry = {
          name, node: synthNode, hasRest: false, fixedCount: arity,
          paramTypes, typeKey: `(${paramTypes.join(',')})->f64`,
          synthetic: true, coerceResultF64: true,
        };
        callbackFuncs.set(cbArg, entry);
        funcs.push(entry);
        funcIndex.set(name, funcs.length - 1);
        syntheticCounter++;
        scanCallbacks(cbArg.body);
      }
    }
  }
  for (const k of Object.keys(node)) {
    if (k === 'loc' || k === 'start' || k === 'end' || k === 'range') continue;
    scanCallbacks(node[k]);
  }
}

for (const st of ast.body) {
  if (st.type === 'FunctionDeclaration') {
    if (!st.id || !st.id.name) fail('anonymous function declaration');
    const name = st.id.name;
    if (funcIndex.has(name)) fail(`duplicate function ${name}`);
    funcIndex.set(name, funcs.length);
    const nparams = st.params.length;
    // F-03.2d1: parameters may be Identifier or `Identifier = <number literal>`.
    // F-03.2d2: an optional trailing `...rest` becomes one i64 array-pointer param.
    let hasRest = false;
    const paramTypes = [];
    for (let pi = 0; pi < st.params.length; pi++) {
      const p = st.params[pi];
      if (p.type === 'Identifier') { paramTypes.push('f64'); continue; }
      if (p.type === 'AssignmentPattern' && p.left.type === 'Identifier' &&
          p.right.type === 'Literal' && typeof p.right.value === 'number') { paramTypes.push('f64'); continue; }
      if (p.type === 'RestElement' && pi === st.params.length - 1 && p.argument.type === 'Identifier') {
        hasRest = true; paramTypes.push('array'); continue;
      }
      fail('only identifier parameters, numeric-literal defaults, or a trailing rest parameter supported');
    }
    funcs.push({ name, node: st, paramTypes, hasRest, fixedCount: nparams - (hasRest ? 1 : 0),
                 typeKey: `(${paramTypes.join(',')})->f64` });
  }
}
// Type table in first-use order (declared functions + synthetic callbacks, then _start).
const types = [];
const typeIndex = new Map();
function typeIdx(key, params, results) {
  if (!typeIndex.has(key)) { typeIndex.set(key, types.length); types.push({ params, results }); }
  return typeIndex.get(key);
}
for (const f of funcs) typeIdx(f.typeKey, f.paramTypes, ['f64']);
const startType = typeIdx('()->', [], []);

const exportsList = [];
for (const f of funcs) {
  if (f.synthetic) continue;
  exportsList.push({ name: f.name, idx: funcIndex.get(f.name), kind: 0x00 });
}
const startIndex = funcs.length;
exportsList.push({ name: '_start', idx: startIndex, kind: 0x00 });
exportsList.push({ name: 'memory', idx: 0, kind: 0x02 });

const memory = { locals: [] };
const ARRAY_CAP = 64; // F-03.2e1 fixed capacity constant (no growth yet)
const ARRAY_HEADER = 8; // i32 length at +0, padding to 8-byte elements

class FnCtx {
  constructor(node, isStart, meta) {
    this.node = node;
    this.isStart = isStart;
    this.coerceResultF64 = !!(meta && meta.coerceResultF64);
    this.scopes = [new Map()]; // block scope stack: name -> index (F-03.2d5)
    this.localTypes = [];    // index -> 'f64' | 'i32' | 'array' | null
    if (!isStart) {
      const ptypes = (meta && meta.paramTypes) || node.params.map((p) => p.type === 'RestElement' ? 'array' : 'f64');
      node.params.forEach((p, i) => {
        const id = p.type === 'RestElement' ? p.argument
          : p.type === 'AssignmentPattern' ? p.left : p;
        this.scopes[0].set(id.name, i);
        this.localTypes.push(ptypes[i] || 'f64');
      });
    }
    this.localCount = isStart ? 0 : node.params.length;
    this.nest = 0;       // WASM label depth inside function body
    this.loops = [];     // { breakIdx, continueIdx } label indices
    this.cbReturns = []; // callback return targets { resultLocal, exitIdx }
  }
  enterScope() { this.scopes.push(new Map()); }
  exitScope() { this.scopes.pop(); }
  declare(name) {
    const top = this.scopes[this.scopes.length - 1];
    if (top.has(name)) fail(`duplicate binding ${name} in same block`);
    top.set(name, this.localCount++);
    this.localTypes.push(null);
  }
  lookup(name) {
    for (let i = this.scopes.length - 1; i >= 0; i--) {
      const m = this.scopes[i];
      if (m.has(name)) return m.get(name);
    }
    return undefined;
  }
  predeclarePattern(id) {
    if (id.type === 'Identifier') { this.declare(id.name); return; }
    if (id.type === 'ArrayPattern') {
      for (const el of id.elements) {
        if (el === null) continue;
        if (el.type !== 'Identifier') fail('only identifier or flat array bindings supported');
        this.declare(el.name);
      }
      return;
    }
    if (id.type === 'ObjectPattern') {
      for (const prop of id.properties) {
        if (prop.type !== 'Property' || prop.computed || prop.value.type !== 'Identifier') fail('only flat record destructuring supported');
        this.declare(prop.value.name);
      }
      return;
    }
    fail('only identifier, flat array, or flat record bindings supported');
  }
  predeclareBlock(stmts) {
    // direct let/const declarations of one block (not nested blocks)
    for (const st of stmts) {
      if (st && st.type === 'VariableDeclaration') {
        for (const d of st.declarations) this.predeclarePattern(d.id);
      }
    }
  }
  localType(idx) {
    const t = this.localTypes[idx];
    return t || 'f64';
  }
  setLocalType(idx, ty) {
    if (this.localTypes[idx] === null) this.localTypes[idx] = ty;
    else if (this.localTypes[idx] !== ty) fail(`local type conflict at index ${idx}: ${this.localTypes[idx]} vs ${ty}`);
  }
  temp(ty) {
    const idx = this.localCount++;
    this.localTypes.push(ty);
    return idx;
  }
  scanLocals(stmts) {
    for (const st of stmts) this.scanStmt(st);
  }
  scanStmt(st) {
    if (!st) return;
    switch (st.type) {
      case 'VariableDeclaration':
        for (const d of st.declarations) {
          if (d.id.type !== 'Identifier') fail('only identifier bindings supported');
          this.declare(d.id.name);
        }
        break;
      case 'BlockStatement': this.scanLocals(st.body); break;
      case 'IfStatement': this.scanStmt(st.consequent); this.scanStmt(st.alternate); break;
      case 'WhileStatement': this.scanStmt(st.body); break;
      case 'DoWhileStatement': this.scanStmt(st.body); break;
      case 'ForStatement':
        if (st.init && st.init.type === 'VariableDeclaration') this.scanStmt(st.init);
        this.scanStmt(st.body);
        break;
      case 'BreakStatement': case 'ContinueStatement': break;
      case 'ReturnStatement': case 'ExpressionStatement': break;
      default: fail(`unsupported statement in function: ${st.type}`);
    }
  }
}


// F-03.2e2: dynamic index bounds check. idxLocal is an i32 local holding the
// (truncated) index; baseCode yields the array pointer. unsigned idx >= len traps.
function boundsCheck(baseCode, idxLocal) {
  const ti = uleb(idxLocal);
  return [0x20, ...ti, ...baseCode, 0x28, 0x02, 0x00, 0x4f, 0x04, 0x40, 0x00, 0x0b];
}



// F-03.2g1: string values are i64 pointers to [i32 byte length][UTF-8 bytes].
function compileStringLiteral(value, ctx) {
  const bytes = Buffer.from(value, 'utf8');
  const ptr = ctx.temp('i64');
  const pidx = uleb(ptr);
  const lgP = [0x20, ...pidx];
  const alloc = (4 + bytes.length + 7) & ~7;
  let code = [0x23, 0x00, 0x21, ...pidx];
  code.push(...lgP, 0x41, ...sleb(bytes.length), 0x36, 0x02, 0x00);
  for (let i = 0; i < bytes.length; i++) {
    code.push(...lgP, ...I64(4 + i), I64_ADD, 0x41, ...sleb(bytes[i]), 0x3a, 0x00, 0x00);
  }
  code.push(...lgP, ...I64(alloc), I64_ADD, 0x24, 0x00);
  code.push(...lgP);
  return { code, ty: 'str' };
}
function compileStringConcat(acode, bcode, ctx) {
  const lg = (i) => [0x20, ...uleb(i)];
  const ls = (i) => [0x21, ...uleb(i)];
  const tA = ctx.temp('i64'), tB = ctx.temp('i64'), tP = ctx.temp('i64');
  const tLA = ctx.temp('i32'), tLB = ctx.temp('i32'), tI = ctx.temp('i32'), tSz = ctx.temp('i32');
  const code = [];
  code.push(...acode, ...ls(tA));
  code.push(...bcode, ...ls(tB));
  code.push(...lg(tA), 0x28, 0x02, 0x00, ...ls(tLA));
  code.push(...lg(tB), 0x28, 0x02, 0x00, ...ls(tLB));
  code.push(0x23, 0x00, ...ls(tP));
  // new length = lenA + lenB (i32)
  code.push(...lg(tP), ...lg(tLA), ...lg(tLB), 0x6a, 0x36, 0x02, 0x00);
  // copy A loop
  code.push(0x41, 0x00, ...ls(tI));
  code.push(0x02, 0x40, 0x03, 0x40);
  code.push(...lg(tI), ...lg(tLA), 0x48, 0x45, 0x0d, 0x01);
  code.push(...lg(tP), ...I64(4), I64_ADD, ...lg(tI), I64_EXT, I64_ADD);
  code.push(...lg(tA), ...I64(4), I64_ADD, ...lg(tI), I64_EXT, I64_ADD, 0x2d, 0x00, 0x00, 0x3a, 0x00, 0x00);
  code.push(...lg(tI), 0x41, 0x01, 0x6a, ...ls(tI), 0x0c, 0x00, 0x0b, 0x0b);
  // copy B loop
  code.push(0x41, 0x00, ...ls(tI));
  code.push(0x02, 0x40, 0x03, 0x40);
  code.push(...lg(tI), ...lg(tLB), 0x48, 0x45, 0x0d, 0x01);
  code.push(...lg(tP), ...I64(4), I64_ADD, ...lg(tLA), I64_EXT, I64_ADD, ...lg(tI), I64_EXT, I64_ADD);
  code.push(...lg(tB), ...I64(4), I64_ADD, ...lg(tI), I64_EXT, I64_ADD, 0x2d, 0x00, 0x00, 0x3a, 0x00, 0x00);
  code.push(...lg(tI), 0x41, 0x01, 0x6a, ...ls(tI), 0x0c, 0x00, 0x0b, 0x0b);
  // heap += align8(4 + lenA + lenB)
  code.push(0x41, 0x04, ...lg(tLA), 0x6a, ...lg(tLB), 0x6a, 0x41, 0x07, 0x6a,
            0x41, 0x78, 0x71, ...ls(tSz));
  code.push(...lg(tP), ...lg(tSz), I64_EXT, I64_ADD, 0x24, 0x00);
  code.push(...lg(tP));
  return { code, ty: 'str' };
}


// F-03.2g3 partial: startsWith/endsWith predicates over UTF-8 bytes.
function compileStrEdge(kind, baseLidx, arg, ctx) {
  const a = compileExpr(arg, ctx);
  if (a.ty !== 'str') fail(`String.${kind} argument must be a string`);
  const lg = (i) => [0x20, ...uleb(i)];
  const ls = (i) => [0x21, ...uleb(i)];
  const tA = ctx.temp('i64'), tB = ctx.temp('i64');
  const tLA = ctx.temp('i32'), tLB = ctx.temp('i32'), tI = ctx.temp('i32'), tR = ctx.temp('i32');
  const code = [];
  code.push(0x20, ...uleb(baseLidx), ...ls(tA));
  code.push(...a.code, ...ls(tB));
  code.push(...lg(tA), 0x28, 0x02, 0x00, ...ls(tLA));
  code.push(...lg(tB), 0x28, 0x02, 0x00, ...ls(tLB));
  code.push(0x41, 0x00, ...ls(tR));
  // if (lenB <= lenA)
  code.push(...lg(tLB), ...lg(tLA), 0x4c, 0x04, 0x40);
  code.push(0x41, 0x01, ...ls(tR));
  code.push(0x41, 0x00, ...ls(tI));
  code.push(0x02, 0x40, 0x03, 0x40); // block exit; loop
  code.push(...lg(tI), ...lg(tLB), 0x48, 0x45, 0x0d, 0x01); // i < lenB? else exit
  // compare byte A[idxA+i] with B[i]
  if (kind === 'startsWith') {
    code.push(...lg(tA), ...I64(4), I64_ADD, ...lg(tI), I64_EXT, I64_ADD, 0x2d, 0x00, 0x00);
  } else {
    code.push(...lg(tA), ...I64(4), I64_ADD, ...lg(tLA), I64_EXT, I64_ADD,
              ...lg(tLB), I64_EXT, I64_SUB, ...lg(tI), I64_EXT, I64_ADD, 0x2d, 0x00, 0x00);
  }
  code.push(...lg(tB), ...I64(4), I64_ADD, ...lg(tI), I64_EXT, I64_ADD, 0x2d, 0x00, 0x00);
  code.push(0x47, 0x04, 0x40, 0x41, 0x00, ...ls(tR), 0x0b); // if != then res=0
  code.push(...lg(tI), 0x41, 0x01, 0x6a, ...ls(tI), 0x0c, 0x00, 0x0b, 0x0b);
  code.push(0x0b); // end if outer
  code.push(...lg(tR));
  return { code, ty: 'i32' };
}


// F-03.2g3 partial: naive byte search for includes/indexOf (one-argument form).
function compileStrFind(baseLidx, arg, ctx, wantBool) {
  const a = compileExpr(arg, ctx);
  if (a.ty !== 'str') fail('String search argument must be a string');
  const lg = (i) => [0x20, ...uleb(i)];
  const ls = (i) => [0x21, ...uleb(i)];
  const tA = ctx.temp('i64'), tB = ctx.temp('i64');
  const tLA = ctx.temp('i32'), tLB = ctx.temp('i32');
  const tI = ctx.temp('i32'), tJ = ctx.temp('i32'), tR = ctx.temp('i32'), tM = ctx.temp('i32');
  const code = [];
  code.push(0x20, ...uleb(baseLidx), ...ls(tA));
  code.push(...a.code, ...ls(tB));
  code.push(...lg(tA), 0x28, 0x02, 0x00, ...ls(tLA));
  code.push(...lg(tB), 0x28, 0x02, 0x00, ...ls(tLB));
  code.push(0x41, 0x7f, ...ls(tR)); // -1
  // if lenB == 0 -> 0 else if lenB <= lenA search
  code.push(...lg(tLB), 0x45, 0x04, 0x40);
  code.push(0x41, 0x00, ...ls(tR));
  code.push(0x05);
  code.push(...lg(tLB), ...lg(tLA), 0x4c, 0x04, 0x40); // le_s
  code.push(0x41, 0x00, ...ls(tI));
  code.push(0x02, 0x40, 0x03, 0x40); // outer block exit; outer loop
  // if i > lenA - lenB br exit (depth 1)
  code.push(...lg(tI), ...lg(tLA), ...lg(tLB), 0x6b, 0x4a, 0x0d, 0x01);
  code.push(0x41, 0x00, ...ls(tJ));
  code.push(0x41, 0x01, ...ls(tM));
  code.push(0x02, 0x40, 0x03, 0x40); // inner block; inner loop
  // if j >= lenB br innerExit (depth 1)
  code.push(...lg(tJ), ...lg(tLB), 0x4e, 0x0d, 0x01);
  // if A[i+j] != B[j] { m=0; br innerExit }
  code.push(...lg(tA), ...I64(4), I64_ADD, ...lg(tI), I64_EXT, I64_ADD, ...lg(tJ), I64_EXT, I64_ADD, 0x2d, 0x00, 0x00);
  code.push(...lg(tB), ...I64(4), I64_ADD, ...lg(tJ), I64_EXT, I64_ADD, 0x2d, 0x00, 0x00);
  code.push(0x47, 0x04, 0x40);
  code.push(0x41, 0x00, ...ls(tM), 0x0c, 0x02);
  code.push(0x0b);
  code.push(...lg(tJ), 0x41, 0x01, 0x6a, ...ls(tJ), 0x0c, 0x00);
  code.push(0x0b, 0x0b); // end inner loop/block
  // if (m) { res = i; br exit outer (depth 1) }
  code.push(...lg(tM), 0x04, 0x40);
  code.push(...lg(tI), ...ls(tR), 0x0c, 0x02);
  code.push(0x0b);
  code.push(...lg(tI), 0x41, 0x01, 0x6a, ...ls(tI), 0x0c, 0x00);
  code.push(0x0b, 0x0b); // end outer loop/block
  code.push(0x0b); // end if lenB <= lenA
  code.push(0x0b); // end if lenB == 0 else
  if (wantBool) code.push(...lg(tR), 0x41, 0x7f, 0x47); // res != -1
  else code.push(...lg(tR), 0xb7); // to f64
  return { code, ty: wantBool ? 'i32' : 'f64' };
}


// F-03.2g3 partial: String.prototype.repeat (non-negative integer count).
function compileStrRepeat(baseLidx, arg, ctx) {
  const a = compileExpr(arg, ctx);
  let acode = a.code;
  if (a.ty === 'f64') acode = [...acode, 0xaa]; // trunc to i32
  else if (a.ty !== 'i32') fail('String.repeat count must be numeric');
  const lg = (i) => [0x20, ...uleb(i)];
  const ls = (i) => [0x21, ...uleb(i)];
  const tA = ctx.temp('i64'), tP = ctx.temp('i64');
  const tLen = ctx.temp('i32'), tN = ctx.temp('i32');
  const tNL = ctx.temp('i32'), tK = ctx.temp('i32'), tI = ctx.temp('i32'), tSz = ctx.temp('i32');
  const code = [];
  code.push(...acode, ...ls(tN));
  // negative count -> trap
  code.push(...lg(tN), 0x41, 0x00, 0x48, 0x04, 0x40, 0x00, 0x0b);
  code.push(0x20, ...uleb(baseLidx), ...ls(tA));
  code.push(...lg(tA), 0x28, 0x02, 0x00, ...ls(tLen));
  // Q2 guard: avoid i32 length overflow corrupting the bump heap. The final
  // runtime mapping of this clean halt to MEMORY_LIMIT + reason is F-RT's.
  code.push(...lg(tN), 0x45, 0x04, 0x40);
  code.push(0x05);
  code.push(...lg(tLen), 0x41, ...sleb(0x7fffffff), ...lg(tN), 0x6d, 0x4a, 0x04, 0x40, 0x00, 0x0b);
  code.push(0x0b);
  code.push(...lg(tLen), ...lg(tN), 0x6c, ...ls(tNL)); // new length (i32)
  code.push(0x23, 0x00, ...ls(tP));
  code.push(...lg(tP), ...lg(tNL), 0x36, 0x02, 0x00);
  // outer k = 0; while k < n
  code.push(0x41, 0x00, ...ls(tK));
  code.push(0x02, 0x40, 0x03, 0x40);
  code.push(...lg(tK), ...lg(tN), 0x48, 0x45, 0x0d, 0x01);
  code.push(0x41, 0x00, ...ls(tI));
  code.push(0x02, 0x40, 0x03, 0x40);
  code.push(...lg(tI), ...lg(tLen), 0x48, 0x45, 0x0d, 0x01);
  // dest = P + 4 + k*len + i (i64); src = A + 4 + i
  code.push(...lg(tP), ...I64(4), I64_ADD,
            ...lg(tK), ...lg(tLen), 0x6c, I64_EXT, I64_ADD,
            ...lg(tI), I64_EXT, I64_ADD);
  code.push(...lg(tA), ...I64(4), I64_ADD, ...lg(tI), I64_EXT, I64_ADD, 0x2d, 0x00, 0x00, 0x3a, 0x00, 0x00);
  code.push(...lg(tI), 0x41, 0x01, 0x6a, ...ls(tI), 0x0c, 0x00);
  code.push(0x0b, 0x0b); // end inner
  code.push(...lg(tK), 0x41, 0x01, 0x6a, ...ls(tK), 0x0c, 0x00);
  code.push(0x0b, 0x0b); // end outer
  // heap += align8(4 + newLen)
  code.push(0x41, 0x08, ...lg(tNL), 0x6a, 0x41, 0x07, 0x6a, 0x41, 0x78, 0x71, ...ls(tSz));
  code.push(...lg(tP), ...lg(tSz), I64_EXT, I64_ADD, 0x24, 0x00);
  code.push(...lg(tP));
  return { code, ty: 'str' };
}


// F-03.2g3: trim/trimStart/trimEnd over the exact ECMAScript whitespace codepoints.
function compileStrTrim(baseLidx, mode, ctx) {
  const lg = (i) => [0x20, ...uleb(i)];
  const ls = (i) => [0x21, ...uleb(i)];
  const tA = ctx.temp('i64'), tP = ctx.temp('i64');
  const tLen = ctx.temp('i32'), tPos = ctx.temp('i32');
  const tStart = ctx.temp('i32'), tLast = ctx.temp('i32'), tCP = ctx.temp('i32'), tWS = ctx.temp('i32');
  const tB0 = ctx.temp('i32'), tB1 = ctx.temp('i32'), tB2 = ctx.temp('i32');
  const tNS = ctx.temp('i32'), tNE = ctx.temp('i32'), tNL = ctx.temp('i32');
  const tI = ctx.temp('i32'), tSz = ctx.temp('i32');
  const code = [];
  const byteAt = (off) => [
    ...lg(tA), ...I64(4), I64_ADD, ...lg(tPos), I64_EXT, I64_ADD, 0x2d, 0x00, ...uleb(off),
  ];
  code.push(0x20, ...uleb(baseLidx), ...ls(tA));
  code.push(...lg(tA), 0x28, 0x02, 0x00, ...ls(tLen));
  code.push(0x41, 0x00, ...ls(tPos));
  code.push(...lg(tLen), ...ls(tStart));
  code.push(0x41, 0x00, ...ls(tLast));
  code.push(0x02, 0x40, 0x03, 0x40);
  code.push(...lg(tPos), ...lg(tLen), 0x4e, 0x0d, 0x01); // pos >= len -> exit
  code.push(...byteAt(0), ...ls(tB0));
  code.push(...byteAt(1), ...ls(tB1));
  code.push(...byteAt(2), ...ls(tB2));
  // cpLen from lead byte
  code.push(0x41, 0x01, ...ls(tCP));
  code.push(...lg(tB0), 0x41, ...sleb(0xc0), 0x4e, 0x04, 0x40, 0x41, 0x02, ...ls(tCP), 0x0b);
  code.push(...lg(tB0), 0x41, ...sleb(0xe0), 0x4e, 0x04, 0x40, 0x41, 0x03, ...ls(tCP), 0x0b);
  code.push(...lg(tB0), 0x41, ...sleb(0xf0), 0x4e, 0x04, 0x40, 0x41, 0x04, ...ls(tCP), 0x0b);
  // ws = ASCII set OR multibyte exact codepoints
  code.push(0x41, 0x00, ...ls(tWS));
  const setWsIf = (cond) => { code.push(...cond, 0x04, 0x40, 0x41, 0x01, ...ls(tWS), 0x0b); };
  for (const b of [0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x20]) {
    setWsIf([...lg(tB0), 0x41, ...sleb(b), 0x46]);
  }
  setWsIf([...lg(tB0), 0x41, ...sleb(0xc2), 0x46, ...lg(tB1), 0x41, ...sleb(0xa0), 0x46, 0x71]);
  const tri = (b0, b1, b2) => [...lg(tB0), 0x41, ...sleb(b0), 0x46,
    ...lg(tB1), 0x41, ...sleb(b1), 0x46, 0x71, ...lg(tB2), 0x41, ...sleb(b2), 0x46, 0x71];
  setWsIf(tri(0xe1, 0x9a, 0x80));
  for (let b2 = 0x80; b2 <= 0x8a; b2++) setWsIf(tri(0xe2, 0x80, b2));
  for (const b2 of [0xa8, 0xa9, 0xaf]) setWsIf(tri(0xe2, 0x80, b2));
  setWsIf(tri(0xe2, 0x81, 0x9f));
  setWsIf(tri(0xe3, 0x80, 0x80));
  setWsIf(tri(0xef, 0xbb, 0xbf));
  // if (!ws) { if (start == len) start = pos; last = pos + cpLen; }
  code.push(...lg(tWS), 0x45, 0x04, 0x40);
  code.push(...lg(tStart), ...lg(tLen), 0x46, 0x04, 0x40, ...lg(tPos), ...ls(tStart), 0x0b);
  code.push(...lg(tPos), ...lg(tCP), 0x6a, ...ls(tLast));
  code.push(0x0b);
  code.push(...lg(tPos), ...lg(tCP), 0x6a, ...ls(tPos), 0x0c, 0x00);
  code.push(0x0b, 0x0b);
  // new start / end
  code.push(0x41, 0x00, ...ls(tNS));
  if (mode !== 'trimEnd') code.push(...lg(tStart), ...ls(tNS));
  code.push(...lg(tLen), ...ls(tNE));
  if (mode !== 'trimStart') code.push(...lg(tLast), ...ls(tNE));
  code.push(...lg(tNE), ...lg(tNS), 0x48, 0x04, 0x40, ...lg(tNS), ...ls(tNE), 0x0b);
  code.push(...lg(tNE), ...lg(tNS), 0x6b, ...ls(tNL));
  // allocate new string [len][bytes]
  code.push(0x41, 0x04, ...lg(tNL), 0x6a, 0x41, 0x07, 0x6a, 0x41, 0x78, 0x71, ...ls(tSz));
  code.push(0x23, 0x00, ...ls(tP));
  code.push(...lg(tP), ...lg(tNL), 0x36, 0x02, 0x00);
  code.push(...lg(tP), ...lg(tSz), I64_EXT, I64_ADD, 0x24, 0x00);
  code.push(0x41, 0x00, ...ls(tI));
  code.push(0x02, 0x40, 0x03, 0x40);
  code.push(...lg(tI), ...lg(tNL), 0x48, 0x45, 0x0d, 0x01);
  code.push(...lg(tP), ...I64(4), I64_ADD, ...lg(tI), I64_EXT, I64_ADD);
  code.push(...lg(tA), ...I64(4), I64_ADD, ...lg(tNS), I64_EXT, I64_ADD, ...lg(tI), I64_EXT, I64_ADD, 0x2d, 0x00, 0x00, 0x3a, 0x00, 0x00);
  code.push(...lg(tI), 0x41, 0x01, 0x6a, ...ls(tI), 0x0c, 0x00);
  code.push(0x0b, 0x0b);
  code.push(...lg(tP));
  return { code, ty: 'str' };
}
// F-03.2e1/e? allocate a fixed-capacity array literal from AST element expressions.
function compileArrayElements(elements, ctx) {
  if (elements.length > ARRAY_CAP) fail(`array literal exceeds fixed capacity ${ARRAY_CAP}`);
  const ptr = ctx.temp('i64');
  const pidx = uleb(ptr);
  const lgP = [0x20, ...pidx];
  let code = [0x23, 0x00, 0x21, ...pidx]; // global.get heap; local.set ptr
  // length at +0, capacity at +4 (F-03.2e3)
  code.push(...lgP, 0x41, ...sleb(elements.length), 0x36, 0x02, 0x00);
  code.push(...lgP, ...I64(4), I64_ADD, 0x41, ...sleb(ARRAY_CAP), 0x36, 0x02, 0x00);
  for (let i = 0; i < elements.length; i++) {
    const v = compileExpr(elements[i], ctx);
    if (v.ty !== 'f64') fail('array elements currently must be numbers');
    code.push(...lgP, ...I64(ARRAY_HEADER + i * 8), I64_ADD);
    code.push(...v.code, 0x39, 0x03, 0x00); // f64.store align=3 offset=0
  }
  // bump heap by header + capacity*8
  code.push(...lgP, ...I64(ARRAY_HEADER + ARRAY_CAP * 8), I64_ADD, 0x24, 0x00);
  code.push(...lgP);
  return { code, ty: 'array' };
}


function compileToI32(expr, ctx) {
  const v = compileExpr(expr, ctx);
  if (v.ty === 'f64') return [...v.code, 0xaa];
  if (v.ty === 'i32') return v.code;
  fail(`expected numeric value, got ${v.ty}`);
}

// Emit code that copies bytes [startLocal, endLocal) from srcLocal into a newly
// allocated string [i32 len][bytes]; leaves the new i64 pointer on the stack.
function emitStringCopyRange(code, srcLocal, startLocal, endLocal, ctx) {
  const lg = (i) => [0x20, ...uleb(i)];
  const ls = (i) => [0x21, ...uleb(i)];
  const tP = ctx.temp('i64'), tI = ctx.temp('i32'), tLen = ctx.temp('i32'), tSz = ctx.temp('i32');
  code.push(...lg(endLocal), ...lg(startLocal), 0x6b, ...ls(tLen));
  code.push(0x41, 0x04, ...lg(tLen), 0x6a, 0x41, 0x07, 0x6a, 0x41, 0x78, 0x71, ...ls(tSz));
  code.push(0x23, 0x00, ...ls(tP));
  code.push(...lg(tP), ...lg(tLen), 0x36, 0x02, 0x00);
  code.push(...lg(tP), ...lg(tSz), I64_EXT, I64_ADD, 0x24, 0x00);
  code.push(0x41, 0x00, ...ls(tI));
  code.push(0x02, 0x40, 0x03, 0x40);
  code.push(...lg(tI), ...lg(tLen), 0x48, 0x45, 0x0d, 0x01);
  code.push(...lg(tP), ...I64(4), I64_ADD, ...lg(tI), I64_EXT, I64_ADD);
  code.push(...lg(srcLocal), ...I64(4), I64_ADD, ...lg(startLocal), I64_EXT, I64_ADD,
            ...lg(tI), I64_EXT, I64_ADD, 0x2d, 0x00, 0x00, 0x3a, 0x00, 0x00);
  code.push(...lg(tI), 0x41, 0x01, 0x6a, ...ls(tI), 0x0c, 0x00, 0x0b, 0x0b);
  code.push(...lg(tP));
  return tP;
}

function compileStrSlice(method, baseLidx, args, ctx) {
  const lg = (i) => [0x20, ...uleb(i)];
  const ls = (i) => [0x21, ...uleb(i)];
  const tA = ctx.temp('i64'), tLen = ctx.temp('i32'), tS = ctx.temp('i32'), tE = ctx.temp('i32');
  const code = [];
  code.push(0x20, ...uleb(baseLidx), ...ls(tA));
  code.push(...lg(tA), 0x28, 0x02, 0x00, ...ls(tLen));
  if (args[0]) code.push(...compileToI32(args[0], ctx), ...ls(tS));
  else code.push(0x41, 0x00, ...ls(tS));
  if (args[1]) code.push(...compileToI32(args[1], ctx), ...ls(tE));
  else code.push(...lg(tLen), ...ls(tE));
  if (method === 'slice') {
    // negative start/end are relative to length
    code.push(...lg(tS), 0x41, 0x00, 0x48, 0x04, 0x40, ...lg(tS), ...lg(tLen), 0x6a, ...ls(tS), 0x0b);
    code.push(...lg(tS), 0x41, 0x00, 0x48, 0x04, 0x40, 0x41, 0x00, ...ls(tS), 0x0b);
    code.push(...lg(tS), ...lg(tLen), 0x4a, 0x04, 0x40, ...lg(tLen), ...ls(tS), 0x0b);
    code.push(...lg(tE), 0x41, 0x00, 0x48, 0x04, 0x40, ...lg(tE), ...lg(tLen), 0x6a, ...ls(tE), 0x0b);
    code.push(...lg(tE), 0x41, 0x00, 0x48, 0x04, 0x40, 0x41, 0x00, ...ls(tE), 0x0b);
    code.push(...lg(tE), ...lg(tLen), 0x4a, 0x04, 0x40, ...lg(tLen), ...ls(tE), 0x0b);
    code.push(...lg(tS), ...lg(tE), 0x4a, 0x04, 0x40, ...lg(tS), ...ls(tE), 0x0b);
  } else {
    // substring clamps negatives to 0, clamps above len, swaps if start > end
    const clamp = (loc) => {
      code.push(...lg(loc), 0x41, 0x00, 0x48, 0x04, 0x40, 0x41, 0x00, ...ls(loc), 0x0b);
      code.push(...lg(loc), ...lg(tLen), 0x4a, 0x04, 0x40, ...lg(tLen), ...ls(loc), 0x0b);
    };
    clamp(tS); clamp(tE);
    const tT = ctx.temp('i32');
    code.push(...lg(tS), ...ls(tT), ...lg(tE), ...ls(tS), ...lg(tT), ...ls(tE));
  }
  // both offsets must be on UTF-8 codepoint boundaries
  for (const loc of [tS, tE]) {
    code.push(...lg(loc), ...lg(tLen), 0x48, 0x04, 0x40); // loc < len
    code.push(...lg(tA), ...I64(4), I64_ADD, ...lg(loc), I64_EXT, I64_ADD, 0x2d, 0x00, 0x00);
    code.push(0x41, ...sleb(0x3f), 0x71, 0x41, ...sleb(0x80), 0x46, 0x04, 0x40, 0x00, 0x0b); // continuation byte -> trap
    code.push(0x0b);
  }
  emitStringCopyRange(code, tA, tS, tE, ctx);
  return { code, ty: 'str' };
}

function compileStrLastIndexOf(baseLidx, arg, ctx) {
  const a = compileExpr(arg, ctx);
  if (a.ty !== 'str') fail('String.lastIndexOf argument must be a string');
  const lg = (i) => [0x20, ...uleb(i)];
  const ls = (i) => [0x21, ...uleb(i)];
  const tA = ctx.temp('i64'), tB = ctx.temp('i64');
  const tLA = ctx.temp('i32'), tLB = ctx.temp('i32'), tI = ctx.temp('i32'), tJ = ctx.temp('i32');
  const tR = ctx.temp('i32'), tM = ctx.temp('i32');
  const code = [];
  code.push(0x20, ...uleb(baseLidx), ...ls(tA));
  code.push(...a.code, ...ls(tB));
  code.push(...lg(tA), 0x28, 0x02, 0x00, ...ls(tLA));
  code.push(...lg(tB), 0x28, 0x02, 0x00, ...ls(tLB));
  code.push(0x41, 0x7f, ...ls(tR));
  code.push(...lg(tLB), 0x45, 0x04, 0x40, ...lg(tLA), ...ls(tR), 0x05);
  code.push(...lg(tLB), ...lg(tLA), 0x4c, 0x04, 0x40);
  // i = lenA - lenB
  code.push(...lg(tLA), ...lg(tLB), 0x6b, ...ls(tI));
  code.push(0x02, 0x40, 0x03, 0x40); // outer block/loop
  code.push(0x41, 0x00, ...ls(tJ));
  code.push(0x41, 0x01, ...ls(tM));
  code.push(0x02, 0x40, 0x03, 0x40); // inner block/loop
  code.push(...lg(tJ), ...lg(tLB), 0x4e, 0x0d, 0x01);
  code.push(...lg(tA), ...I64(4), I64_ADD, ...lg(tI), I64_EXT, I64_ADD, ...lg(tJ), I64_EXT, I64_ADD, 0x2d, 0x00, 0x00);
  code.push(...lg(tB), ...I64(4), I64_ADD, ...lg(tJ), I64_EXT, I64_ADD, 0x2d, 0x00, 0x00);
  code.push(0x47, 0x04, 0x40, 0x41, 0x00, ...ls(tM), 0x0c, 0x02, 0x0b);
  code.push(...lg(tJ), 0x41, 0x01, 0x6a, ...ls(tJ), 0x0c, 0x00);
  code.push(0x0b, 0x0b);
  // if (m) { r = i; br outer exit }
  code.push(...lg(tM), 0x04, 0x40, ...lg(tI), ...ls(tR), 0x0c, 0x02, 0x0b);
  // if i == 0 break; i--
  code.push(...lg(tI), 0x45, 0x0d, 0x01);
  code.push(...lg(tI), 0x41, 0x01, 0x6b, ...ls(tI), 0x0c, 0x00);
  code.push(0x0b, 0x0b);
  code.push(0x0b, 0x0b); // end ifs
  code.push(...lg(tR), 0xb7);
  return { code, ty: 'f64' };
}

function compileStrSplit(baseLidx, arg, ctx) {
  if (arg && arg.type === 'Literal' && arg.value === '') {
    fail('split empty separator is rejected (use a non-empty separator)');
  }
  const a = compileExpr(arg, ctx);
  if (a.ty !== 'str') fail('String.split requires a string separator');
  const lg = (i) => [0x20, ...uleb(i)];
  const ls = (i) => [0x21, ...uleb(i)];
  const tA = ctx.temp('i64'), tB = ctx.temp('i64'), tDst = ctx.temp('i64'), tPiece = ctx.temp('i64');
  const tLA = ctx.temp('i32'), tLB = ctx.temp('i32'), tCap = ctx.temp('i32');
  const tCount = ctx.temp('i32'), tStart = ctx.temp('i32'), tI = ctx.temp('i32'), tJ = ctx.temp('i32'), tM = ctx.temp('i32');
  const code = [];
  code.push(0x20, ...uleb(baseLidx), ...ls(tA));
  code.push(...a.code, ...ls(tB));
  code.push(...lg(tA), 0x28, 0x02, 0x00, ...ls(tLA));
  code.push(...lg(tB), 0x28, 0x02, 0x00, ...ls(tLB));
  code.push(...lg(tLB), 0x45, 0x04, 0x40, 0x00, 0x0b); // dynamic empty sep -> trap (STRING_BOUNDARY)
  // cap = lenA + 1
  code.push(...lg(tLA), 0x41, 0x01, 0x6a, ...ls(tCap));
  code.push(0x23, 0x00, ...ls(tDst));
  code.push(...lg(tDst), ...I64(4), I64_ADD, ...lg(tCap), 0x36, 0x02, 0x00);
  code.push(...lg(tDst), ...I64(8), I64_ADD, ...lg(tCap), I64_EXT, ...I64(3), I64_SHL, I64_ADD, 0x24, 0x00);
  code.push(0x41, 0x00, ...ls(tCount));
  code.push(0x41, 0x00, ...ls(tStart));
  code.push(0x41, 0x00, ...ls(tI));
  code.push(0x02, 0x40, 0x03, 0x40); // outer block/loop
  // i > lenA - lenB -> exit
  code.push(...lg(tI), ...lg(tLA), ...lg(tLB), 0x6b, 0x4a, 0x0d, 0x01);
  code.push(0x41, 0x00, ...ls(tJ));
  code.push(0x41, 0x01, ...ls(tM));
  code.push(0x02, 0x40, 0x03, 0x40); // inner block/loop
  code.push(...lg(tJ), ...lg(tLB), 0x4e, 0x0d, 0x01);
  code.push(...lg(tA), ...I64(4), I64_ADD, ...lg(tI), I64_EXT, I64_ADD, ...lg(tJ), I64_EXT, I64_ADD, 0x2d, 0x00, 0x00);
  code.push(...lg(tB), ...I64(4), I64_ADD, ...lg(tJ), I64_EXT, I64_ADD, 0x2d, 0x00, 0x00);
  code.push(0x47, 0x04, 0x40, 0x41, 0x00, ...ls(tM), 0x0c, 0x02, 0x0b);
  code.push(...lg(tJ), 0x41, 0x01, 0x6a, ...ls(tJ), 0x0c, 0x00);
  code.push(0x0b, 0x0b);
  // if (!m) { i++; continue }
  code.push(...lg(tM), 0x45, 0x04, 0x40);
  code.push(...lg(tI), 0x41, 0x01, 0x6a, ...ls(tI), 0x0c, 0x01); // continue outer loop
  code.push(0x0b);
  // piece = copy(start, i); dst[count] = piece; count++; start = i+lenB; i = start
  emitStringCopyRange(code, tA, tStart, tI, ctx);
  code.push(...ls(tPiece));
  code.push(...lg(tDst), ...I64(8), I64_ADD, ...lg(tCount), I64_EXT, ...I64(3), I64_SHL, I64_ADD, ...lg(tPiece), 0x37, 0x03, 0x00);
  code.push(...lg(tCount), 0x41, 0x01, 0x6a, ...ls(tCount));
  code.push(...lg(tI), ...lg(tLB), 0x6a, ...ls(tStart));
  code.push(...lg(tStart), ...ls(tI));
  code.push(0x0c, 0x00); // br outer loop
  code.push(0x0b, 0x0b);
  // final piece start..lenA
  emitStringCopyRange(code, tA, tStart, tLA, ctx);
  code.push(...ls(tPiece));
  code.push(...lg(tDst), ...I64(8), I64_ADD, ...lg(tCount), I64_EXT, ...I64(3), I64_SHL, I64_ADD, ...lg(tPiece), 0x37, 0x03, 0x00);
  code.push(...lg(tCount), 0x41, 0x01, 0x6a, ...ls(tCount));
  code.push(...lg(tDst), ...lg(tCount), 0x36, 0x02, 0x00);
  code.push(...lg(tDst));
  return { code, ty: 'sarr' };
}

const MATH_CONSTS = {
  E: Math.E, PI: Math.PI, LN2: Math.LN2, LN10: Math.LN10,
  LOG2E: Math.LOG2E, LOG10E: Math.LOG10E, SQRT2: Math.SQRT2, SQRT1_2: Math.SQRT1_2,
};
function compileMathCall(method, args, ctx) {
  const oneArg = ['abs', 'floor', 'ceil', 'trunc', 'round', 'sign', 'sqrt'];
  if (oneArg.includes(method)) {
    if (args.length !== 1) fail(`Math.${method} expects one argument`);
    const a = compileExpr(args[0], ctx);
    if (a.ty !== 'f64') fail(`Math.${method} needs a number`);
    if (method === 'round') {
      const tx = ctx.temp('f64');
      const ux = uleb(tx);
      // copysign(floor(x + 0.5), x): ties toward +inf and preserves -0
      return { code: [
        ...a.code, 0x21, ...ux,
        0x20, ...ux, 0x44, ...f64bytes(0.5), 0xa0, 0x9c,
        0x20, ...ux, 0xa6,
      ], ty: 'f64' };
    }
    if (method === 'sign') {
      const tx = ctx.temp('f64');
      const ux = uleb(tx);
      return { code: [
        ...a.code, 0x21, ...ux,
        0x20, ...ux, 0x44, ...f64bytes(0), 0x64, 0x04, 0x7c, 0x44, ...f64bytes(1), 0x05,
        0x20, ...ux, 0x44, ...f64bytes(0), 0x63, 0x04, 0x7c, 0x44, ...f64bytes(-1), 0x05,
        0x20, ...ux, 0x0b, 0x0b,
      ], ty: 'f64' };
    }
    const op = { abs: 0x99, ceil: 0x9b, floor: 0x9c, trunc: 0x9d, sqrt: 0x9f }[method];
    return { code: [...a.code, op], ty: 'f64' };
  }
  if (method === 'min' || method === 'max') {
    if (args.length === 0) {
      return { code: [0x44, ...f64bytes(method === 'min' ? Infinity : -Infinity)], ty: 'f64' };
    }
    let code = [];
    for (const arg of args) {
      const a = compileExpr(arg, ctx);
      if (a.ty !== 'f64') fail(`Math.${method} needs numbers`);
      code.push(...a.code);
    }
    for (let i = 1; i < args.length; i++) code.push(method === 'min' ? 0xa4 : 0xa5);
    return { code, ty: 'f64' };
  }
  fail(`unsupported Math.${method}`);
}

// F-03.2e5: array higher-order methods. Inline arrow/function callbacks are
// lowered in the caller frame (so captured outer locals work); identifier
// callbacks call the declared wasm function.
function compileArrayCallbackMethod(method, lidx, args, ctx) {
  const arity = ARRAY_CB_ARITY[method];
  if (!arity) fail(`unsupported array method ${method}`);
  const lg = (i) => [0x20, ...uleb(i)];
  const ls = (i) => [0x21, ...uleb(i)];
  const F64_ZERO = [0x44, ...f64bytes(0)];
  const tP = ctx.temp('i64'), tLen = ctx.temp('i32'), tI = ctx.temp('i32');
  const tEl = ctx.temp('f64'), tRes = ctx.temp('f64');
  const tAcc = ctx.temp('f64'), tOut = ctx.temp('i32'), tCap = ctx.temp('i32');
  const tDst = ctx.temp('i64');
  const code = [];

  const cbArg = args[0];
  const inline = !!(cbArg && (cbArg.type === 'ArrowFunctionExpression' || cbArg.type === 'FunctionExpression'));
  let cbEntry = null;
  if (!inline) {
    if (!(cbArg && cbArg.type === 'Identifier' && funcIndex.has(cbArg.name))) {
      fail(`${method} requires a callback function`);
    }
    cbEntry = funcs[funcIndex.get(cbArg.name)];
    if (cbEntry.synthetic) fail(`${method} callback not inline`);
    if (cbEntry.fixedCount > arity) fail(`${method} callback has too many parameters`);
  }

  let paramLocals = [];
  if (inline) {
    if (cbArg.async || cbArg.generator) fail(`${method} callback cannot be async/generator`);
    const provided = cbArg.params || [];
    if (provided.length > arity) fail(`${method} callback has too many parameters`);
    ctx.enterScope();
    for (let j = 0; j < provided.length; j++) {
      const p = provided[j];
      if (p.type !== 'Identifier') fail(`${method} callback parameters must be identifiers`);
      const ty = j === arity - 1 ? 'array' : 'f64';
      if (ty === 'array') {
        // Use an i64 local for the array pointer so the callback can index it.
        const idx = ctx.temp('array');
        ctx.scopes[ctx.scopes.length - 1].set(p.name, idx);
        ctx.localTypes[idx] = 'array';
        paramLocals.push({ idx, ty });
      } else {
        const idx = ctx.temp('f64');
        ctx.scopes[ctx.scopes.length - 1].set(p.name, idx);
        paramLocals.push({ idx, ty });
      }
    }
  }

  const openBlock = () => { code.push(0x02, 0x40); const idx = ctx.nest; ctx.nest++; return idx; };
  const openLoop = () => { code.push(0x03, 0x40); const idx = ctx.nest; ctx.nest++; return idx; };
  const closeCtrl = () => { ctx.nest--; code.push(0x0b); };
  const openIf = () => { code.push(0x04, 0x40); ctx.nest++; };
  const brTo = (targetIdx) => { code.push(0x0c, ...uleb(ctx.nest - 1 - targetIdx)); };

  const emitLoadEl = () => {
    code.push(...lg(tP), ...I64(8), I64_ADD, ...lg(tI), I64_EXT, ...I64(3), I64_SHL, I64_ADD, 0x2b, 0x03, 0x00);
  };
  const emitStoreEl = () => {
    code.push(...lg(tDst), ...I64(8), I64_ADD, ...lg(tOut), I64_EXT, ...I64(3), I64_SHL, I64_ADD, ...lg(tRes), 0x39, 0x03, 0x00);
  };
  const emitInvoke = (kinds) => {
    if (inline) {
      // Bind callback parameters from the current el/idx/array/acc values.
      for (let j = 0; j < paramLocals.length; j++) {
        const kind = kinds[j];
        const pl = paramLocals[j];
        if (kind === 'el') code.push(...lg(tEl));
        else if (kind === 'acc') code.push(...lg(tAcc));
        else if (kind === 'idx') code.push(...lg(tI), 0xb7);
        else if (kind === 'array') code.push(...lg(tP));
        else fail(`internal callback arg ${kind}`);
        code.push(...ls(pl.idx));
      }
      // Compile the callback body inline, intercepting `return`.
      const body = cbArg.body;
      if (body.type === 'BlockStatement') {
        code.push(...F64_ZERO, ...ls(tRes));
        const exitIdx = openBlock();
        ctx.cbReturns.push({ resultLocal: tRes, exitIdx });
        const savedLoops = ctx.loops;
        ctx.loops = [];
        compileStmt(body, ctx, code);
        ctx.loops = savedLoops;
        ctx.cbReturns.pop();
        closeCtrl();
      } else {
        const savedLoops = ctx.loops;
        ctx.loops = [];
        const v = compileExpr(body, ctx);
        ctx.loops = savedLoops;
        if (v.ty === 'f64') code.push(...v.code);
        else if (v.ty === 'i32') code.push(...v.code, 0xb7);
        else fail(`${method} callback must return a number/boolean`);
        code.push(...ls(tRes));
      }
    } else {
      const ptypes = (cbEntry && cbEntry.paramTypes) || [];
      for (let j = 0; j < cbEntry.fixedCount; j++) {
        const kind = kinds[j];
        const want = ptypes[j] || 'f64';
        if (kind === 'el') code.push(...lg(tEl));
        else if (kind === 'acc') code.push(...lg(tAcc));
        else if (kind === 'idx') {
          if (want === 'f64') code.push(...lg(tI), 0xb7);
          else code.push(...lg(tI));
        } else if (kind === 'array') {
          if (want === 'array') code.push(...lg(tP));
          else code.push(...F64_ZERO);
        } else fail(`internal callback arg ${kind}`);
      }
      code.push(0x10, ...uleb(funcIndex.get(cbEntry.name)));
      code.push(...ls(tRes));
    }
  };
  const emitTruthyRes = () => {
    code.push(...lg(tRes), ...F64_ZERO, 0x62, ...lg(tRes), ...lg(tRes), 0x61, 0x71);
  };

  // Load source pointer and length.
  code.push(...lg(lidx), ...ls(tP));
  code.push(...lg(tP), 0x28, 0x02, 0x00, ...ls(tLen));

  const allocResult = () => {
    code.push(0x23, 0x00, ...ls(tDst));
    code.push(...lg(tDst), 0x41, 0x00, 0x36, 0x02, 0x00); // len = 0 initially
    code.push(...lg(tLen), ...ls(tCap));
    code.push(...lg(tCap), 0x41, 0x01, 0x48, 0x04, 0x40, 0x41, 0x01, ...ls(tCap), 0x0b);
    code.push(...lg(tDst), ...I64(4), I64_ADD, ...lg(tCap), 0x36, 0x02, 0x00);
    code.push(...lg(tDst), ...I64(8), I64_ADD, ...lg(tCap), I64_EXT, ...I64(3), I64_SHL, I64_ADD, 0x24, 0x00);
  };
  const emitLoopOpen = () => {
    code.push(0x41, 0x00, ...ls(tI));
    const exitIdx = openBlock();
    const loopIdx = openLoop();
    code.push(...lg(tI), ...lg(tLen), 0x48, 0x45, 0x0d, ...uleb(ctx.nest - 1 - exitIdx));
    return { exitIdx, loopIdx };
  };
  const emitLoopClose = (loopIdx) => {
    code.push(...lg(tI), 0x41, 0x01, 0x6a, ...ls(tI));
    brTo(loopIdx);
    closeCtrl();
    closeCtrl();
  };

  let resultTy = 'f64';
  if (method === 'map' || method === 'filter') {
    allocResult(); resultTy = 'array';
    if (method === 'filter') code.push(0x41, 0x00, ...ls(tOut));
    const { loopIdx } = emitLoopOpen();
    emitLoadEl(); code.push(...ls(tEl));
    emitInvoke(['el', 'idx', 'array']);
    if (method === 'map') {
      code.push(...lg(tI), ...ls(tOut));
      emitStoreEl();
      emitLoopClose(loopIdx);
      code.push(...lg(tDst), ...lg(tLen), 0x36, 0x02, 0x00);
    } else {
      emitTruthyRes();
      openIf();
      emitStoreEl();
      code.push(...lg(tOut), 0x41, 0x01, 0x6a, ...ls(tOut));
      closeCtrl();
      emitLoopClose(loopIdx);
      code.push(...lg(tDst), ...lg(tOut), 0x36, 0x02, 0x00);
    }
    code.push(...lg(tDst));
  } else if (method === 'forEach') {
    resultTy = 'f64';
    const { loopIdx } = emitLoopOpen();
    emitLoadEl(); code.push(...ls(tEl));
    emitInvoke(['el', 'idx', 'array']);
    emitLoopClose(loopIdx);
    code.push(...F64_ZERO);
  } else if (method === 'some' || method === 'every' || method === 'find' || method === 'findIndex') {
    const tFlag = ctx.temp('i32');
    if (method === 'every') code.push(0x41, 0x01, ...ls(tFlag));
    else code.push(0x41, 0x00, ...ls(tFlag));
    if (method === 'find') code.push(...F64_ZERO, ...ls(tRes));
    if (method === 'findIndex') code.push(0x44, ...f64bytes(-1), ...ls(tRes));
    const { exitIdx, loopIdx } = emitLoopOpen();
    emitLoadEl(); code.push(...ls(tEl));
    emitInvoke(['el', 'idx', 'array']);
    emitTruthyRes();
    if (method === 'every') code.push(0x45);
    openIf();
    if (method === 'some') code.push(0x41, 0x01, ...ls(tFlag));
    else if (method === 'every') code.push(0x41, 0x00, ...ls(tFlag));
    else if (method === 'find') code.push(...lg(tEl), ...ls(tRes));
    else code.push(...lg(tI), 0xb7, ...ls(tRes));
    brTo(exitIdx);
    closeCtrl();
    emitLoopClose(loopIdx);
    if (method === 'some' || method === 'every') { code.push(...lg(tFlag)); resultTy = 'i32'; }
    else { code.push(...lg(tRes)); resultTy = 'f64'; }
  } else if (method === 'reduce') {
    if (args.length < 1 || args.length > 2) fail('reduce expects callback and optional initial value');
    resultTy = 'f64';
    if (args.length === 2) {
      const init = compileExpr(args[1], ctx);
      if (init.ty !== 'f64') fail('reduce initial value must be numeric');
      code.push(...init.code, ...ls(tAcc));
      code.push(0x41, 0x00, ...ls(tI));
    } else {
      code.push(...lg(tLen), 0x45, 0x04, 0x40, 0x00, 0x0b);
      code.push(...lg(tP), ...I64(8), I64_ADD, 0x2b, 0x03, 0x00, ...ls(tAcc));
      code.push(0x41, 0x01, ...ls(tI));
    }
    const exitIdx = openBlock();
    const loopIdx = openLoop();
    code.push(...lg(tI), ...lg(tLen), 0x48, 0x45, 0x0d, ...uleb(ctx.nest - 1 - exitIdx));
    emitLoadEl(); code.push(...ls(tEl));
    emitInvoke(['acc', 'el', 'idx', 'array']);
    code.push(...lg(tRes), ...ls(tAcc));
    code.push(...lg(tI), 0x41, 0x01, 0x6a, ...ls(tI));
    brTo(loopIdx);
    closeCtrl(); closeCtrl();
    code.push(...lg(tAcc));
  } else {
    fail(`unsupported array method ${method}`);
  }
  if (inline) ctx.exitScope();
  return { code, ty: resultTy };
}

function compileStrCase(mode, baseLidx, ctx) {
  const lg = (i) => [0x20, ...uleb(i)];
  const ls = (i) => [0x21, ...uleb(i)];
  const tA = ctx.temp('i64'), tLen = ctx.temp('i32'), tPos = ctx.temp('i32');
  const tP = ctx.temp('i64'), tOut = ctx.temp('i32'), tCap = ctx.temp('i32');
  const tCP = ctx.temp('i32'), tCPLen = ctx.temp('i32'), tB0 = ctx.temp('i32');
  const tB1 = ctx.temp('i32'), tB2 = ctx.temp('i32'), tB3 = ctx.temp('i32');
  const tSp = ctx.temp('i32');
  const code = [];
  const byteAt = (posExpr, off = 0) => [
    ...lg(tA), ...I64(4), I64_ADD, ...posExpr, I64_EXT, I64_ADD, 0x2d, 0x00, ...uleb(off),
  ];
  code.push(0x20, ...uleb(baseLidx), ...ls(tA));
  code.push(...lg(tA), 0x28, 0x02, 0x00, ...ls(tLen));
  // allocate 4*len + 8 payload bytes (plus 4-byte length header)
  code.push(...lg(tLen), 0x41, 0x02, 0x74, 0x41, 0x08, 0x6a, ...ls(tCap));
  code.push(0x41, 0x04, ...lg(tCap), 0x6a, 0x41, 0x07, 0x6a, 0x41, 0x78, 0x71, ...ls(tSp));
  code.push(0x23, 0x00, ...ls(tP));
  code.push(...lg(tP), ...lg(tSp), I64_EXT, I64_ADD, 0x24, 0x00);
  code.push(0x41, 0x00, ...ls(tOut));
  code.push(0x41, 0x00, ...ls(tPos));
  // append cp from tCP: if tSp>0 special handled by branches; normal encode
  const appendByte = (valBytes) => {
    code.push(...lg(tP), ...I64(4), I64_ADD, ...lg(tOut), I64_EXT, I64_ADD, ...valBytes, 0x3a, 0x00, 0x00);
    code.push(...lg(tOut), 0x41, 0x01, 0x6a, ...ls(tOut));
  };
  const appendConstByte = (b) => appendByte([0x41, ...sleb(b)]);
  // emit encoding of tCP (1..4 bytes)
  const appendCP = () => {
    code.push(...lg(tCP), 0x41, ...sleb(0x80), 0x48, 0x04, 0x40);
    appendByte([...lg(tCP)]);
    code.push(0x05);
    code.push(...lg(tCP), 0x41, ...sleb(0x800), 0x48, 0x04, 0x40);
    appendByte([...lg(tCP), 0x41, ...sleb(6), 0x76, 0x41, ...sleb(0xc0), 0x72]);
    appendByte([...lg(tCP), 0x41, ...sleb(0x3f), 0x71, 0x41, ...sleb(0x80), 0x72]);
    code.push(0x05);
    code.push(...lg(tCP), 0x41, ...sleb(0x10000), 0x48, 0x04, 0x40);
    appendByte([...lg(tCP), 0x41, ...sleb(12), 0x76, 0x41, ...sleb(0xe0), 0x72]);
    appendByte([...lg(tCP), 0x41, ...sleb(6), 0x76, 0x41, ...sleb(0x3f), 0x71, 0x41, ...sleb(0x80), 0x72]);
    appendByte([...lg(tCP), 0x41, ...sleb(0x3f), 0x71, 0x41, ...sleb(0x80), 0x72]);
    code.push(0x05);
    appendByte([...lg(tCP), 0x41, ...sleb(18), 0x76, 0x41, ...sleb(0xf0), 0x72]);
    appendByte([...lg(tCP), 0x41, ...sleb(12), 0x76, 0x41, ...sleb(0x3f), 0x71, 0x41, ...sleb(0x80), 0x72]);
    appendByte([...lg(tCP), 0x41, ...sleb(6), 0x76, 0x41, ...sleb(0x3f), 0x71, 0x41, ...sleb(0x80), 0x72]);
    appendByte([...lg(tCP), 0x41, ...sleb(0x3f), 0x71, 0x41, ...sleb(0x80), 0x72]);
    code.push(0x0b, 0x0b, 0x0b);
  };
  const emitAddRange = (lo, hi, delta) => {
    code.push(...lg(tCP), 0x41, ...sleb(lo), 0x4e, // ge_s
              ...lg(tCP), 0x41, ...sleb(hi), 0x4c, 0x71); // le_s & 
    code.push(0x04, 0x40);
    code.push(...lg(tCP), 0x41, ...sleb(delta), 0x6a, ...ls(tCP));
    code.push(0x0b);
  };
  // main decode loop
  code.push(0x02, 0x40, 0x03, 0x40);
  code.push(...lg(tPos), ...lg(tLen), 0x4e, 0x0d, 0x01); // pos >= len -> exit
  code.push(...byteAt(lg(tPos)), ...ls(tB0));
  code.push(...byteAt(lg(tPos), 1), ...ls(tB1));
  code.push(...byteAt(lg(tPos), 2), ...ls(tB2));
  code.push(...byteAt(lg(tPos), 3), ...ls(tB3));
  // decode based on b0
  code.push(...lg(tB0), 0x41, ...sleb(0x80), 0x48, 0x04, 0x40);
  code.push(...lg(tB0), ...ls(tCP));
  code.push(0x41, 0x01, ...ls(tCPLen));
  code.push(0x05);
  code.push(...lg(tB0), 0x41, ...sleb(0xe0), 0x48, 0x04, 0x40); // < 0xE0
  // b0 < 0xE0 (but >= 0x80)
  code.push(...lg(tB0), 0x41, ...sleb(0x1f), 0x71, 0x41, 0x06, 0x74,
            ...lg(tB1), 0x41, ...sleb(0x3f), 0x71, 0x72, ...ls(tCP));
  code.push(0x41, 0x02, ...ls(tCPLen));
  code.push(0x05);
  code.push(...lg(tB0), 0x41, ...sleb(0xf0), 0x48, 0x04, 0x40);
  code.push(...lg(tB0), 0x41, ...sleb(0x0f), 0x71, 0x41, 0x0c, 0x74,
            ...lg(tB1), 0x41, ...sleb(0x3f), 0x71, 0x41, 0x06, 0x74, 0x72,
            ...lg(tB2), 0x41, ...sleb(0x3f), 0x71, 0x72, ...ls(tCP));
  code.push(0x41, 0x03, ...ls(tCPLen));
  code.push(0x05);
  // 4-byte
  code.push(...lg(tB0), 0x41, ...sleb(0x07), 0x71, 0x41, 0x12, 0x74,
            ...lg(tB1), 0x41, ...sleb(0x3f), 0x71, 0x41, 0x0c, 0x74, 0x72,
            ...lg(tB2), 0x41, ...sleb(0x3f), 0x71, 0x41, 0x06, 0x74, 0x72,
            ...lg(tB3), 0x41, ...sleb(0x3f), 0x71, 0x72, ...ls(tCP));
  code.push(0x41, 0x04, ...ls(tCPLen));
  code.push(0x0b, 0x0b, 0x0b); // end 4/3/2/1 ifs
  // advance pos by cpLen (old pos retained for checks)
  code.push(0x41, 0x00, ...ls(tSp));
  if (mode === 'upper') {
    emitAddRange(0x61, 0x7a, -32);
    emitAddRange(0xe0, 0xf6, -32);
    emitAddRange(0xf8, 0xfe, -32);
    emitAddRange(0x3b1, 0x3c1, -32);
    emitAddRange(0x3c3, 0x3cb, -32);
    // special ß -> SS
    code.push(...lg(tCP), 0x41, ...sleb(0xdf), 0x46, 0x04, 0x40, 0x41, 0x01, ...ls(tSp), 0x0b);
    // final sigma ς -> Σ
    code.push(...lg(tCP), 0x41, ...sleb(0x3c2), 0x46, 0x04, 0x40, 0x41, ...sleb(0x3a3), ...ls(tCP), 0x0b);
    // ligature ﬁ U+FB01 -> FI
    code.push(...lg(tCP), 0x41, ...sleb(0xfb01), 0x46, 0x04, 0x40, 0x41, 0x02, ...ls(tSp), 0x0b);
  } else {
    emitAddRange(0x41, 0x5a, 32);
    emitAddRange(0xc0, 0xd6, 32);
    emitAddRange(0xd8, 0xde, 32);
    emitAddRange(0x391, 0x3a1, 32);
    emitAddRange(0x3a3, 0x3ab, 32);
    // İ U+0130 -> i + U+0307
    code.push(...lg(tCP), 0x41, ...sleb(0x130), 0x46, 0x04, 0x40, 0x41, 0x03, ...ls(tSp), 0x0b);
    // ligature ﬁ -> fi
    code.push(...lg(tCP), 0x41, ...sleb(0xfb01), 0x46, 0x04, 0x40, 0x41, 0x04, ...ls(tSp), 0x0b);
    // Σ final sigma: if Σ and it is the last codepoint -> ς
    code.push(...lg(tCP), 0x41, ...sleb(0x3c3), 0x46, 0x04, 0x40);
    code.push(...lg(tPos), ...lg(tCPLen), 0x6a, ...lg(tLen), 0x46, 0x04, 0x40);
    code.push(0x41, ...sleb(0x3c2), ...ls(tCP));
    code.push(0x0b, 0x0b);
  }
  // append: special cases or encode cp
  code.push(...lg(tSp), 0x04, 0x40);
  // sp == 1: ß -> SS
  code.push(...lg(tSp), 0x41, 0x01, 0x46, 0x04, 0x40);
  appendConstByte(0x53); appendConstByte(0x53);
  code.push(0x05);
  // sp == 2: ﬁ -> FI
  code.push(...lg(tSp), 0x41, 0x02, 0x46, 0x04, 0x40);
  appendConstByte(0x46); appendConstByte(0x49);
  code.push(0x05);
  // sp == 3: İ lower -> i + U+0307 (0x69, 0xcc, 0x87)
  code.push(...lg(tSp), 0x41, 0x03, 0x46, 0x04, 0x40);
  appendConstByte(0x69); appendConstByte(0xcc); appendConstByte(0x87);
  code.push(0x05);
  // sp == 4: ﬁ lower -> fi
  appendConstByte(0x66); appendConstByte(0x69);
  code.push(0x0b, 0x0b, 0x0b);
  code.push(0x05);
  appendCP();
  code.push(0x0b); // end sp if
  // pos += cpLen; br loop
  code.push(...lg(tPos), ...lg(tCPLen), 0x6a, ...ls(tPos), 0x0c, 0x00);
  code.push(0x0b, 0x0b);
  code.push(...lg(tP), ...lg(tOut), 0x36, 0x02, 0x00);
  code.push(...lg(tP));
  return { code, ty: 'str' };
}

function compileStrPad(mode, baseLidx, args, ctx) {
  if (args.length < 1 || args.length > 2) fail(`String.${mode} expects 1 or 2 arguments`);
  const lg = (i) => [0x20, ...uleb(i)];
  const ls = (i) => [0x21, ...uleb(i)];
  const tA = ctx.temp('i64'), tP = ctx.temp('i64'), tPad = ctx.temp('i64'), tRes = ctx.temp('i64');
  const tLen = ctx.temp('i32'), tTarget = ctx.temp('i32'), tPadLen = ctx.temp('i32');
  const tNeed = ctx.temp('i32'), tI = ctx.temp('i32'), tSz = ctx.temp('i32');
  const code = [];
  code.push(0x20, ...uleb(baseLidx), ...ls(tA));
  code.push(...lg(tA), 0x28, 0x02, 0x00, ...ls(tLen));
  code.push(...compileToI32(args[0], ctx), ...ls(tTarget));
  if (args[1]) {
    const padExpr = compileExpr(args[1], ctx);
    if (padExpr.ty !== 'str') fail(`String.${mode} padding must be a string`);
    code.push(...padExpr.code, ...ls(tPad));
  } else {
    const sp = compileStringLiteral(' ', ctx);
    code.push(...sp.code, ...ls(tPad));
  }
  code.push(...lg(tA), ...ls(tRes));
  code.push(...lg(tPad), 0x28, 0x02, 0x00, ...ls(tPadLen));
  // if (target > len && padLen > 0) { allocate & fill }
  code.push(...lg(tTarget), ...lg(tLen), 0x4a,
            ...lg(tPadLen), 0x41, 0x00, 0x4a, 0x71, 0x04, 0x40);
  code.push(...lg(tTarget), ...lg(tLen), 0x6b, ...ls(tNeed));
  code.push(0x41, 0x04, ...lg(tTarget), 0x6a, 0x41, 0x07, 0x6a, 0x41, 0x78, 0x71, ...ls(tSz));
  code.push(0x23, 0x00, ...ls(tP));
  code.push(...lg(tP), ...lg(tTarget), 0x36, 0x02, 0x00);
  code.push(...lg(tP), ...lg(tSz), I64_EXT, I64_ADD, 0x24, 0x00);
  code.push(0x41, 0x00, ...ls(tI));
  code.push(0x02, 0x40, 0x03, 0x40);
  code.push(...lg(tI), ...lg(tTarget), 0x48, 0x45, 0x0d, 0x01);
  if (mode === 'padStart') {
    code.push(...lg(tI), ...lg(tNeed), 0x48, 0x04, 0x40);
    code.push(...lg(tP), ...I64(4), I64_ADD, ...lg(tI), I64_EXT, I64_ADD);
    code.push(...lg(tPad), ...I64(4), I64_ADD, ...lg(tI), ...lg(tPadLen), 0x6f, I64_EXT, I64_ADD, 0x2d, 0x00, 0x00);
    code.push(0x3a, 0x00, 0x00);
    code.push(0x05);
    code.push(...lg(tP), ...I64(4), I64_ADD, ...lg(tI), I64_EXT, I64_ADD);
    code.push(...lg(tA), ...I64(4), I64_ADD, ...lg(tI), ...lg(tNeed), 0x6b, I64_EXT, I64_ADD, 0x2d, 0x00, 0x00);
    code.push(0x3a, 0x00, 0x00);
    code.push(0x0b);
  } else {
    code.push(...lg(tI), ...lg(tLen), 0x48, 0x04, 0x40);
    code.push(...lg(tP), ...I64(4), I64_ADD, ...lg(tI), I64_EXT, I64_ADD);
    code.push(...lg(tA), ...I64(4), I64_ADD, ...lg(tI), I64_EXT, I64_ADD, 0x2d, 0x00, 0x00);
    code.push(0x3a, 0x00, 0x00);
    code.push(0x05);
    code.push(...lg(tP), ...I64(4), I64_ADD, ...lg(tI), I64_EXT, I64_ADD);
    code.push(...lg(tPad), ...I64(4), I64_ADD, ...lg(tI), ...lg(tLen), 0x6b, ...lg(tPadLen), 0x6f, I64_EXT, I64_ADD, 0x2d, 0x00, 0x00);
    code.push(0x3a, 0x00, 0x00);
    code.push(0x0b);
  }
  code.push(...lg(tI), 0x41, 0x01, 0x6a, ...ls(tI), 0x0c, 0x00);
  code.push(0x0b, 0x0b);
  code.push(...lg(tP), ...ls(tRes));
  code.push(0x0b); // end if target>len
  code.push(...lg(tRes));
  return { code, ty: 'str' };
}

function compileStrAt(baseLidx, arg, ctx) {
  const lg = (i) => [0x20, ...uleb(i)];
  const ls = (i) => [0x21, ...uleb(i)];
  const tA = ctx.temp('i64'), tLen = ctx.temp('i32'), tIdx = ctx.temp('i32'), tB = ctx.temp('i32');
  const tRes = ctx.temp('f64');
  const code = [];
  code.push(0x20, ...uleb(baseLidx), ...ls(tA));
  code.push(...lg(tA), 0x28, 0x02, 0x00, ...ls(tLen));
  code.push(...compileToI32(arg, ctx), ...ls(tIdx));
  code.push(...lg(tIdx), 0x41, 0x00, 0x48, 0x04, 0x40, ...lg(tIdx), ...lg(tLen), 0x6a, ...ls(tIdx), 0x0b);
  code.push(0x44, ...f64bytes(NaN), ...ls(tRes));
  // in range: idx >=0 && idx < len
  code.push(...lg(tIdx), 0x41, 0x00, 0x4e, ...lg(tIdx), ...lg(tLen), 0x48, 0x71, 0x04, 0x40);
  code.push(...lg(tA), ...I64(4), I64_ADD, ...lg(tIdx), I64_EXT, I64_ADD, 0x2d, 0x00, 0x00, ...ls(tB));
  code.push(...lg(tB), 0x41, ...sleb(0x3f), 0x71, 0x41, ...sleb(0x80), 0x46, 0x04, 0x40, 0x00, 0x0b);
  code.push(...lg(tB), 0xb7, ...ls(tRes));
  code.push(0x0b);
  code.push(...lg(tRes));
  return { code, ty: 'f64' };
}

function compileStrCodePointAt(baseLidx, arg, ctx) {
  const lg = (i) => [0x20, ...uleb(i)];
  const ls = (i) => [0x21, ...uleb(i)];
  const tA = ctx.temp('i64'), tLen = ctx.temp('i32'), tIdx = ctx.temp('i32');
  const tB0 = ctx.temp('i32'), tCP = ctx.temp('i32'), tRes = ctx.temp('f64');
  const code = [];
  code.push(0x20, ...uleb(baseLidx), ...ls(tA));
  code.push(...lg(tA), 0x28, 0x02, 0x00, ...ls(tLen));
  code.push(...compileToI32(arg, ctx), ...ls(tIdx));
  code.push(0x44, ...f64bytes(NaN), ...ls(tRes));
  // in range?
  code.push(...lg(tIdx), 0x41, 0x00, 0x4e, ...lg(tIdx), ...lg(tLen), 0x48, 0x71, 0x04, 0x40);
  const loadAt = (off) => [...lg(tA), ...I64(4), I64_ADD, ...lg(tIdx), I64_EXT, I64_ADD, 0x2d, 0x00, ...uleb(off)];
  code.push(0x41, 0x00, ...ls(tCP));
  code.push(...loadAt(0), ...ls(tB0));
  code.push(...lg(tB0), 0x41, ...sleb(0x3f), 0x71, 0x41, ...sleb(0x80), 0x46, 0x04, 0x40, 0x00, 0x0b);
  code.push(...lg(tB0), 0x41, ...sleb(0x80), 0x48, 0x04, 0x40, ...lg(tB0), ...ls(tCP), 0x05);
  code.push(...lg(tB0), 0x41, ...sleb(0xe0), 0x48, 0x04, 0x40);
  code.push(...lg(tB0), 0x41, ...sleb(0x1f), 0x71, 0x41, 0x06, 0x74, ...loadAt(1), 0x41, ...sleb(0x3f), 0x71, 0x72, ...ls(tCP), 0x05);
  code.push(...lg(tB0), 0x41, ...sleb(0xf0), 0x48, 0x04, 0x40);
  code.push(...lg(tB0), 0x41, ...sleb(0x0f), 0x71, 0x41, 0x0c, 0x74, ...loadAt(1), 0x41, ...sleb(0x3f), 0x71, 0x41, 0x06, 0x74, 0x72, ...loadAt(2), 0x41, ...sleb(0x3f), 0x71, 0x72, ...ls(tCP));
  code.push(0x05);
  code.push(...lg(tB0), 0x41, ...sleb(0x07), 0x71, 0x41, 0x12, 0x74, ...loadAt(1), 0x41, ...sleb(0x3f), 0x71, 0x41, 0x0c, 0x74, 0x72,
            ...loadAt(2), 0x41, ...sleb(0x3f), 0x71, 0x41, 0x06, 0x74, 0x72, ...loadAt(3), 0x41, ...sleb(0x3f), 0x71, 0x72, ...ls(tCP));
  code.push(0x0b, 0x0b, 0x0b);
  code.push(...lg(tCP), 0xb7, ...ls(tRes));
  code.push(0x0b);
  code.push(...lg(tRes));
  return { code, ty: 'f64' };
}

function compileStrReplace(mode, baseLidx, args, ctx) {
  if (args.length !== 2) fail(`String.${mode} expects two arguments`);
  const pExpr = compileExpr(args[0], ctx);
  if (pExpr.ty !== 'str') fail(`String.${mode} pattern must be a string`);
  const rExpr = compileExpr(args[1], ctx);
  if (rExpr.ty !== 'str') fail(`String.${mode} replacement must be a string`);
  const lg = (i) => [0x20, ...uleb(i)];
  const ls = (i) => [0x21, ...uleb(i)];
  const tA = ctx.temp('i64'), tB = ctx.temp('i64'), tC = ctx.temp('i64'), tP = ctx.temp('i64');
  const tLA = ctx.temp('i32'), tLB = ctx.temp('i32'), tLC = ctx.temp('i32');
  const tOut = ctx.temp('i32'), tTotal = ctx.temp('i32'), tSz = ctx.temp('i32');
  const code = [];
  code.push(0x20, ...uleb(baseLidx), ...ls(tA));
  code.push(...pExpr.code, ...ls(tB));
  code.push(...rExpr.code, ...ls(tC));
  code.push(...lg(tA), 0x28, 0x02, 0x00, ...ls(tLA));
  code.push(...lg(tB), 0x28, 0x02, 0x00, ...ls(tLB));
  code.push(...lg(tC), 0x28, 0x02, 0x00, ...ls(tLC));
  code.push(...lg(tLB), 0x45, 0x04, 0x40, 0x00, 0x0b); // empty pattern unsupported -> trap

  const emitPass = (write) => {
    let n = 0;
    const openBlock = () => { code.push(0x02, 0x40); const idx = n; n++; return idx; };
    const openLoop = () => { code.push(0x03, 0x40); const idx = n; n++; return idx; };
    const closeCtrl = () => { n--; code.push(0x0b); };
    const openIf = () => { code.push(0x04, 0x40); n++; };
    const openElse = () => { code.push(0x05); };
    const closeIf = () => { n--; code.push(0x0b); };
    const brTo = (idx) => { code.push(0x0c, ...uleb(n - 1 - idx)); };
    const tI = ctx.temp('i32'), tPrev = ctx.temp('i32'), tRepl = ctx.temp('i32');
    const tJ = ctx.temp('i32'), tM = ctx.temp('i32'), tR = ctx.temp('i32');
    const tCh = ctx.temp('i32'), tNext = ctx.temp('i32'), tStart = ctx.temp('i32'), tEnd = ctx.temp('i32');
    const loadByte = (ptrLocal, idxLocal, destLocal) => {
      code.push(...lg(ptrLocal), ...I64(4), I64_ADD, ...lg(idxLocal), I64_EXT, I64_ADD, 0x2d, 0x00, 0x00, ...ls(destLocal));
    };
    const emitCh = () => {
      if (write) {
        code.push(...lg(tP), ...I64(4), I64_ADD, ...lg(tOut), I64_EXT, I64_ADD, ...lg(tCh), 0x3a, 0x00, 0x00);
      }
      code.push(...lg(tOut), 0x41, 0x01, 0x6a, ...ls(tOut));
    };
    const emitConst = (b) => {
      code.push(0x41, ...sleb(b), ...ls(tCh));
      emitCh();
    };
    const emitCopy = (srcLocal, startLocal, endLocal) => {
      const tK = ctx.temp('i32');
      code.push(...lg(startLocal), ...ls(tK));
      const exitIdx = openBlock();
      const loopIdx = openLoop();
      code.push(...lg(tK), ...lg(endLocal), 0x48, 0x45, 0x0d, ...uleb(n - 1 - exitIdx));
      loadByte(srcLocal, tK, tCh);
      emitCh();
      code.push(...lg(tK), 0x41, 0x01, 0x6a, ...ls(tK));
      brTo(loopIdx);
      closeCtrl(); closeCtrl();
    };

    // pass state init
    code.push(0x41, 0x00, ...ls(tI));
    code.push(0x41, 0x00, ...ls(tPrev));
    code.push(0x41, 0x00, ...ls(tRepl));
    code.push(0x41, 0x00, ...ls(tOut));
    const exitIdx = openBlock();
    const loopIdx = openLoop();
    // if i > lenA - lenB br exit
    code.push(...lg(tI), ...lg(tLA), ...lg(tLB), 0x6b, 0x4a, 0x0d, ...uleb(n - 1 - exitIdx));
    if (mode !== 'replaceAll') {
      code.push(...lg(tRepl));
      openIf();
      brTo(exitIdx);
      closeIf();
    }
    // enumerate matches at i
    code.push(0x41, 0x00, ...ls(tJ));
    code.push(0x41, 0x01, ...ls(tM));
    const mExit = openBlock();
    const mLoop = openLoop();
    code.push(...lg(tJ), ...lg(tLB), 0x4e, 0x0d, ...uleb(n - 1 - mExit)); // j>=lenB -> match success
    code.push(...lg(tI), ...lg(tJ), 0x6a, ...ls(tStart));
    loadByte(tA, tStart, tCh);
    loadByte(tB, tJ, tEnd);
    code.push(...lg(tCh), ...lg(tEnd), 0x47);
    openIf();
    code.push(0x41, 0x00, ...ls(tM));
    brTo(mExit);
    closeIf();
    code.push(...lg(tJ), 0x41, 0x01, 0x6a, ...ls(tJ));
    brTo(mLoop);
    closeCtrl(); closeCtrl();
    // no match (m == 0) -> i++ and continue
    code.push(...lg(tM), 0x45);
    openIf();
    code.push(...lg(tI), 0x41, 0x01, 0x6a, ...ls(tI));
    brTo(loopIdx);
    closeIf();
    // match: copy [prev, i)
    emitCopy(tA, tPrev, tI);
    // replacement expansion over r=0..lenC-1
    code.push(0x41, 0x00, ...ls(tR));
    const rExit = openBlock();
    const rLoop = openLoop();
    code.push(...lg(tR), ...lg(tLC), 0x48, 0x45, 0x0d, ...uleb(n - 1 - rExit));
    loadByte(tC, tR, tCh);
    // if ch == '$' && r+1 < lenC
    code.push(...lg(tCh), 0x41, ...sleb(0x24), 0x46,
              ...lg(tR), 0x41, 0x01, 0x6a, ...lg(tLC), 0x48, 0x71);
    openIf();
    code.push(...lg(tR), 0x41, 0x01, 0x6a, ...ls(tEnd));
    loadByte(tC, tEnd, tNext);
    // $$ -> '$'
    code.push(...lg(tNext), 0x41, ...sleb(0x24), 0x46);
    openIf();
    emitConst(0x24);
    code.push(...lg(tR), 0x41, 0x02, 0x6a, ...ls(tR));
    openElse();
    // $& -> matched pattern
    code.push(...lg(tNext), 0x41, ...sleb(0x26), 0x46);
    openIf();
    code.push(0x41, 0x00, ...ls(tStart));
    code.push(...lg(tLB), ...ls(tEnd));
    emitCopy(tB, tStart, tEnd);
    code.push(...lg(tR), 0x41, 0x02, 0x6a, ...ls(tR));
    openElse();
    // $` -> prefix [0,i)
    code.push(...lg(tNext), 0x41, ...sleb(0x60), 0x46);
    openIf();
    code.push(0x41, 0x00, ...ls(tStart));
    code.push(...lg(tI), ...ls(tEnd));
    emitCopy(tA, tStart, tEnd);
    code.push(...lg(tR), 0x41, 0x02, 0x6a, ...ls(tR));
    openElse();
    // $' -> suffix [i+lenB, lenA)
    code.push(...lg(tNext), 0x41, ...sleb(0x27), 0x46);
    openIf();
    code.push(...lg(tI), ...lg(tLB), 0x6a, ...ls(tStart));
    code.push(...lg(tLA), ...ls(tEnd));
    emitCopy(tA, tStart, tEnd);
    code.push(...lg(tR), 0x41, 0x02, 0x6a, ...ls(tR));
    openElse();
    // unrecognized $x: emit the '$' only, leave next char for next iteration
    emitConst(0x24);
    code.push(...lg(tR), 0x41, 0x01, 0x6a, ...ls(tR));
    closeIf(); // E ($')
    closeIf(); // D ($`)
    closeIf(); // C ($&)
    closeIf(); // B ($$)
    openElse();
    // ordinary byte
    emitCh();
    code.push(...lg(tR), 0x41, 0x01, 0x6a, ...ls(tR));
    closeIf(); // ch=='$' if/else
    brTo(rLoop);
    closeCtrl(); closeCtrl();
    // after match
    code.push(...lg(tI), ...lg(tLB), 0x6a, ...ls(tPrev));
    code.push(...lg(tPrev), ...ls(tI));
    code.push(0x41, 0x01, ...ls(tRepl));
    brTo(loopIdx);
    closeCtrl(); closeCtrl();
    // copy tail [prev, lenA)
    emitCopy(tA, tPrev, tLA);
  };

  emitPass(false);
  code.push(...lg(tOut), ...ls(tTotal));
  code.push(0x41, 0x04, ...lg(tTotal), 0x6a, 0x41, 0x07, 0x6a, 0x41, 0x78, 0x71, ...ls(tSz));
  code.push(0x23, 0x00, ...ls(tP));
  code.push(...lg(tP), ...lg(tTotal), 0x36, 0x02, 0x00);
  code.push(...lg(tP), ...lg(tSz), I64_EXT, I64_ADD, 0x24, 0x00);
  emitPass(true);
  code.push(...lg(tP));
  return { code, ty: 'str' };
}

function compileFromCodePoint(args, ctx) {
  if (args.length !== 1) fail('String.fromCodePoint expects one argument');
  const lg = (i) => [0x20, ...uleb(i)];
  const ls = (i) => [0x21, ...uleb(i)];
  const tP = ctx.temp('i64'), tCP = ctx.temp('i32'), tLen = ctx.temp('i32');
  const code = [];
  code.push(...compileToI32(args[0], ctx), ...ls(tCP));
  code.push(0x23, 0x00, ...ls(tP));
  code.push(...lg(tP), ...I64(4 + 8), I64_ADD, 0x24, 0x00);
  code.push(0x41, 0x00, ...ls(tLen));
  const appendByte = (val, off) => {
    code.push(...lg(tP), ...I64(4 + off), I64_ADD, ...val, 0x3a, 0x00, 0x00);
  };
  // encode cp based on range
  code.push(...lg(tCP), 0x41, ...sleb(0x80), 0x48, 0x04, 0x40);
  appendByte([...lg(tCP)], 0); code.push(0x41, 0x01, ...ls(tLen));
  code.push(0x05);
  code.push(...lg(tCP), 0x41, ...sleb(0x800), 0x48, 0x04, 0x40);
  appendByte([...lg(tCP), 0x41, ...sleb(6), 0x76, 0x41, ...sleb(0xc0), 0x72], 0);
  appendByte([...lg(tCP), 0x41, ...sleb(0x3f), 0x71, 0x41, ...sleb(0x80), 0x72], 1);
  code.push(0x41, 0x02, ...ls(tLen));
  code.push(0x05);
  code.push(...lg(tCP), 0x41, ...sleb(0x10000), 0x48, 0x04, 0x40);
  appendByte([...lg(tCP), 0x41, ...sleb(12), 0x76, 0x41, ...sleb(0xe0), 0x72], 0);
  appendByte([...lg(tCP), 0x41, ...sleb(6), 0x76, 0x41, ...sleb(0x3f), 0x71, 0x41, ...sleb(0x80), 0x72], 1);
  appendByte([...lg(tCP), 0x41, ...sleb(0x3f), 0x71, 0x41, ...sleb(0x80), 0x72], 2);
  code.push(0x41, 0x03, ...ls(tLen));
  code.push(0x05);
  appendByte([...lg(tCP), 0x41, ...sleb(18), 0x76, 0x41, ...sleb(0xf0), 0x72], 0);
  appendByte([...lg(tCP), 0x41, ...sleb(12), 0x76, 0x41, ...sleb(0x3f), 0x71, 0x41, ...sleb(0x80), 0x72], 1);
  appendByte([...lg(tCP), 0x41, ...sleb(6), 0x76, 0x41, ...sleb(0x3f), 0x71, 0x41, ...sleb(0x80), 0x72], 2);
  appendByte([...lg(tCP), 0x41, ...sleb(0x3f), 0x71, 0x41, ...sleb(0x80), 0x72], 3);
  code.push(0x41, 0x04, ...ls(tLen));
  code.push(0x0b, 0x0b, 0x0b);
  code.push(...lg(tP), ...lg(tLen), 0x36, 0x02, 0x00);
  code.push(...lg(tP));
  return { code, ty: 'str' };
}

function compileParseInt(args, ctx) {
  if (args.length < 1 || args.length > 2) fail('parseInt expects 1 or 2 arguments');
  const str = compileExpr(args[0], ctx);
  if (str.ty !== 'str') fail('parseInt first argument must be a string');
  const lg = (i) => [0x20, ...uleb(i)];
  const ls = (i) => [0x21, ...uleb(i)];
  const tA = ctx.temp('i64'), tLen = ctx.temp('i32'), tI = ctx.temp('i32');
  const tCh = ctx.temp('i32'), tRadix = ctx.temp('i32'), tNeg = ctx.temp('i32');
  const tDigits = ctx.temp('i32'), tVal = ctx.temp('f64'), tD = ctx.temp('i32');
  const code = [];
  code.push(...str.code, ...ls(tA));
  code.push(...lg(tA), 0x28, 0x02, 0x00, ...ls(tLen));
  if (args[1]) code.push(...compileToI32(args[1], ctx), ...ls(tRadix));
  else code.push(0x41, ...sleb(10), ...ls(tRadix));
  code.push(0x41, 0x00, ...ls(tI));
  // skip whitespace
  code.push(0x02, 0x40, 0x03, 0x40);
  code.push(...lg(tI), ...lg(tLen), 0x4e, 0x0d, 0x01);
  code.push(...lg(tA), ...I64(4), I64_ADD, ...lg(tI), I64_EXT, I64_ADD, 0x2d, 0x00, 0x00, ...ls(tCh));
  code.push(...lg(tCh), 0x41, ...sleb(0x20), 0x4c, 0x45, 0x0d, 0x01);
  code.push(...lg(tI), 0x41, 0x01, 0x6a, ...ls(tI), 0x0c, 0x00, 0x0b, 0x0b);
  code.push(0x41, 0x00, ...ls(tNeg));
  code.push(...lg(tI), ...lg(tLen), 0x48, 0x04, 0x40);
  code.push(...lg(tA), ...I64(4), I64_ADD, ...lg(tI), I64_EXT, I64_ADD, 0x2d, 0x00, 0x00, ...ls(tCh));
  code.push(...lg(tCh), 0x41, ...sleb(0x2d), 0x46, 0x04, 0x40, 0x41, 0x01, ...ls(tNeg), ...lg(tI), 0x41, 0x01, 0x6a, ...ls(tI), 0x05);
  code.push(...lg(tCh), 0x41, ...sleb(0x2b), 0x46, 0x04, 0x40, ...lg(tI), 0x41, 0x01, 0x6a, ...ls(tI), 0x0b);
  code.push(0x0b);
  code.push(0x0b);
  // radix 0 -> 10 unless 0x prefix; handle 0x for radix 0/16
  code.push(...lg(tRadix), 0x45, 0x04, 0x40, 0x41, ...sleb(10), ...ls(tRadix), 0x0b);
  // valid radix 2..36; otherwise result NaN
  code.push(...lg(tRadix), 0x41, ...sleb(2), 0x4e, ...lg(tRadix), 0x41, ...sleb(36), 0x4c, 0x71);
  code.push(0x04, 0x40);
  code.push(0x44, ...f64bytes(0), ...ls(tVal));
  code.push(0x41, 0x00, ...ls(tDigits));
  code.push(0x02, 0x40, 0x03, 0x40);
  code.push(...lg(tI), ...lg(tLen), 0x4e, 0x0d, 0x01);
  code.push(...lg(tA), ...I64(4), I64_ADD, ...lg(tI), I64_EXT, I64_ADD, 0x2d, 0x00, 0x00, ...ls(tCh));
  // digit value in tD: 0-9, A-Z, a-z
  code.push(0x41, ...sleb(99), ...ls(tD));
  code.push(...lg(tCh), 0x41, ...sleb(0x30), 0x4e, ...lg(tCh), 0x41, ...sleb(0x39), 0x4c, 0x71, 0x04, 0x40,
            ...lg(tCh), 0x41, ...sleb(0x30), 0x6b, ...ls(tD), 0x0b);
  code.push(...lg(tCh), 0x41, ...sleb(0x41), 0x4e, ...lg(tCh), 0x41, ...sleb(0x5a), 0x4c, 0x71, 0x04, 0x40,
            ...lg(tCh), 0x41, ...sleb(0x37), 0x6b, ...ls(tD), 0x0b);
  code.push(...lg(tCh), 0x41, ...sleb(0x61), 0x4e, ...lg(tCh), 0x41, ...sleb(0x7a), 0x4c, 0x71, 0x04, 0x40,
            ...lg(tCh), 0x41, ...sleb(0x57), 0x6b, ...ls(tD), 0x0b);
  // invalid or >= radix -> break
  code.push(...lg(tD), 0x41, ...sleb(99), 0x46, ...lg(tD), ...lg(tRadix), 0x4e, 0x72, 0x0d, 0x01);
  code.push(...lg(tVal), ...lg(tRadix), 0xb7, 0xa2, ...lg(tD), 0xb7, 0xa0, ...ls(tVal));
  code.push(...lg(tDigits), 0x41, 0x01, 0x6a, ...ls(tDigits));
  code.push(...lg(tI), 0x41, 0x01, 0x6a, ...ls(tI), 0x0c, 0x00, 0x0b, 0x0b);
  code.push(...lg(tDigits), 0x45, 0x04, 0x40, 0x44, ...f64bytes(NaN), ...ls(tVal), 0x0b);
  code.push(...lg(tNeg), 0x04, 0x40, ...lg(tVal), 0x9a, ...ls(tVal), 0x0b);
  code.push(0x05);
  code.push(0x44, ...f64bytes(NaN), ...ls(tVal));
  code.push(0x0b);
  code.push(...lg(tVal));
  return { code, ty: 'f64' };
}

function compileNumberToString(valueCode, ctx) {
  const lg = (i) => [0x20, ...uleb(i)];
  const ls = (i) => [0x21, ...uleb(i)];
  const tP = ctx.temp('i64'), tOut = ctx.temp('i32'), tX = ctx.temp('f64');
  const tInt = ctx.temp('f64'), tFrac = ctx.temp('f64'), tScale = ctx.temp('f64');
  const tD = ctx.temp('i32'), tI = ctx.temp('i32'), tJ = ctx.temp('i32'), tT = ctx.temp('i32');
  const tStart = ctx.temp('i32'), tEnd = ctx.temp('i32');
  const code = [];
  code.push(...valueCode, ...ls(tX));
  // allocate 4 + 96 bytes payload
  code.push(0x23, 0x00, ...ls(tP));
  code.push(...lg(tP), ...I64(4 + 96), I64_ADD, 0x24, 0x00);
  code.push(0x41, 0x00, ...ls(tOut));
  const appendCh = (chCode) => {
    code.push(...lg(tP), ...I64(4), I64_ADD, ...lg(tOut), I64_EXT, I64_ADD, ...chCode, 0x3a, 0x00, 0x00);
    code.push(...lg(tOut), 0x41, 0x01, 0x6a, ...ls(tOut));
  };
  const appendC = (b) => appendCh([0x41, ...sleb(b)]);
  const appendStringBytes = (str) => { for (const b of Buffer.from(str, 'utf8')) appendC(b); };
  // special values
  // NaN
  code.push(...lg(tX), ...lg(tX), 0x62);
  code.push(0x04, 0x40);
  appendStringBytes('NaN');
  code.push(0x05);
  // +Inf
  code.push(...lg(tX), 0x44, ...f64bytes(Infinity), 0x61);
  code.push(0x04, 0x40);
  appendStringBytes('Infinity');
  code.push(0x05);
  // -Inf
  code.push(...lg(tX), 0x44, ...f64bytes(-Infinity), 0x61);
  code.push(0x04, 0x40);
  appendStringBytes('-Infinity');
  code.push(0x05);
  // zero (+0 or -0)
  code.push(...lg(tX), 0x44, ...f64bytes(0), 0x61);
  code.push(0x04, 0x40);
  appendC(0x30);
  code.push(0x05);
  // finite non-zero
  // sign
  code.push(...lg(tX), 0x44, ...f64bytes(0), 0x63);
  code.push(0x04, 0x40);
  appendC(0x2d);
  code.push(...lg(tX), 0x9a, ...ls(tX));
  code.push(0x0b);
  // integer part
  code.push(...lg(tX), 0x9d, ...ls(tInt));
  code.push(...lg(tOut), ...ls(tStart));
  code.push(...lg(tInt), 0x44, ...f64bytes(0), 0x61);
  code.push(0x04, 0x40);
  appendC(0x30);
  code.push(0x05);
  // loop while tInt >= 1
  code.push(0x02, 0x40, 0x03, 0x40);
  code.push(...lg(tInt), 0x44, ...f64bytes(1), 0x66, 0x45, 0x0d, 0x01); // if !(int>=1) exit
  // digit = int - floor(int/10)*10
  code.push(...lg(tInt), ...lg(tInt), 0x44, ...f64bytes(10), 0xa3, 0x9c, 0x44, ...f64bytes(10), 0xa2, 0xa1, 0xaa, ...ls(tD));
  appendCh([...lg(tD), 0x41, ...sleb(0x30), 0x6a]);
  code.push(...lg(tInt), 0x44, ...f64bytes(10), 0xa3, 0x9c, ...ls(tInt));
  code.push(0x0c, 0x00, 0x0b, 0x0b);
  code.push(0x0b); // end intpart if
  // reverse [start,out)
  code.push(...lg(tOut), ...ls(tEnd));
  code.push(...lg(tStart), ...ls(tI));
  code.push(...lg(tEnd), 0x41, 0x01, 0x6b, ...ls(tJ));
  code.push(0x02, 0x40, 0x03, 0x40);
  code.push(...lg(tI), ...lg(tJ), 0x4e, 0x0d, 0x01); // i>=j exit
  // swap bytes at P+4+i, P+4+j
  code.push(...lg(tP), ...I64(4), I64_ADD, ...lg(tI), I64_EXT, I64_ADD, 0x2d, 0x00, 0x00, ...ls(tT));
  code.push(...lg(tP), ...I64(4), I64_ADD, ...lg(tI), I64_EXT, I64_ADD,
            ...lg(tP), ...I64(4), I64_ADD, ...lg(tJ), I64_EXT, I64_ADD, 0x2d, 0x00, 0x00, 0x3a, 0x00, 0x00);
  code.push(...lg(tP), ...I64(4), I64_ADD, ...lg(tJ), I64_EXT, I64_ADD, ...lg(tT), 0x3a, 0x00, 0x00);
  code.push(...lg(tI), 0x41, 0x01, 0x6a, ...ls(tI));
  code.push(...lg(tJ), 0x41, 0x01, 0x6b, ...ls(tJ), 0x0c, 0x00, 0x0b, 0x0b);
  // fractional part
  code.push(...lg(tX), ...lg(tX), 0x9d, 0xa1, ...ls(tFrac));
  code.push(...lg(tFrac), 0x44, ...f64bytes(0), 0x62); // frac != 0
  code.push(0x04, 0x40);
  appendC(0x2e);
  code.push(...lg(tOut), ...ls(tStart));
  code.push(0x41, 0x00, ...ls(tD));
  code.push(0x02, 0x40, 0x03, 0x40);
  // stop when d>=12 or frac==0
  code.push(...lg(tD), 0x41, ...sleb(12), 0x4e);
  code.push(...lg(tFrac), 0x44, ...f64bytes(0), 0x61, 0x72); // d>=12 || frac==0
  code.push(0x0d, 0x01);
  code.push(...lg(tFrac), 0x44, ...f64bytes(10), 0xa2, ...ls(tFrac));
  code.push(...lg(tFrac), 0x9d, ...ls(tScale)); // trunc frac as f64
  code.push(...lg(tScale), 0xaa, ...ls(tI));
  code.push(...lg(tI), 0x41, ...sleb(0x30), 0x6a, ...ls(tI));
  appendCh([...lg(tI)]);
  code.push(...lg(tFrac), ...lg(tScale), 0xa1, ...ls(tFrac));
  code.push(...lg(tD), 0x41, 0x01, 0x6a, ...ls(tD), 0x0c, 0x00, 0x0b, 0x0b);
  // trim trailing zeros after dot
  code.push(0x02, 0x40, 0x03, 0x40);
  code.push(...lg(tOut), ...lg(tStart), 0x4c, 0x0d, 0x01); // out <= start exit (out==start? allow trim to dot size)
  code.push(...lg(tP), ...I64(4), I64_ADD, ...lg(tOut), 0x41, 0x01, 0x6b, I64_EXT, I64_ADD, 0x2d, 0x00, 0x00, ...ls(tI));
  code.push(...lg(tI), 0x41, ...sleb(0x30), 0x46, 0x45, 0x0d, 0x01);
  code.push(...lg(tOut), 0x41, 0x01, 0x6b, ...ls(tOut), 0x0c, 0x00, 0x0b, 0x0b);
  // if last char is '.' remove it
  code.push(...lg(tOut), ...lg(tStart), 0x4a, 0x04, 0x40);
  code.push(...lg(tP), ...I64(4), I64_ADD, ...lg(tOut), 0x41, 0x01, 0x6b, I64_EXT, I64_ADD, 0x2d, 0x00, 0x00, 0x41, ...sleb(0x2e), 0x46, 0x04, 0x40, ...lg(tOut), 0x41, 0x01, 0x6b, ...ls(tOut), 0x0b);
  code.push(0x0b);
  code.push(0x0b); // end frac if
  // end finite else and special if chain: need closes for five nested else ifs + NaN etc
  // We opened: NaN if/else (1), Inf if/else (2), -Inf if/else (3), zero if/else (4) -> close 4? Actually code pushed 0x05 after each but not final 0x0b; need 4 ends.
  code.push(0x0b, 0x0b, 0x0b, 0x0b);
  code.push(...lg(tP), ...lg(tOut), 0x36, 0x02, 0x00);
  code.push(...lg(tP));
  return { code, ty: 'str' };
}

function compileStringToNumber(strExpr, ctx, opts = {}) {
  const { kind = 'number' } = opts; // number | parseInt | parseFloat
  if (strExpr.ty !== 'str') fail('numeric conversion expects a string');
  const lg = (i) => [0x20, ...uleb(i)];
  const ls = (i) => [0x21, ...uleb(i)];
  const tA = ctx.temp('i64'), tLen = ctx.temp('i32'), tI = ctx.temp('i32');
  const tCh = ctx.temp('i32'), tNeg = ctx.temp('i32'), tDigits = ctx.temp('i32');
  const tVal = ctx.temp('f64'), tFrac = ctx.temp('f64'), tScale = ctx.temp('f64'), tRes = ctx.temp('f64');
  const code = [];
  code.push(...strExpr.code, ...ls(tA));
  code.push(...lg(tA), 0x28, 0x02, 0x00, ...ls(tLen));
  code.push(0x41, 0x00, ...ls(tI));
  // skip leading ECMAScript-ish whitespace (<= 0x20) for number/parseInt/parseFloat all do
  code.push(0x02, 0x40, 0x03, 0x40);
  code.push(...lg(tI), ...lg(tLen), 0x4e, 0x0d, 0x01);
  code.push(...lg(tA), ...I64(4), I64_ADD, ...lg(tI), I64_EXT, I64_ADD, 0x2d, 0x00, 0x00, ...ls(tCh));
  code.push(...lg(tCh), 0x41, ...sleb(0x20), 0x4c, 0x45, 0x0d, 0x01);
  code.push(...lg(tI), 0x41, 0x01, 0x6a, ...ls(tI), 0x0c, 0x00, 0x0b, 0x0b);
  code.push(0x41, 0x00, ...ls(tNeg));
  // sign
  code.push(...lg(tI), ...lg(tLen), 0x48, 0x04, 0x40);
  code.push(...lg(tA), ...I64(4), I64_ADD, ...lg(tI), I64_EXT, I64_ADD, 0x2d, 0x00, 0x00, ...ls(tCh));
  code.push(...lg(tCh), 0x41, ...sleb(0x2d), 0x46, 0x04, 0x40, 0x41, 0x01, ...ls(tNeg), ...lg(tI), 0x41, 0x01, 0x6a, ...ls(tI), 0x05);
  code.push(...lg(tCh), 0x41, ...sleb(0x2b), 0x46, 0x04, 0x40, ...lg(tI), 0x41, 0x01, 0x6a, ...ls(tI), 0x0b);
  code.push(0x0b);
  code.push(0x0b);
  if (kind === 'parseInt') {
    // radix in opts.radixLocal or literal 10; basic decimal/hex auto
    code.push(0x44, ...f64bytes(0), ...ls(tVal));
    code.push(0x41, 0x00, ...ls(tDigits));
    code.push(0x02, 0x40, 0x03, 0x40);
    code.push(...lg(tI), ...lg(tLen), 0x4e, 0x0d, 0x01);
    code.push(...lg(tA), ...I64(4), I64_ADD, ...lg(tI), I64_EXT, I64_ADD, 0x2d, 0x00, 0x00, ...ls(tCh));
    // digit value: 0-9 or A-Z/a-z; here decimal only
    code.push(...lg(tCh), 0x41, ...sleb(0x30), 0x4e, ...lg(tCh), 0x41, ...sleb(0x39), 0x4c, 0x71);
    code.push(0x45, 0x0d, 0x01);
    code.push(...lg(tCh), 0x41, ...sleb(0x30), 0x6b, ...ls(tCh));
    code.push(...lg(tVal), 0x44, ...f64bytes(10), 0xa2, ...lg(tCh), 0xb7, 0xa0, ...ls(tVal));
    code.push(...lg(tDigits), 0x41, 0x01, 0x6a, ...ls(tDigits));
    code.push(...lg(tI), 0x41, 0x01, 0x6a, ...ls(tI), 0x0c, 0x00, 0x0b, 0x0b);
    code.push(...lg(tVal), ...ls(tRes));
    code.push(...lg(tDigits), 0x45, 0x04, 0x40, 0x44, ...f64bytes(NaN), ...ls(tRes), 0x0b);
    code.push(...lg(tNeg), 0x04, 0x40, ...lg(tRes), 0x9a, ...ls(tRes), 0x0b);
    code.push(...lg(tRes));
    return { code, ty: 'f64' };
  }
  // number / parseFloat: decimal integer + fraction
  code.push(0x44, ...f64bytes(0), ...ls(tVal));
  code.push(0x44, ...f64bytes(0), ...ls(tFrac));
  code.push(0x44, ...f64bytes(1), ...ls(tScale));
  code.push(0x41, 0x00, ...ls(tDigits));
  const tDot = ctx.temp('i32');
  code.push(0x41, 0x00, ...ls(tDot));
  code.push(0x02, 0x40, 0x03, 0x40);
  code.push(...lg(tI), ...lg(tLen), 0x4e, 0x0d, 0x01);
  code.push(...lg(tA), ...I64(4), I64_ADD, ...lg(tI), I64_EXT, I64_ADD, 0x2d, 0x00, 0x00, ...ls(tCh));
  // '.' and not dot -> dot=1; i++; continue
  code.push(...lg(tCh), 0x41, ...sleb(0x2e), 0x46, ...lg(tDot), 0x45, 0x71, 0x04, 0x40);
  code.push(0x41, 0x01, ...ls(tDot), ...lg(tI), 0x41, 0x01, 0x6a, ...ls(tI), 0x0c, 0x01);
  code.push(0x0b);
  // if not digit -> break
  code.push(...lg(tCh), 0x41, ...sleb(0x30), 0x4e, ...lg(tCh), 0x41, ...sleb(0x39), 0x4c, 0x71, 0x45, 0x0d, 0x01);
  code.push(...lg(tCh), 0x41, ...sleb(0x30), 0x6b, ...ls(tCh));
  code.push(...lg(tDot), 0x04, 0x40);
  code.push(...lg(tFrac), 0x44, ...f64bytes(10), 0xa2, ...lg(tCh), 0xb7, 0xa0, ...ls(tFrac));
  code.push(...lg(tScale), 0x44, ...f64bytes(10), 0xa2, ...ls(tScale));
  code.push(0x05);
  code.push(...lg(tVal), 0x44, ...f64bytes(10), 0xa2, ...lg(tCh), 0xb7, 0xa0, ...ls(tVal));
  code.push(0x0b);
  code.push(...lg(tDigits), 0x41, 0x01, 0x6a, ...ls(tDigits));
  code.push(...lg(tI), 0x41, 0x01, 0x6a, ...ls(tI), 0x0c, 0x00, 0x0b, 0x0b);
  // if dot: val += frac / scale
  code.push(...lg(tDot), 0x04, 0x40, ...lg(tVal), ...lg(tFrac), ...lg(tScale), 0xa3, 0xa0, ...ls(tVal), 0x0b);
  // skip trailing whitespace for Number strict check
  code.push(0x02, 0x40, 0x03, 0x40);
  code.push(...lg(tI), ...lg(tLen), 0x4e, 0x0d, 0x01);
  code.push(...lg(tA), ...I64(4), I64_ADD, ...lg(tI), I64_EXT, I64_ADD, 0x2d, 0x00, 0x00, ...ls(tCh));
  code.push(...lg(tCh), 0x41, ...sleb(0x20), 0x4c, 0x45, 0x0d, 0x01);
  code.push(...lg(tI), 0x41, 0x01, 0x6a, ...ls(tI), 0x0c, 0x00, 0x0b, 0x0b);
  code.push(...lg(tNeg), 0x04, 0x40, ...lg(tVal), 0x9a, ...ls(tVal), 0x0b);
  code.push(...lg(tDigits), 0x45, 0x04, 0x40, 0x44, ...f64bytes(0), ...ls(tVal), 0x0b); // empty/no digits -> 0
  if (kind === 'number') {
    // leftover non-whitespace => NaN
    code.push(...lg(tI), ...lg(tLen), 0x48, 0x04, 0x40, 0x44, ...f64bytes(NaN), ...ls(tVal), 0x0b);
  }
  code.push(...lg(tVal));
  return { code, ty: 'f64' };
}

function compileStringMethod(method, lidx, args, ctx) {
  const e = { arguments: args };
  // F-03.2g3 partial: concat / toString / valueOf (string methods).
  if (method === 'concat') {
    let cur = { code: [0x20, ...uleb(lidx)], ty: 'str' };
    for (const arg of args) {
      const a = compileExpr(arg, ctx);
      if (a.ty !== 'str') fail('String.concat arguments must be strings');
      cur = compileStringConcat(cur.code, a.code, ctx);
    }
    return cur;
  }
  if (method === 'toString' || method === 'valueOf') {
    if (args.length !== 0) fail(`${method} expects no arguments`);
    return { code: [0x20, ...uleb(lidx)], ty: 'str' };
  }
  if (method === 'startsWith' || method === 'endsWith') {
    if (args.length !== 1) fail(`String.${method} currently supports one argument`);
    return compileStrEdge(method, lidx, args[0], ctx);
  }
  if (method === 'includes' || method === 'indexOf') {
    if (args.length !== 1) fail(`String.${method} currently supports one argument`);
    return compileStrFind(lidx, args[0], ctx, method === 'includes');
  }
  if (method === 'repeat') {
    if (args.length !== 1) fail('String.repeat expects one argument');
    return compileStrRepeat(lidx, args[0], ctx);
  }
  if (method === 'trim' || method === 'trimStart' || method === 'trimEnd') {
    if (args.length !== 0) fail(`String.${method} expects no arguments`);
    return compileStrTrim(lidx, method, ctx);
  }
  if (method === 'slice' || method === 'substring') {
    if (args.length > 2) fail(`String.${method} expects at most two arguments`);
    return compileStrSlice(method, lidx, args, ctx);
  }
  if (method === 'lastIndexOf') {
    if (args.length !== 1) fail('String.lastIndexOf currently supports one argument');
    return compileStrLastIndexOf(lidx, args[0], ctx);
  }
  if (method === 'split') {
    if (args.length !== 1) fail('String.split expects one argument');
    return compileStrSplit(lidx, args[0], ctx);
  }
  if (method === 'toUpperCase' || method === 'toLowerCase') {
    if (args.length !== 0) fail(`String.${method} expects no arguments`);
    return compileStrCase(method === 'toUpperCase' ? 'upper' : 'lower', lidx, ctx);
  }
  if (method === 'padStart' || method === 'padEnd') {
    return compileStrPad(method, lidx, args, ctx);
  }
  if (method === 'codePointAt') {
    if (args.length !== 1) fail('String.codePointAt expects one argument');
    return compileStrCodePointAt(lidx, args[0], ctx);
  }
  if (method === 'at') {
    if (args.length !== 1) fail('String.at expects one argument');
    return compileStrAt(lidx, args[0], ctx);
  }
  if (method === 'replace' || method === 'replaceAll') {
    return compileStrReplace(method, lidx, args, ctx);
  }
  fail(`unsupported string method ${method}`);
}

function compileExpr(e, ctx) {
  switch (e.type) {
    case 'Literal':
      if (typeof e.value === 'number') return { code: [...[0x44], ...f64bytes(e.value)], ty: 'f64' };
      if (typeof e.value === 'boolean') return { code: [0x41, e.value ? 1 : 0], ty: 'i32' };
      if (typeof e.value === 'string') return compileStringLiteral(e.value, ctx);
      fail(`unsupported literal ${JSON.stringify(e.value)}`);
      break;
    case 'TemplateLiteral': {
      let cur = compileStringLiteral(e.quasis[0].value.cooked ?? e.quasis[0].value.raw, ctx);
      for (let i = 0; i < e.expressions.length; i++) {
        let ex = compileExpr(e.expressions[i], ctx);
        if (ex.ty === 'f64') ex = compileNumberToString(ex.code, ctx);
        else if (ex.ty === 'i32') ex = compileNumberToString([...ex.code, 0xb7], ctx);
        else if (ex.ty !== 'str') fail('template expressions must be strings or numbers');
        cur = compileStringConcat(cur.code, ex.code, ctx);
        const q = compileStringLiteral(e.quasis[i + 1].value.cooked ?? e.quasis[i + 1].value.raw, ctx);
        cur = compileStringConcat(cur.code, q.code, ctx);
      }
      return cur;
    }
    case 'Identifier': {
      const idx = ctx.lookup(e.name);
      if (idx === undefined) fail(`unknown variable ${e.name}`);
      return { code: [0x20, ...uleb(idx)], ty: ctx.localType(idx) };
    }
    case 'ObjectExpression': {
      if (e.properties.length === 0) fail('empty object literal not supported yet');
      const keys = [];
      for (const prop of e.properties) {
        if (prop.type !== 'Property' || prop.kind !== 'init' || prop.computed) fail('only plain non-computed object properties supported');
        if (prop.method || prop.shorthand === true) {
          if (prop.shorthand !== true) fail('object methods unsupported');
        }
        let key;
        if (prop.key.type === 'Identifier') key = prop.key.name;
        else if (prop.key.type === 'Literal' && (typeof prop.key.value === 'string' || typeof prop.key.value === 'number')) key = String(prop.key.value);
        else fail('unsupported object property key');
        if (keys.includes(key)) fail(`duplicate object property ${key}`);
        keys.push(key);
      }
      const ptr = ctx.temp('i64');
      const pidx = uleb(ptr);
      const lgP = [0x20, ...pidx];
      let code = [0x23, 0x00, 0x21, ...pidx]; // global.get heap; local.set ptr
      for (let i = 0; i < e.properties.length; i++) {
        const v = compileExpr(e.properties[i].value, ctx);
        if (v.ty !== 'f64') fail('object property values currently must be numbers');
        code.push(...lgP, ...(i === 0 ? [] : [...I64(i * 8), I64_ADD]), ...v.code, 0x39, 0x03, 0x00);
      }
      code.push(...lgP, ...(e.properties.length === 0 ? [] : [...I64(e.properties.length * 8), I64_ADD]), 0x24, 0x00);
      code.push(...lgP);
      return { code, ty: `rec:${keys.join(',')}` };
    }
    case 'ArrayExpression': {
      if (e.elements.some((el) => !el || el.type === 'SpreadElement')) fail('array holes/spread unsupported');
      return compileArrayElements(e.elements, ctx);
    }
    case 'MemberExpression': {
      const memberPrefix = () => (e._memberPrefix ? e._memberPrefix : []);
      if (e.object.type === 'Identifier' && e.object.name === 'Math' && !e.computed &&
          e.property.type === 'Identifier' && Object.prototype.hasOwnProperty.call(MATH_CONSTS, e.property.name)) {
        return { code: [...memberPrefix(), 0x44, ...f64bytes(MATH_CONSTS[e.property.name])], ty: 'f64' };
      }
      if (e.object.type === 'Identifier' && e.object.name === 'Number' && !e.computed &&
          e.property.type === 'Identifier') {
        const nc = { EPSILON: Number.EPSILON, MAX_SAFE_INTEGER: Number.MAX_SAFE_INTEGER, MIN_SAFE_INTEGER: Number.MIN_SAFE_INTEGER,
          MAX_VALUE: Number.MAX_VALUE, MIN_VALUE: Number.MIN_VALUE, POSITIVE_INFINITY: Infinity, NEGATIVE_INFINITY: -Infinity, NaN: NaN };
        if (Object.prototype.hasOwnProperty.call(nc, e.property.name)) {
          return { code: [...memberPrefix(), 0x44, ...f64bytes(nc[e.property.name])], ty: 'f64' };
        }
      }
      let lidx, lty, base;
      if (e.object.type === 'Identifier') {
        lidx = ctx.lookup(e.object.name);
        if (lidx === undefined) fail(`unknown variable ${e.object.name}`);
        lty = ctx.localType(lidx);
        base = [0x20, ...uleb(lidx)];
      } else {
        const obj = compileExpr(e.object, ctx);
        if (!(obj.ty === 'str' || obj.ty === 'array' || obj.ty === 'sarr' || obj.ty.startsWith('rec:'))) {
          fail('member access on unsupported expression type');
        }
        lidx = ctx.temp(obj.ty);
        lty = obj.ty;
        base = [0x20, ...uleb(lidx)];
        // Keep the evaluation code attached to the base expression by using a
        // prelude injected below; easiest is to wrap the returned code.
        e._memberPrefix = [...obj.code, 0x21, ...uleb(lidx)];
      }
      if (!e.computed && e.property.type === 'Identifier') {
        const name = e.property.name;
        if ((lty === 'array' || lty === 'str' || lty === 'sarr') && name === 'length') {
          return { code: [...memberPrefix(), ...base, 0x28, 0x02, 0x00, 0xb7], ty: 'f64' }; // i32.load len; f64.convert_i32_s
        }
        if (lty.startsWith('rec:')) {
          const fields = lty.slice(4).split(',');
          const fi = fields.indexOf(name);
          if (fi < 0) fail(`unknown record property ${name} on ${e.object.name}`);
          return { code: [...memberPrefix(), ...base, 0x2b, 0x03, ...uleb(fi * 8)], ty: 'f64' }; // f64.load
        }
      }
      if (lty !== 'array' && lty !== 'str' && lty !== 'sarr') fail(`member access needs array or string local: ${e.object.name}`);
      if (!e.computed) fail('only indexing and .length supported');
      const idx = compileExpr(e.property, ctx);
      let idxCode = idx.code;
      if (idx.ty === 'f64') idxCode = [...idxCode, 0xaa]; // i32.trunc_f64_s
      else if (idx.ty !== 'i32') fail('index must be numeric');
      const ti = ctx.temp('i32');
      const tiU = uleb(ti);
      if (lty === 'str') {
        // F-03.2g2 partial: byte indexing returns the byte value as a number.
        return {
          code: [
            ...idxCode, 0x21, ...tiU,
            ...boundsCheck(base, ti),
            ...base, ...I64(4), I64_ADD, 0x20, ...tiU, I64_EXT, I64_ADD, 0x2d, 0x00, 0x00, 0xb7,
          ],
          ty: 'f64',
        };
      }
      if (lty === 'sarr') {
        return {
          code: [
            ...idxCode, 0x21, ...tiU,
            ...boundsCheck(base, ti),
            ...base, ...I64(ARRAY_HEADER), I64_ADD,
            0x20, ...tiU, I64_EXT, ...I64(3), I64_SHL, I64_ADD, 0x29, 0x03, 0x00,
          ],
          ty: 'str',
        };
      }
      return {
        code: [
          ...idxCode, 0x21, ...tiU,
          ...boundsCheck(base, ti),
          ...base, ...I64(ARRAY_HEADER), I64_ADD,
          0x20, ...tiU, I64_EXT, ...I64(3), I64_SHL, I64_ADD, 0x2b, 0x03, 0x00,
        ],
        ty: 'f64',
      };
    }
    case 'UnaryExpression': {
      if (e.operator === '-') {
        const a = compileExpr(e.argument, ctx);
        if (a.ty !== 'f64') fail('unary - needs number');
        return { code: [...a.code, 0x9a], ty: 'f64' }; // f64.neg
      }
      if (e.operator === '+') {
        const a = compileExpr(e.argument, ctx);
        if (a.ty !== 'f64') fail('unary + needs number');
        return a;
      }
      if (e.operator === '!') {
        const a = compileExpr(e.argument, ctx);
        if (a.ty !== 'i32') fail('unary ! currently supports comparisons/booleans only');
        return { code: [...a.code, 0x45], ty: 'i32' }; // i32.eqz
      }
      if (e.operator === '~') {
        const a = compileExpr(e.argument, ctx);
        if (a.ty !== 'i32') fail('unary ~ currently supports i32 operands only');
        return { code: [...a.code, 0x41, 0x7f, 0x73], ty: 'i32' }; // i32.const -1; i32.xor
      }
      fail(`unsupported unary ${e.operator}`);
      break;
    }
    case 'BinaryExpression': {
      let a = compileExpr(e.left, ctx);
      let b = compileExpr(e.right, ctx);
      if (a.ty === 'i32' && b.ty === 'i32') {
        const imap = { '==': 0x46, '!=': 0x47, '&': 0x71, '|': 0x72, '^': 0x73, '<<': 0x74, '>>': 0x75, '>>>': 0x76 };
        const op = imap[e.operator];
        if (op !== undefined) return { code: [...a.code, ...b.code, op], ty: 'i32' };
        fail(`unsupported i32 operator ${e.operator}`);
      }
      if (a.ty === 'str' || b.ty === 'str') {
        if (e.operator !== '+') fail('strings support only + concatenation');
        let aa = a, bb = b;
        if (aa.ty === 'f64') aa = compileNumberToString(aa.code, ctx);
        else if (aa.ty === 'i32') aa = compileNumberToString([...aa.code, 0xb7], ctx);
        if (bb.ty === 'f64') bb = compileNumberToString(bb.code, ctx);
        else if (bb.ty === 'i32') bb = compileNumberToString([...bb.code, 0xb7], ctx);
        if (aa.ty !== 'str' || bb.ty !== 'str') fail('strings support only + concatenation');
        return compileStringConcat(aa.code, bb.code, ctx);
      }
      if (a.ty === 'f64' && b.ty === 'i32') b = { code: [...b.code, 0xb7], ty: 'f64' };
      else if (a.ty === 'i32' && b.ty === 'f64') a = { code: [...a.code, 0xb7], ty: 'f64' };
      if (a.ty !== 'f64' || b.ty !== 'f64') fail(`operator ${e.operator} needs numbers`);
      if (e.operator === '%') {
        const ta = uleb(ctx.temp('f64'));
        const tb = uleb(ctx.temp('f64'));
        // a - trunc(a / b) * b  (JS truncating remainder)
        return {
          code: [
            ...a.code, 0x21, ...ta,
            ...b.code, 0x21, ...tb,
            0x20, ...ta,
            0x20, ...ta, 0x20, ...tb, 0xa3, 0x9d, 0x20, ...tb, 0xa2,
            0xa1,
          ],
          ty: 'f64',
        };
      }
      const map = {
        '+': [0xa0], '-': [0xa1], '*': [0xa2], '/': [0xa3],
        '<': [0x63], '>': [0x64], '<=': [0x65], '>=': [0x66],
        '==': [0x61], '!=': [0x62],
      };
      const op = map[e.operator];
      if (!op) fail(`unsupported binary operator ${e.operator}`);
      const cmp = ['<', '>', '<=', '>=', '==', '!='].includes(e.operator);
      return { code: [...a.code, ...b.code, ...op], ty: cmp ? 'i32' : 'f64' };
    }
    case 'LogicalExpression': {
      if (e.operator === '??') fail('nullish coalescing requires null/undefined support (later slice)');
      if (e.operator !== '&&' && e.operator !== '||') fail(`unsupported logical ${e.operator}`);
      const a = compileExpr(e.left, ctx);
      if (a.ty !== 'i32') fail('logical &&/|| currently support boolean comparisons only');
      const b = compileExpr(e.right, ctx);
      if (b.ty !== 'i32') fail('logical &&/|| currently support boolean comparisons only');
      if (e.operator === '&&') {
        return { code: [...a.code, 0x04, 0x7f, ...b.code, 0x05, 0x41, 0x00, 0x0b], ty: 'i32' };
      }
      return { code: [...a.code, 0x04, 0x7f, 0x41, 0x01, 0x05, ...b.code, 0x0b], ty: 'i32' };
    }
    case 'ConditionalExpression': {
      const test = compileExpr(e.test, ctx);
      if (test.ty !== 'i32') fail('conditional test must be a comparison/boolean');
      const a = compileExpr(e.consequent, ctx);
      const b = compileExpr(e.alternate, ctx);
      if (a.ty !== b.ty) fail('conditional branches have different types');
      const bt = a.ty === 'f64' ? 0x7c : 0x7f;
      return { code: [...test.code, 0x04, bt, ...a.code, 0x05, ...b.code, 0x0b], ty: a.ty };
    }
    case 'UpdateExpression': {
      if (e.argument.type !== 'Identifier') fail('only local variable ++/-- supported');
      const lidx = ctx.lookup(e.argument.name);
      if (lidx === undefined) fail(`unknown variable ${e.argument.name}`);
      const idx = uleb(lidx);
      const op = e.operator === '++' ? 0xa0 : 0xa1; // f64.add / f64.sub
      const one = [0x44, ...f64bytes(1)];
      if (e.prefix) {
        return { code: [0x20, ...idx, ...one, op, 0x21, ...idx, 0x20, ...idx], ty: 'f64' };
      }
      return { code: [0x20, ...idx, 0x20, ...idx, ...one, op, 0x21, ...idx], ty: 'f64' };
    }
    case 'CallExpression': {
      if (e.callee.type === 'MemberExpression' && e.callee.object.type === 'Identifier' &&
          e.callee.object.name === 'Math' && !e.callee.computed && e.callee.property.type === 'Identifier') {
        return compileMathCall(e.callee.property.name, e.arguments, ctx);
      }
      if (e.callee.type === 'MemberExpression' && e.callee.object.type === 'Identifier' &&
          e.callee.object.name === 'Number' && !e.callee.computed && e.callee.property.type === 'Identifier') {
        const m = e.callee.property.name;
        if (m === 'parseInt') return compileParseInt(e.arguments, ctx);
        if (m === 'parseFloat') {
          if (e.arguments.length !== 1) fail('Number.parseFloat expects one argument');
          return compileStringToNumber(compileExpr(e.arguments[0], ctx), ctx, { kind: 'parseFloat' });
        }
        if (!['isInteger', 'isFinite', 'isNaN'].includes(m)) fail(`unsupported Number.${m}`);
        if (e.arguments.length !== 1) fail(`Number.${m} expects one argument`);
        const a = compileExpr(e.arguments[0], ctx);
        if (a.ty !== 'f64') fail(`Number.${m} needs a number`);
        const tx = ctx.temp('f64'); const ux = uleb(tx);
        const code = [...a.code, 0x21, ...ux];
        if (m === 'isNaN') {
          code.push(0x20, ...ux, 0x20, ...ux, 0x62); // x != x
        } else if (m === 'isFinite') {
          code.push(0x20, ...ux, 0x20, ...ux, 0x61); // x == x
          code.push(0x20, ...ux, 0x20, ...ux, 0xa1, 0x44, ...f64bytes(0), 0x61); // x - x == 0
          code.push(0x71); // and
        } else {
          code.push(0x20, ...ux, 0x20, ...ux, 0x61); // x == x
          code.push(0x20, ...ux, 0x20, ...ux, 0xa1, 0x44, ...f64bytes(0), 0x61);
          code.push(0x71);
          code.push(0x20, ...ux, 0x9d, 0x20, ...ux, 0x61); // trunc(x) == x
          code.push(0x71);
        }
        return { code, ty: 'i32' };
      }
      if (e.callee.type === 'Identifier' && e.callee.name === 'String') {
        if (e.arguments.length !== 1) fail('String() currently expects one argument');
        const a = compileExpr(e.arguments[0], ctx);
        if (a.ty === 'str') return a;
        if (a.ty === 'f64') return compileNumberToString(a.code, ctx);
        if (a.ty === 'i32') return compileNumberToString([...a.code, 0xb7], ctx);
        fail('String() argument type unsupported');
      }
      if (e.callee.type === 'Identifier' && e.callee.name === 'parseInt') {
        return compileParseInt(e.arguments, ctx);
      }
      if (e.callee.type === 'Identifier' && e.callee.name === 'parseFloat') {
        if (e.arguments.length !== 1) fail('parseFloat expects one argument');
        const a = compileExpr(e.arguments[0], ctx);
        return compileStringToNumber(a, ctx, { kind: 'parseFloat' });
      }
      if (e.callee.type === 'MemberExpression' && e.callee.object.type === 'Identifier' &&
          e.callee.object.name === 'String' && !e.callee.computed && e.callee.property.type === 'Identifier' &&
          e.callee.property.name === 'fromCodePoint') {
        return compileFromCodePoint(e.arguments, ctx);
      }
      if (e.callee.type === 'Identifier' && (e.callee.name === 'Boolean' || e.callee.name === 'Number')) {
        if (e.arguments.length !== 1) fail(`${e.callee.name} expects one argument`);
        const a = compileExpr(e.arguments[0], ctx);
        if (e.callee.name === 'Number') {
          if (a.ty === 'f64') return a;
          if (a.ty === 'i32') return { code: [...a.code, 0xb7], ty: 'f64' };
          if (a.ty === 'str') return compileStringToNumber(a, ctx, { kind: 'number' });
          fail('Number() conversion supports numbers and strings');
        }
        if (a.ty === 'i32') return a;
        if (a.ty === 'str') {
          return { code: [...a.code, 0x28, 0x02, 0x00, 0x41, 0x00, 0x47], ty: 'i32' }; // len != 0
        }
        if (a.ty !== 'f64') fail('Boolean() argument type unsupported');
        const tx = ctx.temp('f64'); const ux = uleb(tx);
        return { code: [...a.code, 0x21, ...ux,
          0x20, ...ux, 0x44, ...f64bytes(0), 0x62,
          0x20, ...ux, 0x20, ...ux, 0x61, 0x71], ty: 'i32' };
      }
      if (e.callee.type === 'MemberExpression' && e.callee.object.type !== 'Identifier' &&
          !e.callee.computed && e.callee.property.type === 'Identifier') {
        const obj = compileExpr(e.callee.object, ctx);
        const method = e.callee.property.name;
        if (obj.ty === 'str') {
          const tl = ctx.temp('str');
          const base = [...obj.code, 0x21, ...uleb(tl)];
          const r = compileStringMethod(method, tl, e.arguments, ctx);
          return { code: [...base, ...r.code], ty: r.ty };
        }
        if (obj.ty === 'f64') {
          if (method === 'toString') {
            if (e.arguments.length > 1) fail('Number.toString expects no arguments or radix 10');
            if (e.arguments.length === 1 && !(e.arguments[0].type === 'Literal' && e.arguments[0].value === 10)) fail('Number.toString radix must be 10');
            return compileNumberToString(obj.code, ctx);
          }
          if (method === 'valueOf') {
            if (e.arguments.length !== 0) fail('Number.valueOf expects no arguments');
            return obj;
          }
        }
        fail(`method receiver expression unsupported for ${method}`);
      }
      if (e.callee.type === 'MemberExpression' && e.callee.object.type === 'Identifier' &&
          !e.callee.computed && e.callee.property.type === 'Identifier') {
        const lidx = ctx.lookup(e.callee.object.name);
        if (lidx === undefined) fail(`unknown variable ${e.callee.object.name}`);
        const method = e.callee.property.name;
        const lty = ctx.localType(lidx);
        if (lty === 'str') {
          return compileStringMethod(method, lidx, e.arguments, ctx);
        }
        if (lty === 'f64') {
          if (method === 'toString') {
            if (e.arguments.length > 1) fail('Number.toString expects no arguments or radix 10');
            if (e.arguments.length === 1 && !(e.arguments[0].type === 'Literal' && e.arguments[0].value === 10)) fail('Number.toString radix must be 10');
            return compileNumberToString([0x20, ...uleb(lidx)], ctx);
          }
          if (method === 'valueOf') {
            if (e.arguments.length !== 0) fail('Number.valueOf expects no arguments');
            return { code: [0x20, ...uleb(lidx)], ty: 'f64' };
          }
          fail(`unsupported number method ${method}`);
        }
        if (lty !== 'array') fail(`method call needs array or string local: ${e.callee.object.name}`);
        if (Object.prototype.hasOwnProperty.call(ARRAY_CB_ARITY, method)) {
          return compileArrayCallbackMethod(method, lidx, e.arguments, ctx);
        }
        if (method !== 'push' && method !== 'pop') fail(`unsupported array method ${method}`);
        const lg = (i) => [0x20, ...uleb(i)];
        const ls = (i) => [0x21, ...uleb(i)];
        if (method === 'push') {
          if (e.arguments.length !== 1) fail('push expects exactly one argument');
          const v = compileExpr(e.arguments[0], ctx);
          if (v.ty !== 'f64') fail('push value must be a number');
          const tP = ctx.temp('i64'), tLen = ctx.temp('i32'), tV = ctx.temp('f64');
          const tCap = ctx.temp('i32'), tNP = ctx.temp('i64'), tI = ctx.temp('i32');
          const ldo = uleb(lidx);
          const code = [];
          code.push(...v.code, ...ls(tV));
          code.push(...lg(lidx), ...ls(tP));
          code.push(...lg(tP), 0x28, 0x02, 0x00, ...ls(tLen));
          // if (len == cap) grow: copy to new bp, double cap, update heap and local
          code.push(...lg(tLen), ...lg(tP), ...I64(4), I64_ADD, 0x28, 0x02, 0x00, 0x46, 0x04, 0x40);
          code.push(0x23, 0x00, ...ls(tNP));
          code.push(...lg(tNP), ...lg(tLen), 0x36, 0x02, 0x00); // new.len
          code.push(...lg(tP), ...I64(4), I64_ADD, 0x28, 0x02, 0x00, 0x41, 0x01, 0x74, ...ls(tCap)); // cap = oldcap*2
          code.push(...lg(tNP), ...I64(4), I64_ADD, ...lg(tCap), 0x36, 0x02, 0x00); // new.cap
          code.push(0x41, 0x00, ...ls(tI));
          code.push(0x02, 0x40, 0x03, 0x40); // block exit; loop
          code.push(...lg(tI), ...lg(tLen), 0x48, 0x45, 0x0d, 0x01); // if !(i < len) br exit
          code.push(...lg(tNP), ...I64(8), I64_ADD, ...lg(tI), I64_EXT, ...I64(3), I64_SHL, I64_ADD);
          code.push(...lg(tP), ...I64(8), I64_ADD, ...lg(tI), I64_EXT, ...I64(3), I64_SHL, I64_ADD, 0x2b, 0x03, 0x00);
          code.push(0x39, 0x03, 0x00);
          code.push(...lg(tI), 0x41, 0x01, 0x6a, ...ls(tI));
          code.push(0x0c, 0x00, 0x0b, 0x0b); // br loop; end loop; end block
          // heap = np + 8 + cap*8
          code.push(...lg(tNP), ...I64(8), I64_ADD, ...lg(tCap), I64_EXT, ...I64(3), I64_SHL, I64_ADD, 0x24, 0x00);
          code.push(...lg(tNP), 0x21, ...ldo); // array local = np
          code.push(...lg(tNP), ...ls(tP));
          code.push(0x0b); // end if
          // p[8 + len*8] = v
          code.push(...lg(tP), ...I64(8), I64_ADD, ...lg(tLen), I64_EXT, ...I64(3), I64_SHL, I64_ADD, ...lg(tV), 0x39, 0x03, 0x00);
          code.push(...lg(tP), ...lg(tLen), 0x41, 0x01, 0x6a, 0x36, 0x02, 0x00);
          code.push(...lg(tLen), 0x41, 0x01, 0x6a, 0xb7); // result = f64(len+1)
          return { code, ty: 'f64' };
        }
        // pop
        if (e.arguments.length !== 0) fail('pop expects no arguments');
        const tP = ctx.temp('i64'), tLen = ctx.temp('i32');
        const ldo = uleb(lidx);
        const code = [];
        code.push(...lg(lidx), ...ls(tP));
        code.push(...lg(tP), 0x28, 0x02, 0x00, ...ls(tLen));
        code.push(...lg(tLen), 0x45, 0x04, 0x40, 0x00, 0x0b); // len==0 -> unreachable trap
        code.push(...lg(tP), ...lg(tLen), 0x41, 0x01, 0x6b, 0x36, 0x02, 0x00); // len-1
        code.push(...lg(tP), ...I64(8), I64_ADD, ...lg(tLen), 0x41, 0x01, 0x6b, I64_EXT, ...I64(3), I64_SHL, I64_ADD, 0x2b, 0x03, 0x00);
        return { code, ty: 'f64' };
      }
      if (e.callee.type !== 'Identifier') fail('only direct function calls supported');
      const name = e.callee.name;
      if (!funcIndex.has(name)) fail(`unknown function ${name}`);
      const fn = funcs[funcIndex.get(name)];
      const nparams = fn.node.params.length;
      const fixedCount = fn.fixedCount;
      if (e.arguments.length > fixedCount && !fn.hasRest) fail(`arity mismatch calling ${name}`);
      if (e.arguments.some((a) => a.type === 'SpreadElement')) fail('spread unsupported');
      // F-03.2d1: omitted trailing fixed params must have numeric-literal defaults;
      // desugar them at the call site into f64.const arguments.
      const args = [...e.arguments].slice(0, Math.min(e.arguments.length, fixedCount));
      for (let i = args.length; i < fixedCount; i++) {
        const p = fn.node.params[i];
        if (p.type !== 'AssignmentPattern') fail(`arity mismatch calling ${name}: missing parameter ${i}`);
        args.push(p.right);
      }
      let code = [];
      for (const arg of args) {
        const a = compileExpr(arg, ctx);
        if (a.ty !== 'f64') fail('only numeric arguments supported');
        code.push(...a.code);
      }
      if (fn.hasRest) {
        // F-03.2d2: pack extra call-site arguments into a fixed array (e1 layout).
        const rest = compileArrayElements(e.arguments.slice(fixedCount), ctx);
        code.push(...rest.code);
      }
      code.push(0x10, ...uleb(funcIndex.get(name)));
      return { code, ty: 'f64' };
    }
    case 'AssignmentExpression': {
      if (e.left.type === 'MemberExpression') {
        if (e.operator !== '=') fail('compound member assignment unsupported');
        if (e.left.object.type === 'Identifier' && !e.left.computed && e.left.property.type === 'Identifier') {
          const ridx = ctx.lookup(e.left.object.name);
          if (ridx === undefined) fail(`unknown variable ${e.left.object.name}`);
          const rty = ctx.localType(ridx);
          if (rty.startsWith('rec:')) {
            const fields = rty.slice(4).split(',');
            const fi = fields.indexOf(e.left.property.name);
            if (fi < 0) fail(`unknown record property ${e.left.property.name} on ${e.left.object.name}`);
            const v = compileExpr(e.right, ctx);
            if (v.ty !== 'f64') fail('record property assignment currently needs number');
            const tv = uleb(ctx.temp('f64'));
            return {
              code: [...v.code, 0x21, ...tv, 0x20, ...uleb(ridx), 0x20, ...tv, 0x39, 0x03, ...uleb(fi * 8), 0x20, ...tv],
              ty: 'f64',
            };
          }
        }
        if (!e.left.computed) fail('only local array index or record property assignment supported');
        const lidx = ctx.lookup(e.left.object.name);
        if (lidx === undefined) fail(`unknown variable ${e.left.object.name}`);
        if (ctx.localType(lidx) !== 'array') fail(`index assignment needs array local: ${e.left.object.name}`);
        const idx = compileExpr(e.left.property, ctx);
        let idxCode = idx.code;
        if (idx.ty === 'f64') idxCode = [...idxCode, 0xaa];
        else if (idx.ty !== 'i32') fail('array index must be numeric');
        const v = compileExpr(e.right, ctx);
        if (v.ty !== 'f64') fail('array element assignment currently needs number');
        const tp = ctx.temp('f64');
        const tv = uleb(tp);
        const tii = ctx.temp('i32');
        const ti = uleb(tii);
        const base = [0x20, ...uleb(lidx)];
        return {
          code: [
            ...idxCode, 0x21, ...ti,
            ...v.code, 0x21, ...tv,
            ...boundsCheck(base, tii),
            ...base, ...I64(ARRAY_HEADER), I64_ADD,
            0x20, ...ti, I64_EXT, ...I64(3), I64_SHL, I64_ADD,
            0x20, ...tv, 0x39, 0x03, 0x00, 0x20, ...tv,
          ],
          ty: 'f64',
        };
      }
      if (e.left.type !== 'Identifier') fail('only local variable assignment supported');
      const lidx = ctx.lookup(e.left.name);
      if (lidx === undefined) fail(`unknown variable ${e.left.name}`);
      const idx = uleb(lidx);
      const lty = ctx.localType(lidx);
      if (e.operator === '=') {
        const v = compileExpr(e.right, ctx);
        if (v.ty !== lty) fail(`assignment type mismatch for ${e.left.name}: ${v.ty} vs ${lty}`);
        return { code: [...v.code, 0x21, ...idx, 0x20, ...idx], ty: lty };
      }
      const fops = { '+=': 0xa0, '-=': 0xa1, '*=': 0xa2, '/=': 0xa3 };
      const iops = { '&=': 0x71, '|=': 0x72, '^=': 0x73, '<<=': 0x74, '>>=': 0x75, '>>>=': 0x76 };
      const fop = fops[e.operator], iop = iops[e.operator];
      if (e.operator === '%=') {
        if (lty !== 'f64') fail('%= needs number');
        const v = compileExpr(e.right, ctx);
        if (v.ty !== 'f64') fail('%= needs number');
        const ta = uleb(ctx.temp('f64'));
        const tb = uleb(ctx.temp('f64'));
        return {
          code: [
            0x20, ...idx, 0x21, ...ta,
            ...v.code, 0x21, ...tb,
            0x20, ...ta,
            0x20, ...ta, 0x20, ...tb, 0xa3, 0x9d, 0x20, ...tb, 0xa2,
            0xa1,
            0x21, ...idx, 0x20, ...idx,
          ],
          ty: 'f64',
        };
      }
      if (fop === undefined && iop === undefined) fail(`unsupported assignment ${e.operator}`);
      const v = compileExpr(e.right, ctx);
      if (fop !== undefined) {
        if (lty !== 'f64' || v.ty !== 'f64') fail('numeric compound assignment needs f64');
        return { code: [0x20, ...idx, ...v.code, fop, 0x21, ...idx, 0x20, ...idx], ty: 'f64' };
      }
      if (lty !== 'i32' || v.ty !== 'i32') fail('bitwise compound assignment needs i32');
      return { code: [0x20, ...idx, ...v.code, iop, 0x21, ...idx, 0x20, ...idx], ty: 'i32' };
    }
    default: fail(`unsupported expression ${e.type}`);
  }
}

function compileStmt(st, ctx, out) {
  switch (st.type) {
    case 'VariableDeclaration': {
      for (const d of st.declarations) {
        if (d.id.type === 'ObjectPattern') {
          if (!d.init) fail('record destructuring needs an initializer');
          const v = compileExpr(d.init, ctx);
          if (!v.ty.startsWith('rec:')) fail('record destructuring needs a known record');
          const fields = v.ty.slice(4).split(',');
          const tp = ctx.temp('i64');
          out.push(...v.code, 0x21, ...uleb(tp));
          for (const prop of d.id.properties) {
            if (prop.type !== 'Property' || prop.computed || prop.value.type !== 'Identifier') fail('only flat record destructuring supported');
            let key;
            if (prop.key.type === 'Identifier') key = prop.key.name;
            else if (prop.key.type === 'Literal') key = String(prop.key.value);
            else fail('unsupported destructuring key');
            const fi = fields.indexOf(key);
            if (fi < 0) fail(`unknown record property ${key} in destructuring`);
            const lidx = ctx.lookup(prop.value.name);
            if (lidx === undefined) fail(`unknown variable ${prop.value.name}`);
            ctx.setLocalType(lidx, 'f64');
            out.push(0x20, ...uleb(tp), 0x2b, 0x03, ...uleb(fi * 8), 0x21, ...uleb(lidx));
          }
          continue;
        }
        if (d.id.type === 'ArrayPattern') {
          if (!d.init) fail('array destructuring needs an initializer');
          const v = compileExpr(d.init, ctx);
          if (v.ty !== 'array') fail('array destructuring needs a known array');
          const tp = ctx.temp('array');
          out.push(...v.code, 0x21, ...uleb(tp)); // local.set tmp
          for (let i = 0; i < d.id.elements.length; i++) {
            const el = d.id.elements[i];
            if (el === null) continue;
            const lidx = ctx.lookup(el.name);
            if (lidx === undefined) fail(`unknown variable ${el.name}`);
            ctx.setLocalType(lidx, 'f64');
            out.push(
              0x20, ...uleb(tp), ...I64(ARRAY_HEADER + i * 8), I64_ADD,
              0x2b, 0x03, 0x00, // f64.load
              0x21, ...uleb(lidx),
            );
          }
          continue;
        }
        if (d.id.type !== 'Identifier') fail('only identifier bindings supported');
        const lidx = ctx.lookup(d.id.name);
        if (lidx === undefined) fail(`unknown variable ${d.id.name}`);
        const idx = uleb(lidx);
        if (d.init) {
          const v = compileExpr(d.init, ctx);
          const known = ctx.localTypes[lidx];
          if (known !== null && known !== undefined && known !== v.ty) fail(`initializer type mismatch for ${d.id.name}: ${v.ty} vs ${known}`);
          ctx.setLocalType(lidx, v.ty);
          out.push(...v.code, 0x21, ...idx);
        } else {
          ctx.setLocalType(lidx, 'f64');
          out.push(0x44, ...f64bytes(0), 0x21, ...idx);
        }
      }
      break;
    }
    case 'ExpressionStatement': {
      const v = compileExpr(st.expression, ctx);
      out.push(...v.code, 0x1a); // drop
      break;
    }
    case 'ReturnStatement': {
      if (ctx.cbReturns.length) {
        const cb = ctx.cbReturns[ctx.cbReturns.length - 1];
        if (!st.argument) {
          out.push(0x44, ...f64bytes(0));
        } else {
          const v = compileExpr(st.argument, ctx);
          if (v.ty === 'f64') out.push(...v.code);
          else if (v.ty === 'i32') out.push(...v.code, 0xb7);
          else fail('callback return must be numeric');
        }
        out.push(0x21, ...uleb(cb.resultLocal));
        const depth = ctx.nest - 1 - cb.exitIdx;
        out.push(0x0c, ...uleb(depth));
        break;
      }
      if (ctx.isStart) {
        if (st.argument) fail('return value in top-level script unsupported');
        out.push(0x0f);
      } else {
        if (!st.argument) {
          if (!ctx.coerceResultF64) fail('return needs a value in numeric core');
          out.push(0x44, ...f64bytes(0), 0x0f);
        } else {
          const v = compileExpr(st.argument, ctx);
          if (v.ty === 'f64') out.push(...v.code, 0x0f);
          else if (v.ty === 'i32') out.push(...v.code, 0xb7, 0x0f);
          else fail('only numeric return supported');
        }
      }
      break;
    }
    case 'IfStatement': {
      const test = compileExpr(st.test, ctx);
      if (test.ty !== 'i32') fail('if condition must be a comparison/boolean in numeric core');
      out.push(...test.code, 0x04, 0x40);
      ctx.nest += 1;
      compileStmt(st.consequent, ctx, out);
      if (st.alternate) {
        out.push(0x05);
        compileStmt(st.alternate, ctx, out);
      }
      ctx.nest -= 1;
      out.push(0x0b);
      break;
    }
    case 'WhileStatement': {
      // block { loop { test; if !test br exit; body; br loop } }
      out.push(0x02, 0x40); // block(exit)
      const exitIdx = ctx.nest; ctx.nest += 1;
      out.push(0x03, 0x40); // loop(header)
      const contIdx = ctx.nest; ctx.nest += 1;
      const test = compileExpr(st.test, ctx);
      if (test.ty !== 'i32') fail('while condition must be a comparison');
      out.push(...test.code, 0x45, 0x0d, ...uleb(ctx.nest - 1 - exitIdx)); // i32.eqz; br_if exit
      ctx.loops.push({ breakIdx: exitIdx, continueIdx: contIdx });
      compileStmt(st.body, ctx, out);
      ctx.loops.pop();
      out.push(0x0c, ...uleb(ctx.nest - 1 - contIdx)); // br loop
      ctx.nest -= 1; out.push(0x0b); // end loop
      ctx.nest -= 1; out.push(0x0b); // end block
      break;
    }
    case 'DoWhileStatement': {
      // block(exit) { loop { block(cont) { body } test; br_if loop } }
      out.push(0x02, 0x40);
      const exitIdx = ctx.nest; ctx.nest += 1;
      out.push(0x03, 0x40);
      const loopIdx = ctx.nest; ctx.nest += 1;
      out.push(0x02, 0x40); // continue target = end of body (before test)
      const contIdx = ctx.nest; ctx.nest += 1;
      ctx.loops.push({ breakIdx: exitIdx, continueIdx: contIdx });
      compileStmt(st.body, ctx, out);
      ctx.loops.pop();
      ctx.nest -= 1; out.push(0x0b); // end cont block
      const test = compileExpr(st.test, ctx);
      if (test.ty !== 'i32') fail('do..while condition must be a comparison');
      out.push(...test.code, 0x0d, ...uleb(ctx.nest - 1 - loopIdx)); // br_if loop
      ctx.nest -= 1; out.push(0x0b); // end loop
      ctx.nest -= 1; out.push(0x0b); // end block
      break;
    }
    case 'ForStatement': {
      // init; block(exit) { loop(header) { test; br_if exit; block(cont) { body } update; br loop } }
      ctx.enterScope();
      if (st.init && st.init.type === 'VariableDeclaration') {
        for (const d of st.init.declarations) ctx.predeclarePattern(d.id);
      }
      if (st.init) {
        if (st.init.type === 'VariableDeclaration') compileStmt(st.init, ctx, out);
        else { const v = compileExpr(st.init, ctx); out.push(...v.code, 0x1a); }
      }
      out.push(0x02, 0x40);
      const exitIdx = ctx.nest; ctx.nest += 1;
      out.push(0x03, 0x40);
      const loopIdx = ctx.nest; ctx.nest += 1;
      if (st.test) {
        const test = compileExpr(st.test, ctx);
        if (test.ty !== 'i32') fail('for condition must be a comparison');
        out.push(...test.code, 0x45, 0x0d, ...uleb(ctx.nest - 1 - exitIdx));
      }
      out.push(0x02, 0x40); // continue target (update follows)
      const contIdx = ctx.nest; ctx.nest += 1;
      ctx.loops.push({ breakIdx: exitIdx, continueIdx: contIdx });
      compileStmt(st.body, ctx, out);
      ctx.loops.pop();
      ctx.nest -= 1; out.push(0x0b); // end cont block
      if (st.update) { const u = compileExpr(st.update, ctx); out.push(...u.code, 0x1a); }
      out.push(0x0c, ...uleb(ctx.nest - 1 - loopIdx)); // br loop
      ctx.nest -= 1; out.push(0x0b); // end loop
      ctx.nest -= 1; out.push(0x0b); // end block
      ctx.exitScope();
      break;
    }
    case 'ForOfStatement': {
      if (st.await) fail('for-await unsupported');
      ctx.enterScope();
      let varIdx;
      if (st.left.type === 'VariableDeclaration') {
        if (st.left.declarations.length !== 1) fail('for..of needs one binding');
        ctx.predeclarePattern(st.left.declarations[0].id);
        if (st.left.declarations[0].id.type !== 'Identifier') fail('for..of currently supports identifier binding only');
        varIdx = ctx.lookup(st.left.declarations[0].id.name);
        ctx.setLocalType(varIdx, 'f64');
      } else if (st.left.type === 'Identifier') {
        varIdx = ctx.lookup(st.left.name);
        if (varIdx === undefined) fail(`unknown variable ${st.left.name}`);
      } else {
        fail('unsupported for..of binding');
      }
      const iter = compileExpr(st.right, ctx);
      if (iter.ty !== 'array') fail('for..of currently iterates arrays only');
      const tPtr = ctx.temp('i64'), tLen = ctx.temp('i32'), tI = ctx.temp('i32');
      const lg = (i) => [0x20, ...uleb(i)];
      const ls = (i) => [0x21, ...uleb(i)];
      out.push(...iter.code, ...ls(tPtr));
      out.push(...lg(tPtr), 0x28, 0x02, 0x00, ...ls(tLen));
      out.push(0x41, 0x00, ...ls(tI));
      out.push(0x02, 0x40); // block exit
      const exitIdx = ctx.nest; ctx.nest += 1;
      out.push(0x03, 0x40); // loop header
      const loopIdx = ctx.nest; ctx.nest += 1;
      out.push(...lg(tI), ...lg(tLen), 0x48, 0x45, 0x0d, ...uleb(ctx.nest - 1 - exitIdx)); // !(i<len) br exit
      // element -> loop variable
      out.push(...lg(tPtr), ...I64(8), I64_ADD, ...lg(tI), I64_EXT, ...I64(3), I64_SHL, I64_ADD, 0x2b, 0x03, 0x00,
               ...ls(varIdx));
      out.push(0x02, 0x40); // continue target
      const contIdx = ctx.nest; ctx.nest += 1;
      ctx.loops.push({ breakIdx: exitIdx, continueIdx: contIdx });
      compileStmt(st.body, ctx, out);
      ctx.loops.pop();
      ctx.nest -= 1; out.push(0x0b); // end cont block
      out.push(...lg(tI), 0x41, 0x01, 0x6a, ...ls(tI));
      out.push(0x0c, ...uleb(ctx.nest - 1 - loopIdx)); // br loop
      ctx.nest -= 1; out.push(0x0b); // end loop
      ctx.nest -= 1; out.push(0x0b); // end exit block
      ctx.exitScope();
      break;
    }
    case 'BreakStatement': {
      if (!ctx.loops.length) fail('break outside loop');
      const lc = ctx.loops[ctx.loops.length - 1];
      out.push(0x0c, ...uleb(ctx.nest - 1 - lc.breakIdx));
      break;
    }
    case 'ContinueStatement': {
      if (!ctx.loops.length) fail('continue outside loop');
      const lc = ctx.loops[ctx.loops.length - 1];
      out.push(0x0c, ...uleb(ctx.nest - 1 - lc.continueIdx));
      break;
    }
    case 'BlockStatement': {
      ctx.enterScope();
      ctx.predeclareBlock(st.body);
      for (const s2 of st.body) compileStmt(s2, ctx, out);
      ctx.exitScope();
      break;
    }
    case 'EmptyStatement': break;
    case 'FunctionDeclaration': fail('nested function declarations unsupported'); break;
    default: fail(`unsupported statement ${st.type}`);
  }
}

function wasmValtype(ty) {
  const t = String(ty || 'f64');
  return t === 'f64' ? 0x7c : t === 'i32' ? 0x7f : 0x7e;
}
function encodeLocalDecls(ctx, nparams) {
  const groups = [];
  for (let i = nparams; i < ctx.localTypes.length; i++) {
    const ty = ctx.localTypes[i] || 'f64';
    const vt = wasmValtype(ty);
    if (groups.length && groups[groups.length - 1][1] === vt) groups[groups.length - 1][0]++;
    else groups.push([1, vt]);
  }
  const out = [...uleb(groups.length)];
  for (const [cnt, vt] of groups) out.push(...uleb(cnt), vt);
  return out;
}

function compileFunction(node, isStart, meta) {
  const ctx = new FnCtx(node, isStart, meta);
  const stmts = isStart ? startStmts : node.body.body;
  ctx.predeclareBlock(stmts);
  const body = [];
  for (const st of stmts) compileStmt(st, ctx, body);
  if (!isStart) {
    // ensure f64 result even if a path falls through
    const last = stmts[stmts.length - 1];
    if (!last || last.type !== 'ReturnStatement') body.push(0x44, ...f64bytes(0));
  }
  body.push(0x0b);
  // locals declaration: all locals are f64
  const localDecl = encodeLocalDecls(ctx, isStart ? 0 : node.params.length);
  const fnBody = [...localDecl, ...body];
  return [...uleb(fnBody.length), ...fnBody];
}

// Split top-level statements into declared functions vs _start.
const startStmts = ast.body.filter((st) => st.type !== 'FunctionDeclaration');
// Start locals must be declared in FnCtx scan; build later.
function compileStart() {
  const ctx = new FnCtx({ params: [] }, true);
  ctx.predeclareBlock(startStmts);
  const body = [];
  for (const st of startStmts) compileStmt(st, ctx, body);
  body.push(0x0b);
  const localDecl = encodeLocalDecls(ctx, 0);
  const fnBody = [...localDecl, ...body];
  return [...uleb(fnBody.length), ...fnBody];
}

// ---- assemble sections ----------------------------------------------------
const typeSec = [];
typeSec.push(...uleb(types.length));
for (const t of types) {
  typeSec.push(0x60, ...uleb(t.params.length));
  for (const p of t.params) typeSec.push(wasmValtype(p));
  typeSec.push(...uleb(t.results.length));
  for (const r of t.results) typeSec.push(wasmValtype(r));
}
const funcSec = [...uleb(funcs.length + 1)];
for (const f of funcs) funcSec.push(...uleb(typeIndex.get(f.typeKey)));
funcSec.push(...uleb(startType));

const expSec = [...uleb(exportsList.length)];
for (const e of exportsList) { expSec.push(...str(e.name), e.kind, ...uleb(e.idx)); }

const codeSec = [...uleb(funcs.length + 1)];
for (const f of funcs) codeSec.push(...compileFunction(f.node, false, f));
codeSec.push(...compileStart());

// memory section: memory64-only (flag 0x04), 16 pages min (fixed arena; memory.grow is F-04.2c3)
const memSec = [...uleb(1), 0x04, ...uleb64(16)];
// global section: one mutable i64 heap pointer, initialised to byte 1024
const globalSec = [...uleb(1), 0x7e, 0x01, ...I64(1024), 0x0b];

const wasm = [
  0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00,
  ...section(1, typeSec),
  ...section(3, funcSec),
  ...section(5, memSec),
  ...section(6, globalSec),
  ...section(7, expSec),
  ...section(10, codeSec),
];
fs.writeFileSync(out, Buffer.from(wasm));
