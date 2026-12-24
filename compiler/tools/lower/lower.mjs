#!/usr/bin/env node
// F-03.2: minimal PJS AST -> canonical WASM (MVP) lowering, numeric core.
// Covers: function declarations (f64 params/result), const/let numeric locals,
// number literals, + - * / comparisons, if/else, while, return, calls, assignment.
import fs from 'node:fs';
import crypto from 'node:crypto';
import * as acorn from '../parser/node_modules/acorn/dist/acorn.mjs';

const [entry, out] = process.argv.slice(2);
if (!entry || !out) { console.error('usage: lower.mjs <script.js> <out.wasm>'); process.exit(2); }

let currentLine = 1;
let usesOutputSlot = false;
const ENABLE_RUNTIME_LIMITS = process.env.ZKVM_RUNTIME_LIMITS === '1';
const ENABLE_RUNTIME_ABI = process.env.ZKVM_RUNTIME_ABI === '1';
const LANGUAGE_EXTENSIONS = (process.env.ZKVM_LANGUAGE_EXTENSIONS || '').split(',').map(x => x.trim()).filter(Boolean);
const ENABLE_NUMBER_FORMATS = LANGUAGE_EXTENSIONS.includes('number-formats');
const ENABLE_LIBM = LANGUAGE_EXTENSIONS.includes('libm');
const ENABLE_BIGINT = LANGUAGE_EXTENSIONS.includes('bigint');
const ENABLE_GC = LANGUAGE_EXTENSIONS.includes('gc');
const ENABLE_JSON_RUNTIME_NUMBER = ENABLE_RUNTIME_ABI && LANGUAGE_EXTENSIONS.length === 0;
const SLOT_IMPORTS = [
  { name: 'zkrt_read_input', params: [], results: ['i64'] },
  { name: 'zkrt_seed', params: [], results: ['i64'] },
  { name: 'zkrt_output_write', params: ['i64'], results: ['i32'] },
  { name: 'zkrt_sha256', params: ['i64'], results: ['i64'] },
  { name: 'zkrt_outbound_request', params: ['i64'], results: ['i32'] },
];
const NUMBER_FORMAT_IMPORTS = [
  { name: 'zkrt_num_fixed', params: ['i64', 'i64'], results: ['i64'] },
  { name: 'zkrt_num_precision', params: ['i64', 'i64'], results: ['i64'] },
  { name: 'zkrt_num_exponential', params: ['i64', 'i64'], results: ['i64'] },
  { name: 'zkrt_num_radix', params: ['i64', 'i64'], results: ['i64'] },
];
const LIBM_IMPORTS = [
  { name: 'zkrt_libm_cbrt', params: ['i64'], results: ['i64'] },
  { name: 'zkrt_libm_hypot', params: ['i64', 'i64'], results: ['i64'] },
];
const BIGINT_IMPORTS = [
  { name: 'zkrt_big_neg', params: ['i64'], results: ['i64'] },
  { name: 'zkrt_big_not', params: ['i64'], results: ['i64'] },
  { name: 'zkrt_big_add', params: ['i64', 'i64'], results: ['i64'] },
  { name: 'zkrt_big_sub', params: ['i64', 'i64'], results: ['i64'] },
  { name: 'zkrt_big_mul', params: ['i64', 'i64'], results: ['i64'] },
  { name: 'zkrt_big_div', params: ['i64', 'i64'], results: ['i64'] },
  { name: 'zkrt_big_mod', params: ['i64', 'i64'], results: ['i64'] },
  { name: 'zkrt_big_pow', params: ['i64', 'i64'], results: ['i64'] },
  { name: 'zkrt_big_and', params: ['i64', 'i64'], results: ['i64'] },
  { name: 'zkrt_big_or', params: ['i64', 'i64'], results: ['i64'] },
  { name: 'zkrt_big_xor', params: ['i64', 'i64'], results: ['i64'] },
  { name: 'zkrt_big_shl', params: ['i64', 'i64'], results: ['i64'] },
  { name: 'zkrt_big_shr', params: ['i64', 'i64'], results: ['i64'] },
  { name: 'zkrt_big_cmp', params: ['i64', 'i64'], results: ['i32'] },
  { name: 'zkrt_big_cmp_f64', params: ['i64', 'i64'], results: ['i32'] },
  { name: 'zkrt_big_to_string', params: ['i64', 'i64'], results: ['i64'] },
  { name: 'zkrt_big_to_number', params: ['i64'], results: ['i64'] },
  { name: 'zkrt_big_from_string', params: ['i64'], results: ['i64'] },
  { name: 'zkrt_big_from_number', params: ['i64'], results: ['i64'] },
];
const JSON_RUNTIME_NUMBER_IMPORTS = [
  { name: 'zkrt_number_to_string', params: ['i64'], results: ['i64'] },
];
const FAULT_IMPORT = { name: 'zkrt_fault', params: ['i64', 'i64'], results: ['i32'] };
const GC_IMPORTS = [
  { name: 'zkrt_gc_alloc', params: ['i64', 'i64', 'i64', 'i64'], results: ['i64'] },
];
const OUTPUT_REGION_OFFSET = 0x180000; // reserved capture region in 16-page arena
function fail(msg) { console.error(`lower error: line ${currentLine}: ${msg}`); process.exit(1); }
const src = fs.readFileSync(entry, 'utf8');
let ast;
try { ast = acorn.parse(src, { ecmaVersion: 'latest', sourceType: 'script', locations: true }); }
catch (e) { fail(`syntax: ${e.message}`); }

function scanNeedsJsonRuntime(root, source) {
  let needed = false;
  const hasShape = /\/\/\s*shape:/.test(source);
  const isConstScalar = (n) => {
    if (!n) return false;
    const cn = constNumber(n);
    if (cn !== null) return true;
    return n.type === 'Literal' &&
      (typeof n.value === 'string' || typeof n.value === 'boolean' || n.value === null);
  };
  const isSimpleConstObject = (n) => {
    if (hasShape || !n || n.type !== 'ObjectExpression' || !n.properties.length) return false;
    return n.properties.every((p) => {
      if (p.type !== 'Property' || p.kind !== 'init' || p.computed || p.method || p.shorthand === true) return false;
      const v = p.value;
      if (v && v.type === 'Literal') {
        return typeof v.value === 'number' || typeof v.value === 'string' ||
          typeof v.value === 'boolean' || v.value === null;
      }
      return constNumber(v) !== null;
    });
  };
  const walk = (n) => {
    if (!n || typeof n !== 'object') return;
    if (Array.isArray(n)) { for (const x of n) { if (needed) return; walk(x); } return; }
    if (n.type === 'CallExpression' && n.callee) {
      const c = n.callee;
      if (c.type === 'MemberExpression' && !c.computed &&
          c.object && c.object.type === 'Identifier' && c.object.name === 'JSON' &&
          c.property && c.property.type === 'Identifier' && c.property.name === 'stringify') {
        if (!isConstScalar(n.arguments && n.arguments[0])) needed = true;
      }
      if (c.type === 'Identifier' && c.name === '__call') {
        const a0 = n.arguments && n.arguments[0];
        const a1 = n.arguments && n.arguments[1];
        if (a0 && a0.type === 'Literal' && a0.value === 'outbound.request') {
          const elem = a1 && a1.type === 'ArrayExpression' ? a1.elements && a1.elements[0] : null;
          if (!isSimpleConstObject(elem)) needed = true;
        }
      }
    }
    for (const k of Object.keys(n)) {
      if (k === 'loc' || k === 'start' || k === 'end' || k === 'range') continue;
      if (needed) return;
      walk(n[k]);
    }
  };
  walk(root);
  return needed;
}
const needsJsonRuntimeNumber = ENABLE_JSON_RUNTIME_NUMBER && scanNeedsJsonRuntime(ast, src);
const RUNTIME_IMPORTS = ENABLE_RUNTIME_ABI
  ? [...SLOT_IMPORTS, ...(ENABLE_NUMBER_FORMATS ? NUMBER_FORMAT_IMPORTS : []),
     ...(ENABLE_LIBM ? LIBM_IMPORTS : []),
     ...(ENABLE_BIGINT ? BIGINT_IMPORTS : []),
     ...(needsJsonRuntimeNumber ? JSON_RUNTIME_NUMBER_IMPORTS : []),
     ...(ENABLE_GC ? GC_IMPORTS : []),
     FAULT_IMPORT]
  : [...(ENABLE_GC ? GC_IMPORTS : [])];
const IMPORT_COUNT = RUNTIME_IMPORTS.length;
const importIndex = new Map(RUNTIME_IMPORTS.map((x, i) => [x.name, i]));
const wasmFuncIndex = (localIdx) => localIdx + IMPORT_COUNT;

// ---- shape annotations / record layout (F-03.2f2) -------------------------
function parseShapeTypeText(text) {
  let i = 0;
  const ws = () => { while (i < text.length && /\s/.test(text[i])) i++; };
  const ident = () => {
    ws(); const start = i;
    while (i < text.length && /[A-Za-z0-9_$-]/.test(text[i])) i++;
    if (i === start) throw new Error('expected identifier');
    return text.slice(start, i);
  };
  const parseType = () => {
    ws();
    if (text[i] === '{') { i++; return parseRecordBody(); }
    const id = ident();
    if (id === 'number') return { kind: 'number' };
    if (id === 'string') return { kind: 'string' };
    if (id === 'boolean') return { kind: 'boolean' };
    if (id === 'null') return { kind: 'null' };
    if (id === 'array-of') {
      ws(); if (text[i] !== '<') throw new Error('expected <');
      i++; const inner = parseType(); ws();
      if (text[i] !== '>') throw new Error('expected >');
      i++; return { kind: 'array', elem: inner };
    }
    if (id === 'record') {
      ws(); if (text[i] !== '{') throw new Error('expected {');
      i++; return parseRecordBody();
    }
    throw new Error(`unknown shape type ${id}`);
  };
  const parseRecordBody = () => {
    const fields = [];
    while (true) {
      ws();
      if (text[i] === '}') { i++; break; }
      let key;
      if (text[i] === '"' || text[i] === "'") {
        const q = text[i++]; const start = i;
        while (i < text.length && text[i] !== q) i++;
        key = text.slice(start, i); if (i >= text.length) throw new Error('unterminated key');
        i++;
      } else key = ident();
      ws(); let optional = false;
      if (text[i] === '?') { optional = true; i++; }
      ws(); if (text[i] !== ':') throw new Error('expected :'); i++;
      const ty = parseType();
      fields.push({ name: key, type: ty, optional });
      ws();
      if (text[i] === ',') { i++; continue; }
      if (text[i] === '}') { i++; break; }
      throw new Error('expected , or }');
    }
    return { kind: 'record', fields };
  };
  const t = parseType(); ws();
  if (i !== text.length) throw new Error('trailing shape text');
  return t;
}
const shapeAnnotations = [];
src.split('\n').forEach((line, idx) => {
  const m = line.match(/^\s*\/\/\s*shape:\s*(.*)$/);
  if (m) {
    try { shapeAnnotations.push({ line: idx + 1, shape: parseShapeTypeText(m[1].trim()) }); }
    catch (e) { fail(`bad shape annotation on line ${idx + 1}: ${e.message}`); }
  }
});
function activeShapeFor(node) {
  const line = node && node.loc && node.loc.start ? node.loc.start.line : 0;
  let found = null;
  for (const a of shapeAnnotations) if (a.line < line) found = a.shape;
  return found;
}
const recordIds = new Map();
const recordById = [];
function typeKeyOfShape(t) {
  if (!t) return '?';
  if (t.kind === 'record') return `rec{${t.fields.map(f => `${f.name}${f.optional ? '?' : ''}:${typeKeyOfShape(f.type)}`).join(',')}}`;
  if (t.kind === 'array') return `arr<${typeKeyOfShape(t.elem)}>`;
  return t.kind;
}
function registerRecordShape(shape) {
  const key = typeKeyOfShape(shape);
  const prefix = shape.kind === 'array' ? 'arr' : 'rec';
  if (recordIds.has(key)) return `${prefix}:${recordIds.get(key)}`;
  const id = recordById.length;
  recordIds.set(key, id);
  recordById.push(shape);
  return `${prefix}:${id}`;
}
function recordShapeOf(lty) {
  if (!lty || !String(lty).startsWith('rec:')) return null;
  const id = Number(String(lty).slice(4));
  return recordById[id] || null;
}
function shapeOfTypeTag(lty) {
  if (!lty) return null;
  const t = String(lty);
  if (t.startsWith('rec:') || t.startsWith('arr:')) {
    const id = Number(t.slice(4));
    return recordById[id] || null;
  }
  return null;
}
function shapeForTypeTag(ty) {
  if (ty === 'f64') return { kind: 'number' };
  if (ty === 'i32') return { kind: 'boolean' };
  if (ty === 'str') return { kind: 'string' };
  if (ty === 'array' || ty === 'sarr') return { kind: 'array', elem: { kind: 'number' } };
  if (String(ty).startsWith('rec:') || String(ty).startsWith('arr:')) {
    const sh = shapeOfTypeTag(ty);
    return sh || { kind: 'record', fields: [] };
  }
  if (ty === 'null') return { kind: 'null' };
  return { kind: 'number' };
}
function fieldLoadCode(base, field) {
  const off = field._off;
  let code = [...base, 0x2b, 0x03, ...uleb(off)];
  const k = field.type.kind;
  if (k === 'string') return { code: [...code, 0xbd], ty: 'str' };
  if (k === 'record') return { code: [...code, 0xbd], ty: registerRecordShape(field.type) };
  if (k === 'array') return { code: [...code, 0xbd], ty: registerRecordShape(field.type) };
  if (k === 'boolean') return { code: [...code, 0xaa], ty: 'i32' };
  if (k === 'null') return { code, ty: 'f64' };
  return { code, ty: 'f64' };
}
function fieldValueToF64(v, fieldType) {
  const k = fieldType.kind;
  if (k === 'number' || k === 'null') {
    if (v.ty === 'f64') return v.code;
    if (v.ty === 'i32') return [...v.code, 0xb7];
    if (v.ty === 'null' || v.ty === 'undef') return nullSentinelCode();
    fail(`shape field expects number, got ${v.ty}`);
  }
  if (k === 'string') {
    if (v.ty !== 'str') fail(`shape field expects string, got ${v.ty}`);
    return [...v.code, 0xbf];
  }
  if (k === 'boolean') {
    if (v.ty !== 'i32' && v.ty !== 'f64') fail(`shape field expects boolean, got ${v.ty}`);
    return v.ty === 'i32' ? [...v.code, 0xb7] : v.code;
  }
  if (k === 'record' || k === 'array') {
    if (!(String(v.ty).startsWith('rec:') || String(v.ty).startsWith('arr:') || v.ty === 'array' || v.ty === 'sarr')) fail(`shape field expects ${k}, got ${v.ty}`);
    return [...v.code, 0xbf];
  }
  fail(`unsupported shape field type ${k}`);
}
function fieldTypeResultTy(t) {
  if (t.kind === 'string') return 'str';
  if (t.kind === 'boolean') return 'i32';
  if (t.kind === 'record' || t.kind === 'array') return registerRecordShape(t);
  return 'f64';
}
function nullSentinelCode() { return [0x44, ...f64bytes(NaN)]; }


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

const mapSetVarNames = new Set();
(function collectMapSetVars(n) {
  if (!n || typeof n !== 'object') return;
  if (Array.isArray(n)) { for (const x of n) collectMapSetVars(x); return; }
  if (n.type === 'VariableDeclarator' && n.id && n.id.type === 'Identifier' && n.init) {
    if (n.init.type === 'NewExpression' && n.init.callee && n.init.callee.type === 'Identifier' &&
        (n.init.callee.name === 'Map' || n.init.callee.name === 'Set')) {
      mapSetVarNames.add(n.id.name);
    }
    if (n.init.type === 'CallExpression' && n.init.callee && n.init.callee.type === 'MemberExpression' &&
        !n.init.callee.computed && n.init.callee.property && n.init.callee.property.type === 'Identifier' &&
        ['keys','values','entries'].includes(n.init.callee.property.name)) {
      mapSetVarNames.add(n.id.name);
    }
  }
  for (const k of Object.keys(n)) {
    if (k === 'loc' || k === 'start' || k === 'end' || k === 'range') continue;
    collectMapSetVars(n[k]);
  }
})(ast);

function scanCallbacks(node) {
  if (!node || typeof node !== 'object') return;
  if (Array.isArray(node)) { for (const x of node) scanCallbacks(x); return; }
  if (node.type === 'CallExpression' && node.callee && node.callee.type === 'MemberExpression' &&
      !node.callee.computed && node.callee.property && node.callee.property.type === 'Identifier') {
    const method = node.callee.property.name;
    const recv = node.callee.object;
    if (method === 'forEach' && recv && recv.type === 'Identifier' && mapSetVarNames.has(recv.name)) {
      // Map/Set.forEach callbacks are compiled inline by the map-set lowering.
    } else {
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
const importTypes = RUNTIME_IMPORTS.map((imp) => ({ ...imp, typeIdx: typeIdx('import:' + imp.name, imp.params, imp.results) }));

const exportsList = [];
for (const f of funcs) {
  if (f.synthetic) continue;
  exportsList.push({ name: f.name, idx: wasmFuncIndex(funcIndex.get(f.name)), kind: 0x00 });
}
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
      if (meta && meta.closureCaptures) {
        for (const c of meta.closureCaptures) this.scopes[0].set(c.name, c.paramIndex);
      }
    }
    this.localCount = isStart ? 0 : node.params.length;
    if (ENABLE_GC) {
      // reserved root-frame base + zero-loop scratch (not JS-visible)
      this.gcRootBase = this.localCount++; this.localTypes.push('i64');
      this.gcTmp = this.localCount++; this.localTypes.push('i64');
    }
    this.nest = 0;       // WASM label depth inside function body
    this.loops = [];     // { breakIdx, continueIdx } label indices
    this.cbReturns = []; // callback return targets { resultLocal, exitIdx }
    this.throwStack = []; // try targets { exitIdx, errLocal, thrownLocal }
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
function boundsCheck(baseCode, idxLocal, ctx) {
  const ti = uleb(idxLocal);
  return [0x20, ...ti, ...baseCode, 0x28, 0x02, 0x00, 0x4f, 0x04, 0x40,
    ...faultCode(ctx, 'array index out of bounds', 1, 'ARRAY_BOUNDS'), 0x0b];
}



// F-16d — AOT script-heap -> pinned collector bridge.
// Roots live in a reserved linear-memory root stack; every active call frame
// gets a zeroed frame of 8-byte slots (slot i = local i), and safepoints
// (allocation helper calls / user calls) spill all 64-bit locals. Frames are
// popped on function return, block-scope locals and statement temporaries are
// zeroed when they leave scope, so stale/uninitialized slots are never roots.
const GC_ROOT_STACK_BASE = 0x400000n;
const GC_ROOT_STACK_TOP_WORD = 0x3FFFF8n;
function gcSpillCode(ctx) {
  if (!ENABLE_GC) return [];
  const code = [];
  const base = uleb(ctx.gcRootBase);
  for (let i = 0; i < ctx.localTypes.length; i++) {
    const lt = ctx.localTypes[i];
    if (!lt) continue; // type not yet known at this emission point (not live yet)
    const vt = wasmValtype(lt);
    if (vt === 0x7f) continue; // i32 never a pointer
    code.push(0x20, ...base, ...I64(i * 8), I64_ADD, 0x20, ...uleb(i));
    if (vt === 0x7c) code.push(0xbd); // f64 bits -> i64 slot
    code.push(0x37, 0x03, 0x00);
  }
  return code;
}
function gcAllocFailCode(ctx) {
  const code = [];
  if (ENABLE_RUNTIME_ABI) {
    // The runtime import already halted with MEMORY_LIMIT; unwind cleanly.
    if (ctx.isStart) code.push(0x0f);
    else code.push(0x44, ...f64bytes(0), 0x0f);
    return code;
  }
  code.push(...emitOutcomeCapture(ctx, 'MEMORY_LIMIT', 'memory limit exceeded'));
  code.push(...I64(CFG_HALTED), ...I64(1), 0x37, 0x03, 0x00);
  if (ctx.isStart) code.push(0x0f);
  else code.push(0x44, ...f64bytes(0), 0x0f);
  return code;
}
// Spill roots, call the pinned collector allocation import for `sizeCode`
// (leaves i64 size), store the returned pointer in `target`, and unwind with
// pinned MEMORY_LIMIT if the import refused.
function gcAllocToLocal(ctx, target, sizeCode, dataOff, slotsCode) {
  const idx = importIndex.get('zkrt_gc_alloc');
  if (idx === undefined) fail('gc alloc import missing');
  const code = [];
  code.push(...gcSpillCode(ctx));
  code.push(...sizeCode);
  code.push(...I64(dataOff), ...slotsCode);
  code.push(...I64(GC_ROOT_STACK_TOP_WORD), 0x29, 0x03, 0x00);
  code.push(0x10, ...uleb(idx));
  code.push(0x21, ...uleb(target));
  // if (ptr == 0) { failure outcome/return }
  code.push(0x20, ...uleb(target), 0x50, 0x04, 0x40);
  code.push(...gcAllocFailCode(ctx));
  code.push(0x0b);
  return code;
}
function gcFrameEnterCode(ctx, frameBytes) {
  if (!ENABLE_GC) return [];
  const base = uleb(ctx.gcRootBase), tmp = uleb(ctx.gcTmp);
  const code = [];
  if (ctx.isStart) {
    code.push(...I64(GC_ROOT_STACK_BASE), 0x21, ...base);
  } else {
    code.push(...I64(GC_ROOT_STACK_TOP_WORD), 0x29, 0x03, 0x00, 0x21, ...base);
  }
  // root_top = base + frameBytes
  code.push(...I64(GC_ROOT_STACK_TOP_WORD), 0x20, ...base, ...I64(frameBytes), I64_ADD, 0x37, 0x03, 0x00);
  // zero the frame deterministically (loop)
  code.push(...I64(0), 0x21, ...tmp);
  code.push(0x02, 0x40, 0x03, 0x40);
  code.push(0x20, ...tmp, ...I64(frameBytes), 0x5a, 0x0d, 0x01);
  code.push(0x20, ...base, 0x20, ...tmp, I64_ADD, ...I64(0), 0x37, 0x03, 0x00);
  code.push(0x20, ...tmp, ...I64(8), I64_ADD, 0x21, ...tmp);
  code.push(0x0c, 0x00, 0x0b, 0x0b);
  return code;
}
function gcFrameExitCode(ctx) {
  if (!ENABLE_GC || ctx.isStart) return [];
  return [...I64(GC_ROOT_STACK_TOP_WORD), 0x20, ...uleb(ctx.gcRootBase), 0x37, 0x03, 0x00];
}
function gcZeroLocal(ctx, i) {
  return wasmValtype(ctx.localTypes[i]) === 0x7c
    ? [0x44, ...f64bytes(0), 0x21, ...uleb(i)]
    : [...I64(0), 0x21, ...uleb(i)];
}

// F-03.2g1: string values are i64 pointers to [i32 byte length][UTF-8 bytes].
function compileStringLiteral(value, ctx) {
  const bytes = Buffer.from(value, 'utf8');
  const ptr = ctx.temp('i64');
  const pidx = uleb(ptr);
  const lgP = [0x20, ...pidx];
  const alloc = (4 + bytes.length + 7) & ~7;
  let code = ENABLE_GC
    ? gcAllocToLocal(ctx, ptr, I64(alloc), 0, I64(0))
    : [0x23, 0x00, 0x21, ...pidx];
  code.push(...lgP, 0x41, ...sleb(bytes.length), 0x36, 0x02, 0x00);
  for (let i = 0; i < bytes.length; i++) {
    code.push(...lgP, ...I64(4 + i), I64_ADD, 0x41, ...sleb(bytes[i]), 0x3a, 0x00, 0x00);
  }
  if (!ENABLE_GC) code.push(...lgP, ...I64(alloc), I64_ADD, 0x24, 0x00);
  code.push(...lgP);
  return { code, ty: 'str' };
}
const CFG_MEM_LIMIT = 0x17F010;
const CFG_MAX_DEPTH = 0x17F018;
const CFG_CALL_DEPTH = 0x17F030;
const CFG_HALTED = 0x17F038;

function emittedLoadI64(addr) {
  return [...I64(addr), 0x29, 0x03, 0x00];
}

function emitOutcomeCapture(ctx, status, message) {
  usesOutputSlot = true;
  const doc = Buffer.from(outcomeDoc(status, message), 'utf8');
  const code = [];
  // Reset capture length to 0 (global 1 and the u64le length word).
  code.push(0x42, 0x00, 0x24, 0x01);
  code.push(...I64(OUTPUT_REGION_OFFSET), ...I64(0), 0x37, 0x03, 0x00);
  for (let i = 0; i < doc.length; i++) {
    code.push(...I64(OUTPUT_REGION_OFFSET + 8 + i), 0x41, ...sleb(doc[i]), 0x3a, 0x00, 0x00);
  }
  code.push(...I64(OUTPUT_REGION_OFFSET), ...I64(doc.length), 0x37, 0x03, 0x00);
  code.push(0x42, ...sleb64(doc.length), 0x24, 0x01);
  return code;
}

function statusExitCode(status) {
  return ({
    OK: 0, ARRAY_BOUNDS: 1, SHAPE_MISMATCH: 2, STRING_BOUNDARY: 3, UNCAUGHT: 4,
    MEMORY_LIMIT: 6, CALL_DEPTH_LIMIT: 7, OUTPUT_LIMIT: 8, INTERNAL_FAULT: 9,
  })[status];
}
function emitRuntimeFaultReturn(ctx, status, message) {
  const code = [];
  const lit = compileStringLiteral(message, ctx);
  const idx = importIndex.get('zkrt_fault');
  if (idx === undefined) fail('runtime fault import missing');
  const sc = statusExitCode(status);
  if (sc === undefined) fail(`unknown runtime fault status ${status}`);
  code.push(...I64(sc), ...lit.code, 0x10, ...uleb(idx), 0x1a);
  if (ctx.isStart) code.push(0x0f);
  else { code.push(0x44, ...f64bytes(0), ...gcFrameExitCode(ctx), 0x0f); }
  return code;
}
function emitOutcomeAndReturn(ctx, status, message) {
  if (ENABLE_RUNTIME_ABI) return emitRuntimeFaultReturn(ctx, status, message);
  if (!ctx.isStart) return [0x00];
  const code = emitOutcomeCapture(ctx, status, message);
  code.push(0x0f);
  return code;
}

function emitTerminalOutcome(ctx, status, message) {
  if (ENABLE_RUNTIME_ABI) return emitRuntimeFaultReturn(ctx, status, message);
  const code = emitOutcomeCapture(ctx, status, message);
  // Set halted=1 so later output.write calls (and function entries) stop.
  code.push(...I64(CFG_HALTED), ...I64(1), 0x37, 0x03, 0x00);
  if (ctx.isStart) code.push(0x0f);
  else { code.push(0x44, ...f64bytes(0), ...gcFrameExitCode(ctx), 0x0f); }
  return code;
}

function emitOutputAppend(v, ctx) {
  usesOutputSlot = true;
  const lg = (i) => [0x20, ...uleb(i)];
  const ls = (i) => [0x21, ...uleb(i)];
  const tPtr = ctx.temp('i64'), tCur = ctx.temp('i64');
  const tLen = ctx.temp('i32'), tI = ctx.temp('i32');
  const code = [];
  code.push(...v.code, ...ls(tPtr));
  // Skip append after a terminal outcome has set halted.
  code.push(...emittedLoadI64(CFG_HALTED), 0x50, 0x04, 0x40);
  code.push(...lg(tPtr), 0x28, 0x02, 0x00, ...ls(tLen));
  code.push(0x23, 0x01, ...ls(tCur));
  code.push(0x41, 0x00, ...ls(tI));
  code.push(0x02, 0x40, 0x03, 0x40);
  code.push(...lg(tI), ...lg(tLen), 0x48, 0x45, 0x0d, 0x01);
  code.push(...I64(OUTPUT_REGION_OFFSET + 8), ...lg(tCur), I64_ADD, ...lg(tI), I64_EXT, I64_ADD);
  code.push(...lg(tPtr), ...I64(4), I64_ADD, ...lg(tI), I64_EXT, I64_ADD, 0x2d, 0x00, 0x00);
  code.push(0x3a, 0x00, 0x00);
  code.push(...lg(tI), 0x41, 0x01, 0x6a, ...ls(tI), 0x0c, 0x00);
  code.push(0x0b, 0x0b);
  code.push(...lg(tCur), ...lg(tLen), I64_EXT, I64_ADD, ...ls(tCur));
  code.push(...I64(OUTPUT_REGION_OFFSET), ...lg(tCur), 0x37, 0x03, 0x00);
  code.push(...lg(tCur), 0x24, 0x01);
  code.push(0x0b);
  return code;
}

function emitFunctionEntry(ctx) {
  if (!ENABLE_RUNTIME_LIMITS || ctx.isStart) return [];
  const code = [];
  const lg = (i) => [0x20, ...uleb(i)];
  const ls = (i) => [0x21, ...uleb(i)];
  const tL = ctx.temp('i64');
  // If halted, return 0.0 immediately.
  code.push(...I64(CFG_HALTED), 0x29, 0x03, 0x00, 0x50, 0x45, 0x04, 0x40, 0x44, ...f64bytes(0), 0x0f, 0x0b);
  // call_depth += 1; if max_call_depth != 0 && depth > max -> terminal outcome.
  code.push(...I64(CFG_CALL_DEPTH), ...I64(CFG_CALL_DEPTH), 0x29, 0x03, 0x00, ...I64(1), I64_ADD, 0x37, 0x03, 0x00);
  code.push(...I64(CFG_MAX_DEPTH), 0x29, 0x03, 0x00, ...ls(tL));
  code.push(...lg(tL), 0x50, 0x45);
  code.push(...I64(CFG_CALL_DEPTH), 0x29, 0x03, 0x00, ...lg(tL), 0x55);
  code.push(0x71, 0x04, 0x40);
  code.push(...emitTerminalOutcome(ctx, 'CALL_DEPTH_LIMIT', 'call depth limit exceeded'));
  code.push(0x0b);
  return code;
}

function emitFunctionExitCharge() {
  if (!ENABLE_RUNTIME_LIMITS) return [];
  return [...I64(CFG_CALL_DEPTH), ...I64(CFG_CALL_DEPTH), 0x29, 0x03, 0x00, ...I64(1), I64_SUB, 0x37, 0x03, 0x00];
}
function outcomeDoc(status, message) {
  return JSON.stringify({ status, error: { name: 'Error', message } });
}

function faultCode(ctx, msg, extraDepth = 0, statusName = 'UNCAUGHT') {
  const tgt = ctx.throwStack[ctx.throwStack.length - 1];
  if (!tgt) return emitOutcomeAndReturn(ctx, statusName, msg);
  const lit = compileStringLiteral(msg, ctx);
  return [...lit.code, 0x21, ...uleb(tgt.errLocal),
          0x41, 0x01, 0x21, ...uleb(tgt.thrownLocal),
          0x0c, ...uleb(ctx.nest - 1 - tgt.exitIdx + extraDepth)];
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
  // new length = lenA + lenB (i32)
  code.push(0x41, 0x04, ...lg(tLA), 0x6a, ...lg(tLB), 0x6a, 0x41, 0x07, 0x6a,
            0x41, 0x78, 0x71, ...ls(tSz));
  if (ENABLE_GC) {
    code.push(...gcAllocToLocal(ctx, tP, [...lg(tSz), I64_EXT], 0, I64(0)));
  } else {
    code.push(0x23, 0x00, ...ls(tP));
  }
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
  if (!ENABLE_GC) {
    // heap += align8(4 + lenA + lenB)
    code.push(...lg(tP), ...lg(tSz), I64_EXT, I64_ADD, 0x24, 0x00);
  }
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
  if (ENABLE_GC) {
    code.push(...gcAllocToLocal(ctx, tP,
      [ ...I64(4), ...lg(tNL), I64_EXT, I64_ADD, ...I64(7), I64_ADD, ...I64(-8), 0x83 ], 0, I64(0)));
  } else {
    code.push(0x23, 0x00, ...ls(tP));
  }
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
  if (!ENABLE_GC) {
    // heap += align8(4 + newLen)
    code.push(0x41, 0x08, ...lg(tNL), 0x6a, 0x41, 0x07, 0x6a, 0x41, 0x78, 0x71, ...ls(tSz));
    code.push(...lg(tP), ...lg(tSz), I64_EXT, I64_ADD, 0x24, 0x00);
  }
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
  if (ENABLE_GC) {
    code.push(...gcAllocToLocal(ctx, tP, [...lg(tSz), I64_EXT], 0, I64(0)));
  } else {
    code.push(0x23, 0x00, ...ls(tP));
  }
  code.push(...lg(tP), ...lg(tNL), 0x36, 0x02, 0x00);
  if (!ENABLE_GC) code.push(...lg(tP), ...lg(tSz), I64_EXT, I64_ADD, 0x24, 0x00);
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
  let code = ENABLE_GC
    ? gcAllocToLocal(ctx, ptr, I64(ARRAY_HEADER + ARRAY_CAP * 8), ARRAY_HEADER, I64(ARRAY_CAP))
    : [0x23, 0x00, 0x21, ...pidx]; // global.get heap; local.set ptr
  // length at +0, capacity at +4 (F-03.2e3)
  code.push(...lgP, 0x41, ...sleb(elements.length), 0x36, 0x02, 0x00);
  code.push(...lgP, ...I64(4), I64_ADD, 0x41, ...sleb(ARRAY_CAP), 0x36, 0x02, 0x00);
  for (let i = 0; i < elements.length; i++) {
    let v = compileExpr(elements[i], ctx);
    if (v.ty === 'i32') v = { code: [...v.code, 0xb7], ty: 'f64' };
    else if (v.ty === 'null' || v.ty === 'undef') v = { code: nullSentinelCode(), ty: 'f64' };
    if (v.ty !== 'f64') fail('array elements currently must be numbers');
    code.push(...lgP, ...I64(ARRAY_HEADER + i * 8), I64_ADD);
    code.push(...v.code, 0x39, 0x03, 0x00); // f64.store align=3 offset=0
  }
  // bump heap by header + capacity*8 (v1 only; gc uses the pinned collector)
  if (!ENABLE_GC) code.push(...lgP, ...I64(ARRAY_HEADER + ARRAY_CAP * 8), I64_ADD, 0x24, 0x00);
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
  if (ENABLE_GC) {
    code.push(...gcAllocToLocal(ctx, tP, [...lg(tSz), I64_EXT], 0, I64(0)));
  } else {
    code.push(0x23, 0x00, ...ls(tP));
  }
  code.push(...lg(tP), ...lg(tLen), 0x36, 0x02, 0x00);
  if (!ENABLE_GC) code.push(...lg(tP), ...lg(tSz), I64_EXT, I64_ADD, 0x24, 0x00);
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
    code.push(0x41, ...sleb(0xc0), 0x71, 0x41, ...sleb(0x80), 0x46, 0x04, 0x40);
    code.push(...faultCode(ctx, 'string offset is not on a codepoint boundary', 2, 'STRING_BOUNDARY'));
    code.push(0x0b); // continuation byte -> catchable STRING_BOUNDARY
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
  code.push(...lg(tLB), 0x45, 0x04, 0x40);
  code.push(...faultCode(ctx, 'string offset is not on a codepoint boundary', 1, 'STRING_BOUNDARY'));
  code.push(0x0b); // dynamic empty sep -> catchable STRING_BOUNDARY
  // cap = lenA + 1
  code.push(...lg(tLA), 0x41, 0x01, 0x6a, ...ls(tCap));
  if (ENABLE_GC) {
    code.push(...gcAllocToLocal(ctx, tDst,
      [ ...I64(8), ...lg(tCap), I64_EXT, ...I64(3), I64_SHL, I64_ADD ], 8,
      [ ...lg(tCap), I64_EXT ]));
  } else {
    code.push(0x23, 0x00, ...ls(tDst));
    code.push(...lg(tDst), ...I64(8), I64_ADD, ...lg(tCap), I64_EXT, ...I64(3), I64_SHL, I64_ADD, 0x24, 0x00);
  }
  code.push(...lg(tDst), ...I64(4), I64_ADD, ...lg(tCap), 0x36, 0x02, 0x00);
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
  if (ENABLE_LIBM && (method === 'cbrt' || method === 'hypot')) {
    if (!ENABLE_RUNTIME_ABI) fail(`Math.${method} requires a runtime-ABI 2.0 image`);
    const lg = (i) => [0x20, ...uleb(i)];
    const ls = (i) => [0x21, ...uleb(i)];
    if (method === 'cbrt') {
      if (args.length !== 1) fail('Math.cbrt expects one argument');
      const a = compileExpr(args[0], ctx);
      if (a.ty !== 'f64') fail('Math.cbrt needs a number');
      const idx = importIndex.get('zkrt_libm_cbrt');
      if (idx === undefined) fail('Math.cbrt runtime import missing');
      return { code: [...a.code, 0xbd, 0x10, ...uleb(idx), 0xbf], ty: 'f64' };
    }
    // Math.hypot(...args): pack the binary64 argument bits into a stack-like
    // wasm-memory buffer and let the runtime do the single-rounded exact sum.
    if (args.length === 0) return { code: [0x44, ...f64bytes(0)], ty: 'f64' };
    const idx = importIndex.get('zkrt_libm_hypot');
    if (idx === undefined) fail('Math.hypot runtime import missing');
    const tPtr = ctx.temp('i64');
    const code = [];
    if (ENABLE_GC) {
      code.push(...gcAllocToLocal(ctx, tPtr, I64(args.length * 8), 0, I64(0)));
    } else {
      code.push(0x23, 0x00, ...I64(7), I64_ADD, ...I64(-8), 0x83, ...ls(tPtr));
      code.push(...lg(tPtr), ...I64(args.length * 8), I64_ADD, 0x24, 0x00);
    }
    for (let i = 0; i < args.length; i++) {
      const a = compileExpr(args[i], ctx);
      if (a.ty !== 'f64') fail('Math.hypot needs numbers');
      code.push(...lg(tPtr), ...I64(i * 8), I64_ADD, ...a.code, 0x39, 0x03, 0x00);
    }
    code.push(...lg(tPtr), ...I64(args.length));
    code.push(0x10, ...uleb(idx), 0xbf);
    return { code, ty: 'f64' };
  }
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

// ---- closure / function-value lowering (F-03.2 control) --------------------
const GLOBAL_VALUE_NAMES = new Set([
  'Math','Number','String','Boolean','Array','Object','JSON','Error',
  'parseInt','parseFloat','readInput','__seed','__call','undefined','NaN','Infinity','Map','Set','BigInt',
]);
const closureByNode = new Map();
const closureDescriptors = [];
let closureCounter = 0;

function freeIdentifiersForClosure(params, body) {
  const free = new Set();
  const scopes = [new Set()];
  const declarePattern = (pat) => {
    if (!pat) return;
    if (pat.type === 'Identifier') scopes[scopes.length - 1].add(pat.name);
    else if (pat.type === 'ArrayPattern') (pat.elements || []).forEach(declarePattern);
    else if (pat.type === 'ObjectPattern') (pat.properties || []).forEach(pr => declarePattern(pr.value || pr.argument));
    else if (pat.type === 'RestElement') declarePattern(pat.argument);
    else if (pat.type === 'AssignmentPattern') declarePattern(pat.left);
  };
  for (const p of params || []) declarePattern(p.type === 'AssignmentPattern' ? p.left : p.type === 'RestElement' ? p.argument : p);
  const isDeclared = (name) => scopes.some(sc => sc.has(name));
  const walk = (n, parent, key) => {
    if (!n || typeof n !== 'object') return;
    if (Array.isArray(n)) { for (const x of n) walk(x, parent, key); return; }
    switch (n.type) {
      case 'Identifier':
        if (!isDeclared(n.name) && !GLOBAL_VALUE_NAMES.has(n.name)) free.add(n.name);
        return;
      case 'VariableDeclarator':
        if (n.init) walk(n.init);
        declarePattern(n.id);
        return;
      case 'VariableDeclaration':
        for (const d of n.declarations || []) walk(d);
        return;
      case 'FunctionDeclaration':
        if (n.id && n.id.name) scopes[scopes.length - 1].add(n.id.name);
        scopes.push(new Set());
        for (const p of n.params || []) declarePattern(p.type === 'AssignmentPattern' ? p.left : p.type === 'RestElement' ? p.argument : p);
        walk(n.body);
        scopes.pop();
        return;
      case 'FunctionExpression':
      case 'ArrowFunctionExpression':
        scopes.push(new Set());
        for (const p of n.params || []) declarePattern(p.type === 'AssignmentPattern' ? p.left : p.type === 'RestElement' ? p.argument : p);
        walk(n.body);
        scopes.pop();
        return;
      case 'BlockStatement':
        scopes.push(new Set());
        for (const st of n.body || []) walk(st);
        scopes.pop();
        return;
      case 'ForStatement':
        scopes.push(new Set());
        if (n.init) walk(n.init);
        if (n.test) walk(n.test);
        if (n.update) walk(n.update);
        walk(n.body);
        scopes.pop();
        return;
      case 'ForOfStatement':
        scopes.push(new Set());
        if (n.left) walk(n.left);
        walk(n.right);
        walk(n.body);
        scopes.pop();
        return;
      case 'CatchClause':
        scopes.push(new Set());
        if (n.param) declarePattern(n.param);
        walk(n.body);
        scopes.pop();
        return;
      case 'MemberExpression':
        walk(n.object);
        if (n.computed) walk(n.property);
        return;
      case 'Property':
        if (n.computed) walk(n.key);
        walk(n.value);
        return;
      case 'LabeledStatement':
        walk(n.body); return;
      case 'BreakStatement': case 'ContinueStatement': case 'Literal': case 'ThisExpression':
        return;
      default:
        for (const k of Object.keys(n)) {
          if (k === 'loc' || k === 'start' || k === 'end' || k === 'range' || k === 'type') continue;
          walk(n[k], n, k);
        }
    }
  };
  walk(body);
  return [...free];
}

function makeClosureDescriptor(node, ctx) {
  if (closureByNode.has(node)) return closureByNode.get(node);
  if (node.async || node.generator) fail('async/generator functions are not supported');
  const params = [];
  const paramTypes = [];
  for (const p of node.params || []) {
    if (p.type === 'Identifier') { params.push({ type: 'Identifier', name: p.name }); paramTypes.push('f64'); }
    else if (p.type === 'RestElement' && p.argument.type === 'Identifier') {
      params.push({ type: 'Identifier', name: p.argument.name }); paramTypes.push('array');
    } else if (p.type === 'AssignmentPattern' && p.left.type === 'Identifier' &&
               p.right.type === 'Literal' && typeof p.right.value === 'number') {
      params.push({ type: 'Identifier', name: p.left.name }); paramTypes.push('f64');
    } else fail('unsupported closure parameter form');
  }
  let body;
  if (node.type === 'ArrowFunctionExpression') {
    body = node.body.type === 'BlockStatement'
      ? node.body
      : { type: 'BlockStatement', body: [{ type: 'ReturnStatement', argument: node.body }] };
  } else {
    body = node.body;
  }
  const freeNames = freeIdentifiersForClosure(node.params || [], body);
  const captures = [];
  for (const name of freeNames) {
    const oidx = ctx.lookup(name);
    if (oidx === undefined) continue;
    captures.push({ name, outerLidx: oidx, type: ctx.localType(oidx), paramIndex: params.length + captures.length });
  }
  const id = closureCounter++;
  const fname = `__closure_${id}`;
  const synthParams = [...params];
  captures.forEach((c, i) => synthParams.push({ type: 'Identifier', name: `__capture_${id}_${i}` }));
  const paramTypesAll = [...paramTypes, ...captures.map(c => c.type)];
  const funcEntry = {
    name: fname,
    node: { type: 'FunctionDeclaration', params: synthParams, body, _paramTypes: paramTypesAll, _closureCaptures: captures },
    paramTypes: paramTypesAll, hasRest: false, fixedCount: params.length,
    typeKey: `(${paramTypesAll.join(',')})->f64`,
    synthetic: true, closureCaptures: captures,
  };
  funcIndex.set(fname, funcs.length);
  funcs.push(funcEntry);
  typeIdx(funcEntry.typeKey, paramTypesAll, ['f64']);
  const desc = { id, name: fname, funcEntry, params: params.length, paramTypes, captures, originalNode: node };
  closureDescriptors.push(desc);
  closureByNode.set(node, desc);
  return desc;
}

function compileClosureValue(node, ctx) {
  const desc = makeClosureDescriptor(node, ctx);
  const lg = (i) => [0x20, ...uleb(i)];
  const ls = (i) => [0x21, ...uleb(i)];
  const tP = ctx.temp('i64');
  const code = [];
  const clSize = 8 + desc.captures.length * 8;
  if (ENABLE_GC) {
    code.push(...gcAllocToLocal(ctx, tP, I64(clSize), 8, I64(desc.captures.length)));
  } else {
    code.push(0x23, 0x00, ...ls(tP));
    code.push(...lg(tP), ...I64(clSize), I64_ADD, 0x24, 0x00);
  }
  // function id at offset 0 (i32)
  code.push(...lg(tP), 0x41, ...sleb(desc.id), 0x36, 0x02, 0x00);
  desc.captures.forEach((c, i) => {
    code.push(...lg(tP), ...I64(8 + i * 8), I64_ADD);
    code.push(0x20, ...uleb(c.outerLidx));
    if (c.type === 'f64') code.push(0x39, 0x03, 0x00);
    else if (c.type === 'i32') code.push(0x36, 0x02, 0x00);
    else code.push(0x37, 0x03, 0x00);
  });
  code.push(...lg(tP));
  return { code, ty: 'fn' };
}

function compileClosureCall(ptrCode, args, ctx) {
  const code = [];
  const argTemps = [];
  for (const arg of args) {
    if (arg.type === 'SpreadElement') fail('spread in closure call arguments not supported');
    const v = compileExpr(arg, ctx);
    let vc = v.code;
    if (v.ty === 'i32') vc = [...vc, 0xb7];
    else if (v.ty !== 'f64') fail(`closure call arguments must be numeric, got ${v.ty}`);
    const t = ctx.temp('f64');
    code.push(...vc, 0x21, ...uleb(t));
    argTemps.push(t);
  }
  const inner = compileClosureCallTemps(ptrCode, argTemps, ctx);
  code.push(...inner.code);
  return { code, ty: inner.ty };
}

function compileClosureCallTemps(ptrCode, argTemps, ctx) {
  const lg = (i) => [0x20, ...uleb(i)];
  const ls = (i) => [0x21, ...uleb(i)];
  const code = [];
  const tObj = ctx.temp('i64');
  code.push(...ptrCode, ...ls(tObj));
  const tRes = ctx.temp('f64'), tMatched = ctx.temp('i32');
  code.push(0x44, ...f64bytes(0), ...ls(tRes));
  code.push(0x41, 0x00, ...ls(tMatched));
  for (const d of closureDescriptors) {
    code.push(...lg(tObj), 0x28, 0x02, 0x00, 0x41, ...sleb(d.id), 0x46);
    code.push(0x04, 0x40); // if
    // original params
    for (let pi = 0; pi < d.params; pi++) {
      if (pi < argTemps.length) code.push(...lg(argTemps[pi]));
      else code.push(0x44, ...f64bytes(0));
    }
    // captures
    for (let ci = 0; ci < d.captures.length; ci++) {
      const c = d.captures[ci];
      code.push(...lg(tObj), ...I64(8 + ci * 8), I64_ADD);
      if (c.type === 'f64') code.push(0x2b, 0x03, 0x00);
      else if (c.type === 'i32') code.push(0x28, 0x02, 0x00);
      else code.push(0x29, 0x03, 0x00);
    }
    code.push(...gcSpillCode(ctx), 0x10, ...uleb(wasmFuncIndex(funcIndex.get(d.name))));
    code.push(...ls(tRes));
    code.push(0x41, 0x01, ...ls(tMatched));
    code.push(0x0b);
  }
  code.push(...lg(tMatched), 0x45, 0x04, 0x40, 0x00, 0x0b);
  code.push(...lg(tRes));
  return { code, ty: 'f64' };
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
      code.push(...gcSpillCode(ctx), 0x10, ...uleb(wasmFuncIndex(funcIndex.get(cbEntry.name))));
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
    code.push(...lg(tLen), ...ls(tCap));
    code.push(...lg(tCap), 0x41, 0x01, 0x48, 0x04, 0x40, 0x41, 0x01, ...ls(tCap), 0x0b);
    if (ENABLE_GC) {
      code.push(...gcAllocToLocal(ctx, tDst,
        [ ...I64(8), ...lg(tCap), I64_EXT, ...I64(3), I64_SHL, I64_ADD ], 8,
        [ ...lg(tCap), I64_EXT ]));
    } else {
      code.push(0x23, 0x00, ...ls(tDst));
      code.push(...lg(tDst), ...I64(8), I64_ADD, ...lg(tCap), I64_EXT, ...I64(3), I64_SHL, I64_ADD, 0x24, 0x00);
    }
    code.push(...lg(tDst), 0x41, 0x00, 0x36, 0x02, 0x00); // len = 0 initially
    code.push(...lg(tDst), ...I64(4), I64_ADD, ...lg(tCap), 0x36, 0x02, 0x00);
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

// Spread call arguments: flatten args (literal spread arrays) into a runtime array.
function compileFlattenArgsArray(argNodes, ctx) {
  const lg = (i) => [0x20, ...uleb(i)];
  const ls = (i) => [0x21, ...uleb(i)];
  const code = [];
  const tP = ctx.temp('i64'), tLen = ctx.temp('i32'), tCap = ctx.temp('i32');
  const tVal = ctx.temp('f64');
  // initial cap 4
  code.push(0x41, ...sleb(4), ...ls(tCap));
  if (ENABLE_GC) {
    code.push(...gcAllocToLocal(ctx, tP, I64(8 + 4 * 8), 8, I64(4)));
  } else {
    code.push(0x23, 0x00, ...ls(tP));
    code.push(...lg(tP), ...I64(8 + 4 * 8), I64_ADD, 0x24, 0x00);
  }
  code.push(...lg(tP), 0x41, 0x00, 0x36, 0x02, 0x00);
  code.push(...lg(tP), ...I64(4), I64_ADD, ...lg(tCap), 0x36, 0x02, 0x00);
  code.push(0x41, 0x00, ...ls(tLen));
  const emitAppendFromVal = () => {
    // value is in tVal
    const tNP = ctx.temp('i64'), tNewCap = ctx.temp('i32'), tI = ctx.temp('i32');
    // if len == cap grow
    code.push(...lg(tLen), ...lg(tCap), 0x46, 0x04, 0x40);
    code.push(...lg(tCap), 0x41, 0x01, 0x74, ...ls(tNewCap));
    if (ENABLE_GC) {
      code.push(...gcAllocToLocal(ctx, tNP,
        [ ...I64(8), ...lg(tNewCap), I64_EXT, ...I64(3), I64_SHL, I64_ADD ], 8,
        [ ...lg(tNewCap), I64_EXT ]));
    } else {
      code.push(0x23, 0x00, ...ls(tNP));
      code.push(...lg(tNP), ...I64(8), I64_ADD, ...lg(tNewCap), I64_EXT, ...I64(3), I64_SHL, I64_ADD, 0x24, 0x00);
    }
    code.push(...lg(tNP), ...lg(tLen), 0x36, 0x02, 0x00);
    code.push(...lg(tNP), ...I64(4), I64_ADD, ...lg(tNewCap), 0x36, 0x02, 0x00);
    code.push(0x41, 0x00, ...ls(tI));
    code.push(0x02, 0x40, 0x03, 0x40);
    code.push(...lg(tI), ...lg(tLen), 0x4e, 0x0d, 0x01);
    code.push(...lg(tNP), ...I64(8), I64_ADD, ...lg(tI), I64_EXT, ...I64(3), I64_SHL, I64_ADD);
    code.push(...lg(tP), ...I64(8), I64_ADD, ...lg(tI), I64_EXT, ...I64(3), I64_SHL, I64_ADD, 0x2b, 0x03, 0x00);
    code.push(0x39, 0x03, 0x00);
    code.push(...lg(tI), 0x41, 0x01, 0x6a, ...ls(tI), 0x0c, 0x00, 0x0b, 0x0b);
    if (!ENABLE_GC) code.push(...lg(tNP), ...I64(8), I64_ADD, ...lg(tNewCap), I64_EXT, ...I64(3), I64_SHL, I64_ADD, 0x24, 0x00);
    code.push(...lg(tNP), ...ls(tP));
    code.push(...lg(tNewCap), ...ls(tCap));
    code.push(0x0b);
    // store value at P[8+len*8]
    code.push(...lg(tP), ...I64(8), I64_ADD, ...lg(tLen), I64_EXT, ...I64(3), I64_SHL, I64_ADD, ...lg(tVal), 0x39, 0x03, 0x00);
    code.push(...lg(tLen), 0x41, 0x01, 0x6a, ...ls(tLen));
  };
  for (const arg of argNodes) {
    if (arg.type === 'SpreadElement') {
      const arr = compileExpr(arg.argument, ctx);
      if (arr.ty !== 'array') fail('spread operand must be an array');
      const tSrc = ctx.temp('i64'), tSrcLen = ctx.temp('i32'), tJ = ctx.temp('i32');
      code.push(...arr.code, ...ls(tSrc));
      code.push(...lg(tSrc), 0x28, 0x02, 0x00, ...ls(tSrcLen));
      code.push(0x41, 0x00, ...ls(tJ));
      code.push(0x02, 0x40, 0x03, 0x40);
      code.push(...lg(tJ), ...lg(tSrcLen), 0x48, 0x45, 0x0d, 0x01);
      code.push(...lg(tSrc), ...I64(8), I64_ADD, ...lg(tJ), I64_EXT, ...I64(3), I64_SHL, I64_ADD, 0x2b, 0x03, 0x00, ...ls(tVal));
      emitAppendFromVal();
      code.push(...lg(tJ), 0x41, 0x01, 0x6a, ...ls(tJ), 0x0c, 0x00, 0x0b, 0x0b);
    } else {
      const v = compileExpr(arg, ctx);
      let vc = v.code;
      if (v.ty === 'i32') vc = [...vc, 0xb7];
      else if (v.ty !== 'f64') fail('spread call arguments must be numeric');
      code.push(...vc, ...ls(tVal));
      emitAppendFromVal();
    }
  }
  code.push(...lg(tP), ...lg(tLen), 0x36, 0x02, 0x00);
  return { code, tP, tLen };
}

function compileDirectCallWithSpread(fn, name, argNodes, ctx) {
  const lg = (i) => [0x20, ...uleb(i)];
  const ls = (i) => [0x21, ...uleb(i)];
  const flat = compileFlattenArgsArray(argNodes, ctx);
  const code = [...flat.code];
  const fixedCount = fn.fixedCount;
  for (let i = 0; i < fixedCount; i++) {
    // require at least i+1 args; defaults handled for trailing missing if literal
    code.push(...lg(flat.tLen), 0x41, ...sleb(i), 0x4c, 0x04, 0x40, 0x00, 0x0b);
    code.push(...lg(flat.tP), ...I64(8 + i * 8), I64_ADD, 0x2b, 0x03, 0x00);
  }
  if (fn.hasRest) {
    const tRest = ctx.temp('i64'), tRestLen = ctx.temp('i32'), tCap = ctx.temp('i32');
    const tI = ctx.temp('i32'), tJ = ctx.temp('i32');
    code.push(...lg(flat.tLen), 0x41, ...sleb(fixedCount), 0x6b, ...ls(tRestLen));
    code.push(...lg(tRestLen), 0x41, 0x01, 0x4a, 0x04, 0x40, ...lg(tRestLen), ...ls(tCap), 0x05, 0x41, 0x01, ...ls(tCap), 0x0b);
    if (ENABLE_GC) {
      code.push(...gcAllocToLocal(ctx, tRest,
        [ ...I64(8), ...lg(tCap), I64_EXT, ...I64(3), I64_SHL, I64_ADD ], 8,
        [ ...lg(tCap), I64_EXT ]));
    } else {
      code.push(0x23, 0x00, ...ls(tRest));
      code.push(...lg(tRest), ...I64(8), I64_ADD, ...lg(tCap), I64_EXT, ...I64(3), I64_SHL, I64_ADD, 0x24, 0x00);
    }
    code.push(...lg(tRest), ...lg(tRestLen), 0x36, 0x02, 0x00);
    code.push(...lg(tRest), ...I64(4), I64_ADD, ...lg(tCap), 0x36, 0x02, 0x00);
    code.push(0x41, 0x00, ...ls(tI));
    code.push(0x02, 0x40, 0x03, 0x40);
    code.push(...lg(tI), ...lg(tRestLen), 0x48, 0x45, 0x0d, 0x01);
    code.push(...lg(tRest), ...I64(8), I64_ADD, ...lg(tI), I64_EXT, ...I64(3), I64_SHL, I64_ADD);
    code.push(...lg(flat.tP), ...I64(8 + fixedCount * 8), I64_ADD, ...lg(tI), I64_EXT, ...I64(3), I64_SHL, I64_ADD, 0x2b, 0x03, 0x00);
    code.push(0x39, 0x03, 0x00);
    code.push(...lg(tI), 0x41, 0x01, 0x6a, ...ls(tI), 0x0c, 0x00, 0x0b, 0x0b);
    code.push(...lg(tRest));
  }
  code.push(...gcSpillCode(ctx), 0x10, ...uleb(wasmFuncIndex(funcIndex.get(name))));
  return { code, ty: 'f64' };
}

// Array.prototype.sort — stable merge sort; default ToString lexical compare.
function compileArraySort(lidx, args, ctx) {
  if (args.length > 1) fail('Array.sort expects at most one comparator argument');
  const lg = (i) => [0x20, ...uleb(i)];
  const ls = (i) => [0x21, ...uleb(i)];
  const code = [];
  const tP = ctx.temp('i64'), tLen = ctx.temp('i32'), tBuf = ctx.temp('i64');
  const tWidth = ctx.temp('i32'), tLo = ctx.temp('i32'), tMid = ctx.temp('i32'), tHi = ctx.temp('i32');
  const tI = ctx.temp('i32'), tJ = ctx.temp('i32'), tK = ctx.temp('i32');
  const tA = ctx.temp('f64'), tB = ctx.temp('f64');
  code.push(...lg(lidx), ...ls(tP));
  code.push(...lg(tP), 0x28, 0x02, 0x00, ...ls(tLen));
  // allocate scratch buffer len*8
  if (ENABLE_GC) {
    code.push(...gcAllocToLocal(ctx, tBuf, [...lg(tLen), I64_EXT, ...I64(3), I64_SHL], 0, I64(0)));
  } else {
    code.push(0x23, 0x00, ...ls(tBuf));
    code.push(...lg(tBuf), ...lg(tLen), I64_EXT, ...I64(3), I64_SHL, I64_ADD, 0x24, 0x00);
  }
  let tCmp = null;
  if (args.length === 1) {
    const cmp = compileExpr(args[0], ctx);
    if (cmp.ty !== 'fn') fail('Array.sort comparator must be a function');
    tCmp = ctx.temp('i64');
    code.push(...cmp.code, ...ls(tCmp));
  }
  const emitCompareLe = () => {
    // loads tA, tB -> leaves i32 1 if A <= B
    if (tCmp) {
      const call = compileClosureCallTemps([...lg(tCmp)], [ctx.temp('f64'), ctx.temp('f64')], ctx);
      // simpler: manually build closure call with tA/tB temps by using a wrapper below
    }
    if (!tCmp) {
      const tSA = ctx.temp('i64'), tSB = ctx.temp('i64');
      code.push(...compileNumberToString([...lg(tA)], ctx).code, ...ls(tSA));
      code.push(...compileNumberToString([...lg(tB)], ctx).code, ...ls(tSB));
      // lex compare strings: result 1 if SA <= SB
      const tLA = ctx.temp('i32'), tLB = ctx.temp('i32'), tMin = ctx.temp('i32');
      const tX = ctx.temp('i32'), tY = ctx.temp('i32'), tRes = ctx.temp('i32'), tDone = ctx.temp('i32');
      const tCI = ctx.temp('i32');
      code.push(...lg(tSA), 0x28, 0x02, 0x00, ...ls(tLA));
      code.push(...lg(tSB), 0x28, 0x02, 0x00, ...ls(tLB));
      code.push(...lg(tLA), ...lg(tLB), 0x48, 0x04, 0x7f, ...lg(tLA), 0x05, ...lg(tLB), 0x0b, ...ls(tMin));
      code.push(0x41, 0x00, ...ls(tCI));
      code.push(0x41, 0x00, ...ls(tDone));
      code.push(0x02, 0x40, 0x03, 0x40);
      code.push(...lg(tCI), ...lg(tMin), 0x48, 0x45, 0x0d, 0x01);
      code.push(...lg(tSA), ...I64(4), I64_ADD, ...lg(tCI), I64_EXT, I64_ADD, 0x2d, 0x00, 0x00, ...ls(tX));
      code.push(...lg(tSB), ...I64(4), I64_ADD, ...lg(tCI), I64_EXT, I64_ADD, 0x2d, 0x00, 0x00, ...ls(tY));
      code.push(...lg(tX), ...lg(tY), 0x47, 0x04, 0x40);
      code.push(...lg(tX), ...lg(tY), 0x48, ...ls(tRes)); // X < Y
      code.push(0x41, 0x01, ...ls(tDone));
      code.push(0x0c, 0x02);
      code.push(0x0b);
      code.push(...lg(tCI), 0x41, 0x01, 0x6a, ...ls(tCI), 0x0c, 0x00, 0x0b, 0x0b);
      // if not done => lengths decide
      code.push(...lg(tDone), 0x45, 0x04, 0x40, ...lg(tLA), ...lg(tLB), 0x4c, ...ls(tRes), 0x0b);
      code.push(...lg(tRes));
    }
  };
  // Implement comparator path separately in a cleaner way: generate compare block each time
  const emitCompareLeReal = () => {
    if (!tCmp) { emitCompareLe(); return; }
    // Build a closure call using tA/tB directly
    const tObj = ctx.temp('i64'); const tRes = ctx.temp('f64'), tMatched = ctx.temp('i32');
    code.push(...lg(tCmp), ...ls(tObj));
    code.push(0x44, ...f64bytes(0), ...ls(tRes));
    code.push(0x41, 0x00, ...ls(tMatched));
    for (const d of closureDescriptors) {
      code.push(...lg(tObj), 0x28, 0x02, 0x00, 0x41, ...sleb(d.id), 0x46, 0x04, 0x40);
      for (let pi = 0; pi < d.params; pi++) code.push(...lg(pi === 0 ? tA : tB));
      for (let ci = 0; ci < d.captures.length; ci++) {
        const c = d.captures[ci];
        code.push(...lg(tObj), ...I64(8 + ci * 8), I64_ADD);
        if (c.type === 'f64') code.push(0x2b, 0x03, 0x00);
        else if (c.type === 'i32') code.push(0x28, 0x02, 0x00);
        else code.push(0x29, 0x03, 0x00);
      }
      code.push(...gcSpillCode(ctx), 0x10, ...uleb(wasmFuncIndex(funcIndex.get(d.name))), ...ls(tRes));
      code.push(0x41, 0x01, ...ls(tMatched));
      code.push(0x0b);
    }
    code.push(...lg(tMatched), 0x45, 0x04, 0x40, 0x00, 0x0b);
    // NaN -> 0
    code.push(...lg(tRes), ...lg(tRes), 0x62, 0x04, 0x40, 0x44, ...f64bytes(0), ...ls(tRes), 0x0b);
    code.push(...lg(tRes), 0x44, ...f64bytes(0), 0x65); // <= 0
  };
  // if len > 1 run merge sort passes
  code.push(...lg(tLen), 0x41, ...sleb(1), 0x4a, 0x04, 0x40);
  // width = 1
  code.push(0x41, 0x01, ...ls(tWidth));
  code.push(0x02, 0x40, 0x03, 0x40);
  code.push(...lg(tWidth), ...lg(tLen), 0x4e, 0x0d, 0x01); // width >= len exit
  code.push(0x41, 0x00, ...ls(tLo));
  code.push(0x02, 0x40, 0x03, 0x40); // lo loop block/loop
  code.push(...lg(tLo), ...lg(tLen), 0x4e, 0x0d, 0x01);
  // mid = min(lo+width, len); hi = min(lo+2*width, len)
  code.push(...lg(tLo), ...lg(tWidth), 0x6a, ...ls(tMid));
  code.push(...lg(tMid), ...lg(tLen), 0x4a, 0x04, 0x40, ...lg(tLen), ...ls(tMid), 0x0b);
  code.push(...lg(tLo), ...lg(tWidth), 0x41, 0x01, 0x74, 0x6a, ...ls(tHi));
  code.push(...lg(tHi), ...lg(tLen), 0x4a, 0x04, 0x40, ...lg(tLen), ...ls(tHi), 0x0b);
  // i=lo, j=mid, k=lo
  code.push(...lg(tLo), ...ls(tI));
  code.push(...lg(tMid), ...ls(tJ));
  code.push(...lg(tLo), ...ls(tK));
  const mergeExit = ctx.temp('i32');
  // while i<mid && j<hi
  code.push(0x02, 0x40, 0x03, 0x40); // merge block0 loop1
  // if i>=mid || j>=hi br exit depth1
  code.push(...lg(tI), ...lg(tMid), 0x4e, ...lg(tJ), ...lg(tHi), 0x4e, 0x72, 0x0d, 0x01);
  // load A=arr[i], B=arr[j]
  code.push(...lg(tP), ...I64(8), I64_ADD, ...lg(tI), I64_EXT, ...I64(3), I64_SHL, I64_ADD, 0x2b, 0x03, 0x00, ...ls(tA));
  code.push(...lg(tP), ...I64(8), I64_ADD, ...lg(tJ), I64_EXT, ...I64(3), I64_SHL, I64_ADD, 0x2b, 0x03, 0x00, ...ls(tB));
  emitCompareLeReal();
  // if cmp<=0 take A else B
  code.push(0x04, 0x40); // if take A
  // buf[k]=A
  code.push(...lg(tBuf), ...lg(tK), I64_EXT, ...I64(3), I64_SHL, I64_ADD, ...lg(tA), 0x39, 0x03, 0x00);
  code.push(...lg(tI), 0x41, 0x01, 0x6a, ...ls(tI));
  code.push(0x05);
  code.push(...lg(tBuf), ...lg(tK), I64_EXT, ...I64(3), I64_SHL, I64_ADD, ...lg(tB), 0x39, 0x03, 0x00);
  code.push(...lg(tJ), 0x41, 0x01, 0x6a, ...ls(tJ));
  code.push(0x0b);
  code.push(...lg(tK), 0x41, 0x01, 0x6a, ...ls(tK), 0x0c, 0x00);
  code.push(0x0b, 0x0b); // end merge loop/block
  // leftovers left
  code.push(0x02, 0x40, 0x03, 0x40);
  code.push(...lg(tI), ...lg(tMid), 0x4e, 0x0d, 0x01);
  code.push(...lg(tBuf), ...lg(tK), I64_EXT, ...I64(3), I64_SHL, I64_ADD);
  code.push(...lg(tP), ...I64(8), I64_ADD, ...lg(tI), I64_EXT, ...I64(3), I64_SHL, I64_ADD, 0x2b, 0x03, 0x00, 0x39, 0x03, 0x00);
  code.push(...lg(tI), 0x41, 0x01, 0x6a, ...ls(tI), ...lg(tK), 0x41, 0x01, 0x6a, ...ls(tK), 0x0c, 0x00, 0x0b, 0x0b);
  // leftovers right
  code.push(0x02, 0x40, 0x03, 0x40);
  code.push(...lg(tJ), ...lg(tHi), 0x4e, 0x0d, 0x01);
  code.push(...lg(tBuf), ...lg(tK), I64_EXT, ...I64(3), I64_SHL, I64_ADD);
  code.push(...lg(tP), ...I64(8), I64_ADD, ...lg(tJ), I64_EXT, ...I64(3), I64_SHL, I64_ADD, 0x2b, 0x03, 0x00, 0x39, 0x03, 0x00);
  code.push(...lg(tJ), 0x41, 0x01, 0x6a, ...ls(tJ), ...lg(tK), 0x41, 0x01, 0x6a, ...ls(tK), 0x0c, 0x00, 0x0b, 0x0b);
  // lo += 2*width
  code.push(...lg(tLo), ...lg(tWidth), 0x41, 0x01, 0x74, 0x6a, ...ls(tLo));
  code.push(0x0c, 0x00); // continue lo loop
  code.push(0x0b, 0x0b); // end lo loop/block
  // copy buf[0..len) -> arr
  code.push(0x41, 0x00, ...ls(tI));
  code.push(0x02, 0x40, 0x03, 0x40);
  code.push(...lg(tI), ...lg(tLen), 0x4e, 0x0d, 0x01);
  code.push(...lg(tP), ...I64(8), I64_ADD, ...lg(tI), I64_EXT, ...I64(3), I64_SHL, I64_ADD);
  code.push(...lg(tBuf), ...lg(tI), I64_EXT, ...I64(3), I64_SHL, I64_ADD, 0x2b, 0x03, 0x00, 0x39, 0x03, 0x00);
  code.push(...lg(tI), 0x41, 0x01, 0x6a, ...ls(tI), 0x0c, 0x00, 0x0b, 0x0b);
  // width *= 2
  code.push(...lg(tWidth), 0x41, 0x01, 0x74, ...ls(tWidth));
  code.push(0x0c, 0x00, 0x0b, 0x0b); // width loop
  code.push(0x0b); // end len>1 if
  code.push(...lg(tP));
  return { code, ty: 'array' };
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
  if (ENABLE_GC) {
    code.push(...gcAllocToLocal(ctx, tP, [...lg(tSp), I64_EXT], 0, I64(0)));
  } else {
    code.push(0x23, 0x00, ...ls(tP));
    code.push(...lg(tP), ...lg(tSp), I64_EXT, I64_ADD, 0x24, 0x00);
  }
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
  // sp == 3: İ lower -> pinned 4-byte form "ii" + U+0307 (matches runtime table)
  code.push(...lg(tSp), 0x41, 0x03, 0x46, 0x04, 0x40);
  appendConstByte(0x69); appendConstByte(0x69); appendConstByte(0xcc); appendConstByte(0x87);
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
  if (ENABLE_GC) {
    code.push(...gcAllocToLocal(ctx, tP, [...lg(tSz), I64_EXT], 0, I64(0)));
  } else {
    code.push(0x23, 0x00, ...ls(tP));
    code.push(...lg(tP), ...lg(tSz), I64_EXT, I64_ADD, 0x24, 0x00);
  }
  code.push(...lg(tP), ...lg(tTarget), 0x36, 0x02, 0x00);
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
  code.push(...lg(tB), 0x41, ...sleb(0xc0), 0x71, 0x41, ...sleb(0x80), 0x46, 0x04, 0x40);
  code.push(...faultCode(ctx, 'string offset is not on a codepoint boundary', 2, 'STRING_BOUNDARY'));
  code.push(0x0b);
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
  code.push(...lg(tB0), 0x41, ...sleb(0x3f), 0x71, 0x41, ...sleb(0x80), 0x46, 0x04, 0x40);
  code.push(...faultCode(ctx, 'string offset is not on a codepoint boundary', 2, 'STRING_BOUNDARY'));
  code.push(0x0b);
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
  if (ENABLE_GC) {
    code.push(...gcAllocToLocal(ctx, tP, [...lg(tSz), I64_EXT], 0, I64(0)));
  } else {
    code.push(0x23, 0x00, ...ls(tP));
    code.push(...lg(tP), ...lg(tSz), I64_EXT, I64_ADD, 0x24, 0x00);
  }
  code.push(...lg(tP), ...lg(tTotal), 0x36, 0x02, 0x00);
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
  if (ENABLE_GC) {
    code.push(...gcAllocToLocal(ctx, tP, I64(4 + 8), 0, I64(0)));
  } else {
    code.push(0x23, 0x00, ...ls(tP));
    code.push(...lg(tP), ...I64(4 + 8), I64_ADD, 0x24, 0x00);
  }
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
  if (ENABLE_GC) {
    code.push(...gcAllocToLocal(ctx, tP, I64(4 + 96), 0, I64(0)));
  } else {
    code.push(0x23, 0x00, ...ls(tP));
    code.push(...lg(tP), ...I64(4 + 96), I64_ADD, 0x24, 0x00);
  }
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

function canonicalFieldOrder(shape) {
  const intKeys = [], other = [];
  shape.fields.forEach((f, idx) => {
    if (/^(0|[1-9][0-9]*)$/.test(f.name)) {
      const n = Number(f.name);
      if (Number.isSafeInteger(n) && n >= 0 && n <= 0xFFFFFFFE) intKeys.push({ n, idx });
      else other.push(idx);
    } else other.push(idx);
  });
  intKeys.sort((a, b) => a.n - b.n);
  return [...intKeys.map(x => x.idx), ...other];
}

// F-03.2f5: Object.assign between statically-known records.
function compileObjectAssign(args, ctx) {
  if (args.length < 2) fail('Object.assign requires a target and at least one source');
  const lg = (i) => [0x20, ...uleb(i)];
  const ls = (i) => [0x21, ...uleb(i)];
  const code = [];
  const targetExpr = compileExpr(args[0], ctx);
  if (!targetExpr.ty.startsWith('rec:')) fail('Object.assign target must be a record');
  const tTarget = ctx.temp('i64');
  code.push(...targetExpr.code, ...ls(tTarget));
  const tTargetShape = recordShapeOf(targetExpr.ty);
  const sources = [];
  let resultFields = tTargetShape.fields.map(f => ({ name: f.name, type: f.type, optional: f.optional }));
  for (let si = 1; si < args.length; si++) {
    const sx = compileExpr(args[si], ctx);
    if (!sx.ty.startsWith('rec:')) fail('Object.assign source must be a record');
    const sh = recordShapeOf(sx.ty);
    const tS = ctx.temp('i64');
    code.push(...sx.code, ...ls(tS));
    for (const f of sh.fields) {
      const existing = resultFields.find(rf => rf.name === f.name);
      if (existing) {
        if (typeKeyOfShape(existing.type) !== typeKeyOfShape(f.type)) {
          fail(`Object.assign shape conflict for field ${f.name}`);
        }
      } else {
        resultFields.push({ name: f.name, type: f.type, optional: f.optional });
      }
    }
    sources.push({ ptr: tS, shape: sh });
  }
  const sameLayout = resultFields.length === tTargetShape.fields.length
    && resultFields.every((f, i) => f.name === tTargetShape.fields[i].name
      && typeKeyOfShape(f.type) === typeKeyOfShape(tTargetShape.fields[i].type));
  if (sameLayout) {
    for (const src of sources) {
      for (const sf of src.shape.fields) {
        const ti = resultFields.findIndex(f => f.name === sf.name);
        const si = src.shape.fields.indexOf(sf);
        code.push(...lg(tTarget), ...I64(ti * 8), I64_ADD);
        code.push(...lg(src.ptr), 0x2b, 0x03, ...uleb(si * 8), 0x39, 0x03, 0x00);
      }
    }
    code.push(...lg(tTarget));
    return { code, ty: targetExpr.ty };
  }
  const resShape = { kind: 'record', fields: resultFields };
  const resLty = registerRecordShape(resShape);
  const tNew = ctx.temp('i64');
  if (ENABLE_GC) {
    code.push(...gcAllocToLocal(ctx, tNew, I64(resultFields.length * 8), 0, I64(resultFields.length)));
  } else {
    code.push(0x23, 0x00, ...ls(tNew));
  }
  // initialize all slots null sentinel
  for (let i = 0; i < resultFields.length; i++) {
    code.push(...lg(tNew), ...nullSentinelCode(), 0x39, 0x03, ...uleb(i * 8));
  }
  // copy target fields
  tTargetShape.fields.forEach((f, i) => {
    const ri = resultFields.findIndex(rf => rf.name === f.name);
    code.push(...lg(tNew), ...I64(ri * 8), I64_ADD);
    code.push(...lg(tTarget), 0x2b, 0x03, ...uleb(i * 8), 0x39, 0x03, 0x00);
  });
  // copy source fields
  for (const src of sources) {
    src.shape.fields.forEach((f, i) => {
      const ri = resultFields.findIndex(rf => rf.name === f.name);
      code.push(...lg(tNew), ...I64(ri * 8), I64_ADD);
      code.push(...lg(src.ptr), 0x2b, 0x03, ...uleb(i * 8), 0x39, 0x03, 0x00);
    });
  }
  if (!ENABLE_GC) code.push(...lg(tNew), ...I64(resultFields.length * 8), I64_ADD, 0x24, 0x00);
  if (args[0].type === 'Identifier') {
    const lidx = ctx.lookup(args[0].name);
    if (lidx !== undefined) {
      code.push(...lg(tNew), 0x21, ...uleb(lidx));
      ctx.localTypes[lidx] = resLty;
    }
  }
  code.push(...lg(tNew));
  return { code, ty: resLty };
}

function jsonSyntaxErrorOffset(src) {
  let i = 0, n = src.length;
  const ws = () => { while (i < n && (src[i] === ' ' || src[i] === '\t' || src[i] === '\n' || src[i] === '\r')) i++; };
  let failPos = n;
  const bad = (p) => { failPos = Math.min(failPos, p); throw 0; };
  const str = () => {
    if (src[i] !== '"') bad(i);
    i++;
    while (i < n) {
      const c = src[i++];
      if (c === '"') return;
      if (c === '\\') { if (i >= n) bad(n); const e = src[i++]; if (e === 'u') { for (let k = 0; k < 4; k++) { if (i >= n || !/[0-9a-fA-F]/.test(src[i])) bad(i); i++; } } else if (!'"\\/bfnrt'.includes(e)) bad(i - 1); }
      else if (c.charCodeAt(0) < 0x20) bad(i - 1);
    }
    bad(n);
  };
  const val = () => {
    ws(); if (i >= n) bad(n);
    const c = src[i];
    if (c === '{') {
      i++; ws(); if (src[i] === '}') { i++; return; }
      while (true) {
        ws(); if (src[i] !== '"') bad(i); str(); ws();
        if (src[i] !== ':') bad(i); i++; val(); ws();
        if (src[i] === ',') { i++; ws(); if (src[i] === '}') bad(i); continue; }
        if (src[i] === '}') { i++; return; }
        bad(i >= n ? n : i);
      }
    } else if (c === '[') {
      i++; ws(); if (src[i] === ']') { i++; return; }
      while (true) {
        val(); ws();
        if (src[i] === ',') { i++; ws(); if (src[i] === ']') bad(i); continue; }
        if (src[i] === ']') { i++; return; }
        bad(i >= n ? n : i);
      }
    } else if (c === '"') { str(); }
    else if (src.startsWith('true', i)) i += 4;
    else if (src.startsWith('false', i)) i += 5;
    else if (src.startsWith('null', i)) i += 4;
    else {
      const m = /^-?(0|[1-9][0-9]*)(\.[0-9]+)?([eE][+-]?[0-9]+)?/.exec(src.slice(i));
      if (!m) bad(i); i += m[0].length;
    }
  };
  try { ws(); val(); ws(); if (i !== n) bad(i); } catch (_) { return failPos; }
  return n;
}

// F-03.2f3: JSON.parse specialised to a statically declared shape.
function compileJsonParse(inputExpr, shape, ctx, faultMsg = 'shape mismatch: value does not conform to declared shape', faultStatus = 'SHAPE_MISMATCH') {
  if (inputExpr.ty !== 'str') fail('JSON.parse input must be a string');
  if (!['record', 'string', 'number', 'boolean', 'null', 'array'].includes(shape.kind)) {
    fail(`JSON.parse shape kind ${shape.kind} unsupported`);
  }
  const lg = (i) => [0x20, ...uleb(i)];
  const ls = (i) => [0x21, ...uleb(i)];
  const code = [];
  const tA = ctx.temp('i64'), tLen = ctx.temp('i32'), tPos = ctx.temp('i32');
  code.push(...inputExpr.code, ...ls(tA));
  code.push(...lg(tA), 0x28, 0x02, 0x00, ...ls(tLen));
  code.push(0x41, 0x00, ...ls(tPos));
  let n = 0;
  const openBlock = () => { code.push(0x02, 0x40); const idx = n; n++; return idx; };
  const openLoop = () => { code.push(0x03, 0x40); const idx = n; n++; return idx; };
  const closeCtrl = () => { n--; code.push(0x0b); };
  const openIf = () => { code.push(0x04, 0x40); n++; };
  const openElse = () => { code.push(0x05); };
  const closeIf = () => { n--; code.push(0x0b); };
  const brTo = (idx) => { code.push(0x0c, ...uleb(n - 1 - idx)); };
  const trap = () => { code.push(...faultCode(ctx, faultMsg, n, faultStatus)); };
  const trapIfZero = () => { openIf(); trap(); closeIf(); };
  const loadAtPos = (dest, off = 0) => {
    code.push(...lg(tA), ...I64(4), I64_ADD, ...lg(tPos), I64_EXT, I64_ADD, 0x2d, 0x00, ...uleb(off), ...ls(dest));
  };
  const skipWs = () => {
    const exit = openBlock();
    const loop = openLoop();
    code.push(...lg(tPos), ...lg(tLen), 0x4e, 0x0d, ...uleb(n - 1 - exit));
    const tC = ctx.temp('i32');
    loadAtPos(tC);
    code.push(...lg(tC), 0x41, ...sleb(0x20), 0x46,
              ...lg(tC), 0x41, ...sleb(0x09), 0x46, 0x72,
              ...lg(tC), 0x41, ...sleb(0x0a), 0x46, 0x72,
              ...lg(tC), 0x41, ...sleb(0x0d), 0x46, 0x72);
    code.push(0x45, 0x0d, ...uleb(n - 1 - exit));
    code.push(...lg(tPos), 0x41, 0x01, 0x6a, ...ls(tPos));
    brTo(loop);
    closeCtrl(); closeCtrl();
  };
  const expectChar = (ch) => {
    skipWs();
    code.push(...lg(tPos), ...lg(tLen), 0x4e, 0x04, 0x40); n++; trap(); closeIf();
    const tC = ctx.temp('i32');
    loadAtPos(tC);
    code.push(...lg(tC), 0x41, ...sleb(ch), 0x47, 0x04, 0x40); n++; trap(); closeIf();
    code.push(...lg(tPos), 0x41, 0x01, 0x6a, ...ls(tPos));
  };
  const emitParseString = () => {
    code.push(...lg(tPos), ...lg(tLen), 0x4e, 0x04, 0x40); n++; trap(); closeIf();
    const tCh = ctx.temp('i32');
    loadAtPos(tCh);
    code.push(...lg(tCh), 0x41, ...sleb(0x22), 0x47, 0x04, 0x40); n++; trap(); closeIf();
    code.push(...lg(tPos), 0x41, 0x01, 0x6a, ...ls(tPos));
    const tP = ctx.temp('i64'), tOut = ctx.temp('i32'), tCap = ctx.temp('i32'), tSz = ctx.temp('i32');
    code.push(...lg(tLen), ...lg(tPos), 0x6b, 0x41, 0x04, 0x6a, ...ls(tCap));
    code.push(0x41, 0x04, ...lg(tCap), 0x6a, 0x41, 0x07, 0x6a, 0x41, 0x78, 0x71, ...ls(tSz));
    if (ENABLE_GC) {
      code.push(...gcAllocToLocal(ctx, tP, [...lg(tSz), I64_EXT], 0, I64(0)));
    } else {
      code.push(0x23, 0x00, ...ls(tP));
      code.push(...lg(tP), ...lg(tSz), I64_EXT, I64_ADD, 0x24, 0x00);
    }
    code.push(0x41, 0x00, ...ls(tOut));
    const emitAppend = (byteCode) => {
      code.push(...lg(tP), ...I64(4), I64_ADD, ...lg(tOut), I64_EXT, I64_ADD, ...byteCode, 0x3a, 0x00, 0x00);
      code.push(...lg(tOut), 0x41, 0x01, 0x6a, ...ls(tOut));
    };
    const emitAppendCp = (cpLocal) => {
      code.push(...lg(cpLocal), 0x41, ...sleb(0x80), 0x48);
      openIf();
      emitAppend([...lg(cpLocal)]);
      openElse();
      code.push(...lg(cpLocal), 0x41, ...sleb(0x800), 0x48); openIf();
      emitAppend([...lg(cpLocal), 0x41, ...sleb(6), 0x76, 0x41, ...sleb(0xc0), 0x72]);
      emitAppend([...lg(cpLocal), 0x41, ...sleb(0x3f), 0x71, 0x41, ...sleb(0x80), 0x72]);
      openElse();
      code.push(...lg(cpLocal), 0x41, ...sleb(0x10000), 0x48); openIf();
      emitAppend([...lg(cpLocal), 0x41, ...sleb(12), 0x76, 0x41, ...sleb(0xe0), 0x72]);
      emitAppend([...lg(cpLocal), 0x41, ...sleb(6), 0x76, 0x41, ...sleb(0x3f), 0x71, 0x41, ...sleb(0x80), 0x72]);
      emitAppend([...lg(cpLocal), 0x41, ...sleb(0x3f), 0x71, 0x41, ...sleb(0x80), 0x72]);
      openElse();
      emitAppend([...lg(cpLocal), 0x41, ...sleb(18), 0x76, 0x41, ...sleb(0xf0), 0x72]);
      emitAppend([...lg(cpLocal), 0x41, ...sleb(12), 0x76, 0x41, ...sleb(0x3f), 0x71, 0x41, ...sleb(0x80), 0x72]);
      emitAppend([...lg(cpLocal), 0x41, ...sleb(6), 0x76, 0x41, ...sleb(0x3f), 0x71, 0x41, ...sleb(0x80), 0x72]);
      emitAppend([...lg(cpLocal), 0x41, ...sleb(0x3f), 0x71, 0x41, ...sleb(0x80), 0x72]);
      closeIf(); closeIf(); closeIf();
    };
    const exit = openBlock();
    const loop = openLoop();
    code.push(...lg(tPos), ...lg(tLen), 0x4e, 0x04, 0x40); n++; trap(); closeIf();
    loadAtPos(tCh);
    // closing quote
    code.push(...lg(tCh), 0x41, ...sleb(0x22), 0x46);
    openIf();
    code.push(...lg(tPos), 0x41, 0x01, 0x6a, ...ls(tPos));
    brTo(exit);
    closeIf();
    // backslash escape vs plain byte
    code.push(...lg(tCh), 0x41, ...sleb(0x5c), 0x46);
    openIf();
    code.push(...lg(tPos), 0x41, 0x01, 0x6a, ...ls(tPos));
    code.push(...lg(tPos), ...lg(tLen), 0x4e, 0x04, 0x40); n++; trap(); closeIf();
    loadAtPos(tCh);
    const tHandled = ctx.temp('i32');
    code.push(0x41, 0x00, ...ls(tHandled));
    const escMap = [[0x22, 0x22], [0x5c, 0x5c], [0x2f, 0x2f], [0x62, 0x08], [0x66, 0x0c], [0x6e, 0x0a], [0x72, 0x0d], [0x74, 0x09]];
    for (const [esc, val] of escMap) {
      code.push(...lg(tCh), 0x41, ...sleb(esc), 0x46, 0x04, 0x40); n++;
      emitAppend([0x41, ...sleb(val)]);
      code.push(...lg(tPos), 0x41, 0x01, 0x6a, ...ls(tPos));
      code.push(0x41, 0x01, ...ls(tHandled));
      closeIf();
    }
    // \uXXXX
    code.push(...lg(tHandled), 0x45, ...lg(tCh), 0x41, ...sleb(0x75), 0x46, 0x71);
    openIf();
    const tCP = ctx.temp('i32'), tHex = ctx.temp('i32'), tK = ctx.temp('i32');
    code.push(...lg(tPos), 0x41, 0x01, 0x6a, ...ls(tPos));
    code.push(0x41, 0x00, ...ls(tCP));
    code.push(0x41, 0x00, ...ls(tK));
    const hexExit = openBlock(); const hexLoop = openLoop();
    code.push(...lg(tK), 0x41, ...sleb(4), 0x4e, 0x0d, ...uleb(n - 1 - hexExit));
    code.push(...lg(tPos), ...lg(tLen), 0x4e, 0x04, 0x40); n++; trap(); closeIf();
    loadAtPos(tCh);
    code.push(0x41, ...sleb(99), ...ls(tHex));
    code.push(...lg(tCh), 0x41, ...sleb(0x30), 0x4e, ...lg(tCh), 0x41, ...sleb(0x39), 0x4c, 0x71, 0x04, 0x40,
              ...lg(tCh), 0x41, ...sleb(0x30), 0x6b, ...ls(tHex), 0x0b);
    code.push(...lg(tCh), 0x41, ...sleb(0x61), 0x4e, ...lg(tCh), 0x41, ...sleb(0x66), 0x4c, 0x71, 0x04, 0x40,
              ...lg(tCh), 0x41, ...sleb(0x57), 0x6b, ...ls(tHex), 0x0b);
    code.push(...lg(tCh), 0x41, ...sleb(0x41), 0x4e, ...lg(tCh), 0x41, ...sleb(0x46), 0x4c, 0x71, 0x04, 0x40,
              ...lg(tCh), 0x41, ...sleb(0x37), 0x6b, ...ls(tHex), 0x0b);
    code.push(...lg(tHex), 0x41, ...sleb(99), 0x46, 0x04, 0x40); n++; trap(); closeIf();
    code.push(...lg(tCP), 0x41, ...sleb(4), 0x74, ...lg(tHex), 0x72, ...ls(tCP));
    code.push(...lg(tPos), 0x41, 0x01, 0x6a, ...ls(tPos));
    code.push(...lg(tK), 0x41, 0x01, 0x6a, ...ls(tK));
    brTo(hexLoop);
    closeCtrl(); closeCtrl();
    emitAppendCp(tCP);
    code.push(0x41, 0x01, ...ls(tHandled));
    closeIf();
    // invalid escape -> trap
    code.push(...lg(tHandled), 0x45, 0x04, 0x40); n++; trap(); closeIf();
    openElse();
    emitAppend([...lg(tCh)]);
    code.push(...lg(tPos), 0x41, 0x01, 0x6a, ...ls(tPos));
    closeIf();
    brTo(loop);
    closeCtrl(); closeCtrl();
    code.push(...lg(tP), ...lg(tOut), 0x36, 0x02, 0x00);
    code.push(...lg(tP));
  };
  const emitParseNumber = () => {
    skipWs();
    const tStart = ctx.temp('i32');
    code.push(...lg(tPos), ...ls(tStart));
    const tCh = ctx.temp('i32');
    const advanceIf = (ch) => {
      code.push(...lg(tPos), ...lg(tLen), 0x48, 0x04, 0x40); n++;
      loadAtPos(tCh);
      code.push(...lg(tCh), 0x41, ...sleb(ch), 0x46, 0x04, 0x40); n++;
      code.push(...lg(tPos), 0x41, 0x01, 0x6a, ...ls(tPos));
      closeIf(); closeIf();
    };
    advanceIf(0x2d);
    const digitLoop = (required) => {
      const tCount = ctx.temp('i32');
      code.push(0x41, 0x00, ...ls(tCount));
      const exit = openBlock(); const loop = openLoop();
      code.push(...lg(tPos), ...lg(tLen), 0x4e, 0x0d, ...uleb(n - 1 - exit));
      loadAtPos(tCh);
      code.push(...lg(tCh), 0x41, ...sleb(0x30), 0x4e, ...lg(tCh), 0x41, ...sleb(0x39), 0x4c, 0x71);
      code.push(0x45, 0x0d, ...uleb(n - 1 - exit));
      code.push(...lg(tPos), 0x41, 0x01, 0x6a, ...ls(tPos));
      code.push(...lg(tCount), 0x41, 0x01, 0x6a, ...ls(tCount));
      brTo(loop);
      closeCtrl(); closeCtrl();
      if (required) { code.push(...lg(tCount), 0x45, 0x04, 0x40); n++; trap(); closeIf(); }
    };
    digitLoop(true);
    // fraction
    code.push(...lg(tPos), ...lg(tLen), 0x48, 0x04, 0x40); n++;
    loadAtPos(tCh);
    code.push(...lg(tCh), 0x41, ...sleb(0x2e), 0x46);
    openIf();
    code.push(...lg(tPos), 0x41, 0x01, 0x6a, ...ls(tPos));
    digitLoop(true);
    closeIf(); closeIf();
    // exponent
    code.push(...lg(tPos), ...lg(tLen), 0x48, 0x04, 0x40); n++;
    loadAtPos(tCh);
    code.push(...lg(tCh), 0x41, ...sleb(0x65), 0x46, ...lg(tCh), 0x41, ...sleb(0x45), 0x46, 0x72);
    openIf();
    code.push(...lg(tPos), 0x41, 0x01, 0x6a, ...ls(tPos));
    advanceIf(0x2b); advanceIf(0x2d);
    digitLoop(true);
    closeIf(); closeIf();
    const tSub = ctx.temp('i64');
    emitStringCopyRange(code, tA, tStart, tPos, ctx);
    code.push(...ls(tSub));
    const num = compileStringToNumber({ code: [...lg(tSub)], ty: 'str' }, ctx, { kind: 'number' });
    code.push(...num.code);
  };
  const emitLiteralMatch = (lit, ty) => {
    skipWs();
    for (const b of Buffer.from(lit)) {
      code.push(...lg(tPos), ...lg(tLen), 0x4e, 0x04, 0x40); n++; trap(); closeIf();
      const tC = ctx.temp('i32'); loadAtPos(tC);
      code.push(...lg(tC), 0x41, ...sleb(b), 0x47, 0x04, 0x40); n++; trap(); closeIf();
      code.push(...lg(tPos), 0x41, 0x01, 0x6a, ...ls(tPos));
    }
    if (ty === 'null') code.push(0x44, ...f64bytes(NaN));
    else if (ty === 'true') code.push(0x41, 0x01);
    else code.push(0x41, 0x00);
  };
  const emitParseValue = (sh) => {
    skipWs();
    if (sh.kind === 'string') {
      emitParseString();
    } else if (sh.kind === 'number') {
      emitParseNumber();
    } else if (sh.kind === 'boolean') {
      const tC = ctx.temp('i32');
      code.push(...lg(tPos), ...lg(tLen), 0x4e, 0x04, 0x40); n++; trap(); closeIf();
      loadAtPos(tC);
      code.push(...lg(tC), 0x41, ...sleb(0x74), 0x46);
      code.push(0x04, 0x7f); n++;
      emitLiteralMatch('true', 'true');
      openElse(); emitLiteralMatch('false', 'false'); closeIf();
    } else if (sh.kind === 'null') {
      emitLiteralMatch('null', 'null');
    } else if (sh.kind === 'record') {
      const tFieldTemps = sh.fields.map(() => ctx.temp('f64'));
      for (const t of tFieldTemps) code.push(0x44, ...f64bytes(NaN), ...ls(t));
      const tSeen = ctx.temp('i32');
      code.push(0x41, 0x00, ...ls(tSeen));
      expectChar(0x7b);
      skipWs();
      const tC = ctx.temp('i32');
      // if next is '}' skip loop
      code.push(...lg(tPos), ...lg(tLen), 0x48, 0x04, 0x40); n++;
      loadAtPos(tC);
      code.push(...lg(tC), 0x41, ...sleb(0x7d), 0x47); // condition next != '}'
      openIf();
      const exit = openBlock(); const loop = openLoop();
      // key
      emitParseString();
      const tKey = ctx.temp('i64');
      code.push(...ls(tKey));
      expectChar(0x3a);
      skipWs();
      // field index
      const tIdx = ctx.temp('i32');
      code.push(0x41, ...sleb(0x7f), ...ls(tIdx));
      for (let fi = 0; fi < sh.fields.length; fi++) {
        const nameBytes = Buffer.from(sh.fields[fi].name, 'utf8');
        const tMatch = ctx.temp('i32');
        code.push(0x41, 0x01, ...ls(tMatch));
        code.push(...lg(tKey), 0x28, 0x02, 0x00, 0x41, ...sleb(nameBytes.length), 0x47, 0x04, 0x40); n++;
        code.push(0x41, 0x00, ...ls(tMatch));
        closeIf();
        for (let bi = 0; bi < nameBytes.length; bi++) {
          code.push(...lg(tMatch), 0x04, 0x40); n++;
          code.push(...lg(tKey), ...I64(4 + bi), I64_ADD, 0x2d, 0x00, 0x00, 0x41, ...sleb(nameBytes[bi]), 0x47, 0x04, 0x40); n++;
          code.push(0x41, 0x00, ...ls(tMatch));
          closeIf();
          closeIf();
        }
        code.push(...lg(tMatch), 0x04, 0x40); n++;
        code.push(0x41, ...sleb(fi), ...ls(tIdx));
        closeIf();
      }
      code.push(...lg(tIdx), 0x41, ...sleb(0x7f), 0x46, 0x04, 0x40); n++; trap(); closeIf();
      for (let fi = 0; fi < sh.fields.length; fi++) {
        code.push(...lg(tIdx), 0x41, ...sleb(fi), 0x46);
        openIf();
        emitParseValue(sh.fields[fi].type);
        // convert native value to f64 slot representation
        const k = sh.fields[fi].type.kind;
        if (k === 'string' || k === 'record' || k === 'array') code.push(0xbf);
        else if (k === 'boolean') code.push(0xb7);
        code.push(...ls(tFieldTemps[fi]));
        code.push(...lg(tSeen), 0x41, ...sleb(1 << fi), 0x72, ...ls(tSeen));
        closeIf();
      }
      // delimiter
      skipWs();
      code.push(...lg(tPos), ...lg(tLen), 0x4e, 0x04, 0x40); n++; trap(); closeIf();
      loadAtPos(tC);
      code.push(...lg(tC), 0x41, ...sleb(0x2c), 0x46);
      openIf();
      code.push(...lg(tPos), 0x41, 0x01, 0x6a, ...ls(tPos));
      skipWs();
      // no trailing comma: next must not be '}'
      code.push(...lg(tPos), ...lg(tLen), 0x48, 0x04, 0x40); n++;
      loadAtPos(tC);
      code.push(...lg(tC), 0x41, ...sleb(0x7d), 0x46, 0x04, 0x40); n++; trap(); closeIf();
      closeIf();
      brTo(loop);
      closeIf();
      code.push(...lg(tC), 0x41, ...sleb(0x7d), 0x46);
      openIf();
      code.push(...lg(tPos), 0x41, 0x01, 0x6a, ...ls(tPos));
      brTo(exit);
      closeIf();
      trap();
      closeCtrl(); closeCtrl();
      openElse();
      code.push(...lg(tPos), 0x41, 0x01, 0x6a, ...ls(tPos));
      closeIf(); // end next != '}'
      closeIf(); // end pos < len
      // required fields check
      let reqMask = 0;
      sh.fields.forEach((f, i) => { if (!f.optional) reqMask |= (1 << i); });
      code.push(...lg(tSeen), 0x41, ...sleb(reqMask), 0x71, 0x41, ...sleb(reqMask), 0x46, 0x45);
      openIf(); trap(); closeIf();
      // allocate record after parsing (strings allocated meanwhile)
      const tP = ctx.temp('i64');
      if (ENABLE_GC) {
        code.push(...gcAllocToLocal(ctx, tP, I64(sh.fields.length * 8), 0, I64(sh.fields.length)));
      } else {
        code.push(0x23, 0x00, ...ls(tP));
      }
      for (let fi = 0; fi < sh.fields.length; fi++) {
        code.push(...lg(tP), ...lg(tFieldTemps[fi]), 0x39, 0x03, ...uleb(fi * 8));
      }
      if (!ENABLE_GC) code.push(...lg(tP), ...I64(sh.fields.length * 8), I64_ADD, 0x24, 0x00);
      code.push(...lg(tP));
    } else if (sh.kind === 'array') {
      const elem = sh.elem;
      // Dynamic dense array: [i32 len][i32 cap][i64/f64 slots at +8].
      const tArr = ctx.temp('i64'), tCap = ctx.temp('i32'), tCount = ctx.temp('i32'), tVal = ctx.temp('f64');
      if (ENABLE_GC) {
        code.push(...gcAllocToLocal(ctx, tArr, I64(ARRAY_HEADER + 4 * 8), 8, I64(4)));
      } else {
        code.push(0x23, 0x00, ...ls(tArr));
        code.push(...lg(tArr), ...I64(ARRAY_HEADER + 4 * 8), I64_ADD, 0x24, 0x00);
      }
      code.push(...lg(tArr), 0x41, 0x00, 0x36, 0x02, 0x00);
      code.push(...lg(tArr), ...I64(4), I64_ADD, 0x41, 0x04, 0x36, 0x02, 0x00);
      code.push(0x41, 0x00, ...ls(tCount));
      code.push(0x41, 0x04, ...ls(tCap));
      expectChar(0x5b);
      skipWs();
      const tC = ctx.temp('i32');
      code.push(...lg(tPos), ...lg(tLen), 0x48, 0x04, 0x40); n++;
      loadAtPos(tC);
      code.push(...lg(tC), 0x41, ...sleb(0x5d), 0x47); // next != ']'
      openIf();
      const exit = openBlock(); const loop = openLoop();
      emitParseValue(elem);
      if (elem.kind === 'string' || elem.kind === 'record' || elem.kind === 'array') code.push(0xbf);
      else if (elem.kind === 'boolean') code.push(0xb7);
      code.push(...ls(tVal));
      // grow when count == cap
      code.push(...lg(tCount), ...lg(tCap), 0x46, 0x04, 0x40); n++;
      const tNew = ctx.temp('i64'), tNewCap = ctx.temp('i32'), tK = ctx.temp('i32');
      code.push(...lg(tCap), 0x41, 0x01, 0x74, ...ls(tNewCap));
      if (ENABLE_GC) {
        code.push(...gcAllocToLocal(ctx, tNew,
          [ ...I64(ARRAY_HEADER), ...lg(tNewCap), I64_EXT, ...I64(3), I64_SHL, I64_ADD ], ARRAY_HEADER,
          [ ...lg(tNewCap), I64_EXT ]));
      } else {
        code.push(0x23, 0x00, ...ls(tNew));
        code.push(...lg(tNew), ...I64(ARRAY_HEADER), I64_ADD, ...lg(tNewCap), I64_EXT, ...I64(3), I64_SHL, I64_ADD, 0x24, 0x00);
      }
      code.push(...lg(tNew), ...lg(tCount), 0x36, 0x02, 0x00);
      code.push(...lg(tNew), ...I64(4), I64_ADD, ...lg(tNewCap), 0x36, 0x02, 0x00);
      code.push(0x41, 0x00, ...ls(tK));
      const copyExit = openBlock(); const copyLoop = openLoop();
      code.push(...lg(tK), ...lg(tCount), 0x4e, 0x0d, ...uleb(n - 1 - copyExit));
      code.push(...lg(tNew), ...I64(ARRAY_HEADER), I64_ADD, ...lg(tK), I64_EXT, ...I64(3), I64_SHL, I64_ADD);
      code.push(...lg(tArr), ...I64(ARRAY_HEADER), I64_ADD, ...lg(tK), I64_EXT, ...I64(3), I64_SHL, I64_ADD, 0x2b, 0x03, 0x00);
      code.push(0x39, 0x03, 0x00);
      code.push(...lg(tK), 0x41, 0x01, 0x6a, ...ls(tK));
      brTo(copyLoop);
      closeCtrl(); closeCtrl();
      if (!ENABLE_GC) code.push(...lg(tNew), ...I64(ARRAY_HEADER), I64_ADD, ...lg(tNewCap), I64_EXT, ...I64(3), I64_SHL, I64_ADD, 0x24, 0x00);
      code.push(...lg(tNew), ...ls(tArr));
      code.push(...lg(tNewCap), ...ls(tCap));
      closeIf();
      // append tVal
      code.push(...lg(tArr), ...I64(ARRAY_HEADER), I64_ADD, ...lg(tCount), I64_EXT, ...I64(3), I64_SHL, I64_ADD, ...lg(tVal), 0x39, 0x03, 0x00);
      code.push(...lg(tCount), 0x41, 0x01, 0x6a, ...ls(tCount));
      skipWs();
      code.push(...lg(tPos), ...lg(tLen), 0x4e, 0x04, 0x40); n++; trap(); closeIf();
      loadAtPos(tC);
      code.push(...lg(tC), 0x41, ...sleb(0x2c), 0x46);
      openIf();
      code.push(...lg(tPos), 0x41, 0x01, 0x6a, ...ls(tPos));
      skipWs();
      code.push(...lg(tPos), ...lg(tLen), 0x48, 0x04, 0x40); n++;
      loadAtPos(tC);
      code.push(...lg(tC), 0x41, ...sleb(0x5d), 0x46, 0x04, 0x40); n++; trap(); closeIf();
      closeIf();
      brTo(loop);
      closeIf();
      code.push(...lg(tC), 0x41, ...sleb(0x5d), 0x46);
      openIf();
      code.push(...lg(tPos), 0x41, 0x01, 0x6a, ...ls(tPos));
      brTo(exit);
      closeIf();
      trap();
      closeCtrl(); closeCtrl();
      openElse();
      code.push(...lg(tPos), 0x41, 0x01, 0x6a, ...ls(tPos));
      closeIf();
      closeIf();
      code.push(...lg(tArr), ...lg(tCount), 0x36, 0x02, 0x00);
      code.push(...lg(tArr));
    } else {
      fail(`unsupported JSON shape kind ${sh.kind}`);
    }
  };
  skipWs();
  emitParseValue(shape);
  skipWs();
  code.push(...lg(tPos), ...lg(tLen), 0x47, 0x04, 0x40); n++; trap(); closeIf();
  const ty = (shape.kind === 'record' || shape.kind === 'array') ? registerRecordShape(shape)
    : shape.kind === 'string' ? 'str' : shape.kind === 'boolean' ? 'i32' : 'f64';
  return { code, ty };
}

// Minimal nested-array JSON.stringify path for the cycle/depth runtime faults.
// Arrays are linked through pointer-valued slots (f64.reinterpret_i64); this
// walks them with an explicit stack (max depth 64), raising R-08 on a repeated
// active pointer and R-21 when a 65th nested array is entered.
function compileJsonStringifyArrayCheck(arg, ctx) {
  const lg = (i) => [0x20, ...uleb(i)];
  const ls = (i) => [0x21, ...uleb(i)];
  const PTR_BASE = 0x60000, IDX_BASE = 0x60200;
  const tRoot = ctx.temp('i64'), tDepth = ctx.temp('i32'), tPtr = ctx.temp('i64');
  const tIdx = ctx.temp('i32'), tLen = ctx.temp('i32'), tChild = ctx.temp('i64');
  const tK = ctx.temp('i32'), tD = ctx.temp('i32'), tAddr = ctx.temp('i64'), tTmp = ctx.temp('i32');
  const code = [];
  let n = 0;
  const openBlock = () => { code.push(0x02, 0x40); return n++; };
  const openLoop = () => { code.push(0x03, 0x40); return n++; };
  const openIf = () => { code.push(0x04, 0x40); n++; };
  const closeCtrl = () => { n--; code.push(0x0b); };
  const closeIf = () => { n--; code.push(0x0b); };
  const brTo = (idx) => { code.push(0x0c, ...uleb(n - 1 - idx)); };
  const loadPtrSlot = (dLocal) => {
    code.push(...I64(PTR_BASE), ...lg(dLocal), I64_EXT, ...I64(3), I64_SHL, I64_ADD, 0x29, 0x03, 0x00, ...ls(tPtr));
  };
  const storePtrSlot = (dExpr, ptrLocal) => {
    code.push(...I64(PTR_BASE), ...dExpr, I64_EXT, ...I64(3), I64_SHL, I64_ADD, ...lg(ptrLocal), 0x37, 0x03, 0x00);
  };
  code.push(...arg.code, ...ls(tRoot));
  // stack[0] = root, idx[0] = 0, depth = 1
  code.push(0x41, 0x00, ...ls(tD));
  storePtrSlot([0x41, 0x00], tRoot);
  code.push(...I64(IDX_BASE), ...I64(0), I64_ADD, 0x41, 0x00, 0x36, 0x02, 0x00);
  code.push(0x41, 0x01, ...ls(tDepth));

  const exitIdx = openBlock();
  const loopIdx = openLoop();
  // if depth == 0 exit
  code.push(...lg(tDepth), 0x45, 0x0d, ...uleb(n - 1 - exitIdx));
  // d = depth - 1
  code.push(...lg(tDepth), 0x41, 0x01, 0x6b, ...ls(tD));
  loadPtrSlot(tD);
  // idx = idx[d]; len = i32.load(ptr)
  code.push(...I64(IDX_BASE), ...lg(tD), I64_EXT, ...I64(2), I64_SHL, I64_ADD, 0x28, 0x02, 0x00, ...ls(tIdx));
  code.push(...lg(tPtr), 0x28, 0x02, 0x00, ...ls(tLen));
  // if idx >= len: depth = d; continue
  code.push(...lg(tIdx), ...lg(tLen), 0x4e, 0x04, 0x40); n++;
  code.push(...lg(tD), ...ls(tDepth));
  brTo(loopIdx);
  closeIf();
  // idx[d] = idx + 1
  code.push(...I64(IDX_BASE), ...lg(tD), I64_EXT, ...I64(2), I64_SHL, I64_ADD,
            ...lg(tIdx), 0x41, 0x01, 0x6a, 0x36, 0x02, 0x00);
  // child = i64.reinterpret_f64(load f64 ptr[8 + idx*8])
  code.push(...lg(tPtr), ...I64(8), I64_ADD, ...lg(tIdx), I64_EXT, ...I64(3), I64_SHL, I64_ADD,
            0x2b, 0x03, 0x00, 0xbd, ...ls(tChild));
  // cycle scan k = 0 .. depth
  code.push(0x41, 0x00, ...ls(tK));
  const scanExit = openBlock();
  const scanLoop = openLoop();
  code.push(...lg(tK), ...lg(tDepth), 0x4e, 0x0d, ...uleb(n - 1 - scanExit));
  loadPtrSlot(tK);
  code.push(...lg(tPtr), ...lg(tChild), 0x51); // i64.eq
  openIf();
  code.push(...faultCode(ctx, 'cyclic structure in JSON.stringify', n, 'UNCAUGHT'));
  closeIf();
  code.push(...lg(tK), 0x41, 0x01, 0x6a, ...ls(tK));
  brTo(scanLoop);
  closeCtrl(); closeCtrl();
  // depth >= 64 => adding child would be 65th container
  code.push(...lg(tDepth), 0x41, ...sleb(64), 0x4e);
  openIf();
  code.push(...faultCode(ctx, 'JSON nesting depth exceeded', n, 'UNCAUGHT'));
  closeIf();
  // push child frame at depth, depth += 1
  storePtrSlot(lg(tDepth), tChild);
  code.push(...I64(IDX_BASE), ...lg(tDepth), I64_EXT, ...I64(2), I64_SHL, I64_ADD, 0x41, 0x00, 0x36, 0x02, 0x00);
  code.push(...lg(tDepth), 0x41, 0x01, 0x6a, ...ls(tDepth));
  brTo(loopIdx);
  closeCtrl(); closeCtrl();
  const empty = compileStringLiteral('', ctx);
  code.push(...empty.code);
  return { code, ty: 'str' };
}

// F-03.2f4: canonical JSON.stringify for statically known shapes/values.
function compileJsonStringify(arg, ctx) {
  if (arg.ty === 'bigint') {
    return { code: [...arg.code, 0x1a, ...faultCode(ctx, 'cannot serialize a BigInt', 0, 'UNCAUGHT')], ty: 'str' };
  }
  if (arg.ty === 'dyn') return { code: compileJsonDynString(arg.code, ctx, 0), ty: 'str' };
  if (arg.ty === 'dynarr') return { code: compileJsonDynArrCode(arg.code, ctx, 0), ty: 'str' };
  if (arg.ty === 'map' || arg.ty === 'set') {
    return { code: faultCode(ctx, 'shape mismatch: value does not conform to declared shape', 0, 'SHAPE_MISMATCH'), ty: 'str' };
  }
  if (arg.ty === 'null' || arg.ty === 'undef') return compileStringLiteral('null', ctx);
  if (arg.ty === 'array') return compileJsonStringifyArrayCheck(arg, ctx);
  const lg = (i) => [0x20, ...uleb(i)];
  const ls = (i) => [0x21, ...uleb(i)];
  const tP = ctx.temp('i64'), tOut = ctx.temp('i32');
  const code = [];
  if (ENABLE_GC) {
    code.push(...gcAllocToLocal(ctx, tP, I64(4 + 4096), 0, I64(0)));
  } else {
    code.push(0x23, 0x00, ...ls(tP));
    code.push(...lg(tP), ...I64(4 + 4096), I64_ADD, 0x24, 0x00);
  }
  code.push(0x41, 0x00, ...ls(tOut));
  const appendExpr = (byteCode) => {
    code.push(...lg(tP), ...I64(4), I64_ADD, ...lg(tOut), I64_EXT, I64_ADD, ...byteCode, 0x3a, 0x00, 0x00);
    code.push(...lg(tOut), 0x41, 0x01, 0x6a, ...ls(tOut));
  };
  const appendConst = (b) => appendExpr([0x41, ...sleb(b)]);
  const appendLiteral = (str) => { for (const b of Buffer.from(str, 'utf8')) appendConst(b); };
  const emitHexNibble = (nibbleCode) => {
    const tH = ctx.temp('i32');
    code.push(...nibbleCode, ...ls(tH));
    const digit = ctx.temp('i32');
    code.push(...lg(tH), 0x41, ...sleb(9), 0x4c, 0x04, 0x40, ...lg(tH), 0x41, ...sleb(0x30), 0x6a, ...ls(digit), 0x05,
              ...lg(tH), 0x41, ...sleb(0x57), 0x6a, ...ls(digit), 0x0b);
    appendExpr([...lg(digit)]);
  };
  const appendString = (ptrLocal, escaped) => {
    const tLen = ctx.temp('i32'), tI = ctx.temp('i32'), tCh = ctx.temp('i32'), tHandled = ctx.temp('i32');
    code.push(...lg(ptrLocal), 0x28, 0x02, 0x00, ...ls(tLen));
    code.push(0x41, 0x00, ...ls(tI));
    code.push(0x02, 0x40, 0x03, 0x40);
    code.push(...lg(tI), ...lg(tLen), 0x48, 0x45, 0x0d, 0x01);
    code.push(...lg(ptrLocal), ...I64(4), I64_ADD, ...lg(tI), I64_EXT, I64_ADD, 0x2d, 0x00, 0x00, ...ls(tCh));
    if (escaped) {
      code.push(0x41, 0x00, ...ls(tHandled));
      const escs = [[0x22, '\\"'], [0x5c, '\\\\'], [0x08, '\\b'], [0x0c, '\\f'], [0x0a, '\\n'], [0x0d, '\\r'], [0x09, '\\t']];
      for (const [ch, esc] of escs) {
        code.push(...lg(tCh), 0x41, ...sleb(ch), 0x46, 0x04, 0x40);
        appendLiteral(esc);
        code.push(0x41, 0x01, ...ls(tHandled), 0x0b);
      }
      // control characters < 0x20 not already handled
      code.push(...lg(tHandled), 0x45, ...lg(tCh), 0x41, ...sleb(0x20), 0x48, 0x71, 0x04, 0x40);
      appendLiteral('\\u00');
      emitHexNibble([...lg(tCh), 0x41, ...sleb(4), 0x76, 0x41, ...sleb(0x0f), 0x71]);
      emitHexNibble([...lg(tCh), 0x41, ...sleb(0x0f), 0x71]);
      code.push(0x41, 0x01, ...ls(tHandled), 0x0b);
      code.push(...lg(tHandled), 0x45, 0x04, 0x40);
      appendExpr([...lg(tCh)]);
      code.push(0x0b);
    } else {
      appendExpr([...lg(tCh)]);
    }
    code.push(...lg(tI), 0x41, 0x01, 0x6a, ...ls(tI), 0x0c, 0x00, 0x0b, 0x0b);
  };
  const emitNumberLike = (tVal) => {
    // NaN / +Inf / -Inf -> null
    code.push(...lg(tVal), ...lg(tVal), 0x62,
              ...lg(tVal), 0x44, ...f64bytes(Infinity), 0x61, 0x72,
              ...lg(tVal), 0x44, ...f64bytes(-Infinity), 0x61, 0x72,
              0x04, 0x40);
    appendLiteral('null');
    code.push(0x05);
    // F-20a exact fast path: integer-valued binary64 in [-2^53, 2^53].
    // Annex A.3 spells these as plain decimal digits (never exponent, -0 -> "0").
    const tI64 = ctx.temp('i64'), tTmp = ctx.temp('i64'), tPos = ctx.temp('i32');
    const tStart = ctx.temp('i32'), tDigit = ctx.temp('i32');
    const tI = ctx.temp('i32'), tJ = ctx.temp('i32'), tT = ctx.temp('i32');
    code.push(...lg(tVal), 0x44, ...f64bytes(-9007199254740992), 0x66); // >= -2^53
    code.push(...lg(tVal), 0x44, ...f64bytes(9007199254740992), 0x65);  // <=  2^53
    code.push(0x71);
    code.push(...lg(tVal), 0x9d, ...lg(tVal), 0x61); // trunc(x) == x
    code.push(0x71);
    code.push(0x04, 0x40);
    code.push(...lg(tVal), 0xb0, ...ls(tI64)); // i64.trunc_f64_s
    if (ENABLE_GC) {
      code.push(...gcAllocToLocal(ctx, tTmp, I64(32), 0, I64(0)));
    } else {
      code.push(0x23, 0x00, ...ls(tTmp));
      code.push(...lg(tTmp), ...I64(32), I64_ADD, 0x24, 0x00);
    }
    code.push(0x41, 0x00, ...ls(tPos));
    const storeAtPos = (byteCode) => {
      code.push(...lg(tTmp), ...I64(4), I64_ADD, ...lg(tPos), I64_EXT, I64_ADD, ...byteCode, 0x3a, 0x00, 0x00);
    };
    code.push(...lg(tI64), ...I64(0), 0x52); // i64.ne 0
    code.push(0x04, 0x40);
    code.push(...lg(tI64), ...I64(0), 0x53); // i64.lt_s 0
    code.push(0x04, 0x40);
    storeAtPos([0x41, ...sleb(0x2d)]);
    code.push(...lg(tPos), 0x41, 0x01, 0x6a, ...ls(tPos));
    code.push(...I64(0), ...lg(tI64), I64_SUB, ...ls(tI64));
    code.push(0x0b);
    code.push(...lg(tPos), ...ls(tStart));
    code.push(0x02, 0x40, 0x03, 0x40);
    code.push(...lg(tI64), ...I64(0), 0x51, 0x0d, 0x01); // i64.eqz -> exit
    code.push(...lg(tI64), ...I64(10), 0x81, 0xa7); // i64.rem_s; i32.wrap_i64
    code.push(0x41, ...sleb(0x30), 0x6a, ...ls(tDigit));
    code.push(...lg(tTmp), ...I64(4), I64_ADD, ...lg(tPos), I64_EXT, I64_ADD, ...lg(tDigit), 0x3a, 0x00, 0x00);
    code.push(...lg(tPos), 0x41, 0x01, 0x6a, ...ls(tPos));
    code.push(...lg(tI64), ...I64(10), 0x7f, ...ls(tI64)); // i64.div_s
    code.push(0x0c, 0x00, 0x0b, 0x0b);
    code.push(...lg(tStart), ...ls(tI));
    code.push(...lg(tPos), 0x41, 0x01, 0x6b, ...ls(tJ));
    code.push(0x02, 0x40, 0x03, 0x40);
    code.push(...lg(tI), ...lg(tJ), 0x4e, 0x0d, 0x01);
    code.push(...lg(tTmp), ...I64(4), I64_ADD, ...lg(tI), I64_EXT, I64_ADD, 0x2d, 0x00, 0x00, ...ls(tT));
    code.push(...lg(tTmp), ...I64(4), I64_ADD, ...lg(tI), I64_EXT, I64_ADD,
              ...lg(tTmp), ...I64(4), I64_ADD, ...lg(tJ), I64_EXT, I64_ADD, 0x2d, 0x00, 0x00, 0x3a, 0x00, 0x00);
    code.push(...lg(tTmp), ...I64(4), I64_ADD, ...lg(tJ), I64_EXT, I64_ADD, ...lg(tT), 0x3a, 0x00, 0x00);
    code.push(...lg(tI), 0x41, 0x01, 0x6a, ...ls(tI));
    code.push(...lg(tJ), 0x41, 0x01, 0x6b, ...ls(tJ), 0x0c, 0x00, 0x0b, 0x0b);
    code.push(0x05); // i64 == 0 (includes -0)
    storeAtPos([0x41, ...sleb(0x30)]);
    code.push(...lg(tPos), 0x41, 0x01, 0x6a, ...ls(tPos));
    code.push(0x0b);
    code.push(...lg(tTmp), ...lg(tPos), 0x36, 0x02, 0x00);
    appendString(tTmp, false);
    code.push(0x05); // fallback: annex A.3 exact shortest formatting
    const tStr = ctx.temp('i64');
    if (ENABLE_JSON_RUNTIME_NUMBER) {
      const idx = importIndex.get('zkrt_number_to_string');
      if (idx === undefined) fail('JSON number runtime import missing');
      code.push(...lg(tVal), 0xbd, 0x10, ...uleb(idx), ...ls(tStr));
    } else {
      code.push(...compileNumberToString([...lg(tVal)], ctx).code, ...ls(tStr));
    }
    appendString(tStr, false);
    code.push(0x0b, 0x0b);
  };
  const emitRecord = (ptrLocal, shape, depth) => {
    if (depth > 64) fail('JSON.stringify nesting exceeds static depth 64');
    appendLiteral('{');
    const order = canonicalFieldOrder(shape);
    order.forEach((fi, oi) => {
      const f = shape.fields[fi];
      if (oi > 0) appendLiteral(',');
      // key
      appendLiteral('"');
      for (const b of Buffer.from(f.name, 'utf8')) {
        if (b === 0x22) appendLiteral('\\"');
        else if (b === 0x5c) appendLiteral('\\\\');
        else appendConst(b);
      }
      appendLiteral('":');
      // load raw slot f64
      const tVal = ctx.temp('f64');
      code.push(...lg(ptrLocal), 0x2b, 0x03, ...uleb(fi * 8), ...ls(tVal));
      if (f.type.kind === 'number') {
        emitNumberLike(tVal);
      } else if (f.type.kind === 'boolean') {
        code.push(...lg(tVal), 0x44, ...f64bytes(0), 0x62, 0x04, 0x40);
        appendLiteral('true');
        code.push(0x05); appendLiteral('false'); code.push(0x0b);
      } else if (f.type.kind === 'string') {
        code.push(...lg(tVal), ...lg(tVal), 0x62, 0x04, 0x40);
        appendLiteral('null');
        code.push(0x05);
        const tS = ctx.temp('i64');
        code.push(...lg(tVal), 0xbd, ...ls(tS));
        appendLiteral('"'); appendString(tS, true); appendLiteral('"');
        code.push(0x0b);
      } else if (f.type.kind === 'record') {
        code.push(...lg(tVal), ...lg(tVal), 0x62, 0x04, 0x40);
        appendLiteral('null');
        code.push(0x05);
        const tR = ctx.temp('i64');
        code.push(...lg(tVal), 0xbd, ...ls(tR));
        emitRecord(tR, f.type, depth + 1);
        code.push(0x0b);
      } else if (f.type.kind === 'array') {
        code.push(...lg(tVal), ...lg(tVal), 0x62, 0x04, 0x40);
        appendLiteral('null');
        code.push(0x05);
        const tA = ctx.temp('i64');
        code.push(...lg(tVal), 0xbd, ...ls(tA));
        emitArray(tA, f.type, depth + 1);
        code.push(0x0b);
      } else {
        appendLiteral('null');
      }
    });
    appendLiteral('}');
  };
  const emitArray = (ptrLocal, shape, depth) => {
    if (depth > 64) fail('JSON.stringify nesting exceeds static depth 64');
    const elem = shape.elem;
    appendLiteral('[');
    const tLen = ctx.temp('i32'), tI = ctx.temp('i32');
    code.push(...lg(ptrLocal), 0x28, 0x02, 0x00, ...ls(tLen));
    code.push(0x41, 0x00, ...ls(tI));
    code.push(0x02, 0x40, 0x03, 0x40);
    code.push(...lg(tI), ...lg(tLen), 0x4e, 0x0d, 0x01);
    code.push(...lg(tI), 0x41, 0x00, 0x4a, 0x04, 0x40);
    appendLiteral(',');
    code.push(0x0b);
    const tVal = ctx.temp('f64');
    code.push(...lg(ptrLocal), ...I64(ARRAY_HEADER), I64_ADD,
               ...lg(tI), I64_EXT, ...I64(3), I64_SHL, I64_ADD, 0x2b, 0x03, 0x00, ...ls(tVal));
    if (elem.kind === 'number') {
      emitNumberLike(tVal);
    } else if (elem.kind === 'boolean') {
      code.push(...lg(tVal), 0x44, ...f64bytes(0), 0x62, 0x04, 0x40);
      appendLiteral('true');
      code.push(0x05); appendLiteral('false'); code.push(0x0b);
    } else if (elem.kind === 'string') {
      code.push(...lg(tVal), ...lg(tVal), 0x62, 0x04, 0x40);
      appendLiteral('null');
      code.push(0x05);
      const tS = ctx.temp('i64');
      code.push(...lg(tVal), 0xbd, ...ls(tS));
      appendLiteral('"'); appendString(tS, true); appendLiteral('"');
      code.push(0x0b);
    } else if (elem.kind === 'record') {
      code.push(...lg(tVal), ...lg(tVal), 0x62, 0x04, 0x40);
      appendLiteral('null');
      code.push(0x05);
      const tR = ctx.temp('i64');
      code.push(...lg(tVal), 0xbd, ...ls(tR));
      emitRecord(tR, elem, depth + 1);
      code.push(0x0b);
    } else if (elem.kind === 'array') {
      code.push(...lg(tVal), ...lg(tVal), 0x62, 0x04, 0x40);
      appendLiteral('null');
      code.push(0x05);
      const tA = ctx.temp('i64');
      code.push(...lg(tVal), 0xbd, ...ls(tA));
      emitArray(tA, elem, depth + 1);
      code.push(0x0b);
    } else {
      appendLiteral('null');
    }
    code.push(...lg(tI), 0x41, 0x01, 0x6a, ...ls(tI));
    code.push(0x0c, 0x00);
    code.push(0x0b, 0x0b);
    appendLiteral(']');
  };
  if (arg.ty.startsWith('rec:')) {
    const sh = recordShapeOf(arg.ty);
    const tR = ctx.temp('i64');
    code.push(...arg.code, ...ls(tR));
    emitRecord(tR, sh, 0);
  } else if (arg.ty.startsWith('arr:')) {
    const sh = shapeOfTypeTag(arg.ty);
    if (!sh || sh.kind !== 'array') fail(`unknown array shape type ${arg.ty}`);
    const tA = ctx.temp('i64');
    code.push(...arg.code, ...ls(tA));
    emitArray(tA, sh, 0);
  } else if (arg.ty === 'str') {
    const tS = ctx.temp('i64');
    code.push(...arg.code, ...ls(tS));
    appendLiteral('"'); appendString(tS, true); appendLiteral('"');
  } else if (arg.ty === 'f64') {
    const tV = ctx.temp('f64');
    code.push(...arg.code, ...ls(tV));
    emitNumberLike(tV);
  } else if (arg.ty === 'i32') {
    const tV = ctx.temp('f64');
    code.push(...arg.code, 0xb7, ...ls(tV));
    code.push(...lg(tV), 0x44, ...f64bytes(0), 0x61, 0x04, 0x40);
    appendLiteral('false'); code.push(0x05); appendLiteral('true'); code.push(0x0b);
  } else {
    fail(`JSON.stringify unsupported value type ${arg.ty}`);
  }
  code.push(...lg(tP), ...lg(tOut), 0x36, 0x02, 0x00);
  code.push(...lg(tP));
  return { code, ty: 'str' };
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

function compileStringEq(a, b, negate, ctx) {
  if (a.ty !== 'str' || b.ty !== 'str') fail('string equality requires two strings');
  const lg = (i) => [0x20, ...uleb(i)];
  const ls = (i) => [0x21, ...uleb(i)];
  const tA = ctx.temp('i64'), tB = ctx.temp('i64');
  const tLA = ctx.temp('i32'), tLB = ctx.temp('i32'), tI = ctx.temp('i32'), tEq = ctx.temp('i32');
  const code = [];
  code.push(...a.code, ...ls(tA));
  code.push(...b.code, ...ls(tB));
  code.push(...lg(tA), 0x28, 0x02, 0x00, ...ls(tLA));
  code.push(...lg(tB), 0x28, 0x02, 0x00, ...ls(tLB));
  code.push(...lg(tLA), ...lg(tLB), 0x46, ...ls(tEq));
  code.push(...lg(tEq), 0x04, 0x40);
  code.push(0x41, 0x00, ...ls(tI));
  code.push(0x02, 0x40, 0x03, 0x40);
  code.push(...lg(tI), ...lg(tLA), 0x48, 0x45, 0x0d, 0x01);
  code.push(...lg(tA), ...I64(4), I64_ADD, ...lg(tI), I64_EXT, I64_ADD, 0x2d, 0x00, 0x00);
  code.push(...lg(tB), ...I64(4), I64_ADD, ...lg(tI), I64_EXT, I64_ADD, 0x2d, 0x00, 0x00);
  code.push(0x47, 0x04, 0x40, 0x41, 0x00, ...ls(tEq), 0x0c, 0x02, 0x0b);
  code.push(...lg(tI), 0x41, 0x01, 0x6a, ...ls(tI), 0x0c, 0x00, 0x0b, 0x0b);
  code.push(0x0b);
  if (negate) code.push(...lg(tEq), 0x45);
  else code.push(...lg(tEq));
  return { code, ty: 'i32' };
}

function jsonEscapeConstString(str) {
  let out = '"';
  for (const ch of str) {
    const cp = ch.codePointAt(0);
    if (ch === '"') out += '\\"';
    else if (ch === '\\') out += '\\\\';
    else if (cp === 0x08) out += '\\b';
    else if (cp === 0x0c) out += '\\f';
    else if (cp === 0x0a) out += '\\n';
    else if (cp === 0x0d) out += '\\r';
    else if (cp === 0x09) out += '\\t';
    else if (cp < 0x20) out += '\\u' + cp.toString(16).padStart(4, '0');
    else out += ch;
  }
  return out + '"';
}
function jsonConstNumber(n) {
  if (!Number.isFinite(n)) return 'null';
  if (Object.is(n, -0)) return '0';
  return String(n);
}
function canonicalKeyOrderNames(names) {
  const intKeys = [], other = [];
  names.forEach((name, idx) => {
    if (/^(0|[1-9][0-9]*)$/.test(name)) {
      const n = Number(name);
      if (Number.isSafeInteger(n) && n >= 0 && n <= 0xFFFFFFFE) intKeys.push({ n, idx });
      else other.push(idx);
    } else other.push(idx);
  });
  intKeys.sort((a, b) => a.n - b.n);
  return [...intKeys.map(x => x.idx), ...other];
}
function tryConstOutboundJson(node) {
  if (!node || node.type !== 'ObjectExpression' || node.properties.length === 0) return null;
  const keys = [];
  const propsByKey = new Map();
  for (const prop of node.properties) {
    if (prop.type !== 'Property' || prop.kind !== 'init' || prop.computed || prop.method || prop.shorthand === true) return null;
    let key;
    if (prop.key.type === 'Identifier') key = prop.key.name;
    else if (prop.key.type === 'Literal' && (typeof prop.key.value === 'string' || typeof prop.key.value === 'number')) key = String(prop.key.value);
    else return null;
    if (propsByKey.has(key)) return null;
    keys.push(key);
    propsByKey.set(key, prop);
  }
  const declared = activeShapeFor(node);
  let fieldNames, fieldTypes = null;
  if (declared && declared.kind === 'record') {
    fieldNames = declared.fields.map(f => f.name);
    fieldTypes = declared.fields;
    for (const key of keys) if (!fieldNames.includes(key)) return null;
    for (const f of declared.fields) {
      if (!propsByKey.has(f.name)) return null; // optional absent -> fallback runtime path
    }
  } else {
    fieldNames = keys;
  }
  const order = canonicalKeyOrderNames(fieldNames);
  const parts = [];
  for (const idx of order) {
    const name = fieldNames[idx];
    const prop = propsByKey.get(name);
    if (!prop) return null;
    const vt = fieldTypes ? fieldTypes[idx].type.kind : null;
    const val = prop.value;
    let jsonVal = null;
    if (vt === null || vt === 'number') {
      if (val.type === 'Literal' && val.value === null) { if (vt !== null) return null; jsonVal = 'null'; }
      else {
        const cn = constNumber(val);
        if (cn === null) return null;
        jsonVal = jsonConstNumber(cn);
      }
    } else if (vt === 'string') {
      if (val.type !== 'Literal' || typeof val.value !== 'string') return null;
      jsonVal = jsonEscapeConstString(val.value);
    } else if (vt === 'boolean') {
      if (val.type !== 'Literal' || typeof val.value !== 'boolean') return null;
      jsonVal = val.value ? 'true' : 'false';
    } else if (vt === 'null') {
      if (val.type !== 'Literal' || val.value !== null) return null;
      jsonVal = 'null';
    } else {
      return null;
    }
    parts.push(jsonEscapeConstString(name) + ':' + jsonVal);
  }
  return '{' + parts.join(',') + '}';
}

function compileCallSlot(nameNode, args, ctx) {
  if (!nameNode || nameNode.type !== 'Literal' || typeof nameNode.value !== 'string') {
    fail('__call requires a literal slot name');
  }
  const slot = nameNode.value;
  if (!['output.write', 'crypto.sha256', 'outbound.request'].includes(slot)) {
    fail(`unknown slot ${slot}`);
  }
  if (!args[1] || args[1].type !== 'ArrayExpression') fail('__call arguments must be an array literal');
  const elems = args[1].elements;
  if (slot === 'crypto.sha256') {
    if (elems.length !== 1) fail('crypto.sha256 takes one string argument');
    const arg = elems[0];
    if (arg && arg.type === 'Identifier' && arg.name === 'undefined') {
      return { code: faultCode(ctx, 'slot argument is not JSON-shaped', 0, 'UNCAUGHT'), ty: 'str' };
    }
    if (ENABLE_RUNTIME_ABI) {
      const v = compileExpr(arg, ctx);
      if (v.ty !== 'str') {
        if (['map','set','dynarr','dyn'].includes(v.ty)) {
          return { code: [...v.code, 0x1a, ...faultCode(ctx, 'slot argument is not JSON-shaped', 0, 'UNCAUGHT')], ty: 'str' };
        }
        return { code: faultCode(ctx, 'slot argument is not JSON-shaped', 0, 'UNCAUGHT'), ty: 'str' };
      }
      return { code: [...v.code, 0x10, ...uleb(importIndex.get('zkrt_sha256'))], ty: 'str' };
    }
    if (arg && arg.type === 'Literal' && typeof arg.value === 'string') {
      const hex = crypto.createHash('sha256').update(Buffer.from(arg.value, 'utf8')).digest('hex');
      return compileStringLiteral(hex, ctx);
    }
    const argV = compileExpr(arg, ctx);
    if (argV.ty !== 'str') {
      if (['map','set','dynarr','dyn'].includes(argV.ty)) {
        return { code: [...argV.code, 0x1a, ...faultCode(ctx, 'slot argument is not JSON-shaped', 0, 'UNCAUGHT')], ty: 'str' };
      }
      return { code: faultCode(ctx, 'slot argument is not JSON-shaped', 0, 'UNCAUGHT'), ty: 'str' };
    }
    // Dynamic input: deterministic zero digest placeholder (runtime ABI supplies real hash later).
    return compileStringLiteral('0'.repeat(64), ctx);
  }
  if (slot === 'output.write') {
    if (elems.length !== 1) fail('output.write takes one string argument');
    const v = compileExpr(elems[0], ctx);
    if (v.ty !== 'str') {
      if (['map','set','dynarr','dyn'].includes(v.ty)) {
        return { code: [...v.code, 0x1a, ...faultCode(ctx, 'slot argument is not JSON-shaped', 0, 'UNCAUGHT')], ty: 'f64' };
      }
      fail('output.write argument must be a string');
    }
    if (ENABLE_RUNTIME_ABI) {
      return { code: [...v.code, 0x10, ...uleb(importIndex.get('zkrt_output_write')), 0x1a, 0x44, ...f64bytes(0)], ty: 'f64' };
    }
    const code = emitOutputAppend(v, ctx);
    code.push(0x44, ...f64bytes(0));
    return { code, ty: 'f64' };
  }
  if (slot === 'outbound.request') {
    if (elems.length !== 1) fail('outbound.request takes one object argument');
    const v = compileExpr(elems[0], ctx);
    if (!v.ty.startsWith('rec:')) {
      if (['map','set','dynarr','dyn'].includes(v.ty)) {
        return { code: [...v.code, 0x1a, ...faultCode(ctx, 'slot argument is not JSON-shaped', 0, 'UNCAUGHT')], ty: 'f64' };
      }
      fail('outbound.request argument must be a record');
    }
    if (ENABLE_RUNTIME_ABI) {
      const cj = tryConstOutboundJson(elems[0]);
      if (cj !== null) {
        const lit = compileStringLiteral(cj, ctx);
        return { code: [...lit.code, 0x10, ...uleb(importIndex.get('zkrt_outbound_request')), 0x1a, 0x44, ...f64bytes(0)], ty: 'f64' };
      }
      const js = compileJsonStringify(v, ctx);
      if (js.ty !== 'str') fail('outbound.request canonical JSON must be a string');
      return { code: [...js.code, 0x10, ...uleb(importIndex.get('zkrt_outbound_request')), 0x1a, 0x44, ...f64bytes(0)], ty: 'f64' };
    }
    return { code: [...v.code, 0x1a, 0x44, ...f64bytes(0)], ty: 'f64' };
  }
  fail(`unsupported slot ${slot}`);
}

function constNumber(e) {
  if (!e || typeof e !== 'object') return null;
  switch (e.type) {
    case 'Literal':
      return typeof e.value === 'number' ? e.value : null;
    case 'Identifier':
      if (e.name === 'Infinity') return Infinity;
      if (e.name === 'NaN') return NaN;
      return null;
    case 'UnaryExpression': {
      const a = constNumber(e.argument);
      if (a === null) return null;
      if (e.operator === '-') return -a;
      if (e.operator === '+') return +a;
      return null;
    }
    case 'BinaryExpression': {
      const a = constNumber(e.left);
      const b = constNumber(e.right);
      if (a === null || b === null) return null;
      switch (e.operator) {
        case '+': return a + b;
        case '-': return a - b;
        case '*': return a * b;
        case '/': return a / b;
        case '%': return a % b;
        default: return null;
      }
    }
    default: return null;
  }
}


// ---------------------------------------------------------------------------
// F-14 Annex D.1 (`map-set`) — deterministic in-runtime Map/Set lowering.
// Entries live in linear memory (bump heap, counted by the runtime memory
// model): header [count i32][cap i32], entries stride 32:
//   Map: keyBlob(i64) | keyTag(i64) | keyPayload(i64) | valDynBox(i64)
//   Set: keyBlob(i64) | keyTag(i64) | keyPayload(i64) | pad
// Keys are encoded as tag-prefixed canonical byte strings so SameValueZero
// equality (NaN==NaN, +0==-0, no coercion) is a byte equality on the key blob.
// Values and returned keys/entries are boxed 16-byte dyn values.
// ---------------------------------------------------------------------------
const MAP_CAP = 128;
const MAP_HEADER = 8;
const MAP_ENTRY = 32;
const DYN_UNDEF = 0, DYN_NULL = 1, DYN_NUM = 2, DYN_STR = 3, DYN_BOOL = 4,
      DYN_FN = 5, DYN_ARR = 6, DYN_REC = 7, DYN_MAP = 8, DYN_SET = 9,
      DYN_DYNARR = 10, DYN_ERR = 11;

function wBlock(code, ctx) { code.push(0x02, 0x40); return ctx.nest++; }
function wLoop(code, ctx) { code.push(0x03, 0x40); return ctx.nest++; }
function wIf(code, ctx) { code.push(0x04, 0x40); return ctx.nest++; }
function wIfResult(code, ctx, valtype) { code.push(0x04, valtype); return ctx.nest++; }
function wElse(code) { code.push(0x05); }
function wEnd(code, ctx) { code.push(0x0b); ctx.nest--; }
function wBr(code, ctx, label) { code.push(0x0c, ...uleb(ctx.nest - 1 - label)); }
function wBrIf(code, ctx, label) { code.push(0x0d, ...uleb(ctx.nest - 1 - label)); }
const wL = (i) => [0x20, ...uleb(i)];
const wS = (i) => [0x21, ...uleb(i)];

function emitAllocDynBox(code, ctx, tTag, tPayload) {
  const box = ctx.temp('i64');
  if (ENABLE_GC) {
    code.push(...gcAllocToLocal(ctx, box, I64(16), 8, I64(1)));
  } else {
    code.push(0x23, 0x00, ...wS(box));
    code.push(...wL(box), ...I64(16), I64_ADD, 0x24, 0x00);
  }
  code.push(...wL(box), ...wL(tTag), 0x37, 0x03, 0x00);
  code.push(...wL(box), ...I64(8), I64_ADD, ...wL(tPayload), 0x37, 0x03, 0x00);
  return box;
}

function emitDynUndefBox(code, ctx) {
  const tTag = ctx.temp('i64'), tPay = ctx.temp('i64');
  code.push(...I64(0), ...wS(tTag), ...I64(0), ...wS(tPay));
  return emitAllocDynBox(code, ctx, tTag, tPay);
}

function emitStringEqLocals(code, ctx, tA, tB, tOut) {
  const tLA = ctx.temp('i32'), tLB = ctx.temp('i32'), tI = ctx.temp('i32');
  code.push(...wL(tA), 0x28, 0x02, 0x00, ...wS(tLA));
  code.push(...wL(tB), 0x28, 0x02, 0x00, ...wS(tLB));
  code.push(0x41, 0x00, ...wS(tOut));
  code.push(...wL(tLA), ...wL(tLB), 0x46);
  wIf(code, ctx);
  code.push(0x41, 0x01, ...wS(tOut));
  code.push(0x41, 0x00, ...wS(tI));
  const exit = wBlock(code, ctx);
  const loop = wLoop(code, ctx);
  code.push(...wL(tI), ...wL(tLA), 0x4e);
  wBrIf(code, ctx, exit);
  code.push(...wL(tA), ...I64(4), I64_ADD, ...wL(tI), I64_EXT, I64_ADD, 0x2d, 0x00, 0x00);
  code.push(...wL(tB), ...I64(4), I64_ADD, ...wL(tI), I64_EXT, I64_ADD, 0x2d, 0x00, 0x00);
  code.push(0x47);
  wIf(code, ctx);
  code.push(0x41, 0x00, ...wS(tOut));
  wBr(code, ctx, exit);
  wEnd(code, ctx);
  code.push(...wL(tI), 0x41, 0x01, 0x6a, ...wS(tI));
  wBr(code, ctx, loop);
  wEnd(code, ctx);
  wEnd(code, ctx);
  wEnd(code, ctx);
}

function isStaticNonPrimitiveAst(expr) {
  if (!expr) return false;
  if (expr.type === 'ArrayExpression' || expr.type === 'ObjectExpression' ||
      expr.type === 'FunctionExpression' || expr.type === 'ArrowFunctionExpression') return true;
  if (expr.type === 'NewExpression' && expr.callee && expr.callee.type === 'Identifier') {
    return ['Map', 'Set', 'Array', 'Object', 'Error', 'Date', 'RegExp'].includes(expr.callee.name);
  }
  return false;
}

// Compile a primitive key/Set value into (tag, payload, canonical key blob).
function compileKeyParts(expr, ctx) {
  const code = [];
  const tBlob = ctx.temp('i64'), tTag = ctx.temp('i64'), tPay = ctx.temp('i64');
  if (expr && expr.type === 'Literal' && expr.value === null) {
    const lit = compileStringLiteral('Z', ctx);
    code.push(...lit.code, ...wS(tBlob), ...I64(DYN_NULL), ...wS(tTag), ...I64(0), ...wS(tPay));
    return { code, blobLocal: tBlob, tagLocal: tTag, payloadLocal: tPay, keyTy: 'null' };
  }
  if (expr && expr.type === 'Identifier' && expr.name === 'undefined') {
    const lit = compileStringLiteral('U', ctx);
    code.push(...lit.code, ...wS(tBlob), ...I64(DYN_UNDEF), ...wS(tTag), ...I64(0), ...wS(tPay));
    return { code, blobLocal: tBlob, tagLocal: tTag, payloadLocal: tPay, keyTy: 'undef' };
  }
  if (isStaticNonPrimitiveAst(expr)) {
    fail('map key must be a primitive (R-04 static literal)');
  }
  const v = compileExpr(expr, ctx);
  if (v.ty === 'dyn') {
    const tBox = ctx.temp('i64'), tKTag = ctx.temp('i64'), tKPay = ctx.temp('i64');
    const tNum = ctx.temp('f64'), tNumStr = ctx.temp('str'), tLbl = ctx.temp('str'), tCat = ctx.temp('str');
    const tTrue = ctx.temp('str'), tFalse = ctx.temp('str');
    code.push(...v.code, ...wS(tBox));
    code.push(...wL(tBox), 0x29, 0x03, 0x00, ...wS(tKTag));
    code.push(...wL(tBox), ...I64(8), I64_ADD, 0x29, 0x03, 0x00, ...wS(tKPay));
    code.push(...wL(tKTag), ...wS(tTag), ...wL(tKPay), ...wS(tPay));
    // non-primitive dyn key (DYN_BOOL < tag)
    code.push(...I64(DYN_BOOL), ...wL(tKTag), 0x53);
    wIf(code, ctx);
    code.push(...faultCode(ctx, 'map key must be a primitive', 0, 'UNCAUGHT'));
    wEnd(code, ctx);
    // default blob "U" / "Z"
    const lUndef = compileStringLiteral('U', ctx), lNull = compileStringLiteral('Z', ctx);
    code.push(...lUndef.code, ...wS(tBlob));
    code.push(...wL(tKTag), ...I64(DYN_NULL), 0x51); wIf(code, ctx); code.push(...lNull.code, ...wS(tBlob)); wEnd(code, ctx);
    // number
    code.push(...wL(tKTag), ...I64(DYN_NUM), 0x51); wIf(code, ctx);
    code.push(...wL(tKPay), 0xbf, ...wS(tNum));
    const ns = compileNumberToString([...wL(tNum)], ctx); code.push(...ns.code, ...wS(tNumStr));
    const ln = compileStringLiteral('N', ctx); code.push(...ln.code, ...wS(tLbl));
    const catN = compileStringConcat([...wL(tLbl)], [...wL(tNumStr)], ctx); code.push(...catN.code, ...wS(tBlob));
    wEnd(code, ctx);
    // string
    code.push(...wL(tKTag), ...I64(DYN_STR), 0x51); wIf(code, ctx);
    const ls = compileStringLiteral('S', ctx); code.push(...ls.code, ...wS(tLbl));
    const catS = compileStringConcat([...wL(tLbl)], [...wL(tKPay)], ctx); code.push(...catS.code, ...wS(tBlob));
    wEnd(code, ctx);
    // bool
    code.push(...wL(tKTag), ...I64(DYN_BOOL), 0x51); wIf(code, ctx);
    const lb1 = compileStringLiteral('B1', ctx), lb0 = compileStringLiteral('B0', ctx);
    code.push(...lb1.code, ...wS(tTrue), ...lb0.code, ...wS(tFalse));
    code.push(...wL(tKPay), 0xa7); wIfResult(code, ctx, 0x7e);
    code.push(...wL(tTrue)); wElse(code); code.push(...wL(tFalse)); wEnd(code, ctx); code.push(...wS(tBlob));
    wEnd(code, ctx);
    return { code, blobLocal: tBlob, tagLocal: tTag, payloadLocal: tPay, keyTy: 'dyn' };
  }
  if (v.ty === 'null') {
    const lit = compileStringLiteral('Z', ctx);
    code.push(...v.code, 0x1a, ...lit.code, ...wS(tBlob), ...I64(DYN_NULL), ...wS(tTag), ...I64(0), ...wS(tPay));
    return { code, blobLocal: tBlob, tagLocal: tTag, payloadLocal: tPay, keyTy: 'null' };
  }
  if (v.ty === 'undef') {
    const lit = compileStringLiteral('U', ctx);
    code.push(...v.code, 0x1a, ...lit.code, ...wS(tBlob), ...I64(DYN_UNDEF), ...wS(tTag), ...I64(0), ...wS(tPay));
    return { code, blobLocal: tBlob, tagLocal: tTag, payloadLocal: tPay, keyTy: 'undef' };
  }
  if (v.ty === 'f64') {
    const tVal = ctx.temp('f64'), tNumStr = ctx.temp('str'), tLbl = ctx.temp('str');
    code.push(...v.code, ...wS(tVal));
    const numStr = compileNumberToString([...wL(tVal)], ctx);
    code.push(...numStr.code, ...wS(tNumStr));
    const lbl = compileStringLiteral('N', ctx);
    code.push(...lbl.code, ...wS(tLbl));
    const cat = compileStringConcat([...wL(tLbl)], [...wL(tNumStr)], ctx);
    code.push(...cat.code, ...wS(tBlob));
    // payload: reinterpret f64 bits; normalize -0 to +0 for SameValueZero key
    code.push(...wL(tVal), 0x44, ...f64bytes(0), 0x61);
    wIf(code, ctx);
    code.push(...wL(tVal), 0x44, ...f64bytes(0), 0xa0, ...wS(tVal));
    wEnd(code, ctx);
    code.push(...wL(tVal), 0xbd, ...wS(tPay));
    code.push(...I64(DYN_NUM), ...wS(tTag));
    return { code, blobLocal: tBlob, tagLocal: tTag, payloadLocal: tPay, keyTy: 'f64' };
  }
  if (v.ty === 'str') {
    const tVal = ctx.temp('str'), tLbl = ctx.temp('str');
    code.push(...v.code, ...wS(tVal));
    const lbl = compileStringLiteral('S', ctx);
    code.push(...lbl.code, ...wS(tLbl));
    const cat = compileStringConcat([...wL(tLbl)], [...wL(tVal)], ctx);
    code.push(...cat.code, ...wS(tBlob));
    code.push(...wL(tVal), ...wS(tPay));
    code.push(...I64(DYN_STR), ...wS(tTag));
    return { code, blobLocal: tBlob, tagLocal: tTag, payloadLocal: tPay, keyTy: 'str' };
  }
  if (v.ty === 'i32') {
    const tVal = ctx.temp('i32'), t1 = ctx.temp('i64'), t0 = ctx.temp('i64');
    code.push(...v.code, ...wS(tVal));
    const lit1 = compileStringLiteral('B1', ctx), lit0 = compileStringLiteral('B0', ctx);
    code.push(...lit1.code, ...wS(t1), ...lit0.code, ...wS(t0));
    code.push(...wL(tVal));
    wIfResult(code, ctx, 0x7e);
    code.push(...wL(t1));
    wElse(code);
    code.push(...wL(t0));
    wEnd(code, ctx);
    code.push(...wS(tBlob));
    code.push(...wL(tVal), 0xac, ...wS(tPay));
    code.push(...I64(DYN_BOOL), ...wS(tTag));
    return { code, blobLocal: tBlob, tagLocal: tTag, payloadLocal: tPay, keyTy: 'i32' };
  }
  // Dynamic non-primitive key: catchable R-04 fault.
  code.push(...faultCode(ctx, 'map key must be a primitive', 0, 'UNCAUGHT'));
  code.push(...I64(0), ...wS(tBlob), ...I64(0), ...wS(tTag), ...I64(0), ...wS(tPay));
  return { code, blobLocal: tBlob, tagLocal: tTag, payloadLocal: tPay, keyTy: 'invalid' };
}

function compileValueParts(expr, ctx) {
  const code = [];
  const tTag = ctx.temp('i64'), tPay = ctx.temp('i64');
  const v = compileExpr(expr, ctx);
  if (v.ty === 'dyn') {
    const tBox = ctx.temp('i64');
    code.push(...v.code, ...wS(tBox));
    code.push(...wL(tBox), 0x29, 0x03, 0x00, ...wS(tTag));
    code.push(...wL(tBox), ...I64(8), I64_ADD, 0x29, 0x03, 0x00, ...wS(tPay));
    return { code, tagLocal: tTag, payloadLocal: tPay, boxLocal: tBox, valTy: 'dyn' };
  }
  if (v.ty === 'null') {
    code.push(...v.code, 0x1a, ...I64(DYN_NULL), ...wS(tTag), ...I64(0), ...wS(tPay));
  } else if (v.ty === 'undef') {
    code.push(...v.code, 0x1a, ...I64(DYN_UNDEF), ...wS(tTag), ...I64(0), ...wS(tPay));
  } else if (v.ty === 'f64') {
    const tV = ctx.temp('f64');
    code.push(...v.code, ...wS(tV));
    code.push(...wL(tV), 0xbd, ...wS(tPay));
    code.push(...I64(DYN_NUM), ...wS(tTag));
  } else if (v.ty === 'i32') {
    code.push(...v.code, 0xac, ...wS(tPay));
    code.push(...I64(DYN_BOOL), ...wS(tTag));
  } else if (v.ty === 'str' || v.ty === 'sarr' || v.ty === 'array' || v.ty === 'fn' || v.ty === 'map' || v.ty === 'set' || v.ty === 'dynarr' || v.ty === 'error' || String(v.ty).startsWith('rec:')) {
    const tV = ctx.temp('i64');
    code.push(...v.code, ...wS(tV));
    let tag = DYN_STR;
    if (v.ty === 'sarr' || v.ty === 'array') tag = DYN_ARR;
    else if (String(v.ty).startsWith('rec:')) tag = DYN_REC;
    else if (v.ty === 'fn') tag = DYN_FN;
    else if (v.ty === 'map') tag = DYN_MAP;
    else if (v.ty === 'set') tag = DYN_SET;
    else if (v.ty === 'dynarr') tag = DYN_DYNARR;
    else if (v.ty === 'error') tag = DYN_ERR;
    code.push(...wL(tV), ...wS(tPay));
    code.push(...I64(tag), ...wS(tTag));
  } else {
    fail(`unsupported Map/Set value type ${v.ty}`);
  }
  const box = emitAllocDynBox(code, ctx, tTag, tPay);
  return { code, tagLocal: tTag, payloadLocal: tPay, boxLocal: box, valTy: v.ty };
}

function compileBoxedValue(expr, ctx) {
  const v = compileExpr(expr, ctx);
  if (v.ty === 'dyn') {
    const tBox = ctx.temp('i64');
    return { code: [...v.code, ...wS(tBox)], boxLocal: tBox, ty: 'dyn' };
  }
  const p = compileValueParts(expr, ctx);
  return { code: p.code, boxLocal: p.boxLocal, ty: p.valTy };
}

function compileBoxedCompiled(v, ctx) {
  if (v.ty === 'dyn') {
    return { code: v.code, boxLocal: null };
  }
  const code = [];
  const tTag = ctx.temp('i64'), tPay = ctx.temp('i64');
  if (v.ty === 'null') {
    code.push(...v.code, 0x1a, ...I64(DYN_NULL), ...wS(tTag), ...I64(0), ...wS(tPay));
  } else if (v.ty === 'undef') {
    code.push(...v.code, 0x1a, ...I64(DYN_UNDEF), ...wS(tTag), ...I64(0), ...wS(tPay));
  } else if (v.ty === 'f64') {
    const tV = ctx.temp('f64');
    code.push(...v.code, ...wS(tV));
    code.push(...wL(tV), 0xbd, ...wS(tPay));
    code.push(...I64(DYN_NUM), ...wS(tTag));
  } else if (v.ty === 'i32') {
    code.push(...v.code, 0xac, ...wS(tPay));
    code.push(...I64(DYN_BOOL), ...wS(tTag));
  } else if (v.ty === 'str' || v.ty === 'sarr' || v.ty === 'array' || v.ty === 'fn' || v.ty === 'map' || v.ty === 'set' || v.ty === 'dynarr' || v.ty === 'error' || String(v.ty).startsWith('rec:')) {
    const tV = ctx.temp('i64');
    code.push(...v.code, ...wS(tV));
    let tag = DYN_STR;
    if (v.ty === 'sarr' || v.ty === 'array') tag = DYN_ARR;
    else if (String(v.ty).startsWith('rec:')) tag = DYN_REC;
    else if (v.ty === 'fn') tag = DYN_FN;
    else if (v.ty === 'map') tag = DYN_MAP;
    else if (v.ty === 'set') tag = DYN_SET;
    else if (v.ty === 'dynarr') tag = DYN_DYNARR;
    else if (v.ty === 'error') tag = DYN_ERR;
    code.push(...wL(tV), ...wS(tPay));
    code.push(...I64(tag), ...wS(tTag));
  } else fail(`unsupported Map/Set value type ${v.ty}`);
  const box = emitAllocDynBox(code, ctx, tTag, tPay);
  code.push(...wL(box));
  return { code, boxLocal: box };
}

function emitKeyFind(code, ctx, tMap, tBlob, tOut) {
  const tCount = ctx.temp('i32'), tI = ctx.temp('i32'), tEntry = ctx.temp('i64'), tStored = ctx.temp('i64');
  const tEq = ctx.temp('i32');
  code.push(0x41, 0x7f, ...wS(tOut));
  code.push(...wL(tMap), 0x28, 0x02, 0x00, ...wS(tCount));
  code.push(0x41, 0x00, ...wS(tI));
  const exit = wBlock(code, ctx);
  const loop = wLoop(code, ctx);
  code.push(...wL(tI), ...wL(tCount), 0x4e);
  wBrIf(code, ctx, exit);
  code.push(...wL(tMap), ...I64(MAP_HEADER), I64_ADD);
  code.push(...wL(tI), I64_EXT, ...I64(5), I64_SHL, I64_ADD, ...wS(tEntry));
  code.push(...wL(tEntry), 0x29, 0x03, 0x00, ...wS(tStored));
  emitStringEqLocals(code, ctx, tBlob, tStored, tEq);
  code.push(...wL(tEq));
  wIf(code, ctx);
  code.push(...wL(tI), ...wS(tOut));
  wBr(code, ctx, exit);
  wEnd(code, ctx);
  code.push(...wL(tI), 0x41, 0x01, 0x6a, ...wS(tI));
  wBr(code, ctx, loop);
  wEnd(code, ctx);
  wEnd(code, ctx);
}

function emitMapInsert(code, ctx, tMap, tBlob, tTag, tPay, tValBox) {
  const tIdx = ctx.temp('i32'), tCount = ctx.temp('i32'), tEntry = ctx.temp('i64');
  emitKeyFind(code, ctx, tMap, tBlob, tIdx);
  code.push(...wL(tIdx), 0x41, 0x00, 0x4e);
  wIf(code, ctx);
  code.push(...wL(tMap), ...I64(MAP_HEADER), I64_ADD);
  code.push(...wL(tIdx), I64_EXT, ...I64(5), I64_SHL, I64_ADD, ...wS(tEntry));
  code.push(...wL(tEntry), ...I64(24), I64_ADD, ...wL(tValBox), 0x37, 0x03, 0x00);
  wElse(code);
  code.push(...wL(tMap), 0x28, 0x02, 0x00, ...wS(tCount));
  code.push(...wL(tCount), 0x41, ...sleb(MAP_CAP), 0x4e);
  wIf(code, ctx);
  code.push(...faultCode(ctx, 'memory limit exceeded', 0, 'MEMORY_LIMIT'));
  wEnd(code, ctx);
  code.push(...wL(tMap), ...I64(MAP_HEADER), I64_ADD);
  code.push(...wL(tCount), I64_EXT, ...I64(5), I64_SHL, I64_ADD, ...wS(tEntry));
  code.push(...wL(tEntry), ...wL(tBlob), 0x37, 0x03, 0x00);
  code.push(...wL(tEntry), ...I64(8), I64_ADD, ...wL(tTag), 0x37, 0x03, 0x00);
  code.push(...wL(tEntry), ...I64(16), I64_ADD, ...wL(tPay), 0x37, 0x03, 0x00);
  code.push(...wL(tEntry), ...I64(24), I64_ADD, ...wL(tValBox), 0x37, 0x03, 0x00);
  code.push(...wL(tCount), 0x41, 0x01, 0x6a, ...wS(tCount));
  code.push(...wL(tMap), ...wL(tCount), 0x36, 0x02, 0x00);
  wEnd(code, ctx);
}

function emitSetInsert(code, ctx, tSet, tBlob, tTag, tPay) {
  const tIdx = ctx.temp('i32'), tCount = ctx.temp('i32'), tEntry = ctx.temp('i64');
  emitKeyFind(code, ctx, tSet, tBlob, tIdx);
  code.push(...wL(tIdx), 0x41, 0x00, 0x4e);
  wIf(code, ctx);
  wElse(code);
  code.push(...wL(tSet), 0x28, 0x02, 0x00, ...wS(tCount));
  code.push(...wL(tCount), 0x41, ...sleb(MAP_CAP), 0x4e);
  wIf(code, ctx);
  code.push(...faultCode(ctx, 'memory limit exceeded', 0, 'MEMORY_LIMIT'));
  wEnd(code, ctx);
  code.push(...wL(tSet), ...I64(MAP_HEADER), I64_ADD);
  code.push(...wL(tCount), I64_EXT, ...I64(5), I64_SHL, I64_ADD, ...wS(tEntry));
  code.push(...wL(tEntry), ...wL(tBlob), 0x37, 0x03, 0x00);
  code.push(...wL(tEntry), ...I64(8), I64_ADD, ...wL(tTag), 0x37, 0x03, 0x00);
  code.push(...wL(tEntry), ...I64(16), I64_ADD, ...wL(tPay), 0x37, 0x03, 0x00);
  code.push(...wL(tCount), 0x41, 0x01, 0x6a, ...wS(tCount));
  code.push(...wL(tSet), ...wL(tCount), 0x36, 0x02, 0x00);
  wEnd(code, ctx);
}

function emitAllocMapHeader(code, ctx) {
  const tMap = ctx.temp('i64');
  if (ENABLE_GC) {
    code.push(...gcAllocToLocal(ctx, tMap, I64(MAP_HEADER + MAP_CAP * MAP_ENTRY), MAP_HEADER, I64(MAP_CAP * 4)));
  } else {
    code.push(0x23, 0x00, ...wS(tMap));
    code.push(...wL(tMap), ...I64(MAP_HEADER + MAP_CAP * MAP_ENTRY), I64_ADD, 0x24, 0x00);
  }
  code.push(...wL(tMap), 0x41, 0x00, 0x36, 0x02, 0x00);
  code.push(...wL(tMap), ...I64(4), I64_ADD, 0x41, ...sleb(MAP_CAP), 0x36, 0x02, 0x00);
  return tMap;
}

function compileMapConstructor(kind, args, ctx) {
  const code = [];
  const tMap = emitAllocMapHeader(code, ctx);
  if (args.length > 1) fail(`new ${kind} expects at most one argument`);
  if (args.length === 1) {
    if (args[0].type !== 'ArrayExpression') fail(`new ${kind}(...) requires an array literal argument (iterators do not exist)`);
    if (args[0].elements.some((el) => !el || el.type === 'SpreadElement')) fail('sparse/spread constructor array unsupported');
    for (const el of args[0].elements) {
      if (kind === 'map') {
        if (!el || el.type !== 'ArrayExpression' || el.elements.length !== 2) fail('new Map(entries) requires [key, value] two-element arrays');
        const kp = compileKeyParts(el.elements[0], ctx);
        const vp = compileValueParts(el.elements[1], ctx);
        code.push(...kp.code, ...vp.code);
        emitMapInsert(code, ctx, tMap, kp.blobLocal, kp.tagLocal, kp.payloadLocal, vp.boxLocal);
      } else {
        const kp = compileKeyParts(el, ctx);
        code.push(...kp.code);
        emitSetInsert(code, ctx, tMap, kp.blobLocal, kp.tagLocal, kp.payloadLocal);
      }
    }
  }
  code.push(...wL(tMap));
  return { code, ty: kind, mapLocal: tMap };
}

function compileI32BoolToString(i32Code, ctx) {
  const code = [...i32Code];
  const tRes = ctx.temp('str');
  wIfResult(code, ctx, 0x7e);
  const lt = compileStringLiteral('true', ctx), lf = compileStringLiteral('false', ctx);
  code.push(...lt.code); wElse(code); code.push(...lf.code); wEnd(code, ctx);
  code.push(...wS(tRes));
  code.push(...wL(tRes));
  return { code, ty: 'str' };
}

function compileDynToString(ptrCode, ctx) {
  const code = [];
  const tBox = ctx.temp('i64'), tTag = ctx.temp('i64'), tPay = ctx.temp('i64'), tRes = ctx.temp('str');
  code.push(...ptrCode, ...wS(tBox));
  code.push(...wL(tBox), 0x29, 0x03, 0x00, ...wS(tTag));
  code.push(...wL(tBox), ...I64(8), I64_ADD, 0x29, 0x03, 0x00, ...wS(tPay));
  const litRes = (txt) => { const l = compileStringLiteral(txt, ctx); code.push(...l.code, ...wS(tRes)); };
  litRes('undefined');
  code.push(...wL(tTag), ...I64(DYN_NULL), 0x51); wIf(code, ctx); litRes('null'); wEnd(code, ctx);
  code.push(...wL(tTag), ...I64(DYN_NUM), 0x51); wIf(code, ctx);
  const tNum = ctx.temp('f64'); code.push(...wL(tPay), 0xbf, ...wS(tNum));
  const ns = compileNumberToString([...wL(tNum)], ctx); code.push(...ns.code, ...wS(tRes));
  wEnd(code, ctx);
  code.push(...wL(tTag), ...I64(DYN_STR), 0x51); wIf(code, ctx); code.push(...wL(tPay), ...wS(tRes)); wEnd(code, ctx);
  code.push(...wL(tTag), ...I64(DYN_ERR), 0x51); wIf(code, ctx); code.push(...wL(tPay), ...wS(tRes)); wEnd(code, ctx);
  code.push(...wL(tTag), ...I64(DYN_BOOL), 0x51); wIf(code, ctx);
  code.push(...wL(tPay), 0xa7); wIfResult(code, ctx, 0x7e);
  const lt = compileStringLiteral('true', ctx), lf = compileStringLiteral('false', ctx);
  code.push(...lt.code); wElse(code); code.push(...lf.code); wEnd(code, ctx); code.push(...wS(tRes));
  wEnd(code, ctx);
  code.push(...wL(tRes));
  return { code, ty: 'str' };
}

function compileDynToF64(ptrCode, ctx) {
  const code = [];
  const tBox = ctx.temp('i64'), tTag = ctx.temp('i64'), tRes = ctx.temp('f64');
  code.push(...ptrCode, ...wS(tBox));
  code.push(...wL(tBox), 0x29, 0x03, 0x00, ...wS(tTag));
  code.push(0x44, ...f64bytes(NaN), ...wS(tRes));
  code.push(...wL(tTag), ...I64(DYN_NUM), 0x51); wIf(code, ctx);
  code.push(...wL(tBox), ...I64(8), I64_ADD, 0x29, 0x03, 0x00, 0xbf, ...wS(tRes));
  wEnd(code, ctx);
  code.push(...wL(tRes));
  return { code, ty: 'f64' };
}

function emitDynEq(code, ctx, tA, tB, tOut) {
  const tTA = ctx.temp('i64'), tTB = ctx.temp('i64'), tPA = ctx.temp('i64'), tPB = ctx.temp('i64');
  code.push(...wL(tA), 0x29, 0x03, 0x00, ...wS(tTA));
  code.push(...wL(tA), ...I64(8), I64_ADD, 0x29, 0x03, 0x00, ...wS(tPA));
  code.push(...wL(tB), 0x29, 0x03, 0x00, ...wS(tTB));
  code.push(...wL(tB), ...I64(8), I64_ADD, 0x29, 0x03, 0x00, ...wS(tPB));
  code.push(0x41, 0x00, ...wS(tOut));
  code.push(...wL(tTA), ...wL(tTB), 0x51); wIf(code, ctx);
  // tag 0/1: equal
  code.push(...wL(tTA), ...I64(DYN_UNDEF), 0x51, ...wL(tTA), ...I64(DYN_NULL), 0x51, 0x72);
  wIf(code, ctx); code.push(0x41, 0x01, ...wS(tOut)); wEnd(code, ctx);
  // number
  code.push(...wL(tTA), ...I64(DYN_NUM), 0x51); wIf(code, ctx);
  const fA = ctx.temp('f64'), fB = ctx.temp('f64');
  code.push(...wL(tPA), 0xbf, ...wS(fA), ...wL(tPB), 0xbf, ...wS(fB));
  code.push(...wL(fA), ...wL(fB), 0x61, ...wS(tOut));
  wEnd(code, ctx);
  // string
  code.push(...wL(tTA), ...I64(DYN_STR), 0x51); wIf(code, ctx);
  const sA = ctx.temp('i64'), sB = ctx.temp('i64');
  code.push(...wL(tPA), ...wS(sA), ...wL(tPB), ...wS(sB));
  emitStringEqLocals(code, ctx, sA, sB, tOut);
  wEnd(code, ctx);
  // bool / other object tags compare payload
  code.push(...wL(tTA), ...I64(DYN_BOOL), 0x51); wIf(code, ctx);
  code.push(...wL(tPA), ...wL(tPB), 0x51, ...wS(tOut)); wEnd(code, ctx);
  wEnd(code, ctx);
}

function compileJsonDynString(ptrCode, ctx, depth = 0) {
  const code = [];
  if (depth > 8) fail('Map/Set JSON nesting too deep');
  const tBox = ctx.temp('i64'), tTag = ctx.temp('i64'), tPay = ctx.temp('i64'), tRes = ctx.temp('str');
  code.push(...ptrCode, ...wS(tBox));
  code.push(...wL(tBox), 0x29, 0x03, 0x00, ...wS(tTag));
  code.push(...wL(tBox), ...I64(8), I64_ADD, 0x29, 0x03, 0x00, ...wS(tPay));
  const litRes = (txt) => { const l = compileStringLiteral(txt, ctx); code.push(...l.code, ...wS(tRes)); };
  litRes('null');
  // number (NaN/Inf -> null)
  code.push(...wL(tTag), ...I64(DYN_NUM), 0x51); wIf(code, ctx);
  const tNum = ctx.temp('f64'); code.push(...wL(tPay), 0xbf, ...wS(tNum));
  code.push(...wL(tNum), ...wL(tNum), 0x62, ...wL(tNum), 0x44, ...f64bytes(Infinity), 0x61, 0x72,
            ...wL(tNum), 0x44, ...f64bytes(-Infinity), 0x61, 0x72, 0x45);
  wIf(code, ctx);
  const ns = compileNumberToString([...wL(tNum)], ctx); code.push(...ns.code, ...wS(tRes));
  wEnd(code, ctx);
  wEnd(code, ctx);
  // string
  code.push(...wL(tTag), ...I64(DYN_STR), 0x51); wIf(code, ctx);
  const jsStr = compileJsonStringify({ code: [...wL(tPay)], ty: 'str' }, ctx);
  code.push(...jsStr.code, ...wS(tRes));
  wEnd(code, ctx);
  // bool
  code.push(...wL(tTag), ...I64(DYN_BOOL), 0x51); wIf(code, ctx);
  code.push(...wL(tPay), 0xa7);
  wIfResult(code, ctx, 0x7e);
  const lt = compileStringLiteral('true', ctx), lf = compileStringLiteral('false', ctx);
  code.push(...lt.code); wElse(code); code.push(...lf.code); wEnd(code, ctx); code.push(...wS(tRes));
  wEnd(code, ctx);
  // nested dynarr (entries pairs), statically bounded recursion depth
  if (depth < 4) {
    code.push(...wL(tTag), ...I64(DYN_DYNARR), 0x51); wIf(code, ctx);
    const arrCode = compileJsonDynArrCode([...wL(tPay)], ctx, depth + 1);
    code.push(...arrCode, ...wS(tRes));
    wEnd(code, ctx);
  }
  // map/set/objects -> shape/JSON fault
  code.push(...wL(tTag), ...I64(DYN_MAP), 0x51, ...wL(tTag), ...I64(DYN_SET), 0x51, 0x72,
            ...wL(tTag), ...I64(DYN_REC), 0x51, 0x72, ...wL(tTag), ...I64(DYN_ARR), 0x51, 0x72);
  wIf(code, ctx);
  code.push(...faultCode(ctx, 'shape mismatch: value does not conform to declared shape', 0, 'SHAPE_MISMATCH'));
  wEnd(code, ctx);
  code.push(...wL(tRes));
  return code;
}

function compileJsonDynArrCode(ptrCode, ctx, depth = 0) {
  const code = [];
  if (depth > 8) fail('Map/Set JSON nesting too deep');
  const tArr = ctx.temp('i64'), tCount = ctx.temp('i32'), tI = ctx.temp('i32');
  const tBox = ctx.temp('i64'), tElem = ctx.temp('str'), tOut = ctx.temp('str'), tTmp = ctx.temp('str');
  code.push(...ptrCode, ...wS(tArr));
  code.push(...wL(tArr), 0x28, 0x02, 0x00, ...wS(tCount));
  const open = compileStringLiteral('[', ctx); code.push(...open.code, ...wS(tOut));
  code.push(0x41, 0x00, ...wS(tI));
  const exit = wBlock(code, ctx);
  const loop = wLoop(code, ctx);
  code.push(...wL(tI), ...wL(tCount), 0x4e); wBrIf(code, ctx, exit);
  code.push(...wL(tI), 0x45); wIf(code, ctx); wElse(code);
  const comma = compileStringLiteral(',', ctx); code.push(...comma.code, ...wS(tTmp));
  const catC = compileStringConcat([...wL(tOut)], [...wL(tTmp)], ctx); code.push(...catC.code, ...wS(tOut));
  wEnd(code, ctx);
  code.push(...wL(tArr), ...I64(8), I64_ADD, ...wL(tI), I64_EXT, ...I64(3), I64_SHL, I64_ADD, 0x29, 0x03, 0x00, ...wS(tBox));
  code.push(...compileJsonDynString([...wL(tBox)], ctx, depth + 1), ...wS(tElem));
  const catE = compileStringConcat([...wL(tOut)], [...wL(tElem)], ctx); code.push(...catE.code, ...wS(tOut));
  code.push(...wL(tI), 0x41, 0x01, 0x6a, ...wS(tI));
  wBr(code, ctx, loop);
  wEnd(code, ctx);
  wEnd(code, ctx);
  const close = compileStringLiteral(']', ctx); code.push(...close.code, ...wS(tTmp));
  const catZ = compileStringConcat([...wL(tOut)], [...wL(tTmp)], ctx); code.push(...catZ.code, ...wS(tOut));
  code.push(...wL(tOut));
  return code;
}

function compileDynArrForEach(tArr, cb, ctx) {
  const code = [];
  if (!cb || (cb.type !== 'ArrowFunctionExpression' && cb.type !== 'FunctionExpression')) {
    fail('dynarr.forEach requires an inline function/arrow callback');
  }
  if (cb.async || cb.generator) fail('forEach callback cannot be async/generator');
  const provided = cb.params || [];
  if (provided.length > 3) fail('forEach callback has too many parameters');
  ctx.enterScope();
  const paramLocals = [];
  for (let j = 0; j < provided.length; j++) {
    const p = provided[j];
    if (p.type !== 'Identifier') fail('forEach callback parameters must be identifiers');
    const ty = j === 2 ? 'dynarr' : 'dyn';
    const idx = ctx.temp(ty);
    ctx.scopes[ctx.scopes.length - 1].set(p.name, idx);
    paramLocals.push({ idx, ty, j });
  }
  const tCount = ctx.temp('i32'), tI = ctx.temp('i32'), tBox = ctx.temp('i64'), tRes = ctx.temp('f64');
  code.push(...wL(tArr), 0x28, 0x02, 0x00, ...wS(tCount));
  code.push(0x41, 0x00, ...wS(tI));
  const exit = wBlock(code, ctx);
  const loop = wLoop(code, ctx);
  code.push(...wL(tI), ...wL(tCount), 0x4e); wBrIf(code, ctx, exit);
  code.push(...wL(tArr), ...I64(8), I64_ADD, ...wL(tI), I64_EXT, ...I64(3), I64_SHL, I64_ADD, 0x29, 0x03, 0x00, ...wS(tBox));
  for (const pl of paramLocals) {
    if (pl.j === 0 || pl.j === 1) code.push(...wL(tBox), ...wS(pl.idx));
    else code.push(...wL(tArr), ...wS(pl.idx));
  }
  code.push(0x44, ...f64bytes(0), ...wS(tRes));
  const bodyExit = wBlock(code, ctx);
  ctx.cbReturns.push({ resultLocal: tRes, exitIdx: bodyExit });
  const savedLoops = ctx.loops; ctx.loops = [];
  if (cb.body.type === 'BlockStatement') compileStmt(cb.body, ctx, code);
  else { const ev = compileExpr(cb.body, ctx); code.push(...ev.code, 0x1a); }
  ctx.loops = savedLoops;
  ctx.cbReturns.pop();
  wEnd(code, ctx);
  code.push(...wL(tI), 0x41, 0x01, 0x6a, ...wS(tI));
  wBr(code, ctx, loop);
  wEnd(code, ctx); wEnd(code, ctx);
  code.push(...I64(0));
  ctx.exitScope();
  return { code, ty: 'undef' };
}

function compileMapSetMethod(kind, tMap, method, args, ctx) {
  const code = [];
  const isMap = kind === 'map';
  const allowed = isMap
    ? ['set','get','has','delete','clear','forEach','keys','values','entries']
    : ['add','has','delete','clear','forEach','values'];
  if (!allowed.includes(method)) fail(`unsupported ${kind} method ${method}`);
  if (method === 'set' || method === 'add') {
    if (args.length !== (isMap ? 2 : 1)) fail(`${kind}.${method} expects ${isMap ? 2 : 1} argument(s)`);
    const kp = compileKeyParts(args[0], ctx);
    code.push(...kp.code);
    if (isMap) {
      const vp = compileValueParts(args[1], ctx);
      code.push(...vp.code);
      emitMapInsert(code, ctx, tMap, kp.blobLocal, kp.tagLocal, kp.payloadLocal, vp.boxLocal);
    } else {
      emitSetInsert(code, ctx, tMap, kp.blobLocal, kp.tagLocal, kp.payloadLocal);
    }
    code.push(...wL(tMap));
    return { code, ty: kind };
  }
  if (method === 'get') {
    if (args.length !== 1) fail('Map.get expects one argument');
    const kp = compileKeyParts(args[0], ctx); code.push(...kp.code);
    const tIdx = ctx.temp('i32'), tRes = ctx.temp('i64'), tEntry = ctx.temp('i64');
    emitKeyFind(code, ctx, tMap, kp.blobLocal, tIdx);
    // default: undefined box
    const undefBoxCode = [];
    const undefTmp = ctx.temp('i64');
    // emit default into tRes: allocate undefined box
    const tTag = ctx.temp('i64'), tPay = ctx.temp('i64');
    code.push(...I64(0), ...wS(tTag), ...I64(0), ...wS(tPay));
    code.push(...wL(tIdx), 0x41, 0x00, 0x4e); wIf(code, ctx);
    code.push(...wL(tMap), ...I64(MAP_HEADER), I64_ADD, ...wL(tIdx), I64_EXT, ...I64(5), I64_SHL, I64_ADD, ...wS(tEntry));
    code.push(...wL(tEntry), ...I64(24), I64_ADD, 0x29, 0x03, 0x00, ...wS(tRes));
    wElse(code);
    const ub = emitDynUndefBox(code, ctx);
    code.push(...wL(ub), ...wS(tRes));
    wEnd(code, ctx);
    code.push(...wL(tRes));
    return { code, ty: 'dyn' };
  }
  if (method === 'has' || method === 'delete') {
    if (args.length !== 1) fail(`${kind}.${method} expects one argument`);
    const kp = compileKeyParts(args[0], ctx); code.push(...kp.code);
    const tIdx = ctx.temp('i32'), tRes = ctx.temp('i32');
    emitKeyFind(code, ctx, tMap, kp.blobLocal, tIdx);
    if (method === 'has') {
      code.push(...wL(tIdx), 0x41, 0x00, 0x4e);
      return { code, ty: 'i32' };
    }
    // delete
    code.push(0x41, 0x00, ...wS(tRes));
    code.push(...wL(tIdx), 0x41, 0x00, 0x4e); wIf(code, ctx);
    const tCount = ctx.temp('i32'), tJ = ctx.temp('i32'), tSrc = ctx.temp('i64'), tDst = ctx.temp('i64');
    code.push(...wL(tMap), 0x28, 0x02, 0x00, ...wS(tCount));
    code.push(...wL(tIdx), ...wS(tJ));
    const exit = wBlock(code, ctx);
    const loop = wLoop(code, ctx);
    code.push(...wL(tJ), ...wL(tCount), 0x41, 0x01, 0x6b, 0x4e); wBrIf(code, ctx, exit);
    code.push(...wL(tMap), ...I64(MAP_HEADER), I64_ADD, ...wL(tJ), I64_EXT, ...I64(5), I64_SHL, I64_ADD, ...wS(tDst));
    code.push(...wL(tDst), ...I64(MAP_ENTRY), I64_ADD, ...wS(tSrc));
    for (const off of [0, 8, 16, 24]) {
      code.push(...wL(tDst), ...I64(off), I64_ADD);
      code.push(...wL(tSrc), ...I64(off), I64_ADD, 0x29, 0x03, 0x00);
      code.push(0x37, 0x03, 0x00);
    }
    code.push(...wL(tJ), 0x41, 0x01, 0x6a, ...wS(tJ));
    wBr(code, ctx, loop);
    wEnd(code, ctx); wEnd(code, ctx);
    code.push(...wL(tCount), 0x41, 0x01, 0x6b, ...wS(tCount));
    code.push(...wL(tMap), ...wL(tCount), 0x36, 0x02, 0x00);
    code.push(0x41, 0x01, ...wS(tRes));
    wEnd(code, ctx);
    code.push(...wL(tRes));
    return { code, ty: 'i32' };
  }
  if (method === 'clear') {
    if (args.length !== 0) fail(`${kind}.clear expects no arguments`);
    code.push(...wL(tMap), 0x41, 0x00, 0x36, 0x02, 0x00, ...I64(0));
    return { code, ty: 'undef' };
  }
  if (method === 'keys' || method === 'values' || method === 'entries') {
    if (args.length !== 0) fail(`${kind}.${method} expects no arguments`);
    if (!isMap && method !== 'values') fail(`Set.${method} is not defined`);
    const tArr = ctx.temp('i64'), tCount = ctx.temp('i32'), tI = ctx.temp('i32');
    const tEntry = ctx.temp('i64'), tBox = ctx.temp('i64');
    const tKTag = ctx.temp('i64'), tKPay = ctx.temp('i64'), tVPay = ctx.temp('i64');
    code.push(...wL(tMap), 0x28, 0x02, 0x00, ...wS(tCount));
    if (ENABLE_GC) {
      code.push(...gcAllocToLocal(ctx, tArr,
        [ ...I64(8), ...wL(tCount), I64_EXT, ...I64(3), I64_SHL, I64_ADD ], 8,
        [ ...wL(tCount), I64_EXT ]));
    } else {
      code.push(0x23, 0x00, ...wS(tArr));
      code.push(...wL(tArr), ...I64(8), I64_ADD, ...wL(tCount), I64_EXT, ...I64(3), I64_SHL, I64_ADD, 0x24, 0x00);
    }
    code.push(...wL(tArr), ...wL(tCount), 0x36, 0x02, 0x00);
    code.push(...wL(tArr), ...I64(4), I64_ADD, 0x41, 0x00, 0x36, 0x02, 0x00);
    code.push(0x41, 0x00, ...wS(tI));
    const exit = wBlock(code, ctx);
    const loop = wLoop(code, ctx);
    code.push(...wL(tI), ...wL(tCount), 0x4e); wBrIf(code, ctx, exit);
    code.push(...wL(tMap), ...I64(MAP_HEADER), I64_ADD, ...wL(tI), I64_EXT, ...I64(5), I64_SHL, I64_ADD, ...wS(tEntry));
    if (method === 'values' && isMap) {
      code.push(...wL(tEntry), ...I64(24), I64_ADD, 0x29, 0x03, 0x00, ...wS(tBox));
    } else if (method === 'entries') {
      // key box
      code.push(...wL(tEntry), ...I64(8), I64_ADD, 0x29, 0x03, 0x00, ...wS(tKTag));
      code.push(...wL(tEntry), ...I64(16), I64_ADD, 0x29, 0x03, 0x00, ...wS(tKPay));
      const keyBox = emitAllocDynBox(code, ctx, tKTag, tKPay);
      code.push(...wL(tEntry), ...I64(24), I64_ADD, 0x29, 0x03, 0x00, ...wS(tVPay));
      // pair dynarr
      const tPair = ctx.temp('i64');
      if (ENABLE_GC) {
        code.push(...gcAllocToLocal(ctx, tPair, I64(24), 8, I64(2)));
      } else {
        code.push(0x23, 0x00, ...wS(tPair));
        code.push(...wL(tPair), ...I64(24), I64_ADD, 0x24, 0x00);
      }
      code.push(...wL(tPair), 0x41, 0x02, 0x36, 0x02, 0x00);
      code.push(...wL(tPair), ...I64(4), I64_ADD, 0x41, 0x00, 0x36, 0x02, 0x00);
      code.push(...wL(tPair), ...I64(8), I64_ADD, ...wL(keyBox), 0x37, 0x03, 0x00);
      code.push(...wL(tPair), ...I64(16), I64_ADD, ...wL(tVPay), 0x37, 0x03, 0x00);
      code.push(...I64(DYN_DYNARR), ...wS(tKTag), ...wL(tPair), ...wS(tKPay));
      const pairBox = emitAllocDynBox(code, ctx, tKTag, tKPay);
      code.push(...wL(pairBox), ...wS(tBox));
    } else {
      // keys (Map) or values (Set): key box
      code.push(...wL(tEntry), ...I64(8), I64_ADD, 0x29, 0x03, 0x00, ...wS(tKTag));
      code.push(...wL(tEntry), ...I64(16), I64_ADD, 0x29, 0x03, 0x00, ...wS(tKPay));
      const keyBox = emitAllocDynBox(code, ctx, tKTag, tKPay);
      code.push(...wL(keyBox), ...wS(tBox));
    }
    code.push(...wL(tArr), ...I64(8), I64_ADD, ...wL(tI), I64_EXT, ...I64(3), I64_SHL, I64_ADD, ...wL(tBox), 0x37, 0x03, 0x00);
    code.push(...wL(tI), 0x41, 0x01, 0x6a, ...wS(tI));
    wBr(code, ctx, loop);
    wEnd(code, ctx); wEnd(code, ctx);
    code.push(...wL(tArr));
    return { code, ty: 'dynarr' };
  }
  if (method === 'forEach') {
    if (args.length !== 1) fail(`${kind}.forEach expects one callback argument`);
    const cb = args[0];
    if (!cb || (cb.type !== 'ArrowFunctionExpression' && cb.type !== 'FunctionExpression')) {
      fail(`${kind}.forEach requires an inline function/arrow callback`);
    }
    if (cb.async || cb.generator) fail('forEach callback cannot be async/generator');
    const provided = cb.params || [];
    if (provided.length > 3) fail('forEach callback has too many parameters');
    ctx.enterScope();
    const paramLocals = [];
    for (let j = 0; j < provided.length; j++) {
      const p = provided[j];
      if (p.type !== 'Identifier') fail('forEach callback parameters must be identifiers');
      const ty = j === 2 ? kind : 'dyn';
      const idx = ctx.temp(ty);
      ctx.scopes[ctx.scopes.length - 1].set(p.name, idx);
      paramLocals.push({ idx, ty, j });
    }
    const tCount = ctx.temp('i32'), tI = ctx.temp('i32'), tEntry = ctx.temp('i64');
    const tValBox = ctx.temp('i64'), tKeyTag = ctx.temp('i64'), tKeyPay = ctx.temp('i64'), tKeyBox = ctx.temp('i64');
    const tRes = ctx.temp('f64');
    code.push(...wL(tMap), 0x28, 0x02, 0x00, ...wS(tCount));
    code.push(0x41, 0x00, ...wS(tI));
    const exit = wBlock(code, ctx);
    const loop = wLoop(code, ctx);
    code.push(...wL(tI), ...wL(tCount), 0x4e); wBrIf(code, ctx, exit);
    code.push(...wL(tMap), ...I64(MAP_HEADER), I64_ADD, ...wL(tI), I64_EXT, ...I64(5), I64_SHL, I64_ADD, ...wS(tEntry));
    // key box
    code.push(...wL(tEntry), ...I64(8), I64_ADD, 0x29, 0x03, 0x00, ...wS(tKeyTag));
    code.push(...wL(tEntry), ...I64(16), I64_ADD, 0x29, 0x03, 0x00, ...wS(tKeyPay));
    const kbox = emitAllocDynBox(code, ctx, tKeyTag, tKeyPay);
    code.push(...wL(kbox), ...wS(tKeyBox));
    if (isMap) {
      code.push(...wL(tEntry), ...I64(24), I64_ADD, 0x29, 0x03, 0x00, ...wS(tValBox));
    } else {
      code.push(...wL(tKeyBox), ...wS(tValBox));
    }
    for (const pl of paramLocals) {
      if (pl.j === 0) code.push(...wL(tValBox), ...wS(pl.idx));
      else if (pl.j === 1) code.push(...wL(tKeyBox), ...wS(pl.idx));
      else code.push(...wL(tMap), ...wS(pl.idx));
    }
    code.push(0x44, ...f64bytes(0), ...wS(tRes));
    const bodyExit = wBlock(code, ctx);
    ctx.cbReturns.push({ resultLocal: tRes, exitIdx: bodyExit });
    const savedLoops = ctx.loops; ctx.loops = [];
    if (cb.body.type === 'BlockStatement') compileStmt(cb.body, ctx, code);
    else { const ev = compileExpr(cb.body, ctx); code.push(...ev.code); if (ev.ty === 'f64' || ev.ty === 'i32') code.push(0x1a); else if (ev.ty === 'dyn') code.push(0x1a); else code.push(0x1a); }
    ctx.loops = savedLoops;
    ctx.cbReturns.pop();
    wEnd(code, ctx);
    code.push(...wL(tI), 0x41, 0x01, 0x6a, ...wS(tI));
    wBr(code, ctx, loop);
    wEnd(code, ctx); wEnd(code, ctx);
    code.push(...I64(0));
    ctx.exitScope();
    return { code, ty: 'undef' };
  }
  fail(`unsupported ${kind} method ${method}`);
}

const UNDEF_ARG_BITS = [0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0xf8, 0x7f]; // 0x7FF8000000000001 sentinel

function compileCompiledToNumberF64(v, ctx) {
  if (v.ty === 'f64') return v;
  if (v.ty === 'i32') return { code: [...v.code, 0xb7], ty: 'f64' };
  if (v.ty === 'str') return compileStringToNumber(v, ctx, { kind: 'number' });
  if (v.ty === 'null') return { code: [...v.code, 0x1a, 0x44, ...f64bytes(0)], ty: 'f64' };
  if (v.ty === 'undef') return { code: [...v.code, 0x1a, 0x44, ...UNDEF_ARG_BITS], ty: 'f64' };
  fail(`number conversion argument type ${v.ty} unsupported`);
}

function compileToNumberF64(expr, ctx) {
  if (!expr) return { code: [0x44, ...f64bytes(NaN)], ty: 'f64' };
  if (expr.type === 'Literal' && expr.value === null) return { code: [0x44, ...f64bytes(0)], ty: 'f64' };
  return compileCompiledToNumberF64(compileExpr(expr, ctx), ctx);
}

function compileNumberFormatCall(method, thisVal, args, ctx) {
  if (!ENABLE_RUNTIME_ABI) fail(`${method} requires a runtime-ABI 2.0 image`);
  if (!ENABLE_NUMBER_FORMATS) fail(`${method} requires the number-formats extension`);
  const xv = thisVal.ty === 'f64' ? thisVal : (thisVal.ty === 'i32' ? { code: [...thisVal.code, 0xb7], ty: 'f64' } : null);
  if (!xv) fail(`${method} receiver must be a number`);
  if (args.length > 1) fail(`${method} expects at most one argument`);
  let av;
  if (args.length === 0) {
    av = { code: [0x44, ...UNDEF_ARG_BITS], ty: 'f64' };
  } else {
    const argv = compileExpr(args[0], ctx);
    if (argv.ty === 'undef') av = { code: [...argv.code, 0x1a, 0x44, ...UNDEF_ARG_BITS], ty: 'f64' };
    else av = compileCompiledToNumberF64(argv, ctx);
  }
  const importName = method === 'toFixed' ? 'zkrt_num_fixed'
    : method === 'toPrecision' ? 'zkrt_num_precision'
    : method === 'toExponential' ? 'zkrt_num_exponential' : 'zkrt_num_radix';
  const errMsg = method === 'toFixed' ? 'toFixed digits out of range'
    : method === 'toString' ? 'radix out of range' : 'precision out of range';
  const idx = importIndex.get(importName);
  if (idx === undefined) fail(`${method} runtime import missing`);
  const code = [];
  const tPtr = ctx.temp('i64');
  code.push(...xv.code, 0xbd);
  code.push(...av.code, 0xbd);
  code.push(0x10, ...uleb(idx), ...wS(tPtr));
  code.push(...wL(tPtr), 0x50); // i64.eqz
  wIf(code, ctx);
  code.push(...faultCode(ctx, errMsg, 0, 'UNCAUGHT'));
  wEnd(code, ctx);
  code.push(...wL(tPtr));
  return { code, ty: 'str' };
}

const BIG_DEC_SENTINEL = [0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0xf8, 0x7f];

function compileBytesLiteral(bytes, ty, ctx) {
  const ptr = ctx.temp('i64');
  const pidx = uleb(ptr);
  const lgP = [0x20, ...pidx];
  const alloc = (4 + bytes.length + 7) & ~7;
  const code = ENABLE_GC
    ? gcAllocToLocal(ctx, ptr, I64(alloc), 0, I64(0))
    : [0x23, 0x00, 0x21, ...pidx];
  code.push(...lgP, 0x41, ...sleb(bytes.length), 0x36, 0x02, 0x00);
  let off = 0;
  while (off + 8 <= bytes.length) {
    let v = 0n;
    for (let j = 0; j < 8; j++) v |= BigInt(bytes[off + j]) << BigInt(8 * j);
    const sv = v >= (1n << 63n) ? v - (1n << 64n) : v;
    code.push(...lgP, ...I64(sv), 0x37, 0x00, ...uleb(4 + off));
    off += 8;
  }
  while (off < bytes.length) {
    code.push(...lgP, ...I64(4 + off), I64_ADD, 0x41, ...sleb(bytes[off]), 0x3a, 0x00, 0x00);
    off += 1;
  }
  if (!ENABLE_GC) code.push(...lgP, ...I64(alloc), I64_ADD, 0x24, 0x00);
  code.push(...lgP);
  return { code, ty };
}

function bigIntLiteralBytes(decimalDigits) {
  // Compile-time construction of the canonical sign+little-endian-u64-limbs blob.
  let v = BigInt(decimalDigits);
  const neg = v < 0n;
  let mag = neg ? -v : v;
  const limbs = [];
  while (mag > 0n) {
    limbs.push(Number(mag & 0xFFFFFFFFFFFFFFFFn));
    mag >>= 64n;
  }
  const bytes = [neg ? 1 : 0];
  for (const w of limbs) {
    let x = w;
    for (let j = 0; j < 8; j++) { bytes.push(x & 0xff); x = Math.floor(x / 256); }
  }
  return bytes;
}

function compileBigIntLiteral(decimalDigits, ctx) {
  return compileBytesLiteral(bigIntLiteralBytes(decimalDigits), 'bigint', ctx);
}

function compileBigToDecimalString(val, ctx) {
  if (val.ty !== 'bigint') fail('BigInt decimal conversion needs a bigint');
  if (!ENABLE_BIGINT) fail('BigInt requires the bigint extension');
  const idx = importIndex.get('zkrt_big_to_string');
  if (idx === undefined) fail('BigInt toString runtime import missing');
  const tStr = ctx.temp('i64');
  const code = [...val.code, ...I64(0x7FF8000000000001n), 0x10, ...uleb(idx), ...wS(tStr)];
  code.push(...wL(tStr));
  return { code, ty: 'str' };
}

function compileBigIntToString(val, args, ctx) {
  if (val.ty !== 'bigint') fail('BigInt.toString receiver must be a bigint');
  if (!ENABLE_BIGINT) fail('BigInt requires the bigint extension');
  if (!ENABLE_RUNTIME_ABI) fail('BigInt requires a runtime-ABI 2.0 image');
  if (args.length > 1) fail('BigInt.toString expects at most one argument');
  const idx = importIndex.get('zkrt_big_to_string');
  if (idx === undefined) fail('BigInt toString runtime import missing');
  let argBitsCode;
  if (args.length === 0) {
    argBitsCode = I64(0x7FF8000000000001n);
  } else {
    const argv = compileExpr(args[0], ctx);
    if (argv.ty === 'undef') argBitsCode = [...argv.code, 0x1a, ...I64(0x7FF8000000000001n)];
    else if (argv.ty === 'bigint') fail('BigInt.toString radix must be a number');
    else { const av = compileCompiledToNumberF64(argv, ctx); argBitsCode = [...av.code, 0xbd]; }
  }
  const tStr = ctx.temp('i64');
  const code = [...val.code, ...argBitsCode, 0x10, ...uleb(idx), ...wS(tStr)];
  code.push(...wL(tStr), 0x50);
  wIf(code, ctx);
  code.push(...faultCode(ctx, 'radix out of range', 0, 'UNCAUGHT'));
  wEnd(code, ctx);
  code.push(...wL(tStr));
  return { code, ty: 'str' };
}

function compileBigIntCtor(args, ctx) {
  if (!ENABLE_BIGINT) fail('BigInt requires the bigint extension');
  if (!ENABLE_RUNTIME_ABI) fail('BigInt requires a runtime-ABI 2.0 image');
  if (args.length > 1) fail('BigInt expects at most one argument');
  if (args.length === 0) return { code: faultCode(ctx, 'invalid BigInt string', 0, 'UNCAUGHT'), ty: 'bigint' };
  const argv = compileExpr(args[0], ctx);
  if (argv.ty === 'bigint') return argv;
  if (argv.ty === 'str') {
    const idx = importIndex.get('zkrt_big_from_string');
    const tPtr = ctx.temp('i64');
    const code = [...argv.code, 0x10, ...uleb(idx), ...wS(tPtr)];
    code.push(...wL(tPtr), 0x50);
    wIf(code, ctx);
    code.push(...faultCode(ctx, 'invalid BigInt string', 0, 'UNCAUGHT'));
    wEnd(code, ctx);
    code.push(...wL(tPtr));
    return { code, ty: 'bigint' };
  }
  if (argv.ty === 'f64' || argv.ty === 'i32') {
    const idx = importIndex.get('zkrt_big_from_number');
    const tPtr = ctx.temp('i64');
    const code = [];
    if (argv.ty === 'i32') code.push(...argv.code, 0xb7);
    else code.push(...argv.code);
    code.push(0xbd, 0x10, ...uleb(idx), ...wS(tPtr));
    code.push(...wL(tPtr), 0x50);
    wIf(code, ctx);
    code.push(...faultCode(ctx, 'invalid BigInt string', 0, 'UNCAUGHT'));
    wEnd(code, ctx);
    code.push(...wL(tPtr));
    return { code, ty: 'bigint' };
  }
  if (argv.ty === 'null' || argv.ty === 'undef') {
    const code = [...argv.code, 0x1a, ...faultCode(ctx, 'invalid BigInt string', 0, 'UNCAUGHT')];
    return { code, ty: 'bigint' };
  }
  fail(`BigInt() argument type ${argv.ty} unsupported`);
}

function compileBigUnaryMethod(method, val, ctx) {
  const importName = method === '-' ? 'zkrt_big_neg' : 'zkrt_big_not';
  const idx = importIndex.get(importName);
  if (idx === undefined) fail(`BigInt runtime import ${importName} missing`);
  return { code: [...val.code, 0x10, ...uleb(idx)], ty: 'bigint' };
}

function compileBigBinaryMethod(op, a, b, ctx) {
  const map = {
    '+': 'zkrt_big_add', '-': 'zkrt_big_sub', '*': 'zkrt_big_mul',
    '/': 'zkrt_big_div', '%': 'zkrt_big_mod', '**': 'zkrt_big_pow',
    '&': 'zkrt_big_and', '|': 'zkrt_big_or', '^': 'zkrt_big_xor',
    '<<': 'zkrt_big_shl', '>>': 'zkrt_big_shr',
  };
  const importName = map[op];
  if (!importName) fail(`unsupported BigInt operator ${op}`);
  const idx = importIndex.get(importName);
  if (idx === undefined) fail(`BigInt runtime import ${importName} missing`);
  const tPtr = ctx.temp('i64');
  const code = [...a.code, ...b.code, 0x10, ...uleb(idx), ...wS(tPtr)];
  let errMsg = null, errStatus = 'UNCAUGHT';
  if (op === '/' || op === '%') errMsg = 'division by zero';
  else if (op === '**') errMsg = 'exponent must be non-negative';
  else if (op === '<<' || op === '>>') { errMsg = 'memory limit exceeded'; errStatus = 'MEMORY_LIMIT'; }
  if (op === '/' || op === '%' || op === '**' || op === '<<' || op === '>>') {
    code.push(...wL(tPtr), 0x50);
    wIf(code, ctx);
    code.push(...faultCode(ctx, errMsg, 0, errStatus));
    wEnd(code, ctx);
  }
  code.push(...wL(tPtr));
  return { code, ty: 'bigint' };
}

function compileBigCompareValues(op, a, b, ctx) {
  const idx = importIndex.get('zkrt_big_cmp');
  if (idx === undefined) fail('BigInt cmp runtime import missing');
  const tC = ctx.temp('i32');
  const code = [...a.code, ...b.code, 0x10, ...uleb(idx), ...wS(tC)];
  code.push(...wL(tC), 0x41, 0x00);
  if (op === '===' || op === '==') code.push(0x46);
  else if (op === '!==' || op === '!=') code.push(0x47);
  else {
    const cmpOp = { '<': 0x48, '>': 0x4a, '<=': 0x4c, '>=': 0x4e }[op];
    code.push(cmpOp);
  }
  return { code, ty: 'i32' };
}

function compileBigCompareNumber(op, left, right, ctx) {
  const idx = importIndex.get('zkrt_big_cmp_f64');
  if (idx === undefined) fail('BigInt cmp_f64 runtime import missing');
  const bigOnLeft = left.ty === 'bigint';
  const tBig = ctx.temp('i64'), tNum = ctx.temp('i64'), tC = ctx.temp('i32');
  const code = [];
  if (bigOnLeft) {
    code.push(...left.code, ...wS(tBig));
    code.push(...right.code, 0xbd, ...wS(tNum));
  } else {
    code.push(...left.code, 0xbd, ...wS(tNum));
    code.push(...right.code, ...wS(tBig));
  }
  code.push(...wL(tBig), ...wL(tNum), 0x10, ...uleb(idx), ...wS(tC));
  // cmp = sign(big - number), or 2 for NaN. For number-on-left, invert sign.
  const eq = (x) => { code.push(...wL(tC), 0x41, ...sleb(x), 0x46); };
  const ne = (x) => { code.push(...wL(tC), 0x41, ...sleb(x), 0x47); };
  if (op === '==') eq(0);
  else if (op === '!=') ne(0);
  else if (op === '<') {
    if (bigOnLeft) eq(-1); else eq(1);
  } else if (op === '>') {
    if (bigOnLeft) eq(1); else eq(-1);
  } else if (op === '<=') {
    code.push(...wL(tC), 0x41, ...sleb(bigOnLeft ? -1 : 1), 0x46);
    code.push(...wL(tC), 0x41, 0x00, 0x46, 0x72);
  } else if (op === '>=') {
    code.push(...wL(tC), 0x41, ...sleb(bigOnLeft ? 1 : -1), 0x46);
    code.push(...wL(tC), 0x41, 0x00, 0x46, 0x72);
  }
  return { code, ty: 'i32' };
}

function isNegativeBigIntLiteral(node) {
  return !!node && node.type === 'UnaryExpression' && node.operator === '-' &&
    node.argument && node.argument.type === 'Literal' && node.argument.bigint !== undefined &&
    node.argument.bigint !== null;
}

function compileExpr(e, ctx) {
  if (e && e.loc && e.loc.start && e.loc.start.line) currentLine = e.loc.start.line;
  switch (e.type) {
    case 'Literal':
      if (e.bigint !== undefined && e.bigint !== null) {
        if (!ENABLE_BIGINT) fail('BigInt literal requires the bigint extension');
        return compileBigIntLiteral(e.bigint, ctx);
      }
      if (typeof e.value === 'number') return { code: [...[0x44], ...f64bytes(e.value)], ty: 'f64' };
      if (typeof e.value === 'boolean') return { code: [0x41, e.value ? 1 : 0], ty: 'i32' };
      if (typeof e.value === 'string') return compileStringLiteral(e.value, ctx);
      if (e.value === null) return { code: [...I64(0)], ty: 'null' };
      fail(`unsupported literal ${JSON.stringify(e.value)}`);
      break;
    case 'TemplateLiteral': {
      let cur = compileStringLiteral(e.quasis[0].value.cooked ?? e.quasis[0].value.raw, ctx);
      for (let i = 0; i < e.expressions.length; i++) {
        let ex = compileExpr(e.expressions[i], ctx);
        if (ex.ty === 'f64') ex = compileNumberToString(ex.code, ctx);
        else if (ex.ty === 'i32') ex = compileI32BoolToString(ex.code, ctx);
        else if (ex.ty === 'dyn') ex = compileDynToString(ex.code, ctx);
        else if (ex.ty === 'bigint' && ENABLE_BIGINT) ex = compileBigToDecimalString(ex, ctx);
        else if (ex.ty === 'null') ex = compileStringLiteral('null', ctx);
        else if (ex.ty === 'undef') ex = compileStringLiteral('undefined', ctx);
        else if (ex.ty !== 'str') fail('template expressions must be strings or numbers');
        cur = compileStringConcat(cur.code, ex.code, ctx);
        const q = compileStringLiteral(e.quasis[i + 1].value.cooked ?? e.quasis[i + 1].value.raw, ctx);
        cur = compileStringConcat(cur.code, q.code, ctx);
      }
      return cur;
    }
    case 'Identifier': {
      const idx = ctx.lookup(e.name);
      if (idx === undefined) {
        if (e.name === 'Infinity') return { code: [0x44, ...f64bytes(Infinity)], ty: 'f64' };
        if (e.name === 'NaN') return { code: [0x44, ...f64bytes(NaN)], ty: 'f64' };
        if (e.name === 'undefined') return { code: [...I64(0)], ty: 'undef' };
        fail(`unknown variable ${e.name}`);
      }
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
      const declared = activeShapeFor(e);
      let shape;
      if (declared && declared.kind === 'record') {
        shape = { kind: 'record', fields: declared.fields.map(f => ({ ...f })) };
        for (const key of keys) {
          if (!shape.fields.some(f => f.name === key)) fail(`object literal key ${key} is not in declared shape`);
        }
        for (const f of shape.fields) {
          if (!f.optional && !keys.includes(f.name)) fail(`object literal missing required shape field ${f.name}`);
        }
      } else {
        // Infer field types from literal value expressions (numbers/strings/booleans).
        const fields = [];
        const seen = new Map();
        for (let i = 0; i < e.properties.length; i++) {
          const prop = e.properties[i];
          const key = keys[i];
          // Infer without emitting code: recursively inspect simple literal AST.
          const probe = (n) => {
            if (!n) return { kind: 'number' };
            if (n.type === 'Literal') {
              if (typeof n.value === 'number') return { kind: 'number' };
              if (typeof n.value === 'string') return { kind: 'string' };
              if (typeof n.value === 'boolean') return { kind: 'boolean' };
              if (n.value === null) return { kind: 'null' };
            }
            if (n.type === 'ArrayExpression') return { kind: 'array', elem: { kind: 'number' } };
            return { kind: 'number' }; // default, checked at compile of value
          };
          seen.set(key, probe(prop.value));
          fields.push({ name: key, type: probe(prop.value), optional: false });
        }
        shape = { kind: 'record', fields };
      }
      shape.fields.forEach((f, i) => { f._off = i * 8; });
      const lty = registerRecordShape(shape);
      const propByKey = new Map();
      e.properties.forEach((prop, i) => propByKey.set(keys[i], prop));
      // Evaluate field values first (they may allocate strings), then allocate the record.
      const code = [];
      const fieldTemps = [];
      for (let fi = 0; fi < shape.fields.length; fi++) {
        const f = shape.fields[fi];
        const prop = propByKey.get(f.name);
        if (prop) {
          const v = compileExpr(prop.value, ctx);
          const vf = fieldValueToF64(v, f.type);
          const t = ctx.temp('f64');
          code.push(...vf, 0x21, ...uleb(t));
          fieldTemps.push({ fi, temp: t });
        }
      }
      const ptr = ctx.temp('i64');
      const pidx = uleb(ptr);
      const lgP = [0x20, ...pidx];
      if (ENABLE_GC) {
        code.push(...gcAllocToLocal(ctx, ptr, I64(shape.fields.length * 8), 0, I64(shape.fields.length)));
      } else {
        code.push(0x23, 0x00, 0x21, ...pidx);
      }
      const filled = new Map(fieldTemps.map(ft => [ft.fi, ft.temp]));
      for (let fi = 0; fi < shape.fields.length; fi++) {
        if (filled.has(fi)) {
          code.push(...lgP, 0x20, ...uleb(filled.get(fi)), 0x39, 0x03, ...uleb(fi * 8));
        } else {
          code.push(...lgP, ...nullSentinelCode(), 0x39, 0x03, ...uleb(fi * 8));
        }
      }
      if (!ENABLE_GC) code.push(...lgP, ...I64(shape.fields.length * 8), I64_ADD, 0x24, 0x00);
      code.push(...lgP);
      return { code, ty: lty };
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
        if (!(obj.ty === 'str' || obj.ty === 'array' || obj.ty === 'sarr' || obj.ty === 'map' || obj.ty === 'set' || obj.ty === 'dynarr' || obj.ty.startsWith('rec:') || obj.ty.startsWith('arr:'))) {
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
        if ((lty === 'array' || lty === 'str' || lty === 'sarr' || String(lty).startsWith('arr:')) && name === 'length') {
          return { code: [...memberPrefix(), ...base, 0x28, 0x02, 0x00, 0xb7], ty: 'f64' }; // i32.load len; f64.convert_i32_s
        }
        if (lty === 'error') {
          if (name === 'message') return { code: [...memberPrefix(), ...base], ty: 'str' };
          if (name === 'name') return { code: [...memberPrefix(), ...compileStringLiteral('Error', ctx).code], ty: 'str' };
          fail(`unsupported Error property ${name}`);
        }
        if ((lty === 'map' || lty === 'set') && name === 'size') {
          return { code: [...memberPrefix(), ...base, 0x28, 0x02, 0x00, 0xb7], ty: 'f64' };
        }
        if (lty === 'dynarr' && name === 'length') {
          return { code: [...memberPrefix(), ...base, 0x28, 0x02, 0x00, 0xb7], ty: 'f64' };
        }
        if (lty.startsWith('rec:')) {
          const sh = recordShapeOf(lty);
          const fi = sh ? sh.fields.findIndex(f => f.name === name) : -1;
          if (fi < 0) fail(`unknown record property ${name} on ${e.object.name}`);
          const f = sh.fields[fi];
          f._off = fi * 8;
          const loaded = fieldLoadCode(base, f);
          return { code: [...memberPrefix(), ...loaded.code], ty: loaded.ty };
        }
      }
      if (lty !== 'array' && lty !== 'str' && lty !== 'sarr' && lty !== 'dynarr' && !String(lty).startsWith('arr:')) fail(`member access needs array or string local: ${e.object.name}`);
      if (!e.computed) fail('only indexing and .length supported');
      const idx = compileExpr(e.property, ctx);
      let idxCode = idx.code;
      if (idx.ty === 'f64') idxCode = [...idxCode, 0xaa]; // i32.trunc_f64_s
      else if (idx.ty !== 'i32') fail('index must be numeric');
      const ti = ctx.temp('i32');
      const tiU = uleb(ti);
      if (String(lty).startsWith('arr:')) {
        const ash = shapeOfTypeTag(lty);
        if (!ash || ash.kind !== 'array') fail(`unknown array shape type ${lty}`);
        const elem = ash.elem;
        const addr = [...base, ...I64(ARRAY_HEADER), I64_ADD,
          0x20, ...tiU, I64_EXT, ...I64(3), I64_SHL, I64_ADD];
        if (elem.kind === 'string') {
          return { code: [...memberPrefix(), ...idxCode, 0x21, ...tiU, ...boundsCheck(base, ti, ctx), ...addr, 0x29, 0x03, 0x00], ty: 'str' };
        }
        if (elem.kind === 'record' || elem.kind === 'array') {
          return { code: [...memberPrefix(), ...idxCode, 0x21, ...tiU, ...boundsCheck(base, ti, ctx), ...addr, 0x29, 0x03, 0x00], ty: registerRecordShape(elem) };
        }
        if (elem.kind === 'boolean') {
          return { code: [...memberPrefix(), ...idxCode, 0x21, ...tiU, ...boundsCheck(base, ti, ctx), ...addr, 0x2b, 0x03, 0x00, 0xaa], ty: 'i32' };
        }
        return { code: [...memberPrefix(), ...idxCode, 0x21, ...tiU, ...boundsCheck(base, ti, ctx), ...addr, 0x2b, 0x03, 0x00], ty: 'f64' };
      }
      if (lty === 'dynarr') {
        return {
          code: [
            ...memberPrefix(), ...idxCode, 0x21, ...tiU,
            ...boundsCheck(base, ti, ctx),
            ...base, ...I64(8), I64_ADD, 0x20, ...tiU, I64_EXT, ...I64(3), I64_SHL, I64_ADD, 0x29, 0x03, 0x00,
          ],
          ty: 'dyn',
        };
      }
      if (lty === 'str') {
        // F-03.2g2 partial: byte indexing returns the byte value as a number.
        return {
          code: [
            ...memberPrefix(), ...idxCode, 0x21, ...tiU,
            ...boundsCheck(base, ti, ctx),
            ...base, ...I64(4), I64_ADD, 0x20, ...tiU, I64_EXT, I64_ADD, 0x2d, 0x00, 0x00, 0xb7,
          ],
          ty: 'f64',
        };
      }
      if (lty === 'sarr') {
        return {
          code: [
            ...memberPrefix(), ...idxCode, 0x21, ...tiU,
            ...boundsCheck(base, ti, ctx),
            ...base, ...I64(ARRAY_HEADER), I64_ADD,
            0x20, ...tiU, I64_EXT, ...I64(3), I64_SHL, I64_ADD, 0x29, 0x03, 0x00,
          ],
          ty: 'str',
        };
      }
      return {
        code: [
          ...memberPrefix(), ...idxCode, 0x21, ...tiU,
          ...boundsCheck(base, ti, ctx),
          ...base, ...I64(ARRAY_HEADER), I64_ADD,
          0x20, ...tiU, I64_EXT, ...I64(3), I64_SHL, I64_ADD, 0x2b, 0x03, 0x00,
        ],
        ty: 'f64',
      };
    }
    case 'UnaryExpression': {
      if (e.operator === 'typeof') {
        const a = compileExpr(e.argument, ctx);
        const t = a.ty;
        let name;
        if (t === 'f64') name = 'number';
        else if (t === 'i32') name = 'boolean';
        else if (t === 'str') name = 'string';
        else if (t === 'bigint') name = 'bigint';
        else if (t === 'undef') name = 'undefined';
        else if (t === 'null') name = 'object';
        else if (t === 'fn') name = 'function';
        else if (t === 'error' || t === 'map' || t === 'set' || t === 'dynarr' || t === 'array' || t === 'sarr' || t.startsWith('rec:') || t.startsWith('arr:')) name = 'object';
        else if (t === 'dyn') name = 'object';
        else fail(`typeof unsupported type ${t}`);
        const lit = compileStringLiteral(name, ctx);
        return { code: [...a.code, 0x1a, ...lit.code], ty: 'str' };
      }
      if (e.operator === '-') {
        const a = compileExpr(e.argument, ctx);
        if (a.ty === 'bigint' && ENABLE_BIGINT) return compileBigUnaryMethod('-', a, ctx);
        if (a.ty !== 'f64') fail('unary - needs number');
        return { code: [...a.code, 0x9a], ty: 'f64' }; // f64.neg
      }
      if (e.operator === '+') {
        const a = compileExpr(e.argument, ctx);
        if (a.ty === 'bigint') fail('unary + on a bigint is a compile reject');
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
        if (a.ty === 'bigint' && ENABLE_BIGINT) return compileBigUnaryMethod('~', a, ctx);
        if (a.ty !== 'i32') fail('unary ~ currently supports i32 operands only');
        return { code: [...a.code, 0x41, 0x7f, 0x73], ty: 'i32' }; // i32.const -1; i32.xor
      }
      fail(`unsupported unary ${e.operator}`);
      break;
    }
    case 'BinaryExpression': {
      if (ENABLE_BIGINT && e.operator === '**' && isNegativeBigIntLiteral(e.right)) {
        fail('BigInt exponent must be non-negative (R-14 literal reject)');
      }
      let a = compileExpr(e.left, ctx);
      let b = compileExpr(e.right, ctx);
      const eqOps = ['==', '===', '!=', '!=='];
      if (eqOps.includes(e.operator) && (a.ty === 'dyn' || b.ty === 'dyn')) {
        const ba = compileBoxedCompiled(a, ctx);
        const bb = compileBoxedCompiled(b, ctx);
        const tA = ctx.temp('i64'), tB = ctx.temp('i64'), tEq = ctx.temp('i32');
        const code = [...ba.code, ...wS(tA), ...bb.code, ...wS(tB)];
        emitDynEq(code, ctx, tA, tB, tEq);
        if (e.operator === '!=' || e.operator === '!==') code.push(...wL(tEq), 0x45);
        else code.push(...wL(tEq));
        return { code, ty: 'i32' };
      }
      if (eqOps.includes(e.operator) && (a.ty === 'null' || a.ty === 'undef' || b.ty === 'null' || b.ty === 'undef')) {
        // Static null/undefined identity comparison.
        const same = a.ty === b.ty && (a.ty === 'null' || a.ty === 'undef');
        const eq = (e.operator === '==' || e.operator === '===') ? same : !same;
        return { code: [0x41, eq ? 1 : 0], ty: 'i32' };
      }
      if (a.ty === 'dyn' || b.ty === 'dyn') {
        const op = e.operator;
        if (op === '+') {
          const aStr = a.ty === 'str' || b.ty === 'str';
          if (aStr) {
            let aa = a.ty === 'dyn' ? compileDynToString(a.code, ctx) : a;
            let bb = b.ty === 'dyn' ? compileDynToString(b.code, ctx) : b;
            if (aa.ty !== 'str' || bb.ty !== 'str') fail('dyn string concat needs string operands');
            return compileStringConcat(aa.code, bb.code, ctx);
          }
        }
        if (['==','===','!=','!=='].includes(op)) fail('handled above');
        let aa = a.ty === 'dyn' ? compileDynToF64(a.code, ctx) : a;
        let bb = b.ty === 'dyn' ? compileDynToF64(b.code, ctx) : b;
        if (aa.ty === 'i32') aa = { code: [...aa.code, 0xb7], ty: 'f64' };
        if (bb.ty === 'i32') bb = { code: [...bb.code, 0xb7], ty: 'f64' };
        if (aa.ty !== 'f64' || bb.ty !== 'f64') fail(`dyn operator ${op} requires numeric/string operands`);
        if (op === '%') {
          const ta = uleb(ctx.temp('f64')), tb = uleb(ctx.temp('f64'));
          return { code: [...aa.code, 0x21, ...ta, ...bb.code, 0x21, ...tb,
            0x20, ...ta, 0x20, ...ta, 0x20, ...tb, 0xa3, 0x9d, 0x20, ...tb, 0xa2, 0xa1], ty: 'f64' };
        }
        const map = { '+': [0xa0], '-': [0xa1], '*': [0xa2], '/': [0xa3],
          '<': [0x63], '>': [0x64], '<=': [0x65], '>=': [0x66] };
        const opc = map[op];
        if (!opc) fail(`unsupported dyn binary operator ${op}`);
        return { code: [...aa.code, ...bb.code, ...opc], ty: ['<','>','<=','>='].includes(op) ? 'i32' : 'f64' };
      }
      if (ENABLE_BIGINT && (a.ty === 'bigint' || b.ty === 'bigint')) {
        const op = e.operator;
        if (op === '+' && (a.ty === 'str' || b.ty === 'str')) {
          let aa = a, bb = b;
          if (aa.ty === 'bigint') aa = compileBigToDecimalString(aa, ctx);
          if (bb.ty === 'bigint') bb = compileBigToDecimalString(bb, ctx);
          if (aa.ty === 'f64') aa = compileNumberToString(aa.code, ctx);
          else if (aa.ty === 'i32') aa = compileI32BoolToString(aa.code, ctx);
          if (bb.ty === 'f64') bb = compileNumberToString(bb.code, ctx);
          else if (bb.ty === 'i32') bb = compileI32BoolToString(bb.code, ctx);
          if (aa.ty !== 'str' || bb.ty !== 'str') fail(`string concatenation with bigint and ${aa.ty}/${bb.ty}`);
          return compileStringConcat(aa.code, bb.code, ctx);
        }
        if (a.ty === 'bigint' && b.ty === 'bigint') {
          if (op === '>>>') fail('>>> on a bigint is a compile reject');
          if (['==', '===', '!=', '!==', '<', '>', '<=', '>='].includes(op)) {
            return compileBigCompareValues(op, a, b, ctx);
          }
          return compileBigBinaryMethod(op, a, b, ctx);
        }
        if (op === '>>>') fail('>>> on a bigint is a compile reject');
        if (['==', '===', '!=', '!==', '<', '>', '<=', '>='].includes(op)) {
          const other = a.ty === 'bigint' ? b : a;
          if (op === '===' || op === '!==') {
            const bit = op === '!==' ? 1 : 0;
            return { code: [...a.code, 0x1a, ...b.code, 0x1a, 0x41, bit], ty: 'i32' };
          }
          if (other.ty === 'f64') return compileBigCompareNumber(op, a, b, ctx);
          if (other.ty === 'null' || other.ty === 'undef') {
            const bit = (op === '==' || op === '<=' || op === '>=') ? 0 : 1;
            return { code: [...a.code, 0x1a, ...b.code, 0x1a, 0x41, bit], ty: 'i32' };
          }
          fail(`BigInt comparison with ${other.ty} unsupported`);
        }
        // Arithmetic/bitwise mixing (one bigint, one non-bigint) -> R-05.
        return {
          code: [...a.code, 0x1a, ...b.code, 0x1a,
                 ...faultCode(ctx, 'cannot mix BigInt and other types', 0, 'UNCAUGHT')],
          ty: a.ty === 'bigint' ? 'bigint' : 'f64',
        };
      }
      if ((a.ty === 'str' || b.ty === 'str') && false) {}
      if (a.ty === 'i32' && b.ty === 'i32') {
        const imap = { '==': 0x46, '===': 0x46, '!=': 0x47, '!==': 0x47, '&': 0x71, '|': 0x72, '^': 0x73, '<<': 0x74, '>>': 0x75, '>>>': 0x76 };
        const op = imap[e.operator];
        if (op !== undefined) return { code: [...a.code, ...b.code, op], ty: 'i32' };
        fail(`unsupported i32 operator ${e.operator}`);
      }
      if ((a.ty === 'str' || b.ty === 'str') && ['==', '===', '!=', '!=='].includes(e.operator)) {
        if (a.ty === 'str' && b.ty === 'str') {
          return compileStringEq(a, b, e.operator === '!=' || e.operator === '!==', ctx);
        }
        const isEq = e.operator === '==' || e.operator === '===';
        return { code: [0x41, isEq ? 0 : 1], ty: 'i32' };
      }
      if (a.ty === 'str' || b.ty === 'str') {
        if (e.operator !== '+') fail('strings support only + concatenation');
        let aa = a, bb = b;
        if (aa.ty === 'f64') aa = compileNumberToString(aa.code, ctx);
        else if (aa.ty === 'i32') aa = compileI32BoolToString(aa.code, ctx);
        if (bb.ty === 'f64') bb = compileNumberToString(bb.code, ctx);
        else if (bb.ty === 'i32') bb = compileI32BoolToString(bb.code, ctx);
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
        '==': [0x61], '!=': [0x62], '===': [0x61], '!==': [0x62],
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
      if (ENABLE_BIGINT && ctx.localType(lidx) === 'bigint') {
        const tOld = ctx.temp('i64');
        const one = compileBigIntLiteral('1', ctx);
        const code = [0x20, ...idx, ...wS(tOld)];
        const lhs = { code: [0x20, ...idx], ty: 'bigint' };
        const r = compileBigBinaryMethod(e.operator === '++' ? '+' : '-', lhs, one, ctx);
        code.push(...r.code, ...wS(lidx));
        if (e.prefix) code.push(...wL(lidx)); else code.push(...wL(tOld));
        return { code, ty: 'bigint' };
      }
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
      if (e.callee.type === 'Identifier' && e.callee.name === 'readInput') {
        if (e.arguments.length !== 0) fail('readInput expects no arguments');
        if (ENABLE_RUNTIME_ABI) {
          return { code: [0x10, ...uleb(importIndex.get('zkrt_read_input'))], ty: 'str' };
        }
        // Default stage-3 lowering uses the empty-input string; the production
        // F-12 image links the runtime ABI and uses the actual bound input.
        return compileStringLiteral('', ctx);
      }
      if (e.callee.type === 'Identifier' && e.callee.name === '__seed') {
        if (e.arguments.length !== 0) fail('__seed expects no arguments');
        if (ENABLE_RUNTIME_ABI) {
          return { code: [0x10, ...uleb(importIndex.get('zkrt_seed'))], ty: 'str' };
        }
        // Default (all-zero) seed hex; idempotent by construction.
        return compileStringLiteral('0'.repeat(64), ctx);
      }
      if (e.callee.type === 'Identifier' && e.callee.name === '__call') {
        if (e.arguments.length !== 2) fail('__call expects two arguments (name, args)');
        return compileCallSlot(e.arguments[0], e.arguments, ctx);
      }
      if (e.callee.type === 'Identifier' && e.callee.name === 'String') {
        if (e.arguments.length !== 1) fail('String() currently expects one argument');
        const cn = constNumber(e.arguments[0]);
        if (cn !== null) return compileStringLiteral(String(cn), ctx);
        const a = compileExpr(e.arguments[0], ctx);
        if (a.ty === 'str') return a;
        if (a.ty === 'dyn') return compileDynToString(a.code, ctx);
        if (a.ty === 'bigint' && ENABLE_BIGINT) return compileBigToDecimalString(a, ctx);
        if (a.ty === 'null') return compileStringLiteral('null', ctx);
        if (a.ty === 'undef') return compileStringLiteral('undefined', ctx);
        if (a.ty === 'f64') return compileNumberToString(a.code, ctx);
        if (a.ty === 'i32') return compileI32BoolToString(a.code, ctx);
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
      if (e.callee.type === 'Identifier' && e.callee.name === 'BigInt') {
        return compileBigIntCtor(e.arguments, ctx);
      }
      if (e.callee.type === 'Identifier' && (e.callee.name === 'Boolean' || e.callee.name === 'Number')) {
        if (e.arguments.length !== 1) fail(`${e.callee.name} expects one argument`);
        const a = compileExpr(e.arguments[0], ctx);
        if (e.callee.name === 'Number') {
          if (a.ty === 'f64') return a;
          if (a.ty === 'i32') return { code: [...a.code, 0xb7], ty: 'f64' };
          if (a.ty === 'str') return compileStringToNumber(a, ctx, { kind: 'number' });
          if (a.ty === 'bigint' && ENABLE_BIGINT) {
            const idx = importIndex.get('zkrt_big_to_number');
            if (idx === undefined) fail('BigInt to Number runtime import missing');
            return { code: [...a.code, 0x10, ...uleb(idx), 0xbf], ty: 'f64' };
          }
          fail('Number() conversion supports numbers, strings and bigint');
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
        const method = e.callee.property.name;
        if (method === 'toString' && !ENABLE_NUMBER_FORMATS && !ENABLE_BIGINT && e.arguments.length <= 1) {
          if (e.arguments.length === 1 && !(e.arguments[0].type === 'Literal' && e.arguments[0].value === 10)) fail('Number.toString radix must be 10');
          const cn = constNumber(e.callee.object);
          if (cn !== null) return compileStringLiteral(String(cn), ctx);
        }
        const obj = compileExpr(e.callee.object, ctx);
        if (obj.ty === 'bigint' && ENABLE_BIGINT) {
          if (method === 'toString') return compileBigIntToString(obj, e.arguments, ctx);
          fail(`unsupported BigInt method ${method}`);
        }
        if (obj.ty === 'map' || obj.ty === 'set') {
          const tm = ctx.temp(obj.ty);
          const base = [...obj.code, ...wS(tm)];
          const r = compileMapSetMethod(obj.ty, tm, method, e.arguments, ctx);
          return { code: [...base, ...r.code], ty: r.ty };
        }
        if (obj.ty === 'dynarr' && method === 'forEach') {
          if (e.arguments.length !== 1) fail('forEach expects one callback argument');
          const ta = ctx.temp('dynarr');
          const base = [...obj.code, ...wS(ta)];
          const r = compileDynArrForEach(ta, e.arguments[0], ctx);
          return { code: [...base, ...r.code], ty: r.ty };
        }
        if (ENABLE_NUMBER_FORMATS && (obj.ty === 'f64' || obj.ty === 'i32') &&
            (method === 'toFixed' || method === 'toPrecision' ||
             method === 'toExponential' || method === 'toString')) {
          return compileNumberFormatCall(method, obj, e.arguments, ctx);
        }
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
          e.callee.object.name === 'Object' && !e.callee.computed && e.callee.property.type === 'Identifier' &&
          e.callee.property.name === 'assign') {
        return compileObjectAssign(e.arguments, ctx);
      }
      if (e.callee.type === 'MemberExpression' && e.callee.object.type === 'Identifier' &&
          e.callee.object.name === 'JSON' && !e.callee.computed && e.callee.property.type === 'Identifier') {
        const m = e.callee.property.name;
        if (m === 'stringify') {
          if (e.arguments.length !== 1) fail('JSON.stringify takes one argument');
          const argNode = e.arguments[0];
          if (argNode) {
            const cn = constNumber(argNode);
            if (cn !== null) return compileStringLiteral(jsonConstNumber(cn), ctx);
            if (argNode.type === 'Literal') {
              if (typeof argNode.value === 'string') return compileStringLiteral(jsonEscapeConstString(argNode.value), ctx);
              if (typeof argNode.value === 'boolean') return compileStringLiteral(argNode.value ? 'true' : 'false', ctx);
              if (argNode.value === null) return compileStringLiteral('null', ctx);
            }
          }
          return compileJsonStringify(compileExpr(argNode, ctx), ctx);
        }
        if (m === 'parse') {
          if (e.arguments.length !== 1) fail('JSON.parse takes one argument');
          let sh = activeShapeFor(e);
          if (!sh) fail('JSON.parse requires a declared shape annotation');
          let faultMsg = 'shape mismatch: value does not conform to declared shape';
          let faultStatus = 'SHAPE_MISMATCH';
          if (e.arguments[0] && e.arguments[0].type === 'Literal' && typeof e.arguments[0].value === 'string') {
            try { JSON.parse(e.arguments[0].value); }
            catch (_) {
              faultMsg = 'invalid JSON at offset ' + jsonSyntaxErrorOffset(e.arguments[0].value);
              faultStatus = 'UNCAUGHT';
            }
          }
          return compileJsonParse(compileExpr(e.arguments[0], ctx), sh, ctx, faultMsg, faultStatus);
        }
        fail(`unsupported JSON.${m}`);
      }
      if (e.callee.type === 'MemberExpression' && e.callee.object.type === 'Identifier' &&
          !e.callee.computed && e.callee.property.type === 'Identifier') {
        const lidx = ctx.lookup(e.callee.object.name);
        if (lidx === undefined) fail(`unknown variable ${e.callee.object.name}`);
        const method = e.callee.property.name;
        const lty = ctx.localType(lidx);
        if (lty === 'bigint' && ENABLE_BIGINT) {
          if (method === 'toString') {
            return compileBigIntToString({ code: [0x20, ...uleb(lidx)], ty: 'bigint' }, e.arguments, ctx);
          }
          fail(`unsupported BigInt method ${method}`);
        }
        if (lty === 'str') {
          return compileStringMethod(method, lidx, e.arguments, ctx);
        }
        if (lty === 'map' || lty === 'set') {
          return compileMapSetMethod(lty, lidx, method, e.arguments, ctx);
        }
        if (lty === 'dynarr' && method === 'forEach') {
          if (e.arguments.length !== 1) fail('forEach expects one callback argument');
          return compileDynArrForEach(lidx, e.arguments[0], ctx);
        }
        if (lty === 'f64') {
          if (ENABLE_NUMBER_FORMATS && (method === 'toFixed' || method === 'toPrecision' ||
              method === 'toExponential' || method === 'toString')) {
            return compileNumberFormatCall(method, { code: [0x20, ...uleb(lidx)], ty: 'f64' }, e.arguments, ctx);
          }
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
        if (method === 'sort') return compileArraySort(lidx, e.arguments, ctx);
        if (method !== 'push' && method !== 'pop') fail(`unsupported array method ${method}`);
        const lg = (i) => [0x20, ...uleb(i)];
        const ls = (i) => [0x21, ...uleb(i)];
        if (method === 'push') {
          if (e.arguments.length !== 1) fail('push expects exactly one argument');
          const v = compileExpr(e.arguments[0], ctx);
          let vcode = v.code;
          if (v.ty === 'fn' || v.ty === 'array') vcode = [...v.code, 0xbf];
          else if (v.ty !== 'f64') fail('push value must be a number, function, or array');
          const tP = ctx.temp('i64'), tLen = ctx.temp('i32'), tV = ctx.temp('f64');
          const tCap = ctx.temp('i32'), tNP = ctx.temp('i64'), tI = ctx.temp('i32');
          const ldo = uleb(lidx);
          const code = [];
          code.push(...vcode, ...ls(tV));
          code.push(...lg(lidx), ...ls(tP));
          code.push(...lg(tP), 0x28, 0x02, 0x00, ...ls(tLen));
          // if (len == cap) grow: copy to new bp, double cap, update heap and local
          code.push(...lg(tLen), ...lg(tP), ...I64(4), I64_ADD, 0x28, 0x02, 0x00, 0x46, 0x04, 0x40);
          code.push(...lg(tP), ...I64(4), I64_ADD, 0x28, 0x02, 0x00, 0x41, 0x01, 0x74, ...ls(tCap)); // cap = oldcap*2
          if (ENABLE_GC) {
            // size = 8 + cap*8; data slots = cap
            code.push(...gcAllocToLocal(ctx, tNP,
              [ ...I64(8), ...lg(tCap), I64_EXT, ...I64(3), I64_SHL, I64_ADD ],
              ARRAY_HEADER, [ ...lg(tCap), I64_EXT ]));
          } else {
            code.push(0x23, 0x00, ...ls(tNP));
          }
          code.push(...lg(tNP), ...lg(tLen), 0x36, 0x02, 0x00); // new.len
          code.push(...lg(tNP), ...I64(4), I64_ADD, ...lg(tCap), 0x36, 0x02, 0x00); // new.cap
          if (ENABLE_RUNTIME_LIMITS && !ENABLE_GC) {
            const tML = ctx.temp('i64'), tEnd = ctx.temp('i64');
            code.push(...I64(CFG_MEM_LIMIT), 0x29, 0x03, 0x00, ...ls(tML));
            code.push(...lg(tML), 0x50, 0x45);
            code.push(...lg(tNP), ...I64(8), I64_ADD, ...lg(tCap), I64_EXT, ...I64(3), I64_SHL, I64_ADD, ...ls(tEnd));
            code.push(...lg(tEnd), ...lg(tML), 0x55, 0x71, 0x04, 0x40);
            code.push(...emitTerminalOutcome(ctx, 'MEMORY_LIMIT', 'memory limit exceeded'));
            code.push(0x0b);
          }
          code.push(0x41, 0x00, ...ls(tI));
          code.push(0x02, 0x40, 0x03, 0x40); // block exit; loop
          code.push(...lg(tI), ...lg(tLen), 0x48, 0x45, 0x0d, 0x01); // if !(i < len) br exit
          code.push(...lg(tNP), ...I64(8), I64_ADD, ...lg(tI), I64_EXT, ...I64(3), I64_SHL, I64_ADD);
          code.push(...lg(tP), ...I64(8), I64_ADD, ...lg(tI), I64_EXT, ...I64(3), I64_SHL, I64_ADD, 0x2b, 0x03, 0x00);
          code.push(0x39, 0x03, 0x00);
          code.push(...lg(tI), 0x41, 0x01, 0x6a, ...ls(tI));
          code.push(0x0c, 0x00, 0x0b, 0x0b); // br loop; end loop; end block
          // heap = np + 8 + cap*8 (v1 only)
          if (!ENABLE_GC) code.push(...lg(tNP), ...I64(8), I64_ADD, ...lg(tCap), I64_EXT, ...I64(3), I64_SHL, I64_ADD, 0x24, 0x00);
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
      if (e.callee.type === 'MemberExpression' && e.callee.computed && e.callee.object.type === 'Identifier') {
        const objLidx = ctx.lookup(e.callee.object.name);
        if (objLidx !== undefined && ctx.localType(objLidx) === 'array') {
          const obj = compileExpr(e.callee, ctx);
          return compileClosureCall([...obj.code, 0xbd], e.arguments, ctx);
        }
      }
      if (e.callee.type !== 'Identifier') fail('only direct function calls supported');
      const name = e.callee.name;
      const closureVar = ctx.lookup(name);
      if (closureVar !== undefined && ctx.localType(closureVar) === 'fn') {
        return compileClosureCall([0x20, ...uleb(closureVar)], e.arguments, ctx);
      }
      if (!funcIndex.has(name)) fail(`unknown function ${name}`);
      const fn = funcs[funcIndex.get(name)];
      const nparams = fn.node.params.length;
      const fixedCount = fn.fixedCount;
      if (e.arguments.some((a) => a.type === 'SpreadElement')) {
        return compileDirectCallWithSpread(fn, name, e.arguments, ctx);
      }
      if (e.arguments.length > fixedCount && !fn.hasRest) fail(`arity mismatch calling ${name}`);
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
      code.push(...gcSpillCode(ctx), 0x10, ...uleb(wasmFuncIndex(funcIndex.get(name))));
      return { code, ty: 'f64' };
    }
    case 'FunctionExpression':
    case 'ArrowFunctionExpression':
      return compileClosureValue(e, ctx);
    case 'NewExpression': {
      if (ENABLE_BIGINT && e.callee.type === 'Identifier' && e.callee.name === 'BigInt') {
        fail('new BigInt is a compile reject');
      }
      if (e.callee.type === 'Identifier' && (e.callee.name === 'Map' || e.callee.name === 'Set')) {
        const kind = e.callee.name === 'Map' ? 'map' : 'set';
        return compileMapConstructor(kind, e.arguments, ctx);
      }
      if (e.callee.type === 'Identifier' && e.callee.name === 'Error') {
        if (e.arguments.length > 1) fail('new Error expects at most one message argument');
        if (e.arguments.length === 0) return compileStringLiteral('', ctx) && { code: compileStringLiteral('', ctx).code, ty: 'error' };
        const m = compileExpr(e.arguments[0], ctx);
        if (m.ty !== 'str') fail('new Error(message) requires a string message');
        return { code: m.code, ty: 'error' };
      }
      fail(`unsupported constructor ${e.callee.type === 'Identifier' ? e.callee.name : ''}`);
    }
    case 'AssignmentExpression': {
      if (e.left.type === 'MemberExpression') {
        if (e.operator !== '=') fail('compound member assignment unsupported');
        if (e.left.object.type === 'Identifier' && !e.left.computed && e.left.property.type === 'Identifier') {
          const ridx = ctx.lookup(e.left.object.name);
          if (ridx === undefined) fail(`unknown variable ${e.left.object.name}`);
          const rty = ctx.localType(ridx);
          if (rty.startsWith('rec:')) {
            const sh = recordShapeOf(rty);
            const fi = sh ? sh.fields.findIndex(f => f.name === e.left.property.name) : -1;
            if (fi < 0) fail(`unknown record property ${e.left.property.name} on ${e.left.object.name}`);
            const f = sh.fields[fi];
            const v = compileExpr(e.right, ctx);
            const vf = fieldValueToF64(v, f.type);
            // result value is the assigned value (number/boolean/pointer as its static type)
            const resTy = fieldTypeResultTy(f.type);
            if (resTy === 'f64' && v.ty === 'i32') {
              const tv = uleb(ctx.temp('f64'));
              return { code: [...v.code, 0xb7, 0x21, ...tv, 0x20, ...uleb(ridx), 0x20, ...tv, 0x39, 0x03, ...uleb(fi * 8), 0x20, ...tv], ty: 'f64' };
            }
            if (v.ty === 'f64') {
              const tv = uleb(ctx.temp('f64'));
              return { code: [...v.code, 0x21, ...tv, 0x20, ...uleb(ridx), 0x20, ...tv, 0x39, 0x03, ...uleb(fi * 8), 0x20, ...tv], ty: 'f64' };
            }
            if (v.ty === 'str' || v.ty.startsWith('rec:') || v.ty.startsWith('arr:') || v.ty === 'array' || v.ty === 'sarr') {
              const tv = uleb(ctx.temp('f64'));
              return { code: [...v.code, 0xbf, 0x21, ...tv, 0x20, ...uleb(ridx), 0x20, ...tv, 0x39, 0x03, ...uleb(fi * 8), 0x20, ...tv, 0xbd], ty: v.ty };
            }
            if (v.ty === 'i32') {
              // boolean field: store as f64 and return i32
              const ti = uleb(ctx.temp('i32'));
              return { code: [...v.code, 0x21, ...ti, 0x20, ...uleb(ridx), 0x20, ...ti, 0xb7, 0x39, 0x03, ...uleb(fi * 8), 0x20, ...ti], ty: 'i32' };
            }
            fail(`unsupported record assignment value type ${v.ty}`);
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
        let avcode = v.code;
        if (v.ty === 'fn') avcode = [...v.code, 0xbf];
        else if (v.ty !== 'f64') fail('array element assignment currently needs number');
        const tp = ctx.temp('f64');
        const tv = uleb(tp);
        const tii = ctx.temp('i32');
        const ti = uleb(tii);
        const base = [0x20, ...uleb(lidx)];
        return {
          code: [
            ...idxCode, 0x21, ...ti,
            ...avcode, 0x21, ...tv,
            ...boundsCheck(base, tii, ctx),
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
      if (ENABLE_BIGINT && lty === 'bigint') {
        if (e.operator === '>>>=') fail('>>>= on a bigint is a compile reject');
        const opMap = { '+=': '+', '-=': '-', '*=': '*', '/=': '/', '%=': '%', '**=': '**',
          '&=': '&', '|=': '|', '^=': '^', '<<=': '<<', '>>=': '>>' };
        const bop = opMap[e.operator];
        if (!bop) fail(`unsupported BigInt compound assignment ${e.operator}`);
        if (bop === '**' && isNegativeBigIntLiteral(e.right)) {
          fail('BigInt exponent must be non-negative (R-14 literal reject)');
        }
        const v = compileExpr(e.right, ctx);
        if (v.ty !== 'bigint') {
          return {
            code: [0x20, ...idx, 0x1a, ...v.code, 0x1a,
                   ...faultCode(ctx, 'cannot mix BigInt and other types', 0, 'UNCAUGHT')],
            ty: 'bigint',
          };
        }
        const lhs = { code: [0x20, ...idx], ty: 'bigint' };
        const r = compileBigBinaryMethod(bop, lhs, v, ctx);
        return { code: [...r.code, ...wS(lidx), ...wL(lidx)], ty: 'bigint' };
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
  if (!ENABLE_GC) return compileStmtInner(st, ctx, out);
  const tempStart = ctx.localCount;
  compileStmtInner(st, ctx, out);
  // Clear statement temporaries/block-scoped bindings from the root frame:
  // stale slots must never act as roots on later safepoints.
  for (let i = tempStart; i < ctx.localCount; i++) {
    if (wasmValtype(ctx.localTypes[i]) === 0x7f) continue;
    out.push(...gcZeroLocal(ctx, i));
  }
}

function compileStmtInner(st, ctx, out) {
  if (st && st.loc && st.loc.start && st.loc.start.line) currentLine = st.loc.start.line;
  switch (st.type) {
    case 'VariableDeclaration': {
      for (const d of st.declarations) {
        if (d.id.type === 'ObjectPattern') {
          if (!d.init) fail('record destructuring needs an initializer');
          const v = compileExpr(d.init, ctx);
          if (!v.ty.startsWith('rec:')) fail('record destructuring needs a known record');
          const sh = recordShapeOf(v.ty);
          const fields = sh.fields;
          const tp = ctx.temp('i64');
          out.push(...v.code, 0x21, ...uleb(tp));
          for (const prop of d.id.properties) {
            if (prop.type !== 'Property' || prop.computed || prop.value.type !== 'Identifier') fail('only flat record destructuring supported');
            let key;
            if (prop.key.type === 'Identifier') key = prop.key.name;
            else if (prop.key.type === 'Literal') key = String(prop.key.value);
            else fail('unsupported destructuring key');
            const fi = fields.findIndex(f => f.name === key);
            if (fi < 0) fail(`unknown record property ${key} in destructuring`);
            const lidx = ctx.lookup(prop.value.name);
            if (lidx === undefined) fail(`unknown variable ${prop.value.name}`);
            const f = fields[fi]; f._off = fi * 8;
            const loaded = fieldLoadCode([0x20, ...uleb(tp)], f);
            ctx.setLocalType(lidx, loaded.ty);
            out.push(...loaded.code, 0x21, ...uleb(lidx));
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
          out.push(0x44, ...f64bytes(0), ...emitFunctionExitCharge(), ...gcFrameExitCode(ctx), 0x0f);
        } else {
          const v = compileExpr(st.argument, ctx);
          if (v.ty === 'f64') out.push(...v.code, ...emitFunctionExitCharge(), ...gcFrameExitCode(ctx), 0x0f);
          else if (v.ty === 'i32') out.push(...v.code, 0xb7, ...emitFunctionExitCharge(), ...gcFrameExitCode(ctx), 0x0f);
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
    case 'ThrowStatement': {
      if (!st.argument || st.argument.type !== 'NewExpression') fail('throw requires new Error(...)');
      const v = compileExpr(st.argument, ctx);
      if (v.ty !== 'error') fail('throw requires new Error(message)');
      if (ctx.throwStack.length) {
        const tgt = ctx.throwStack[ctx.throwStack.length - 1];
        out.push(...v.code, 0x21, ...uleb(tgt.errLocal));
        out.push(0x41, 0x01, 0x21, ...uleb(tgt.thrownLocal));
        const depth = ctx.nest - 1 - tgt.exitIdx;
        out.push(0x0c, ...uleb(depth));
      } else {
        out.push(...v.code, 0x1a);
        const arg0 = st.argument && st.argument.arguments ? st.argument.arguments[0] : null;
        const msg = (arg0 && arg0.type === 'Literal' && typeof arg0.value === 'string') ? arg0.value : 'uncaught error';
        out.push(...emitOutcomeAndReturn(ctx, 'UNCAUGHT', msg));
      }
      break;
    }
    case 'TryStatement': {
      if (st.finalizer && st.handler && st.finalizer.body) {
        // supported: try/catch/finally, try/catch, try/finally
      }
      const tThrown = ctx.temp('i32');
      const tErr = ctx.temp('i64');
      out.push(0x41, 0x00, 0x21, ...uleb(tThrown));
      out.push(0x02, 0x40);
      const exitIdx = ctx.nest; ctx.nest += 1;
      ctx.throwStack.push({ exitIdx, errLocal: tErr, thrownLocal: tThrown });
      compileStmt(st.block, ctx, out);
      ctx.throwStack.pop();
      ctx.nest -= 1; out.push(0x0b);
      if (st.handler) {
        out.push(0x20, ...uleb(tThrown), 0x04, 0x40); ctx.nest += 1;
        if (st.handler.param) {
          if (st.handler.param.type !== 'Identifier') fail('catch parameter must be an identifier');
          ctx.enterScope();
          const li = ctx.temp('error');
          ctx.scopes[ctx.scopes.length - 1].set(st.handler.param.name, li);
          ctx.localTypes[li] = 'error';
          out.push(0x20, ...uleb(tErr), 0x21, ...uleb(li));
          compileStmt(st.handler.body, ctx, out);
          ctx.exitScope();
        } else {
          compileStmt(st.handler.body, ctx, out);
        }
        ctx.nest -= 1; out.push(0x0b);
      }
      if (st.finalizer) compileStmt(st.finalizer, ctx, out);
      if (!st.handler) {
        if (ctx.throwStack.length) {
          const outer = ctx.throwStack[ctx.throwStack.length - 1];
          out.push(0x20, ...uleb(tThrown), 0x04, 0x40); ctx.nest += 1;
          out.push(0x20, ...uleb(tErr), 0x21, ...uleb(outer.errLocal));
          out.push(0x41, 0x01, 0x21, ...uleb(outer.thrownLocal));
          out.push(0x0c, ...uleb(ctx.nest - 1 - outer.exitIdx));
          ctx.nest -= 1; out.push(0x0b);
        } else {
          out.push(0x20, ...uleb(tThrown), 0x04, 0x40, 0x00, 0x0b);
        }
      }
      break;
    }
    case 'BreakStatement': {
      if (!ctx.loops.length) fail('break outside loop/switch');
      const lc = ctx.loops[ctx.loops.length - 1];
      out.push(0x0c, ...uleb(ctx.nest - 1 - lc.breakIdx));
      break;
    }
    case 'ContinueStatement': {
      let lc = null;
      for (let i = ctx.loops.length - 1; i >= 0; i--) {
        if (ctx.loops[i].continueIdx !== null && ctx.loops[i].continueIdx !== undefined) { lc = ctx.loops[i]; break; }
      }
      if (!lc) fail('continue outside loop');
      out.push(0x0c, ...uleb(ctx.nest - 1 - lc.continueIdx));
      break;
    }
    case 'SwitchStatement': {
      const disc = compileExpr(st.discriminant, ctx);
      let discTy = disc.ty;
      let discCode = disc.code;
      if (discTy === 'i32') { /* keep */ }
      else if (discTy !== 'f64' && discTy !== 'str') fail(`switch discriminant type ${discTy} unsupported`);
      const tDisc = ctx.temp(discTy);
      const lg = (i) => [0x20, ...uleb(i)];
      out.push(...discCode, 0x21, ...uleb(tDisc));
      const cases = st.cases || [];
      const N = cases.length;
      out.push(0x02, 0x40);
      const exitIdx = ctx.nest; ctx.nest += 1;
      const labels = new Array(N);
      for (let i = N - 1; i >= 0; i--) {
        out.push(0x02, 0x40);
        labels[i] = ctx.nest; ctx.nest += 1;
      }
      // dispatch inside innermost block
      for (let i = 0; i < N; i++) {
        const c = cases[i];
        if (!c.test) continue;
        const tv = compileExpr(c.test, ctx);
        let testOkCode;
        if (discTy === 'str') {
          if (tv.ty !== 'str') fail('switch string discriminant requires string case labels');
          const eq = compileStringEq({ code: [0x20, ...uleb(tDisc)], ty: 'str' }, tv, false, ctx);
          testOkCode = eq.code;
        } else {
          let a = { code: [0x20, ...uleb(tDisc)], ty: discTy };
          let b = tv;
          if (a.ty === 'i32' && b.ty === 'f64') { a = { code: [...a.code, 0xb7], ty: 'f64' }; }
          else if (a.ty === 'f64' && b.ty === 'i32') { b = { code: [...b.code, 0xb7], ty: 'f64' }; }
          if (a.ty !== b.ty) fail(`switch case type mismatch (${a.ty} vs ${b.ty})`);
          testOkCode = [...a.code, ...b.code, a.ty === 'f64' ? 0x61 : 0x46];
        }
        out.push(...testOkCode, 0x04, 0x40);
        // inside if adds one block nesting
        const depth = ctx.nest - labels[i]; // ctx.nest+1 if opened -1 - label
        out.push(0x0c, ...uleb(depth));
        out.push(0x0b);
      }
      const defIdx = cases.findIndex(c => !c.test);
      if (defIdx >= 0) out.push(0x0c, ...uleb(ctx.nest - 1 - labels[defIdx]));
      else out.push(0x0c, ...uleb(ctx.nest - 1 - exitIdx));
      // close clause blocks in source order and emit bodies (fallthrough)
      for (let i = 0; i < N; i++) {
        ctx.nest -= 1;
        out.push(0x0b);
        ctx.loops.push({ breakIdx: exitIdx, continueIdx: null });
        for (const s2 of cases[i].consequent || []) compileStmt(s2, ctx, out);
        ctx.loops.pop();
      }
      ctx.nest -= 1;
      out.push(0x0b); // end exit block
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
  body.push(...emitFunctionEntry(ctx));
  for (const st of stmts) compileStmt(st, ctx, body);
  if (!isStart) {
    // ensure f64 result even if a path falls through
    const last = stmts[stmts.length - 1];
    if (!last || last.type !== 'ReturnStatement') body.push(0x44, ...f64bytes(0));
  }
  if (ENABLE_GC) body.push(...gcFrameExitCode(ctx));
  body.push(0x0b);
  if (ENABLE_GC) {
    const frameBytes = ctx.localTypes.length * 8;
    body.unshift(...gcFrameEnterCode(ctx, frameBytes));
  }
  // locals declaration: all locals are f64
  const localDecl = encodeLocalDecls(ctx, isStart ? 0 : node.params.length);
  const fnBody = [...localDecl, ...body];
  if (process.env.DEBUG_GC) console.error('FUNC', isStart, ctx.localTypes);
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
  if (ENABLE_GC) {
    const frameBytes = ctx.localTypes.length * 8;
    body.unshift(...gcFrameEnterCode(ctx, frameBytes));
  }
  body.push(0x0b);
  const localDecl = encodeLocalDecls(ctx, 0);
  const fnBody = [...localDecl, ...body];
  if (process.env.DEBUG_GC) console.error('START', ctx.localTypes);
  return [...uleb(fnBody.length), ...fnBody];
}

// ---- compile bodies (closures may append synthetic functions) -------------
const originalFuncCount = funcs.length;
const codeBodies = [];
for (let i = 0; i < originalFuncCount; i++) codeBodies[i] = compileFunction(funcs[i].node, false, funcs[i]);
const startBody = compileStart();
for (let i = originalFuncCount; i < funcs.length; i++) codeBodies[i] = compileFunction(funcs[i].node, false, funcs[i]);
const startIndex = funcs.length;
exportsList.push({ name: '_start', idx: wasmFuncIndex(startIndex), kind: 0x00 });
exportsList.push({ name: 'memory', idx: 0, kind: 0x02 });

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
const importSec = [];
if (importTypes.length) {
  importSec.push(...uleb(importTypes.length));
  for (const imp of importTypes) {
    importSec.push(...str('zksandbox'), ...str(imp.name), 0x00, ...uleb(imp.typeIdx));
  }
}

const codeSec = [...uleb(funcs.length + 1)];
for (let i = 0; i < funcs.length; i++) codeSec.push(...codeBodies[i]);
codeSec.push(...startBody);

// memory section: memory64-only (flag 0x04), 16 pages min (fixed arena; memory.grow is F-04.2c3)
const memSec = [...uleb(1), 0x04, ...uleb64((ENABLE_RUNTIME_ABI || ENABLE_GC) ? 1024 : ((usesOutputSlot || ENABLE_RUNTIME_LIMITS) ? 32 : 16))];
// global section: one mutable i64 heap pointer. The runtime ABI image keeps the
// runtime's own logical heap (external Memory64 starting at HEAP_START=1024) in
// the low region and starts lowered-script allocations above it at 16 MiB.
const scriptHeapStart = ENABLE_RUNTIME_ABI ? 0x1000000 : 1024;
const globalSec = [...uleb(usesOutputSlot ? 2 : 1), 0x7e, 0x01, ...I64(scriptHeapStart), 0x0b];
if (usesOutputSlot) globalSec.push(0x7e, 0x01, ...I64(0), 0x0b);

const zksandboxMeta = [...str('.zksandbox'), ...Buffer.from('{"v":1}', 'utf8')];
const wasm = [
  0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00,
  ...section(1, typeSec),
  ...(importSec.length ? section(2, importSec) : []),
  ...section(3, funcSec),
  ...section(5, memSec),
  ...section(6, globalSec),
  ...section(7, expSec),
  ...section(10, codeSec),
  ...section(0, zksandboxMeta),
];
fs.writeFileSync(out, Buffer.from(wasm));
