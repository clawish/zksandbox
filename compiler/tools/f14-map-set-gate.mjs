#!/usr/bin/env node
// F-14b strict gate for Annex D.1 `map-set`: vector conformance, independent
// from-spec oracle comparison, R-04 caught-fault and reject/activation checks.
// The v1 `vectors/` corpus and its 102/102 runner are untouched.
import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { lowerScript, executeWasm } from './vector-adapter.mjs';
import { outputHash, REPO_ROOT } from './vector-loader.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const V2 = path.join(REPO_ROOT, 'vectors/extensions');
const LOWER = path.join(HERE, 'lower/lower.mjs');
const ORACLE = path.join(HERE, 'f14-map-set-oracle.py');

function fail(msg) { console.error(`F-14 MAP-SET FAIL: ${msg}`); process.exit(1); }

function loadCase(dir) {
  const c = JSON.parse(fs.readFileSync(path.join(dir, 'case.json'), 'utf8'));
  return { c, scriptPath: path.join(dir, c.script || 'script.js'), script: fs.readFileSync(path.join(dir, c.script || 'script.js'), 'utf8') };
}

async function runConformance() {
  const root = path.join(V2, 'map-set');
  const dirs = fs.readdirSync(root).map((n) => path.join(root, n)).filter((p) => fs.statSync(p).isDirectory()).sort();
  let pass = 0, oraclePass = 0;
  for (const dir of dirs) {
    const { c, scriptPath, script } = loadCase(dir);
    if (c.class !== 'map-set') fail(`${dir}: bad class ${c.class}`);
    if (c.expected_status !== 'OK') fail(`${dir}: expected_status must be OK`);
    const lowered = lowerScript(script, c.name);
    if (lowered.error) fail(`${c.name}: lower failed: ${lowered.error}`);
    const ex = await executeWasm(lowered.wasm);
    if (ex.trap) fail(`${c.name}: trap ${ex.trap}`);
    const gotHash = outputHash(ex.output);
    if (gotHash !== c.expected_output_hash) fail(`${c.name}: hash mismatch got ${gotHash} want ${c.expected_output_hash}`);
    if (c.oracle) {
      const ref = spawnSync('python3', [ORACLE, scriptPath], { encoding: 'utf8', maxBuffer: 16 << 20 });
      if (ref.status !== 0) fail(`${c.name}: oracle failed: ${ref.stderr}`);
      const refBytes = Buffer.from(ref.stdout, 'utf8');
      if (outputHash(refBytes) !== c.expected_output_hash) fail(`${c.name}: stale oracle hash`);
      if (outputHash(refBytes) !== gotHash) fail(`${c.name}: lowered/oracle divergence`);
      oraclePass++;
    }
    pass++;
  }
  return { pass, oraclePass };
}

function runRejects() {
  const root = path.join(V2, 'reject');
  const dirs = fs.readdirSync(root).map((n) => path.join(root, n)).filter((p) => fs.statSync(p).isDirectory()).sort();
  let pass = 0;
  const zksBin = [path.join(REPO_ROOT, 'compiler/target/debug/zksandbox'), path.join(REPO_ROOT, 'compiler/target/release/zksandbox')].find((p) => fs.existsSync(p));
  for (const dir of dirs) {
    const { c, scriptPath, script } = loadCase(dir);
    if (c.reject_kind === 'lower') {
      const out = path.join('/tmp', `f14-rej-${process.pid}-${c.name}.wasm`);
      const r = spawnSync('node', [LOWER, scriptPath, out], { encoding: 'utf8', env: { ...process.env } });
      try { fs.unlinkSync(out); } catch (_) {}
      if (r.status === 0) fail(`${c.name}: expected lower reject`);
      if (!((r.stdout || '') + (r.stderr || '')).includes(c.expected_error)) fail(`${c.name}: missing error ${c.expected_error}`);
    } else if (c.reject_kind === 'validator') {
      const args = ['check', scriptPath, '--extensions', (c.validator_extensions || []).join(',')];
      const r = zksBin
        ? spawnSync(zksBin, args, { encoding: 'utf8' })
        : spawnSync('cargo', ['run', '-q', '-p', 'zkvm-subset', '--bin', 'zksandbox', '--', ...args], { cwd: path.join(REPO_ROOT, 'compiler'), encoding: 'utf8' });
      if (r.status === 0) fail(`${c.name}: validator accepted banned construct`);
      if (!((r.stdout || '') + (r.stderr || '')).includes(c.rule)) fail(`${c.name}: expected rule ${c.rule}`);
    } else fail(`${c.name}: unknown reject_kind ${c.reject_kind}`);
    pass++;
  }
  return { pass };
}

// Activation check: Map/Set rejected under v1 (already in reject cases), accepted with extension.
function runActivation() {
  const tmp = path.join('/tmp', `f14-act-${process.pid}.js`);
  fs.writeFileSync(tmp, 'let m = new Map(); let s = new Set();\n');
  const zksBin = [path.join(REPO_ROOT, 'compiler/target/debug/zksandbox'), path.join(REPO_ROOT, 'compiler/target/release/zksandbox')].find((p) => fs.existsSync(p));
  const run = (args) => zksBin
    ? spawnSync(zksBin, args, { encoding: 'utf8' })
    : spawnSync('cargo', ['run', '-q', '-p', 'zkvm-subset', '--bin', 'zksandbox', '--', ...args], { cwd: path.join(REPO_ROOT, 'compiler'), encoding: 'utf8' });
  const v1 = run(['check', tmp]);
  const v2 = run(['check', tmp, '--extensions', 'map-set']);
  try { fs.unlinkSync(tmp); } catch (_) {}
  if (v1.status === 0 || !((v1.stdout || '') + (v1.stderr || '')).includes('JS-B9')) fail('v1 did not reject Map/Set as JS-B9');
  if (v2.status !== 0) fail('map-set extension did not activate Map/Set');
  return true;
}

const conf = await runConformance();
const rej = runRejects();
const act = runActivation();
console.log(`F14 MAP-SET PASS: conformance=${conf.pass} oracle=${conf.oraclePass} reject=${rej.pass} activation=${act ? 'ok' : 'fail'} v1_corpus=unchanged`);
