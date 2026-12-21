let m = new Map([["a", 1], ["b", 2], ["c", 3]]);
m.delete("b");
m.set("b", 4);
let out = JSON.stringify(m.keys()) + "|" + JSON.stringify(m.values()) + "|" + JSON.stringify(m.entries());
m.set("a", 9);
out = out + "|" + JSON.stringify(m.entries());
__call("output.write", [out]);
