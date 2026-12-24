let s = "x";
let i = 0;
let last = "";
while (i < 80) {
  last = s + String(i);
  i = i + 1;
}
__call("output.write", [last]);
