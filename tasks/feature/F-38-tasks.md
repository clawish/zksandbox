# F-38 — CLI version flag (`--version` / `-V`)

**Status:** DONE 2026-12-22. **Type:** CLI flag; no protocol/receipt/wire change.
Implemented `zks --version` and `zks -V` printing `zks <version>` from the `zks` crate version (0.1.1, kept in sync with `@zksandbox/cli`); no `zks version` subcommand. Help/docs/spec §4.4 updated; CLI help/usage test covers both flags.
