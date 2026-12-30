#!/usr/bin/env node
// F-55 production sparse Twist gate: repeat `zks prove` + standalone
// `zks verify` on echo / credit-transfer / batch and report p50/p95 wall and
// peak RSS, with pinned proof hashes and F-48e memory-cap checks. Also runs
// one `zks run` (prove + verify + receipt) per case at --run-ram (1g default; see F-48e.7 for the 256m/512m `run` cap overrun).
//
// Usage (local WSL or the 8 GB box):
//   node compiler/tools/f55-sparse-gate.mjs [--repeat 3] [--ram 256m] \
//     [--run-ram 1g] [--scratch 2g] [--zks engine/target/release/zks] \
//     [--echo-bundle path.zks] [--ct-bundle path.zks] \
//     [--batch-bundle path.zks] [--json out.json]
//
// By default each case compiles its bundle locally. On a host with a different
// image profile (known cross-host image gap), pass VPS-built bundles via
// --echo-bundle / --ct-bundle / --batch-bundle: prove and `zks run` then use
// the supplied bundle, the vk is extracted from that same bundle, and
// bundle_sha256 + image_id are recorded per case in the JSON. Proof and seal
// pins are unchanged and still checked against the VPS-built bundles.
//
// Environment: RAYON_NUM_THREADS=1 MALLOC_ARENA_MAX=1 are forced for
// comparability with the F-48e / P-12 pinned-hash runs.

import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import crypto from 'node:crypto';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { REPO_ROOT } from './vector-loader.mjs';

const TIME = '/usr/bin/time';
const MIB = 1 << 20;

const CASES = {
  echo: {
    script: 'examples/echo/script.js',
    input: 'examples/echo/input.txt',
    size: 247342,
    sha256: 'f02980aaca0952f51a87820eacd479b5face24e34040b136a921a2fc532d3a54',
  },
  ct: {
    script: 'examples/credit-transfer/script.js',
    input: 'examples/credit-transfer/input.json',
    size: 467670,
    sha256: '0e70358d43a15e77786b6b6a8e209e89bd5de8c46c8ac616922ed134fcbe9985',
  },
  batch: {
    script: 'examples/credit-transfer-batch/script.js',
    input: 'examples/credit-transfer-batch/input.json',
    size: 569414,
    sha256: '6dab38600420dd16766d9eb59fce3f5ccd91aacd24b81f0da3fbb998844f38ea',
  },
};

function argv() {
  const a = process.argv.slice(2);
  const o = {
    repeat: 3,
    ram: '256m',
    runRam: '1g',
    scratch: '2g',
    zks: path.join(REPO_ROOT, 'engine/target/release/zks'),
    echoBundle: '',
    ctBundle: '',
    batchBundle: '',
    json: '',
    cases: ['echo', 'ct', 'batch'],
  };
  for (let i = 0; i < a.length; i++) {
    const k = a[i];
    const v = a[i + 1];
    if (k === '--repeat') { o.repeat = Number(v); i++; }
    else if (k === '--ram') { o.ram = v; i++; }
    else if (k === '--run-ram') { o.runRam = v; i++; }
    else if (k === '--scratch') { o.scratch = v; i++; }
    else if (k === '--zks') { o.zks = path.resolve(v); i++; }
    else if (k === '--echo-bundle') { o.echoBundle = path.resolve(v); i++; }
    else if (k === '--ct-bundle') { o.ctBundle = path.resolve(v); i++; }
    else if (k === '--batch-bundle') { o.batchBundle = path.resolve(v); i++; }
    else if (k === '--json') { o.json = path.resolve(v); i++; }
    else if (k === '--case') { o.cases = v.split(','); i++; }
    else throw new Error(`unknown option: ${k}`);
  }
  for (const [k, v] of [['--echo-bundle', o.echoBundle], ['--ct-bundle', o.ctBundle], ['--batch-bundle', o.batchBundle]]) {
    if (v && !fs.existsSync(v)) throw new Error(`${k} not found: ${v}`);
  }
  if (!Number.isInteger(o.repeat) || o.repeat < 1) throw new Error('--repeat must be >= 1');
  return o;
}

function fail(msg) {
  console.error(`F55 SPARSE GATE FAIL: ${msg}`);
  process.exit(1);
}

function run(cmd, args, env = {}) {
  const r = spawnSync(cmd, args, {
    cwd: REPO_ROOT,
    encoding: 'utf8',
    maxBuffer: 64 << 20,
    env: {
      ...process.env,
      RAYON_NUM_THREADS: '1',
      MALLOC_ARENA_MAX: '1',
      ...env,
    },
  });
  if (r.error) fail(`spawn ${cmd}: ${r.error.message}`);
  return { status: r.status, out: `${r.stdout || ''}\n${r.stderr || ''}` };
}

function percentile(values, p) {
  const s = [...values].sort((a, b) => a - b);
  const idx = Math.max(0, Math.ceil((p / 100) * s.length) - 1);
  return s[idx];
}

function parseRamBytes(s) {
  const m = /^(\d+(?:\.\d+)?)([kmg]?)$/i.exec(s);
  if (!m) fail(`bad --ram ${s}`);
  return Math.floor(Number(m[1]) * Math.pow(1024, { '': 1, k: 1 << 10, m: 1 << 20, g: 1 << 30 }[m[2].toLowerCase()]));
}

function sha256File(p) {
  return crypto.createHash('sha256').update(fs.readFileSync(p)).digest('hex');
}

function extractBundleVk(bundlePath, outPath) {
  const b = fs.readFileSync(bundlePath);
  if (b.subarray(0, 8).toString('latin1') !== 'ZKSBNDL\x01') fail(`${bundlePath}: bad bundle magic`);
  let pos = 8;
  const count = b.readUInt16BE(pos); pos += 2;
  const names = ['runtime.elf', 'manifest.json', 'vk.bin', 'artifact.bin'];
  if (count !== names.length) fail(`${bundlePath}: unexpected entry count ${count}`);
  let vk = null;
  for (let i = 0; i < count; i++) {
    const nlen = b.readUInt16BE(pos); pos += 2;
    const name = b.subarray(pos, pos + nlen).toString('utf8'); pos += nlen;
    const dlen = Number(b.readBigUInt64BE(pos)); pos += 8;
    const data = b.subarray(pos, pos + dlen); pos += dlen;
    if (name !== names[i]) fail(`${bundlePath}: entry ${i} is ${name}, expected ${names[i]}`);
    if (name === 'vk.bin') vk = data;
  }
  if (!vk || vk.subarray(0, 5).toString('latin1') !== 'ZKSV\x01') fail(`${bundlePath}: missing ZKSV vk entry`);
  fs.writeFileSync(outPath, vk);
  return outPath;
}

function scratchLeftovers(dir) {
  if (!dir || !fs.existsSync(dir)) return [];
  return fs.readdirSync(dir).filter((f) => f.startsWith('zks-paged-'));
}

function main() {
  const o = argv();
  if (!fs.existsSync(TIME)) fail(`${TIME} missing`);
  if (!fs.existsSync(o.zks)) fail(`zks binary missing: ${o.zks}`);
  const capBytes = parseRamBytes(o.ram) + 32 * MIB;
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'f55-sparse-'));
  const result = {
    zks: o.zks,
    git_head: run('git', ['rev-parse', 'HEAD']).out.trim(),
    verifier_wasm_sha256: sha256File(path.join(REPO_ROOT, 'verifier/verifier.wasm')),
    ram: o.ram,
    run_ram: o.runRam,
    scratch: o.scratch,
    repeat: o.repeat,
    allowance_mib: 32,
    cases: {},
  };
  try {
    for (const name of o.cases) {
      const c = CASES[name];
      if (!c) fail(`unknown case ${name}`);
      const supplied = name === 'echo' ? o.echoBundle : name === 'ct' ? o.ctBundle : o.batchBundle;
      const bundle = supplied || path.join(tmp, `${name}.zks`);
      if (!supplied) {
        const cr = run(o.zks, ['compile', path.join(REPO_ROOT, c.script), '-o', bundle]);
        if (cr.status !== 0) fail(`compile ${name} failed:\n${cr.out.slice(-1500)}`);
      }
      const bundleSha256 = sha256File(bundle);
      const vk = extractBundleVk(bundle, path.join(tmp, `${name}.vk.bin`));
      let imageId = null;
      const runs = [];
      for (let r = 0; r < o.repeat; r++) {
        const scratchDir = path.join(tmp, `${name}-${r}-scratch`);
        const proof = path.join(tmp, `${name}-${r}.proof`);
        const inst = path.join(tmp, `${name}-${r}.inst`);
        const cfg = path.join(tmp, `${name}-${r}.config.toml`);
        fs.mkdirSync(scratchDir, { recursive: true });
        fs.writeFileSync(cfg, `[memory]\nram = "${o.ram}"\nscratch = "${o.scratch}"\nscratch_dir = "${scratchDir}"\n`);
        const cmd = [
          TIME, '-f', 'WALL=%e RSSKB=%M', o.zks, 'prove', bundle,
          '--input-file', path.join(REPO_ROOT, c.input),
          '--out', proof, '--instance', inst, '--config', cfg,
          '--ram', o.ram, '--scratch', o.scratch,
        ];
        const res = run(cmd[0], cmd.slice(1), { ZKS_TWIST_PROFILE: '1', ZKS_SPARSE_STATS: '1' });
        const wall = Number(/WALL=([0-9.]+)/.exec(res.out)?.[1] ?? NaN);
        const rssKb = Number(/RSSKB=(\d+)/.exec(res.out)?.[1] ?? NaN);
        if (res.status !== 0) fail(`${name} repeat ${r} failed (status ${res.status}):\n${res.out.slice(-3000)}`);
        const vr = run(o.zks, ['verify', '--vk', vk, '--instance', inst, '--proof', proof]);
        if (vr.status !== 0 || !vr.out.includes('OK')) fail(`${name} repeat ${r}: zks verify failed: ${vr.out.slice(-1000)}`);
        const hash = sha256File(proof);
        const size = fs.statSync(proof).size;
        if (hash !== c.sha256 || size !== c.size) {
          fail(`${name} repeat ${r}: proof mismatch got ${hash} (${size} B), expected ${c.sha256} (${c.size} B)`);
        }
        const leftover = scratchLeftovers(scratchDir);
        if (leftover.length) fail(`${name} repeat ${r}: scratch leftovers ${leftover.join(',')}`);
        const twistPolicy = /\[f55-twist\] a=24 policy=(\w+)/.exec(res.out)?.[1] ?? 'none';
        const setupS = Number(/\[f55-twist\] a=24 .* setup_s=([0-9.]+)/.exec(res.out)?.[1] ?? NaN);
        const addrTotalS = Number(/\[f55-twist\] a=24 .* address_total_s=([0-9.]+)/.exec(res.out)?.[1] ?? NaN);
        const cycleRoundsS = Number(/\[f55-twist\] a=24 paged_cycle_rounds_s=([0-9.]+)/.exec(res.out)?.[1] ?? NaN);
        const runImageId = /^image_id: ([0-9a-f]+)/m.exec(res.out)?.[1] ?? null;
        if (!runImageId) fail(`${name} repeat ${r}: missing image_id in zks prove output`);
        if (imageId && imageId !== runImageId) fail(`${name}: image_id drift ${imageId} -> ${runImageId}`);
        imageId = runImageId;
        runs.push({
          repeat: r, wall_s: wall, rss_mib: +(rssKb / 1024).toFixed(1),
          proof_sha256: hash, proof_bytes: size, twist_policy: twistPolicy,
          sparse_setup_s: setupS, sparse_address_total_s: addrTotalS,
          paged_cycle_rounds_s: cycleRoundsS, image_id: runImageId, verify: 'OK',
        });
        if (rssKb * 1024 > capBytes) fail(`${name} repeat ${r}: RSS ${(rssKb / 1024).toFixed(1)} MiB > cap ${(capBytes / MIB).toFixed(0)} MiB`);
        console.log(`${name.padEnd(6)} run=${r} wall=${wall.toFixed(2)}s rss=${(rssKb / 1024).toFixed(1)} MiB policy=${twistPolicy} proof=${hash.slice(0, 16)} verify=OK`);
      }
      const walls = runs.map((x) => x.wall_s).sort((a, b) => a - b);
      const rss = runs.map((x) => x.rss_mib).sort((a, b) => a - b);
      const runReceipt = path.join(tmp, `${name}.receipt.json`);
      const runCfg = path.join(tmp, `${name}.run.config.toml`);
      const runScratch = path.join(tmp, `${name}-run-scratch`);
      fs.mkdirSync(runScratch, { recursive: true });
      fs.writeFileSync(runCfg, `[memory]\nram = "${o.runRam}"\nscratch = "${o.scratch}"\nscratch_dir = "${runScratch}"\n`);
      const rr = run(o.zks, [
        'run', bundle, '--input-file', path.join(REPO_ROOT, c.input),
        '--out', runReceipt, '--config', runCfg, '--ram', o.runRam, '--scratch', o.scratch,
      ]);
      if (rr.status !== 0 || !rr.out.includes('verify: OK')) {
        fail(`${name}: zks run failed at --ram ${o.runRam}: ${rr.out.slice(-1500)}`);
      }
      const runImageId = /^image_id: ([0-9a-f]+)/m.exec(rr.out)?.[1] ?? null;
      if (runImageId !== imageId) fail(`${name}: zks run image_id ${runImageId} != prove image_id ${imageId}`);
      const rec = JSON.parse(fs.readFileSync(runReceipt, 'utf8'));
      const sealHash = crypto.createHash('sha256').update(Buffer.from(rec.seal, 'hex')).digest('hex');
      if (sealHash !== c.sha256) fail(`${name}: zks run seal mismatch ${sealHash}`);
      result.cases[name] = {
        bundle_source: supplied ? 'supplied' : 'compiled locally',
        bundle: supplied || null,
        bundle_sha256: bundleSha256,
        image_id: imageId,
        pin: c.sha256,
        pin_bytes: c.size,
        runs,
        wall_p50_s: +percentile(walls, 50).toFixed(2),
        wall_p95_s: +percentile(walls, 95).toFixed(2),
        rss_p50_mib: +percentile(rss, 50).toFixed(1),
        rss_p95_mib: +percentile(rss, 95).toFixed(1),
        zks_run: { ram: o.runRam, verify: 'OK', seal_sha256: sealHash, image_id: runImageId },
      };
      console.log(`${name.padEnd(6)} p50/p95 wall=${result.cases[name].wall_p50_s}/${result.cases[name].wall_p95_s}s rss=${result.cases[name].rss_p50_mib}/${result.cases[name].rss_p95_mib} MiB bundle=${bundleSha256.slice(0, 16)} image_id=${imageId.slice(0, 16)} zks_run=OK`);
    }
    if (o.json) fs.writeFileSync(o.json, JSON.stringify(result, null, 2));
    console.log('F55 SPARSE GATE PASS (all pinned proofs/seals, zks verify + run OK, scratch clean, RSS <= ram + 32 MiB)');
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
}

main();
