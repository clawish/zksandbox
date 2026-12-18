#!/usr/bin/env node
// F-08 Node harness: runs the shared real + synthetic + VR-B1..B8 cases against
// the same verifier.wasm used by the browser harness.
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { instantiateVerifier } from './verifier.mjs';
import { buildCases, REQUIRED_VR } from './test-cases.mjs';

const __dirname = path.dirname(fileURLToPath(import.meta.url));

export function loadFixture(root, name) {
  const dir = path.join(root, 'fixtures', name);
  return {
    manifest: new Uint8Array(fs.readFileSync(path.join(dir, 'manifest.json'))),
    receipt: new Uint8Array(fs.readFileSync(path.join(dir, 'receipt.json'))),
    artifact: new Uint8Array(fs.readFileSync(path.join(dir, 'artifact.bin'))),
    output: new Uint8Array(fs.readFileSync(path.join(dir, 'output.bin'))),
    region: new Uint8Array(fs.readFileSync(path.join(dir, 'region.bin'))),
  };
}

export async function runHarness(wasmPath, fixturesRoot, label) {
  const wasm = fs.readFileSync(wasmPath);
  const verifier = await instantiateVerifier(new Uint8Array(wasm));
  const ok = loadFixture(fixturesRoot, 'ok');
  const fault = loadFixture(fixturesRoot, 'internal_fault');
  const cases = buildCases(ok, fault);
  let failed = 0;
  const seen = new Set();
  for (const c of cases) {
    const r = verifier.verify(c.inputs);
    if (c.expected !== 'OK') seen.add(c.expected);
    if (r.code !== c.expected) {
      failed++;
      console.log(`FAIL [${label}] ${c.name}: expected=${c.expected} got=${r.code} message=${r.message}`);
    } else {
      console.log(`ok   [${label}] ${c.name} -> ${r.code}`);
    }
  }
  for (const code of REQUIRED_VR) {
    if (!seen.has(code)) {
      failed++;
      console.log(`FAIL [${label}] VR matrix missing ${code}`);
    }
  }
  const total = cases.length;
  if (failed) {
    console.log(`RESULT [${label}]: FAIL (${total - failed}/${total})`);
    process.exitCode = 1;
  } else {
    console.log(`RESULT [${label}]: PASS (${total}/${total}, all VR-B1..B8 covered)`);
  }
  return { total, failed };
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const wasm = process.argv[2] ? path.resolve(process.argv[2]) : path.join(__dirname, 'verifier.wasm');
  await runHarness(wasm, __dirname, 'node');
}
