// The call bench in the browser (bench/browser-calls/README.md): browser singleplayer
// on the bundle bench/browser-calls/build-web.sh builds (the engine's test game with
// the bench's Patina mods baked), its server in the page's worker running the same
// mods `e2e/manifold/tests/call_costs.rs` runs natively. The server's own cost ledger
// is read through its console (`/scripts cost`), as a player reads it.
//
//   node bench/browser-calls/calls.mjs <engine tree>
//
// Each caller mod's timer row over the ledger's window (600 ticks): its runs, its
// fuel (the row's per-tick mean times the window; the browser's ledger counts none:
// every row reads 0) and its wall time. One call: (a run of the loop with calls − a
// run without) / 2,000. A window to settle (the page's wasm tiers up from its baseline
// compiler as it runs), then three readings a window apart. Each caller says once in
// the script log whether its loop ran. The trait callers (through `world.all`) must
// have run; the direct callers (through the player who joined) are measured where they
// ran, and reported as not run where the page's server never told them of the join.
// Prints `CALLS {json}` a reading and a summary; exits 0, or 1 with the failure.

import { spawn } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';

const [tree] = process.argv.slice(2);
if (!tree) {
  console.error('usage: node bench/browser-calls/calls.mjs <engine tree>');
  process.exit(2);
}
const E2E = join(tree, 'crates/manifold-host-web/e2e');
const record = JSON.parse(readFileSync(join(tree, 'crates/manifold-host-web/web/bundle-modules.json'), 'utf8'));
if (record.game_crate !== 'patina-calls-web') {
  console.error(`calls: the tree's bundle is ${record.game_crate}'s: run bench/browser-calls/build-web.sh`);
  process.exit(2);
}
const { launchChromium } = await import(pathToFileURL(join(E2E, 'browser-platform.mjs')));

const PORT = Number(process.env.CALLS_PORT || 8157);
const PAGE_URL = `http://localhost:${PORT}/`;
const DIRECT = ['patina-calls-store', 'patina-calls-answer', 'patina-calls-none'];
const TRAIT = ['patina-calls-trait-store', 'patina-calls-trait-answer', 'patina-calls-trait-none'];
const MODS = [...DIRECT, ...TRAIT];
const TURNS = 2000;
const READINGS = 3;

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
    else if (/patina|trap|problem|player_joined/i.test(m.text())) errors.push(`${m.type()}: ${m.text()}`);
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
  const platform = await page.evaluate(() => {
    // The page's clock's step: the smallest difference performance.now() shows.
    let step = Infinity;
    let last = performance.now();
    for (let i = 0; i < 200000; i += 1) {
      const now = performance.now();
      if (now > last) {
        step = Math.min(step, now - last);
        last = now;
      }
    }
    return { crossOriginIsolated, hardwareConcurrency: navigator.hardwareConcurrency, clockStepUs: step * 1000 };
  });
  console.log(`CALLS ${JSON.stringify({ host: 'browser', platform, userAgent: await browser.version?.() })}`);

  // `/scripts cost`, and its reply: the rows after its last header. A reply is the
  // ledger when the command ran, so the command is sent again each second until a
  // reply names every bench's timer (the first ones, at the world's first ticks, name
  // none).
  async function cost() {
    const end = Date.now() + 30000;
    let lines = [];
    while (Date.now() < end) {
      await page.evaluate(async () => {
        const wasm = await import('./pkg/manifold_host_web.js');
        wasm.test_run_console_command('/scripts cost');
      });
      await pause(1000);
      const text = await page.evaluate(async () => {
        const wasm = await import('./pkg/manifold_host_web.js');
        return wasm.test_console_server_lines();
      });
      lines = text.split('\n');
      const at = lines.map((l) => l.startsWith('entries over the last')).lastIndexOf(true);
      if (at < 0) continue;
      const window = Number(/over the last (\d+) ticks/.exec(lines[at])[1]);
      const rows = {};
      for (const line of lines.slice(at + 1)) {
        // `  <mod> · <entry>: <calls> calls, <mean>/<p95>/<max>, self <n>, <wall> µs, <b>‰`
        const m = /^\s+(\S+) · (.+?)(?: \(.*\))?: (\d+) calls, (\d+)\/(\d+)\/(\d+), self (\d+), (\d+) µs/.exec(line);
        if (!m) continue;
        (rows[m[1]] ??= []).push({ entry: m[2], calls: +m[3], fuelMean: +m[4], wallUs: +m[8] });
      }
      if (MODS.every((mod) => rows[mod]?.some((r) => r.entry.includes('timer')))) return { window, rows, lines: lines.slice(at) };
    }
    throw new Error(`no /scripts cost reply naming the benches; the server's last lines:\n${lines.slice(-40).join('\n')}`);
  }

  // The server's tick rate, from the first reply's window: settle one window.
  let first = await cost();
  console.log(`CALLS ${JSON.stringify({ host: 'browser', firstReply: first.lines })}`);
  const tickMs = 25; // 40 Hz, the engine's default the canary runs at
  await pause(first.window * tickMs);
  const readings = [];
  for (let reading = 0; reading < READINGS; reading += 1) {
    await pause(first.window * tickMs);
    const { window, rows } = await cost();
    const perRun = {};
    for (const mod of MODS) {
      const t = rows[mod].filter((r) => r.entry.includes('timer'));
      const calls = t.reduce((a, r) => a + r.calls, 0);
      const wallUs = t.reduce((a, r) => a + r.wallUs, 0);
      const fuel = t.reduce((a, r) => a + r.fuelMean * window, 0);
      if (calls < 5) throw new Error(`${mod}'s timer ran ${calls} times in the window`);
      perRun[mod] = { runs: calls, wallUsPerRun: wallUs / calls, fuelPerRun: fuel / calls };
      console.log(`CALLS ${JSON.stringify({ host: 'browser', reading, mod, ...perRun[mod] })}`);
    }
    readings.push(perRun);
  }
  // Whether each loop ran: each caller prints once what its loop added up to (2001000,
  // or 2003000 where each turn adds `read`'s 1), or 0 where it found nothing to call.
  await page.evaluate(async () => {
    const wasm = await import('./pkg/manifold_host_web.js');
    wasm.test_run_console_command('/scripts log last 200');
  });
  await pause(1000);
  const told = (
    await page.evaluate(async () => {
      const wasm = await import('./pkg/manifold_host_web.js');
      return wasm.test_console_server_lines();
    })
  )
    .split('\n')
    .filter((l) => l.includes('bench: '));
  console.log(`CALLS ${JSON.stringify({ host: 'browser', told })}`);
  const ran = (mod) => told.some((l) => l.includes(` ${mod} `) && /bench: [1-9]/.test(l));
  if (!TRAIT.every(ran)) {
    // Why: the session's script problems, and the page's errors.
    await page.evaluate(async () => {
      const wasm = await import('./pkg/manifold_host_web.js');
      wasm.test_run_console_command('/scripts problems');
    });
    await pause(1000);
    const lines = (
      await page.evaluate(async () => {
        const wasm = await import('./pkg/manifold_host_web.js');
        return wasm.test_console_server_lines();
      })
    ).split('\n');
    console.log(`CALLS ${JSON.stringify({ host: 'browser', serverLines: lines.slice(-60), pageErrors: errors.slice(-20) })}`);
    throw new Error(`not every trait caller's loop ran over the ledger: ${JSON.stringify(told)}`);
  }
  const median = (v) => v.slice().sort((a, b) => a - b)[Math.floor(v.length / 2)];
  const call = (mod, none) => median(readings.map((r) => (r[mod].wallUsPerRun - r[none].wallUsPerRun) / TURNS));
  const direct = DIRECT.every(ran)
    ? {
        storeUs: call('patina-calls-store', 'patina-calls-none'),
        answerUs: call('patina-calls-answer', 'patina-calls-none'),
        loopUsPerRun: median(readings.map((r) => r['patina-calls-none'].wallUsPerRun)),
      }
    : { notRun: 'no player with a tally: the direct callers were never told of the join' };
  console.log(`CALLS ${JSON.stringify({
    host: 'browser',
    summary: true,
    trait: {
      storeUs: call('patina-calls-trait-store', 'patina-calls-trait-none'),
      answerUs: call('patina-calls-trait-answer', 'patina-calls-trait-none'),
      loopUsPerRun: median(readings.map((r) => r['patina-calls-trait-none'].wallUsPerRun)),
    },
    direct,
  })}`);
  if (errors.length) console.error(`calls: the page reported errors: ${JSON.stringify(errors.slice(0, 10))}`);
  console.log('calls: PASS');
} catch (error) {
  console.error(`calls: FAIL ${error.stack ?? error}`);
  process.exitCode = 1;
} finally {
  await browser?.close();
  server.kill();
}
