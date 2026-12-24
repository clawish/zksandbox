#!/usr/bin/env node
// F-16 strict gate: gc extension conformance (output/status identity vs the
// no-GC lowering reference, repeated byte-identical runs), gc reject/activation
// checks, v1 corpus guard, and deterministic collector stress/limit tests.
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { outputHash, REPO_ROOT } from './vector-loader.mjs';
import { executeWasm } from './vector-adapter.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const LOWER = path.join(HERE, 'lower/lower.mjs');
const GC_DIR = path.join(REPO_ROOT, 'vectors/extensions/gc');
const GC_REJECT = path.join(REPO_ROOT, 'vectors/extensions/gc-reject');
function fail(msg) { console.error(`F-16 GC FAIL: ${msg}`); process.exit(1); }
function loadCase(dir) {
  const c = JSON.parse(fs.readFileSync(path.join(dir, 'case.json'), 'utf8'));
  const scriptPath = path.join(dir, c.script || 'script.js');
  return { c, scriptPath };
}
function lowerToWasm(scriptPath, extensions, runtimeAbi = false) {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'f16-gc-lower-'));
  const out = path.join(tmp, 'out.wasm');
  const r = spawnSync('node', [LOWER, scriptPath, out], {
    encoding: 'utf8',
    env: {
      ...process.env,
      ZKVM_RUNTIME_LIMITS: '1',
      ...(runtimeAbi ? { ZKVM_RUNTIME_ABI: '1' } : {}),
      ZKVM_LANGUAGE_EXTENSIONS: extensions,
    },
  });
  if (r.status !== 0 || !fs.existsSync(out)) {
    fs.rmSync(tmp, { recursive: true, force: true });
    fail(`lowering failed (${extensions || 'v1'}): ${(r.stderr || r.stdout || '').trim()}`);
  }
  const wasm = fs.readFileSync(out);
  fs.rmSync(tmp, { recursive: true, force: true });
  return wasm;
}
// TEST-ONLY JS host mirror of the pinned raw mark-sweep collector for
// lowered-WASM vectors in Node. It is never shipped in any image and is not a
// production collector; the single production implementation is the Rust
// `zkvm-gc::RawGc` linked through the gc image's zkvm-gc-abi staticlib. Roots
// are scanned from the lowering root stack, child slots are validated as live
// block bases, and triggers/ceilings match §9.2.2.
function makeJsGc(memRef, { threshold = 262144n, maxImage = 100663296n, runLimit = 67108864n } = {}) {
  const ARENA = 0x1000000n, ROOT_BASE = 0x400000n;
  const cap = (runLimit < maxImage ? runLimit : maxImage) - ARENA;
  let blocks = [];      // slot -> {addr, size, off, slots, mark} | null
  let freeSlots = [];
  let ranges = [];      // sorted [addr, size]
  let next = ARENA;
  let live = 0n;
  let collections = 0;
  const a8 = (n) => (n + 7n) & ~7n;
  const dv = () => new DataView(memRef().buffer);
  const rd = (a) => dv().getBigUint64(Number(a), true);
  const find = (addr) => {
    for (let i = 0; i < blocks.length; i++) {
      const b = blocks[i];
      if (b && b.addr === addr) return i;
    }
    return -1;
  };
  const canPlace = (size) => ranges.some(([, s]) => s >= size) || next + size <= ARENA + cap;
  const addRange = (addr, size) => {
    ranges.push([addr, size]);
    ranges.sort((x, y) => (x[0] < y[0] ? -1 : x[0] > y[0] ? 1 : 0));
    const out = [];
    for (const [a, s] of ranges) {
      const last = out[out.length - 1];
      if (last && last[0] + last[1] === a) last[1] += s;
      else out.push([a, s]);
    }
    ranges = out;
  };
  const markRef = (addr, stack) => {
    const s = find(addr);
    if (s < 0 || blocks[s].mark) return;
    blocks[s].mark = true;
    stack.push(s);
  };
  const collect = (rootTop) => {
    collections++;
    for (const b of blocks) if (b) b.mark = false;
    const stack = [];
    for (let a = ROOT_BASE; a < rootTop; a += 8n) {
      const w = rd(a);
      if (w !== 0n) markRef(w, stack);
    }
    while (stack.length) {
      const b = blocks[stack.pop()];
      for (let i = 0n; i < b.slots; i++) {
        const w = rd(b.addr + b.off + i * 8n);
        if (w !== 0n) markRef(w, stack);
      }
    }
    for (let i = 0; i < blocks.length; i++) {
      const b = blocks[i];
      if (b && !b.mark) {
        blocks[i] = null;
        freeSlots.push(i);
        live -= b.size;
        addRange(b.addr, b.size);
      }
    }
    while (blocks.length && blocks[blocks.length - 1] === null) blocks.pop();
  };
  return {
    stats: () => ({ collections, live }),
    alloc(size, off, slots, rootTop) {
      size = a8(size);
      if (live + size > threshold) collect(rootTop);
      const over = () => live + size > cap || !canPlace(size);
      if (over()) {
        collect(rootTop);
        if (over()) return 0n;
      }
      let addr;
      let pi = ranges.findIndex(([, s]) => s >= size);
      if (pi >= 0) {
        const [a, s] = ranges[pi];
        addr = a;
        if (s === size) ranges.splice(pi, 1);
        else ranges[pi] = [a + size, s - size];
      } else {
        addr = next;
        next += size;
      }
      let slot = freeSlots.length ? freeSlots.shift() : blocks.length;
      blocks[slot] = { addr, size, off, slots, mark: false };
      live += size;
      return addr;
    },
  };
}

async function runWasm(wasm, cfg = {}) {
  const memCfg = cfg.memLimit ?? 67108864n;
  const depthCfg = cfg.maxDepth ?? 1024n;
  let exp = null;
  let gc = null;
  let abiStatus = null;
  let abiMessage = '';
  let abiOut = [];
  const readStr = (ptr) => {
    const dv = new DataView(exp.memory.buffer);
    const len = dv.getUint32(Number(ptr), true);
    const off = Number(ptr) + 4;
    return Buffer.from(new Uint8Array(exp.memory.buffer, off, len));
  };
  const imports = {
    zksandbox: {
      zkrt_gc_alloc: (size, off, slots, rootTop) => gc.alloc(size, off, slots, rootTop),
      zkrt_read_input: () => 0n,
      zkrt_seed: () => 0n,
      zkrt_output_write: (ptr) => { abiOut.push(readStr(ptr)); return 1; },
      zkrt_sha256: () => 0n,
      zkrt_outbound_request: () => 1,
      zkrt_fault: (code, ptr) => {
        abiMessage = readStr(ptr).toString('utf8');
        const map = { 1: 'ARRAY_BOUNDS', 2: 'SHAPE_MISMATCH', 3: 'STRING_BOUNDARY', 4: 'UNCAUGHT', 6: 'MEMORY_LIMIT', 7: 'CALL_DEPTH_LIMIT', 8: 'OUTPUT_LIMIT', 9: 'INTERNAL_FAULT' };
        abiStatus = map[Number(code)] || 'INTERNAL_FAULT';
        return 0;
      },
    },
  };
  const { instance } = await WebAssembly.instantiate(wasm, imports);
  exp = instance.exports;
  gc = makeJsGc(() => exp.memory, {
    threshold: cfg.threshold ?? 262144n,
    maxImage: cfg.maxImage ?? 100663296n,
    runLimit: memCfg,
  });
  if (exp.memory) {
    const dv = new DataView(exp.memory.buffer);
    dv.setBigUint64(0x17F010, memCfg, true);
    dv.setBigUint64(0x17F018, depthCfg, true);
    dv.setBigUint64(0x17F030, 0n, true);
    dv.setBigUint64(0x17F038, 0n, true);
  }
  try { exp._start(); } catch (e) {
    return { trap: e instanceof WebAssembly.RuntimeError ? 'RuntimeError' : String(e) };
  }
  if (cfg.abi) {
    return { status: 'OK', abiStatus, abiMessage, output: Buffer.concat(abiOut), gcStats: gc.stats() };
  }
  const dv = new DataView(exp.memory.buffer);
  const len = Number(dv.getBigUint64(0x180000, true));
  const out = len > 0 ? Buffer.from(new Uint8Array(exp.memory.buffer, 0x180008, len)) : Buffer.alloc(0);
  return { status: 'OK', output: out, gcStats: gc.stats() };
}
const dirs = fs.existsSync(GC_DIR)
  ? fs.readdirSync(GC_DIR).map((n) => path.join(GC_DIR, n)).filter((p) => fs.statSync(p).isDirectory()).sort()
  : [];
if (dirs.length === 0) fail('no gc conformance vectors');
let conformance = 0, refIdentity = 0, pressure = 0;
for (const dir of dirs) {
  const { c, scriptPath } = loadCase(dir);
  if (c.class !== 'gc') fail(`${dir}: bad class ${c.class}`);
  if (c.oracle !== true) fail(`${c.name}: oracle comparison required`);
  if (outputHash(Buffer.from(c.oracle_output, 'utf8')) !== c.expected_output_hash) {
    fail(`${c.name}: stale expected_output_hash`);
  }
  const gcCfg = {
    threshold: BigInt(c.gc_threshold_bytes ?? 262144),
    memLimit: BigInt(c.run_memory_limit ?? 67108864),
  };
  const gcWasm1 = lowerToWasm(scriptPath, 'gc');
  const gcWasm2 = lowerToWasm(scriptPath, 'gc');
  if (!gcWasm1.equals(gcWasm2)) fail(`${c.name}: non-deterministic lowering bytes under gc`);
  const gc1 = await runWasm(gcWasm1, gcCfg);
  const gc2 = await runWasm(gcWasm2, gcCfg);
  if (gc1.trap || gc2.trap) fail(`${c.name}: trap ${gc1.trap || gc2.trap}`);
  if (!gc1.output.equals(gc2.output)) fail(`${c.name}: non-deterministic repeated gc run`);
  if (gc1.gcStats.collections !== gc2.gcStats.collections) fail(`${c.name}: non-deterministic collection count`);
  if (c.require_collections && gc1.gcStats.collections === 0) fail(`${c.name}: expected real collection at allocation safepoint`);
  const got = outputHash(gc1.output);
  if (got !== c.expected_output_hash) fail(`${c.name}: gc hash ${got} != expected`);
  if (gc1.output.toString('utf8') !== c.oracle_output) fail(`${c.name}: oracle_output mismatch`);
  if (c.no_gc_status === 'MEMORY_LIMIT') {
    // No-GC reference uses the production runtime-ABI lowering profile (heap
    // starts at 16 MiB, same as v1 images) with JS runtime imports mirroring
    // the pinned memory-limit fault.
    const refWasm = lowerToWasm(scriptPath, '', true);
    const ref = await runWasm(refWasm, { memLimit: gcCfg.memLimit, abi: true });
    if (ref.trap) fail(`${c.name}: no-GC reference trapped (${ref.trap}) instead of MEMORY_LIMIT`);
    if (ref.abiStatus !== 'MEMORY_LIMIT' || ref.abiMessage !== 'memory limit exceeded') {
      fail(`${c.name}: no-GC status=${ref.abiStatus} message=${JSON.stringify(ref.abiMessage)}`);
    }
    const doc = Buffer.from(`{"status":"${ref.abiStatus}","error":{"name":"Error","message":${JSON.stringify(ref.abiMessage)}}}`, 'utf8');
    if (doc.toString('utf8').includes('memory_used')) fail(`${c.name}: memory_used leaked`);
    if (outputHash(doc) !== c.no_gc_output_hash) fail(`${c.name}: no-GC outcome hash mismatch`);
    if (gc1.gcStats.collections === 0) fail(`${c.name}: gc never triggered a collection`);
    // Same script lowered with the production runtime-ABI + gc profile must
    // produce identical output through the runtime slot/fault imports.
    const gcAbiWasm = lowerToWasm(scriptPath, 'gc', true);
    const gcAbi = await runWasm(gcAbiWasm, { ...gcCfg, abi: true });
    if (gcAbi.trap) fail(`${c.name}: gc runtime-ABI lowering trap ${gcAbi.trap}`);
    if (gcAbi.abiStatus !== null) fail(`${c.name}: gc runtime-ABI fault ${gcAbi.abiStatus}: ${gcAbi.abiMessage}`);
    if (!gcAbi.output.equals(Buffer.from(c.oracle_output, 'utf8'))) {
      fail(`${c.name}: gc runtime-ABI output mismatch ${gcAbi.output.toString('utf8')}`);
    }
    if (gcAbi.gcStats.collections === 0) fail(`${c.name}: gc runtime-ABI never collected`);
    pressure++;
  } else {
    const refWasm = lowerToWasm(scriptPath, '');
    const ref = await runWasm(refWasm, { memLimit: gcCfg.memLimit });
    if (ref.trap) fail(`${c.name}: no-GC reference trap ${ref.trap}`);
    if (outputHash(ref.output) !== got) fail(`${c.name}: output_hash differs from no-GC reference`);
    refIdentity++;
  }
  conformance++;
}
// Reject/activation: gc activates no JS language bans (WeakRef/FinalizationRegistry
// and Map remain JS-B9) and v2 manifest validator accepts gc extension profile.
const zksBin = [
  path.join(REPO_ROOT, 'compiler/target/debug/zksandbox'),
  path.join(REPO_ROOT, 'compiler/target/release/zksandbox'),
].find((p) => fs.existsSync(p));
function validate(args) {
  return zksBin
    ? spawnSync(zksBin, args, { encoding: 'utf8' })
    : spawnSync('cargo', ['run', '-q', '-p', 'zkvm-subset', '--bin', 'zksandbox', '--', ...args], {
      cwd: path.join(REPO_ROOT, 'compiler'), encoding: 'utf8',
    });
}
const rejDirs = fs.existsSync(GC_REJECT)
  ? fs.readdirSync(GC_REJECT).map((n) => path.join(GC_REJECT, n)).filter((p) => fs.statSync(p).isDirectory()).sort()
  : [];
if (rejDirs.length === 0) fail('no gc reject vectors');
let reject = 0;
for (const dir of rejDirs) {
  const { c, scriptPath } = loadCase(dir);
  if (c.reject_kind !== 'validator') fail(`${c.name}: expected validator reject`);
  const r = validate(['check', scriptPath, '--extensions', (c.validator_extensions || []).join(',')]);
  if (r.status === 0) fail(`${c.name}: validator accepted banned construct`);
  if (!((r.stdout || '') + (r.stderr || '')).includes(c.rule)) fail(`${c.name}: missing rule ${c.rule}`);
  reject++;
}
const act = path.join(os.tmpdir(), `f16-gc-act-${process.pid}.js`);
fs.writeFileSync(act, 'let x = [1, 2, 3]; let n = x.length;\n');
const accepted = validate(['check', act, '--extensions', 'gc']);
try { fs.unlinkSync(act); } catch (_) {}
if (accepted.status !== 0) fail('gc extension profile rejected ordinary script');
// Single-implementation guard: the production crate must not carry the
// obsolete value-model collector scaffold.
if (fs.existsSync(path.join(REPO_ROOT, 'compiler/crates/zkvm-runtime/src/gc.rs'))) {
  fail('obsolete value-model collector module present in zkvm-runtime');
}
// Pinned deterministic collector stress/limit/root/cycle suite (RawGc only).
const rust = spawnSync('cargo', [
  'test', '--offline', '-q', '-p', 'zkvm-runtime',
], { cwd: path.join(REPO_ROOT, 'compiler'), encoding: 'utf8', maxBuffer: 32 << 20 });
if (rust.status !== 0) fail(`runtime crate tests failed:\n${rust.stdout}\n${rust.stderr}`);
const focus = spawnSync('cargo', [
  'test', '--offline', '-q', '-p', 'zkvm-gc',
], { cwd: path.join(REPO_ROOT, 'compiler'), encoding: 'utf8', maxBuffer: 32 << 20 });
if (focus.status !== 0) fail('raw gc bridge suite failed');
const v1Dirs = ['float', 'string', 'control', 'slot', 'reject', 'determinism', 'limits'].map((d) => path.join('vectors', d));
const st = spawnSync('git', ['status', '--porcelain', '--', ...v1Dirs], { cwd: REPO_ROOT, encoding: 'utf8' });
if (st.status !== 0 || (st.stdout || '').trim() !== '') fail(`vectors changed: ${st.stdout}`);
console.log(`F16 GC PASS: conformance=${conformance} ref_identity=${refIdentity} pressure=${pressure} reject=${reject} activation=ok runtime_gc=ok v1_corpus=unchanged`);
