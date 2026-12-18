let r = "aba".replace("a", "[$&]"); let r2 = "a-b".replaceAll("-", "$&$&"); __call("output.write", [r + "|" + r2]);
