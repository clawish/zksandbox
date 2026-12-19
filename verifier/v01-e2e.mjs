#!/usr/bin/env node
// V-01b — live end-to-end artifact pipeline harness.
//
// Real path only: script -> lower.mjs -> canonical WASM -> RV64I ELF/runtime
// (images/js-v1-a20 recipe, A=20) -> keygen/manifest -> §3.2 artifact ->
// §3.5 bound region -> real provable-120 proof -> canonical receipt derived
// from the actual proof instance/seal -> verified by om verify, zkvm-backend,
// and the shipping F-08 verifier.wasm; includes the required VR-B6 tamper test.
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import crypto from 'node:crypto';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { instantiateVerifier } from './verifier.mjs';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const REPO = path.resolve(__dirname, '..');
const IMG = process.env.V01_IMAGE_DIR ? path.resolve(REPO, process.env.V01_IMAGE_DIR) : path.join(REPO, 'images/js-v1-a20');
const OM = process.env.OM || path.join(REPO, 'backend/target/release/om');
const SCRIPT = process.env.V01_SCRIPT || path.join(REPO, 'vectors/string/string-ascii-hello/script.js');
const INPUT = Buffer.from(process.env.V01_INPUT || 'V-01 input');
const SEED = process.env.V01_SEED ? Buffer.from(process.env.V01_SEED, 'hex') : Buffer.from(Array.from({ length: 32 }, (_, i) => i));
const A = Number(process.env.V01_A || 20), I = 12, O = 8;

function sha384(...parts) {
  const h = crypto.createHash('sha384');
  for (const p of parts) h.update(p);
  return h.digest();
}
function u64be(n) { const b = Buffer.alloc(8); b.writeBigUInt64BE(BigInt(n)); return b; }
function readU64be(buf, off) { return Number(buf.readBigUInt64BE(off)); }
function hex(buf) { return Buffer.from(buf).toString('hex'); }
function run(cmd, args, opts = {}) {
  const r = spawnSync(cmd, args, { cwd: opts.cwd ?? REPO, encoding: opts.encoding ?? 'utf8', env: opts.env ?? process.env, maxBuffer: 64 << 20, timeout: opts.timeout ?? 900000 });
  if (r.error) throw new Error(`${cmd} ${args.join(' ')} failed: ${r.error.message}`);
  if (r.status !== 0) throw new Error(`${cmd} ${args.join(' ')} exited ${r.status}\nstdout:\n${r.stdout}\nstderr:\n${r.stderr}`);
  return r;
}
function parseInstance(buf) {
  if (buf.subarray(0, 5).toString('latin1') !== 'OMIN\x01') throw new Error('instance is not OMIN v1');
  let p = 5;
  const t = Number(buf.readBigUInt64LE(p)); p += 8;
  const inLen = Number(buf.readBigUInt64LE(p)); p += 8;
  const input = buf.subarray(p, p + inLen); p += inLen;
  const outLen = Number(buf.readBigUInt64LE(p)); p += 8;
  const output = buf.subarray(p, p + outLen); p += outLen;
  const exitCode = Number(buf.readBigUInt64LE(p)); p += 8;
  if (p !== buf.length) throw new Error('trailing bytes in instance');
  return { t, input, output, exitCode };
}
function programOutputFromLoweredWasm(wasmPath) {
  const js = `
    const fs=require('fs');
    WebAssembly.instantiate(fs.readFileSync(process.argv[1])).then(({instance})=>{
      const e=instance.exports;
      if (e._start) e._start();
      const m=new DataView(e.memory.buffer);
      const len=Number(m.getBigUint64(0x180000,true));
      const bytes=Buffer.from(new Uint8Array(e.memory.buffer,0x180008,len));
      process.stdout.write(bytes.toString('hex'));
    }).catch(e=>{console.error(e);process.exit(1);});`;
  const r = run(process.execPath, ['-e', js, wasmPath]);
  return Buffer.from(r.stdout.trim(), 'hex');
}

async function main() {
  if (SEED.length !== 32) throw new Error('seed must be 32 bytes');
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'zks-v01-'));
  try {
    // 1. Compile path via the shipping js-v1-a20 recipe (script -> lower.mjs ->
    // canonical WASM -> RV64I ELF -> keygen -> canonical manifest/image_id).
    const build = path.join(tmp, 'build');
    if (process.env.V01_SCRIPT) {
      run('bash', [path.join(IMG, 'build.sh'), build], { env: { ...process.env, ZKVM_SCRIPT: process.env.V01_SCRIPT } });
    } else {
      run('bash', [path.join(IMG, 'build.sh'), build]);
    }
    const manifestPath = process.env.V01_SCRIPT ? path.join(build, 'manifest.json') : path.join(IMG, 'manifest.json');
    const manifestBytes = fs.readFileSync(manifestPath);
    const manifest = JSON.parse(manifestBytes.toString('utf8'));
    if (manifest.backend.ram_log_words !== A) throw new Error('image is not A=20');
    const elfPath = path.join(build, 'runtime.elf');
    const elfBytes = fs.readFileSync(elfPath);
    const wasmPath = path.join(build, 'hello.wasm');

    // 2. Package §3.2 artifact and §3.5 bound region with the chosen input/seed.
    const inputPath = path.join(tmp, 'input.bin');
    fs.writeFileSync(inputPath, INPUT);
    const pack = run('python3', [
      path.join(IMG, 'package.py'), elfPath, manifestPath, build, inputPath, SEED.toString('hex'),
    ]);
    const artifact = fs.readFileSync(path.join(build, 'artifact.bin'));
    const region = fs.readFileSync(path.join(build, 'region.bin'));
    const meta = JSON.parse(fs.readFileSync(path.join(build, 'meta.json'), 'utf8'));
    const hashes = JSON.parse(fs.readFileSync(path.join(build, 'hashes.json'), 'utf8'));

    // Recompute all commitments from the actual bytes.
    const imageId = hex(sha384(Buffer.from('zksandbox/image/v1\0', 'latin1'), manifestBytes));
    const tv = fs.readFileSync(path.join(REPO, 'compiler/tool-versions.json'));
    const lowerSrc = fs.readFileSync(path.join(REPO, 'compiler/tools/lower/lower.mjs'));
    const compilerImage = hex(sha384(Buffer.from('zksandbox/compiler/v1\0', 'latin1'), tv, lowerSrc));
    const artifactHash = hex(sha384(Buffer.from('zksandbox/artifact/v1\0', 'latin1'), artifact));
    const inputHash = hex(sha384(Buffer.from('zksandbox/input/v1\0', 'latin1'), u64be(INPUT.length), INPUT, SEED));
    if (imageId !== hashes.image_id || imageId !== meta.image_id) throw new Error('image_id mismatch');
    if (compilerImage !== hashes.compiler_image || compilerImage !== meta.compiler_image) throw new Error('compiler_image mismatch');
    if (artifactHash !== hashes.artifact_hash || artifactHash !== manifestHashlessArtifactCheck(artifact)) throw new Error('artifact_hash mismatch');
    if (inputHash !== hashes.input_hash) throw new Error('input_hash mismatch');
    // Parse and validate the bound region bytes (§3.5).
    let p = 0;
    const alen = readU64be(region, p); p += 8;
    const regionArtifact = region.subarray(p, p + alen); p += alen;
    const ilen = readU64be(region, p); p += 8;
    const regionInput = region.subarray(p, p + ilen); p += ilen;
    const regionSeed = region.subarray(p, p + 32); p += 32;
    const regionLimits = [readU64be(region, p), readU64be(region, p + 8), readU64be(region, p + 16)]; p += 24;
    if (p !== region.length) throw new Error('trailing bytes in region');
    if (!regionArtifact.equals(artifact) || !regionInput.equals(INPUT) || !regionSeed.equals(SEED)) throw new Error('region payload mismatch');
    if (regionLimits[0] !== hashes.step_limit || regionLimits[1] !== hashes.run_memory_limit || regionLimits[2] !== hashes.max_cycles) throw new Error('region limits mismatch');

    // 3. Real proof under the pinned profile using the manifest's vk.
    const vkBlob = Buffer.from(manifest.backend.verifying_key, 'hex');
    if (vkBlob.toString('latin1', 0, 4) !== 'OMVK') throw new Error('manifest verifying_key is not OMVK');
    const vkPath = path.join(tmp, 'vk.bin');
    const proofPath = path.join(tmp, 'proof.bin');
    const instPath = path.join(tmp, 'instance.bin');
    fs.writeFileSync(vkPath, vkBlob);
    const proveTimeFile = path.join(tmp, 'prove.time');
    const haveGnuTime = fs.existsSync('/usr/bin/time');
    const proveArgs = [
      'prove', '--vk', vkPath, '--elf', elfPath, '--input', path.join(build, 'region.bin'),
      '--out', proofPath, '--instance', instPath, '--max-cycles', String(regionLimits[2]),
    ];
    const proveStart = Date.now();
    const prove = haveGnuTime
      ? run('/usr/bin/time', ['-v', '-o', proveTimeFile, OM, ...proveArgs])
      : run(OM, proveArgs);
    const proveWallSeconds = (Date.now() - proveStart) / 1000;
    let provePeakRssKib = null;
    if (haveGnuTime && fs.existsSync(proveTimeFile)) {
      const tm = /Maximum resident set size \(kbytes\):\s*(\d+)/.exec(fs.readFileSync(proveTimeFile, 'utf8'));
      if (tm) provePeakRssKib = Number(tm[1]);
    }
    const proof = fs.readFileSync(proofPath);
    const instance = parseInstance(fs.readFileSync(instPath));
    if (!instance.input.equals(region)) throw new Error('instance input differs from bound region');
    if (instance.exitCode !== 0) throw new Error(`unexpected exit code ${instance.exitCode}`);

    // 4. The backend public output MUST be the canonical ten-field claim tuple.
    const claimBytes = instance.output;
    const claimObj = JSON.parse(claimBytes.toString('utf8'));
    const claimKeys = ['image_id', 'artifact_hash', 'input_hash', 'step_limit', 'run_memory_limit', 'max_cycles', 'output_hash', 'status', 'steps_used', 'outbound_requests'];
    if (JSON.stringify(Object.keys(claimObj)) !== JSON.stringify(claimKeys)) throw new Error('claim tuple key order mismatch');
    const statusByExit = ['OK', 'ARRAY_BOUNDS', 'SHAPE_MISMATCH', 'STRING_BOUNDARY', 'UNCAUGHT', 'STEP_LIMIT', 'MEMORY_LIMIT', 'CALL_DEPTH_LIMIT', 'OUTPUT_LIMIT', 'INTERNAL_FAULT'];
    if (statusByExit[instance.exitCode] !== claimObj.status) throw new Error('status does not match exit_code');
    if (claimObj.image_id !== imageId || claimObj.artifact_hash !== artifactHash || claimObj.input_hash !== inputHash) throw new Error('claim commitment mismatch');
    if (claimObj.step_limit !== regionLimits[0] || claimObj.run_memory_limit !== regionLimits[1] || claimObj.max_cycles !== regionLimits[2]) throw new Error('claim limits mismatch');
    // Program output stays separate for output_hash/consumers: capture it from
    // the same script's lowered WASM and verify it hashes into the committed
    // claim. For the F-12 runtime-ABI image the production WASM imports the
    // real runtime slots; its separate program-output reference is captured
    // from the default lowering of the same script (V01_CAPTURE_DEFAULT_LOWER=1).
    let programOutput;
    if (process.env.V01_CAPTURE_DEFAULT_LOWER === '1') {
      const refWasm = path.join(tmp, 'output-reference.wasm');
      run(process.execPath, [path.join(REPO, 'compiler/tools/lower/lower.mjs'), SCRIPT, refWasm], {
        env: { ...process.env, ZKVM_RUNTIME_ABI: '0' },
      });
      programOutput = programOutputFromLoweredWasm(refWasm);
    } else {
      programOutput = programOutputFromLoweredWasm(wasmPath);
    }
    const outputHash = hex(sha384(Buffer.from('zksandbox/output/v1\0', 'latin1'), u64be(programOutput.length), programOutput));
    if (claimObj.output_hash !== outputHash) throw new Error('claim output_hash does not commit to captured program output');
    if (!/^[0-9a-f]{96}$/.test(claimObj.outbound_requests) || claimObj.outbound_requests !== hex(sha384(Buffer.from('[]')))) {
      throw new Error('unexpected outbound_requests digest');
    }
    if (!Number.isSafeInteger(claimObj.steps_used) || claimObj.steps_used <= 0) throw new Error('bad steps_used');
    if (claimObj.steps_used === instance.t) throw new Error('steps_used must not equal backend T');

    // 5. Canonical receipt derived from the actual claim/proof (not constants).
    const outbound = Buffer.from('[]');
    const receiptObj = {
      v: 1,
      image_id: claimObj.image_id,
      artifact_hash: claimObj.artifact_hash,
      seal: hex(proof),
      input_hash: claimObj.input_hash,
      step_limit: claimObj.step_limit,
      run_memory_limit: claimObj.run_memory_limit,
      max_cycles: claimObj.max_cycles,
      output_hash: claimObj.output_hash,
      steps_used: claimObj.steps_used,
      status: claimObj.status,
      outbound_requests: JSON.parse(outbound.toString('utf8')),
    };
    const receiptBytes = Buffer.from(JSON.stringify(receiptObj));
    const receiptPath = path.join(tmp, 'receipt.json');
    fs.writeFileSync(receiptPath, receiptBytes);
    // Reconstruct canonical claim tuple from receipt fields; must equal the
    // proof's actual public output byte-for-byte.
    const claimFromReceipt = Buffer.from(JSON.stringify({
      image_id: receiptObj.image_id, artifact_hash: receiptObj.artifact_hash,
      input_hash: receiptObj.input_hash, step_limit: receiptObj.step_limit,
      run_memory_limit: receiptObj.run_memory_limit, max_cycles: receiptObj.max_cycles,
      output_hash: receiptObj.output_hash, status: receiptObj.status,
      steps_used: receiptObj.steps_used, outbound_requests: claimObj.outbound_requests,
    }));
    if (!claimFromReceipt.equals(claimBytes)) throw new Error('receipt claim does not match proof instance output');
    if (process.env.V01_SAVE_DIR) {
      // Persist the real proof/fixture before the verifier calls so a failed
      // check still retains the generated artifacts for diagnosis.
      const early = process.env.V01_SAVE_DIR;
      fs.mkdirSync(early, { recursive: true });
      fs.writeFileSync(path.join(early, 'manifest.json'), manifestBytes);
      fs.writeFileSync(path.join(early, 'receipt.json'), receiptBytes);
      fs.writeFileSync(path.join(early, 'artifact.bin'), artifact);
      fs.writeFileSync(path.join(early, 'output.bin'), programOutput);
      fs.writeFileSync(path.join(early, 'region.bin'), region);
      fs.writeFileSync(path.join(early, 'vk.bin'), Buffer.from(manifest.backend.verifying_key, 'hex'));
      fs.writeFileSync(path.join(early, 'proof.bin'), proof);
      fs.writeFileSync(path.join(early, 'instance.bin'), fs.readFileSync(instPath));
    }

    // 6. Verify both ways: direct backend `om verify`, `zkvm-backend::verify`,
    // and the shipping F-08 verifier.wasm.
    const omVerify = run(OM, ['verify', '--vk', vkPath, '--instance', instPath, '--proof', proofPath]);
    if (omVerify.stdout.trim() !== 'OK') throw new Error(`om verify unexpected: ${omVerify.stdout}`);
    const zbVerify = run('cargo', [
      'run', '--quiet', '--locked', '-p', 'zkvm-backend', '--example', 'verify', '--',
      vkPath, instPath, proofPath,
    ], { cwd: path.join(REPO, 'compiler') });
    if (!zbVerify.stdout.trim().startsWith('OK ')) throw new Error(`zkvm-backend verify unexpected: ${zbVerify.stdout}`);

    const wasm = fs.readFileSync(path.join(__dirname, 'verifier.wasm'));
    const verifier = await instantiateVerifier(new Uint8Array(wasm));
    const f08 = verifier.verify({ manifest: manifestBytes, receipt: receiptBytes, artifact, output: programOutput, region });
    if (!f08.ok || f08.code !== 'OK') throw new Error(`F-08 verifier rejected valid receipt: ${f08.code} ${f08.message}`);
    // Required negative case: changed output bytes must reject with VR-B6.
    const tamperedOutput = Buffer.concat([programOutput, Buffer.from('!')]);
    const tampered = verifier.verify({ manifest: manifestBytes, receipt: receiptBytes, artifact, output: tamperedOutput, region });
    if (tampered.ok || tampered.code !== 'VR-B6') throw new Error(`tampered output must reject VR-B6, got ${tampered.code} ${tampered.message}`);

    if (process.env.V01_SAVE_DIR) {
      const save = process.env.V01_SAVE_DIR;
      fs.mkdirSync(save, { recursive: true });
      fs.writeFileSync(path.join(save, 'manifest.json'), manifestBytes);
      fs.writeFileSync(path.join(save, 'receipt.json'), receiptBytes);
      fs.writeFileSync(path.join(save, 'artifact.bin'), artifact);
      fs.writeFileSync(path.join(save, 'output.bin'), programOutput);
      fs.writeFileSync(path.join(save, 'region.bin'), region);
      fs.writeFileSync(path.join(save, 'vk.bin'), Buffer.from(manifest.backend.verifying_key, 'hex'));
      fs.writeFileSync(path.join(save, 'proof.bin'), proof);
      fs.writeFileSync(path.join(save, 'instance.bin'), fs.readFileSync(instPath));
    }
    const evidence = {
      image_id: imageId,
      compiler_image: compilerImage,
      artifact_hash: artifactHash,
      input_hash: inputHash,
      output_hash: outputHash,
      program_output_hex: hex(programOutput),
      status: claimObj.status,
      steps_used: claimObj.steps_used,
      step_limit: claimObj.step_limit,
      run_memory_limit: claimObj.run_memory_limit,
      max_cycles: claimObj.max_cycles,
      backend_T: instance.t,
      exit_code: instance.exitCode,
      proof_bytes: proof.length,
      prove_peak_rss_kib: provePeakRssKib,
      prove_peak_rss_mib: provePeakRssKib ? Number((provePeakRssKib / 1024).toFixed(1)) : null,
      prove_wall_seconds: Number(proveWallSeconds.toFixed(3)),
      proof_sha384: hex(sha384(proof)),
      instance_sha384: hex(sha384(fs.readFileSync(instPath))),
      receipt_bytes: receiptBytes.length,
      receipt_sha384: hex(sha384(receiptBytes)),
      om_verify: omVerify.stdout.trim(),
      zkvm_backend_verify: zbVerify.stdout.trim(),
      f08_verifier: `${f08.code} ${f08.message}`,
      tamper_output_reject: `${tampered.code} ${tampered.message}`,
      pack_output: pack.stdout.trim().split('\n'),
      prove_summary: prove.stdout.trim().split('\n'),
    };
    console.log('V-01 end-to-end artifact pipeline PASS');
    console.log(JSON.stringify(evidence, null, 2));
    if (process.env.V01_EVIDENCE) fs.writeFileSync(process.env.V01_EVIDENCE, JSON.stringify(evidence, null, 2) + '\n');
  } finally {
    if (process.env.V01_KEEP) {
      console.log(`kept temp dir: ${tmp}`);
    } else {
      fs.rmSync(tmp, { recursive: true, force: true });
    }
  }
}

// Sanity helper: artifact_hash in hashes.json is SHA-384(label || artifact); the
// separate payload_sha384 is a different commitment. This returns hashes.artifact_hash
// when the commitment matches; kept explicit for the assertion above.
function manifestHashlessArtifactCheck(artifact) {
  const label = Buffer.from('zksandbox/artifact/v1\0', 'latin1');
  return hex(sha384(label, artifact));
}

main().catch((e) => {
  console.error(`V-01 pipeline FAILED: ${e && e.stack || e}`);
  process.exit(1);
});
