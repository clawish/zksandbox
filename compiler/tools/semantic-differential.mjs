#!/usr/bin/env node
// V-03b — semantic differential beyond F-04.3 bridge operations.
//
// Actual behavior under test: the stage-3 lowered WASM artifact executed in
// Node/V8 WebAssembly (via vector-adapter.mjs runOneVector), with runtime
// limit/fault instrumentation.  References are independent of the runtime and
// lowering:
//   * Node/V8 native JS + host shim for standard-intersection programs
//   * V-03a independent from-spec oracle for pinned float/UTF-8-literal laws
//   * annex C.2 / §4.3 spec fault/limit table for pinned status/outcome mapping
//   * pinned optional-field canonical-shape law for the shape fixture
// Host-dependent/pinned-law string cases are listed as explicit skips and do
// not count as passes; compile-time rejects are reported out of scope.

import crypto from 'node:crypto';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { loadCorpus, outputHash, REPO_ROOT } from './vector-loader.mjs';
import { runOneVector } from './vector-adapter.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const ORACLE = path.join(HERE, 'vector-oracle.py');

// Annex C.2 pinned fault messages (spec text, not runtime/vector constants).
const SPEC_FAULT = {
  R01: 'shape mismatch: value does not conform to declared shape',
  R02: 'array index out of bounds',
  R03: 'string offset is not on a codepoint boundary',
  R08: 'cyclic structure in JSON.stringify',
  R09_1: 'invalid JSON at offset 1',
  R17: 'slot argument is not JSON-shaped',
  R21: 'JSON nesting depth exceeded',
};
// §4.3 limit outcome reasons (spec text).
const SPEC_LIMIT = {
  step: 'step limit exceeded',
  cycle: 'cycle budget exhausted',
  memory: 'memory limit exceeded',
  call_depth: 'call depth limit exceeded',
  output: 'output limit exceeded',
};

function outcomeDoc(status, message) {
  return JSON.stringify({ status, error: { name: 'Error', message } });
}
const out = (s) => Buffer.from(s, 'utf8');
const doc = (status, message) => out(outcomeDoc(status, message));

function throwMessageFromScript(script) {
  const m = /new\s+Error\s*\(\s*"((?:\\.|[^"\\])*)"\s*\)/.exec(script);
  if (!m) throw new Error('cannot extract Error message from script');
  return JSON.parse(`"${m[1]}"`);
}

function buildFaultScenarios() {
  const s = {};
  const caught = (name, fault) => { s[name] = { status: 'OK', output: out(SPEC_FAULT[fault]), ref: `spec-fault:${fault}` }; };
  const uncaught = (name, status, fault) => { s[name] = { status, output: doc(status, SPEC_FAULT[fault]), ref: `spec-fault:${fault}` }; };
  const limit = (name, status, key) => { s[name] = { status, output: doc(status, SPEC_LIMIT[key]), ref: `spec-limit:${key}` }; };

  caught('limits-array-bounds-caught', 'R02');
  uncaught('limits-array-bounds', 'ARRAY_BOUNDS', 'R02');
  uncaught('limits-cyclic-json', 'UNCAUGHT', 'R08');
  caught('limits-cyclic-json-caught', 'R08');
  uncaught('limits-invalid-json', 'UNCAUGHT', 'R09_1');
  caught('limits-invalid-json-caught', 'R09_1');
  uncaught('limits-json-depth', 'UNCAUGHT', 'R21');
  caught('limits-json-depth-caught', 'R21');
  uncaught('limits-shape-mismatch', 'SHAPE_MISMATCH', 'R01');
  uncaught('limits-slot-arg-shape', 'UNCAUGHT', 'R17');
  uncaught('limits-string-boundary', 'STRING_BOUNDARY', 'R03');
  caught('string-boundary-caught', 'R03');
  caught('string-shape-mismatch-caught', 'R01');

  limit('limits-step-limit', 'STEP_LIMIT', 'step');
  limit('limits-cycle-budget', 'STEP_LIMIT', 'cycle');
  limit('limits-memory-limit', 'MEMORY_LIMIT', 'memory');
  limit('limits-call-depth', 'CALL_DEPTH_LIMIT', 'call_depth');
  limit('limits-output-cap', 'OUTPUT_LIMIT', 'output');
  return s;
}

const FAULT_SCENARIOS = buildFaultScenarios();

const SKIPPED_HOST_DEPENDENT = {
  'string-byte-indexing-utf8': 'pinned UTF-8 byte indexing is not JS UTF-16 string indexing',
  'string-byte-length-utf8': 'pinned UTF-8 byte .length differs from JS UTF-16 .length',
  'string-byte-length-widths': 'pinned UTF-8 byte .length differs from JS UTF-16 .length',
  'string-case-mapping': 'pinned Unicode version tables; Node/V8 host Unicode version is host-dependent',
};

const STANDARD_STRING_NODE = new Set([
  'string-ascii-hello',
  'string-utf8-arche',
  'string-concat-concat',
  'string-index-includes',
  'string-json-int-keys',
  'string-repeat-ab',
  'string-replace-dollar',
  'string-split-basic',
  'string-starts-ends',
  'string-trim-unicode',
]);

function runNodeReference(caseObj) {
  const chunks = [];
  const input = Buffer.from(caseObj.inputHex || '', 'hex').toString('utf8');
  const seed = caseObj.seedHex;
  const __call = (name, args) => {
    if (name === 'output.write') {
      chunks.push(Buffer.from(String(args[0]), 'utf8'));
      return undefined;
    }
    if (name === 'crypto.sha256') {
      return crypto.createHash('sha256').update(String(args[0]), 'utf8').digest('hex');
    }
    if (name === 'outbound.request') return undefined;
    throw new Error(`unknown slot ${name}`);
  };
  const readInput = () => input;
  const __seed = () => seed;
  const fn = new Function('__call', 'readInput', '__seed', caseObj.scriptText);
  fn(__call, readInput, __seed);
  return { status: 'OK', output: Buffer.concat(chunks), ref: 'node-v8' };
}

function referenceShapeOptional(caseObj) {
  const script = caseObj.scriptText;
  if (!/\/\/\s*shape:\s*\{\s*id:\s*number\s*,\s*name\?\s*:\s*string\s*\}/.test(script)) {
    throw new Error('shape fixture annotation not recognized by independent reference');
  }
  const m = /JSON\.parse\(\s*"((?:\\.|[^"\\])*)"\s*\)/.exec(script);
  if (!m) throw new Error('shape fixture JSON.parse input literal not found');
  const inputText = JSON.parse(`"${m[1]}"`);
  const parsed = JSON.parse(inputText);
  if (typeof parsed.id !== 'number') throw new Error('shape fixture input id not number');
  // Pinned law: optional absent field materializes as null; key order creation.
  const materialized = { id: parsed.id, name: parsed.name === undefined ? null : parsed.name };
  return { status: 'OK', output: out(JSON.stringify(materialized)), ref: 'spec-shape-optional' };
}

function runOracleJson() {
  const r = spawnSync('python3', [ORACLE, '--json'], { encoding: 'utf8', cwd: REPO_ROOT });
  if (r.status !== 0) {
    throw new Error(`independent oracle failed: ${r.stderr || r.stdout}`);
  }
  const j = JSON.parse(r.stdout);
  const map = new Map();
  for (const x of j.results) map.set(`${x.class}::${x.name}`, x);
  return map;
}

function classify(caseObj) {
  if (caseObj.class === 'reject') return { kind: 'reject_not_applicable' };
  if (SKIPPED_HOST_DEPENDENT[caseObj.name]) {
    return { kind: 'skip', reason: SKIPPED_HOST_DEPENDENT[caseObj.name] };
  }
  if (caseObj.class === 'float-edge') return { kind: 'oracle', family: 'softfloat/float-edge (spec oracle)' };
  if (FAULT_SCENARIOS[caseObj.name] || caseObj.name === 'limits-uncaught-throw') {
    return { kind: 'fault', family: 'fault/limit status mapping (spec table)' };
  }
  if (caseObj.name === 'string-json-optional-null') return { kind: 'shape', family: 'arrays/shapes/canonical JSON' };
  if (caseObj.class === 'control') return { kind: 'node', family: 'control/arrays/sort (Node V8)' };
  if (caseObj.class === 'slot') return { kind: 'node', family: 'slot/seed/output paths (Node V8)' };
  if (caseObj.class === 'determinism') return { kind: 'node', family: 'determinism/output paths (Node V8)' };
  if (caseObj.class === 'string' && STANDARD_STRING_NODE.has(caseObj.name)) {
    return { kind: 'node', family: 'UTF-8/string standard intersection (Node V8)' };
  }
  return { kind: 'unassigned' };
}

export async function runDifferential() {
  const corpus = loadCorpus(path.join(REPO_ROOT, 'vectors'), { requireCoverage: true });
  if (corpus.errors.length > 0) {
    throw new Error(`shared vector loader errors: ${corpus.errors.map((e) => e.reason).join('; ')}`);
  }
  const oracleMap = runOracleJson();
  const results = [];
  const skipped = [];
  const failures = [];
  const families = {};
  const referenceChecks = { node_v8: 0, spec_oracle: 0, spec_fault_limit: 0, spec_shape_canonical: 0 };
  let rejectCount = 0;

  for (const caseObj of corpus.cases) {
    const cls = classify(caseObj);
    if (cls.kind === 'reject_not_applicable') { rejectCount += 1; continue; }
    if (cls.kind === 'skip') {
      skipped.push({ class: caseObj.class, name: caseObj.name, reason: cls.reason });
      continue;
    }
    if (cls.kind === 'unassigned') {
      failures.push({ class: caseObj.class, name: caseObj.name, reason: 'no independent reference assigned (must be covered or explicitly skipped)' });
      continue;
    }

    const refs = [];
    if (cls.kind === 'oracle') {
      const o = oracleMap.get(`${caseObj.class}::${caseObj.name}`);
      if (!o) throw new Error(`oracle result missing for ${caseObj.name}`);
      refs.push({ name: 'spec-oracle', status: 'OK', hash: o.computed_hash });
      referenceChecks.spec_oracle += 1;
    } else if (cls.kind === 'fault') {
      if (caseObj.name === 'limits-uncaught-throw') {
        const msg = throwMessageFromScript(caseObj.scriptText);
        refs.push({ name: 'spec-uncaught-throw', status: 'UNCAUGHT', hash: outputHash(doc('UNCAUGHT', msg)) });
      } else {
        const s = FAULT_SCENARIOS[caseObj.name];
        refs.push({ name: s.ref, status: s.status, hash: outputHash(s.output) });
      }
      referenceChecks.spec_fault_limit += 1;
    } else if (cls.kind === 'shape') {
      const s = referenceShapeOptional(caseObj);
      refs.push({ name: s.ref, status: s.status, hash: outputHash(s.output) });
      referenceChecks.spec_shape_canonical += 1;
    } else if (cls.kind === 'node') {
      const nodeOut = runNodeReference(caseObj);
      refs.push({ name: nodeOut.ref, status: nodeOut.status, hash: outputHash(nodeOut.output) });
      referenceChecks.node_v8 += 1;
      // Oracle-true string literals are also checked against the independent oracle.
      const o = oracleMap.get(`${caseObj.class}::${caseObj.name}`);
      if (o) {
        refs.push({ name: 'spec-oracle', status: 'OK', hash: o.computed_hash });
        referenceChecks.spec_oracle += 1;
      }
    }

    const actual = await runOneVector(caseObj.class, caseObj);
    if (!actual.gotHash || !actual.gotStatus) {
      failures.push({
        class: caseObj.class, name: caseObj.name,
        reason: `actual artifact produced no hash/status (${actual.reason || actual.status})`,
      });
      continue;
    }
    const mismatches = [];
    for (const ref of refs) {
      if (actual.gotStatus !== ref.status) {
        mismatches.push(`${ref.name} status expected ${ref.status} got ${actual.gotStatus}`);
      }
      if (actual.gotHash !== ref.hash) {
        mismatches.push(`${ref.name} hash expected ${ref.hash} got ${actual.gotHash}`);
      }
    }
    const rec = {
      class: caseObj.class,
      name: caseObj.name,
      family: cls.family,
      references: refs.map((r) => r.name),
      actual_status: actual.gotStatus,
      actual_hash: actual.gotHash,
      status: mismatches.length === 0 ? 'pass' : 'fail',
    };
    if (mismatches.length) {
      rec.reason = mismatches.join('; ');
      failures.push(rec);
    } else {
      families[cls.family] = (families[cls.family] || 0) + 1;
    }
    results.push(rec);
  }

  const nonReject = results.length + skipped.length + failures.filter((f) => !f.actual_hash).length;
  // results already contains failures with actual_hash (counted once); unassigned/missing failures add to total.
  const covered = results.filter((r) => r.status === 'pass').length;
  return {
    total_vectors: corpus.cases.length,
    non_reject_total: nonReject,
    covered,
    skipped_count: skipped.length,
    reject_not_applicable: rejectCount,
    families,
    reference_checks: referenceChecks,
    skipped,
    failures,
    results,
  };
}

function main() {
  const json = process.argv.includes('--json');
  runDifferential().then((report) => {
    if (json) {
      console.log(JSON.stringify(report, null, 2));
    } else {
      for (const f of report.failures) {
        console.log(`FAIL ${f.name} [${f.class}]: ${f.reason || 'reference mismatch'}`);
      }
      for (const [family, count] of Object.entries(report.families)) {
        console.log(`== ${family}: ${count}`);
      }
      console.log(`SKIPPED (not counted as pass): ${report.skipped.length}`);
      for (const s of report.skipped) console.log(`   SKIP ${s.name} [${s.class}]: ${s.reason}`);
      console.log(`REFERENCE CHECKS: ${JSON.stringify(report.reference_checks)}`);
      console.log(`DIFFERENTIAL: total=${report.total_vectors} non_reject=${report.non_reject_total} covered=${report.covered} skipped=${report.skipped_count} reject_out_of_scope=${report.reject_not_applicable} fail=${report.failures.length}`);
    }
    const ok = report.failures.length === 0 &&
      report.covered + report.skipped_count === report.non_reject_total &&
      report.covered + report.skipped_count + report.reject_not_applicable === report.total_vectors;
    process.exitCode = ok ? 0 : 1;
  }).catch((e) => {
    console.error(e && e.stack ? e.stack : e);
    process.exitCode = 1;
  });
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main();
}
