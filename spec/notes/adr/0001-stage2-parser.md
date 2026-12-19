# ADR 0001 — Stage-2 parser and AST bridge

Date: 2026-12-17. Status: accepted.

## Decision

Stage 2 (subset validation + shape checking) parses JavaScript with **Acorn
8.19.0** (MIT) driven by a pinned Node runtime through a small JSON AST bridge:

- `compiler/tools/parser/package.json` + `package-lock.json` pin `acorn` to
  exactly `8.19.0`; `npm ci` is the only install path (no floating resolves).
- `compiler/tools/parser/ast.mjs` reads one script file and prints JSON:
  `{ ok: true, ast: <Acorn Program with loc spans>, comments: [...] }` or
  `{ ok: false, error: { message, line, column } }`.
- Acorn is configured `ecmaVersion: "latest"`, `sourceType: "script"`,
  `locations: true`, `allowHashBang: false`, `allowReturnOutsideFunction: false`.
  Every AST node carries `loc.start/end` line/column (1-based line, 0-based
  column, matching Acorn) and `start/end` offsets.
- Comments are returned with locations so the `// shape:` annotations
  (js.md §2.10) can be parsed by the Rust validator.
- The Rust crate `zkvm-subset` shells to the bridge (`ZKVM_NODE` or `node`,
  `ZKVM_PARSER_JS` or the checked-in path) and returns a `ParsedScript` with the
  JSON AST and comments, or a syntax `Diagnostic` carrying line/column.

## Why

Acorn is a mature, small, dependency-free ECMAScript parser with exact source
locations and a stable JSON AST; Node is already a required, pinned part of the
compiler image (stage 1), so no extra runtime is introduced. Choosing a Rust
parser crate would add a large dependency tree and grammar drift risk without
improving determinism. The AST bridge keeps the validator/shape checker in Rust
(testable, no JS execution of user code beyond parsing).

## Consequences

- CI must install `compiler/tools/parser` with `npm ci` using the pinned Node
  version; no lockfile-less install is allowed.
- Acorn parses the *syntax* of standard JS; the PJS subset rules (JS-B1…B19) are
  enforced by the Rust validator on the AST, not by Acorn options.
- The AST bridge is not a sandbox: validation never executes the script; parsing
  is a pure syntax operation.
- Version bumps require updating `package.json` + `package-lock.json` + this ADR
  in the same commit.
