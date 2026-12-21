// Credit transfer request: validate one transfer instruction and emit a
// one-way outbound declaration for the host/ledger to apply.
// Amount is an integer count of minor units (never floating-point money).
// shape: { from: string, to: string, amount: number }
const tx = JSON.parse(readInput());

if (!Number.isInteger(tx.amount) || tx.amount <= 0) {
  throw new Error("amount must be a positive integer");
}
if (tx.from === tx.to) {
  throw new Error("sender and receiver must differ");
}

const from = tx.from;
const to = tx.to;
const amount = tx.amount;

// shape: { kind: string, from: string, to: string, amount: number }
__call("outbound.request", [{ kind: "credit-transfer", from: from, to: to, amount: amount }]);
__call("output.write", ["transfer " + amount + " from " + from + " to " + to]);
