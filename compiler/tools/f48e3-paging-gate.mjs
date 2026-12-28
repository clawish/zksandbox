#!/usr/bin/env node
// F-48e.3 — bounded-RSS / paging-stats / proof-identity regression gate.
//
// Proves the migrated A=24 dense twist (`hist`/`vtab`, 768 MiB) and `m0_list`
// path at the F-48e.2 partition budgets, checks `[zks-paged]` cache stats and
// m0 policy (Pinned vs AddressSorted), enforces peak RSS <= ram + documented
// non-paged residual allowance with a small margin plus a peak-RSS regression
// guard, and verifies proof bytes are identical to the same-binary in-memory
// baseline. The A/B baseline uses the test/A-B-only `test-policy-switch`
// feature build + `ZKS_PAGED_TEST_DISABLE=1` (default release builds compile
// the switch out). No OOM on a 12 GiB CI host (largest peak ~2.3 GiB).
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
if (!process.env.ZKS && process.env.ZKS_SKIP_BUILD !== '1') {
  // The A/B baseline uses the test/A-B-only `test-policy-switch` feature
  // (off in default release builds) plus `ZKS_PAGED_TEST_DISABLE=1`; build a
  // same-binary switch-enabled release here, never a plain env kill switch.
  const b = spawnSync('cargo', ['build', '--offline', '--release', '-p', 'zks', '--features', 'test-policy-switch'], {
    cwd: path.join(REPO_ROOT, 'engine'), encoding: 'utf8', maxBuffer: 64 << 20, timeout: 600_000,
  });
  if (b.status !== 0) fail(`gated A/B build failed:\n${(b.stderr || b.stdout || '').slice(-2000)}`);
}
if (!fs.existsSync(ZKS)) fail(`release zks binary missing at ${ZKS}`);
if (!fs.existsSync(TIME)) fail(`/usr/bin/time missing (needed for peak RSS)`);
const TMP = fs.mkdtempSync(path.join(os.tmpdir(), 'f48e3-paging-'));

// Test/A-B-only switch: default release builds compile the check out, so this
// env var is only honored by a binary built with `test-policy-switch`.
const TEST_DISABLE = { ZKS_PAGED_TEST_DISABLE: '1' };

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
  const parsed = parseTime(r.out, label);
  if (extraEnv.ZKS_PAGED_TEST_DISABLE && r.out.includes('[zks-paged] mode=')) {
    fail(`${label}: ZKS_PAGED_TEST_DISABLE did not disable paging (binary built with test-policy-switch?)`);
  }
  return { proof, hash: sha256(proof), ...parsed, stats: r.out };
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

// In-memory baselines from the same binary with the test/A-B-only switch.
const ctBase = prove('ct-inmem', CT, CT_IN, '1g', TEST_DISABLE);
const batchBase = prove('batch-inmem', BATCH, BATCH_IN, '1g', TEST_DISABLE);

// F-48e.4 lean + AddressSorted + anonymous-mmap default residuals
// (peak RSS - ram, no cgroup, local WSL host, 2026-12-27):
//   credit-transfer @256/448/512: 117.2 / 120.4 / 107.2 MiB
//   batch           @256/448/512: 318.5 / 323.3 / 322.6 MiB
// Remaining non-paged residual: Derived/ROM, compact witnesses and Twist
// cycle-round temporaries. Allowance = measured max residual + 32 MiB margin.
// This is a REGRESSION gate only, NOT a hard-cap claim (F-48e stays OPEN).
const CT_SORTED_RESIDUAL_ALLOWANCE = 154 * MIB;
const BATCH_SORTED_RESIDUAL_ALLOWANCE = 356 * MIB;
// Pinned @1024 MiB (cache_streams 704 MiB): measured residual CT -17.0 MiB
// (1007.0 MiB RSS), batch +193.8 MiB (1217.8 MiB RSS). Allowances = residual
// + ~64/62 MiB margin.
const CT_PINNED_RESIDUAL_ALLOWANCE = 64 * MIB;
const BATCH_PINNED_RESIDUAL_ALLOWANCE = 256 * MIB;
const RSS_REGRESSION_MARGIN = 48 * MIB;
const PREV_RSS_MIB = {
  'ct-sorted256': 373.2, 'ct-sorted448': 568.4, 'ct-sorted512': 619.2,
  'batch-sorted256': 574.5, 'batch-sorted448': 771.3, 'batch-sorted512': 834.6,
  'ct-p1024': 1007.0, 'batch-p1024': 1217.8,
};
// Per-row logical store bytes_read ceilings (first [zks-paged] telemetry line),
// measured on this host for each cache configuration, ceiling = measured * 1.5
// rounded up to whole GiB. Documented measured values (GiB, first telemetry
// line in the gate run):
//   cache 48  MiB (ram 256):  ct 6.0,  batch 38.6
//   cache 240 MiB (ram 448):  ct 2.8,  batch 9.7
//   cache 304 MiB (ram 512):  ct 2.6,  batch 5.4
//   cache 704 MiB (ram 1024, Pinned): ct 1.7, batch 2.4
const IO_CEILING_GIB = {
  'ct-sorted256': 10, 'ct-sorted448': 5, 'ct-sorted512': 5,
  'batch-sorted256': 58, 'batch-sorted448': 15, 'batch-sorted512': 9,
  'ct-p1024': 3, 'batch-p1024': 4,
};
const rows = [];
function check(label, res, baseline, ram_bytes, expectMode, expectTwistCache, m0Sorted) {
  let ioGib = NaN;
  if (res.hash !== baseline.hash) fail(`${label}: proof hash ${res.hash} != in-memory ${baseline.hash}`);
  const s = res.stats;
  requireToken(s, `[zks-paged] mode=${expectMode} ram_bytes=${ram_bytes}`, label);
  requireToken(s, `twist_cache_bytes=${expectTwistCache}`, label);
  requireToken(s, '[zks-paged] tag=twist block_bytes=262144', label);
  // One shared store across twist, sorted m0 and Shout columns: its cache is
  // `cache_streams` (ram - floor), while `twist_cache_bytes` reports the
  // virtual split; sorted mode adds the m0 table to the same store.
  const storeCache = expectMode === 'Pinned' ? expectTwistCache : ram_bytes - 192 * MIB;
  requireToken(s, `cache_bytes=${storeCache}`, label);
  requireToken(s, 'dirty_writebacks=', label);
  const ev = /evictions=(\d+)/.exec(s);
  if (!ev || Number(ev[1]) === 0) fail(`${label}: expected nonzero store evictions`);
  // Per-row I/O guard: sequential paged Shout/Twist folds re-read unlinked
  // backing files (mostly served from kernel page cache); each row's ceiling
  // is 1.5x its measured bytes_read (IO_CEILING_GIB above).
  const br = /tag=twist [^\n]*bytes_read=(\d+)/.exec(s);
  const ioBytes = br ? Number(br[1]) : NaN;
  const ioCeiling = IO_CEILING_GIB[label] * 1024 * MIB;
  if (!Number.isFinite(ioBytes) || ioBytes > ioCeiling) {
    fail(`${label}: shared-store I/O ceiling ${(ioCeiling / 1024 / MIB).toFixed(0)} GiB exceeded (bytes_read=${br ? br[1] : '?'})`);
  }
  ioGib = ioBytes / 1024 / MIB;
  // `log_stats` emits store telemetry twice: inside the RAM twist rw sumcheck
  // (3 twist tables + sorted m0 if AddressSorted + the live paged level-0 PCS
  // tree from commit) and after Shout (twist + sorted m0 released; Shout plan's
  // 31 columns created and dropped; PCS tree still live until PCS open).
  // Compare the two lines: Shout must create 31 plan columns + 12 paged
  // ra/phi sum-check tables (43) in the same shared store, the twist/sorted-m0
  // tables must be released, and the PCS tree layers must remain live.
  const statLines = s.split('\n').filter((l) => l.includes('[zks-paged] tag=twist'));
  if (statLines.length < 2) fail(`${label}: missing two shared-store telemetry lines`);
  const parseStats = (line) => ({
    created: Number(/tables_created=(\d+)/.exec(line)?.[1]),
    active: Number(/active_tables=(\d+)/.exec(line)?.[1]),
  });
  const first = parseStats(statLines[0]);
  const last = parseStats(statLines[statLines.length - 1]);
  if (!Number.isFinite(first.created) || !Number.isFinite(first.active) ||
      !Number.isFinite(last.created) || !Number.isFinite(last.active)) {
    fail(`${label}: malformed shared-store table telemetry: ${statLines.join(' | ')}`);
  }
  if (last.created - first.created !== 43) {
    fail(`${label}: Shout did not create 43 tables (31 columns + 12 paged ra/phi) in the shared store (created ${first.created}->${last.created})`);
  }
  // Tables released between the RAM-twist telemetry line and the post-Shout
  // line: twist (3) + sorted m0 (1 when AddressSorted) + 15 compact witness
  // tables (`PagedCompact`, released after Shout) + 1 `pv-rom` table staged
  // by slice-3g (released at the Shout plan builder). `Derived.rels` (6
  // `pv-rel-*` tables) is released at Virtual Spartan, before the RAM-twist
  // telemetry line, so it is not in this delta. The base 3/4 assertion was
  // stale after slice-3f introduced paged compact witnesses (parent
  // 93aa80e already released 18/19).
  const released = (expectMode === 'Pinned' ? 3 : 4) + 15 + 1;
  if (first.active - last.active !== released) {
    fail(`${label}: expected ${released} twist/sorted-m0 + compact + staged ROM tables released after twist (active ${first.active}->${last.active})`);
  }
  if (last.active < 2) {
    fail(`${label}: paged PCS tree layers not live in shared store after Shout (active=${last.active})`);
  }
  if (expectMode === 'Pinned') {
    requireToken(s, 'pinned_window_bytes=134217728', label);
    if (first.active < 3 + 2) fail(`${label}: pinned active tables at twist=${first.active} (want >=5: 3 twist + PCS tree layers)`);
  } else {
    requireToken(s, 'pinned_window_bytes=0', label);
    if (m0Sorted !== true) fail(`${label}: expected sorted-m0 coverage`);
    if (first.active < 4 + 2) fail(`${label}: sorted active tables at twist=${first.active} (want >=6: 3 twist + m0 + PCS tree layers)`);
  }
  const allowance = expectMode === 'Pinned'
    ? (label.startsWith('ct') ? CT_PINNED_RESIDUAL_ALLOWANCE : BATCH_PINNED_RESIDUAL_ALLOWANCE)
    : (label.startsWith('ct') ? CT_SORTED_RESIDUAL_ALLOWANCE : BATCH_SORTED_RESIDUAL_ALLOWANCE);
  const ceiling = ram_bytes + allowance;
  const rss_bytes = res.rss_kb * 1024;
  const rss_mib = rss_bytes / MIB;
  if (rss_bytes > ceiling) {
    fail(`${label}: peak RSS ${rss_mib.toFixed(1)} MiB > ram+residual allowance ${(ceiling / MIB).toFixed(0)} MiB (residual ${(rss_mib - ram_bytes / MIB).toFixed(1)} MiB)`);
  }
  const wallCeiling = label.startsWith('ct') ? 90 : 240;
  if (res.wall > wallCeiling) {
    fail(`${label}: wall ${res.wall.toFixed(2)}s > ${wallCeiling}s ceiling`);
  }
  const prev = PREV_RSS_MIB[label];
  if (prev !== undefined && rss_mib > prev + RSS_REGRESSION_MARGIN / MIB) {
    fail(`${label}: peak RSS ${rss_mib.toFixed(1)} MiB regressed > previous ${prev} MiB + ${RSS_REGRESSION_MARGIN / MIB} MiB`);
  }
  rows.push({ label, mode: expectMode, ram_mib: ram_bytes / MIB,
    twist_cache_mib: expectTwistCache / MIB, rss_mib: rss_mib.toFixed(1),
    residual_mib: (rss_mib - ram_bytes / MIB).toFixed(1),
    wall: res.wall.toFixed(2), io_gib: ioGib.toFixed(1),
    proof: res.hash.slice(0, 16) });
}

// Pinned m0 policy at the default ram=1g: cache_streams = 1024 - 192 - 128 = 704 MiB.
for (const [ram, cache] of [[1024, 704]]) {
  const ct = prove(`ct-p${ram}`, CT, CT_IN, `${ram}m`);
  check(`ct-p${ram}`, ct, ctBase, ram * MIB, 'Pinned', cache * MIB, false);
  const b = prove(`batch-p${ram}`, BATCH, BATCH_IN, `${ram}m`);
  check(`batch-p${ram}`, b, batchBase, ram * MIB, 'Pinned', cache * MIB, false);
}
// F-48e.4 AddressSorted m0 policy for 256/448/512 MiB (Pinned only at >=1 GiB):
// no pinned 128 MiB window, one shared cache = ram - 192 MiB floor, of which
// 16 MiB is the virtual m0 sorted stream and the rest the virtual twist cache.
for (const [ram, cache] of [[256, 48], [448, 240], [512, 304]]) {
  const ct = prove(`ct-sorted${ram}`, CT, CT_IN, `${ram}m`);
  check(`ct-sorted${ram}`, ct, ctBase, ram * MIB, 'AddressSorted', cache * MIB, true);
}
for (const [ram, cache] of [[256, 48], [448, 240], [512, 304]]) {
  const b = prove(`batch-sorted${ram}`, BATCH, BATCH_IN, `${ram}m`);
  check(`batch-sorted${ram}`, b, batchBase, ram * MIB, 'AddressSorted', cache * MIB, true);
}

// Full prove+verify via `zks run` on the address-sorted m0 policy.
verifyRun('ct-sorted256-verify', CT, CT_IN, '256m');

try { fs.rmSync(TMP, { recursive: true, force: true }); } catch (_) {}
console.log('F48E3 PAGING PASS:');
for (const r of rows) {
  console.log(`  ${r.label}: mode=${r.mode} ram=${r.ram_mib}MiB twist_cache=${r.twist_cache_mib}MiB peak_rss=${r.rss_mib}MiB residual=${r.residual_mib}MiB io=${r.io_gib}GiB wall=${r.wall}s proof=${r.proof}…`);
}
console.log(`  in-memory baselines: ct=${ctBase.hash.slice(0, 16)}… batch=${batchBase.hash.slice(0, 16)}… full_verify=OK`);
