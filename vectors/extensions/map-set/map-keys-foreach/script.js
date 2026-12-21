let m = new Map([["a", 1], ["b", 2]]);
let out = "";
let ks = m.keys();
ks.forEach((k) => { out = out + k + "=" + String(m.get(k)) + ";"; });
__call("output.write", [out + "|" + String(ks.length) + "|" + String(ks[0])]);
