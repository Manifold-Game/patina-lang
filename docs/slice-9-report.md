# Slice 9: the tower defense

The ninth rung of the ladder: `examples/scripts/04-tower-defense`, three scripts. A
tower on a timer finds what is near, picks one by its `aim`, and hurts it; an enemy
that dies pays a bounty and one that arrives costs lives; the waves spawn enemies down
a road, wait for the field to empty, and go again.

**What is true at the end, in short.**

- **The example compiles and runs** in a headless Manifold server, as written but for
  its asset keys: a tower shoots on its timer, enemies walk the engine's own path
  follower, die, arrive, and the waves run to the end.
- **The bounty pays, from engine `ee4543477`** (section 15). When this rung ended it
  did not: the engine did not say who owns an entity, so `by.owner` was `none` and the
  line did nothing.
- **A tower's timer survives a save and a restart from engine `28ea066c3`.** On the
  engine this rung was built on (`5936417bc`) it did not: that engine's save lost the
  paused calls of anything spawned from a prefab. Found here, fixed by the engine
  session, and the test that pinned the loss now holds the right behaviour (section 1).
- **No tower's timer is lost at the engine's limits, from engine `2d014265b`.** Before
  it, of three timers of one kind whose runs failed on one tick the third never ran
  again. Found by the load test here, fixed by the engine session, and the test that
  pinned the loss now holds the right behaviour (section 1).
- **A timer is the engine's own, from engine `be7276d08`** (section 16). When this
  rung ended a timer was a paused call for each entity. It costs a fifth of the fuel
  and a seventh of the bytes it did, and at one of the tick's limits the timers stop
  and go on next tick with nothing failed.
- **Past the engine's row limit a tower is told there are fewer enemies than there
  are, with no error.** Shown and asserted in the load test.
- **Nothing unused costs a byte:** the nova and the belt are byte for byte what `main`
  builds. A timer and a first spawn cost several times the bytes I first proposed; the
  budgets the orchestrator then set from the measurements are all held and asserted
  (section 6).
- **The in-game run: not run.**

The work is on `rung/9-tower-defense`, cut from `main` at `e387496`, against the engine
at `5936417bc`, then `28ea066c3`, then `2d014265b` (sections 15 and 16 say what came after). All builds, tests and clippy ran on the laptop under the lease; nothing
was built on the PC. Nothing was pushed to `origin`; the engine checkout was never
written to. `docs/decisions.md` is not edited: the calls made are in section 9.

## 1. The engine

**Asked for: nothing.** Everything the example does is built on the host as it is: a
paused call for a timer, a held call for a new entity, a component on the lever, a
stand-in for health, the engine's own path follower.

**Stage 0** confirmed what the plan stood on (`e2e/manifold/tests/towers.rs`, the first
two tests): the path follower walks a placed path for an agent that is only a mod's
data, with no brain (10 m at 3 m/s in 91 ticks); no cap on paused calls bites (256 for
each entity, none for a mod); an idle paused call costs about 0.13 µs a tick at release
(1,000 of them: 126 µs, half a percent of a tick).

**Three engine defects found.** Each has a write-up in the review's `specs` folder.

| | What | Blocks? | Where it stands |
|---|---|---|---|
| 1 | A setting declared `Asset { with: [...] }` was checked against the archetype with id 0, not the setting's default: a mod that says `Prefab with Enemy` did not boot (`rung-9-engine-defect-prefab-with.md`) | No | **Fixed** in `29b90ac58`. The compiler now declares the requirement |
| 2 | A save lost the paused calls of an entity spawned from an archetype; the world carrier's were kept (`rung-9-engine-defect-paused-calls-not-saved.md`) | Yes: a placed tower's timer stopped at a restart | **Fixed** in `ea2d5b149`. The two tests that pinned the loss hold the right behaviour |
| 3 | Failed resumes are counted by function and the count is cleared only when the tick's task work is applied, so the third paused call of one function to fail on a tick is dropped with no last resume (`rung-9-engine-defect-struck-out-tasks.md`) | Yes, at the limits: of nine towers whose runs failed on one tick, seven never ran again | **Fixed** in `2d014265b`, in the engine and not defended in the compiler (the orchestrator's decision): every failed task gets its one cancelled resume, a committed resume clears its function's strikes, and a call that is dropped is a problem in the script feed. The test that pinned the loss holds the right behaviour |

**What was true at each engine head.**

| Engine head | Timers on placed things across a restart | `Prefab with X` | Failed resumes on one tick |
|---|---|---|---|
| `5936417bc` (the load test's figures; every end-to-end test up to `1a93100`) | lost, silently | not declared: a mod that declared it did not boot | two clean up, the rest are dropped |
| `28ea066c3` (the whole end-to-end suite at the end) | kept: the tower shoots on at the tick it was due | declared, and held by the engine | the same: pinned |
| `2d014265b` (the load test and `towers.rs` again, at the end) | kept | declared and held | every failed call cleans up: none is dropped |

At `28ea066c3` (`7d8589b` here): `a_towers_timer_after_a_restart` and the keeper's call
in `an_entity_kept_is_found_again` were flipped to the right behaviour and pass (after
the restart the tower shot at ticks 18, 38, 58, 78: its own time, with no start of its
own); `Prefab with X` is declared in `decls.rs::setting_meta` and tested both ways
(section 4). One thing that head leaves, by the engine session's choice: a paused call
on a **player's body** does not survive a rejoin or a restart (it does from
`ee4543477`, section 15). No test of this rung leans on it.

At `2d014265b` (`fe85b64` here): `a_hundred_towers_on_one_tick` was flipped to the
right behaviour and passes at release: with 100 in reach and with 1,000, no tower's
timer is lost (section 7 has each tick). The load test's other three tests, the 14 of
`towers.rs`, `kept.rs`, the probes, `freeze.rs` and `reload_rules.rs` pass there too.

## 2. The compiler

### Rates, and `on every`

`2/s` is a rate; a number over a rate is a time, a number over a time a rate, a rate
times a time a number. `on every <time>` takes any expression that is a time, read with
the component's settings and vars in reach. A rate there is the example's first
mistake (`t1`): "`every` takes a time, but `fire_rate` is a rate (per second)."

**How a timer runs.** A timer is a paused call for each component that has one, kept in
a var no source can name. Its function is one loop with one wait:

```
loop { wait <how long>; run the body }
```

- It starts when the engine says its entity was spawned, and from a pass that runs the
  first time any of the mod's code runs after it is loaded: that pass lists the entities
  carrying each component that has a timer and starts any timer whose var is empty. So a
  timer added by a live edit starts on things already in the world.
- The first wait lands at a point in the interval that is the entity's own, so towers
  made together do not fire together: twenty towers put on one tick first fired on 16
  different ticks of the 20.
- The interval is read again before each wait: a `fire_rate` changed in data from 2 to
  4 a second gave gaps of 20, 10, 10, 10 ticks.
- **A run that fails** is undone by the engine, which cancels the paused call; the
  call's clean-up starts the next one a whole interval on. Measured: failures at ticks
  7, 28, 49 (the interval and the tick the clean-up takes), then shots at 70, 90, 110.
- **An interval that is not a time above zero** (a rate of zero) fails the run with
  words at the interval, and the timer looks again every second until it is put right:
  failures at ticks 20, 21, then 62, 103, 144, 185. Before this a rate of zero made a
  timer wait for ever with nothing said.
- **A call whose first lines fail** has reached no clean-up (a call cancelled before
  its first lines runs none: rung 4's call E). A timer's runs all the same; the
  lowering makes that one exception, for timers only.
- The var is named by the interval as written, as the timer's waits are. So a timer
  whose interval is rewritten by a live edit is a new timer with an empty var, and
  starts; one whose body alone is edited is the same timer and keeps its time.

Two of these were defects of mine found late and fixed in this rung: the var was
first named by the timer's place, so a rewritten interval left a timer that never
started; and the first version of the retry had three waits where one does (section 6).

### Ranges, and a loop that cannot end

`for i in a..b` counts whole numbers, both ends in; an end below the start is no turn.
A wait inside keeps the loop's number and its end. A `while` that nothing inside can
end is the example's fourth mistake (`t4`), an error exactly when the checker can see
that nothing in the loop changes what the condition reads; six kinds of loop that must
not be caught are tested.

### Lists as values, and functions that take a function

`entity.nearby(Enemy, within: range)` is a list, nearest first, without the entity
itself. A list is asked `count`, `first`, `last`, `max_by`, `min_by`, `any`, `filter`,
and looped over. A closure (`foe => foe.Health.current`) can be written only where one
of those takes it, and is compiled in place: the list function is a loop written into
the calling function, with no table and no function value. On a tie `max_by` and
`min_by` keep the earlier item. A key that is a component is the second mistake
(`t2`).

A list still cannot be kept (in a `var`, across a `wait`, handed to a task): P0819 says
so, now only for lists.

### Values that might be `none`

Each `T?` knows why it might be none, so the third mistake (`t3`) can say it: "`target`
might be none: there may be no enemy in range." An optional used as if it were there is P0329 for
every kind of optional. `x?.Component?.f()` calls through an entity that may be missing
and a component it may not carry.

### Reaching the world

- **Settings that point at things:** `let spawn_point: Marker`, `let road: Path`,
  `let start_button: Button` (a placed thing carrying a component), and
  `let goblin: Prefab with Enemy`. A handler hears a placed thing's event:
  `on start_button.pressed`.
- **`world.spawn(kind, at:)`** gives the new entity with its lasting id and no handle:
  it exists from the next tick. A call on it that gives nothing is held as a task and
  made then, when written in the function that spawned it (order observed: the goblin
  is counted one tick, its `follow` runs the next, in the task system, and it walks from
  there). Anything else asked of it fails the run with the words the orchestrator set.
- **`world.Waves.lose_lives(1)`** reaches a world component from an entity;
  **`world.count(Enemy)`**; **`entity.despawn()`**.
- **Another entity's var or setting is read** (`foe.Health.current`) through a function
  the compiler makes for it.
- **Events carry values**: `pub event died(by: Entity)`, `emit died(by)`,
  `on health.died(by: Entity)`.
- **`PathFollower`** is the engine's own follower: `follow(road)`, `progress`, and the
  event `arrived`.
- A handler may wait (`on start_button.pressed { … run() }` where `run` waits).

### Names

A mod's own type may take the name of one of the engine's types (`enum Aim` beside the
engine's `Aim`): the mod's wins inside the mod, and a message that must name both says
"the engine's `Aim`". This replaces the rule of 2026-11-13.

### What is kept

- **An entity across a `wait`** is kept by its lasting id alone; its handle is asked
  for again each time the call goes on. Before this rung the frame kept the handle of
  the session that paused it and used it (section 4, `kept.rs`). One that left the
  world is the handle of nothing, and a call on its component says "the entity is gone:
  it left the world while this call waited".
- **A thing found through a trait** crosses a wait the same way (its id and its
  component's type).
- **A `Player`** is kept by who they are; where they are connected and their body are
  asked for again.
- **`var target: Entity? = none`** is the engine's own reference to an entity, found
  again by its lasting id each time the component's state is read; gone reads `none`.
- The words for what a frame keeps changed ("Entity by id"), so a call paused by an
  older build is lost and dropped, not misread.

## 3. Live reload and saves

| Thing | Tested | Result |
|---|---|---|
| A timer's body edited | `a_live_edit_reaches_the_next_shot` | the same paused call runs the new code at its next time: 5 a shot, then 10, the gap across the edit exactly one interval |
| A timer added by an edit | the same | a component already on something in the world gets its timer from the start-up pass: three or four runs in the next two seconds |
| A timer's interval rewritten | the same; `tower_reload.rs` | a new timer starts (shots every 40 ticks after `1 / fire_rate` became `2 / fire_rate`); the old call is gone, and the engine holds no lost call for it. The reload check says nothing of the timer's var |
| A timer taken out | `tower_reload.rs` | its saved field goes; nothing is said (a creator's own var that goes is still said) |
| The wave loop, edited in the middle of a wave | `a_live_edit_reaches_the_next_wave` | it goes on where it was, in the new code: titles "Wave 1", "Round 2", "You held the castle!"; seven and nine lives lost, none twice |
| The wave loop across a save and a restart | `a_save_in_the_middle_of_a_wave` | the same wave at the same count: the four goblins still to come, 0.6 s apart, then wave 2's nine. (Its goblins from before the restart are gone: their prefab says they last a session) |
| An entity kept by a paused call, across a save and a restart | `kept.rs`; `an_entity_kept_is_found_again` | the same entity under another handle |
| An entity in a `var`, across a save and a restart | `an_entity_kept_is_found_again` | the same entity; an entity `var` added by an edit is a var added (`tower_reload.rs`) |
| A tower's timer across a save and a restart | `a_towers_timer_after_a_restart` | kept from engine `28ea066c3`: shots at ticks 18, 38, 58 after the restart, five each; **lost** on `5936417bc` (section 1) |
| A held call across a save between its two ticks | not arranged | |

Nothing new is predicted.

## 4. Rung 9: the done checks

The headless checks are `e2e/manifold/tests/towers.rs` on the test mod
`tests/mods/patina-towers`: the example's three scripts with the mod's own keys, the
base library's `Health`, `Button` and `CoinPurse` standing in as Patina, archetypes for
a goblin, a brute, a tower and a lever, a placed marker and road, and `Waves` as a world
component. All pass on engine `28ea066c3` (and, but for the two that pinned its loss,
passed on `5936417bc`).

- **`the_engines_follower_walks_a_placed_path`**, **`what_idle_paused_calls_cost_a_tick`**:
  stage 0.
- **`a_tower_shoots_what_is_in_range`.** Two goblins near and one out of range. The
  tower's first shot at tick 19, then every 20: the nearer one 10 to 5 to 0, its `died`
  heard and the goblin gone the tick after; then the other. The far one is never
  touched.
- **`timers_start_apart_and_keep_time`.** Section 2.
- **`an_enemy_dies_and_pays`.** A tower spawned as the player's own ends a goblin: 10,
  5, 0, gone. The player's purse stays at 0 (the first screen); the assertion is marked
  with what it becomes.
- **`a_wave_runs`.** The lever starts it. Wave 1: seven goblins 24 ticks apart, each
  told to follow the road a tick after it appears, each costing a life when it arrives.
  Wave 2 began 401 ticks after the field was empty (the wait of ten seconds); the waves
  were over at tick 1,323 with 20 less 7 less 9 lives. This is also the check that an
  enemy that arrives costs lives and is removed.
- **`a_save_in_the_middle_of_a_wave`**, **`a_live_edit_reaches_the_next_shot`**,
  **`a_live_edit_reaches_the_next_wave`.** Section 3.
- **`a_failed_shot_does_not_stop_a_tower`**,
  **`a_timer_with_no_interval_says_so_and_tries_again`.** Section 2. A failed run is
  made with an enemy that has no `Health`; the query limit's failure is in the load
  test. A problem that repeats is shown to a creator once, with a count.
- **`an_entity_kept_is_found_again`**, **`a_towers_timer_after_a_restart`.** Sections
  1 and 3.
- **`a_prefab_setting_is_held_to_what_it_carries`.** The mod boots: its own defaults for
  `let goblin: Prefab with Enemy` carry `Enemy`. The setting changed as an editor
  changes it: to the brute, applied; to the marker, which is no enemy, refused with
  "archetype patina-towers:marker does not carry patina-towers:enemy". (A default that
  does not carry it never reaches the engine: the compiler refuses it first.) The
  declaration itself is checked in `tower_backend.rs`.
- **`what_rung_9_added_runs`** (`probes_server.rs`, `lister.pta` in
  `tests/mods/patina-probes`): each list function over four pebbles, a range with no
  turn, with one, and with a wait in each turn, `?.` through a component, an event with
  values heard by the component beside it, `max` and `min`.

**The test that fails on `main`** (the orchestrator's condition): `e2e/manifold/tests/
kept.rs` with the mod `tests/mods/patina-kept`, one world component in rung 8's language
that keeps what a player looked at across `wait 3s` and then removes it; the world is
saved and the server started again inside the wait.

| Compiler | Result |
|---|---|
| rung 9 (`9c6d9c8`) | passes: the thing's handle was `0x100000009` before the restart and `0x100000003` after; the call removed it |
| `main` (`e387496`), the same test and mod laid over it on the laptop | **fails**: the kept handle names nothing in the new session; "patina-kept: task start (line 21) · Watch.watch failed at scripts/watch.pta:22:17: op 0: the target is gone"; the call is cancelled and the thing is not removed. Had that handle named another entity, that one would have been removed |

**The compiler's own tests for the rung.** `patina-syntax/tests/tower_syntax.rs`;
`patina-db/tests/tower_defense.rs` (19: rates, `t1` to `t4` word for word against their
`.expect.json`, lists, closures, another entity's var, settings, the world, events with
values, held calls, the example as written); `tower_backend.rs` (4, run in the
interpreter against a scripted host); `tower_reload.rs` (2); `tower_costs.rs` (2);
`patina-ir/tests/kept_entities.rs` (3), `timers.rs` (3: a timer keeps time; a run that
fails; first lines that fail, one failure a second), and `freeze_lowering.rs` updated.

**Not written:** the instruction-level tests of the emitted wasm for the list
functions and ranges that the spec asked for in the manner of `held_values.rs`. What
stands in for them is the interpreter running each (`tower_backend.rs`), the bytes of
each (`tower_costs.rs`) and each run in the engine (`what_rung_9_added_runs`). The
exact operators are not pinned.

**The range's end** (call 17 of section 9 took the overflow check off a range's own
count): a range that ends at the largest int runs its last turn and ends, in the
interpreter (`tower_backend.rs::a_range_runs`: `i64::MAX - 1 .. i64::MAX` and the two
lowest ints, two passes each, the last value the end itself) and as compiled wasm in
the engine (`what_rung_9_added_runs`: `for i in 9223372036854775806..9223372036854775807`,
two turns).

**The whole suite.** One run of everything on the laptop under the lease, at `55920e4`
on engine `28ea066c3` (`~/patina-logs/rung9-final.log`):

| Check | Result |
|---|---|
| `cargo fmt --all --check` | clean |
| The compiler's tests | 575 passed, none failed (528 at the base) |
| The ladder | holds at 17 / 14 / 21 / 13 |
| Clippy over the compiler's workspace, warnings denied | clean |
| The engine end-to-end suite, at dev | **75 passed, 2 failed** of 77 in 15 test binaries (57 at the base) |
| Rung 8's cost gates at release, pinned | all hold (a call across mods 1,520 fuel against 1,500 with its tenth) |
| The load test at release, pinned | 4 passed |

**The two failures were this rung's, in tests it had not run since its second stage,
and both are fixed:**

- `reload_rules.rs::changed_types_keep_or_reset_as_the_check_says`: the reload check
  said of an entity `var` that had not changed "`kept` was an Entity? and is now an
  Entity?: every copy starts it again at its starting value", at every save. The check
  did not know the engine's entity reference as a kind that is the same from build to
  build. A real defect, a creator would have met it on the second save of any script
  with `var target: Entity?`. Fixed in `crates/patina-db/src/reload.rs`, with a save of
  an unchanged entity var added to `tower_reload.rs`.
- `freeze.rs::a_shipped_build_fails_with_its_lines`: rung 8's test of a run that never
  ends used `while true { spins += 1 }`, which this rung now refuses (`t4`). The test's
  loop is now `while spins >= 0`, which the checker cannot call endless and which runs
  out of fuel as before.

After those two fixes, the words of section 7 and the probe above (`fe85b64`, then
`ffe9d67` for clippy), on engine `2d014265b`: the compiler's tests 575 passed, none
failed; `freeze.rs` 8, `reload_rules.rs` 3, `probes_server.rs` 11, `kept.rs` 1 and
`towers.rs` 14 passed; the load test's 4 passed at release, pinned. **The whole
end-to-end suite was not run again after the fixes**: the orchestrator runs the last
whole verification.

**Clippy over the end-to-end crate** is not part of `patina-verify` and is not clean:
five notes in files this rung did not write (`koth.rs` two, `frost.rs`, `counter.rs`,
`freeze.rs`). This rung's own files there (`towers.rs`, `tower_load.rs`, `kept.rs`,
`probes_server.rs`) are clean with warnings denied.

## 5. In the game

**Not run.** The orchestrator arranges the in-game run.

## 6. Costs: bytes

From `crates/patina-db/tests/tower_costs.rs`: bytes of a shipped mod (a component
without its two names sections), the same small mod with and without each thing.

| Use | First | Second | What I proposed before building | The gate (the orchestrator's, from these figures) |
|---|---|---|---|---|
| `entity.nearby(…).count` | 2,295 | 201 | none | none |
| `first` | 40 | 40 | at most 60 | 60: held |
| `last` | 57 | 57 | at most 60 | 60: held |
| `max_by`, `min_by`, an int key read from the item | 152 | 152 | at most 200 plus the body | 200: held |
| `any` | 114 | 114 | at most 120 plus the body | 120: held |
| `filter`, looped over | 205 | 205 | at most 220 | 220: held |
| `for i in a..b` | 166 | 163 | none | none |
| a function that waits, started (the mod's task system: rung 4's) | 5,262 | 625 | | any first paused call pays it |
| `on every`, in a mod that already waits | 3,716 | 1,914 | 900, then 150 plus the body: over 4 and 12 times | 4,100 and 2,100: held |
| `world.spawn` | 2,046 | 42 | 500, then 120: the first over 4 times | 2,250 and 60: held |
| a call held for a spawned entity, in a mod that already waits | 1,220 | 148 | none | none |

The gates are asserted in `tower_costs.rs`, each with its tenth of slack already in
the figure.

(The list rows are less the 87 bytes of the `if` each stands in.) The example's mod
with the three stand-ins is 61,264 bytes, 49,645 shipped; the stand-ins alone are
14,991.

**Nothing unused costs a byte.** `patina-belt` is 29,858 bytes and 22,392 shipped:
equal to `main`, and asserted equal (`freeze_backend.rs`). `patina-nova` was equal too
(39,850 and 30,550) until the words of section 7 were changed; it is now **39,893 and
30,593, 43 bytes more**, asserted, and uses what they are: it searches the world and
reads a position, and those two calls now say what the engine's `too-large` means
there. Its words are 1,533 bytes against rung 8's gate of 1,400 with its tenth
(1,540): held, by 7. The grapple is 26,088 (core 14,175), 6 bytes more than on `main`,
asserted (`grapple.rs`): it uses what the 6 bytes are, an entity kept across a wait by
its id.

**Where a second timer's 1,914 bytes are:** its function 1,066; the debug section's
lines 180; declarations (the wait, the hidden saved field) 127; the handler that starts
it 124; the part's decode and encode growing by the field 101; the wait's name 90; the
task system's switch, the timer's dispatch, the start-up pass and the entity system
177. A first timer adds the find the start-up pass uses (349), the pass (124), the
seeded point (94) and the sentence a timer says when it has no interval (122).

The timer's function was 2,150 bytes with three waits and is 1,066 with one. What is
left to take is its clean-up written twice (each a task start) and the interval's
check. The engine's declared entity timers (the spec's section 6, item 1) would remove
the function, the start, the pass and the field.

**The known way down: one paused driver for a component's timers** (reasoned, not
built; for the polish list). One function that waits and then switches on which timer
it is: `drive(which, after) { clean-up; loop { wait how_long(which); run(which) } }`. A
paused call for each timer of each entity stays; they all run the one function.

- *What a further timer would then cost:* about **300 bytes plus its body**, from
  1,914. Its interval and an arm in each of the two switches, about 60; its hidden
  saved field, declared and in the part's decode and encode, about 140 (it is still
  needed: it is what says a timer is started); a line in the one handler that starts
  them, about 40; its lines in the debug section, about 60. It no longer pays for the
  function's fixed part (the resume, the frame written and read, the two clean-ups, the
  interval's check: about 900 of the 1,066), its own start handler (124), its own
  dispatch (68), or a wait declared and named (about 200). A first timer costs what it
  does today and about 100 more for the switches.
- *What has to be true of the frame:* it holds `which`, and `which` is the timer's
  name as a number (the same hash of the interval as written that names its var
  today), never its place. Then the frame's layout is the same for every timer, so
  adding or taking out a timer never loses another's paused call; and a timer whose
  interval is rewritten is a `which` no arm has: its call ends at its next run and the
  start-up pass starts the new one, as today.
- *What it changes:* a timer's identity moves from its wait to a value in its frame,
  which nothing else in the compiler does. All of a component's timers become one row
  in the engine's cost ledger, so a creator no longer sees which timer is the dear one.
  And the engine counts failed resumes by function: before the struck-out fix a shared
  function would make defect 3 reach across a component's timers; after it, no matter.
- *It can work.* I would put it at a day and a half with its reload tests.

**Where a first spawn's 2,046 bytes are:** `spawn` 407, the checked submit it shares
with `despawn` 297, what a refused spawn says 201, four imports 166, and the
component's wrapping of those imports.

## 7. Load, measured

`e2e/manifold/tests/tower_load.rs`, at release, the test binary pinned to four cores
(`taskset -c 0-3`), the lease held alone, one test at a time, on engine `5936417bc`
(2026-11-14, 22:37). The towers are `tower_load_bench.pta`: the example's tower cut
short at each step, each a component of its own. The enemies are the mod's goblin with
more health, standing still, every one in reach of every tower unless said.

### One firing, by its steps

Ten towers that all fire every tick, 200 ticks. Fuel and the first time are the task
system's row of the engine's cost ledger, for each run; the second time is what a tick
with the towers takes over the same world without them, for each tower.

| Step | 100 in reach: fuel | µs (ledger) | µs (tick) | 1,000 in reach: fuel | µs (ledger) | µs (tick) |
|---|---|---|---|---|---|---|
| the timer alone | 4,161 | 5.5 | 7.0 | 4,225 | 7.7 | 7.5 |
| + finding, counted | 6,609 | 14.2 | 15.8 | 22,873 | 81.4 | 102.1 |
| + the pick: furthest along its path (`aim: first`) | 16,982 | 25.2 | 27.9 | 125,046 | 190.2 | 235.1 |
| + the pick: the nearest | 6,810 | 14.3 | 16.8 | 23,074 | 80.1 | 99.9 |
| + the pick: the most health (`aim: strongest`) | 57,882 | 64.9 | 67.8 | 534,046 | 634.9 | 731.7 |
| the nearest, `hurt`, and the sound: a whole tower | 7,892 | 16.6 | 20.4 | 24,156 | 83.9 | 108.7 |
| everything in reach hurt (a splash tower) | 90,919 | 67.1 | 70.0 | 865,883 | 685.6 | 786.8 |
| everything in reach, across mods (the belt's crates through `Freezable`) | 227,847 | 259.4 | 281.3 | 2,269,309 | 2,615.8 | 2,776.3 |

With one thing of another mod's in reach the last row is 6,697 fuel and 10.5 µs.

**The split** (each step less the one before it):

| Part | Fuel | Time | Against what I expected |
|---|---|---|---|
| The timer: a due run with an empty body | 4,161 in all for each run by the task system's row, of which the timer's own function is about 1,300 (a whole shooting tower's function is 5,042 of its 7,892) | 5.5 to 7.7 µs | 1,500 to 2,500 fuel: **over**. 5 to 15 µs: held |
| Finding | 2,448 with 100 in reach, 18,648 with 1,000: 18 fuel a thing found | 8.8 µs and 73.7 µs | "about 300, whatever E": **wrong**. The mod's own code walks every row found. Time as expected |
| Picking the furthest along its path | 104 fuel an enemy | 0.11 µs an enemy: 109 µs for 1,000 | as expected: a host call for each enemy |
| Picking the one with the most health | 512 fuel an enemy | 0.5 µs an enemy: 554 µs for 1,000 | 200 fuel: **over**. A read of another entity's part for each enemy |
| Picking the nearest | 200 | nothing measurable | |
| The call and the sound | 1,082 | 2.2 to 3.8 µs | |
| A call onto another entity's component, each of N | 843 | 0.53 to 0.60 µs | rung 8's 643 and 0.82 µs |
| The same call across mods, each of N | 2,234 to 2,268 | 2.5 to 2.6 µs | rung 8's 1,520 and 2.35 µs |
| A turn of a range loop, with `sum += i` in it | 39 (it was 53) | | 20 over its body: 19 over it now. See below |
| A spawn | 1,537 | 3.9 µs | budget 400: **over** |

A whole tower's firing with 100 in reach, taking the nearest: **7,892 fuel** (budget
4,000: over) and **16.6 µs** (budget 40: held).

Every row of the first table, and the mod's fuel a tick in the table below, is now
held in the test to what was measured with a tenth of slack (the times at release
only, with 3 µs more, which is what two runs of the same figure differ by). Run again
on engine `28ea066c3` the fuel was the same to the unit and the times within 4%.

**A range loop's turn, listed.** With `sum += i` in it a turn was 53 fuel. What it
executes: the test of whether there is a pass to make (3); the count copied to `i`
(2); the body, 20 here (a var read, an add with its overflow check, the var written);
whether there is another pass (4); if so the count up by one (6); round again (1); and
the loop's own two instructions. One thing in that was plainly redundant and is gone:
the count's `+ 1` made the overflow check every `+` on an int makes, though it only
runs when the count is below the range's end. Without it a turn is **39, which is 19
over its body** (it was 33 over). What is left that a rewrite could take, and I did
not: the "is there another pass" flag is worked out once and tested twice (it is what
lets a range end at the largest int without overflow).

**Whose the fuel is.** The engine charges a mod fuel for the mod's own instructions
only (and, across mods, the callee's), so all of these are code this compiler emitted;
the engine's side of a crossing shows as time, not fuel.

- *A due timer with an empty body, 4,161:* 1,583 is the timer's own function (the
  ledger's row for it: the interval read from the settings and checked, the wait
  written). The other 2,578 is the task system around every resumed call: the due
  record read, the component's parts decoded from the host's bytes, compared and
  written back, the pause encoded. That part is rung 4's and is paid by every paused
  call; it is the compiler's, shaped by what the engine hands over (bytes to decode at
  every run). Of the 5.4 µs, by reckoning and not by measurement, about a quarter is
  those instructions and the rest the engine's nested run, its reads and its commit.
- *A spawn, 1,537 and 4.0 µs:* all the compiler's instructions: the prefab's key looked
  up (`archetype-id`, a string across), an id reserved, the op written out, then
  checked and submitted as two calls. Four crossings are most of the time. The
  compiler's to trim: remember a prefab's id for the run, and submit without the
  separate check. The engine's: a spawn that takes a key and answers with the id.

### The shipped schedule

Towers at 2 a second, each started at its own seeded point, 400 ticks. A tick is 25,000
µs and a mod has 100 million fuel for it.

| Towers | In reach | Tower | A tick, mean and worst (µs) | The same world without towers | The towers add | The mod's fuel a tick, mean | Most firing on one tick |
|---|---|---|---|---|---|---|---|
| 10 | 100 | the example's (`aim: first`) | 807, 927 | 762, 1,249 | 45 µs, 0.18% of a tick | 8,852 | |
| 10 | 100 | nearest | 807, 924 | 765, 944 | 42 µs | 4,042 | 3 |
| 10 | 1,000 | the example's | 4,887, 5,763 | 4,843, 6,001 | 43 µs | 62,907 | |
| 10 | 1,000 | nearest | 4,867, 5,693 | 4,784, 5,469 | 82 µs | 12,174 | 2 |
| 100 | 100 | the example's | 1,078, 1,425 | 760, 1,013 | 318 µs, 1.27% | 87,653 | |
| 100 | 100 | nearest | 1,041, 1,270 | 763, 936 | 278 µs, 1.11% | 39,548 | 10 (5 on an even spread) |
| 100 | 1,000 | the example's | 6,202, 7,928 | 4,829, 5,460 | **1,374 µs, 5.49%** | 627,690 (0.6% of the tick's fuel) | |
| 100 | 1,000 | nearest | 5,700, 6,854 | 4,931, 9,270 | 769 µs, 3.08% | 120,585 | 11: 11 queries and 11,000 rows, of 64 and 16,384 |
| 100 | 100, and 900 out of reach | the example's | 3,333, 3,766 | 2,956, 3,229 | 376 µs, 1.51% | 87,690 | |
| 100 | 100, and 900 out of reach | nearest | 3,362, 4,836 | 2,959, 3,676 | 402 µs, 1.61% | 39,585 | 11 |

(The example's own tower keeps no count of its runs, so the last column is the bench's
tower that does. The world's own tick with 1,000 standing agents is 4.8 ms before any
script runs.)

Fuel is never what runs out: the heaviest row is 0.6% of a tick's fuel. Time is: a
hundred of the example's towers with a thousand enemies in reach cost 5.5% of a tick,
and four fifths of that is picking, a host call for each enemy.

**The start-up pass** that starts timers is a system of its own, run every tick: 68
fuel and 7 µs a tick, whatever the mod holds.

### Where the limits are

A mod may search a region 64 times a tick and be handed 16,384 things a tick.

`where_the_shipped_schedule_meets_the_limits` puts more and more towers at 2 a second
(the bench's tower that takes the nearest), each started at its seeded point, until a
tick has more firing on it than the engine answers. Measured at release on engine
`28ea066c3`, and the same on `2d014265b`:

| In reach of each | Towers | Most firing on one tick (an even spread) | That tick |
|---|---|---|---|
| 1,000 | 100 | 11 (5) | 11,011 rows |
| 1,000 | 140 | 14 (7) | 14,014 rows |
| 1,000 | 160 | 16 (8) | 16,016 rows: the last count that fits |
| 1,000 | **180** | 17 (9) | **the row limit: the 17th is handed 367 of the 1,000 and no error** |
| 100 | 500 | 33 (25) | 33 queries |
| 100 | 800 | 57 (40) | 57 queries |
| 100 | 900 | 63 (45) | 63 queries: the last count that fits |
| 100 | **1,000** | 64, and a 65th due (50) | **the query limit: a run fails,** "the world was not searched: too much asked this tick, or too wide an area" |

So the shipped schedule reaches the row limit at **180 towers** with a thousand
enemies in reach of each, and the query limit at **1,000 towers** with a hundred. An
even spread would give 320 and 1,280; the seeded spread's fullest tick holds 1.3 to
2.2 times its share.

**What a creator gets when more towers land on one tick than the engine answers.**

- *From engine `2d014265b`* (measured, below): the towers past the query limit miss
  that shot and say so, once with a count: "the world was not searched: too much asked
  this tick, or too wide an area". Up to nine fail on the tick; the rest of what was
  due waits a tick and fires. The ones that failed fire an interval and a tick later,
  and that tick's delay moves them off the full tick: they do not fail again. No
  timer is lost.
- *Past the row limit* it is worse in a quieter way, and unchanged: one tower each
  tick is handed a short list with no error and shoots at the wrong enemy, or thinks
  the field is nearly empty; the towers after it fail ("the entity's position was not
  read: too much asked this tick") and come round again.
- *Before that engine* (`5936417bc`, `28ea066c3`): of the towers that failed on one
  tick, two started again and **the others never fired again** (defect 3).
- *Whether the spread makes it rare.* For the sizes a creator is likely to build, yes:
  a hundred towers never had more than 11 on a tick, a sixth of the query limit, and
  twenty put down together first fired on 16 different ticks. It is a spread of first
  shots, though, not a schedule: which tick is fullest is fixed by which towers there
  are, so a world that meets a limit meets it on the same tick every half second, with
  the same towers past it. A slower tower spreads wider (one a second is 40 ticks to
  spread over), a faster one narrower.

**A tenth of the tick** (2,500 µs), reckoned from the per-tower costs above, which are
linear in the towers: about 180 of the example's towers with 1,000 enemies in reach of
each (13.7 µs a tower a tick), about 325 taking the nearest (7.7 µs), and about 800 with
100 in reach (3.2 µs). With 1,000 in reach the row limit comes first.

### A hundred towers on one tick

A hundred timers made to find on the same tick, then every 20 ticks.

**With 100 enemies in reach of each** (the query limit):

| Tick | What |
|---|---|
| 1 | 64 towers find, all 100 each. 9 runs fail. 27 towers are left due |
| 2 | those 27 find |
| 21, 41, 61 | the 64 |
| 22, 42, 62 | 35: the 27, and eight of the nine |
| 23, 43 | 1: the ninth, whose clean-up ran a tick after the others' |

Measured at release on engine `2d014265b`. A creator is told, once, with a count:
"patina-towers: task start (line 178) · BenchVolley.every 1 / rate#wait failed at
scripts/bench.pta:180:13: the world was not searched: too much asked this tick, or too
wide an area". No tower's timer is lost, and no run fails after the first tick: the
nine that failed have moved to the next tick, which has room.

On the engines before it, **seven of the nine never ran again** (defect 3, section 1):
the engine reruns the task system after a failed resume at most eight times a tick,
each rerun failed at the next tower, and from the third failure of one function on a
tick it dropped the paused call with no last resume, which is where a timer starts its
next call. Nothing a creator saw named those towers. The test pinned that count until
the fix.

**With 1,000 enemies in reach of each** (the row limit): each tick 16 towers are handed
all 1,000, **the 17th is handed 367 and no error** (what was left of 16,384, each tower
having also read where it stands), and the runs after it fail at that read: "the
entity's position was not read: too much asked this tick". Nine fail a tick for three
ticks, then five. On engine `2d014265b` every one of them cleans up and comes round an
interval later, where eight or nine fail again for a few ticks until all have had a
turn: after three volleys no timer is lost and every tower has found at least twice.
(Before the fix 24 towers' timers were dropped for good in the first four ticks.) One
tower is handed a short list on every full tick, and that is unchanged.

**The words.** They were the engine's name for the refusal: "the world was not
searched: the engine refused it (too-large)", which does not say that the mod has
asked too much in one tick. The orchestrator decided they change. The engine uses that
one word for different things at the two calls, so the words differ: where a position
is read it can only mean the tick's rows are spent ("too much asked this tick"); where
the world is searched it means the tick's searches are spent, or its rows, or a radius
over 256 m ("too much asked this tick, or too wide an area"). The two share their
first part as one text. The cost is 43 bytes in a mod that searches and reads a
position (section 6).

### What the numbers say

The owner's table, each as fuel and as time, with what one bulk read or one batch call
would save (the savings are reasoned from the measured find, which hands a thousand
rows across in one crossing for 74 µs; none is measured):

| What | Each, today | A thousand, today | With one crossing for all |
|---|---|---|---|
| Picking by another entity's var (`aim: strongest`) | 512 fuel, 0.55 µs | 511,000 fuel, 550 µs | one bulk read of a number each: about 20 fuel and 0.05 to 0.1 µs each, so 50 to 100 µs: **five to ten times less** |
| Picking by path progress (`aim: first`) | 104 fuel, 0.11 µs | 102,000 fuel, 110 to 116 µs | a bulk read: about 20 fuel each and 30 to 60 µs: **two to three times less** |
| A call onto each, in the mod | 843 fuel, 0.52 to 0.58 µs | 843,000 fuel, 580 µs | the callee's parts read and written in two crossings instead of two for each: perhaps half the time; the fuel is the callee's code and stays |
| A call onto each, across mods | 2,250 fuel, 2.5 to 2.6 µs | 2.27 million fuel, 2,650 µs | `call-each`: one crossing, then the callee's own cost for each (0.6 µs): about 700 µs, **near four times less** |

- **`call-each`.** A thousand things across mods is 2.7 ms, a tenth of a tick, for one
  firing of a splash tower; a hundred is 0.26 ms. The example's towers make one call a
  firing and would not notice.
- **What matters more for towers is picking and finding.** `aim: strongest` over 1,000
  enemies is 550 µs a firing against 2 µs for the call that follows it. A bulk read
  would take the pick to about the cost of the find.
- **Finding is linear in what is found, in fuel as well as time**: 18 fuel a row in the
  mod's own code. A find that could ask for the nearest one, or the best by a key,
  would make a tower's firing independent of the crowd.
- **The seeded start does its work**: a hundred towers put on one tick spread to at
  most 11 on a tick. It is a spread, not a guarantee.

## 8. Ladder

| Rung | Before | After |
|---|---|---|
| 1. parses (tree parser) | 15 of 25 | 17 of 25 |
| 2. checks with no errors | 11 of 25 | 14 of 25 |
| 3. mistakes: expected first error | 17 of 34 | 21 of 34 |
| 4. compiles to a component | 10 of 25 | 13 of 25 |

`docs/ladder.md` is regenerated. Folder 04 passes every rung: its three scripts parse,
check and compile (with the three stand-ins of `tests/mods/patina-towers` beside them,
as the ladder's "stand-ins" section lists), and `t1` to `t4` give their expected first
error, line, token and message word for word. `t1`'s and `t4`'s help differ, as section
9 says, and the ladder marks them. Nothing that passed before fails.

## 9. Calls made

For `docs/decisions.md`, which this rung did not edit. The first four are the
orchestrator's answers, built; the rest are mine.

1. A call that gives nothing, on an entity spawned in this run, is made when the entity
   exists. That only the spawning function's own calls are held is this compiler's
   limit.
2. A mod's own type shadows an engine type's name.
3. `entity.nearby` leaves out the entity itself. On a tie `max_by` and `min_by` keep
   the earlier item.
4. `t4` is an error exactly when nothing in the loop can end it; its help is the true
   negation of the condition with no promise of a recheck. `t1`'s help says "between
   runs".
5. What a paused call and a `var` keep of an entity is its lasting id. An entity that
   is gone is `none` from a `var` and fails at the line from a paused call. On a
   player's machine, which cannot ask for an id, a `var` keeps the handle it was sent.
6. An entity spawned this tick and put in a `var` reads back in that tick as still to
   come; later, if it never came to be, as `none`.
7. A `Player` is kept by their id.
8. A timer's interval must be a time above zero (and below 10⁹ seconds); otherwise the
   run fails with words and the timer looks again each second.
9. After a failed run a timer runs a whole interval later, not at its old place in the
   interval.
10. A timer's clean-up runs even when its call is cancelled before its first lines:
    an exception to rung 4's call E, for timers only.
11. A timer is named by its interval as written (and which one, when two are alike):
    its var and its wait both. A rewritten interval is a new timer.
12. A number over a time is a rate.
13. An optional used as if it were there is P0329 for every optional.
14. A setting that points at a placed thing is its lasting id, as `Zone` is.
15. A stand-in `Health` hurts in the tick it is asked; the engine's damage lands the
    next.
16. `entity.pending` is a member anyone may read.
17. A range's own count goes up without the overflow check every other `+` on an int
    makes: it only goes up when it is below the range's end. (Tested at the largest
    int, section 4.)
18. Where the engine refuses a find or a read as `too-large`, the compiler says what
    that means at that call, in its own words.

## 10. The engine's list

In the order I would take them.

1. **Past the row limit a find is cut short with no error** (16,384 rows a mod a
   tick), and one find is cut at 4,096. A tower is handed 367 of 1,000 enemies.
   Asserted as it is today in `tower_load.rs`.
2. **A tick's limit and a request that is too large are one refusal word**
   (`too-large`): 64 searches spent, 16,384 rows spent, and a radius over 256 m cannot
   be told apart by a mod, so its words must say "or".
3. **A per-tick limit met is a failed run.** A tower past the 64th find of a tick
   could be left due for the next tick instead; today its run fails, is said, and it
   misses that shot.
4. Defects 1, 2 and 3 are fixed (section 1). Left by the fix of 2: a paused call on a
   player's body did not survive a rejoin or a restart; it does from `ee4543477`.
5. (Rows carry the owner from `ee4543477`; `entity.owner` reads it, section 15.)
6. **No entity timer.** A timer is a paused call for each instance, with a start, a
   start-up pass, a hidden saved field, and a nested run for every due timer.
7. **A new entity cannot be told anything in the run that spawns it,** and a spawn
   carries no first values or calls: a held call costs a task and a tick.
8. **A row carries no component and no stat, and `path-progress` is one call for each
   agent:** picking by another entity's value is a host call for each candidate
   (section 7).
9. **One find for each centre.** A hundred towers are a hundred region queries.
10. **A count cannot wake a `wait until`:** the waves' wait is resumed every tick while
    a wave is out.
11. **Each despawn is checked and submitted alone.**
12. **A task cannot be asked whether it is there**, and a dropped one is not handed
    back: the compiler cannot tell a timer's var that names a dropped call from one
    that names a live one.
13. **A script problem that repeats is one problem with a count**, which is right, but
    it means a creator is not told which of a hundred towers failed, or that some are
    gone.
14. Still open from rung 8: one crossing for each thing for each call (`call-each`),
    and the caller's re-read after a call across mods.
15. Read, not observed: `reserve-ids` does not advance the allocator task ids come
    from. No breakage seen in the wave test, which reserves, spawns and starts a task in
    one run.

## 11. Not built

- (`Prefab with X` was here until engine `29b90ac58`: read and checked by the compiler
  and not declared to the engine. It is declared now, in `setting_meta` in
  `crates/patina-manifold/src/decls.rs`, and a mod built by this compiler needs that
  engine or later: on an older one it does not boot.)
- (`entity.owner` was here: it answered `none` until the engine's rows carried an
  entity's owner. Built since, section 15.)
- **Held calls outside the function that spawned the entity** (the language's rule is
  wider than this compiler; its error says what to do).
- **The instruction-level tests** of section 4.
- **`world.count` through the engine's own count:** it is a find, counted.
- **A held call saved between its two ticks:** not arranged in a test.
- What the spec left out, each refused with words: `sort_by`, `map`, indexing, lists
  written out, changed, stored or kept; closures as values; `until`, `down_to`, `step`,
  ranges as values; a timer's body that waits; `on tick`, `on dawn`; rates over anything
  but seconds; a thing in a `var`; synced entity vars; `owner:` on a spawn; `wait until`
  rechecked only on change; the engine's own damage for `Health`; `block` scripts.
- **The in-game run.**

## 12. Against the spec

- **Budgets:** a timer and a first spawn are over what the spec proposed in bytes, and
  inside what the orchestrator then set (section 6); a due timer, a firing, a range
  loop's turn and a spawn are over what the spec proposed in fuel (section 7), where
  each is now held to what was measured.
- **The bench is not a mod of its own.** `tower_load_bench.pta` is written into a copy
  of the towers' mod by the load test; nothing ships it.
- **"One tick"** is not a bench function that calls each tower's `fire()`: a hundred
  timers are made to run on the same tick (they run every tick doing nothing, and are
  then told to find), which is the same thing through the code a creator's tower runs.
- **Health behind a trait in a second mod** is the base stand-ins' `Freezable` offered
  by the belt's crates, not a new `Hurtable`: the same call across mods, with the mods
  rung 8 already has.
- **A failed shot** in `towers.rs` is forced with an enemy that has no `Health`, not
  with the query limit, which is in the load test.
- **`an_enemy_that_arrives_costs_lives`** is not a test of its own: `a_wave_runs`
  counts the lives.
- **The seeded point** uses the entity's handle as well as its lasting id and the
  timer's name. It is asked once, when a timer first starts.
- **A timer's retry** after an interval that could not be read is a second later, as
  the spec said, and also when that happens in a call's first lines, which the spec did
  not foresee.
- The endless-loop rule looks at one function at a time: when the condition reads a
  var and the loop calls a function of the mod, the checker is unsure and says nothing.
- A list's items keep what they carry inside the function that found them and through
  a parameter typed `[Entity with X]`; a function's result type does not carry it.
- The history has `wip` commits from the days the end-to-end tests were found their
  way; they are not squashed.

## 13. Commits

`rung/9-tower-defense` (local; pushed only to the laptop as `lane/rung-9`), on `main`'s
`e387496`: 63 commits, from `c45aed6` (syntax: timers, ranges, closures and rates are read)
to the commit with this report. `git log --oneline main..rung/9-tower-defense` lists
them. The ones a reader of this report will want:

- `c45aed6` to `e4d9543`: syntax and the checker (stages 1 to 3), the example checks
  and its four mistakes are caught
- `a6e5295`, `cd2581b`, `769b12f`: the new code runs in the interpreter; the backend
  (events with values, spawning, the follower): the example compiles
- `a3c223b`, `91cf31d`, `2c1e091`, `269319d`: entities, players and entity vars kept by
  id; a timer's failed run; the start-up pass
- `9c6d9c8`: the test that fails on `main` (`kept.rs`)
- `b4f5cfe`, `dfccb46`, `2cf9ec6`: a timer with no interval says so; a timer is named
  by its interval; a timer is one loop with one wait
- `35d7657`, `202cbe4`, `d1e47fa`: the rest of the engine tests and the probe
- `48cb0f2`, `15be3e5`, `1a93100`: the load test
- `7d8589b`: the flips for the engine that saves paused calls, and `Prefab with X`
  declared
- `fe85b64`: the words at a limit, the reload check's false warning for an entity
  var, rung 8's shipped-build test, the flip for the engine that drops no paused call

## 14. The next rung

**The auction house (`examples/scripts/05-auction-house`).** It is the earliest
example still red (it does not parse: `[id: Listing]` at 18:28). It needs what this
rung left out on purpose, collections that are kept: a map in a `var`, an item by its
key, a list changed; and beside them an item type (`ItemStack`) and values that are
handed over and cannot be used after (`a1` to `a3`, with coins that split into whole
numbers). Before it, two things from this rung are worth an owner's look, because they
change what the next rung builds on: whether timers become the engine's own (every
number in section 6 that is over is the price of a timer being a paused call), and
whether a find may ask for the nearest or the best by a key (section 7).

## 15. After the rung

Follow-ups from the owner's decisions of 2026-11-15, on `follow/owners` from `main` at
`e3aaaaf`, against engine `2d014265b`.

### `owner:` on `world.spawn`

The owner decided that `entity.owner` is the engine's own owner of an entity. Every
entity has one (the world, a player, or a mod), set at its spawn and saved. This first
step needs no new engine: a script can now set it.

`world.spawn(kind, at: place, owner: player)` spawns the entity as that player's own.
Without `owner:` (or with `owner: none`) it is the mod's, as before.

- **The right.** A mod that spawns for anyone but itself needs `entity.others`. A mod
  comes by it as by any permission: it lists it under `[permissions] uses` in its
  `mod.toml`, and whoever installs the mod sees it and approves it (a development
  session approves what the mod lists). The compiler does not read `mod.toml` for this;
  the engine refuses at the call, and the run fails there and is undone with: "op 0:
  the mod lacks the permission `entity.others` (list it in mod.toml's `[permissions]
  uses`)". That is the engine's own sentence and it says what to do.
- **How it is built.** The prelude's `World.spawn` has a third value, `owner: Player? =
  none` (a default of `none` for a value that may be missing is new in the prelude). A
  spawn that names an owner calls a second function, `patina.host.spawn.owned`, whose
  op carries `Some(Owner::Player(id))`; a spawn that names none calls the function it
  always did. So a mod that never writes `owner:` is byte for byte what it was: a first
  spawn is still 2,046 bytes and a second 42, and the nova, the belt and the grapple
  are unchanged.
- **Tested.** `tower_backend.rs::a_spawn_names_its_owner`: which function each form
  calls, and that `owner: none` is no owner written. In the engine,
  `towers.rs::a_tower_built_by_a_player_is_theirs` (a test-only `Builder` in the towers'
  mod): a player uses it, the tower it spawns has that player as its `EntityOwner`; and
  the same mod with `entity.others` taken out of its `mod.toml` builds nothing and is
  told the sentence above. The compiler's tests: 576 passed, none failed.

### `entity.owner`

Against engine `ee4543477`, whose entity rows carry the owner.

`entity.owner` is the player who owns the entity, by the engine's own owner of it; it
is `none` when the world or a mod owns it, and for an entity that is gone. A player
who is away is still the owner: the value is that player, with nowhere connected and
no body to reach, as a player kept across a `wait` is.

- **How it is built.** A read of the entity's row for its owner alone
  (`patina.host.entity.owner`, in `calling.rs`); when the owner is a player, the player
  is found by their id as a kept player is (`patina.task.player_again`). A row is spent
  for each read, against the 16,384 a mod may read in a tick; past it the run fails
  with "the entity's owner was not read: too much asked this tick".
- **Nothing unused costs a byte or a row field.** Only a mod that reads `.owner` has
  either function or asks for the field (`tower_backend.rs::
  an_owner_is_read_only_where_it_is_asked`). The nova, the belt and the grapple are
  unchanged. The example's mod, which does read it, is 62,277 bytes and 50,604 shipped:
  941 more than before, the read and the player's lookup.
- **The bounty pays.** `towers.rs::an_enemy_dies_and_pays` is flipped: the player
  builds the tower through the test's `Builder` (`world.spawn(…, owner: by)`), the tower
  ends a goblin, and the goblin's bounty of 5 is in that player's purse. A second
  tower, put there by the test and so the world's, ends a second goblin and nobody is
  paid: the purse stays at 5.
- **Run on `ee4543477`:** the compiler's tests 577 passed, none failed; `towers.rs` 15,
  `kept.rs` 1 and `probes_server.rs` 11 passed. Not run again: the load test, and the
  whole end-to-end suite.
- That head also keeps a player's body's paused calls across a rejoin and a restart.
  No test of this rung pinned the old behaviour, so nothing flips.

## 16. After the rung: `on every` on the engine's entity timers

On `follow/engine-timers` from `main` at `a19e92f`. Built against engine `be7276d08`
and finished on the engine's final head, `75311fda6` (2026-11-15); every figure here
is from `75311fda6`, at release, the test binary pinned to four cores, the lease held
alone.

**In short.** A timer is the engine's: the mod declares it, one timer system runs the
due ones, and each is answered its interval after its run. A due timer with an empty
body costs **900 fuel** (it was 4,161; the engine's target was 1,800) and a further
timer **258 bytes** (it was 1,914). At one of the tick's limits the timers stop and
the rest run on the next tick: a hundred towers due on one tick fire 64 and then 36,
and nothing fails. An interval that is no time above zero still runs no code, and is
now a warning each second where it was a failed run (below).

### What a timer is now

- **Declared** (`ScriptDecls.entity_timers`, `timer_system`): an id, the component's
  key, a name (`Tower.every 1 / fire_rate`) and its line. The id is the low 32 bits of
  the hash of that name, so a timer is still named by its component and its interval
  as written, and two written alike are `…` and `…#2`. Two names that come to one id
  are a build error.
- **Run from one system** (`patina_timers`, in `crates/patina-manifold/src/timers.rs`),
  which the engine calls only on a tick with a timer of the mod due. It takes the due
  rows, and for each calls that timer's function: load the entity's parts, run the
  code, write back what changed.
- **The interval is read first, once a run.** Sema makes a plain function of the
  handler (`…#run`): the interval, read with the settings and vars in reach, then
  the code if the host says it runs (`check.rs::timer_run`). The host keeps the
  interval in ticks and the system hands it to the engine after the code (`ran`), so
  a run that fails is blamed on its timer. Code that changes its own interval is
  felt at the next run.
- **Gone:** the paused call for each timer of each entity, the hidden saved var that
  held it, the handler that started it, the start-up pass (a system that ran every
  tick), the clean-up that started the next call, and rung 4's exception that ran
  that clean-up for a call cancelled before its first lines. A mod's timers no longer
  bring in the task system: a mod that only has timers has no paused calls at all.

### What a creator sees: `docs/decisions.md` "Timers" against now

| | When a timer was a paused call | Now |
|---|---|---|
| The first run | at a seeded point inside the first interval, worked out in the mod | the same rule, the engine's seed (the entity's lasting id, the component, the timer's id). Twenty towers put on one tick first fire on at least six different ticks of ten (asserted, as before) |
| The interval | read where the timer waited: after each run | read once a run, **before** the code. A setting changed in data takes hold at the next run, as before; code that changes its own interval is felt one run later than it was |
| A run that fails | undone and said; the next run an interval and a tick or two later | undone and said; the next run **exactly an interval later** (the engine's rule) |
| An interval that is no time above zero | no code ran; the run that read it **failed**: a problem in the feed with a count; looked again each second | no code runs (decided 2026-11-15: a rate of zero means never). **No run fails**: a warning with the same words in the feed's log, where the interval is written; answered one second, so it looks again each second |
| A timer's name | its interval as written | the same: the declared id is from it. A rewritten interval is a new timer, which the engine starts |
| A live edit to the code | the same call, new code, its time kept | the same timer (same id), new code, its time kept |
| A save and a restart | the paused call was saved with the entity | the engine saves the timer's time with the entity |
| `wait` in a timer's code | refused (P0806) | the same |

The words for no interval are now: "`every` needs a time above zero between runs, and
this is not one now (is a rate zero?). The timer looks again in a second." They are
said once each time the timer looks. A repeated problem is counted into one line by
the feed, but this is no problem (no run fails), and the feed does not count log
lines: a timer with no interval is a line a second. Counting it needs the engine (a
problem a mod can report without failing its run).

### At one of the tick's limits

**The code can tell the tick's limit from a too-wide area**, so it stops and returns.
Where a position or an owner is read, `too-large` can only be the tick's rows; where
the world is searched it is the tick's searches or rows unless the radius is over
256 m, which the code checks. A distinct word from the engine is not needed for this.

How: a timer whose code can reach a search or a read (worked out over the mod's
functions) runs in a nested run of its own. When the engine refuses with `too-large`
there, the search answers nothing found and a mark is set; when the code ends its
nested run is rolled back, the timer is not answered, and the system returns. That
timer and the ones after it are due on the next tick, and nothing is said. A timer
whose code searches and reads nothing has no nested run.

What stays as it was: a `too-large` in a handler or a function that waits fails its
run with the words of section 7. And a search wider than 256 m fails a timer's run
too.

One thing to know: after the refusal the timer's code runs on to its end with nothing
found, before it is undone. Code that fails on an empty answer fails that run.

### Costs: old against new

**Bytes** of a shipped mod (`tower_costs.rs`):

| | Paused call | Engine timer | New gate (measured and a tenth) |
|---|---|---|---|
| A first timer in a mod that already waits | 3,716 | **1,563** | 1,719 |
| Each further timer | 1,914 | **258** | 284 |
| A first timer in a mod that does not wait | 3,716 and the task system's 5,262 | **1,732** | 1,905 |
| The example's mod, shipped | 50,604 | 48,684 | |

Of the first timer's bytes the functions are 363 (the system 177, the interval 116, the
timer's own 41, the words' 29); the rest is the declaration, the imports and the words. A second timer is its function (41), its arm in the system (22), its
declaration and its code.

**Fuel and time** of one firing (`tower_load.rs`: ten towers firing every tick, by the
timer system's row of the engine's ledger):

| | Paused call: fuel, µs | Engine timer: fuel, µs | Gate |
|---|---|---|---|
| **A due timer with an empty body** | 4,161, 5.5 | **900, 4.0** | 990 fuel; 7.4 µs |
| The same, one tower alone on its tick | not measured | 1,226 | 1,349 |
| + finding, 100 in reach | 6,609, 14.2 | 3,336, 13.0 | 3,670 |
| A whole tower (nearest, `hurt`, the sound), 100 in reach | 7,892, 16.6 | 4,667, 15.0 | 5,134 |
| A whole tower, 1,000 in reach | 24,156, 83.9 | 20,867, 82.5 | 22,954 |
| A splash tower, 100 in reach | 90,919, 67.1 | 87,666, 65.7 | 96,433 |
| A spawn | 5,698, 9.4 | 2,581, 8.2 | 2,839 |
| A range loop of 100 turns | 8,092, 5.0 | 4,916, 3.9 | 5,408 |

Every row is about 3,250 fuel less: what the task system spent around each timer. Of
the 900, 869 is in the timer's own row of the ledger (loading the parts, the code,
writing back, the answer); the rest is its share of the system's one run. Finding
costs what it did (2,436 fuel more than the timer alone; 2,448 before), with the
nested run in it. The time gates are a tenth and 3 µs over, as before; the rest of
the table is in `tower_load.rs::PINNED`, with the old figures beside it.

The engine's target of 1,800 is met with room: 900 on a shared tick, 1,226 alone.
(On `be7276d08`, with the interval read after the code, each row was 4 fuel more.)

Time moves less than fuel: 5.5 to 4.0 µs. A firing's time is the engine's calls, not
the mod's code.

**The shipped schedule** (2 a second, 400 ticks), the mod's fuel a tick in the mean:

| Towers, in reach | The example's tower: before, now | Nearest: before, now |
|---|---|---|
| 10, 100 | 8,852, 7,237 | 4,042, 2,435 |
| 10, 1,000 | 62,907, 61,273 | 12,174, 10,535 |
| 100, 100 | 87,653, 71,462 | 39,548, 23,087 |
| 100, 1,000 | 627,690, 611,462 | 120,585, 104,069 |

A hundred of the example's towers with a thousand enemies in reach add 1,453 µs to a
tick (1,374 before, and 1,352 in the run on `be7276d08`): unchanged within what two
runs differ by, since that is picking. The start-up pass (68 fuel and
7 µs on every tick) is gone: with ten towers the timer system ran on 140 of 400 ticks,
and on a tick with nothing due the mod is not called.

**Where the limits are met** on the shipped schedule: at **240 towers** with 1,000 in
reach (180 before) and **1,100 towers** with 100 (1,000 before). The engine's seed
spreads first runs more evenly than mine did: at most 9 of 100 towers on one tick,
where it was 10 or 11.

**The nova and the belt** are byte for byte what `main` builds against this engine.
Against this engine every mod is 2 bytes more than against the last (the nova 39,895
and 30,595 shipped, the belt 29,860 and 22,394, the grapple 26,090 and its core
14,177): the engine's declarations now end with a mod's timers and their system, and
a mod with none says so in a byte each. `main`'s compiler gives the same bytes on this
engine, so the three asserts are moved by those 2 bytes and no code changed.

### A hundred towers on one tick

A hundred timers made to find on the same tick, then every 20 ticks.

**With 100 enemies in reach of each:**

| Tick | What |
|---|---|
| 1 | 64 towers find, all 100 each |
| 2 | the other 36 |
| 21, 41, 61 | the 64 |
| 22, 42, 62 | the 36 |

No run fails and a creator is told nothing. (Before: nine runs failed on tick 1 with
"too much asked this tick", and came round a tick or an interval late.)

**With 1,000 in reach of each:** 17 towers a tick for five ticks, then 15; a volley
takes six ticks. No run fails. On each full tick 16 towers are handed all 1,000 and
**the 17th is handed 367 and no error**: that is the engine's, unchanged, and still
pinned in the test.

### Tests

- **Rewritten, with the reason in each file:**
  - `crates/patina-ir/tests/timers.rs`: its three tests were of the paused call's
    waits and of the clean-up that started the next call. There is no paused call;
    three tests of the timer's function stand in their place (the interval read
    first and then the code, no code when the host says so, a bad interval asked
    with as read).
  - `crates/patina-db/tests/tower_reload.rs`: the test of the hidden saved var's
    coming and going is now of the declared ids across the same saves; and a test of
    a mod last built with the hidden var in its ledger.
  - `towers.rs::a_timer_with_no_interval_says_so_and_tries_again`: it asserted that
    no shot lands and that the failures are counted as one problem. Now: no shot
    lands, no problem, and a warning each second at the interval's line and column.
  - `towers.rs::a_failed_shot_does_not_stop_a_tower`: failed runs are exactly an
    interval apart (it allowed a tick or two more).
  - `towers.rs`: where a test counted a tower's one paused call, it now counts none.
  - `tower_load.rs`: reads the timer system's row and each timer's own row; the
    hundred towers and the limits tests assert the stop at a limit and no failure.
- **Held as written:** `timers_start_apart_and_keep_time`, `a_towers_timer_after_a_restart`
  (but for the count above), `a_live_edit_reaches_the_next_shot` (likewise), and the
  rest of `towers.rs`. `kept.rs` is untouched.
- **New:** `crates/patina-db/tests/timer_system.rs`, five tests of the timer system
  against a host that plays the engine: a due timer, a starting one, no interval, the
  stop at a limit (and the failure for a search too wide), what is declared.

### A world saved before

A mod built before this must be built again for this engine. Built again, its
component has lost the hidden var, so that part has a new saved version; the reload
check says nothing of the var's going (`tower_reload.rs::
a_mod_last_built_when_a_timer_was_a_paused_call`). In a world saved before, the old
paused calls name a function the mod no longer has, which the engine drops as it drops
any paused call whose code is gone; each timer is new to its entity, so the engine
starts it as it starts a new entity's, with its first run inside the first interval. A
timer's time is not carried over. **Not run end to end:** it needs a world saved by
the old build, and this is what the engine does in the cases that are tested (a
function taken out by a live edit; a timer added by one).

### Run

All on the laptop under the lease.

- On `be7276d08` (with the interval read after the code): the compiler's tests 584
  passed, none failed; the whole end-to-end suite at dev 78 of 78; the load test at
  release 4 of 4.
- On `75311fda6`, after the interval moved before the code: the compiler's tests 583
  passed, none failed (one test fewer in `timers.rs`); `towers.rs` 15 of 15 at dev;
  `tower_load.rs` at release, pinned, the lease alone, 4 of 4, and the pins are from
  that run.
- Not run on `75311fda6`: the whole end-to-end suite and the whole verification
  (`patina-verify`), which are the orchestrator's; clippy over the end-to-end crate
  (it has five notes in files older than rung 9).

### Open

- The row limit still hands one tower a short list with no error (the engine's).
- The warning for no interval is a line a second for each such timer, not one line
  with a count (above).
- The in-game run: not run.
