let s = "é"; let i = 1; try { __call("output.write", [s.slice(i)]); } catch (e) { __call("output.write", [e.message]); }
