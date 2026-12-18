let a = []; a.push(a); try { __call("output.write", [JSON.stringify(a)]); } catch (e) { __call("output.write", [e.message]); }
