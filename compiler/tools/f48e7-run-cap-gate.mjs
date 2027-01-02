#!/usr/bin/env node
// F-48e.7 — deterministic `zks run` hard-cap gate (Option 1).
//
// Exercises the real release CLI on A=24 credit-transfer:
//   * `--ram 256m` and `--ram 512m`: `zks prove` stays under `ram + 32 MiB`
//     and byte-identical to the pinned proof; `zks run` charges in-process
//     verifier resident pages at the verify boundary and cleanly refuses with
//     `[memory] ram memory cap exceeded`, non-zero exit, no receipt, clean
//     scratch (the A=24 in-process verifier alone peaks ~671 MiB RSS).
//   * `--ram 1g`: `zks run` succeeds (`verify: OK`, receipt seal == pinned
//     proof hash), proving the boundary accounting does not disturb normal
//     under-budget runs.
//
// Usage:
//   node compiler/tools/f48e7-run-cap-gate.mjs [--zks engine/target/release/zks] \
//     [--ct-bundle path.zks] [--json out.json]

import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import crypto from 'node:crypto';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { REPO_ROOT } from './vector-loader.mjs';

const TIME = '/usr/bin/time';
const MIB = 1 << 20;
const CT_SCRIPT = 'examples/credit-transfer/script.js';
const CT_INPUT = 'examples/credit-transfer/input.json';
const CT_PIN = '0e70358d43a15e77786b6b6a8e209e89bd5de8c46c8ac616922ed134fcbe9985';
const WASM_PIN = '3e1f19c39e9ac46a062717cf55c58edb242bca53670e86077a32f18b0ebb54a3';
const CAP_ERR = 'out-of-model host failure: [memory] ram memory cap exceeded';

function argv() {
  const a = process.argv.slice(2);
  const o = {
    zks: path.join(REPO_ROOT, 'engine/target/release/zks'),
    ctBundle: '',
    json: '',
  };
  for (let i = 0; i < a.length; i++) {
    if (a[i] === '--zks') { o.zks = path.resolve(a[++i]); }
    else if (a[i] === '--ct-bundle') { o.ctBundle = path.resolve(a[++i]); }
    else if (a[i] === '--json') { o.json = path.resolve(a[++i]); }
    else throw new Error(`unknown option: ${a[i]}`);
  }
  return o;
}

function fail(msg) {
  console.error(`F48E7 RUN CAP GATE FAIL: ${msg}`);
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

function sha256(buf) {
  return crypto.createHash('sha256').update(buf).digest('hex');
}

function extractVk(bundlePath, outPath) {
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
    if (name !== names[i]) fail(`${bundlePath}: unexpected entry ${name}`);
    if (name === 'vk.bin') vk = data;
  }
  if (!vk) fail(`${bundlePath}: missing vk.bin`);
  fs.writeFileSync(outPath, vk);
}

function scratchLeftovers(dir) {
  if (!dir || !fs.existsSync(dir)) return [];
  return fs.readdirSync(dir).filter((n) => n.startsWith('zks-paged-'));
}

function capBytes(ram) {
  const m = /^(\d+)([kmg]?)$/i.exec(ram);
  if (!m) fail(`bad ram ${ram}`);
  const mult = { '': 1, k: 1 << 10, m: 1 << 20, g: 1 << 30 }[m[2].toLowerCase()];
  return Number(m[1]) * mult + (32 * MIB);
}

function parsePeakRssKb(out) {
  const m = /Maximum resident set size \(kbytes\): (\d+)/.exec(out);
  return m ? Number(m[1]) : null;
}

function parseResidentFailure(out) {
  const m = /resident_rss(\d+) bytes, peak_rss(\d+) bytes, accounted(\d+) bytes/.exec(out);
  if (!m) return null;
  return {
    resident_rss: Number(m[1]),
    peak_rss: Number(m[2]),
    accounted: Number(m[3]),
  };
}

function main() {
  const o = argv();
  if (!fs.existsSync(TIME)) fail(`${TIME} missing`);
  if (!fs.existsSync(o.zks)) fail(`${o.zks} missing`);
  const wasm = sha256(fs.readFileSync(path.join(REPO_ROOT, 'verifier/verifier.wasm')));
  if (wasm !== WASM_PIN) fail(`verifier.wasm pin drift: ${wasm}`);

  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'f48e7-run-cap-'));
  const result = {
    zks: o.zks,
    host: {
      hostname: os.hostname(),
      cpus: os.cpus().length,
      total_mem_gib: +(os.totalmem() / (1 << 30)).toFixed(2),
      platform: `${os.platform()} ${os.release()}`,
      arch: os.arch(),
    },
    verifier_wasm_sha256: wasm,
    ct_pin_sha256: CT_PIN,
    budgets: {},
  };
  try {
    const ctBundle = o.ctBundle || path.join(tmp, 'ct.zks');
    if (!o.ctBundle) {
      const c = run(o.zks, ['compile', CT_SCRIPT, '-o', ctBundle]);
      if (c.status !== 0) fail(`compile CT: ${c.out.slice(-1200)}`);
    }
    const vkPath = path.join(tmp, 'ct.vk');
    extractVk(ctBundle, vkPath);

    for (const ram of ['256m', '512m', '1g']) {
      const scratch = path.join(tmp, `scratch-${ram}`);
      fs.mkdirSync(scratch, { recursive: true });
      const cfg = path.join(tmp, `${ram}.toml`);
      fs.writeFileSync(cfg, `[memory]\nram = "${ram}"\nscratch = "2g"\nscratch_dir = "${scratch}"\n`);
      const cap = capBytes(ram);
      const entry = { ram, budget_bytes: cap, scratch_clean: true };

      // `zks prove` (F-48e.6 unchanged) at every budget.
      const proof = path.join(tmp, `${ram}.proof`);
      const inst = path.join(tmp, `${ram}.inst`);
      const pr = run(TIME, ['-v', o.zks, 'prove', ctBundle,
        '--input-file', path.join(REPO_ROOT, CT_INPUT),
        '--out', proof, '--instance', inst,
        '--config', cfg, '--ram', ram, '--scratch', '2g']);
      if (pr.status !== 0 || !fs.existsSync(proof)) fail(`${ram} prove failed: ${pr.out.slice(-1200)}`);
      const proofSha = sha256(fs.readFileSync(proof));
      if (proofSha !== CT_PIN) fail(`${ram} proof hash ${proofSha} != pin ${CT_PIN}`);
      const proveRss = parsePeakRssKb(pr.out);
      if (proveRss !== null && proveRss * 1024 > cap) fail(`${ram} prove RSS ${proveRss} KiB > budget`);
      const vr = run(o.zks, ['verify', '--vk', vkPath, '--instance', inst, '--proof', proof]);
      if (vr.status !== 0 || !vr.out.includes('OK')) fail(`${ram} standalone verify: ${vr.out.slice(-800)}`);
      entry.prove = { proof_sha256: proofSha, peak_rss_kib: proveRss, verify: 'OK' };
      if (scratchLeftovers(scratch).length) { entry.scratch_clean = false; fail(`${ram} prove left scratch`); }

      // `zks run` (prove + in-process verify + receipt under the same cap).
      const receipt = path.join(tmp, `${ram}.receipt.json`);
      const rr = run(TIME, ['-v', o.zks, 'run', ctBundle,
        '--input-file', path.join(REPO_ROOT, CT_INPUT),
        '--out', receipt, '--config', cfg, '--ram', ram, '--scratch', '2g']);
      const runRss = parsePeakRssKb(rr.out);
      if (ram === '1g') {
        if (rr.status !== 0 || !rr.out.includes('verify: OK')) {
          fail(`1g run did not succeed: ${rr.out.slice(-1500)}`);
        }
        if (!fs.existsSync(receipt)) fail('1g run wrote no receipt');
        const seal = JSON.parse(fs.readFileSync(receipt, 'utf8')).seal;
        const sealSha = sha256(Buffer.from(seal, 'hex'));
        if (sealSha !== CT_PIN) fail(`1g run seal ${sealSha} != pin ${CT_PIN}`);
        if (runRss !== null && runRss * 1024 > cap) fail(`1g run RSS ${runRss} KiB > budget`);
        entry.run = { outcome: 'under_budget', verify: 'OK', seal_sha256: sealSha, peak_rss_kib: runRss };
      } else {
        if (rr.status === 0) fail(`${ram} run unexpectedly succeeded under hard cap`);
        if (!rr.out.includes(CAP_ERR)) fail(`${ram} run missing explicit cap error: ${rr.out.slice(-1500)}`);
        if (fs.existsSync(receipt)) fail(`${ram} aborted run wrote a receipt`);
        entry.run = {
          outcome: 'over_budget',
          exit_status: rr.status,
          explicit_cap_error: true,
          no_receipt: true,
          failure: parseResidentFailure(rr.out),
        };
      }
      if (scratchLeftovers(scratch).length) { entry.scratch_clean = false; fail(`${ram} run left scratch`); }
      result.budgets[ram] = entry;
      console.log(`${ram.padEnd(5)} prove=${entry.prove.proof_sha256.slice(0, 12)} rss=${proveRss} KiB | run=${entry.run.outcome} rss=${runRss} KiB scratch=clean`);
    }

    const doc = run(o.zks, ['doctor', '--ram', '256m', '--scratch', '2g']);
    if (doc.status !== 0 || !/in-process verifier (resident )?pages/.test(doc.out)) {
      fail(`doctor wording missing verifier-boundary contract: ${doc.out.slice(-800)}`);
    }
    result.doctor = 'PASS (in-process verifier resident pages contract present)';
    if (o.json) fs.writeFileSync(o.json, JSON.stringify(result, null, 2));
    console.log('F48E7 RUN CAP GATE PASS');
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
}

main();
