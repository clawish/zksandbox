#!/usr/bin/env node
// Stage-2 parser bridge: one JS file -> JSON AST with locations.
// Pinned acorn (package-lock.json). No user code is executed.
import fs from 'node:fs';
import * as acorn from 'acorn';

function fail(message, line, column) {
  process.stdout.write(JSON.stringify({ ok: false, error: { message, line, column } }));
  process.exit(0);
}

const file = process.argv[2];
if (!file) {
  fail('usage: ast.mjs <script.js>', 1, 0);
}
let source;
try {
  source = fs.readFileSync(file, 'utf8');
} catch (e) {
  fail(`cannot read file: ${e.message}`, 1, 0);
}
const comments = [];
let ast;
try {
  ast = acorn.parse(source, {
    ecmaVersion: 'latest',
    sourceType: 'script',
    locations: true,
    allowHashBang: false,
    allowReturnOutsideFunction: false,
    onComment: comments,
  });
} catch (e) {
  const line = e.loc ? e.loc.line : 1;
  const column = e.loc ? e.loc.column : 0;
  fail(e.message, line, column);
}
process.stdout.write(JSON.stringify({ ok: true, ast, comments }, (_k, v) => (typeof v === 'bigint' ? v.toString() : v)));
