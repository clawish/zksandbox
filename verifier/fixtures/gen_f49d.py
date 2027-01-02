#!/usr/bin/env python3
"""Generate deterministic F-49d single-fault verifier/boundary vectors with real seals.

Two pinned fixture images:
  * main  (A=11, I=8, O=8, T=256 / log_t=8)
  * min_t (A=9,  I=7, O=7, T=64  / log_t=6, exact backend minimum)

Both use a parametrized minimal RV64IM guest that reads outbound bytes, result
bytes and exit_code from its bound input region and emits the §3.3.1 attested
envelope. Every verify-seal vector therefore carries a real ZKSP seal for its
exact (region, attested output, exit_code) public instance, so only the single
documented rule can reject it.

Checked-in outputs (no prover/clang needed to run the vectors):
  verifier/fixtures/f49d/corpus.json   (blobs, verify-seal vectors, boundary vectors)
  verifier/fixtures/f49d/{guest.elf,vk.bin,manifest.json,artifact.bin}
  verifier/fixtures/f49d/min_t_{guest.elf,vk.bin,manifest.json,artifact.bin}

Regeneration: python3 verifier/fixtures/gen_f49d.py
Requires clang-20 and engine/target/release/zks (--release --offline build).
"""
import base64
import hashlib
import json
import os
import struct
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
FIX = Path(__file__).resolve().parent
HERE = FIX / "f49d"
ZKS = Path(os.environ.get("ZKS", ROOT / "engine/target/release/zks"))
CLANG = Path(os.environ.get("CLANG", str(Path.home() / ".local/bin/clang-20")))
SEED0 = bytes(range(0x10, 0x30))


def sha384(parts):
    h = hashlib.sha384()
    for p in parts:
        h.update(p)
    return h.digest()


def h(label, *rest):
    return sha384([label, *rest])


def u64be(n):
    return struct.pack(">Q", n)


def u64le(n):
    return struct.pack("<Q", n)


def encode_bundle(entries):
    """ZKSBNDL\x01 format shared with engine/crates/zks/tests/cli.rs."""
    out = b"ZKSBNDL\x01" + struct.pack(">H", len(entries))
    for name, data in entries:
        nb = name.encode()
        out += struct.pack(">H", len(nb)) + nb + struct.pack(">Q", len(data)) + data
    return out


class Store:
    def __init__(self):
        self.blobs = {}
        self.vectors = []
        self.boundary = []

    def blob(self, data) -> str:
        if not isinstance(data, (bytes, bytearray)):
            data = str(data).encode("utf8")
        key = hashlib.sha256(data).hexdigest()
        self.blobs.setdefault(key, base64.b64encode(data).decode("ascii"))
        return key

    def add(self, vid, expect, comment, inputs, surface="verify-seal", t=None):
        v = {
            "id": vid,
            "surface": surface,
            "expect": expect,
            "comment": comment,
            "inputs": {k: self.blob(val) for k, val in inputs.items()},
        }
        if t is not None:
            v["t"] = t
        self.vectors.append(v)

    def bound(self, vid, checker, expect, comment, inputs):
        self.boundary.append({
            "id": vid,
            "surface": "boundary",
            "checker": checker,
            "expect": expect,
            "comment": comment,
            "inputs": {k: self.blob(val) for k, val in inputs.items()},
        })


class Fixture:
    def __init__(self, name, prefix, A, I, O, ld, payload, limit, guest_src=None):
        self.name = name
        self.prefix = prefix
        self.A, self.I, self.O = A, I, O
        self.ld = ld
        self.payload = payload
        self.limit = limit
        self.guest_src = guest_src or (HERE / "guest.c")
        self.product = {}

    def path(self, suffix):
        return HERE / (self.prefix + suffix)

    def build_guest(self, art_len: int):
        elf = self.path("guest.elf")
        cmd = [
            str(CLANG), "--target=riscv64", "-march=rv64im", "-mabi=lp64",
            f"-DA_LOG={self.A}", f"-DI_LOG={self.I}",
            f"-DARTIFACT_LEN={art_len}ULL",
            "-mcmodel=medany", "-mno-relax", "-O2", "-nostdlib", "-ffreestanding",
            "-fno-pic", "-fno-builtin", "-fno-stack-protector",
            "-fno-asynchronous-unwind-tables", "-fno-unwind-tables",
            "-fuse-ld=lld", "-static", "-Wl,--build-id=none",
            f"-Wl,-T,{self.ld}", "-Wl,-e,_start",
            str(FIX / "start.S"), str(self.guest_src), "-o", str(elf),
        ]
        subprocess.run(cmd, check=True)

    def build_manifest(self, vk_bytes):
        return {
            "v": 1,
            "backend": {
                "id": "rv64im", "version": "0.2.0", "verifying_key": vk_bytes.hex(),
                "pcs": "ligerito", "pcs_profile": "provable-120",
                "hash_profile": "sha384", "ram_log_words": self.A,
            },
            "language": {
                "id": "js", "spec_version": "1.0.0",
                "ecma_edition": "ECMA-262-2024", "unicode_version": "15.0.0",
                "floats": True,
            },
            "limits": {
                "max_image_memory_bytes": min(8192, 1 << (self.A + 3)),
                "max_call_depth": 1024,
                "max_output_bytes": 2048, "max_script_bytes": 1048576,
                "max_artifact_bytes": 1048576, "max_input_bytes": 1048576,
            },
            "slots": ["output.write", "crypto.sha256", "outbound.request"],
            "precompiles": [],
            "allocator": {"id": "f49d-fixture-v1"},
            "softfloat": {"id": "fixture", "hash": "00" * 48},
            "tables": {"case_mapping": "00" * 48},
        }

    @staticmethod
    def canonical(obj):
        return json.dumps(obj, separators=(",", ":"), ensure_ascii=False).encode()

    def make_artifact(self, image_id):
        meta = {
            "backend": "rv64im", "language": "js",
            "compiler_image": "00" * 48, "image_id": image_id,
            "payload_len": len(self.payload),
            "payload_sha384": sha384([b"zksandbox/payload/v1\0", self.payload]).hex(),
        }
        meta_bytes = self.canonical(meta)
        return b"ZKSBART\x01" + struct.pack(">HH", 1, len(meta_bytes)) + meta_bytes + self.payload

    def build_image(self):
        """Fixed point: guest needs the artifact length, artifact needs image_id,
        and image_id needs the vk of the guest compiled with that length."""
        art_len = 432 if self.A == 11 else 424
        vk = self.path("vk.bin")
        for _ in range(5):
            self.build_guest(art_len)
            subprocess.run([
                str(ZKS), "keygen", "--elf", str(self.path("guest.elf")), "--out", str(vk),
                "--pcs", "ligerito", "--profile", "provable-120", "--hash", "sha384",
                "--ram-log-words", str(self.A), "--input-log-words", str(self.I),
                "--output-log-words", str(self.O), "--max-code-words", "1048576",
            ], check=True, stdout=subprocess.DEVNULL)
            vk_bytes = vk.read_bytes()
            manifest_bytes = self.canonical(self.build_manifest(vk_bytes))
            image_id = h(b"zksandbox/image/v1\0", manifest_bytes).hex()
            artifact = self.make_artifact(image_id)
            if len(artifact) == art_len and (16 + art_len) % 8 == 0:
                self.path("manifest.json").write_bytes(manifest_bytes)
                self.path("artifact.bin").write_bytes(artifact)
                self.manifest = manifest_bytes
                self.artifact = artifact
                self.image_id = image_id
                self.artifact_hash = h(b"zksandbox/artifact/v1\0", artifact).hex()
                self.product = {
                    "manifest": manifest_bytes,
                    "artifact": artifact,
                    "vk": vk_bytes,
                    "guest_elf": self.path("guest.elf").read_bytes(),
                    "A": self.A, "I": self.I, "O": self.O,
                    "limit": self.limit,
                }
                return self
            art_len = len(artifact)
        raise SystemExit(f"{self.name}: artifact length failed to converge at {art_len}")

    @staticmethod
    def with_receipt(base, fn):
        obj = json.loads(base["receipt"].decode("utf8"))
        fn(obj)
        return Fixture.canonical(obj)

    def prove(self, ob: bytes, res: bytes, exit_code: int,
              seed=SEED0, limit=None):
        if limit is None:
            limit = self.limit
        input_bytes = u64le(len(ob)) + ob + u64le(len(res)) + res + u64le(exit_code)
        region = (u64be(len(self.artifact)) + self.artifact +
                  u64be(len(input_bytes)) + input_bytes + seed + u64be(limit))
        key = hashlib.sha256(region).hexdigest()
        if key not in self.proofs:
            reg_path = HERE / "tmp-region.bin"
            proof_path = HERE / "tmp-proof.bin"
            inst_path = HERE / "tmp-instance.bin"
            reg_path.write_bytes(region)
            subprocess.run([
                str(ZKS), "prove", "--vk", str(self.path("vk.bin")),
                "--elf", str(self.path("guest.elf")),
                "--input", str(reg_path), "--out", str(proof_path),
                "--instance", str(inst_path),
            ], check=True, stdout=subprocess.DEVNULL)
            ib = inst_path.read_bytes()
            assert ib[:5] == b"ZKSI\x01"
            p = 5
            t, = struct.unpack_from("<Q", ib, p); p += 8
            n_in, = struct.unpack_from("<Q", ib, p); p += 8
            got_in = ib[p:p + n_in]; p += n_in
            n_out, = struct.unpack_from("<Q", ib, p); p += 8
            got_out = ib[p:p + n_out]; p += n_out
            got_exit, = struct.unpack_from("<Q", ib, p); p += 8
            attested = u64be(len(ob)) + ob + res
            assert got_in == region, "instance input mismatch"
            assert got_out == attested, (got_out, attested)
            assert got_exit == exit_code, (got_exit, exit_code)
            self.proofs[key] = (proof_path.read_bytes().hex(), t)
            reg_path.unlink(); proof_path.unlink(); inst_path.unlink()
        proof_hex, t = self.proofs[key]
        output = u64be(len(ob)) + ob + res
        receipt = {
            "v": 2,
            "image_id": self.image_id,
            "artifact_hash": self.artifact_hash,
            "seal": proof_hex,
            "input_hash": h(b"zksandbox/input/v1\0", u64be(len(input_bytes)), input_bytes, seed).hex(),
            "run_memory_limit": limit,
            "output_hash": h(b"zksandbox/output/v1\0", u64be(len(res)), res).hex(),
            "status": "OK" if exit_code == 0 else "INTERNAL_FAULT",
            "outbound_requests": sha384([ob]).hex(),
        }
        return {
            "manifest": self.manifest,
            "receipt": self.canonical(receipt),
            "artifact": self.artifact,
            "output": output,
            "region": region,
            "receipt_obj": receipt,
            "t": t,
        }


def hex_flip(s):
    return ("1" if s[0] == "0" else "0") + s[1:]


def main():
    if not ZKS.exists():
        raise SystemExit(f"missing {ZKS}; build with cargo build --release --offline -p zks --bin zks")
    main_fix = Fixture(
        "main", "", A=11, I=8, O=8,
        ld=FIX / "guest_link.ld", payload=b"f49d-fixture-payload-0000", limit=8192,
    ).build_image()
    main_fix.proofs = {}
    min_fix = Fixture(
        "min_t", "min_t_", A=9, I=7, O=7,
        ld=HERE / "guest_link_a9.ld", payload=b"f49d-minT-payload-000abcd", limit=4096,
        guest_src=HERE / "guest_min.c",
    ).build_image()
    min_fix.proofs = {}
    store = Store()

    ok = main_fix.prove(b"[]", b"fixture-output", 0)
    fault_doc = b'{"status":"INTERNAL_FAULT","error":{"name":"Error","message":"runtime internal fault"}}'
    fault = main_fix.prove(b"[]", fault_doc, 9)
    print(f"main OK T={ok['t']} proof_bytes={len(ok['receipt_obj']['seal']) // 2}, "
          f"INTERNAL_FAULT T={fault['t']} proof_bytes={len(fault['receipt_obj']['seal']) // 2}")

    # ------------------------------------------------------------------ VR-B1..B9
    g = main_fix
    store.add("accept-ok", "OK", "no fault; valid OK seal/receipt/region",
              {k: ok[k] for k in ("manifest", "receipt", "artifact", "output", "region")}, t=ok["t"])
    store.add("accept-internal-fault", "OK", "no fault; valid INTERNAL_FAULT outcome document",
              {k: fault[k] for k in ("manifest", "receipt", "artifact", "output", "region")}, t=fault["t"])

    # VR-B1: seal does not validate, valid structure.
    seal_last = ok["receipt_obj"]["seal"]
    late = seal_last[:-1] + ("1" if seal_last[-1] == "0" else "0")
    store.add("vr-b1-late-eval", "VR-B1",
              "VR-B1 only: one late proof byte (final PCS/opening evaluation) corrupted, valid ZKSP structure",
              {**{k: ok[k] for k in ("manifest", "artifact", "output", "region")},
               "receipt": g.with_receipt(ok, lambda r: r.update(seal=late))}, t=ok["t"])
    for lt in (5, 41):
        seal_bytes = bytearray(bytes.fromhex(seal_last))
        seal_bytes[5] = lt
        store.add(f"boundary-logt-{lt}", "VR-B1",
                  f"VR-B1 only: seal header log_t={lt} outside [6,40]; every receipt/region/output field valid",
                  {**{k: ok[k] for k in ("manifest", "artifact", "output", "region")},
                   "receipt": g.with_receipt(ok, lambda r, s=seal_bytes.hex(): r.update(seal=s))}, t=ok["t"])

    # VR-B2: one derived receipt field at a time.
    for name, key in [("artifact-hash", "artifact_hash"), ("input-hash", "input_hash"),
                      ("outbound-digest", "outbound_requests")]:
        store.add(f"vr-b2-{name}", "VR-B2",
                  f"VR-B2 only: receipt {key} disagrees with native derivation; seal/output/region valid",
                  {**{k: ok[k] for k in ("manifest", "artifact", "output", "region")},
                   "receipt": g.with_receipt(ok, lambda r, k=key: r.update(**{k: hex_flip(r[k])}))}, t=ok["t"])
    store.add("vr-b2-supplied-artifact", "VR-B2",
              "VR-B2 only: supplied artifact differs from bound region by one trailing byte",
              {**{k: ok[k] for k in ("manifest", "receipt", "output", "region")},
               "artifact": ok["artifact"] + b"!"}, t=ok["t"])
    store.add("vr-b2-extra-field", "VR-B2",
              "VR-B2 only: receipt has one extra non-claim field",
              {**{k: ok[k] for k in ("manifest", "artifact", "output", "region")},
               "receipt": g.with_receipt(ok, lambda r: r.update(extra_field="not-in-claim"))}, t=ok["t"])
    spaced = ok["receipt"].decode().replace(',"', ', "', 1).encode()
    store.add("vr-b2-receipt-spacing", "VR-B2",
              "VR-B2 only: non-canonical whitespace in receipt JSON",
              {**{k: ok[k] for k in ("manifest", "artifact", "output", "region")}, "receipt": spaced}, t=ok["t"])
    reordered = json.loads(ok["receipt"])
    items = list(reordered.items())
    items[0], items[1] = items[1], items[0]
    store.add("vr-b2-receipt-key-order", "VR-B2",
              "VR-B2 only: receipt keys reordered (non-canonical)",
              {**{k: ok[k] for k in ("manifest", "artifact", "output", "region")},
               "receipt": json.dumps(dict(items), separators=(",", ":")).encode()}, t=ok["t"])

    # VR-B3.
    store.add("vr-b3-unknown-image", "VR-B3",
              "VR-B3 only: receipt image_id valid 96-hex shape but wrong digest",
              {**{k: ok[k] for k in ("manifest", "artifact", "output", "region")},
               "receipt": g.with_receipt(ok, lambda r: r.update(image_id="11" * 48))}, t=ok["t"])

    # VR-B4.
    for v in (1, 3):
        store.add(f"vr-b4-v{v}", "VR-B4",
                  f"VR-B4 only: receipt v={v} on otherwise valid v2 schema",
                  {**{k: ok[k] for k in ("manifest", "artifact", "output", "region")},
                   "receipt": g.with_receipt(ok, lambda r, x=v: r.update(v=x))}, t=ok["t"])
    v1_hist = dict(json.loads(ok["receipt"]))
    v1_hist["v"] = 1
    v1_hist["step_limit"] = 1000000
    v1_hist["max_cycles"] = 1000000
    v1_hist["steps_used"] = 42
    v1_hist.pop("run_memory_limit")
    store.add("vr-b4-v1-historical-shape", "VR-B2",
              "v=1 historical receipt shape: strict v2 canonical parser rejects schema VR-B2 before version VR-B4",
              {**{k: ok[k] for k in ("manifest", "artifact", "output", "region")},
               "receipt": g.canonical(v1_hist)}, t=ok["t"])

    # VR-B5.
    outbound_cases = [
        ("outbound-spacing", b"[ ]", "whitespace in canonical outbound_bytes"),
        ("outbound-duplicate-key", b'{"a":1,"a":2}', "duplicate key in outbound_bytes"),
        ("outbound-not-array", b'{}', "outbound_bytes object instead of array"),
        ("outbound-nonobject-element", b'[1]', "outbound_bytes array element not an object"),
        ("outbound-nonutf8", b'\xff', "non-UTF8 outbound_bytes"),
        ("outbound-wrong-order", b'{"b":1,"a":2}', "non-canonical key order in outbound_bytes"),
    ]
    for name, ob, desc in outbound_cases:
        base = g.prove(ob, b"fixture-output", 0)
        store.add(f"vr-b5-{name}", "VR-B5",
                  f"VR-B5 only: {desc}; receipt outbound_requests digest matches those exact bytes",
                  {k: base[k] for k in ("manifest", "receipt", "artifact", "output", "region")}, t=base["t"])
    store.add("vr-b5-outbound-digest-shape", "VR-B5",
              "VR-B5 only: receipt outbound_requests is not 96 lowercase hex",
              {**{k: ok[k] for k in ("manifest", "artifact", "output", "region")},
               "receipt": g.with_receipt(ok, lambda r: r.update(outbound_requests="00"))}, t=ok["t"])

    # VR-B6.
    store.add("vr-b6-output-appended", "VR-B6",
              "VR-B6 only: one byte appended to supplied attested output",
              {**{k: ok[k] for k in ("manifest", "receipt", "artifact", "region")},
               "output": ok["output"] + b"!"}, t=ok["t"])
    flipped_out = bytearray(ok["output"])
    flipped_out[-1] ^= 1
    store.add("vr-b6-result-byte-flip", "VR-B6",
              "VR-B6 only: one bit flipped in supplied result bytes",
              {**{k: ok[k] for k in ("manifest", "receipt", "artifact", "region")},
               "output": bytes(flipped_out)}, t=ok["t"])

    # VR-B7.
    store.add("vr-b7-unknown-status", "VR-B7",
              "VR-B7 only: receipt status outside the pinned nine-value status image",
              {**{k: ok[k] for k in ("manifest", "artifact", "output", "region")},
               "receipt": g.with_receipt(ok, lambda r: r.update(status="NOT_A_STATUS"))}, t=ok["t"])
    store.add("vr-b7-outcome-disagree", "VR-B7",
              "VR-B7 only: non-OK outcome document status INTERNAL_FAULT disagrees with receipt status UNCAUGHT",
              {**{k: fault[k] for k in ("manifest", "artifact", "output", "region")},
               "receipt": g.with_receipt(fault, lambda r: r.update(status="UNCAUGHT"))}, t=fault["t"])

    # VR-B8.
    store.add("vr-b8-receipt-limit-plus1", "VR-B8",
              "VR-B8 only: receipt run_memory_limit +1 vs bound input region field 6",
              {**{k: ok[k] for k in ("manifest", "artifact", "output", "region")},
               "receipt": g.with_receipt(ok, lambda r: r.update(run_memory_limit=r["run_memory_limit"] + 1))}, t=ok["t"])
    region_flip = bytearray(ok["region"])
    region_flip[-1] ^= 1
    store.add("vr-b8-region-limit-flip", "VR-B8",
              "VR-B8 only: bound input region field 6 limit flipped vs receipt run_memory_limit",
              {**{k: ok[k] for k in ("manifest", "receipt", "artifact", "output")},
               "region": bytes(region_flip)}, t=ok["t"])

    # VR-B9.
    store.add("vr-b9-truncated-header", "VR-B9",
              "VR-B9 only: attested output truncated to 7-byte header",
              {**{k: ok[k] for k in ("manifest", "receipt", "artifact", "region")},
               "output": ok["output"][:7]}, t=ok["t"])
    over = len(ok["output"]) - 8 + 10
    bad_hdr = bytearray(ok["output"])
    bad_hdr[:8] = u64be(over)
    store.add("vr-b9-length-overrun", "VR-B9",
              "VR-B9 only: attested outbound length overrun by 10 bytes",
              {**{k: ok[k] for k in ("manifest", "receipt", "artifact", "region")},
               "output": bytes(bad_hdr)}, t=ok["t"])
    bad_hdr1 = bytearray(ok["output"])
    bad_hdr1[:8] = u64be(len(ok["output"]) - 8 + 1)
    store.add("vr-b9-length-overrun-1", "VR-B9",
              "VR-B9 only: attested outbound length overrun by exactly 1 byte",
              {**{k: ok[k] for k in ("manifest", "receipt", "artifact", "region")},
               "output": bytes(bad_hdr1)}, t=ok["t"])

    # IO-B8 on the verify-seal surface: a decodable, self-consistent manifest whose
    # VK uses the unsound `test` PCS profile (pcs_profile=1, pcs_t=1); receipt
    # image_id is updated to the new manifest self-hash so only IO-B8 can reject.
    m_iob8 = json.loads(ok["manifest"].decode("utf8"))
    vk_iob8 = bytearray(bytes.fromhex(m_iob8["backend"]["verifying_key"]))
    vk_iob8[-6] = 1  # pcs_profile = Test
    vk_iob8[-4:] = (1).to_bytes(4, "little")  # pcs_t = 1
    m_iob8["backend"]["verifying_key"] = vk_iob8.hex()
    man_iob8 = g.canonical(m_iob8)
    iid_iob8 = h(b"zksandbox/image/v1\0", man_iob8).hex()
    store.add("io-b8-verify-pin-profile", "IO-B8",
              "IO-B8 only: decodable VK with pcs_profile=test (unsound profile); manifest image_id and receipt consistent",
              {**{k: ok[k] for k in ("artifact", "output", "region")},
               "manifest": man_iob8, "receipt": g.with_receipt(ok, lambda r: r.update(image_id=iid_iob8))},
              t=ok["t"])

    # ------------------------------------------------------- verify-seal boundary rows
    # log_t = 6 exact backend minimum (real T=64 proof from the min_t fixture).
    mt = min_fix.prove(b"[]", b"minT-result-1234", 0)
    print(f"min_t OK T={mt['t']} proof_bytes={len(mt['receipt_obj']['seal']) // 2}")
    assert mt["t"] == 64
    store.add("boundary-logt-6-min-t", "OK",
              "boundary: log_t=6 (T=64) exact backend minimum accepts with a real ZKSP seal",
              {k: mt[k] for k in ("manifest", "receipt", "artifact", "output", "region")}, t=mt["t"])
    mt_seal = bytearray(bytes.fromhex(mt["receipt_obj"]["seal"]))
    mt_seal[5] = 5
    store.add("boundary-min-t-logt-5", "VR-B1",
              "boundary: min_t real proof with header log_t=5 below minimum rejects VR-B1",
              {**{k: mt[k] for k in ("manifest", "artifact", "output", "region")},
               "receipt": min_fix.with_receipt(mt, lambda r: r.update(seal=mt_seal.hex()))}, t=mt["t"])

    # Outbound / attested envelope length edges (canonical JSON arrays only).
    def outbound_of_len(n):
        # canonical JSON array containing one object with a padded string value
        body = b'[{"a":"' + b"x" * (n - 10) + b'"}]'
        assert len(body) == n
        return body
    for name, ob in [("empty", b"[]"), ("one-element", b"[{}]"),
                     ("u8edge-255", outbound_of_len(255)),
                     ("u8edge-256", outbound_of_len(256)),
                     ("1kib", outbound_of_len(1024))]:
        base = g.prove(ob, b"fixture-output", 0)
        store.add(f"boundary-outbound-{name}", "OK",
                  f"boundary: canonical outbound length={len(ob)} with real seal; attested envelope and u16-region length",
                  {k: base[k] for k in ("manifest", "receipt", "artifact", "output", "region")}, t=base["t"])
    # Seal length 95830 bytes already crosses the u16/u32 length edge.
    store.add("boundary-seal-u32-length", "OK",
              f"boundary: seal length={len(ok['receipt_obj']['seal']) // 2} bytes (>65535 u16 edge, <u32) with real seal",
              {k: ok[k] for k in ("manifest", "receipt", "artifact", "output", "region")}, t=ok["t"])

    # ------------------------------------------------------------------- IO-B1..B10
    # Helper to build a valid region for the main image with arbitrary input/seed/limit.
    def region_for(art, inp, seed=SEED0, limit=8192):
        return (u64be(len(art)) + art + u64be(len(inp)) + inp + seed + u64be(limit))

    base_art = main_fix.artifact
    base_region = region_for(base_art, b"fixture-input", limit=8192)

    # IO-B1 (UTF-8 public input, vector-loader boundary).
    store.bound("io-b1-nonutf8", "utf8_input", "IO-B1",
                "IO-B1 only: public input bytes are not well-formed UTF-8", {"input": b"\xff"})
    store.bound("boundary-io-b1-empty", "utf8_input", "OK",
                "boundary: empty public input is well-formed UTF-8", {"input": b""})
    store.bound("boundary-io-b1-1byte", "utf8_input", "OK",
                "boundary: 1-byte public input is well-formed UTF-8", {"input": b"x"})

    # IO-B2 (32-byte seed, vector-loader / CLI boundary).
    store.bound("io-b2-short-seed", "cli_seed", "IO-B2",
                "IO-B2 only: seed is 31 bytes instead of exactly 32", {"seed": b"a" * 31})
    store.bound("boundary-io-b2-exact-seed", "cli_seed", "OK",
                "boundary: seed is exactly 32 bytes", {"seed": SEED0})

    # IO-B3 / IO-B4 / IO-B5 / IO-B7 through the registry dispatch/prove path.
    bad_magic = bytearray(base_art); bad_magic[0] ^= 1
    store.bound("io-b3-bad-magic", "registry_prepare_prove", "IO-B3",
                "IO-B3 only: artifact magic corrupted; region rebuilt consistently",
                {"artifact": bytes(bad_magic), "region": region_for(bytes(bad_magic), b"fixture-input")})
    bad_ver = bytearray(base_art); bad_ver[8:10] = struct.pack(">H", 2)
    store.bound("io-b3-bad-version", "registry_prepare_prove", "IO-B3",
                "IO-B3 only: artifact_format_version=2 unsupported",
                {"artifact": bytes(bad_ver), "region": region_for(bytes(bad_ver), b"fixture-input")})
    store.bound("boundary-io-b3-valid-artifact", "registry_prepare_prove", "OK",
                "boundary: valid artifact and bound region",
                {"artifact": base_art, "region": base_region})
    bad_backend = base_art.replace(b'"backend":"rv64im"', b'"backend":"rv64ix"', 1)
    assert bad_backend != base_art
    store.bound("io-b4-unknown-artifact-backend", "registry_prepare_prove", "IO-B4",
                "IO-B4 only: artifact meta backend unknown to this module build",
                {"artifact": bad_backend, "region": region_for(bad_backend, b"fixture-input")})

    m_bad_lang = json.loads(main_fix.manifest.decode("utf8"))
    m_bad_lang["language"]["id"] = "py"
    store.bound("io-b4-unknown-language", "registry_manifest", "IO-B4",
                "IO-B4 only: manifest language.id unknown to this module build",
                {"manifest": g.canonical(m_bad_lang)})
    m_bad_spec = json.loads(main_fix.manifest.decode("utf8"))
    m_bad_spec["language"]["spec_version"] = "9.9.9"
    store.bound("io-b4-unsupported-spec", "registry_manifest", "IO-B4",
                "IO-B4 only: manifest language.spec_version unsupported",
                {"manifest": g.canonical(m_bad_spec)})
    store.bound("boundary-io-b4-valid-manifest", "registry_manifest", "OK",
                "boundary: valid manifest", {"manifest": main_fix.manifest})

    store.bound("io-b5-limit-zero", "registry_prepare_prove", "IO-B5",
                "IO-B5 only: run_memory_limit=0 is not a positive integer",
                {"artifact": base_art, "region": region_for(base_art, b"fixture-input", limit=0)})
    store.bound("io-b5-limit-ceiling-plus1", "registry_prepare_prove", "IO-B5",
                "IO-B5 only: run_memory_limit=8193 exceeds image ceiling 8192",
                {"artifact": base_art, "region": region_for(base_art, b"fixture-input", limit=8193)})
    store.bound("boundary-io-b5-limit-ceiling", "registry_prepare_prove", "OK",
                "boundary: run_memory_limit=8192 exactly equals the image ceiling",
                {"artifact": base_art, "region": region_for(base_art, b"fixture-input", limit=8192)})

    # IO-B6 (CLI max_input_bytes exact / +1, empty / 1-byte input).
    # Build a bundle whose max_input_bytes is 8, with consistent image_id/artifact
    # and artifact payload equal to runtime.elf (as CLI validate_bundle requires).
    elf_main = main_fix.path("guest.elf").read_bytes()
    m_small = json.loads(main_fix.manifest.decode("utf8"))
    m_small["limits"]["max_input_bytes"] = 8
    man_small = g.canonical(m_small)
    iid_small = h(b"zksandbox/image/v1\0", man_small).hex()
    meta_small = g.canonical({
        "backend": "rv64im", "language": "js",
        "compiler_image": "00" * 48, "image_id": iid_small,
        "payload_len": len(elf_main),
        "payload_sha384": sha384([elf_main]).hex(),
    })
    art_small = b"ZKSBART\x01" + struct.pack(">HH", 1, len(meta_small)) + meta_small + elf_main
    bundle_small = encode_bundle([
        ("runtime.elf", elf_main),
        ("manifest.json", man_small),
        ("vk.bin", main_fix.path("vk.bin").read_bytes()),
        ("artifact.bin", art_small),
    ])
    store.bound("boundary-io-b6-empty-input", "cli_input_limit", "OK",
                "boundary: empty public input under max_input_bytes=8",
                {"bundle": bundle_small, "input": b""})
    store.bound("boundary-io-b6-1byte-input", "cli_input_limit", "OK",
                "boundary: 1-byte public input under max_input_bytes=8",
                {"bundle": bundle_small, "input": b"x"})
    store.bound("boundary-io-b6-exact", "cli_input_limit", "OK",
                "boundary: input length=8 exactly equals max_input_bytes=8",
                {"bundle": bundle_small, "input": b"12345678"})
    store.bound("io-b6-max-plus1", "cli_input_limit", "IO-B6",
                "IO-B6 only: input length=9 exceeds max_input_bytes=8",
                {"bundle": bundle_small, "input": b"123456789"})

    # IO-B7 (compile dispatch unknown image / script over publish limit).
    store.bound("io-b7-unknown-image", "registry_resolve_compile", "IO-B7",
                "IO-B7 only: compile requested unknown image_id", {"image_id": "11" * 48, "script_len": 0})
    store.bound("io-b7-script-over-limit", "registry_resolve_compile", "IO-B7",
                "IO-B7 only: script length exceeds max_script_bytes=1048576",
                {"image_id": main_fix.image_id, "script_len": 1048577})
    store.bound("boundary-io-b7-script-exact", "registry_resolve_compile", "OK",
                "boundary: script length exactly equals max_script_bytes=1048576",
                {"image_id": main_fix.image_id, "script_len": 1048576})

    # IO-B8 (manifest profile strings + max-name profile boundary).
    for name, field, val in [
        ("bad-pcs", "pcs", "mock"),
        ("bad-pcs-profile", "pcs_profile", "test"),
        ("bad-hash-profile", "hash_profile", "sha256"),
        ("max-name-profile", "pcs_profile", "p" * 256),
    ]:
        m = json.loads(main_fix.manifest.decode("utf8"))
        m["backend"][field] = val
        store.bound(f"io-b8-{name}" if name != "max-name-profile" else "boundary-io-b8-max-name-profile",
                    "backend_profile", "IO-B8",
                    f"IO-B8 only: backend.{field} outside pinned set (len={len(val)})",
                    {"pcs": m["backend"]["pcs"],
                     "pcs_profile": m["backend"]["pcs_profile"],
                     "hash_profile": m["backend"]["hash_profile"]})
    store.bound("boundary-io-b8-valid-profile", "backend_profile", "OK",
                "boundary: pinned ligerito/provable-120/sha384 profile accepts",
                {"pcs": "ligerito", "pcs_profile": "provable-120", "hash_profile": "sha384"})

    # IO-B9 is retired in spec changelog 2026-12-18(e) (memory-width field removed).
    # IO-B10: memory64 flag bit 0x04 required by stage-3 validator.
    def wasm_mem(flag):
        payload = bytes([1, flag, 1])  # 1 memory, limits flag, min=1 page
        return b"\0asm\x01\0\0\0" + bytes([5, len(payload)]) + payload
    store.bound("io-b10-memory32", "wasm_validator", "IO-B10",
                "IO-B10 only: memory section limits flag lacks memory64 bit 0x04",
                {"wasm": wasm_mem(0x00)})
    store.bound("boundary-io-b10-memory64", "wasm_validator", "OK",
                "boundary: memory64 limits flag 0x04 accepts",
                {"wasm": wasm_mem(0x04)})

    # log_t=40 upper accept predicate (no 2^40 proof can be generated).
    seal40 = bytearray(bytes.fromhex(seal_last))
    seal40[5] = 40
    store.bound("boundary-logt-40-range-accept", "verifier_range", "OK",
                "boundary: log_t=40 accepted by the [6,40] seal header range predicate "
                "(proof validation fails afterwards; no 2^40 real proof exists)",
                {"manifest": ok["manifest"], "artifact": ok["artifact"], "output": ok["output"],
                 "region": ok["region"],
                 "receipt": g.with_receipt(ok, lambda r: r.update(seal=seal40.hex()))})

    corpus = {
        "schema": "f49d-single-fault-v2",
        "image_id": main_fix.image_id,
        "manifest_sha256": hashlib.sha256(main_fix.manifest).hexdigest(),
        "artifact_sha256": hashlib.sha256(main_fix.artifact).hexdigest(),
        "min_t_image_id": min_fix.image_id,
        "algorithm": "SHA-384 canonical image/artifact/input/output hashes; real ZKSP seals",
        "fixtures": {"main": {k: store.blob(v) if isinstance(v, bytes) else v
                              for k, v in main_fix.product.items()},
                     "min_t": {k: store.blob(v) if isinstance(v, bytes) else v
                               for k, v in min_fix.product.items()}},
        "blobs": store.blobs,
        "vectors": store.vectors,
        "boundary_vectors": store.boundary,
    }
    out_path = HERE / "corpus.json"
    out_path.write_text(json.dumps(corpus, indent=2, sort_keys=True) + "\n")
    print(f"corpus: {len(store.vectors)} verify-seal vectors ({len(main_fix.proofs) + len(min_fix.proofs)} real proofs), "
          f"{len(store.boundary)} boundary vectors, {len(store.blobs)} unique blobs, "
          f"{out_path.stat().st_size} bytes")


if __name__ == "__main__":
    main()
