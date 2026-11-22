// Rung 15, stage 5: the grapple and its rope run in the browser host
// (`specs/rung-15.md` 1.5), staged by e2e/manifold/tests/browser_grapple.rs.
//
//   node e2e/browser/grapple.mjs <engine tree> <stage folder>
//
// <engine tree> is e2e/browser/build-bundle.sh's: the no-game web bundle, the
// harness host (target/patina-browser/canary-mp-host) and the host game's two
// published mods. <stage folder> holds patina-grapple.mod (the grapple with its
// rope), base-standins.mod and patina-e2e-browser.mod (the body every player joins
// as: the grapple, the rope and a model with a `hand_r` socket).
//
// Through the engine's own test browser (test-browser.mjs), as its gate
// assert-delivered-client-code.mjs runs, in two sessions of the host with the mods
// installed, each joined by headless, muted pages on the no-game page with every mod
// delivered:
//
//   1. Predicted (a page that does not render, so it samples every frame): the
//      presser aims at the floor and holds the grapple; its page predicts the press,
//      and nothing is undone, stopped or diverged, before or after release.
//   2. Drawn (pages that render, WebGPU on SwiftShader unless GATE_WEBGPU says
//      otherwise: a page that draws nothing poses no model, and a socket then
//      resolves at the body's root): while the grapple is held, the presser's frame
//      holds one rope to the anchor, a point of the floor ahead within the
//      grapple's 30 m, and comes to draw it from its posed hand (near its body, off
//      its root; once the model is posed, every frame does); the observer's page
//      draws the presser's rope to the same anchor from the presser's hand; after
//      release neither draws one; nothing is undone or diverged.
//
// In both, no page reports a script problem or a page error.
//
// It prints `grapple: PASS {evidence}` and exits 0, or the first failure and 1.

import { existsSync, readdirSync } from 'node:fs';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';

const [tree, stage] = process.argv.slice(2);
if (!tree || !stage) {
  console.error('usage: node e2e/browser/grapple.mjs <engine tree> <stage folder>');
  process.exit(2);
}
const E2E = join(tree, 'crates/manifold-host-web/e2e');
const BUILT = join(tree, 'target/patina-browser');
process.env.MP_HOST_BIN = join(BUILT, 'canary-mp-host');
const { BUNDLES, requireBundle } = await import(pathToFileURL(join(E2E, 'bundle.mjs')));
const { webgpuArgs } = await import(pathToFileURL(join(E2E, 'browser-platform.mjs')));
const { joinBrowser, startHost } = await import(pathToFileURL(join(E2E, 'test-browser.mjs')));
requireBundle(BUNDLES.noGame);

const MOD = 'patina-grapple';
const GRAPPLE = 'patina-grapple:grapple';
const RANGE = 30; // the grapple's `range`, metres
// Session 1's hold, in client ticks; session 2's, long enough for its pages, which
// render on the CPU, to pose the model and sample a while (the engine's gate waits up
// to 30 s for its posed hand), and how long after it they wait for the release.
const PREDICTED_HOLD_TICKS = 40;
const HOLD_TICKS = 300;
const HELD_MS = 6000;
const RELEASED_MS = 8000;
// Down at the floor ahead, as rung 7's test aims (0.3 rad, in 1/1024 rad).
const AIM_DOWN = -307;

const pause = (ms) => new Promise((r) => setTimeout(r, ms));
const dist = (a, b) => Math.hypot(a[0] - b[0], a[1] - b[1], a[2] - b[2]);
const near = (a, b, m) => dist(a, b) <= m;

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
  join(stage, 'patina-grapple.mod'),
  join(stage, 'patina-e2e-browser.mod'),
];
for (const mod of mods) if (!existsSync(mod)) throw new Error(`${mod} is missing`);

// Every frame for `ms`: the page's ropes of the grapple's mod, its own body's
// position and, with `predicted`, its predicted reactions (undone and stopped cues
// are taken by each read).
function sample(browser, ms, predicted) {
  return browser.page.evaluate(async ({ ms, predicted, mod }) => {
    const wasm = await import('./pkg/manifold_host_web.js');
    const out = { pending: [], undone: [], stoppedCues: [], divergences: [], frames: [] };
    const end = performance.now() + ms;
    while (performance.now() < end) {
      if (predicted) {
        const r = JSON.parse(wasm.test_predicted_reactions());
        for (const key of r.pending) {
          if (!out.pending.some((k) => k[0] === key[0] && k[1] === key[1])) out.pending.push(key);
        }
        out.undone.push(...r.undone);
        out.stoppedCues.push(...r.stoppedCues);
        out.divergences.push(...r.divergences);
      }
      const shapes = JSON.parse(wasm.test_frame_shapes(mod));
      // A point anchored to an entity the frame can't resolve is null and the overlay
      // doesn't draw that rope (`DrawnShape.points`, "anchored to an entity not in
      // view"): a hard snap's reconcile leaves the page's own entity unresolved for a
      // frame (2026-11-20, loaded runs). Such a rope is not drawn, so not sampled.
      const all = shapes.filter((s) => s.shape && 'Rope' in s.shape).map((s) => s.points);
      const ropes = all.filter((p) => p.every((q) => q !== null));
      out.unresolved = (out.unresolved ?? 0) + (all.length - ropes.length);
      out.frames.push({ body: window.__FULLER_BOOT__?.controlledPos ?? null, ropes });
      await new Promise((r) => requestAnimationFrame(r));
    }
    return out;
  }, { ms, predicted, mod: MOD });
}

// The problems either machine reported: the page's own feed's and the merged feed's.
async function problems(browser) {
  const feed = await browser.scriptProblems(0);
  const local = feed.local.filter(([, record]) => record && typeof record === 'object' && 'Problem' in record);
  return { local, merged: feed.merged };
}

function fail(what, evidence) {
  throw new Error(`${what}: ${JSON.stringify(evidence)}`);
}

// One session: the host, then `pages` joined (each its own launch options), checked
// by `run(...pages)`.
async function session(pages, run) {
  const host = await startHost({ mods, devSession: true });
  const joined = [];
  try {
    for (const id of [MOD, 'patina-e2e-browser', 'base-standins']) {
      if (!host.modules.some((m) => m.startsWith(`${id}@`))) fail(`the host did not load ${id}`, host.modules);
    }
    for (const [i, launch] of pages.entries()) joined.push(await joinBrowser(host, { port: 8131 + i, ...launch }));
    // The session settles: the bodies are down and in view, the grants arrived.
    await pause(3000);
    const evidence = await run(...joined);
    for (const page of joined) {
      const found = await problems(page);
      if (found.local.length || found.merged.length) fail('a page reports problems', found);
      if (page.errors.length) fail('a page errors', page.errors);
    }
    return evidence;
  } catch (error) {
    error.message += `\n--- host log tail ---\n${host.log().split('\n').slice(-40).join('\n')}`;
    if (joined[0]) error.message += `\n--- first page's console tail ---\n${joined[0].console.slice(-40).join('\n')}`;
    throw error;
  } finally {
    for (const page of joined.reverse()) await page.close();
    await host.close();
  }
}

async function aimAtTheFloor(browser) {
  await browser.page.evaluate(async (dy) => {
    const wasm = await import('./pkg/manifold_host_web.js');
    wasm.test_look_pitch_delta(dy);
  }, AIM_DOWN);
  await pause(500);
}

// 1. The press predicted, and kept.
async function predicted(presser) {
  const before = await presser.predictedReactions();
  if (!before.installed || before.handlers === 0) {
    fail('the presser predicts no handler', { before, mods: await presser.modGenerations() });
  }
  await aimAtTheFloor(presser);
  await presser.holdAction(GRAPPLE, PREDICTED_HOLD_TICKS);
  const held = await sample(presser, 3000, true);
  if (held.pending.length === 0) {
    fail('the press was never predicted', { held: { ...held, frames: held.frames.length }, before });
  }
  if (held.undone.length || held.stoppedCues.length) fail('the prediction was undone', held);
  if (held.divergences.length) fail('the prediction diverged', held.divergences);
  // Released: the motion's end is predicted too, and nothing is undone.
  await pause(3000);
  const after = await sample(presser, 1000, true);
  if (after.undone.length || after.stoppedCues.length || after.divergences.length) {
    fail('the prediction was undone after release', after);
  }
  return { predicted: held.pending, frames: held.frames.length };
}

// 2. The rope drawn from the presser's hand on both pages, and gone after release.
async function drawn(presser, observer) {
  const idle = await Promise.all([sample(presser, 500, false), sample(observer, 500, false)]);
  if (idle.some((s) => s.frames.some((f) => f.ropes.length))) fail('a rope before the press', idle);
  await aimAtTheFloor(presser);
  const start = await presser.page.evaluate(() => window.__FULLER_BOOT__?.controlledPos ?? null);
  if (!start) fail('the presser has no body', start);
  await presser.holdAction(GRAPPLE, HOLD_TICKS);
  const [held, watched] = await Promise.all([sample(presser, HELD_MS, true), sample(observer, HELD_MS, false)]);
  if (held.undone.length || held.stoppedCues.length) fail('the prediction was undone', held);
  if (held.divergences.length) fail('the prediction diverged', held.divergences);

  const ropes = held.frames.filter((f) => f.ropes.length);
  if (ropes.length === 0) fail('the presser drew no rope while held', held.frames.slice(-5));
  if (ropes.some((f) => f.ropes.length !== 1)) fail('more than one rope', ropes.find((f) => f.ropes.length !== 1));
  const anchor = ropes[ropes.length - 1].ropes[0][1];
  const posed = (f) => f.body && near(f.ropes[0][0], f.body, 3) && !near(f.ropes[0][0], f.body, 0.05);
  for (const f of ropes) {
    if (!near(f.ropes[0][1], anchor, 1e-6)) fail('the rope\'s end moved', { to: f.ropes[0][1], anchor });
  }
  const firstPosed = ropes.findIndex(posed);
  if (firstPosed < 0) {
    fail('the presser\'s rope is never from its posed hand', { frames: ropes.length, last: ropes[ropes.length - 1] });
  }
  const unposed = ropes.slice(firstPosed).find((f) => !posed(f));
  if (unposed) fail('the presser\'s rope left its posed hand', { firstPosed, unposed });
  const across = Math.hypot(anchor[0] - start[0], anchor[2] - start[2]);
  if (across < 1 || across > RANGE || Math.abs(anchor[1] - start[1]) > 1.5) {
    fail('the anchor is not the floor ahead', { anchor, start });
  }
  // Where the pull holds the presser's body, as its own page drew it last. A frame
  // can have no body (`controlledPos` is null while the page reconciles a hard snap,
  // as a loaded run logged on 2026-11-20): skip those, as `posed` does.
  const bodied = ropes.filter((f) => f.body);
  if (bodied.length === 0) fail('the presser\'s page had no body while it drew the rope', ropes.slice(-3));
  const landed = bodied[bodied.length - 1].body;

  const seen = watched.frames.filter((f) => f.ropes.length);
  if (seen.length === 0) fail('the observer drew no rope', watched.frames.slice(-5));
  const theirs = seen[seen.length - 1].ropes.find((r) => near(r[1], anchor, 1e-6));
  if (!theirs) fail('the observer\'s rope is not to the anchor', { ropes: seen[seen.length - 1].ropes, anchor });
  if (!near(theirs[0], landed, 3) || near(theirs[0], landed, 0.05)) {
    fail('the observer\'s rope is not from the presser\'s hand', { hand: theirs[0], body: landed, frames: seen.length });
  }

  // Released (the hold's ticks run out): the pull ends and the anchor with it.
  await pause(RELEASED_MS);
  const after = await Promise.all([sample(presser, 1000, true), sample(observer, 1000, false)]);
  if (after.some((s) => s.frames.some((f) => f.ropes.length))) {
    fail('a rope after release', after.map((s) => s.frames.filter((f) => f.ropes.length).slice(-2)));
  }
  if (after[0].undone.length || after[0].stoppedCues.length || after[0].divergences.length) {
    fail('the prediction was undone after release', after[0]);
  }
  return {
    anchor,
    start,
    hand: ropes[ropes.length - 1].ropes[0][0],
    body: landed,
    observerHand: theirs[0],
    framesWithRope: { presser: ropes.length, observer: seen.length },
    presserFramesBeforePosed: firstPosed,
  };
}

try {
  const press = await session([{}], predicted);
  const gpu = { args: webgpuArgs({ ...process.env, GATE_WEBGPU: process.env.GATE_WEBGPU ?? 'swiftshader' }) };
  const rope = await session([gpu, gpu], drawn);
  console.log(`grapple: PASS ${JSON.stringify({ press, rope })}`);
} catch (error) {
  console.error(`grapple: FAIL ${error.message}`);
  process.exitCode = 1;
}
