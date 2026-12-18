let r = ""; try { r = r + "t"; throw new Error("x"); } catch (e) { r = r + "c" + e.message; } finally { r = r + "f"; } __call("output.write", [r]);
