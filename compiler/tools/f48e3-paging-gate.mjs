#!/usr/bin/env node
// F-48e.3 — bounded-RSS / paging-stats / proof-identity regression gate.
//
// Proves the migrated A=24 dense twist (`hist`/`vtab`, 768 MiB) and `m0_list`
// path at the F-48e.2 partition budgets, checks `[zks-paged]` cache stats and
// m0 policy (Pinned vs AddressSorted), enforces peak RSS <= ram + documented
// non-paged allowance, and verifies proof bytes are identical to the
// same-binary in-memory baseline (`ZKS_PAGED_DISABLE=1`). No OOM on a 12 GiB
// CI host (largest peak ~2.3 GiB).
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import crypto from 'node:crypto';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { REPO_ROOT } from './vector-loader.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const ZKS = process.env.ZKS || path.join(REPO_ROOT, 'engine/target/release/zks');
const TIME = '/usr/bin/time';
const MIB = 1 << 20;
function fail(msg) { console.error(`F48E3 PAGING FAIL: ${msg}`); process.exit(1); }
if (!fs.existsSync(ZKS)) fail(`release zks binary missing at ${ZKS}`);
if (!fs.existsSync(TIME)) fail(`/usr/bin/time missing (needed for peak RSS)`);
const TMP = fs.mkdtempSync(path.join(os.tmpdir(), 'f48e3-paging-'));

function run(label, cmd, args, env = {}) {
  const r = spawnSync(cmd, args, {
    cwd: REPO_ROOT,
    encoding: 'utf8',
    maxBuffer: 64 << 20,
    timeout: 600_000,
    env: { ...process.env, ...env },
  });
  if (r.error) fail(`${label}: ${r.error.message}`);
  return { status: r.status, out: `${r.stdout || ''}\n${r.stderr || ''}` };
}
function sha256(p) {
  return crypto.createHash('sha256').update(fs.readFileSync(p)).digest('hex');
}
function parseTime(out, label) {
  const wall = /WALL=(\d+(?:\.\d+)?)/.exec(out);
  const rss = /RSSKB=(\d+)/.exec(out);
  if (!wall || !rss) fail(`${label}: missing /usr/bin/time output\n${out.slice(-2000)}`);
  return { wall: Number(wall[1]), rss_kb: Number(rss[1]) };
}
function compile(script, tag) {
  const bundle = path.join(TMP, `${tag}.zks`);
  const r = run(`compile ${tag}`, ZKS, ['compile', script, '-o', bundle]);
  if (r.status !== 0) fail(`compile ${tag} failed:\n${r.out.slice(-2000)}`);
  return bundle;
}
function prove(label, bundle, input, ram, extraEnv = {}) {
  const proof = path.join(TMP, `${label}.proof`);
  const r = run(label, TIME, [
    '-f', 'WALL=%e RSSKB=%M', ZKS, 'prove', bundle,
    '--input-file', input, '--out', proof, '--ram', ram, '--scratch', '2g',
  ], { ZKS_PAGED_STATS: '1', ...extraEnv });
  if (r.status !== 0) fail(`${label} failed:\n${r.out.slice(-2000)}`);
  return { proof, hash: sha256(proof), ...parseTime(r.out, label), stats: r.out };
}
function requireToken(text, token, label) {
  if (!text.includes(token)) fail(`${label}: missing ${JSON.stringify(token)} in stats\n${text.slice(-3000)}`);
}
function verifyRun(label, bundle, input, ram) {
  const r = run(label, ZKS, [
    'run', bundle, '--input-file', input, '--ram', ram, '--scratch', '2g',
    '--out', path.join(TMP, `${label}.receipt.json`),
  ]);
  if (r.status !== 0 || !r.out.includes('verify: OK')) {
    fail(`${label}: full prove+verify failed\n${r.out.slice(-2000)}`);
  }
}

const CT = compile('examples/credit-transfer/script.js', 'ct');
const BATCH = compile('examples/credit-transfer-batch/script.js', 'batch');
const CT_IN = 'examples/credit-transfer/input.json';
const BATCH_IN = 'examples/credit-transfer-batch/input.json';

// In-memory baselines from the same binary (no paged tables / m0 paging).
const ctBase = prove('ct-inmem', CT, CT_IN, '1g', { ZKS_PAGED_DISABLE: '1' });
const batchBase = prove('batch-inmem', BATCH, BATCH_IN, '1g', { ZKS_PAGED_DISABLE: '1' });

// Documented non-paged floor allowances (F-48e.3; trace/w/g/commit/Shout/PCS
// remain in memory until F-48e.4): CT ~1.0 GiB, batch (T=2^20) ~1.9 GiB.
const allowances = { ct: 1280 * MIB, batch: 2048 * MIB };
const rows = [];
function check(label, res, baseline, ram_bytes, expectMode, expectTwistCache, m0Sorted) {
  if (res.hash !== baseline.hash) fail(`${label}: proof hash ${res.hash} != in-memory ${baseline.hash}`);
  const s = res.stats;
  requireToken(s, `[zks-paged] mode=${expectMode} ram_bytes=${ram_bytes}`, label);
  requireToken(s, `twist_cache_bytes=${expectTwistCache}`, label);
  requireToken(s, '[zks-paged] tag=twist block_bytes=262144', label);
  requireToken(s, `cache_bytes=${expectTwistCache}`, label);
  requireToken(s, 'dirty_writebacks=', label);
  const ev = /evictions=(\d+)/.exec(s);
  if (!ev || Number(ev[1]) === 0) fail(`${label}: expected nonzero twist evictions`);
  if (expectMode === 'Pinned') {
    requireToken(s, 'pinned_window_bytes=134217728', label);
  } else {
    requireToken(s, 'pinned_window_bytes=0', label);
    requireToken(s, '[zks-paged] tag=m0-sorted', label);
    const br = /tag=m0-sorted [^\n]*bytes_read=(\d+)/.exec(s);
    if (!br || Number(br[1]) >= 1 * 1024 * MIB) {
      fail(`${label}: address-sorted m0 read thrash (bytes_read=${br ? br[1] : '?'})`);
    }
    if (!m0Sorted) fail(`${label}: expected m0-sorted telemetry`);
  }
  const ceiling = ram_bytes + allowances[label.startsWith('ct') ? 'ct' : 'batch'];
  const rss_bytes = res.rss_kb * 1024;
  if (rss_bytes > ceiling) {
    fail(`${label}: peak RSS ${rss_bytes} bytes > ram+allowance ${ceiling}`);
  }
  rows.push({ label, mode: expectMode, ram_mib: ram_bytes / MIB,
    twist_cache_mib: expectTwistCache / MIB, rss_mib: (rss_bytes / MIB).toFixed(1),
    wall: res.wall.toFixed(2), proof: res.hash.slice(0, 16) });
}

// Pinned m0 policy (ram >= 256 MiB at A=24): cache_streams = ram - 16 - 128.
for (const [ram, cache] of [[256, 112], [448, 304], [512, 368]]) {
  const ct = prove(`ct-p${ram}`, CT, CT_IN, `${ram}m`);
  check(`ct-p${ram}`, ct, ctBase, ram * MIB, 'Pinned', cache * MIB, false);
}
// AddressSorted m0 policy (128 MiB <= ram < 256 MiB at A=24): no pinned window,
// 16 MiB m0 streaming cache, twist cache = ram - 16 - 112 - 16.
const ctSorted = prove('ct-sorted128', CT, CT_IN, '128m');
check('ct-sorted128', ctSorted, ctBase, 128 * MIB, 'AddressSorted', 96 * MIB, true);
for (const [ram, cache] of [[256, 112], [448, 304], [512, 368]]) {
  const b = prove(`batch-p${ram}`, BATCH, BATCH_IN, `${ram}m`);
  check(`batch-p${ram}`, b, batchBase, ram * MIB, 'Pinned', cache * MIB, false);
}

// Full prove+verify via `zks run` on the address-sorted m0 policy (the
// pinned-mode proofs were already verified as byte-identical to the
// in-memory baseline, which the release gates cover).
verifyRun('ct-sorted128-verify', CT, CT_IN, '128m');

try { fs.rmSync(TMP, { recursive: true, force: true }); } catch (_) {}
console.log('F48E3 PAGING PASS:');
for (const r of rows) {
  console.log(`  ${r.label}: mode=${r.mode} ram=${r.ram_mib}MiB twist_cache=${r.twist_cache_mib}MiB peak_rss=${r.rss_mib}MiB wall=${r.wall}s proof=${r.proof}…`);
}
console.log(`  in-memory baselines: ct=${ctBase.hash.slice(0, 16)}… batch=${batchBase.hash.slice(0, 16)}… full_verify=OK`);
