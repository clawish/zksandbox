let m = new Map([["a", 1]]);
try { let s = JSON.stringify(m); } catch (e) { __call("output.write", [e.message]); }
