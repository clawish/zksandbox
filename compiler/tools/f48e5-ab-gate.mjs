#!/usr/bin/env node
// F-48e.5 — same-box A/B harness for the 8 GB box (run by Arche).
//
// Owner ruling (2026-12-29): the new project does not maintain legacy code.
// The F-40 mmap+cgroup reference and its ZKS_HOSTMEM_LEGACY_POOL /
// MAP_SHARED scratch spill path are retired; historical numbers stay in
// spec/notes only. Arms on the same box, same compiled bundles, toolchain:
//   inmem       in-memory reference: --zks-inmem (test-policy-switch build)
//               with ZKS_PAGED_TEST_DISABLE=1. Pool for ct/batch is
//               --ram 1g --scratch 2g; gc-pressure uses its own larger
//               reference pool (--gc-pressure-ram 5g / --gc-pressure-scratch 10g).
//               Gate verifies no [zks-paged] table telemetry is emitted.
//   option-c    Option C no-cgroup paged path: --zks (plain release build)
//               --ram 256/448/512m --scratch 2g for ct/batch/gc-pressure.
//
// Cases: ct (T=2^18), batch (T=2^20), gc-pressure (real gc image pressure
// vector, T=2^23; its large reference pool makes the in-memory arm runnable
// while Option C at 256/448/512m + 2g clean-refuses honestly), and
// gc-decision (default gc-script T=2^23 ~7.78 GB decision mode; defaults to
// --ram 512m --scratch 10g so admission actually attempts the hard-cap run,
// and records proof / clean refusal / OOM / timeout for owner ruling).
//
// Early preflight proves CT/batch on --zks at --ram 256m, records image_id +
// verifier.wasm hash, and fails with a clear "box image does not reproduce
// pinned CT/batch hash (F-05b)" diagnostic before running the A/B arms.
//
// Emits JSON (--json) plus a readable summary. Asserts proof bytes are
// identical across arms within a case, CT/batch pinned hashes unchanged,
// `zks verify OK`, no unexpected harness errors, bounded scratch dirs,
// and Option C peak RSS <= ram + documented fixed allowance on proofs.
// Wall time and wall ratios are printed for information only: owner ruling
// 2026-12-30 gives F-48e.5 NO wall-time acceptance limit (optimization is
// deferred to F-56/F-57). Proof runs are unbounded by default; pass
// --run-timeout <seconds> only for an explicit safety cap.
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import crypto from 'node:crypto';
import { spawnSync } from 'node:child_process';
import { REPO_ROOT } from './vector-loader.mjs';

const TIME = '/usr/bin/time';
const MIB = 1 << 20;
const PINNED = {
  ct: '0e70358d43a15e77786b6b6a8e209e89bd5de8c46c8ac616922ed134fcbe9985',
  batch: '6dab38600420dd16766d9eb59fce3f5ccd91aacd24b81f0da3fbb998844f38ea',
};
// Recorded on the VPS where the pinned CT/batch hashes were measured (F-05b).
const VPS_PINNED_IMAGE_ID = '13472f0ce0813348';
const VPS_VERIFIER_WASM = '3e1f19c39e9ac46a062717cf55c58edb242bca53670e86077a32f18b0ebb54a3';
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
    recordOutcomes: true,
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
    gcPressureDir: '',
    gcPressureRam: '5g',
    gcPressureScratch: '10g',
    gcDecisionDir: '',
    gcDecisionRam: '512m',
    gcDecisionScratch: '10g',
    runTimeout: 0,
    scratchDir: '',
    allowanceMib: 32,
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
    else if (k === '--gc-pressure-dir') { o.gcPressureDir = path.resolve(v); i++; }
    else if (k === '--gc-pressure-ram') { o.gcPressureRam = v; i++; }
    else if (k === '--gc-pressure-scratch') { o.gcPressureScratch = v; i++; }
    else if (k === '--gc-decision-dir') { o.gcDecisionDir = path.resolve(v); i++; }
    else if (k === '--gc-decision-ram') { o.gcDecisionRam = v; i++; }
    else if (k === '--gc-decision-scratch') { o.gcDecisionScratch = v; i++; }
    else if (k === '--run-timeout') {
      o.runTimeout = Number(v); i++;
      if (!Number.isFinite(o.runTimeout) || o.runTimeout < 0) throw new Error(`invalid --run-timeout: ${v}`);
    }
    else if (k === '--scratch-dir') { o.scratchDir = path.resolve(v); i++; }
    else if (k === '--allowance-mib') { o.allowanceMib = Number(v); i++; }
    else if (k === '--ct-bundle') { o.ctBundle = path.resolve(v); i++; }
    else if (k === '--batch-bundle') { o.batchBundle = path.resolve(v); i++; }
    else if (k === '--json') { o.json = path.resolve(v); i++; }
    else throw new Error(`unknown option: ${k}`);
  }
  // Never fall back to --zks for --zks-inmem: only a test-policy-switch build
  // honors ZKS_PAGED_TEST_DISABLE, and the plain release build does not.
  o.json = o.json || path.join(o.outDir, 'f48e5-ab.json');
  return o;
}

const RUNBOOK = `F-48e.5 8 GB-BOX RUNBOOK (Arche; run on the box, not on VPS)
=============================================================
0. Identity + toolchain (before any proof):
   uname -a; free -h; nproc; rustc --version; cargo --version; node --version;
   clang-20 --version 2>/dev/null || clang --version;
   bash images/check-toolchain.sh
   git -C . rev-parse HEAD
   sha256sum verifier/verifier.wasm   # expect 3e1f19c39e9ac46a062717cf55c58edb242bca53670e86077a32f18b0ebb54a3

1. Build the two binaries into SEPARATE CARGO_TARGET_DIRs (same box, same
   toolchain). A plain build and --features test-policy-switch both write
   engine/target/release/zks, so one target dir would silently clobber the
   other and the switch-enabled binary would be tested as Option C:
   (cd engine && CARGO_TARGET_DIR="$PWD/target/f48e5-plain" \\
     cargo build --offline --release -p zks)
   (cd engine && CARGO_TARGET_DIR="$PWD/target/f48e5-switch" \\
     cargo build --offline --release -p zks --features test-policy-switch)
   ZKS=engine/target/f48e5-plain/release/zks          # Option C, switch compiled out
   ZKS_INMEM=engine/target/f48e5-switch/release/zks   # inmem reference, switch compiled in
   Quick check (after step 3 bundle compile) that ZKS_INMEM honors
   ZKS_PAGED_TEST_DISABLE (no [zks-paged] lines):
   ZKS_PAGED_STATS=1 ZKS_PAGED_TEST_DISABLE=1 "$ZKS_INMEM" prove \\
     /tmp/f48e5-ct.zks --input-file examples/credit-transfer/input.json \\
     --out /tmp/f48e5-inmem-check.proof --ram 1g --scratch 2g 2>&1 | grep '\\[zks-paged\\]'
   (expected: no output; the gate also enforces this on the inmem arm.)

2. Build gc image artifacts (real gc profile, A=24):
   bash images/js-v1-gc/build.sh /tmp/f48e5-gc-decision
   ZKVM_SCRIPT=vectors/extensions/gc/gc-default-image-pressure/script.js \\
     bash images/js-v1-gc/build.sh /tmp/f48e5-gc-pressure

3. Image/record pin (F-05b): the gate preflights CT/batch pinned hashes
   (0e70358d... / 6dab3860...) and records image_id + verifier.wasm hash.
   If the box custom image (00272503... after the F-16 GC commit) does not
   reproduce them, copy VPS-built bundles and pass --ct-bundle/--batch-bundle,
   or reproduce the official js-v1 image with the pinned toolchain
   (OFFICIAL_IMAGE_BUILD=1 / bash images/check-toolchain.sh):
   # on VPS:
   engine/target/release/zks compile examples/credit-transfer/script.js -o /tmp/f48e5-ct.zks
   engine/target/release/zks compile examples/credit-transfer-batch/script.js -o /tmp/f48e5-batch.zks
   # copy both .zks files to the box and pass --ct-bundle / --batch-bundle below.

4. Disk free space for the gc cases (no legacy pool / cgroup wrapper needed):
   The retired F-40 mmap+cgroup reference is not used; there is no cgroup
   helper script and no --cgroup-prefix/--cgroup-peak-file options. Peak RSS
   is captured by /usr/bin/time. If an external hard cap is still desired for
   an exploratory run, wrap the gate itself in e.g.
   "sudo systemd-run --scope -p MemoryMax=8G -- node ..."; this does not
   change any arm definition or proof bytes.
   gc-pressure T=2^23 clean-refuses at 1g/2g, so its in-memory reference uses
   --gc-pressure-ram 5g --gc-pressure-scratch 10g by default (box needs
   >= 10 GiB free on the real disk scratch_dir). gc-decision defaults to
   --gc-decision-ram 512m --gc-decision-scratch 10g so logical paged scratch
   (~8.8 GiB at T=2^23) passes admission and actually attempts the hard-cap
   run; proof / clean_refusal / OOM / timeout is recorded as the decision
   outcome (timeout only if --run-timeout is explicitly set). Override
   --scratch-dir to a real disk with >= 10 GiB free.

5. Run the full A/B:
   node compiler/tools/f48e5-ab-gate.mjs \\
     --zks "$ZKS" --zks-inmem "$ZKS_INMEM" \\
     --ct-bundle /tmp/f48e5-ct.zks --batch-bundle /tmp/f48e5-batch.zks \\
     --gc-pressure-dir /tmp/f48e5-gc-pressure \\
     --gc-decision-dir /tmp/f48e5-gc-decision \\
     --out-dir /tmp/f48e5-ab --json /tmp/f48e5-ab/f48e5-ab.json

6. VPS smoke (one quick case, no box claims):
   node compiler/tools/f48e5-ab-gate.mjs --case smoke --arm option-c \\
     --zks /path/to/plain/zks --out-dir /tmp/f48e5-smoke

Notes:
- inmem arm uses --zks-inmem with ZKS_PAGED_TEST_DISABLE=1 (test-policy-switch
  build); no [zks-paged] table telemetry is expected. ct/batch use --ram 1g
  --scratch 2g; gc-pressure uses --ram 5g --scratch 10g (overridable).
- option-c arms use the plain (switch-free) --zks binary with
  --ram 256m|448m|512m --scratch 2g without any cgroup.
- gc-pressure reports both the large-pool in-memory reference and Option C
  outcomes honestly (Option C at 256/448/512m + 2g may clean-refuse).
- gc-decision records the measured T=2^23 outcome at --ram 512m
  --scratch 10g for owner ruling; it does not assert the hard cap.
- Owner ruling (2026-12-30): F-48e.5 has NO wall-time acceptance limit.
  Acceptance is the memory cap (Option C peak RSS <= ram + allowance) plus
  byte-identical proofs and verify OK; wall time and ratios are printed for
  information only (optimization deferred to F-56/F-57). Proof runs are
  unbounded by default so a slow Option C proof finishes; pass
  --run-timeout <seconds> only if you explicitly want a safety cap.
`;

function fail(msg) { console.error(`F48E5 AB FAIL: ${msg}`); process.exit(1); }
function sha256(p) { return crypto.createHash('sha256').update(fs.readFileSync(p)).digest('hex'); }
function run(cmd, args, env = {}, timeoutMs = 0) {
  const opts = {
    cwd: REPO_ROOT, encoding: 'utf8', maxBuffer: 96 << 20,
    env: { ...process.env, ...env },
  };
  // Default 0 = unbounded: wait for slow proofs to finish instead of killing
  // them (F-48e.5 has no wall-time acceptance limit; --run-timeout is opt-in).
  if (timeoutMs > 0) opts.timeout = timeoutMs;
  return spawnSync(cmd, args, opts);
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

/// Early F-05b preflight: prove one pinned case on `--zks` at --ram 256m,
/// record image_id / padded T / verifier.wasm hash, and surface a clear
/// cross-host image/record diagnostic instead of a generic per-run mismatch.
function runPinnedPreflight(o, tc, cname, bundle, c) {
  const label = `preflight-${cname}`;
  const proof = path.join(o.outDir, `${label}.proof`);
  const inst = path.join(o.outDir, `${label}.inst`);
  const cfg = path.join(o.outDir, `${label}.config.toml`);
  const logPath = path.join(o.outDir, `${label}.out`);
  fs.writeFileSync(cfg, '[memory]\nram = "256m"\nscratch = "2g"\n');
  const cmd = [
    TIME, '-f', 'WALL=%e RSSKB=%M', o.zks, 'prove', bundle,
    '--input-file', c.input, '--out', proof, '--instance', inst,
    '--config', cfg, '--ram', '256m', '--scratch', '2g',
  ];
  const r = run(cmd[0], cmd.slice(1), { ZKS_PAGED_STATS: '1' }, o.runTimeout * 1000);
  const out = `${r.stdout || ''}\n${r.stderr || ''}`;
  fs.writeFileSync(logPath, `${cmd.join(' ')}\n\n${out}`);
  const imageId = /^image_id: ([0-9a-f]+)/m.exec(out)?.[1] ?? null;
  const gotT = Number(/^T: (\d+)/m.exec(out)?.[1] ?? NaN);
  const actual = r.status === 0 && fs.existsSync(proof) ? sha256(proof) : null;
  return {
    case: cname,
    expected: c.pinned,
    actual,
    match: actual === c.pinned,
    image_id: imageId,
    padded_t: Number.isFinite(gotT) ? gotT : null,
    padded_t_expected: 1 << c.log2_t,
    verifier_wasm_sha256: tc.wasm_sha256,
    status: r.status,
    log_path: logPath,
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
    wall_time_acceptance: 'none (informational only; owner ruling 2026-12-30)',
    wall_ratios: {},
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
  for (const cname of caseNames) if (!CASES[cname]) fail(`unknown case ${cname}`);
  const armNames = o.case === 'smoke' ? ['option-c']
    : o.arm === 'all' ? ['inmem', 'option-c']
      : o.arm === 'option-c256' ? ['option-c'] : [o.arm];
  const optionCRams = (o.case === 'smoke' || o.arm === 'option-c256') ? ['256m'] : ['256m', '448m', '512m'];

  // Arm prerequisite: never silently fall back to --zks for the switch build.
  if (armNames.includes('inmem') && !o.zksInmem) {
    fail('--zks-inmem is required for the inmem arm (test-policy-switch build; --zks never honors ZKS_PAGED_TEST_DISABLE)');
  }
  if (o.zksInmem && !fs.existsSync(o.zksInmem)) fail(`--zks-inmem binary missing: ${o.zksInmem}`);

  // Early F-05b image/record preflight on pinned CT/batch cases. Runs before
  // any A/B arm so a box custom image yields one clear diagnostic, not a pile
  // of generic per-run "pinned proof hash mismatch" lines.
  const preflight = {
    verifier_wasm_sha256: tc.wasm_sha256,
    vps_verifier_wasm_sha256: VPS_VERIFIER_WASM,
    image_id: null,
    vps_pinned_image_id: VPS_PINNED_IMAGE_ID,
    cases: {},
    bundles: {},
    diagnostic: null,
  };
  result.preflight = preflight;
  for (const cname of caseNames.filter((n) => CASES[n].pinned)) {
    const c = CASES[cname];
    const bundle = compileOrUse(c.script, cname, cname === 'ct' ? o.ctBundle : o.batchBundle);
    preflight.bundles[cname] = bundle;
    const pf = runPinnedPreflight(o, tc, cname, bundle, c);
    preflight.cases[cname] = pf;
    if (pf.image_id) preflight.image_id = pf.image_id;
    console.log(`PREFLIGHT ${cname}: image_id=${pf.image_id ?? '-'} verifier_wasm=${tc.wasm_sha256.slice(0, 16)} expected=${pf.expected.slice(0, 16)} actual=${pf.actual ? pf.actual.slice(0, 16) : '-'} match=${pf.match}`);
  }
  const pfMismatches = Object.entries(preflight.cases).filter(([, pf]) => !pf.match);
  if (pfMismatches.length > 0) {
    preflight.diagnostic = `box image does not reproduce pinned CT/batch hash (F-05b): image_id=${preflight.image_id ?? 'unknown'} (VPS pinned image_id=${VPS_PINNED_IMAGE_ID}), verifier.wasm=${tc.wasm_sha256} (VPS ${VPS_VERIFIER_WASM}); `
      + pfMismatches.map(([n, pf]) => `${n} expected ${pf.expected} got ${pf.actual ?? `no-proof(status=${pf.status})`}`).join('; ')
      + '. Known cross-host image/record gap: the box custom image (00272503... after F-16 GC commits; see spec/notes/p13-spartan-probe.md) differs from the VPS official js-v1 manifest/ELF. Fix on the VPS side: pass VPS-built bundles via --ct-bundle/--batch-bundle, or reproduce the official image with the pinned toolchain (OFFICIAL_IMAGE_BUILD=1 / images/check-toolchain.sh).';
    fs.writeFileSync(o.json, JSON.stringify(result, null, 2) + '\n');
    fail(preflight.diagnostic);
  }

  for (const cname of caseNames) {
    const c = CASES[cname];
    if (!c) fail(`unknown case ${cname}`);
    let proveArgs;
    let vk;
    if (cname === 'ct' || cname === 'batch') {
      const bundle = preflight.bundles[cname]
        || compileOrUse(c.script, cname, cname === 'ct' ? o.ctBundle : o.batchBundle);
      proveArgs = [bundle, '--input-file', c.input];
      // Always verify against the vk embedded in this exact bundle (the
      // checked-in examples/*.vk may belong to a different image profile).
      vk = extractBundleVk(bundle, path.join(o.outDir, `${cname}.vk.bin`));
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

    for (const arm of armNames) {
      if (c.decisionOnly && arm !== 'option-c') continue;
      const rams = arm === 'option-c'
        ? (c.decisionOnly ? [o.gcDecisionRam] : optionCRams)
        : (cname === 'gc-pressure' ? [o.gcPressureRam] : ['1g']);
      for (const ram of rams) {
        const label = `${cname}-${arm}-${ram}`;
        const proof = path.join(o.outDir, `${label}.proof`);
        const inst = path.join(o.outDir, `${label}.inst`);
        const logPath = path.join(o.outDir, `${label}.out`);
        const scratch = o.scratchDir || path.join(o.outDir, `scratch-${label}`);
        const pagedScratch = path.join(scratch, 'zks-paged');
        fs.mkdirSync(scratch, { recursive: true });
        const scratchArg = c.decisionOnly ? o.gcDecisionScratch
          : (arm === 'inmem' && cname === 'gc-pressure' ? o.gcPressureScratch : '2g');
        const cfgPath = path.join(o.outDir, `${label}.config.toml`);
        fs.writeFileSync(cfgPath, `[memory]\nram = "${ram}"\nscratch = "${scratchArg}"\nscratch_dir = "${scratch}"\n`);
        const env = { ZKS_PAGED_STATS: '1' };
        if (arm === 'inmem') env.ZKS_PAGED_TEST_DISABLE = '1';
        const argvProve = [
          'prove', ...proveArgs, '--out', proof, '--instance', inst,
          '--config', cfgPath, '--ram', ram, '--scratch', scratchArg,
        ];
        const bin = arm === 'inmem' ? o.zksInmem : o.zks;
        const cmd = [TIME, '-f', 'WALL=%e RSSKB=%M', bin, ...argvProve];
        const commandLine = [bin, ...argvProve].join(' ');
        const started = Date.now();
        const r = run(cmd[0], cmd.slice(1), env, o.runTimeout * 1000);
        const wallParsed = (r.stdout || '') + (r.stderr || '');
        const wall = /WALL=(\d+(?:\.\d+)?)/.exec(wallParsed);
        const rss = /RSSKB=(\d+)/.exec(wallParsed);
        const pagedLines = wallParsed.split('\n').filter((l) => l.includes('[zks-paged] tag='));
        const anyPagedTelemetry = pagedLines.length > 0 || wallParsed.includes('[zks-paged] mode=');
        if (arm === 'inmem' && anyPagedTelemetry) {
          fail(`${label}: ZKS_PAGED_TEST_DISABLE was not honored by --zks-inmem (${o.zksInmem}): unexpected [zks-paged] table telemetry; rebuild with --features test-policy-switch`);
        }
        // Counters are cumulative across telemetry lines; take the maximum.
        const maxToken = (re) => pagedLines.reduce((m, l) => Math.max(m, Number(re.exec(l)?.[1] ?? 0)), 0);
        const bytesRead = maxToken(/bytes_read=(\d+)/);
        const bytesWritten = maxToken(/bytes_written=(\d+)/);
        const activeLogical = maxToken(/active_logical_bytes=(\d+)/);
        const imageId = /^image_id: ([0-9a-f]+)/m.exec(wallParsed)?.[1] ?? null;
        const gotT = Number(/^T: (\d+)/m.exec(wallParsed)?.[1] ?? NaN);
        const oom = r.status === 137 || r.signal === 'SIGKILL'
          || /out of memory|Cannot allocate memory|Killed process|Command terminated by signal 9/i.test(wallParsed);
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
          outcome,
          status: r.status,
          wall: wall ? Number(wall[1]) : (Date.now() - started) / 1000,
          rss_kb: rss ? Number(rss[1]) : null,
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
        fs.writeFileSync(logPath, `${commandLine}\n${env.ZKS_PAGED_TEST_DISABLE ? 'ZKS_PAGED_TEST_DISABLE=1\n' : ''}\n${wallParsed}`);
        check(arm !== 'inmem' || !anyPagedTelemetry,
          `${label}: reference arm must emit no [zks-paged] table telemetry`);
        if (outcome === 'proof') {
          const vr = run(o.zks, ['verify', '--vk', vk, '--instance', inst, '--proof', proof]);
          entry.verify = (vr.status === 0 && /OK/.test(vr.stdout + vr.stderr)) ? 'OK' : 'FAIL';
          check(entry.verify === 'OK', `${label}: zks verify ${entry.verify}`);
          if (c.pinned) {
            check(entry.proof_sha256 === c.pinned,
              `${label}: pinned proof hash mismatch (F-05b; see preflight diagnostic)`);
          }
        }
        check(entry.scratch_leftovers.length === 0, `${label}: scratch dir not empty`);
        if (c.decisionOnly || c.recordOutcomes) {
          // gc-pressure / gc-decision outcomes are recorded honestly for the
          // owner ruling; unexpected harness errors still fail.
          check(['proof', 'clean_refusal', 'oom', 'timeout'].includes(outcome),
            `${label}: unexpected outcome ${outcome} status=${r.status}`);
          console.log(`${c.decisionOnly ? 'DECISION' : 'GC_OUTCOME'} ${label}: outcome=${outcome} wall=${entry.wall.toFixed(2)}s rss=${entry.rss_kb ? (entry.rss_kb / 1024).toFixed(1) + ' MiB' : 'n/a'} verify=${entry.verify}`);
        } else {
          check(outcome === 'proof', `${label}: expected proof (no OOM/clean refusal), got ${outcome} status=${r.status}`);
          if (outcome === 'proof') {
            check(entry.image_id !== null, `${label}: missing image_id`);
            if (c.log2_t !== null) {
              check(entry.padded_t === (1 << c.log2_t),
                `${label}: padded T ${entry.padded_t} != ${1 << c.log2_t}`);
            }
          }
        }
        if (arm === 'option-c' && outcome === 'proof' && !c.decisionOnly) {
          const ramMib = /^(\d+)m$/.exec(ram) ? Number(/^(\d+)m$/.exec(ram)[1]) : 0;
          if (ramMib > 0) {
            const rssMib = entry.rss_kb / 1024;
            check(rssMib <= ramMib + o.allowanceMib,
              `${label}: peak RSS ${rssMib.toFixed(1)} MiB > ram ${ramMib} + ${o.allowanceMib} MiB allowance`);
          }
        }
        result.runs.push(entry);
        console.log(`RUN ${label}: outcome=${outcome} wall=${entry.wall.toFixed(2)}s rss=${entry.rss_kb ? (entry.rss_kb / 1024).toFixed(1) + ' MiB' : 'n/a'} proof=${entry.proof_sha256 ? entry.proof_sha256.slice(0, 16) : '-'} verify=${entry.verify} scratch=${entry.scratch_leftovers.length}`);
      }
    }

    // Same-box proof equality across arms within this case.
    const hashes = [...new Set(result.runs.filter((r) => r.case === cname && r.outcome === 'proof').map((r) => r.proof_sha256))];
    check(hashes.length <= 1, `${cname}: proof hash differs across arms: ${hashes.join(', ')}`);
    // Wall time is informational only: owner ruling 2026-12-30 gives F-48e.5
    // NO wall-time acceptance limit (optimization deferred to F-56/F-57).
    // Compute Option C / in-memory ratios for reporting, never as a check.
    if (!c.decisionOnly) {
      const ref = result.runs.find((r) => r.case === cname && r.arm === 'inmem' && r.outcome === 'proof');
      const ratios = {};
      for (const run of result.runs.filter((r) => r.case === cname && r.arm === 'option-c' && r.outcome === 'proof')) {
        if (ref && ref.wall > 0) ratios[run.ram] = Number((run.wall / ref.wall).toFixed(3));
      }
      result.wall_ratios[cname] = ratios;
    }
  }

  result.summary = {
    runs: result.runs.length,
    checks: result.checks.length,
    failures: result.checks.filter((c) => !c.ok).length,
    proofs: result.runs.filter((r) => r.outcome === 'proof').length,
    gc_pressure_outcomes: result.runs.filter((r) => r.case === 'gc-pressure')
      .map((r) => ({ arm: r.arm, ram: r.ram, scratch: r.scratch, outcome: r.outcome, wall: r.wall, rss_kb: r.rss_kb })),
    decision_outcomes: result.runs.filter((r) => r.case === 'gc-decision')
      .map((r) => ({ arm: r.arm, ram: r.ram, scratch: r.scratch, outcome: r.outcome, wall: r.wall, rss_kb: r.rss_kb })),
    wall_ratios: result.wall_ratios,
    wall_time_acceptance: result.wall_time_acceptance,
    wasm_sha256: tc.wasm_sha256,
    preflight_image_id: preflight.image_id,
  };
  fs.mkdirSync(path.dirname(o.json), { recursive: true });
  fs.writeFileSync(o.json, JSON.stringify(result, null, 2) + '\n');
  console.log('\n=== F-48e.5 A/B SUMMARY ===');
  console.log(`preflight: image_id=${preflight.image_id ?? '-'} verifier_wasm=${tc.wasm_sha256.slice(0, 16)}`);
  for (const r of result.runs) {
    console.log(`${r.case.padEnd(12)} ${r.arm.padEnd(12)} ${String(r.ram).padEnd(5)} ${r.outcome.padEnd(13)} wall=${r.wall.toFixed(2)}s rss=${r.rss_kb ? (r.rss_kb / 1024).toFixed(1) + ' MiB' : '-'} io=${r.io_bytes_read !== null ? ((r.io_bytes_read + (r.io_bytes_written || 0)) / (1024 * MIB)).toFixed(1) + ' GiB' : '-'} proof=${r.proof_sha256 ? r.proof_sha256.slice(0, 16) : '-'} verify=${r.verify} image_id=${r.image_id ? r.image_id.slice(0, 16) : '-'}`);
  }
  for (const [cname, ratios] of Object.entries(result.wall_ratios)) {
    const parts = Object.entries(ratios).map(([ram, ratio]) => `${ram}=${ratio}x`);
    if (parts.length) console.log(`wall ratios (informational only, Option C / inmem): ${cname} ${parts.join(' ')}`);
  }
  console.log(`wall time: informational only (no acceptance limit; owner ruling 2026-12-30) run_timeout_s=${o.runTimeout || 'unbounded'}`);
  console.log(`checks=${result.summary.checks} failures=${result.summary.failures} json=${o.json}`);
  if (result.summary.failures > 0) process.exit(1);
  console.log('F48E5 AB PASS (box results are only valid when run on the 8 GB box)');
}

main();
