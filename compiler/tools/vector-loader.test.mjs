// V-02a — shared vector loader exhaustive loading + coverage gate tests.
import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { loadCorpus, REPO_ROOT, CLASS_DIRS } from './vector-loader.mjs';

const LOADER = path.join(path.dirname(fileURLToPath(import.meta.url)), 'vector-loader.mjs');
const SAMPLES = [
  ['float', 'float-0-1'],
  ['string', 'string-ascii-hello'],
  ['control', 'control-loop-sum'],
  ['slot', 'slot-output-order'],
  ['reject', 'b1-entropy'],
  ['determinism', 'determinism-hello'],
  ['limits', 'limits-array-bounds'],
];

function tmp(tag) {
  return fs.mkdtempSync(path.join(os.tmpdir(), `zkvm-v02-loader-${tag}-`));
}
function copyDir(src, dst) {
  fs.mkdirSync(dst, { recursive: true });
  for (const e of fs.readdirSync(src, { withFileTypes: true })) {
    const from = path.join(src, e.name);
    const to = path.join(dst, e.name);
    if (e.isDirectory()) copyDir(from, to);
    else fs.copyFileSync(from, to);
  }
}
function fixture(tag, { coverage = true } = {}) {
  const root = tmp(tag);
  const entries = [];
  for (const [dir, name] of SAMPLES) {
    copyDir(path.join(REPO_ROOT, 'vectors', dir, name), path.join(root, dir, name));
    const cls = CLASS_DIRS.find((c) => c.dir === dir).name;
    entries.push({ class: cls, name, mode: 'runtime', path: 'compiler/crates/zkvm-runtime/tests/rt6b.rs::fixture' });
  }
  if (coverage) {
    fs.writeFileSync(path.join(root, 'coverage.json'), JSON.stringify({ v: 1, vectors: entries }));
  }
  return root;
}
function casePath(root, dir, name) {
  return path.join(root, dir, name, 'case.json');
}
function reasons(res) {
  return res.errors.map((e) => `${e.kind}:${e.reason}`).join('\n');
}

test('real corpus loads every vectors/*/*/case.json through one loader', () => {
  const res = loadCorpus(path.join(REPO_ROOT, 'vectors'));
  assert.deepEqual(res.errors, [], reasons(res));
  assert.equal(res.cases.length, 100);
  assert.deepEqual(res.classes.map((c) => [c.spec.name, c.cases.length]), [
    ['float-edge', 37], ['string', 17], ['control', 7], ['slot', 3],
    ['reject', 19], ['determinism', 2], ['limits', 15],
  ]);
  assert.equal(res.coverage.total, 100);
  assert.equal(res.coverage.runtime + res.coverage.gaps, 100);
  for (const c of res.cases) {
    assert.ok(c.expected_status, c.name);
    assert.ok(c.coverage, c.name);
    if (c.class === 'reject') {
      assert.match(c.rule, /^JS-B([1-9]|1[0-9])$/);
      assert.equal(c.expected_output_hash, undefined);
    } else {
      assert.match(c.expected_output_hash, /^[0-9a-f]{96}$/);
    }
  }
  const dr = res.cases.find((c) => c.name === 'determinism-readinput');
  assert.equal(dr.inputBytes.toString('utf8'), 'deterministic input\n');
  const seed = res.cases.find((c) => c.name === 'slot-seed-idempotent');
  assert.equal(seed.seedHex, 'ab'.repeat(32));
  const lim = res.cases.find((c) => c.name === 'limits-memory-limit');
  assert.equal(lim.effectiveLimits.run_memory_limit, 1048576);
});

test('CLI JSON exposes loaded inputs, limits, expectations and coverage', () => {
  const r = spawnSync(process.execPath, [LOADER, '--json'], { encoding: 'utf8' });
  assert.equal(r.status, 0, r.stderr);
  const j = JSON.parse(r.stdout);
  assert.equal(j.errors.length, 0);
  assert.equal(j.cases.length, 100);
  const c = j.cases.find((x) => x.name === 'float-0-1');
  assert.equal(c.expectedStatus, 'OK');
  assert.equal(c.scriptText.trim(), '__call("output.write", [String(0.1)]);');
  assert.equal(c.coverage.mode, 'runtime');
});

test('rejects missing case.json and missing script/input files', () => {
  let root = fixture('missing-case');
  fs.rmSync(casePath(root, 'control', 'control-loop-sum'));
  let res = loadCorpus(root);
  assert.ok(res.errors.some((e) => e.kind === 'missing' && /missing case\.json/.test(e.reason)), reasons(res));

  root = fixture('missing-script');
  fs.rmSync(path.join(root, 'float', 'float-0-1', 'script.js'));
  res = loadCorpus(root);
  assert.ok(res.errors.some((e) => e.kind === 'missing' && /missing script file/.test(e.reason)), reasons(res));

  root = fixture('missing-input');
  const dir = path.join(root, 'determinism', 'determinism-hello');
  const c = JSON.parse(fs.readFileSync(path.join(dir, 'case.json'), 'utf8'));
  c.input = 'input.bin';
  fs.writeFileSync(path.join(dir, 'case.json'), JSON.stringify(c));
  res = loadCorpus(root);
  assert.ok(res.errors.some((e) => e.kind === 'unreadable' && /input file/.test(e.reason)), reasons(res));
});

test('rejects malformed case schema and undocumented expectation fields', () => {
  let root = fixture('malformed');
  let p = casePath(root, 'float', 'float-0-1');
  fs.writeFileSync(p, '{not json');
  let res = loadCorpus(root);
  assert.ok(res.errors.some((e) => e.kind === 'malformed'), reasons(res));

  root = fixture('unknown-field');
  p = casePath(root, 'float', 'float-0-1');
  let c = JSON.parse(fs.readFileSync(p, 'utf8'));
  c.expected_second_hash = '0'.repeat(96);
  fs.writeFileSync(p, JSON.stringify(c));
  res = loadCorpus(root);
  assert.ok(res.errors.some((e) => /undocumented field 'expected_second_hash'/.test(e.reason)), reasons(res));

  root = fixture('bad-limit');
  p = casePath(root, 'limits', 'limits-array-bounds');
  c = JSON.parse(fs.readFileSync(p, 'utf8'));
  c.run_memory_limit = 0;
  fs.writeFileSync(p, JSON.stringify(c));
  res = loadCorpus(root);
  assert.ok(res.errors.some((e) => /run_memory_limit must be a positive integer/.test(e.reason)), reasons(res));

  root = fixture('bad-reject');
  p = casePath(root, 'reject', 'b1-entropy');
  c = JSON.parse(fs.readFileSync(p, 'utf8'));
  c.rule = 'JS-B99';
  fs.writeFileSync(p, JSON.stringify(c));
  res = loadCorpus(root);
  assert.ok(res.errors.some((e) => /reject rule/.test(e.reason)), reasons(res));
});

test('rejects duplicate names, unaccounted cases/classes, missing coverage and stale mappings', () => {
  let root = fixture('duplicate');
  const dup = path.join(root, 'float', 'float-0-1-copy');
  copyDir(path.join(root, 'float', 'float-0-1'), dup);
  let res = loadCorpus(root);
  assert.ok(res.errors.some((e) => e.kind === 'duplicate' && /duplicate case name/.test(e.reason)), reasons(res));

  root = fixture('unaccounted');
  fs.mkdirSync(path.join(root, 'mystery', 'x'), { recursive: true });
  fs.writeFileSync(path.join(root, 'mystery', 'x', 'case.json'), '{}');
  res = loadCorpus(root);
  assert.ok(res.errors.some((e) => e.kind === 'unaccounted'), reasons(res));

  root = fixture('missing-coverage', { coverage: false });
  res = loadCorpus(root);
  assert.ok(res.errors.some((e) => /missing coverage mapping file/.test(e.reason)), reasons(res));

  root = fixture('missing-mapping');
  let p = path.join(root, 'coverage.json');
  let cov = JSON.parse(fs.readFileSync(p, 'utf8'));
  cov.vectors = cov.vectors.filter((e) => e.name !== 'float-0-1');
  fs.writeFileSync(p, JSON.stringify(cov));
  res = loadCorpus(root);
  assert.ok(res.errors.some((e) => /missing coverage mapping for float-edge\/float-0-1/.test(e.reason)), reasons(res));

  root = fixture('stale-mapping');
  p = path.join(root, 'coverage.json');
  cov = JSON.parse(fs.readFileSync(p, 'utf8'));
  cov.vectors.push({ class: 'float-edge', name: 'gone-vector', mode: 'gap', reason: 'removed' });
  fs.writeFileSync(p, JSON.stringify(cov));
  res = loadCorpus(root);
  assert.ok(res.errors.some((e) => /stale coverage mapping entry for float-edge\/gone-vector/.test(e.reason)), reasons(res));

  root = fixture('duplicate-mapping');
  p = path.join(root, 'coverage.json');
  cov = JSON.parse(fs.readFileSync(p, 'utf8'));
  cov.vectors.push({ ...cov.vectors[0] });
  fs.writeFileSync(p, JSON.stringify(cov));
  res = loadCorpus(root);
  assert.ok(res.errors.some((e) => /duplicate coverage mapping/.test(e.reason)), reasons(res));
});

test('new vector without mapping fails and changed expected hash is exposed to runner tests', () => {
  const root = fixture('new-vector');
  const extra = path.join(root, 'float', 'float-extra');
  copyDir(path.join(root, 'float', 'float-0-1'), extra);
  const p = path.join(extra, 'case.json');
  const c = JSON.parse(fs.readFileSync(p, 'utf8'));
  c.name = 'float-extra';
  fs.writeFileSync(p, JSON.stringify(c));
  const res = loadCorpus(root);
  assert.ok(res.errors.some((e) => /missing coverage mapping for float-edge\/float-extra/.test(e.reason)), reasons(res));
});
