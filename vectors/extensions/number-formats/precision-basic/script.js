let a = (123.456).toPrecision(1);
let b = (123.456).toPrecision(3);
let c = (123.456).toPrecision(6);
let d = (0).toPrecision(1);
let e = (0).toPrecision(4);
let f = (-0).toPrecision(3);
let g = (1e-6).toPrecision(1);
let h = (1e-7).toPrecision(3);
__call("output.write", [a + "|" + b + "|" + c + "|" + d + "|" + e + "|" + f + "|" + g + "|" + h]);
