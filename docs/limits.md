# Limits: what a script meets today

What this compiler and this engine do not do yet, where a creator would expect them
to, and what a script meets at the engine's limits. As of rung 9 (the tower defense),
against the engine at `75311fda6` (whose entity timers `on every` runs on). Each line says what happens, so that nothing here is
a surprise found in play. The slice reports say why; `docs/slice-9-report.md` is the
latest.

## Who owns an entity

- **`entity.owner`** is the player who owns the entity, or `none`. An entity the
  world owns (anything placed in the editor, or put there by the engine) and one a mod
  owns (anything a script spawns without `owner:`) have no owner a script can name:
  they give `none`.
- A player who is away is still the owner; their purse and anything else on their
  body cannot be reached until they are back.
- Reading it spends one of the 16,384 things a mod may read in a tick.

(`let goblin: Prefab with Enemy` is held by the engine: a prefab that does not carry
`Enemy` is refused when the setting is changed, and a default that does not is refused
by the compiler.)

## Timers (`on every`)

A timer is the engine's: the engine keeps when each runs next, with the entity.

- A timer's code cannot `wait`.
- **The first run** of a new entity's timer is at a point inside its first interval
  that is the entity's own, so things made on one tick do not all run on one tick.
- **The interval is read once a run, before the timer's code**, so a setting changed
  in data takes hold at the next run. Code that changes its own interval is felt at
  the run after: the run that changes it was already answered the old one.
- **An interval that is not a time above zero** (a rate of zero) means never: the
  timer's code does not run. A warning says "`every` needs a time above zero between
  runs, and this is not one now (is a rate zero?). The timer looks again in a
  second.", where the interval is written. The timer looks again every second, says
  so each time, and goes on when the interval is put right. Nothing fails. (The
  warning is a line in the log each second, not one line with a count as a repeated
  problem is.)
- **A run that fails** is undone and said; the timer runs again a whole interval
  later.
- **A timer is named by its interval as written.** Editing its code while the game
  runs keeps its time. Rewriting the interval (`1 / fire_rate` to `2 / fire_rate`)
  makes it a new timer, which starts as a new entity's does.
- A timer survives a save and a restart and runs on at the tick it was due.
- A problem that repeats is shown once, with a count: a hundred towers that fail the
  same way are one line, and it does not say which.
- A mod may declare 4,096 timers, and its timers that are due on one tick run 4,096
  at most; the rest run on the next.
- **A world saved before timers were the engine's** (a mod built by a compiler
  before this one): the mod must be built again for this engine. Its timers then start
  afresh, as on a new entity, and the paused calls they were are dropped. Not run end
  to end.

## Finding (`entity.nearby`, `world.all`, `world.count`)

Limits are for each mod, each tick:

- **64 searches of a region.** In a handler or a function that waits, the 65th
  fails its run: "the world was not searched: too much asked this tick, or too wide
  an area" (a search may reach 256 m at most, and the engine has one word for both).
- **16,384 things found or read in all.** The search that meets it is handed what is
  left **with no error**: a tower is told there are fewer enemies than there are. What
  is asked after that fails, in a handler: "the entity's position was not read: too
  much asked this tick".
- **In a timer's code neither limit fails anything.** The timer that meets one is
  left as it was, with nothing it did kept, and it and the timers after it run on the
  next tick. Nothing is said. (A search wider than 256 m still fails its run.) So a
  hundred towers that all come due on one tick fire 64 on that tick and 36 on the
  next. What the row limit still does: the one tower that meets it in the middle of a
  search is handed a short list.
- With towers that fire twice a second, each started at its own point in the half
  second, a limit was first met at 240 towers with a thousand enemies in reach of
  each (the rows), and at 1,100 towers with a hundred (the searches).
- One search gives at most 4,096 things, the nearest first; the rest are left out with
  no error.
- A list cannot be kept: not in a `var`, not across a `wait`, not handed to a task.
  Find again after the wait.
- A list is asked `count`, `first`, `last`, `max_by`, `min_by`, `any` and `filter`, and
  looped over. Not built: `sort_by`, `map`, an item by its place, a list written out or
  changed.
- A closure can be written only where one of those takes it, and computes a value and
  nothing else.

## Spawning

- **A new entity exists from the next tick.** A call on it that gives nothing
  (`foe.PathFollower.follow(road)`) is held and made then, when it is written in the
  function that spawned it. Anywhere else, and for anything that needs an answer, the
  run fails: "`foe` was spawned in this run and exists from the next tick."
- A mod may have 512 things of its own making alive, and make 64 in a tick, unless its
  `mod.toml` asks for more (`entity.live.max`, `entity.spawns-per-tick.max`).
- `world.spawn(kind, at: place, owner: player)` makes the new entity that player's
  own; without `owner:` it is the mod's. Spawning for a player needs `entity.others`
  under `[permissions] uses` in the mod's `mod.toml`; without it the run fails at the
  spawn and says so.

## What is kept

- An entity kept across a `wait` or in a `var` (`var target: Entity? = none`) is kept
  by what it is, not by where the session has it: after a save and a restart it is the
  same entity. One that left the world reads `none` from a `var`; a call on one a
  paused call kept fails with "the entity is gone: it left the world while this call
  waited".
- A `Player` kept across a `wait` is found again by who they are; one who left has no
  body to reach.
- Not built: a thing found through a trait kept in a `var`; an entity `var` that is
  `sync`.

## Ranges and loops

- `for i in a..b` counts whole numbers, both ends in. Not built: `until`, `down_to`,
  `step`, a range as a value.
- A `while` that nothing inside it can end is an error when the checker can see that;
  it says nothing when it cannot tell.

## Names

- A mod's own type may take the name of one of the engine's types (`enum Aim`), but
  not of an engine struct, trait, or enum whose cases carry values.

## Settings

- A setting that points at a placed thing (`let lever: Button`) is that thing's lasting
  id; the editor's own picker for it is not used yet.
- Rates are per second only (`2/s`).
