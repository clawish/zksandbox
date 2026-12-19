let m = new Map();
m.set("a", 1);
m.set("b", 2);
m.set("a", 3);
let out = String(m.size) + "|" + String(m.get("a")) + "|" + String(m.get("b"));
out = out + "|" + String(m.has("a")) + "|" + String(m.has("z"));
out = out + "|" + String(m.delete("b")) + "|" + String(m.has("b"));
m.clear();
__call("output.write", [out + "|" + String(m.size) + "|" + String(m.get("a"))]);
