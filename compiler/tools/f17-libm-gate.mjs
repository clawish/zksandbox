#!/usr/bin/env node
// F-17b strict gate for the released Annex D.3 libm subset (`Math.cbrt`,
// `Math.hypot`): independent exact-Fraction oracle vectors, Rust runtime
// differential calls, lowering under the libm extension, validator rejects /
// activation, and v1 corpus guard.
import fs from 'node:fs';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { outputHash, REPO_ROOT } from './vector-loader.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const V2 = path.join(REPO_ROOT, 'vectors/extensions');
const LOWER = path.join(HERE, 'lower/lower.mjs');
const ORACLE = path.join(HERE, 'f17-libm-oracle.py');
const CONFORMANCE = path.join(V2, 'libm');
const REJECTS = path.join(V2, 'libm-reject');

function fail(msg) { console.error(`F-17 LIBM FAIL: ${msg}`); process.exit(1); }
function loadCase(dir) {
  const c = JSON.parse(fs.readFileSync(path.join(dir, 'case.json'), 'utf8'));
  const scriptPath = path.join(dir, c.script || 'script.js');
  return { c, scriptPath, script: fs.readFileSync(scriptPath, 'utf8') };
}
function runOracle(scriptPath) {
  const r = spawnSync('python3', [ORACLE, '--calls-json', scriptPath], { encoding: 'utf8', maxBuffer: 64 << 20 });
  if (r.status !== 0) fail(`oracle failed for ${scriptPath}: ${r.stderr}`);
  try { return JSON.parse(r.stdout); } catch (e) { fail(`oracle JSON: ${e.message}`); }
}
function lowerExtension(scriptPath, name) {
  const tmp = fs.mkdtempSync(path.join(process.env.TMPDIR || '/tmp', 'f17-lower-'));
  const out = path.join(tmp, 'out.wasm');
  const r = spawnSync('node', [LOWER, scriptPath, out], {
    encoding: 'utf8',
    env: { ...process.env, ZKVM_RUNTIME_ABI: '1', ZKVM_LANGUAGE_EXTENSIONS: 'libm' },
  });
  const ok = r.status === 0 && fs.existsSync(out) && fs.statSync(out).size > 0;
  fs.rmSync(tmp, { recursive: true, force: true });
  if (!ok) fail(`${name}: lowering failed under libm: ${(r.stderr || r.stdout || '').trim()}`);
}

const confDirs = fs.existsSync(CONFORMANCE)
  ? fs.readdirSync(CONFORMANCE).map((n) => path.join(CONFORMANCE, n)).filter((p) => fs.statSync(p).isDirectory()).sort()
  : [];
if (confDirs.length === 0) fail('no conformance vectors');
let oraclePass = 0;
const calls = [];
const callLabels = [];
const results = [];
for (const dir of confDirs) {
  const { c, scriptPath } = loadCase(dir);
  if (c.class !== 'libm') fail(`${dir}: bad class ${c.class}`);
  if (c.expected_status !== 'OK') fail(`${c.name}: expected_status must be OK`);
  const ref = runOracle(scriptPath);
  const outBytes = Buffer.from(ref.output_hex, 'hex');
  const got = outputHash(outBytes);
  if (got !== c.expected_output_hash) fail(`${c.name}: stale oracle hash got ${got} want ${c.expected_output_hash}`);
  if (c.oracle !== true) fail(`${c.name}: oracle must be true`);
  if (c.oracle_output !== undefined && c.oracle_output !== outBytes.toString('utf8')) fail(`${c.name}: oracle_output mismatch`);
  lowerExtension(scriptPath, c.name);
  for (const call of ref.calls) {
    calls.push(`${call.method} ${call.args.join(' ')}`.trim());
    callLabels.push(`${c.name}:${call.method}`);
    results.push(call.result);
  }
  oraclePass++;
}
const rustIn = calls.join('\n') + '\n';
const rustRun = spawnSync('cargo', ['run', '-q', '-p', 'zkvm-libm', '--example', 'f17_eval'], {
  cwd: path.join(REPO_ROOT, 'compiler'), input: rustIn, encoding: 'utf8', maxBuffer: 64 << 20,
});
if (rustRun.status !== 0) fail(`rust differential helper failed: ${rustRun.stderr || rustRun.stdout}`);
const rustOut = (rustRun.stdout || '').trimEnd().split('\n');
if (rustOut.length !== calls.length) fail(`rust differential count ${rustOut.length} != ${calls.length}`);
for (let i = 0; i < calls.length; i++) {
  if (rustOut[i] !== results[i]) fail(`${callLabels[i]} (${calls[i]}): runtime got ${rustOut[i]} want ${results[i]}`);
}
const zksBin = [path.join(REPO_ROOT, 'compiler/target/debug/zksandbox'), path.join(REPO_ROOT, 'compiler/target/release/zksandbox')].find((p) => fs.existsSync(p));
function runValidator(args) {
  return zksBin
    ? spawnSync(zksBin, args, { encoding: 'utf8' })
    : spawnSync('cargo', ['run', '-q', '-p', 'zkvm-subset', '--bin', 'zksandbox', '--', ...args], { cwd: path.join(REPO_ROOT, 'compiler'), encoding: 'utf8' });
}
const rejDirs = fs.existsSync(REJECTS)
  ? fs.readdirSync(REJECTS).map((n) => path.join(REJECTS, n)).filter((p) => fs.statSync(p).isDirectory()).sort()
  : [];
let rejectPass = 0;
for (const dir of rejDirs) {
  const { c, scriptPath } = loadCase(dir);
  if (c.reject_kind !== 'validator') fail(`${c.name}: only validator rejects supported`);
  const r = runValidator(['check', scriptPath, '--extensions', (c.validator_extensions || []).join(',')]);
  if (r.status === 0) fail(`${c.name}: validator accepted banned construct`);
  if (!((r.stdout || '') + (r.stderr || '')).includes(c.rule)) fail(`${c.name}: expected rule ${c.rule}`);
  rejectPass++;
}
const tmp = path.join('/tmp', `f17-act-${process.pid}.js`);
fs.writeFileSync(tmp, 'const x = Math.cbrt(27); const y = Math.hypot(3, 4);\n');
const v1 = runValidator(['check', tmp]);
const v2 = runValidator(['check', tmp, '--extensions', 'libm']);
try { fs.unlinkSync(tmp); } catch (_) {}
if (v1.status === 0 || !((v1.stdout || '') + (v1.stderr || '')).includes('JS-B17')) fail('v1 did not reject libm subset as JS-B17');
if (v2.status !== 0) fail('libm extension did not activate the established subset');
const st = spawnSync('git', ['status', '--porcelain', '--', 'vectors'], { cwd: REPO_ROOT, encoding: 'utf8' });
if (st.status !== 0 || (st.stdout || '').trim() !== '') fail(`v1 vectors changed: ${st.stdout}`);
console.log(`F17 LIBM PASS: conformance=${oraclePass} oracle_calls=${calls.length} rust_diff=ok reject=${rejectPass} activation=ok v1_corpus=unchanged`);
