let m = new Map([["a", 1], ["b", 2]]);
let out = "";
m.forEach(function (v, k) { out = out + String(k) + ":" + String(v) + ";"; });
let s = new Set([5, 6]);
s.forEach((v) => { out = out + String(v) + ","; });
__call("output.write", [out]);
