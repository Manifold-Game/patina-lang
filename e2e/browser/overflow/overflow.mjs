// An int overflow on the browser host (e2e/browser/overflow/README.md): browser
// singleplayer on the bundle e2e/browser/overflow/build-web.sh builds (the engine's
// test game with patina-overflow baked), its server in the page's worker. The world
// component's timer adds past the largest int each second; the server's console is
// read as a player reads it: `/scripts problems` until one names the overflow, then
// `/scripts log` for the failed runs' prints.
//
//   node e2e/browser/overflow/overflow.mjs <engine tree>
//
// Prints `OVERFLOW {json}`: the problems' and the log's lines. Exits 0 once a problem
// names the overflow, or 1 with the failure.

import { spawn } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';

const [tree] = process.argv.slice(2);
if (!tree) {
  console.error('usage: node e2e/browser/overflow/overflow.mjs <engine tree>');
  process.exit(2);
}
const E2E = join(tree, 'crates/manifold-host-web/e2e');
const record = JSON.parse(readFileSync(join(tree, 'crates/manifold-host-web/web/bundle-modules.json'), 'utf8'));
if (record.game_crate !== 'patina-overflow-web') {
  console.error(`overflow: the tree's bundle is ${record.game_crate}'s: run e2e/browser/overflow/build-web.sh`);
  process.exit(2);
}
const { launchChromium } = await import(pathToFileURL(join(E2E, 'browser-platform.mjs')));

const PORT = Number(process.env.OVERFLOW_PORT || 8158);
const PAGE_URL = `http://localhost:${PORT}/`;
const pause = (ms) => new Promise((r) => setTimeout(r, ms));

const server = spawn(process.execPath, [join(E2E, 'serve.mjs')], {
  stdio: ['ignore', 'inherit', 'inherit'],
  env: { ...process.env, SP_PORT: String(PORT) },
});
let browser;
try {
  const up = Date.now() + 15000;
  for (;;) {
    try {
      if ((await fetch(PAGE_URL)).ok) break;
    } catch { /* not up yet */ }
    if (Date.now() > up) throw new Error(`no page at ${PAGE_URL}`);
    await pause(150);
  }
  browser = await launchChromium({ args: ['--no-sandbox', '--disable-setuid-sandbox', '--mute-audio'] });
  const page = await browser.newPage();
  const errors = [];
  page.on('pageerror', (e) => errors.push(e.message));
  page.on('console', (m) => {
    if (m.type() === 'error') errors.push(m.text());
  });
  await page.goto(PAGE_URL, { waitUntil: 'load' });
  await page.waitForFunction(
    () => {
      const st = window.__STATE__?.state;
      return st === 'Running' || (st && typeof st === 'object' && 'Error' in st);
    },
    null,
    { timeout: 180000, polling: 250 },
  );
  const state = await page.evaluate(() => window.__STATE__?.state);
  if (state !== 'Running') throw new Error(`the page did not reach Running: ${JSON.stringify(state)}`);

  // A console command's reply: the server's last lines after it ran.
  async function run(command) {
    await page.evaluate(async (c) => {
      const wasm = await import('./pkg/manifold_host_web.js');
      wasm.test_run_console_command(c);
    }, command);
    await pause(1000);
    const lines = (
      await page.evaluate(async () => {
        const wasm = await import('./pkg/manifold_host_web.js');
        return wasm.test_console_server_lines();
      })
    ).split('\n');
    return lines.slice(-60);
  }

  const end = Date.now() + 60000;
  let problems = [];
  while (Date.now() < end) {
    problems = await run('/scripts problems patina-overflow');
    if (problems.some((l) => l.includes('overflowed'))) break;
    await pause(1000);
  }
  const log = await run('/scripts log patina-overflow last 20');
  console.log(`OVERFLOW ${JSON.stringify({ problems, log, pageErrors: errors.slice(0, 10) })}`);
  if (!problems.some((l) => l.includes('overflowed'))) {
    throw new Error(`no problem named the overflow in 60 s: ${JSON.stringify(problems.slice(-30))}`);
  }
  console.log('overflow: PASS');
} catch (error) {
  console.error(`overflow: FAIL ${error.stack ?? error}`);
  process.exitCode = 1;
} finally {
  await browser?.close();
  server.kill();
}
