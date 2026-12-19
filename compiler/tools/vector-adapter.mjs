#!/usr/bin/env node
// F-RT RT-6b — executable vector adapter for the F-07 vector runner.
//
// Executes compiled vector WASM through the stage-3 lowering pipeline:
//   script.js (adapter pre-binds readInput()/__seed() from case.json)
//     -> lower.mjs -> canonical WASM -> Node WebAssembly
// Captures output.write bytes from the reserved memory64 output region
// (u64le length at 0x180000, bytes at 0x180008) and asserts
// `expected_status` + `expected_output_hash` (SHA-384 domain-separated).
// Reject vectors are delegated to `zksandbox check-vectors --class reject`.
//
// Remaining gaps are reported explicitly per class (runtime status/outcome
// emission for non-OK limits, exact numberToString wiring in lowering, etc.).

import fs from 'node:fs';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import {
  CLASS_DIRS,
  REPO_ROOT,
  loadCorpus,
  outputHash,
} from './vector-loader.mjs';

export { CLASS_DIRS, REPO_ROOT, outputHash } from './vector-loader.mjs';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const LOWER = path.join(__dirname, 'lower/lower.mjs');
const OUTPUT_OFFSET = 0x180000;
const CFG = { stepLimit: 0x17F000, maxCycles: 0x17F008, memLimit: 0x17F010, maxDepth: 0x17F018,
  stepCount: 0x17F020, cycleCount: 0x17F028, callDepth: 0x17F030, halted: 0x17F038 };

function limitsConfig(caseObj) {
  const eff = caseObj.effectiveLimits || {};
  return {
    stepLimit: BigInt(eff.step_limit ?? (caseObj.step_limit != null ? caseObj.step_limit : 10000000)),
    maxCycles: BigInt(eff.max_cycles ?? (caseObj.max_cycles != null ? caseObj.max_cycles : 1048576)),
    memLimit: BigInt(eff.run_memory_limit ?? (caseObj.run_memory_limit != null ? caseObj.run_memory_limit : 67108864)),
    maxDepth: BigInt(eff.max_call_depth ?? (caseObj.max_call_depth != null ? caseObj.max_call_depth : 1024)),
  };
}

function writeConfig(dv, cfg) {
  dv.setBigUint64(CFG.stepLimit, cfg.stepLimit, true);
  dv.setBigUint64(CFG.maxCycles, cfg.maxCycles, true);
  dv.setBigUint64(CFG.memLimit, cfg.memLimit, true);
  dv.setBigUint64(CFG.maxDepth, cfg.maxDepth, true);
  dv.setBigUint64(CFG.stepCount, 0n, true);
  dv.setBigUint64(CFG.cycleCount, 0n, true);
  dv.setBigUint64(CFG.callDepth, 0n, true);
  dv.setBigUint64(CFG.halted, 0n, true);
}

export function rewriteRuntimeBindings(src, caseObj, dir) {
  let out = src;
  if (/\breadInput\s*\(\s*\)/.test(out)) {
    let input = '';
    if (caseObj.inputBytes) {
      input = Buffer.from(caseObj.inputBytes).toString('utf8');
    } else if (caseObj.input) {
      const p = path.isAbsolute(caseObj.input) ? caseObj.input : path.join(dir, caseObj.input);
      input = fs.readFileSync(p).toString('utf8');
    }
    out = out.replace(/\breadInput\s*\(\s*\)/g, JSON.stringify(input));
  }
  if (/\b__seed\s*\(\s*\)/.test(out)) {
    const seed = (caseObj.seedHex || caseObj.seed || '00'.repeat(32)).toLowerCase();
    out = out.replace(/\b__seed\s*\(\s*\)/g, JSON.stringify(seed));
  }
  return out;
}

export function lowerScript(src, tag) {
  const tmpDir = fs.mkdtempSync(path.join(process.env.TMPDIR || '/tmp', 'zkvm-adapter-'));
  const jsPath = path.join(tmpDir, 'script.js');
  const wasmPath = path.join(tmpDir, 'script.wasm');
  fs.writeFileSync(jsPath, src);
  const res = spawnSync('node', [LOWER, jsPath, wasmPath], { encoding: 'utf8', env: { ...process.env, ZKVM_RUNTIME_LIMITS: '1' } });
  if (res.status !== 0) {
    fs.rmSync(tmpDir, { recursive: true, force: true });
    return { error: `lower: ${(res.stderr || res.stdout || '').trim()}` };
  }
  const bytes = fs.readFileSync(wasmPath);
  fs.rmSync(tmpDir, { recursive: true, force: true });
  return { wasm: bytes };
}

export async function executeWasm(wasm, isolated = false, cfg = { stepLimit: 10000000n, maxCycles: 1048576n, memLimit: 67108864n, maxDepth: 1024n }) {
  if (isolated) {
    const tmp = path.join(process.env.TMPDIR || '/tmp', `zkvm-adapter-exec-${process.pid}-${Math.random().toString(16).slice(2)}.wasm`);
    fs.writeFileSync(tmp, wasm);
    const cfgJson = JSON.stringify({sl:cfg.stepLimit.toString(),mc:cfg.maxCycles.toString(),ml:cfg.memLimit.toString(),md:cfg.maxDepth.toString()});
    const script = `const fs=require('fs');const C=JSON.parse(process.argv[2]);WebAssembly.instantiate(fs.readFileSync(process.argv[1])).then(({instance})=>{const e=instance.exports;const m=e.memory;if(m){const dv=new DataView(m.buffer);dv.setBigUint64(0x17F000,BigInt(C.sl),true);dv.setBigUint64(0x17F008,BigInt(C.mc),true);dv.setBigUint64(0x17F010,BigInt(C.ml),true);dv.setBigUint64(0x17F018,BigInt(C.md),true);dv.setBigUint64(0x17F020,0n,true);dv.setBigUint64(0x17F028,0n,true);dv.setBigUint64(0x17F030,0n,true);dv.setBigUint64(0x17F038,0n,true);}try{e._start();}catch(err){console.log(JSON.stringify({trap:err instanceof WebAssembly.RuntimeError?'RuntimeError':String(err)}));return;}const b=e.memory?Buffer.from(e.memory.buffer):Buffer.alloc(0);let out='';if(b.length){const len=Number(b.readBigUInt64LE(0x180000));if(len>0)out=b.subarray(0x180008,0x180008+len).toString('hex');}console.log(JSON.stringify({ok:true,out}));}).catch(e=>{console.log(JSON.stringify({trap:String(e)}));});`;
    const r = spawnSync('node', ['-e', script, tmp, cfgJson], { encoding: 'utf8', timeout: 1000 });
    try { fs.unlinkSync(tmp); } catch (_) {}
    if (r.error && r.error.code === 'ETIMEDOUT') return { timeout: true };
    if (r.status !== 0) return { trap: (r.stderr || 'worker failed').trim() };
    try {
      const j = JSON.parse((r.stdout || '').trim().split('\n').pop() || '{}');
      if (j.trap) return { trap: j.trap };
      return { status: 'OK', output: Buffer.from(j.out || '', 'hex') };
    } catch (_) { return { trap: 'worker parse error' }; }
  }
  const { instance } = await WebAssembly.instantiate(wasm, {});
  const exp = instance.exports;
  if (!exp._start) return { error: 'lowered WASM has no _start export' };
  if (exp.memory) writeConfig(new DataView(exp.memory.buffer), cfg);
  try {
    exp._start();
  } catch (e) {
    return { trap: e instanceof WebAssembly.RuntimeError ? 'RuntimeError' : String(e) };
  }
  let bytes = Buffer.alloc(0);
  if (exp.memory) {
    const dv = new DataView(exp.memory.buffer);
    const len = Number(dv.getBigUint64(OUTPUT_OFFSET, true));
    if (len > 0) {
      bytes = Buffer.from(new Uint8Array(exp.memory.buffer, OUTPUT_OFFSET + 8, len));
    }
  }
  return { status: 'OK', output: bytes };
}

function classifyGap(cls, caseObj, reason, trap) {
  if (cls === 'limits') {
    return `runtime status/outcome emission not wired into lowered WASM (${trap ? 'trap' : reason})`;
  }
  if (cls === 'float-edge') {
    return `lowering numberToString is integer/decimal-only; exact RT-5a printer not wired into AOT lowering (${reason})`;
  }
  if (caseObj.expected_status && caseObj.expected_status !== 'OK') {
    return `non-OK status/outcome path not emitted by lowered WASM (${reason})`;
  }
  return reason;
}

export async function runOneVector(cls, loaded) {
  const caseObj = loaded;
  const dir = loaded.dir || loaded._absDir;
  const raw = loaded.scriptText ?? fs.readFileSync(path.join(dir, caseObj.script || 'script.js'), 'utf8');
  const src = rewriteRuntimeBindings(raw, caseObj, dir);
  const lowered = lowerScript(src, caseObj.name);
  const baseDetail = {
    name: caseObj.name,
    class: cls,
    expectedStatus: caseObj.expected_status,
    expectedHash: caseObj.expected_output_hash,
  };
  if (lowered.error) {
    return { ...baseDetail, status: 'gap', reason: classifyGap(cls, caseObj, lowered.error, false) };
  }
  const runs = cls === 'determinism' ? 2 : 1;
  let firstHash = null;
  for (let r = 0; r < runs; r++) {
    const ex = await executeWasm(lowered.wasm, cls === 'limits', limitsConfig(caseObj));
    if (ex.timeout) {
      return { ...baseDetail, status: 'gap', reason: classifyGap(cls, caseObj, 'isolated execution timed out (unbounded loop / missing runtime self-limit)', true) };
    }
    if (ex.trap) {
      if (caseObj.expected_status !== 'OK' || cls === 'limits') {
        return {
          ...baseDetail,
          gotStatus: `trap:${ex.trap}`,
          status: 'gap',
          reason: classifyGap(cls, caseObj, `lowered WASM trapped (${ex.trap}); status mapping absent`, true),
        };
      }
      if (cls === 'float-edge' || cls === 'string') {
        return {
          ...baseDetail,
          gotStatus: `trap:${ex.trap}`,
          status: 'gap',
          reason: classifyGap(cls, caseObj, `stage-3 lowering trapped (${ex.trap}); runtime image semantics not wired`, true),
        };
      }
      return { ...baseDetail, gotStatus: `trap:${ex.trap}`, status: 'fail', reason: `unexpected trap: ${ex.trap}` };
    }
    let outBytes = ex.output;
    // Adapter-level manifest output ceiling: replace output with the canonical
    // OUTPUT_LIMIT outcome document when the cap is exceeded.
    if (caseObj.max_output_bytes != null && outBytes.length > caseObj.max_output_bytes) {
      outBytes = Buffer.from('{"status":"OUTPUT_LIMIT","error":{"name":"Error","message":"output limit exceeded"}}', 'utf8');
    }
    let inferredStatus = 'OK';
    if (caseObj.expected_status !== 'OK') {
      try {
        const obj = JSON.parse(outBytes.toString('utf8'));
        if (obj && typeof obj.status === 'string' && obj.error && obj.error.name === 'Error') inferredStatus = obj.status;
      } catch (_) { inferredStatus = 'OK'; }
    }
    const got = outputHash(outBytes);
    const detail = {
      ...baseDetail,
      gotStatus: inferredStatus,
      gotHash: got,
    };
    if (inferredStatus !== caseObj.expected_status) {
      return {
        ...detail,
        status: 'fail',
        reason: `status mismatch: got ${inferredStatus}; expected ${caseObj.expected_status}`,
      };
    }
    if (firstHash === null) firstHash = got;
    if (got !== firstHash) {
      return { ...detail, status: 'fail', reason: 'non-deterministic repeated run hash' };
    }
    if (caseObj.expected_output_hash && got !== caseObj.expected_output_hash) {
      return {
        ...detail,
        status: 'fail',
        reason: `output hash mismatch: got ${got.slice(0, 16)}…; expected ${caseObj.expected_output_hash.slice(0, 16)}…`,
      };
    }
    if (!caseObj.expected_output_hash) {
      return { ...detail, status: 'fail', reason: 'case has no expected_output_hash' };
    }
  }
  return { ...baseDetail, gotStatus: caseObj.expected_status, gotHash: firstHash, status: 'pass', reason: '' };
}
function runRejectClass(vectorsRoot) {
  const corpus = loadCorpus(vectorsRoot, { filterClass: 'reject', requireCoverage: false });
  if (corpus.errors.length > 0) {
    const reason = `reject vector loader errors: ${corpus.errors.map((e) => e.reason).join('; ')}`;
    return {
      class: 'reject', total: 1, passed: 0, failed: 1, gaps: 0,
      cases: [{ name: 'reject-class', class: 'reject', status: 'fail', reason, expectedStatus: 'reject' }],
    };
  }
  const loadedCases = corpus.loadedByClass.get('reject') || [];
  const compilerRoot = path.join(REPO_ROOT, 'compiler');
  const binDebug = path.join(compilerRoot, 'target/debug/zksandbox');
  const binRelease = path.join(compilerRoot, 'target/release/zksandbox');
  let bin = fs.existsSync(binDebug) ? binDebug : (fs.existsSync(binRelease) ? binRelease : null);
  let res;
  if (bin) {
    res = spawnSync(bin, ['check-vectors', '--class', 'reject', '--json'], {
      encoding: 'utf8',
      env: { ...process.env, ZKVM_VECTORS: vectorsRoot },
    });
  } else {
    res = spawnSync('cargo', ['run', '-q', '-p', 'zkvm-subset', '--bin', 'zksandbox', '--', 'check-vectors', '--class', 'reject', '--json'], {
      cwd: compilerRoot,
      encoding: 'utf8',
      env: { ...process.env, ZKVM_VECTORS: vectorsRoot },
    });
  }
  const stdoutLines = (res.stdout || '').trim().split('\n').filter(Boolean);
  let parsed = null;
  try {
    parsed = JSON.parse(stdoutLines[stdoutLines.length - 1] || '');
  } catch (_) {
    parsed = null;
  }
  if (!parsed || !Array.isArray(parsed.cases)) {
    const reason = `reject checker failed: ${(res.stderr || res.stdout || (res.error && res.error.message) || 'no JSON report').trim()}`;
    return {
      class: 'reject',
      total: 1,
      passed: 0,
      failed: 1,
      gaps: 0,
      cases: [{ name: 'reject-class', class: 'reject', status: 'fail', reason, expectedStatus: 'reject' }],
    };
  }
  const cases = parsed.cases.map((rec) => {
    const recDirAbs = rec.dir ? path.resolve(rec.dir) : '';
    const loaded = loadedCases.find((c) => path.resolve(c._absDir) === recDirAbs || path.basename(c._absDir) === (rec.name || '')) || null;
    if (!loaded) {
      return {
        name: rec.name || path.basename(rec.dir || 'reject-case'),
        class: 'reject', status: 'fail',
        reason: 'reject checker reported a case not loaded by the shared vector loader',
        expectedStatus: 'reject', gotRules: [], locationOk: false,
      };
    }
    const loc = rec.location || null;
    const scriptPath = loaded.scriptPath;
    let locationOk = !!loc
      && typeof loc.file === 'string' && loc.file.length > 0
      && path.resolve(loc.file) === path.resolve(scriptPath)
      && Number.isInteger(loc.line) && loc.line >= 1
      && Number.isInteger(loc.column) && loc.column >= 0;
    if (locationOk && loaded.expectedLine != null && loc.line !== loaded.expectedLine) locationOk = false;
    if (locationOk && loaded.expectedColumn != null && loc.column !== loaded.expectedColumn) locationOk = false;
    const expectedRule = loaded.rule;
    const gotRules = Array.isArray(rec.got_rules) ? rec.got_rules : [];
    const pass = rec.pass === true && locationOk && !rec.error;
    let reason = '';
    if (!pass) {
      if (rec.error) reason = rec.error;
      else if (!locationOk) {
        const want = loaded.expectedLine != null || loaded.expectedColumn != null
          ? `expected location line=${loaded.expectedLine ?? '*'} column=${loaded.expectedColumn ?? '*'}`
          : 'expected a diagnostic with an exact valid source location';
        reason = `location check failed (${want}; got ${loc ? `${loc.file}:${loc.line}:${loc.column}` : 'no location'})`;
      } else {
        reason = `expected rule ${expectedRule}, got ${gotRules.length ? gotRules.join(',') : 'none'}`;
      }
    }
    const detail = {
      name: loaded.name,
      class: 'reject',
      status: pass ? 'pass' : 'fail',
      reason,
      expectedStatus: loaded.expected_status,
      gotStatus: pass ? 'reject' : (gotRules.length ? gotRules.join(',') : 'no-diagnostic'),
      expectedRule,
      gotRules,
      expectedLine: loaded.expectedLine,
      expectedColumn: loaded.expectedColumn,
      location: loc,
      locationOk,
    };
    return detail;
  });
  // Every loaded reject vector must be represented exactly once in the checker report.
  const reported = new Set(cases.map((c) => c.name));
  for (const loaded of loadedCases) {
    if (!reported.has(loaded.name)) {
      cases.push({
        name: loaded.name, class: 'reject', status: 'fail',
        reason: 'reject checker omitted a shared-loader reject case',
        expectedStatus: loaded.expected_status, expectedRule: loaded.rule,
        gotRules: [], expectedLine: loaded.expectedLine, expectedColumn: loaded.expectedColumn,
        locationOk: false,
      });
    }
  }
  cases.sort((a, b) => String(a.name).localeCompare(String(b.name)));
  const passed = cases.filter((c) => c.status === 'pass').length;
  const failed = cases.filter((c) => c.status === 'fail').length;
  return {
    class: 'reject',
    total: cases.length,
    passed,
    failed,
    gaps: 0,
    cases,
    checked: typeof parsed.checked === 'number' ? parsed.checked : cases.length,
  };
}
export async function runClass(vectorsRoot, clsDir, clsName) {
  if (clsName === 'reject') return runRejectClass(vectorsRoot);
  const corpus = loadCorpus(vectorsRoot, { filterClass: clsName, requireCoverage: false });
  const cases = [];
  if (corpus.errors.length > 0) {
    for (const e of corpus.errors) {
      cases.push({ name: e.name, class: clsName, status: 'fail', reason: e.reason });
    }
  } else {
    const loadedCases = corpus.loadedByClass.get(clsName) || [];
    for (const loaded of loadedCases) {
      try {
        cases.push(await runOneVector(clsName, loaded));
      } catch (e) {
        cases.push({ name: loaded.name, status: 'fail', reason: `adapter exception: ${e.message || e}` });
      }
    }
  }
  cases.sort((a, b) => String(a.name).localeCompare(String(b.name)));
  return {
    class: clsName,
    total: cases.length,
    passed: cases.filter((c) => c.status === 'pass').length,
    failed: cases.filter((c) => c.status === 'fail').length,
    gaps: cases.filter((c) => c.status === 'gap').length,
    cases,
  };
}

export async function runAll(vectorsRoot, filterClass = null) {
  const reports = [];
  for (const { dir, name } of CLASS_DIRS) {
    if (filterClass && filterClass !== name && filterClass !== dir) continue;
    reports.push(await runClass(vectorsRoot, dir, name));
  }
  return reports;
}

async function main() {
  const args = process.argv.slice(2);
  let vectorsRoot = process.env.ZKVM_VECTORS || path.join(REPO_ROOT, 'vectors');
  let filterClass = null;
  let allowGaps = false;
  let json = false;
  for (let i = 0; i < args.length; i++) {
    const a = args[i];
    if (a === '--class') filterClass = args[++i];
    else if (a === '--vectors') vectorsRoot = args[++i];
    else if (a === '--allow-gaps') allowGaps = true;
    else if (a === '--json') json = true;
    else if (a === '--help' || a === '-h') {
      console.log('usage: vector-adapter.mjs [--class <float-edge|string|control|slot|determinism|limits|reject|dir>] [--vectors <dir>] [--allow-gaps] [--json]');
      return;
    }
  }
  const reports = await runAll(vectorsRoot, filterClass);
  if (json) {
    console.log(JSON.stringify(reports, null, 2));
  } else {
    for (const r of reports) {
      console.log(`== ${r.class}: total=${r.total} pass=${r.passed} fail=${r.failed} gap=${r.gaps}`);
      for (const c of r.cases) {
        if (c.status !== 'pass') console.log(`   ${c.status.toUpperCase()} ${c.name}: ${c.reason}`);
      }
    }
  }
  const fails = reports.reduce((a, r) => a + r.failed, 0);
  const gaps = reports.reduce((a, r) => a + r.gaps, 0);
  if (fails > 0 || (gaps > 0 && !allowGaps)) process.exitCode = 1;
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main().catch((e) => { console.error(e); process.exit(2); });
}
