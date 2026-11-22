// Criterion 4: hot reload as a release gate, in the browser. Run by
// e2e/manifold/tests/browser_reload.rs.
//
//   node e2e/browser/reload.mjs <engine tree> <stage folder> <grapple folder> <saves>
//
// <engine tree> is e2e/browser/build-bundle.sh's; <stage folder> holds
// base-standins.mod and patina-e2e-browser.mod (the body every player joins as);
// <grapple folder> is the grapple with its rope, built with its names: a dev mod, the
// largest example a browser runs (rung 15: its browser artifact is the largest). The
// engine's harness host serves it in a development session, and a headless, muted page
// on the no-game page joins it (as dev.mjs does).
//
// For each save, asked of the test on standard output (`SAVE <n>`) and answered on
// standard input (`SAVED <build µs>`, or `FAILED <errors>`), the page is watched, every
// few milliseconds from inside the page, until it runs the new code:
//
//   - announced: the page heard the server announce the reload (its script feed's
//     generation of the mod moves);
//   - live: the page swapped the new code in (its generation of the mod moves);
//   - the page's own cost, as the page measures it (`reloadCosts`): the artifact's
//     bytes, and the milliseconds from the artifact to its instantiated code (the
//     check, the glue generated in the page's worker, the jco instantiation).
//
// Times are the wall clock's milliseconds (`Date.now()`, the same clock in the page
// and here). Each save prints `RELOAD {json}`; the run ends `reload: PASS` and exit 0,
// or the first failure and exit 1.

import { existsSync, readdirSync } from 'node:fs';
import { join } from 'node:path';
import { createInterface } from 'node:readline';
import { pathToFileURL } from 'node:url';

const [tree, stage, grapple, savesArg] = process.argv.slice(2);
const saves = Number(savesArg);
if (!tree || !stage || !grapple || !(saves > 0)) {
  console.error('usage: node e2e/browser/reload.mjs <engine tree> <stage folder> <grapple folder> <saves>');
  process.exit(2);
}
const E2E = join(tree, 'crates/manifold-host-web/e2e');
const BUILT = join(tree, 'target/patina-browser');
process.env.MP_HOST_BIN = join(BUILT, 'canary-mp-host');
const { BUNDLES, requireBundle } = await import(pathToFileURL(join(E2E, 'bundle.mjs')));
const { joinBrowser, startHost } = await import(pathToFileURL(join(E2E, 'test-browser.mjs')));
requireBundle(BUNDLES.noGame);

const MOD = 'patina-grapple';
// A save the page has not taken within this is a failure (a backstop, not a measure).
const LIVE_MS = 30000;

const pause = (ms) => new Promise((r) => setTimeout(r, ms));
function fail(what, evidence) {
  throw new Error(`${what}: ${JSON.stringify(evidence)}`);
}

const mods = [
  join(BUILT, 'test-world.mod'),
  // Not the host game canary-station: the grapple builds on base-player, which binds the
  // engine's movement role as canary-station does, and the engine refuses one role bound
  // twice. base-player is this session's game (ladder-on-base).
  // The base packs the grapple builds on, as the test staged them (ladder-on-base).
  ...readdirSync(stage)
    .filter((f) => f.startsWith('base-') && f.endsWith('.mod') && f !== 'base-standins.mod')
    .sort()
    .map((f) => join(stage, f)),
  join(stage, 'base-standins.mod'),
  join(stage, 'patina-e2e-browser.mod'),
];
for (const mod of mods) if (!existsSync(mod)) throw new Error(`${mod} is missing`);

const answers = createInterface({ input: process.stdin })[Symbol.asyncIterator]();
// Ask the test for save `n`: when it was written (here), and the build's µs.
async function save(n) {
  console.log(`SAVE ${n}`);
  const { value, done } = await answers.next();
  const savedAt = Date.now();
  const m = /^SAVED (\d+)$/.exec(value ?? '');
  if (done || !m) fail(`save ${n} did not build`, value ?? 'no answer');
  return { savedAt, buildUs: Number(m[1]) };
}

// Watch the page from inside it until its generation of the mod passes `loaded0`:
// when the announcement and the new code arrived, and what the page says it cost.
// The page's frames are timed meanwhile: the page's reload runs on the thread that
// draws them, so how long they take is what its work waits behind.
function watch(page, announced0, loaded0) {
  return page.page.evaluate(async ({ mod, announced0, loaded0, limit }) => {
    const wasm = await import('./pkg/manifold_host_web.js');
    const frames = [];
    let drawing = true;
    const frame = (t) => {
      frames.push(t);
      if (drawing) requestAnimationFrame(frame);
    };
    requestAnimationFrame(frame);
    const framesOf = (from, to) => {
      const gaps = [];
      for (let i = 1; i < frames.length; i += 1) gaps.push(frames[i] - frames[i - 1]);
      gaps.sort((a, b) => a - b);
      return {
        frameMs: gaps.length ? Math.round(gaps[gaps.length >> 1] * 10) / 10 : null,
        frameMaxMs: gaps.length ? Math.round(gaps[gaps.length - 1] * 10) / 10 : null,
        framesAnnouncedToLive: frames.filter((t) => t >= from && t <= to).length,
      };
    };
    const end = Date.now() + limit;
    let announced = null;
    let announcedAt = null;
    let last = null;
    while (Date.now() < end) {
      last = JSON.parse(wasm.test_mod_generations());
      const now = Date.now();
      if (announced === null && (last.announced?.[mod] ?? -1) > announced0) {
        announced = now;
        announcedAt = performance.now();
      }
      if ((last.loaded?.[mod] ?? -1) > loaded0) {
        drawing = false;
        const at = performance.now();
        return { announced: announced ?? now, live: now, last, ...framesOf(announcedAt ?? at, at) };
      }
      await new Promise((r) => setTimeout(r, 2));
    }
    drawing = false;
    return { announced, live: null, last };
  }, { mod: MOD, announced0, loaded0, limit: LIVE_MS });
}

const host = await startHost({ mods, devMods: [grapple], devSession: true });
let page;
try {
  if (!host.modules.some((m) => m.startsWith(`${MOD}@`))) fail(`the host did not load ${MOD}`, host.modules);
  page = await joinBrowser(host);
  await pause(3000);
  let g = await page.modGenerations();
  if (g.loaded?.[MOD] === undefined) fail('the dev mod did not reach the page', g);

  const rows = [];
  for (let n = 0; n < saves; n += 1) {
    g = await page.modGenerations();
    const announced0 = g.announced?.[MOD] ?? -1;
    const loaded0 = g.loaded[MOD];
    const watching = watch(page, announced0, loaded0);
    const { savedAt, buildUs } = await save(n);
    const seen = await watching;
    if (seen.live === null) fail(`save ${n}: the page never took the reload`, seen.last);
    if (seen.last.reloads?.[MOD] !== 'reloaded') fail(`save ${n}: the page did not reload`, seen.last.reloads);
    const cost = seen.last.reloadCosts?.[MOD];
    if (!cost) fail(`save ${n}: the page reports no cost`, seen.last);
    const row = {
      save: n,
      buildUs,
      generation: seen.last.loaded[MOD],
      announcedMs: seen.announced - savedAt,
      liveMs: seen.live - savedAt,
      announcedToLiveMs: seen.live - seen.announced,
      pageMs: cost.ms,
      bytes: cost.bytes,
      frameMs: seen.frameMs,
      frameMaxMs: seen.frameMaxMs,
      framesAnnouncedToLive: seen.framesAnnouncedToLive,
    };
    rows.push(row);
    console.log(`RELOAD ${JSON.stringify(row)}`);
    // The game runs a moment between saves.
    await pause(700);
  }

  const feed = await page.scriptProblems(0);
  const local = feed.local.filter(([, r]) => r && typeof r === 'object' && 'Problem' in r);
  if (local.length || feed.merged.length) fail('the page reports problems', { local, merged: feed.merged });
  if (page.errors.length) fail('the page errors', page.errors);
  console.log(`reload: PASS ${rows.length} saves`);
} catch (error) {
  console.error(`reload: FAIL ${error.message}`);
  console.error(`--- host log tail ---\n${host.log().split('\n').slice(-40).join('\n')}`);
  if (page) console.error(`--- page console tail ---\n${page.console.slice(-40).join('\n')}`);
  process.exitCode = 1;
} finally {
  await page?.close();
  await host.close();
  process.stdin.destroy();
}
