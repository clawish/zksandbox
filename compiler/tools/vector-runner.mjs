#!/usr/bin/env node
// F-07 vector runner — one deterministic command over all seven vector classes.
//
// Strict acceptance mode wraps the verified stage-3 execution adapter
// (`vector-adapter.mjs`), never passes --allow-gaps, validates corpus structure,
// and reports per-case failures (expected/got status, hash, rule/location) plus
// deterministic class summaries.  `--compile-only` is explicitly non-acceptance
// and exits non-zero.

import fs from 'node:fs';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import {
  CLASS_DIRS,
  REPO_ROOT,
  rewriteRuntimeBindings,
  lowerScript,
} from './vector-adapter.mjs';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const ADAPTER = path.join(__dirname, 'vector-adapter.mjs');
const DEFAULT_VECTORS = path.join(REPO_ROOT, 'vectors');

const VALID_STATUSES = new Set([
  'OK', 'ARRAY_BOUNDS', 'SHAPE_MISMATCH', 'STRING_BOUNDARY',
  'UNCAUGHT', 'STEP_LIMIT', 'MEMORY_LIMIT', 'CALL_DEPTH_LIMIT',
  'OUTPUT_LIMIT', 'reject',
]);

function usage() {
  console.log('usage: vector-runner.mjs [--class <float-edge|string|control|slot|reject|determinism|limits>] [--vectors <dir>] [--compile-only]');
  console.log('  default: strict F-07 acceptance run over all seven classes (no gap allowance)');
  console.log('  --class: local-dev single-class filter; selected class must be present and non-empty');
  console.log('  --compile-only: lower/reject-check only; labelled NON-ACCEPTANCE and exits non-zero');
}

function parseArgs(argv) {
  const opts = { filterClass: null, vectorsRoot: DEFAULT_VECTORS, compileOnly: false };
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    if (a === '--class') {
      if (i + 1 >= argv.length) throw new Error('--class requires a value');
      opts.filterClass = argv[++i];
    } else if (a === '--vectors') {
      if (i + 1 >= argv.length) throw new Error('--vectors requires a directory');
      opts.vectorsRoot = argv[++i];
    } else if (a === '--compile-only') {
      opts.compileOnly = true;
    } else if (a === '--allow-gaps') {
      throw new Error('--allow-gaps is not supported by the F-07 runner; strict mode never allows unchecked gaps');
    } else if (a === '--help' || a === '-h') {
      opts.help = true;
    } else {
      throw new Error(`unknown argument: ${a}`);
    }
  }
  return opts;
}

function resolveSelectedClasses(filterClass) {
  if (!filterClass) return CLASS_DIRS.slice();
  const spec = CLASS_DIRS.find((c) => c.name === filterClass || c.dir === filterClass);
  if (!spec) {
    throw new Error(`unknown vector class '${filterClass}' (expected one of: ${CLASS_DIRS.map((c) => c.name).join(', ')})`);
  }
  return [spec];
}

function checkPrerequisites(selected) {
  const acorn = path.join(__dirname, 'parser/node_modules/acorn/dist/acorn.mjs');
  if (!fs.existsSync(acorn)) {
    throw new Error(
      'missing pinned parser dependency compiler/tools/parser/node_modules/acorn; ' +
      'run `npm --prefix compiler/tools/parser ci` (Node pinned in compiler/tool-versions.json)',
    );
  }
  if (selected.some((s) => s.name === 'reject')) {
    const compilerRoot = path.join(REPO_ROOT, 'compiler');
    const bins = [
      path.join(compilerRoot, 'target/debug/zksandbox'),
      path.join(compilerRoot, 'target/release/zksandbox'),
    ];
    if (!bins.some((p) => fs.existsSync(p))) {
      const carg = spawnSync('cargo', ['--version'], { encoding: 'utf8' });
      if (carg.status !== 0) {
        throw new Error(
          'reject-class prerequisite missing: zksandbox binary not built and cargo unavailable; ' +
          'run `cargo build --locked -p zkvm-subset --bin zksandbox` in compiler/',
        );
      }
    }
  }
}

function preflightCorpus(vectorsRoot, selected) {
  const errors = [];
  const classes = [];
  for (const spec of selected) {
    const root = path.join(vectorsRoot, spec.dir);
    const classErrors = [];
    if (!fs.existsSync(root) || !fs.statSync(root).isDirectory()) {
      classErrors.push({
        name: '<class>', class: spec.name, status: 'fail',
        reason: `missing class directory '${spec.dir}' (class '${spec.name}')`,
      });
    } else {
      let entries;
      try {
        entries = fs.readdirSync(root, { withFileTypes: true })
          .filter((e) => e.isDirectory())
          .map((e) => e.name)
          .sort();
      } catch (e) {
        entries = [];
        classErrors.push({
          name: '<class>', class: spec.name, status: 'fail',
          reason: `cannot read class directory '${spec.dir}': ${e.message || e}`,
        });
      }
      if (entries.length === 0) {
        classErrors.push({
          name: '<class>', class: spec.name, status: 'fail',
          reason: `empty class '${spec.name}': no vector case directories`,
        });
      }
      const seenNames = new Set();
      for (const entry of entries) {
        const dir = path.join(root, entry);
        const casePath = path.join(dir, 'case.json');
        const fail = (reason, name = entry) => classErrors.push({
          name, class: spec.name, status: 'fail', reason,
        });
        if (!fs.existsSync(casePath)) {
          fail('missing case.json');
          continue;
        }
        let caseObj;
        try {
          caseObj = JSON.parse(fs.readFileSync(casePath, 'utf8'));
        } catch (e) {
          fail(`malformed case.json: ${e.message || e}`);
          continue;
        }
        if (!caseObj || typeof caseObj !== 'object' || Array.isArray(caseObj)) {
          fail('malformed case.json: top-level value must be an object');
          continue;
        }
        if (typeof caseObj.name !== 'string' || caseObj.name.length === 0) {
          fail('malformed case.json: missing non-empty string name');
          continue;
        }
        if (seenNames.has(caseObj.name)) {
          fail(`duplicate case name '${caseObj.name}'`, caseObj.name);
          continue;
        }
        seenNames.add(caseObj.name);
        if (caseObj.class !== spec.name) {
          fail(`case.json class '${caseObj.class}' does not match class directory '${spec.name}'`, caseObj.name);
          continue;
        }
        if (typeof caseObj.script !== 'string' || caseObj.script.length === 0) {
          fail('malformed case.json: missing script path', caseObj.name);
          continue;
        }
        const scriptPath = path.join(dir, caseObj.script);
        if (!fs.existsSync(scriptPath) || !fs.statSync(scriptPath).isFile()) {
          fail(`missing script file '${caseObj.script}'`, caseObj.name);
          continue;
        }
        if (typeof caseObj.expected_status !== 'string' || !VALID_STATUSES.has(caseObj.expected_status)) {
          fail(`malformed case.json: expected_status '${caseObj.expected_status}' is not a defined status`, caseObj.name);
          continue;
        }
        if (spec.name === 'reject') {
          if (caseObj.expected_status !== 'reject') {
            fail(`reject case must have expected_status 'reject' (got '${caseObj.expected_status}')`, caseObj.name);
            continue;
          }
          if (typeof caseObj.rule !== 'string' || !/^JS-B([1-9]|1[0-9])$/.test(caseObj.rule)) {
            fail(`malformed case.json: reject rule '${caseObj.rule}' is not JS-B1..JS-B19`, caseObj.name);
            continue;
          }
        } else {
          if (caseObj.expected_status === 'reject') {
            fail('non-reject case has expected_status reject', caseObj.name);
            continue;
          }
          if (typeof caseObj.expected_output_hash !== 'string' || !/^[0-9a-f]{96}$/.test(caseObj.expected_output_hash)) {
            fail('malformed case.json: expected_output_hash must be 96 lowercase hex characters', caseObj.name);
            continue;
          }
        }
        classes.push({ spec, dir, name: caseObj.name, caseObj, scriptPath });
      }
    }
    errors.push(...classErrors);
  }
  return { errors, classes };
}

function formatFailure(c) {
  const parts = [];
  if (c.class === 'reject') {
    const gotRules = Array.isArray(c.gotRules) && c.gotRules.length ? c.gotRules.join(',') : 'none';
    parts.push(`expected_rule=${c.expectedRule ?? '?'} got_rules=${gotRules}`);
    parts.push(`expected_status=reject got_status=${c.gotStatus ?? '?'}`);
    const loc = c.location
      ? `${c.location.file}:${c.location.line}:${c.location.column}`
      : 'none';
    if (c.expectedLine != null || c.expectedColumn != null) {
      parts.push(`expected_location=line:${c.expectedLine ?? '*'} column:${c.expectedColumn ?? '*'}`);
    }
    parts.push(`got_location=${loc}`);
  } else {
    if (c.expectedStatus !== undefined || c.gotStatus !== undefined) {
      parts.push(`expected_status=${c.expectedStatus ?? '?'} got_status=${c.gotStatus ?? '?'}`);
    }
    if (c.expectedHash !== undefined || c.gotHash !== undefined) {
      parts.push(`expected_hash=${c.expectedHash ?? '?'} got_hash=${c.gotHash ?? '?'}`);
    }
  }
  if (c.reason) parts.push(`reason=${c.reason}`);
  return `   ${c.status === 'gap' ? 'GAP' : 'FAIL'} ${c.name} [${c.class}]: ${parts.join('; ')}`;
}

function printSummary(reports) {
  let total = 0;
  let passed = 0;
  let failed = 0;
  let gaps = 0;
  for (const r of reports) {
    total += r.total;
    passed += r.passed;
    failed += r.failed;
    gaps += r.gaps;
    console.log(`== ${r.class}: total=${r.total} pass=${r.passed} fail=${r.failed} gap=${r.gaps}`);
    for (const c of r.cases) {
      if (c.status !== 'pass') console.log(formatFailure(c));
    }
  }
  console.log(`TOTAL: total=${total} pass=${passed} fail=${failed} gap=${gaps}`);
  return { total, passed, failed, gaps };
}

function verifyNonRejectVerdict(c, caseObj) {
  if (c.status !== 'pass') return c;
  if (c.expectedStatus !== caseObj.expected_status || c.gotStatus !== caseObj.expected_status) {
    return { ...c, status: 'fail', reason: 'runner rejected incomplete status assertion from adapter' };
  }
  if (c.expectedHash !== caseObj.expected_output_hash || typeof c.gotHash !== 'string' ||
      !/^[0-9a-f]{96}$/.test(c.gotHash) || c.gotHash !== caseObj.expected_output_hash) {
    return { ...c, status: 'fail', reason: 'runner rejected incomplete output-hash assertion from adapter' };
  }
  if (c.reason) return { ...c, status: 'fail', reason: `adapter pass carried non-empty reason: ${c.reason}` };
  return c;
}

function verifyRejectVerdict(c, caseObj, scriptPath) {
  if (c.status !== 'pass') return c;
  const loc = c.location;
  const locationOk = !!loc && typeof loc.file === 'string' && loc.file.length > 0 &&
    path.resolve(loc.file) === path.resolve(scriptPath) &&
    Number.isInteger(loc.line) && loc.line >= 1 &&
    Number.isInteger(loc.column) && loc.column >= 0 &&
    (caseObj.expected_line == null || loc.line === caseObj.expected_line) &&
    (caseObj.expected_column == null || loc.column === caseObj.expected_column);
  const ruleOk = c.expectedRule === caseObj.rule &&
    Array.isArray(c.gotRules) && c.gotRules.includes(caseObj.rule) && c.locationOk === true;
  if (!ruleOk || !locationOk) {
    return {
      ...c,
      status: 'fail',
      reason: 'runner rejected incomplete reject rule/location assertion from adapter',
    };
  }
  return c;
}

function runCompileOnly(opts, selected, preflight, errors) {
  console.log('NON-ACCEPTANCE MODE: --compile-only (does not assert expected_status or expected_output_hash)');
  if (errors.length > 0) {
    const reports = selected.map((spec) => ({
      class: spec.name, total: 0, passed: 0,
      failed: errors.filter((e) => e.class === spec.name).length,
      gaps: 0,
      cases: errors.filter((e) => e.class === spec.name),
    }));
    printSummary(reports);
    console.log('RESULT: NON-ACCEPTANCE, FAIL (structural errors)');
    process.exitCode = 1;
    return;
  }
  const byClass = new Map(selected.map((s) => [s.name, []]));
  for (const cl of preflight.classes) byClass.get(cl.spec.name).push(cl);
  // Reject class is compile/reject validation; obtain per-case results from adapter.
  let rejectReport = null;
  if (selected.some((s) => s.name === 'reject')) {
    const res = spawnSync(process.execPath, [
      ADAPTER, '--json', '--vectors', opts.vectorsRoot, '--class', 'reject',
    ], { encoding: 'utf8', env: { ...process.env } });
    try {
      const parsed = JSON.parse((res.stdout || '').trim());
      rejectReport = Array.isArray(parsed) ? parsed.find((r) => r.class === 'reject') : null;
    } catch (_) {
      rejectReport = null;
    }
  }
  const reports = [];
  let compileFailures = 0;
  for (const spec of selected) {
    let total = 0;
    let compiled = 0;
    let failed = 0;
    const cases = [];
    if (spec.name === 'reject') {
      if (!rejectReport) {
        total = 1; failed = 1;
        cases.push({
          name: '<reject-class>', class: 'reject', status: 'fail',
          reason: 'reject checker failed to return JSON report',
        });
      } else {
        total = rejectReport.total;
        for (const c of rejectReport.cases) {
          if (c.status === 'pass') { compiled += 1; cases.push(c); }
          else {
            failed += 1;
            cases.push({ ...c, status: c.status === 'gap' ? 'gap' : 'fail' });
          }
        }
      }
    } else {
      for (const cl of byClass.get(spec.name)) {
        total += 1;
        try {
          const raw = fs.readFileSync(cl.scriptPath, 'utf8');
          const src = rewriteRuntimeBindings(raw, cl.caseObj, cl.dir);
          const lowered = lowerScript(src, cl.name);
          if (lowered.error) {
            failed += 1;
            cases.push({
              name: cl.name, class: spec.name, status: 'fail',
              reason: `compile-only lowering failed: ${lowered.error}`,
            });
          } else {
            compiled += 1;
            cases.push({ name: cl.name, class: spec.name, status: 'pass', reason: '' });
          }
        } catch (e) {
          failed += 1;
          cases.push({
            name: cl.name, class: spec.name, status: 'fail',
            reason: `compile-only exception: ${e.message || e}`,
          });
        }
      }
    }
    compileFailures += failed;
    reports.push({ class: spec.name, total, passed: compiled, failed, gaps: 0, cases });
  }
  let total = 0; let compiledTotal = 0; let failedTotal = 0;
  for (const r of reports) {
    total += r.total;
    compiledTotal += r.passed;
    failedTotal += r.failed;
    console.log(`== ${r.class}: total=${r.total} compile=${r.passed} compile_fail=${r.failed} (compile-only)`);
    for (const c of r.cases) {
      if (c.status !== 'pass') console.log(formatFailure(c));
    }
  }
  // printSummary header-free totals already printed; include explicit non-acceptance result.
  console.log(`COMPILE-ONLY TOTAL: total=${total} compiled=${compiledTotal} failed=${failedTotal}`);
  console.log(`RESULT: NON-ACCEPTANCE (compile-only; ${compileFailures > 0 ? 'compile failures present' : 'not a passing vector run'})`);
  process.exitCode = compileFailures > 0 ? 1 : 3;
}

async function runStrict(opts, selected, preflight, errors) {
  if (errors.length > 0) {
    const reports = selected.map((spec) => {
      const classErrors = errors.filter((e) => e.class === spec.name);
      return {
        class: spec.name,
        total: classErrors.length,
        passed: 0,
        failed: classErrors.length,
        gaps: 0,
        cases: classErrors,
      };
    });
    printSummary(reports);
    console.log('RESULT: FAIL (preflight structural errors)');
    process.exitCode = 1;
    return;
  }
  const adapterArgs = [ADAPTER, '--json', '--vectors', opts.vectorsRoot];
  if (opts.filterClass) adapterArgs.push('--class', opts.filterClass);
  const res = spawnSync(process.execPath, adapterArgs, {
    encoding: 'utf8',
    env: { ...process.env },
    maxBuffer: 64 * 1024 * 1024,
  });
  let adapterReports;
  try {
    adapterReports = JSON.parse((res.stdout || '').trim());
    if (!Array.isArray(adapterReports)) throw new Error('adapter JSON report is not an array');
  } catch (e) {
    console.error(`vector runner: adapter failed to produce JSON report (${e.message || e})`);
    if (res.stderr) console.error(res.stderr.trim());
    if (res.stdout) console.error(res.stdout.trim());
    process.exitCode = 2;
    return;
  }
  const byClass = new Map(adapterReports.map((r) => [r.class, r]));
  const caseMap = new Map();
  for (const cl of preflight.classes) caseMap.set(`${cl.spec.name}\0${cl.name}`, cl);
  const reports = [];
  for (const spec of selected) {
    const ar = byClass.get(spec.name);
    if (!ar) {
      reports.push({
        class: spec.name, total: 1, passed: 0, failed: 1, gaps: 0,
        cases: [{
          name: '<class>', class: spec.name, status: 'fail',
          reason: `adapter returned no report for class '${spec.name}'`,
        }],
      });
      continue;
    }
    const expectedCases = preflight.classes.filter((cl) => cl.spec.name === spec.name);
    const seen = new Set();
    const cases = [];
    for (const c of ar.cases || []) {
      seen.add(c.name);
      const cl = caseMap.get(`${spec.name}\0${c.name}`);
      if (!cl) {
        cases.push({
          ...c, class: spec.name, status: 'fail',
          reason: 'adapter reported a case not present in preflighted corpus',
        });
        continue;
      }
      const effective = spec.name === 'reject'
        ? verifyRejectVerdict({ ...c, class: 'reject' }, cl.caseObj, cl.scriptPath)
        : verifyNonRejectVerdict({ ...c, class: spec.name }, cl.caseObj);
      cases.push(effective);
    }
    for (const cl of expectedCases) {
      if (!seen.has(cl.name)) {
        cases.push({
          name: cl.name, class: spec.name, status: 'fail',
          expectedStatus: cl.caseObj.expected_status,
          expectedHash: cl.caseObj.expected_output_hash,
          reason: 'adapter omitted this preflighted case from its report',
        });
      }
    }
    // Deterministic order by case name (adapter already sorts by directory).
    cases.sort((a, b) => String(a.name).localeCompare(String(b.name)));
    const passed = cases.filter((c) => c.status === 'pass').length;
    const failed = cases.filter((c) => c.status === 'fail').length;
    const gaps = cases.filter((c) => c.status === 'gap').length;
    reports.push({
      class: spec.name,
      total: cases.length,
      passed,
      failed,
      gaps,
      cases,
    });
  }
  const totals = printSummary(reports);
  if (res.status !== 0 && totals.failed === 0 && totals.gaps === 0) {
    console.log(`FAIL <adapter> [runner]: adapter exited with status ${res.status} without reporting a failing case`);
    if (res.stderr) console.log(res.stderr.trim());
    totals.failed += 1;
  }
  const strictPass = totals.total > 0 && totals.passed === totals.total &&
    totals.failed === 0 && totals.gaps === 0 && res.status === 0;
  if (strictPass) {
    const filterNote = opts.filterClass ? `; class filter=${opts.filterClass}` : '';
    console.log(`RESULT: PASS (${totals.passed}/${totals.total})${filterNote}`);
    process.exitCode = 0;
  } else {
    console.log(`RESULT: FAIL (${totals.passed}/${totals.total} pass; fail=${totals.failed} gap=${totals.gaps})`);
    process.exitCode = 1;
  }
}

async function main() {
  let opts;
  try {
    opts = parseArgs(process.argv.slice(2));
  } catch (e) {
    console.error(`vector runner: ${e.message || e}`);
    process.exitCode = 2;
    return;
  }
  if (opts.help) { usage(); return; }
  let selected;
  try {
    selected = resolveSelectedClasses(opts.filterClass);
    checkPrerequisites(selected);
  } catch (e) {
    console.error(`vector runner: ${e.message || e}`);
    process.exitCode = 2;
    return;
  }
  const vectorsRoot = path.resolve(opts.vectorsRoot);
  const preflight = preflightCorpus(vectorsRoot, selected);
  if (opts.compileOnly) {
    runCompileOnly(opts, selected, preflight, preflight.errors);
    return;
  }
  await runStrict(opts, selected, preflight, preflight.errors);
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main().catch((e) => { console.error(e); process.exit(2); });
}
