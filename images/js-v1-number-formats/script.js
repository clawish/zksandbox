let a = (1.25).toFixed(1);
let b = (1.2345).toPrecision(3);
let c = (123.456).toExponential(2);
let d = (255).toString(16);
let msg = "";
try { (1).toFixed(-1); } catch (e) { msg = e.message; }
__call("output.write", [a + "|" + b + "|" + c + "|" + d + "|" + msg]);
