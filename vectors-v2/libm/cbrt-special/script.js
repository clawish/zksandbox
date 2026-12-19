let a = Math.cbrt(5e-324);
let b = Math.cbrt(1.7976931348623157e308);
let c = Math.cbrt(Infinity);
let d = Math.cbrt(-Infinity);
let e = Math.cbrt(NaN);
let f = Math.cbrt(1e300);
let g = Math.cbrt(1e-300);
let h = Math.cbrt(-1e300);
__call("output.write", [String(a) + "|" + String(b) + "|" + String(c) + "|" + String(d) + "|" + String(e) + "|" + String(f) + "|" + String(g) + "|" + String(h)]);
