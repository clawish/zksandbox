#!/usr/bin/env node
// F-16 strict gate (F-16f: real RawGc only, no JS collector mirror).
//
// Conformance/pressure vectors are lowered with the gc profile, built into a
// real gc ELF via the gc-image recipe (bridge + zkvm-gc-abi staticlib linking
// zkvm-gc::RawGc), and executed through `zks run --elf`. The no-GC reference
// is the real v1 image built from the same script. This keeps output hash vs
// oracle, no-GC identity/limit status, repeated-run determinism, collection
// evidence (tightened run limit), reject/activation and v1 corpus checks.
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { outputHash, REPO_ROOT } from './vector-loader.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const GC_DIR = path.join(REPO_ROOT, 'vectors/extensions/gc');
const GC_REJECT = path.join(REPO_ROOT, 'vectors/extensions/gc-reject');
const ZKS = process.env.ZKS || path.join(REPO_ROOT, 'engine/target/release/zks');
const GC_RECIPE = path.join(REPO_ROOT, 'images/js-v1-gc/build.sh');
const V1_RECIPE = path.join(REPO_ROOT, 'images/js-v1/build.sh');
function fail(msg) { console.error(`F-16 GC FAIL: ${msg}`); process.exit(1); }
if (!fs.existsSync(ZKS)) fail(`engine zks binary missing at ${ZKS}`);
const TMP = fs.mkdtempSync(path.join(os.tmpdir(), 'f16-gc-gate-'));
let counter = 0;

function loadCase(dir) {
  const c = JSON.parse(fs.readFileSync(path.join(dir, 'case.json'), 'utf8'));
  const scriptPath = path.join(dir, c.script || 'script.js');
  return { c, scriptPath };
}

function buildImage(recipe, scriptPath, tag) {
  const out = path.join(TMP, `${tag}-${++counter}`);
  const r = spawnSync('bash', [recipe, out], {
    cwd: REPO_ROOT,
    encoding: 'utf8',
    maxBuffer: 64 << 20,
    timeout: 600_000,
    env: { ...process.env, ZKVM_SCRIPT: scriptPath, ZKS },
  });
  const elf = path.join(out, 'runtime.elf');
  const region = path.join(out, 'region.bin');
  if (r.status !== 0 || !fs.existsSync(elf) || !fs.existsSync(region)) {
    fail(`image build failed (${path.basename(recipe)}): ${(r.stderr || r.stdout || '').trim().slice(-2000)}`);
  }
  return { dir: out, elf, region };
}

function runElf(elfPath, regionPath, runMemoryLimit) {
  const region = fs.readFileSync(regionPath);
  if (region.length < 8) fail('region.bin too short for run_memory_limit');
  const copy = Buffer.from(region);
  copy.writeBigUInt64BE(BigInt(runMemoryLimit), copy.length - 8);
  const input = path.join(TMP, `region-${++counter}.bin`);
  fs.writeFileSync(input, copy);
  const r = spawnSync(ZKS, [
    'run', '--elf', elfPath, '--input', input, '--hash', 'sha384',
    '--ram-log-words', '24', '--input-log-words', '18', '--output-log-words', '8',
  ], { encoding: 'utf8', maxBuffer: 64 << 20, timeout: 600_000 });
  try { fs.unlinkSync(input); } catch (_) {}
  if (r.status !== 0) fail(`zks run --elf failed: ${(r.stderr || r.stdout || '').trim()}`);
  const out = r.stdout || '';
  const em = /^exit_code:\s+(\d+)\s*$/m.exec(out);
  const om = /^output:\s*([0-9a-f]*)\s*$/m.exec(out);
  if (!em || !om) fail(`unexpected zks run --elf output: ${out.trim()}`);
  const exitCode = Number(em[1]);
  const attested = Buffer.from(om[1], 'hex');
  if (attested.length < 8) fail('attested output shorter than outbound length header');
  const outboundLen = Number(attested.readBigUInt64BE(0));
  if (!Number.isSafeInteger(outboundLen) || 8 + outboundLen > attested.length) {
    fail('attested output outbound length exceeds payload');
  }
  const outbound = attested.subarray(8, 8 + outboundLen);
  const result = attested.subarray(8 + outboundLen);
  return { exitCode, attested, outbound, result };
}

const dirs = fs.existsSync(GC_DIR)
  ? fs.readdirSync(GC_DIR).map((n) => path.join(GC_DIR, n)).filter((p) => fs.statSync(p).isDirectory()).sort()
  : [];
if (dirs.length === 0) fail('no gc conformance vectors');
let conformance = 0, refIdentity = 0, pressure = 0;
for (const dir of dirs) {
  const { c, scriptPath } = loadCase(dir);
  if (c.class !== 'gc') fail(`${dir}: bad class ${c.class}`);
  if (c.oracle !== true) fail(`${c.name}: oracle comparison required`);
  if (outputHash(Buffer.from(c.oracle_output, 'utf8')) !== c.expected_output_hash) {
    fail(`${c.name}: stale expected_output_hash`);
  }
  const threshold = BigInt(c.gc_threshold_bytes ?? 262144);
  if (threshold !== 262144n) fail(`${c.name}: gc recipe vector threshold must be 262144 (got ${threshold})`);
  const runLimit = BigInt(c.run_memory_limit ?? 67108864);
  const gcImg = buildImage(GC_RECIPE, scriptPath, `gc-${c.name}`);
  const gc1 = runElf(gcImg.elf, gcImg.region, runLimit);
  const gc2 = runElf(gcImg.elf, gcImg.region, runLimit);
  if (gc1.exitCode !== 0) fail(`${c.name}: real gc image exit_code ${gc1.exitCode} (result ${gc1.result.toString('utf8')})`);
  if (!gc1.outbound.equals(gc2.outbound) || !gc1.result.equals(gc2.result)) {
    fail(`${c.name}: non-deterministic repeated real gc image run`);
  }
  const got = outputHash(gc1.result);
  if (got !== c.expected_output_hash) fail(`${c.name}: gc output hash ${got} != expected`);
  if (gc1.result.toString('utf8') !== c.oracle_output) fail(`${c.name}: oracle_output mismatch`);
  if (c.require_collections) {
    const tight = BigInt(c.collection_run_memory_limit ?? runLimit);
    if (tight > runLimit) fail(`${c.name}: collection_run_memory_limit exceeds run_memory_limit`);
    const tightRun = runElf(gcImg.elf, gcImg.region, tight);
    if (tightRun.exitCode !== 0) {
      fail(`${c.name}: collection evidence failed under ${tight} byte limit (exit ${tightRun.exitCode})`);
    }
    if (!tightRun.result.equals(gc1.result)) fail(`${c.name}: tightened-limit GC output differs`);
  }
  const v1Img = buildImage(V1_RECIPE, scriptPath, `v1-${c.name}`);
  const ref = runElf(v1Img.elf, v1Img.region, runLimit);
  if (c.no_gc_status === 'MEMORY_LIMIT') {
    if (ref.exitCode !== 6) fail(`${c.name}: no-GC real v1 image exit_code ${ref.exitCode} != 6`);
    const doc = ref.result.toString('utf8');
    if (!doc.includes('"status":"MEMORY_LIMIT"') || !doc.includes('"message":"memory limit exceeded"')) {
      fail(`${c.name}: no-GC outcome is not pinned MEMORY_LIMIT: ${doc}`);
    }
    if (doc.includes('memory_used')) fail(`${c.name}: memory_used leaked in no-GC outcome`);
    if (outputHash(ref.result) !== c.no_gc_output_hash) fail(`${c.name}: no-GC outcome hash mismatch`);
    pressure++;
  } else {
    if (ref.exitCode !== 0) fail(`${c.name}: no-GC real v1 image exit_code ${ref.exitCode}`);
    if (!ref.result.equals(gc1.result)) fail(`${c.name}: real gc/no-GC output differs`);
    if (outputHash(ref.result) !== got) fail(`${c.name}: no-GC output hash differs`);
    refIdentity++;
  }
  fs.rmSync(gcImg.dir, { recursive: true, force: true });
  fs.rmSync(v1Img.dir, { recursive: true, force: true });
  conformance++;
}

// F-52: real v1 ELF closure capture/call regression. The v1 corpus vector
// `control-closures-loop` captures the loop variable and invokes the closure;
// the wasm-mirror runner passes it, so a runtime-ABI register-clobber bug in
// real ELFs was invisible without this check. `gc-records-closures` above also
// checks captured-variable + argument + return on both real gc and v1 ELFs.
const closureDir = path.join(REPO_ROOT, 'vectors/control/control-closures-loop');
const closureCase = JSON.parse(fs.readFileSync(path.join(closureDir, 'case.json'), 'utf8'));
const closureImg = buildImage(V1_RECIPE, path.join(closureDir, closureCase.script), 'v1-f52-closure');
const closureRun = runElf(closureImg.elf, closureImg.region, 67108864n);
if (closureRun.exitCode !== 0 || closureRun.result.toString('utf8') !== closureCase.oracle_output ||
    outputHash(closureRun.result) !== closureCase.expected_output_hash) {
  fail(`F-52 real v1 closure capture/call failed: exit=${closureRun.exitCode} result=${closureRun.result.toString('utf8')}`);
}
fs.rmSync(closureImg.dir, { recursive: true, force: true });
const realV1Closure = 1;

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
const act = path.join(TMP, `act-${++counter}.js`);
fs.writeFileSync(act, 'let x = [1, 2, 3]; let n = x.length;\n');
const accepted = validate(['check', act, '--extensions', 'gc']);
if (accepted.status !== 0) fail('gc extension profile rejected ordinary script');

// Single-implementation guard: no value-model collector and no JS GC mirror.
if (fs.existsSync(path.join(REPO_ROOT, 'compiler/crates/zkvm-runtime/src/gc.rs'))) {
  fail('obsolete value-model collector module present in zkvm-runtime');
}
if (fs.existsSync(path.join(REPO_ROOT, 'compiler/tools/f16-gc-gate.mjs')) &&
    /makeJsGc\s*\(/.test(fs.readFileSync(path.join(REPO_ROOT, 'compiler/tools/f16-gc-gate.mjs'), 'utf8'))) {
  fail('JS GC mirror present in gate');
}
const rust = spawnSync('cargo', [
  'test', '--offline', '-q', '-p', 'zkvm-runtime',
], { cwd: path.join(REPO_ROOT, 'compiler'), encoding: 'utf8', maxBuffer: 32 << 20 });
if (rust.status !== 0) fail(`runtime crate tests failed:\n${rust.stdout}\n${rust.stderr}`);
const focus = spawnSync('cargo', [
  'test', '--offline', '-q', '-p', 'zkvm-gc',
], { cwd: path.join(REPO_ROOT, 'compiler'), encoding: 'utf8', maxBuffer: 32 << 20 });
if (focus.status !== 0) fail('raw gc bridge suite failed');
const v1Dirs = ['float', 'string', 'control', 'slot', 'reject', 'determinism', 'limits'].map((d) => path.join('vectors', d));
const st = spawnSync('git', ['status', '--porcelain', '--', ...v1Dirs], { cwd: REPO_ROOT, encoding: 'utf8' });
if (st.status !== 0 || (st.stdout || '').trim() !== '') fail(`vectors changed: ${st.stdout}`);
try { fs.rmSync(TMP, { recursive: true, force: true }); } catch (_) {}
console.log(`F16 GC PASS: conformance=${conformance} ref_identity=${refIdentity} pressure=${pressure} reject=${reject} activation=ok runtime_gc=ok real_v1_closure=${realV1Closure} v1_corpus=unchanged`);
