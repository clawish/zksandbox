#!/usr/bin/env node
// F-16 strict gate: gc extension conformance (output/status identity vs the
// no-GC lowering reference, repeated byte-identical runs), gc reject/activation
// checks, v1 corpus guard, and deterministic collector stress/limit tests.
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { outputHash, REPO_ROOT } from './vector-loader.mjs';
import { executeWasm } from './vector-adapter.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const LOWER = path.join(HERE, 'lower/lower.mjs');
const GC_DIR = path.join(REPO_ROOT, 'vectors/extensions/gc');
const GC_REJECT = path.join(REPO_ROOT, 'vectors/extensions/gc-reject');
function fail(msg) { console.error(`F-16 GC FAIL: ${msg}`); process.exit(1); }
function loadCase(dir) {
  const c = JSON.parse(fs.readFileSync(path.join(dir, 'case.json'), 'utf8'));
  const scriptPath = path.join(dir, c.script || 'script.js');
  return { c, scriptPath };
}
function lowerToWasm(scriptPath, extensions) {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'f16-gc-lower-'));
  const out = path.join(tmp, 'out.wasm');
  const r = spawnSync('node', [LOWER, scriptPath, out], {
    encoding: 'utf8',
    env: {
      ...process.env,
      ZKVM_RUNTIME_LIMITS: '1',
      ZKVM_LANGUAGE_EXTENSIONS: extensions,
    },
  });
  if (r.status !== 0 || !fs.existsSync(out)) {
    fs.rmSync(tmp, { recursive: true, force: true });
    fail(`lowering failed (${extensions || 'v1'}): ${(r.stderr || r.stdout || '').trim()}`);
  }
  const wasm = fs.readFileSync(out);
  fs.rmSync(tmp, { recursive: true, force: true });
  return wasm;
}
async function runWasm(wasm) {
  // Execute without runtime imports: pre-bind extension imports by stripping
  // nothing; extension-free lowered scripts used here only need core ops.
  const { instance } = await WebAssembly.instantiate(wasm, {
    zksandbox: new Proxy({}, { get: () => () => 0 }),
  });
  const exp = instance.exports;
  if (exp.memory) {
    const dv = new DataView(exp.memory.buffer);
    dv.setBigUint64(0x17F010, 67108864n, true);
    dv.setBigUint64(0x17F018, 1024n, true);
    dv.setBigUint64(0x17F030, 0n, true);
    dv.setBigUint64(0x17F038, 0n, true);
  }
  try { exp._start(); } catch (e) {
    return { trap: e instanceof WebAssembly.RuntimeError ? 'RuntimeError' : String(e) };
  }
  const dv = new DataView(exp.memory.buffer);
  const len = Number(dv.getBigUint64(0x180000, true));
  const out = len > 0 ? Buffer.from(new Uint8Array(exp.memory.buffer, 0x180008, len)) : Buffer.alloc(0);
  return { status: 'OK', output: out };
}
const dirs = fs.existsSync(GC_DIR)
  ? fs.readdirSync(GC_DIR).map((n) => path.join(GC_DIR, n)).filter((p) => fs.statSync(p).isDirectory()).sort()
  : [];
if (dirs.length === 0) fail('no gc conformance vectors');
let conformance = 0, refIdentity = 0;
for (const dir of dirs) {
  const { c, scriptPath } = loadCase(dir);
  if (c.class !== 'gc') fail(`${dir}: bad class ${c.class}`);
  if (c.expected_status !== 'OK') fail(`${c.name}: expected_status must be OK`);
  if (c.oracle !== true) fail(`${c.name}: oracle comparison required`);
  if (outputHash(Buffer.from(c.oracle_output, 'utf8')) !== c.expected_output_hash) {
    fail(`${c.name}: stale expected_output_hash`);
  }
  const gcWasm1 = lowerToWasm(scriptPath, 'gc');
  const gcWasm2 = lowerToWasm(scriptPath, 'gc');
  const gc1 = await runWasm(gcWasm1);
  const gc2 = await runWasm(gcWasm2);
  if (gc1.trap || gc2.trap) fail(`${c.name}: trap ${gc1.trap || gc2.trap}`);
  if (!gc1.output.equals(gc2.output)) fail(`${c.name}: non-deterministic repeated gc run`);
  if (!gcWasm1.equals(gcWasm2)) fail(`${c.name}: non-deterministic lowering bytes under gc`);
  const got = outputHash(gc1.output);
  if (got !== c.expected_output_hash) fail(`${c.name}: gc hash ${got} != expected`);
  if (gc1.output.toString('utf8') !== c.oracle_output) fail(`${c.name}: oracle_output mismatch`);
  // no-GC reference lowering must have identical status/output_hash
  const refWasm = lowerToWasm(scriptPath, '');
  const ref = await runWasm(refWasm);
  if (ref.trap) fail(`${c.name}: no-GC reference trap ${ref.trap}`);
  if (outputHash(ref.output) !== got) fail(`${c.name}: output_hash differs from no-GC reference`);
  conformance++;
  refIdentity++;
}
// Reject/activation: gc activates no JS language bans (WeakRef/FinalizationRegistry
// and Map remain JS-B9) and v2 manifest validator accepts gc extension profile.
const zksBin = [
  path.join(REPO_ROOT, 'compiler/target/debug/zksandbox'),
  path.join(REPO_ROOT, 'compiler/target/release/zksandbox'),
].find((p) => fs.existsSync(p));
function validate(args) {
  return zksBin
    ? spawnSync(zksBin, args, { encoding: 'utf8' })
    : spawnSync('cargo', ['run', '-q', '-p', 'zkvm-subset', '--bin', 'zksandbox', '--', ...args], {
      cwd: path.join(REPO_ROOT, 'compiler'), encoding: 'utf8',
    });
}
const rejDirs = fs.existsSync(GC_REJECT)
  ? fs.readdirSync(GC_REJECT).map((n) => path.join(GC_REJECT, n)).filter((p) => fs.statSync(p).isDirectory()).sort()
  : [];
if (rejDirs.length === 0) fail('no gc reject vectors');
let reject = 0;
for (const dir of rejDirs) {
  const { c, scriptPath } = loadCase(dir);
  if (c.reject_kind !== 'validator') fail(`${c.name}: expected validator reject`);
  const r = validate(['check', scriptPath, '--extensions', (c.validator_extensions || []).join(',')]);
  if (r.status === 0) fail(`${c.name}: validator accepted banned construct`);
  if (!((r.stdout || '') + (r.stderr || '')).includes(c.rule)) fail(`${c.name}: missing rule ${c.rule}`);
  reject++;
}
const act = path.join(os.tmpdir(), `f16-gc-act-${process.pid}.js`);
fs.writeFileSync(act, 'let x = [1, 2, 3]; let n = x.length;\n');
const accepted = validate(['check', act, '--extensions', 'gc']);
try { fs.unlinkSync(act); } catch (_) {}
if (accepted.status !== 0) fail('gc extension profile rejected ordinary script');
// Pinned deterministic collector stress/limit/root/cycle suite.
const rust = spawnSync('cargo', [
  'test', '--offline', '-q', '-p', 'zkvm-runtime',
  '--test', 'f16_gc_roots', '--test', 'f16_gc_collector',
], { cwd: path.join(REPO_ROOT, 'compiler'), encoding: 'utf8', maxBuffer: 32 << 20 });
if (rust.status !== 0) fail(`runtime gc stress tests failed:\n${rust.stdout}\n${rust.stderr}`);
const focus = spawnSync('cargo', [
  'test', '--offline', '-q', '-p', 'zkvm-runtime', '--test', 'f16_gc_collector',
], { cwd: path.join(REPO_ROOT, 'compiler'), encoding: 'utf8', maxBuffer: 32 << 20 });
if (focus.status !== 0) fail('runtime gc collector suite failed');
const v1Dirs = ['float', 'string', 'control', 'slot', 'reject', 'determinism', 'limits'].map((d) => path.join('vectors', d));
const st = spawnSync('git', ['status', '--porcelain', '--', ...v1Dirs], { cwd: REPO_ROOT, encoding: 'utf8' });
if (st.status !== 0 || (st.stdout || '').trim() !== '') fail(`vectors changed: ${st.stdout}`);
console.log(`F16 GC PASS: conformance=${conformance} ref_identity=${refIdentity} reject=${reject} activation=ok runtime_gc=ok v1_corpus=unchanged`);
