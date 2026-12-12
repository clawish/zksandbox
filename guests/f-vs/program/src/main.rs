//! F-VS vertical-slice guest for zksandbox.
//!
//! Hand-written RV32IM guest (no JS, no bundler, no WASM stage) whose only job is to
//! answer F-VS's questions:
//!   1. can the guest commit an arbitrary structured claim as public output?
//!   2. is any cycle/gas quantity observable from inside the guest?
//!   3. does a non-zero exit code survive into the seal and still verify?
//!
//! Input frames, in order:
//!   frame 0 = artifact bytes   (stands in for a compiled artifact)
//!   frame 1 = input bytes      (program input; leading 0xFF selects a non-zero status)
//!   frame 2 = seed             (32 bytes)
//!
//! Public output = claim JSON, then the program output bytes.

#![no_main]

zkdtvm_guest::entrypoint!(main);

use sha2::{Digest, Sha256};

fn sha256(parts: &[&[u8]]) -> [u8; 32] {
    let mut h = Sha256::new();
    for p in parts {
        h.update(p);
    }
    h.finalize().into()
}

fn hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push(HEX[(b >> 4) as usize] as char);
        s.push(HEX[(b & 15) as usize] as char);
    }
    s
}

pub fn main() {
    let artifact = zkdtvm_guest::io::read_vec();
    let input = zkdtvm_guest::io::read_vec();
    let seed = zkdtvm_guest::io::read_vec();

    // ---- the micro-program: a handful of arithmetic ops and a string result ----
    let mut acc: u32 = 0x1234_5678;
    for b in input.iter() {
        acc = acc.wrapping_mul(31).wrapping_add(*b as u32);
    }
    let out = format!("zksandbox-fvs:{}", acc);

    // ---- claim tuple ----
    let artifact_hash = sha256(&[&artifact]);
    let input_hash = sha256(&[&input, &seed]);
    let output_hash = sha256(&[out.as_bytes()]);
    let outbound_hash = sha256(&[&[]]); // no outbound requests in this slice

    // F-VS question 2: there is no cycle-counter syscall in the guest ABI, so the guest
    // cannot observe its own gas. Committed as 0; see guests/NOTES.md.
    let gas_used: u64 = 0;

    // F-VS question 3: status is expressed as the guest exit code.
    let status: u8 = if input.first() == Some(&0xFF) { 7 } else { 0 };

    // image_id is NOT committed by the guest: it is bound by the trusted SealKey instead.
    let claim = format!(
        "{{\"artifact_hash\":\"{}\",\"gas_used\":{},\"image_id\":\"{}\",\"input_hash\":\"{}\",\
         \"outbound_requests\":\"{}\",\"output_hash\":\"{}\",\"status\":{}}}",
        hex(&artifact_hash),
        gas_used,
        "0".repeat(64),
        hex(&input_hash),
        hex(&outbound_hash),
        hex(&output_hash),
        status
    );

    zkdtvm_guest::io::commit_slice(claim.as_bytes());
    zkdtvm_guest::io::commit_slice(out.as_bytes());

    if status != 0 {
        zkdtvm_guest::syscall_halt(status);
    }
}
