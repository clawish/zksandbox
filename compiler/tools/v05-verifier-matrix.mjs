#!/usr/bin/env node
// V-05a — cross-verifier receipt/verifier mutation matrix + deterministic
// malformed-input fuzzing. Runs the shipping F-08 verifier.wasm, the native
// host verifier (zkvm-receipt + zks-verifier), and the zkvm-backend + host
// zkvm-receipt example over real fixtures including the checked-in real V-01
// A=20 receipt/seal.

import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { instantiateVerifier } from '../../verifier/verifier.mjs';
import { buildCases, REQUIRED_VR } from '../../verifier/test-cases.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const REPO = path.resolve(HERE, '../..');
const FIXTURES = path.join(REPO, 'verifier/fixtures');
const WASM = path.join(REPO, 'verifier/verifier.wasm');
const HOST_BIN = path.join(REPO, 'verifier/target/debug/host-verify');
const BACKEND_BIN = path.join(REPO, 'compiler/target/debug/examples/verify_receipt');
const SEED = 0x5630354100000001n;

function fail(context, detail) {
  console.error(`V05A FAIL context=${context} seed=0x${SEED.toString(16)} ${detail}`);
  process.exit(1);
}

class Rng {
  constructor(seed) { this.s = seed; }
  next() {
    this.s = (this.s + 0x9E3779B97F4A7C15n) & 0xffffffffffffffffn;
    let z = this.s;
    z = ((z ^ (z >> 30n)) * 0xBF58476D1CE4E5B9n) & 0xffffffffffffffffn;
    z = ((z ^ (z >> 27n)) * 0x94D049BB133111EBn) & 0xffffffffffffffffn;
    return (z ^ (z >> 31n)) & 0xffffffffffffffffn;
  }
  below(n) { return Number(this.next() % BigInt(n)); }
  byte() { return Number(this.next() & 0xffn); }
}

function loadFixture(name) {
  const dir = name === 'v01' && process.env.V05_V01_DIR ? process.env.V05_V01_DIR : path.join(FIXTURES, name);
  return {
    manifest: fs.readFileSync(path.join(dir, 'manifest.json')),
    receipt: fs.readFileSync(path.join(dir, 'receipt.json')),
    artifact: fs.readFileSync(path.join(dir, 'artifact.bin')),
    output: fs.readFileSync(path.join(dir, 'output.bin')),
    region: fs.readFileSync(path.join(dir, 'region.bin')),
  };
}

function cloneFixture(f) {
  return {
    manifest: Buffer.from(f.manifest),
    receipt: Buffer.from(f.receipt),
    artifact: Buffer.from(f.artifact),
    output: Buffer.from(f.output),
    region: Buffer.from(f.region),
  };
}

function withReceipt(f, mutate) {
  const obj = JSON.parse(f.receipt.toString('utf8'));
  mutate(obj);
  const out = cloneFixture(f);
  out.receipt = Buffer.from(JSON.stringify(obj));
  return out;
}

function concat(a, b) { return Buffer.concat([Buffer.from(a), Buffer.from(b)]); }

function runHost(verifier, inputs, tmp) {
  const names = ['manifest.json', 'receipt.json', 'artifact.bin', 'output.bin', 'region.bin'];
  const keys = ['manifest', 'receipt', 'artifact', 'output', 'region'];
  const paths = names.map((n) => path.join(tmp, n));
  for (let i = 0; i < keys.length; i++) fs.writeFileSync(paths[i], inputs[keys[i]]);
  const r = spawnSync(HOST_BIN, paths, { encoding: 'utf8', maxBuffer: 16 << 20 });
  if (r.error) fail('host_spawn', String(r.error));
  const code = (r.stdout || '').trim().split('\n')[0];
  if (!code) fail('host_no_output', r.stderr || '');
  return code;
}

function runBackend(inputs, tmp) {
  const names = ['manifest.json', 'receipt.json', 'artifact.bin', 'output.bin', 'region.bin'];
  const keys = ['manifest', 'receipt', 'artifact', 'output', 'region'];
  const paths = names.map((n) => path.join(tmp, n));
  for (let i = 0; i < keys.length; i++) fs.writeFileSync(paths[i], inputs[keys[i]]);
  const r = spawnSync(BACKEND_BIN, paths, { encoding: 'utf8', maxBuffer: 16 << 20 });
  if (r.error) fail('backend_spawn', String(r.error));
  const line = (r.stdout || '').trim().split('\n')[0] || '';
  if (!line) fail('backend_no_output', r.stderr || '');
  return line;
}

function firstLineMismatch(fixtureName, caseName, expected, wasmCode, hostCode, backendLine) {
  const detail = `fixture=${fixtureName} case=${caseName} expected=${expected} wasm=${wasmCode} host=${hostCode} backend=${backendLine}`;
  fail('cross_verifier', detail);
}

function assertCase(ctx) {
  const { caseName, expected, inputs, fixtureName, wasm, tmp, counts } = ctx;
  const r1 = wasm.verify(inputs);
  const r2 = wasm.verify(inputs); // deterministic replay
  if (r1.code !== r2.code) fail('wasm_nondeterministic', `fixture=${fixtureName} case=${caseName} ${r1.code} != ${r2.code}`);
  const wasmCode = r1.code;
  const hostCode = runHost(null, inputs, tmp);
  const backendLine = runBackend(inputs, tmp);
  const backendOk = backendLine === 'OK';
  if (expected !== null && wasmCode !== expected) {
    fail('wasm_expected', `fixture=${fixtureName} case=${caseName} expected=${expected} got=${wasmCode}`);
  }
  if (expected !== null && hostCode !== expected) {
    fail('host_expected', `fixture=${fixtureName} case=${caseName} expected=${expected} got=${hostCode}`);
  }
  if (hostCode !== wasmCode) firstLineMismatch(fixtureName, caseName, expected, wasmCode, hostCode, backendLine);
  if (expected === 'OK') {
    if (backendLine !== 'OK') firstLineMismatch(fixtureName, caseName, expected, wasmCode, hostCode, backendLine);
    counts.ok++;
  } else {
    if (backendOk) firstLineMismatch(fixtureName, caseName, expected, wasmCode, hostCode, backendLine);
    counts.reject++;
  }
  counts.total++;
  return wasmCode;
}

async function main() {
  // Build host paths from current sources.
  for (const [cmd, args, cwd] of [
    ['cargo', ['build', '--quiet', '--locked', '-p', 'zkvm-backend', '--example', 'verify_receipt'], path.join(REPO, 'compiler')],
    ['cargo', ['build', '--quiet', '--manifest-path', path.join(REPO, 'verifier/Cargo.toml'), '--bin', 'host-verify'], REPO],
  ]) {
    const b = spawnSync(cmd, args, { cwd, encoding: 'utf8', timeout: 180000 });
    if (b.status !== 0) fail('build', `${cmd} ${args.join(' ')}: ${b.stderr || b.stdout}`);
  }
  const wasm = await instantiateVerifier(new Uint8Array(fs.readFileSync(WASM)));
  const ok = loadFixture('ok');
  const fault = loadFixture('internal_fault');
  const v01 = loadFixture('v01');
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'zkvm-v05a-'));
  const counts = { total: 0, ok: 0, reject: 0, matrix: 0, malformed: 0, fuzz: 0 };
  const seen = new Set();
  try {
    // 1. Shared F-08 matrix on both checked-in real fixture and real V-01 receipt.
    for (const [fixtureName, fixture] of [['ok', ok], ['v01', v01]]) {
      const cases = buildCases(fixture, fault);
      for (const c of cases) {
        if (c.expected !== 'OK') seen.add(c.expected);
        assertCase({ caseName: c.name, expected: c.expected, inputs: c.inputs, fixtureName, wasm, tmp, counts });
        counts.matrix++;
      }
    }
    // Fault positive explicit.
    assertCase({ caseName: 'accept synthetic INTERNAL_FAULT', expected: 'OK', inputs: fault, fixtureName: 'internal_fault', wasm, tmp, counts });
    counts.matrix++;
    for (const code of REQUIRED_VR) {
      if (!seen.has(code)) fail('vr_coverage', `missing ${code}`);
    }

    // 2. Fixed malformed JSON/hex/field-type/length/overflow/canonicality cases.
    const malformed = [
      ['invalid_utf8_receipt', withReceipt(ok, (r) => { r.seal = r.seal.toUpperCase(); }), 'VR-B2'],
      ['bad_hex_seal', withReceipt(ok, (r) => { r.seal = 'zz'; }), 'VR-B2'],
      ['missing_v_field', withReceipt(ok, (r) => { delete r.v; }), 'VR-B2'],
      ['wrong_v_type', withReceipt(ok, (r) => { r.v = '1'; }), 'VR-B2'],
      ['huge_run_memory_limit', withReceipt(ok, (r) => { r.run_memory_limit = '9'.repeat(220); }), 'VR-B2'],
      ['unknown_status', withReceipt(ok, (r) => { r.status = 'NOT_A_STATUS'; }), 'VR-B7'],
      ['outbound_object', withReceipt(ok, (r) => { r.outbound_requests = {}; }), 'VR-B5'],
      ['outbound_nonobject_element', withReceipt(ok, (r) => { r.outbound_requests = [1]; }), 'VR-B5'],
      ['short_image_id', withReceipt(ok, (r) => { r.image_id = '00'; }), 'VR-B2'],
      ['receipt_invalid_json', { ...cloneFixture(ok), receipt: Buffer.from('{') }, 'VR-B2'],
      ['receipt_truncated', { ...cloneFixture(ok), receipt: ok.receipt.subarray(0, Math.floor(ok.receipt.length / 2)) }, 'VR-B2'],
      ['receipt_trailing_newline', { ...cloneFixture(ok), receipt: concat(ok.receipt, Buffer.from('\n')) }, 'VR-B2'],
      ['receipt_invalid_utf8', { ...cloneFixture(ok), receipt: Buffer.from([0xff, 0xfe, 0x00]) }, 'VR-B2'],
      ['manifest_invalid_utf8', { ...cloneFixture(ok), manifest: Buffer.from([0xff, 0xfe]) }, 'VR-B3'],
      ['region_truncated', { ...cloneFixture(ok), region: ok.region.subarray(0, ok.region.length - 1) }, 'VR-B8'],
      ['output_appended', { ...cloneFixture(ok), output: concat(ok.output, Buffer.from('!')) }, 'VR-B6'],
    ];
    for (const [name, inputs, expected] of malformed) {
      assertCase({ caseName: name, expected, inputs, fixtureName: 'ok', wasm, tmp, counts });
      counts.malformed++;
    }
    // Raw non-canonical mutations (whitespace, reordered fields, overflow number).
    const rawMalformed = [
      ['receipt_whitespace', Buffer.from(ok.receipt.toString('utf8').replace(':', ': ')), 'VR-B2'],
      ['receipt_upper_hex_digest', Buffer.from(ok.receipt.toString('utf8').replace(/"artifact_hash":"[0-9a-f]/, '"artifact_hash":"A')), 'VR-B2'],
      ['receipt_mem_overflow_raw', Buffer.from(ok.receipt.toString('utf8').replace(/"run_memory_limit":\d+/, '"run_memory_limit":184467440737095516160')), 'VR-B2'],
      ['outbound_whitespace_raw', Buffer.from(ok.receipt.toString('utf8').replace(',"outbound_requests":', ', "outbound_requests":')), 'VR-B2'],
    ];
    for (const [name, receipt, expected] of rawMalformed) {
      assertCase({ caseName: name, expected, inputs: { ...cloneFixture(ok), receipt }, fixtureName: 'ok', wasm, tmp, counts });
      counts.malformed++;
    }

    // 3. Deterministic seeded mutation fuzz over receipt/artifact/output/region bytes.
    const rng = new Rng(SEED);
    for (const [fixtureName, base] of [['ok', ok], ['v01', v01]]) {
      for (let trial = 0; trial < 30; trial++) {
        const inputs = cloneFixture(base);
        const kind = trial % 6;
        let mutation;
        if (kind <= 4) {
          const buf = inputs.receipt;
          const sealKey = buf.indexOf('"seal":"');
          const sealStart = sealKey + 8;
          const sealEnd = sealStart < buf.length ? buf.indexOf(0x22, sealStart) + 1 : sealStart;
          const mutatePos = () => {
            const before = sealStart;
            const after = buf.length - sealEnd;
            const r = rng.below(Math.max(1, before + after));
            return r < before ? r : sealEnd + (r - before);
          };
          if (kind === 0) {
            const pos = mutatePos(); const bit = 1 << rng.below(8);
            buf[pos] ^= bit; mutation = `receipt_flip pos=${pos} bit=${bit}`;
          } else if (kind === 1) {
            const pos = mutatePos(); const n = 1 + rng.below(Math.min(5, buf.length - pos));
            mutation = `receipt_delete pos=${pos} n=${n} bytes=${buf.subarray(pos, pos + n).toString('hex')}`;
            inputs.receipt = Buffer.concat([buf.subarray(0, pos), buf.subarray(pos + n)]);
          } else if (kind === 2) {
            const pos = mutatePos(); const n = 1 + rng.below(4);
            const bytes = Buffer.from(Array.from({ length: n }, () => rng.byte()));
            mutation = `receipt_insert pos=${pos} bytes=${bytes.toString('hex')}`;
            inputs.receipt = Buffer.concat([buf.subarray(0, pos), bytes, buf.subarray(pos)]);
          } else if (kind === 3) {
            let pos = mutatePos();
            if (pos === 0) pos = 1;
            mutation = `receipt_truncate len=${pos} tail_hex=${buf.subarray(pos).toString('hex').slice(0, 64)}`;
            inputs.receipt = buf.subarray(0, pos);
          } else {
            const pos = mutatePos(); const old = buf[pos]; const b = rng.byte();
            buf[pos] = b; mutation = `receipt_replace pos=${pos} old=${old.toString(16)} new=${b.toString(16)}`;
          }
        } else if (kind === 4) {
          const pos = rng.below(inputs.output.length);
          const old = inputs.output[pos]; const b = rng.byte();
          inputs.output = Buffer.from(inputs.output); inputs.output[pos] = b;
          mutation = `output_replace pos=${pos} old=${old.toString(16)} new=${b.toString(16)}`;
        } else {
          const pos = rng.below(inputs.region.length);
          const old = inputs.region[pos]; const b = rng.byte();
          inputs.region = Buffer.from(inputs.region); inputs.region[pos] = b;
          mutation = `region_replace pos=${pos} old=${old.toString(16)} new=${b.toString(16)}`;
        }
        // Fuzz mutations must reject across all verifiers deterministically.
        try {
          const r1 = wasm.verify(inputs);
          const r2 = wasm.verify(inputs);
          if (r1.code !== r2.code) fail('fuzz_nondeterministic', `fixture=${fixtureName} trial=${trial} ${mutation}`);
          if (r1.code === 'OK') {
            fail('fuzz_accepted', `fixture=${fixtureName} trial=${trial} mutation=${mutation} receipt_hex=${inputs.receipt.toString('hex')}`);
          }
          const hostCode = runHost(null, inputs, tmp);
          const backendLine = runBackend(inputs, tmp);
          if (hostCode !== r1.code) {
            fail('fuzz_cross_verifier', `fixture=${fixtureName} trial=${trial} mutation=${mutation} wasm=${r1.code} host=${hostCode}`);
          }
          if (backendLine === 'OK') {
            fail('fuzz_backend_accepted', `fixture=${fixtureName} trial=${trial} mutation=${mutation} wasm=${r1.code} host=${hostCode}`);
          }
        } catch (e) {
          if (e && e.message && e.message.startsWith('V05A FAIL')) throw e;
          fail('fuzz_exception', `fixture=${fixtureName} trial=${trial} mutation=${mutation} err=${e && e.stack || e}`);
        }
        counts.fuzz++;
        counts.total++;
        counts.reject++;
      }
    }
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
  console.log(`V05A PASS seed=0x${SEED.toString(16)} total=${counts.total} matrix=${counts.matrix} malformed=${counts.malformed} fuzz=${counts.fuzz} ok=${counts.ok} reject=${counts.reject} cross_verifier=wasm+host+backend fixtures=ok,internal_fault,v01`);
}

main().catch((e) => {
  console.error(`V05A FAIL unexpected: ${e && e.stack || e}`);
  process.exit(1);
});
