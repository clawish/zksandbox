let nan = NaN;
let r = "";
try { (1).toString(1); } catch (e) { r = r + "|" + e.message; };
try { (1).toString(37); } catch (e) { r = r + "|" + e.message; };
try { (1).toString(0); } catch (e) { r = r + "|" + e.message; };
try { (1).toString(Infinity); } catch (e) { r = r + "|" + e.message; };
try { nan.toString(1); } catch (e) { r = r + "|" + e.message; };
__call("output.write", [r]);
