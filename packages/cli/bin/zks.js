#!/usr/bin/env node
// @zksandbox/cli entrypoint: locate the bundled native `zks` binary for this
// platform/architecture, point ZKS_ROOT at the packaged runtime assets, and
// transparently pass through arguments, stdio and the exit status.
'use strict';

const { spawn } = require('node:child_process');
const fs = require('node:fs');
const path = require('node:path');

const packageRoot = path.resolve(__dirname, '..');
const platformKey = `${process.platform}-${process.arch}`;
const exeName = process.platform === 'win32' ? 'zks.exe' : 'zks';
const binary = path.join(packageRoot, 'vendor', platformKey, exeName);

if (!fs.existsSync(binary)) {
  process.stderr.write(
    `zks: no bundled binary for ${platformKey} (expected ${binary}); ` +
      `@zksandbox/cli currently ships the Linux x64 bundle. ` +
      `Build from source with \`cargo build --release -p zks\` or use a matching release.\n`,
  );
  process.exit(1);
}

const env = { ...process.env };
if (!env.ZKS_ROOT) {
  const assets = path.join(packageRoot, 'assets');
  if (!fs.existsSync(path.join(assets, 'images', 'js-v1', 'build.sh'))) {
    process.stderr.write(
      `zks: packaged assets are missing at ${assets}; reinstall @zksandbox/cli or set ZKS_ROOT to a zksandbox checkout.\n`,
    );
    process.exit(1);
  }
  env.ZKS_ROOT = assets;
}

const child = spawn(binary, process.argv.slice(2), {
  stdio: 'inherit',
  env,
});

child.on('error', (err) => {
  process.stderr.write(`zks: failed to execute bundled binary ${binary}: ${err.message}\n`);
  process.exit(1);
});
child.on('exit', (code, signal) => {
  if (signal) {
    process.kill(process.pid, signal);
  } else {
    process.exit(code === null ? 1 : code);
  }
});
