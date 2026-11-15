# Slice 9: the tower defense

The ninth rung of the ladder: `examples/scripts/04-tower-defense`, three scripts. A
tower on a timer finds what is near, picks one by its `aim`, and hurts it; an enemy
that dies pays a bounty and one that arrives costs lives; the waves spawn enemies down
a road, wait for the field to empty, and go again.

**What is true at the end, in short.**

- **The example compiles and runs** in a headless Manifold server, as written but for
  its asset keys: a tower shoots on its timer, enemies walk the engine's own path
  follower, die, arrive, and the waves run to the end.
- **The bounty does not pay.** The engine does not say who owns an entity, so
  `by.owner` is `none` and the line does nothing. Pinned in a test.
- **A tower's timer does not survive a save and a restart** on the engine this rung
  was built on (`5936417bc`): the engine's save loses the paused calls of anything
  spawned from a prefab. The engine session is fixing it; the test is pinned to today's
  behaviour and flips when the new head arrives (section 1).
- **Three timers of one kind whose runs fail on one tick: the third never runs
  again.** Found by the load test, pinned, with the orchestrator (section 1).
- **Past the engine's row limit a tower is told there are fewer enemies than there
  are, with no error.** Shown and asserted in the load test.
- **Nothing unused costs a byte:** the nova and the belt are byte for byte what `main`
  builds. A timer and a first spawn cost several times the bytes I proposed (section
  6).
- **The in-game run: not run.**

The work is on `rung/9-tower-defense`, cut from `main` at `e387496`, against the engine
at `5936417bc`. All builds, tests and clippy ran on the laptop under the lease; nothing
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
| 1 | A setting declared `Asset { with: [...] }` is checked against the archetype with id 0, not the setting's default: a mod that says `Prefab with Enemy` does not boot (`rung-9-engine-defect-prefab-with.md`) | No | The compiler declares no requirement (section 10). The engine session is fixing it with defect 2 |
| 2 | A save loses the paused calls of an entity spawned from an archetype; the world carrier's are kept (`rung-9-engine-defect-paused-calls-not-saved.md`) | Yes: a placed tower's timer stops at a restart | Pinned in `a_towers_timer_after_a_restart` and `an_entity_kept_is_found_again`. Being fixed on the engine's `patina/saved-entity-state` |
| 3 | Failed resumes are counted by function and the count is cleared only when the tick's task work is applied, so the third paused call of one function to fail on a tick is dropped with no last resume (`rung-9-engine-defect-struck-out-tasks.md`) | Yes, at the limits: of nine towers whose runs failed on one tick, seven never ran again | Pinned in `tower_load.rs`. With the orchestrator |

**What was true at each engine head.**

| Engine head | Timers on placed things across a restart | `Prefab with X` | Failed resumes on one tick |
|---|---|---|---|
| `5936417bc` (every test in this report) | lost, silently | not declared | two clean up, the rest are dropped |
| the head with `patina/saved-entity-state` merged | not yet run here | not yet turned on | unchanged unless fixed there |

When the new head is sent: the two pinned tests flip (the marked lines), `Prefab with X`
is turned on in `decls.rs::setting_meta` with a test of both outcomes, and the
end-to-end suite runs once more. That is not done in this report.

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
| A tower's timer across a save and a restart | `a_towers_timer_after_a_restart` | **lost** on this engine (section 1) |
| A held call across a save between its two ticks | not arranged | |

Nothing new is predicted.

## 4. Rung 9: the done checks

The headless checks are `e2e/manifold/tests/towers.rs` on the test mod
`tests/mods/patina-towers`: the example's three scripts with the mod's own keys, the
base library's `Health`, `Button` and `CoinPurse` standing in as Patina, archetypes for
a goblin, a brute, a tower and a lever, a placed marker and road, and `Waves` as a world
component. All pass on engine `5936417bc`.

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

**The whole suite.** SUITE_PLACEHOLDER

## 5. In the game

**Not run.** The orchestrator arranges the in-game run.

## 6. Costs: bytes

From `crates/patina-db/tests/tower_costs.rs`: bytes of a shipped mod (a component
without its two names sections), the same small mod with and without each thing.

| Use | First | Second | Proposed budget | |
|---|---|---|---|---|
| `entity.nearby(…).count` | 2,295 | 201 | none | the find's glue, once |
| `first` | 40 | 40 | at most 60 | held |
| `last` | 57 | 57 | at most 60 | held |
| `max_by`, `min_by`, an int key read from the item | 152 | 152 | at most 200 plus the body | held |
| `any` | 114 | 114 | at most 120 plus the body | held |
| `filter`, looped over | 205 | 205 | at most 220 | held |
| `for i in a..b` | 213 | 210 | none | |
| a function that waits, started (the mod's task system: rung 4's) | 5,262 | 625 | | any first paused call pays it |
| `on every`, in a mod that already waits | 3,716 | 1,914 | 900, then 150 plus the body | **over, 4 and 12 times** |
| `world.spawn` | 2,046 | 42 | 500, then 120 | **first over, 4 times** |
| a call held for a spawned entity, in a mod that already waits | 1,220 | 148 | none | |

(The list rows are less the 87 bytes of the `if` each stands in.) The example's mod
with the three stand-ins is 61,264 bytes, 49,645 shipped; the stand-ins alone are
14,991.

**Nothing unused costs a byte.** `patina-nova` 39,850 and 30,550 shipped, `patina-belt`
29,858 and 22,392: equal to `main`, and now asserted equal (`freeze_backend.rs`). The
grapple is 26,088 (core 14,175), 6 bytes more than on `main`, asserted too
(`grapple.rs`): it uses what the 6 bytes are, an entity kept across a wait by its id.

**Where a second timer's 1,914 bytes are:** its function 1,066; the debug section's
lines 180; declarations (the wait, the hidden saved field) 127; the handler that starts
it 124; the part's decode and encode growing by the field 101; the wait's name 90; the
task system's switch, the timer's dispatch, the start-up pass and the entity system
177. A first timer adds the find the start-up pass uses (349), the pass (124), the
seeded point (94) and the sentence a timer says when it has no interval (122).

The timer's function was 2,150 bytes with three waits and is 1,066 with one. What is
left to take is its clean-up written twice (each a task start) and the interval's
check; a "start this timer again" function shared by a mod's timers would take about
150 more off each. I do not see 150 bytes a timer while each is a paused call: the
handler that starts it, its dispatch, its declarations and the hidden field are 400
before its function has a line. The engine's declared entity timers (section 10 of the
spec, item 1) would remove the function, the start, the pass and the field.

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
| A turn of a range loop, with `sum += i` in it | 53 | | budget 20 over its body: **over** |
| A spawn | 1,537 | 3.9 µs | budget 400: **over** |

A whole tower's firing with 100 in reach, taking the nearest: **7,892 fuel** (budget
4,000: over) and **16.6 µs** (budget 40: held).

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

LIMITS_PLACEHOLDER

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
| 22, 42, 62 | 29: the 27, and two of the nine |

A creator is told, once, with a count: "patina-towers: task start (line 178) ·
BenchVolley.every 1 / rate#wait failed at scripts/bench.pta:180:13: the world was not
searched: the engine refused it (too-large)".

**Seven of the nine never run again** (defect 3, section 1). The engine reruns the
task system after a failed resume at most eight times a tick, each rerun fails at the
next tower, and from the third failure of one function on a tick it drops the paused
call with no last resume, which is where a timer starts its next call. Nothing a
creator sees names those towers. The test asserts today's count.

**With 1,000 enemies in reach of each** (the row limit): each tick 16 towers are handed
all 1,000, **the 17th is handed 367 and no error** (what was left of 16,384, each tower
having also read where it stands), and the runs after it fail at that read: "the
entity's position was not read: the engine refused it (too-large)". Nine fail a tick
for three ticks, then five: 24 towers' timers are dropped for good in the first four
ticks. The towers that are left settle to 17 a tick, one of them short every time.

**The words are poor.** "(too-large)" is the engine's name for the refusal; it does
not say that the mod has asked too much in one tick, or of what. The two call sites
(`crates/patina-manifold/src/calling.rs`, where a position is read and where the world
is searched) can give their own words for that case, about 40 bytes in every mod that
searches. I did not make the change: it moves the nova off byte equality with `main`
and to within ten bytes of rung 8's gate on its words, and those are the orchestrator's
gates.

### What the numbers say

- **`call-each`.** A splash tower pays 843 fuel and 0.6 µs for each thing in its own
  mod, and 2,250 fuel and 2.6 µs across mods: a thousand things across mods is 2.6 ms,
  a tenth of a tick, for one firing. One crossing for many things would take most of
  that; the towers of the example make one call a firing and would not notice.
- **What matters more for towers is picking and finding.** `aim: strongest` over 1,000
  enemies is 554 µs a firing, and `aim: first` 109 µs, each a host call or a part read
  for every candidate; the call that follows is 2 µs. One read that gives a value for
  many entities at once (progress, or a var of a component, by a list of handles) would
  take the pick to about the cost of the find. Reasoned, not measured: the find itself
  hands 1,000 rows over in 74 µs, so a bulk read of one number each should cost no more.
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

## 10. The engine's list

In the order I would take them.

1. **Past the row limit a find is cut short, then empty, with no error** (16,384 rows a
   mod a tick), and one find is cut at 4,096. A tower is handed 384 of 1,000 enemies, or
   none. Asserted as it is today in `tower_load.rs`.
2. **Defect 3:** paused calls dropped with no clean-up from the third failure of their
   function on a tick.
3. **Defect 2:** a save loses the paused calls of an entity spawned from an archetype.
4. **Defect 1:** `Asset { with }` checked against the wrong bytes.
5. **Rows carry no owner.** `entity.owner` cannot be answered.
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

- **`Prefab with X` is read and checked by the compiler and not declared to the
  engine** (defect 1), so nothing at start-up or in the editor's picker holds a prefab
  to it. The one place that turns it on is `setting_meta` in
  `crates/patina-manifold/src/decls.rs`, where the setting's kind is written as
  `Asset { with: [] }`. There is no build warning; `docs/limits.md` says it.
- **`entity.owner`** answers `none` (the engine's list, 5).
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

- **Budgets:** a timer and a first spawn are over in bytes (section 6); a due timer, a
  firing, a range loop's turn and a spawn are over in fuel (section 7).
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
`e387496`: 60 commits, from `c45aed6` (syntax: timers, ranges, closures and rates are read)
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
