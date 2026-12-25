#!/usr/bin/env node
// V-05c — one documented release-readiness gate/checklist. Runs the mandatory
// gates, verifies recorded evidence/commands are present and current (V-01
// live output vs stored evidence, V-05 hashes vs clean rebuild), and reports
// gated/pending items explicitly without counting them as passed.

import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const REPO = path.resolve(HERE, '../..');

export function readV01Evidence(file) {
  const text = fs.readFileSync(file, 'utf8');
  const m = /```json\n(\{[\s\S]*?\})\n```/.exec(text);
  if (!m) throw new Error(`missing JSON evidence block in ${file}`);
  return JSON.parse(m[1]);
}

export function compareV01Evidence(live, stored, fields) {
  const stale = [];
  for (const f of fields) {
    if (stored[f] === undefined) stale.push(`${f}:missing-in-evidence`);
    else if (live[f] !== stored[f]) stale.push(`${f}:live=${live[f]} evidence=${stored[f]}`);
  }
  if (stale.length) throw new Error(`stale V-01 evidence: ${stale.join('; ')}`);
}

export function requireTokens(file, tokens, label) {
  if (!fs.existsSync(file)) throw new Error(`${label}: missing evidence file ${path.relative(REPO, file)}`);
  const text = fs.readFileSync(file, 'utf8');
  for (const t of tokens) {
    if (!text.includes(t)) throw new Error(`${label}: evidence ${path.relative(REPO, file)} missing/stale token ${JSON.stringify(t)}`);
  }
}

function run(label, cmd, args, opts = {}) {
  const r = spawnSync(cmd, args, {
    cwd: opts.cwd || REPO,
    encoding: 'utf8',
    env: { ...process.env, ...(opts.env || {}) },
    maxBuffer: 128 << 20,
    timeout: opts.timeout || 300000,
  });
  const out = `${r.stdout || ''}\n${r.stderr || ''}`;
  if (r.error) throw new Error(`${label}: ${cmd} ${args.join(' ')} failed: ${r.error.message}`);
  if (r.status !== 0) throw new Error(`${label}: ${cmd} ${args.join(' ')} exited ${r.status}\n${out.slice(-8000)}`);
  return out;
}

function sha384File(p) { return crypto.createHash('sha384').update(fs.readFileSync(p)).digest('hex'); }

async function main() {
  const results = [];
  const gated = [
    { id: 'F-05b', status: 'GATED', counted_as_passed: false,
      reason: 'CI-reproducible runtime image build remains gated on the backend fork hardening milestone' },
    { id: 'P-02 A/T sweep', status: 'PENDING', counted_as_passed: false,
      reason: 'production A/T memory/wall sweep pending; only low-A A=20 evidence is accepted' },
  ];
  const step = (id, fn) => {
    try {
      const detail = fn();
      results.push({ id, status: 'PASS', detail });
      console.log(`PASS ${id}${detail ? `: ${detail}` : ''}`);
    } catch (e) {
      results.push({ id, status: 'FAIL', detail: e.message });
      console.error(`FAIL ${id}: ${e.message}`);
    }
  };

  // V-01 live pipeline + current evidence comparison.
  let liveV01 = null;
  step('V-01-end-to-end-artifact-pipeline', () => {
    const out = run('V-01', 'node', ['verifier/v01-e2e.mjs'], { timeout: 300000 });
    const marker = 'V-01 end-to-end artifact pipeline PASS';
    const at = out.indexOf(marker);
    if (at < 0) throw new Error('missing PASS marker');
    const text = out.slice(at + marker.length);
    const start = text.indexOf('{');
    const end = text.lastIndexOf('}');
    if (start < 0 || end < start) throw new Error('missing evidence JSON');
    liveV01 = JSON.parse(text.slice(start, end + 1));
    const stored = readV01Evidence(path.join(REPO, 'spec/notes/v01-evidence.md'));
    const fields = ['image_id', 'compiler_image', 'artifact_hash', 'input_hash', 'output_hash',
      'program_output_hex', 'status', 'run_memory_limit',
      'backend_T', 'exit_code', 'proof_bytes', 'proof_sha384', 'instance_sha384', 'receipt_bytes',
      'receipt_sha384', 'zks_verify', 'zkvm_backend_verify', 'f08_verifier', 'tamper_output_reject'];
    compareV01Evidence(liveV01, stored, fields);
    requireTokens(path.join(REPO, 'spec/notes/v01-evidence.md'),
      ['node verifier/v01-e2e.mjs', 'VR-B6', 'A=20'], 'V-01');
    return `live==evidence image_id=${liveV01.image_id.slice(0, 12)}… proof_bytes=${liveV01.proof_bytes}`;
  });

  // V-02 strict vector gate + loader tests.
  step('V-02-vector-conformance-gate', () => {
    const loaderTest = run('V-02-loader-test', 'node', ['--test', 'compiler/tools/vector-loader.test.mjs']);
    if (!/pass 6/.test(loaderTest)) throw new Error('loader test pass count != 6');
    const runner = run('V-02-runner', 'node', ['compiler/tools/vector-runner.mjs']);
    if (!runner.includes('RESULT: PASS (102/102)') || runner.includes('gap=1')) throw new Error('strict runner not 102/102 gap-free');
    requireTokens(path.join(REPO, 'spec/notes/v02-evidence.md'),
      ['node compiler/tools/vector-runner.mjs', '78 runtime', '24 explicit gaps', '102/102'], 'V-02');
    return 'loader 6/6; strict runner 102/102 gap-free';
  });

  // V-02b: zkvm-subset lowering/golden suite. Catches stale golden hashes
  // (e.g. F-16d 902ffd2 changed one lowered-wasm golden hash while the V-05
  // 10/10 gate stayed green); mandatory so a red suite cannot hide behind it.
  step('V-02b-zkvm-subset-lowering-golden', () => {
    const out = run('V-02b', 'cargo', ['test', '--offline', '-p', 'zkvm-subset', '--test', 'lowering'], {
      cwd: path.join(REPO, 'compiler'), timeout: 300000,
    });
    if (!out.includes('test golden_hash_corpus_and_deterministic_metadata ... ok') ||
        !out.includes('test result: ok. 34 passed; 0 failed')) {
      throw new Error('zkvm-subset lowering/golden suite mismatch');
    }
    return 'lowering 34/34 incl. golden_hash_corpus_and_deterministic_metadata';
  });

  // V-03 strict oracle + differential gate.
  step('V-03-oracle-and-semantic-differential', () => {
    const out = run('V-03', 'node', ['compiler/tools/v03-gate.mjs'], { timeout: 180000 });
    if (!out.includes('RESULT: PASS (oracle 39/39, differential 79/83 covered, 4 explicit skips)')) {
      throw new Error('V-03 gate summary mismatch');
    }
    requireTokens(path.join(REPO, 'spec/notes/v03-evidence.md'),
      ['node compiler/tools/v03-gate.mjs', '39/39', '79/83', '4 explicit'], 'V-03');
    return 'oracle 39/39; differential 79/83 + 4 explicit skips';
  });

  // V-04 strict fuzz gate.
  step('V-04-negative-edge-fuzzing', () => {
    const out = run('V-04', 'node', ['compiler/tools/v04-gate.mjs'], { timeout: 180000 });
    if (!out.includes('RESULT: PASS (V-04a 2416 cases, V-04b 14968 checks)')) {
      throw new Error('V-04 gate summary mismatch');
    }
    requireTokens(path.join(REPO, 'spec/notes/v04-evidence.md'),
      ['node compiler/tools/v04-gate.mjs', '2,416', '14,968', '0x5630344100000001', '0x5630344200000002'], 'V-04');
    return 'V-04a 2416 cases; V-04b 14968 checks; 0 skips';
  });

  // V-05a cross-verifier matrix.
  let liveV05a = null;
  step('V-05a-cross-verifier-receipt-matrix', () => {
    const out = run('V-05a', 'node', ['compiler/tools/v05-verifier-matrix.mjs'], { timeout: 300000 });
    const line = out.split('\n').find((l) => l.startsWith('V05A PASS '));
    if (!line) throw new Error('missing V05A PASS line');
    liveV05a = line;
    for (const token of ['seed=0x5630354100000001', 'total=121', 'matrix=41', 'malformed=20', 'fuzz=60', 'cross_verifier=wasm+host+backend', 'fixtures=ok,internal_fault,v01']) {
      if (!line.includes(token)) throw new Error(`V05A live output missing ${token}`);
    }
    requireTokens(path.join(REPO, 'spec/notes/v05-evidence.md'),
      ['node compiler/tools/v05-verifier-matrix.mjs', line, 'caa211df33ac7117d062e168e63f06c789ea160733e6b46e70b32e50b72e381c0d9545c43f0ba175a52885fb65d8bdd5'], 'V-05a');
    return line;
  });

  // V-05b clean image reproducibility.
  let liveV05b = null;
  step('V-05b-image-reproducibility', () => {
    const out = run('V-05b', 'node', ['compiler/tools/v05-image-repro.mjs'], { timeout: 180000 });
    const line = out.split('\n').find((l) => l.startsWith('V05B PASS '));
    if (!line) throw new Error('missing V05B PASS line');
    liveV05b = line;
    const stored = readV01Evidence(path.join(REPO, 'spec/notes/v01-evidence.md'));
    for (const kv of [`image_id=${stored.image_id}`, `artifact_hash=${stored.artifact_hash}`, `compiler_image=${stored.compiler_image}`, 'builds=2', 'clean_checkout=true']) {
      if (!line.includes(kv)) throw new Error(`V05B stale/missing ${kv}`);
    }
    requireTokens(path.join(REPO, 'spec/notes/v05-evidence.md'),
      ['node compiler/tools/v05-image-repro.mjs', line], 'V-05b');
    return line;
  });

  // F-08 gates: dep boundary, bundle scan, Node + browser matrices, deterministic build.
  step('F-08-dependency-boundary', () => {
    const out = run('F-08-dep', 'node', ['verifier/dep-check.mjs']);
    if (!out.includes('RESULT [dep-check]: PASS')) throw new Error('dep-check failed');
    return 'no zks-prover/zks-sdk in verifier tree';
  });
  step('F-08-bundle-scan', () => {
    const out = run('F-08-scan', 'node', ['verifier/bundle-scan.mjs', 'verifier/verifier.wasm']);
    if (!out.includes('RESULT [scan]: PASS')) throw new Error('bundle-scan failed');
    return 'imports=0, minimal exports, no prover markers';
  });
  step('F-08-node-and-browser-harnesses', () => {
    const nodeOut = run('F-08-node', 'node', ['verifier/node-test.mjs']);
    if (!nodeOut.includes('RESULT [node]: PASS (20/20, all VR-B1..B9 covered)')) throw new Error('node harness failed');
    const browserOut = run('F-08-browser', 'node', ['verifier/browser-test.mjs']);
    if (!browserOut.includes('RESULT [browser]: PASS (20/20, all VR-B1..B9 covered)')) throw new Error('browser harness failed');
    return 'Node 20/20 + browser 20/20';
  });
  step('F-08-deterministic-verifier-build', () => {
    const out = run('F-08-deterministic', 'bash', ['verifier/check-deterministic.sh'], { timeout: 300000 });
    if (!out.includes('DETERMINISTIC BUILD PASS:')) throw new Error('deterministic build marker missing');
    const sha = crypto.createHash('sha256').update(fs.readFileSync(path.join(REPO, 'verifier/verifier.wasm'))).digest('hex');
    requireTokens(path.join(REPO, 'verifier/README.md'), [sha], 'F-08');
    requireTokens(path.join(REPO, 'TASKS.md'), ['F-05b', 'gated', 'A/T', 'PENDING'], 'gated-items-record');
    return `sha256=${sha}`;
  });

  const mandatoryPass = results.filter((r) => r.status === 'PASS').length;
  const failures = results.filter((r) => r.status !== 'PASS');
  const ok = failures.length === 0;
  console.log('GATED/PENDING (explicitly not counted as passed):');
  for (const g of gated) console.log(`  ${g.id}: ${g.status} (counted_as_passed=${g.counted_as_passed}) — ${g.reason}`);
  console.log(`RESULT: ${ok ? 'PASS' : 'FAIL'} (mandatory ${mandatoryPass}/${results.length}; gated/pending ${gated.length} not counted)`);
  if (!ok) {
    console.error(`failed mandatory gates: ${failures.map((f) => f.id).join(', ')}`);
    process.exitCode = 1;
  }
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main().catch((e) => { console.error(`V05C FAIL unexpected: ${e && e.stack || e}`); process.exit(1); });
}
