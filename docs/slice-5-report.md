# Slice 5: reloads that change fields, and `on load`

The fifth slice takes the minigame of rung 4 (`tests/mods/patina-koth`, king of the hill)
through live edits that change its components' fields: the "reloads that change fields"
spike of the architecture. It finishes the `wait` story of slice 4: a paused round now
survives an edit that adds, renames or retypes a var, live and across a save and a
restart; an edit that changes the fields and what a paused wait keeps at once loses the
round, and the minigame's `on load` restarts it; and an edit the engine can't take live
is reported at its line before the engine refuses it. This page records the rebase, the
engine changes, how the compiler does each part, the done checks with their evidence,
the measured costs, the ladder before and after, the calls made, the new gaps and the
next rung.

## 1. The rebase

`claude/patina-slice` sat on `122170c05`; `origin/next` had moved to `768e83659` (#556:
directional audio, quit and save ordering, iroh). The branch's sixteen commits rebased
with no conflicts and no generated files to resolve. The e2e workspace's `Cargo.lock`
follows the engine (a new `manifold-acoustics` crate).

## 2. The engine

The engine was nearly ready: live migration of resident values (`live_migration`),
persist rows with `was` names on the declarations, lazy migration of saved records,
guest upgrade hooks (`script_host::upgrade`, called through `plugin-calls`, the live
pass calling the new code's instance directly), the code watch, `S2C::ModCodeReloaded`
for clients, and `tasks.take-lost`. Two changes, both additive: no WIT, wire,
declarations-format or contract change, and no protocol bump.

### A lost paused call reaches `on load`

**What was missing.** An edit that changes a component's fields unloads the old code at
once when its systems touch that component (live state migration §8), so a paused call
whose wait also changed is lost and queued for `tasks.take-lost`. But a mod's task
system runs only on a tick with a task due (`has_due`), so with the round lost and
nothing else due, nothing ever called `take-lost`, and the lost call could not be
restarted. And `take-lost` handed lost calls to whichever copy of the mod's code asked
first, a retiring copy included, which can't restart anything in the new code.

**What changed** (`05fcd4618`, and `5f85f293c` for two test ports). `has_due` counts a
lost call waiting for the live code, so the live code's task system runs that tick; `take-lost` hands lost calls only to the
live generation (`TasksPort.take_lost` now takes the caller's generation). Test:
`guest_tasks::a_lost_task_wakes_the_live_code_and_only_the_live_code_takes_it`
(manifold-server-state, `tests/suite`).

### The test harness hears code reloads

**What changed** (`15ca63e1f`). `Client::code_reloads()`: each `S2C::ModCodeReloaded` a
test client was sent (the mod, its generation, the changed layouts), so a test checks
that a player is told about a field change without leaving. The rung's e2e tests use it.

**Docs** (`d30d33c32`): guest-runtime ("Paused calls across a reload": lost calls after a
field change, handed only to the live code; the stale "a guest cannot export its own
upgrade" limit corrected).

## 3. The compiler

### `was`

`sync var seconds_left = 0s was time_left` puts `time_left` in the part's persist row
(`was: [{path: "seconds_left", names: ["time_left"]}]`); the shape ledger gives the part a
new persist version, as for any changed shape. The engine's migration, live and lazy,
then carries the value by the old name. The checker refuses an old name that is still a
member of the component, and one given to two vars.

### `upgrade(old)`

The language design has it (O5): it runs once per saved copy from an older release,
reads old fields as maybe-nothing and only assigns the component's vars.

- **Types from the ledger.** The compiler already keeps every saved shape of every part
  (`.patina/shapes.txt`), so `old.time_left` has the type the var had in the newest
  earlier version that saved it, as `time?`. Persist versions are now worked out before
  the bodies are checked, so the upgrade sees them. A var no earlier version saved is an
  error with the nearest name as its fix.
- **Maybe-nothing, read safely.** `old.x` is read only as the value of an `if let`
  (`if let t = old.time_left { time_left = round(t / 1s) }`) or on the left of `??`.
  The language's optionals carry no presence flag for plain values yet, so `old.x` is a
  call of a getter that gives whether it was there, then the value, and `if let`/`??`
  branch on that; it never becomes a first-class optional.
- **No world.** The checker refuses host calls, the component's functions, `emit`,
  `wait`, `start`, `fail`, `defer`, amounts and the entity in an upgrade, and setting a
  var a saved copy doesn't carry as a plain value (an enum, a `Task?`, a reference).
  Settings read their defaults.
- **One function per component.** `patina.upgrade.KingOfTheHill(args, len)` decodes the
  engine's `UpgradeCall` (by hand: the host bundle has no schema for it) into the
  getters' block, runs the body over a frame of starting values, and answers
  `UpgradeAnswer::Set` with the vars of the part the call names that the body set (each
  assignment in an upgrade marks its var). The engine calls it through the mod's
  `manifold:ecs/plugin-calls` export, which a mod with an upgrade now has (the
  `guest-calls` world); the function is in `CallDecls.functions` and each of the
  component's parts names it in `ScriptDecls.upgrades`, with `upgrade: true` in its
  persist row.
- **`round`, `floor`, `ceil`.** A type change from a time to an int needs a whole number:
  the three make a plain float whole (`round` takes halves away from zero, `f64.floor`
  and `f64.ceil` underneath); a quantity is made plain first (`round(t / 1s)`).

### `on load`

`on load` is the prelude's `load` event (`host event load() = "guest:tasks.lost"`). The
task system now starts by calling `tasks.take-lost`: for each lost call whose owner is a
component with `on load`, it resolves the owner, and runs the handler once per
(entity, component) on that entity, in a nested run, before the tick's due calls resume.
A mod with `on load` and no function that waits still gets a task system. The minigame's
`on load` is the decisions' (M4):

```patina
on load {
    if phase != .waiting { rounds = start run_rounds() }
}
```

### Edits a running game can't take live

Each build is compared with what the game runs: the last build of the session (what
`patina watch` and the studio hold in memory), else the shape ledger's last rows. An edit
the engine refuses or that loses values is a warning at its line, and the package is
still written (the game takes it at its next start):

| Code | The edit | The engine |
|---|---|---|
| `P0970` | a new component; a component's first synced var or first setting (a new part); a change to the mod's permissions; a new amount type | refuses: "needs a restart to apply" |
| `P0971` | a var moved to another audience; a type change that doesn't widen, with no `upgrade` | resets it on every copy |
| `P0972` | a var removed (no `was` names it) | drops its value on every copy |

For example, a first synced var on `Sides`:

```text
warning[P0970]: this edit needs a restart: `balanced` is `Sides`'s first var for this audience, which adds a part (`sides--public`) to the component
  --> scripts/scoreboard.pta:37:14
   |
37 |     sync var balanced = 0
   |              ^^^^^^^^
   = help: the running game keeps the code it has until it restarts; the edit is saved and applies then
```

The studio can show the same diagnostics before the save, from the same query.

## 4. Rung 5: the done checks

All headless checks are `e2e/manifold/tests/fields.rs`, a development session with one
player standing on the hill (`min_players` 1 and a 30 s round, two settings an editor
sets), each test editing its own copy of the mod mid-round, as a creator saves.

### Done check 1: a synced var added mid-round

`a_synced_var_added_mid_round`: `sync var round = 0`, counted at each countdown
(`round += 1`). It built in 36 to 48 ms; the engine reloaded 242 to 467 ms after the save
(the watch polls twice a second): `reloaded `patina-koth` (generation 1);
`patina-koth:king_of_the_hill--public`: round added on 1 entity`. The live round has
`round` at 0, its time kept (28 s), and the same paused task with the same frames; the
player was sent one `ModCodeReloaded` with the changed layout, and the part in the new
layout (`[2, f64 28.0, 0]`, 10 bytes) without leaving. The next countdown counts round 1
on the server and on the client. Passed.

### Done check 2: a var renamed with `was`

`a_var_renamed_with_was`: `sync var seconds_left = 0s was time_left`, and the code that
uses it. Live: the value carries over under the new name and the paused round counts it
down in the new code. Saved copy: done check 6. Passed.

### Done check 3: a type changed with an upgrade

`a_type_changed_with_an_upgrade`: `time_left` becomes whole seconds,

```patina
sync var time_left = 0
...
upgrade(old) {
    if let t = old.time_left { time_left = round(t / 1s) }
}
```

The engine's live pass called the new code's upgrade on the carrier: the part is now the
phase and an int, the int is the old time rounded, and the paused round counts whole
seconds in the new code. Passed.

### Done check 4: fields and a paused wait changed together; `on load`

`fields_and_a_wait_changed_together`: one save adds `sync var round = 0`, a local
`let bonus = 2` that `play_round`'s `wait 1s` keeps, and `on load`. The fields changed,
so the old code was unloaded at once; the round's frames don't match the new code, so it
was lost (`task 6 was dropped: no loaded code of the mod has its wait sites`); the live
code's task system took it, ran `on load`, and `on load` started the rounds again: a new
task, "Round starting!" told again, and the new round scoring 2 a second. Passed.

### Done check 5: an edit the engine refuses

`an_edit_the_engine_refuses`: a first synced var on `Sides`. The compiler's warning is
`scripts/scoreboard.pta:37:14 P0970 this edit needs a restart: … adds a part
(`sides--public`)`; the engine's code watch then refused it, needing a restart because
"a component was added (`patina-koth:sides--public`)"; the round carried on in the code
it had. Passed.

### Done check 6: a save, a quit and a load across field changes

`field_changes_across_a_save_and_a_restart`, a saves folder the test keeps. Saved
mid-round and shut down; while the game was off, `time_left` was renamed
(`seconds_left … was time_left`), made whole seconds with the upgrade, and a synced var
added. Loaded: the carrier's saved record migrated lazily (the persist row's `was` and
the installed guest upgrade, called through the call routes): `seconds_left` is the
saved time rounded (28), `round` 0, the scoreboard as saved, and the paused round, saved
with the world, carries on in the new code (same task, counting whole seconds). A second
restart whose edit changes what `wait 1s` keeps drops the saved round at the first
recheck, and `on load` restarts the rounds. Passed.

### Done check 7: the designed mistakes

The example corpus has no mistakes for these features, so the compiler's own tests
(`crates/patina-db/tests/fields.rs`) cover each new diagnostic, word for word, with each
quick fix applied giving a mod that builds:

| Line | Token | Message | Fix |
|---|---|---|---|
| 28 | `time_lft` | no earlier version of `KingOfTheHill` saved a var `time_lft` | change it to `time_left` |
| 28 | `old.time_left` | `old.time_left` might be missing: an older copy may not have it | |
| 28 | `old` | `old` is the older copy: read one of its vars, as in `old.time_left` | |
| 28 | `world.tell("Upgraded")` | an upgrade can't call the host | |
| 28 | `phase = .waiting` | an upgrade can't set `phase`: it sets ints, floats, times, angles, bools and text | |
| 28 | `old.time_left ?? 0s` | `round` takes a plain number, but this is a time | |
| 16 | `phase` | `phase` is still a member of `KingOfTheHill`, so it can't be an old name | |

and the reload check (`P0970`, `P0971` for a type change and for an audience move,
`P0972`, nothing for a new var, a `was` rename or a type change with an upgrade, and the
ledger used when no build is in memory). Passed.

### Done check 8: the earlier rungs

`counter.rs`, `door.rs`, `coin.rs` (2), `koth.rs` (2) pass against the rebased engine,
beside `fields.rs` (7): 13 end-to-end tests. The compiler's own tests pass (`cargo test`,
5 new in `fields.rs`).

## 5. In the game

The engine's test game (`canary`, built at `local-release` from the engine worktree),
`MANIFOLD_TEST_LAUNCH=1 MANIFOLD_MUTE=1`, a throwaway `MANIFOLD_HOME`, a frame strip (one
a second), and three dev mods: a copy of `patina-koth` that `patina watch` rebuilt on every
save (`min_players` 1 and a 20 s round, two settings defaults edited in the copy before
the launch), `base-standins`, and `koth-round-hud`, a data pack whose HUD layer shows
`Round` bound to `world/patina-koth:king_of_the_hill.round`, a var the run adds while it
plays (the binding is data, which the compiler doesn't check against the scripts). A
driver ([`slice-5/run.py`](slice-5/run.py)) launched the watch and the game, waited for
`MANIFOLD_STARTUP=ready`, and saved two edits to the copy at points it read from the
game's log; the console script set the hill and logged the round's state every 3 s. From
the log (the whole excerpt is [`slice-5/game-log.txt`](slice-5/game-log.txt)):

```text
  15.202 [console] patina-koth:king_of_the_hill--public { phase=variant 2(), time_left=20.000 }
  18.206 [console] patina-koth:king_of_the_hill--public { phase=variant 2(), time_left=17.000 }
  18.278 ## SAVED: a synced var `round`, counted at each countdown
  18.372 [patina] patina: built patina-koth in 37 ms (50 KiB; parsed 1, checked 15 reused 0, lowered 6 reused 9)
  18.739 [console] Code reloaded `patina-koth` (generation 1); `patina-koth:king_of_the_hill--public`: round added on 1 entity
  18.739 mods: `patina-koth` reloaded its code (generation 1); `patina-koth:king_of_the_hill--public`: round added on 1 entity   (the client)
  21.206 [console] patina-koth:king_of_the_hill--public { phase=variant 2(), time_left=14.000, round=0 }
  34.657 [message] base:title: Red wins!
  44.654 [message] base:title: Round starting!
  45.207 [console] patina-koth:king_of_the_hill--public { phase=variant 1(), time_left=0.000, round=1 }
  57.204 [console] patina-koth:king_of_the_hill--public { phase=variant 2(), time_left=18.000, round=1 }
  63.204 [console] patina-koth:king_of_the_hill--public { phase=variant 2(), time_left=12.000, round=1 }
  63.337 ## SAVED: a synced var `best`, a local `bonus` kept across `wait 1s`, and `on load`
  63.400 [patina] patina: built patina-koth in 40 ms (53 KiB; parsed 1, checked 16 reused 0, lowered 7 reused 9)
  63.804 [console] Code reloaded `patina-koth` (generation 2); `patina-koth:king_of_the_hill--public`: best added on 1 entity
  63.805 WARN mod 'patina-koth': task 5 was dropped: no loaded code of the mod has its wait sites (the function it was paused in changed where it waits)
  63.833 [message] base:title: Round starting!
  66.207 [console] patina-koth:king_of_the_hill--public { phase=variant 1(), time_left=11.000, round=2, best=0 }
  68.210 [console] task 7 of patina-koth (owner 3): start line 54, waits for tick 2651
  73.832 [message] base:title: Take the hill!
  78.207 [console] patina-koth:king_of_the_hill--public { phase=variant 2(), time_left=16.000, round=2, best=0 }
```

- **A field added mid-round, on the HUD without leaving.** Before the edit the `Round`
  label has nothing to show ([`??`, 19 s left](slice-5/fields-1-round-not-there-yet.png)).
  `patina watch` rebuilt the save in 37 ms and the game reloaded it 0.46 s after the save;
  the server migrated the world's round and the client applied the same change to its
  copy (`net_apply`), so the HUD shows `Round 0` in the same round, the time and score
  carrying on ([Red 4, 16 s left, Round 0](slice-5/fields-2-round-added-live.png)). The
  paused round carried on in the new code, and the next countdown counted it
  ([Round starting!, Round 1](slice-5/fields-3-next-round-counted.png)).
- **A lost wait restarted by `on load`.** Mid-way through the second round, one save
  added a synced var, a local `bonus` that `play_round`'s `wait 1s` keeps, and `on load`.
  The reload migrated the round (`best added`), the old code was unloaded at once, the
  paused round (task 5) was dropped, and the live code's task system handed it to
  `on load`, which started the rounds again in the same tick: "Round starting!" with
  12 s of the old round left on the HUD and `Round 2`
  ([Round starting!, Round 2](slice-5/fields-4-lost-round-restarted.png)); the new task
  (7) counted down and the new round scores 2 a second in the new code
  ([Red 10 at 15 s left](slice-5/fields-5-new-code-scores-two.png)).
- No script problems all session. (The restart path, the rename and the upgrade are the
  headless tests'; a test launch can't quit and load in one run.)

## 6. Costs

Measured in the headless tests (the engine at its `dev` profile: guest code is compiled
by Cranelift either way, but the host side is unoptimised, so these are upper bounds) and
in the game (`local-release`). The reload tick includes instantiating the new code, which
dominates it and varies from run to run, so the per-entity costs are the difference of two
noisy ticks: an order of magnitude, not a benchmark.

| What | Measured |
|---|---|
| A build after an edit that changes fields (game) | 37 to 40 ms, one file parsed, 6 or 7 bodies lowered of 15 or 16 |
| Save to live code with a field change (game; the watch polls twice a second) | 0.46 s, 0.47 s |
| Save to live code with a field change (headless) | 242 to 467 ms |
| The reload tick, body change only, 2,000 drills (headless) | 111 ms (187 ms in an earlier run) |
| The same with a field added to the drills' part | 133 ms (198 ms): 5 to 11 µs a drill to migrate |
| A field change whose upgrade runs on every drill (2,000 calls into the guest) | 262 ms against 208 ms for a plain field change: 27 µs a drill for the upgrade |
| One upgrade's `UpgradeCall` and answer, for `time_left` | about 75 bytes in (36 of them the part's key), 14 out |
| A full build of the minigame with `on load` and the upgrade | 41 ms, 55 KiB (50 KiB without either) |

The migration itself is cheap: a few microseconds a copy, the engine's design target
(10,000 records of a 16-field component in under 10 ms) within reach at release. An
upgrade costs a guest call per copy (a pure-mode call through the call routes, its
`UpgradeCall` encoded by the host); at 27 µs it is affordable for development sessions
and lazy loads, and batching the calls (the spec's 256 a call) is the obvious saving if a
world ever upgrades tens of thousands of copies at once.

## 7. Ladder

| Rung | Before | After |
|---|---|---|
| 1. parses (tree parser) | 7 of 25 | 7 of 25 |
| 2. checks with no errors | 5 of 25 | 5 of 25 |
| 3. mistakes: expected first error | 11 of 34 | 11 of 34 |
| 4. compiles to a component | 5 of 25 | 5 of 25 |

Unchanged. No example script uses `was`, `upgrade` or `on load` (they are in the
decisions' fragments: `examples/decisions/M4`, O5), and every next failure is still a
feature ahead (`struct`, `block`, `brush`, `gizmo`, `predicted`, lists and maps, event
values, the base library's components), so the ladder was not widened. `round` is now
built, but its examples (`05-auction-house`, A9) need structs and maps first.

## 8. Calls made

Each is in `decisions.md`, tagged "[decided under the owner's delegation, 2026-11-11]":

1. **`on load` runs where a paused call was lost**, once per component that lost calls,
   before that tick's due calls resume, handed nothing; not on every load, so a call
   that carries on is never started twice. A `Task?` holding a lost call is not cleared.
2. **`old.x` is typed from the shape ledger** (the newest earlier version that saved it)
   and read only with `if let` or `??`; a saved value of another kind reads as missing.
3. **An upgrade sets only plain vars** (ints, floats, times, angles, bools, text), reads
   settings at their defaults, and does nothing else; one upgrade serves every part of
   the component, once per part, with that part's old fields.
4. **`round`, `floor`, `ceil`** take plain floats; `round` takes halves away from zero;
   past the largest int they saturate.
5. **An edit a running game can't take live is a warning, not an error**: the package is
   still written, and the game takes it at its next start. It is judged against the
   session's last build, else the shape ledger.

Build choices, recorded in the architecture: the upgrade's entry decodes `UpgradeCall`
and encodes `UpgradeAnswer` by hand (no schema in the host bundle), and a mod with an
upgrade is componentized against a guest world that exports `plugin-calls`.

## 9. New gaps

- **Optionals of plain values.** `int?`, `time?` and the like have no representation (no
  presence flag): `old.x` is special-cased in `if let` and `??`. A first-class optional
  for plain values is needed before `?` reaches structs and lists.
- **Upgrades across parts.** An upgrade runs once per part with that part's old fields,
  so it can't read an old server var to set a synced one (or the reverse).
- **Enum fields.** An upgrade can't set an enum var, and the engine's `variants_were`
  (renamed enum cases) has no syntax yet.
- **Added parts need a restart.** A component's first synced var or first setting adds
  an engine component, which the engine adds only at a start (live state migration, as
  built). The compiler warns; the engine still refuses.
- **Lost calls and `Task?` vars.** The var holding a lost call keeps its id; cancelling
  it does nothing, but a script that compares it to `none` sees a stale task.
- **The warnings compare with the last build, not the game.** After a refused edit, the
  next save compares with the refused build, so the restart warning isn't repeated.
- **`round` of a huge float saturates** where int overflow fails the run elsewhere.
- **The client's own code is not swapped** (engine, as built); Patina's gameplay code is
  server-only, so this rung didn't need it, but predicted halves will.
- **Screens and renames.** Renaming a var a screen binds is an error in the screen
  (decisions say the studio's Rename updates the screens); `patina watch` has no Rename.

## 10. Commits

Engine (`claude/patina-slice`, local, not pushed): `05fcd4618` (lost calls reach the live
code), `15ca63e1f` (the harness hears code reloads), `d30d33c32` (guest-runtime docs),
`5f85f293c` (two test task ports follow the new `take_lost`), on
the rebased `7f9fb562d` … `89a25d98b` (slices 3 and 4).

patina-lang (`main`, local): `c0c11c0` (was, upgrade, on load, the reload check, the
tests), and the commit with this report, its frames and log, the architecture,
decisions and README updates.

## 11. Affected tests over the branch

`python scripts/affected-tests.py --no-gpu --base origin/next -- --no-fail-fast`, with
`CARGO_BUILD_JOBS=12` and `NEXTEST_TEST_THREADS=12`: **11,488 tests run, 11,488 passed,
69 skipped**. The selection is most of the workspace, as in slices 3 and 4 (the branch
changes the WIT and `manifold-mod-types`); this rung's own changes touch
`manifold-server-state`, `manifold-wasm-host-core` and `manifold-mod-test`. The first run
found two test task ports in `manifold-wasm-host-core` still written for the old
`take_lost` (`5f85f293c`). This rung adds no registry, default or gate row, so its own
layer diff should be shrink-only; the branch as a whole still carries slice 4's new
registry, which needs the owner's label.

In patina-lang: `cargo test` (the compiler's tests, `fields.rs` new), and in
`e2e/manifold` all thirteen end-to-end tests (`counter`, `door`, `coin` ×2, `koth` ×2,
`fields` ×7) pass.

## 12. The next rung

**Predicted halves (the frost staff), as the plan says.** This rung settled the last
question the `wait` spike left open, so a paused call now survives every kind of edit or
is restarted by the script: the server side of a running game can change shape while it
plays. What nothing has touched yet is the client: predicted code runs on the presser's
machine, both halves must decide bit-identically (P7), and the engine doesn't yet swap a
client's own instance at a reload (section 9; live state migration as built), so a live
edit to predicted code is the next place the "edits apply while the game runs" promise can
break. It is also the riskiest of the remaining spikes and the one most likely to change
the compiler's shape (one source handler, two functions split at `server { }`), so it
should come before work that would build on today's single-half shape. The frost staff
(`examples/scripts/12-frost-staff`) needs `predicted on press`, `server { }`, the input
action, a cooldown and an effect; its parse failure (`16:22 expected =`) is a typed
`let` default, cheap to close first.

Two smaller pieces should ride along, because predicted code reads synced state through
optionals and lists: a real optional for plain values (section 9's first gap) and the
cheapest of the slice-4 gaps, handlers that can't wait (a handler `start`s instead), which
the frost staff's charge-up would otherwise hit. **Generics and traits** can still wait,
as slice 4 argued.
