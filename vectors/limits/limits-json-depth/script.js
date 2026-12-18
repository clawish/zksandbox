let a = []; for (let i = 0; i < 65; i++) { let b = []; b.push(a); a = b; } __call("output.write", [JSON.stringify(a)]);
