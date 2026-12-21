let s = new Set([1, 2, 2, 3]);
s.add(4).add(2);
let out = String(s.size) + "|" + String(s.has(2)) + "|" + String(s.delete(3)) + "|" + String(s.has(3));
__call("output.write", [out + "|" + JSON.stringify(s.values())]);
