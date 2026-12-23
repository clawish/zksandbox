// shape: { accounts: array-of<record{ id: string, balance: number }>, transfers: array-of<record{ from: string, to: string, amount: number }> }
const batch = JSON.parse(readInput());
const accounts = batch.accounts;
const transfers = batch.transfers;
for (let i = 0; i < accounts.length; i++) {
  if (!Number.isInteger(accounts[i].balance)) {
    throw new Error("balance must be integer");
  }
}
let total = 0;
for (let t = 0; t < transfers.length; t++) {
  const tx = transfers[t];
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
  total = total + tx.amount;
}
// shape: { kind: string, count: number, total: number }
__call("outbound.request", [{ kind: "credit-transfer-batch", count: transfers.length, total: total }]);
__call("output.write", [JSON.stringify(accounts)]);
