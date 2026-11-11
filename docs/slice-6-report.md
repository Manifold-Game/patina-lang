# Slice 6: predicted halves, the frost staff

The sixth slice takes the frost staff of `examples/scripts/12-frost-staff`
(`frost_staff_predicted.pta`) through the predicted-halves spike of the architecture: one
source handler, `predicted on press(@game:cast)`, that runs at once on the presser's
machine and on the server for the same input tick, with its `server { }` block only on
the server. The compiler builds both halves from one source, refuses at the line what
predicted code may not do, and the engine undoes a prediction the server disagrees with,
naming the source line where the two runs first differed; a live edit to the predicted
code reaches the presser's own copy. Two smaller pieces rode along: real optionals of
plain values, and handlers that wait. This page records the engine changes, how the
compiler does each part, the evidence, the measured costs, the ladder before and after,
the calls made, the new gaps and the next rung.

## 1. The rebase

`origin/next` had not moved since slice 5 (`768e83659`), so `claude/patina-slice` needed
no rebase. The e2e workspace's `Cargo.lock` follows the engine (the mod test harness's new
dependencies).

## 2. The engine

Three commits, all additive: no WIT, wire, declarations-format or contract change, no
registry or debt row, no protocol bump.

### A predicting test client

**What was missing.** The mod test harness's `Client` speaks the raw protocol: it can send
a press but runs no prediction, so a headless test could not see a predicted handler run
on the presser's machine, nor its undoing.

**What changed** (`616ffa366`). `Server::join_presser(name, PresserOptions {
latency_ticks })` joins a player whose machine holds the session's mods' client
instances and predicts: `Presser::press(action)` sends one input tick and runs its
reactions at once (`reactions::run_live`, as the native client does), and every message
the server sends waits `latency_ticks` steps in a delay line before the presser applies
it (answers, owner-synced bundles, input acks, journals, code reloads: through the
client's own paths). Its body mirrors the server's player body and holds the terrain
around it, so a trace agrees on both machines; `Presser::shown`, `take_cues`,
`ledger_len`, `cooldown_ready` and `divergences` read what its machine shows. A code
reload re-reads the dev mod's folder and swaps the presser's own instance. Tests:
`crates/manifold-mod-test/tests/presser.rs` on the Rust `predicted-probe`.

### A divergence names its source line

**What was missing.** A divergence (the presser's digest against the server's) named the
first differing effect by its index and kind only: `effect 0`.

**What changed** (`1662821cd`). The `manifold.debug` section gains record kind 7,
`effect`: a predicted handler's effect (synced write, cooldown, tag, motion start or
stop, sound or effect cue), its key and field, and where the code makes it. The presser's
host keeps its client modules' effect sites, and a `Diverged` problem names the first
differing effect's source position in its reason and frames. A server journal with no
effects (the server's run did nothing, as when it refuses) now counts as an answer, so a
refused prediction's divergence names its first effect too.

### Predicted runs read what the presser's machine has

**What was missing.** A predicted run staged only its target component and the parts it
writes, so a handler that calls a needed component's function (the staff's
`cooldown.ready_for(holder)`) could not read that component's settings on the presser's
machine; and `world-time.tick-rate`, a `read` import in predicted code, answered 0 on the
presser, so a cooldown's time could not become the same number of ticks on both machines.

**What changed** (`f811f0624`). A predicted run stages every script part of its mod the
presser's body carries (`ScriptDecls.parts`), as this machine shows it; `tick-rate`
answers from the run's world on the presser (the session's `TickRate`). Tests:
`script_host::tests::a_predicted_run_on_the_presser_reads_the_session_tick_rate`
(manifold-wasm-host-core), `predicted::tests::a_predicted_run_reads_every_part_of_its_mod`
(manifold-host-core).

### The client's own code at a reload

The slice-5 report noted the engine didn't swap a client's own code at a reload. The
script-host-predicted layer had since built it (leftover 1: a development session's
reload swaps a native client's instance, from the dev mod's folder or the archive the
server sends); this rung proved it with Patina (the live-edit test and the game run
below). Browser clients still keep their old client code until they rejoin.

## 3. The compiler

### One source, two halves

A predicted handler is lowered once, like any handler. Its entry,
`patina.predicted.FrostStaff.press@game:cast(bundle, args, len)`, is reached through the
mod's `plugin-calls` export (by the id of `<mod>::FrostStaff.press@game:cast`, declared
in `CallDecls` as safe in predicted code, and in `ScriptDecls.predicted_handlers` with
its trigger, its target part and the synced parts it writes). The engine calls the same
entry in the mod's client instance on the presser's machine and in its server instance,
for the same input tick; `server { }` lowers to `predicted.server-begin` and
`server-end`, which say "run" only on the server. So the client half is the server half
with its blocks skipped, by construction, and the two decide alike as long as the host
hands both the same inputs (the press's body, aim and seed, what each machine stages, the
tick rate).

The entry decodes the `ReactionCallWire`, keeps the press's eye and view direction in a
state block whose address is a global (`holder.aim` reads it; zero means "not in a
predicted run"), loads the frames of every component the handler reaches from the
call's bundle, runs the handler and writes back each part that changed. On the presser
those writes are the prediction (the engine's field patches), on the server the truth.

### What predicted code may do (P3)

A pass over typed bodies (`patina_sema::predict`), outside `server { }`: reading or
changing a plain `var`, a host binding whose `predicted` class is `server` (taken from
`host.json`), a call on another entity, `emit`, `start` and amounts are errors at the
line, with a fix that wraps the line in `server { }` where that is the answer. A function
predicted code calls is checked through a summary of its body, closed over the
functions it calls: the error is at the call and names the function's line. Changing a
synced var inside `server { }` is an error (the presser skips the block, so the two
would disagree), as is setting there a local declared outside it; `wait` in a predicted
handler is an error. Word for word (`crates/patina-db/tests/predicted.rs`):

| Code | Token | Message | Fix |
|---|---|---|---|
| P0835 | `world.tell("Cast!")` | `tell` changes what only the server may change, so in predicted code it goes in `server { }` | Wrap it in server { } |
| P0833 | `casts` | predicted code can't change `casts`: it's a plain `var`, which only the server has | Wrap it in server { } |
| P0832 | `charge` | `charge` is a plain `var`, which only the server has, so predicted code can't read it | |
| P0836 | `t.Effects.apply(slow, for: 5s)` | `Effects.apply` runs on another entity, which only the server may change, so in predicted code it goes in `server { }` | Wrap it in server { } |
| P0834 | `casts` | `casts` is synced, and the player's machine skips `server { }`, so the two machines would disagree about it | |
| P0838 | `wait` | a predicted handler can't wait: it runs at once, on both machines | |
| P0841 | `cooldown.start_for(holder)` | `start_for` can't run in predicted code: it changes `starts`, a plain var (scripts/cooldown.pta line 16) | Wrap it in server { } |
| P0839 | `on` | this compiler runs `on press` only as a predicted handler | Add predicted |
| P0830 | `predicted` | `use` can't be predicted: only `on press` and `on release` run on the player's machine | Remove predicted |

Each fix applied gives a mod that builds.

### Effects, and where they are made

The same pass finds where each predicted handler makes the effects the engine compares:
a synced var written (its part and field), a cooldown started (through
`cooldown.start_for`, by its key), a cue played (its key). They go into the debug section
as `effect` records at the line that makes them (in the handler: an effect a called
function makes is placed at the call). The divergence the engine records then reads, in
the e2e test below:

```text
the prediction differed from the server's run at effect 0: scripts/frost_staff.pta:26:9 (a synced write (field 0) only on this machine)
```

### The staff's surface

`holder` (whoever carries the component: on a body, that body), `holder.aim.trace(within:
range, hits: .entities)` (`entity.trace` from the press's eye, a `TraceSpecWire` in and
the nearest `TraceHitWire` out, as a `Hit?`), `hit.point`, `hit.entity` (an `Entity?`:
only the server knows which), `play_cue(sound, at:)` (a local cue in predicted code, a
sound event at the point elsewhere), `distance` and `m`, `if let target: Entity with
Effects = hit.entity` (the branch runs only for an entity carrying Effects), and a first
argument labelled with its parameter's name (`trace(within: …)`). The base library's
Cooldown and Effects stand in as Patina (`tests/mods/patina-frost/scripts/`); Cooldown is
the engine's reaction cooldown, its key in the mod's names and its time in ticks at the
session's rate. A component with a predicted handler has its settings, and those of what
it needs, replicated, since predicted code reads them.

### Optionals of plain values

`int?`, `time?`, `Entity?` and every other type now have an optional: a value where a
`T?` is wanted is there (`Some`), and `if let`, `??` (with a value, `return` or `fail`)
and `?.` read one. A `T?` whose `T` has a value it never takes (a task's 0, an enum's -1,
a placed thing's 0) is still carried as a `T`; any other carries whether it is there
first. `old.x` in an upgrade is now an ordinary `time?` (the special `OldOr` form is
gone; its friendly "might be missing" message stays). A component var may be optional
only for tasks and enums still: a saved part has no optional field for the rest yet.

### Handlers that wait

A handler whose code waits runs as a task its event starts: its body becomes a function
of its own (`Bell.use#wait`), checked and lowered as any function that waits, and the
handler starts it with its values. So `on use(player: Player) { …; wait 2s; … }` builds,
and pauses, reloads and saves as any paused call does.

## 4. Rung 6: the done checks

The headless checks are `e2e/manifold/tests/frost.rs`: the test mod `tests/mods/patina-frost`
(the example's staff, cast with the mod's own action, its trace at `.anything` and two
synced vars, `casts` and `frozen`; the mod's header and section 9 say why) on a test player's body, in a
development session, with a predicting player whose server messages wait 6 ticks
(150 ms at 40 Hz) each way.

### The prediction is instant on the client

`a_cast_is_predicted_at_once_and_kept`: in the same call as the press, before the server
has the input, the presser shows `casts` 1, its cooldown running and the cue played; the
server's count is still 0. The answer comes 36 ticks later (the latency both ways, the
server's input buffer and the bundle that retires the patch) and agrees: nothing is
undone, the server's count is 1. Ten more casts, each aimed elsewhere at the floor, all
agree. Passed.

### A disagreement is rolled back with no lasting effect

`a_cast_the_server_refuses_is_undone`: the server starts the presser's cooldown on its
side only, as a server-only condition the presser can't know yet; the server's run
returns at its first line. The presser's prediction (count 1, cue, cooldown) is undone 8
steps later: the count goes back to 0, the cue is stopped by its id, the cooldown shown is
the server's, and 20 steps later the presser shows exactly the server's state with no
cue played. Passed.

### The mismatch names the Patina source line

The same test: the presser holds `dev.scripts` and watches, and records one `Diverged`
problem: `the prediction differed from the server's run at effect 0:
scripts/frost_staff.pta:26:9 (a synced write (field 0) only on this machine)`, with a
frame at line 26 (`casts += 1`). Passed.

### A live edit reaches the client half

`a_live_edit_reaches_the_presser`: a cast is kept (count 1); the staff is saved with a
cast counting two. The server's code watch reloads it, and the presser's own client
instance is swapped 435 to 496 ms after the save (the watch polls twice a second); the
next cast predicts 3 at once, the server's new code agrees, and nothing is undone. Had the presser
kept the old code, it would have predicted 2 and been undone. Passed.

### The designed mistakes

`crates/patina-db/tests/predicted.rs`:

| Mistake | Line | Token | Message | Help | Fix |
|---|---|---|---|---|---|
| f1 | 16 | `target` | `target` might be a dropped item or an arrow, which can't take effects. | Add `: Entity with Effects` so this only runs for things that have Effects. | Add : Entity with Effects |
| f2 | 17 | `5s` | This argument needs its label. | Only the first argument goes without a label. Write `for: 5s`. | Add for: |

Word for word, except f1's help: its last words ("things that can be affected") are the
base library's to say, which the compiler can't know; it names the component. Each fix
gives a staff that builds. With the nine P3 diagnostics of section 3, each tested word for
word, these are the rung's designed mistakes; the staff's link test also reads its effect
records back from the debug section (the cooldown at `cooldown.start_for(holder)`'s line,
the cue at `play_cue`'s).

### The earlier rungs

The e2e suite: `counter.rs`, `door.rs`, `coin.rs` (2), `koth.rs` (2), `fields.rs` (7)
and `frost.rs` (3): 16 tests, all passed. The compiler's own tests pass (`cargo test`,
7 new in `predicted.rs`; `minigame.rs`'s "a handler can't wait" case now builds).

## 5. In the game

The engine's test game (`canary`, built at `local-release` from the engine worktree),
`MANIFOLD_TEST_LAUNCH=1 MANIFOLD_MUTE=1`, a throwaway `MANIFOLD_HOME`, the engine's
development network shim at 150 ms each way (`MANIFOLD_NET_DELAY_MS=150`: the HUD's
connection indicator reads "High ping (350 ms)"), a frame strip ten times a second, and
three dev mods: a copy of `patina-frost` that `patina watch` rebuilt on every save,
`base-standins`, and `frost-crew` ([`slice-6/frost-crew`](slice-6/frost-crew)), a data
pack patching the canary's crew to carry the staff, its Cooldown and Effects. The view is
turned down at the floor with `--mouse-script`, and presses come from the startup
console's `!hold patina-frost:cast 2`, through the normal input path. A driver
([`slice-6/run.py`](slice-6/run.py)) launched the watch and the game, waited for
`MANIFOLD_STARTUP=ready`, and saved one edit 20 s later; the console logged the server's
copy of the staff every second (`entity get`, itself a round trip). From the log (the
excerpt is [`slice-6/game-log.txt`](slice-6/game-log.txt)):

```text
   6.893 MANIFOLD_STARTUP=ready
  11.895 startup console command (delayed): entity get @s patina-frost:frost_staff--public
  12.245 [console] patina-frost:frost_staff--public { casts=0, frozen=false }      (the HUD already shows 1)
  13.249 [console] patina-frost:frost_staff--public { casts=1, frozen=false }
  19.894 startup console command (delayed): entity set @s patina-frost:frost_staff--public.frozen true
  20.253 [console] patina-frost:frost_staff--public { casts=2, frozen=true }      (the cast refused)
  26.918 ## SAVED: a cast counts two
  26.970 [patina] patina: built patina-frost in 25 ms (21 KiB; parsed 1, checked 1 reused 3, lowered 1 reused 3)
  27.050 code watch: reloaded `patina-frost` (generation 1)
  27.220 mods: reloaded `patina-frost`'s client code
  34.273 [console] patina-frost [client]: predicted patina-frost: FrostStaff.on press(@patina-frost:cast) (input 542 #0) failed at scripts/frost_staff.pta:26:9: the prediction differed from the server's run at effect 0: scripts/frost_staff.pta:26:9 (a synced write (field 0) only on this machine)
  35.244 [console] patina-frost:frost_staff--public { casts=4, frozen=false }
```

The HUD's two values, in every frame where they changed, are in
[`slice-6/hud-strip.png`](slice-6/hud-strip.png) (frames 60 to 276, a tenth of a second
apart):

- **A cast shows at once.** Before the press, `Casts 0`
  ([frame 60](slice-6/staff-1-before-the-cast.png)); the frame after it, `Casts 1`
  ([frame 61](slice-6/staff-2-cast-shown-at-once.png), with the 350 ms ping showing),
  while an `entity get` sent at the same moment as the press still read 0 on the server
  (its answer at 12.2 s); the next one read 1.
- **A refused cast is undone, and nothing of it lasts.** The server freezes the staff as
  the player presses: the press reaches the server after the freeze, and the freeze
  reaches the player after the press. The player's machine predicts the cast: `Casts 3`,
  `Frozen 0` ([frame 139](slice-6/staff-3-refused-cast-predicted.png)); the server's
  freeze arrives with the prediction still showing (`Casts 3`, `Frozen 1`,
  [frame 142](slice-6/staff-4-the-servers-freeze-arrives.png)); the server's refusal
  arrives and the cast is taken back, `Casts 2` a tenth of a second later
  ([frame 143](slice-6/staff-5-prediction-undone.png)); the server's count stays 2, and
  the cue is stopped (muted here; the e2e test checks the stop). The client recorded the
  divergence with its source line, `scripts/frost_staff.pta:26:9` (`casts += 1`), in its
  own script feed; its console printed it at 34.3 s, 14 s after the press (the e2e test
  records it within 10 steps; why the game's client printed it this late is not
  established, section 9).
- **A live edit reaches the player's own code.** Saved 20 s in, the edit (a cast counts
  two) built in 25 ms, and the server and the player's client code reloaded within 0.3 s
  of the save; the next cast showed `Casts 4` at once, from 2
  ([frame 276](slice-6/staff-6-new-code-predicts-two.png)), and the server agreed (4 at
  35.2 s, nothing undone).
- No other script problem all session. `/scripts problems` on the client listed none at
  either moment it was asked, the second after the divergence had printed: it doesn't list
  the client's own divergences. `/scripts cost` reported no runs: the cost ledger doesn't
  count predicted runs. Both are in section 9.

## 6. Costs

Measured in the headless tests (the engine at its `dev` profile: guest code is compiled by
Cranelift either way, but the host side is unoptimised, so these are upper bounds) and in
the game (`local-release`).

| What | Measured |
|---|---|
| The client build | none of its own: one module is both halves. The frost test mod (staff, Cooldown, Effects) is 20,597 bytes; the example staff with the stand-ins 19,564 bytes, against 22,870 for the server-only baseline `frost_staff.pta` (its `use` dispatch, `tell` and sound glue) |
| A full build of the staff (headless; game) | 23 to 27 ms; an edit to the handler 25 ms (1 body lowered of 4) |
| A predicted cast on the presser (headless: the input sent, `run_live`, the guest call through the client instance, the journal) | median 518 µs, max 547 µs over 10 (900 to 1,500 µs for the first) |
| The answer that keeps it (headless, 6 ticks of latency each way) | 36 ticks after the press, nothing undone |
| Rollback: the step whose answer undoes a prediction (the server's tick, the presser reading the answer, the undo, the cue's stop) | 5.1 ms, against a median 5.4 ms for the steps before it: the undo is in the noise |
| Save to the presser's new client instance (headless; game) | 435 to 496 ms (the watch polls twice a second); under 0.3 s in the game |
| The press to the screen (game, 150 ms each way) | the frame after the press (within a tenth of a second), while a read of the server sent with the press still found 0; the refused cast undone 0.4 s after the press |

A predicted call costs what a handler costs plus the reaction machinery: the guest work
is a few hundred instructions (decode the call, the frames from the bundle, the trace
and its decode, two cooldown calls, a cue, the write back). Batching reactions isn't
worth it at these sizes (the engine spec's own conclusion).

## 7. Ladder

| Rung | Before | After |
|---|---|---|
| 1. parses (tree parser) | 7 of 25 | 12 of 25 |
| 2. checks with no errors | 5 of 25 | 7 of 25 |
| 3. mistakes: expected first error | 11 of 34 | 13 of 34 |
| 4. compiles to a component | 5 of 25 | 7 of 25 |

New passes: `12-frost-staff/frost_staff_predicted.pta` and `frost_staff.pta` through
every rung, their mistakes `f1` and `f2`, and `08-grapple/grapple.pta`,
`09-freeze-spell/frost_nova.pta` and `12-frost-staff/match.pta` now parse. The ladder
was widened in what it compiles with: the examples that name the base library's
Cooldown or Effects are built with the frost test mod's stand-ins (as Scoreboard and
Sides were in rung 4), and `examples/assets.txt` lists the corpus's input actions and the
base library's player component Effects. Each next failure is a feature ahead: `18m/s`
(rates) in the grapple, a non-predicted `on press` and traits in the frost nova, type
patterns in `match.pta`, and structs, lists, maps, blocks, brushes and client
components elsewhere.

## 8. Calls made

Each is in `decisions.md`, tagged "[decided under the owner's delegation, 2026-11-11]":

1. **One source handler is one function on both machines**; `server { }` asks the host
   whether to run, and a `return` inside it ends the block first.
2. **P3 is checked at the line**, outside `server { }`; a called function through what
   its body does (closed over calls), the error at the call naming the function's
   line; a synced write inside `server { }` and an outer local set there are errors.
3. **`holder` is whoever carries the component**: on a body, that body; on an item, the
   player holding it (item components are a later rung).
4. **A predicted handler's component needs a `sync` var or a setting**, and its settings
   and those of what it needs reach every player's machine.
5. **`on press` and `on release` run only as predicted handlers** in this compiler.
6. **A reaction cooldown's key is in the mod's own names**, its time the nearest whole
   number of input ticks at the session's rate.
7. **`play_cue`** is a local cue in predicted code, a sound at the point elsewhere.
8. **Entity traces in predicted code**: until the engine traces one set of volumes on
   both machines, aim predicted code at `.blocks` or `.anything` where both must agree.
9. **Optionals of every type**: a `T?` carries a presence flag unless `T` has a value it
   never takes; optional vars stay tasks and enums only.
10. **A handler that waits runs as a task its event starts.**
11. **A first argument may carry its parameter's name as its label.**
12. **A component every player's body carries needs no `with` on a `Player`**, from the
    player archetype's data.

Build choices, recorded in the architecture: effect records in the debug section; a
predicted run's aim in a state block behind a global; an asset setting whose key the
host can't look up keeps its declared default. The test mod's staff differs from the
example in its action, its trace (`.anything`) and two synced vars (section 4).

## 9. New gaps

- **Entity traces disagree between machines** (engine). The server traces rigged
  characters' hit regions (rewound); a player's machine hits other players' boxes and
  rendered models. An unrigged entity, or a player, is hit on one machine only, so the
  example's `hits: .entities` predicts reliably only against rigged characters. The test
  mod aims at the floor (`.anything`). One set of volumes on both machines, or traces
  limited to what both have, is the engine's to choose.
- **Item components.** `holder` works for components on bodies; the engine's item
  targets (O6: a predicted handler on an item in an active slot) need Patina item
  components, whose vars live per stack in the inventory.
- **Reaction cooldowns from server code** (engine). The base Cooldown stands on the
  engine's reaction cooldowns, which only predicted runs can read or start; outside one,
  `cooldown-ready` answers true and `start-cooldown` does nothing. So the server-only
  baseline `frost_staff.pta` compiles and links, but its cooldown would never run, and it
  was not run end to end. The predicted spec's "server code may start one too" needs an
  import that names the body.
- **Asset settings in predicted runs** read as their declared default: the host's
  `asset-key` isn't reachable on the player's machine, nor in a predicted call, which
  declares no entity access. A tuned `slow` would read wrong (the staff reads it only
  inside `server { }`, where the same holds on the server for now).
- **The game's client printed its divergence 14 s late**, where the e2e presser records
  it within 10 steps, and its `/scripts problems` doesn't list it. Not chased.
- **Predicted runs are missing from `/scripts cost`.**
- **A divergence names a synced write by its field index** (`field 0`), not the var.
- **No non-predicted `on press`**: the engine delivers presses to scripts only through
  predicted handlers; a server-only press handler needs it.
- **Optional vars of plain types** can't be saved yet: the compiler's part codecs have no
  optional field, though the engine has `FieldKind::Option`.
- **A handler that waits** starts a task: its first lines run when the task system next
  runs, not in the event's own run; and no end-to-end test runs one yet (the compiler's
  test links it; the task machinery is rung 4's).
- **`predicted on release(@a, held:)`** compiles and is declared; no test presses and
  releases. `predicted on entity.motion.ended` needs motions (P4: structs and traits).
- **Browser clients** keep their old client code at a reload (engine, as built).

## 10. Commits

Engine (`claude/patina-slice`, local, not pushed): `1662821cd` (script diagnostics: a
divergence names its first differing effect's source line), `616ffa366` (the mod test
harness's predicting client, `Presser`), `f811f0624` (predicted runs read the mod's
script parts and the session's tick rate on the presser), on slice 5's `5f85f293c`.

patina-lang (`main`, local): `f02f488` (predicted halves, P3, optionals, handlers that
wait, the tests), and the commit with this report, its frames, log and driver.

Affected tests: over the first two engine commits (`--base 5f85f293c --no-gpu`, jobs
and threads at 8), 137 of 165 crates were selected and 11,493 tests ran, all passed, 69
skipped. Over `f811f0624` (`--base 616ffa366 --no-gpu`, jobs and threads at 12), 30 of
165 crates were selected and 5,114 tests ran, all passed, 33 skipped. This rung adds no registry, default or gate row, so its own layer diff should
be shrink-only (the branch as a whole still carries slice 4's registry, which needs the
owner's label).

## 11. The next rung

**Structs and traits, through the grapple (`examples/scripts/08-grapple`)**, with generics
only as far as traits need them. Every example still failing needs structs, lists or
traits: the grapple's motion is a struct offering the `Motion` trait (P4), the freeze
spell is a trait across mods (`Freezable`, X3), the auction house is structs and maps.
That makes them the next early spike, as the architecture lists it; slices 4 and 5 could
defer it, this one can't. The grapple is the narrow way in: one struct, one trait, static
dispatch, a struct function the engine calls in its pure motion step on both machines,
and the last predicted piece (`predicted on entity.motion.ended`, motions predicted and
replayed), so it also finishes this rung's story. Its rates (`18m/s`) are cheap. The
freeze spell (trait objects in a list, `world.all(Freezable)`, a call across mods)
should follow, since that is where the vtable and code-size risks are.

Two smaller pieces should ride along: one set of entity-trace volumes on both machines
(so the example's `.entities` works as written), and reaction cooldowns from server code
(so the base Cooldown works everywhere and the baseline staff runs).
