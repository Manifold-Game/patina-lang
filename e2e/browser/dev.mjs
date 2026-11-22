// Rung 15, stage 6: a development session with a browser player, run by
// e2e/manifold/tests/browser_dev.rs.
//
//   node e2e/browser/dev.mjs <engine tree> <stage folder> <grapple folder> [join|reload]
//
// <engine tree> is e2e/browser/build-bundle.sh's; <stage folder> holds
// base-standins.mod and patina-e2e-browser.mod (the body every player joins as);
// <grapple folder> is the grapple with its rope, built with its names, a dev mod. The
// engine's harness host serves it in a development session with the host game's and
// the stage's mods installed, and a headless, muted page on the no-game page joins it
// (the engine's E3). Each save is asked of the test on standard output (`SAVE
// <edit>`) and answered on standard input (`SAVED`, or `FAILED <errors>`); the test
// builds it as `patina watch` builds a save, and the running session reloads it, the
// page too (the engine's E4).
//
//   1. The dev mod reaches the page: held, the grapple is predicted and the rope
//      drawn with the setting's sag (0.15), nothing undone or diverged.
//   2. `SAVE on-frame` (the rope's sag drawn as 0.4): the page's generation of the
//      mod moves, and its frame draws the rope with the new sag.
//   3. `SAVE press` (its trace reaches 3 m, short of the floor 5.2 m ahead): the
//      generation moves again and the page registers its predicted handlers anew
//      (their registration generation moves); the next press is predicted, hits
//      nothing and draws no rope, and nothing is undone or diverged: the page
//      predicted the new code (the old code's pull would have been undone by the
//      server's answer).
//   4. No script problem, no page error.
//
// `join` (the engine's E3) runs 1 and 4; `reload` (E3 and E4, the default) all of it.
//
// The page does not render: a rope drawn without a posed model starts at the body's
// root, which this test does not look at (stage 5's does). It prints `dev: PASS
// {evidence}` and exits 0, or the first failure and 1.

import { existsSync, readdirSync } from 'node:fs';
import { join } from 'node:path';
import { createInterface } from 'node:readline';
import { pathToFileURL } from 'node:url';

const [tree, stage, grapple, mode = 'reload'] = process.argv.slice(2);
if (!tree || !stage || !grapple || !['join', 'reload'].includes(mode)) {
  console.error('usage: node e2e/browser/dev.mjs <engine tree> <stage folder> <grapple folder> [join|reload]');
  process.exit(2);
}
const E2E = join(tree, 'crates/manifold-host-web/e2e');
const BUILT = join(tree, 'target/patina-browser');
process.env.MP_HOST_BIN = join(BUILT, 'canary-mp-host');
const { BUNDLES, requireBundle } = await import(pathToFileURL(join(E2E, 'bundle.mjs')));
const { joinBrowser, startHost } = await import(pathToFileURL(join(E2E, 'test-browser.mjs')));
requireBundle(BUNDLES.noGame);

const MOD = 'patina-grapple';
const GRAPPLE = 'patina-grapple:grapple';
const HOLD_TICKS = 60;
const AIM_DOWN = -307;
const RELOAD_MS = 60000;

const pause = (ms) => new Promise((r) => setTimeout(r, ms));
const near = (a, b, m) => Math.hypot(a[0] - b[0], a[1] - b[1], a[2] - b[2]) <= m;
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

// The test's answers, a line each.
const answers = createInterface({ input: process.stdin })[Symbol.asyncIterator]();
async function save(edit) {
  console.log(`SAVE ${edit}`);
  const { value, done } = await answers.next();
  if (done || value !== 'SAVED') fail(`the save ${edit} did not build`, value ?? 'no answer');
}

// Every frame for `ms`: the page's ropes of the mod (each its `sag` and its two
// points), its body, and its predicted reactions (undone and stopped cues are taken
// by each read).
function sample(browser, ms) {
  return browser.page.evaluate(async ({ ms, mod }) => {
    const wasm = await import('./pkg/manifold_host_web.js');
    const out = { pending: [], undone: [], stoppedCues: [], divergences: [], frames: [] };
    const end = performance.now() + ms;
    while (performance.now() < end) {
      const r = JSON.parse(wasm.test_predicted_reactions());
      for (const key of r.pending) {
        if (!out.pending.some((k) => k[0] === key[0] && k[1] === key[1])) out.pending.push(key);
      }
      out.undone.push(...r.undone);
      out.stoppedCues.push(...r.stoppedCues);
      out.divergences.push(...r.divergences);
      const ropes = JSON.parse(wasm.test_frame_shapes(mod))
        .filter((s) => s.shape && 'Rope' in s.shape)
        .map((s) => ({ sag: s.shape.Rope.sag, points: s.points }));
      out.frames.push({ body: window.__FULLER_BOOT__?.controlledPos ?? null, ropes });
      await new Promise((r) => requestAnimationFrame(r));
    }
    return out;
  }, { ms, mod: MOD });
}

// Hold the grapple and sample while held; then wait for the release and check the
// rope is gone. What was drawn while held (with `drawsNothing`, that nothing was).
async function grappleOnce(browser, what, drawsNothing = false) {
  const start = await browser.page.evaluate(() => window.__FULLER_BOOT__?.controlledPos ?? null);
  await browser.holdAction(GRAPPLE, HOLD_TICKS);
  const held = await sample(browser, 2000);
  if (held.pending.length === 0) fail(`${what}: the press was never predicted`, { frames: held.frames.length });
  if (held.undone.length || held.stoppedCues.length) fail(`${what}: the prediction was undone`, held);
  if (held.divergences.length) fail(`${what}: the prediction diverged`, held.divergences);
  const drawn = held.frames.filter((f) => f.ropes.length);
  if (drawsNothing) {
    if (drawn.length) fail(`${what}: a rope while held`, drawn.slice(-2));
  } else if (drawn.length === 0) {
    fail(`${what}: no rope while held`, held.frames.slice(-3));
  }
  await pause(4000);
  const after = await sample(browser, 1000);
  if (after.frames.some((f) => f.ropes.length)) fail(`${what}: a rope after release`, after.frames.slice(-2));
  if (after.undone.length || after.divergences.length) fail(`${what}: undone after release`, after);
  return { start, rope: drawn[drawn.length - 1]?.ropes[0] ?? null, predicted: held.pending };
}

// The page's predicted handlers' registration generation, once it moves past `from`.
async function handlersReloaded(browser, from) {
  const end = Date.now() + RELOAD_MS;
  let last;
  while (Date.now() < end) {
    last = await browser.predictedReactions();
    if (last.generation !== undefined && last.generation > from) return last.generation;
    await pause(250);
  }
  fail('the page never registered the new predicted handlers', { from, last });
}

// The page's generation of the mod, once it moves past `from`.
async function reloaded(browser, from) {
  const end = Date.now() + RELOAD_MS;
  let last;
  while (Date.now() < end) {
    last = await browser.modGenerations();
    const now = last.loaded?.[MOD];
    if (now !== undefined && now > from) return now;
    await pause(250);
  }
  fail('the page never took the reload', { from, last });
}

const host = await startHost({ mods, devMods: [grapple], devSession: true });
let page;
try {
  for (const id of [MOD, 'patina-e2e-browser', 'base-standins']) {
    if (!host.modules.some((m) => m.startsWith(`${id}@`))) fail(`the host did not load ${id}`, host.modules);
  }
  page = await joinBrowser(host);
  await pause(3000);
  const g0 = (await page.modGenerations()).loaded?.[MOD];
  if (g0 === undefined) fail('the dev mod did not reach the page', await page.modGenerations());
  await page.page.evaluate(async (dy) => {
    const wasm = await import('./pkg/manifold_host_web.js');
    wasm.test_look_pitch_delta(dy);
  }, AIM_DOWN);
  await pause(500);

  // 1. As built.
  const first = await grappleOnce(page, 'as built');
  if (Math.abs(first.rope.sag - 0.15) > 1e-6) fail('the setting\'s sag', first.rope);
  if (near(first.rope.points[1], first.start, 0.5)) fail('the anchor is where the presser stood', first);

  let second = null;
  let third = null;
  let generations = [g0];
  let handlers = null;
  if (mode === 'reload') {
    // 2. An edit to `on frame`.
    await save('on-frame');
    const g1 = await reloaded(page, g0);
    second = await grappleOnce(page, 'after the on-frame edit');
    if (Math.abs(second.rope.sag - 0.4) > 1e-6) fail('the page did not draw the edit', second.rope);

    // 3. An edit to the predicted press.
    const h1 = (await page.predictedReactions()).generation;
    if (h1 === undefined) fail('the page reports no handler registration', await page.predictedReactions());
    await save('press');
    const g2 = await reloaded(page, g1);
    const h2 = await handlersReloaded(page, h1);
    third = await grappleOnce(page, 'after the press edit', true);
    generations = [g0, g1, g2];
    handlers = [h1, h2];
  }

  // 4. Nothing reported, no page error.
  const feed = await page.scriptProblems(0);
  const local = feed.local.filter(([, r]) => r && typeof r === 'object' && 'Problem' in r);
  if (local.length || feed.merged.length) fail('the page reports problems', { local, merged: feed.merged });
  if (page.errors.length) fail('the page errors', page.errors);

  console.log(`dev: PASS ${JSON.stringify({ mode, generations, handlers, first, second, third })}`);
} catch (error) {
  console.error(`dev: FAIL ${error.message}`);
  console.error(`--- host log tail ---\n${host.log().split('\n').slice(-40).join('\n')}`);
  if (page) console.error(`--- page console tail ---\n${page.console.slice(-40).join('\n')}`);
  process.exitCode = 1;
} finally {
  await page?.close();
  await host.close();
  process.stdin.destroy();
}
