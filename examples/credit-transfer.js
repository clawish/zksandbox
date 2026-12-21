// shape: { accounts: array-of<record{ id: string, balance: number }>, from: string, to: string, amount: number }
const tx = JSON.parse(readInput());
const accounts = tx.accounts;
if (!Number.isInteger(tx.amount) || tx.amount <= 0) {
  throw new Error("amount must be positive integer");
}
if (tx.from === tx.to) {
  throw new Error("sender and receiver must differ");
}
let fromIdx = -1;
let toIdx = -1;
for (let i = 0; i < accounts.length; i++) {
  const acct = accounts[i];
  if (!Number.isInteger(acct.balance)) {
    throw new Error("balance must be integer");
  }
  if (acct.id === tx.from) {
    fromIdx = i;
  }
  if (acct.id === tx.to) {
    toIdx = i;
  }
}
if (fromIdx < 0 || toIdx < 0) {
  throw new Error("account not found");
}
const sender = accounts[fromIdx];
if (sender.balance < tx.amount) {
  throw new Error("insufficient balance");
}
const receiver = accounts[toIdx];
sender.balance = sender.balance - tx.amount;
receiver.balance = receiver.balance + tx.amount;
// shape: { kind: string, from: string, to: string, amount: number }
__call("outbound.request", [{ kind: "credit-transfer", from: tx.from, to: tx.to, amount: tx.amount }]);
__call("output.write", [JSON.stringify(accounts)]);
