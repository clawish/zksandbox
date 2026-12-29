#!/usr/bin/env node
// F-48e.5 slice-1 — same-box A/B harness for the 8 GB box (run by Arche).
//
// Arms on the same box, same compiled bundles, same toolchain:
//   inmem       in-memory reference: ZKS_PAGED_TEST_DISABLE=1 on a
//               test-policy-switch build, --ram 1g --scratch 2g (pool
//               admission still requires ram+scratch; paging is disabled)
//   mmap-cgroup legacy F-40 mmap+cgroup reference: ZKS_HOSTMEM_LEGACY_POOL=1,
//               --ram <ref> --scratch 2g under an external cgroup MemoryMax
//               (the F-48 MAP_SHARED spill was retired as the default bound in
//               slice-3f and is now explicit legacy opt-in only)
//   option-c    Option C no-cgroup paged path: --ram 256/448/512m
//               --scratch 2g, one proof-owned shared BlockStore
//
// Cases: ct (T=2^18), batch (T=2^20), gc-pressure (real gc image pressure
// vector), gc-decision (default gc-script T=2^23 ~7.78 GB decision mode;
// records measured outcome / clean refusal / OOM / timeout for owner ruling).
//
// Emits JSON (--json) plus a readable summary. Asserts proof bytes are
// identical across arms within a case, CT/batch pinned hashes unchanged,
// `zks verify OK`, no OOM, bounded scratch dirs, Option C wall <= ~2x the
// reference arm, and Option C peak RSS <= ram + documented fixed allowance.
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import crypto from 'node:crypto';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { REPO_ROOT } from './vector-loader.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const TIME = '/usr/bin/time';
const MIB = 1 << 20;
const PINNED = {
  ct: '0e70358d43a15e77786b6b6a8e209e89bd5de8c46c8ac616922ed134fcbe9985',
  batch: '6dab38600420dd16766d9eb59fce3f5ccd91aacd24b81f0da3fbb998844f38ea',
};
const CASES = {
  ct: {
    script: 'examples/credit-transfer/script.js',
    input: 'examples/credit-transfer/input.json',
    vk: 'examples/credit-transfer/credit-transfer.vk',
    log2_t: 18,
    pinned: PINNED.ct,
  },
  batch: {
    script: 'examples/credit-transfer-batch/script.js',
    input: 'examples/credit-transfer-batch/input.json',
    vk: 'examples/credit-transfer-batch/credit-transfer-batch.vk',
    log2_t: 20,
    pinned: PINNED.batch,
  },
  'gc-pressure': {
    script: 'vectors/extensions/gc/gc-default-image-pressure/script.js',
    log2_t: null,
    pinned: null,
  },
  'gc-decision': {
    script: 'images/js-v1-gc/script.js',
    log2_t: 23,
    pinned: null,
    decisionOnly: true,
  },
};

function argv() {
  const a = process.argv.slice(2);
  const o = {
    case: 'all',
    arm: 'all',
    outDir: '/tmp/f48e5-ab',
    zks: path.join(REPO_ROOT, 'engine/target/release/zks'),
    zksInmem: null,
    cgroupPrefix: '',
    cgroupPeakFile: '',
    gcPressureDir: '',
    gcDecisionDir: '',
    gcDecisionRam: '512m',
    gcDecisionScratch: '2g',
    gcDecisionTimeout: 300,
    scratchDir: '',
    allowanceMib: 32,
    wallRatio: 2.0,
    ctBundle: '',
    batchBundle: '',
    json: '',
    help: false,
    printRunbook: false,
  };
  for (let i = 0; i < a.length; i++) {
    const k = a[i];
    const v = a[i + 1];
    if (k === '--help' || k === '-h') o.help = true;
    else if (k === '--print-runbook') o.printRunbook = true;
    else if (k === '--case') { o.case = v; i++; }
    else if (k === '--arm') { o.arm = v; i++; }
    else if (k === '--out-dir') { o.outDir = path.resolve(v); i++; }
    else if (k === '--zks') { o.zks = path.resolve(v); i++; }
    else if (k === '--zks-inmem') { o.zksInmem = path.resolve(v); i++; }
    else if (k === '--cgroup-prefix') { o.cgroupPrefix = v; i++; }
    else if (k === '--cgroup-peak-file') { o.cgroupPeakFile = v; i++; }
    else if (k === '--gc-pressure-dir') { o.gcPressureDir = path.resolve(v); i++; }
    else if (k === '--gc-decision-dir') { o.gcDecisionDir = path.resolve(v); i++; }
    else if (k === '--gc-decision-ram') { o.gcDecisionRam = v; i++; }
    else if (k === '--gc-decision-scratch') { o.gcDecisionScratch = v; i++; }
    else if (k === '--gc-decision-timeout') { o.gcDecisionTimeout = Number(v); i++; }
    else if (k === '--scratch-dir') { o.scratchDir = path.resolve(v); i++; }
    else if (k === '--allowance-mib') { o.allowanceMib = Number(v); i++; }
    else if (k === '--wall-ratio') { o.wallRatio = Number(v); i++; }
    else if (k === '--ct-bundle') { o.ctBundle = path.resolve(v); i++; }
    else if (k === '--batch-bundle') { o.batchBundle = path.resolve(v); i++; }
    else if (k === '--json') { o.json = path.resolve(v); i++; }
    else throw new Error(`unknown option: ${k}`);
  }
  o.zksInmem = o.zksInmem || o.zks;
  o.json = o.json || path.join(o.outDir, 'f48e5-ab.json');
  return o;
}

const RUNBOOK = `F-48e.5 8 GB-BOX RUNBOOK (Arche; run on the box, not on VPS)
=============================================================
0. Identity + toolchain (before any proof):
   uname -a; free -h; nproc; rustc --version; cargo --version; node --version;
   clang-20 --version 2>/dev/null || clang --version;
   cat /sys/fs/cgroup/cgroup.controllers; cat /proc/self/cgroup
   bash images/check-toolchain.sh
   git -C . rev-parse HEAD
   sha256sum verifier/verifier.wasm   # expect 3e1f19c39e9ac46a062717cf55c58edb242bca53670e86077a32f18b0ebb54a3

1. Build the two binaries (same box, same toolchain):
   (cd engine && cargo build --offline --release -p zks)
   (cd engine && cargo build --offline --release -p zks --features test-policy-switch)
   ZKS=engine/target/release/zks
   ZKS_INMEM=engine/target/debug/zks  # or copy the switch-enabled release binary to a separate path

2. Build gc image artifacts (real gc profile, A=24):
   bash images/js-v1-gc/build.sh /tmp/f48e5-gc-decision
   ZKVM_SCRIPT=vectors/extensions/gc/gc-default-image-pressure/script.js \\
     bash images/js-v1-gc/build.sh /tmp/f48e5-gc-pressure

3. Determine the cgroup invocation that actually enforces MemoryMax on this box:
   # systemd v2 (delegated): systemd-run --user --scope -p MemoryMax=512M --
   # root systemd:           sudo systemd-run --scope -p MemoryMax=512M --
   # manual v2:              sudo mkdir -p /sys/fs/cgroup/f48e5 && \\
   #                          echo 536870912 | sudo tee /sys/fs/cgroup/f48e5/memory.max
   Verify enforcement with a 600 MiB allocation before trusting any cgroup result.

4. Run the full A/B (example with sudo systemd-run; adjust --cgroup-prefix):
   node compiler/tools/f48e5-ab-gate.mjs \\
     --zks engine/target/release/zks \\
     --zks-inmem /tmp/f48e5-zks-inmem \\
     --cgroup-prefix "sudo systemd-run --scope -p MemoryMax=512M --" \\
     --gc-pressure-dir /tmp/f48e5-gc-pressure \\
     --gc-decision-dir /tmp/f48e5-gc-decision \\
     --out-dir /tmp/f48e5-ab --json /tmp/f48e5-ab/f48e5-ab.json

5. VPS smoke (one quick case, no box claims):
   node compiler/tools/f48e5-ab-gate.mjs --case smoke --arm option-c \\
     --zks /path/to/zks --out-dir /tmp/f48e5-smoke

Notes:
- inmem arm uses ZKS_PAGED_TEST_DISABLE=1 (test-policy-switch build) --ram 1g --scratch 2g
  (same pool admission as f48e3-paging-gate.mjs; paging itself is disabled).
- mmap-cgroup arm uses ZKS_HOSTMEM_LEGACY_POOL=1 --ram 512m --scratch 2g; this is the
  documented legacy F-40 manager path (MAP_SHARED spill retained opt-in only since slice-3f).
- option-c arms use --ram 256m|448m|512m --scratch 2g without any cgroup.
- gc-decision mode records the measured outcome (proof / clean refusal / OOM / timeout)
  at T=2^23 (~7.78 GB) for owner ruling; it does not assert the hard cap.
`;

function fail(msg) { console.error(`F48E5 AB FAIL: ${msg}`); process.exit(1); }
function sha256(p) { return crypto.createHash('sha256').update(fs.readFileSync(p)).digest('hex'); }
function run(cmd, args, env = {}, timeoutMs = 900_000) {
  return spawnSync(cmd, args, {
    cwd: REPO_ROOT, encoding: 'utf8', maxBuffer: 96 << 20,
    timeout: timeoutMs, env: { ...process.env, ...env },
  });
}
function splitPrefix(prefix) {
  const t = prefix.trim();
  return t ? t.split(/\s+/) : [];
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
function toolchain() {
  const get = (c, args) => {
    const r = spawnSync(c, args, { encoding: 'utf8' });
    return r.status === 0 ? (r.stdout || '').trim().split('\n')[0] : `${c}: unavailable`;
  };
  return {
    rustc: get('rustc', ['--version']),
    cargo: get('cargo', ['--version']),
    node: get('node', ['--version']),
    clang: get('clang-20', ['--version']).startsWith('clang-20') ? get('clang-20', ['--version']) : get('clang', ['--version']),
    wasm_sha256: sha256(path.join(REPO_ROOT, 'verifier/verifier.wasm')),
    git_head: get('git', ['rev-parse', 'HEAD']),
    host: os.hostname(),
    kernel: get('uname', ['-a']),
  };
}

function main() {
  const o = argv();
  if (o.help) { console.log(RUNBOOK); return; }
  if (o.printRunbook) { console.log(RUNBOOK); return; }
  if (!fs.existsSync(TIME)) fail(`${TIME} missing (required for peak RSS)`);
  if (!fs.existsSync(o.zks)) fail(`zks binary missing: ${o.zks}`);
  fs.mkdirSync(o.outDir, { recursive: true });
  const tc = toolchain();
  const result = {
    kind: 'f48e5-box-ab',
    generated_utc: new Date().toISOString(),
    toolchain: tc,
    options: o,
    documented_fixed_allowance_mib: o.allowanceMib,
    wall_ratio_limit: o.wallRatio,
    runs: [],
    checks: [],
    summary: {},
  };

  function check(ok, msg) {
    result.checks.push({ ok: Boolean(ok), msg });
    if (!ok) console.error(`CHECK FAIL: ${msg}`);
  }

  function compileOrUse(script, tag, override) {
    if (override) return override;
    const bundle = path.join(o.outDir, `${tag}.zks`);
    const r = run(o.zks, ['compile', script, '-o', bundle]);
    if (r.status !== 0) fail(`compile ${tag} failed:\n${(r.stderr || r.stdout || '').slice(-1500)}`);
    return bundle;
  }

  const caseNames = o.case === 'all' ? ['ct', 'batch', 'gc-pressure', 'gc-decision']
    : o.case === 'smoke' ? ['ct'] : [o.case];
  const armNames = o.case === 'smoke' ? ['option-c']
    : o.arm === 'all' ? ['inmem', 'mmap-cgroup', 'option-c']
      : o.arm === 'option-c256' ? ['option-c'] : [o.arm];
  const optionCRams = (o.case === 'smoke' || o.arm === 'option-c256') ? ['256m'] : ['256m', '448m', '512m'];

  for (const cname of caseNames) {
    const c = CASES[cname];
    if (!c) fail(`unknown case ${cname}`);
    let proveArgs;
    let vk;
    let input = null;
    if (cname === 'ct' || cname === 'batch') {
      const bundle = compileOrUse(c.script, cname, cname === 'ct' ? o.ctBundle : o.batchBundle);
      proveArgs = [bundle, '--input-file', c.input];
      // Always verify against the vk embedded in this exact bundle (the
      // checked-in examples/*.vk may belong to a different image profile).
      vk = extractBundleVk(bundle, path.join(o.outDir, `${cname}.vk.bin`));
      input = c.input;
    } else {
      const dir = cname === 'gc-pressure' ? o.gcPressureDir : o.gcDecisionDir;
      if (!dir || !fs.existsSync(path.join(dir, 'vk.bin')) ||
          !fs.existsSync(path.join(dir, 'runtime.elf')) ||
          !fs.existsSync(path.join(dir, 'region.bin'))) {
        fail(`${cname}: need --${cname === 'gc-pressure' ? 'gc-pressure' : 'gc-decision'}-dir with vk.bin, runtime.elf, region.bin (see --print-runbook)`);
      }
      proveArgs = ['--vk', path.join(dir, 'vk.bin'), '--elf', path.join(dir, 'runtime.elf'),
        '--input', path.join(dir, 'region.bin')];
      vk = path.join(dir, 'vk.bin');
    }

    const arms = [];
    for (const arm of armNames) {
      if (c.decisionOnly && arm !== 'option-c' && arm !== 'mmap-cgroup') continue;
      const rams = arm === 'option-c' ? optionCRams
        : arm === 'mmap-cgroup' ? (c.decisionOnly ? [o.gcDecisionRam] : ['512m'])
          : ['1g'];
      for (const ram of rams) {
        const label = `${cname}-${arm}-${ram}`;
        const proof = path.join(o.outDir, `${label}.proof`);
        const inst = path.join(o.outDir, `${label}.inst`);
        const logPath = path.join(o.outDir, `${label}.out`);
        const scratch = o.scratchDir || path.join(o.outDir, `scratch-${label}`);
        const pagedScratch = path.join(scratch, 'zks-paged');
        fs.mkdirSync(scratch, { recursive: true });
        const cfgPath = path.join(o.outDir, `${label}.config.toml`);
        fs.writeFileSync(cfgPath, `[memory]\nram = "${ram}"\nscratch = "${c.decisionOnly ? o.gcDecisionScratch : '2g'}"\nscratch_dir = "${scratch}"\n`);
        const env = { ZKS_PAGED_STATS: '1' };
        if (arm === 'inmem') env.ZKS_PAGED_TEST_DISABLE = '1';
        if (arm === 'mmap-cgroup') env.ZKS_HOSTMEM_LEGACY_POOL = '1';
        const scratchArg = c.decisionOnly ? o.gcDecisionScratch : '2g';
        const argvProve = [
          'prove', ...proveArgs, '--out', proof, '--instance', inst,
          '--config', cfgPath, '--ram', ram, '--scratch', scratchArg,
        ];
        const bin = arm === 'inmem' ? o.zksInmem : o.zks;
        const cgroupPrefix = arm === 'mmap-cgroup' ? splitPrefix(o.cgroupPrefix) : [];
        const cmd = [...cgroupPrefix, TIME, '-f', 'WALL=%e RSSKB=%M', bin, ...argvProve];
        const commandLine = [...cgroupPrefix, bin, ...argvProve].join(' ');
        // cgroup peak is read from a user-supplied cgroup memory.peak path
        // after the run; null when no external cgroup was used/configured.
        const peakPath = o.cgroupPeakFile
          ? o.cgroupPeakFile.replace('{case}', cname).replace('{ram}', ram)
          : '';
        if (peakPath && fs.existsSync(peakPath)) fs.rmSync(peakPath, { force: true });
        const started = Date.now();
        const r = run(cmd[0], cmd.slice(1), env,
          (c.decisionOnly ? (o.gcDecisionTimeout + 120) * 1000 : 900_000));
        const wallParsed = (r.stdout || '') + (r.stderr || '');
        const wall = /WALL=(\d+(?:\.\d+)?)/.exec(wallParsed);
        const rss = /RSSKB=(\d+)/.exec(wallParsed);
        const cgroupPeakBytes = peakPath && fs.existsSync(peakPath)
          ? Number(fs.readFileSync(peakPath, 'utf8').trim()) : null;
        const pagedLines = wallParsed.split('\n').filter((l) => l.includes('[zks-paged] tag='));
        // Counters are cumulative across telemetry lines; take the maximum.
        const maxToken = (re) => pagedLines.reduce((m, l) => Math.max(m, Number(re.exec(l)?.[1] ?? 0)), 0);
        const bytesRead = maxToken(/bytes_read=(\d+)/);
        const bytesWritten = maxToken(/bytes_written=(\d+)/);
        const activeLogical = maxToken(/active_logical_bytes=(\d+)/);
        const imageId = /^image_id: ([0-9a-f]+)/m.exec(wallParsed)?.[1] ?? null;
        const gotT = Number(/^T: (\d+)/m.exec(wallParsed)?.[1] ?? NaN);
        const oom = r.status === 137 || /out of memory|Cannot allocate memory|Killed process/i.test(wallParsed);
        const timedOut = r.error?.code === 'ETIMEDOUT' || /host run timed out/i.test(wallParsed);
        const cleanRefusal = /out-of-model host failure/i.test(wallParsed);
        let outcome = 'error';
        if (r.status === 0 && fs.existsSync(proof)) outcome = 'proof';
        else if (timedOut) outcome = 'timeout';
        else if (oom) outcome = 'oom';
        else if (cleanRefusal) outcome = 'clean_refusal';
        const entry = {
          case: cname, arm, ram, scratch: scratchArg, command: commandLine,
          env: { ZKS_PAGED_STATS: '1', ...env },
          cgroup_prefix: o.cgroupPrefix || null,
          outcome,
          status: r.status,
          wall: wall ? Number(wall[1]) : (Date.now() - started) / 1000,
          rss_kb: rss ? Number(rss[1]) : null,
          cgroup_peak_bytes: cgroupPeakBytes,
          io_bytes_read: Number.isFinite(bytesRead) ? bytesRead : null,
          io_bytes_written: Number.isFinite(bytesWritten) ? bytesWritten : null,
          active_logical_bytes: Number.isFinite(activeLogical) ? activeLogical : null,
          proof_sha256: outcome === 'proof' ? sha256(proof) : null,
          proof_bytes: outcome === 'proof' ? fs.statSync(proof).size : null,
          image_id: imageId,
          padded_t: Number.isFinite(gotT) ? gotT : null,
          verify: null,
          scratch_leftovers: [...scratchLeftovers(scratch), ...scratchLeftovers(pagedScratch)],
          log_path: logPath,
        };
        fs.writeFileSync(logPath, `${commandLine}\n${env.ZKS_PAGED_TEST_DISABLE ? 'ZKS_PAGED_TEST_DISABLE=1\n' : ''}${env.ZKS_HOSTMEM_LEGACY_POOL ? 'ZKS_HOSTMEM_LEGACY_POOL=1\n' : ''}\n${wallParsed}`);
        if (outcome === 'proof') {
          const vr = run(o.zks, ['verify', '--vk', vk, '--instance', inst, '--proof', proof]);
          entry.verify = (vr.status === 0 && /OK/.test(vr.stdout + vr.stderr)) ? 'OK' : 'FAIL';
          check(entry.verify === 'OK', `${label}: zks verify ${entry.verify}`);
          if (c.pinned) {
            check(entry.proof_sha256 === c.pinned, `${label}: pinned proof hash mismatch`);
          }
        }
        check(entry.scratch_leftovers.length === 0, `${label}: scratch dir not empty`);
        if (!c.decisionOnly) {
          check(outcome === 'proof', `${label}: expected proof (no OOM/clean refusal), got ${outcome} status=${r.status}`);
          check(entry.image_id !== null, `${label}: missing image_id`);
          if (c.log2_t !== null) {
            check(entry.padded_t === (1 << c.log2_t),
              `${label}: padded T ${entry.padded_t} != ${1 << c.log2_t}`);
          }
        }
        if (arm === 'option-c' && outcome === 'proof' && !c.decisionOnly) {
          const ramMib = Number(ram.replace('m', ''));
          const rssMib = entry.rss_kb / 1024;
          check(rssMib <= ramMib + o.allowanceMib,
            `${label}: peak RSS ${rssMib.toFixed(1)} MiB > ram ${ramMib} + ${o.allowanceMib} MiB allowance`);
          if (entry.cgroup_peak_bytes !== null) {
            check(entry.cgroup_peak_bytes <= (ramMib + o.allowanceMib) * MIB,
              `${label}: cgroup peak ${entry.cgroup_peak_bytes} > allowance`);
          }
        }
        if (c.decisionOnly) {
          console.log(`DECISION ${label}: outcome=${outcome} wall=${entry.wall.toFixed(2)}s rss_kb=${entry.rss_kb} verify=${entry.verify}`);
        }
        result.runs.push(entry);
        console.log(`RUN ${label}: outcome=${outcome} wall=${entry.wall.toFixed(2)}s rss=${entry.rss_kb ? (entry.rss_kb / 1024).toFixed(1) + ' MiB' : 'n/a'} proof=${entry.proof_sha256 ? entry.proof_sha256.slice(0, 16) : '-'} verify=${entry.verify} scratch=${entry.scratch_leftovers.length}`);
      }
    }

    // Same-box proof equality across arms within this case.
    const hashes = [...new Set(result.runs.filter((r) => r.case === cname && r.outcome === 'proof').map((r) => r.proof_sha256))];
    check(hashes.length <= 1, `${cname}: proof hash differs across arms: ${hashes.join(', ')}`);
    // Option C wall <= ~2x reference (prefer in-memory, else mmap-cgroup).
    if (!c.decisionOnly) {
      const ref = result.runs.find((r) => r.case === cname && r.arm === 'inmem' && r.outcome === 'proof')
        || result.runs.find((r) => r.case === cname && r.arm === 'mmap-cgroup' && r.outcome === 'proof');
      for (const run of result.runs.filter((r) => r.case === cname && r.arm === 'option-c' && r.outcome === 'proof')) {
        if (ref) check(run.wall <= o.wallRatio * ref.wall,
          `${cname}/${run.ram}: Option C wall ${run.wall.toFixed(2)}s > ${o.wallRatio}x ${ref.arm} ${ref.wall.toFixed(2)}s`);
      }
    }
  }

  result.summary = {
    runs: result.runs.length,
    checks: result.checks.length,
    failures: result.checks.filter((c) => !c.ok).length,
    proofs: result.runs.filter((r) => r.outcome === 'proof').length,
    decision_outcomes: result.runs.filter((r) => r.case === 'gc-decision')
      .map((r) => ({ arm: r.arm, ram: r.ram, outcome: r.outcome, wall: r.wall, rss_kb: r.rss_kb })),
    wasm_sha256: tc.wasm_sha256,
  };
  fs.mkdirSync(path.dirname(o.json), { recursive: true });
  fs.writeFileSync(o.json, JSON.stringify(result, null, 2) + '\n');
  console.log('\n=== F-48e.5 A/B SUMMARY ===');
  for (const r of result.runs) {
    console.log(`${r.case.padEnd(12)} ${r.arm.padEnd(12)} ${String(r.ram).padEnd(5)} ${r.outcome.padEnd(13)} wall=${r.wall.toFixed(2)}s rss=${r.rss_kb ? (r.rss_kb / 1024).toFixed(1) + ' MiB' : '-'} io=${r.io_bytes_read !== null ? ((r.io_bytes_read + (r.io_bytes_written || 0)) / (1024 * MIB)).toFixed(1) + ' GiB' : '-'} proof=${r.proof_sha256 ? r.proof_sha256.slice(0, 16) : '-'} verify=${r.verify} image_id=${r.image_id ? r.image_id.slice(0, 16) : '-'}`);
  }
  console.log(`checks=${result.summary.checks} failures=${result.summary.failures} json=${o.json}`);
  if (result.summary.failures > 0) process.exit(1);
  console.log('F48E5 AB PASS (box results are only valid when run on the 8 GB box)');
}

main();
