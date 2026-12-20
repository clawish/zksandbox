#!/usr/bin/env node
// F-08d dependency-level boundary check: the verifier normal dependency graph
// must contain no zks-prover or zks-sdk. (zks-verifier's own dev-dependencies may
// still use zks-prover for its test suite.)
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const REPO = path.resolve(__dirname, '..');

function tree(manifest, extra = []) {
  const args = ['tree', '--locked', '--manifest-path', manifest, '--edges', 'normal', ...extra];
  const r = spawnSync('cargo', args, { cwd: REPO, encoding: 'utf8' });
  if (r.status !== 0) {
    throw new Error(`cargo ${args.join(' ')} failed (${r.status}): ${(r.stderr || r.stdout).trim()}`);
  }
  return r.stdout;
}

function check(label, out) {
  const problems = [];
  const lines = out.split('\n').filter(Boolean);
  for (const line of lines) {
    if (/(^|[^A-Za-z0-9_-])(zks-prover|zks-sdk) v/.test(line)) {
      problems.push(`${label} contains forbidden package: ${line.trim()}`);
    }
  }
  if (label === 'zksandbox-verifier' && !lines.some((l) => /(^|[^A-Za-z0-9_-])zks-protocol v/.test(l))) {
    problems.push(`${label} missing verifier-safe zks-protocol dependency`);
  }
  return problems;
}

try {
  const problems = [];
  problems.push(...check('zksandbox-verifier', tree(path.join(REPO, 'verifier/Cargo.toml'))));
  problems.push(...check('zks-verifier', tree(path.join(REPO, 'backend/Cargo.toml'), ['-p', 'zks-verifier'])));
  if (problems.length) {
    for (const p of problems) console.log(`FAIL [dep-check] ${p}`);
    console.log('RESULT [dep-check]: FAIL');
    process.exitCode = 1;
  } else {
    console.log('ok   [dep-check] zksandbox-verifier normal tree: no zks-prover, no zks-sdk (zks-protocol present)');
    console.log('ok   [dep-check] zks-verifier normal tree: no zks-prover, no zks-sdk');
    console.log('RESULT [dep-check]: PASS');
  }
} catch (e) {
  console.log(`FAIL [dep-check] ${e.message}`);
  console.log('RESULT [dep-check]: FAIL');
  process.exitCode = 1;
}
