let ok = Math.cbrt(27) == 3;
if (Math.cbrt(-8) != -2) { ok = false; }
if (Math.hypot(3, 4) != 5) { ok = false; }
if (Math.hypot(3, 4, 12) != 13) { ok = false; }
if (Math.hypot(1e308, 1e308) != 1.4142135623730951e308) { ok = false; }
__call("output.write", [String(ok)]);
