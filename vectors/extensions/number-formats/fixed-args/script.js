let a = (1.25).toFixed();
let b = (1.25).toFixed(undefined);
let c = (1.25).toFixed(2.9);
let d = (1.25).toFixed(null);
let e = (1.25).toFixed(-0.5);
__call("output.write", [a + "|" + b + "|" + c + "|" + d + "|" + e]);
