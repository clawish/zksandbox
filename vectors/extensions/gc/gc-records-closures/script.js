// shape: { a: number, b: string }
let base = 10;
let add = function(x) { return base + x; };
let rec = { a: add(5), b: "hello".toUpperCase() };
let s = "  hi  ".trim() + "|" + "ab".repeat(2);
let out = String(rec.a) + "|" + rec.b + "|" + s;
__call("output.write", [out]);
