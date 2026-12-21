// shape: { accounts: array-of<record{ id: string, balance: number }> }
let p = JSON.parse("{\"accounts\":[{\"id\":\"alice\",\"balance\":\"oops\"}]}");
__call("output.write", [String(p.accounts.length)]);
