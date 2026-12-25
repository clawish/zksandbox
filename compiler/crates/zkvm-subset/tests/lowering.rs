use std::path::PathBuf;
use std::process::Command;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn lower(src: &str, out_name: &str) -> Vec<u8> {
    let root = root();
    let script = root.join("tools/lower/lower.mjs");
    let tmp_src = std::env::temp_dir().join(format!("zkvm-lower-{}-{src_name}.js", std::process::id(), src_name = out_name));
    let tmp_out = std::env::temp_dir().join(format!("zkvm-lower-{}-{out_name}.wasm", std::process::id()));
    std::fs::write(&tmp_src, src).unwrap();
    let st = Command::new("node")
        .arg(&script)
        .arg(&tmp_src)
        .arg(&tmp_out)
        .status()
        .expect("spawn node lower");
    assert!(st.success(), "lowering failed for {out_name}");
    let bytes = std::fs::read(&tmp_out).unwrap();
    let _ = std::fs::remove_file(&tmp_src);
    let _ = std::fs::remove_file(&tmp_out);
    bytes
}

#[test]
fn lowers_fib_fixture_canonically_and_deterministically() {
    let src = std::fs::read_to_string(root().join("crates/zkvm-subset/tests/fixtures/lower/fib.js")).unwrap();
    let a = lower(&src, "fib_a");
    let b = lower(&src, "fib_b");
    assert_eq!(a, b, "lowering is not byte-identical across runs");
    zkvm_wasm::validate(&a).expect("canonical wasm validation");
    // sections present: type(1), function(3), memory(5), global(6), export(7), code(10) in order
    let secs = zkvm_wasm::parse_sections(&a).unwrap();
    let ids: Vec<u8> = secs.iter().map(|(id, _)| *id).collect();
    assert_eq!(ids, vec![1, 3, 5, 6, 7, 10, 0]);
    let custom = secs.last().unwrap();
    assert_eq!(custom.0, 0);
    assert!(custom.1.windows(10).any(|w| w == b".zksandbox"));
    assert!(zkvm_wasm::parse_sections(&a).unwrap().iter().any(|(id, p)| *id == 7 && p.windows(3).any(|w| w == b"fib")));
}

#[test]
fn lowered_wasm_executes_in_node_reference_engine() {
    let src = "function fib(n) {\n  if (n < 2) { return n; }\n  return fib(n - 1) + fib(n - 2);\n}\nfunction add(a, b) { return a + b; }\nlet result = add(fib(10), 1);\n";
    let bytes = lower(src, "exec");
    let wasm_path = std::env::temp_dir().join(format!("zkvm-lower-exec-{}.wasm", std::process::id()));
    std::fs::write(&wasm_path, &bytes).unwrap();
    let js = format!(
        "const fs=require('fs');WebAssembly.instantiate(fs.readFileSync('{}')).then(({{instance}})=>{{\
         const e=instance.exports;if(e.add(2,3)!==5)process.exit(3);if(e.fib(10)!==55)process.exit(4);e._start();\
         }}).catch(e=>{{console.error(e);process.exit(2)}});",
        wasm_path.display()
    );
    let out = Command::new("node").arg("-e").arg(js).output().expect("node exec");
    let _ = std::fs::remove_file(&wasm_path);
    assert!(out.status.success(), "node reference failed: {}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn lowering_rejects_unsupported_constructs_with_nonzero_exit() {
    let root = root();
    let script = root.join("tools/lower/lower.mjs");
    let src = std::env::temp_dir().join(format!("zkvm-lower-bad-{}.js", std::process::id()));
    std::fs::write(&src, "const s = class {};").unwrap();
    let out = Command::new("node").arg(&script).arg(&src).arg("/tmp/nope.wasm").output().unwrap();
    let _ = std::fs::remove_file(&src);
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("lower error"));
    assert!(err.contains("line "), "diagnostic should carry a line: {err}");
}

#[test]
fn lowers_for_while_do_break_continue_and_executes() {
    let src = r#"
function sumTo(n) {
  let s = 0;
  for (let i = 0; i <= n; i = i + 1) { s = s + i; }
  return s;
}
function skip(n) {
  let s = 0;
  let i = 0;
  while (i < n) {
    i = i + 1;
    if (i == 3) { continue; }
    if (i > 5) { break; }
    s = s + i;
  }
  return s;
}
function dow(n) {
  let i = 0;
  let s = 0;
  do { i = i + 1; s = s + i; } while (i < n);
  return s;
}
"#;
    let bytes = lower(src, "loops");
    zkvm_wasm::validate(&bytes).expect("canonical wasm");
    let p = std::env::temp_dir().join(format!("zkvm-lower-loops-{}.wasm", std::process::id()));
    std::fs::write(&p, &bytes).unwrap();
    let js = format!(
        "const fs=require('fs');WebAssembly.instantiate(fs.readFileSync('{}')).then(({{instance}})=>{{\
         const e=instance.exports;\
         if(e.sumTo(10)!==55)process.exit(3);\
         if(e.skip(10)!==12)process.exit(4);\
         if(e.dow(5)!==15)process.exit(5);\
         }}).catch(e=>{{console.error(e);process.exit(2)}});",
        p.display()
    );
    let out = std::process::Command::new("node").arg("-e").arg(js).output().unwrap();
    let _ = std::fs::remove_file(&p);
    assert!(out.status.success(), "node reference failed: {}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn lowers_logical_conditional_compound_and_update() {
    let src = r#"
function choose(a, b, flag) {
  return flag == 1 ? a + b : a - b;
}
function logic(a, b) {
  let ok = (a < b) && (b < 10);
  let alt = (a == 99) || (b == 5);
  return ok == alt ? 1 : 0;
}
function acc(n) {
  let s = 0;
  for (let i = 1; i <= n; i++) { s += i; }
  let x = 10;
  let y = x--;
  let z = --x;
  return s + y + z;
}
"#;
    let bytes = lower(src, "exprs");
    zkvm_wasm::validate(&bytes).expect("canonical wasm");
    let p = std::env::temp_dir().join(format!("zkvm-lower-exprs-{}.wasm", std::process::id()));
    std::fs::write(&p, &bytes).unwrap();
    let js = format!(
        "const fs=require('fs');WebAssembly.instantiate(fs.readFileSync('{}')).then(({{instance}})=>{{\
         const e=instance.exports;\
         if(e.choose(3,4,1)!==7)process.exit(3);\
         if(e.choose(3,4,0)!==-1)process.exit(4);\
         if(e.logic(2,5)!==1)process.exit(5);\
         if(e.acc(4)!==10+10+8)process.exit(6);\
         }}).catch(e=>{{console.error(e);process.exit(2)}});",
        p.display()
    );
    let out = std::process::Command::new("node").arg("-e").arg(js).output().unwrap();
    let _ = std::fs::remove_file(&p);
    assert!(out.status.success(), "node reference failed: {}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn lowers_i32_bitwise_and_compound() {
    let src = r#"
function bitcheck(a, b) {
  let x = (a < b) & (b < 10);
  x |= (a == 1);
  x ^= (b == 99);
  if (x == (a == 1)) { return 1; }
  return 0;
}
function shiftcheck(a, b) {
  let one = (a < 10) & (b < 10);
  let y = one << one;
  if ((y >> one) == one) { return 1; }
  return 0;
}
function notcheck(a, b) {
  let x = (a < b) & (b < 10);
  let y = ~x;
  if ((y & (a < b)) == (b < 0)) { return 1; }
  return 0;
}
"#;
    let bytes = lower(src, "bitwise");
    zkvm_wasm::validate(&bytes).expect("canonical wasm");
    let p = std::env::temp_dir().join(format!("zkvm-lower-bitwise-{}.wasm", std::process::id()));
    std::fs::write(&p, &bytes).unwrap();
    let js = format!(
        "const fs=require('fs');WebAssembly.instantiate(fs.readFileSync('{}')).then(({{instance}})=>{{\
         const e=instance.exports;\
         if(e.bitcheck(1,2)!==1)process.exit(3);\
         if(e.shiftcheck(5,6)!==1)process.exit(4);\
         if(e.notcheck(1,2)!==1)process.exit(5);\
         }}).catch(e=>{{console.error(e);process.exit(2)}});",
        p.display()
    );
    let out = std::process::Command::new("node").arg("-e").arg(js).output().unwrap();
    let _ = std::fs::remove_file(&p);
    assert!(out.status.success(), "node reference failed: {}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn lowers_f64_remainder_truncating_sign_of_dividend() {
    let src = r#"
function rem(a, b) { return a % b; }
function remAcc(a, b) { let x = a; x %= b; return x; }
"#;
    let bytes = lower(src, "rem");
    zkvm_wasm::validate(&bytes).expect("canonical wasm");
    let p = std::env::temp_dir().join(format!("zkvm-lower-rem-{}.wasm", std::process::id()));
    std::fs::write(&p, &bytes).unwrap();
    let js = format!(
        "const fs=require('fs');WebAssembly.instantiate(fs.readFileSync('{}')).then(({{instance}})=>{{\
         const e=instance.exports; const eq=(a,b)=>Math.abs(a-b)<1e-12;\
         if(!eq(e.rem(7,3),1))process.exit(3);\
         if(!eq(e.rem(-7,2),-1))process.exit(4);\
         if(!eq(e.rem(7,-2),1))process.exit(5);\
         if(!eq(e.rem(-7,-2),-1))process.exit(6);\
         if(!eq(e.remAcc(-7,2),-1))process.exit(7);\
         }}).catch(e=>{{console.error(e);process.exit(2)}});",
        p.display()
    );
    let out = std::process::Command::new("node").arg("-e").arg(js).output().unwrap();
    let _ = std::fs::remove_file(&p);
    assert!(out.status.success(), "node reference failed: {}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn lowers_default_parameter_literals_by_call_site_desugaring() {
    let src = r#"
function scale(x, k = 2, b = 0.5) { return x * k + b; }
function one() { return scale(3); }
function two() { return scale(3, 10); }
function three() { return scale(3, 10, 1); }
function total() { return one() + two() + three(); }
"#;
    let bytes = lower(src, "defaults");
    zkvm_wasm::validate(&bytes).expect("canonical wasm");
    let p = std::env::temp_dir().join(format!("zkvm-lower-defaults-{}.wasm", std::process::id()));
    std::fs::write(&p, &bytes).unwrap();
    let js = format!(
        "const fs=require('fs');WebAssembly.instantiate(fs.readFileSync('{}')).then(({{instance}})=>{{\
         const e=instance.exports; const eq=(a,b)=>Math.abs(a-b)<1e-12;\
         if(!eq(e.one(),6.5))process.exit(3);\
         if(!eq(e.two(),30.5))process.exit(4);\
         if(!eq(e.three(),31))process.exit(5);\
         if(!eq(e.total(),68))process.exit(6);\
         }}).catch(e=>{{console.error(e);process.exit(2)}});",
        p.display()
    );
    let out = std::process::Command::new("node").arg("-e").arg(js).output().unwrap();
    let _ = std::fs::remove_file(&p);
    assert!(out.status.success(), "node reference failed: {}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn lowers_block_scoped_shadowing_with_distinct_locals() {
    let src = r#"
function shadow(x) {
  let y = x;
  { let y = 10; x = x + y; }
  for (let i = 1; i <= 3; i++) { let y = i; x = x + y; }
  { let i = 100; x = x + i; }
  return x + y;
}
"#;
    let bytes = lower(src, "shadow");
    zkvm_wasm::validate(&bytes).expect("canonical wasm");
    let p = std::env::temp_dir().join(format!("zkvm-lower-shadow-{}.wasm", std::process::id()));
    std::fs::write(&p, &bytes).unwrap();
    let js = format!(
        "const fs=require('fs');WebAssembly.instantiate(fs.readFileSync('{}')).then(({{instance}})=>{{\
         const e=instance.exports;\
         if(e.shadow(5)!==126)process.exit(3);\
         }}).catch(e=>{{console.error(e);process.exit(2)}});",
        p.display()
    );
    let out = std::process::Command::new("node").arg("-e").arg(js).output().unwrap();
    let _ = std::fs::remove_file(&p);
    assert!(out.status.success(), "node reference failed: {}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn lowers_array_literals_index_get_set_and_length() {
    let src = r#"
function sum() {
  let a = [10, 20, 30, 40];
  let s = 0;
  for (let i = 0; i < a.length; i = i + 1) { s = s + a[i]; }
  return s;
}
function mutate() {
  let a = [1, 2, 3];
  a[1] = 7;
  let b = a[1] + a.length;
  a[0] = b;
  return a[0] * 100 + a[2];
}
function allocs() {
  let a = [1, 2];
  let b = [3, 4];
  return (a[0] + b[1]) * 10 + a.length;
}
"#;
    let bytes = lower(src, "arrays");
    zkvm_wasm::validate(&bytes).expect("canonical wasm");
    let p = std::env::temp_dir().join(format!("zkvm-lower-arrays-{}.wasm", std::process::id()));
    std::fs::write(&p, &bytes).unwrap();
    let js = format!(
        "const fs=require('fs');WebAssembly.instantiate(fs.readFileSync('{}')).then(({{instance}})=>{{\
         const e=instance.exports;\
         if(e.sum()!==100)process.exit(3);\
         if(e.mutate()!==1003)process.exit(4);\
         if(e.allocs()!==52)process.exit(5);\
         }}).catch(e=>{{console.error(e);process.exit(2)}});",
        p.display()
    );
    let out = std::process::Command::new("node").arg("-e").arg(js).output().unwrap();
    let _ = std::fs::remove_file(&p);
    assert!(out.status.success(), "node reference failed: {}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn lowers_flat_array_destructuring_for_known_arrays() {
    let src = r#"
function f() {
  let a = [4, 5, 6];
  const [x, , z] = a;
  let [p, q] = [x + 1, z + 1];
  return p * 100 + q;
}
"#;
    let bytes = lower(src, "destr");
    zkvm_wasm::validate(&bytes).expect("canonical wasm");
    let p = std::env::temp_dir().join(format!("zkvm-lower-destr-{}.wasm", std::process::id()));
    std::fs::write(&p, &bytes).unwrap();
    let js = format!(
        "const fs=require('fs');WebAssembly.instantiate(fs.readFileSync('{}')).then(({{instance}})=>{{\
         if(instance.exports.f()!==507)process.exit(3);\
         }}).catch(e=>{{console.error(e);process.exit(2)}});",
        p.display()
    );
    let out = std::process::Command::new("node").arg("-e").arg(js).output().unwrap();
    let _ = std::fs::remove_file(&p);
    assert!(out.status.success(), "node reference failed: {}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn traps_on_dynamic_array_bounds_and_allows_in_range() {
    let src = r#"
function ok(n) { let a = [1, 2, 3]; return a[n]; }
function badGet(n) { let a = [1, 2, 3]; return a[n]; }
function badSet(n, v) { let a = [1, 2, 3]; a[n] = v; return a[0]; }
"#;
    let bytes = lower(src, "bounds");
    zkvm_wasm::validate(&bytes).expect("canonical wasm");
    let p = std::env::temp_dir().join(format!("zkvm-lower-bounds-{}.wasm", std::process::id()));
    std::fs::write(&p, &bytes).unwrap();
    let js = format!(
        "const fs=require('fs');WebAssembly.instantiate(fs.readFileSync('{}')).then(({{instance}})=>{{\
         const e=instance.exports; const traps=(fn)=>{{try{{fn();return false;}}catch(err){{return err instanceof WebAssembly.RuntimeError;}}}};\
         if(e.ok(2)!==3)process.exit(3);\
         if(!traps(()=>e.badGet(3)))process.exit(4);\
         if(!traps(()=>e.badGet(-1)))process.exit(5);\
         if(!traps(()=>e.badSet(3, 9)))process.exit(6);\
         }}).catch(e=>{{console.error(e);process.exit(2)}});",
        p.display()
    );
    let out = std::process::Command::new("node").arg("-e").arg(js).output().unwrap();
    let _ = std::fs::remove_file(&p);
    assert!(out.status.success(), "node reference failed: {}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn lowers_rest_parameters_as_packed_fixed_array() {
    let src = r#"
function g(a, ...rest) {
  let s = 0;
  for (let i = 0; i < rest.length; i++) { s += rest[i]; }
  return a * 1000 + s;
}
function h(...xs) {
  if (xs.length == 0) { return -1; }
  return xs[0] * 10 + xs[xs.length - 1];
}
function callg() { return g(1, 2, 3, 4); }
function callg0() { return g(5); }
function callh() { return h(); }
function callh2() { return h(2, 3, 4); }
"#;
    let bytes = lower(src, "rest");
    zkvm_wasm::validate(&bytes).expect("canonical wasm");
    let p = std::env::temp_dir().join(format!("zkvm-lower-rest-{}.wasm", std::process::id()));
    std::fs::write(&p, &bytes).unwrap();
    let js = format!(
        "const fs=require('fs');WebAssembly.instantiate(fs.readFileSync('{}')).then(({{instance}})=>{{\
         const e=instance.exports;\
         if(e.callg()!==1009)process.exit(3);\
         if(e.callg0()!==5000)process.exit(4);\
         if(e.callh()!==-1)process.exit(5);\
         if(e.callh2()!==24)process.exit(6);\
         }}).catch(e=>{{console.error(e);process.exit(2)}});",
        p.display()
    );
    let out = std::process::Command::new("node").arg("-e").arg(js).output().unwrap();
    let _ = std::fs::remove_file(&p);
    assert!(out.status.success(), "node reference failed: {}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn lowers_object_literals_property_get_set_and_shapes() {
    let src = r#"
function obj() { let p = {x: 1, y: 2}; p.x = p.x + p.y; return p.x * 100 + p.y; }
function two() { let a = {k: 5}; let b = {k: 7, m: 1}; return a.k * 100 + b.k * 10 + b.m; }
function shorthand(v) { let p = {v}; return p.v + 1; }
"#;
    let bytes = lower(src, "records");
    zkvm_wasm::validate(&bytes).expect("canonical wasm");
    let p = std::env::temp_dir().join(format!("zkvm-lower-records-{}.wasm", std::process::id()));
    std::fs::write(&p, &bytes).unwrap();
    let js = format!(
        "const fs=require('fs');WebAssembly.instantiate(fs.readFileSync('{}')).then(({{instance}})=>{{\
         const e=instance.exports;\
         if(e.obj()!==302)process.exit(3);\
         if(e.two()!==571)process.exit(4);\
         if(e.shorthand(41)!==42)process.exit(5);\
         }}).catch(e=>{{console.error(e);process.exit(2)}});",
        p.display()
    );
    let out = std::process::Command::new("node").arg("-e").arg(js).output().unwrap();
    let _ = std::fs::remove_file(&p);
    assert!(out.status.success(), "node reference failed: {}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn lowers_flat_record_destructuring_for_fixed_shapes() {
    let src = r#"
function f() { let p = {x: 3, y: 4}; const {x, y} = p; let {x: a} = {x: 9}; return x * 100 + y * 10 + a; }
"#;
    let bytes = lower(src, "recdestr");
    zkvm_wasm::validate(&bytes).expect("canonical wasm");
    let p = std::env::temp_dir().join(format!("zkvm-lower-recdestr-{}.wasm", std::process::id()));
    std::fs::write(&p, &bytes).unwrap();
    let js = format!(
        "const fs=require('fs');WebAssembly.instantiate(fs.readFileSync('{}')).then(({{instance}})=>{{\
         if(instance.exports.f()!==349)process.exit(3);\
         }}).catch(e=>{{console.error(e);process.exit(2)}});",
        p.display()
    );
    let out = std::process::Command::new("node").arg("-e").arg(js).output().unwrap();
    let _ = std::fs::remove_file(&p);
    assert!(out.status.success(), "node reference failed: {}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn lowers_array_push_pop_with_doubling_growth() {
    let src = r#"
function basic() {
  let a = [1, 2];
  let n = a.push(3);
  let p = a.pop();
  a.push(10);
  return n * 1000 + p * 10 + a[2];
}
function grow() {
  let a = [];
  for (let i = 0; i < 100; i++) { a.push(i); }
  let s = 0;
  for (let i = 0; i < a.length; i++) { s += a[i]; }
  return a.length * 10000 + s;
}
"#;
    let bytes = lower(src, "pushpop");
    zkvm_wasm::validate(&bytes).expect("canonical wasm");
    let p = std::env::temp_dir().join(format!("zkvm-lower-pushpop-{}.wasm", std::process::id()));
    std::fs::write(&p, &bytes).unwrap();
    let js = format!(
        "const fs=require('fs');WebAssembly.instantiate(fs.readFileSync('{}')).then(({{instance}})=>{{\
         const e=instance.exports;\
         if(e.basic()!==3040)process.exit(3);\
         if(e.grow()!==1004950)process.exit(4);\
         }}).catch(e=>{{console.error(e);process.exit(2)}});",
        p.display()
    );
    let out = std::process::Command::new("node").arg("-e").arg(js).output().unwrap();
    let _ = std::fs::remove_file(&p);
    assert!(out.status.success(), "node reference failed: {}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn lowers_for_of_over_arrays_with_break_continue() {
    let src = r#"
function f() {
  let a = [1, 2, 3, 4, 5, 6];
  let s = 0;
  for (const x of a) { s += x; }
  let t = 0;
  for (let y of a) {
    if (y == 3) { continue; }
    if (y > 5) { break; }
    t += y;
  }
  return s * 100 + t;
}
"#;
    let bytes = lower(src, "forof");
    zkvm_wasm::validate(&bytes).expect("canonical wasm");
    let p = std::env::temp_dir().join(format!("zkvm-lower-forof-{}.wasm", std::process::id()));
    std::fs::write(&p, &bytes).unwrap();
    let js = format!(
        "const fs=require('fs');WebAssembly.instantiate(fs.readFileSync('{}')).then(({{instance}})=>{{\
         if(instance.exports.f()!==2112)process.exit(3);\
         }}).catch(e=>{{console.error(e);process.exit(2)}});",
        p.display()
    );
    let out = std::process::Command::new("node").arg("-e").arg(js).output().unwrap();
    let _ = std::fs::remove_file(&p);
    assert!(out.status.success(), "node reference failed: {}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn lowers_string_literals_concat_template_and_byte_length() {
    let src = r#"
function s() { let a = "hello"; let b = " world"; let c = a + b; return c.length; }
function tmpl() { let name = "arche"; let t = `hi ${name}!`; return t.length; }
function bytes() { let x = "árche"; return x.length; }
"#;
    let bytes = lower(src, "strings");
    zkvm_wasm::validate(&bytes).expect("canonical wasm");
    let p = std::env::temp_dir().join(format!("zkvm-lower-strings-{}.wasm", std::process::id()));
    std::fs::write(&p, &bytes).unwrap();
    let js = format!(
        "const fs=require('fs');WebAssembly.instantiate(fs.readFileSync('{}')).then(({{instance}})=>{{\
         const e=instance.exports;\
         if(e.s()!==11)process.exit(3);\
         if(e.tmpl()!==9)process.exit(4);\
         if(e.bytes()!==6)process.exit(5);\
         }}).catch(e=>{{console.error(e);process.exit(2)}});",
        p.display()
    );
    let out = std::process::Command::new("node").arg("-e").arg(js).output().unwrap();
    let _ = std::fs::remove_file(&p);
    assert!(out.status.success(), "node reference failed: {}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn lowers_string_concat_tostring_valueof_methods() {
    let src = r#"
function f() {
  let a = "ab"; let b = "cd";
  let c = a.concat(b, "ef");
  let d = c.toString();
  let e = c.valueOf();
  return c.length + d.length * 10 + e.length * 100;
}
"#;
    let bytes = lower(src, "strmethods");
    zkvm_wasm::validate(&bytes).expect("canonical wasm");
    let p = std::env::temp_dir().join(format!("zkvm-lower-strmethods-{}.wasm", std::process::id()));
    std::fs::write(&p, &bytes).unwrap();
    let js = format!(
        "const fs=require('fs');WebAssembly.instantiate(fs.readFileSync('{}')).then(({{instance}})=>{{\
         if(instance.exports.f()!==666)process.exit(3);\
         }}).catch(e=>{{console.error(e);process.exit(2)}});",
        p.display()
    );
    let out = std::process::Command::new("node").arg("-e").arg(js).output().unwrap();
    let _ = std::fs::remove_file(&p);
    assert!(out.status.success(), "node reference failed: {}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn lowers_math_whitelist_calls_and_constants() {
    let src = r#"
function f() {
  let a = Math.abs(-2.5) + Math.floor(2.9) + Math.ceil(2.1) + Math.trunc(-2.9);
  let r = Math.round(-0.5) + Math.round(2.5);
  let s = Math.sign(-3) + Math.sign(4) + Math.sign(0);
  let mm = Math.min(5, 2, 9) * 10 + Math.max(5, 2, 9);
  return a * 1000 + r * 100 + s * 10 + mm + Math.PI * 0 + Math.E * 0 + Math.sqrt(9) * 0 + Math.sqrt(16);
}
"#;
    let bytes = lower(src, "math");
    zkvm_wasm::validate(&bytes).expect("canonical wasm");
    let p = std::env::temp_dir().join(format!("zkvm-lower-math-{}.wasm", std::process::id()));
    std::fs::write(&p, &bytes).unwrap();
    let js = format!(
        "const fs=require('fs');WebAssembly.instantiate(fs.readFileSync('{}')).then(({{instance}})=>{{\
         const v=instance.exports.f(); if(Math.abs(v-5833)>1e-9)process.exit(3);\
         }}).catch(e=>{{console.error(e);process.exit(2)}});",
        p.display()
    );
    let out = std::process::Command::new("node").arg("-e").arg(js).output().unwrap();
    let _ = std::fs::remove_file(&p);
    assert!(out.status.success(), "node reference failed: {}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn lowers_boolean_number_conversions_and_number_predicates() {
    let src = r#"
function f() {
  let b = 0;
  if (Boolean(2)) { b += 1; }
  if (!Boolean(0)) { b += 10; }
  if (!Boolean(0 / 0)) { b += 100; }
  if (!Boolean("")) { b += 1000; }
  let n = Number(3) + Number(4);
  let t = 0;
  if (Number.isInteger(3)) { t += 1; }
  if (!Number.isInteger(3.5)) { t += 10; }
  if (Number.isNaN(0 / 0)) { t += 100; }
  if (Number.isFinite(1)) { t += 1000; }
  if (!Number.isFinite(1 / 0)) { t += 10000; }
  return b * 1000 + n * 100 + t + Number.EPSILON * 0;
}
"#;
    let bytes = lower(src, "conversions");
    zkvm_wasm::validate(&bytes).expect("canonical wasm");
    let p = std::env::temp_dir().join(format!("zkvm-lower-conversions-{}.wasm", std::process::id()));
    std::fs::write(&p, &bytes).unwrap();
    let js = format!(
        "const fs=require('fs');WebAssembly.instantiate(fs.readFileSync('{}')).then(({{instance}})=>{{\
         if(instance.exports.f()!==1122811)process.exit(3);\
         }}).catch(e=>{{console.error(e);process.exit(2)}});",
        p.display()
    );
    let out = std::process::Command::new("node").arg("-e").arg(js).output().unwrap();
    let _ = std::fs::remove_file(&p);
    assert!(out.status.success(), "node reference failed: {}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn lowers_string_byte_indexing_and_traps_out_of_range() {
    let src = r#"
function f() { let s = "ABC"; let u = "é"; return s[1] * 1000000 + s[0] * 10000 + u[0] * 100 + u[1]; }
function bad(n) { let s = "ABC"; return s[n]; }
"#;
    let bytes = lower(src, "stridx");
    zkvm_wasm::validate(&bytes).expect("canonical wasm");
    let p = std::env::temp_dir().join(format!("zkvm-lower-stridx-{}.wasm", std::process::id()));
    std::fs::write(&p, &bytes).unwrap();
    let js = format!(
        "const fs=require('fs');WebAssembly.instantiate(fs.readFileSync('{}')).then(({{instance}})=>{{\
         const e=instance.exports; if(e.f()!==66669669)process.exit(3);\
         let ok=false; try{{e.bad(3);}}catch(err){{ok=err instanceof WebAssembly.RuntimeError;}} if(!ok)process.exit(4);\
         }}).catch(e=>{{console.error(e);process.exit(2)}});",
        p.display()
    );
    let out = std::process::Command::new("node").arg("-e").arg(js).output().unwrap();
    let _ = std::fs::remove_file(&p);
    assert!(out.status.success(), "node reference failed: {}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn lowers_string_startswith_endswith_predicates() {
    let src = r#"
function f() {
  let s = "hello";
  let r = 0;
  if (s.startsWith("he")) { r += 1; }
  if (!s.startsWith("lo")) { r += 10; }
  if (s.endsWith("lo")) { r += 100; }
  if (!s.endsWith("he")) { r += 1000; }
  return r;
}
"#;
    let bytes = lower(src, "stredge");
    zkvm_wasm::validate(&bytes).expect("canonical wasm");
    let p = std::env::temp_dir().join(format!("zkvm-lower-stredge-{}.wasm", std::process::id()));
    std::fs::write(&p, &bytes).unwrap();
    let js = format!(
        "const fs=require('fs');WebAssembly.instantiate(fs.readFileSync('{}')).then(({{instance}})=>{{\
         if(instance.exports.f()!==1111)process.exit(3);\
         }}).catch(e=>{{console.error(e);process.exit(2)}});",
        p.display()
    );
    let out = std::process::Command::new("node").arg("-e").arg(js).output().unwrap();
    let _ = std::fs::remove_file(&p);
    assert!(out.status.success(), "node reference failed: {}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn lowers_string_includes_indexof() {
    let src = r#"
function f() {
  let s = "hello world";
  let r = 0;
  if (s.includes("lo w")) { r += 1; }
  if (!s.includes("xyz")) { r += 10; }
  if (s.indexOf("world") == 6) { r += 100; }
  if (s.indexOf("o") == 4) { r += 1000; }
  if (s.indexOf("zz") == -1) { r += 10000; }
  if (s.indexOf("") == 0) { r += 100000; }
  return r;
}
"#;
    let bytes = lower(src, "strfind");
    zkvm_wasm::validate(&bytes).expect("canonical wasm");
    let p = std::env::temp_dir().join(format!("zkvm-lower-strfind-{}.wasm", std::process::id()));
    std::fs::write(&p, &bytes).unwrap();
    let js = format!(
        "const fs=require('fs');WebAssembly.instantiate(fs.readFileSync('{}')).then(({{instance}})=>{{\
         if(instance.exports.f()!==111111)process.exit(3);\
         }}).catch(e=>{{console.error(e);process.exit(2)}});",
        p.display()
    );
    let out = std::process::Command::new("node").arg("-e").arg(js).output().unwrap();
    let _ = std::fs::remove_file(&p);
    assert!(out.status.success(), "node reference failed: {}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn lowers_string_repeat() {
    let src = r#"
function f() { let s = "ab"; let r = s.repeat(3); let z = s.repeat(0); return r.length * 1000 + r[4] + z.length; }
"#;
    let bytes = lower(src, "strrepeat");
    zkvm_wasm::validate(&bytes).expect("canonical wasm");
    let p = std::env::temp_dir().join(format!("zkvm-lower-strrepeat-{}.wasm", std::process::id()));
    std::fs::write(&p, &bytes).unwrap();
    let js = format!(
        "const fs=require('fs');WebAssembly.instantiate(fs.readFileSync('{}')).then(({{instance}})=>{{\
         if(instance.exports.f()!==6097)process.exit(3);\
         }}).catch(e=>{{console.error(e);process.exit(2)}});",
        p.display()
    );
    let out = std::process::Command::new("node").arg("-e").arg(js).output().unwrap();
    let _ = std::fs::remove_file(&p);
    assert!(out.status.success(), "node reference failed: {}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn lowers_string_trim_variants() {
    let src = r#"
function f() {
  let s = "  hi \t";
  let a = s.trim(); let b = s.trimStart(); let c = s.trimEnd();
  return a.length * 10000 + a[0] * 100 + b.length * 10 + c.length;
}
function u() { let s = "\u00a0x\ufeff"; let a = s.trim(); return a.length * 100 + a[0]; }
function k() { let s = "\u0001x\u001f"; let a = s.trim(); return a.length * 100 + a[0]; }
"#;
    let bytes = lower(src, "strtrim");
    zkvm_wasm::validate(&bytes).expect("canonical wasm");
    let p = std::env::temp_dir().join(format!("zkvm-lower-strtrim-{}.wasm", std::process::id()));
    std::fs::write(&p, &bytes).unwrap();
    let js = format!(
        "const fs=require('fs');WebAssembly.instantiate(fs.readFileSync('{}')).then(({{instance}})=>{{\
         const e=instance.exports;         if(e.f()!==30444)process.exit(3);         if(e.u()!==220)process.exit(4);         if(e.k()!==301)process.exit(5);         }}).catch(e=>{{console.error(e);process.exit(2)}});",
        p.display()
    );
    let out = std::process::Command::new("node").arg("-e").arg(js).output().unwrap();
    let _ = std::fs::remove_file(&p);
    assert!(out.status.success(), "node reference failed: {}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn lowers_array_higher_order_methods_and_closures() {
    let src = r#"
function hof() {
  let a = [1, 2, 3, 4, 5];
  let m = a.map((x, i) => x * 10 + i);
  let f = a.filter((x) => x % 2 == 1);
  let s = 0;
  a.forEach((x, i) => { s += x * i; });
  let has = a.some((x) => x > 4);
  let all = a.every((x) => x > 0);
  let found = a.find((x) => x == 3);
  let idx = a.findIndex((x) => x == 4);
  let red = a.reduce((acc, x) => acc + x, 0);
  let red2 = a.reduce((acc, x) => acc * x);
  return m.length * 100000000 + m[4] + f.length * 10000 + f[0] * 1000 + s
    + (has ? 100 : 0) + (all ? 10 : 0) + found * idx + red + red2;
}
function blockCb() {
  let a = [2, 4, 5];
  let t = 0;
  let k = 0;
  a.forEach((x, i) => { if (x > 3) { k += i; } t += x; });
  return k * 100 + t;
}
"#;
    let bytes = lower(src, "hof");
    zkvm_wasm::validate(&bytes).expect("canonical wasm");
    let p = std::env::temp_dir().join(format!("zkvm-lower-hof-{}.wasm", std::process::id()));
    std::fs::write(&p, &bytes).unwrap();
    let js = format!(
        "const fs=require('fs');WebAssembly.instantiate(fs.readFileSync('{}')).then(({{instance}})=>{{\
         const e=instance.exports; if(e.hof()!==500031348)process.exit(3); if(e.blockCb()!==311)process.exit(4);\
         }}).catch(e=>{{console.error(e);process.exit(2)}});",
        p.display()
    );
    let out = std::process::Command::new("node").arg("-e").arg(js).output().unwrap();
    let _ = std::fs::remove_file(&p);
    assert!(out.status.success(), "node reference failed: {}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn lowers_string_g3_g4_g5_g6_and_numeric_conversions() {
    let src = r#"
function slices() {
  let s = "abcdef";
  let a = s.slice(1, 4); let b = s.substring(4, 1); let c = s.slice(-2);
  let p = "a,b,c,,d".split(",");
  return a.length * 1000 + a[0] * 100 + b[0] * 10 + c.length * 10 + p.length + (s.lastIndexOf("an") == -1 ? 1 : 0);
}
function replaceOps() {
  let s = "a-b-c";
  let a = s.replace("-", "$&$&");
  let b = s.replaceAll("-", "+");
  let c = "hello".replace("l", "[$`|$'|$$]");
  return a.length * 10000 + a[1] * 100 + b.length * 10 + c.length;
}
function casePad() {
  let u = "abcß".toUpperCase();
  let g = "ΑΣ".toLowerCase();
  let l = "ﬁ".toUpperCase();
  let p = "x".padStart(5, "ab");
  let q = "x".padEnd(4, "0");
  return u.length * 100000 + u[3] * 10000 + g.length * 1000 + g[2] * 10 + l.length
    + p.length * 100000000 + p[0] * 1000000 + q.length * 1000 + q[3];
}
function conv() {
  let a = String(123);
  let b = String(1.5);
  let t = `v=${7}!`;
  let f = String.fromCodePoint(0x1F600);
  let n = Number("42") * 100 + Number(" 3.5 ") * 10 + Number("");
  let pi = parseInt("123") * 100 + parseInt("ff", 16) * 10 + parseInt("-7");
  let pf = parseFloat("3.25xyz") * 100 + Number.isNaN(Number("abc"));
  return a.length * 10000 + a[0] * 100 + b[1] * 10 + t.length * 100 + t[2]
    + f.length * 1000000 + n + pi + pf;
}
"#;
    let bytes = lower(src, "strings2");
    zkvm_wasm::validate(&bytes).expect("canonical wasm");
    let p = std::env::temp_dir().join(format!("zkvm-lower-strings2-{}.wasm", std::process::id()));
    std::fs::write(&p, &bytes).unwrap();
    let js = format!(
        "const fs=require('fs');WebAssembly.instantiate(fs.readFileSync('{}')).then(({{instance}})=>{{\
         const e=instance.exports;\
         if(e.slices()!==13806)process.exit(3);\
         if(e.replaceOps()!==64563)process.exit(4);\
         if(e.casePad()!==598340120)process.exit(5);\
         if(e.conv()!==4055219)process.exit(6);\
         }}).catch(e=>{{console.error(e);process.exit(2)}});",
        p.display()
    );
    let out = std::process::Command::new("node").arg("-e").arg(js).output().unwrap();
    let _ = std::fs::remove_file(&p);
    assert!(out.status.success(), "node reference failed: {}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn lowers_shape_annotations_json_and_object_assign() {
    let src = r#"
function literal() {
// shape: { id: number, name: string, opt?: number }
  let p = {id: 7, name: "abc"};
  p.id = p.id + 1;
  let s = JSON.stringify(p);
  return p.id * 100 + p.name.length * 10 + p.name[0] + s.length;
}
// shape: { id: number, name: string, opt?: number }
function parseAndStringify() {
  let r = JSON.parse("{\"opt\": 2.5, \"name\": \"a\\nb\", \"id\": 7}");
  let s = JSON.stringify(r);
  return r.id * 100 + r.name.length * 10 + r.opt + s.length * 1000;
}
function parseBad() { let r = JSON.parse("{\"id\": 7}"); return r.id; }
function assignSame() {
// shape: { x: number }
  let t = {x: 1};
// shape: { x: number }
  let s = {x: 4};
  Object.assign(t, s); return t.x;
}
function assignUnion() {
// shape: { x: number }
  let t = {x: 1};
// shape: { y: number }
  let s = {y: 2};
  let m = Object.assign(t, s);
  return m.x * 10 + m.y;
}
"#;
    let bytes = lower(src, "shapes");
    zkvm_wasm::validate(&bytes).expect("canonical wasm");
    let p = std::env::temp_dir().join(format!("zkvm-lower-shapes-{}.wasm", std::process::id()));
    std::fs::write(&p, &bytes).unwrap();
    let js = format!(
        "const fs=require('fs');WebAssembly.instantiate(fs.readFileSync('{}')).then(({{instance}})=>{{\
         const e=instance.exports;\
         if(e.literal()!==959)process.exit(3);\
         if(e.parseAndStringify()!==32732.5)process.exit(4);\
         let trapped=false; try{{e.parseBad();}}catch(x){{trapped=true;}} if(!trapped)process.exit(5);\
         if(e.assignSame()!==4)process.exit(6);\
         if(e.assignUnion()!==12)process.exit(7);\
         }}).catch(e=>{{console.error(e);process.exit(2)}});",
        p.display()
    );
    let out = std::process::Command::new("node").arg("-e").arg(js).output().unwrap();
    let _ = std::fs::remove_file(&p);
    assert!(out.status.success(), "node reference failed: {}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn lowers_try_catch_finally_and_slots() {
    let src = r#"
function control(n) {
  let r = 0;
  try {
    if (n < 0) { throw new Error("neg"); }
    r += 1;
  } catch (e) {
    if (e.message == "neg") { r += e.message.length * 10; }
  } finally {
    r += 100;
  }
  return r;
}
function nested() {
  let x = 0;
  try { try { throw new Error("deep"); } finally { x += 5; } }
  catch (e) { x += e.message.length * 10; }
  return x;
}
function slots() {
  let a = readInput();
  let s1 = __seed(); let s2 = __seed();
  let h = __call("crypto.sha256", ["abc"]);
  __call("output.write", ["hi"]);
  let rec = {id: 1};
  __call("outbound.request", [rec]);
  return a.length * 100000 + s1.length * 1000 + (s1 == s2 ? 100 : 0) + h.length + h[0];
}
"#;
    let bytes = lower(src, "h3h4");
    zkvm_wasm::validate(&bytes).expect("canonical wasm");
    let p = std::env::temp_dir().join(format!("zkvm-lower-h3h4-{}.wasm", std::process::id()));
    std::fs::write(&p, &bytes).unwrap();
    let js = format!(
        "const fs=require('fs');WebAssembly.instantiate(fs.readFileSync('{}')).then(({{instance}})=>{{\
         const e=instance.exports;\
         if(e.control(1)!==101)process.exit(3);\
         if(e.control(-1)!==130)process.exit(4);\
         if(e.nested()!==45)process.exit(5);\
         if(e.slots()!==64262)process.exit(6);\
         }}).catch(e=>{{console.error(e);process.exit(2)}});",
        p.display()
    );
    let out = std::process::Command::new("node").arg("-e").arg(js).output().unwrap();
    let _ = std::fs::remove_file(&p);
    assert!(out.status.success(), "node reference failed: {}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn golden_hash_corpus_and_deterministic_metadata() {
    let cases = [
        ("function fib(n) { if (n < 2) { return n; } return fib(n - 1) + fib(n - 2); }\n",
         "7f29fefc8c0957394f83f282d08d12b2bd835f24c5eed96801bef9c587d8c2097de6567feb67077bfd3986ed0612779c"),
        // Provenance: F-16d (902ffd2) hoisted `allocResult`'s capacity
        // computation ahead of the allocation call in
        // `compileArrayCallbackMethod` so the same `tCap` feeds both the
        // GC collector import and the non-GC bump allocator; with gc disabled
        // the emitted wasm is semantics-preserving (Node reference on this
        // case: h() == 12, 1 MiB linear memory byte-identical to fd7710…).
        ("function h() { let a = [1, 2, 3]; let b = a.map((x) => x * 2); let s = 0; for (const x of b) { s += x; } return s; }\n",
         "226ec9a9b90354ca7725b4c449b5bcb4ed5b6e7a715587d5f6f9e5b48f330146097f966671b4a78cec86c285cfb8175d"),
        ("// shape: { id: number, name: string, opt?: number }\nfunction f() { let r = {id: 7, name: \"abc\"}; let s = JSON.stringify(r); return r.id + s.length; }\n",
         "1be1d00f7b39b7ca80374a8ee0ba0c48fa465ac55dab42afb32db08c599350cd28822098d1a93e008ae0265681174f6f"),
    ];
    for (idx, (src, expected)) in cases.iter().enumerate() {
        let a = lower(src, &format!("gold_a{idx}"));
        let b = lower(src, &format!("gold_b{idx}"));
        assert_eq!(a, b, "lowering not byte-identical");
        let p = std::env::temp_dir().join(format!("zkvm-gold-{}-{idx}.wasm", std::process::id()));
        std::fs::write(&p, &a).unwrap();
        let out = std::process::Command::new("node").arg("-e")
            .arg("const c=require('crypto'),fs=require('fs');process.stdout.write(c.createHash('sha384').update(fs.readFileSync(process.argv[1])).digest('hex'));")
            .arg(&p).output().unwrap();
        let _ = std::fs::remove_file(&p);
        assert!(out.status.success());
        let got = String::from_utf8_lossy(&out.stdout);
        assert_eq!(got.trim(), *expected, "golden hash mismatch case {idx}");
    }
}


#[test]
fn lowers_function_values_closures_spread_sort_and_switch() {
    let src = r#"
function closures() {
  let fs = [];
  for (let i = 0; i < 3; i++) { fs.push(function () { return i; }); }
  let r = "";
  for (let j = 0; j < 3; j++) { r = r + String(fs[j]()); }
  let k = 5;
  let arrow = (x) => x + k;
  let fx = function (y) { return y * 2; };
  return r.length * 1000 + r[0] * 100 + r[1] * 10 + r[2] + arrow(3) * 10000 + fx(4) * 100000;
}
function sf(a, ...rest) { return rest.length * 100 + rest[0] * 10 + rest[1] + a; }
function spread() {
  let xs = [1, 2, 3];
  return sf(0, ...xs);
}
function sorts() {
  let a = [10, 2, 1]; a.sort();
  let b = [5, 1, 4, 2, 3]; b.sort((x, y) => x - y);
  let c = [1, 3, 2]; c.sort((x, y) => y - x);
  return (a[0] * 100 + a[1] * 10 + a[2]) * 100000
    + (b[0] * 10000 + b[1] * 1000 + b[2] * 100 + b[3] * 10 + b[4]) * 10
    + (c[0] * 100 + c[1] * 10 + c[2]);
}
function sw(x) {
  let r = 0;
  switch (x) {
    case 1: r = r + 1;
    case 2: r = r + 10;
    case 3: r = r + 100; break;
    default: r = r + 1000;
  }
  return r;
}
"#;
    let bytes = lower(src, "control_new");
    zkvm_wasm::validate(&bytes).expect("canonical wasm");
    let p = std::env::temp_dir().join(format!("zkvm-lower-control-new-{}.wasm", std::process::id()));
    std::fs::write(&p, &bytes).unwrap();
    let js = format!(
        "const fs=require('fs');WebAssembly.instantiate(fs.readFileSync('{}')).then(({{instance}})=>{{\
         const e=instance.exports;\
         if(e.closures()!==888340)process.exit(3);\
         if(e.spread()!==312)process.exit(4);\
         if(e.sorts()!==20323771)process.exit(5);\
         if(e.sw(1)!==111||e.sw(2)!==110||e.sw(3)!==100||e.sw(9)!==1000)process.exit(6);\
         }}).catch(e=>{{console.error(e);process.exit(2)}});",
        p.display()
    );
    let out = std::process::Command::new("node").arg("-e").arg(js).output().unwrap();
    let _ = std::fs::remove_file(&p);
    assert!(out.status.success(), "node reference failed: {}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn control_vector_scripts_lower_to_valid_wasm() {
    let dir = root().join("../vectors/control");
    let mut checked = 0;
    for entry in std::fs::read_dir(&dir).unwrap() {
        let entry = entry.unwrap();
        let script = entry.path().join("script.js");
        if !script.exists() { continue; }
        let src = std::fs::read_to_string(&script).unwrap();
        let bytes = lower(&src, &format!("ctrl_{}", entry.file_name().to_string_lossy()));
        zkvm_wasm::validate(&bytes).unwrap_or_else(|e| panic!("{}: {e:?}", script.display()));
        checked += 1;
    }
    assert!(checked >= 7, "expected at least 7 control vectors, checked {checked}");
}

#[test]
fn lowers_array_of_json_shapes_and_reports_shape_mismatch() {
    let src = r#"
// shape: { accounts: array-of<record{ id: string, balance: number }> }
function checkGood() {
  let data = JSON.parse("{\"accounts\":[{\"id\":\"alice\",\"balance\":10},{\"id\":\"bob\",\"balance\":5},{\"id\":\"carol\",\"balance\":2},{\"id\":\"dave\",\"balance\":7},{\"id\":\"erin\",\"balance\":1}]}");
  let total = 0;
  for (let i = 0; i < data.accounts.length; i++) {
    total = total + data.accounts[i].balance;
  }
  if (data.accounts[2].id === "carol") { total = total + 100; }
  return total + data.accounts.length;
}
function checkWrongElementType() {
  try {
    let p = JSON.parse("{\"accounts\":[{\"id\":\"alice\",\"balance\":\"oops\"}]}");
    return p.accounts.length;
  } catch (e) {
    if (e.message === "shape mismatch: value does not conform to declared shape") { return 1; }
    return 0;
  }
}
function checkWrongKey() {
  try {
    let p = JSON.parse("{\"accounts\":[{\"id\":\"alice\",\"balance\":1,\"extra\":true}]}");
    return p.accounts.length;
  } catch (e) {
    if (e.message === "shape mismatch: value does not conform to declared shape") { return 1; }
    return 0;
  }
}
function checkWrongFieldType() {
  try {
    let p = JSON.parse("{\"accounts\":[{\"id\":7,\"balance\":1}]}");
    return p.accounts.length;
  } catch (e) {
    if (e.message === "shape mismatch: value does not conform to declared shape") { return 1; }
    return 0;
  }
}
"#;
    let bytes = lower(src, "array_shapes");
    zkvm_wasm::validate(&bytes).expect("canonical wasm");
    let p = std::env::temp_dir().join(format!("zkvm-lower-array-shapes-{}.wasm", std::process::id()));
    std::fs::write(&p, &bytes).unwrap();
    let js = format!(
        "const fs=require('fs');WebAssembly.instantiate(fs.readFileSync('{}')).then(({{instance}})=>{{\
         const e=instance.exports;\
         if(e.checkGood()!==130)process.exit(3);\
         if(e.checkWrongElementType()!==1)process.exit(4);\
         if(e.checkWrongKey()!==1)process.exit(5);\
         if(e.checkWrongFieldType()!==1)process.exit(6);\
         }}).catch(e=>{{console.error(e);process.exit(2)}});",
        p.display()
    );
    let out = std::process::Command::new("node").arg("-e").arg(js).output().unwrap();
    let _ = std::fs::remove_file(&p);
    assert!(out.status.success(), "node reference failed: {}", String::from_utf8_lossy(&out.stderr));
}
