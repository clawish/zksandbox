let m = new Map();
m.set("a", 1);
let s = new Set();
s.add(2);
__call("output.write", [String(m.get("a")) + "|" + String(s.size)]);
