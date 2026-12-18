let a = []; for (let i = 0; i < 65; i++) { let b = []; b.push(a); a = b; } try { __call("output.write", [JSON.stringify(a)]); } catch (e) { __call("output.write", [e.message]); }
