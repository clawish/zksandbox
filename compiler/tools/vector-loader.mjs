#!/usr/bin/env node
// V-02 shared vector loader / exhaustive coverage gate.
// One loader feeds the F-07 runner, the execution adapter, and runtime tests
// (via the JSON CLI). Vectors/*/*/case.json remain the only expectation format.

import fs from 'node:fs';
import crypto from 'node:crypto';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
export const REPO_ROOT = path.resolve(__dirname, '../..');

export const CLASS_DIRS = [
  { dir: 'float', name: 'float-edge' },
  { dir: 'string', name: 'string' },
  { dir: 'control', name: 'control' },
  { dir: 'slot', name: 'slot' },
  { dir: 'reject', name: 'reject' },
  { dir: 'determinism', name: 'determinism' },
  { dir: 'limits', name: 'limits' },
];

const CLASS_BY_NAME = new Map(CLASS_DIRS.map((c) => [c.name, c]));
const CLASS_BY_DIR = new Map(CLASS_DIRS.map((c) => [c.dir, c]));
export function outputHash(bytes) {
  const len = Buffer.alloc(8);
  len.writeBigUInt64BE(BigInt(bytes.length));
  return crypto
    .createHash('sha384')
    .update(Buffer.from('zksandbox/output/v1\0', 'utf8'))
    .update(len)
    .update(bytes)
    .digest('hex');
}

export const NON_REJECT_STATUSES = new Set([
  'OK', 'ARRAY_BOUNDS', 'SHAPE_MISMATCH', 'STRING_BOUNDARY',
  'UNCAUGHT', 'STEP_LIMIT', 'MEMORY_LIMIT', 'CALL_DEPTH_LIMIT',
  'OUTPUT_LIMIT',
]);

const DEFAULT_STEP_LIMIT = 10_000_000;
const DEFAULT_RUN_MEMORY_LIMIT = 67_108_864;
const DEFAULT_MAX_CYCLES = 1_048_576;
const HEX64 = /^[0-9a-f]{64}$/;
const HEX96 = /^[0-9a-f]{96}$/;
const RULE_RE = /^JS-B([1-9]|1[0-9])$/;

function isPositiveSafeInt(v) {
  return typeof v === 'number' && Number.isSafeInteger(v) && v > 0;
}
function isNonNegativeSafeInt(v) {
  return typeof v === 'number' && Number.isSafeInteger(v) && v >= 0;
}
function isPlainObject(v) {
  return v !== null && typeof v === 'object' && !Array.isArray(v);
}
function utf8Valid(bytes) {
  try {
    new TextDecoder('utf-8', { fatal: true }).decode(bytes);
    return true;
  } catch (_) {
    return false;
  }
}
function relPosix(root, p) {
  return path.relative(root, p).split(path.sep).join('/');
}

function pushError(errors, cls, name, reason, kind = 'error') {
  errors.push({ class: cls, name, status: 'fail', reason, kind });
}

function validateOptionalLimit(caseObj, key, errors, cls, name, { allowNull = false } = {}) {
  if (!(key in caseObj)) return undefined;
  const v = caseObj[key];
  if (allowNull && v === null) return null;
  if (!isPositiveSafeInt(v)) {
    pushError(errors, cls, name, `malformed case.json: ${key} must be a positive integer${allowNull ? ' or null' : ''}`, 'malformed');
    return undefined;
  }
  return v;
}

function loadCase(vectorsRoot, spec, dir, entryName, errors) {
  const name0 = entryName;
  const casePath = path.join(dir, 'case.json');
  if (!fs.existsSync(casePath) || !fs.statSync(casePath).isFile()) {
    pushError(errors, spec.name, name0, 'missing case.json', 'missing');
    return null;
  }
  let raw;
  try {
    raw = fs.readFileSync(casePath, 'utf8');
  } catch (e) {
    pushError(errors, spec.name, name0, `unreadable case.json: ${e.message || e}`, 'unreadable');
    return null;
  }
  let caseObj;
  try {
    caseObj = JSON.parse(raw);
  } catch (e) {
    pushError(errors, spec.name, name0, `malformed case.json: ${e.message || e}`, 'malformed');
    return null;
  }
  if (!isPlainObject(caseObj)) {
    pushError(errors, spec.name, name0, 'malformed case.json: top-level value must be an object', 'malformed');
    return null;
  }
  const name = caseObj.name;
  if (typeof name !== 'string' || name.length === 0) {
    pushError(errors, spec.name, name0, 'malformed case.json: missing non-empty string name', 'malformed');
    return null;
  }
  const fail = (reason, kind = 'malformed') => {
    pushError(errors, spec.name, name, reason, kind);
    return null;
  };
  const ALLOWED_KEYS = new Set([
    'name', 'class', 'rule', 'script', 'input', 'seed',
    'step_limit', 'run_memory_limit', 'max_cycles', 'max_output_bytes', 'max_call_depth',
    'expected_status', 'expected_output_hash', 'oracle', 'oracle_output',
    'expected_line', 'expected_column',
  ]);
  for (const key of Object.keys(caseObj)) {
    if (!ALLOWED_KEYS.has(key)) {
      return fail(`malformed case.json: undocumented field '${key}'`);
    }
  }
  if (caseObj.class !== spec.name) {
    return fail(`case.json class '${caseObj.class}' does not match class directory '${spec.name}'`);
  }
  if (typeof caseObj.script !== 'string' || caseObj.script.length === 0) {
    return fail('malformed case.json: missing script path');
  }
  const scriptPath = path.resolve(dir, caseObj.script);
  if (!scriptPath.startsWith(path.resolve(dir) + path.sep)) {
    return fail(`malformed case.json: script path '${caseObj.script}' escapes case directory`);
  }
  let scriptPathStat;
  try { scriptPathStat = fs.statSync(scriptPath); } catch (_) { scriptPathStat = null; }
  if (!scriptPathStat || !scriptPathStat.isFile()) {
    return fail(`missing script file '${caseObj.script}'`, 'missing');
  }
  let scriptText;
  try {
    scriptText = fs.readFileSync(scriptPath, 'utf8');
  } catch (e) {
    return fail(`unreadable script file '${caseObj.script}': ${e.message || e}`, 'unreadable');
  }

  if (typeof caseObj.expected_status !== 'string') {
    return fail('malformed case.json: missing expected_status');
  }
  let rule = caseObj.rule;
  if (rule === undefined) rule = null;
  let inputBytes = Buffer.alloc(0);
  let inputHex = '';
  if ('input' in caseObj) {
    if (typeof caseObj.input !== 'string' || caseObj.input.length === 0) {
      return fail('malformed case.json: input must be a non-empty relative path');
    }
    const inputPath = path.resolve(dir, caseObj.input);
    if (!inputPath.startsWith(path.resolve(dir) + path.sep)) {
      return fail(`malformed case.json: input path '${caseObj.input}' escapes case directory`);
    }
    try {
      const st = fs.statSync(inputPath);
      if (!st.isFile()) throw new Error('not a regular file');
      inputBytes = fs.readFileSync(inputPath);
    } catch (e) {
      return fail(`unreadable input file '${caseObj.input}': ${e.message || e}`, 'unreadable');
    }
    if (!utf8Valid(inputBytes)) {
      return fail(`input file '${caseObj.input}' is not well-formed UTF-8 (IO-B1)`);
    }
    inputHex = inputBytes.toString('hex');
  }

  let seedHex = '00'.repeat(32);
  if ('seed' in caseObj) {
    if (typeof caseObj.seed !== 'string' || !HEX64.test(caseObj.seed)) {
      return fail('malformed case.json: seed must be 64 lowercase hex characters');
    }
    seedHex = caseObj.seed;
  }
  const seedBytes = Buffer.from(seedHex, 'hex');

  const stepLimit = validateOptionalLimit(caseObj, 'step_limit', errors, spec.name, name);
  if (errors.some((e) => e.class === spec.name && e.name === name)) return null;
  const runMemoryLimit = validateOptionalLimit(caseObj, 'run_memory_limit', errors, spec.name, name, { allowNull: true });
  if (errors.some((e) => e.class === spec.name && e.name === name)) return null;
  const maxCycles = validateOptionalLimit(caseObj, 'max_cycles', errors, spec.name, name);
  if (errors.some((e) => e.class === spec.name && e.name === name)) return null;
  const maxOutputBytes = validateOptionalLimit(caseObj, 'max_output_bytes', errors, spec.name, name, { allowNull: true });
  if (errors.some((e) => e.class === spec.name && e.name === name)) return null;
  const maxCallDepth = validateOptionalLimit(caseObj, 'max_call_depth', errors, spec.name, name, { allowNull: true });
  if (errors.some((e) => e.class === spec.name && e.name === name)) return null;

  if ('oracle' in caseObj && typeof caseObj.oracle !== 'boolean') {
    return fail('malformed case.json: oracle must be boolean');
  }
  if ('oracle_output' in caseObj && caseObj.oracle_output !== null && typeof caseObj.oracle_output !== 'string') {
    return fail('malformed case.json: oracle_output must be a string');
  }
  let expectedLine = null;
  let expectedColumn = null;
  if ('expected_line' in caseObj) {
    if (!isPositiveSafeInt(caseObj.expected_line)) return fail('malformed case.json: expected_line must be a positive integer');
    expectedLine = caseObj.expected_line;
  }
  if ('expected_column' in caseObj) {
    if (!isNonNegativeSafeInt(caseObj.expected_column)) return fail('malformed case.json: expected_column must be a non-negative integer');
    expectedColumn = caseObj.expected_column;
  }

  if (spec.name === 'reject') {
    if (caseObj.expected_status !== 'reject') {
      return fail(`reject case must have expected_status 'reject' (got '${caseObj.expected_status}')`);
    }
    if (typeof rule !== 'string' || !RULE_RE.test(rule)) {
      return fail(`malformed case.json: reject rule '${rule}' is not JS-B1..JS-B19`);
    }
    if ('expected_output_hash' in caseObj) {
      return fail('malformed case.json: reject case must omit expected_output_hash');
    }
  } else {
    if (caseObj.expected_status === 'reject' || !NON_REJECT_STATUSES.has(caseObj.expected_status)) {
      return fail(`malformed case.json: expected_status '${caseObj.expected_status}' is not a defined status`);
    }
    if (rule !== null) {
      return fail('malformed case.json: non-reject case rule must be null or omitted');
    }
    if (typeof caseObj.expected_output_hash !== 'string' || !HEX96.test(caseObj.expected_output_hash)) {
      return fail('malformed case.json: expected_output_hash must be 96 lowercase hex characters');
    }
    if (typeof caseObj.oracle !== 'boolean') {
      return fail('malformed case.json: missing boolean oracle');
    }
  }

  const effective = {
    step_limit: stepLimit !== undefined ? stepLimit : DEFAULT_STEP_LIMIT,
    run_memory_limit: runMemoryLimit !== undefined ? (runMemoryLimit === null ? DEFAULT_RUN_MEMORY_LIMIT : runMemoryLimit) : DEFAULT_RUN_MEMORY_LIMIT,
    max_cycles: maxCycles !== undefined ? maxCycles : DEFAULT_MAX_CYCLES,
    max_output_bytes: maxOutputBytes !== undefined ? maxOutputBytes : null,
    max_call_depth: maxCallDepth !== undefined ? maxCallDepth : null,
  };
  const loaded = {
    ...caseObj,
    rule,
    dir,
    casePath,
    scriptPath,
    scriptText,
    inputBytes,
    inputHex,
    seedHex,
    seedBytes,
    effectiveLimits: effective,
    expectedLine,
    expectedColumn,
    _classDir: spec.dir,
    _absDir: path.resolve(vectorsRoot, dir),
  };
  // Used by adapter/runner: loaded.caseObj is this object itself for compatibility.
  loaded.caseObj = loaded;
  return loaded;
}

function findCaseJsonFiles(root) {
  const found = [];
  function walk(dir) {
    let entries;
    try { entries = fs.readdirSync(dir, { withFileTypes: true }); } catch (_) { return; }
    entries.sort((a, b) => a.name.localeCompare(b.name));
    for (const e of entries) {
      const full = path.join(dir, e.name);
      if (e.isDirectory()) {
        walk(full);
      } else if (e.isFile() && e.name === 'case.json') {
        found.push(full);
      }
    }
  }
  walk(root);
  return found;
}

function loadCoverage(vectorsRoot, selected, loadedCases, errors, requireCoverage) {
  const coveragePath = path.join(vectorsRoot, 'coverage.json');
  const coverageByKey = new Map();
  const summary = { runtime: 0, gaps: 0, total: loadedCases.length };
  if (!fs.existsSync(coveragePath)) {
    if (requireCoverage) {
      pushError(errors, '<coverage>', '<coverage>', 'missing coverage mapping file coverage.json', 'coverage');
    }
    return { summary, entries: [] };
  }
  let cov;
  try {
    cov = JSON.parse(fs.readFileSync(coveragePath, 'utf8'));
  } catch (e) {
    pushError(errors, '<coverage>', '<coverage>', `malformed coverage.json: ${e.message || e}`, 'coverage');
    return { summary, entries: [] };
  }
  if (!isPlainObject(cov) || cov.v !== 1 || !Array.isArray(cov.vectors)) {
    pushError(errors, '<coverage>', '<coverage>', 'malformed coverage.json: expected {v:1, vectors:[...]}', 'coverage');
    return { summary, entries: [] };
  }
  for (const item of cov.vectors) {
    if (!isPlainObject(item) || typeof item.class !== 'string' || typeof item.name !== 'string' || item.name.length === 0) {
      pushError(errors, '<coverage>', '<coverage>', 'malformed coverage.json entry: requires class and name', 'coverage');
      continue;
    }
    if (!CLASS_BY_NAME.has(item.class)) {
      pushError(errors, item.class, item.name, `coverage mapping references unknown class '${item.class}'`, 'coverage');
      continue;
    }
    const key = `${item.class}::${item.name}`;
    if (coverageByKey.has(key)) {
      pushError(errors, item.class, item.name, `duplicate coverage mapping for ${item.class}/${item.name}`, 'coverage');
      continue;
    }
    if (item.mode !== 'runtime' && item.mode !== 'gap') {
      pushError(errors, item.class, item.name, `malformed coverage mapping for ${item.class}/${item.name}: mode must be runtime or gap`, 'coverage');
      continue;
    }
    if (item.mode === 'runtime' && (typeof item.path !== 'string' || item.path.length === 0)) {
      pushError(errors, item.class, item.name, `malformed coverage mapping for ${item.class}/${item.name}: runtime path required`, 'coverage');
      continue;
    }
    if (item.mode === 'gap' && (typeof item.reason !== 'string' || item.reason.length === 0)) {
      pushError(errors, item.class, item.name, `malformed coverage mapping for ${item.class}/${item.name}: gap reason required`, 'coverage');
      continue;
    }
    coverageByKey.set(key, item);
  }
  const selectedNames = new Set(selected.map((s) => s.name));
  const seen = new Set();
  // Coverage entries for unselected classes are validated for shape/duplicates
  // above but are not required/forbidden on a filtered run.
  for (const c of loadedCases) {
    const key = `${c.class}::${c.name}`;
    const covEntry = coverageByKey.get(key);
    if (!covEntry) {
      pushError(errors, c.class, c.name, `missing coverage mapping for ${c.class}/${c.name}`, 'coverage');
      continue;
    }
    seen.add(key);
    c.coverage = { mode: covEntry.mode, path: covEntry.path, reason: covEntry.reason, note: covEntry.note };
    if (covEntry.mode === 'runtime') summary.runtime += 1;
    else summary.gaps += 1;
  }
  for (const [key, item] of coverageByKey.entries()) {
    if (!selectedNames.has(item.class)) continue;
    if (!seen.has(key)) {
      pushError(errors, item.class, item.name, `stale coverage mapping entry for ${item.class}/${item.name}`, 'coverage');
    }
  }
  return { summary, entries: [...coverageByKey.values()] };
}

export function loadCorpus(vectorsRoot, { filterClass = null, requireCoverage = true } = {}) {
  const root = path.resolve(vectorsRoot);
  const errors = [];
  let selected = CLASS_DIRS.slice();
  if (filterClass) {
    const spec = CLASS_DIRS.find((c) => c.name === filterClass || c.dir === filterClass);
    if (!spec) {
      pushError(errors, String(filterClass), '<class>', `unknown vector class '${filterClass}'`, 'class');
      selected = [];
    } else {
      selected = [spec];
    }
  }
  const cases = [];
  const loadedByClass = new Map(selected.map((s) => [s.name, []]));
  if (!fs.existsSync(root) || !fs.statSync(root).isDirectory()) {
    for (const spec of selected) {
      pushError(errors, spec.name, '<class>', `missing class directory '${spec.dir}' (class '${spec.name}')`, 'class');
    }
    return { errors, cases, classes: selected, loadedByClass, coverage: { runtime: 0, gaps: 0, total: 0 } };
  }
  // Unaccounted top-level class directories on full runs.
  if (!filterClass) {
    for (const e of fs.readdirSync(root, { withFileTypes: true }).sort((a, b) => a.name.localeCompare(b.name))) {
      if (!e.isDirectory()) continue;
      if (!CLASS_BY_DIR.has(e.name)) {
        pushError(errors, e.name, '<class>', `unaccounted class directory '${e.name}'`, 'unaccounted');
      }
    }
  }
  // Find every case.json under the vectors root and reject any path not
  // matching <known-class>/<case-dir>/case.json.
  const caseFiles = findCaseJsonFiles(root);
  for (const f of caseFiles) {
    const rel = relPosix(root, f);
    const parts = rel.split('/');
    const valid = parts.length === 3 && parts[2] === 'case.json' && CLASS_BY_DIR.has(parts[0]);
    if (!valid) {
      pushError(errors, parts[0] || '<root>', parts[1] || '<case>', `unaccounted case.json at '${rel}'`, 'unaccounted');
    } else if (filterClass && !selected.some((s) => s.dir === parts[0])) {
      // fine: not selected
    }
  }
  for (const spec of selected) {
    const clsRoot = path.join(root, spec.dir);
    if (!fs.existsSync(clsRoot) || !fs.statSync(clsRoot).isDirectory()) {
      pushError(errors, spec.name, '<class>', `missing class directory '${spec.dir}' (class '${spec.name}')`, 'class');
      continue;
    }
    let entries;
    try {
      entries = fs.readdirSync(clsRoot, { withFileTypes: true }).sort((a, b) => a.name.localeCompare(b.name));
    } catch (e) {
      pushError(errors, spec.name, '<class>', `cannot read class directory '${spec.dir}': ${e.message || e}`, 'unreadable');
      continue;
    }
    const dirs = entries.filter((e) => e.isDirectory()).map((e) => e.name);
    for (const e of entries) {
      if (!e.isDirectory() && !e.name.startsWith('.')) {
        pushError(errors, spec.name, e.name, `unaccounted file '${e.name}' in class directory '${spec.dir}'`, 'unaccounted');
      }
    }
    if (dirs.length === 0) {
      pushError(errors, spec.name, '<class>', `empty class '${spec.name}': no vector case directories`, 'class');
      continue;
    }
    const seenNames = new Set();
    for (const entry of dirs) {
      const dir = path.join(clsRoot, entry);
      const c = loadCase(root, spec, dir, entry, errors);
      if (!c) continue;
      if (seenNames.has(c.name)) {
        pushError(errors, spec.name, c.name, `duplicate case name '${c.name}'`, 'duplicate');
        continue;
      }
      seenNames.add(c.name);
      cases.push(c);
      loadedByClass.get(spec.name).push(c);
    }
  }
  const cov = loadCoverage(root, selected, cases, errors, requireCoverage);
  return {
    errors,
    cases,
    classes: selected.map((spec) => ({ spec, cases: loadedByClass.get(spec.name) || [] })),
    loadedByClass,
    coverage: cov.summary,
  };
}

export function coverageMapForCases(cases) {
  const out = [];
  for (const c of cases) out.push({ class: c.class, name: c.name, mode: c.coverage.mode, path: c.coverage.path, reason: c.coverage.reason, note: c.coverage.note });
  return out;
}

function main() {
  const args = process.argv.slice(2);
  let vectorsRoot = process.env.ZKVM_VECTORS || path.join(REPO_ROOT, 'vectors');
  let filterClass = null;
  let json = false;
  let noCoverage = false;
  for (let i = 0; i < args.length; i++) {
    const a = args[i];
    if (a === '--vectors') vectorsRoot = args[++i];
    else if (a === '--class') filterClass = args[++i];
    else if (a === '--json') json = true;
    else if (a === '--no-coverage') noCoverage = true;
    else if (a === '--help' || a === '-h') {
      console.log('usage: vector-loader.mjs [--vectors <dir>] [--class <name>] [--json] [--no-coverage]');
      return;
    } else {
      console.error(`vector-loader: unknown argument ${a}`);
      process.exitCode = 2;
      return;
    }
  }
  const res = loadCorpus(vectorsRoot, { filterClass, requireCoverage: !noCoverage });
  const output = {
    errors: res.errors,
    coverage: res.coverage,
    classes: res.classes.map((c) => ({ dir: c.spec.dir, name: c.spec.name, total: c.cases.length })),
    cases: res.cases.map((c) => ({
      name: c.name,
      class: c.class,
      classDir: c._classDir,
      dir: c._absDir,
      casePath: c.casePath,
      scriptPath: c.scriptPath,
      script: c.script,
      scriptText: c.scriptText,
      rule: c.rule,
      inputPath: c.input || null,
      inputHex: c.inputHex,
      seedHex: c.seedHex,
      limits: c.effectiveLimits,
      expectedStatus: c.expected_status,
      expectedOutputHash: c.expected_output_hash || null,
      expectedLine: c.expectedLine,
      expectedColumn: c.expectedColumn,
      oracle: c.oracle ?? null,
      oracleOutput: c.oracle_output ?? null,
      coverage: c.coverage || null,
    })),
  };
  if (json) console.log(JSON.stringify(output, null, 2));
  else {
    for (const cl of output.classes) console.log(`== ${cl.name}: loaded=${cl.total}`);
    console.log(`COVERAGE: total=${res.coverage.total} runtime=${res.coverage.runtime} gaps=${res.coverage.gaps}`);
    for (const e of res.errors) console.log(`FAIL ${e.name} [${e.class}]: ${e.reason}`);
  }
  if (res.errors.length > 0) process.exitCode = 1;
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main();
}
