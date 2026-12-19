// V-05c — release-gate evidence freshness/missing negative tests.
import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { compareV01Evidence, readV01Evidence, requireTokens } from './v05-release-gate.mjs';
import { fileURLToPath } from 'node:url';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const REPO = path.resolve(HERE, '../..');

test('V-01 evidence parser rejects missing JSON block', () => {
  const p = path.join(os.tmpdir(), `zkvm-v05c-noblock-${process.pid}.md`);
  fs.writeFileSync(p, '# no evidence json\n');
  try { assert.throws(() => readV01Evidence(p), /missing JSON evidence block/); }
  finally { fs.unlinkSync(p); }
});

test('release gate detects stale V-01 evidence hash and missing evidence file', () => {
  const stored = readV01Evidence(path.join(REPO, 'spec/notes/v01-evidence.md'));
  assert.equal(stored.image_id.length, 96);
  compareV01Evidence({ ...stored }, stored, ['image_id', 'artifact_hash', 'proof_sha384']);
  assert.throws(
    () => compareV01Evidence({ ...stored, artifact_hash: '0'.repeat(96) }, stored, ['artifact_hash']),
    /stale V-01 evidence: artifact_hash/,
  );
  assert.throws(
    () => compareV01Evidence({ ...stored, proof_sha384: '1'.repeat(96) }, stored, ['proof_sha384']),
    /stale V-01 evidence: proof_sha384/,
  );
  assert.throws(
    () => requireTokens(path.join(REPO, 'spec/notes/does-not-exist-v05.md'), ['x'], 'test'),
    /missing evidence file/,
  );
});

test('release gate detects stale/missing evidence token', () => {
  const p = path.join(os.tmpdir(), `zkvm-v05c-token-${process.pid}.md`);
  fs.writeFileSync(p, 'live token 102/102 present\n');
  try {
    requireTokens(p, ['102/102'], 'test');
    assert.throws(() => requireTokens(p, ['stale-token'], 'test'), /missing\/stale token/);
  } finally { fs.unlinkSync(p); }
});
