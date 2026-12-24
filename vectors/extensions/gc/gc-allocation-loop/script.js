let total = 0;
let i = 0;
while (i < 300) {
  let a = [i, i + 1, i + 2];
  total = total + a[0] + a[2];
  i = i + 1;
}
__call("output.write", [String(total)]);
