let a = Math.hypot();
let b = Math.hypot(3, 4);
let c = Math.hypot(5, 12);
let d = Math.hypot(3, 4, 12);
let e = Math.hypot(1, 2, 3);
let f = Math.hypot(-3, -4);
let g = Math.hypot(0, -0, 0);
let h = Math.hypot(0.5, 1.2);
__call("output.write", [String(a) + "|" + String(b) + "|" + String(c) + "|" + String(d) + "|" + String(e) + "|" + String(f) + "|" + String(g) + "|" + String(h)]);
