#!/usr/bin/env node
// V-03c — one deterministic gate for V-03a (independent oracle) and V-03b
// (semantic differential).  No --allow-gaps flag: failures, gaps or missing
// coverage/classification fail closed.

import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { REPO_ROOT } from './vector-loader.mjs';
import { runDifferential } from './semantic-differential.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const ORACLE = path.join(HERE, 'vector-oracle.py');

function main() {
  const json = process.argv.includes('--json');
  if (process.argv.slice(2).some((a) => a === '--allow-gaps')) {
    console.error('v03-gate: --allow-gaps is not supported; V-03 gate is strict');
    process.exitCode = 2;
    return;
  }
  const o = spawnSync('python3', [ORACLE, '--json'], { encoding: 'utf8', cwd: REPO_ROOT });
  let oracle;
  try {
    oracle = JSON.parse(o.stdout);
  } catch (e) {
    console.error(`v03-gate: oracle produced no JSON: ${o.stderr || o.stdout}`);
    process.exitCode = 1;
    return;
  }
  runDifferential().then((diff) => {
    const oracleOk = o.status === 0 && oracle.failed === 0 && oracle.gaps.length === 0 &&
      oracle.passed === oracle.oracle_true && oracle.oracle_true > 0;
    const diffOk = diff.failures.length === 0 &&
      diff.covered + diff.skipped_count === diff.non_reject_total &&
      diff.covered + diff.skipped_count + diff.reject_not_applicable === diff.total_vectors;
    const ok = oracleOk && diffOk;
    const summary = {
      oracle: {
        oracle_true: oracle.oracle_true,
        passed: oracle.passed,
        failed: oracle.failed,
        gaps: oracle.gaps.length,
        out_of_scope: oracle.out_of_scope_count,
      },
      differential: {
        total_vectors: diff.total_vectors,
        non_reject_total: diff.non_reject_total,
        covered: diff.covered,
        skipped: diff.skipped_count,
        reject_out_of_scope: diff.reject_not_applicable,
        failures: diff.failures.length,
        families: diff.families,
        reference_checks: diff.reference_checks,
        skipped_cases: diff.skipped,
      },
      result: ok ? 'PASS' : 'FAIL',
    };
    if (json) {
      console.log(JSON.stringify(summary, null, 2));
    } else {
      console.log(`ORACLE: oracle_true=${oracle.oracle_true} pass=${oracle.passed} fail=${oracle.failed} gaps=${oracle.gaps.length} out_of_scope=${oracle.out_of_scope_count}`);
      for (const f of diff.failures) {
        console.log(`DIFF FAIL ${f.name} [${f.class}]: ${f.reason || 'reference mismatch'}`);
      }
      for (const [family, count] of Object.entries(diff.families)) {
        console.log(`DIFF == ${family}: ${count}`);
      }
      for (const s of diff.skipped) {
        console.log(`DIFF SKIP ${s.name} [${s.class}]: ${s.reason}`);
      }
      console.log(`DIFF REFS: ${JSON.stringify(diff.reference_checks)}`);
      console.log(`DIFFERENTIAL: non_reject=${diff.non_reject_total} covered=${diff.covered} skipped=${diff.skipped_count} reject_out_of_scope=${diff.reject_not_applicable} fail=${diff.failures.length}`);
      console.log(`RESULT: ${ok ? 'PASS' : 'FAIL'} (oracle ${oracle.passed}/${oracle.oracle_true}, differential ${diff.covered}/${diff.non_reject_total} covered, ${diff.skipped_count} explicit skips)`);
    }
    process.exitCode = ok ? 0 : 1;
  }).catch((e) => {
    console.error(e && e.stack ? e.stack : e);
    process.exitCode = 1;
  });
}

main();
