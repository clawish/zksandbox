#!/usr/bin/env node
// F-49d corpus runner:
//   * verify-seal vectors: native host verifier, pinned verifier.wasm and the
//     zkvm-backend receipt adapter must agree on accept/reject and rule id
//     (backend OUT-OF-MODEL for late proof-byte corruption is the adapter's
//     documented non-boundary proof-failure class, still a reject agreement).
//   * boundary vectors: dispatched by compiler/crates/zkvm-backend/examples/
//     f49d_boundary.rs to the production component enforcing each IO-B rule.
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { instantiateVerifier } from '../../verifier/verifier.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const REPO = path.resolve(HERE, '../..');
const CORPUS = path.join(REPO, 'verifier/fixtures/f49d/corpus.json');
const WASM = path.join(REPO, 'verifier/verifier.wasm');
const HOST_BIN = path.join(REPO, 'verifier/target/debug/host-verify');
const BACKEND_BIN = path.join(REPO, 'compiler/target/debug/examples/verify_receipt');
const BOUNDARY_BIN = path.join(REPO, 'compiler/target/release/examples/f49d_boundary');

function decodeInputs(vector, blobs) {
  const out = {};
  for (const [k, hash] of Object.entries(vector.inputs)) {
    const b64 = blobs[hash];
    if (!b64) throw new Error(`missing blob ${hash} for ${vector.id}.${k}`);
    out[k] = Buffer.from(b64, 'base64');
  }
  return out;
}

function runBin(bin, inputs, tmp) {
  const names = ['manifest.json', 'receipt.json', 'artifact.bin', 'output.bin', 'region.bin'];
  const keys = ['manifest', 'receipt', 'artifact', 'output', 'region'];
  const paths = names.map((n) => path.join(tmp, n));
  for (let i = 0; i < keys.length; i++) fs.writeFileSync(paths[i], inputs[keys[i]]);
  const r = spawnSync(bin, paths, { encoding: 'utf8', maxBuffer: 16 << 20 });
  if (r.error) throw new Error(`spawn ${bin}: ${r.error}`);
  const line = (r.stdout || '').trim().split('\n')[0] || '';
  if (!line) throw new Error(`no output from ${bin}: ${r.stderr || ''}`);
  return line;
}

function backendCode(line) {
  if (line === 'OK') return 'OK';
  if (line.startsWith('REJECT BACKEND ')) return line.slice('REJECT BACKEND '.length);
  if (line.startsWith('REJECT ')) return line.slice('REJECT '.length);
  return line;
}

async function main() {
  for (const [cmd, args, cwd] of [
    ['cargo', ['build', '--quiet', '--locked', '-p', 'zkvm-backend', '--example', 'verify_receipt'], path.join(REPO, 'compiler')],
    ['cargo', ['build', '--quiet', '--locked', '--manifest-path', path.join(REPO, 'verifier/Cargo.toml'), '--bin', 'host-verify'], REPO],
  ]) {
    const b = spawnSync(cmd, args, { cwd, encoding: 'utf8', timeout: 300000 });
    if (b.status !== 0) throw new Error(`build failed: ${cmd} ${args.join(' ')}: ${b.stderr || b.stdout}`);
  }
  const corpus = JSON.parse(fs.readFileSync(CORPUS, 'utf8'));
  const wasm = await instantiateVerifier(new Uint8Array(fs.readFileSync(WASM)));
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'f49d-matrix-'));
  const rows = [];
  let failures = 0;
  try {
    for (const v of corpus.vectors) {
      if (v.surface !== 'verify-seal') throw new Error(`unknown surface ${v.surface}`);
      const inputs = decodeInputs(v, corpus.blobs);
      const wr = wasm.verify(inputs);
      const wr2 = wasm.verify(inputs);
      const host = runBin(HOST_BIN, inputs, tmp);
      const backend = backendCode(runBin(BACKEND_BIN, inputs, tmp));
      const backendAgree = v.expect === 'OK'
        ? backend === 'OK'
        : backend !== 'OK' && (backend === v.expect || backend === 'OUT-OF-MODEL');
      const ok = wr.code === v.expect && wr2.code === v.expect && host === v.expect && backendAgree;
      if (!ok) failures++;
      rows.push({ id: v.id, expect: v.expect, wasm: wr.code, host, backend, ok });
    }
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
  for (const r of rows) {
    const mark = r.ok ? 'PASS' : 'FAIL';
    console.log(`${mark} ${r.id.padEnd(34)} expect=${r.expect.padEnd(9)} wasm=${r.wasm.padEnd(9)} host=${r.host.padEnd(9)} backend=${r.backend}`);
  }
  console.log(`F-49d verify-seal matrix: ${rows.length - failures}/${rows.length} agree`);

  const b = spawnSync(BOUNDARY_BIN, [CORPUS], {
    cwd: REPO, encoding: 'utf8', maxBuffer: 16 << 20,
    env: { ...process.env, ZKS: process.env.ZKS || path.join(REPO, 'engine/target/release/zks') },
  });
  if (b.status !== 0) {
    console.error(b.stdout || '', b.stderr || '');
    throw new Error('F-49d boundary evaluator failed');
  }
  const blines = (b.stdout || '').trim().split('\n');
  for (const line of blines) console.log(line);
  if (failures) process.exit(1);
}

main().catch((e) => { console.error(e); process.exit(1); });
