// V-03a/V-03b — independent oracle and semantic differential tests.
import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import crypto from 'node:crypto';
import { fileURLToPath } from 'node:url';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const REPO = path.resolve(HERE, '../..');
const ORACLE = path.join(HERE, 'vector-oracle.py');

function runOracle(vectors) {
  const args = [ORACLE, '--json'];
  if (vectors) args.push('--vectors', vectors);
  const r = spawnSync('python3', args, { encoding: 'utf8', cwd: REPO });
  let json = null;
  try { json = JSON.parse(r.stdout); } catch (_) {}
  return { r, json };
}

test('independent oracle matches every oracle:true vector and excludes oracle:false', () => {
  const { r, json } = runOracle();
  assert.equal(r.status, 0, r.stderr || r.stdout);
  assert.equal(json.oracle_true, 39);
  assert.equal(json.passed, 39);
  assert.equal(json.failed, 0);
  assert.deepEqual(json.gaps, []);
  assert.equal(json.out_of_scope_count, 63);
  const byFamily = {};
  for (const x of json.results) {
    assert.equal(x.status, 'pass');
    assert.notEqual(x.output_hex, '');
    byFamily[x.family] = (byFamily[x.family] || 0) + 1;
  }
  assert.deepEqual(byFamily, { 'float-annex-A.3': 37, 'string-literal-utf8': 2 });
  assert.ok(json.out_of_scope.some((x) => x.class === 'control' && x.name === 'control-loop-sum'));
  assert.ok(!json.results.some((x) => x.class === 'control'));
});

test('independent oracle reports mismatch for a stale expected hash (negative)', () => {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'zkvm-v03-oracle-'));
  try {
    fs.cpSync(path.join(REPO, 'vectors'), path.join(tmp, 'vectors'), { recursive: true });
    const p = path.join(tmp, 'vectors', 'float', 'float-0-1', 'case.json');
    const c = JSON.parse(fs.readFileSync(p, 'utf8'));
    c.expected_output_hash = '0'.repeat(96);
    fs.writeFileSync(p, JSON.stringify(c, null, 2));
    const { r, json } = runOracle(path.join(tmp, 'vectors'));
    assert.notEqual(r.status, 0);
    assert.equal(json.oracle_true, 39);
    assert.equal(json.passed, 38);
    assert.equal(json.failed, 1);
    const bad = json.results.find((x) => x.name === 'float-0-1');
    assert.equal(bad.status, 'fail');
    assert.notEqual(bad.computed_hash, '0'.repeat(96));
    assert.equal(bad.computed_hash, crypto.createHash('sha384')
      .update(Buffer.from('zksandbox/output/v1\0'))
      .update(Buffer.from([0, 0, 0, 0, 0, 0, 0, 3]))
      .update('0.1')
      .digest('hex'));
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});
