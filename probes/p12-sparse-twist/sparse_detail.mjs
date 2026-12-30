#!/usr/bin/env node
// P-12 sparse-only detail runs (RAM Twist a=24 block only): setup / round0 /
// rest / fold / address-total timings, initial hist & vtab nonzero support,
// 24-round active-pair curve, and shared-store table creation counts proving
// the twist hist/vtab tables are never created in sparse mode.
// Uses the test-policy-switch binary built by bench.mjs (P12_SKIP_BUILD=1). Writes
// sparse-detail.json next to this script. Does NOT run baselines (taken from
// results.json so sparse runs are timed on an otherwise idle host).
import fs from 'node:fs';
import crypto from 'node:crypto';
import os from 'node:os';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(HERE, '../..');
const ENGINE = path.join(REPO_ROOT, 'engine');
const ZKS = process.env.ZKS || path.join(ENGINE, 'target/release/zks');
const TIME = '/usr/bin/time';
const TMP = fs.mkdtempSync(path.join(os.tmpdir(), 'p12-detail-'));

function run(cmd, args, env = {}) {
  const r = spawnSync(cmd, args, {
    cwd: REPO_ROOT, encoding: 'utf8', maxBuffer: 64 << 20, timeout: 900_000,
    env: { RAYON_NUM_THREADS: '1', MALLOC_ARENA_MAX: '1', ...process.env, ...env },
  });
  if (r.error) throw r.error;
  return { status: r.status, out: `${r.stdout || ''}\n${r.stderr || ''}` };
}

function parseBlocks(out) {
  const blocks = [];
  const lines = out.split('\n');
  const sumRe = /^\[f55-twist\] a=(\d+) np=(\d+) setup_s=([\d.]+) round0_s=([\d.]+) rest_s=([\d.]+) fold_s_total=([\d.]+) address_total_s=([\d.]+) init_hist_nonzero=\[([^\]]*)\] init_vtab_nonzero=(\d+)/;
  const rRe = /round=(\d+) remaining=(\d+) active_pairs=(\d+) hist_nonzero_before=\[([^\]]*)\] hist_nonzero_after_fold=\[([^\]]*)\] vtab_nonzero_after_fold=(\d+) eval_s=([\d.]+) fold_s=([\d.]+)/;
  for (let idx = 0; idx < lines.length; idx++) {
    const s = sumRe.exec(lines[idx]);
    if (!s) continue;
    const a = Number(s[1]);
    const rounds = [];
    for (let j = 1; j <= a && idx + j < lines.length; j++) {
      const m = rRe.exec(lines[idx + j]);
      if (!m) break;
      rounds.push({
        round: Number(m[1]), remaining: Number(m[2]), active_pairs: Number(m[3]),
        hist_before: m[4].split(',').map(Number), hist_after: m[5].split(',').map(Number),
        vtab_after: Number(m[6]), eval_s: Number(m[7]), fold_s: Number(m[8]),
      });
    }
    blocks.push({
      a, np: Number(s[2]),
      setup_s: Number(s[3]), round0_s: Number(s[4]), rest_s: Number(s[5]),
      fold_s_total: Number(s[6]), address_total_s: Number(s[7]),
      init_hist_nonzero: s[8].split(',').map(Number), init_vtab_nonzero: Number(s[9]),
      rounds,
    });
  }
  return blocks;
}

try {
  if (process.env.P12_SKIP_BUILD !== '1') {
    const b = run('cargo', ['build', '--offline', '--release', '-p', 'zks', '--features', 'test-policy-switch']);
    if (b.status !== 0) { console.error(b.out); process.exit(1); }
  }
  const targets = [
    { key: 'echo-p256', script: 'examples/echo/script.js', input: 'examples/echo/input.txt', ram: '256m', inmem: false },
    { key: 'echo-inmem', script: 'examples/echo/script.js', input: 'examples/echo/input.txt', ram: '2g', inmem: true },
    { key: 'ct-p256', script: 'examples/credit-transfer/script.js', input: 'examples/credit-transfer/input.json', ram: '256m', inmem: false },
    // 128m CT (formerly ct-s128) is no longer admitted under the F-48e.6
    // hard cap; 256m is the smallest A=24 paged budget.
    { key: 'ct-inmem', script: 'examples/credit-transfer/script.js', input: 'examples/credit-transfer/input.json', ram: '2g', inmem: true },
    { key: 'batch-p256', script: 'examples/credit-transfer-batch/script.js', input: 'examples/credit-transfer-batch/input.json', ram: '256m', inmem: false },
    // In-memory (test-policy-switch) batch needs > 1g for F-48e.6 accounting;
    // paging is disabled here, so ram is an accounting bound only.
    { key: 'batch-inmem', script: 'examples/credit-transfer-batch/script.js', input: 'examples/credit-transfer-batch/input.json', ram: '2g', inmem: true },
  ];
  const bundleCache = new Map();
  const rows = [];
  for (const t of targets) {
    if (!bundleCache.has(t.script)) {
      const bp = path.join(TMP, `${path.basename(path.dirname(t.script))}.zks`);
      const cb = run(ZKS, ['compile', path.join(REPO_ROOT, t.script), '-o', bp]);
      if (cb.status !== 0) throw new Error(cb.out);
      bundleCache.set(t.script, bp);
    }
    const bundle = bundleCache.get(t.script);
    const proof = path.join(TMP, `${t.key}.proof`);
    const env = { ZKS_SPARSE_STATS: '1', ZKS_TRACE: '1', ZKS_PAGED_STATS: '1' };
    if (t.inmem) env.ZKS_PAGED_TEST_DISABLE = '1';
    const r = run(TIME, ['-f', 'WALL=%e RSSKB=%M', ZKS, 'prove', bundle, '--input-file', path.join(REPO_ROOT, t.input), '--out', proof, '--ram', t.ram, '--scratch', '2g'], env);
    if (r.status !== 0) { console.error(r.out.slice(-3000)); process.exit(1); }
    const wall = Number(/WALL=([\d.]+)/.exec(r.out)[1]);
    const rssMib = Number(/RSSKB=(\d+)/.exec(r.out)[1]) / 1024;
    const blocks = parseBlocks(r.out);
    const ramBlock = blocks.filter((b) => b.a === 24)[0];
    const marks = [...r.out.matchAll(/\[zks\]\s+([\d.]+)s\s+rss peak\s+([\d.]+) MiB.*\s{2}([^\n]+)/g)];
    const reg = marks.find((m) => m[3].trim() === 'register twist');
    const ramMark = marks.find((m) => m[3].trim() === 'ram twist');
    const tablesCreated = [...r.out.matchAll(/tables_created=(\d+)/g)].map((m) => Number(m[1]));
    const row = {
      label: t.key, ram: t.ram, inmem: t.inmem,
      wall_s: wall, peak_rss_mib: Number(rssMib.toFixed(1)),
      ram_twist_s: ramMark ? Number((Number(ramMark[1]) - (reg ? Number(reg[1]) : 0)).toFixed(2)) : null,
      ram_twist_rss_mib: ramMark ? Number(ramMark[2]) : null,
      tables_created_series: tablesCreated,
      a24: ramBlock || null,
      hash: null,
    };
    row.hash = crypto.createHash('sha256').update(fs.readFileSync(proof)).digest('hex');
    rows.push(row);
    console.log(`[p12-detail] ${t.key}: wall=${wall}s ramtw=${row.ram_twist_s}s addr_total=${ramBlock?.address_total_s}s setup=${ramBlock?.setup_s}s round0=${ramBlock?.round0_s}s rest=${ramBlock?.rest_s}s tables_created=${tablesCreated.join(',')}`);
  }
  fs.writeFileSync(path.join(HERE, 'sparse-detail.json'), JSON.stringify(rows, null, 2));
  console.log('[p12-detail] wrote sparse-detail.json');
} finally {
  fs.rmSync(TMP, { recursive: true, force: true });
}
