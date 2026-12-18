# Provenance — open-magnetar fork

This directory is the module's vendored fork of **open-magnetar**
(`https://github.com/nebularen/open-magnetar`), originally cloned at commit
`ed123f2` (upstream `harden` branch). It is the zkVM backend source used by
zksandbox; upstream sync is not expected (the fork carries module-specific
changes).

Vendored snapshot: `harden` branch at `f0d2e5c`, including:
- c=6 circuit layout (64 cycles/instance, `NW=131072`, 7680-bit witness reserve)
- `pmul8` gadget + `mul64` ECALL/precompile and measured 230-cycle macro
- updated layout tests and legacy c=2 golden-vector cleanup

Upstream license files (`LICENSE-APACHE`, `LICENSE-MIT`) are retained here.
Build/test instructions remain in `README.md` and `docs/`.
