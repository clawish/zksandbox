function f(a, ...rest) { return rest.length; } let xs = [1, 2, 3]; __call("output.write", [String(f(0, ...xs))]);
