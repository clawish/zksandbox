let fs = []; for (let i = 0; i < 3; i++) { fs.push(function () { return i; }); } let r = ""; for (let j = 0; j < 3; j++) { r = r + String(fs[j]()); } __call("output.write", [r]);
