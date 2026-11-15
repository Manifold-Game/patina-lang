# Limits: what a script meets today

What this compiler and this engine do not do yet, where a creator would expect them
to, and what a script meets at the engine's limits. As of rung 9 (the tower defense),
against the engine at `5936417bc`. Each line says what happens, so that nothing here is
a surprise found in play. The slice reports say why; `docs/slice-9-report.md` is the
latest.

## Written and checked, but not held by the engine

- **`let goblin: Prefab with Enemy`.** The compiler reads `with Enemy` and holds the
  setting's default to it. It does not tell the engine, so nothing at start-up and
  nothing in the editor's picker holds a prefab chosen there to carrying `Enemy`. A
  prefab without it is found only when the script uses what it lacks: that run fails,
  and says what the entity does not have. (The engine checks such a requirement against the wrong
  bytes today; the one place that turns it on is `setting_meta` in
  `crates/patina-manifold/src/decls.rs`.)
- **`entity.owner`** is `none` for everything: the engine does not say who owns an
  entity. The tower defense runs, and its bounty line (`by.owner?.CoinPurse?.add(…)`)
  pays nobody.

## Timers (`on every`)

- A timer's code cannot `wait`.
- A timer whose interval is not a time above zero (a rate of zero) does not run. It
  says so once, with a count: "`every` needs a time above zero between runs, and this
  is not one now (is a rate zero?). The timer tries again in a second." It looks again
  every second and goes on when the interval is put right.
- A run that fails is undone and said; the timer runs again a whole interval later
  (and a tick: 21 ticks for a 20-tick timer).
- **On a thing that was placed or spawned from a prefab, a timer does not survive a
  save and a restart** on this engine: the engine's save loses that thing's paused
  calls. A world component's timers and waits are kept. (Fixed on the engine's side; see
  the report for the engine head it lands in.)
- **Three timers of one kind whose runs fail on the same tick: the third, and any
  after it, never run again.** The engine drops their paused calls. Nothing a creator
  sees names them; the failure itself is shown once with a count.
- Any `wait` on a placed thing is cut off the same two ways: by a restart, and as the
  third failure of its function on one tick. Its `defer` does not run then.

## Finding (`entity.nearby`, `world.all`, `world.count`)

Limits are for each mod, each tick:

- **64 searches of a region.** The 65th fails its run: "the world was not searched:
  the engine refused it (too-large)".
- **16,384 things found in all.** Past it a search is handed what is left, then
  nothing, **with no error**: a tower is told there are fewer enemies than there are.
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
- `owner:` on a spawn is not built.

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
