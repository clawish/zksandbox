// Shared positive + VR-B1..B8 negative fixtures for Node and browser harnesses.
// Pure ECMAScript (TextEncoder/TextDecoder only); no Node-specific APIs.

export const REQUIRED_VR = ['VR-B1', 'VR-B2', 'VR-B3', 'VR-B4', 'VR-B5', 'VR-B6', 'VR-B7', 'VR-B8', 'VR-B9'];

const enc = new TextEncoder();
const dec = new TextDecoder();

function receiptObj(receiptBytes) {
  return JSON.parse(dec.decode(receiptBytes));
}
function receiptBytes(obj) {
  return enc.encode(JSON.stringify(obj));
}
function withReceipt(fixture, mutate) {
  const obj = receiptObj(fixture.receipt);
  mutate(obj);
  return { ...fixture, receipt: receiptBytes(obj) };
}

export function buildCases(ok, fault) {
  const cases = [];
  const add = (name, expected, inputs, note = '') => cases.push({ name, expected, inputs, note });

  // Positives: real OK seal and synthetic INTERNAL_FAULT receipt.
  add('accept real OK receipt/seal', 'OK', ok);
  add('accept synthetic INTERNAL_FAULT receipt', 'OK', fault);

  // VR-B1: seal does not validate against the image key / malformed seal.
  add('VR-B1 malformed seal', 'VR-B1', withReceipt(ok, (r) => { r.seal = '00'; }));
  add('VR-B1 seal from a different image key', 'VR-B1', {
    ...ok,
    receipt: withReceipt(ok, (r) => {
      r.seal = receiptObj(fault.receipt).seal;
    }).receipt,
  });
  add('VR-B1 tampered proof byte', 'VR-B1', withReceipt(ok, (r) => {
    const last = r.seal[r.seal.length - 1];
    r.seal = r.seal.slice(0, -1) + (last === '0' ? '1' : '0');
  }));

  // VR-B2: seal claim / receipt field disagreements.
  add('VR-B2 supplied artifact differs from bound region', 'VR-B2', {
    ...ok,
    artifact: concat(ok.artifact, enc.encode('!')),
  });
  add('VR-B2 receipt artifact_hash mismatch', 'VR-B2', withReceipt(ok, (r) => {
    r.artifact_hash = flipHex(r.artifact_hash);
  }));
  add('VR-B2 receipt input_hash mismatch', 'VR-B2', withReceipt(ok, (r) => {
    r.input_hash = flipHex(r.input_hash);
  }));
  add('VR-B2 receipt field outside claim (extra field)', 'VR-B2', withReceipt(ok, (r) => {
    r.extra_field = 'not-in-claim';
  }));

  // VR-B3: unknown/untrusted image_id.
  add('VR-B3 image_id mismatch', 'VR-B3', withReceipt(ok, (r) => {
    r.image_id = '0'.repeat(96);
  }));

  // VR-B4: unsupported receipt version.
  add('VR-B4 unknown receipt v', 'VR-B4', withReceipt(ok, (r) => { r.v = 1; }));

  // VR-B5: malformed outbound_requests / outbound_bytes canonical JSON.
  add('VR-B5 malformed outbound_requests', 'VR-B5', withReceipt(ok, (r) => {
    r.outbound_requests = {};
  }));
  add('VR-B5 malformed outbound_bytes', 'VR-B5', {
    ...ok,
    output: (() => { const res = attestedResult(ok.output); const hdr = new Uint8Array(8); new DataView(hdr.buffer).setBigUint64(0, 2n, false); return concat(concat(hdr, enc.encode('{}')), res); })(),
  });

  // VR-B6: supplied output bytes do not hash to output_hash.
  add('VR-B6 output hash mismatch', 'VR-B6', {
    ...ok,
    output: concat(ok.output, enc.encode('!')),
  });

  // VR-B7: status/exit-code and outcome document agreement.
  add('VR-B7 unknown receipt status', 'VR-B7', withReceipt(ok, (r) => {
    r.status = 'NOT_A_STATUS';
  }));
  add('VR-B7 status disagrees with outcome document', 'VR-B7', withReceipt(fault, (r) => {
    r.status = 'UNCAUGHT';
  }));

  // VR-B9: malformed attested output (truncated header / length overrun).
  add('VR-B9 truncated attested output', 'VR-B9', {
    ...ok,
    output: ok.output.slice(0, 7),
  });
  add('VR-B9 attested outbound length overrun', 'VR-B9', {
    ...ok,
    output: (() => {
      const b = new Uint8Array(ok.output);
      const over = b.length + 10;
      for (let i = 0; i < 8; i++) b[i] = Number((BigInt(over) >> BigInt(8 * (7 - i))) & 0xffn);
      return b;
    })(),
  });

  // VR-B8: bound input-region limit disagreement (both sides).
  add('VR-B8 receipt limit disagrees with bound region', 'VR-B8', withReceipt(ok, (r) => {
    r.run_memory_limit = r.run_memory_limit + 1;
  }));
  add('VR-B8 bound-region run_memory_limit tampered', 'VR-B8', {
    ...ok,
    region: flipLastByte(ok.region),
  });

  return cases;
}

function encodeAttested(outbound, result) {
  const hdr = new Uint8Array(8);
  const dv = new DataView(hdr.buffer);
  dv.setBigUint64(0, BigInt(outbound.length), false);
  return concat(concat(hdr, outbound), result);
}
function attestedResult(output) {
  const dv = new DataView(output.buffer, output.byteOffset, output.byteLength);
  const obLen = Number(dv.getBigUint64(0, false));
  return output.slice(8 + obLen);
}
function concat(a, b) {
  const out = new Uint8Array(a.length + b.length);
  out.set(a); out.set(b, a.length);
  return out;
}
function flipHex(s) {
  return (s[0] === '0' ? '1' : '0') + s.slice(1);
}
function flipLastByte(bytes) {
  const out = new Uint8Array(bytes);
  out[out.length - 1] ^= 1;
  return out;
}
