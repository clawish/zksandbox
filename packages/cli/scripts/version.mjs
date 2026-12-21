#!/usr/bin/env node
// Version-source linkage: packages/cli/package.json, engine/Cargo.toml
// workspace.package.version, and engine/crates/zks/Cargo.toml [package].version
// must agree. `--check` validates; `--sync` updates package.json from engine.
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const repo = path.resolve(here, '../../..');
const pkgPath = path.join(here, '..', 'package.json');
const cargoWsPath = path.join(repo, 'engine', 'Cargo.toml');
const cargoCliPath = path.join(repo, 'engine', 'crates', 'zks', 'Cargo.toml');

function sectionVersion(text, section) {
  const lines = text.split(/\r?\n/);
  let inSection = false;
  for (const line of lines) {
    const t = line.trim();
    if (t.startsWith('[')) {
      inSection = t === `[${section}]`;
      continue;
    }
    if (inSection) {
      const m = /^version\s*=\s*"([^"]+)"/.exec(t);
      if (m) return m[1];
    }
  }
  return null;
}
function packageVersion(text) {
  const lines = text.split(/\r?\n/);
  let inPackage = false;
  for (const line of lines) {
    const t = line.trim();
    if (t.startsWith('[')) {
      inPackage = t === '[package]';
      continue;
    }
    if (inPackage) {
      const m = /^version\s*=\s*"([^"]+)"/.exec(t);
      if (m) return m[1];
    }
  }
  return null;
}

const pkg = JSON.parse(fs.readFileSync(pkgPath, 'utf8'));
// Source of truth: the `zks` CLI crate version; if the workspace declares a
// workspace.package.version, it must agree as well.
const cli = packageVersion(fs.readFileSync(cargoCliPath, 'utf8'));
const ws = sectionVersion(fs.readFileSync(cargoWsPath, 'utf8'), 'workspace.package');
if (!cli || (ws && ws !== cli)) {
  console.error(`version: engine crates/zks version ${cli} does not match workspace.package.version ${ws}`);
  process.exit(1);
}
const source = cli;
if (process.argv.includes('--sync')) {
  pkg.version = source;
  fs.writeFileSync(pkgPath, JSON.stringify(pkg, null, 2) + '\n');
  console.log(`synced ${pkg.name}@${source}`);
} else {
  if (pkg.version !== source) {
    console.error(`version: package.json ${pkg.version} != engine crates/zks ${source} (run node packages/cli/scripts/version.mjs --sync)`);
    process.exit(1);
  }
  console.log(`version: ${pkg.name}@${pkg.version} matches engine/crates/zks ${source}`);
}
