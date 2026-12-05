# Limits: what a script meets today

What this compiler and this engine do not do yet, where a creator would expect them
to, and what a script meets at the engine's limits. As of patina-lang batch T
(2026-11-22: on batch S's `fa65d64`, with D80's e2e, data-text-keys' compiler half and the
creator toolchain built locally), against the engine's slice on bulk-19 (`7dd998da91`:
item behaviour stage 4, D80's rejoin fixes, owner tags) and the base library at `a2b617e`
(base-lib-4's and ladder-on-base's packs; bulk-19 builds them to the same bytes; a component
built before bulk-16 is refused at boot, since bulk-16 changed the declarations in place).
Each line says what happens, so that nothing here is a surprise found in play. The
[language reference](reference/README.md) says what the language is, and its
[error catalogue](reference/errors/README.md) every error a limit below gives; the slice
reports say why, and `docs/slice-17-report.md` is the latest.

## Decided, not built yet

Syntax and features [decisions.md](decisions.md) settles that this compiler does not take.
Each is an error today, with the code it gives.

- **Declarations:** `import` (renaming a dependency's name) and type aliases
  (`type Critter = Entity with Health`). Neither parses (P0101).
- **A `pub` function or constant at the top of a file** (P0419): one is its own mod's.
- **`if mod name { … }`** runs its block when the optional dependency loaded, as the engine
  says for the load (its names exist only inside, P0621). It stands where a statement
  does; a whole handler or component kept only when a mod is there isn't built.
- **`pub var`'s opt-out inside its mod** isn't built: another component of the mod still
  can't change it, only its own component does. (Other mods read a `pub var`: see
  "Mods working together".)
- **Reading another component's var** (`c.Counter.count`, or a needed component's) is
  refused (P0909): call a function of it that gives the value.
- **A component that may be missing** (`player.CoinPurse?.add(1)`) isn't built. A
  handler's filter (`on use(by: Player with CoinPurse)`) or `if let p: Player with
  CoinPurse = who` says the entity carries it, and then `p.CoinPurse.add(1)` is a call.
- **A type on a loop's name** (`for foe: Entity with Health in found`, skipping the rest)
  doesn't parse: narrow inside the loop with `if let`.
- **A narrower type on a mod's own event** (`on health.died(by: Player)` where the event
  gives an `Entity`) is refused (P0503). A type filters the engine's events only.
- **A default on a function's parameter** is a value written out
  (`fn ready_for(user: Entity, in_group: string = "")`): a call that leaves the
  parameter out passes it, in the mod and in a dependent (its surface writes the
  default; base-lib-3). One not written out is P0409, and a struct parameter takes no
  default yet (P0409). An enum case's values may have defaults too.
- **A var starts at a literal**: a number, a quantity, a bool, text, an enum case, `none`,
  `[]` or `[:]`. A struct or a worked-out value is refused (P0409): start it at `none`.
- **Text takes in `{…}`** an int, a float, a time (a span), a distance, a speed, an
  acceleration, a rate, a string, text, an angle (whole degrees), a moment, a time of day
  (`HH:MM`, the same for every reader) or an enum case. A quantity reads as its number,
  written for the reader, and its unit (`12.5 m`, `4 m/s`, `9.8 m/s²`, `2/s`), never
  converted; another unit is the mod's to write (`"{far / 1cm} cm"`). A bool is never
  shown in text (P0328): choose the words. In a `string` a quantity is refused (P0328):
  `round` it, or divide it by its unit first. A setting's text is fixed: `{…}` in a
  setting's value isn't filled in (P0479).
- **A name two dependencies share** is in scope from neither (P0609); naming which one
  (`beltworks.Conveyor`) isn't built.
- **A trait function that `fails`** is offered by a struct, a component or a block type
  (its failure crosses as its error's value, crossmod-1; a block's through its cell
  export's `failed`, trait-remainders).
- **A block's `needs` of a component that hears events, has settings, raises events or
  waits**, or holds an optional, a struct, a map of plain values, an asset or a place,
  or a `sync var` of coins, is refused (P0456): the component a block needs keeps plain
  vars on its cell (blocks-1b), and coins and int-keyed maps of items or coins in the
  engine's item cells on the block (block-cells, B3).
- **A dependency's function that waits** can't be started (P0215): call it where the
  caller may wait, and the caller waits with it.
- **Not in the host's prelude yet** (P0206 "has no function", or P0205 for the name):
  a player's name.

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

- **`on tick`** is a timer of one tick: an entity's code runs on each tick its entity
  is in the world, from the tick after the entity (or the timer) is new. It is given
  nothing, and it counts with the mod's other timers against the 4,096 a tick. A
  block's `on tick` is refused: a block's timers are in seconds.
- **A timer's code that waits** runs as a task its run starts, owned by the
  component, as a handler's does: its first lines run when the task system next
  runs (that tick or the next), not inside the timer's run. While that task waits,
  the timer's runs skip: each is answered its interval and runs no code. The task
  ends however it ends (it returns, it is cancelled, or its run fails and its
  clean-up runs) and the timer's next run starts it again. Its code meets the tick's
  limits as a handler's code does: the run fails, with words. A timer's task kept by
  a hidden var (`task#…`) in the component's state can stay kept, and its timer skip,
  only if the engine drops the task after a failed clean-up at the moment the server
  stops.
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
- **`on start`** runs once for each entity, on its component's first tick (after a
  spawn, an add, or a live edit that adds the component or the handler), and not again
  when a save restores it. An entity saved before its mod had `on start` runs it once
  when it loads. It is a timer of the component's that runs code on its first run
  alone, and it counts against the 4,096 timers as any timer does. A start that fails
  is undone and tried again a second later; a start that waits runs as a task, as a
  timer's code does. It is given nothing (P0506). A block has none (P0475), nor a
  client component. A world component's start (and its timers' first runs) waits until
  the ground around where the world's players arrive is loaded; the engine loads it for
  the start. Ground beyond that is not waited for.
- **A component's `on catch_up(missed: int, away: time)`** runs once when its entity
  comes back after being saved away: a restart (with the world's
  `manifold:offline-credit`, the server-off time counts too, up to its cap), its world
  or space opened again, an entity unloaded and loaded again, a player's body when they
  join again, or an entity waking from dormancy (a creature the AI put down).
  Asleep, `away` is the time asleep. `away` is the play time
  (and credited server-off time) since its save; `missed` the runs of the component's
  one timer in it (P0459 with none or several), which the timer itself does not run
  again. It runs before the entity's timers, as the only run on it that tick, and it
  can't wait (P0885). An entity saved before this compiler has no stamp and hears
  none. It needs `component_catch_ups` from the engine.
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

- **64 searches of a region, and 16,384 things found or read in all.** The search
  or read that passes either is refused, never handed a short list, and the run that
  met it waits for the next tick: nothing it did is kept, it counts no strike, and
  nothing is said. A handler keeps its events for that run; in a timer's code, the
  timer and the ones after it run on the next tick. So a hundred towers that all come
  due on one tick fire as many as the tick has room for, and the rest on the next.
- **One search: 4,096 things, the nearest first, in a region reaching 256 m at
  most.** A search past either fails its line, in a timer too: "the world was not
  searched: more than 4,096 things found, or an area reaching past 256 m". It is never
  cut short, and it would meet the same limit on every tick, so it isn't put off:
  search a smaller area, or for a rarer component.
- With towers that fire twice a second, each started at its own point in the half
  second, a limit was first met at 240 towers with a thousand enemies in reach of
  each (the rows), and at 1,100 towers with a hundred (the searches).
- A list is written out anywhere (`[5, 8, 12]`; `[]` where its type is written) and
  asked `count`, `first`, `last`, `max_by`, `min_by`, `any`, `filter`, `contains`,
  `sort_by` and `map`, and looped over. `xs[i]` is the item at place `i`, counted from
  0, or `none` outside the list. `sort_by` puts the items in the order of a key (a
  number, a quantity, a moment, or a string by its bytes), least first, and items with
  equal keys keep their order; a float that is not a number goes last.
- A list in a `var` (a local or a component's) changes: `xs[i] = v` and `xs[i] += v`
  (a place outside the list fails the run at the line: "the list has no item at that
  place"), `insert(v, at: i)` (`i` from 0 to the count), `remove(at: i)` (the item, or
  `none`) and `add(v)`. Every change but `add` makes the list again, so setting each
  item of a list of n in a loop copies n² items: `map` makes the new list in one pass.
  `add` to a component var's list puts the item in place when nothing was made since
  the list's items; `add` to a local list copies it, as before.
- A component `var` may be a list (`var queue: [Player] = []`, or written out:
  `var steps: [int] = [1, 2]`) of numbers, quantities, moments, bools, enum cases,
  strings, text, players, entities, places, and structs, optionals and lists of those:
  the engine's `List`, saved and synced. A synced list is sent whole when it changes.
  A list var is read whole when a run reads its component, and written whole when the
  run changed it: about 80 of the interpreter's steps an item for a list of 1,000 ints.
  An entity that is gone drops out of a list as a run reads it (so `foes[2]` may name
  another entity after a despawn); the saved list keeps its id until a run writes the
  list. A kept list holds at most 65,536 items: a run that leaves more fails, naming
  the var. A struct's field added with a default starts at it in each item of a list
  saved before. `upgrade(old)` can't read an older list var.
- A list is kept across a `wait` and handed to a task as its items: an entity in it
  that is gone when the call goes on drops out, a player is found again by who they
  are. A paused call keeps at most 16 KiB (the engine's): one whose lists hold more
  fails at the wait, "what this call keeps across the wait takes more than 16 KiB".
  A `for` over a list may `wait` inside it, and goes on over the list as it was when
  it began; over a list of entities or things it may not ("a loop over a list of
  entities can't `wait` inside it": one gone while it waits would move the items
  after it). A map is kept across a `wait` and handed to a task as its entries; a
  `for` over a map may not `wait` inside it ("loop over its keys, `for k in m.keys
  { … m[k] … }`").
- A closure goes where one of those takes it, written there, kept in a `let` (`let
  weak = foe => …`, then `foes.filter(weak)`), or as a function of the component that
  takes one value, by its name (`foes.filter(is_weak)`). It computes a value and
  nothing else, and reads the names it uses when it runs. A kept closure is no value
  of its own: it can't be passed, returned, or kept in a `var`.

## Spawning

- **A new entity exists from the next tick.** A call on it that gives nothing
  (`foe.PathFollower.follow(road)`) is held and made then, in the function that spawned
  it or in a function of the component it was handed to as an `Entity` parameter (through
  any number of such calls), or on an `Entity` `var` it was put in. For anything that
  needs an answer, and for a call on an entity a function gave back, the run fails: a
  host call says "the entity was spawned in this run and exists from the next tick", a
  component's function that the entity has no such component yet.
- A mod may have 512 things of its own making alive, and make 64 in a tick, unless its
  `mod.toml` asks for more (`entity.live.max`, `entity.spawns-per-tick.max`).
- **`with:` gives the new thing its components' first values** (TIER-2 D6; a list,
  the owner's decision 7, 2026-12-04): `world.spawn(kind, at: place, with: Bug(speed:
  2.0))`, or several, `with: [Bug(speed: 2.0), Glow(level: 3)]`. Each component is one
  of the mod's own server components (P0332), given once (P0333), and names its vars,
  each once (P0333), up to its first 64; every other var starts as its component
  declares it, over what the prefab's data gave it, and its settings are the prefab's.
  The engine takes at most 64 parts a spawn, one or more a component: a list past that
  fails the build. The thing still exists from the next tick, as above. An engine
  without `EntityOp::SpawnWith` builds no `with:`, and says so.
- `world.spawn(kind, at: place, owner: player)` makes the new entity that player's
  own; without `owner:` it is the mod's. Spawning for a player needs `entity.others`
  under `[permissions] uses` in the mod's `mod.toml`; without it the run fails at the
  spawn and says so, and the build says so first (P0445).

## Paths (`thing.path`, `path.points`, `follow`, `pause`)

- **A path is a placed thing a setting points at, or an entity that carries one.**
  `let road: Path` is a path a creator placed. `thing.path` is an `Entity` as a
  `Path?`: the path, when the entity carries the engine's `manifold-nav:path`; `none`
  when it carries none or is gone. So a game can make its own path
  (`world.spawn(@game:trace, at: place)`, a prefab whose data gives the component its
  points) and hand it to `follower.follow`, with nobody placing one. Server code only:
  client code is refused it (P0854).
- **Not in the run that spawned it.** A new entity exists from the next tick
  ("Spawning"), and `thing.path` needs an answer: asked of an entity spawned in this
  run, the run fails and says "the entity was spawned in this run and exists from the
  next tick". Keep the entity (an `Entity` `var`) and ask on a later tick; the `Path`
  it gives can be kept too (`var road: Path? = none`).
- `thing.path` says the entity is a path, not that it can be followed. `follow` still
  fails the run when the engine refuses the path: one of fewer than two points, or one
  despawned since it was asked.
- It reads the one entity and searches nothing. An entity that is a path spends one of
  the 16,384 things a mod may read in a tick; one that is none spends nothing.
- **Where a path goes is read: `path.points`.** For a `Path` (a setting's, or
  `thing.path`'s once it is unwrapped), `path.points` is a `[Vec3]`: the path's
  corners as places in the world, in order. Each is a point of the path's data plus
  where the path's entity is, so a path that was moved gives the moved places. A game
  that keeps things off its road reads the corners here, with no second copy of them
  in its script. Server code only: client code is refused it (P0854).
  - Every `path.points` asks the engine again and makes a new list (a path has at
    most 256 points). Keep the list (`let corners = road.points`) when a handler
    uses it more than once. It spends none of the tick's 16,384 things read.
  - A path that was never picked fails the run ("the path isn't set: pick its placed
    thing in the viewport"). So does one the engine says is no path, in its words
    ("reading where a path goes: the engine refused it (other): not-a-path"): the
    entity is gone, or its path has fewer than two points (one `follow` would refuse
    too). `thing.path` says only that the entity carries a path, so a path of one
    point is a `Path` whose `points` fail the run.
  - It needs an engine that publishes `Brain.path_points`. Against one that doesn't,
    a mod that asks for a path's points isn't built ("this engine gives a mod no way
    to a path's points"), and a mod that asks for none builds as before.
- **A follower's speed and pause: `follow(path, speed:)`, `pause()`.** Server code
  only, as `follow` is.
  - `follower.follow(road, speed: 2.5m/s)` walks at that speed (a `speed`: `m/s`,
    `cm/s` or `km/h`), and keeps it until another is given; `follow(road)` keeps the
    speed it has: its prefab's until one is given. The engine holds the speed to the
    body's sprint speed at most and a twentieth of its walking speed at least, and
    a speed that isn't above 0 changes nothing (to stop, `pause`).
  - **Where it starts.** `follow` starts from the point of the path nearest where the
    follower stands, measured across the ground (heights aren't compared). So a thing
    spawned part-way along (where another died) starts there: spawn it at the place
    and `follow` on a later tick (a thing spawned in this run fails the run, as above).
  - **Changing speed part-way is following again.** `follow` of the path it already
    walks, at a new speed, goes on from where it is; it doesn't start over. A tower
    that slows what walks past follows again at a lower speed, and at the old one
    when it has passed.
  - `follower.pause()` stops it where it stands and keeps its place; `follow` of the
    same path goes on from there, at the speed it had unless given another. A
    follower that walks nothing stays as it is. `follow` of a different path starts
    from that path's nearest point.
  - Once it has arrived, `follow` of the same path starts from the end, where it
    stands, and it arrives again at once: there is no "start over from the
    beginning" (the engine has none for a script).
  - Movement is the engine's: a test host shows which calls reach it, with which
    speed, not the walk itself. `pause` needs an engine that publishes
    `Brain.pause_path`: against one that doesn't, a mod that pauses isn't built ("this
    engine gives a mod no way to pause a path follower"), and one that doesn't pause
    builds as before.
- **Still not read or set.** Whether a path is closed isn't read: the engine gives
  the points alone, so a script can't tell a loop from a line. The points aren't set
  or changed from code, and no path is built from code: they come from the prefab's
  data or the editor (the engine keeps `manifold-nav:path` itself out of a mod's
  reach, and `world.spawn` gives a prefab's path as its data wrote it). Waits for the
  engine.

## Damage, healing and effects

- `entity.damage(amount, kind:, by:)`, `entity.heal(amount, by:)` and
  `entity.apply_effect(effect, for:, by:)` are the engine's pipeline. The base
  library's `Health` (base-vitals) is written on them; `Effects` isn't yet (reach-1,
  base-lib-2).
- An effect is applied at level 1; a time is rounded to whole ticks, at least one.
  `entity.remove_effect(effect)` ends every instance of it the entity has, at once
  (reach); nothing reads which effects an entity has.
- `entity.stat(of: @base:max_health)` is the entity's final value of a stat now, after
  its modifiers and effects (a resource stat's current value), a `float?`: `none` when
  the entity has no such stat or is gone. A key the game has no stat of fails the run.
  Server code only (predicted code reads one inside `server { }`); it reads one entity
  at a time, each read a host call (reach). The stats a script names are its mod's and
  its dependencies' `data/stats/` entries, as effects are their `data/effects/`.
- An entity's own hits, heals and death are heard through the `Vitals` host part
  (`needs vitals: Vitals`, then `on vitals.damaged(amount, by, left)`, `healed`, and
  `died(by)`, `by` an `Entity?`), which base's `Health` re-raises as
  `on health.died(by:)`; a plain `on died` is no event (T7). What is left is the hit's
  or heal's own report, or `entity.stat` (above).
- A damage type or an effect the game doesn't have fails the run at the call; so does
  an op the engine's checks refuse (a negative heal, a mod without the permission).

## Adding a component

- `x.add(C)` adds the mod's own component `C` to an entity, a player's body or a
  placed thing's (a team's) entity, with its starting values, and does nothing when
  it has one. It is saved and synced like the entity's other components, and a run
  that fails adds nothing. Another mod's component is refused ("only `Party`'s own mod
  adds it"): only a component's own mod changes it.
- A component with settings is placed by data, where its settings are set: `add`
  refuses it in this compiler. Nothing removes a component (no `remove`).

## What is kept

- An entity kept across a `wait` or in a `var` (`var target: Entity? = none`) is kept
  by what it is, not by where the session has it: after a save and a restart it is the
  same entity. One that left the world reads `none` from a `var`; a call on one a
  paused call kept fails with "the entity is gone: it left the world while this call
  waited".
- A `Player` kept across a `wait` is found again by who they are; one who left has no
  body to reach.
- A component `var` may be optional of any plain type, text, a moment, a player, a
  placed thing, an entity, a place or a record of plain values (`var best: int? =
  none`): the engine's `Option` of its kind, saved and synced. `upgrade(old)` reads an
  older copy's plain vars only: an optional var's is not kept for it ("no earlier
  version of `Keep` saved a var `best`").
- A thing found through a trait may be kept in a `var` (`var kept: Hot? = none`),
  synced or not, and a list of things, a map of things and a struct holding one as
  optional (`t: Hot?`) too: the engine's `Option` of an enum, an
  entity's offer and reference or a block's offer and cell, so it is the same thing
  after a save and a load. One whose entity is gone reads `none` (and drops out of a
  list, and its entry out of a map). A struct with a thing field that isn't optional is
  made and passed in code, not kept in a var (P0407). A struct's field of a trait that a
  struct offers (the mod's or a dependency's) holds any struct offering it, as a data
  record's does; a field of any other trait is a thing. A block's cell that no longer holds the block is found at the call, which
  fails the run at the line. Not built: one whose offering mod is no longer loaded
  still reads as kept, and a call on it fails at the call ("the thing is gone, or no
  longer offers it").
- `with` a trait (`if let e: Entity with Freezable = it`, a handler's parameter `by:
  Entity with Freezable`) asks the engine for the thing on the entity as `e.Freezable?`
  does, once where the `with` stands; `e.Freezable` is that thing. A function's
  parameter can't name a trait in its `with` (P0210): take an `Entity` and ask in the
  body.
- A mod's own function taking a trait that structs offer has a copy for each struct
  type its calls give it (`Board.add#Square`), whose trait calls go straight to that
  struct's functions. A function that waits, a call on another entity and a trait
  value whose struct isn't known where it is passed (a field's) use the function
  itself, which finds the struct by its name and decodes it from its bytes. A function
  with more than one trait parameter has a copy only for a call that gives a struct for
  each.
- A `sync var` that names an entity (or a thing, or a list of them) is sent to
  players' machines, and each reads it as its own entity, `none` when it has none
  (the engine's E1).
- A save whose reload the engine refuses (a change of who a part is sent to, and on
  an engine without `reload_adds_components` or `reload_reapproves_uses` a new
  component or part or a `uses` change: P0970) leaves the game running the code it
  had, and `patina watch` compares the next save with that: the same edit warns
  again, and taking it back says nothing. Two cases still compare with the refused
  build: a game restarted while `watch` keeps running (its saves warn until `watch`
  restarts too), and a one-shot `patina build`, which compares with the folder's
  component.
- Persist versions are per release (D09). `.patina/shapes.txt` holds a row for each
  part's released shapes, and only `patina publish` adds them, once the engine's packer
  has written the archive (a ledger it can't write takes the archive with it). A build
  only reads the file: a part whose shape no release had declares a draft of the next
  version, the same draft through every save of a session, and the engine carries a
  draft's saved copies over by name. So `upgrade(old)` reads the release's shapes, and
  it runs only for copies a release saved: between two saves of one draft, a var it sets
  is carried as any var is, and `P0971` says when that starts it again.
- A missing `.patina/shapes.txt` numbers a development build's drafts from 1, with a
  warning when the folder's component carries a release's versions (a released part, or
  a draft past 1). A mod never published has no ledger, since no build writes one, and
  rebuilding it says nothing. `patina publish` refuses when the folder's component or
  archive carries released versions the file would have held.
- An enum case renamed with `was` (`rain was drizzle`) keeps its saved values, wherever
  a part holds the enum. Only the case's name: its values' fields keep their names (a
  `was` on a case's field is not built), and a case renamed without `was` loses every
  saved value of it, with no warning.
- A struct renamed with `was` gives its old names to `x.names`, for text a script kept
  (`"{x}"`). No saved state holds a trait value (a var can't, P0407), so nothing else
  keeps a struct's name. Data files are read by today's names: an old case or struct
  name in one is an error with a fix, not an alias.
- `upgrade(old)` reads a var that moved to another audience and sets it only when the
  part it moved into was saved before: a component's first synced var adds a part no
  copy saved, and that part's vars start at their starting values (P0971 says so). An
  old enum var whose cases changed is its own type (`Weather as saved`): it is compared
  with `==`, never set into today's enum as a whole. An upgrade reads and sets no enum
  whose cases carry values, and no optional, list or struct.

## Ranges and loops

- `for i in a..b` counts whole numbers, both ends in; `a until b` leaves the end out,
  `a down_to b` counts down, and `… step s` skips (`s` above 0, or the run fails at the
  line). A range is a value a local holds (`let waves = 15..20`), asked `in` (`if wave
  in waves`) and drawn from with `random(in:)` (`random(in: 1s..3s)`). No type is
  written for one, so it is not a parameter, a field or a component's `var`. A range of
  floats or quantities is `a..b` or `a until b`, and `for` counts only ints.
- A `while` that nothing inside it can end is an error when the checker can see that;
  it says nothing when it cannot tell.

## Nesting

- Code may nest 256 levels: each expression, block and `else` branch around a piece of
  code is a level, so `a + b + c` is two. Deeper code is P0102 at the place it goes too
  deep; split it with a `let` or a function.
- The compiler runs on 16 MiB of stack wherever it runs, and the deepest code the
  language allows needs at most a quarter of that in any one stage. A wasm build of the
  compiler must be linked with that stack (`-C link-arg=-zstack-size=16777216`).

## Names

- A mod's own type may take the name of one of the engine's types (`enum Aim`), but
  not of an engine struct, trait, or enum whose cases carry values.

## Settings

- **`on settings_changed`** runs on the component whose settings changed, the tick
  after: tuned in the studio or with the console (`why` is `.edited`), reset
  (`.reset`), a new default from a release or a live code edit reaching a thing nobody
  tuned, or a restored value settled to its rules (`.new_default`), or a setting
  cleared because the placed thing it pointed at was destroyed (`.cleared`). It is
  not told which settings changed: its code reads them. A component with no settings
  can't hear it.

- A setting that points at a placed thing (`let lever: Button`) is that thing's lasting
  id; the editor's own picker for it is not used yet.
- A rate is a number over a time unit glued to it (`2/s`, `30/min`, `5/h`, `1/d`,
  `10/ms`), and a speed a distance over one (`5m/min`); both are kept per second. A
  rate or a time in ticks (`2/t`, `20t`) is refused outside a block's timer: how long
  a tick lasts is the world's. A rate's unit glued to a call (`2/min(a, b)`) is a
  division by the call.
- A `let` list setting (`let liked: [Item] = [...]`) is written in data item by item and
  checked when an edit is saved, but the editor has no control for editing a list in
  place yet (the engine's list).
- An item setting (any asset setting, and a list of them) is kept as its id until a run
  reads it, then turned into its key once for the rest of the run (about 250 fuel an
  item; criterion 4's C05). A run that reads other settings pays nothing for it, but a
  comparison of two items still compares their keys: a creature's score that compares
  a drop's kind with a setting turns both into keys (item values keeping their ids is
  on the later list).
- A range as a setting's type (`0..100 step 5`) is a plain number, a distance, an angle
  or a time; the engine keeps every value inside it [E6]. A brush's option shows its
  step, its unit (`m`, `s`, `°`: an angle's option is in degrees in the editor) and its
  tooltip in Enki's Tool Options (`OPTION_INFO`); a value typed off the slider is read
  inside the range, on the nearest step that is inside.

## Maps

- A map's keys are `int`s, `string`s, `Player`s, entities, enum cases, teams or item
  ids: "a map's keys are ints, strings, players, entities, enum cases, teams or item
  ids in this compiler". A map a server component's var keeps has no item-id keys (an
  item's id lasts the session, P0407). A string key is found by its bytes (`"{quest}/{task}"` made twice is one
  key), a player by their lasting id, an entity and a team by theirs; `player.id` is
  that id as text, for a key that joins it with something else. An entity key whose
  entity is gone drops out when a run reads the map from its var. Floats, quantities,
  bools, text and structs are not keys. A map that holds items or coins has `int` keys (its entries'
  cells are named by the key): "a map that holds items or coins has int keys in this
  compiler".
- A map is a value: kept in a local, passed, given back, in a struct's field, a
  list's item or another map's value, and copying one copies it: two names never
  share one map. A copy costs one store; the first change through either name after
  it makes new rows once. A map that holds items or coins is not a value: it stays in
  its var. A component `var`'s map holds a `string`, a struct with `string`
  fields (`counts: [string: Tally]`, `struct Tally { count: int, kind: string }`; a
  struct nested in that struct may not hold one), a list or a map of what a kept
  list holds (`var by_day: [int: [string: Tally]] = [:]`): saved, synced and read
  whole as the map is, a struct's field added with a default starting at it inside
  them. The engine keeps composites at most 8 deep (a list, an optional and a
  struct count one each, a map two): a var deeper is refused, naming how deep.
- A map is written out with its entries (`[1: "a", 2: "b"]`), or empty, `[:]`, where
  its type is known (a var's type, a parameter's, a field's). A repeated key replaces
  the value and keeps its first place, as `m[key] = value` does. A map of items or coins
  isn't written out: its entries go into its var one at a time. A var's starting value
  is still `[:]`. `==` on a map, or on a struct holding one, is refused.
- Its entries are in the order they were added; setting a key that is there keeps
  its place.
- `m[k]` is `V?`, and `m[k, or: d]` a `V` (`d` worked out only when the key has no
  entry); `m[k] = v` adds or replaces; `m[k, or: d] += v` (and `-=`, `*=`, `/=`)
  works the key out once; `contains(k)`, `remove(k)`, `count`, `keys`, `values`;
  `for k, v in m` goes over the map as it was when the loop began, so taking entries
  out inside the loop changes neither the turns nor what each turn sees. A map is
  changed through a `var` (a local's or a component's): `m[k] += v` without `or:`
  is refused ("`+=` through a key needs a default for a missing key"), and so is a
  change to a map read out of something else ("changes a map kept in a `var`").
- **A run reads a map whole.** A run of the component decodes the map from its part
  when it starts, whatever it touches: about 140 fuel an entry for a map of ints and
  330 for a struct of three fields (at 1,000 entries 144,000 and 327,000 fuel, parts
  of 3.9 KB and 11.8 KB); an auction listing about 680. When it ends it writes the map
  back only if it changed it, and then encodes only the entries from the first one it
  changed: adding an entry encodes that one. A run reading one key of an int map of
  65,536 entries costs 22.5 million fuel, a fifth of a mod's tick budget (100 million
  by default). What a synced map sends is the entries that changed (below).
- Finding a key in a map of fewer than 8 entries looks through them. In a larger one,
  a run's first lookups look through the entries too, until they have looked at twice
  as many as the map holds; then the run makes an index (about two looks through'
  worth), and each lookup after is a probe or two whatever the map's size. So a run
  that reads a key or two pays what looking through costs, and one that reads or sets
  many pays for one index. Taking an entry out drops the index (the entries after it
  move), and the run looks through again by the same rule. The index is the run's
  own: the saved map is its entries, as before. (Before the index, adding a thousand
  entries to an int map of 1,000 cost 28 million fuel, to one of 65,536 1.2 billion;
  the speed benchmark's 100,000 counts into 256 keys went from 490 million fuel to 37
  million, `docs/performance.md`.)
- A call on another entity whose code can reach the map's component writes the map
  back before the call and reads it again after; a call whose code can't (it stays on
  its own entity, or reaches only components the caller holds none of) does neither.
- **The first limit is a run's memory.** The engine sets no limit on a part's size.
  A run holds the part as it came, the map's rows (eight bytes a cell) and the part
  going back, in the 64 MiB a run may have: a map of sixteen-int rows was refused at
  98,000 entries (a 4.9 MB part), and an int map held 65,537 (377 KB) with no
  refusal. A run that looks up many keys also holds the map's index (four bytes a
  slot, four slots an entry, and the smaller ones it outgrew): the auction suite's map
  filled in one run reaches its limit at 94,000 entries with it, 96,000 before
  (2026-11-19, perf-opt-1). A run that needs more fails, and nothing of it happens: "this run needs
  more memory than a run may have: its maps hold too much to read and write in one
  run". A handler's run that fails this way is one of the engine's three strikes
  against the mod ("strike 1 of 3"). Its fuel is the limit to watch long before.
- **A `sync var` map sends only the entries that changed** to those who see it: its
  part is a list of `{ key, value }` rows, which the engine sends row by row (a player
  who starts to see it is sent it whole once). An entry changed or added is that row;
  an entry taken out moves the rows after it up one, and those are sent as changed;
  a change touching more than half the map is sent whole. A part that holds an entity
  in a value (`[int: Entity]`, or a struct with one) is sent whole, as every part with
  an entity in it is: its bytes differ for each player.
- **A map that holds items or coins** keeps each entry's in a cell of the entity's
  own, named after the var and the key (`listings/7`). An entity has 256 cells at
  most, across every component and mod: a put into the 257th fails the run at the
  line, and nothing of it happens (the seller keeps the item; the house is as it
  was): "the entity holds as many cells as it may: each amount it holds, and each map
  entry's item or coins, takes one".
- Putting an entry where one holds items or coins fails the run at the line:
  "`listings[next_id]` already holds a listing: putting another there would lose its
  item." An entry whose cell doesn't hold what it shows (only an engine fault makes
  one) fails a run that takes it out: "`listings[id]` shows an item stack its cell
  doesn't hold: the entry and its cell disagree".

## Item behaviour (`item Name { … }`)

- **Engine:** items run on an engine with item scopes (`features.item_scopes`), which
  delivers each stack's activity to the mod's handler system. An older engine refuses
  a mod with an item that has handlers, in words.
- **Where it runs:** an item's handlers run on the server, one stack at a time, in their
  own runs. An unequip runs before an equip of the same slot, and scrolling the hotbar
  past an item runs both.
- **"This stack":** a stack in an equipment slot is that stack, all of its count. A
  `Carried` item's stacks of one identity are one active entry: its first stack in the
  holder's container order is the one its runs read and write; the rest are spares.
- **Writing:** a run reads its stack's state when it starts and writes back each part
  that changed when it ends. A write is checked at the call (the stack must still be the
  one the run saw) and applied when the run commits; a failed run writes nothing.
- **Size:** each part (`var`s, `sync var`s, `sync(owner) var`s) is at most 1,024 bytes
  saved, and a stack's patch at most 4 KiB with every mod's together; a list or map in
  an item var holds at most 256 entries. A write over either fails the run in the
  engine's words.
- **A var written every tick** re-sends its slot to the container's viewers every tick:
  keep a start time and work the rest out when it is read.
- **Tasks:** a function an item `start`s may wait. Its task belongs to the item: it is
  owned on the holder by the item and its lasting identity, saved with the holder, and
  cancelled when the item stops being active (an unequip, its last stack leaving, the
  holder gone), so its `defer` runs. That cancelled resume's item is gone: its vars read
  their starting values there and nothing it changes is kept. An item's handler doesn't
  wait in its own code (P0882): `start` a function that does. Needs an engine with item
  tasks (`features.item_tasks`).
- **Predicted handlers:** `predicted on press(@…)` and `on release` run for each of the
  presser's active items carrying the item, on the player's machine and on the server.
  Outside `server { }` they read the item's synced vars as the player's machine shows
  them and change them on both machines: the server applies the change at once, and
  the player's machine shows it until the item's container brings it, or takes it back
  when the server's answer differs. A synced var changed inside `server { }` would
  differ between the machines (P0834). A plain `var` is read and changed only inside
  `server { }` (P0832, P0833). Needs `features.item_predicted`, and
  `features.item_predicted_writes` to change a synced var.
- **Traits:** an item offers `pub` traits on its stacks (`features.item_offers`), each
  call one run of the function on one stack inside the caller's run. `item.Trait?.f()`
  calls on the item's own stack only, and only a function that gives nothing and can't
  fail (P0908): another of a holder's stacks can't be named yet.
- **Plain presses:** an item's `on press` / `on release` without `predicted` is server
  code. It runs on the server alone, in the press's own reaction (the same tick, not a
  tick later as a component's does), for the stack the press names, and keeps what it
  changes. It doesn't wait (P0882); a function it `start`s may.
- **Cooldowns:** `item.cooldown_ready(group)` and `item.start_cooldown(group, for:)` are
  a reaction cooldown on the holder's body, keyed `<group>#<the item's identity in this
  session>`: two stacks of one kind and the same data share one, two Unique items never
  do, and they count toward the mod's cooldowns on that body. They aren't saved. A task
  whose item is gone reads its cooldowns as ready and starts none.
- **A cooldown per item (base's `Cooldown`, `per: .item`, O6):** the time is the
  item's, kept on its stack by the engine in server ticks (`manifold:cooldowns`, at most
  32 keys a stack; a start past that is refused, a problem naming the key). It runs down
  wherever the item is and follows it to its next holder; a stack moved onto another
  keeps the longer time, a split gives both halves the same. A give, a quick move or a
  drop on the ground merges only stacks whose times are equal: others go side by side.
  The holder's machine predicts it from the holder's body, under
  `<mod>:<group>#<item.id>`: stacks of one kind and data, sharing an `item.id`, share
  that key while held together, and a start is kept on the first of them. When an item
  reaches a holder, the server gives their body the time left, from their next input
  tick: a press in that same tick is corrected once. A crash rolls the time back to the
  last save, as all of a stack's state. A call that names no `item:` counts as
  `.player`.
- **`item.id` (`ItemId`, O6):** that identity as a value: the same as the item moves
  between slots and players, and on the server and the holder's machine. `==`, a map's
  key and a `pub fn`'s argument to another mod; no number, no text (P0301). It lasts the
  session: a server component's var keeps neither one nor a map by them (P0407), a
  `client component`'s var may. A task whose item is gone reads `item.id` as no item's.
- **`upgrade(old)`** runs once for each part of a stack saved by an older release, when
  the stack loads (a chest's stacks when its chunk loads), with no world, as a
  component's does. Between releases a development build's vars carry over by name and
  never run it.
- **Reloads:** a save that changes an item's vars (or any of the mod's item components)
  while the session runs is refused, naming each changed component; the session keeps
  the code it had until a restart.
- **Client code:** `me.Wand` reads the local player's first active wand and its `sync var`s
  as their machine shows them, a snapshot where it is read (each `me.Wand` reads it
  again). Only `me`'s items, only in client code (P0883); a plain `var` never reaches the
  player's machine (P0884). Needs an engine with `manifold:item/held`.

## Items and coins (one of a kind)

- A reading the engine refuses fails the run at the line, with the engine's reason,
  as an action does: `inventory.count`, `world.players.count`, a player's aim, a
  trace, a player looked up. One soft spot is left: the engine answers `containers-of`
  with no error to give, so `inventory.has` and `count` read a refused one (outside a
  system, on the wrong machine) as holding nothing.

- An item stack, coins, and a struct holding one are in one place at a time. The
  checker holds it: what a body takes is handed on (given, put in a map, merged,
  burned, returned) on every path, or it "would vanish here"; what is given can't be
  used after; `m[k]` and a loop's value over a map are a look, which can be read and
  not handed over. A `fail` holds nothing: the failed run is undone, and what it took
  goes back.
- A parameter of a mod's function that is an item stack or coins always takes what it
  is given: the function must hand it on, on every path. `look` before a parameter's
  type is a word of the host's functions only.
- Nothing is held across a `wait`: a wait ends the run.
- A `unique struct` of plain values is kept in flight and in a map's entry, not in a
  plain `var` (P0407): nothing takes it out of one. `destroy()` spends one; one that
  holds an item stack or coins isn't destroyed (P0727). One isn't passed where a trait
  is wanted (P0729): a trait parameter takes no value to hand on. A struct's own
  function reads what it is given, `self` among it, and hands nothing on (P0720): a
  call of one leaves the value where it was.
- A struct whose fields hold coins or item stacks is kept in flight and in a map's
  entry, not in a plain `var` or a list. In a map, each such field is in a cell of its
  own, named after the var, the key and the field (`sales/7/price`); a struct with one
  keeps it in the entry's cell (`sales/7`).
- `split` of coins the run holds can't fail; asking for more than it holds fails the
  run: "`payment` holds 50 coins and can't give 51." `split` of a var can fail
  (`AmountError`), and must be handled.
- **`Item.name`** is the kind's name in each player's own language (the engine's name
  for the kind, `manifold:name`).
- `give` fails `BagFull` when the bag has no room for the stack, and the stack is
  still the run's. Room is checked at the call, against what the tick's earlier runs
  put in the bag, so `has_room_for` and `give` agree within a tick.
- The auction house's item calls reach only a bag whose layout lets a mod in: an entry
  `(principal: Node("container.access"), allow: [View, Deposit, Withdraw])`, and
  `container.access` in the mod's `[permissions] uses`; taking from a slot needs
  `item.edit` too, which the build checks (P0445; `container.access` depends on the
  bag, and is the engine's alone).
- **Saves.** A var that holds items or coins can't be removed ("`listings` holds
  items: removing it would lose them. Empty it in one release, remove it in the
  next."), and neither can its component: the build is refused (the engine would send
  what they hold to lost-and-found). Nor can it move between `var` and `sync var`, or
  change so that it starts again or no longer holds them: "`listings` holds items:
  moving it to another audience starts every copy of it again empty, which would lose
  them." Renamed with `was`, its cells go with it. A field added to a map's value
  (or to an optional struct var's record) applies live, at its default when the
  struct gives it one, else at its kind's zero (`0`, `false`, the first case). A
  default is a value written out. A part of a value that can't be carried over (a
  case taken out of an enum in it) starts again at its starting value, in that entry
  alone; the entry, its key and what its cells hold stay. A save that changes which fields of a
  map's value hold coins or stacks is refused ("`sales` keeps coins or stacks in
  `sales/<key>/extra`, which this save no longer names: that would lose them."):
  taking a holding field out, or giving a struct that holds one a second, which moves
  its first from the entry's cell to one of its own.

## Calls between mods

- A dependency's `pub component` and its `pub fn`s are named as the mod's own are:
  `p.CoinPurse.deposit(coins)`, with `with CoinPurse` where the entity might lack it.
  The call goes through the host and runs as the dependency's mod, under its
  permissions; what it is handed (an amount too) is its own from then on, and can't be
  used after the call.
- A dependency's function that can fail (`fails`) is called as the mod's own is: its
  failure undoes only that call and crosses as its error's value, which the caller
  handles (`p.CoinPurse.withdraw(2) ?? return`, `match`, `try`). Its error must cross;
  the signature the two mods agree on names it, so a caller built against another error
  is refused at load (crossmod-1, K2h).
- A dependency's function that waits (its surface marks it `// waits`) is called where the
  caller may wait, and the caller waits with it as one task: the callee's body runs in a
  task of its own mod, starting at the next tick, and the caller resumes with what it gave
  back (crossmod-1 W). `start`ed, it is a task of the caller's own (its `Task` the
  caller's to keep and `cancel()`, which cancels the call), and it can be an arm of
  `wait first`, whose losing arm is cancelled with the call (lists-seams S4, S5). Not yet:
  one that fails (a function that waits can't fail anyway).
- A `text` crosses as a `pub fn`'s argument or result: its message (its key and its
  values) as the bytes it is, so a callee that tells it tells the caller's message, read
  from the caller's catalog (`hill.tell("You hold the hill.")`, rung 18 V); and inside a
  struct, an optional, an enum's case, a list or a map, as a `string` would (X4 batch). A
  `pub` trait's function takes and gives one too, alone or inside what its call carries.
  Not yet in an event's values (P0511).
- A string crosses; so do a team or another placed thing (by its lasting id), a `T?` of
  anything that crosses (base-lib-2, K2g), and, in a call to a `pub fn`, a list or a map
  of what crosses (each side builds its own rows; crossmod-1), and a struct, an enum case
  or a `T?` holding assets and players, as an event carries them (`until:
  .released(@game:grapple)`, base-lib-4). In a call to a `pub fn` also: a list or a map of
  entities (or of structs holding them), a list or a map of players, a thing (`t:
  Freezable`) alone, in a list or optional, as the engine's reference to it (an entity's
  or a block cell's, whatever either mod's things' width), and a struct's trait value
  alone or in a list, by its struct's name and bytes (lists-seams S1-S3). The callee calls
  a trait value's functions only for its own structs (a struct it doesn't know fails the
  call in words, as a data value's does). A list or a map of what crosses may be
  missing (`[int]?`, `[Player]?`), and an enum's case may hold one in a struct (a case's
  own value can't be a list), in a call to a `pub fn` both ways (X4 batch). A `pub`
  trait's call and an event's values (a component's own and a trait's) carry the same:
  lists and maps, a thing alone or optional, and a struct's trait value (X4 (b), the
  owner's decision, 2026-12-04). Not in a trait's call or an event: a unique value (an
  amount, an item stack, P0443 and P0511), and in an event a `text` (P0511).
- A loop whose body only calls a trait's function on each thing of a list (`for t in
  things { t.warm(by) }`), with constant or local arguments and no failure, is one
  `calls.call-each` for other mods' things, the mod's own called directly between them, in
  list order (lists-seams S6). In a mod whose things are wide it stays one call a thing.
  A list function over entities (`max_by`, `min_by`, `any`, `filter`, `count`, `sort_by`,
  `map`) whose closure reads only one var of one of the mod's components on its item (and
  constants, locals, the mod's own vars) reads that var for every entity at once, one
  `read-entity-components` for the var's part (lists-seams S7); a closure that does more
  reads an item at a time. Its first use in a mod costs about 750 bytes more than a plain
  one (the part's shared entry and the import), a later use less
  (`specs/s7-measure.md`).
- The events of a `pub` trait a dependency's component offers are heard through `needs`
  (`on belt.thawed`), as its `pub event`s are. A trait's event is also heard from whatever
  offers the trait, in any mod (`on Watched.changed(thing: Watched)`, crossmod-1's E1): a
  component offering the trait raises it with each `emit`, and the handler runs on the
  entity it was raised on, given the thing, then the values the trait declares its event
  carries, in order (`on Powered.power_changed(thing: Powered, state: bool)`; 2026-12-04).
  An offerer raises it with them (`emit power_changed(state)`); one that declares the
  event itself declares the same values (P0511). Until the
  engine widens its host-event mask, it shares the script events' bit (25).
- A contract mod (`kind = "contract"`) holds traits, enums and structs only (P0448). It
  builds no component: its package holds its surface (`interface.pta`), and `patina
  publish` packs it as a mod without code. Its `mod.toml` names no `wasm`, `[runtime]` or
  `[permissions]`, which the engine refuses for a contract. Its published `.mod` carries
  `interface.pta` at its root (the engine's packer, EA1), so a dependent builds against
  the contract's package as against its folder.
- A release's public data keys are graded with its interface: the keys its own data and
  assets declare in its namespace, by kind. A key gone is breaking. A renamed entry keeps
  its old keys with `was: ["<ns>:<old>"]` (the engine's data stage resolves them, with
  `DATA019`), which grades compatible; dropping one before the next major version is
  breaking. An old key is in the mod's own namespace only. Block names in a chunk's
  palette take no alias. Keys listed by hand in `assets.txt` aren't graded, and a release
  recorded before keys were graded compares none.
- A dependency may be given as its published package (`--with pumps.mod`): it is read as
  the folder it was packed from, its surface from the component the package names
  `mod.wasm`. A package that isn't a zip archive, has an entry that leaves it, or passes
  the engine reader's limits (65,536 entries, 256 MiB an entry, 1 GiB in all) is refused
  when the dependent opens. The language server takes a package in
  `initializationOptions.with`. It doesn't yet find a sibling `.mod` on its own, as it
  finds a sibling folder.
- A glue mod's `extend Pump: Watched { … }` offers a trait for a dependency's `pub
  component` (crossmod-1). Its functions reach the component through the host only; the
  trait's events stay the component's to raise; a trait function with a default it doesn't
  write runs the trait's default against the component's surface. Two mods offering one
  trait for one component type: the mod later in load order is refused at load, the
  notice naming both, and the first offer keeps working (the engine's E5, bulk-19).
- `deprecated("…")` marks an item or a member, a struct's field and a trait's function
  among them; a dependent's use is a warning (P0449).
- An `internal fn` is called by every component of its mod and by the engine, and by no
  other mod: a dependent naming it is P0230, and the engine refuses another mod's call on
  every route (declarations v18, `internal_fns`). A trait's function can't be one (P0429).
  On an engine without `internal_fns` it isn't declared, so the engine can't call it
  either (an AI brain naming it, say). Its own mod only, for now: naming other mods it
  admits is past 1.0.
- A component may `needs` a dependency's `pub` component (`needs hinge: Hinge`): its
  runs go only where the entity carries both, `hinge.toggle()` calls the dependency's
  `pub fn` on the same entity through the host, and `on hinge.opened` hears its `pub
  event`. Client code and a block still need only their own mod's components.
- A setting may be typed by a dependency's `pub component` (`let hill: Zone`): it
  points at a placed thing carrying it, whose `pub event`s a handler hears (`on
  start_button.pressed`) and whose `pub fn`s and `pub var`s are called and read on that
  thing (`hill.holds(player)`), as on another entity (base-lib-4, K2d). A component's
  name wins over an engine type's there too: the setting is then a placed thing whose
  members are the component's.
- A dependency's `extend` block's `pub fn`s are on its surface and called as the mod's
  own are (`entity.motion.pull(…)`): through the host, as a free function of the
  dependency, run as it, the receiver first in the call. On a value an entity backs (an
  `Entity`, `Motions`) the receiver is the entity (base-lib-4, K2c; Q8); on a value that
  crosses as a `pub fn`'s argument does (a struct, a place, a number), its bytes, and it
  runs on no entity (`span.width(by: 3)`, X4 batch). A player's `extend`, and one of a
  unique value or of what doesn't cross, can't be called from another mod yet (P0215).
- Predicted code may call a dependency's function on the presser's own body when the
  dependency's build marks it so on its surface (`// predicted`): its code, closed over
  what it calls, does only what both machines answer and asks the press's reaction for
  nothing, or only of its first parameter (`// predicted on its first`: the call must
  give the presser's own body there too). Anything else goes in `server { }` (P0836).
  Whether the engine runs such a call on the presser's machine is engine ask E8
  (base-lib-4, K3).
- `realm.report(player, …)` calls `report` of the realm component that declares it, the
  mod's own or a dependency's `pub fn`, on the realm `player` is in: the call names that
  player first, by a name (P0228). `on realm.happened` hears a dependency's realm
  component's `pub event` (base-lib-4, K7; PROVISIONAL). base-quests' `report` takes a
  `Tag` key (Q11, PROVISIONAL), which the mod that declares it must be a dependency of
  both the reporter and the chapter that counts it.
- A zone is heard only as the engine's trigger volume (`manifold-ai:trigger-volume`):
  `on zone_entered(zone: Archetype?)` and `on zone_left` hear a volume the body came
  into or went out of, named by the volume's archetype, at the engine's 10 Hz, so an
  entry and an exit inside one tenth of a second can both be missed. A volume is a box,
  not base-logic's `Zone` sphere, and a volume of no archetype has no kind for a task
  (base-quests tells nothing for it). Item 657, PROVISIONAL.
- `world.Mail` names a dependency's world component as `world.Waves` names the mod's
  own: its calls go through the host to the world's carrier (base-lib-3).
- A `pub var` of a `pub` component is read by other mods (`v.Vault.visits`, or
  `vault.visits` through `needs`): the mod makes a function that reads it, whether or
  not it reads it itself, and a dependent's read is a call of that function through the
  host, so its layout stays the mod's own. An amount reads as how much it holds. Other
  mods never write it. Inside its own mod, `pub var` doesn't yet let another component
  change it (C3's opt-out): only its component does.
- **A trait a namespaced mod declares** (base-logic's `base::Freezable`, keyed in the
  namespace by K1) is that mod's since bulk-14: one mod declares a key, a second
  declaring it is told and ignored, and a version notice names the declaring mod. A
  trait no loaded mod declares (a data pack's stand-in) is still compared offer by use,
  its notice naming the namespace.
- A dependency's `pub amount` is minted only where its owner grants it (its
  `data/declarations/mint_grants.ron`) and the mod lists `item.mint-granted` under
  `[permissions] uses`; without the node the build is refused (P0472).

## Raises that sum

- `sum` goes on one `int` value of an enum's case (`picked_up(kind: Item, sum amount:
  int)`). A raise whose value's case sums is merged with the tick's equal raises on the
  same entity, and the handler hears their total once; a case without one is raised as
  it is. Only a value the event carries itself sums, not one inside a struct or a list,
  and one event carries at most one value whose cases sum. A block's raise has no summed
  form: it is raised as it is.

## Text for each reader

- **The catalog is the build's.** `locales/en/patina-text.ftl` is written at each build,
  one message for each text the mod writes, with where its words are written:
  - each text literal of the scripts, and each text var's and setting's starting words;
  - each `text` value of the mod's data files: its own kinds' and a dependency's kind's
    it writes (a game's chapter of base's kind is the game's), all the way down, trait
    values among them;
  - the defaults of `text` fields in its `data_kinds.ron`;
  - the text its archetype files (an entry or a patch) write for its components'
    settings and vars, its own and a dependency's.

  A key is the mod's, `<mod id>.text.t` and eight hex digits of a hash of the words, so
  a message moves to a new key when its words change, and its translations with it.
  The same words in a script and in data are one message. A key starts with the mod's
  **id**, also for a mod keyed in a namespace (`base-quests`, not `base`): the id names
  the catalog the engine reads. `mod.toml`'s `default_locale` isn't read: the catalog is
  `en`'s.
- **A translation** is a file of the same keys in `locales/<language>/`, or a
  translation pack. Where it has no key, a player reads the mod's own words.
- **Words in data are keyed by the engine as it loads them,** as their writer's (the mod
  whose file holds them), when that mod's catalog has their key. This compiler reads
  them so behind the engine's features (data-text-keys E1, E2):
  - with `data_words`, a `text` field is `Words` in the schema, and code reads the
    engine's message as it is, at any depth;
  - with `component_words`, a text setting is the engine's message, as a text var is
    (a list of bytes with the role `Text`, so a screen shows it translated), starting at
    its words' message.
- **Shown as written in every language:**
  - on an engine built before those features: a text setting's words, and the `text`
    fields of data files, a quest's title among them. A trait value's `text` field, and
    one two records below the entry's or deeper, holds the words themselves, not a
    message;
  - words no build gathered: a data-kind patch's (`*.update.ron`, not read by this
    compiler), a block definition's `settings`, and the files of a mod with no Patina
    build;
  - words typed in the inspector while the game runs;
  - a `string` put into text.
- **A text var** is kept as the engine's message (a list of bytes to the engine, with the
  role `Text`). The kind changed with this compiler, so a part with a text var takes a
  new persist version; what an older save of it becomes is the engine's migration's.
- **Printed text** (`print(title)`) shows its key and its arguments, language-neutral:
  `game.text.t1a2b3c4d {n: 3}`, a text in it as its own key, words shown as written as
  the words (the engine's `log-text`, screens-text-1 E5). Text over 1,024 bytes shows
  its key alone. On an engine built before `log-text`, its key alone. Words written in
  the call are the log's own.
- **Client code's `draw.text`** draws its words in the mod's own language when they are
  written at the call; a text value from elsewhere draws its key. The engine's world label
  takes words only (asked, E6).

## Strings

A `string` is for keys and ids; `text` is for players, and has none of these.

- **Read as values:**
  - `length`: how many characters;
  - `trimmed`: without white space at either end (Unicode's 25 white-space
    characters: tab to carriage return, space, no-break space and the other spaces);
  - `lowercased` and `uppercased`: **only `A` to `Z` and `a` to `z` change**. `"É"`
    stays `"É"`.
- **Called:**
  - `starts_with(x)` and `ends_with(x)`;
  - `after(x)`: the rest after `x` when the string starts with it, else `none`
    (`if let who = key.after("{quest}/")`);
  - `before(x)`, its mirror: the rest before `x` when the string **ends** with it, else
    `none`. It isn't "before the first `x`": for that, write
    `key.split(by: "/").first`;
  - `contains(x)`;
  - `first(n)` and `last(n)`: the first or last `n` characters. They clamp: `n` past the
    end gives the whole string, and `n` of zero or less gives `""`;
  - `split(by: x)`: a `[string]` of the pieces between each `x`, empty pieces kept
    (`"a,,b"` gives `["a", "", "b"]`, `""` gives `[""]`). An empty `x` gives each
    character on its own, and `[]` for `""`. The list follows the list rules: it can be
    looped over, counted, asked `first`, `last`, `contains` and the closure functions,
    kept in a `let` and returned, but not indexed, kept across a `wait`, handed to a
    task, or kept in a `var`.
- **Indexed:** `s[i]` is a `string?`, the one character at place `i` counted from 0, and
  `none` when `i` is below 0 or past the last (`"Zoë"[2]` is `"ë"`). It is read, never
  set, and walks the string up to `i`.
- **Characters are Unicode scalar values** (`"Zoë".length` is 3, `"😀".length` is 1),
  not bytes and not what a reader sees as one letter: `"é"` written as `e` and a
  combining accent is 2. No count or slice ever cuts a character in half. Searches
  (`contains`, `split`, the prefixes and suffixes) compare the bytes.
- **Nothing here fails a run.** A count clamps, a place outside the string gives
  `none`, and what may not be there is a `?`. Every string a script holds is UTF-8: a request's, the one
  kind that comes from a client's bytes, is checked before its handler runs (see
  Requests). Each operation would still read bytes that aren't UTF-8 without failing.
- **Costs**, in fuel per operation, measured at release
  (`e2e/manifold/tests/probes_server.rs`, `the_cost_of_each_string_operation`, gated at a
  tenth over). Most walk the string, so the cost grows with its length; the inputs here
  are keys of 20 to 30 bytes:
  - `length`: 188 for a 30-byte key, 116 for `"Zoë/€𝄞"`;
  - `starts_with` 179, `after` 179, `ends_with` 212, `before` 212: each grows with the
    prefix or suffix, not the string;
  - `contains`: 518 (`"/seeds"` in a 30-byte key, found at its end);
  - `trimmed`: 279 (two spaces at each end);
  - `first(12)`: 217; `last(5)`: 172;
  - `lowercased` and `uppercased`: 236 for 20 bytes;
  - `split(by: "/")` into three: 1,256; `split(by: "")` of `"Zoë/€𝄞"`: 719.

  The search, the case functions and `length` read eight bytes at a time. A mod's tick
  budget is 100 million by default.
- **Memory.** `trimmed`, `first`, `last`, `before`, `after` and the pieces of `split`
  share the string's bytes. `lowercased` and `uppercased` make a new string, and `split`'s
  list takes 16 bytes a piece, all in the run's 64 MiB.
- Not built: indexing or slicing by position (`s[2]`; a language index base isn't
  decided), `replacing`, `joined(by:)`, a number from a string, Unicode case mapping,
  padding.
- A mod that uses none of these carries none of their code: each is in the module only
  when called.

## Quests

- A dependency's `pub data` kind (`pub data Chapter in "quests/"` on its surface) is
  written in the mod's own `data/` folder and checked against the dependency's surface:
  its `pub` structs, enums and traits, and which of its own `pub` traits each `pub`
  struct offers (K5). A field of the dependency's trait there takes the dependency's
  offering `pub` structs and the mod's own. One of the mod's own structs is read in the
  mod's own schema, so a trait field inside it takes only the mod's structs, and a
  dependency's struct that one holds offers nothing there. A kind whose root struct's
  name the mod's own type took, or that two dependencies share, isn't checked by the
  compiler (the engine checks it at load). `data.all` reads only the mod's own kinds.
- The mod's structs that offer a dependency's trait that a dependency's kind takes are
  in the mod's `data_kinds.ron`, offering `<the kind's namespace>::<Trait>`, and offer
  each of the trait's functions under the struct's offer id (the engine's
  `calls.call-struct`): a free call with no entity, its bytes the struct as data
  encodes it, then the arguments. A `text` field of such a struct reads its words as
  written, as a trait value's does, until the engine keys words in data
  (`data_words`; see Text for each reader).
- A trait field takes structs from either side of a dependency (Q2's "from the mod and
  its dependencies", trait-remainders). The mod's own kind with a field of a dependency's
  trait takes that dependency's offering `pub` structs as well as the mod's own: its
  `data_kinds.ron` names the trait `<the dependency's namespace>::<Trait>`. And the
  library's code calls a dependent's struct its data holds. Either way the engine writes
  a struct not of the kind's schema keyed `<its namespace>::<Name>`, its fields after
  their length (E19, `data_delimited`), and a call through it goes to that struct's mod
  through `calls.call-struct`. Each system of the calling mod declares the trait
  function, so the engine stages what every offer of it reads and writes: a game's
  reward given by base's questbook changes the game's own components. A library offers
  its `pub` structs for its own `pub` trait when its own kinds take that trait. Not
  built:
  - a third mod's struct (one dependency's struct offering another's trait) in the mod's
    own kind: the engine looks in the mod's schema and the trait's mod's (P0614 names
    both);
  - a dependency's struct made in code and called as a trait value: it stays a struct
    the mod doesn't know, and the call fails in words;
  - on an engine without `data_delimited`, a struct keyed by another namespace is still
    one the mod doesn't know.
- A data record's trait value written in a `string` is its struct's name
  (`"{task.kind}"` is `"Collect"`); in text it is refused, since a struct's name is no
  words for players. The questbook keeps each task's count beside that name. A struct
  renamed in code with its old name in its `was` (`struct Gather: QuestTask was
  Collect`) keeps the counts: the questbook knows the old name (`kind.names`) and keeps
  the count under the new one, at the first happening or claim after the data edit that
  writes the new name. Renamed without `was`, it resets them.
- A quest renamed in its chapter keeps its progress only when it lists the ids it had
  (`was: ["first_seeds"]`); the questbook moves it, and who may claim it and who has,
  at the first happening or claim after the edit. A task is the same: renamed with the
  ids it had (`was: ["seeds"]`), its count follows it, in a renamed quest too; without,
  it starts again.
- A `ref` to an old id a record lists in its `was` is still an error, which names the id
  now and offers to write it: the engine resolves a `ref` by today's ids.
- A removed quest's unclaimed rewards are warned about once, in the script log
  (`print.warn`), and are lost. Retire it instead (`retired: true` in its chapter):
  it never opens again, its open state and counts go, and whoever finished it can
  still claim its rewards. A quest that requires a retired one opens only for those
  who finished it.
- Who may claim a quest, and who has, stay each player's own: a party starts with its
  founder's open quests, counts and completions, not their claims. A claim reads the
  party's book, then the player's own (a quest done before they joined), and is made
  once per player: a claim either book records refuses another, and a claim from the
  party's is recorded in their own too, which they keep when they leave.
- A book opens its first quests when its player arrives (`player_joined`, or
  `player_entered_realm` on a realm change), crediting what they hold; a quest counts
  only happenings after it opened. A book that never saw its player arrive (the
  questbook added while they were already here), or a quest a data edit made ready,
  opens at the next happening, which counts for each task its credit gave nothing
  (a kill; a pickup is in the credit already). A quest a completion opens counts from
  the next happening.
- Base's questbook screen (`@base:questbook`) shows a book's open and done quests by
  their ids, not their titles: a screen binds synced state, and a chapter's titles are
  data. Its Claim button shows on every done quest; one already claimed gives nothing.
  A screen about the realm (or the player, the world, the experience) sends its
  buttons' requests to that carrier.
- A realm component hears `player_joined` on the carrier of the realm the player is
  in when the mod's data lists it for a realm's scope
  (`data/scope_components/`); `player_left` stays the world's.
- A mod that reads one kind of data keeps its decoded entries between runs: the first
  run at a revision decodes them, and later runs give the same list without asking the
  engine until a data edit moves the revision (criterion 4's C06). A mod that reads two
  or more kinds decodes each every run. The kept entries take memory for as long as
  the mod is loaded, as much as one run's decode; their trait values are decoded with
  them (each struct's cells beside the entries), so a call through one decodes nothing.

## Waiting (`wait until`, `wait first`)

- `wait until c` is rechecked only when what it reads changes, when `c` reads only
  its component's own vars and settings (and locals, parameters and constants, which
  can't change while it waits). Any other read (a call, the clock, another entity, a
  block, data, an amount or an item stack) makes it checked once a tick, at the tick's
  recheck point, as is a `c` that reads nothing that can change. A var's change is
  its part's: a wait over `hp` also wakes, and looks again, when another var kept
  with `hp` changes. Against an engine without `task_watch_same_tick` every
  `wait until` is checked once a tick.
- `wait until` inside a race (an `until` arm, `at_most:`, or a raced call that waits
  on one) is checked once a tick.
- `wait until c, at_most: 2min` gives `true` if `c` came true and `false` if the time
  ran out first; a tie is `c`'s. `wait <event>, at_most: 2min` gives `none` (`false`
  for an event with no values) when the time runs out. `at_most:` on any other wait is
  refused: race a time arm instead (`wait first { …; 2min => … }`).
- `wait first` races any number of calls that wait, with times and `until`
  conditions. The calls start in written order; one that returns at once wins, and the
  later ones don't start. A call that loses is cancelled where it waits, so its
  `defer`s run. Two calls that return on one tick: the first written wins, and the
  other has run to its end. While a race waits on a call that waits on something
  other than a time, the race is looked at every tick.
- `wait <event>` waits for one of the component's own events (`wait opened`), a needed
  component's (`wait hinge.opened`), a component's on an entity value
  (`wait foe.Health.died`, with `foe: Entity with Health`), or a `PathFollower`
  need's `arrived`. It gives the event's value (one as itself, several as a struct of
  named fields); on an entity value it is optional and gives `none` (`false` for an
  event with no values) when the entity goes away first. An event that came before the
  wait began is not seen.
- An event arm of `wait first` (`door.opened => …`) wins when the event comes; its
  values are not given to the arm: `let x = wait door.opened` reads them.
- Not built: waiting for another mod's component's events, for a placed thing's
  (`wait listing.bought`), or for a host event other than `PathFollower.arrived`. A
  block's code and a brain's task can't wait for an event. Another mod's, another host
  event's and a block's are P0820, and a brain's task's is P0492. A race over a call that
  waits for an event is looked at every tick. An engine without `task_event_waits`
  doesn't build code that waits for one.

## Events

- An event stays on the server unless it is `sync` (everyone who can see the entity)
  or `sync(owner)` (its owner): `sync(viewers)` and a team's are refused. A raise of a
  `sync` event is heard by the server's handlers as any raise is, and sent to those
  players' machines, where client code hears it. It carries numbers, text, enum cases
  and places, at most 4 KiB of them: an entity or a player is refused, since another
  machine knows neither. A failed run sends none. A block's events can't be `sync`.

## Requests

- `on request name(player: Player, …)`: who sent it first, then the values it carries,
  each an `int`, `float`, `bool`, `string` (256 bytes at most) or a case of an enum
  whose cases carry nothing, or one of those with `?`, a `Vec3`, a `BlockPos`, an
  `Entity`, or a record of a kind of data.
- A `Vec3` is sent as its three numbers, each finite: one that isn't (NaN, an
  infinity) drops the request, with the warning below. A `BlockPos` is three whole
  numbers inside 32 bits. An `Entity` is sent as the id this connection's server knows
  it by (`client-ids`), and found again in the sender's view on arrival: one the sender
  no longer sees, or that is gone, lets the request go without a word, as that is a
  race and not a broken client. Client code holding an entity the server did not send
  (a client-only one) sends nothing. An `Entity with Health` is let go the same way
  when the entity lacks `Health`. None of the three may be `?` or have a default, and a
  screen sends none of them [D1].
- A record is sent as its id, found in its kind's entries: a root's id is its entry's
  key, a record directly in an entry `<entry key>/<id>` (`game:harvest/first_seeds`).
  A record type found in no kind, deeper than that, or in two places is not carried.
- A value may have a default (`choice: int? = none`, `times: int = 1`), and the
  sender may leave it out, with every one after it: client code's bytes end there,
  a screen's list does. Every value after one with a default has one. A record has
  none.
- A request whose values are not the handler's (a wrong kind, too few, too many), or
  whose record is not found, is dropped, and the mod's log says so in a warning at the
  handler: "A request to this handler was dropped: its values are not the handler's
  (the client is out of date, broken or altered)." Every mod with a request carries the
  warning (about 180 bytes).
- A request with a `string` whose bytes aren't UTF-8 is refused before its handler
  runs, and the mod's log says so in a warning at the handler: "A `rename` request to
  `Namer` was refused: a string in it is not UTF-8 (the client is broken or altered)."
  The check costs the first request with a `string` 735 bytes (the check 365, the
  warning's import and words the rest). The engine passes a request's
  values on unread, and such a string would fail the run once it reached the host (a
  `print`, a part, a host call). A mod whose requests carry no `string` carries no
  check.
- A player may send each request 5 times a second; one sent from too far from the
  entity is refused by the engine.
- Client code sends a request with `requests.send(AuctionHouse.buy, listing: 3, on:
  house)`: the request written out (one of the mod's own components'; P0862 to P0864),
  its values by the handler's names, and `on:` the entity it is about, the client
  component's own when left out. A record is not sent from client code (P0865); a
  string past 256 bytes sends nothing. The engine refuses one sent more than 16 times a
  frame, or about an entity this machine doesn't have, and the server drops one from
  out of its use range or past 5 a second; a refused request is silent (requests give
  nothing back). Server code calling `requests.send` is P0860.

## Screens

- A screen is a `.ui.ron` file under `assets/ui/screens/`, named `@<mod>:<file name>`:
  the mod's own or a dependency's (the engine's rule; screens have no `pub`). The
  screen opened is written out (P0870): what it is about is read from its document's
  `subject:`. A screen about an entity takes it `on:` (P0866); any other refuses `on:`
  (P0867). A screen about a team opens on the team, `team.open_screen(@…)` (P0868);
  one about a block opens from that block's own code, `on: block` (P0869; see
  "Blocks").
- **A countdown on a screen** ("ends in 3 h") is `Until("…")` on a `sync var` holding
  a `Moment` (or a `Moment?`): the argument shows the time left until it, redrawn
  every frame from the player's machine's clock, with no message from the server, and
  `0:00` once it has passed ("ago" isn't built). A machine whose clock is wrong shows
  the countdown off by as much. Anything else is refused (P0605). A bound `Moment` by
  itself still shows its date and time. In text a `time` is a span written for each
  reader, fixed when it is sent: `player.tell("Full again in {left}")`.
- **Rows over a list** (TIER-2 D8): a `sync var` list of structs (`sync(owner) var
  offers: [Offer] = []`) is a screen's `ForEach` source, a row per item, each row
  reading the struct's fields by their names (`o.name`, `o.cost`) and a button asking
  with the row's own value (`args: [Bind("o.kind")]`). The list is sent whole when it
  changes; a var starts at `[]`, so fill it in `on start` or later. A number reaches the
  screen as a float.
- **A screen's conditions compare numbers** (TIER-2 D7, the engine's): `Lt`, `Le`, `Gt`
  and `Ge` beside `Eq` and `Ne`, a binding on the left and a literal or a binding on
  the right: `enabled_when: Some(Ge(left: "me/game:wallet.charge", right:
  Bind("o.cost")))`. Only two numbers are ordered; anything else, or a side with no
  value, is false.
- `player.open_screen(@s, on:)` opens when the run succeeds, not if it fails; the
  engine checks it at the call (the screen, the player connected, the permission it
  `requires`, the subject) and a refusal fails the run in its words. At most 8 open
  for a player and 4 opened a tick. `team.open_screen` and `world.open_screen` open it
  for each player there and say nothing of one that is refused. `close_screen` gives
  nothing back; `has_screen_open` is a read.
- In client code, `me.open_screen(@s, on:)` and `me.close_screen(@s)` open and close
  on this machine at once: never a team's screen, and the server hears no close of
  it. `me.has_screen_open(@s)` asks this machine (the engine's `is-open-local`):
  whether it has the screen open now, one the server opened for its player or one
  client code opened here. A server's open reaches the machine a moment after the run
  that opened it, so for that moment it is not open here yet.
- `on screen_closed(player: Player, screen: Screen)` is heard by the mod's components
  on what the screen was about: the entity or the team's entity (found by its lasting
  id), the world's carrier for a screen the mod knows is about the world, else the
  player's body (a screen about them, the realm or the experience: those two are
  heard there too, PROVISIONAL). A handler runs whichever mod opened the screen. A
  block's screen is heard by the block (below).
- **Rename** (the language server's): a component, a component's var, setting or
  function, from a script, from a screen's binding or from a brain file's
  `Script("…")`. It follows into the mod's own scripts, its screens' bound paths (and a
  block's `subject: Block(with: …)`) and its brain files' and state trees' `Script("…")`
  names (a bare name the new name would make two components' is written with its
  component), and adds `was <old>` to a renamed var or setting. It doesn't follow into other mods,
  a data file's `Script("world.…")` or component key, or a name written with escapes in
  its string; a renamed component's saved values start again (the engine keeps them by
  its name). Events, locals and other types can't be renamed yet: the editor is told
  so.

## Client code (rung 14)

- A `client component` runs on every native client that sees its entity, never on the
  server. It hears `on frame` (with `dt` or without), the `sync` events of what it
  needs (below) and this machine's own presses (below), and nothing else: no `on start`
  or `on stop`. A mod's client components run in one frame system, in source order.
- It hears `on press(@a)` and `on release(@a)` for the key this machine's player
  pressed, Local actions and Simulation ones alike, once per input tick, on the player's
  own body only, from the engine's action states (`action_states`, `action_catalog`;
  items-screens-1's E2). They run in a client tick system of their own, in source
  order, with the body's frames opened as an `on frame`'s are: they can't draw (a press
  comes once) and set a var `on frame` draws. They are given nothing: a release's
  `held` is P0517, and `predicted` is P0516. Two presses of one key in one tick are
  heard as one.
- `me.input.held(@a)` (a key held this tick, an axis off its rest) and
  `me.input.value(@a)` (an axis's value) read this machine's own action states, as
  they stood at the last input tick; another player's or entity's input reads nothing
  held. Each read finds the action by its key in the catalog (a reload that adds an
  action renumbers them), so it costs a walk of the session's action keys.
- It reads its settings, the `sync` and `sync(owner)` vars and the settings of what it
  `needs`, its `entity`, `dt` and `me`. A run loads only the parts its body reads, and
  writes back its own vars only when its body changes one (criterion 4's C07): an
  entity walked with an empty `on frame` costs its needs' check and the call. A need's
  server-only var is refused (P0856). Server code, other entities' code, `emit`,
  `start`, `wait`, amounts and adding a component are refused (P0854).
- A need's settings part goes to every machine that sees the entity when any client
  code of the mod reads one of its settings, and stays the server's otherwise (D2).
  Server code still reads another component's settings only through its functions
  (P0213).
- It reads the `sync` and `sync(owner)` vars and the settings of a component of the
  mod's own on another entity (`tower.Part.reach`), and on its world's, realm's and
  experience's carriers (`world.Board.wave`) (D3). Each read asks the engine for the
  part as this machine holds it (`component-reads`) and decodes it into a fresh frame:
  a read costs a call and a decode, every time, with nothing kept between reads. A
  carrier is found by the engine's `manifold:scope-carrier` marker, a walk of the
  carriers this machine holds (three) each time `world`, `realm` or `experience` is
  read. A part this machine doesn't hold ends the entity's run quietly, as `me` does
  before a body. Not yet: another mod's component (P0909), another world's carrier
  (`crypt.Waves`), and writing to any of them (client code asks with a request). The
  component's settings part goes to clients when any client code reads its settings.
- `entity.position` (of its own entity or one it holds) is where the entity is drawn
  this frame: its model's root, as the engine's `model-pose.frame-of` answers it on a
  client (D2). An entity with no model, or out of view, has no drawn place: the read
  ends that entity's run quietly, as `me` does before a body. Not yet: the place of a
  model-less entity, which needs a client read of the engine's interpolated transform.
- A need's `sync(owner)` var is read on the machine that has it (the owner's rule,
  2026-11-24). The engine sends a component's `--owner` part to the client
  controlling the entity (a team's own entity: to its members) and to no other, so a
  machine has the part or does not, and the run's load of it notes which. On a
  machine without it (another player's entity, one no client controls, the player's
  own before the part has come) the read ends that entity's frame, or that handler,
  as `me` does before there is one: what the run drew is dropped, its vars stay as
  they were, nothing is logged, and the other entities run. It is the read that
  ends the run: code that leaves first (`if entity != me { return }`) runs whole on
  every machine, and pays nothing for the read it doesn't reach. Each read costs a
  call that looks at the part's record; the part itself is asked of the entity once
  a run, with the other parts the body reads, whether the read is reached or not.
  Only a need's `sync` part is looked for before a run, so a run starts on an
  entity whose needed component has owner's vars alone whether or not the entity
  carries it. `sync(viewers)` is refused where it is declared (P0406), so there is
  no such var to read; P0855, which refused these reads, is no longer given and
  stays reserved.
- It calls its own component's functions, and a function that only computes: a
  struct's, or one added to a type with `extend`, of the mod's own, whose code reads
  nothing but its parameters and `self`, gives back a value and does nothing else, and
  calls only functions that do the same. The server calls the same function, so one
  rule answers the server's check and the player's preview. This is narrower than the
  "computes only" a brain's score is held to, which may read the world and its
  component's vars. What is not computing, each P0854 at the call with the first such
  thing in the function named: a component's var or setting (read through an entity it
  was handed too), `entity`, any host member but a `BlockPos`'s parts and neighbours,
  the six directions and a `Hit`'s `point` and `distance`, `world.all`, `data`,
  `random`, `print`, `emit`, `start`, `wait`, amounts, a block's property, `if mod`,
  whether an entity has a component, a `Player` turned to its body, a `server { }`
  block, a call through a trait, and a call of a function that does any of these. A
  needed component's function is refused whatever it does, and so is another mod's
  (a surface doesn't say what a function reads).
- A shared function that can fault (an `int` sum, `%`, a list's item) is in the mod
  twice: client code calls a copy whose fault ends that entity's frame, as a fault in
  the frame's own code does, and the server's still fails its run. One that can't
  fault is one function, called by both.
- It hears a `sync` event of a component it needs (`on hero.leveled_up(level: int)`)
  on each machine the event reaches, the frame after it arrives, with the entity's
  frames as `on frame` has them. Such a handler can't draw (an event comes once):
  it sets a var that `on frame` draws. Every mod's synced events reach a machine's
  handler system and its key picks its own: a mod with many pays a little for each
  other mod's.
- It draws `draw.rope`, `draw.line`, `draw.ring`, `draw.box(at:, size:)` (a box's
  edges, centred on `at`, `size` across each axis, its sign not read, square to the
  world's axes) and `draw.marker(at:, size:)` (a small three-way cross: three lines
  through `at`, one along each axis, each `size` long in all, 0.25 m when none, its
  sign not read), each in `colour:` (a `Colour`: `.brass`, the rope's and the default,
  a named one or `.rgb(r, g: …, b: …, alpha: …)`, each part held to 0..255), `width:`
  screen pixels (2 when none, held to 0.5..64) and hidden behind the world unless
  `on_top: true`; and `draw.text(words, at:, colour:, size:, on_top:)`, one label of
  `text` (white, `.body` by default). Named colours are fixed sRGB, not the player's
  theme. A box isn't turned or filled, though the engine's can be, and its `at` is a
  place, never a socket the engine follows; so is a marker's. `draw.marker` is
  Patina's three lines, not the engine's marker, which draws an icon image, not a
  colour (Patina names no icon). A ring's negative radius is drawn as its length; a
  ring whose normal has no length is left out. At most 2,048 shapes and 65,536 line
  points a frame for a mod, of them 128 labels: a line is 2 points, a rope 17, a ring
  33, a box 24, a marker three lines (3 shapes, 6 points, all three or none), a label
  none. A shape that would pass either most is left out, never the whole frame, and
  so is a shape with a value that isn't finite and words past 256 bytes. A frame
  that draws words takes a buffer of about 600 KB the first time.
- `entity.socket(@base:hand_r)` written as a `draw.` call's end is the socket the
  engine finds when it draws; used as a value it is the pose drawn this frame. A model
  without the socket gives its root; a model not posed yet (the first frames after
  a join) draws nothing there until it is. The key's name part is the model's socket
  name, checked against the catalog's `socket` entries and the sockets of the mod's
  dependencies' models (`assets/**/*.model.ron`; base-lib-3).
- `me` is the player at this machine. Before its body spawns there is none, and
  reading `me` ends that entity's frame. On a client an entity's id is this machine's
  handle (its lasting id isn't sent), so ids compare only on one machine.
- A client component's `var`s are each machine's own, kept on the entity there and
  gone when it leaves view; they are never synced or saved (a `sync var` is P0857). A
  HUD layer or a screen on that machine binds them with a subject
  (`Bind("me/game:scope.zooms")`; the engine's E1, `hud_client_parts`). A var a press
  or a `sync` event sets shows in that frame; one `on frame` sets shows the next frame
  (the hosts draw the HUD before they walk the frame systems).
- A fault in one entity's `on frame` is a problem in that machine's script log with
  its line; that entity's shapes and var changes for the frame are dropped, and the
  others draw.
- `entity.play_cue(@sound, at:)` in client code plays on this machine only (volume
  and pitch 1); `entity.play_particles(@fx, at:, facing:, scale:)` plays a particle
  effect from the mod's `assets/particles/*.spawner.ron` (by its `id:`; one elsewhere is
  listed in `assets.txt`); `camera.shake(strength:, for:, rate:, at:, within:)` shakes
  this player's camera (up to 10deg and 10 s; 15 Hz and 16 m when none), scaled by
  their own setting. At most 32 cues a frame for a mod; a refused cue or shake is
  silent. A `play_cue` in a function client code shares with the server would be the
  server's sound, so it is not computing and the call is P0854: only a client
  component's own functions play here. Each is P0860 in server code.
  `random` checks in client code but is not tested there. In a browser, see below.
- In a client component, `play_cue` and `play_particles` give the `Cue` they played,
  which `cue.stop()` stops; a refused one is `none` (the engine's id 0). Only a client
  component's var keeps a cue (P0407 in a server component's), each machine its own,
  and a kept cue is the machine's: after a reload or a rejoin it is an id that may name
  nothing, which `stop` passes over. Server code's `play_cue` gives nothing (P0303 if
  kept), and stopping a cue there is P0860. A cue's sound ending on its own leaves the
  var as it was: client code can't ask whether a cue still plays.
- `camera` is this machine's camera this frame: its `position`, `forward`, `up`,
  `fov` and `mode` (a `CameraMode`: `.first_person`, `.spectator`, `.top_down`,
  `.third_person`, `.third_person_front`; tier 1). Its aspect, viewport size and the mod
  controlling it aren't read. Before the camera exists there is none, and reading `camera` ends that
  entity's frame, as `me` does.
- `crosshair.block` and `crosshair.place` are what this machine's player aims at with
  the crosshair (the engine's `manifold:cursor_target_view`, reach): the block breaking
  acts on and the cell in front of its face, where placing puts a block. They are cast
  from the eye along the view within the world's reach, as breaking is; an entity nearer
  along the view, nothing in reach, or no camera yet makes both `none`, and the run
  goes on. Client code's; server code is refused them (P0859), and asks with a request.
- `pointer` is this machine's pointer this client tick (the engine's
  `manifold:pointer_view`; tier 1). `pointer.free` is whether the cursor is free, not
  grabbed for looking around, and `pointer.over_view` whether it is over the game's view,
  not a menu or a panel. `pointer.origin` and `pointer.direction` are the ray through the
  cursor (through the screen's centre while it is grabbed); the direction is one long,
  and zero before there is a camera. `pointer.block` is the block under the ray and
  `pointer.face` the way the face the ray met faces, out of the block: both `none` when
  the ray meets no block within the engine's 256 blocks, which is further than a player
  reaches. `pointer.on_ground(at: height)` is where the ray crosses the level plane at
  that height, `none` when the ray is level, points away from the plane or has no
  direction; the compiled code works it out from the ray, so it sees no blocks, and its
  place is as exact as the ray's `f32`s. The pointer's buttons, wheel and modifiers and
  the cursor's place on the screen aren't read (a click is an action's `on press`), nor
  the kind of the block under it; the entity under it is `pointer.entity(within:)`,
  below. Before the pointer exists
  there is none, and reading `pointer` ends that entity's run there, as `me` does. An
  engine from before the pointer view was published builds every mod that doesn't read
  `pointer`; one that does is refused at the build (P0990).
- `camera.trace(toward:, within:, hits: .anything)` and `pointer.entity(within:)` are
  the engine's client ray (`world-overlay.raycast`, `Client.trace`; tier 1).
  `camera.trace` casts from `camera.position` along `toward`, which the compiled code
  makes one long (a zero one casts nothing and is `none`); `pointer.entity` along
  `pointer.origin` and `pointer.direction`. `within` is held to 0..4,096 m, the engine's
  longest ray. The ray meets the first block within it and, unless `hits` is `.blocks`,
  the entities this machine shows (by their posed hit boxes where it animates them, a
  remote player's body box otherwise): the nearer wins. A block always stops it: with
  `.entities`, a block nearer than any entity gives `none`, and `pointer.entity` is
  `none` when a block is nearer. This machine's own body is never hit: the engine tests
  remote players' boxes and the entities it animates from the server's state, and the
  local body is neither. The engine casts from an `f32` place, so far from the world's
  origin the start is as exact as that. The `Hit` is a server trace's: its `point` (the
  start plus the direction times the distance, worked out here), its `distance`, and
  its `entity` by this machine's handle, which is what `entity` and `me` are in client
  code (`hit.entity == entity`); the engine's durable id for it is not read. A hit has
  no block or normal here: a server's has both since P5, but reading either in client
  code is P0854 (`pointer.block` and `pointer.face` are the pointer's). Overlay nodes are not asked for. Each call asks the engine at once: it
  sets no limit a frame or a mod, and a ray costs the blocks it walks and the entities
  this machine shows. Server code is refused both (P0859); an engine without
  `client_raycast` builds no mod that casts one.
- `camera.set_mode(m)`, `camera.move_to(place, yaw:, pitch:, fov:, over:)` and
  `camera.set_fly_speed(speed)` are the engine's `request-camera-mode`,
  `request-camera-pose` and `set-spectator-speed` (tier 1). The engine takes them only
  from the mod whose exclusive input context holds the input, or from any mod when none
  does. `set_mode` asks for `.first_person` (giving the camera back), `.spectator` or
  `.top_down`; a third-person mode is the player's to pick and is refused by the
  compiled code before the engine is asked. `move_to`'s `yaw` and `pitch` may each be
  left out, and the camera keeps its own: the compiled code works it out from the
  frame's `camera.forward` (an `atan2` of its own, to the last bits of the engine's
  `f32`), and ends the handler as a read of `camera` does when there is no camera.
  Looking straight up or down, the yaw it keeps is 0deg. Yaw 0deg looks north (-z), positive turns
  left (90deg is west); pitch positive looks up. They are passed as the engine's `f32`
  radians, unheld (the engine clamps the pitch). `fov` is held to 10deg..150deg (none
  keeps the player's), `over` to 0..10 s (0, the default, jumps), and the fly speed to
  at most 1,000 m/s (a speed not above 0 is the engine's to refuse). Top-down takes
  only the place. A refusal (`not-controller`; `first-person`, a pose while the camera
  follows the body; `invalid` with the engine's word for the value) is a problem in
  this machine's script log with its line and the engine's reason, and that frame or
  handler ends there as at a fault. The fly speed is a call, not an assignment: the
  prelude has no host member code assigns to. Drags of the camera
  (`set-camera-bindings`) aren't reached. P0859 in server code; an engine without
  `camera_control` builds no mod that moves the camera.
- `me.input.enter(@ctx)`, `me.input.leave(@ctx)` and `me.input.in(@ctx)` are the
  engine's `input.push-context`, `pop-context` and `context-active` of the context's key
  (tier 1). A context is an `InputContext` asset: its key must be an `id` of the mod's
  (or a dependency's) `data/declarations/contexts.ron`, P0601 otherwise. A context the mod
  declares is the mod's own to push. What a context is (whether it is exclusive, its
  cursor) is its data's, and which actions it holds is each action's (its entry in
  `actions.ron` names its contexts): code can't make one, set its cursor or replace the
  game's base context. They act on this
  machine's input whichever entity's `input` they are called on: write `me.input`.
  `enter` takes hold from the next frame, so `in` right after it is still false. A
  refused `enter` (`unknown-context`: no mod declares it; `not-owner`: another mod's;
  `wrong-band`: a base context) is a problem in this machine's script log with its
  line, the context's key and the engine's name for the reason, and that handler or
  frame ends there as at a fault: what it drew is dropped and its vars stay as they
  were. `leave` of a context that isn't on, or is another mod's, does nothing and says
  nothing. The engine's input events (a context suspended or resumed, the device
  changed) aren't heard: a change of device is heard from the device view instead
  (`on device_changed`, below). Each is P0860 in server code, and an engine without them
  (`input_contexts`) builds no mod that uses them.
- `me.rumble(low:, high:, for:)` is the engine's `input.play-haptic` of a `rumble`: each
  motor's strength held to 0..1, the time held to 65.535 s (a `u16` of milliseconds);
  none at or under zero. No host plays one yet (the engine answers false everywhere),
  so it does nothing today; the answer isn't read. The triggers' rumble isn't reached.
  P0860 in server code.
- `me.would_use` is the engine's `input.use-target` (tier 1), a `Use?`: what the
  crosshair would use now, as this machine predicts it (one of an entity's usable
  volumes). `use.prompt` is a `string`, the volume's prompt exactly as the game's data
  wrote it (a catalog key or words; the engine doesn't say which), so it is shown as
  written, never translated; `use.action` is the `Action` that uses it, by the key the
  engine gives (`use.action == @game:use`); `use.needs_hold` is whether its hold ticks
  are above 0 (a press uses it otherwise): the ticks aren't given as a `time`, since
  client code can't read the tick rate (`world-time.tick-rate` is the server's); and
  `use.hold` is a hold's progress from 0 to 1 while one is under way, else none. The
  volume's index among its entity's volumes isn't read. It is none with nothing to use.
  The server decides the use; this is for a HUD. Each read is one call to the engine:
  read it once a frame and keep it. P0860 in server code; an engine without
  `use_target` builds no mod that reads it.
- `me.device` is the engine's `manifold:input_device_view` (tier 1): the `Device` prompts
  show (`.keyboard_and_mouse`, `.gamepad`, `.touch`), and `me.gamepad` the `Gamepad?` of
  the connected pad (`.xbox`, `.playstation`, `.switch_pro`, `.joycon_pair`, `.joycon`,
  `.gamecube`, `.steam_controller`, `.steam_deck`, `.other`), none while none is. The
  view is refreshed once a frame; before its first refresh there is none, and reading
  either ends that frame or handler, as reading `camera` does. A number past these
  cases (a newer engine's) reads as `.keyboard_and_mouse` and as `.other`. The view's
  menu mode (pointer or focus) and its bindings' generation aren't read.
- `on device_changed(to: Device)` in a client component is heard once on the frame the
  device differs from the frame before, never on the first frame the view is seen, nor
  while there is none; a change of pad alone (`me.gamepad`) isn't one. It runs in the
  frame system, before that frame's `on frame`, on each entity that carries the
  component, and can't draw (it sets a var `on frame` draws). It doesn't run on a frame
  after a reload: the device seen before is the module's and starts over. P0852 in a
  server component.
- What client code points at goes to the server as it is: a request carries a
  `BlockPos`, a `Vec3` and an `Entity` (D1, under Requests).

- **A notice** (`me.notify(text, level: .warn)`, TIER-2 A3) goes in the status bar of
  this machine's screen: client code's, of `me` (another player faults the run). The
  engine keeps a few of a mod's at once and drops the rest, and says notices are not for
  routine results: the server tells a player with `tell`. There is no `success` level.
- **An analytics event** (`analytics.emit("wave.end", wave: 3)`, TIER-2 A4) is
  recorded by the engine as `<mod id>:<name>`, from server or client code (a client's
  goes to its server, as its player's). The name is written out (P0886, 64 characters
  at most of lowercase letters, digits and `_ . -`); each field is labelled with its
  key (P0887: lowercase letters, digits and `_`, 40 at most, 32 fields at most) and is
  a `bool`, an `int`, a number or a `string` (P0888); a unit's number goes in its base
  unit. Best effort: an event the engine refuses (a string over 256 characters, a
  number that isn't finite) or one past 100 a second a side is dropped, and the run
  goes on.

## In the browser (rung 15)

- A mod reaches browser players as a published `.mod`: `patina publish <mod folder>`
  builds it to ship (names stripped, as `build --ship`) and has the engine's packer,
  `cargo-mod`, make `<id>.mod` beside `mod.toml` with its browser form. The packer is
  the installed `cargo-mod` (or the one `--cargo-mod <path>` names), and it must be
  the engine's for the host bundle's SDK: one for another SDK, or one that can't say
  its SDK (an old install), is refused before anything is built. An installed `patina`
  ([install](install.md)) runs the packer installed beside it and checks against the SDK
  it carries, so it needs no engine checkout or cargo. Publishing needs what the engine's
  packer needs. With the engine's in-process transpile (creator toolchain E-a, on the
  engine branch `patina/creator-toolchain`), that is Node and Playwright's Chromium for
  its parity gate's browser half alone. Without it, the pinned jco through npx too.
- The packer proves the mod runs alike in Wasmtime and in the browser (its parity
  gate: every system, every predicted handler, on a stage of its own with the mod's
  and the `--with` mods' data, a floor and a wall) and refuses the `.mod` when it
  doesn't. A case the gate can't compare also refuses it, unless `patina publish …
  --allow-uncompared`, which the `.mod` records; neither example needs it.
- A published mod's predicted code and client code run in a browser player's client
  as in a native one's: the press predicted at once and kept, the rope drawn from the
  player's hand, on the presser's screen and on others'.
- A development session (`patina watch` with `--dev-mod`) reaches browser players
  too: a browser that joins is sent the dev mod as a native player is (without the
  parity gate, which is the publisher's proof, made at `patina publish`), and a saved
  edit reloads in the browser's copy between its ticks, its client and predicted code
  alike: the next frame draws the edit, the next press predicts it.
- A rope drawn the moment a browser's model of the body is not posed yet (just after
  it joins, before the page's model catalog arrives) draws nothing at its socket end
  until the model is posed, as on a native player (engine D27).

## Real time and players kept

- `now()` is the real time, the same for the whole tick; a `Moment` plus or minus a
  time that would pass the largest or the smallest moment is held there.
- A `Moment` in text is its date and time written on the reader's machine, in their
  form. In a `string` it is its date and time in UTC, `2026-11-20 14:05 UTC`, the same
  for every reader; a year before 1000 is written with its zeros (`0110-05-09`).
- A `Moment` setting may be `none` and is written so (`let opens: Moment? = none`):
  the editor sets it, as a date and time. One that can't be `none` is refused, since
  no default can be written for it.

## Worlds, realms and the experience

- **Three levels of shared state** [O8]: `world.Waves` (one per world, on the world's
  carrier), `realm.Questbook` or `player.realm.Questbook` (a realm's), and
  `experience.Ledger` (one overall).
  Which components sit on which carrier is the experience's data,
  `data/scope_components/<name>.ron` (`scope: World`, `Realm("<key>")` or `Experience`).
  Reading another component's var isn't built (P0909): its `pub fn`s are called.
- **`world` and `realm` are the world the code's entity is in and its realm**
  (`space-of`; reach): a body sent into a crypt reads the crypt's `world.Waves`,
  `world.players` and `world.space`, and spawns there. Code with no entity's world to
  ask (an entity already gone, or client code, whose machine has no such answer) has
  the save's own world. `realm.Comp` is the component on the carrier of that world's
  realm: `world-info` of the world names the realm, and `scope-carrier` of the realm is
  the carrier, each asked at the read. A world the engine names no realm of, or a realm
  with no components of its own, fails the run in words. `player.realm.Comp` is the
  player's realm's.
- **A world opened by code**, `realm.open_world(@game:crypt)`, is a `WorldSpace`: safe to
  keep in any component's var. It opens when the run succeeds, at the tick's end; a
  failed run opens nothing. It joins its kind's realm (the kind's data says which).
  `experience.worlds(@game:crypt)` lists the open worlds of a kind; `crypt.is_open`;
  `crypt.close()` (its components hear `closing` at once, still readable; after the
  game's grace, `manifold:world-close-grace-ms`, its players go to their realm's home
  world); `crypt.reopen()` for a permanent one; `player.send_to(crypt)`, to where its kind
  says they arrive. Each needs `world.manage`. A refusal at the call (an unknown kind, a
  world not open) fails the run with the engine's words; one the engine finds only when
  the change applies, after the run (closing the save's own world, or a home world with
  players), is reported then, and the run's other changes stand. None is a `fails` the
  code handles.
- **Another world's components**, `crypt.Waves`, are on its carrier while it is open;
  reading one of a world that isn't open fails the run. `crypt.Waves?.start()`, as a
  statement, is the call while the world is open and nothing when it isn't (reach);
  read as a value (`crypt.Waves?.count()` in an expression) it is the limit an
  entity's `?.` has (P0908). `world.Waves?.f()` is refused (P0327): the code's own
  world is always open.
- **Events**: `on opened` and `on closing` are heard by a world's own components, on its
  carrier; `on world_closed(world:)` and `on player_changed_world(player:, from:, to:)` by
  the experience's components, on its carrier. Not built: sending an entity that isn't a
  player, a closing grace of the code's own, a world's kind or player count, and
  `send_to(at:)`.

## Time of day

- `world.clock.now` is the time of day where the code runs, a `TimeOfDay`, written
  `20:00` (`00:00` to `23:59`). Times of day compare (`world.clock.now > 20:00`) and
  stand in text as `20:30`; they don't add or subtract, so a span across midnight is
  two comparisons (`now >= 22:00 || now < 06:00`). In a world with no day it is always
  `12:00`, as `is_night` is false there. A var or a setting may hold one.
- `on dawn` and `on dusk` are the world's events, heard as `player_joined` is: by the
  components on the world. They come for the world's own space, not a world a realm
  opened, at most one a clock update, and none while the clock is frozen or in a polar
  day or night. A component on any other entity doesn't hear them.
- **The day** (TIER-2 A5, server code): `world.clock.day` is which day it is, the
  world's first being day 0 (as the engine's `/time` counts); `world.clock.day_length`
  is how long one lasts at the normal time scale (the planet's day). Both are 0 in a
  world with no day. `world.clock.set(.noon)` (or `set(20:30)`) sets the time of day
  and keeps the day; it needs `world.set-time` in mod.toml (P0445), lands after the
  tick's scripts (the next run reads it), and a failed run's is dropped. A time of day
  may be named where one is wanted: `.midnight`, `.dawn` (06:00), `.noon`, `.dusk`
  (18:00). There is no going to a later day: the clock's day moves on as it runs.
- A player kept in a map is their id. Comparing two never looks them up; telling
  them, or reaching their components or their bag, finds them first. One who is away
  is still who they are: `online` is false, and their bag and purse can't be reached.

## Input (`entity.input`)

- `entity.input.held(@a)` and `entity.input.value(@a)` in server code read what the
  server played for the body this tick (`Entity.input_held`, `input_value`; the
  engine's E3): its last played step, a press held for its whole tick, nothing for a
  body no player controls or that has sent no input yet. `player.input` is their
  body's. In predicted code they read the presser's own body, as both machines played
  the reaction's input tick; another entity is P0845.
- The action must be a Simulation action: a Local one is P0514, and so is `on press`
  of one in server code. A button's `value` is P0515. An action the session doesn't
  declare fails the run (`unknown-action`).
- `value` is a `Vec3`: one axis in `x`, a stick's two in `x` and `y`, each -1 to 1 of
  a metre (`.x / 1m` for the number), a delta axis its whole steps.

## Teams

- `player.team(Kind)` is the player's team of the kind in their realm, and
  `player.teams(Kind)` every team of the kind they are on, in the order they joined (a
  realm-scoped kind's in every realm), each through the run's own changes.
- `team.join(player)`, `team.leave(player)` and `team.disband()` compile only in a
  component that is a kind of team, its key declared in the mod's `data/team_kinds/`
  (P0871). Each is drafted (reach-1's E1, `team_drafts_read_back`): this run and every
  later run this tick read it back, and a failed run undoes it. A join the commit
  would refuse fails at the call with `TeamError`: `.gone` (disbanded, this run
  included), `.already_member`, `.one_per_player`, `.too_many_teams`. A leave of a
  player who isn't on the team, and a leave or disband of a team that is gone, do
  nothing. A mod that isn't a game module is refused by the engine unless the operator
  grants it `team.manage`; the run fails.
- Making a team from a script isn't built: `Team.create` gives nothing, and no script
  hears `Team.created`, so the code that made a team could never name it. A team kind's
  code reaches teams made by the experience's own tools.

## Motions and aim

- A motion's values must fit the engine's 64 bytes at their largest (P0851): a number
  may take 10 bytes, a place 24, a float or a quantity 8, an enum case 5, a bool 1,
  and `?` one more. A motion that could take more is refused at its name, even when
  its values are small; split it, or keep what it doesn't step with in the component
  that starts it.
- `aim` is the presser's own, read as `entity.aim` (P0842 on anything else), in a
  predicted handler or a function only predicted handlers call. A function that
  reads it, called from any other handler, is P0842 at the call.
- `world.trace(from:, to:, hits:)` is the nearest thing on the segment in the code's
  world (a block's cell's in block code, else the default world), at most 512 m, never
  rewound. Code that computes only may call it. In predicted code it goes in
  `server { }`: the engine rewinds a predicted run's trace.
- `aim.trace(within:, hits:, shape: .sphere(r))` sweeps a sphere of radius `r` along
  the aim (P5): the engine holds `r` to 8 m, takes one not above zero (or not a number)
  as a ray, and is sent it as an `f32`. `world.trace` takes no shape: the decision gives
  it none.
- A `Hit`'s `normal` (a `Vec3`, the engine's `f32`s) and `block` (the cell, a
  `BlockPos?`, none for an entity) are the engine's `TraceHitWire`'s; the block's value
  is not read (`world.block_at(hit.block)` reads it). Predicted code reads both outside
  `server { }`. Its `region` (an entity's hit volume) isn't bound: the engine gives
  the region's index in the model's own list, not its key (`mymod:head`), and no host
  call turns one into the other. Client code's `camera.trace` gives neither a normal nor
  a block (P0854 to read them).
- A server `on release(@a, held: time)` is given how long the key was held, as a
  predicted one is (its relay raises it). A press is given nothing (P0502).

## What a player may do (`player.may`, `is_admin`, `limit`, TIER-2 A2)

- **Asked by the player's connection.** A player who isn't connected holds no node, is
  no admin and has no limit (none). Any other refusal of the engine fails the run.
- **The mod's own nodes and limits are declared in `mod.toml`** (`[[permissions.declare]]`
  with `name` and `default = "player"` or `"admin"`; `[[limits]]` with `name`, `default =
  { player = …, admin = … }` and `max`, each on a line of its own) and go in the mod's
  declarations, where the engine reads them. Their names start with the mod's id
  (`circuit.start`), a limit's end in `.max`; the engine refuses others when it loads
  the mod. A node or limit written as text in the call that the mod neither declares
  nor lists under `uses` is P0442.
- **A local host holds every node and each limit's ceiling**, whatever its level.
- **Client code asks of `me` alone** (`me.may("x")`), from what the server last sent
  this machine: for greying a button, while the server checks again. Asked of another
  player, the run faults.

## Protected areas (`world.protect`, `world.unprotect`, TIER-2 A7)

- **`world.protect(area, unless: "node", reason: "…", until_restart: false)`** keeps an area of the run's
  world from edits by any actor that holds neither the node nor
  `world.protected-bypass`: a player's own edit is refused and shown the reason, and
  so is another mod's edit made for a player or for itself. The mod's own edits made
  as itself pass; one it makes for the player who caused the run is that player's.
  The node is the mod's own or one it lists (P0442). Server code; a refusal fails the
  run (a node no mod or program declares, more than the engine's 4,096 boxes for the
  mod).
- **An area is boxes to the engine**: a box is one; a sphere or a column is its
  cells as runs along `z`, merged up `y` (a column is one box for each `x`), its
  bounds at most 32,768 cells, as a fill's.
- **One protection for each area**: protecting an area already protected (the same
  shape and values) gives it the new node and reason; `world.unprotect(area)` lets
  go of the protection made for exactly that area, and is nothing for any other.
  Two areas that overlap are two protections.
- **Saved with the world**: the engine writes a protection into the world's save and
  restores it when the world loads, so a mod needn't protect again at start.
  `until_restart: true` keeps one only while the server runs, for one tied to something
  a restart ends. A paused call is saved too, so a round that seals its board and waits
  carries on after a restart still sealed, and its own `unprotect` lets go: such a seal
  wants the default. Protecting the same area again sets this too. A saved protection of a mod no longer loaded is kept, unenforced, for when it
  comes back.

## Moving a player (`player.teleport`, tier 1)

- `player.teleport(to:, yaw:, pitch:)` is the engine's `player-body.teleport-player`
  (`Player.teleport`, feature `player_body`) of the player's connection. `to` is where
  the feet stand, as `player.position` reads them; the engine takes the eye. It stands
  the feet its body's eye offset below the eye it is given (the eyes socket of the
  body's model, or its archetype's eye offset; lower while it crouches), which no host
  member reads, so the compiled code measures it: the first move asks for the eye
  1.62 m above `to` (a standing eye), the feet it stood are read back (one
  `read-entities`), and the landed eye less those feet is the offset. A body whose eye
  is not 1.62 m straight up is moved a second time, in the same call and tick, with
  the measured offset, and its feet then stand at `to`. When the engine refuses that
  second move the body stays where the first stood it, within its eye's difference
  from 1.62 m of `to`, and that place is given back. The place given back is where
  the feet stand: a body that doesn't fit at `to` stands in the nearest spot within
  8 blocks that does, upward first, as the engine finds it.
- Without `yaw` and `pitch` the body keeps its own look, its row's yaw and pitch
  (`read-entities`, read before the move). Given, they are the engine's radians: yaw
  0deg looks north (-z), positive turns left; pitch positive looks up, held by the
  engine to the view's limit.
- The engine's `unknown-peer`, `no-body`, `not-loaded` and `no-room` are
  `TeleportError`'s `away`, `no_body`, `unloaded` and `no_room` (nothing moved);
  `invalid` (a value that isn't finite) and `not-permitted` (the server denies the
  node) fail the run in the engine's words. `entity.teleport` under `[permissions]
  uses` is asked for at the build (P0445): a mod that lists only
  `entity.teleport.self` is refused it, though the engine would move a player who
  holds the node.
- The move happens at the call, in this tick, and the body's velocity is cleared. The
  engine does not undo it with the run (its effect is `kept`), so a run that fails
  after a move leaves the player moved: move a player last. It is a change: refused in
  code that computes only (a brain's score or condition), in client code (P0854) and,
  in predicted code, outside `server { }`.
- `player.walk_speed`, `sprint_speed` and `sneak_speed` are the engine's `body-speeds`,
  the speeds its movement uses this tick (after a slow or a haste), each a `speed?`:
  `none` for a player who is away or has no body. Each read is one call. They are
  reads, so code that computes only may use them.
- An engine without `player_body` builds no mod that moves a player or reads a speed.

## Tags

- `entity.tags.contains(@t)` reads a gameplay tag and its descendants: in server code
  any entity's (`entity#has-tag`; a tag the world doesn't declare fails the run); in
  predicted code its own body's, as both machines have it, and another entity's only
  in `server { }` (P0845). Client code has none (P0854).
- The presser's machine sees only the tags declared to reach it (`Tag(id: …, replicate:
  Owner)`, or `Public`); a tag declared `Server` (the default) reads as absent there, so a
  press that reads it is predicted wrong and taken back when the server answers. The
  build doesn't check a tag's `replicate`. On the presser's machine a tag's descendants
  aren't counted: it reads the tag itself.
- `entity.tags.add(@t)` and `remove(@t)` change a tag only through a press's reaction:
  in predicted code, on its own body, outside `server { }` (P0825 elsewhere, P0826 in a
  block). A function that changes a tag, called from server code, fails its run in
  words. The engine has no other way for a script to change a tag, so server code
  can't tag what it spawns or hits.
- A tag set is never copied, listed or counted: `tags` answers one tag at a time.
- `entity.has_tag(@t)` is the older spelling of `entity.tags.contains(@t)` in server
  code, kept as it was.

## Blocks

- A mod that changes a block's properties (`block.stage = 2`) needs `build.state` in
  `[permissions] uses` in its `mod.toml`: a block whose properties aren't its type's
  defaults needs it. Without it the run fails at the line, in the engine's words, and
  the build of a mod folder says so first (P0445).
- **`world.set_block` in a run a player caused** (an entity's or a block's `on use`, a
  request's handler, or a block's `on placed`, `on broken` or `on neighbour_changed`
  whose `by` is a player) acts as that player: the mod needs `build.act-as-player` and
  `build.edit` in its `uses` (the edit is lent the mod's nodes as well as the
  player's), and the player's own rights and the protections they pass are checked. A
  call such a run makes, or `start`s, acts as them too, a fill included, however many
  waits later; a player who has left by then is asked for by no connection, which the
  engine refuses (`actor-unknown`). In any other run it acts as the mod. So do
  `world.break_block`, `wait world.fill`, `wait world.replace`, `wait edit.revert()` and
  `world.can_edit` without `by:`. The build asks for both nodes (only
  `build.act-as-player` for `can_edit`) at the first such edit code a player's run can
  reach (P0445); an edit only a timer's run reaches needs neither.
  `world.can_edit(at, by: player)` always asks as that player, so there the build asks
  for `build.act-as-player` (P0445): without it every answer is `false`.
- **A screen about a block** (`subject: Block(with: …)` in its document) opens for one
  player from that block's own code, `player.open_screen(@game:oven, on: block)`;
  anywhere else it is P0869.
  - Its `with:` names a component the mod's blocks need, by the engine's key
    (`game:heat--public` for one of `sync` vars), and its `subject/…` bindings that
    component's synced vars (P0601, P0602, P0603). `sync(viewers)` stays P0406.
  - It opens on the record the run writes: the first `on use` of a block that wrote
    nothing yet may fill its component and open the screen in the same run.
  - The block hears its screen close: `on screen_closed(player: Player, screen: Screen)`
    in the block, run on the block the screen was on, as its type is at the close. It
    runs as the mod (`By::Nobody`), not the player, and needs an engine with
    `block_screen_closed`.
- **`world.can_edit(p)`** is `false` for any refusal, a place not loaded included;
  it says nothing of why. **`world.break_block`** gives nothing back: read
  `world.block_at` before it to know what was there.
- **`world.drop(stack, at:)`** drops at the middle of the place. Where the ground
  can't take the items (the place isn't loaded, the game has no dropped items, the
  ground is full) the run fails in the engine's words and is undone, so nothing is
  lost. Outside a block's code it drops in the world `world.block_at` reads there.
- **`world.block_at(p, as: @kind)`** reads a block of another type, its properties
  as its definition gives them: the mod's own or a dependency's. A type whose
  definition isn't known is P0499, and one not written out at the call (a value that
  holds a type) is P0450; a property that names its values is P0463, as on
  the run's own block. The block is as it was read: no edit goes through it. Its
  property is read from the block itself, not through `?.` (`if let b = … { b.stage }`):
  `?.` calls only a function that gives nothing (P0908).
- **`on broken`** reads the block as it was, and refuses writing its properties
  (P0498): its cell holds what replaced it. A function it calls is not checked for
  that, and a property it sets would put the broken block back.
- **`needs` on a block** keeps a component of the mod on the block's cell, in a block
  component the build declares (`data/block_components/<part>.ron`, sent with the
  chunk when its vars are `sync`). A run reads the cell's record when it starts (the
  component's starting values when it has none) and writes it back when it ends, if
  it changed, as the mod. The block changes it through the component's functions;
  its vars aren't read from the block (C3). The component hears no events, has no
  settings, raises no event and doesn't wait, and its code has no `entity`; its
  vars are numbers, bools, text, plain enums, entities or lists of them, all of one
  audience, or coins (`var`) and int-keyed maps of items or coins (P0456, P0465). A
  block that needs one offers no trait and doesn't wait.
- **A needed component's record goes with its block:** a break removes it, and `on
  broken` reads it as it was when the block broke (the engine keeps it for that run,
  B3, broken-record); what `on broken` changes in it is not kept. Its coins and its
  maps' items or coins are in the engine's item cells on the block (B3, block-cells):
  `on broken` reads and takes from what the block held, and the engine drops the rest
  once it has run, stacks on the ground and coins to lost-and-found. Against an engine
  without `broken_records`, `on broken` reads the starting values, and a map's entries
  read empty there. A change of its vars' types needs its persist version
  to rise, as an entity's part does (O5).
- **A block's looks, light and loot per state** are its definition's `states` and its
  model's parts' `when`s (blocks E6). No script says them.
  - **Checked by the compiler:** that each `when` names the definition's properties and
    values they take (P0625), and that a state's `loot` names a known table (P0615).
    This is done only for a definition a script is typed from. A definition with no
    script is the engine's alone, and a mistake in it shows when the game loads.
  - **Checked by the engine,** when it loads: the rest of a state. Light is at most 15, and
    only for a type whose light is `light_level` and `light_color`. A state's model is only
    for a type whose shape is a model or a cross, and its textures only for a cube or boxes.
    No value may be left with nothing drawn. The engine refuses the whole type.
  - **What a state can't change:** a type's kind of shape, its render pass and its
    solidity. Faces, flicker and glow strength stay the type's.
  - **Where it shows:** the hover on `block.stage` lists the states and parts that switch
    on it. Nothing in the editor reads the definition itself (no hover or completion
    there).
- **A block's timer follows its setting** when its interval is the setting times or
  over a number (`~grow_time`, `grow_time / 2`, `stages * 20t`): a data patch or a
  live edit of the definition's `grow_time` changes how often it runs. An interval
  that uses a setting another way (`1 / rate`, `grow_time + 30s`) and a `chance:`
  that names one are worked out when the mod loads, so a change of that setting is
  felt after a restart; the build warns of the interval (P0446). A live edit that
  changes how a timer is written, or takes one away, is felt after a restart (E10),
  warned (P0970) and saved. A live edit of the timer's code is felt at its next run.
- **A block's timer in ticks** (`on every 20t`, `~200t`, `20t..40t`) counts whole
  ticks, at least one: `0.5t` and a sum of seconds and ticks are P0475. Ticks are a
  block timer's only: `wait 20t` and an entity's `on every 20t` are P0902.
- **`Loot.roll(@table)`** is a `for` loop's list, or a local list of unique stacks
  (`let drops = …`): each turn of a loop over it hands its stack on (P0706), and the
  loop can't `break`, `return` or `wait` while stacks are still to come (P0726). A list
  of stacks isn't kept in a component's `var`, and `filter` and `sort_by` of one are
  refused (P0906). A roll gives at most 64 stacks; it needs `item.give`. Two rolls in
  one tick at one call's place draw apart, and the roll has no entity, luck or block
  of its own: a table's conditions on those don't hold.
- **`wait world.fill(area, with: @kind)`** fills an `Area` with a block's type's
  default value over ticks, as `set_block` acts (the player who caused the run,
  else the mod), in the run's world, and gives how many cells changed. It is only
  waited (P0824), and its failure is handled where it stands: `?? value`,
  `?? return`, or a `match` whose arms don't wait, its success named with its type
  (`n: int => { … }`; P0703, P0811). `try` can't pass
  it up: a function that waits can't fail (P0807). `refused(reason)` carries the
  engine's words (`protected`'s own, else the case and its code: `other:
  too-large`, `not-permitted: build.edit`); a refusal at the call doesn't pause.
  At most 32,768 cells, every chunk loaded, and 64 of a mod's fills at once. It
  needs `world_fill` and `task_event_waits` from the engine.
- **Area edits** (TIER-2 A6, server code). A fill takes any shape: a sphere's or a
  column's cells are a mask of its bounds, and the 32,768 cells are its bounds'
  (a sphere of radius 15 fits, 16 doesn't; refused in words, at the call).
  `wait world.replace(@a, with: @b, in: area)` gives every cell holding a block of
  `@a`'s type `@b`'s default value, the rest kept, matched as the edit applies.
  `undo: true` on either makes the wait give an `Edit` (`changed`, and the engine's
  `id`), written `true` or `false` at the call (P0889); a var keeps one (`var kept:
  Edit? = none`). `wait edit.revert()` gives the cells back as one edit over ticks and
  how many it changed; it fails `conflict`, writing nothing, when another edit has
  changed one of them since, and `refused` (`other: no-record`) for an edit with
  nothing to undo (reverted already, made without `undo`, or another mod's). The
  engine keeps what an edit undoes in the mod's world storage, charged to its quota,
  until it is reverted; there is no letting one go yet. These need the engine's
  `world-edit.edit-area` and `revert`; on an engine without them, a box filled
  without undo still works, and anything else is refused in words. Placing a
  blueprint (`world.place`) is not built: the engine has no blueprint it can read.
- **An `Area` is a box, a sphere or a column**: `Area.box(a, to: b)`, either corner
  first; `Area.sphere(centre, radius: r)`, the cells no further from the centre cell
  than `r` (`dx² + dy² + dz² <= r²`); `Area.column(base, radius: r, height: h)`, the
  cells from the base up `h` high no further from its axis than `r`. A negative
  radius is 0 and a height under 1 is 1. `contains`, `cells`, `bounds`, `==` and the
  reads (`world.count`, `world.find`) take every shape; two of different shapes are
  never `==`. A `match` over one needs `else` (P0715): more shapes may come. It is made, handed
  to functions and matched, and a var keeps one that may be missing (`var zone:
  Area? = none`), saved and synced, as it keeps a `BlockPos?`; a plain `Area` or
  `BlockPos` var is refused, as a plain `Vec3` one is (P0407). An event or a call to
  another mod doesn't carry one yet. `==` compares two by the cells they hold, and two
`BlockPos` axis by axis; a `BlockPos?` or an `Area?` is compared only with `none`,
as an `int?` is (P0903). `area.cells` lists at most 32,768 cells, as a fill takes:
listing a larger area fails the run. Any code makes a `BlockPos` from its numbers,
  `BlockPos(x: 4, y: 64, z: -2)`, each labelled as a struct's fields are, so an
  entity's server code can fill too.
- **A block's other settings are its kind's**, read when its code runs, so a change
  to them in data reaches the code without building the mod again.
- **A failed run of a block** is undone alone: each cell of a timer's runs (or of a
  type's catch-ups) runs on its own, and a cell whose run fails is dropped and named
  while the rest run. The engine's feed says a repeated failure once with a count.
  A tick reruns the handler system at most 8 times: past 8 failing cells, the rest
  of that tick's runs wait for the next tick.
- **A block's event** (`emit thawed()`) is heard in the next tick by its type's own
  handlers on that cell. If the cell has changed by then, the handler runs on what it
  holds, and reading a property its new type lacks fails the run.
- **A trait search in a region** (`world.all(Freezable, within: 6m, of: …)`) finds
  the blocks that offer the trait as well as entities, nearest first, in any region
  a search may take (up to 256 m). A block of a type no loaded mod offers the trait
  on is not found. A search everywhere finds entities only.
- **What an area holds** (`world.count(@kind, in: area)`, `world.find(@kind, in: area,
  at_most: n)`) is read cell by cell through this tick's edits, as `world.block_at`
  reads, so a run counts its own edits. An area is read whole or not at all: more
  than 32,768 cells, a cell not loaded, or a type the game lacks fails the run. A
  find gives the cells in the order `area.cells` lists them, at most `at_most`. Server
  code's: the engine reads blocks for a world's own runs. `place.block` is the cell a
  place is in (each number rounded down, so feet standing on a floor at `y = 16` are
  in the cell at 16), and `cell.centre` the place at a cell's middle [TIER-2 A1].
- **`block.near`** looks from 1 to 16 blocks away; a cell not loaded is not near.
- **`world.is_empty(p)`** is false for a place not loaded; `world.block_at(p)` is none.
- **Under a large garden** (measured, `docs/slice-11-report.md` section 7): 99,200
  blooms at the example's 8 minutes cost about 10,000 fuel a tick (0.01% of a mod's
  100 million); at a 5-second mean, about 500 runs a tick, 650,000 fuel a tick, and
  every run on time with its edits applied in its tick. A world's runs past 4,096 in a
  tick wait for the next (the engine counts them late).

## Creatures (brain hooks)

- **A score, a condition or a target may call another entity's function that only
  works things out**: the mod's own (`p.Bird.count()`, as its body shows) or another
  mod's that its surface says computes only (`// computes only`). The engine runs the
  callee in its `read` mode, so a change it tried would fail the hook. One that changes
  something is a change (P0491), as is any call on another entity against an engine that
  doesn't run calls in `read` mode (`call_on` admitted in `read`, creatures-1's E3).
- **A score, a condition or a target calls a trait's function through a thing only when
  the trait doesn't mark it `acts`** (`is_frozen`, not `freeze`): every type offering
  it holds that function to computing only (P0491), and the engine runs it in `read`
  mode. An engine that doesn't run calls in `read` mode counts the call as a change.
- **Under load a creature's targets are skipped too, not only its scores.** At the AI's
  deepest degradation a Reduced creature's score hooks count 0 and its target hooks give
  no target (engine ask E15: only scores).
- **Near one player, 64 creatures think at the full rate.** The engine runs the 64 agents
  nearest each player at Full and the rest of a crowd Reduced, which choose less often:
  1,000 idle magpies around one player score 19 times a tick, where 1,000 at Full would
  score 25.
- **A hook whose calls fail three times in a row for one creature is off for that
  creature** until its component changes on it (set the missing `nest`) or the mod's
  code reloads; every other creature keeps calling it, and the mod is told which
  creature. A creature whose archetype lacks the hook's component never links it: the
  slot takes its default and the problem names the component.
- **A task's frames are at most 16 KiB.** A task that waits holding more is stopped at
  once and fails `other`, and the problem says so.
- **`look_at` from a brain hook turns its own creature's head with no extra
  permission**; from a handler, or on another entity, a creature the world owns needs
  `entity.others` in the mod's `uses` (the run fails at the line in the engine's words
  without it).
- **A creature's `take`, and a gift's lift in `on given`, need `item.edit`** in the
  mod's `[permissions] uses`; without it the run fails ("the mod may not take what the
  creature was given: item.edit"). The build checks a carrier's `take` (P0445); a
  gift's lift in `on given` is the engine's alone to check. `put` and `put_or_drop`
  need the container's layout to
  let the mod in (`container.access`).
- **A memory of a tag is the tag's key** (`brain.remember(@game:mark, value:
  @game:tag/shiny)`, `recall` a `Tag?`): the engine keeps the tag's id in this world, and
  a save keeps its key. Remembering a tag this world's data doesn't declare fails the
  run at the line.
- **A tick is how long ago, on the play clock** (a `time`): `remember(@game:fed, value:
  0s)` is now, and `recall` gives the time since. One remembered further back than the
  world has been running is its first tick.
- **A list of entities holds at most what its kind says** (`EntityList(3)`): a longer
  list fails the run at `remember`, saying so.
- **`brain.target` is an entity**: an activity about a place reads none, as idling does.
- **`brain.keep_awake` is set, never read** (`brain.keep_awake = true`): the engine keeps
  no answer to read (P0226).
- **`brain.style` is a style's key** (`brain.style = @game:tame`, a `BrainStyle?`): the
  styles are the `data/styles/` files of the mod and its dependencies. Set to `none`, the
  creature has no style. The set takes effect when the run succeeds; a body with no brain,
  or a key the world's data lacks, fails the run at the line. Against an engine without
  `brain_style` a mod that names one isn't built.
- **A brain hears only its own mod's events** (`Event([Script("spooked")])`): another
  mod's or a world component's is P0484. The event's values don't reach the brain (a
  signal carries none); what needs a value is a memory.
- **Renaming a function the brain names doesn't rename it in the brain file.** The build
  says what broke, at the brain file (P0480, with the near name and its fix) and, while
  watching, at the script (P0490).
- **Creatures whose brains call script hooks think on the tick thread**, not the AI's
  workers (engine ask E20): at 1,000 idle magpies near one player, about a millisecond a
  tick.
- **A brain task is never saved.** While it waits its frames are the engine's, kept in
  the task's slot. A world saved mid-task comes back with the creature choosing
  afresh; what the task changed before its wait is saved as any state is.
- **Code reloaded under a waiting task** carries on from its wait when that wait, and
  what the task keeps across it, is as it was. When it isn't, the task is stopped on
  the old code first, so its `defer`s run, and the creature chooses afresh on the new
  code.

## Editor code (rung 16, gizmos rung 18)

- **Gizmos compile, and no editor calls them yet.** A `gizmo for` compiles to a kernel
  the editor calls on the editing player's machine (`enki:gizmo`, a provisional name).
  It is given the component's settings, the poses of the parts it reads and whether the
  entity is selected, and answers labels and handles (arcs, arrows, points and boxes), each with the
  setting it ties.
  Gizmos wait for the Manifold Studio, which will host them (the owner's call): until
  then nothing calls the kernel, `patina build` writes no `[[extends]]` for it, and a
  drag sets nothing. The engine's half is built (a mod's settings edits for a player,
  E5; the settings sent to editors, E6; a world-sized dial, E9). The game never runs a
  gizmo, and a mod's game code is the same with a gizmo or without.
- **A gizmo reads its component's settings, not its vars** (P0959): the editor's machine
  has what a designer types in the inspector, not the running game's state. Nor does it
  read a setting that names an asset (P0969): the editor's sandbox can't look a key up.
- **A handle is tied where it is drawn**: `handle.arc(…).drag(sets: …)` (P0968). An arc
  sets an angle, an arrow (`handle.arrow(from:, along:, length:)`) a distance, and a
  point (`handle.point(at:)`) or a box (`handle.box(at:, size:)`) a place setting
  (`Vec3(x:, y:, z:)`): the point its place, the box its size, centred on its place.
- **A point's place and a box's are in the entity's frame**, as a place setting is: the
  kernel answers them as written, and the editor places them by the entity's position
  and facing. Game code reads a place setting as written, an offset from the entity:
  nothing turns it by the entity's facing yet. `Vec3(x:, y:, z:)` is written only as a
  place setting's default: no expression builds a `Vec3` from its axes.
- **A gizmo draws each editor tick**, not each frame: the editor drags a handle at frame
  rate, and a label follows the drag a tick late. The game sees a drag's value on
  release (one edit, one undo step), not while dragging.
- **An arc's angles are in the entity's frame**: 0 is the entity's facing about the
  arc's axis, so an arc follows a thing placed turned.
- **Brushes are built** as extenders of the editor's `enki:brush`, in Enki's brush API 1.1:
  a `cell` brush one target at a time, an `on stroke` brush once over the stroke's area.
  Each reaches only its own cells.
- **A brush names at most 256 blocks** in its code and its constants, and asks at most 16
  traits of a block. The editor resolves them when a stroke starts, and refuses a stroke
  when a block isn't registered.
- **A brush takes blueprints as a list** (`[Blueprint]`), an option the editor resolves when
  a stroke starts; one blueprint alone, or a blueprint named in its code, isn't built
  (P0958). A blueprint another mod ships (its `enki:blueprints` files) is named in the
  brush mod's `assets.txt` (`blueprint game:oak_small`): the compiler doesn't read a
  provider's file list. A dependency's blocks (its `data/declarations/blocks.ron`) and
  block traits (its `data/block_traits/`) are known from its data.
- **`area.scatter`** puts a point on the top of a column only where the column has one, and
  keeps it `spacing` from the points before it in (x, z) order. Its draws come from the
  stroke's seed and the column, so the hover's preview places what the stroke does where
  their columns are the same.
- **`world.surface_at`** reads the stroke's columns only: it is none outside the stroke, and
  where a column has no block under air, no solid ground under its top, or isn't loaded.
  `world.block_at` reads the stroke's snapshot only.
- **`edit.get`** reads what the brush's own stroke set or cleared in a cell, else the world
  before the stroke: not the cells a placed blueprint will give.
- **A long area stroke** past the editor's footprint (4,096 columns, or a snapshot past 2^18
  cells) is refused (`AreaTooLarge`); a stroke places at most 256 blueprints.
- **A mod with brushes extends `enki:brush` at version `^1.1`**: `patina build` writes the
  `[[extends]]` in a block of `mod.toml` it keeps, unless the author's own `[[extends]]`
  names the point, with a fuel hint: a call's measured base and a tenth (8,032), and per
  target the share of the most a call is granted ((8,000,000 − base) / 4,096 = 1,951).
  Enki sizes each call from the hint ((grant − base) / per row: 4,096 targets). A brush
  whose target costs more than the share runs out of a call's fuel on a full batch
  (`over-grant`, which fails the stroke): that is its code's defect, never a hint to
  raise.
- **A stroke's batches run on the server's job lanes** where it has them (engine E3, Enki
  K6), up to eight out at once and folded in order: a call costs the same fuel on any
  lane and writes what it writes in the tick. The hover's preview runs in the client's
  tick.
- **A brush mod's heap is one page** (64 KiB): a full batch grows its memory, so each
  later call's kernel instance is remade (about 22 µs a call, 30 on three busy lanes)
  rather than put back. Sizing the heap for a full batch waits for the engine's reset to
  cost less than remaking.
- **The engine's own keys a mod names** without data of its own are its blocks
  (`@manifold:air`, `@manifold:unknown`), read from the engine's content list
  (`docs/engine-content`). Its other kinds (an item, a tag) still need an `assets.txt` line.
- **A stroke a brush's code fails** (a fault, `random(from:)` on an empty list) refuses the
  whole batch with `patina.fault` and its file, line and reason: nothing is written.
- **Brush code may not `print`**, or call anything of the world's but its edits (P0958): a
  kernel can only log.
- **A brush's own `fn mask` narrows a `cell` brush only**: an `on stroke` brush decides in
  its code where it writes, and has none (P0953). A mask for the editor's tool masks isn't
  built: Enki has no point for one, so its mask scripts are Lua for now.
- **`cell` and `mask` read `at` and `now`** only: reading the world around a position
  isn't built (P0954). A brush that reads around hears `on stroke`.
- **`random(from: list)`** gives an item itself, not a `T?`: a run whose list is empty
  fails. It takes a list by its name (a setting or a local).
- **`.up` and the other directions** are built everywhere, as places a metre that way
  from the origin. `world.is_empty` isn't built in a brush (P0958).
- **In a browser** the editor has no kernels, so Enki lists brush mods as unavailable
  there, a Patina brush with them; a stroke from a browser player still runs on the
  server (the engine's own track).
