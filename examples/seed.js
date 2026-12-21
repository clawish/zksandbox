// Entropy source: the run seed is the only randomness a script can see.
__call("output.write", [__seed()]);
