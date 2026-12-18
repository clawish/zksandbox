// Shared verifier wasm wrapper for Node + browser (no bundler, no Node-only APIs).
// Same API and same verifier.wasm bytes in both environments.

export const VERIFY_CODES = Object.freeze([
  'OK', 'VR-B1', 'VR-B2', 'VR-B3', 'VR-B4', 'VR-B5', 'VR-B6', 'VR-B7', 'VR-B8', 'MALFORMED', 'IO-B8',
]);

export const REQUIRED_VR_CODES = Object.freeze([
  'VR-B1', 'VR-B2', 'VR-B3', 'VR-B4', 'VR-B5', 'VR-B6', 'VR-B7', 'VR-B8',
]);

function codeFromMessage(text, fallbackCode) {
  const zero = text.indexOf('\0');
  if (zero >= 0) return text.slice(0, zero);
  return VERIFY_CODES[fallbackCode] || 'MALFORMED';
}

export class Verifier {
  constructor(instance) {
    this.exports = instance.exports;
    if (!this.exports.memory || !this.exports.zks_verifier_abi_v1) {
      // Marker symbol is optional; required exports are checked below.
    }
    for (const name of ['memory', 'zks_alloc', 'zks_free', 'zks_verify', 'zks_result_ptr', 'zks_result_len']) {
      if (!(name in this.exports)) throw new Error(`verifier wasm missing export ${name}`);
    }
  }

  verify({ manifest, receipt, artifact, output, region }) {
    const buffers = [manifest, receipt, artifact, output, region].map((b) => toBytes(b));
    const e = this.exports;
    const ptrs = [];
    try {
      for (const b of buffers) ptrs.push(e.zks_alloc(b.length));
      // Recreate the view after allocations: memory may have grown.
      let mem = new Uint8Array(e.memory.buffer);
      // Re-check after potential growth during allocation loop (no allocations after this).
      for (let i = 0; i < buffers.length; i++) {
        if (ptrs[i] !== 0 && buffers[i].length > 0) mem.set(buffers[i], ptrs[i]);
      }
      const rawCode = e.zks_verify(
        ptrs[0], buffers[0].length,
        ptrs[1], buffers[1].length,
        ptrs[2], buffers[2].length,
        ptrs[3], buffers[3].length,
        ptrs[4], buffers[4].length,
      );
      const rptr = e.zks_result_ptr();
      const rlen = e.zks_result_len();
      mem = new Uint8Array(e.memory.buffer);
      const text = rlen > 0 ? new TextDecoder().decode(mem.slice(rptr, rptr + rlen)) : '';
      const code = codeFromMessage(text, rawCode);
      const sep = text.indexOf('\0');
      const message = sep >= 0 ? text.slice(sep + 1) : '';
      return { ok: code === 'OK', code, rawCode, message };
    } finally {
      for (let i = 0; i < ptrs.length; i++) e.zks_free(ptrs[i], buffers[i].length);
    }
  }
}

function toBytes(b) {
  if (b instanceof Uint8Array) return b;
  if (b instanceof ArrayBuffer) return new Uint8Array(b);
  if (ArrayBuffer.isView(b)) return new Uint8Array(b.buffer, b.byteOffset, b.byteLength);
  throw new TypeError('expected byte array/ArrayBuffer');
}

export async function instantiateVerifier(wasmSource) {
  let result;
  if (wasmSource instanceof WebAssembly.Module) {
    result = await WebAssembly.instantiate(wasmSource, {});
  } else if (wasmSource instanceof ArrayBuffer || ArrayBuffer.isView(wasmSource)) {
    result = await WebAssembly.instantiate(wasmSource, {});
  } else if (typeof Response !== 'undefined' && wasmSource instanceof Response) {
    result = await WebAssembly.instantiateStreaming(wasmSource, {});
  } else {
    throw new TypeError('expected wasm bytes, WebAssembly.Module, or fetch Response');
  }
  return new Verifier(result.instance);
}
