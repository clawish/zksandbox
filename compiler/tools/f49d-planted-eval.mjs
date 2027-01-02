#!/usr/bin/env node
// Bounded planted-fault evaluator for F-49d scoring.
// Usage: node compiler/tools/f49d-planted-eval.mjs <planted-host-verify>
//
// Compares three suites against a single hand-broken native verifier binary:
//   (a) F-08 existing matrix (verifier/test-cases.mjs buildCases)
//   (b) F-49b-style seeded mutation fuzz (200 deterministic mutations)
//   (c) F-49d one-fault corpus (40 verify-seal vectors)
// A planted fault is "caught" by a suite when at least one case whose expected
// result is reject is accepted, or whose expected rule id disagrees.
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { buildCases } from '../../verifier/test-cases.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const REPO = path.resolve(HERE, '../..');
const FIX = path.join(REPO, 'verifier/fixtures');
const CORPUS = path.join(FIX, 'f49d/corpus.json');
const HOST = process.argv[2];
if (!HOST) throw new Error('usage: f49d-planted-eval <host-verify>');

function runHost(inputs, tmp) {
  const names = ['manifest.json', 'receipt.json', 'artifact.bin', 'output.bin', 'region.bin'];
  const keys = ['manifest', 'receipt', 'artifact', 'output', 'region'];
  const paths = names.map((n) => path.join(tmp, n));
  for (let i = 0; i < keys.length; i++) fs.writeFileSync(paths[i], inputs[keys[i]]);
  const r = spawnSync(HOST, paths, { encoding: 'utf8', maxBuffer: 16 << 20 });
  if (r.error) throw new Error(String(r.error));
  return (r.stdout || '').trim().split('\n')[0] || 'NONE';
}

function loadFixture(name) {
  const dir = path.join(FIX, name);
  return {
    manifest: fs.readFileSync(path.join(dir, 'manifest.json')),
    receipt: fs.readFileSync(path.join(dir, 'receipt.json')),
    artifact: fs.readFileSync(path.join(dir, 'artifact.bin')),
    output: fs.readFileSync(path.join(dir, 'output.bin')),
    region: fs.readFileSync(path.join(dir, 'region.bin')),
  };
}

function clone(f) {
  return Object.fromEntries(Object.entries(f).map(([k, v]) => [k, Buffer.from(v)]));
}

function decode(v, blobs) {
  return Object.fromEntries(
    Object.entries(v.inputs).map(([k, hash]) => [k, Buffer.from(blobs[hash], 'base64')]),
  );
}

const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'f49d-planted-'));
try {
  // (a) existing F-08 matrix
  const ok = loadFixture('ok');
  const fault = loadFixture('internal_fault');
  const matrixCases = buildCases(ok, fault);
  let matrixCaught = 0;
  for (const c of matrixCases) {
    if (c.expected === 'OK') continue;
    const got = runHost(c.inputs, tmp);
    if (got !== c.expected) matrixCaught++;
  }

  // (b) F-49b-style seeded mutation fuzz over OK fixture (same mutation families
  //     as engine/crates/zks-verifier/tests/f49_adversarial.rs and
  //     compiler/tools/v05-verifier-matrix.mjs).
  let s = 0x5630354100000001n;
  const next = () => {
    s = (s + 0x9e3779b97f4a7c15n) & 0xffffffffffffffffn;
    let z = s;
    z = ((z ^ (z >> 30n)) * 0xbf58476d1ce4e5b9n) & 0xffffffffffffffffn;
    z = ((z ^ (z >> 27n)) * 0x94d049bb133111ebn) & 0xffffffffffffffffn;
    return Number(((z ^ (z >> 31n)) & 0xffffffffffffffffn));
  };
  let seededCaught = 0;
  const TRIALS = 200;
  for (let i = 0; i < TRIALS; i++) {
    const f = clone(ok);
    const kind = i % 4;
    if (kind === 0) {
      const pos = next() % f.receipt.length;
      f.receipt[pos] ^= 1 << (next() % 8);
    } else if (kind === 1) {
      const pos = next() % f.output.length;
      f.output[pos] ^= 1 << (next() % 8);
    } else if (kind === 2) {
      const pos = next() % f.region.length;
      f.region[pos] ^= 1 << (next() % 8);
    } else {
      const cut = 1 + (next() % Math.min(64, f.receipt.length - 1));
      f.receipt = f.receipt.subarray(0, f.receipt.length - cut);
    }
    if (runHost(f, tmp) === 'OK') seededCaught++;
  }

  // (c) F-49d one-fault corpus
  const corpus = JSON.parse(fs.readFileSync(CORPUS, 'utf8'));
  let corpusCaught = 0;
  const missed = [];
  for (const v of corpus.vectors) {
    if (v.expect === 'OK') continue;
    const got = runHost(decode(v, corpus.blobs), tmp);
    if (got !== v.expect) {
      corpusCaught++;
      missed.push(`${v.id}:${got}`);
    }
  }
  console.log(JSON.stringify({
    matrix_caught: matrixCaught, matrix_total: matrixCases.filter((c) => c.expected !== 'OK').length,
    seeded_caught: seededCaught, seeded_total: TRIALS,
    corpus_caught: corpusCaught, corpus_total: corpus.vectors.filter((v) => v.expect !== 'OK').length,
    missed: missed.slice(0, 12),
  }));
} finally {
  fs.rmSync(tmp, { recursive: true, force: true });
}
