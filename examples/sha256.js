// Hash: prove a SHA-256 digest computed inside the runtime, then print it.
const input = readInput();
const digest = __call("crypto.sha256", [input]);
__call("output.write", [digest + "  " + input]);
