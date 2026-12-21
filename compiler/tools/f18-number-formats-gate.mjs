#!/usr/bin/env node
// F-18c strict gate for Annex D.4 `number-formats`: independent from-spec
// oracle vectors, Rust runtime-helper differential calls, lowering under the
// 2.0.0 extension, validator reject/activation checks, and v1 corpus guard.
import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { outputHash, REPO_ROOT } from './vector-loader.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const V2 = path.join(REPO_ROOT, 'vectors/extensions');
const LOWER = path.join(HERE, 'lower/lower.mjs');
const ORACLE = path.join(HERE, 'f18-number-formats-oracle.py');
const CONFORMANCE = path.join(V2, 'number-formats');
const REJECTS = path.join(V2, 'number-formats-reject');

function fail(msg) { console.error(`F-18 NUMBER-FORMATS FAIL: ${msg}`); process.exit(1); }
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
  const tmp = fs.mkdtempSync(path.join(process.env.TMPDIR || '/tmp', 'f18-lower-'));
  const out = path.join(tmp, 'out.wasm');
  const r = spawnSync('node', [LOWER, scriptPath, out], {
    encoding: 'utf8',
    env: { ...process.env, ZKVM_RUNTIME_ABI: '1', ZKVM_LANGUAGE_EXTENSIONS: 'number-formats' },
  });
  const ok = r.status === 0 && fs.existsSync(out) && fs.statSync(out).size > 0;
  fs.rmSync(tmp, { recursive: true, force: true });
  if (!ok) fail(`${name}: lowering failed under number-formats: ${(r.stderr || r.stdout || '').trim()}`);
}

const confDirs = fs.existsSync(CONFORMANCE)
  ? fs.readdirSync(CONFORMANCE).map((n) => path.join(CONFORMANCE, n)).filter((p) => fs.statSync(p).isDirectory()).sort()
  : [];
if (confDirs.length === 0) fail('no conformance vectors');
let oraclePass = 0;
const calls = [];
const callLabels = [];
for (const dir of confDirs) {
  const { c, scriptPath } = loadCase(dir);
  if (c.class !== 'number-formats') fail(`${dir}: bad class ${c.class}`);
  if (c.expected_status !== 'OK') fail(`${c.name}: expected_status must be OK`);
  const ref = runOracle(scriptPath);
  const outBytes = Buffer.from(ref.output_hex, 'hex');
  const got = outputHash(outBytes);
  if (got !== c.expected_output_hash) fail(`${c.name}: stale oracle hash got ${got} want ${c.expected_output_hash}`);
  if (c.oracle !== true) fail(`${c.name}: oracle must be true`);
  if (c.oracle_output !== undefined && c.oracle_output !== outBytes.toString('utf8')) fail(`${c.name}: oracle_output mismatch`);
  lowerExtension(scriptPath, c.name);
  for (const call of ref.calls) {
    calls.push(`${call.method} ${call.x} ${call.arg}`);
    callLabels.push(`${c.name}:${call.method}`);
  }
  oraclePass++;
}
// Rust implementation differential over every conversion call emitted by the oracle.
const rustIn = calls.join('\n') + '\n';
const rustRun = spawnSync('cargo', ['run', '-q', '-p', 'zkvm-number-formats', '--example', 'f18_convert'], {
  cwd: path.join(REPO_ROOT, 'compiler'), input: rustIn, encoding: 'utf8', maxBuffer: 64 << 20,
});
if (rustRun.status !== 0) fail(`rust differential helper failed: ${rustRun.stderr || rustRun.stdout}`);
const rustOut = (rustRun.stdout || '').trimEnd().split('\n');
if (rustOut.length !== calls.length) fail(`rust differential count ${rustOut.length} != ${calls.length}`);
// Re-evaluate the oracle to compare each call's expected status/value (kept in call records in order).
let ci = 0;
let rustCalls = 0;
for (const dir of confDirs) {
  const { c, scriptPath } = loadCase(dir);
  const ref = runOracle(scriptPath);
  for (const call of ref.calls) {
    const expect = `${call.status} ${call.value}`;
    if (rustOut[ci] !== expect) fail(`${callLabels[ci]} (${calls[ci]}): runtime got ${rustOut[ci]} want ${expect}`);
    ci++;
    rustCalls++;
  }
}
// Reject/activation checks via the subset validator CLI.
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
  const args = ['check', scriptPath, '--extensions', (c.validator_extensions || []).join(',')];
  const r = runValidator(args);
  if (r.status === 0) fail(`${c.name}: validator accepted banned construct`);
  if (!((r.stdout || '') + (r.stderr || '')).includes(c.rule)) fail(`${c.name}: expected rule ${c.rule}`);
  rejectPass++;
}
// Activation: v1 rejects toFixed as JS-B17; number-formats accepts it.
const tmp = path.join('/tmp', `f18-act-${process.pid}.js`);
fs.writeFileSync(tmp, 'const x = (1.25).toFixed(1);\n');
const v1 = runValidator(['check', tmp]);
const v2 = runValidator(['check', tmp, '--extensions', 'number-formats']);
try { fs.unlinkSync(tmp); } catch (_) {}
if (v1.status === 0 || !((v1.stdout || '') + (v1.stderr || '')).includes('JS-B17')) fail('v1 did not reject toFixed as JS-B17');
if (v2.status !== 0) fail('number-formats extension did not activate D.4');
// v1 corpus untouched guard.
const st = spawnSync('git', ['status', '--porcelain', '--', 'vectors'], { cwd: REPO_ROOT, encoding: 'utf8' });
if (st.status !== 0 || (st.stdout || '').trim() !== '') fail(`v1 vectors changed: ${st.stdout}`);
console.log(`F18 NUMBER-FORMATS PASS: conformance=${oraclePass} oracle_calls=${rustCalls} rust_diff=ok reject=${rejectPass} activation=ok v1_corpus=unchanged`);
