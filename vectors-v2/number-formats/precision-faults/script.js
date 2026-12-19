let r = "";
try { (1).toPrecision(0); } catch (e) { r = r + "|" + e.message; };
try { (1).toPrecision(101); } catch (e) { r = r + "|" + e.message; };
try { (1).toPrecision(-1); } catch (e) { r = r + "|" + e.message; };
try { (1).toPrecision(Infinity); } catch (e) { r = r + "|" + e.message; };
try { (1).toExponential(-1); } catch (e) { r = r + "|" + e.message; };
try { (1).toExponential(101); } catch (e) { r = r + "|" + e.message; };
try { (1).toExponential(-Infinity); } catch (e) { r = r + "|" + e.message; };
__call("output.write", [r]);
