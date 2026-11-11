# Slice 4: the round-based minigame, and `wait`

The fourth slice takes rung 4 of the example ladder, the round-based minigame
(`examples/scripts/03-minigame`, king of the hill), through every stage from source to a
running, live-reloading Manifold mod. It is the `wait` spike of the architecture
("`wait`: suspended functions that survive a reload"): functions that wait become
resumable state machines, their paused calls are the engine's tasks, a round survives a
live code reload mid-wait, and `wait first` and `defer` work on a cancel. This page
records the rebase, the engine changes, how `wait` is compiled, the rung's done checks
with their evidence, the measured costs, the ladder before and after, the calls made,
the new gaps and the next rung.

## 1. The rebase

`claude/patina-slice` sat on `8e8236bde`; `origin/next` had moved to `122170c05` (#562:
the merge queue retries a job whose runner was lost; CI scripts only). The branch's
fourteen commits rebased with no conflicts and no generated files to resolve.

## 2. The engine

Every change is additive: no WIT, wire, declarations-format or contract change, and no
protocol bump.

### World components on the world's carrier

**What was missing.** A world component (decisions: `world.KingOfTheHill`, one per
world) has to live somewhere. The engine has a carrier entity per world, realm and the
experience (`ScopeCarrier`), and tasks may already be owned by a carrier's component,
but nothing put a mod's component on a carrier.

**What changed** (`1d1c74e8a`). A data registry, `manifold:scope-component`: a mod (or
the experience) lists components in `data/scope_components/<name>.ron`:

```ron
ScopeComponents(
    id: "patina-koth:world",
    scope: World,
    components: ["patina-koth:king_of_the_hill", "patina-koth:scoreboard", "patina-koth:sides"],
)
```

`worlds::scope_components::attach_scope_components` runs every tick right after
`ensure_carriers`: every carrier of an entry's scope that lacks a listed component gets
it at its declared default (what an archetype writing `()` would spawn, including a
settings part's data defaults). A listed name that is a script component's logical name
attaches all its parts (`--public`, `--owner`, `--settings`). A value already on a
carrier (from a save, or written since) is never replaced; a new world, or a part a code
reload adds, gets its components at the next pass. The data stage refuses a malformed or
duplicated key and a native component, and warns of a key no mod declares. The earliest
a guest sees a world component is the second tick's walk.

**Tests** (manifold-server-state, `worlds::scope_component_tests`):
`a_world_carrier_gets_its_scope_components_at_their_defaults`,
`a_value_the_carrier_holds_is_kept`, `a_part_a_code_reload_adds_is_attached_at_the_next_pass`,
`the_data_stage_warns_of_unknown_keys_and_refuses_bad_ones`; manifold-engine
`scope_carrier::tests::scope_component_files_read`. The registry has its generated data
reference page and its probe row; the defaults snapshot was regenerated with
`MANIFOLD_REGEN_DEFAULTS=1`. The engine ships no entries. `settings::base_value` now
takes a declared data default for an entity with no archetype (a carrier), so a restored
carrier's settings keep the default they were attached with.

**Docs:** worlds-and-realms (carriers and scope components; its stale "guests have no
WIT interface for worlds" line now names `manifold:world/world-spaces`).

### The test harness hears messages

**What changed** (`eb2b9f912`). `Client::messages()`: each `S2C::Message` a test client
was told, with its style and its text (the verbatim text of an `engine.plain` message,
else its key). Test: `harness::a_client_keeps_the_messages_it_is_told`. The minigame's
test checks every title through it.

### What the engine already had

The task layer was complete for this rung, and the spike exercised it end to end:
`tasks.take-due`, `pause`, `finish`, `start`, `cancel`, `ModDeclarations.tasks` and
`runtime.tasks`, the wake queue, a cancelled task resumed once to clean up, a removed
owner cancelling its tasks, and reloads keeping a paused call on the old code (a
retiring copy) while its frames don't match the new code's wait sites, then moving it
once they do. World events reach a declared handler system as `HostEvent` records.

## 3. Compiling `wait`

The architecture's plan held; how it was built (compiler-architecture, "The fourth
slice", has the stage-by-stage table):

- **Which functions wait** is part of a function's signature: a function with a `wait`,
  and every function that calls one (`items::mark_waits`, a fixpoint over the mod).
  Calling a function that waits makes the caller wait (M3); `start f()` runs it
  alongside. A handler can't wait in this compiler (it `start`s a function that does),
  nor can a function that can fail or a `defer`.
- **A resumable function** takes a `mode` after its parameters and gives a status before
  its results: 0 returned, 1 paused (its frame pushed), 2 cancelled (its `defer`s ran).
- **Sites.** Each wait and each call that waits is a site, numbered in the order the
  lowering meets them, so a statement holds a contiguous range of sites. A resumed call
  (`mode` 1) reads its frame, decodes what the site keeps, and sets `rs` to the site;
  every statement then runs only when `rs` is 0 or its range holds `rs`. A loop's or an
  `if`'s condition is evaluated only when running; resuming picks the branch that holds
  the site. No stack switching, no jump tables: structured guards, which the wasm
  backend translates as it does any other code.
- **What a frame keeps.** The locals live across the site: declared before it, still in
  scope, and read after it or anywhere in a loop around it; plus compiler-made values (a
  `for` loop's index, each reached `defer`'s flag, a race's due ticks and its call's
  wake). They are encoded with the state's codec (postcard: zigzag varints, `f64`s,
  length-prefixed bytes). The site's **layout** hashes their names and types.
- **Ids from source names.** A function is numbered by its qualified name, a site by
  what it says (`wait 7s`, `wait 1s#2`, `KingOfTheHill.count_down()`, `wait first`),
  never its position; the start of a started function is its `start` site, keyed by its
  parameters' types. An edit elsewhere keeps every id and layout
  (`minigame.rs::wait_sites_keep_their_ids_across_edits_elsewhere`).
- **`wait first`** races times, `until` conditions and one call that waits. Its frame
  keeps each time arm's due tick and the call's own wake; it wakes on the earliest of
  them (and every tick for an `until`). On a resume the time and `until` arms are
  checked in order, then the call is resumed if its own wake is due; a call that loses is
  resumed once more with the task marked cancelling, so it unwinds through its `defer`s.
  A call not yet due keeps its frames (`patina.task.keep_inner`).
- **`defer`** runs at its block's end, at a `return`, and at a cancelled wait, last
  first, innermost block first; in a function that waits its flag is a value the frame
  keeps.
- **The backend** gives the task runtime (`patina.task.*`: the frames being resumed and
  the ones pushed, the wake), `start` (`tasks.start`, the owner the started function's
  component on the run's entity), the task system (one per mod, `patina_tasks`: each due
  task in a nested run, its owner's components loaded and written back, then `pause` or
  `finish`), `task.cancel()`, and the world handler system: a world event's components
  run on the world's carrier, found with `world-spaces.scope-carrier`.

The rest of what the minigame needed: `while`, `for` over a written list, the mod's own
enums and `match` over them, optional types and `if let`/`?.`, text with `{values}`, an
enum's `.name`, time vars and `-=` on quantities, `world.players.count`,
`world.tell(…, as: .title)` (to the world's space, in the base library's `base:title`),
`player_joined`/`player_left`, and the base library's stand-ins (section 5).

A full build of the minigame's mod takes 36 to 58 ms (49 KiB).

## 4. Rung 4: the done checks

The test mod `tests/mods/patina-koth` holds `king_of_the_hill.pta` **unchanged**, the
base library's stand-ins (`scoreboard.pta`: `Scoreboard` and `Sides`), a test-only
`drill.pta`, a hill marker archetype and the world-components entry; the stand-in
`base:title` style and its HUD layer are `tests/mods/base-standins`. No flagship,
base-pack or third-party content.

### Done check 1: a full round with two players

**Headless** (`e2e/manifold/tests/koth.rs::the_round_end_to_end`, a development session,
ada and bo). The world's carrier holds the round from the first ticks, waiting. Ada's
join leaves it waiting (one player); bo's starts the rounds (`start run_rounds()`): the
countdown began 2 ticks after bo's body arrived, and took 398 ticks (9.95 s at the
world's 40 a second: `wait 7s`, then 3, 2, 1 a second apart). Both players were told the
same titles, in the `base:title` style:
`["Round starting!", "3", "2", "1", "Take the hill!"]`. The player standing on the hill
(the 6 m cube round the marker the `hill` setting points at) scores a point a second for
their side; the round ends on time and the results say `Red wins!`. Passed.

### Done check 2: a round survives a live reload mid-wait

**Headless** (same test). Mid-round, while the task was paused at `play_round`'s
`wait 1s`, the scoring line was edited (`score.award(1, …)` to `score.award(2, …)`) and
saved: it built in 41 ms and the engine reloaded the code 363 ms after the save. The
paused round was still the same task with the same frames (function, site and layout
each unchanged), and its next second scored 2: `red: 2 before the edit, 2 at the reload,
4 a second later`. Passed.

### Done check 3: an edit that changes what a wait keeps

**Headless** (same test). Two more edits, each adding a local `play_round`'s `wait 1s`
keeps (`let bonus = 3`, then `let extra = 1` with `bonus + extra`):

- Saved during the results (paused at `show_results`' `wait 10s`, a function the edit
  left alone): the task carried on in the new code, and the next round scored 3 a
  second. Its frames show the new layout and a 1-byte locals (`bonus`).
- Saved mid-round (paused at `wait 1s`, whose layout the edit changed): the paused round
  **finished on the old code**, still scoring 3 a second (`after a layout edit mid-wait:
  6 then 9`); the round after it ran the new code and scored 4. This is the
  architecture's rule (M4, "any other edit lets them finish on the old version"): the
  engine keeps the old code as a retiring copy for the task until its frames match the
  new code again. Passed.

### Done check 4: a player leaving cancels the rounds

**Headless** (same test). Bo leaves: `player_left` finds one player, cancels the rounds
(`rounds?.cancel()`), sets the phase back to waiting and tells the world "Not enough
players. Waiting for more."; the task is gone. Passed.

### Done check 5: `wait first`, and `defer` on a cancel

**Headless** (`koth.rs::the_race_and_the_cancel`, the test-only drill). The drill's
first use starts `race()`:

```patina
let winner = wait first {
    hold() => 2         // returns at the second use
    patience => 3       // 3 s
}
```

- The second use, before `patience`: the call arm wins; `hold`'s `defer` ran as it
  returned (`stage 2, cleanups 1`).
- After `wait 1s`, a second race waits on `hold_again()` (which never returns) against
  `60s`; the third use cancels the whole task (`running?.cancel()`): it resumed once,
  cancelling, and the call it was paused in ran its `defer` (`cleanups` 1 + 10 = 11).
  The task ended.
- A second drill, used once: `patience` runs out first; the losing call `hold()` was
  cancelled where it waited, and its `defer` ran (`stage 3, cleanups 1`). Passed.

### Done check 6: each designed mistake gives its diagnostic

All three, against their `expect.json` in `crates/patina-db/tests/minigame.rs`, each in
place of `king_of_the_hill.pta`, word for word, help included, and each quick fix
applied gives a mod that builds:

| Mistake | Line | Token | Message | Fix |
|---|---|---|---|---|
| `m1` | 14 | `waiting` | `` `.waiting` doesn't say which enum it comes from. `` | Write Phase.waiting |
| `m2` | 63 | `1` | `` `time_left` is a time, but `1` has no unit. `` | Change to 1s |
| `m3` | 59 | `shout` | `` `Style` has no `shout`. `` | Change to .title |

How they work: `m1` is the var's starting value, which names the enum that has the case
in its help and fix, and the case after it in the help's second sentence; `m2` is a
compound assignment to a quantity with a plain number; `m3` is an enum argument whose
case doesn't exist: the help lists the parameter's enum with its default, and the fix,
when no case is close to what was written, is the first case other than the default
(writing `as:` out means not wanting the default).

### Done check 7: the earlier rungs still pass

`counter.rs`, `door.rs` and `coin.rs` (both tests) pass against the rebased engine, as do
the compiler's own tests (`cargo test` in the workspace, 4 new in `minigame.rs`).

### In the game

The engine's test game (`canary`, built at `local-release` from the engine worktree),
`MANIFOLD_TEST_LAUNCH=1 MANIFOLD_MUTE=1`, a throwaway `MANIFOLD_HOME`, a frame strip
(one a second), and two dev mods: a copy of `patina-koth` that `patina watch` rebuilt on
every save, and `base-standins`. A test launch is one player, so the copy's
`min_players` is 1 and its `round_length` 20 s (two settings defaults, edited in the
copy before the launch); the hill was set live (`/entity set #3
patina-koth:king_of_the_hill--settings.hill 6`, the marker `/entity spawn` put where the
player stands; `#3` is the world's carrier). `MANIFOLD_STARTUP=ready`, then the console
script and, 15 s in, one edit to the copy's scoring line (`award(1, …)` to `award(2,
…)`) mid-round. From the log (the whole excerpt is
[`slice-4/game-log.txt`](slice-4/game-log.txt)):

```text
[message] base:title: Round starting!
[console] patina-koth:king_of_the_hill--public { phase=variant 1(), time_left=0.000 }
[console] spawned #6 patina-koth:hill at 0.5 33.0 0.5
[console] patina-koth:king_of_the_hill--settings.hill = I64(6)
[message] base:title: 3
[message] base:title: 2
[message] base:title: 1
[message] base:title: Take the hill!
[console] patina-koth:king_of_the_hill--public { phase=variant 2(), time_left=19.000 }
[console] patina-koth:scoreboard--public { red=3, blue=0 }
                                              (the scoring line saved: award 2)
[console] Code reloaded `patina-koth` (generation 1)
mod 'patina-koth': its earlier code (generation 0) has no paused call left and was unloaded
[console] patina-koth:scoreboard--public { red=7, blue=0 }
[console] patina-koth:scoreboard--public { red=13, blue=0 }
[console] task 5 of patina-koth (owner 3): start line 62, waits for tick 844
[console] patina-koth:scoreboard--public { red=19, blue=0 }
[console] patina-koth:scoreboard--public { red=25, blue=0 }
[message] base:title: Red wins!
[console] patina-koth:king_of_the_hill--public { phase=variant 3(), time_left=0.000 }
[message] base:title: Round starting!
[console] No script problems
[message] base:title: Take the hill!
```

- **A round in progress:** the countdown's titles, a second apart after the 7 s
  ([round starting](slice-4/koth-1-countdown.png)); "Take the hill!" with the round's HUD
  layer (bound to the world's Scoreboard and KingOfTheHill through `world/`) at 0 and
  20 s left ([take the hill](slice-4/koth-2-take-the-hill.png)); the player on the hill
  scoring for Red a point a second ([Red 4, 16 s left](slice-4/koth-3-scoring-one.png)).
- **A live reload mid-wait:** `patina watch` rebuilt the edit in 38 ms (one body checked
  and lowered, fourteen reused) and the game reloaded the code within a second of the
  save. The paused round moved straight to the new code (its frames matched; the old
  code had no paused call left) and kept its place: from then on 2 a second
  ([Red 19, 8 s left](slice-4/koth-4-new-code-scoring-two.png)); `scripts tasks` shows
  the task paused at `play_round`'s `wait 1s` (line 62).
- **A round ending:** time ran out, Red led and won
  ([Red wins!, 35 to 0](slice-4/koth-5-red-wins.png)); after the results' `wait 10s` the
  next countdown began.
- No script problems all session. (The other-player half of the round, the race and the
  cancels are the headless tests': a test launch is one player.)

## 5. The base library's stand-ins

The minigame needs the base library's `Scoreboard`, `Sides`, `Zone` and its teams. The
base library is to be written in Patina, and isn't yet: it needs lists of players and
teams the language doesn't have. So, as stand-ins with the minigame's surface:

- the Manifold prelude gives `enum Team { red, blue }`, the team kind `Side`, and
  `Zone.only_team(kind) -> Team?`: the players standing within 3 m of the zone's placed
  thing on each axis, each on Red or Blue by their place in the host's list of players;
  their side when they all share one;
- `Scoreboard` (points per side, synced) and `Sides` (nothing to balance) are Patina,
  in the test mod;
- `base:title`, `base:subtitle` and `base:hint` are message styles of a `base-standins`
  data pack, with a HUD layer that draws titles.

The ladder compiles examples that name them with the same Patina stand-ins.

## 6. Costs

Measured in the headless tests (the engine built at its `dev` profile: guest code is
compiled by Cranelift either way, but the host side is unoptimised, so these are upper
bounds) and in the game (`local-release`):

| What | Measured |
|---|---|
| A task resumed every tick (`wait until`), a stack of two frames: the race's and its call's (headless, `dev` engine) | 189 µs a resume (7,566 µs over 40), at most 6,815 fuel a tick |
| The round resumed once a second at `play_round`'s `wait 1s`, with its zone query and scoring (headless, `dev` engine) | 459 µs, 8,314 fuel |
| The same resume in the game (`local-release`, `scripts cost`) | 53 to 55 µs a call of the task system |
| Frames' locals: at `wait 7s` and `wait 10s`, and at `play_round`'s `wait 1s` | 0 bytes a frame (nothing live) |
| At `count_down`'s `wait 1s` in its `for` loop | 2 bytes (`n` and the loop's index, a varint each) |
| At `wait 1s` with a `bonus` local kept | 1 byte |
| A `wait first` racing a time against a call | 4 bytes (the time arm's due tick, the call's wake), the call's frame 1 byte (its `defer`'s flag) |
| A frame record's own size in the engine (function, site, layout, length) | about 20 bytes |
| A full build of the mod / a one-body rebuild | 36 to 58 ms / 38 ms |
| Save to live code (headless code watch) | 363 ms |

Frames are tiny: what a wait keeps is the few locals read after it, and a round's
state lives in its vars, which the engine keeps anyway. The architecture's fallback for
large frames (`kept` memory) isn't needed. A resume's cost is mostly the run around it,
not the state machine: taking the due list, resolving the owner, reading and writing
back the components the function reaches (three parts here), and the journal; the
skip to the site is a handful of compares. Batching due tasks of one owner, or reading
only the parts the resumed function touches, are the obvious savings when a world has
many waiting tasks.

## 7. Ladder

| Rung | Before | After |
|---|---|---|
| 1. parses (tree parser) | 5 of 25 | 7 of 25 |
| 2. checks with no errors | 4 of 25 | 5 of 25 |
| 3. mistakes: expected first error | 8 of 34 | 11 of 34 |
| 4. compiles to a component | 4 of 25 | 5 of 25 |

`king_of_the_hill.pta` parses, checks and compiles, and its three mistakes pass. The new
seventh parse is `04-tower-defense/enemy.pta` (`?.` and event handlers on a need's
event); it doesn't check (its `on health.died(by: Entity)` gives a value, and it needs
the base library's `PathFollower` and `Health` and a world component on another mod).
The ladder now compiles a folder's scripts that use the base library's `Scoreboard` or
`Sides` with the stand-ins, and builds a script that declares a component another script
of its folder declares (`nowait.pta`, the comparison fragment) in a mod of its own, as a
mistake is; `nowait.pta` doesn't check (it uses `phase`, `world.tell` and `after`
without declaring them, by design). No other example needs only what exists now: each
next failure is a feature still ahead (`struct`, `block`, `brush`, `gizmo`, `predicted`,
lists and maps, the `m` unit, event values, the base library's components), so the
ladder was not widened further.

## 8. Calls made

Each is in `decisions.md`, tagged "[decided under the owner's delegation, 2026-11-11]":

1. **Wait sites are named by what they say**, not by their position among the
   function's waits (the architecture's spike section said position; its reload section
   said source names): `wait 7s`, `KingOfTheHill.count_down()`, `#2` for a repeat. Adding
   a wait elsewhere keeps every other site.
2. **A paused call whose wait changed finishes on the old version, and moves to the new
   code once every frame matches again** (the engine's retiring copy).
3. **A wait stands on a line of its own** (a statement, or a `let`, assignment or
   `return` value), anywhere in blocks; a `defer` can't wait.
4. **`wait until c` checks `c` first.**
5. **`start` takes a function that waits**; the task belongs to that function's
   component on the run's entity.
6. **`as: .title` is the base library's `base:title`**; `.chat` is the chat.
7. **An enum value's `.name`** is its case as players read it (`Red`).
8. **World components are the experience's to list**, in data
   (`data/scope_components/`); the engine puts them on every world, and their
   `player_joined`/`player_left` handlers hear the world they sit on.
9. **The base library's stand-ins** (section 5), until the base library is written.

Two build choices, recorded in the architecture: the state machine is made while
lowering, not by a separate pass over PIR (liveness needs the typed locals' names and
types); and frames use the state's postcard codec.

## 9. New gaps

- **Handlers can't wait.** A handler `start`s a function that waits; the decisions let
  any code wait.
- **`wait first` ties:** time and `until` arms are checked before a call arm, so a call
  loses a tie to them even when it is listed first (decisions: "ties go to the first arm
  listed"). At most one arm is a call; event arms (`mover.arrived`) and `at_most:` are
  ahead.
- **`wait until` rechecks every tick**, not only when what it reads changes (T6): the
  compiler doesn't yet tell the engine what a condition reads (`TaskWake.changed`).
- **"The world" is the save's own world.** `world.tell` and `world.players` use the
  default world space; a world component on a runtime world would need the carrier's
  space (the world handler system knows it from the event; tasks and `tell` don't yet).
- **A call on another entity can't wait** (`player.Thing.f()` where `f` waits).
- **Lists are written-out only**, after `for … in`; no list values, `count` only on
  `world.players`.
- **Teams are stand-ins** (two fixed sides); the engine's teams (`manifold:entity/teams`)
  aren't bound yet.
- **Wait site names in the engine's diagnostics** are the site's text; the engine shows
  them as is (`scripts tasks`), which reads well, but a site's line is the only place.
- **No `on load`; some edits lose paused calls.** An edit that changes both a
  component's fields and what a paused wait keeps can't let the call finish on the old
  code: the engine migrates the component live and unloads the old code at once (its
  systems touch it), so the call is lost and handed to `tasks.take-lost`, as one a
  release drops is. (By the engine's rules a field edit alone keeps the call, whose
  frames still match the new code; this slice didn't test it.) The compiler doesn't read `take-lost` yet, so nothing restarts the
  rounds (the minigame's `on load`, M4). This is the "reloads that change fields"
  spike's to settle.

## 10. Commits

Engine (`claude/patina-slice`, local, not pushed): `1d1c74e8a`, `eb2b9f912`, on the
rebased `cc47f346b` … `4570bcc2f` (slice 3's fourteen).

patina-lang (`main`, local): `6addf64` (wait, the minigame's language and backend, the
tests and the test mods), and the commit with this report, its frames and log, the
round's HUD layer, the architecture, decisions and README updates.

## 11. Affected tests over the branch

`python scripts/affected-tests.py --no-gpu --base origin/next -- --no-fail-fast`, with
`CARGO_BUILD_JOBS=12` and `NEXTEST_TEST_THREADS=12`: **11,387 tests run, 11,387 passed,
69 skipped** (the selection is most of the workspace, as in slice 3: the branch changes
the WIT and `manifold-mod-types`). Among them the new registry's tests, its data
reference, probe and defaults-snapshot rows, the harness's message test, `e3_built_mod`
and `script_host_e2e`. The new registry adds a defaults-snapshot section and touches the
gate tests' own rows (`engine_content.rs`, `engine_registry_probes.rs`, both only adding
the registry), so its layer diff will likely be `needs-approval`, as any new registry's
is: the owner's label.

In patina-lang: `cargo test` (the compiler's tests, `minigame.rs` new), and in
`e2e/manifold` all six end-to-end tests (`counter`, `door`, `coin` ×2, `koth` ×2) pass.

## 12. The next rung

**Reloads that change fields, with `on load`, on the minigame; then predicted halves.**

Of the three spikes the architecture says to take early, the next rung should take
**reloads that change fields** first, because it finishes the story this rung started:
paused calls survive body edits and layout edits now, but an edit that also changes a
component's fields can lose them (section 9), and nothing reads `tasks.take-lost` or
runs `on load` (M4's "a release that changes where a function waits cancels that task
and runs `on load`"). The spike adds a `sync` var to the running minigame mid-round,
renames one (`was`), and changes a wait in the same edit; it settles which edits keep
the round, which lose it, and `on load` restarting the rounds from the phase; and it
records which edits the engine refuses, so the studio can warn before the save. It is
mostly compiler work on an engine that is ready (live migration, persist versions,
`take-lost`), so it is a short rung.

**Predicted halves** (the frost staff, `examples/scripts/12-frost-staff`) should come
right after: it is the riskiest of the three (both halves must decide bit-identically,
and the engine doesn't yet swap a client's instance on reload), and nothing built so far
touches it. **Generics and traits** can wait: their example (`09-freeze-spell`) needs
`block` components and a cross-mod trait first, and only the host's types are generic
today.

## How to run it

```sh
tools/link-engine.ps1 <engine checkout>
cargo test                                          # every stage; the mistakes
cargo run -p patina -- build tests/mods/patina-koth --engine engine
cargo run -p patina-corpus -- --ladder              # docs/ladder.md
cd e2e/manifold && cargo test -- --nocapture        # counter, door, coin and koth, headless
```
