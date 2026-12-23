use std::time::Instant;
fn main() {
    let n: usize = std::env::args().nth(1).unwrap().parse().unwrap();
    let t = Instant::now();
    let mut v: Vec<u8> = vec![0u8; n];
    for i in 0..v.len() { v[i] = (i % 251) as u8; }
    let mut sum: u64 = 0;
    for &b in &v { sum = sum.wrapping_add(b as u64); }
    let q = (n as u64) / 251; let r = (n as u64) % 251;
    let want = q * 31375 + r * (r - 1) / 2;
    println!("sum={} want={} ok={} wall={:.2}s", sum, want, sum == want, t.elapsed().as_secs_f64());
}
