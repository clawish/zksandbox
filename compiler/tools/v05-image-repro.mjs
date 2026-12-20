#!/usr/bin/env node
// V-05b — clean independent rebuild reproducibility for images/js-v1-a20.
// Rebuilds the current low-A A=20 image twice (repo path + separate fresh
// CARGO_TARGET_DIR, and a clean `git archive HEAD` checkout + fresh target dir)
// and compares manifest/image_id/vk/ELF/artifact bytes and V-01/README hashes.

import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import crypto from 'node:crypto';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const REPO = path.resolve(HERE, '../..');
const IMG = path.join(REPO, 'images/js-v1-a20');
const ZKS = process.env.ZKS || path.join(REPO, 'backend/target/release/zks');

function sha384(buf) { return crypto.createHash('sha384').update(buf).digest('hex'); }
function fail(msg) { console.error(`V05B FAIL ${msg}`); process.exit(1); }
function run(cmd, args, opts = {}) {
  const r = spawnSync(cmd, args, { encoding: 'utf8', maxBuffer: 64 << 20, ...opts });
  if (r.error) fail(`${cmd} ${args.join(' ')}: ${r.error.message}`);
  if (r.status !== 0) fail(`${cmd} ${args.join(' ')} exited ${r.status}\n${r.stdout}\n${r.stderr}`);
  return r;
}
function readJson(p) { return JSON.parse(fs.readFileSync(p, 'utf8')); }
function eqBytes(label, a, b) {
  if (!Buffer.from(a).equals(Buffer.from(b))) fail(`${label} differs`);
}

if (!fs.existsSync(ZKS)) fail(`backend zks binary missing at ${ZKS} (build backend release zks first)`);
const manifestBytes = fs.readFileSync(path.join(IMG, 'manifest.json'));
const manifest = JSON.parse(manifestBytes.toString('utf8'));
const evidenceText = fs.readFileSync(path.join(REPO, 'spec/notes/v01-evidence.md'), 'utf8');
const m = /```json\n(\{[\s\S]*?\})\n```/.exec(evidenceText);
if (!m) fail('V-01 evidence JSON block missing');
const evidence = JSON.parse(m[1]);
const recomputedImageId = sha384(Buffer.concat([Buffer.from('zksandbox/image/v1\0', 'latin1'), manifestBytes]));
if (recomputedImageId !== evidence.image_id) fail(`current manifest image_id ${recomputedImageId} stale vs V-01 evidence ${evidence.image_id}`);
if (manifest.backend.ram_log_words !== 20 || manifest.backend.pcs !== 'ligerito' ||
    manifest.backend.pcs_profile !== 'provable-120' || manifest.backend.hash_profile !== 'sha384') {
  fail('manifest is not the pinned A=20 ligerito/provable-120/sha384 profile');
}
const readme = fs.readFileSync(path.join(IMG, 'README.md'), 'utf8');
for (const [label, needle] of [
  ['README image_id', recomputedImageId],
  ['README artifact_hash', evidence.artifact_hash],
  ['README compiler_image', evidence.compiler_image],
]) {
  if (!readme.includes(needle)) fail(`${label} stale/missing in images/js-v1-a20/README.md`);
}
const payloadLenMatch = /`payload_len = (\d+)`/.exec(readme);
if (!payloadLenMatch) fail('README payload_len missing');
const readmePayloadLen = Number(payloadLenMatch[1]);

const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'zkvm-v05b-'));
try {
  // Build A: current repo path, fresh target dir.
  const outA = path.join(tmp, 'buildA');
  const targetA = path.join(tmp, 'targetA');
  run('bash', [path.join(IMG, 'build.sh'), outA], {
    cwd: REPO,
    env: { ...process.env, CARGO_TARGET_DIR: targetA, ZKS },
    timeout: 300000,
  });
  // Build B: clean archive checkout at a different path + fresh target dir.
  const checkout2 = path.join(tmp, 'checkout2');
  fs.mkdirSync(checkout2, { recursive: true });
  const arch = spawnSync('git', ['-C', REPO, 'archive', 'HEAD'], { maxBuffer: 256 << 20 });
  if (arch.status !== 0) fail(`git archive failed: ${arch.stderr}`);
  const tar = spawnSync('tar', ['-x', '-C', checkout2], { input: arch.stdout, maxBuffer: 64 << 20 });
  if (tar.status !== 0) fail(`tar extract failed: ${tar.stderr}`);
  // Pinned parser dependency is installed via npm ci in CI; reuse the already
  // installed pinned node_modules for the isolated source checkout.
  const parserNm = path.join(REPO, 'compiler/tools/parser/node_modules');
  if (!fs.existsSync(parserNm)) fail('compiler/tools/parser/node_modules missing (run npm ci)');
  fs.cpSync(parserNm, path.join(checkout2, 'compiler/tools/parser/node_modules'), { recursive: true });
  const outB = path.join(tmp, 'buildB');
  const targetB = path.join(tmp, 'targetB');
  run('bash', [path.join(checkout2, 'images/js-v1-a20/build.sh'), outB], {
    cwd: checkout2,
    env: { ...process.env, CARGO_TARGET_DIR: targetB, ZKS },
    timeout: 300000,
  });
  // Compare every deterministic rebuild artifact byte-for-byte.
  const files = ['hello.wasm', 'hello.s', 'runtime.elf', 'vk.bin', 'vk.hex', 'image_id.txt', 'artifact.bin', 'region.bin', 'meta.json', 'hashes.json'];
  for (const f of files) {
    const a = fs.readFileSync(path.join(outA, f));
    const b = fs.readFileSync(path.join(outB, f));
    eqBytes(`buildA vs buildB ${f}`, a, b);
  }
  const hashes = readJson(path.join(outA, 'hashes.json'));
  const meta = readJson(path.join(outA, 'meta.json'));
  if (fs.readFileSync(path.join(outA, 'image_id.txt'), 'utf8').trim() !== recomputedImageId) fail('build image_id mismatch vs tracked manifest');
  if (hashes.image_id !== evidence.image_id || meta.image_id !== evidence.image_id) fail('build image_id stale vs V-01 evidence');
  if (hashes.artifact_hash !== evidence.artifact_hash) fail(`build artifact_hash ${hashes.artifact_hash} stale vs V-01 evidence ${evidence.artifact_hash}`);
  if (hashes.compiler_image !== evidence.compiler_image) fail(`build compiler_image ${hashes.compiler_image} stale vs V-01 evidence ${evidence.compiler_image}`);
  if (hashes.payload_len !== readmePayloadLen) fail(`build payload_len ${hashes.payload_len} stale vs README ${readmePayloadLen}`);
  if (!readme.includes(hashes.payload_sha384)) fail('README payload_sha384 stale/missing');
  if (hashes.payload_sha384 !== sha384(fs.readFileSync(path.join(outA, 'runtime.elf')))) fail('payload_sha384 != sha384(runtime.elf)');
  const vkHex = fs.readFileSync(path.join(outA, 'vk.bin')).toString('hex');
  if (vkHex !== manifest.backend.verifying_key) fail('manifest verifying_key differs from rebuilt vk.bin');
  const artifactHashRe = sha384(Buffer.concat([Buffer.from('zksandbox/artifact/v1\0', 'latin1'), fs.readFileSync(path.join(outA, 'artifact.bin'))]));
  if (artifactHashRe !== hashes.artifact_hash) fail('artifact_hash recomputation mismatch');
  const elfHash = sha384(fs.readFileSync(path.join(outA, 'runtime.elf')));
  const vkHash = sha384(fs.readFileSync(path.join(outA, 'vk.bin')));
  const artifactHash = hashes.artifact_hash;
  console.log(`V05B PASS builds=2 clean_checkout=true image_id=${recomputedImageId} artifact_hash=${artifactHash} compiler_image=${hashes.compiler_image} payload_len=${hashes.payload_len} payload_sha384=${hashes.payload_sha384} elf_sha384=${elfHash} vk_sha384=${vkHash}`);
} finally {
  fs.rmSync(tmp, { recursive: true, force: true });
}
