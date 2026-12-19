let nan = NaN;
let r = "";
try { (1).toFixed(-1); } catch (e) { r = r + "|" + e.message; };
try { (1).toFixed(101); } catch (e) { r = r + "|" + e.message; };
try { (1).toFixed(Infinity); } catch (e) { r = r + "|" + e.message; };
try { nan.toFixed(-1); } catch (e) { r = r + "|" + e.message; };
__call("output.write", [r]);
