// Rung 15, stage 4: published `.mod`s through the browser client's own delivered-mod
// path, in headless Chromium, muted.
//
// `probe_delivered_artifact` (crates/manifold-host-web/src/lib.rs) is the load a
// join's delivered mods take: it reads the archive as a server's browser artifact,
// checks the contract summary against the component, generates the jco glue from
// the component in a worker (manifold-jco-glue: the names check, the pinned
// generator) and instantiates it (metered, NaN-canonicalised, its guest state
// hooked). The engine's own gate (assert-delivered-glue.mjs) runs it on
// delivery-probe; this runs it, the same way, on each `.mod` given: once cold, and
// once more in the same page, where the glue comes from the page's cache.
//
//   node e2e/browser/load.mjs <engine tree with its web bundle built> <a.mod>...
//
// The tree is `e2e/browser/build-bundle.sh`'s. Muted twice over: the engine's
// Chromium launcher passes `--mute-audio`, and the page is opened with `?mute=1`; the
// browser's profile is a fresh one of its own. With LOAD_ROUNDS=<n> (1 by default)
// each mod is loaded so, each time in a fresh page, for a time to hold to. It prints
// one `LOAD {json}` line per mod and round, then `{"ok": ...}`, and exits nonzero
// unless every load loaded.

import { spawn } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { basename, join } from 'node:path';
import { pathToFileURL } from 'node:url';

const [engine, ...mods] = process.argv.slice(2);
if (!engine || mods.length === 0) {
  console.error('usage: node e2e/browser/load.mjs <engine tree> <a.mod>...');
  process.exit(2);
}
const E2E = join(engine, 'crates/manifold-host-web/e2e');
const { launchChromium } = await import(pathToFileURL(join(E2E, 'browser-platform.mjs')));
const { BUNDLES, requireBundle } = await import(pathToFileURL(join(E2E, 'bundle.mjs')));
// The no-game bundle (build-bundle.sh): the page bakes no game, as a join's does.
requireBundle(BUNDLES.noGame);

const PORT = Number(process.env.PROBE_PORT || 8133);
const LOAD_TIMEOUT_MS = 90000;

async function waitServer(url) {
  const end = Date.now() + 15000;
  while (Date.now() < end) {
    try { if ((await fetch(url)).ok) return; } catch {}
    await new Promise((r) => setTimeout(r, 100));
  }
  throw new Error('static server timeout');
}

/** Load `archive` twice in one fresh page: cold, then from the page's glue cache. */
async function probe(browser, archive) {
  const page = await browser.newPage();
  const pageErrors = [];
  const console_ = [];
  page.on('pageerror', (e) => pageErrors.push(e.message));
  page.on('console', (m) => { if (m.type() === 'error' || m.type() === 'warning') console_.push(m.text()); });
  const glueWorkers = [];
  page.on('worker', (worker) => {
    if (worker.url().endsWith('glue-worker.js')) glueWorkers.push(worker.url());
  });
  await page.goto(`http://localhost:${PORT}/?mp=1&mute=1`, { waitUntil: 'load' });
  await page.waitForFunction(() => window.__MP_READY__ === true, null, { timeout: 60000 });
  const loads = [];
  for (const pass of ['cold', 'warm']) {
    const before = glueWorkers.length;
    const result = await page.evaluate(async ({ b64, timeoutMs }) => {
      const bytes = Uint8Array.from(atob(b64), (c) => c.charCodeAt(0));
      const wasm = await import('./pkg/manifold_host_web.js');
      let loaded = null;
      let error = null;
      let timer;
      const start = performance.now();
      try {
        loaded = await Promise.race([
          wasm.probe_delivered_artifact(bytes),
          new Promise((_, reject) => {
            timer = setTimeout(() => reject(new Error(`no answer in ${timeoutMs} ms`)), timeoutMs);
          }),
        ]);
      } catch (e) {
        error = String(e?.message ?? e);
      } finally {
        clearTimeout(timer);
      }
      const took = performance.now() - start;
      return { loaded, error, ms: Math.round(took), us: Math.round(took * 1000) };
    }, { b64: archive.toString('base64'), timeoutMs: LOAD_TIMEOUT_MS });
    loads.push({ pass, ...result, glueWorkers: glueWorkers.length - before });
  }
  await page.close();
  return { loads, pageErrors, console: console_ };
}

let server;
let browser;
let ok = true;
try {
  server = spawn(process.execPath, [join(E2E, 'serve.mjs')], {
    env: { ...process.env, SP_PORT: String(PORT) }, stdio: 'inherit',
  });
  await waitServer(`http://localhost:${PORT}/`);
  browser = await launchChromium({ args: ['--no-sandbox', '--disable-setuid-sandbox'] });
  const rounds = Number(process.env.LOAD_ROUNDS || 1);
  for (let round = 0; round < rounds; round++) {
    for (const path of mods) {
      const archive = readFileSync(path);
      const result = await probe(browser, archive);
      const loaded = result.loads.every((l) => l.loaded !== null && l.error === null);
      ok &&= loaded && result.pageErrors.length === 0;
      console.log(`LOAD ${JSON.stringify({ mod: basename(path), round, bytes: archive.length, loaded, ...result })}`);
    }
  }
  console.log(JSON.stringify({ ok }));
} finally {
  if (browser) await browser.close();
  if (server) server.kill('SIGTERM');
}
process.exit(ok ? 0 : 1);
