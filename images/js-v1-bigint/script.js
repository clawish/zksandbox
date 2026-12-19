let a = 255n;
let b = a + 1n;
let ok = b - a == 1n;
if (a.toString(16) != "ff") { ok = false; }
if (typeof a != "bigint") { ok = false; }
if (BigInt("-42") != -42n) { ok = false; }
if ("x" + 1n != "x1") { ok = false; }
__call("output.write", [String(ok)]);
