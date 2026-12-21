// JSON + shape: parse typed input and build a greeting.
// shape: { name: string, visits: number }
const user = JSON.parse(readInput());
__call("output.write", ["hello " + user.name + ", visit #" + user.visits]);
