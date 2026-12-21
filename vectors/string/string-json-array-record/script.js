// shape: { accounts: array-of<record{ id: string, balance: number }> }
let data = JSON.parse("{\"accounts\":[{\"id\":\"alice\",\"balance\":10},{\"id\":\"bob\",\"balance\":5},{\"id\":\"carol\",\"balance\":2},{\"id\":\"dave\",\"balance\":7},{\"id\":\"erin\",\"balance\":1}]}");
__call("output.write", [JSON.stringify(data)]);
