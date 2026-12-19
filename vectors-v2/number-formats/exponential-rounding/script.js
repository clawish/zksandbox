let a = (1.25).toExponential(1);
let b = (-1.25).toExponential(1);
let c = (0.125).toExponential(2);
let d = (9.99).toExponential(1);
let e = (9.99).toExponential(2);
let f = (99.9).toExponential(1);
__call("output.write", [a + "|" + b + "|" + c + "|" + d + "|" + e + "|" + f]);
