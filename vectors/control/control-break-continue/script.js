let t = 0; for (let y of [1, 2, 3, 4, 5, 6]) { if (y == 3) { continue; } if (y > 5) { break; } t += y; } __call("output.write", [String(t)]);
