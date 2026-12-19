let nan = NaN;
let pinf = Infinity;
let ninf = -Infinity;
let nz = -0;
let a = nan.toExponential(-1);
let b = pinf.toExponential(101);
let c = ninf.toExponential(2);
let d = nz.toExponential(0);
__call("output.write", [a + "|" + b + "|" + c + "|" + d]);
