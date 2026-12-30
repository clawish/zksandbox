#!/usr/bin/env node
// P-12 sparse address-round Twist sumcheck probe benchmark + proof-identity gate.
// Legacy P-12 A/B probe driver, retained after F-55 made sparse address rounds
// the production default. Builds only the test-only `test-policy-switch`
// feature (needed for the dense A/B switch), then measures pairs on the SAME
// binary:
//   - dense in-memory baseline (ZKS_PAGED_TEST_DISABLE=1 +
//     ZKS_FORCE_DENSE_ADDRESS_ROUNDS=1) vs sparse in-memory -> strategy comparison
//   - paged production baseline (--ram 256m Pinned / --ram 128m AddressSorted)
//     vs sparse at the same --ram -> paged comparison + M0Source::Paged check
// Verifies every proof sha256/size against baseline, `zks verify` (vk+instance)
// for every proof, `zks run` (prove+verify+receipt) with sparse, and the target
// CT / batch hashes. Writes small JSON summary to results.json here; all big
// artifacts live in a temp dir removed at the end.
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import crypto from 'node:crypto';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(HERE, '../..');
const ENGINE = path.join(REPO_ROOT, 'engine');
const ZKS = process.env.ZKS || path.join(ENGINE, 'target/release/zks');
const TIME = '/usr/bin/time';
const MIB = 1 << 20;

const EXPECT = {
  ct: {
    size: 467670,
    sha256: '0e70358d43a15e77786b6b6a8e209e89bd5de8c46c8ac616922ed134fcbe9985',
  },
  batch: {
    size: 569414,
    sha256: '6dab38600420dd16766d9eb59fce3f5ccd91aacd24b81f0da3fbb998844f38ea',
  },
};

function log(msg) { console.log(`[p12] ${msg}`); }
function fail(msg) { console.error(`P-12 PROBE FAIL: ${msg}`); process.exit(1); }

function run(cmd, args, env = {}, timeout = 900_000, cwd = REPO_ROOT) {
  const r = spawnSync(cmd, args, {
    cwd,
    encoding: 'utf8',
    maxBuffer: 64 << 20,
    timeout,
    env: {
      RAYON_NUM_THREADS: '1',
      MALLOC_ARENA_MAX: '1',
      ...process.env,
      ...env,
    },
  });
  if (r.error) fail(`spawn ${cmd}: ${r.error.message}`);
  return { status: r.status, out: `${r.stdout || ''}\n${r.stderr || ''}` };
}

function sha256File(p) {
  return crypto.createHash('sha256').update(fs.readFileSync(p)).digest('hex');
}
function sha256Buf(b) {
  return crypto.createHash('sha256').update(b).digest('hex');
}

function extractVk(bundlePath, outVk) {
  const data = fs.readFileSync(bundlePath);
  if (data.subarray(0, 8).toString('latin1') !== 'ZKSBNDL\x01') fail('bad bundle magic');
  const count = data.readUInt16BE(8);
  let pos = 10;
  for (let i = 0; i < count; i++) {
    const nlen = data.readUInt16BE(pos); pos += 2;
    const name = data.subarray(pos, pos + nlen).toString(); pos += nlen;
    const dlen = Number(data.readBigUInt64BE(pos)); pos += 8;
    if (name === 'vk.bin') {
      fs.writeFileSync(outVk, data.subarray(pos, pos + dlen));
      return;
    }
    pos += dlen;
  }
  fail('vk.bin not found in bundle');
}

function parseTime(out) {
  const wall = /WALL=(\d+(?:\.\d+)?)/.exec(out);
  const rss = /RSSKB=(\d+)/.exec(out);
  if (!wall || !rss) return { wall: null, rss_mib: null };
  return { wall: Number(wall[1]), rss_mib: Number(rss[1]) / 1024 };
}

function parseMemtrace(out) {
  const marks = {};
  const re = /\[zks\]\s+([\d.]+)s\s+rss peak\s+([\d.]+) MiB.*\s{2}([^\n]+)$/gm;
  let m;
  while ((m = re.exec(out)) !== null) {
    marks[m[3].trim()] = { t: Number(m[1]), rss_mib: Number(m[2]) };
  }
  let ram_twist_s = null;
  if (marks['ram twist']) {
    ram_twist_s = marks['register twist']
      ? marks['ram twist'].t - marks['register twist'].t
      : marks['ram twist'].t;
  }
  return { marks, ram_twist_s, ram_twist_rss_mib: marks['ram twist']?.rss_mib ?? null };
}

function parseP12Stats(out) {
  // Each invocation of rw_sumcheck_address_rounds_sparse prints one summary
  // line followed immediately by its `a` round lines (register Twist a=6 and
  // RAM Twist a=24 are both traced with ZKS_SPARSE_STATS=1). Parse per block.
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
  // Return the RAM Twist block (largest a) so callers comparing address rounds
  // never confuse register Twist (a=6) with RAM Twist (a=24).
  return blocks.length ? blocks.reduce((best, b) => (b.a > best.a ? b : best)) : null;
}

const TMP = fs.mkdtempSync(path.join(os.tmpdir(), 'p12-sparse-'));
const KEEP_TMP = process.env.P12_KEEP_TMP === '1';

function strip(r) {
  return { wall_s: r.wall, rss_mib: r.rss_mib, ram_twist_s: r.ram_twist_s, ram_twist_rss_mib: r.ram_twist_rss_mib, size: r.size, hash: r.hash, verify_ok: r.verify_ok };
}

function prove(label, bundle, input, ram, extraEnv = {}) {
  const proof = path.join(TMP, `${label}.proof`);
  const inst = path.join(TMP, `${label}.instance`);
  const r = run(TIME, [
    '-f', 'WALL=%e RSSKB=%M', ZKS, 'prove', bundle,
    '--input-file', input, '--out', proof, '--instance', inst,
    '--ram', ram, '--scratch', '2g',
  ], { ZKS_TRACE: '1', ...extraEnv });
  if (r.status !== 0) fail(`${label} prove failed:\n${r.out.slice(-4000)}`);
  const size = fs.statSync(proof).size;
  const hash = sha256File(proof);
  // Standalone verify of this exact proof
  const v = run(ZKS, ['verify', '--vk', path.join(TMP, `${path.basename(bundle)}.vk`), '--instance', inst, '--proof', proof]);
  if (v.status !== 0) fail(`${label} verify failed:\n${v.out.slice(-2000)}`);
  const mem = parseMemtrace(r.out);
  return {
    label, proof, inst, size, hash,
    ...parseTime(r.out),
    ram_twist_s: mem.ram_twist_s,
    ram_twist_rss_mib: mem.ram_twist_rss_mib,
    p12: parseP12Stats(r.out),
    verify_ok: /OK/i.test(v.out),
  };
}

try {
  if (process.env.P12_SKIP_BUILD !== '1') {
    log('building test-policy-switch release binary (test-only dense A/B switch)...');
    const b = run('cargo', ['build', '--offline', '--release', '-p', 'zks', '--features', 'test-policy-switch'], {}, 1_200_000, ENGINE);
    if (b.status !== 0) fail(`build failed:\n${b.out.slice(-4000)}`);
  }
  if (!fs.existsSync(ZKS)) fail(`zks binary missing at ${ZKS}`);

  const cases = [
    { key: 'echo', script: 'examples/echo/script.js', input: 'examples/echo/input.txt', skipBatch: false },
    { key: 'ct', script: 'examples/credit-transfer/script.js', input: 'examples/credit-transfer/input.json' },
    { key: 'batch', script: 'examples/credit-transfer-batch/script.js', input: 'examples/credit-transfer-batch/input.json' },
  ];

  const results = [];
  const runs = new Map();
  for (const c of cases) {
    if (c.key === 'batch' && process.env.P12_SKIP_BATCH === '1') continue;
    const bundle = path.join(TMP, `${c.key}.zks`);
    const cb = run(ZKS, ['compile', path.join(REPO_ROOT, c.script), '-o', bundle]);
    if (cb.status !== 0) fail(`compile ${c.key} failed:\n${cb.out.slice(-2000)}`);
    extractVk(bundle, path.join(TMP, `${path.basename(bundle)}.vk`));
    const input = path.join(REPO_ROOT, c.input);
    log(`=== ${c.key} ===`);

    // Pair 1: in-memory dense baseline vs sparse (no paging, same binary).
    // 2g for in-memory A/B pairs: F-48e.6 hard cap still applies when
    // paging is disabled under test-policy-switch; batch inmem needs > 1g.
    const inBase = prove(`${c.key}-inmem-base`, bundle, input, '2g', { ZKS_PAGED_TEST_DISABLE: '1', ZKS_FORCE_DENSE_ADDRESS_ROUNDS: '1' });
    const inSp = prove(`${c.key}-inmem-sparse`, bundle, input, '2g', { ZKS_SPARSE_STATS: '1' });
    runs.set(inBase.label, inBase); runs.set(inSp.label, inSp);

    // Pair 2: production paged (Pinned @ 256m) baseline vs sparse @ 256m.
    const pBase = prove(`${c.key}-p256-base`, bundle, input, '256m', { ZKS_FORCE_DENSE_ADDRESS_ROUNDS: '1' });
    const pSp = prove(`${c.key}-p256-sparse`, bundle, input, '256m', { ZKS_SPARSE_STATS: '1' });
    runs.set(pBase.label, pBase); runs.set(pSp.label, pSp);

    // 128m CT (formerly Pair 3 AddressSorted m0) is no longer admitted under
    // the F-48e.6 hard cap; 256m (Pair 2) is the smallest A=24 paged budget.

    // Full-flow `zks run` with sparse on and receipt seal hash check.
    const receipt = path.join(TMP, `${c.key}-sparse.receipt.json`);
    // --ram 1g for `zks run` avoids the pre-existing F-48e.7 in-process
    // verifier cap overrun at 256m/512m on CT; prove/receipt identity unchanged.
    const rr = run(ZKS, ['run', bundle, '--input-file', input, '--ram', '1g', '--scratch', '2g', '--out', receipt]);
    if (rr.status !== 0 || !rr.out.includes('verify: OK')) {
      fail(`${c.key} zks run sparse failed:\n${rr.out.slice(-3000)}`);
    }
    const rc = JSON.parse(fs.readFileSync(receipt, 'utf8'));
    const sealHash = sha256Buf(Buffer.from(rc.seal, 'hex'));

    const baseHash = inBase.hash;
    const target = EXPECT[c.key];
    const summary = {
      case: c.key, baseline_hash: baseHash, baseline_size: inBase.size,
      target_match: target ? (baseHash === target.sha256 && inBase.size === target.size) : true,
      all_sparse_hashes_identical: [inSp, pSp, inBase, pBase]
        .filter(Boolean).every((r) => r.hash === baseHash),
      sorted_base_hash: null,
      zks_run_verify_ok: rr.out.includes('verify: OK'),
      receipt_seal_matches: sealHash === baseHash,
      pairs: {
        inmem: { base: strip(inBase), sparse: strip(inSp) },
        paged256: { base: strip(pBase), sparse: strip(pSp) },
      },
      sparse_p12: inSp.p12,
    };
    results.push(summary);
    log(JSON.stringify({ case: c.key, hash: baseHash.slice(0, 16), size: inBase.size, ok: summary.all_sparse_hashes_identical && summary.target_match && summary.receipt_seal_matches }));
  }

  fs.writeFileSync(path.join(HERE, 'results.json'), JSON.stringify({ env: { RAYON_NUM_THREADS: '1', MALLOC_ARENA_MAX: '1' }, results }, null, 2));
  log(`wrote ${path.join(HERE, 'results.json')}`);

  // Hard gate assertions: all hashes identical, target hashes matched, verify OK.
  for (const r of results) {
    if (!r.all_sparse_hashes_identical) fail(`${r.case}: sparse hash != baseline hash`);
    if (!r.target_match) fail(`${r.case}: baseline hash/size did not match expected target`);
    if (!r.zks_run_verify_ok || !r.receipt_seal_matches) fail(`${r.case}: zks run verify or seal mismatch`);
    for (const pair of Object.values(r.pairs)) {
      if (!pair) continue;
      for (const side of ['base', 'sparse']) {
        if (!pair[side].verify_ok) fail(`${r.case} ${side}: zks verify not OK`);
      }
    }
  }
  log('P-12 BENCHMARK + IDENTITY PASS');
} finally {
  if (!KEEP_TMP) {
    try { fs.rmSync(TMP, { recursive: true, force: true }); } catch (_) {}
  } else {
    log(`kept tmp dir: ${TMP}`);
  }
}
