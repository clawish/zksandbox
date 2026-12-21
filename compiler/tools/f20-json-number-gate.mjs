#!/usr/bin/env node
// F-20 strict gate: canonical JSON number vectors vs independent exact-A.3
// oracle, execution through lowering (fast path + exact const-fold), constant
// outbound lowering shortcut check, runtime exact json_number tests, and v1
// corpus guard.
import fs from 'node:fs';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { lowerScript, executeWasm } from './vector-adapter.mjs';
import { outputHash, REPO_ROOT } from './vector-loader.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const LOWER = path.join(HERE, 'lower/lower.mjs');
const ORACLE = path.join(HERE, 'f20-json-number-oracle.py');
const VECTORS = path.join(REPO_ROOT, 'vectors/extensions/f20-json-number');
function fail(msg) { console.error(`F-20 JSON-NUMBER FAIL: ${msg}`); process.exit(1); }
function lowerToWasm(scriptPath, env) {
  const tmp = fs.mkdtempSync(path.join(process.env.TMPDIR || '/tmp', 'f20-lower-'));
  const out = path.join(tmp, 'out.wasm');
  const r = spawnSync('node', [LOWER, scriptPath, out], { encoding: 'utf8', env: { ...process.env, ...env } });
  const ok = r.status === 0 && fs.existsSync(out);
  const bytes = ok ? fs.readFileSync(out) : null;
  fs.rmSync(tmp, { recursive: true, force: true });
  if (!ok) fail(`lower failed for ${scriptPath}: ${(r.stderr || r.stdout || '').trim()}`);
  return bytes;
}
const dirs = fs.existsSync(VECTORS)
  ? fs.readdirSync(VECTORS).map((n) => path.join(VECTORS, n)).filter((p) => fs.statSync(p).isDirectory()).sort()
  : [];
if (!dirs.length) fail('no vectors');
let oraclePass = 0;
for (const dir of dirs) {
  const c = JSON.parse(fs.readFileSync(path.join(dir, 'case.json'), 'utf8'));
  const scriptPath = path.join(dir, c.script || 'script.js');
  const script = fs.readFileSync(scriptPath, 'utf8');
  if (c.class !== 'json-number') fail(`${c.name}: bad class ${c.class}`);
  const ref = spawnSync('python3', [ORACLE, scriptPath], { encoding: 'utf8', maxBuffer: 16 << 20 });
  if (ref.status !== 0) fail(`${c.name}: oracle failed: ${ref.stderr}`);
  const refBytes = Buffer.from(ref.stdout, 'utf8');
  const refHash = outputHash(refBytes);
  if (refHash !== c.expected_output_hash) fail(`${c.name}: stale oracle hash`);
  if (c.oracle_output !== undefined && c.oracle_output !== refBytes.toString('utf8')) fail(`${c.name}: oracle_output mismatch`);
  const lowered = lowerScript(script, c.name);
  if (lowered.error) fail(`${c.name}: ${lowered.error}`);
  const ex = await executeWasm(lowered.wasm);
  if (ex.trap) fail(`${c.name}: trap ${ex.trap}`);
  const gotHash = outputHash(ex.output);
  if (gotHash !== refHash) fail(`${c.name}: output mismatch got ${ex.output.toString()} want ${refBytes.toString()}`);
  oraclePass++;
}
// F-20b: constant outbound record must lower to a small direct JSON string
// (no inline compileNumberToString / runtime helper fallback), while a dynamic
// non-safe-number JSON.stringify uses the exact runtime helper import.
const outScript = path.join('/tmp', `f20-out-${process.pid}.js`);
fs.writeFileSync(outScript, '__call("outbound.request", [{"b": 2, "a": 1}]);\n__call("output.write", ["ok"]);\n');
const outWasm = lowerToWasm(outScript, { ZKVM_RUNTIME_ABI: '1' });
try { fs.unlinkSync(outScript); } catch (_) {}
if (outWasm.length > 1024) fail(`constant outbound lowering too large: ${outWasm.length} bytes`);
if (outWasm.includes(Buffer.from('zkrt_number_to_string'))) fail('constant outbound unexpectedly imports json number helper');
const dynScript = path.join('/tmp', `f20-dyn-${process.pid}.js`);
fs.writeFileSync(dynScript, 'let x = 1e21;\n__call("output.write", [JSON.stringify(x)]);\n');
const dynWasm = lowerToWasm(dynScript, { ZKVM_RUNTIME_ABI: '1' });
try { fs.unlinkSync(dynScript); } catch (_) {}
if (!dynWasm.includes(Buffer.from('zkrt_number_to_string'))) fail('dynamic JSON number fallback missing runtime exact helper import');
const rtTest = spawnSync('cargo', ['test', '-q', '-p', 'zkvm-runtime', '--test', 'rt2'], {
  cwd: path.join(REPO_ROOT, 'compiler'), encoding: 'utf8', maxBuffer: 16 << 20,
});
if (rtTest.status !== 0) fail(`runtime rt2 tests failed: ${rtTest.stderr || rtTest.stdout}`);
const st = spawnSync('git', ['status', '--porcelain', '--', 'vectors'], { cwd: REPO_ROOT, encoding: 'utf8' });
if (st.status !== 0 || (st.stdout || '').trim() !== '') fail(`v1 vectors changed: ${st.stdout}`);
console.log(`F20 JSON-NUMBER PASS: vectors=${oraclePass} oracle=${oraclePass} fastpath=ok outbound_const=${outWasm.length}B dynamic_helper=ok runtime_exact=ok v1_corpus=unchanged`);
