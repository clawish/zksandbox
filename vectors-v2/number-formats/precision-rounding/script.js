let a = (1.25).toPrecision(2);
let b = (-1.25).toPrecision(2);
let c = (0.125).toPrecision(2);
let d = (9.99).toPrecision(2);
let e = (9.99).toPrecision(3);
let f = (99.9).toPrecision(2);
let g = (1.7976931348623157e308).toPrecision(5);
let h = (5e-324).toPrecision(3);
__call("output.write", [a + "|" + b + "|" + c + "|" + d + "|" + e + "|" + f + "|" + g + "|" + h]);
