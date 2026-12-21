let k = [1];
let m = new Map();
try { m.set(k, 1); } catch (e) { __call("output.write", [e.message]); }
