function f(n) { return f(n + 1); } __call("output.write", [String(f(0))]);
