#!/usr/bin/env node
// F-56 thread-scaling harness: repeat `zks prove` + standalone `zks verify`
// on echo / credit-transfer / batch for several rayon thread counts and
// report wall p50/p95, peak RSS, proof hash and image id. Proof hashes must
// be byte-identical across all thread counts and match the pinned hashes.
//
// Usage (local WSL or the 8 GB box):
//   node compiler/tools/f56-thread-scale.mjs [--repeat 3] \
//     [--threads 1,default] [--ram 256m] [--scratch 2g] \
//     [--zks engine/target/release/zks] [--case echo,ct,batch] \
//     [--echo-bundle path.zks] [--ct-bundle path.zks] \
//     [--batch-bundle path.zks] [--profile] [--json out.json]
//
// `--threads` is a comma-separated list of positive integers and/or
// `default` (RAYON_NUM_THREADS unset). MALLOC_ARENA_MAX=1 is always set for
// comparability with the F-55 pinned-hash runs. `--profile` sets
// ZKS_TWIST_PROFILE=1 and records the `[f56-*]` / `[f55-twist] a=` timing
// lines per run. Hardware/host facts are recorded honestly in the JSON and
// printed in the summary.

import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import crypto from 'node:crypto';
import { spawnSync } from 'node:child_process';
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
    threads: ['1', 'default'],
    ram: '256m',
    scratch: '2g',
    zks: path.join(REPO_ROOT, 'engine/target/release/zks'),
    echoBundle: '',
    ctBundle: '',
    batchBundle: '',
    json: '',
    profile: false,
    cases: ['echo', 'ct', 'batch'],
  };
  for (let i = 0; i < a.length; i++) {
    const k = a[i];
    const v = a[i + 1];
    if (k === '--repeat') { o.repeat = Number(v); i++; }
    else if (k === '--threads') { o.threads = v.split(',').map((s) => s.trim()).filter(Boolean); i++; }
    else if (k === '--ram') { o.ram = v; i++; }
    else if (k === '--scratch') { o.scratch = v; i++; }
    else if (k === '--zks') { o.zks = path.resolve(v); i++; }
    else if (k === '--echo-bundle') { o.echoBundle = path.resolve(v); i++; }
    else if (k === '--ct-bundle') { o.ctBundle = path.resolve(v); i++; }
    else if (k === '--batch-bundle') { o.batchBundle = path.resolve(v); i++; }
    else if (k === '--json') { o.json = path.resolve(v); i++; }
    else if (k === '--profile') { o.profile = true; }
    else if (k === '--case') { o.cases = v.split(','); i++; }
    else throw new Error(`unknown option: ${k}`);
  }
  for (const [k, v] of [['--echo-bundle', o.echoBundle], ['--ct-bundle', o.ctBundle], ['--batch-bundle', o.batchBundle]]) {
    if (v && !fs.existsSync(v)) throw new Error(`${k} not found: ${v}`);
  }
  if (!Number.isInteger(o.repeat) || o.repeat < 1) throw new Error('--repeat must be >= 1');
  for (const t of o.threads) {
    if (t !== 'default' && !/^[1-9][0-9]*$/.test(t)) throw new Error(`bad --threads entry: ${t}`);
  }
  return o;
}

function fail(msg) {
  console.error(`F56 THREAD SCALE FAIL: ${msg}`);
  process.exit(1);
}

function run(cmd, args, env = {}) {
  const childEnv = {
    ...process.env,
    MALLOC_ARENA_MAX: '1',
    ...env,
  };
  for (const [k, v] of Object.entries(env)) {
    if (v === null) delete childEnv[k];
  }
  const r = spawnSync(cmd, args, {
    cwd: REPO_ROOT,
    encoding: 'utf8',
    maxBuffer: 128 << 20,
    env: childEnv,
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

function profileLines(out) {
  return out
    .split('\n')
    .filter((l) => l.startsWith('[f56-') || /^\[f55-twist\] a=\d+ (policy|paged_cycle|np=)/.test(l));
}

function hostInfo() {
  const cpus = os.cpus();
  return {
    hostname: os.hostname(),
    platform: os.platform(),
    kernel: os.release(),
    arch: os.arch(),
    cpu_model: cpus[0]?.model ?? 'unknown',
    cpu_count: cpus.length,
    available_parallelism: typeof os.availableParallelism === 'function' ? os.availableParallelism() : null,
    total_mem_mib: +(os.totalmem() / MIB).toFixed(1),
    node: process.version,
  };
}

function main() {
  const o = argv();
  if (!fs.existsSync(TIME)) fail(`${TIME} missing`);
  if (!fs.existsSync(o.zks)) fail(`zks binary missing: ${o.zks}`);
  const capBytes = parseRamBytes(o.ram) + 32 * MIB;
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'f56-thread-scale-'));
  const host = hostInfo();
  const result = {
    zks: o.zks,
    zks_sha256: sha256File(o.zks),
    git_head: run('git', ['rev-parse', 'HEAD']).out.trim(),
    verifier_wasm_sha256: sha256File(path.join(REPO_ROOT, 'verifier/verifier.wasm')),
    ram: o.ram,
    scratch: o.scratch,
    repeat: o.repeat,
    threads: o.threads,
    malloc_arena_max: '1',
    host,
    cases: {},
  };
  console.log(
    `host=${host.hostname} cpu=${host.cpu_count} available=${host.available_parallelism} mem=${host.total_mem_mib} MiB kernel=${host.kernel} model="${host.cpu_model}"`
  );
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
      const perThread = {};
      let pinnedHash = null;
      let pinnedSize = null;
      let imageId = null;
      for (const t of o.threads) {
        const env = {};
        if (t !== 'default') env.RAYON_NUM_THREADS = t;
        else env.RAYON_NUM_THREADS = null;
        if (o.profile) env.ZKS_TWIST_PROFILE = '1';
        const runs = [];
        for (let r = 0; r < o.repeat; r++) {
          const scratchDir = path.join(tmp, `${name}-${t}-${r}-scratch`);
          const proof = path.join(tmp, `${name}-${t}-${r}.proof`);
          const inst = path.join(tmp, `${name}-${t}-${r}.inst`);
          const cfg = path.join(tmp, `${name}-${t}-${r}.config.toml`);
          fs.mkdirSync(scratchDir, { recursive: true });
          fs.writeFileSync(cfg, `[memory]\nram = "${o.ram}"\nscratch = "${o.scratch}"\nscratch_dir = "${scratchDir}"\n`);
          const res = run(
            TIME,
            [
              '-f', 'WALL=%e RSSKB=%M', o.zks, 'prove', bundle,
              '--input-file', path.join(REPO_ROOT, c.input),
              '--out', proof, '--instance', inst, '--config', cfg,
              '--ram', o.ram, '--scratch', o.scratch,
            ],
            env
          );
          const wall = Number(/WALL=([0-9.]+)/.exec(res.out)?.[1] ?? NaN);
          const rssKb = Number(/RSSKB=(\d+)/.exec(res.out)?.[1] ?? NaN);
          if (res.status !== 0) fail(`${name} threads=${t} repeat ${r} failed (status ${res.status}):\n${res.out.slice(-3000)}`);
          const vr = run(o.zks, ['verify', '--vk', vk, '--instance', inst, '--proof', proof]);
          if (vr.status !== 0 || !vr.out.includes('OK')) fail(`${name} threads=${t} repeat ${r}: zks verify failed: ${vr.out.slice(-1000)}`);
          const hash = sha256File(proof);
          const size = fs.statSync(proof).size;
          if (hash !== c.sha256 || size !== c.size) {
            fail(`${name} threads=${t} repeat ${r}: proof mismatch got ${hash} (${size} B), expected ${c.sha256} (${c.size} B)`);
          }
          if (pinnedHash && (pinnedHash !== hash || pinnedSize !== size)) {
            fail(`${name}: proof hash differs across thread counts`);
          }
          pinnedHash = hash;
          pinnedSize = size;
          const leftover = scratchLeftovers(scratchDir);
          if (leftover.length) fail(`${name} threads=${t} repeat ${r}: scratch leftovers ${leftover.join(',')}`);
          const runImageId = /^image_id: ([0-9a-f]+)/m.exec(res.out)?.[1] ?? null;
          if (!runImageId) fail(`${name} threads=${t} repeat ${r}: missing image_id in zks prove output`);
          if (imageId && imageId !== runImageId) fail(`${name}: image_id drift ${imageId} -> ${runImageId}`);
          imageId = runImageId;
          if (rssKb * 1024 > capBytes) fail(`${name} threads=${t} repeat ${r}: RSS ${(rssKb / 1024).toFixed(1)} MiB > cap ${(capBytes / MIB).toFixed(0)} MiB`);
          const entry = {
            repeat: r,
            wall_s: wall,
            rss_mib: +(rssKb / 1024).toFixed(1),
            proof_sha256: hash,
            proof_bytes: size,
            image_id: runImageId,
            verify: 'OK',
          };
          if (o.profile) entry.profile = profileLines(res.out);
          runs.push(entry);
          console.log(`${name.padEnd(6)} threads=${t.padEnd(7)} run=${r} wall=${wall.toFixed(2)}s rss=${(rssKb / 1024).toFixed(1)} MiB proof=${hash.slice(0, 16)} verify=OK`);
        }
        const walls = runs.map((x) => x.wall_s);
        const rss = runs.map((x) => x.rss_mib);
        perThread[t] = {
          threads: t === 'default' ? null : Number(t),
          rayon_num_threads: t === 'default' ? 'unset' : t,
          runs,
          wall_p50_s: +percentile(walls, 50).toFixed(2),
          wall_p95_s: +percentile(walls, 95).toFixed(2),
          rss_p50_mib: +percentile(rss, 50).toFixed(1),
          rss_p95_mib: +percentile(rss, 95).toFixed(1),
          proof_sha256: pinnedHash,
          proof_bytes: pinnedSize,
        };
        console.log(`${name.padEnd(6)} threads=${t.padEnd(7)} p50/p95 wall=${perThread[t].wall_p50_s}/${perThread[t].wall_p95_s}s rss=${perThread[t].rss_p50_mib}/${perThread[t].rss_p95_mib} MiB proof=${pinnedHash.slice(0, 16)}`);
      }
      result.cases[name] = {
        bundle_source: supplied ? 'supplied' : 'compiled locally',
        bundle: supplied || null,
        bundle_sha256: bundleSha256,
        image_id: imageId,
        pin: c.sha256,
        pin_bytes: c.size,
        threads: perThread,
      };
      console.log(`${name.padEnd(6)} bundle=${bundleSha256.slice(0, 16)} image_id=${imageId.slice(0, 16)} proof_identical_across_threads=YES`);
    }
    if (o.json) fs.writeFileSync(o.json, JSON.stringify(result, null, 2));
    console.log('F56 THREAD SCALE PASS (pinned proofs byte-identical across thread counts, zks verify OK, scratch clean, RSS <= ram + 32 MiB)');
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
}

main();
