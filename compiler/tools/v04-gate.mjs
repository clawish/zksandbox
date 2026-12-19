#!/usr/bin/env node
// V-04c — one deterministic gate for V-04a boundary fuzzing and V-04b runtime
// semantic-edge fuzzing.  Fixed seeds, bounded iterations, strict fail-closed;
// no --allow-gaps flag.

import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { REPO_ROOT } from './vector-loader.mjs';

if (process.argv.slice(2).some((a) => a === '--allow-gaps')) {
  console.error('v04-gate: --allow-gaps is not supported; V-04 gate is strict');
  process.exit(2);
}
const json = process.argv.includes('--json');

const REQUIRED_A = [
  'region_truncation', 'region_trailing', 'region_huge_lengths', 'region_boundary_offsets',
  'artifact_valid', 'artifact_truncation', 'artifact_trailing', 'artifact_header_meta_len',
  'artifact_malformed_meta', 'artifact_seeded_mutation',
  'receipt_valid', 'receipt_truncation', 'receipt_trailing', 'receipt_malformed',
  'receipt_seeded_mutation', 'manifest_valid', 'manifest_truncation', 'manifest_trailing',
  'manifest_seeded_mutation',
];
const REQUIRED_B = [
  'softfloat_edges', 'softfloat_seeded_random', 'number_to_string_oracle_sweep',
  'i64_divrem_boundaries', 'utf8_codepoint_limits', 'utf8_byte_boundaries',
  'arrays_model', 'arrays_bounds', 'shapes_conformance',
  'json_depth_64_65', 'json_cycles', 'json_bad_offsets',
  'limit_step', 'limit_cycles', 'limit_memory', 'limit_call_depth', 'limit_output',
  'limit_internal_fault', 'fault_messages', 'fault_catchability',
];

function runSuite(pkg, testName, prefix, required) {
  const r = spawnSync('cargo', [
    'test', '--locked', '-p', pkg, '--test', testName, '--', '--nocapture',
  ], {
    cwd: path.join(REPO_ROOT, 'compiler'),
    encoding: 'utf8',
    env: { ...process.env, CARGO_TERM_COLOR: 'never' },
    maxBuffer: 32 * 1024 * 1024,
    timeout: 180000,
  });
  const out = `${r.stdout || ''}\n${r.stderr || ''}`;
  if (r.error || r.status !== 0) {
    return { ok: false, error: `cargo test exited ${r.status}${r.error ? ` (${r.error.message})` : ''}`, output: out };
  }
  const line = out.split('\n').find((l) => l.startsWith(`${prefix} PASS seed=`));
  if (!line) return { ok: false, error: `missing ${prefix} PASS summary line`, output: out };
  const seed = /seed=(0x[0-9a-f]+)/.exec(line)?.[1];
  const total = Number((/ (?:cases|checks)=(\d+)/.exec(line) || [])[1]);
  const catsRaw = /categories=(.*)$/.exec(line)?.[1] || '';
  const categories = {};
  for (const part of catsRaw.split(',')) {
    const [k, v] = part.split('=');
    if (k) categories[k] = Number(v);
  }
  const missing = required.filter((k) => !categories[k]);
  if (!seed || !Number.isFinite(total) || total <= 0 || missing.length) {
    return { ok: false, error: `incomplete summary: seed=${seed} total=${total} missing=${missing.join(',')}`, output: out };
  }
  return { ok: true, seed, total, categories, line };
}

const a = runSuite('zkvm-receipt', 'v04_boundary_fuzz', 'V04A', REQUIRED_A);
const b = runSuite('zkvm-runtime', 'v04_runtime_fuzz', 'V04B', REQUIRED_B);
const ok = a.ok && b.ok;
const report = {
  result: ok ? 'PASS' : 'FAIL',
  v04a: a.ok ? { seed: a.seed, cases: a.total, categories: a.categories } : { error: a.error },
  v04b: b.ok ? { seed: b.seed, checks: b.total, categories: b.categories } : { error: b.error },
  explicit_skips: [],
  skipped_not_counted: 0,
};
if (json) {
  console.log(JSON.stringify(report, null, 2));
} else {
  if (a.ok) {
    console.log(`V04A: PASS seed=${a.seed} cases=${a.total} categories=${Object.entries(a.categories).map(([k, v]) => `${k}=${v}`).join(',')}`);
  } else {
    console.error(`V04A: FAIL ${a.error}`);
    console.error(a.output.trim());
  }
  if (b.ok) {
    console.log(`V04B: PASS seed=${b.seed} checks=${b.total} categories=${Object.entries(b.categories).map(([k, v]) => `${k}=${v}`).join(',')}`);
  } else {
    console.error(`V04B: FAIL ${b.error}`);
    console.error(b.output.trim());
  }
  console.log('EXPLICIT SKIPS: none (0 categories skipped; skipped categories never counted as passed)');
  console.log(`RESULT: ${ok ? 'PASS' : 'FAIL'} (V-04a ${a.ok ? a.total : 0} cases, V-04b ${b.ok ? b.total : 0} checks)`);
}
process.exitCode = ok ? 0 : 1;
