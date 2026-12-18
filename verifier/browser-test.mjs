#!/usr/bin/env node
// F-08 browser harness: serves the checked-in wasm/fixtures locally and runs
// the shared cases in headless Chrome, using the exact same verifier.mjs +
// verifier.wasm + test-cases.mjs as the Node harness.
import http from 'node:http';
import fs from 'node:fs';
import path from 'node:path';
import { spawn } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const __dirname = path.dirname(fileURLToPath(import.meta.url));

function findChrome() {
  const candidates = [process.env.CHROME, 'google-chrome', 'google-chrome-stable', 'chromium', 'chromium-browser'].filter(Boolean);
  for (const c of candidates) {
    if (c.includes('/')) {
      if (fs.existsSync(c)) return c;
    } else {
      const dirs = (process.env.PATH || '').split(':');
      for (const d of dirs) {
        const p = path.join(d, c);
        if (fs.existsSync(p)) return p;
      }
    }
  }
  throw new Error('no Chrome/Chromium found; install google-chrome or set CHROME=/path/to/chrome');
}

function contentType(file) {
  if (file.endsWith('.html')) return 'text/html; charset=utf-8';
  if (file.endsWith('.mjs') || file.endsWith('.js')) return 'text/javascript; charset=utf-8';
  if (file.endsWith('.wasm')) return 'application/wasm';
  if (file.endsWith('.json')) return 'application/json; charset=utf-8';
  return 'application/octet-stream';
}

function resolveRequest(urlPath, root) {
  const clean = decodeURIComponent(urlPath.split('?')[0]);
  let rel;
  if (clean === '/' || clean === '/index.html') rel = 'browser/index.html';
  else if (clean === '/verifier.mjs' || clean === '/test-cases.mjs' || clean === '/verifier.wasm') rel = clean.slice(1);
  else if (clean.startsWith('/fixtures/')) rel = clean.slice(1);
  else return null;
  const full = path.resolve(root, rel);
  if (!full.startsWith(root + path.sep)) return null;
  if (!fs.existsSync(full) || !fs.statSync(full).isFile()) return null;
  return full;
}

async function main() {
  const chrome = findChrome();
  const root = __dirname;
  const server = http.createServer((req, res) => {
    const file = resolveRequest(req.url || '/', root);
    if (!file) { res.writeHead(404); res.end('not found'); return; }
    res.writeHead(200, { 'content-type': contentType(file), 'cache-control': 'no-store' });
    fs.createReadStream(file).pipe(res);
  });
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  const port = server.address().port;
  const url = `http://127.0.0.1:${port}/index.html`;
  const args = [
    '--headless=new', '--no-sandbox', '--disable-gpu', '--disable-dev-shm-usage',
    '--virtual-time-budget=60000', '--dump-dom', url,
  ];
  try {
    const { stdout, stderr, code } = await new Promise((resolve, reject) => {
      const child = spawn(chrome, args, { stdio: ['ignore', 'pipe', 'pipe'] });
      let out = '', err = '';
      child.stdout.on('data', (d) => { out += d; });
      child.stderr.on('data', (d) => { err += d; });
      child.on('error', reject);
      child.on('close', (code) => resolve({ stdout: out, stderr: err, code }));
    });
    const m = stdout.match(/BASE64:([A-Za-z0-9+/=]+)/);
    if (!m) {
      console.error('browser harness produced no result');
      if (stderr) console.error(stderr.slice(0, 2000));
      if (stdout) console.error(stdout.slice(0, 2000));
      process.exitCode = 1;
      return;
    }
    const result = JSON.parse(Buffer.from(m[1], 'base64').toString('utf8'));
    for (const line of result.lines) console.log(line);
    if (result.failed || result.total === 0 || code !== 0) {
      if (code !== 0) console.error(`chrome exited ${code}`);
      process.exitCode = 1;
    }
  } finally {
    server.close();
  }
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main().catch((e) => { console.error(e && e.stack || e); process.exit(2); });
}
