#!/usr/bin/env node
// F-08d bundle scan: the verifier wasm has no prover-only imports/symbols and
// exports only the minimal memory/ABI surface used by the browser+node harnesses.
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const __dirname = path.dirname(fileURLToPath(import.meta.url));

function readU32LEB(bytes, p) {
  let r = 0, s = 0;
  for (;;) {
    const b = bytes[p++];
    if (b === undefined) throw new Error('truncated LEB');
    r |= (b & 0x7f) * 2 ** s;
    if (!(b & 0x80)) return [r, p];
    s += 7;
  }
}

export function scanWasm(bytes) {
  const problems = [];
  if (bytes.length < 8 || bytes[0] !== 0 || bytes[1] !== 0x61 || bytes[2] !== 0x73 || bytes[3] !== 0x6d) {
    problems.push('not a wasm binary');
    return { problems, exports: [], imports: 0 };
  }
  let p = 8;
  let imports = 0;
  const exports = [];
  while (p < bytes.length) {
    const id = bytes[p++];
    let len;
    [len, p] = readU32LEB(bytes, p);
    const end = p + len;
    if (id === 2) { // import section
      let q = p, n;
      [n, q] = readU32LEB(bytes, q);
      imports += n;
    } else if (id === 7) { // export section
      let q = p, n;
      [n, q] = readU32LEB(bytes, q);
      for (let i = 0; i < n; i++) {
        let l;
        [l, q] = readU32LEB(bytes, q);
        const name = Buffer.from(bytes.subarray(q, q + l)).toString('utf8');
        q += l;
        const kind = bytes[q++];
        let idx;
        [idx, q] = readU32LEB(bytes, q);
        exports.push({ name, kind, idx });
      }
    }
    p = end;
  }
  if (imports !== 0) problems.push(`wasm has ${imports} imports (expected none; no WASI/prover imports)`);
  const allowed = new Set([
    'memory', 'zks_alloc', 'zks_free', 'zks_verify', 'zks_result_ptr', 'zks_result_len',
  ]);
  for (const e of exports) {
    if (!allowed.has(e.name)) problems.push(`unexpected export: ${e.name}`);
  }
  for (const req of allowed) {
    if (!exports.some((e) => e.name === req)) problems.push(`missing required export: ${req}`);
  }
  const forbidden = [
    'prove_instance', 'prove_execution', 'prove_instance_with_max_cycles',
    'prove_detailed', 'ProverError', 'TraceHook', 'trace_hook', 'prove.rs',
    'om-prover', 'prover', 'prove_', 'keygen_from_elf', 'prove_pre',
    '__wbindgen', 'wasm-bindgen', 'wasi_snapshot',
  ];
  // Check both raw bytes and ASCII strings; also reject a standalone "prove" token.
  const ascii = bytes.toString('latin1');
  for (const needle of forbidden) {
    if (ascii.includes(needle)) problems.push(`forbidden prover/host marker in wasm: ${needle}`);
  }
  if (/(^|[^a-z])prove([^a-z]|$)/.test(ascii)) {
    problems.push('forbidden prover-only symbol/string token "prove" in wasm');
  }
  return { problems, exports, imports };
}

export function main() {
  const wasmPath = process.argv[2] ? path.resolve(process.argv[2]) : path.join(__dirname, 'verifier.wasm');
  const bytes = fs.readFileSync(wasmPath);
  const { problems, exports, imports } = scanWasm(new Uint8Array(bytes));
  if (problems.length) {
    for (const p of problems) console.log(`FAIL [scan] ${p}`);
    console.log('RESULT [scan]: FAIL');
    process.exitCode = 1;
    return;
  }
  console.log(`ok   [scan] ${path.basename(wasmPath)}: ${bytes.length} bytes, imports=${imports}, exports=${exports.map((e) => e.name).join(',')}`);
  console.log('ok   [scan] no prover-only imports/symbols/markers found');
  console.log('RESULT [scan]: PASS');
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main();
}
