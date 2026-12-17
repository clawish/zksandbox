#!/usr/bin/env node
// Stage-1 bundle wrapper: pinned esbuild, deterministic ESM output.
// Preserves semantic `// shape:` annotations (converted to legal comments
// during bundling and restored canonically afterwards); strips other comments.
import fs from 'node:fs';
import path from 'node:path';
import * as esbuild from 'esbuild';

function usage() {
  console.error('usage: bundle.mjs <entry.js> <out.js>');
  process.exit(2);
}
const [entry, out] = process.argv.slice(2);
if (!entry || !out) usage();

const shapePlugin = {
  name: 'zkvm-shape-annotations',
  setup(build) {
    build.onLoad({ filter: /\.m?js$/ }, async (args) => {
      let src = await fs.promises.readFile(args.path, 'utf8');
      src = src.replace(/^([ \t]*)\/\/[ \t]*shape:(.*)$/gm, (_m, ind, rest) => {
        const clean = rest.replace(/\*\//g, '* /');
        return `${ind}/*!ZKVM_SHAPE:${clean}*/`;
      });
      return { contents: src, loader: 'js' };
    });
  },
};

const result = await esbuild.build({
  entryPoints: [entry],
  bundle: true,
  write: false,
  format: 'iife',
  platform: 'neutral',
  target: 'es2022',
  sourcemap: false,
  legalComments: 'inline',
  logLevel: 'warning',
  absWorkingDir: process.cwd(),
  plugins: [shapePlugin],
});
let text = result.outputFiles[0].text;
// Restore shape annotations canonically: one line each, single space after colon.
text = text.replace(/\/\*!ZKVM_SHAPE:([\s\S]*?)\*\//g, (_m, rest) => {
  const body = rest.replace(/\r?\n/g, ' ').trim();
  return `// shape: ${body}`;
});
// Esbuild emits module-path comments and lowers top-level const to var for
// bundling; strip non-shape comments and use let (PJS has no var, JS-B18).
text = text.replace(/\r\n/g, '\n');
text = text
  .split('\n')
  .filter((line) => !/^\s*\/\/(?!\s*shape:)/.test(line))
  .map((line) => line.replace(/^(\s*)var\s+/, '$1let '))
  .join('\n');
text = text.replace(/[ \t]+$/gm, '');
if (!text.endsWith('\n')) text += '\n';
fs.mkdirSync(path.dirname(path.resolve(out)), { recursive: true });
fs.writeFileSync(out, text);
