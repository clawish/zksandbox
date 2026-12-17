function fib(n) {
  if (n < 2) { return n; }
  return fib(n - 1) + fib(n - 2);
}
function add(a, b) { return a + b; }
let result = add(fib(10), 1);
