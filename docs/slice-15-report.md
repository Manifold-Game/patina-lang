# Slice 15: Patina in the browser

DRAFT: stages 0 to 5 are built, and the engine's E7 followed up; stage 6 waits on the
engine's E3 and E4; stage 7's costs are measured but for the browser's (its page bundle
and its load times, after E4). The rung's full run is not yet.

The fifteenth rung of the ladder adds no example: it gives every example with predicted
or client code a browser form, and runs it in a browser player's client. The examples
are the grapple with its rope (08-grapple: a predicted press, a client component's
`on frame`) and the frost staff (12-frost-staff: a predicted cast).

**What is true at the end, in short.**

- **`patina publish`** builds a mod to ship and has the engine's own packer make its
  delivery `.mod`, with its browser form: the declarations checked, the contract summary
  derived, the browser bundle transpiled with the pinned jco, the Wasmtime/jco parity gate
  run in Chromium, the archive packed. Both examples publish, **every parity case
  compared** (the grapple's six: the rope's frame, three predicted handlers, an unknown
  system a side; the frost staff's three), each press running past its first lookup on
  the gate's stage, with no allowance.
- **The browser loads them** through its own delivered-mod path (the server's browser
  artifact, the summary checked against the component, the glue generated in the page),
  cold and from the cached glue.
- **They run there**: in a browser player's client the grapple's press is predicted and
  kept (nothing undone, stopped or diverged), the rope is drawn from the player's posed hand
  to the anchor while held and not after, and another browser player draws it too.
- **Nothing unused costs a byte**: a mod that declares no system no longer exports
  `plugin-systems` (the frost staff, the grapple without its rope: 667 bytes less each,
  shipped); every mod with a system is byte for byte what it was.
- **Costs**: each `.mod`, browser artifact and gate record gated in bytes; what
  publishing takes printed (about 2.4 s for the grapple, most of it the parity gate in
  Chromium).
- **Not yet**: a development session does not reach a browser player (E3, E4); the
  browser's costs (after E4). **The in-game run: not run.**

The work is on `rung/15-browser` (the laptop's `patina-lang-rung8`), built against the
engine at `583b1dac54` (stages 0 to 2), `a020c9bc22` (E1), `4b50af8f8b` (E2),
`dd994ae195` (group 3 and E5), `e4c2c439c3` (E7) and `acc6a0b569` (E3). Every build, test and clippy ran on the laptop under the
lease, each job after the power check; nothing was pushed; the engine checkout was never
written to (the browser bundle and host are built in an export of the engine's tree).
`docs/decisions.md` is not edited: the calls made are in section 9.

## 1. The engine

| Ask | What | State |
|---|---|---|
| E1 | publish a prebuilt component: `cargo_mod::publish::publish_component` and `cargo mod publish --component` | merged (`a020c9bc22`) |
| E2 | the parity gate runs each predicted handler and frame system (fixture format 4) | merged (`4b50af8f8b`) |
| (group 3) | an uncompared case fails a publish unless `--allow-uncompared`, which the receipt records | merged (`606d9d99b4`) |
| E5 | a browser a test drives and reads: `canary-mp-host` in a development session, the engine's test browser, the page's read hooks; with D2 (bounded reaction records) and a browser defect found on the way (the frame's resources installed natively only, so pages refused every `draw-frame`) | merged (`dd994ae195`) |
| E3 | dev mods reach browser players: a dev `.mod` carries its bundle index; a reload serves and names both artifacts | merged (`acc6a0b569`) |
| E4 | the browser applies a code reload (D1) | asked |
| E7 | the gate's world runs a case's logic on a stage of its own (stage "1"): the mod's and its dependencies' data (`PublishInput::deps`, `--dep`), a floor and a wall a trace meets, the browser half answering every import from the Wasmtime side's record | merged (`e4c2c439c3`) |
| E6 | the native `.mod` carries the publisher's jco bundle, which no client runs | the final list |
| (none) | a socket read before its model is posed answers the body's root, not none | the final list |

## 2. The compiler

- **`patina publish <mod folder> [--cargo-mod <path>] [--allow-uncompared]`** (neither
  example needs the allowance)
  (`crates/patina/src/publish.rs`, `Session::publish`): asks the packer its SDK
  (`cargo mod --version`) and refuses one of another SDK than the host bundle's, or one
  that can't say (the laptop's installed cargo-mod predates `--version`), before anything is
  built; builds as `build --ship` does (the folder holds the shipped component after); hands
  the component and `mod.toml` to the packer; reports the archive the packer wrote, and only
  one it wrote this time. A build that doesn't compile reaches no packer; a packer that
  refuses publishes nothing, its lines saying why.
- **The packer is a process** (`CargoMod`, `cargo-mod mod publish --manifest … --component …`):
  the compiler's workspace never builds the engine. It is handed the session's `--with`
  folders, the mods the build named, as `--dep`s for its gate's stage (E7). `Packer` is
  the seam the driver's tests stand in for; the e2e tests call E1's library call behind
  it, in-process.
- **No `plugin-systems` for a mod without a system** (`patina-manifold`): its worlds are a
  package of their own (`patina:no-systems`), so every other mod's bytes stay.

## 3. Corpus edits

None.

## 4. The done checks

What this session ran, each under the lease after the power check:

- **The compiler**: `patina-manifold` 22, `patina-db` 550, `patina` 59 (7 new),
  `patina-corpus` 10 passed; clippy clean; fmt clean (stage 2 and on).
- **Pins**: every test mod built by stage 1's compiler and stage 2's, compared byte for
  byte (`~/patina-logs/r15-pins.sh`): the four mods with no system shrink by 667 bytes
  shipped, every other is the same. The grapple's two pins re-pinned downward and three
  first-use gates re-set by the orchestrator (`5311518`).
- **`tests/publish.rs`** (`test-fast`): 3 passed, the goal test among them since E7.
- **`tests/browser_load.rs`** (a release gate): both published mods load, cold and warm.
- **`tests/browser_grapple.rs`** (a release gate, unpinned): passed each run (three at
  `dd994ae195`, one after the support move, one at `e4c2c439c3`).
- **`tests/browser_dev.rs`** (stage 6): its join (a release gate) passes since E3; its
  reloads wait on E4.
- **The rung's full run**: not yet.

End to end:

- `publish.rs`: each example's `.mod` holds its shipped component and the summary the engine
  derived, which says what the build's `contract.toml` says, with the component's and the
  declarations' hashes; the gate's receipt names the component, its stage ("1") and its
  cases, every one compared, with no allowance; on the Wasmtime side each press runs past
  its first lookup and records what it does; the server derives a browser artifact for
  each and warns
  of no missing client artifact; a native player predicts the grapple and draws its rope
  from the published `.mod` installed in a session.
- `browser_load.rs`: through the browser's delivered-mod path, each `.mod` loads cold (one
  glue worker) and again from the page's cached glue (none).
- `browser_grapple.rs` (the engine's harness host, headless muted pages on the no-game page,
  every mod delivered): one session predicts the held press, nothing undone, stopped or
  diverged, before or after release; another, its pages rendering on SwiftShader, draws one
  rope on the presser's page from its posed hand (`[0.2, 16.68, -5.20]`, the body at the
  anchor) to the anchor (`[0, 16, -5.18]`, the point rung 14's native test anchors to), the
  observer's page draws the presser's rope from the presser's hand to the same anchor, and
  neither draws one after release. No page reports a problem or an error.
- `browser_dev.rs`: the grapple as a dev mod, built as `patina watch` builds it, reaches a
  browser player who joins the development session: held, the press is predicted and the
  rope drawn with the setting's sag, nothing undone or reported (since E3). When E4 lands:
  a saved edit to `on frame` reloads there and the page draws the edit; a saved edit to the
  press reloads and the page's next press predicts the new code.

## 5. In the game

Not run.

## 6. Costs: bytes

Measured in `e2e/manifold/tests/publish.rs` on engine `e4c2c439c3`, gated there at
measured + 10%, rounded down (bytes are the same every run). The parity gate's case counts
are pinned exactly.

| What | grapple + rope | frost staff | Gate |
|---|---|---|---|
| the published `.mod` (the native artifact) | 66,949 B | 59,645 B | 73,643 / 65,609 |
| the browser artifact (what a server sends a browser) | 13,234 B | 11,235 B | 14,557 / 12,358 |
| the gate's records (its fixture's world cases, for the browser half) | 4,654 B | 2,017 B | 5,119 / 2,218 |
| the gate's cases: server / client / predicted / matched | 0 / 1 / 3 / 6 | 0 / 0 / 1 / 3 | exact |
| the component, shipped (for scale; rung 14's gates hold it) | 25,179 B | 17,955 B | |

The `.mod` is 2.6 to 3.3 times its component: its `bundle/` holds the publisher's jco
glue (about 225 to 250 KB of it raw), which no client runs (E6, the final list). The browser's
page bundle grows with E4: measured after it.

## 7. Costs: time

`e2e/manifold/tests/publish_costs.rs`, a release gate printing only (pinned to CPUs 0-3,
the lease alone, power checked; three rounds each, engine `e4c2c439c3`). Not gated: the
time is jco's and Chromium's.

| What | grapple + rope | frost staff |
|---|---|---|
| the build to ship (the compiler) | 5 ms | 4 ms |
| the pinned jco's transpile and smoke check | 466 to 487 ms | 464 to 473 ms |
| the Wasmtime/jco parity gate in Chromium | 1,893 to 1,901 ms | 1,422 to 1,443 ms |
| the whole `patina publish` | 2,398 to 2,401 ms | 1,912 to 1,938 ms |
| the browser's load, cold / warm | after E4 | after E4 |

## 8. Ladder

Unchanged: the rung adds no example and no mistake.

## 9. Calls made

1. **The packer is the engine's, run as a process**, and its SDK is checked first (answer 1).
   On the laptop it is the engine's cargo-mod at a path of its own
   (`~/patina-logs/bin/cargo-mod`), never the installed one, which other work uses.
2. **Publishing writes the folder as `build --ship` does**: the shipped component and its
   summary beside `mod.toml`, so the folder holds what was published.
3. **An archive is the publish's only if this publish wrote it** (its stamp moved).
4. **The browser tests are release gates in Rust that stage the session and run a Node
   script** through the engine's own test browser; the engine's tree they run against is
   built in an export of the linked engine's HEAD, never in the checkout.
5. **Two sessions in the grapple's browser test**, as the engine's gate: prediction checked on
   a page that doesn't render (it samples every frame), the rope on pages that render; and
   the gate runs unpinned (accepted by the orchestrator).
6. **Stage 6's press edit narrows the trace** (`range / 10`): `entity.position` is the
   server's in predicted code (P0835), and a press that hits nothing proves the page runs
   the new code (the old would be undone).

## 10. Not built, and the later list

- E3 and E4: browser players in a development session (stage 6 waits on them).
- E6 (the final list): the native `.mod` carries the jco bundle no client runs.
- The final list: a socket read before its model is posed should answer none.
- A machine without npm's cache fetches jco and Playwright on its first publish.

## 11. The base library

`base-standins` reaches browser players packed as a data pack (`cargo_mod::data_pack`). The
model a player's body carries in the browser test is the engine's fixture stand-in, its
right hand's socket `hand_r`.

## 12. Commits

`1a834e7` stage 0, the engine's publish path over a compiled mod · `3ebc5ae` stage 1,
`patina publish` · `5311518` stage 2, no `plugin-systems` without a system · `31b5c6f`
stage 3, the examples published through E1 · `0b9f739` stage 4, the browser load; stage
0's probe retired · `14d0927` the receipt's cases since E2 · `a8ca1e6` the e2e lock ·
`03e417e` `--allow-uncompared` · `0f21717` stage 5, the browser run · `a06c8cc` stage
6's test (waiting on E3 and E4) · `8e66ae2` this draft · the last: E7's follow-up (the
dependency folders to the packer, no allowance, the goal test running).
