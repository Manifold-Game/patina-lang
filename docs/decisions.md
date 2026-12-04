# Design decisions

Each decision was settled by working through an example script. The example scripts and
the options each decision rejected are in the design sketchbook. Entries are grouped by
topic; the ID in brackets is the decision's number in the sketchbook (door and frost
staff decisions have no ID; O-numbers settle items left open after the scripts). Anything
not listed here is still open.

## Files and names

- Files end in `.pta` [D8].
- Types and components are Capitalized; values, fields and functions are lowercase. The
  compiler enforces this [C8]. In full: types, enums, structs, traits, amounts and
  components are Capitalized; cases, fields, functions, parameters, locals, `needs` names
  and events are lowercase [decided under the owner's delegation, 2026-11-13].
- A mod's own type may take the name of one of the engine's types (`enum Aim` beside the
  engine's `Aim`): inside the mod the mod's type wins, and a message that must name both
  says "the engine's `Aim`". The language's own words stay reserved. This replaces the
  rule of 2026-11-13 (a mod's type could not take an engine type's name), under which
  any name the engine gains could break a mod that was fine the day before
  [decided under the owner's delegation, 2026-11-14]. (Not built yet: the name of an
  engine enum whose cases carry values, such as `Step`, P0404.)
- A function cannot be named like an event its component handles
  [decided under the owner's delegation, 2026-11-13].
- A name that code reads bare (a local, a setting, a var, a function, a `needs` name, an
  event, a type) cannot be a keyword. A parameter, a field and an enum case can be any
  word: they are labels, or written after a `.`
  [decided under the owner's delegation, 2026-11-13].
- A function's parameter whose label is a keyword takes a second word, the name its body
  reads: `fn hold(for length: time)` is called `hold(for: 2s)`, and its body reads
  `length`. A keyword label without one is an error at the parameter (P0225)
  [decided by the owner, 2026-11-20, accepting the provisional call].
- Code may nest 256 levels. A level is an expression, a block or an `else` branch around
  a piece of code, so each operator of a chain counts, and an interpolation counts on
  from the text it is in. Deeper code is one error at the place it goes too deep, P0102
  [decided under the owner's delegation, 2026-11-11; what a level is, 2026-11-12; its
  own code, 2026-11-21].
- Every host runs the compiler on 16 MiB of stack (`patina_syntax::COMPILER_STACK`): the
  command line and the language server on a thread of that size, a wasm build linked
  with it. Each stage (the parser, the checker, lowering, the backend's link, a drop) may
  use a quarter of it on the deepest code the language allows, in a debug build, which a
  test measures for every stage and shape (`crates/patina-depth`). The nesting limit
  stays the bound; the stack is sized to it with room to grow. Not chosen: a lower
  limit (it would change the decided 256 and still break as levels grow dearer), and
  making the deep passes iterative (the checker, lowering and the backend's passes
  rewritten as loops over explicit stacks: a large rewrite that every later feature
  would pay for, with the depth already bounded) [decided under the owner's delegation,
  2026-11-21, `specs/compiler-depth.md`; the stack was 1 MiB, call K, until then].
- A line that starts with `.` or `?.` continues the line above. When `x.case` fails on a
  line that began with `.`, the error says so and offers `Enum.case`
  [decided by the owner, 2026-11-11].
- The compiler reads a mod's data files as RON: a comment or the inside of a string is
  never data [decided under the owner's delegation, 2026-11-13].
- Imports use `import`. Rust's `use` would clash with the engine's `use` event. (Not built
  yet: `import` doesn't parse, P0101.)
- A mod is one namespace across its files. Its dependencies' `pub` names are visible bare
  too (`mod.toml` already lists them); the mod's own names win, so adding a dependency
  never changes existing code. A clash between two dependencies is an error where used,
  fixed by qualifying (`beltworks.Conveyor`) or renaming (`import beltworks.Conveyor as
  Belt`). A mod you don't depend on is unknown to the compiler. Engine built-ins are
  always visible; mod names are reserved; hover shows each name's mod and version [X1].
  (Not built yet: qualifying or renaming a clashing name; it is in scope from neither,
  P0609.)
- A script names its own mod's assets and its dependencies'. An asset that only a mod
  it does not list under `[deps]` declares is an error where it is named, by which
  mod's data declared it, never by the key's namespace. What `assets.txt` lists by hand
  is not checked [decided under the owner's delegation, 2026-11-14].
- A handler of another mod's `pub` event will be an error when that mod is not under
  `[deps]`: the engine delivers such an event only to mods that list its raiser and
  name its key. No script can name another mod's component yet, so the rule is
  recorded and not built [decided under the owner's delegation, 2026-11-14].

## Components

- A component is declared with an explicit block: `component Name { … }`. One file may
  hold several components and shared helpers.
- `let` is a setting: you tune it per entity in the inspector, and code can read it but
  not change it. `var` is state: it changes while the game runs and is saved.
- A setting may point at a thing placed in the world (`let spawn_point: Marker`,
  `let road: Path`, `let start_button: Button`): it is the thing's lasting id, as `Zone`
  is, and a handler may hear its events (`on start_button.pressed`).
  `let goblin: Prefab with Enemy` is declared to the engine, which holds the prefab to
  what it must carry, in the mod's defaults and in the editor
  [decided under the owner's delegation, 2026-11-14].
- A setting tuned while the game runs (in the studio or with the console) takes effect at
  once: code reads the new value next time, and timers re-read their intervals (T5). The
  component then gets `on settings_changed`, which also runs when a new default from a
  release or a live code edit reaches a placed thing nobody tuned by hand, and when a
  setting is cleared because the placed thing it pointed at was destroyed
  [agreed with the settings-declarations engine spec, 2026-11-09]. It is
  `on settings_changed(why: SettingsChange)`: `why` says an edit, a reset, a new default or a
  cleared reference, not which settings changed [built 2026-11-20 (lang-core-3); decided by
  the owner, 2026-11-20, accepting the provisional call].
- `needs hinge: Hinge` declares a sibling component. The studio adds it for you, and you
  reach it by the name you gave it.
- A member is used by its bare name. A local or parameter may not reuse a member's name,
  so there is never any ambiguity; neither may a loop's name or an `if let` name
  [the last two decided under the owner's delegation, 2026-11-13]. `self` only passes the
  whole component.
- A component is one thing. An entity that carries it but lacks one of its parts reads
  that part's vars at their starting values, and the part is added when code first
  changes one [decided under the owner's delegation, 2026-11-13]. In archetype data a
  script component is named once, by its key, and means every part of it; a part named
  beside it merges into it, and a var no part has is the engine's error at the value.
  The build no longer checks an archetype's parts (replaces "an archetype that lists a
  component without all its parts is an error") [second engine wave, 2026-11-14].
- The entity a component sits on is reached through `entity.`: `entity.despawn()`,
  `entity.position`, `entity.model.part("hinge")` [C7].
- Another entity's component is `thing.ComponentName`: `player.CoinPurse.add(1)`, or
  `player.CoinPurse?.add(1)` when it might be missing [C2]. (Not built yet: `.Name?`,
  P0212 and P0327; a `with` filter or `if let x: T with C` reaches a component a value may
  not carry.)
- `var`s can be read anywhere, but only their own component changes them, through
  `pub fn`. `pub var` opts out [C3]. (Not built yet: reading another component's var,
  P0909, and `pub var`'s opt-out inside its mod: another component there still can't
  change it. Another mod reads a `pub var` since base-lib-2, below.)
- A component goes on the thing whose state it holds. Player data goes on the player
  archetype (Studio › Experience › Player components) [C1]. Logic that belongs to a whole
  world is a world component, reached as `world.KingOfTheHill` [M1].
- Three levels: a world component is one per world (`world.KingOfTheHill`); a realm
  component is one per realm, a named group of worlds declared in the experience
  (`realm.Questbook`); an experience component is one overall (`experience.Leaderboard`).
  An experience that declares no realms has one containing everything. `world` and
  `realm` mean the ones the code's entity, block or item is in. Player components are
  declared at the experience level (follow the player everywhere) or a realm level (a
  separate copy per realm, swapped in on entering it); team kinds are experience-wide or
  realm-scoped. Worlds made at runtime (`realm.open_world(@game:crypt)`) join the realm
  and raise `closing` while still readable. A world opened in a run exists once the run
  succeeds; a failed run opens nothing. Another world is reached through
  `experience.worlds(kind)`; an unloaded one reads `none` and refuses edits. The base
  questbook is a realm component [O8].
- Which components are world components is the experience's to say (Studio › Experience
  › World components); in a mod's data that is `data/scope_components/<name>.ron`
  (`ScopeComponents(scope: World, components: [...])`), and the engine puts them on
  every world. A component that handles `player_joined` or `player_left` hears them on
  the world it sits on [decided under the owner's delegation, 2026-11-11].
- Settings can point at placed things, chosen in the viewport (`let hill: Zone`). The
  studio flags them until they're set, and the engine won't let code despawn a placed
  thing a setting points at. A setting's type stays `Zone`, never `Zone?`: reading one
  that is unset, or whose thing is gone, fails the run (A2) with a message naming the
  setting. Spawned things are held in state as `Zone?`, and references never dangle: they
  become `none` when the thing goes away [M1; the unset rule agreed with the
  script-host-access engine spec, 2026-11-10].
- Reusable behaviour (Hinge, Cooldown, Scoreboard, Zone) lives in base library
  components written in Patina.

## Events and functions

- One event concept: `event` declares, `emit` fires, `on` reacts. Engine events like
  `use` are ordinary events.
- `emit` never runs handlers inside the call. They run after the emitting run, later in
  the same tick or in the next one, each as a run of its own, so no handler sees half of
  another run, and a failed run's events are dropped with the rest of it (A2)
  [D4; timing agreed with the script-host-access engine spec, 2026-11-10].
- A handler whose code waits runs as a task its event starts, owned by its component,
  as `start` of a function holding its body would: its first lines run when the task
  system next runs, in the same tick or the next, in a run of their own. Paused, it is
  a paused call like any other, through reloads and saves (M4) [decided under the owner's delegation, 2026-11-11].
- An event a component emits reaches handlers in its own mod (`on hinge.opened` in a
  component that needs the emitter, or `on opened` in the emitter itself), and handlers
  in other mods only when it is a `pub event`, since across mods only `pub` things
  exist (X4) [decided under the owner's delegation, 2026-11-10].
- `pub fn` can be called by other scripts and by the wiring panel.
- Your own entity's events are plain: `on use`. An event from something you hold is reached
  through its name: a needed component (`on health.died(by: Entity)`) or a setting that
  points at a placed thing (`on start_button.pressed`). `var` references aren't included,
  because they change at runtime; for spawned things, use `wait`. Anything else is
  connected in the wiring panel, which also lists connections made in code [T7].
- Event parameters are matched by position. The name is the creator's; an optional type
  filters (`on use(player: Player)` runs only for players). The most specific handler runs,
  and none runs if nothing fits. (Not built yet: a narrower type on a value of the mod's
  own events, P0503; the engine's events narrow.)
- Handlers filter by type only; there is no `where` on handlers. A value condition is the
  handler's first line (`if !… { return }`), which keeps "the most specific handler runs"
  well defined and leaves room for the "not allowed" case. The compiler may still use an
  opening guard to skip the handler cheaply [O3].
- Arguments: the first is bare and the rest are labelled. Functions are named so the
  first argument is obvious. Any word can be a label (`for: 5s`). The first may say its
  parameter's name when that reads better (`aim.trace(within: 20m, hits: .blocks)`); any
  other label on it is a mistake [decided under the owner's delegation, 2026-11-11]. A
  function that takes a list of the same thing (`fn min(values: ..int)`) takes its
  arguments bare [C12]. A labelled argument binds by its label, so a call or a struct
  may leave out any parameter or field that has a default [D61.5, under C12; decided by
  the owner, 2026-11-20, accepting the provisional call]. A mod's own function's
  parameter takes a default (`group named: string = ""`), a value written out, filled in
  at the call in the mod and in a dependent [built 2026-11-20, base-lib-3, below]; so do
  the host's functions, struct fields and enum cases' values.
- A call with three or more labelled arguments keeps the form its author wrote, on one
  line or one argument per line, up to the line width (100 characters of code). Past the
  width it always goes one per line. Labels are dimmed [decided by the owner,
  2026-11-21, replacing "the formatter puts one per line"]. The formatter reads one
  argument per line when any argument or the `)` starts a line (a line break after the
  `(` included).
- Calls default sensibly (`play_sound` plays from the entity).
- Early exit is `if … { return }`. There is no `guard`.
- The two arrows have one meaning each. `->` points at a type: `fn spend(amount: int) -> bool`.
  `=>` points at a value and reads as "gives": match arms, closures
  (`foe => foe.PathFollower.progress`, with the parameter type taken from the list) and
  one-line functions (`pub fn progress() -> float => mover.progress`) [T2].
- A one-line `=>` function is a body like any other: it is checked and run, and its
  value is the result [decided under the owner's delegation, 2026-11-11].
- Things are worked out left to right as written: operands, arguments, list items and a
  struct literal's fields. A value is what it was when it was worked out, so a later
  operand that changes a local does not change an earlier one. In `x op= e`, `e` is
  worked out first; then `x` is read and the operator applied, so `x` is never held
  across a call or a wait [decided under the owner's delegation, 2026-11-11].
- A call on another entity sees what the caller has done to its own entity so far, and
  the caller sees what the call did, the callee's changes to the caller's entity
  included. A call that fails leaves both as they were before it
  [decided under the owner's delegation, 2026-11-13].

## Types and values

- Types are inferred from starting values but always enforced. Numbers are `int` and
  `float`.
- A `var`'s starting value, a setting's default and a struct field's default are values
  written out (P0409): a number with its unit, a string, a bool, `none` or an enum case (a
  setting may also name an asset or `entity.model.part("name")`). Anything worked out is
  set in code [recorded to match the compiler, 2026-11-20].
- Operators are symbols: `!`, `&&`, `||`.
- Units are part of numbers: time `ms s min h d` and `t` (ticks), angle `deg rad turn`,
  distance `m cm`, and rates by division (`m/s`). A bare `0` works for any unit. Game time
  is an API, not a unit (`on dawn`, `world.clock.now > 20:00`) [`h` and `d` listed to
  match the compiler, 2026-11-20]. A block timer's interval counts in ticks (`on every
  20t`, blocks-1b, below). (Not built yet: a time or a rate counted in ticks anywhere else,
  `wait 20t` or `2/t`, P0902: how long a tick lasts is the world's.)
- `2/s` is a rate: a number over a time is a rate, a number over a rate is a time, and a
  rate times a time is a number [decided under the owner's delegation, 2026-11-14].
- `+=`, `-=`, `*=` and `/=` exist; `++` and `--` don't [C6].
- `round(x)`, `floor(x)` and `ceil(x)` make a plain float a whole number; `round`
  takes halves away from zero, exactly, for every float. A quantity is made plain first
  (`round(t / 1s)`), and a value past the largest int saturates [decided under the
  owner's delegation, 2026-11-11].
- `/` always divides exactly: `7 / 2` is 3.5. Whole-number division is `div` (`//` is a
  comment) and the remainder is `%`; both round down, towards minus infinity, so
  `-1 div 16` is -1 and `-1 % 16` is 15 and grid maths works at negative coordinates. A
  float never quietly becomes an int: the checker offers `div`, `round`, `floor` or `ceil`,
  and `x /= 2` on an int is the same error. Units carry through (`8min / 2` is `4min`,
  `10m / 2s` is `5 m/s`, `30s / 10s` is `3.0`). There is no percent unit: fractions are
  plain decimals (`let fee = 0.05`) [B8].
- Numbers follow B8 as written. An int used where a float is wanted in arithmetic becomes
  that float. A quantity over or times a plain number keeps its unit (`8min / 2`,
  `t *= 2`, `t *= 2.0`); `x /= 2.0` on a float is fine; `t *= 2s` is an error. A bare
  `0` or a whole number is accepted where a float or a quantity's `0` is wanted in a
  starting value, as it is in a body; negative literals work in every starting value,
  and the smallest int can be written
  [decided under the owner's delegation, 2026-11-11].
- `int` arithmetic that overflows fails the run: `+`, `-`, `*`, `-x` and `div` past
  the largest or smallest int are a run failure (A2) like `div` by zero, reported in
  `/scripts problems` with the source line, undone, and counted as a strike. It is the
  same in development and release builds and on native and browser hosts. Silent
  wrapping would corrupt game state quietly, and behaviour that differed between dev
  and release would break replays and determinism, which depend on every machine
  running the same code the same way [decided under the owner's delegation,
  2026-11-10].
- Assets are literals: `@base:door_creak`.
- `text` is for player-facing words: it is collected for translation automatically, and
  `{count}` becomes a variable. `string` is internal and never translated [C11]. (Built
  since screens-text-1, below: a float and a `time` in text, for the reader; since
  text-areas, a distance, a speed, an acceleration and a rate, as the number for the
  reader and the unit. A bool never goes in text, P0328: the owner's decision of
  2026-12-04, under "Text shown to players and a zone's area" below.)
- Text knows the escapes `\n`, `\t`, `\"`, `\\`, `\{`, `\}` and `\u{hex}`; any other is
  an error at the escape. A backslash never continues text onto the next line, and text
  that never closes on its line is one error. A `}` with nothing to close is text. Text
  inside `{…}` is a literal of its own with the same rules
  [decided under the owner's delegation, 2026-11-11; the last two, 2026-11-12].
- "Maybe nothing" is `Type?` with `none`, `if let`, `?.` and `??`.
- A member of an optional used as if it were there is one error (P0329) for every kind of
  optional, and each `T?` knows why it might be none, so the message can say it
  ("`target` might be none: there may be no enemy in range"). An optional in arithmetic is
  P0311, and one given where a plain value is wanted P0301, as any value of the wrong
  type is. `x?.Component?.f()` calls through an entity that may be missing and a
  component it may not carry [decided under the owner's delegation, 2026-11-14; the
  codes corrected to the compiler, 2026-11-20]. (Not built yet: `.Component?`, P0212 and
  P0327.)
- Every type has an optional, plain values included (`int?`, `time?`, `Entity?`): a
  value where a `T?` is wanted is there, `if let`, `??` (with a value, `return` or
  `fail`) and `?.` read one, and an upgrade's `old.x` is an ordinary `T?`. Underneath, a
  `T?` whose `T` has a value it never takes (a task's id 0, an enum's -1, a placed
  thing's 0) is carried as a `T`; any other carries whether it is there first. A
  component var of any plain type, `string`, `text`, `Moment`, `Player` or a placed
  thing may be optional [decided under the owner's delegation, 2026-11-11; built
  2026-11-19, lang-core-1]; an upgrade's `old` doesn't read an optional var's older copy
  [lang-core-1; decided by the owner, 2026-11-20, accepting the provisional call]. A var
  that may be `none` of an enum is, to the engine, the enum or nothing [decided under
  the owner's delegation, 2026-11-13].
- `match` uses `=>`, `none =>` and `else =>`. Matching on a name narrows it in each arm.
  `match` can produce a value. The formatter aligns arrows, and if any arm needs braces,
  every arm gets them. A run of arms aligns its arrows, `else =>` included; an arm much
  wider than the others starts a new run, so short arms keep their arrows close, as
  gofmt does [decided by the owner, 2026-11-21]. Two arms in a row whose patterns are
  both at most 20 characters align; otherwise an arm 2.5 times the run's width, or a
  2.5th of it, starts a run. `_` only skips a value.
- Every `match` covers every case, statements included; `else => {}` says the rest do
  nothing, and a quick fix adds missing arms. Values without a fixed set of cases need
  `else`. A match on another mod's enum always needs `else`, so adding a case to a
  `pub enum` is a compatible change [O1].
- Function bodies in `{ }` give their result with `return`; ending one with a bare value
  is an error with a quick fix. One-line functions use `=>`. An `if` or `match` used as a
  value gives each branch's last expression [O2]. A function that gives a value ends
  every path in `return` or `fail`: an `if` with an `else`, an `if let` with one, and a
  `match` whose arms all leave count [decided under the owner's delegation, 2026-11-13].
- Value filters are a plain `if`, plus `where` on match arms. `where` is never allowed in
  type aliases.
- Enum values are lowercase. `.countdown` is enough wherever the type is already known;
  the full name (`Phase.waiting`) is needed only where nothing says which enum. Enum
  values have their own colour in the editor [M5].
- Enum cases can carry named values: `too_poor(need: int)`, `item(kind: Item, count: int)`.
  You make one like a function call, with the first value bare and the rest labelled:
  `.item(@base:iron_sword, count: 3)`. A match gives the values in order, under names you
  choose: `.too_poor(need) =>`. `_` skips a value. Cases without values compare with `==`.
  In the inspector, an enum setting is a dropdown with fields for the chosen case [A3].
- `match` takes a case's values apart by position (`.go(steps, fast) => …`, `_` for one
  not wanted, a label where one is written), and matches an entity by what it is
  (`Player =>`, `who: Player =>`, with `else` required). An arm may add `where`, take a
  case's values apart with patterns of their own, match literals (ints, bools and
  strings), match `Entity with X`, and `none =>` matches a missing value [decided under
  the owner's delegation, 2026-11-14; built 2026-11-19, lang-core-1]. A float or a
  quantity isn't matched (compare with `if`). A name arm, `Entity` and `e: Entity` (with
  no `with` or `where`) take the rest, as `else` does; over a `T?` they take the rest
  inside, not `none`. `where` on `else` or `_` is refused (P0717), and a pattern inside
  a case's value can't bind a unique value (P0719) [lang-core-1; decided by the owner,
  2026-11-20, accepting the provisional call].
- A case's values may have defaults (`failed(reason: Fail = .other)`), so `.failed` is
  `.failed(.other)` [decided under the owner's delegation, 2026-11-16].
- `==` compares assets by their key, and entities (an `Entity?` with an `Entity` too) by
  their lasting ids [decided under the owner's delegation, 2026-11-16].

## Finding things

- Queries name what they want by component, and the engine answers from its indexes:
  `entity.nearby(Enemy, within: 12m)` returns the closest first, plus `world.all(Enemy)` and
  `world.count(Enemy)`. Results are already typed (`[Entity with Enemy]`) [T1].
- Built so far: `world.all(X)` and `world.all(X, within: distance, of: place)`, where `X`
  is a trait or a component of the mod: nearest first when a place is given, in id order
  when not. For a trait the result is a list of things, found in every loaded mod that
  offers it, with or without a dependency between the two [decided under the owner's delegation, 2026-11-14].

## Failure

- A function that can fail says so in its signature, and with what:
  `-> Item fails BuyError`, or `fails NotEnough` when it gives nothing back. The error is an
  ordinary enum. `fail .gone` stops the function with that reason [A1].
- Callers must handle a failure; dropping the result is an error. There are three ways:
  - `match` every case: the success is a type arm (`kind: Item =>`), and a match on a
    failure must be complete;
  - `??` as "or else", the same as for `none`: `?? return`, or `?? fail .bag_full` to
    substitute a reason;
  - `try`, which passes the failure up unchanged.
  After `try x` or a wait, `??` handles what it gives (see "Time and waiting").
  `if let` takes the success alone. It is checked as the `match` it means: a success arm
  and `else` [built 2026-11-16].
- Use `Type?` when there's nothing to explain, and `fails` when the reasons differ. Event
  handlers can't fail; they handle failures themselves.
- An action the host refuses fails the run at the call when the refusal can be known
  then (the mod lacks the permission, the target is not its own): the run is undone
  and the problem names the line and the reason. A refusal only the host's later
  apply step can see (the target went away in between) is reported in the script log
  as a warning, since the run that asked has already succeeded
  [decided under the owner's delegation, 2026-11-10].
- Every host call's answer is read: a refusal fails the run at the line, with what was
  refused and the engine's reason. One answer is not a refusal: a sound the engine drops
  because the tick's sound budget is spent. The call returns normally, the handler's
  changes stand, and nothing is logged for the drop, so a dropped sound never undoes
  gameplay [decided under the owner's delegation, 2026-11-13].
- A pause the engine refuses is the engine's to report: it cancels the task and names
  the refused wait. The compiled code undoes the stretch just resumed and returns, so
  one refusal is one problem and the task gets its clean-up resume. The rule behind
  both: the compiled code fails the run for a refusal unless the engine has already
  reported that refusal as the task's own
  [decided under the owner's delegation, 2026-11-14].
- When the engine refuses a find or a read because the mod has asked too much in one
  tick, or of too large an area, the failed run says that in the compiler's own words,
  not the engine's `too-large` [decided under the owner's delegation, 2026-11-14].
- What a mod may raise is capped by the engine: an event's arguments at 4,096 bytes,
  and for one mod in one tick half an inbox of events (4,096) and 1 MiB of arguments.
  A raise past either is a refusal and fails the run at that raise
  [decided under the owner's delegation, 2026-11-13].
- Write failing functions check-first. It is reliable, because nothing runs between a check
  and the action (M2) [A2].
- Undoing is the safety net. A function that fails leaves no trace: its changes, and those
  of everything it called, are undone. That includes state, spawns, despawns, mail and
  started tasks; queued messages and sounds are dropped. Lines it printed still show in
  the script log, marked undone. A failure that is handled undoes the failed call together
  with the work of its arguments: the arguments and the call are one nested run, undone
  together. So `nest.put(beak.take()) ?? return .failed(.full)` leaves the stack in the
  beak. The rule is the same however the failure is handled, with `??`, `match` or
  `if let`; with `try` the whole function is undone anyway [decided by the owner,
  2026-11-16; amends A2's "a failure that is handled undoes only the failed call"]. A
  run stopped by fuel metering is undone back to its last `wait`. A paused call whose
  stretch fails or runs out of fuel is then cancelled at that wait: it is resumed once
  more, on a fresh grant of fuel, only to stop, so its `defer`s run, innermost first,
  and it ends. If that resume fails too, the call is dropped and the problem says so;
  the function's other paused calls go on [guest-runtime Q1, accepted 2026-11-10; as
  built in the engine `cf51a64ea5`: `manifold-server-state/src/guest_tasks.rs:680-740`,
  and the rerun at `manifold-wasm-host-core/src/orchestrator.rs:1982-1986`, which comes
  in the same tick unless the task system has rerun eight times (`journal.rs:112`); held
  by the engine's
  `a_failed_resume_cancels_its_task_and_a_second_failure_drops_it` and the compiler's
  `a_refused_pause_is_one_failed_resume_and_the_task_cleans_up`].
- A predicted run (P2) follows the same rule on both machines. When it fails on the
  server, nothing it did happens and the presser's copy is undone; when it fails only on
  the presser's machine, nothing shows until the server's answer. No `defer` runs in
  either case [A2, P2; agreed with the script-host-predicted engine spec, 2026-11-09].
- A function that can fail can't `wait`, so its half-done state is never seen.

## Entities, players and teams

- The only built-in kinds are `Entity`, `Player` and `Team`, plus the scopes `World`,
  `Realm` and `Experience` (O8). Everything else is described by components:
  `Entity with Effects`. Creators name combinations with type aliases
  (`pub type StoneCritter = Critter with Stone`). Blocks are not entities [F6; the scopes
  added with the script-host-access engine spec, 2026-11-10]. (Not built yet: type
  aliases don't parse, P0101.)
- A `Player` where an `Entity` is wanted means the player's body, wherever a value
  flows: a call argument, a `let`, an assignment, a `return`, an `if` or `match` value,
  `??` [decided under the owner's delegation, 2026-11-11].
- Until the base library is written in Patina (it needs lists of players and teams),
  the pieces the examples use stand in: the Manifold prelude gives `Team` as two sides
  (`red`, `blue`), the team kind `Side`, and `Zone.only_team` (the 6 m cube around the
  placed thing a `Zone` setting points at; a player's side follows the order the host
  lists players in); `Scoreboard` and `Sides` are Patina in the test mods
  (`tests/mods/patina-koth/scripts/scoreboard.pta`), which the ladder also compiles
  examples with. They go when the base library comes
  [decided under the owner's delegation, 2026-11-11].
- A component every player's body carries needs no `with` on a `Player`: the
  experience's player archetype (its data: `data/player/designate.ron` and the
  archetype it names, with the patches other mods make to it) says which, so
  `caster.Effects.apply(…)` checks when the base library gives every player Effects.
  The base library's Cooldown and Effects stand in as Patina too, in the frost staff's
  test mod (`tests/mods/patina-frost/scripts/`), which the ladder compiles the examples
  that name them with [decided under the owner's delegation, 2026-11-11].
- `world.spawn(…)` gives the new entity at once, so the run can keep it in a var or pass
  it on, but the entity exists from the next tick: reading its components before then
  gives nothing. A failed run spawns nothing.
- A call that gives nothing, on an entity spawned in this run, is made when the entity
  exists (the next tick), in the order written; anything that needs an answer from it
  fails the run at that line, wherever the call is written: in the function that spawned
  the entity, or in one of the component's functions it was handed to as an `Entity`
  parameter, or on an `Entity` `var` it was put in (built since
  m3-waiting-calls; before, only the spawning function's calls were held). An entity spawned this tick and put in a `var` reads back in that tick as still
  to come and, if it never came to be, later as `none` [decided under the owner's delegation, 2026-11-14].
- `Entity with Enemy` also has everything Enemy needs, including what those components need.
  Outsiders use the component's name (`foe.Health`); the names a component gives its
  needs are private. An entity has at most one of each component, and needs share it. If
  a component stops needing something, every script relying on it gets an error on save
  [T8].
- A team is a group of players with components of its own. The word is for developers;
  each experience decides what players call it. A team's components say what kind it is,
  a player can be on several teams at once, and each kind sets its own rules, such as one
  per player. Membership is the team's own state, so only its components change it.
  `player.team(Guild)` finds one, and `sync(Party)` shows a value to players who share a
  team of that kind. The base library ships Party, Guild and Side [M6].
- A team holds its players by their lasting ids, so offline members stay members, and a
  `Team` value is the team's lasting id, safe to keep in state. Joins, leaves and
  disbands are drafted like block edits: the run sees its own changes at once, and a
  failed run undoes them. A team created in a run can't be used by that run; it exists
  once the run succeeds [M6; agreed with the script-host-access engine spec, 2026-11-10].
- `if let x: T with C = v` narrows a player or an entity that is always there to one
  that carries `C` [decided under the owner's delegation, 2026-11-15].

How reach-1 reached the engine's calls [built 2026-11-20; each call below PROVISIONAL,
owner to confirm, with its alternative]:
- **`entity.damage(amount, kind: @damage_type, by:)`, `entity.heal(amount, by:)` and
  `entity.apply_effect(@effect, for:, by:)`** are the engine's damage pipeline, which the
  base library's `Health` and `Effects` are written on. They are an entity's members,
  server code's and a change (predicted code puts them in `server { }`, and a score can't
  call them), checked at the call and sent when the run succeeds. `by:` is an `Entity?`
  on all three (who dealt, healed or applied it; none is the world's), and an effect's
  level is 1. The alternatives: names only the base library reaches; a level to give.
- **`camera` in client code** is this machine's camera this frame: its `position`,
  `forward`, `up` and `fov` [P6]; its aspect, viewport, mode and controller aren't read.
  In server code it is P0859. The alternative: all of the engine's camera view.
- **Every name of the engine's `host.json` is bound, reached or listed** in
  [host-api.md](host-api.md), each listed one `left out` or `waits` with why, and a test
  holds it. A "left out" row marked PROVISIONAL is reach-1's call; its alternative is to
  bind the name.
- **Team changes and a player's teams of a kind** are built: see client-team, below.

How client-team reached the team calls [built 2026-11-21 on the engine's reach-1 E1 and
E2; each call below decided within the rules while the owner was away, owner to
confirm, with its alternative]:
- **`team.join(player)` fails with `TeamError`** (`.gone`, `.already_member`,
  `.one_per_player`, `.too_many_teams`): the engine refuses at the call, through the
  run's own changes, every join its commit would refuse. **`team.leave(player)` and
  `team.disband()` give nothing**: a team that is gone is nothing to leave or end, and
  any other refusal fails the run. The alternative: all three failing with `TeamError`.
- **Only a team kind's component changes a team's members** (M6's "only its components
  change it"): the code of a component whose key is a declared team kind (P0871). The
  alternative: only the components on the team's own entity, which the build can't know.
- **No `needs "team.manage"` mark**: an experience's game modules hold the node by
  default, so the build doesn't ask `mod.toml` for it; another mod's run is refused by
  the engine at the call. The alternative: mark it, and every game module lists it.
- **`player.teams(Party)`** is every team of the kind the player is on, in join order,
  a realm-scoped kind's in every realm (`teams-of-kind`). Every team of any kind
  (`Player.teams`) is left out: no decision asks it.
- **A team made from a script** is `world.create_team(kind, in_realm_of: player)`: a
  team of `kind` in the realm the player is in (for a kind scoped to a realm), else the
  experience's. It gives back the team's lasting id, reserved at the call; the team
  exists from the next tick, and the run that made it doesn't see it, so a join waits
  for a later run. No script hears `Team.created`: the code that made the team holds its
  id [base-lib-4 on the engine's E14, batch P; replaces "isn't built", whose alternative
  was `on team_created(team:)` heard on the world's carrier].

- **What a player may do** (TIER-2 A2): `player.may("node")`, `player.is_admin` and
  `player.limit("name")` are the engine's `permissions` calls by the player's
  connection; client code's same calls answer for `me` alone, from the set the server
  last sent, and fault for another player rather than answer for the wrong one. A
  player not connected holds nothing, rather than failing the run: a game asks about
  players who may have just left. The mod's own nodes and limits are declared in
  `mod.toml` as the engine's own mods declare them, and the build bakes them into the
  component's declarations, where the engine reads them; a node or limit written as
  text that the mod neither declares nor lists is P0442, since asking would always
  answer no [decided under the owner's delegation, 2026-12-02].

## Networking and UI

- State stays on the server unless it is marked `sync` (everyone who can see the entity),
  `sync(owner)` (the owning player) or `sync(viewers)` (players who have a screen open on
  this entity). An auction house's listings are `sync(viewers)`, so players walking past
  don't receive every listing; opening the screen from the server is what lets a player
  see them [C4; `viewers` agreed with the screens-from-scripts engine spec, 2026-11-09].
- Synced values notify clients when they change. Events stay on the server unless they
  are marked `sync` [C9].
- The UI binds to state; scripts never push to the UI [C5].
- Screens are data: a `.ui.ron` file under `ui/screens/`, named like an asset
  (`@game:auction_screen`). A screen binds to synced state by a path that says whose state
  it is: `me`, the screen's subject, `world`, `realm`, `experience`, `team(Party)`, or an
  entity in a list. It can list the lists and maps in state, the entities with a component
  (`all(Score, by: points, desc, first: 10)`) and a team's members. `|` picks the first
  that has the state: the questbook binds `team(Party)|me/QuestProgress.open`, the party's
  progress if the player has one, else their own. Only `sync` state reaches a screen, so
  binding a plain `var` is impossible. The studio's UI editor offers bindings from a list
  [C5; screens agreed with the screens-from-scripts engine spec, 2026-11-09].
- The compiler checks screens both ways, as it does brain files (H2) and data files (Q2):
  a wrong component or var name is an error in the screen file at its line and column;
  binding a var that isn't `sync` is an error whose quick fix adds `sync`; binding a
  `sync(owner)` var under a subject other than `me` is a warning ("only its owner sees
  this"); renaming a var updates the screens; deleting or un-syncing a bound var is an
  error in the script.
- `player.open_screen(@game:auction_screen, on: house)` opens a screen for a player;
  `on:` is needed when the screen's subject is an entity, and must be one with what the
  screen needs (`Entity with AuctionHouse`). `player.close_screen(@…)` and
  `player.has_screen_open(@…)` complete the set. Like `tell`, `open_screen` works on
  anything that has players: a team, the world, a zone. Opening waits for the run to
  succeed and is dropped if it fails (A2). A mod opens its own screens and any of its
  dependencies': a screen has no `pub` (items-screens-1, below).
- `on screen_closed(player: Player, screen: Screen)` runs on the subject's components (the
  entity's; the world's or realm's components for their screens; the team's; the player's
  for `me` screens) whenever a screen the server opened closes, for any reason. Closing is
  how a chest screen hands back a stack the player was carrying.
- On screen, a `Player` shows as their name, a `Moment` as a date and time in the reader's
  format, an amount as its number, an enum by its case name with its values, and a map as
  key and value rows.
- A player's screen reaches the server only through `on request name(player: Player, …)`
  handlers. The engine fills in `player` with the real sender, drops values of the wrong
  type, rate-limits each request (5 a second by default, adjustable), and delivers requests
  to an entity's component only within that entity's use range, or while a screen the
  server opened on that entity is open for the sender, so a mailbox opened from a menu
  works anywhere. A button names its request with the component
  (`AuctionHouse.buy`; in the screen file, `Request("game:auction_house.buy", args: [..])`).
  A `pub fn` is never reachable from a screen. Values a player chose are marked "from a
  player's screen" until checked. Requests return nothing; answers come back through
  `tell` or synced state [A7; screens agreed with the screens-from-scripts engine spec].
- Screens and `client component` code send requests into one queue, so an `on request`
  handler serves both alike, with the player taken from the connection and the same
  checks. Client code sends one with `requests.send(…)` [A7, P6; agreed with the
  script-host-access engine spec, 2026-11-10].
- A request's sender with no written type is a `Player`. A string a request carries is
  at most 256 bytes. A screen sends an int or a case as `U16`/`U32` and a float as `F32`;
  an int may also come as an `F32` that is a whole number, as the engine sends a number
  written in a screen's document and a script's number a screen shows (one with a fraction,
  an infinity or NaN is no int) [A2, 2026-11-30].
  A request whose values do not decode is dropped and marked handled [decided under the
  owner's delegation, 2026-11-15]. The mod's own code says so in its script log, a
  warning at the handler, not a reported problem (items-screens-1, below). A request
  whose `string` isn't valid UTF-8 is refused before the handler runs, with a warning the
  mod's own code writes [built 2026-11-19, N08].
- `player.online` says whether the player is connected. A player kept in a var or a map
  row is kept by id and found when their body is needed
  [decided under the owner's delegation, 2026-11-15].
- Messages use one verb, `tell`, called on anything that has players: a player, a team, the
  world or a zone. `as:` picks the style: `.chat` (the default), `.title`, `.subtitle`,
  `.hint`, or one the experience adds. The engine delivers the message only to the players
  it is for, and the experience's HUD decides what each style looks like. Each player reads
  the message in their own language: variables are translated too, and numbers are
  formatted for the reader. A message is sent as whole text, so `{@game:grapple}` inside
  it shows each reader's own binding. Messages leave when the run succeeds; a failed run
  sends none [M7]. (Built since screens-text-1: a message is the engine's, a key and its
  arguments, formatted on each reader's machine. A time of day reads `HH:MM` for everyone
  and a quantity as its number and unit; a bool never goes in text, P0328: the owner's
  decisions of 2026-12-04, built at text-areas.)

How items-screens-1 built screens, requests and client code's looks [built 2026-11-20;
each call below PROVISIONAL, owner to confirm, with its alternative]:
- **Screens from scripts** [C5]: `player.open_screen(@s, on:)`, `close_screen(@s)` and
  `has_screen_open(@s)`; `team.open_screen` and `world.open_screen`; `me.open_screen` and
  `me.close_screen` in client code open and close on this machine at once. The screen is
  written out (P0870), so what it is about is known at the call: a screen about an entity
  is opened `on:` one (P0866), and one about anything else takes no `on:` (P0867); a
  screen about a team opens only on the team (P0868), never from client code; a screen
  about a block isn't opened from scripts (P0869). A dependency's screen needs no `pub`.
  `close_screen` gives nothing back. The alternatives: a screen chosen at run time and
  checked by the engine; `pub` on screens; `close_screen` saying whether one was open.
- **A screen about a block** (a chest's own block component) is the block's: the engine
  opens it when a player uses the block, and a script will open it `on:` the block, as
  one about an entity `on:` the entity (built since screens-text-1, below; P0869
  elsewhere): the engine takes a block cell as a screen's subject (engine `cf51a64ea5`:
  `manifold-wasm-abi/wit/ui/screens.wit` `screen-subject.block`, passed on by
  `manifold-server-state/src/script_host/screens_port.rs:42`) [decided 2026-11-20 from
  the code, writing criterion 7's notes, closing the still-open item; the alternative:
  only the engine opens a block's screen, on use].
- **`on screen_closed(player:, screen:)`** is heard on what the screen is about: an entity's
  or a team's screen by its lasting id, a world's screen on the world's carrier (by the
  mod's own knowledge of its screens), anything else on the player's body. The
  alternative: every close heard on the player's body.
- **`requests.send(Component.request, values…, on:)`** from client code [A7, P6]: the
  request is the mod's own component's (P0863) and handler's (P0864), named written out
  (P0862); its values go by their names, and `on:` is the entity it is about, this
  component's own when left out. A record of a kind of data isn't sent from client code
  yet (P0865). The alternative: the request named by a string.
- **A dropped request** is said in the mod's script log, one warning text at its handler,
  not a reported problem. The alternative: a `report`ed problem.
- **A server `on release`'s `held`** comes through the press's relay, a tick after the
  release. The alternative: wait for the engine to deliver a release directly.
- **`world.trace(from:, to:, hits: = .anything)`** gives the nearest `Hit?` on the segment
  [P5]; in predicted code it goes inside `server { }`.
- **Client code's looks** [P6]: a `Colour` is a named colour (`brass`, the rope's and the
  default, `white`, `black`, `grey`, `red`, `orange`, `yellow`, `green`, `cyan`, `blue`,
  `purple`, `pink`) or `.rgb(r, g, b, alpha: = 1.0)`, fixed sRGB, not the player's theme.
  Every shape takes `colour:`, `width:` (screen pixels, 2 when none, held to 0.5 to 64)
  and `on_top:`. `draw.text(words, at:, colour: = .white, size: = .body, on_top:)` draws one
  centred line; words past 256 bytes, and a frame's labels past 128, are left out. The
  alternatives: the theme's colours; widths in metres.
- **Sounds, particles and shake in client code**: `entity.play_cue` plays on this machine
  only (volume and pitch 1), though in a plain function client code calls it is still the
  server's sound; `entity.play_particles(@fx, at:, facing:, scale:)` names a particle
  file's key; `camera.shake(strength:, for:, rate:, at:, within:)` is 15 Hz and 16 m when
  none, scaled by the player's own setting. Each is P0860 in server code. The
  alternative: client sounds by a call of their own.
- **A cue client code keeps** [P6; decided by the owner, 2026-11-21; built by
  tags-and-cues]: in a client component, `play_cue` (and `play_particles`) gives the
  `Cue` it played, kept in a client component's var (`var hum: Cue? = none`) and stopped
  with `hum.stop()` or `hum?.stop()`. Elsewhere a cue can't be kept: a server component's
  var is P0407, keeping server code's `play_cue` P0303, and `stop` there P0860. `Cue` is
  a new kind of host value, a handle the host gave this machine (an int; 0, a refused
  cue, is `none`). "A client-side var" is a client component's var: no `client var`
  keyword [the representation, `play_particles` and the var's place decided under the
  owner's delegation, 2026-11-21; the alternative, a `client var` in a server component,
  would put a machine's own value in the server's component].
- **Built since (items-1):** item behaviour (O6); `item.id` (`ItemId`) since item-id
  and base `Cooldown`'s `per: .item`, the item's own time, since cooldown-per-item (both
  2026-12-04, in Items below). HUD values, Local actions
  and `entity.input` are built (client-team, below), and `requests.send` runs end to end.

How screens-text-1 built block screens, text for each reader and countdowns in text
[built 2026-11-21; each call below decided under the owner's delegation, with its
alternative; the engine asks E1-E7 in the screens-text-1 engine asks]:
- **A block's screen opens `on: block` from its own code** (`player.open_screen(@k, on:
  block)`, P0869 anywhere else). The alternative: `on: pos` from any code, which needs a
  space and a way to name a cell's component outside its run.
- **Its document's `with:` names a component the mod's blocks need, by the engine's key**
  (`game:jar--public`; P0601 otherwise), and `subject/<key>.<var>` is checked against its
  vars (P0602, P0603). The alternative: a Patina-side name the build translates, which
  makes the document differ from what the engine reads.
- **A block's screen binds its `sync` component; `sync(viewers)` waits for blocks and
  entities together** (P0406). The alternative: `sync(viewers)` for blocks alone now.
- **`on screen_closed` on a block is a block event**, built on the engine's E3 (a block
  screen's close is queued to the cell, whole space, by the engine's block events) [decided
  under the owner's delegation, 2026-12-04]: it runs on the cell's type at the close, not
  the one that opened it (a cell changed since hears it as what it is now); it runs as
  the mod (`By::Nobody`), since a close may be the server's or the player leaving, and
  the player is a value; a build for an engine without `block_screen_closed` refuses it
  naming the feature. The alternative: the glue routing the broadcast `ScreenClosed` by
  cell, which needs the space the broadcast truncates.
- **A `text` value is the engine's `LocalizedText`**, a key and its arguments, at run
  time. The alternative: a string translated where it leaves (a `tell`), which loses
  the words kept in a var, an event or a screen.
- **A literal's key is a hash of its words** (`<mod>.text.t<8 hex>`), and the build writes
  the mod's catalog (`locales/en/patina-text.ftl`). The alternative: keys by file and
  line, which change at every edit and lose their translations.
- **Its variables are named for what they show** (`$petals`, `$winner_name`). The
  alternative: positional `$0`, which tells a translator nothing.
- **A float and a `time` go in text**, a `time` as a span for the reader (the countdown
  in text, fixed when sent); a distance, a speed, a rate and a bool stay P0328, and text
  put into a `string` is P0328 too. The alternative: every quantity as a number of its
  unit, "3.5" with no unit.
- **A text setting and a data file's text (a quest's title) are shown as written for
  now**, as the engine's `plain`. The alternative: keyed by their words now, which needs
  the data files' words in the link step (the follow-up).
- **A text printed shows its key and arguments** (E5). The alternative: the module
  carrying its texts' words to render them, which costs every mod that prints.
- **A text var's kind is the engine's `List(U8)` with the role `Text`**, so a screen shows
  it translated; its part's persist version rises. The alternative: keep `String` and
  convert old saves by guessing their form.
- **An enum case's name is translated**, a message of the catalog. The alternative: shown
  as written.
- **A countdown's data is a `Moment` var, and its look is the screen's** (a live one asked,
  E4); in text it is a span fixed when sent. The alternative: a `Countdown` type, which
  duplicates `Moment` and still needs the client to redraw.
- Not built: a live countdown on a screen (E4); data text keyed; a time of day for each
  reader. Built 2026-12-04 (lang/block-items, on the engine's E2 and E3): a block's screen
  opened in the run that first writes its record; a block's screen's close.

How client-team built input and HUD values [built 2026-11-21 on the engine's
items-screens-1 E1 to E4; each call below decided within the rules while the owner was
away, owner to confirm, with its alternative]:
- **A HUD value is a client component's var** [P6, D7]: kept on the entity on each
  machine, so a HUD layer or a screen there binds it as it binds a synced var
  (`Bind("me/game:scope.zooms")`), and the screen check accepts it. No new word. The
  alternative: `hud var`, so only the vars marked so bind.
- **Client code hears this machine's presses** [P1, P6]: `on press(@a)` and
  `on release(@a)` in a client component, Local and Simulation actions alike, on the
  player's own body, once per input tick: a client tick's system of its own, reading the
  engine's action states. They are given nothing (P0517), are never predicted (P0516),
  and can't draw (they set a var `on frame` draws). The alternative: run them in the
  frame system, which would keep the last input tick it acted on in a var of its own.
- **`me.input.held(@a)` and `me.input.value(@a)`** in client code read this machine's
  own action states; another player's or entity's input reads nothing held. The
  alternative: refuse `input` in client code on anything but `me`.
- **`entity.input.held(@a)` and `entity.input.value(@a)`** in server and predicted code
  read what the server played for the body this tick (the presser's own body in
  predicted code). `player.input` is their body's. `value` is a `Vec3`, each axis -1 to
  1 of a metre. A Local action outside client code is P0514, and a button's value
  P0515. The alternatives: a value of plain numbers; a button's value as the engine
  gives it, 1 when held.

How tier 1 bound input contexts [built 2026-11-24 on the engine's `0d694b25df`; the
owner decided that contexts stay data and code only switches them; each call below
decided within the rules, owner to confirm, with its alternative]:
- **A context is an `InputContext` asset**, `@game:placing`, checked at the build
  against the `id`s of the mod's and its dependencies' `data/declarations/contexts.ron`
  as an action's key is against `actions.ron` (P0601). The alternative: a plain
  string, checked only by the engine when it is pushed.
- **`me.input.enter(@c)`, `leave(@c)` and `in(@c)`** on `Input`, client code only
  (P0860 in server code). `in` is a member name like any other: the parser reads a
  word after `.` as a name, as `Ease.in` already is. They act on this machine's input
  whichever entity's `input` they are called on. The alternatives: `active` for `in`;
  refusing them on anything but `me`.
- **A refused `enter` is reported and ends the handler**: the engine's reason, our
  words for it and the context's key are a problem in this machine's script log with
  the line (`diagnostics.report`, as a client fault is), and the handler or frame
  returns there, as at a fault. No client call had a `fails` type, a shake's refusal
  is silent, and a screen's would fail the whole run; this is the one client fault
  path, so a switch that didn't happen says why. The alternative: a `fails` type the
  code handles.
- **`me.rumble(low:, high:, for:)`** is bound though no host plays one yet: the strengths
  held to 0..1 and the time to a `u16` of milliseconds, the answer not read. The
  alternative: leave it unbound until a host rumbles.

How tier 1 bound the camera's controls [built 2026-11-24 on the engine's `0d694b25df`;
each call below decided within the rules, owner to confirm, with its alternative]:
- **`camera.mode`** is a `CameraMode` of all five of the engine's view modes, the
  third-person ones included. **`camera.set_mode(m)`** takes the same type; a
  third-person mode, which the engine can't be asked for, is refused by the compiled
  code with words of ours, as an engine refusal is reported. The alternative: two
  enums, one of the modes code can ask for.
- **`camera.move_to(place, yaw:, pitch:, fov: angle? = none, over: time = 0s)`**:
  `yaw` and `pitch` were required, since the camera's own can't be worked out exactly
  from `camera.forward` without trigonometry the language lacks. **Now `yaw: angle? =
  none, pitch: angle? = none`**, the alternative named here: one left out keeps the
  camera's own, which the compiled client code works out from the frame's forward with
  an `atan2` of its own (to the last bits of an `f64`; client code only, nothing in the
  tick). The language still has no `atan2`: this is the glue's. Chosen over a
  `look_at:` form, which the decided syntax doesn't name and which can be written with
  angles; looking straight up or down the yaw kept is 0. Circuit's gap ("`move_to` needs
  both") [decided under the owner's delegation, 2026-12-04]. Angles pass through
  as the engine's (yaw 0 looks north, -z, positive turns left; pitch positive up); `fov`
  is held to 10..150 degrees and `over` to 10 s. The alternatives: a compass yaw
  (clockwise from north); optional angles once the language has `atan2`.
- **`camera.set_fly_speed(speed)`**, a call: the prelude has no host member code
  assigns to. The alternative: `camera.fly_speed = 20m/s`, which needs one.
- **A refusal** is reported and ends the handler, as a refused `enter` is.

How tier 1 bound a ray from client code [built 2026-11-25 on the engine's `59eb7a6b93`;
each call below decided within the rules, owner to confirm, with its alternative]:
- **`camera.trace(toward:, within:, hits: Hits = .anything) -> Hit?`** gives a server
  trace's `Hit`, so an author learns one ray: its `point` (worked out from the engine's
  distance along the direction made one long), its `distance`, and its `entity`. The
  engine's block and face are not given: a server `Hit` carries neither, and
  `pointer.block`/`pointer.face` are the pointer's. The alternatives: a client hit type
  of its own with the block and its face; or `Hit.block` and `Hit.face` on both sides,
  which needs the server's trace read wider too.
- **`hits:` as on the server, but a block always stops a client ray**: the engine tests
  blocks on every ray, so `.entities` gives `none` when a block is nearer than any
  entity, and `.blocks` leaves entities out of the engine's test. The alternative:
  refuse `.entities` in client code.
- **`pointer.entity(within:) -> Entity?`**, the one question a component's client code
  asks of the pointer ("is it on me"), over the same engine call. The alternative:
  `pointer.trace(within:, hits:) -> Hit?`, of which code reads `entity`.
- **A hit's entity is this machine's handle twice**, as every entity value of client
  code is (`entity == me` compares them), so `hit.entity == entity` and the hit is
  usable wherever client code takes an `Entity`; the engine's durable id is not read.
  The alternative: the durable id as the value's second half, which would equal no
  other client entity.
- **No skip of the local player's own body**: the engine never tests it (only remote
  players' boxes and the entities it animates from the server's state), so nothing of
  ours is needed; recorded in limits.md. The alternative: compare each entity hit with
  `me` and cast again past it, should the engine ever test the local body.

How tier 1 bound moving a player [built 2026-11-25 on the engine's `59eb7a6b93`; each
call below decided within the rules, owner to confirm, with its alternative]:
- **`to` is the feet**, where `player.position` reads them, and the place given back
  is the feet too. The engine takes the eye and its offset is the body's (a model's
  eyes socket, a crouch), read by no host member, so the compiled code measures it: a
  first move to `to` plus a standing eye (1.62 m), the feet read back, and a second
  move with the measured offset when that wasn't it. Exact, at the cost of a second
  move for a body whose eye isn't 1.62 m straight up. The alternatives: `to` as the
  eye, as the engine has it (`eye:`); or one move with a fixed 1.62 m, off by the
  body's difference; or an engine member that gives the offset.
- **Without `yaw:` and `pitch:` the player keeps looking the way they were**: the
  body's row (`read-entities`), read before the move. The alternative: north and
  level, which turns every player moved without a look.
- **`enum TeleportError { away, no_body, unloaded, no_room }`**: `away` as a player
  who is away is said elsewhere (`player.online`), `unloaded` as `EditError` says it.
  `invalid` and `not-permitted` fail the run in the engine's words. The alternatives:
  the engine's names (`unknown_peer`, `not_loaded`); or `not_permitted` as a case.
- **The move happens at the call and stays**: the engine's effect is `kept`, so a
  later failure in the run doesn't undo it (limits.md says to move a player last).
  The alternative: queue the move to the run's success, which could give back no
  place and no `TeleportError`.
- **`needs "entity.teleport"`**: the node that moves any connected player, held at the
  build (P0445). The alternative: accept `entity.teleport.self` too and leave the
  refusal to the engine.

How tier 1 bound what the player would use [built 2026-11-25 on the engine's
`edb445040a`; each call below decided within the rules, owner to confirm, with its
alternative]:
- **`me.would_use: Use?`**, a prelude struct `Use { prompt, action, needs_hold, hold }`,
  so `if let use = me.would_use` reads it whole. The name `Use` agrees with an entity's
  `on use`, which is the use the server then decides. The alternative: a host type with
  members, as `Hit` is, which a struct's plain fields don't need.
- **`use.prompt` is a `string`**, the engine's words as the game's data wrote them: the
  engine says only "a catalog key or text", so the compiled code can't tell which, and a
  `text` would claim a translation it can't give. A HUD var of `string` holds it as is.
  The alternative: `text`, as the engine's `plain` words, showing a catalog key
  untranslated; or a catalog key looked up, when the engine says it is one.
- **`use.action` is an `Action`**, the engine's key as an asset value is (`use.action ==
  @game:use`). The alternative: a `string`, which compares with no action literal.
- **`use.needs_hold: bool`**, not a `time`: the engine gives the hold in ticks, and
  client code can't read the tick rate (`world-time.tick-rate` is server code's). The
  alternative: `hold_time: time` once the client is given the tick rate.
- **The volume's index isn't read**: nothing in the language names an entity's usable
  volumes. The alternative: `use.volume: int`.

How tier 1 bound the player's device [built 2026-11-25 on the engine's `edb445040a`; each
call below decided within the rules, owner to confirm, with its alternative]:
- **`me.device: Device` and `me.gamepad: Gamepad?`**, the view's `prompt_device` and
  `family`, the pad's families named plainly (`switch_pro`, `joycon_pair`, `joycon`,
  `other` for the engine's `NintendoPro`, `NintendoJoyConPair`, `NintendoJoyConSingle`
  and `Generic`). The alternative: the engine's names.
- **A number past the cases reads as the first `Device` and as `Gamepad.other`**: the
  view's fields are bytes, with no case list in the engine's description for the build
  to check against (as `camera.mode`'s `CameraModeWire` is checked: its read passes the
  number through, which that check makes safe), so the read holds them. The
  alternative: end the frame, as an absent view does, which would blank a HUD on a newer
  engine's new device.
- **An absent view ends the run** at the first read, as `camera` and `pointer` do.
- **`on device_changed(to: Device)`** is the compiler's own event, raised in the frame
  system from the view: the device is looked at once a frame and kept in a global of the
  module; a frame whose device differs from the last one seen runs every carrier's
  handler, before that frame's `on frame`. Not on the first frame seen, not while there
  is no view, not on a change of pad alone, and not across a reload (the global starts
  over). It can't draw, as a press handler can't. The alternatives: the engine's own
  input events (`input.take-events`, its device change), which are not on the script
  list; or no event, an author comparing `me.device` with a var of their own each frame.

- **A notice is client code's** (TIER-2 A3): `me.notify(text, level:)`, over the
  engine's `client-ui.notify-bytes` (a `text` is the engine's message already, so a
  notice is translated as a `tell` is). Server code keeps `tell(as: .hint)`; a notice is
  for what only the player's machine knows. The interface's other calls open UIs written
  as code, which Patina doesn't make, and are left out [decided under the owner's
  delegation, 2026-12-02].

- **Protected areas** (TIER-2 A7): `world.protect` and `unprotect` read the mod's
  whole set from the engine and set it again, since the engine replaces a mod's set
  whole; a protection is keyed by its area (the same shape and values replace, a
  different one adds), not by a handle the script keeps. Spheres and columns go to the
  engine as boxes (runs along `z`, merged up `y`). The engine gained `protections-of`,
  and the bytes pair `protections-of-bytes`/`set-protections-bytes` so a reason is a
  `text` [decided under the owner's delegation, 2026-12-02].
- **Protections outlive a restart** (TIER-2 A7): the engine saves them with the world
  and restores them when it loads; `world.protect(…, until_restart: true)` keeps one only
  while the server runs, for one tied to something a restart ends. Saved is the default,
  and suits a round's seal: its paused call is saved too, carries on after a restart and
  lets go of the seal itself. They are kept by the engine, not by Patina:
  Patina has no saved place of a mod's own short of a world component, and every mod,
  in any language, gets it [owner, 2026-12-04]. The alternative: the compiler adding a
  hidden world component to keep them and protect again when a world opens.

- **The calls criterion 2 waited on** (reach): each is the engine's call as it stands,
  named as a script reads it. `entity.remove_effect(effect)` ends every instance of the
  effect, as the engine's op does; it takes no level and no count. `entity.stat(of:)`
  is one entity's final value of one stat, a `float?`: `none` when the entity has no
  such stat or is gone (the engine's NaN), and a key the game has no stat of fails the
  run, as an unknown effect does. It is server code's: the player's machine reads no
  stat, so predicted code reads one inside `server { }`. A list's stats in one call
  (the engine takes many entities and stats) is not written: a loop of `stat` reads
  what a script needs. Client code's `crosshair.block` and `crosshair.place` are the
  engine's cursor target: the block breaking acts on and the cell placing fills, named
  after what the player aims with, not the mouse (`pointer` is the free cursor's). With
  nothing in reach, or before the engine has one, each is `none`, and the run goes on;
  server code is refused them (P0859). The engine's `call_each` is the loop
  `for t in found { t.tick(3) }` that lists-seams S6 built: the owner's batch call
  (`specs/trait-calls.md` B1) is that loop, and no form of its own is written [decided
  under the owner's delegation, 2026-12-04].

- **`world` is the code's own world** (O8, reach): `world` and `realm` are the world
  and realm of the entity the code runs on, as the engine's `space-of` says, and what
  reads them follows (`world.space`, `world.players`, `world.carrier`, a query's
  region, `world.spawn`, `world.tell`). A world that isn't open has no components:
  `crypt.Waves?.start()`, as a statement, calls when it is open and is nothing when it
  isn't, as `thing?.Comp?.f()` is for an entity; read as a value it is the same limit
  as an entity's (P0908). `world.Waves?.f()` is refused (P0327), since the code's own
  world is always open. `crypt.open_carrier` (an `Entity?`) is bound for it. Client
  code's `world` stays the default world: the player's machine has no `space-of`
  answer; so does predicted code's outside `server { }`, on both machines, so the two
  agree. It costs a mod whose code keeps an entity about 600 bytes once (the
  `world-spaces` import and one lookup, `patina.host.here.space`) and a call per world
  read; block code is in its cell's world and keeps none, and a mod with only blocks'
  and client code asks no one. The byte gates it crossed are re-set at measured plus a
  tenth [decided under the owner's delegation, 2026-12-04].

- **A spawn's first values** (TIER-2 D6): `world.spawn(kind, at: place, with:
  Bug(speed: 2.0))`. What follows `with:` is the component's name and its vars by
  name, as a struct's literal is written; `Bug()` gives the thing `Bug` at its declared
  values. The thing carries `Bug` from its first tick: each var named as given, every
  other var of `Bug` as `Bug` declares it, over any value the prefab's data gave `Bug`'s
  vars, since a component's parts go to the engine whole. Its settings are not named:
  they are the prefab's data. It is the mod's own server component only (the engine
  sets a mod's own components only). The rule of D6 stays: the thing exists from the
  next tick, and can't be asked anything in the run that spawned it. One component a
  spawn; several (a list of components of different types, or a block of assignments
  after the call) is a form the language has no type or statement for, and would be the
  owner's call (the owner chose the list, 2026-12-04: the entry below). The engine gained `EntityOp::SpawnWith` (index 21): spawn-as with a list
  of starting values, each a component key and its whole bytes, laid over the
  template as its instance patch, and checked as the mod's own novel components
  [decided under the owner's delegation, 2026-12-04].

- **A spawn with several components' first values** [TIER-2 D6; the owner's decision,
  2026-12-04]: `world.spawn(kind, at: place, with: [Bug(speed: 2.0),
  Glow(level: 3)])`. Each item of the list is one of the mod's own server components,
  written as the single form writes it; the single form `with: Bug(…)` stays. This
  replaces "one component a spawn" in the entry above.
  - How it is checked and built [decided under the owner's delegation, 2026-12-04]: an
    empty list is P0332 (leave `with:` out instead), an item that isn't a component's
    values is P0332, a component given twice is P0333 (give it once with all its vars),
    and each item's vars follow the single form's rules. The components start in the
    list's order, each as the single form starts it. The engine needed nothing new:
    `EntityOp::SpawnWith` already carries a list of starting values, one a component's
    part, at most 64; a list whose components have more than 64 parts between them is
    refused when the mod is built. The call's arguments carry how many components,
    each one's index and mask, then their values, so a list of one is the single form's
    code; no byte gate moved.

- **A hit's region is a key** [P5; the owner's decision, 2026-12-04]: `Hit.region` is a
  `HitRegion?`, an asset key of the rig's hit region (`@base:head`), not an index into
  one model's region table; and where an exact hit landed is heard through `Vitals` as
  `on vitals.hit(region: HitRegion, by: Entity?, killed: bool)`, the engine's
  `hit_region` event, straight after the hit's `damaged`.
  - What it is built on [decided under the owner's delegation, 2026-12-04]: the engine's
    trace answer (`TraceHitWire.region`, and gameplay's `reaction::Hit.region` on both
    machines) carries the region's key where it carried the index; the `trace-hits`
    payload changed in place (contract track 0.2 is unreleased), so a mod built before
    reads a trace's answer wrong and is rebuilt. A `HitRegion` is an asset of kind
    `hit_region`: the namespaced values of a skeleton profile's `regions:` and of a
    model's `body_regions:` (the driver reads both from a mod's `assets/` and its
    dependencies'), so `@base:head` names base-humanoid's head, and a model's content
    region (`@mymod:tail`) its own. It is server and predicted code's, as `normal` and
    `block` are (both machines name it alike); client code's `camera.trace` has none
    (P0854). The event is heard through `Vitals` with `died`, `damaged` and `healed`,
    never as a plain `on hit` (T7), and a handler names as many of its three values as
    it wants, in order. A `Hit` kept across a `wait` before this has another shape
    (its region was added), so a frame kept by an older build is not resumed as one.
  - Not built: base-vitals' `Health` does not re-raise the hit (`on health.hit`); a
    game hears it on `Vitals` itself. And no Patina call deals an exact hit (one with a
    region): `entity.damage` is area damage, so a script's own damage raises no hit
    region; weapons and abilities that trace do. Either is a new form, and the owner's.

- **Area shapes and edits** (TIER-2 A6): `Area` gains `sphere(centre, radius:)` and
  `column(base, radius:, height:)` as cases, so a kept area is still one value and
  saves by case; the shapes are integer cells (`dx² + dy² + dz² <= r²`), not
  distances, so every machine agrees on a cell. The 32,768-cell cap counts a shape's
  bounds, the work a read or an edit does, not the cells it holds. `undo:` is a
  literal because it decides the wait's type (`int` or `Edit`); an `Edit` is a plain
  struct with the engine's job id in it, since the engine refuses a revert of another
  mod's job. A revert is one engine transaction that fails whole on a changed cell
  (`conflict`), never a partial undo. `world.replace` takes `undo:` too, as the same
  engine call does. The engine gained `world-edit.edit-area` (a mask of a box's cells,
  a replace, an undo record kept in the mod's world storage) and `revert`; on an engine
  without them a plain box fill still links onto `fill`. `world.place(@blueprint)` is
  left out: blueprints are the editor's data, and the engine has no blueprint asset
  it can place; that needs the owner's call [decided under the owner's delegation,
  2026-12-02].

- **The day** (TIER-2 A5): `world.clock.day` counts from 0, as the engine's `/time`
  does, not from 1; a game that shows "Day 1" adds one. `day_length` is the planet's
  declared length, not divided by the time scale (a scale is an admin's tool). A time
  of day has four names (`.midnight`, `.dawn`, `.noon`, `.dusk`), the sky's quarter
  points; `set` takes any time of day, and keeps the day. The engine gained
  `world-time.day-of` for this, and `sun-of`'s day fraction now reads the world clock
  that `set-time-of-day` writes [decided under the owner's delegation, 2026-12-02].

- **An analytics event's fields are its call's labels** (TIER-2 A4):
  `analytics.emit("wave.end", wave: 3, won: true)`, not a map or a record. The name and
  keys are checked at build, as the engine's rules have them; the name gets 64 of the
  engine's 96 characters, so a mod id of up to 31 still fits. A unit's number is sent
  as a decimal in its base unit; an enum is not a field (its case's name, as a string,
  is). An event is best effort: a refusal is dropped, not a fault, since analytics must
  never break a game [decided under the owner's delegation, 2026-12-02].

- **A screen compares numbers** (TIER-2 D7, engine): a screen's conditions gain `Ne`,
  `Lt`, `Le`, `Gt` and `Ge` beside `Eq`, each written as `Eq` is, a binding on the left
  and a literal or a binding on the right (`Ge(left: "me/game:wallet.charge", right:
  Bind("o.cost"))`), rather than the proposal's `Ge(Bind(…), Literal(50))` with a
  binding or a literal on either side, so the six read alike. The orderings compare
  numbers only (a script's numbers reach a screen as `F32`); any other pair is false,
  not ordered as text. A side with no value makes any comparison false, `Ne` included,
  so a value not yet received never shows a "differs" row [decided under the owner's
  delegation, 2026-12-04].

- **A screen repeats a row over a synced list of structs** (TIER-2 D8): no new
  mechanism. The engine's `ForEach` already stamps a row per element of a list a
  component syncs, and a struct already reaches it as a record of its fields by name, so
  a `sync var offers: [Offer]` is bound as `ForEach(binding: "me/game:wallet.offers",
  item_var: "o", …)`, each row reading `o.name` and asking with `Bind("o.kind")`. The
  compiler is unchanged; a test pins the part's declared shape, and an e2e draws the rows
  on a player's machine and presses one. Data records read into such a list are the same
  case. A var still starts at a literal, so a list of offers is filled in `on start`
  (Circuit's wallet, from a top-level `catalogue()`). The engine gained a headless read
  of what a screen shows (`screen_parts`: labels, buttons with whether they may be
  pressed and the request a press sends, rows stamped) and a press, for tests
  [decided under the owner's delegation, 2026-12-04].

## Time and waiting

- `as: .title` (and `.subtitle`, `.hint`) is the base library's message style of that
  name (`base:title`); `.chat` is the chat. Which styles exist and how they look is the
  experience's (its HUD layers) [decided under the owner's delegation, 2026-11-11].
- An enum value's `.name` is its case as players read it: `red` is "Red", `in_out` is
  "In out" [decided under the owner's delegation, 2026-11-11].
- There are three clocks:
  - real-world time, `now()`, which keeps going while the server is off;
  - play time, used by `wait` and `on every`, which stops while the server is off or the
    game is paused;
  - time of day, `world.clock.now` and `on dawn` [A8].
- `now()` gives a `Moment`. A Moment plus a time is a Moment, and a Moment minus a Moment is a
  time. Moments are saved as absolute times. The time units include `h` and `d`, but not
  months or years. Moments and times shown to players are formatted per reader. `now()` is
  fixed for a tick, recorded for replays, and taken from the server's clock.

- `wait 7s` pauses only that code. Nothing else runs between two of your lines, so there
  are no races. No `async` is needed: the studio marks functions that wait. Waits use game
  time, `t` counts ticks (not built yet, P0902), and pausing the game pauses them. A world
  held for debugging (`/scripts hold`, in a development session) pauses waits exactly as a
  paused game does [M2]. Code that schedules a later call instead (`after(7s, then: f)`)
  is refused with an explanation of M2: code waits where it stands (P0861) [built
  2026-11-19, rung 17; decided by the owner, 2026-11-20, accepting the provisional call].
- A paused call waits with its owner. While the owner is away (unloaded, its player
  offline, its mod not running) nothing of it runs and play time goes on; going away
  cancels nothing, so no `defer` runs. Back after its time, the call wakes once, at the
  first tick it is back, and doesn't catch up: its next wait counts from then. An event
  raised while it was away isn't seen. `on every` keeps its place in its interval: back
  after its time, it runs at the first whole interval after now, never twice to make up
  [guest-runtime Q6, accepted 2026-11-10; as built in the engine `cf51a64ea5`, in
  `manifold-server-state/src/`: a due tick at or before now wakes the task
  (`guest_tasks.rs:1280-1281`; `WokeBy::Time`'s `due` is earlier than now after an
  unload, `manifold-mod-types/src/tasks.rs:204-205`), an unloaded owner's tasks wait in
  its record (`guest_tasks.rs:59-66`), a mod not running leaves its records untouched
  (`guest_tasks.rs:1347-1349`), timers keep their place (`entity_timers.rs:31-36`,
  `keep_place` in `manifold-mod-types/src/timers.rs:140-150`); a wait's next due tick is
  now plus its time (`patina-ir/src/lower.rs` `site_wait`); held by the engine's block
  task test that loads a cell back after its due tick (`block_tasks/tests.rs:262-288`)].
- A `wait first` that wakes late finds every time arm whose time passed has happened, and
  the first written of them wins, as any tie does (O4), not the one due first [decided
  2026-11-20 as built (`patina-ir/src/lower.rs` `race_check`, "among arms that have
  happened, the first written wins"), writing criterion 7's notes; the alternative: the
  arm due first wins, which needs the race to compare due ticks when it resumes].
- Calling a function that waits makes the caller wait. `start f()` runs it alongside
  instead and returns a `Task` you can keep and `cancel()`. A component's tasks stop when
  it, or its entity, goes away [M3].
- A call that waits may be nested 32 deep (the engine's limit on a paused call's frames);
  the call that would make a 33rd frame fails at that call
  [decided under the owner's delegation, 2026-11-13].
- The same holds across mods: another mod's `pub fn` may wait, and its caller waits with
  it as one task. Cancelling the task, or removing the component it belongs to, stops
  every part of it; so does removing the component a waiting call is running in, since
  the call can't finish without it. Each mod's `defer`s run, innermost first [M3; agreed
  with the mod-calls engine spec, 2026-11-09]. (Built since crossmod-1 W: calling another
  mod's `pub fn` that waits where the caller may wait; since lists-seams S4,
  `start`ing one, a task of the caller's own whose cancel cancels the call; since
  m3-waiting-calls, a waiting `pub` or `internal` function of the mod's own component on
  another entity, whose task the caller starts in the module and waits on as across mods.
  Since lists-seams S5, one as an arm of `wait first`, whose losing arm is cancelled with
  the call.)
- `wait until condition` pauses until the condition is true. It is rechecked only when
  something it reads changes. Anything the engine can't track is checked once a tick, and
  the studio shows the cost per handler (from the engine's cost ledger, not per entity).
  Rechecks happen at a fixed point in the tick [T6].
- `wait mover.arrived` waits for an event and gives back its values: one as itself, several
  as named fields. If the thing being waited on goes away, the wait ends with `none`; a
  wait whose event can't fail to come (the component's own, a needed component's) is not
  optional (lang-core-3's calls, below).
- `at_most: 2min` sets a time limit. `wait until` then gives `true` if the condition came
  true, and an event wait gives `none` if time ran out.
- `??` after a wait applies to what the wait gives, in every form: `let hit = wait
  arrow.landed ?? return` waits, then handles `none`, and so do `wait until a ?? b` and
  `wait x, at_most: 5s ?? return`. `wait (cooldown ?? 1s)` writes the other meaning.
  `try x ?? y` is read the same way, as `(try x) ?? y` [decided by the owner, 2026-11-20,
  accepting the provisional call].
- `wait first { … }` waits for whichever arm happens first: an event (its arm names none
  of its values; lang-core-3's calls, below), `until` a condition, a time, or a call to
  a function that waits. The winning arm gives the value (it is an expression, like
  `match`); the others are cancelled as with `cancel()`, so their `defer`s run. Ties go
  to the first arm listed. It is a wait, with the same limits [O4]. An arm that already
  holds when the wait is reached wins before any call arm starts, in written order among
  such arms, and costs no ticks [decided under the owner's delegation, 2026-11-13].
- Paused calls are saved with the world. An edit that leaves a function's waits and
  locals alone continues paused calls in the new code; any other edit lets them finish on
  the old version. A release that changes where a function waits cancels that task and
  runs `on load` [M4].
- A wait is named by what it says: `wait 7s`, a `wait first` by what its arms wait for,
  or the call of a function that waits (`KingOfTheHill.count_down()`). Waits that say the
  same thing in one function are a group. A wait's id is made of its function, what it
  says, its place in its group and the group's size. Its layout names the locals it
  keeps (those still in scope and read after it, or anywhere in a loop around it) and
  spells each one's type by name: an enum by its name and its cases' names in order, a
  struct by its fields. Values the compiler makes are named by what they belong to: a
  loop's place and items by the loop's name, a `defer`'s flag, a race's due times by
  arm. Edits to other lines, a wait that says something else added elsewhere, and a
  newer compiler keep every id and layout. Changing what a wait says (`7s` to `8s`) or
  what it keeps is an edit to that wait. Adding or removing a wait of a group is an edit
  to every wait of the group, so calls paused at them finish on the old code and never
  resume at the wrong one. Reordering or adding an enum's cases changes the layouts that
  keep one. Two waits of one function that come out with one id stop the build
  [decided under the owner's delegation, 2026-11-11; groups, names in layouts and
  `wait first`'s name after the foundation review, 2026-11-13].
- A resumed call whose saved frame matches none of its function's waits fails the run; it
  never runs from the function's first line. A task cancelled before its first lines run
  never runs them [decided under the owner's delegation, 2026-11-11].
- A reference kept across a wait is saved as the thing's lasting id and found again on
  resume. Using one that is gone fails the run at that line; what makes sense for an
  offline player (`tell`) does nothing [decided by the owner, 2026-11-11]. Built
  2026-11-14 for an entity, a thing found through a trait and a `Player` across a wait,
  and for an entity in a `var` (`var target: Entity? = none` reads `none` once it is
  gone); built 2026-11-19 for lists and things kept (below). A call on the component of
  an entity that left the world while the call waited says so. On a player's machine a
  synced entity reference (a `sync var`, or one in a synced list or thing) reads as that
  machine's own entity, and `none` when the machine has none [decided under the owner's
  delegation, 2026-11-14; the machine's own entity built 2026-11-20 (engine E1,
  lang-core-2)].
- A paused call on a player's body survives a rejoin and a restart, as one on any other
  entity does [decided by the owner, 2026-11-15; built on the engine's bulk-19, whose
  player record keeps it (lane-5; in draft PR #591, not yet in `next`), and proven by the
  Patina e2e `player_paused_calls` (batch T)].
- `entity.owner` is the engine's own owner of an entity (the world, a player or a mod),
  which the engine records for every entity whether or not a script pays anyone by it
  [decided by the owner, 2026-11-15; not built: the engine's rows do not carry it out to
  a mod yet, so it reads `none`].
- A paused call whose wait changed finishes on the old version, as above; as soon as
  every function it is paused in matches the new code again (its next wait is in a
  function the edit left alone), it carries on in the new code
  [decided under the owner's delegation, 2026-11-11].
- A wait stands on a line of its own: a statement, or a `let`, assignment or `return`
  value (`let winner = wait first { … }`), anywhere in blocks; never inside an
  expression. A `defer` can't wait, and a function that can fail can't (above)
  [decided under the owner's delegation, 2026-11-11]. It may also stand at the top of an
  arm of a `match` or `wait first` that is itself such a statement. It cannot stand in
  an operand, an argument, a condition, a loop's item, a struct literal's value, a
  field's base, a branch of an `if` used as a value, or the way out of a `??`
  [decided under the owner's delegation, 2026-11-13].
- `wait until c` checks `c` first and doesn't pause when it already holds
  [decided under the owner's delegation, 2026-11-11].
- `on load` runs on a component whose paused call the engine dropped: a reload or a
  release changed where the call waited, or changed the fields the call's code ran over,
  so it could not carry on (M4). It runs once per component that lost calls, on the
  entity that owns them, before that tick's due calls resume, and is handed nothing; the
  component's vars tell it what was going on (`if phase != .waiting { rounds = start
  run_rounds() }`). It does not run on a load that lost nothing, so a call that carries
  on is never started twice. A `Task?` var holding a lost call is not cleared;
  cancelling it does nothing [decided under the owner's delegation, 2026-11-11].
- `start f()` starts a function that waits; starting one that doesn't is an error, since
  it would be the same as calling it. The task belongs to `f`'s component on the entity
  the code runs on, so it stops when that component or entity goes away (M3)
  [decided under the owner's delegation, 2026-11-11].

## Records

- `struct Listing { seller: Player … }` is plain data attached to nothing. Fields go one
  per line and may have defaults [A4]. A default is a value written out (P0409)
  [lang-core-1; decided by the owner, 2026-11-20, accepting the provisional call].
- A struct is built by labelling every field: `Listing(seller: player, item, price, …)`. A
  variable with the field's name is written once. This is a deliberate exception to the label
  rule, because look-alike fields would otherwise swap silently.
- Structs are values. A struct holding something unique is unique too. `==` compares every
  field. A struct is saved and synced as part of whatever holds it, and a struct setting is
  a small form in the inspector.
- A struct may have functions that compute from its fields, never ones that change it: if it
  acts, it's a component. The one exception is a trait function declared `acts`
  (`fn give(to: Player, choice: int?) acts`), which may change the world. It runs inside the
  caller's run, as the caller's mod, and is undone with it. Calling one from code that
  computes only is a change. Every other struct function still computes only
  [decided by the owner, 2026-11-16; amends A4 for trait functions marked `acts`].
- A struct is a shape known when you write the code. A map is a collection whose keys come
  from the game.
- A struct's functions read its fields by their bare names, and the whole value as `self`;
  they compute only, by H3's one rule: they may read anything (their fields, what they are
  handed, the world, the host) and change nothing (the engine runs them in its compute-only
  mode as the backstop). Failing is an answer, not a change. `random` is a change [decided
  under the owner's delegation, 2026-11-16; replaces the 2026-11-11 text that made reading
  the world from one an error, which conflicted with the owner's Q3]. A struct is carried as
  its fields' values, one after another, never by reference, so a struct can't hold
  itself. Fields may hold plain values, places, enum cases and other structs [decided under the owner's delegation, 2026-11-11].
- An enum whose cases carry values (`enum Step { keep(velocity: Vec3), end(why:
  MotionEnd) }`) is built with `.case(values)` where its type is known, the first value
  bare and the rest labelled as for a call; a case with no values is `.case`. `match`
  takes the values apart (see `match`) [decided under the owner's delegation, 2026-11-11;
  matching built 2026-11-19].
- A component var may be a place or a struct of plain values that may be missing
  (`sync var anchor: Vec3? = none`): it is saved and synced as an optional record [decided under the owner's delegation, 2026-11-11].

## Things that can't be copied

- `ItemStack` is unique: it can't be copied, only handed over, and using it afterwards is an
  error. Creators can mark their own types with `unique struct`. A struct that holds a unique
  value is unique too [A6] (built 2026-11-20, lang-core-4, below).
- A unique value can't vanish either. It must be given, stored, mailed, or destroyed with
  `destroy()`, so it is conserved unless code says otherwise. Leaving one unspent at the
  end of a run is a compile error; as a backstop, the engine fails and undoes a run that
  ends still holding an amount or stack it never put anywhere.
- Reading parts of a unique value is always fine. Reading one out of a list or map gives a
  read-only look; `remove` takes it out so it can be handed over.
- A value given away in only one branch counts as "might be gone" afterwards. The editor
  greys out spent values.
- Stacks `split` and `merge` and keep their counts. A failure (A2) undoes handovers.
- The engine provides conserved amounts, not a currency. A conserved amount is unique, keeps
  its total through `split` and `merge`, and only appears through `mint` and disappears
  through `burn`, each with a reason. Item stacks use the same mechanism. The base library
  builds `Coins` and `CoinPurse` on it as a reference, and experiences define their own
  currencies. Named faucets and sinks give the studio an economy report.
  `withdraw(amount) -> Coins fails AmountError` replaces `spend -> bool`, and beginners use
  `earn(value, from: "coin pickup")` [A9].
- `pub amount Coins` declares a conserved amount type. Every one has `Name.mint(n,
  reason:)`, `burn(reason)`, `split(n) fails AmountError`, `merge(other)`, `value`
  (read-only) and `Name.zero`. `split`, `take` and `withdraw` fail at the call, with
  `.not_enough`, or `.busy` when another run this tick is holding that amount; the
  amounts a run moves are drafted, like block edits, and apply together when it
  succeeds. Amounts are unique, compare with plain numbers but never do arithmetic, are
  whole numbers (a currency with cents counts cents), and each gets its own section of
  the economy report. `amount` is a declaration word only, still usable as a name. Script
  2's purse holds `balance: Coins` with `earn`, `deposit` and `withdraw`; its cap is gone,
  because conserved coins can't vanish [O7; `.busy` and failing at the call agreed with
  the script-host-access engine spec, 2026-11-10].
- Every item and amount op a run makes is checked at its call against what this tick's
  earlier runs did and what the run itself did, and it applies with the run: an op
  accepted at the call is never refused later. So "another run is holding that amount"
  (`.busy`) means a run that has not finished, which today is only a run the engine
  starts inside another one; two buyers paying the same seller in one tick both succeed.
  Reads (a slot, a count, room for a stack, a cell, a value) see those same drafts. A
  run makes at most 4,096 item and amount ops; the next one fails the run at the call
  [decided under the owner's delegation with the items-for-auction engine spec,
  2026-11-15].
- `split` of a value the run holds can't fail: it gives the new value, and asking for
  more than it holds fails the run at the line, with both numbers ("`payment` holds 50
  coins and can't give 51"). `split` of a `var` keeps `fails AmountError`
  [decided by the owner, 2026-11-15].
- None of an amount is a value of its own: a mint, a take or a split of 0 gives it at
  once, and a put, burn or merge of it does nothing, so a 5% fee on 9 coins can't fail
  the run. Merging into it fails the run [decided under the owner's delegation,
  2026-11-15].
- A creator's function parameter of a unique type takes what it is given, always: the
  body must hand it on, on every path, or it "would vanish". The mode is never worked
  out from the body, since then editing a `pub fn`'s body could change what another mod
  compiled against. `look` is the prelude's word only; a creator's `look` comes, written
  out, when an example needs one [decided under the owner's delegation, 2026-11-15].
- A unique value the run holds can't be held across a `wait` (P0724): a wait ends the
  run. A unique part of a struct is named by its path (`sold.item`), each place once.
  A value given on only one branch "might vanish" at the way out. A value never handed
  on "would vanish here" at the first statement after the last one that names it (in a
  call, at the called function's name), where nothing can hand it on any more, and the
  fix inserts the hand-over there [the place decided under the owner's delegation,
  2026-11-15]. An amount, and more than one item stack, may be a struct's fields: such a
  struct is kept in flight and in a map's entry, each unique field in a cell of its own,
  not in a plain `var` or a list (lang-core-4, below).

## Lists

- A list's type and value both use square brackets: `[Player]`, `[5, 8, 12]`. An empty list
  is the one place you write the type: `var queue: [Player] = []` [T3].
- Anything that might not be there gives a `?` rather than crashing: `first`, `last`,
  `queue[2]`, `max_by`.
- Lists are values. Copying a list copies it (cheaply, copy-on-write), so two names never
  share one list, and a synced list is sent as its value.
- A despawned entity drops out of any list that holds it. A `let` list is an inspector
  setting.
- A `let` may be a list of written-out values (asset keys, numbers, bools, enum cases). It
  is stored as the component's part, read into a run when code reads it, and editable in
  data like any setting (an override replaces the whole list). A `let` list of placed
  things, entities or text stays refused, each with words; a `var` list is kept (below).
  `list.contains(x)` asks by `==`, on any list [decided under the owner's delegation,
  2026-11-16; not verified: the editor's control for a list setting].
- The list functions take closures: `filter`, `sort_by`, `max_by`, `min_by`, `any`.
- Closures compute a value and nothing else. They can't `wait` or assign to variables
  outside themselves (they may call functions). There is no `each`: to do something to
  every item, use `for`.
- A `string` has `length`, `trimmed`, `lowercased` and `uppercased` (ASCII letters only),
  `starts_with`, `ends_with`, `contains`, `after(prefix)` and `before(suffix)` (each `none`
  when it doesn't apply), `first(n)` and `last(n)` (clamped), and `split(by:)` into a list.
  Counts are in Unicode scalar values, the same on every host; nothing traps at run time.
  `split` keeps empty pieces [built 2026-11-19, C02; the names, the unit and these rules
  decided by the owner, 2026-11-20, accepting the provisional call]. Indexing a string
  (`s[i]`) is not built.
- A list is written out anywhere (`[5, 8, 12]`; `[]` where its type is written) and is
  kept: in a `var` (a local's or a component's, synced too: the engine's `List`, sent
  whole when it changes), across a `wait`, and handed to a task. An entity in a kept list
  that is gone drops out as a run reads it, and a player is found again by who they are.
  A kept list holds at most 65,536 items [decided under the owner's delegation,
  2026-11-14 and 2026-11-16; built 2026-11-19, lang-core-2]. A `..T` parameter
  (`fn min(values: ..int)`) is a list of its arguments [built 2026-11-19]; it is taken by
  the functions of a mod's components and structs only, not by a trait's, a handler, an
  event, a request, an enum case or a host item [decided by the owner, 2026-11-20,
  accepting the provisional call].
- `xs[i]` counts from 0 and gives a `T?`, `none` outside the list. `xs[i] = v` (and
  `xs[i] += v`) and `insert(v, at: i)` (`i` from 0 to the count) fail the run at the line
  when the place is outside the list; `remove(at: i)` gives the item, or `none`
  [decided by the owner, 2026-11-20, accepting the provisional call].
- A list changes by `add(v)`, `insert(v, at: i)`, `remove(at: i)` and `xs[i] = v`. There
  is no `remove(v)` by value, `clear` or `reversed`: `xs = xs.filter(…)` and `xs = []` do
  the first two [decided by the owner, 2026-11-20, accepting the provisional call].
- `sort_by(key)` gives a new list, least key first, and items with equal keys keep their
  order. A key is a number, a quantity, a moment or a string (by its bytes); a float that
  is not a number goes last; a `bool` or an enum key is refused. There is no descending
  form [decided by the owner, 2026-11-20, accepting the provisional call]. `map(f)` gives a
  new list of what `f` gives. Two lists are `==` when they have as many items and each
  is `==` to the other's at its place; a list compares when its items do, and two
  structs when every field does (dec:1001), a field or an item `==` doesn't compare
  (a map, a `Vec3`, an `int?`) being P0903 still [built 2026-12-01, equality].
- A `for` over a list may `wait` inside it, and goes on over the list as it was when it
  began; over a list of entities or things it may not, since one gone while it waits
  would move the items after it [decided by the owner, 2026-11-20, accepting the
  provisional call].
- `upgrade(old)` can't read an older list, map or thing var, and says so with words
  [decided by the owner, 2026-11-20, accepting the provisional call].
- `entity.nearby(X, within: r)` is a list, nearest first, without the entity itself. A
  list is asked `count`, `first`, `last`, `max_by`, `min_by`, `any`, `filter`,
  `contains`, `sort_by` and `map`; on a tie `max_by` and `min_by` keep the earlier item.
  A closure may be kept in a `let`, and a component function that takes one value may
  stand for one [decided under the owner's delegation, 2026-11-14; widened 2026-11-19]. A
  closure can't be passed, returned or kept in a `var`; a kept one reads its names when it
  runs, and its mistakes are reported at its first use. There is no built-in `sum`
  [lang-core-1; decided by the owner, 2026-11-20, accepting the provisional call].

## Maps

- A map is written `[Key: Value]`, with `[:]` for an empty one (whose type you write):
  `sync var listings: [int: Listing] = [:]` [A5].
- `map[key]` gives a `?`, never a crash. `map[key] = v` adds or replaces, and
  `remove(key)` takes the value out (`?`). There are also `contains`, `count`, `keys` and
  `values`. `scores[team, or: 0] += 1` supplies a default for a missing key.
  `for key, value in map` loops over both.
- Maps keep the order things were added, so loops, saves and replays match. Maps are values.
  Unique values follow A6, and loops run over a snapshot.
- Keys are ints, strings, enum cases, players or teams (P0920); a player key persists
  while the player is offline [corrected to the compiler and the line below, 2026-11-20].
  Entities are keys too, by their lasting id, and a key whose entity is gone drops out
  when the map is read (lang-core-4).
- A synced map sends only the entries that changed. A map setting is an editable table in
  the inspector. (Not built yet: until the engine can send a map entry by entry (E4), a
  synced map is sent whole, and `docs/limits.md` says so [2026-11-15].)
- A map is stored as the engine's list of `{ key, value }` records in the order added.
  That is its final saved form, not a stopgap: the shape ledger names it a map, and the
  reload check treats it as one. Setting a key that is there keeps its place. A change to
  a map is made in place, or in new rows while a loop is reading it
  [decided under the owner's delegation, 2026-11-15].
- A unique value in a map (an item stack, coins) is kept in the entry's own cell, named
  after the var and the key (`listings/7`), or, in a struct with more than one unique
  field, each field's own (`sales/7/price`, lang-core-4); the row shows a stack's kind and count, and
  coins as 0. Putting a unique value where the entry already holds one fails the run at
  the line ("already holds coins: putting more there would lose them"). An entry whose
  cell holds less than its row shows fails the run that takes it out, in its own words.
  An entity holds at most 256 cells (each amount it holds, each map entry's item or
  coins); the 257th put fails the run at the line, in words that name map entries
  [decided under the owner's delegation, 2026-11-15].
- `remove(k)` may stand alone as a statement. A run that runs out of memory over its
  maps says so in words; a mod with no maps pays nothing for that
  [decided under the owner's delegation, 2026-11-15].
- A run writes back only what it changed: a part none of whose vars the run wrote is
  left as it is, and a map is written back from its first changed row. Map parts are
  read with a faster reader, and only a mod with maps carries it [built at the owner's
  request and kept by the owner, 2026-11-15].
- A map's keys are ints, strings, players, enum cases, teams or entities. A map is a value: kept in a local, passed, given back, in a struct's field, a
  list's item or another map's value, copied at its first change after a copy, and kept
  across a `wait` and into a task. `m[k, or: d]` gives a `V` and is a place
  (`m[k, or: 0] += 1`). A map is written out with its entries (`[1: "a", 2: "b"]`, typed by
  the map wanted, else by its first entry; lang-core-4) or empty (`[:]`), and a `var`'s
  start is `[:]`, filled with `m[k] = v`; a map of unique values isn't written out (P0920).
  A map that holds items or coins stays in its component's `var` with `int`
  keys (A6) [decided under the owner's delegation, 2026-11-15 and 2026-11-16; built
  2026-11-19, lang-core-2].
- `==` on a map, or on a struct holding one, is refused, and so are struct, float,
  `text` and `bool` keys ("text" above is `string`) [decided by the owner, 2026-11-20,
  accepting the provisional call]. A `for` over a map may not `wait` inside it: a loop
  over its keys (`for k in m.keys { … m[k] … }`) may [built 2026-11-19].

How lang-core-4 built maps in full, unique structs, things as fields, generic functions and
amounts as fields [built 2026-11-20; each call below decided by the owner, 2026-11-20,
accepting the provisional call, with its alternative]:
- **A map written out with entries** (`[1: "a", 2: "b"]`) is typed by the map wanted, else
  by its first entry, and its entries go in in written order. A repeated key is no error:
  the later value replaces the earlier and keeps its place, as `m[k] = v` would. The
  alternative: an error at the second key.
- **An entity key** is the entity's lasting id. A key whose entity is gone is dropped when
  the map is read from its part, not checked on every `m[k]`, as a list's entities are.
  The alternative: checked at each read.
- **`unique struct` and `destroy()`.** A unique struct is held as coins are: a copy is
  P0721, and one never handed on "would vanish here". `destroy()` spends one; a struct
  holding coins or a stack isn't destroyed (P0727), and a unique struct isn't kept in a
  plain `var` (P0407), since nothing takes it out of one. It is kept in flight and in a
  map's entry. The alternatives: `destroy()` burning what the struct holds; a `var` of one
  with a way to take it out.
- **A thing as a struct's field or a map's value** (`[int: Hot]`, `struct Pair { t: Hot }`).
  A gone thing's map entry drops out; a struct's thing field kept in a `var` is `Hot?`,
  reading `none` once gone (a required one is P0407). The alternative: a required field
  that fails the read once its thing is gone.
- **A trait any struct offers is a value of any struct offering it**, as a field and as a
  parameter; a trait only components or blocks offer is a thing. The alternative (the
  spec's): a trait offered by both stays a thing.
- **A mod's own generic functions** (`fn add(s: Shape)` takes any struct offering `Shape`;
  one that doesn't is P0423) were built as the host's trait parameters are: the value is
  the struct's name and its bytes, and each trait call branches on the name. The owner
  decided per-type copies (2026-11-20), and generics per type built them: a copy per
  struct type a call gives (`Board.add#Square`), its trait calls going straight to the
  struct's function. The branch stays only where no struct type is known at the call (a
  trait value passed on, a `pub fn`'s entry, a function that waits), and the function
  itself is left out of the module when nothing calls it so. A `pub fn` taking a trait
  value can't be called by another mod, and the compiler says so.
- **An amount as a struct's field, and several stacks** (`struct Sale { price: Coins, item:
  ItemStack, extra: ItemStack }`): kept in flight and in a map's entry, each unique field
  in a cell of its own (`sales/7/price`), one of the entity's 256; a struct with one keeps
  the entry's cell (`sales/7`), so saves are unchanged. Not in a plain `var` or a list.
  The alternative: in a plain `var` too.

How generics per type built the owner's per-type copies [built 2026-11-20; the copies are
the owner's decision of 2026-11-20; each other call below decided by the owner,
2026-11-20, accepting the provisional call, with its alternative]:
- **A copy per struct type a call gives** (`Board.add#Square`), made from the generic
  function's checked body, not checked again; a trait call in it is the struct's own
  function, called directly, and a `let` that only holds the parameter is the struct too.
  A copy's call of a generic function calls that function's copy. No limit on copies is
  set: they are named by the mod's own struct types, and no struct is generic.
- **The function itself stays only for a call with no struct type**: a trait value passed
  on, a `pub fn`'s entry, a function that waits (a `start` too). It is left out of the
  module when nothing calls it so. The alternative: always kept.
- **A function with two trait parameters has a copy only for a call that gives a struct
  for each**; another call uses the function itself. The alternative: partial copies.
- **A trait value may be passed where the same trait is wanted** (it was P0423), so one
  generic function calls another (`twice(s)` calling `add(s)`). The alternative: refused,
  with no nested generic functions. A trait value passed to a host function stays P0423,
  in words of its own: the host needs the struct's name.
- **A unique struct isn't passed where a trait is wanted** (P0729), as the traits
  paragraph says. The alternative: moved in, each copy held to the move rules.
- **A struct's own function reads its parameters, `self` among them**: a call leaves the
  value where it was, and handing one on inside is P0720. `extend` functions keep the
  move rules, since they may change things. The alternative: parameters taken, as
  before, which made a unique struct's trait function uncallable (P0706).

## Counting

- `1..20` counts 1 to 20, including 20, as in Kotlin. `0 until n` counts from 0 up to but not
  including n. Count down with `3 down_to 1`, and skip with `0..100 step 10` [T4].
- Ranges are values: `if wave in 15..20`, and `random(in: 1s..3s)`, which is seeded so
  replays match. Units work inside ranges.
- A range lives in locals and in `in`, `for` and `random(in:)`. No range type is
  written, so a range is no parameter, field or var. `a until <the smallest int>` is
  empty; `down_to` and `step` on a float range are refused; a step worked out below 1
  fails the run at the line; a draw from `random(in: a until b)` that rounds onto `b`
  gives `a` [lang-core-1, built 2026-11-19; decided by the owner, 2026-11-20, accepting
  the provisional call].
- The hover always says whether the end is included, and the studio warns about
  `0..list.count`, which Rust developers write expecting the end to be left out.
- `..` before a type means "any number of these" (C12). `..` between two values is a range.

## Loops

- There are two loops: `for … in` and `while`, plus `break` and `continue`. There is no
  `loop`, no C-style `for` and no `repeat` [M8].
- The `name: Type` filter works in `for`: `for foe: Entity with Effects in hill.entities`
  skips anything that doesn't match. (Not built yet: the parser takes no type after a
  loop's name.)
- A loop goes over the list as it was when the loop started, so despawning things while
  looping over them is safe.
- `for x in [a, b]` works every item out once, in order, before the first pass. In a
  function that waits, the items are kept with the paused call
  [decided under the owner's delegation, 2026-11-11].
- `for i in a..b` counts whole numbers with both ends in; an end below the start is no
  turn. A range is written only there: as a value, with a step or counting down it is
  refused with words [decided under the owner's delegation, 2026-11-14].
- A `while` that nothing inside it can end is an error, exactly when the checker can see
  that nothing in the loop changes what its condition reads; nothing is said of any
  other loop. The studio's warning below stands beside it
  [decided under the owner's delegation, 2026-11-14].
- The studio warns about a `while` that never waits. Fuel metering stops any loop that
  slips through, and the rest of the world keeps running.

How lang-core-3 built time and events [built 2026-11-20; each call below decided by the
owner, 2026-11-20, accepting the provisional call]:
- **Rates and speeds** take any time unit: `30/min`, `5/h`, `1/d`, `10/ms`, `5m/min`. A rate
  per tick (`2/t`) is refused.
- **Time of day** is the type `TimeOfDay`, written `20:00`. `world.clock.now` gives it, and a
  world with no day reads `12:00`. `on dawn` and `on dusk` are heard by the world's components
  only.
- **A `Moment` in text** shows as `2026-11-20 14:05 UTC` for every reader, and a `Moment?` can
  be a setting.
- **`on tick`** is a timer of one tick and is handed nothing.
- **A timer whose code waits** runs that code as a task the timer starts. The timer's runs
  skip while the task waits, and its first lines run in the task system, as a waiting
  handler's do.
- **`wait until c, at_most: t`** gives `true` or `false`. `at_most:` works on `wait until`
  and an event wait only: a time, a call or a `wait first` races a time arm instead.
- **`wait first`** races any number of calls. A race checks every tick when one of its calls
  waits on something other than time. Before this, a second call arm was accepted and never
  ran.
- **`sync` and `sync(owner)` events** reach players' machines, where a client component hears
  them. They carry plain values only (no entity or player), and a client handler of one
  can't draw. The declaration's audience is the event's: there is no per-emit audience
  (`emit … to: player`). No other audiences are built.
- **`wait until c` is rechecked only when what it reads changes** when `c` reads only its
  component's own vars and settings, locals, parameters and constants, through pure
  operations: the task pauses with a watch on each part that holds them [built 2026-11-20
  (lang-core-3b), on the engine's `task_watch_same_tick`]. Any other read (a call, the clock,
  the world, another entity, a block, data, an amount or an item stack) is checked every
  tick, and so is every `wait until` against an engine without the feature. A race stays
  every tick: an `until` arm, `at_most:`, and a raced call that waits on a watched `wait
  until`. A change to any var kept in the watched part wakes the wait, costing a recheck
  and never missing a change (the engine's watches don't name a var). A condition over
  nothing that can change is checked every tick.
- **`wait e` waits for** the component's own event (`wait opened`), a needed component's
  (`wait hinge.opened`), a component's on an entity value (`wait foe.Health.died`, with
  `foe: Entity with Health`), or a needed `PathFollower`'s `arrived` [built 2026-11-20
  (lang-core-3c, I4c), on the engine's `task_event_waits`]. One value comes as itself,
  several as a struct of the event's named values. An engine without the feature doesn't
  link a mod that waits for an event, and the error names the feature.
- **The wait is optional only where the event may not come**: on an entity value, or with
  `at_most:`. For an event with no values that is a `bool`, `true` if it came. A wait on
  the component's own or a needed component's event is not optional, since the task stops
  with its entity.
- **An event arm of `wait first`** (`door.opened => …`) wins when the event comes and binds
  none of its values: `let m = wait door.moved` reads them.
- **Refused with words (P0820)**: waiting for another mod's component's event, for a host
  event other than `PathFollower.arrived`, and from a block's code, which has no entity the
  event is about. A placed thing's event (`wait listing.bought`) isn't waited for either,
  and a brain's task is refused by its hook rule (P0492).
  This refusal is O4's last part for 1.0: `wait` on another mod's `pub` event or a placed
  thing's event stays refused with P0820's words, and O4 is closed [the owner's decision,
  2026-12-04]. Handlers hear both (`on hinge.opened`, `on listing.bought`); a task that
  needs one sets a var there and waits `until` it.
- **An event raised before the wait began is not seen**, and a wait matches its event by
  the event's key, two arms on one event told apart by the raise's entity: none is kept
  for a wait that comes after it.
- **A race over a call that waits for an event looks at that call every tick**, as a race
  over a watched `wait until` does.

## Timers

- `on every 0.5s { … }` runs a block on a repeating timer for as long as the component exists.
  Every reaction starts with `on`: `on tick`, `on every`, `on dawn`, `on load` [T5].
- The interval may come from settings (`on every 1 / fire_rate`, where one over a rate is a
  time). It is re-read after each run.
- Each timer's first run lands at a seeded point in its interval, so things built together
  don't fire together. A run that is still waiting when the next is due makes that one skip.
- All timers share one engine schedule, and a save stores only when each runs next.
- A timer's interval is read once each run, before its code. It must be a time above
  zero: otherwise no code runs, the words are said at the interval, and the timer looks
  again a second later (a rate of zero means never, not once a second). Code that
  changes its own interval is felt at the next run. After a failed run a timer runs a
  whole interval later, not at its old place in the interval
  [decided under the owner's delegation, 2026-11-14 and 2026-11-15].
- A timer is named by its interval as written (and which one, when two are alike): a
  live edit that rewrites the interval makes a new timer, which starts; one that edits
  only the body is the same timer and keeps its time
  [decided under the owner's delegation, 2026-11-14].
- Timers are the engine's own: a timer the engine schedules, saves and runs for an
  entity's component [decided by the owner, 2026-11-15; built the same day]. The mod
  declares each timer; the engine hands a mod its due timers once a tick in one run and
  is told each one's next interval; a timer that is not due costs nothing. The seeded
  first run is the engine's. A timer away with its entity (unloaded, a player who left,
  a dormant creature) does not run, and one that came due meanwhile keeps its place in
  its interval when it is back. At a limit of the tick the mod stops and the rest of its
  due timers run the next tick; that is not a failure. Cost is told for each declared
  timer. Until this a timer was a paused call for each component; that, and its
  exception to the rule about a task cancelled before its first lines, is gone
  [decided under the owner's delegation, 2026-11-15].
- Per-tick work for hundreds of entities belongs in engine-backed components (PathFollower).
  `on tick` stays available, and the studio shows its cost.
- `on start { … }` runs once for each entity, on its component's first tick: after a
  spawn, an add, or a live edit that adds the component or the handler. A copy a save
  restores has started already and doesn't run it again; one saved before the mod had
  `on start` runs it once when it loads. It is a timer the compiler builds on the
  engine's starting row, so it needs no engine change: its code runs on that row
  alone, and its timer is then answered the longest interval the engine keeps. A start
  that fails is undone and tried again a second later, as a timer's first run is; one
  whose component needs something still missing waits and is asked again the next
  tick. Its code may wait, as a timer's does. It is given nothing (P0506), a block has
  none (P0475: a block's cells start at its type's values), and neither has a client
  component [D5; decided under the owner's delegation, 2026-12-02].
- A world component's `on start` runs once the world's ground is loaded where its players
  arrive, never on a first tick with nothing loaded. The engine holds a world carrier's
  first timer runs (every timer's, `on start`'s included) until the chunk columns around
  the world's arrival point (its kind's `spawn`, else its terrain's) are resident, and
  loads them for it, with or without a player; a world restored from a save, already
  started, is never held. The engine and not Patina, because only the engine knows where
  a world's ground is and when it has loaded: a start that waited in Patina would have
  to poll, and could only guess what to wait for. Ground beyond those columns is the
  script's own to wait for, as anywhere [catch-ups, Circuit's GAPS.md; decided under
  the owner's delegation, 2026-12-04].

## What a request carries

- A request may carry a `Vec3`, a `BlockPos` and an `Entity` [D1; decided under the
  owner's delegation, 2026-12-02]. A `Vec3` goes as three numbers and must be finite on
  arrival; a `BlockPos` as three whole numbers inside 32 bits; either that isn't is a
  broken client, and the request is dropped with the usual warning.
- An entity goes as the id this connection's server gave the client for it (the
  engine's `client-ids`, rung 18 E6c), never a handle, and the server finds it again in
  the sender's view (`resolve-id`). So a client can name only what it was sent, and
  only while it still sees it. One it no longer sees is a race, not a broken client:
  the request is let go without a word. Client code holding an entity the server never
  sent sends nothing. A `with` on the value is checked as the sender's is.
- None of the three is optional or has a default yet, and a screen sends none: its
  bindings carry no place or entity.

## What client code reads

- `me.has_screen_open(@s)` in client code asks this machine whether it has the screen
  open: one the server opened for its player or one client code opened here, as the
  engine's client-only `screens.is-open-local` answers. It was refused (P0854, "the
  server's") while client code could already open and close screens; a game kept its
  own yes or no beside its toggle, wrong for a press once anything else closed the
  screen (Circuit's `shop_shown`) [decided under the owner's delegation, 2026-12-04].
  The same name, not a new one: in client code, `me` is this machine's player and
  `open_screen` and `close_screen` already act here. Server code's `has_screen_open`
  is unchanged (the server's record of what it opened).
- The pointer over any screen counts as over the UI, not the game's view: a non-modal
  screen (a docked side panel) takes the pointer over itself, so `pointer.over_view`
  is false there and a click there reaches no game action; keys, the pad and the cursor
  the game asked for stay the game's [D9; the owner's decision, 2026-12-04]. The
  engine's: a context of its own (`manifold:ui.screen`) on the input stack while a
  non-modal screen is open; nothing changes in a script.

- `entity.position` in client code is where the entity is drawn this frame, read from
  the model's root the engine posed for the frame, so code that draws beside an entity
  meets it exactly and moves as smoothly as the picture [D2; decided under the owner's
  delegation, 2026-12-02]. The server's place, a tick behind and unsmoothed, is not
  offered to client code: there would be two `position`s.
- An entity the machine doesn't draw (out of view, or with no model) has no place:
  reading one ends that entity's run for the frame, quietly, as `me` before a body and
  a `sync(owner)` var on another machine do. A model-less entity's place waits for the
  engine to offer a client read of its interpolated transform.
- Client code reads the synced vars and settings of its world's, realm's and
  experience's components (`world.Board.playing`) and of a component on an entity it
  holds (`tower.Part.reach`) [D3; decided under the owner's delegation, 2026-12-02].
  The read is of what this machine holds, through the engine's client
  `component-reads`; its carriers are told apart by the engine's
  `manifold:scope-carrier` marker, which the engine now lets guests read (a one-line
  engine change, on its own branch). A part the machine doesn't hold ends the entity's
  run quietly, the rule `me` and `sync(owner)` already follow, so `tower.Part.reach`
  needs no `?`. The read is plain, not an optional view as `me.Wand` is: the entity is
  one the code holds, and its absence is the race of a frame, not a case to handle.
  Another mod's component waits (P0909): a part's key there is the other mod's.
- Client code reads the settings of what it needs, as it reads its own: settings are
  the data's, the same on every machine. Their part goes to clients only when some
  client code of the mod reads them, so a mod that doesn't pays nothing [D2; decided
  under the owner's delegation, 2026-12-02]. Server code still reads another
  component's settings only through its functions (P0213), as it reads its vars.

## Functions and constants at the top of a file

- A file may declare `fn` and `let` at its top, beside its items. Any of the mod's code
  calls such a function and reads such a constant by its bare name, from any file: a
  component's, a struct's, an `extend`'s, a block's, an item's, editor code and another
  top-level function. Shared helpers no longer have to live in `extend Vec3` [D4; decided
  under the owner's delegation, 2026-12-02].
- The closest name wins: a local, then the component's (or struct's) own member, then
  the top of the files, then a function of the entity (`play_sound`). A top-level
  function may not take the name of one of the language's own (`min`, `max`, `random`,
  `now`, `print`, `round`, …): that is P0420 where it is declared, as is a name two
  files declare at their tops, or one file twice.
- A top-level function only computes: it has no `self` and no `entity`, and it can't
  wait (P0815). Client code may call one that only computes, as it calls a struct's.
- A top-level constant is a value written out, worked out when the mod is built: a
  number with its unit, a word, a yes or no, an asset or an enum case. A list, a slider
  range or a placed thing is a component's setting (P0419). Its name is lowercase, as
  every value's is [C8]. It is not a setting: no data file changes it.
- Neither is offered to other mods yet: `pub` (or `internal`) on one is P0419. A mod
  shares helpers through a `pub` component's functions until a design says how a top-level
  function crosses mods.

## Blocks

- `block Name { }` declares behaviour for a type of block. One script serves every block
  of that type and costs nothing until something happens to one. Inside it, `block` is the
  block this run is about (`block.position`), as `entity` is in components. Settings
  belong to the type: their values live in the block's definition
  (`settings: { … }`), checked against the script's ranges and falling back to its
  defaults, and data patches can change them. Looks, light, sounds and drops stay data in
  the block's definition. Blocks are not entities [B1].
- A block's state is declared in its definition (`properties` in the `.block.ron`), where
  its models, collision and light already switch on it; blocks with no script use the same
  properties. Scripts read and change them as `block.stage`, typed from the definition
  (`0..4`), and the checker keeps them in range. A `var` inside a `block` is an error whose
  quick fix adds the property to the definition. The engine allows 256 values per property
  and 4,096 combinations per block type [B2]. A state's model, light and loot table switch
  on its properties too, in the definition (the engine's E6, in bulk-12; the compiler
  checks their `when`s since blocks-e6, below).
- The compiler reads four fields of a block's definition: `name`, `properties`,
  `settings` and `traits`, and of `states` and the model's parts only each `when` and a
  state's loot table (blocks-e6). Every other field is the engine's to check. The definition is
  found by the type's name in snake case (`block Nightbloom` is `…:nightbloom`) among the
  mod's definitions (`data/declarations/blocks.ron`). A block's settings are read from
  its type when it runs, once for a batch of runs, so a data patch reaches the running
  script; only a timer's interval is fixed at load (below)
  [decided under the owner's delegation, 2026-11-15 and 2026-11-16].
- `block.stage = …` and `block.stage += …` are the mod's own edits of its own cell, made as
  the mod: the use, timer or call that caused the run has already passed the engine. A
  write the engine refuses fails the run in the engine's words, since a property write
  has no `fails`. Writing a property its current value is no edit. A mod that changes a
  block's properties needs `build.state` in its `uses`
  [decided under the owner's delegation, 2026-11-15 and 2026-11-16].
- The range pass keeps each property and each whole-number local to an interval through a
  block's code: constants, settings with a literal default, `+ - * div % min max` and
  `random(in:)` are followed, a comparison narrows its branches, and a call that can edit
  blocks forgets what was known. A write that could leave the range, and a comparison
  with a value outside it, are errors with words (b1)
  [decided under the owner's delegation, 2026-11-15].
- A block that `needs` a component gets one of the engine's block components on its cell:
  typed data stored beside the chunk's blocks, saved, synced by changed elements, up to
  64 KB, with an audience and an undo choice. Only blocks that need one pay for one. It is
  the same `component` as on entities; the compiler writes the engine's declaration. A
  component that uses `entity.` can't be needed by a block. Unique contents drop at the
  spot when the block breaks unless `on broken` moves them. Blocks get no automatic
  entity; one that wants a body spawns an entity and links it [B3].
- Block timers are `on every` in four forms [B4]:
  - `on every 2s`: exactly, each block offset by a hash of its position (nothing stored).
  - `on every ~8min`: the same small chance on every tick, averaging 8 min. The spread
    follows from that (half the waits under 0.7 of the average, 1 in 20 over 3 times it).
  - `on every 20t, chance: 0.05`: the same thing counted in steps.
  - `on every 6min..10min`: a random wait in a range. It stores a due time per block, and
    the studio shows that cost on blocks.
- Because a `~` or `chance:` timer's chance never changes, a chunk's blocks of one type
  share one timer: the engine draws the group's next moment ahead, sleeps until it, runs
  one random block and draws again (placing or breaking a block redraws). Nothing is spent
  between runs and nothing is stored per block. A chance written as an `if` inside the
  handler runs every roll, so the studio offers to move it into the header [B4].
- Timer intervals and chances use settings only, randomness comes from the world seed,
  and block timers run while the chunk is loaded [B4].
- Built for blocks in all four forms. A `~` or `chance:` timer is a block's; a
  component's timer runs exactly and refuses them (P0451) [decided under the owner's
  delegation, 2026-11-15 and 2026-11-16]. A block timer's interval that is a setting, or
  a setting times or over a number (`~grow_time`, `grow_time / 2`, `stages * 20t`),
  follows the setting: the engine re-reads it when a data patch or a live edit changes
  it. Any other use of a setting is worked out when the mod loads, and the build warns
  (P0446). A block timer may count in ticks (`on every 20t`), a whole count of at least
  one [built 2026-11-20, blocks-1b, below].
- A failed run of a block is undone alone. The engine hands a mod one tick's runs of a
  timer (or a type's catch-ups) as one record; each cell runs in a nested run of its own,
  marked with the engine's `handled-parts`, so a cell that fails is undone and named by
  itself and the record's other cells run. The script feed says a repeated failure once,
  with a count, as for entity timers [2026-11-16; built 2026-11-20 (blocks-1, the engine's
  D06)].
- Engine note: a handler that opens with a check reading only the world
  (`if !world.clock.is_night { return }`) can be checked once per type, with its timer
  paused while the check is false.
- `on catch_up(missed: int, away: time)` runs once per block when its chunk loads, as part
  of loading on the server, before anyone sees the chunk. `missed` is drawn for each block
  from the world seed using its timer's chance (exact timers get the exact count, range
  timers an estimate); `away` is the time unloaded. A handler takes either or both. One
  call whatever the time away, so the engine needs no cap; the handler decides how far
  back counts. Blocks with no handler stand still while unloaded [B5]. In this compiler
  `missed` is the count of the block's one timer: with no timer, or with several, it is
  refused with words [decided under the owner's delegation, 2026-11-15].
- A block's `on use(player: Player)` runs only for a block whose definition gives it
  `manifold:usable` in `traits`, in any state. A block with `on use` whose definition
  lacks it gets a warning, until the engine makes a type usable when a mod hears its use
  [decided under the owner's delegation, 2026-11-15].
- Missed runs count play time. An experience can count time with the server off through
  one capped world setting, shared with offline creatures. No `wait` inside `catch_up`;
  edits into unloaded neighbours fail cleanly. Components get the same event when their
  entity reloads [B5].
- Reading the world: `world.block_at(pos) -> Block?` (`none` if the chunk isn't loaded),
  `world.is_empty`, `block.near`, answered from chunk data. Positions are `BlockPos` with
  `above`, `below`, `north` and the rest, and `+ offset` [B6].
- `world.block_at(p)` gives the cell's type, through this tick's drafts; `== @kind`
  compares types, so grass in any state is grass. `world.block_at(p, as: @kind)` reads a
  cell's properties as that type's (blocks-1, below). `world.is_empty(p)` is air through
  drafts, and an unloaded cell is not empty.
  `block.near(@kind, within: n)` looks in the cube of side 2n+1 around the block, the block
  left out, with `n` from 1 to 16. `random(in: a..b)` gives a whole number with both ends
  in, keyed by the run's subject, the call's place, the mod and the run's draws so far, so
  replays match and two mods never share draws. `random_offset(within: n)` is uniform over
  the cube, (0, 0, 0) included. `world.clock.is_night` is false in a world with no day
  [decided under the owner's delegation, 2026-11-15].
- `world.set_block(spot, to: @kind)` labels its second argument, as every call does after
  the first [decided under the owner's delegation, 2026-11-15].
- Editing goes through the engine's one transaction system. `set_block` and `break_block`
  are checked at the call and `fail EditError` (`.unloaded`, `.protected(reason)`,
  `.busy`). An edit that passes is drafted: this run and every later run this tick see it,
  and all of a run's drafts apply as one engine transaction at the tick's edit step, with
  undo records and the change log. A failed run's drafts are dropped. `world.can_edit(pos,
  by:)` asks without editing; `wait world.fill(area, with: @kind)` is for edits that span
  ticks: it fills an `Area`, gives the count of cells it changed, and fails `FillError`
  [B6; the `Area` and the count with `fails` decided by the owner, 2026-11-20; built
  2026-11-20, world-fill, below].
- Since 2026-11-16 the engine checks at the call everything that could refuse a run's
  edit later, and applies the run's edits with the run, before its component writes
  stand, with no review queue. A later run this tick may build on an earlier run's edit:
  a pick and a growth of one bloom in one tick both succeed, and the later value stands.
  `.busy` means only a chunk still applying an earlier large edit, a water queue full for
  this tick, or a cell held by a run that has not finished. A cell that went A to B to A
  in one tick makes no event [decided under the owner's delegation with the
  blocks-for-rung-11 engine spec, 2026-11-15 and 2026-11-16].
- A run a player caused (`use`, `request`) is checked as that player, so a script can't
  launder an edit past a claim. Runs nobody caused are checked as the experience, and
  protections can treat them separately [B6].
- Engine changes for B6: everything the engine knows natively (permission nodes, protections,
  residency, locks) answers script edits at the call, and script edits apply first at the
  edit step. A refusal from a custom reviewer mod can arrive a tick late, as a refused
  result for the run; every other refusal arrives at the call. The language shows a late
  refusal only as a diagnostic on the run, with no handler to react to it [B6, amended
  2026-11-08 with the world-queries engine spec, to avoid re-entrant calls into other
  mods; the diagnostic agreed with the script-host-access engine spec]. Superseded
  2026-11-16: a run's own edits and item ops are not queued, so no reviewer sees them and
  no late refusal arrives. Every *queued* transaction is still reviewed (the bullet above).
- Making items rides on the engine's items system (named sources and sinks, balanced
  transactions, the ledger, drop policies) [B7]:
  - `ItemStack.mint(kind, count:, reason:)` is the rule source, keyed by the experience
    and the reason. Its reason must be fixed text, a literal or a setting (P0467); an
    amount's `mint` takes any `string` reason [corrected to the compiler, 2026-11-20].
  - `Loot.roll(table)` gives stacks from a data loot table, logged under that table. It is
    a `for` loop's list (`for stack in Loot.roll(@game:chest) { … }`, blocks-1b, below),
    or kept as a local list of unique stacks (`let drops = Loot.roll(…)`; built
    2026-12-01, below).
  - `player.receive(stack)` follows the experience's delivery rule for script rewards
    (default: inventory, overflow at the feet). `inventory.give(stack) fails .full` and
    `world.drop(stack, at:)` are the explicit forms; `stack.burn(reason)` is a named sink.
  - A new stack the full ground can't take is not made, and logged. A run's item changes
    are part of its one engine transaction, so they always balance.
  - Built 2026-11-16: `player.receive(stack)` puts the stack in the bag, what doesn't fit
    on the ground at the player's feet, and what the ground refuses in custody the player
    claims at their next login (all of it, for a player who is not here). It never fails
    for room; it needs the bag's Deposit right. `ItemStack.mint` of 0 gives none without
    asking the engine [decided under the owner's delegation, 2026-11-15 and 2026-11-16].
- A block can start tasks and `wait`: the task is owned by its cell, saved with its
  chunk, waits while the chunk is away as an entity's task does while its entity is, and
  is cancelled when the cell stops being that type (its `defer`s run, with `block`
  unreadable). A chunk keeps at most 256 tasks and 1 MiB of them; the next start fails
  the run in words. `emit` in a block raises the event on its cell, heard the next tick by
  its type's own handlers; a block hears only events raised on its own cells
  [decided under the owner's delegation with the blocks-for-rung-11 engine spec,
  2026-11-15].

How blocks-1 built these [built 2026-11-20; each call below decided by the owner,
2026-11-20, accepting the provisional call]:
- **A block's events** are `on placed(by: Player?)`, `on broken(by: Player?)` and
  `on neighbour_changed(at: BlockPos, was: Block, now: Block, by: Player?)`, and a handler
  names as many of the values as it wants, in order. `by` is the player who did it, found
  by their connection when the run starts: none for the world, a mod, a creature, or a
  player who has left since. No entity is handed beside it.
- **A run whose event names a player acts as that player** for its edits, as `on use`
  does, so a block placed beside a claim can't launder an edit into it.
- **In `on broken`, `block` reads as it was**, and writing one of its properties is an
  error (P0498): its cell holds what replaced it, and the write would put the broken block
  back. `world.set_block(block.position, …)` is an ordinary edit.
- **`world.can_edit(at, by: Player? = none)` gives a `bool`**, asking as the run's edits act
  (the player who caused it, else the mod), or as `by:`. Any refusal is `false`, an
  unloaded place included. Asking `by:` a player is the mod acting as that player, so it
  needs `build.act-as-player`, and the build asks for it there (P0445): found when A7's
  test read `false` everywhere. [decided under the owner's delegation, 2026-12-02]
- **`world.break_block(at, drops: bool = true) fails EditError`** gives nothing back: what
  was there is `world.block_at` before it.
- **`world.drop(stack, at: BlockPos)`** puts the stack on the ground at the place's middle,
  in the code's world. It has no `fails`: ground that can't take it fails the run, which
  is undone, so nothing is lost.
- **`world.block_at(p, as: @kind)`** reads the cell as that type: none where it isn't loaded
  or holds another type. Its properties are typed by the kind's definition, the mod's own
  or a dependency's (P0499 when neither has one, P0450 when `as:` isn't written out). The
  value has no type a script writes, no edit goes through it, and `?.stage` isn't taken:
  it is read through `if let` or `?? return`.
- **A record's cells past the engine's 8 reruns in a tick** run in the next tick, rather
  than being dropped for that tick, as the whole record was before.
- **Not built yet:** items held in a block component (E3(c)). Ticks, an interval
  following its setting, `Loot.roll` and `needs` on a block are blocks-1b's, and `wait
  world.fill` is world-fill's (below); per-state looks, light and drops are data the
  engine reads (E6), whose `when`s the compiler checks (blocks-e6, below).

How blocks-1b built ticks, timers following a setting, `Loot.roll` and a block's `needs`
[built 2026-11-20 on the engine's blocks-1 asks E2-E5; each call below decided by the
owner, 2026-11-20, accepting the provisional call, with its alternative]:
- **Ticks are taken only in a block timer's interval** (`on every 20t`, `~200t`,
  `20t..40t`); elsewhere `20t` stays P0902. A count of ticks is whole and at least one,
  and seconds and ticks in one sum are refused (P0475). The alternative: ticks
  everywhere, turned into time at the world's rate.
- **An interval follows its setting** when it is the setting, or the setting times or over
  a number; another use of a setting (`1 / rate`, `grow_time + 30s`) is worked out at load
  and warned (P0446), not refused. A `chance:` naming a setting stays fixed at load. The
  alternatives: any use of a setting refused; a chance followed too.
- **`Loot.roll(@table)` is a `for` loop's list** (P0728 until 2026-12-01): each turn holds
  one stack and hands it on. A loop over a roll can't `break`, `return` or `wait` (P0726).
  The decided `let drops = Loot.roll(…)` is built (2026-12-01, night-loot), as a list of
  unique values under A6: the list is unique as a whole (passed, returned, never copied,
  never left to vanish, not held across a `wait`); `drops[i]`, `first`, `last`, `max_by`,
  `min_by` and a closure's item are looks; `remove(at: i)` takes one out, held; a `for`
  over the list takes it, and each turn hands its stack on, with P0726 as for a roll;
  `filter` and `sort_by` would copy and are P0906; `xs[i] = v` loses the stack there
  (P0706). P0728 is no longer raised. These details follow A6 where B7 is silent and
  wait on the owner's review. The roll's site is
  the call's place in the code (`Component@offset`), so a replay rolls the same. The
  alternatives: a list value; what a loop leaves burned; a site written by the script.
- **A unique value made and only read vanishes where it is made** (P0706): a roll or a
  stack read through a property (`Loot.roll(@t).count`, `.first`), inside text, or
  handed to a struct's function, which reads what it is given. Until 2026-12-04 only the
  engine's backstop caught it, failing the run `unbalanced` at its end. The error names
  what is read and points at the call that made it; nothing is offered as a fix (a `let`
  alone doesn't hand the stacks on). The alternative: a warning, with the backstop
  still failing the run [decided under the owner's delegation, 2026-12-04].
- **`needs` on a block** keeps the component on the block's cell, as the engine's block
  component its part's key names (`game:jar--public`): the record is read when the
  block's run starts and written when it ends, if it changed, as the mod. `on broken`
  reads it as it was when the block broke, from the record the engine keeps for that run
  (broken-record, 2026-12-04, below; before it, the starting values). A needed component hears no
  events, has no settings, raises no event, doesn't wait, names no `entity` (P0465), keeps
  vars of one audience and the engine's kinds, and its block offers no trait and doesn't
  wait (P0456). The alternatives: a record read and written at each use; the last values
  in `on broken`; limits widened as the engine's block components grow. Since
  block-cells (2026-12-04, below) it may also keep coins and int-keyed maps of items or
  coins, in the engine's item cells on the block.

How world-fill built the `Area` type and `wait world.fill` [built 2026-11-20 on the
engine's E1 (bulk-12); the `Area` type, its box and the count with `fails` are the owner's
decisions of 2026-11-20; each other call below decided by the owner, 2026-11-20, accepting
the provisional call, with its alternative]:
- **`Area` is a prelude enum of shapes**, `enum Area { box(from: BlockPos, to: BlockPos) }`,
  so zones, selections and brushes can share it later. A new shape is a new case, added
  at the end. The alternative: an opaque host type with members, which needs a new
  representation in the IR, the codecs and the declarations before it can be kept or sent.
- **A box is written `Area.box(a, to: b)`** (or `.box(a, to: b)` where an `Area` is
  wanted), either corner first, both ends in: labelled after the first value as every call
  is. The alternative: `Area.box(a, b)`, an exception to the labelling rule.
- **A `match` over an `Area` needs `else`** (P0715), so a shape added later breaks no code.
  The alternative: exhaustive matches, which break when a shape is added.
- **`world.fill` is only waited** (P0824): `wait world.fill(area, with: @kind)`. The
  alternative: a call that gives the job, for a later `wait`, which would put job ids into
  the language.
- **The wait gives the count of cells changed and fails `FillError { refused(reason),
  conflict }`**, handled where it stands: `??`, `?? return`, or a `match` whose arms don't
  wait, its success named with its type (`n: int => { … }`). `try` doesn't pass it up: a
  function that waits can't fail (P0807). The alternative: passing it up with `try`, which
  would first need that rule changed.
- **A refusal at the call is `refused`**, the same failure as one when the fill validates,
  and the call doesn't pause. The alternative: failing the run at the call, as `world.drop`
  does.
- **`refused`'s words:** `protected` says the protection's own words; another case with a
  code says `case: code` (`other: too-large`, `not-permitted: build.edit`); a case with
  nothing says its name. The alternative: a case of `FillError` per engine refusal, tying
  the language to the engine's list.
- **A fill acts as `set_block` does**: the player who caused the run, else the mod, in the
  run's world; the block is its type's default value. The alternative: always as the mod.
- **A shape the engine can't fill is refused at the call in words.** No such shape exists
  yet. The alternative: refused by the checker.
- Built (areas, 2026-12-01): a var keeps an `Area?` and a `BlockPos?`, saved and synced,
  and with them any enum whose cases carry plain values or places, as one that may be
  missing, as it keeps a `Vec3?`. `==` on two areas compares the cells they hold (a box
  written either corner first is the same box), and on two `BlockPos` each axis.
  `area.contains(pos)`, `area.cells` (from the smaller corner, along `x`, then `z`,
  then up `y`; at most 32,768, as a fill takes, or the run fails) and `area.bounds`
  (the smallest box that holds it, its smaller corner first), worked out by the
  compiled code. Any code makes a `BlockPos` from its numbers, `BlockPos(x: 4, y: 64,
  z: -2)`, labelled as a struct's fields are (the spelling Circuit's tier 2 proposal A1
  suggested, confirmed when the owner approved TIER-2 part A, A1 to A7, on 2026-12-02). Not built: sending one (an event's or
  another mod's call); a selection's or a stroke's `area` (below). A zone's `area` is built
  (text-areas, below).

Text shown to players and a zone's area [built 2026-12-04, text-areas: Patina
`lang/text-areas`, the engine's `l10n/text-areas`]:
- **A bool never goes into text** [the owner's decision, 2026-12-04]. P0328 stays: each
  reader reads words the mod chose, so the code chooses them with the value (`if lit {
  "The lamp is lit." } else { "The lamp is out." }`). Its help says so and names this
  decision. The alternative: "true"/"false" (or translated yes/no) in the text.
- **A quantity reads as its number in the reader's locale plus the unit the mod wrote,
  with no unit conversion** [the owner's decision, 2026-12-04]. screens-text-1 had
  rejected "every quantity as a number of its unit" with no unit; the reader's own
  units (feet for metres) were the other alternative, refused.
  - The unit is the quantity's own as the language writes it: a distance `m`, a speed
    `m/s`, an acceleration `m/s²`, a rate `/s`, after a space except the rate's
    (`12.5 m`, `4 m/s`, `9.8 m/s²`, `2/s`). A quantity is kept in that unit, so the
    number is the value itself, the engine's float argument, written for the reader
    (`12,5 m` in French). To show another unit the mod divides and writes that unit's
    words: `"{far / 1cm} cm"`, a float [decided under the owner's delegation,
    2026-12-04]. The alternatives: the unit the value was written in at its literal
    (lost once it is a value), or a format syntax (`{far in cm}`), a new form.
  - The unit is the message's own words, after the value: the catalog reads
    `{ $far } m`, so a translator sees it and may write the unit as the language does
    (`м`); it is never converted. No engine argument kind is needed [decided under the
    owner's delegation, 2026-12-04]. The alternative: a `LocArg` of a number and a unit,
    which the engine would format, hiding the unit from translators.
  - In a `string` (words the same for every reader) a quantity stays P0328, made a whole
    number of its unit first, as before.
- **A time of day in text reads `HH:MM`, 24-hour, for every reader** [the owner's
  decision, 2026-12-04]. lang-core-3 already wrote it so (`StrOp::ClockText`, `08:30`),
  and it crosses as the message's words (a string argument). Kept that way: one fixed
  form needs no reader's machine, so the compiler formats it and the engine gains no
  time-of-day argument and no wire change [decided under the owner's delegation,
  2026-12-04]. The alternatives: a `LocArg` for a time of day, which only a form per
  reader (12-hour for some) would need, or a rule through `TimestampMs`, which is a
  moment, not a time of the world's day. Its variable is named for the value now
  (`{at}` is `$at`, not `$v1`), as every other value's is.
- **An area comes from a zone's data file** [the owner's decision, 2026-12-04; B6]. A
  zone is a placed thing whose archetype's data file declares its trigger volume
  (`"manifold-ai:trigger-volume": (size: (6, 6, 6))`), the volume the engine watches for
  `zone_entered` and `zone_left`. `zone.area` (`Entity.area: Area?`) is the cells it
  holds where it stands now, an `Area.box`, usable as any area: kept, compared,
  `contains`, `cells`, `bounds`, `world.fill` and `world.protect`.
  - The engine says which cells: those whose centre is inside the box, its low ends in
    and its high ends out, so a volume `size` blocks across holds `size` cells on that
    axis wherever it stands (`entity.zone-of`, new in the engine's contract; a WIT
    function, no new engine content key). Protecting a zone's area keeps the cells its
    entering is heard in [decided under the owner's delegation, 2026-12-04]. The
    alternatives: the compiler reading the archetype file at build (wrong once a pack
    patches the size, and blind to where the zone stands), or the cells the box touches
    at all (one more on each side than its size when it stands on a cell's centre).
  - `none` for an entity with no trigger volume, one of no size, or one that is gone;
    the area is of the zone's own world, so code running there protects or fills it.
    Server code. The `on zone_entered(zone: Archetype?)` event still names the zone's
    kind only; code that wants the area is the zone's own (`entity.area`) or holds the
    zone [decided under the owner's delegation, 2026-12-04].
- **A selection's and a stroke's area wait for the Studio** [the owner's decision,
  2026-12-04]: they come with the Studio's tools that make them, not before.

Decided by the owner, 2026-11-20 (blocks-1's engine asks E3 and E6), where the language
meets them; the E6 items are built (the engine's bulk-12, the compiler's blocks-e6, below),
and E3's items held in a block component since block-cells (2026-12-04, below):
- **A block component may hold items** (item cells in the engine's ledger). On a break,
  `on broken` sees the contents first and may move them; the engine then drops whatever
  the ledger says is still held, so nothing is lost or made twice.
- **A break drops its state's loot**: it rolls the loot table of the state broken, seeded
  by the cell and the tick the break commits, and the type's single item stays the drop
  of a state with no table. This is what `world.break_block(at, drops: true)` and a
  player's break drop.
- A block's looks and light per state are data and change no language: one model with
  parts per state (`when` on its elements) by default, a whole model for a state a type
  opts into, and light per state first.

How block-cells built E3's items held in a block component [built 2026-12-04, Patina
`lang/block-cells` on the engine's `blocks/item-cells`]:
- **The engine keeps a block's items and coins in item cells of the block's own**, the
  block component `manifold-item:cells`, and a broken block's in a holding record until
  its `on broken` has run [the owner's decision, 2026-12-04: decision 10(a) approves the
  content key and the holding record, and nothing else new].
- **A component a block needs may keep coins vars and int-keyed maps of items or coins**
  (`var coins: Coins`, `[int: ItemStack]`, `[int: Coins]`, or a map of a struct of
  them), each coins var and each entry's value a cell of its own, named as an entity's
  are (the component's code key, `game:jar`, and the var's name or `stacks/3`). The
  record keeps the rest: never the coins, and the maps' rows (what each entry shows)
  last, as one opaque field named after the first map, since the engine takes an opaque
  field only last. A `sync var` of coins is refused (P0456): the cells aren't sent to
  players' machines. A map of plain values is still refused. The alternatives: the rows
  in a record kind of their own (the engine's block schema has none); a plain
  `ItemStack?` var (no component keeps one) [decided under the owner's delegation,
  2026-12-04].
- **A component that keeps only coins has no record on the cell**: no declaration is
  written, and its frame starts empty in each run. The alternative: an empty record
  [decided under the owner's delegation, 2026-12-04].
- **Its cell ops in a block's run are the run's own cell's**, chosen when the call runs:
  the block's when the id is the run's cell's (its subject), else the entity's, so the
  same component on an entity keeps its cells there. The alternative: choosing at build
  time, which would bar the component from entities [decided under the owner's
  delegation, 2026-12-04].
- **The first put makes the block's cells record**, which stays the block's while its
  type is the same; an emptied record is kept, and a block replaced by another type drops
  all of it. The alternative: a record made with the block [decided under the owner's
  delegation, 2026-12-04].
- **A broken block's cells wait for its `on broken`**: the break moves its record into a
  holding record in the item save state; the `on broken` of the block that stood there
  reads it and takes from it, and nothing is put into it (`not-permitted("cells.broken")`);
  the engine drops what is left before the next apply slot after that walk, stacks on the
  ground at the block (as a container's spill does) and coins, or a stack the ground
  refuses, to lost-and-found custody. A second break at the same place before the drop
  drops the first's. Nothing is lost or made twice. The alternatives: dropping at the
  break, before `on broken`; letting `on broken` put back [decided under the owner's
  delegation, 2026-12-04].
- **A run's block cells are in one world space, the run's**; another is
  `other("other-space")` [decided under the owner's delegation, 2026-12-04].
- **No protocol bump**: the cell's reference is in no wire or save type. The contract
  change is additive (`block-cell-ref`, `read-block-cell`, `block-value-of`,
  `take-from-block`, `put-into-block`, the feature `block_cells`), and a build whose
  block keeps items or coins against an engine without `block_cells` fails in words
  [decided under the owner's delegation, 2026-12-04].
- **A held map's entries in `on broken`** were left unbuilt here: the map's rows are the
  record's, which went with the block, so the map read empty there and its entries
  dropped. broken-record (below) reaches them.

How broken-record reached a held map's entries in `on broken` [built 2026-12-04, Patina
`lang/broken-record` on the engine's `blocks/broken-record`]:
- **The engine keeps a broken block's record until its `on broken` has run**, the same
  way it keeps the coins, so the code reads and takes a held map's items there, and what
  is left drops after the run. No new language surface: reading a held map in `on
  broken` just works [the owner's decision, 2026-12-04].
- **Every record removed with a block a `broken` handler hears is kept**, by its cell and
  key, from the commit that removes it to the next block-event step after the one that
  raised its `broken` event: exactly the walk that runs its `on broken`. A record removed
  by an explicit `remove-component`, or with a block nobody hears break, is not kept; a
  second break at the same cell before that step keeps the later one's. The kept records
  are not saved: a restart between the break and its step raises no `broken` event
  either. The alternatives: keeping only records of the mod whose block broke; keeping
  them in the item save state with the broken cells [decided under the owner's
  delegation, 2026-12-04].
- **A run reads one with `world-edit.broken-component-at(space, pos, key)`**, beside
  `component-at`, under the feature `broken_records`. The compiler reads a needed
  component with it in the `on broken` of the block that stood there, and with
  `component-at` everywhere else; against an engine without `broken_records` it reads
  the cell's, as before. Additive contract, no protocol bump; the script port's
  `component_at` takes a `broken` flag rather than a new field. The alternatives: a
  `component-at` that falls back to a broken block's record (another run reading the
  cell would see it too); refusing to build against an older engine [decided under the
  owner's delegation, 2026-12-04].
- **What `on broken` changes in the record is still not kept**: the block is gone, so
  nothing is written back. Only what it takes from the block's item cells moves
  [decided under the owner's delegation, 2026-12-04].

How blocks-e6 built per-state looks, light and loot [built 2026-11-20 on the engine's E6,
in bulk-12; each call below decided under the owner's delegation, with its alternative]:
- **No syntax**: a block's looks, light and loot per state stay its definition's; a script
  changes a property and the engine draws, lights and drops what the definition gives
  that value (the owner's call above). The alternative: a script-side declaration
  (`look when stage == 4 { light 7 }`), data in code and a declaration channel to the
  engine.
- **A state's `when`, and a model part's, are checked at their line** (P0625): a
  property the definition doesn't declare (with the closest), a value it doesn't take, a
  number where the engine reads a string (a fix quotes it), a `when` naming nothing. The
  alternative: left wholly to the engine, which refuses the whole type at load with no
  place in the file.
- **Only a definition a script is typed from is checked**, as its other fields are (P0461,
  P0462, P0477). The alternative: every definition the mod lists, a validator for data
  that runs no code.
- **A state's loot table is checked against the catalog** (P0615), as a data file's
  asset key is. The alternative: the engine's data stage, at load.
- **The rest of a state stays the engine's**: light values, models, textures, the
  shape-kind rule. The alternative: the loader's rules mirrored, two copies that drift.
- **The hover on a property lists the states and parts that switch on it.** The
  alternative: a hover inside the definition, which the language server doesn't read
  (no declared data kind); not built.
- **The corpus's `nightbloom.block.ron` is in the engine's form** (a cross per stage,
  light and a loot table at 4), not the design's (`models`, `light`, `drops`).
- **The e2e is a test-only glowcap in `patina-crops`**, broken grown as a hit breaks
  (`submit_cell_break`); its script's own break was an ignored test until the engine
  planned a script break's yield (bulk-15; it runs since screens-text-1 `044d30c`). The
  alternative: a test mod of its own, a second rig.
- Not built: a hover or completion inside a block definition.

- **Asking about an area** (TIER-2 A1): `world.count(@kind, in: area)` and
  `world.find(@kind, in: area, at_most: n)` read an area's cells one by one through the
  engine's `world-edit.block-at`, so they see this tick's edits as `world.block_at`
  does, and ask a value's type only when it differs from the cell before. They don't
  use the engine's region read (`block-read.read-region`): it reads the world as the
  last tick left it, and a count that missed the run's own edits would disagree with
  `block_at` in the same run. An area is read whole or not at all (more than 32,768
  cells, a cell not loaded or a type the game lacks fails the run), as a fill is
  checked; a count that left out what isn't loaded would be wrong without saying so.
  `world.count` with an `in:` is the block count; without one it counts things, as
  before. `place.block` rounds each number down and `cell.centre` adds half a block on
  each axis [decided under the owner's delegation, 2026-12-02].

## Creatures

- A creature's brain stays data: the engine's brain files declare senses, memories,
  activities, how it chooses and its state trees, and keep it traceable, cheap (level of
  detail and the AI budget), deterministic and hot-reloadable. Scripts fill in only what
  data can't say, and talk back through memories and events. Most creatures need no
  script [H1].
- A brain file names script code with `Script("name")`: something on one of the
  creature's own components (`Script("Magpie.shininess")` when two have it), or on a world
  component with `world.`. Each slot expects a shape: a consideration's `input` a
  compute-only function returning a number, a task a function returning `Outcome`, a
  target a setting, `var` or compute-only function giving an entity or position, a
  condition a compute-only function returning `bool`, an impulse an `event` [H2].
- The compiler reads brain files and checks both ways: wrong names and shapes are errors
  in the brain file, deleting a used function is an error in the script, renaming updates
  both. Shared and parent brains are checked per creature. Data passes no arguments;
  reuse comes from components. No global keys: hook names are kept per mod, so a brain
  file names its own mod's code as above and another mod's with that mod's name
  (`Script("base-logic:flee_score")`). Code in the brain's own mod needs no `pub`; a hook
  another mod's brain names must be `pub` (X4), and it runs as its own mod [H2; hooks
  from other mods agreed with the script-host-access engine spec, 2026-11-10].
- Another mod's `Script("mod:name")` is checked against that dependency's published
  surface, which lists each `pub` component's `pub` functions with whether they compute
  only. A mod that isn't a dependency is an error naming the fix. Renaming a function does
  not yet update the brain files that name it: the build says what broke (a studio
  refactor, not built) [decided under the owner's delegation, 2026-11-16].
- A score (consideration) takes the candidate target, typed from the brain file, or nothing,
  and returns a plain number in its natural scale; the brain file maps it with `min`,
  `max` and a curve. Values with units are made plain first (`distance / 1m`) [H3].
- Scores, conditions and target functions compute only: they read anything (settings,
  vars, the target, memories, world queries) but change nothing: no `wait`, var changes,
  `emit`, world edits, items, `tell`, `start` or `random`. The checker infers this (no
  keyword; the studio shows a "computes only" badge), the same rule as closures and
  struct functions. The engine checks it too, running them in its read-only mode, and the
  checker takes what counts as a change from the host description's effect classes, not
  from a list of its own. Fuel-limited: out of fuel scores 0 and is flagged [H3].
- The checker follows the rule through every function called and errors at the first
  change. What the engine's read mode admits comes from the host's `call_modes`, so a
  `kept` member counts as a change [decided under the owner's delegation, 2026-11-16]. A
  call on another entity's function that computes only is allowed, the mod's own as its
  body shows and another mod's as its surface says (creatures-1b, below). A call through
  a trait counts as a change even when the function only reads, until a trait's
  functions can declare it (C16).
- A step (task) is a function returning `Outcome`: `.done`, `.failed`, or `.failed(reason)`
  with one of the engine's fail codes (`.full`, `.target_gone`, `.timeout`…), which goes
  into the brain's trace (`other` when none is given). `.failed` counts toward the thrash
  rule and the brain chooses again. Every way out must say how it ended. It can `wait`,
  may take the target typed from the brain file, and runs beside built-in steps [H4].
- When the brain switches activity, or the creature unloads or goes offline, a running
  step is stopped at its current wait like a cancelled `Task`: changes before that wait
  stay, `defer` cleans up, and the brain chooses afresh on return. Steps return a value
  rather than `fails`, because giving up is a normal result, not something to undo [H4].
- A task's paused state (its frames and its wake) travels to the engine with each call,
  and the engine keeps it with the running task, never saved, up to 16 KiB; past that the
  task fails `other` with words. A task asked before its wake runs nothing. `wait until`
  and `start` are refused inside a task. After a code reload, a waiting task carries on if
  its frames still match a wait the new code has: each task hook declares the waits its
  frames may be at. Otherwise the engine stops it on the old code first, so its `defer`s
  run, and the creature chooses afresh on the new code. Each hook also declares its
  component, and a creature without that component doesn't link the hook; the slot keeps
  its default [decided under the owner's delegation, 2026-11-16; the stop on the old code
  and the declared waits and component 2026-11-19, built 2026-11-19 (D13, D15)].
- When a creature is despawned, its running task's stop runs at the engine's next flush
  point in the same tick and sees the creature as it was. Writes to the gone creature are
  dropped, and "at its feet" is where it stood. A placement on the ground where no chunk
  is loaded is refused, and what the creature carried stays carried
  [decided under the owner's delegation, 2026-11-16].
- An activity whose own step picks up its target keeps that target while the creature
  carries it, even though the pick-up cleared the memory it came from. While it carries it,
  the same activity's other targets aren't candidates; other activities compete as always
  [decided under the owner's delegation, 2026-11-16, engine asks E22 and E24].
- `look_at` turns the creature's head; a task's look is let go when the task ends. A brain
  hook turning its own creature's head needs no `entity.others`
  [decided under the owner's delegation, 2026-11-16].
- `on given(stack:, by:)` takes its values by position. A handler that names no stack
  leaves the gift where it landed; one that does lifts it from its slot inside the run, so
  a failed run puts it back [decided under the owner's delegation, 2026-11-16].
- `defer { … }` runs when the block it's written in ends, however it ends: any `return`,
  reaching the end, or being stopped (an activity switch, `cancel()`, unloading), in which
  case it runs at the paused wait. It counts only once reached; several run last first; it
  belongs to its block, so in a loop it runs each pass. A stopped chain of calls unwinds
  innermost first. No `wait` inside and it can't fail; if the function fails, the undo
  covers its defers too. The engine releases its own resources; `defer` is for the
  script's state. This settles clean-up when a task is cancelled [H5].
- A `match` arm and an `if` or `else` branch are blocks: a `defer` in one runs when that
  arm or branch ends. A `defer` inside a `defer`'s body runs when the outer body ends.
  `return` and `fail` are errors inside a `defer`
  [decided under the owner's delegation, 2026-11-11].
- Scripts talk to a brain through memories: `brain.remember(kind, value:, for:)`,
  `brain.recall(kind)` and `brain.forget(kind)`, typed by the kind declared in data
  (lasting as the kind says unless `for:` overrides it). Writing one wakes the creature
  and is itself the brain's memory event, so impulses and transitions react to it [H6].
  The value is labelled, following the rule that the first argument is bare and the rest
  are labelled; it holds for the engine's prelude as for creators, as rung 11 decided for
  `set_block` [decided under the owner's delegation, 2026-11-16].
- `brain.style = @game:tame` sets the engine's styles (allow, forbid or scale activities):
  the lever for moods. `Event([Script("name")])` reaches the brain through engine signals
  when nothing needs remembering. `brain.activity`, `brain.target` and
  `on brain.activity_changed(from:, to:)` are for following along. Scripts never choose
  the activity; forcing behaviour is a memory with a high-rank impulse, or a style [H6].
- Script hooks follow the brain's detail tiers (Full, Reduced, Dormant) because the brain
  calls them, and the fuel they use is charged as work units in the shared AI budget.
  Under heavy load the engine's last degradation step skips script scores for Reduced
  creatures; a skipped score counts as 0 [H7].
- A component's own timers on a creature pause while it is dormant and get `on catch_up`
  on waking (dormant counts as away, as in B5). `brain.keep_awake = true` pins one awake.
  The studio, `/ai budget` and the profiler show each hook's cost, per hook rather than
  per creature [H7].
- The wake's catch-up is the reload's: the engine stamps an entity carrying a component
  with a catch-up when it goes to sleep (`Dormant` added, whatever put it down: the AI's
  LOD pass for a creature) and queues the same `Entity.catch_up` (host event 33) when it
  wakes, `away` the time asleep and `missed` its timer's runs in it. No event of its own,
  no new binding: `Entity.lod_changed` is left out, and the compiler builds nothing new
  for it. One saved while asleep is saved with its sleep's stamp, so a restore counts
  the time it slept before the save too; one that unloads asleep is never also heard
  waking [catch-ups; decided under the owner's delegation, 2026-12-04].
- A player rejoining is their body reloading (B5's "when their entity reloads"): the
  engine stamps the player record at each capture and queues the body's catch-up when
  they join again, `away` the play time (and credited server-off time) since the record
  was captured, so a component on a body hears the time its player was gone, once, before
  its timers [catch-ups; decided under the owner's delegation, 2026-12-04].

How creatures-1 built these [built 2026-11-20; each call below decided by the owner,
2026-11-20, accepting the provisional call]:
- **`brain.activity`** is an `Activity?`, a key of the brain's data (`@game:steal`), none
  while the creature idles; **`brain.target`** is an `Entity?`, none when the activity is
  about a place. Both read anywhere, a score included. The decided H6 writes the change
  event's values as activities; here `on brain.activity_changed(from:, to:)`, heard through
  `needs brain: Brain`, hands `Activity?` values, none for idle (idle is not an activity
  of its own).
- **`on brain.target_changed(from: Entity?, to: Entity?)`** has the shape of
  `activity_changed`; the engine's activity and score beside it aren't handed on.
- **`brain.keep_awake = true` is set and never read**: the prelude's `host set`. Reading it
  is an error (P0226), and setting it is a change, so not in a score.
- **A memory of a tick reads as how long ago it was**, on the play clock (a `time`), and is
  remembered as how long ago (`value: 0s` is now), as the engine's memory age gives it to a
  brain.
- **A memory of a list of entities** is `[Entity]`, and a list longer than its kind holds
  fails the run in words.
- **`Event([Script("name")])`** names an event a component of the creature declares, and
  `emit` of it raises the brain's signal on the emitting entity. The event's values don't
  reach the brain. A brain hears its own mod's events only: another mod's or a world
  component's is P0484.
- **`Brain.hold_look` and `Brain.pause_path` are left out** ([host-api.md](host-api.md)): a
  script's look is `entity.look_at`, and a brain's path changes with what the brain wants,
  never paused.

How creatures-1b built the rest [built 2026-11-20 on the engine's creatures-1 asks
E1-E3; each call below PROVISIONAL, owner to confirm, with its alternative]:
- **`brain.style` is a `BrainStyle?`, a style's key** (`brain.style = @game:tame`; `= none`
  clears it). The styles are the `data/styles/` files of the mod and its dependencies.
  The set takes effect when the run succeeds; a key the world's data lacks, or a body with
  no brain, fails the run at the line, and against an engine without `brain_style` a mod
  that names one isn't built. The type is named `BrainStyle` because the prelude's
  `Style` is already `tell`'s text style. The alternative: `Style` for the brain's, and
  text styles renamed.
- **A memory of a tag is a `Tag`**: `brain.remember(@game:mark, value: @game:tag/shiny)`,
  and `recall` gives a `Tag?`. The engine keeps the tag's id in this world and a save
  keeps its key; remembering a tag the world's data doesn't declare fails the run.
- **A score, a condition or a target may call another entity's function that computes
  only**: the mod's own, as its body shows (one that changes something is P0491, saying
  what it does), or another mod's, as its surface says (`// computes only`) when the
  engine admits `call_on` in its read mode. Against an engine that doesn't, a call on
  another mod's entity counts as a change, while the mod's own needs nothing of the
  engine (its entry writes nothing back). A struct's function that doesn't act may make
  the same calls, sharing the rule. A trait's function still counts as a change (C16).
  The alternative: every call on another entity a change, as before.

## Input and prediction

- Input actions are declared in data (key, kind, Simulation or Local scope, default keys
  and pad buttons, rebindable). Scripts name them like assets: `on press(@game:grapple)`,
  `on release(@game:grapple, held: time)`, `entity.input.held(…)`, and
  `entity.input.value(…)` for axes. The compiler checks the action exists and its kind;
  the studio offers to create a missing one. Local actions are handled only by client
  code. Presses go to components on the player who pressed. `{@game:grapple}` in text
  shows the player's own binding [P1].
- Code runs on the server by default. `predicted on …` also runs on the presser's machine
  on the same input tick; if the server's answer differs, the presser's copy is undone
  (vars back to the server's, sounds cut, effects stopped, motions removed, position
  re-predicted). Predicted handlers are `predicted on press`, `predicted on release` and
  `predicted on entity.motion.ended` (of a motion predicted code started). Other events,
  including `use`, run on the server. Undoing isn't ending, so `defer` doesn't run. Only
  the presser predicts; a predicted cue plays at once for them and is sent only to the
  others. `server { }` inside predicted code is skipped on the presser's machine.
  `client` code runs on every machine and only changes looks [P2; the handler set agreed
  with the script-host-predicted engine spec, 2026-11-09].
- A predicted handler has its own fuel. The server gives its `server { }` blocks an
  allowance of their own on top, so server-only work never eats into the predicted part's
  share. At most 32 predicted handlers run for one input tick of one player [P2].
- Predicted code reads only what the player's machine has: its own body and aim,
  settings, synced vars (anyone's) and loaded blocks; reading a plain `var` is an error.
  It changes only what the engine can predict and undo: its component's own synced vars,
  a `Cooldown` of any `per` (its time is a reaction cooldown the player's machine knows:
  the user's, or the Cooldown's own entity's for `per: everyone`; ladder-on-base,
  2026-11-21, the orchestrator's call), motions and tags on its own body, and cues. World edits, items, damage,
  other entities and players, `tell`, `start`, `emit` and `request` go in `server { }`;
  `wait` isn't allowed. `server { }` is a statement. Called functions are checked the
  same way; another mod's function may be called only if its interface marks it safe in
  predicted code (X6), and the engine refuses an unmarked one on the presser's machine as
  a backstop [P3; cooldowns and the mark agreed with the script-host-predicted engine
  spec].
- **Tags read like a list** [P3; decided by the owner, 2026-11-21; built by
  tags-and-cues]: `entity.tags.contains(@t)`, `entity.tags.add(@t)` and
  `entity.tags.remove(@t)`, the verbs lists use. Predicted code adds and removes only on
  its own body, through the press's reaction (`predicted#set-tag`), outside
  `server { }` (P0826 inside: the player's machine skips it); elsewhere a change is
  P0825. Predicted code reads its own body's tags through the press, and another
  entity's only in `server { }`, where any entity's are read (`entity#has-tag`). Client
  code has none. `tags` is a view of the entity, as `input` is, not a list value. `has_tag`
  stays as the older spelling [the view, the block rule and keeping `has_tag` decided
  under the owner's delegation, 2026-11-21; the alternative to keeping it, refusing it
  with a fix, breaks mods for a rename].
- Motions are Patina, run by the engine. A motion is a struct offering the `Motion` trait,
  whose `step(body: Body, input: StepInput) -> Step` returns `.keep(velocity)` or
  `.end(reason)`; as a struct function it computes only (the engine runs it in its pure
  mode, with no reads of the world), and P7 keeps it deterministic. Each movement step,
  inside its movement code and on both machines, the engine calls the running motion's
  `step`, applies collisions and ground, reports `on entity.motion.ended(why:)`, and
  replays steps when the owner's machine corrects itself. One motion at a time:
  `entity.motion.start(m)`, `stop()`. The base library ships `Pull`, `Tether`, `Dash`,
  `Leap`, `Launch` and `Glide` (2026-12-04) with shortcuts (`entity.motion.pull(…)`), and
  they serve other mods,
  running as the base library; creators write their own the same way. Movement settings
  (`entity.movement.gravity`) are a second lever [P4, revised: first decided as fixed
  engine motions].
- `entity.aim` is the eye position and view direction from the press's input frame, so
  both machines cast the same ray: `entity.aim.trace(within:, hits:, shape:)` with
  `hits:` `.blocks`, `.entities` or `.anything` and `shape:` `.ray` or `.sphere(r)`. A
  `Hit` has `point`, `normal`, `distance`, `block`, `entity` and `region` (a key, the
  owner's decision of 2026-12-04 below D6's spawn). The server
  rewinds entities to where the player saw them, and its answer wins. `world.trace(from:,
  to:)` is for rays not from a player and is never rewound. The client only sends its
  aim [P5].
- A `client component` exists on every machine that can see its entity; its `var`s belong
  to that machine and are never synced or saved. It reads settings, synced vars of what it
  `needs`, the rendered world, the camera, `me` (the player at this machine) and Local
  actions. It may draw for the frame (`draw.rope`, `line`, `ring`, `text`), play sounds
  and local effects, shake the camera, update HUD values and keep local vars; it can't
  change synced state, edit the world, touch items or call server code, and asks the
  server with a `request`. It may use real time, `random` and `dt`. Server components
  can't need client ones. `on frame(dt:)` is fuel-limited per frame. Data stays the first
  choice for looks [P6].
- How rung 14 built client components [decided under the owner's delegation, 2026-11-17
  and 2026-11-18]:
  - A mod's client components compile into the same module as its server code, as the
    engine's `client` half. They don't go in a second module, and they reload the same way.
  - A client component is placed like any component, and its marker part and settings
    always replicate. Its `var`s are client-only parts of that machine's entity: never on
    the wire or in a save, gone when the entity leaves view, and untouched when a predicted
    run fails.
  - A mod has one frame system. It runs every client component's `on frame` on each
    entity carrying it, in source order, then makes one `draw-frame` call with the shapes
    the run collected.
  - A fault in one entity's `on frame` drops that entity's shapes and var changes for the
    frame and is reported in that machine's script problems with its line, without failing
    the run. The other entities still draw.
  - Fuel is the engine's per-mod frame grant, with no limit of Patina's own.
  - Client code reads its settings, its needs' synced vars, `entity`, `dt` and `me`.
  - Client code refuses each of these at its line ("Client code can only change how
    things look"):
    - server calls, a need's functions, `emit`, `start`, `wait`, amounts, and adding a
      component;
    - a write to anything but its own vars;
    - reading a `sync(owner)` or `sync(viewers)` var (this rung; `me` is the later way to
      lift it).
  - On a client an entity's id is that machine's handle, so ids compare only on one
    machine. `me` before this machine's body spawns ends that entity's frame, with no
    problem reported.
  - `entity.socket(@k)` written directly as a draw's end is the engine's socket anchor,
    resolved against the pose it draws that frame, with no engine call per frame. Used as
    a value, it asks for the drawn pose.
  - A socket key's name part is the model's socket name (`@base:hand_r` is `hand_r`),
    checked against the catalog.
  - The rope's style is fixed this rung, and looks come from data first.
  - Client code ran only on native hosts in rung 14; rung 15 (below) built the browser
    form, for predicted and client code together.
- How rung 15 brought Patina mods to the browser [decided under the owner's delegation,
  2026-11-18]:
  - `patina publish` builds the mod to ship, then hands the component to the engine's own
    packer (`cargo mod publish --component`), which transpiles it for the browser, runs
    the parity gate and packs the `.mod`. The packer's SDK must match the compiler's; a
    mismatch, a missing packer or a failed gate refuses the publish with its line.
  - The parity gate proves the browser runs a mod's code as native does: it runs every
    predicted handler and client frame system in both runtimes and compares what each did,
    every engine call and its arguments included. The browser half answers each engine
    call from what the native half recorded, so the gate tests the mod's code, not a copy
    of the engine.
  - The gate runs each case on a fixed stage: the mod's data and its declared
    dependencies', a floor and a wall across the presser's aim, and a target body. The
    receipt names the stage.
  - A case the gate can't compare (the stage can't answer as a player's machine would, or
    the code calls another mod) fails the publish. `--allow-uncompared` ships it anyway,
    and the receipt says so.
  - A mod in a development session reaches browser players without the gate, and a saved
    edit reloads in the browser between ticks: the next frame draws the new code, and the
    next press predicts it.
  - A mod that declares no system carries no system export.
  - Brushes and other kernel code don't run in the browser: it has no kernel executor yet
    (the engine's own track).
- Client code can open a screen about what its machine already has, with no round trip:
  `me.open_screen(@base:questbook)` opens a screen whose subject is the player, their
  team, world, realm or experience. It can't open one that needs viewers (an entity's
  `sync(viewers)` state) [P6; agreed with the screens-from-scripts engine spec].
- Determinism is enforced. In predicted code `random` is seeded from the world's
  prediction salt (a per-world value every player receives; never the terrain seed), the
  player, the press's input tick and the handler, and then counts its calls; `now()` is
  an error. Maths functions compile to the engine's deterministic versions (bit-identical
  on native and browser); every collection and query has a fixed order. The studio
  compares predicted runs on both sides and shows where they diverged: the first effect
  that differs, in the engine's journal order, not the source's. A run's synced writes
  come first (component by component in type-id order, each component's changed vars in
  declaration order, once each with the last value; a var put back counts for nothing),
  then its cooldowns, motions, cues and tags in the order the code made them, so the
  effect named can be a line below the first line that differed [as built in the
  engine `cf51a64ea5`: `manifold-host-core/src/predicted.rs:486-530` writes the staged
  synced changes, `:563-603` replays the buffered calls,
  `manifold-wasm-host-core/src/capability/script.rs:2189-2197` buffers a cooldown;
  pinned by the compiler's `e2e/manifold/tests/frost.rs`, where `casts += 1` is effect
  0 below the cooldown it started]. The same rules
  keep server code repeatable for replays; only `now()` and client code may differ per
  machine [P7; the salt agreed with the script-host-predicted engine spec, 2026-11-09].

- Predicted code is checked where it is written (P3), at the line, outside `server
  { }`: reading a plain `var`, changing one, calling the host for what only the server
  may do (by the host description's `predicted` column), calling a function on another
  entity, `emit`, `start`, amounts and `wait` are errors, and the fix wraps the line in
  `server { }` where that is the answer. A function predicted code calls is checked the
  same way, through what its body does (closed over the functions it calls); the error
  is at the call and names the function's line. Changing a synced var inside `server
  { }` is an error too (the player's machine skips the block, so the two would
  disagree), and so is setting, inside the block, a local declared outside it
  [decided under the owner's delegation, 2026-11-11].
- One source handler is one function on both machines: the engine calls it on the
  presser's machine and on the server for the same input tick, and `server { }` asks
  the host whether to run (`predicted.server-begin`). A `return` inside `server { }`
  ends the block first [decided under the owner's delegation, 2026-11-11]: it runs the
  block's own defers, ends the block, then runs the defers outside it
  [decided under the owner's delegation, 2026-11-13].
- Inside `server { }`, code has the powers of an ordinary server handler: it reaches
  other entities, it acts on the body's own lasting identity (`emit`, `start`, amounts),
  and a host call there is the server's. Outside a block, predicted code makes only calls
  both machines answer, and the engine fails a predicted run that makes a server-only
  call there [decided by the owner, 2026-11-11; the engine's check, 2026-11-13].
- Predicted code may change synced vars of components it `needs` on the same body,
  through their functions: the engine lets the player's machine write exactly the synced
  parts of the handler's component and of the components it needs on that body. Changes
  on other entities stay in `server { }` [decided by the owner, 2026-11-11].
- A setting that names an asset reads as tuned in a predicted handler, on both
  machines, when the player's machine knows that kind of asset: a block, a damage type,
  an effect, an item, a prefab, a sound or a tag. A team kind, an amount and a loot
  table are known only to the server: predicted code reads such a setting inside
  `server { }`, and reading it outside is an error at the read. The host says which
  kinds are which (`assets_predicted`). No script can declare a setting of a
  server-only kind yet, so that half has no end-to-end test
  [second engine wave, 2026-11-14; replaces "reads as its declared default"].
- The entity a predicted trace hit is a different number on each machine. Outside
  `server { }` predicted code may test whether there is one, and may not pass it to a
  function or put it into a value; inside the block it is the server's own. A value
  for it that both machines share is later work
  [decided under the owner's delegation, 2026-11-14]. That value is deferred past 1.0:
  P0847 stays, and nothing is reserved for it; adding it later breaks nothing, since
  keeping or passing a hit is an error today [decided by the owner, 2026-11-21].
- `holder` is whoever carries the component: for a component on a body, that body;
  for one on an item (O6), the player holding it. This compiler puts components on
  bodies only, so a predicted handler's target is its component's part on the
  presser's body [decided under the owner's delegation, 2026-11-11].
- A component with a predicted handler needs something the player's machine has to
  say the handler applies there, a `sync` var or a setting; its settings, and those of
  the components it needs, reach every player's machine, since predicted code reads
  them [decided under the owner's delegation, 2026-11-11].
- `on press` and `on release` without `predicted` are plain server handlers: they run
  once, on the server, for the body of the player who pressed, and may reach other
  entities and other mods, `emit`, `start` and `wait`. Nothing of them runs on the
  player's machine and nothing is undone. The engine gives a mod a press only as a
  predicted reaction, so the compiler relays it through a hidden predicted handler and
  the handler runs one tick after the press; none of that shows in the language, and a
  direct delivery later changes only the tick. A server `on release` is given `held`,
  how long the key was held, through the same relay a tick after the release
  (items-screens-1). This replaces "`on press` and `on release` run only as predicted
  handlers" (2026-11-11) [decided under the owner's delegation, 2026-11-14].
- A reaction cooldown's key is in the mod's own names (`"recharge"` is
  `<mod>:recharge`), so two mods never share one, and its time is the nearest whole
  number of input ticks at the session's rate [decided under the owner's delegation, 2026-11-11].
  The host keeps the key under the mod's id, so the compiled code hands it over as
  written: `"<mod>:recharge"` and `"recharge"` are one cooldown. One mod holds at most
  32 running cooldowns on one entity; a predicted start past that fails the run on
  both machines [second engine wave, 2026-11-14].
- A time given to the engine as ticks is rounded and kept within what the engine takes:
  a time below zero is zero. A cooldown of zero ticks is no cooldown, and a time under
  half a tick rounds to none [decided under the owner's delegation, 2026-11-13].
- `play_cue(sound, at:)` in predicted code plays at once on the presser's machine and is
  sent to the others by the server, and stops if the prediction is undone; anywhere
  else it is a sound at the point for the players in range [decided under the owner's delegation, 2026-11-11].
  The presser is not sent its own predicted cue again. A cue inside `server { }` is a
  sound every player in range hears, the presser too
  [decided under the owner's delegation, 2026-11-13].
- An entity trace (`hits: .entities` or `.anything`) meets one set of volumes on both
  machines: a character whose model has hit volumes by those volumes (rewound on the
  server to where the player saw it), any other body that moves as a player body by
  that body's box at its feet (not rewound: a box keeps no history). So a predicted
  trace decides alike wherever the two machines agree on where things stand, and the
  server's answer wins where they don't. (Replaces slice 6's "aim predicted code at
  `.blocks`".) [decided under the owner's delegation, 2026-11-11]
- A ray does not hit a body box it starts inside, on either machine
  [decided under the owner's delegation, 2026-11-13].
- Entity traces agree exactly, by rewinding everything: every traceable body keeps a
  short history of where its clients drew it, the server rewinds body boxes as it does
  hit volumes, and the player's machine uses the same candidates, pose, normal, hit
  count and tie-break [decided by the owner, 2026-11-11; built in the second engine
  wave, 2026-11-14, which replaces the entry above where it says a box is not rewound].
  A player's box, a character's hit volumes (whatever it is drawn with) and an agent on
  a path or between snapshots are traced to the bit alike on both machines when the
  server tested the instant the input frame claimed and the player's machine held the
  data either side of it; outside those conditions the ordinary undo settles it. Not
  covered: an agent riding a frame, and a body with no yaw.
- Motions [P4]: the host's surface declares `trait Motion { fn step(body: Body, input:
  StepInput) -> Step }`, `Body` (position, velocity, on the ground), `StepInput` (the
  step's length and how many steps ran), `Step`, `MotionEnd` and `Until`; a motion kind
  is a struct offering `Motion`, keyed `<mod>:<struct_in_snake>`, its fields its
  parameters (at most 64 bytes). `entity.motion.start(m, until:)` starts it:
  `.released(@action)` ends it when the player lets the action go, `.after(time)` after
  that many steps at the session's rate, `.itself` only by its own step. A step's
  `.end(why)` reaches `on entity.motion.ended(why:)` as the same `MotionEnd` case as the
  engine's own ends [decided under the owner's delegation, 2026-11-11].
- A motion's step sees its player's input [P4, revised]: `StepInput` gains `move` (where
  the movement keys point in the world, flat, length 0 to 1, turned as walking turns
  them), `look` (the way the body looks), `rise` (the up and down keys), `jumped` (this
  step), `jumping`, `sprinting` and `sneaking`. A body with no player, or a downed one,
  has no keys and no buttons. The engine computes `move` and `look` deterministically
  and sends them in the step call (engine feature `motion_step_input`); a step that
  reads them against an engine without it is refused at build. Reading an arbitrary
  held action is not part of it: its shape is a motion naming up to four actions when
  it starts (`start(m, until:, reads: [@game:dive])`, `input.held(@game:dive)`), built
  later. Found playtesting the swinging grapple, which could not be steered [the owner,
  2026-12-01: "Yes, build it", on `docs/proposals/2026-12-01-motion-input.md`; the
  names `move`/`look`/`rise` over the engine's `wish`/`aim`/`move_up`].
- An `acceleration` is a quantity: a speed over a time, written `9.8m/s/s` (any time
  units: `60m/s/min`) and kept in metres a second squared. A speed over a time is one,
  an acceleration for a time is a speed, and a speed over an acceleration is a time. A
  steered motion says how fast its keys push with one. `input.gravity` stays a `float`
  for now: making it an `acceleration` breaks every step that reads it, so it waits for
  its own migration [the owner, 2026-12-01, the same proposal's option (a)].
- The base library's motions are final, and `Glide` is one of them [the owner's
  decision, 2026-12-04]: `Leap(toward:, lasting:)` and `Launch(velocity:)` (base-player)
  keep the shapes base-lib-4 gave them, no longer provisional. `Tether` does not respond
  to the movement keys: a rope the player steers is a game's own motion. base-player
  gains `Glide`, a slow, steered descent (the motion-input proposal's question 4).
- `Glide`'s shape [decided under the owner's delegation, 2026-12-04]: `Glide(sink:
  speed, speed: speed, steer: acceleration)`, started by `entity.motion.glide(sink:
  2m/s, speed: 8m/s, steer: 16m/s/s, until: .itself)` (each value the default). Each
  step the body falls on its gravity (`input.gravity`) but never sinks faster than
  `sink`; its flat velocity is held to `speed`, then turned toward the keys'
  (`input.move * speed`) by at most `steer` a second, and kept when no key is held. It
  ends `arrived` when the body lands; started on the ground, at its next step. The
  alternatives: flying along `look` (a wing steered by where the player looks), or a
  fixed glide ratio; the keys steer as walking does, which is what `input.move` is for.
- A game starts a dependency's motion itself (K1c) [decided under the owner's
  delegation, 2026-12-04]: `entity.motion.start(Dash(along: away, speed: 10m/s),
  until: .after(1s))` from a game's code, server or predicted. A dependency's surface
  lists the traits its `pub` structs offer but its private ones, the host's `Motion`
  among them (`pub struct Dash: Motion { … }`), so P0423 no longer refuses the struct;
  and the kind started is the struct's mod's (`base-player:dash`), not the caller's:
  the checker names the struct `<its mod>:<struct_in_snake>` and the host is handed
  that whole key, on the server and on the player's machine alike, as the predicted
  effect both machines record. The dependency's step runs it; the game sends the
  struct's bytes as the dependency reads them (its fields, from its surface).
- `on entity.motion.ended` runs only as a predicted handler in this compiler: the end of
  a motion predicted code started, chained to its press on both machines [decided under the owner's delegation, 2026-11-11].
- Which body an end's handler sees: an end the step decides at a wall or a ledge sees
  the body after that step; an end decided before the step (the motion's time ran out)
  sees the body the step began from; an end decided by input (a stop, a replacement)
  sees the body of its input frame, as a press does
  [decided under the owner's delegation, 2026-11-13].
- Every component on the body with a `predicted on entity.motion.ended` handler hears
  the end of a predicted motion, not only the component whose code started it. Each
  hearer is its own reaction: predicted, answered and undone by itself, and all of them
  are undone when the reaction that started the motion is. A hearer cannot yet tell
  which motion ended, so it hears every predicted motion's end on its body
  [decided by the owner, 2026-11-13; built in the second engine wave, 2026-11-14]. An
  item component whose reaction started the motion hears the end for that item alone.
  A motion started before a code reload has its end handled after it by the same rule.
- Places and speeds: `Vec3` (the place type, `hit.point`'s) has `x`, `y`, `z`
  (distances), `length` and `normal`, adds and takes away, and scales by a number or a
  quantity; `18m/s` is a `speed`, a speed for a time is a distance and a distance over a
  time a speed [decided under the owner's delegation, 2026-11-11].
- A reaction cooldown server code starts or reads (`player.start_cooldown(…)` in `on
  use`) is the same engine cooldown predicted code uses, counted from the player's next
  press, so the player's machine predicts against it once it arrives [decided under the owner's delegation, 2026-11-11].
- `make_noise(loudness:)` is a sound creatures hear, as far as that many blocks away; the
  server's alone [decided under the owner's delegation, 2026-11-11].

## Mods working together

- Contracts between mods live in a mod both sides depend on: the base library for common
  vocabulary (Freezable, Burnable, Powered…), or a contract mod (`kind = "contract"` in
  `mod.toml`) holding only traits, events, enums and structs. The engine provides the
  mechanism, the base library the vocabulary. The studio and registry show who offers and
  uses each contract [X2]. (Built since crossmod-1: a contract mod's build checks it holds
  only traits, enums and structs, P0448, and writes its surface and no component; since
  crossmod-unignore, on the engine's E3 (bulk-16), it publishes, packed with no code.)
- A `trait` lists functions and events, no state. Defaults may use only the trait's own
  functions. Trait functions can't `wait` (use `start`) and may `fail` if the trait says
  so. Components and blocks offer traits with `: Freezable, Burnable` and must have every
  function with exactly its types; the studio stubs missing ones [X3]. (Built: a struct,
  a component since crossmod-1 T, and a block type since trait-remainders, through its
  cell export's `failed`, may offer a trait function that `fails`.)
- A trait's function that may change the world is marked `acts`, in the trait and in each
  type that offers it; every other one computes only, for a component and a block type
  as for a struct (P0491 where an offerer's function breaks it), so a score, a condition
  or a target may call it through a thing (H3, FL C16). base's `freeze`, `ignite` and
  `power` say `acts` [provisional, trait-remainders, 2026-11-22; extends the owner's
  2026-11-16 `acts` from struct functions to every offerer].
- A trait is used wherever a component works: queries, `with`, `entity.Freezable?`, as a
  type, and its events. Only what it promises can be called, plus `.position` and
  `.entity` / `.block` [X3]. (Built since trait-remainders: `with` a trait in an `if let`
  and a handler's parameter, `e.Freezable` the thing found; a function's parameter can't
  name one, P0210, since its callers couldn't say what they pass offers it.)
- **A trait's event carries the values the trait declares** [decided under the owner's
  delegation, 2026-12-04, fixing a defect base-lib-5 found: an offerer's copy of a
  trait's event had no values]. A component offering the trait raises it with them
  (`emit power_changed(state)`), a component that declares the event itself declares the
  same values (P0511 where they differ), and a hearer is handed the thing, then the values
  in order (`on Powered.power_changed(thing: Powered, state: bool)`; a needer of the
  offerer, `on lamp.power_changed(state: bool)`). The values go in `raise-trait`'s `args`
  as a component's event's go in `raise`'s, and the trait's shape names their types (an
  event with none keeps the shape it had), so mods built against two shapes of one
  trait don't hear each other's events wrongly. The alternative: a trait's event never
  carrying values, its hearer asking the thing (`thing.is_powered()`).
- A glue mod that depends on both can `extend beltworks.Conveyor: Freezable { … }`, using
  only the other mod's pub surface. Each type offers a trait once per server; clashes are
  refused at load [X3]. (Built since crossmod-1: the glue's offer; since the engine's E5
  (bulk-19), the clash: the mod later in load order is refused, named with the other.)
- Built for blocks 2026-11-16. `world.all(Freezable, within:, of:)` finds blocks and
  entities in one search, nearest first, at any distance the region query takes (up to
  256 m), and costs nothing for chunks that hold no offering block. A thing found is
  good for its tick by the engine's handle; a thing kept past the tick (in a `var`,
  across a `wait`) is kept by its lasting form: an entity's lasting id, or the block's
  cell. A mod calls its own blocks' offered functions directly, as it does its own
  components'. A thing never crosses into another mod, since a `pub` function can't take
  one. Only a mod that keeps things, or whose own blocks offer a trait it searches, pays
  for the larger thing [decided under the owner's delegation, 2026-11-15 and 2026-11-16].
- A struct offering a trait has each function the trait promises with exactly its
  parameters and result, unless the trait gives a default; a missing or different one
  is an error at the struct naming the signature to write. A call on a struct value
  goes straight to its type's function: static dispatch, no table [decided under the owner's delegation, 2026-11-11].
- Generics go as far as traits need, and no further in this compiler: a parameter whose
  type is a trait (`motion: Motion`) takes any struct offering it, and the call is made
  for the struct's type (the host's `entity.motion.start` gets the struct's name and its
  value as bytes; each struct offering `Motion` gets its own step entry) [decided under
  the owner's delegation, 2026-11-11]. A mod's own function taking one has a copy for
  each struct type it is called with (`Board.add#Square`), and a trait call in a copy
  goes straight to the struct's function, keeping the promise above. A trait value
  whose struct isn't known where it is passed (a field's) calls the function itself,
  which finds the struct by its name [per-type copies decided by the owner, 2026-11-20;
  built 2026-11-20, lang-core-4 and generics per type]. A call through such a value works
  out its struct once (its place among the offering structs, and its fields decoded) and
  branches on the place; a data record of a kind the mod keeps holds its trait values
  worked out already, once a revision, so a happening's call through each task's kind
  neither compares names nor decodes [trait-values-in-data, 2026-11-21]. A unique struct isn't passed
  where a trait is wanted (P0729): a trait parameter reads its value and takes none to
  hand on, and a unique value crosses a call only into a parameter of its own type,
  whose function must hand it on [generics per type, built 2026-11-20; decided by the
  owner, 2026-11-20, accepting the provisional call. The alternative, moving it in and
  holding each copy to the move rules, would make whether a call compiles depend on the
  function's body, not its signature, and its errors would point inside a function the
  caller didn't write for it]. A trait structs offer is a struct's field's or a map
  value's type, holding any struct offering it (lang-core-4, below). A
  trait as a `var`'s or a list's type, a thing kept, is built (below; 2026-11-19).
- `extend Motions { fn … }` adds functions to a type of the host's (or a struct) within
  a mod: inside, the value is `self` and the type's functions are called bare
  (`start(…)`), and outside they are called on a value like the type's own
  (`entity.motion.pull(…)`). The base library writes its shortcuts this way [decided under the owner's delegation, 2026-11-11].
- Within a mod, C3 and D5 stand. Across mods only `pub` things exist (components,
  functions, events, settings, vars, traits, enums, structs); everything else is private.
  Other mods read a `pub var` but never write it, calling a `pub fn` instead; `pub var`'s
  C3 meaning applies only inside its own mod. Public signatures must be public all the
  way down. Data keys stay addressable. The studio lists a mod's public surface [X4].
  Another mod reads a `pub var` through a getter the compiler generates for each one, so
  the var's layout stays its mod's own [decided by the owner, 2026-11-20 (base-lib-1's
  K2b); built by base-lib-2, below].
  Built for a dependency's components in rung 13: its `pub` components, their `pub fn`
  signatures (each marked when it computes only) and its `pub amount` kinds are on its
  published surface. `with C` and `p.C.f(…)` call them through the engine's mod calls, and
  held amounts move across the call, with a use after the move a compile error
  [decided under the owner's delegation, 2026-11-17].
- A call to another mod's `pub fn` runs as that mod: everything it does is that mod's
  doing, under its permissions. Unique values (amounts, stacks) pass across such calls
  freely. The call runs inside the caller's run and spends its fuel; a failure it reports
  undoes only that call (A2), while a crash undoes the caller's whole run and counts
  against the callee's function, not the caller's. Calls nest at most 32 deep, and a
  chain may come back into a mod already in it at most twice; past either limit the call
  is refused and the caller's run fails with a message naming the callee. Trait calls go
  to whichever mod offers the trait for that component (X3) [X4; agreed with the
  mod-calls and script-host-access engine specs, 2026-11-09 and 2026-11-10].
- Opening worlds, changing teams and sending messages need the engine's `world.manage`,
  `team.manage` and `message.send` permissions. An experience's own game mods hold them
  by default; any other mod needs the server operator to grant them and lists them in its
  `uses` [agreed with the script-host-access engine spec, 2026-11-10].
- **The build checks a mod's `[permissions] uses`** (P0445) [built 2026-11-20,
  criterion-5; each call below decided by the owner, 2026-11-20, accepting the
  provisional call, with its alternative]. The host's prelude marks the calls that always
  need a node (`ItemStack.mint`: `item.give`; `Inventory.take` and a carrier's `take`:
  `item.edit`; `play_animation`: `gameplay.presentation`; `world.spawn` with an `owner:`:
  `entity.others`), and a write to a block's property needs `build.state`. The build
  says so at the first such call in each file, as an error, with a quick fix that adds
  the node to `mod.toml`. It checks only when it has the mod's `mod.toml`. A node needed
  only on some runs (who caused the run, whose creature it is, a bag's layout) and those
  a game module holds without asking (`message.send`) stay the engine's to refuse. The
  alternatives: every such call reported; a warning; per-call data from the engine
  (`host.json` names permissions only in prose).
- Optional dependencies are marked `optional = true` in `mod.toml` and used inside
  `if mod beltworks { … }`, where their pub names work and are checked against their
  published surface; outside the block they don't exist. When the mod is missing, or
  installed at an incompatible version (reported in the log and studio), the block and
  anything needing it are skipped. Optional data patches apply only when it is present;
  an installed optional dependency loads first. Glue mods suit deep integration [X5].
  (Built since crossmod-1, the compiler's half: `if mod x { … } else { … }` is checked
  against the dependency's surface, its names exist only inside (P0621); since
  crossmod-unignore it runs, asking the engine whether the mod loaded (`calls.is-loaded`,
  E2, bulk-16). Optional data patches are built in the engine as `Patch(optional: true)`,
  with its test (re-audit 2026-12-01).)
- Each release publishes its interface (everything `pub` with its types, trait contracts,
  event parameters and public data keys), written by the compiler. The studio grades
  changes against the last release as breaking, compatible or internal, and publishing
  refuses a version number that understates them. Servers check dependents at load and
  refuse with a clear message (an optional dependency counts as absent), never failing
  mid-game. `deprecated("…")` keeps old items working with a warning until the next
  major version; renamed data keys can carry an alias [X6]. (Built since crossmod-1:
  `patina publish` grades the release against the last one's interface and refuses a
  version that understates it; `deprecated("…")` warns a dependent's use, P0449; public
  data keys are in the graded interface, 2026-11-22; renamed data keys keep their old keys
  as aliases (`was`, the engine's data stage, batch V); `deprecated` on a struct's field and
  a trait's function, warned where a dependent reads or gives the field or calls the
  function, 2026-12-01.)
- `internal fn` is one level between a component's own `fn` and `pub fn`: every
  component of its mod calls it, and the engine, and no other mod. Its mod's surface
  names it in a comment and doesn't declare it, so a dependent naming it is told why
  (P0230) and a released `pub fn` made `internal` grades breaking. The engine holds the
  limit on every route, a trait's included (a declared function's `callers`, empty for
  its own mod; declarations v18, `internal_fns`), so a trait's function can't be one
  (P0429). `internal` is a keyword only before `fn`, in `pub`'s place. On an engine
  without `internal_fns` an `internal fn` isn't declared at all: no other mod reaches it,
  nor the engine. Naming other mods it admits is past 1.0; the engine's list makes that
  additive [the owner, 2026-11-21, decide-or-cut item 3].
- The interface also says what each `pub fn` does: what it reads and changes, whether it
  waits or fails, whether it computes only, and whether it is safe in predicted code (P3).
  A dependent's package lists what it uses from each provider, so the check at load is
  exact. In a development session, an edit to a mod that changes nothing its dependents
  use swaps in alone; one that does recompiles the dependents in the session and swaps
  them together at one tick, or is refused with the errors at their call sites while the
  world keeps the last version that compiled; a dependent installed from the registry
  refuses the edit, naming what it uses [X6; agreed with the mod-calls engine spec,
  2026-11-09].
- When a mod is removed, its things stay offline and untouched: blocks as the unknown
  placeholder with their data (they can't be broken or overwritten), its components on
  entities as offline records, its items in inventories as unusable placeholders. Other
  mods carry on (contracts find fewer things, `if mod` blocks are skipped, hard dependents
  don't load). Its paused calls stay offline and untouched too, and are checked when the
  mod returns, as a loaded world's are (M4): those whose waits still match its code carry
  on, and the rest are cancelled and its `on load` runs. Putting it back restores
  everything. `/mods purge` removes them after confirming, destroying items through a
  "purged" sink. The server reports what's offline on start [X7; paused calls kept, not
  dropped, as agreed with the guest-runtime engine spec, 2026-11-09].
- Safety is the host's to enforce, never the compiler's. The rule: scope by ownership
  first, ask consent only to reach beyond, and cap every size and rate a mod controls.
  Raised messages get size and rate caps like `emit`, and handlers declare the event
  keys they hear; a `pub` event reaches only mods that list the raiser as a dependency.
  A declared entity handler hears only about entities carrying its component. Cooldown
  keys are prefixed with the calling mod's id by the host, with a cap per mod per entity
  [decided by the owner, 2026-11-11; built in the second engine wave, 2026-11-14]. A
  mod built before the wave hears its own events, and entity events about entities
  carrying any of its components. Not built yet: the check that a mod plays only its
  own sounds or a dependency's.
- A value whose type is a trait is a thing: one component of one entity that offers the
  trait. It holds the entity and the offering component's type, never a pointer or a
  position, so a reload of either mod leaves it meaningful. What can be done with one:
  call what the trait promises, `.entity`, `.position`. An entity that carries two
  components offering the trait is two things. A function that takes a thing is one
  body, whatever offers [decided under the owner's delegation, 2026-11-14].
- A thing is kept: in a `var` (`var kept: Hot? = none`, synced or not), as a list's item,
  across a `wait` and handed to a task. It is saved as the engine's `Option` of an
  entity's offer and reference or of a block's offer and cell, so after a save and a load
  it is the same thing; one whose entity is gone reads `none`, and drops out of a list
  (X7) [decided under the owner's delegation, 2026-11-14; built 2026-11-19, lang-core-2].
  Not built: one whose offering mod is no longer loaded still reads as kept, and a call
  on it fails at the call; a thing as a struct's field or a map's value.
- A kept thing's offer is saved as the offering component's type id (the `fnv1a` of its
  key, the engine's own identity of the key), not the key's text, which would make every
  save longer [decided by the owner, 2026-11-20, accepting the provisional call].
- A kept block thing reads as kept while its block type is offered; whether its cell
  still holds the block is found at the call, which fails the run at the line, not at
  every read (a world query per var) [decided by the owner, 2026-11-20, accepting the
  provisional call].
- A trait call is dispatched by a compiled switch inside a mod (a direct call, no table)
  and by the host's offer table across mods (one host call per thing). A trait that is
  not `pub` never reaches the host: only a `pub` trait's offers can be called from
  another mod. An offered function that crashes undoes the caller's whole run and the
  problem is the offerer's; a call the host refuses fails the run at the caller's line
  [decided under the owner's delegation, 2026-11-14].
- What two mods must agree on comes from the trait's source, never from a position: a
  function's id is the hash of `<trait's mod>::<Trait>::<fn>`, a trait's key is
  `<trait's mod>::<Trait>`, and its shape is the id of its functions and events as
  written, the structure of every type in its signatures included (adding a case to a
  `pub` enum a function takes changes it). Each mod declares, for every trait other mods
  can name, that it declares, offers (with which component) or uses it, with the shape
  it was built against; that declaration is what "offers this trait in this shape"
  means, and nothing hidden is offered (rung 8's `#is` and `#any` are gone). A mod built
  against another shape is not found and is never called with bytes it cannot read, and
  the engine tells the creator once, by name, when the mods load: "`beltworks:conveyor`
  offers another version of `base` `Freezable`, so `frostcraft` won't find it. Rebuild
  `beltworks` against the `base` it is installed with." The derivations are written out
  in `docs/slice-8-report.md`, section 3, and `docs/slice-8-costs.md`, section 3, so a
  mod written against the engine's SDK can offer or call a Patina trait [decided under the owner's delegation, 2026-11-14].
- Finding things by a trait is one question to the engine (`entity.offering`), by the
  trait's key and shape, or by the mod's own component types for a trait only it can
  name: one region query a cast, whatever the number of offering types [decided under the owner's delegation, 2026-11-14].
- A function is summarised by what it touches (the vars it reads and writes, the
  settings it reads, whether its code can reach beyond its own entity), closed over what
  it calls; anything not modelled exactly is "everything". A call onto another entity's
  component reads and writes back only those parts, an offered function declares only
  those parts to the engine, and the caller's own frames are left alone when the callee
  cannot see them. The costs are held by gates in the cost tests (`docs/slice-8-costs.md`,
  section 4), each with a tenth of slack [decided under the owner's delegation, 2026-11-14].
- `patina build --ship` writes a component without its two names sections (a fifth of a
  mod); `build` and `watch` keep them. A shipped build's problems still have their file
  and line. A refusal's words are joined from shared pieces when a run fails [decided under the owner's delegation, 2026-11-14].
- One call for a whole list of things (the engine's `call-each`, designed in the
  engine's `specs/trait-calls.md`) is not built: a call into another mod is about 1.1 µs
  plus what the function does at release (2.35 µs measured, Patina to Patina, storing a
  var), and whether a batch is worth its contract is decided on the tower defense's
  numbers [decided by the owner, 2026-11-14].
- On those numbers (`docs/slice-9-report.md`, section 7): the batch call and a bulk read
  of one value from many entities are both to be built, after every rung of the ladder
  is done, or sooner when a rung needs one. A call onto each of 1,000 things across mods
  is 2.7 ms and picking by another entity's value 0.55 ms; for towers the pick and the
  find cost more than the call [decided by the owner, 2026-11-15; not built].
- Values cross mods as postcard, in parameter order. Allowed in a `pub` trait's
  signature in this compiler: plain values and quantities, `bool`, `string`, places,
  `Entity`, and `pub` enums and structs of those [decided under the owner's delegation, 2026-11-14].
- A trait's default function is compiled into each offerer that leaves it out, as that
  component's own function, and is checked once, in the trait, against the trait alone.
  A trait's events are the offerer's own, heard inside the offerer's mod; through a
  dependency's component a mod `needs`, it is heard (crossmod-1); and through the trait
  from a mod that doesn't depend on the offerer, `on Freezable.thawed(thing: Freezable)`
  (crossmod-unignore, on the engine's E1). A struct, a component (crossmod-1 T) and a
  block type (trait-remainders, P0439 retired) may offer a trait function that `fails`
  [decided under the owner's delegation, 2026-11-14; what is built corrected to the
  compiler, 2026-11-20 and at batch L].
- A mod is built against the `pub` surface of each mod it lists under `[deps]` and nothing
  else of it. The surface is one value (the mod's `pub` enums, structs' fields and traits,
  defaults included), made from the dependency's scripts, or, for a dependency given as a
  built component's folder (`mod.toml` and the component, no `scripts/`), from the
  component's `patina:interface` section (crossmod-1 P), or from its published package
  (`--with pumps.mod`, read as the folder it was packed from). `[deps]` decides what exists: a mod not listed gives nothing, and
  naming its type is "frostcraft doesn't depend on beltworks." `mod.Type` names a
  dependency's type (not built yet, P0609). A mod's own names win over a dependency's; a
  name two dependencies share is an error where it is used. A match on another mod's enum
  needs `else`, since its mod may add a case. A data pack may hold a script that only
  declares (a trait), read for its surface [decided under the owner's delegation,
  2026-11-14].
- Predicted code may not ask the world (`world.all` goes in `server { }`) or call
  through a trait, a call the mod's own switch would settle included, in this compiler
  [decided under the owner's delegation, 2026-11-14].

How crossmod-1 built mods working together [built 2026-11-20 and 21, against the slice;
each call below decided under the owner's delegation, with its alternative; the engine
asks E1-E6 in the crossmod-1 engine asks]:
- **The surface says more** (D0): a function that waits is marked `// waits`, a type's
  offered traits (`: Traits`) and `optional` stay on it, and `extend T: Trait` is read.
  A `pub event` handler is checked against `[deps]` (D). Lists and maps of what crosses
  cross a call to a `pub fn` (V).
- **A call between mods that can fail** (F): the callee answers the host's `failed` with
  its error's value, so the host undoes that call alone and the caller handles it as its
  own mod's (`?? return`, `match`, `try`); its error must cross. What it fails with is
  part of the function's signature, so a provider built before F is refused at load until
  rebuilt: base-items' `CoinPurse.withdraw` was (base `7141be0`, batch L). A component
  built before the engine's bulk-16 is refused at boot too, since bulk-16 changed the
  declarations in place (`item_scopes`): base `09117a2` rebuilds the four code packs
  (batch M).
- **A failing trait function on a thing** (T) crosses as F's failure does, and a
  component may offer one (P0439 narrowed to block types, whose cell export then had no
  failure to answer; retired by trait-remainders, the export answering `failed`). The failing host call is its own function, emitted only by a mod
  that calls one, so every pin keeps its bytes. `x.T?` waited on the engine (E6; built
  since crossmod-unignore, below). The alternative: `entity.offering` over every carrier, filtered here, a cost per
  use that grows with the world.
- **A contract mod** (K) holds traits, enums and structs (P0448), builds its surface and
  no component; its publish was refused naming the engine's contract kind (E3) until
  crossmod-unignore (below).
- **A release is graded at publish** (I): the same version published again is the same
  release only if its interface grades internal (the alternative, refusing any version
  not above the last, would need a bump to repack); newly marking something `deprecated`
  grades compatible and removing a deprecated item stays breaking (the alternative,
  internal, hides the signal semver guides count as minor); `deprecated("…")` stands on
  the item's or member's line or the line before, and a dependent's use of the type,
  component, function or event warns (P0449), and since 2026-12-01 a struct field read or
  given and a trait function called (the alternative, `@deprecated`, isn't what the
  decision writes).
- **A glue holder's `self` is the dependency's component on the entity** (G), reached
  through the host as a `needs` is; its offer is declared under the dependency's
  component type; its function declares no reads or writes of its own; the trait's
  events stay the component's to raise. The alternative: `self` as the entity, with
  `self.Pump.f()`, wordier, where `extend` gives `self` the extended type everywhere
  else.
- **`if mod x { … } else { … }` is an `if` whose condition is a dependency** (O), as
  `if let` is, standing where a statement does: an optional dependency's names outside
  its block are P0621 (a `needs` line included), a mod not in `[deps]` P0622, a required
  one warns (P0623) and builds with its block always run, and an optional one stopped the
  build at the `if mod` (P0624, retired by crossmod-unignore) until the engine said
  whether a mod is loaded (E2). The
  alternatives: the block compiled as never run until E2, which would ship code that
  silently never runs (no stand-in probe, which would need the optional mod to export a
  function); a member-level `if mod`, left out until a mod needs one.
- **The surface rides in the component** (P, `patina:interface`) only when the mod has a
  `pub` surface and the build is to ship (`--ship`, publish), so a development build
  keeps every byte pin; a dependency folder with no `scripts/` is read from its
  component. The alternative: a separate file in the package, which the packer, not the
  compiler, decides on.
- **A published package is read as the folder it was packed from** (2026-11-22, the
  orchestrator's Q1: the `zip` crate at the engine's pin, `=2.4.2`, with its reader's
  limits). A path inside a `.mod` file is one of its entries. A dependency given as
  `--with pumps.mod` is read as `pumps/` would be: its `mod.toml`, its surface from the
  component the package names `mod.wasm`, and its `data/`. A package replaced is a change to
  the build, which `patina watch` sees. A package is never written to, and one that can't be
  read is refused when the dependent opens. The alternative, the engine's
  `manifold-mod-archive` as a path dependency, would tie every compiler build to an engine
  checkout. A contract's package carries its surface as `interface.pta` at its root: the
  engine's packer packs it beside `mod.toml` and refuses a contract without one (EA1,
  2026-11-22). No host reads it.
- **A release's public data keys are graded with its interface** (2026-11-22, X6's "public
  data keys"; PROVISIONAL, owner to confirm): the release's record
  (`.patina/interface.pta`) lists, after its surface, a `// data keys` line and one
  `// data key <kind> <key>` line for each key the mod's own data and assets declare in
  its namespace, of a registry's kind (not the build's own bookkeeping). A key gone is
  breaking, one added compatible, and a key the replacing entry of the same kind lists as
  an alias (`was <old key>`) compatible; an alias dropped before the next major version
  is breaking. The aliases are the engine data stage's (EA2, batch V): an entry's
  `was: ["<ns>:<old>"]`, its own namespace only, resolved for references, patch targets
  and saves with `DATA019`; the compiler reads them into its catalog, and an old key named
  in a script or data file builds as the key now with P0449.
  Keys a mod lists by hand in `assets.txt` aren't its own and aren't graded. A record
  without the `// data keys` line was written before keys were listed, and compares none,
  so the first release after this isn't refused for keys it always had. The surface a
  dependent compiles against lists no keys: they reach it through the package's data.
  The alternative, keys in the surface itself, would put data into every dependent's
  build.
- **A call between mods that waits** (W): the callee answers from a task of its own mod,
  a wrapper the compiler adds per waiting `pub fn` (`F~begin` starts `F~waits`, which
  calls the function and hands the result to `finish-waiting`), so its body before its
  first wait runs at the next tick's recheck, not inside the caller's run; the caller
  calls `call-waiting`, pauses on the key and reads the result when woken. Only a mod
  that serves or makes such a call has the larger task state, so every other mod builds
  byte for byte as before. A started one goes through a function the caller's
  component gets (`<Component>.<callee>~started`), which makes the call and waits with
  it: the task is the caller's, and cancelling it cancels the call (lists-seams S4). One
  racing in `wait first` goes through the same function, raced as a local waiting call
  is; a race resumes a call paused on another mod's answer whenever it is woken, since
  the answer wakes the task, not the call (lists-seams S5).
- Not built: a list or a map in an event's values or a trait's call. Built since (lists-seams): a list or a map of
  entities or players, a thing and a struct's trait value in a call to a `pub fn`
  (S1-S3), `call-each` for a loop of trait calls on narrow things (S6), and the bulk read
  for a list function whose closure reads one var of the mod's own component (S7: one
  shared entry a component part, `patina.bulk.part.<part>`, by the var's offset and
  width; measured in `specs/s7-measure.md`: at 100 entities `max_by`'s own cost falls
  from 92 to 50 µs). Built since (X4 batch, 2026-12-01): a list or a map in an optional,
  or in a struct an enum's case holds, in a call to a `pub fn`.
- **X4 (b): a trait's call and an event carry what a call to a `pub fn` carries** [the
  owner's decision, 2026-12-04; widens the limit above, "a list or a map in an event's
  values or a trait's call"]. A `pub` trait's functions take and give, and an event (a
  component's own, and a trait's) carries, lists and maps (of what crosses, of players,
  of things and of trait values), a thing found through a trait, alone or optional, and
  a struct's trait value, each as the bytes a `pub fn`'s call gives it; the
  callee calls a trait value's functions only for its own structs, as a `pub fn` does.
  Built on `lang/traits`; P0443 and P0511 refuse only what is left.
  - What stays refused is a unique value (an amount, an item stack, a list of stacks) in
    an event or a trait's call: an event is heard by every handler and a trait's call
    reaches whichever mod offers it, and a unique value is in one place at a time
    [decided under the owner's delegation, 2026-12-04]. A `pub fn`'s call still moves
    one. The alternative: a trait's call moving one as a `pub fn`'s does.
  - A `text` stays out of an event's values (P0511) [decided under the owner's
    delegation, 2026-12-04: X4 (b) names lists, maps, things and trait values, and an
    event's text is C11's]. A trait's call carried a text already (X4 batch).
  - A trait parameter's type in a trait's signature reads as a component function's
    does: a trait some struct offers is a value of any struct offering it, any other a
    thing [decided under the owner's delegation, 2026-12-04, as lang-core-4 decided it
    for functions].

How crossmod-unignore built crossmod-1's engine-backed halves [built 2026-11-21 on the
engine's bulk-16; each call below decided under the owner's delegation, with its
alternative]:
- **`if mod x` asks the engine once whether `x` loaded** (`calls.is-loaded`, E2, refused
  in predicted code); P0624 is retired, and a required dependency's `if mod` warns
  (P0623) and runs. The alternative: a probe call into the optional mod, a host call per
  check and an export the optional mod would need.
- **A contract mod publishes its interface, packed with no code** (E3,
  `Packer::pack_contract`).
- **`entity.Trait?` asks `entity.offering-on`** (E6): the entity's one offering component,
  the lower type id first; a trait only the mod can name, or a name that is no trait, is
  P0229. The alternative: `entity.offering` over every carrier, a cost per use that grows
  with the world.
- **A component offering a crossing trait raises the trait's event with each `emit`**,
  beside the component's own event (`raise-trait`, E1), and `on Trait.event(thing:
  Trait)` hears it: run on the entity that raised it, given the thing, carrying no
  values; client code can't hear one (P0853). The alternatives: a separate `emit` for
  the trait's event, which an offerer could forget; values on a trait's event, which its
  shape would have to carry for every offerer.
- **The trait event shares bit 25 with script events** until the engine's wide handler
  mask gives it a bit of its own; a system gets trait-event records only when its scope
  names the key, so older mods never see one. Each new import is gated on its engine
  feature (`mod_loaded`, `offering_on`, `trait_events`) with a plain refusal; on an
  engine without `trait_events`, `emit` raises the component's event only.

How host-kinds-wide built the wide handler mask's compiler half [built 2026-11-21 for the
engine's `host_kinds_wide`; each call decided under the owner's delegation, with its
alternative]:
- **The entity kinds' shift is the engine's**: 64 when `host.json` has `host_kinds_wide`,
  else 32, so one compiler builds for either engine, and against an engine without the
  feature every mod is byte for byte as before. The alternative: a compiler per engine.
- **A host bit at or past the shift is refused in words** at build, since it would read
  as an entity kind. The alternative: masking it off, a handler that silently hears
  nothing.
- **A trait's event declares `Entity.trait_event`'s own bit** (32 with the feature; the
  script events' 25 before it, which hands over trait events too). The alternative: the
  script events' bit on both, which the wide engine never wakes a trait handler by.

How base-lib-1 built the base library's first code [built 2026-11-20; the owner's base-lib-1
answers decided L4 and L5, 2026-11-20; each other call below PROVISIONAL, owner to confirm,
with its alternative]:
- **A mod keys what it declares in its namespace** (`mod.toml`'s `namespace`, else its id):
  its components and their parts, its events, its amounts' generated kinds and its traits.
  A dependent names a namespaced dependency's things by that namespace. Everything the
  base library ships is keyed `base:` (`base:coin_purse`, `base:coins`), code included
  [the owner's L4]. Its functions stay named by its id (`base-items::CoinPurse.deposit`),
  as do its brain hooks, block timers, motion kinds, cooldown keys and script screens: a
  call is routed to a mod, and two mods may share a namespace.
- **A trait's key follows the namespace** (`base::Freezable`, whichever base pack declares
  it), reading "`<trait's mod>::<Trait>`" above as the mod's namespace. The trait
  vocabulary lives in `base-logic` [the owner's L5]. The alternative: a trait keyed by its
  pack's id, which the pack could then never leave. The owner kept the namespace
  (2026-11-20): the engine takes a trait declaration under the module's declared
  namespace (built in the engine's bulk-14, lane-4), one declaring mod per key, and a
  version notice names that mod (E13). base-logic owns `base::Freezable`, `Burnable` and
  `Powered` (batch K's base_logic and freeze e2e, no problem said).
- **A component may `needs` a dependency's `pub` component** (`needs hinge: Hinge`): its
  runs go only where the entity carries both; `hinge.toggle()` calls the dependency's
  `pub fn` on the same entity through the host, with a mod call's checks; `on
  hinge.opened` hears its `pub event`. Client code and a block can't yet (P0223), nor can
  a wait for such an event (P0820). The alternative: a dependency's component reached
  only on an entity value, as before (`entity.Hinge.toggle()`).
- **A `pub component` is on its mod's surface with its `pub event`s**, even with no
  `pub fn`, so `with Hinge` names it.
- **The base library's packs are what the examples build on**: the ladder and the
  end-to-end tests load them from a manifold-base checkout, as a build reads a
  dependency's data.

How base-lib-2 built the base library's behaviour [built 2026-11-20; the getter is the
owner's decision of 2026-11-20 and base-teams the owner's L3; each other call below
PROVISIONAL, owner to confirm, with its alternative]:
- **A dependency's `pub var` is read through its getter.** `pub var`, `pub sync var` and
  `pub sync(owner) var` parse. A `pub` component's `pub var`s are on its mod's surface as
  written, and the mod makes a getter for each (`<mod>::<Component>.<var>#get`, among the
  functions other mods call), whether or not it reads the var itself. A dependent's read,
  on another entity (`v.Vault.visits`) or its own through `needs` (`vault.visits`), calls
  it through the host; an amount reads as how much it holds; a private var isn't on the
  surface. The alternative: a getter only for a var some dependent reads, which a mod
  can't know when it is built.
- **A team (or another placed thing) and a `T?` cross a call between mods**, the part of
  K2g base's `Scoreboard` needs (`award(points, to: Team)`, `leader() -> Team?`): a placed
  value by its lasting id; a `T?` whose `T` has a value it never takes (a team's 0) as
  that `T`, any other as a byte saying whether it is there and then its value. The
  alternative: every `T?` with its byte. Lists and maps of what crosses cross a call
  to a `pub fn` since crossmod-1 V; trait values don't cross yet; a call that can fail
  does since base-lib-3 (below), in crossmod-1 F's form.
- **`Vitals` is a host part over the engine's damage receiver**, as `PathFollower` is over
  a path: a component `needs vitals: Vitals` and hears `on vitals.died(by: Entity?)`,
  `on vitals.damaged(amount: float, by: Entity?, left: float)` and
  `on vitals.healed(…)`. A plain `on died` stays no event (T7): base's `Health` hears
  `Vitals` and re-raises a death as `on health.died(by:)`. The alternative: those events
  heard only by the base library.
- **A `pub fn` of one value that isn't an entity is no brain hook**: a brain hands a hook
  only the entity it is about, so `Scoreboard.of(team: Team)` isn't offered as one. A
  function of an entity, or of nothing, still is.
- **The base library's behaviour in Patina** (base `97b5d0d` to `31c15ad`, local until
  the owner's L2): `Hinge` (with its gizmo), `Button` and `Cooldown` in `base-logic`;
  `Health` in `base-vitals`, on the damage pipeline; `Scoreboard` in a new `base-teams`
  pack; with base-lib-1's `CoinPurse`, `Coins` and `Freezable`. A cooldown a base pack
  starts for a game counts against that pack's 32 per body, shared by every game that
  uses it (engine ask E12, open).

How base-lib-3 built the base library's next behaviour [built 2026-11-20; each call below
decided by the owner, 2026-11-20, accepting the provisional call, with its alternative]:
- **A dependency's function that can fail is called from another mod** as one of the
  mod's own is (`p.CoinPurse.withdraw(2) ?? return`, a `match`), and a failure undoes
  only the callee's run. (Built twice, by crossmod-1 F and base-lib-3 K2h; at their merge
  F's form is kept: the callee answers the host's `failed` with its error's value, rather
  than K2h's status byte inside an ordinary reply.) What it fails with must cross, or the
  function isn't callable from another mod, and the compiler says why. The alternative: a
  failure across mods failing the caller's run too.
- **A parameter's default is a value written out** (`""`, `0s`, `.everyone`; P0409
  otherwise, batch K), filled in at the call, in the mod and in a dependent, whose build reads it
  from the dependency's surface. A call leaves out any labelled parameter with one. The
  alternative: any expression, worked out by the callee at each call.
- **`world.X` names a dependency's world component** as well as the mod's own
  (`world.Mail`, base-items'): its calls go through the host to the world's carrier, as a
  dependency's component's calls do. The alternative: the mod's own only.
- **A build learns sockets from a dependency's models** (`assets/**/*.model.ron`), and the
  ladder from the base packs', so `@base:hand_r` is base-humanoid's socket and the
  examples' stand-in socket line is gone. The alternative: sockets only from the catalog.
- **Base `c9614c4`** adds the team kinds `base:party`, `base:guild` and `base:side` (with
  `Party`, `Guild` and `Side`), `Effects.apply(effect, for length: time)` in base-vitals,
  `Mail` in base-items (a world component a game names), `Coins.withdraw` across mods, a
  group per `Cooldown` call (`ready_for(user, group named: string = "")`), base-vitals'
  `gameplay.damage`, and each code pack's `.patina/shapes.txt`. Its `Burnable` and
  `Powered` traits' functions were base-lib-3's guess (L5 names the traits, not their
  functions); decided by the owner below (item 683, base-logic 0.3.0).

How base-lib-4 built the compiler's halves of base's next asks [built 2026-11-21 on the
engine's bulk-15 to bulk-17, merged in batch P; base-lib-4 wrote no entry here, so batch P
records each call as decided under the owner's delegation, with its alternative; the owner
flags any to change]:
- **A setting typed by a dependency's `pub component`** (`let hill: Zone`) points at a
  placed thing carrying it: its `pub event`s are heard (`on start_button.pressed`), its
  `pub fn`s called and `pub var`s read on that thing. A component's name wins over an
  engine type's there (K2d, `5ee9494`). The alternative: the setting is a plain entity,
  and the script asks it `.Zone?` itself.
- **A dependency's `extend` functions are on its surface** and called as the mod's own
  are (`entity.motion.pull(…)`): through the host, as a free function of the dependency,
  run as it, the receiver first; only on a value an entity backs, and never one that waits
  (P0215) (K2c, `5ee9494`, `d47ce17`). The alternative: the extend compiled into each
  caller, run as the caller. Built since (X4 batch, 2026-12-01): on a value that crosses
  as a `pub fn`'s argument does, as its bytes, run on no entity; a player's still isn't.
- **Predicted code may call a dependency's function on the presser's own body** when the
  dependency's build marks it predictable on its surface (`// predicted`, or `// predicted
  on its first` when only its first parameter is asked of the press), and the declaration
  says so (`FunctionDecl.predicted`); anything else goes in `server { }` (P0836) (K3,
  `5ee9494`; the engine's side is E8). The alternative: every call into another mod from
  predicted code inside `server { }`.
- **`realm.report(player, …)`** calls `report` on the realm component that declares it, the
  mod's own or a dependency's, in the realm `player` is in; the player is named first
  (P0228). `on realm.happened` hears a dependency's realm component's `pub event` (K7,
  `5ee9494`; PROVISIONAL in base-lib-4's docs). The alternative: the realm the code runs
  in, with no player named.
- **A dependency's `pub data` kind** is written in the mod's own `data/` folder and checked
  against the dependency's surface (its `pub` structs, enums and traits, and which `pub`
  trait each `pub` struct offers); a trait field there takes the dependency's offering
  structs and the mod's own. The mod's structs that offer a dependency's trait are listed in
  its `data_kinds.ron` and offered as free struct calls (`calls.call-struct`: the struct's
  data bytes, then the arguments). A kind two dependencies share, or whose root the mod's
  own type names, is left to the engine's load check (K5, `fb1663e`). The alternative: a
  dependent's data checked only by the engine, at load.
- **A trait field takes structs from either side of a dependency** (Q2, trait-remainders):
  the mod's own kind with a field of a dependency's trait takes that dependency's offering
  `pub` structs, and a library's code calls a dependent's struct its data holds. Another
  mod's struct is keyed by its namespace with its fields after their length (E19), and a
  call through it runs in that mod (`calls.call-struct`). A library offers its `pub`
  structs for a `pub` trait of its own only when its own kinds take that trait, and the
  mod's own kind takes the trait's own mod's structs, not a third mod's. The alternatives:
  every `pub` struct offering a `pub` trait offered (bytes in mods whose structs never
  reach data), and every loaded mod's schema searched (a file's meaning depending on what
  else is loaded).
- **A `player_joined` handler is sent to the player's realm's carrier and to the
  world's**, each dispatch running only where the carrier carries the component, so a
  library's realm component that a dependent's data lists hears joins (`540a268`). The
  alternative: joins sent only for components the mod's own data lists.
- **What a body crafted, placed and broke is heard on that body** (`on crafted`, `on
  block_placed`, `on block_broken`, the engine's E16), and base-quests' happenings stream
  tells its realm, as it does pickups and kills (`4119975`). The alternative: heard on the
  world's carrier.
- **In a team kind's component, a bare `team` is the team it is on** (`11b4700`): the
  owner's Sides decision keeps P0871 strict, so base's `Sides` puts a player on a side
  through that side's own `Side.enlist`. A team made from a script is above (Teams,
  `eacfb5a`, the engine's E14).
- **A code pack's screens are keyed in its namespace** (`@base:questbook`), its
  `mod.toml`'s namespace, else its id, as the engine keys them (E17, `ecfbfc8`). The
  alternative: keyed by the mod's id.
- **A struct, an enum case or a `T?` holding assets and players crosses between mods** as
  an event carries them (`until: .released(@game:grapple)`). `Leap` and `Launch` arc on the
  body's gravity, which a step reads (the engine's E1); their shapes are final [the owner's
  decision, 2026-12-04].
- **Base `86bd28b`** (base-lib-4, on bulk-17): `Zone` (base-logic), `Sides` (base-teams),
  `Pull`, `Tether`, `Dash`, `Leap` and `Launch` (base-player), `Happenings` and the
  questbook running a game's chapter (base-quests), `base:flee` (base-creatures).

How rung-18's ladder-on-base follow-ups settled the ladder on base [built 2026-11-22 on the
slice `30485c3c28`, merged in batch R; the orchestrator's calls where marked, the others
decided under the owner's delegation, with their alternatives; the owner flags any to
change]:
- **`Health.hurt` skips damage of 0 or less**: it returns at once, with no damage op and no
  event (base-vitals, base `f2a5bd5`) [the orchestrator's call]. The alternative: a zero
  hurt raises its event and pays its damage op.
- **A call into a dependency leaves the caller's frames alone when nothing can come back**:
  a dependency's code reaches back into a mod's components within a call only through a
  trait one of them offers (X3), so in a mod none of whose components offers a trait the
  guard around a dependency's function doesn't write and read back the frames (`772c7ff`).
  The alternative: every call into a dependency writes its frames.
- **A `pub var`'s getter skips the entity's lasting id and the needs check**, unless the
  var holds a value kept by that id (an amount, a unique value), judged by the var's own
  type (`772c7ff`, `840d25f`, `94cbc9b`). The alternative: every getter asks the id.
- **The browser gates run the grapple base-free** (its Cooldown and pull the compiler's own
  fixtures, as its native live-edit test is) until the engine hosts a game whose players
  are the installed mods' (engine ask L3: the browser host bakes canary-station, which
  base-player can't sit beside). Their subject, a mod's predicted and client code in the
  browser, stays whole. The alternative: marking them waiting, which a release gate can't
  be. publish_costs builds the grapple with what it builds on.
- **The cross-mod fuel rows are re-pinned with their cause** [the orchestrator's call]:
  what remains is the call through the host, about 240 fuel at the caller for a `pub var`
  read, 283 for the nova's Cooldown calls, about 930 for `hurt(amount, by:)`; cutting it is
  filed (`specs/cross-mod-call-overhead.md`). The 1,000-magpie row runs under
  base-creatures' coordination config (claims time out, contested ones back off) and does
  more in the window (885 of 1,000 nuggets hidden, not 759), each hook call costing what it
  did. The alternative: holding the gates until the overhead is cut.

## Editor code

- Editor code has its own declarations: `brush Name { … }` and `gizmo for Component { … }`.
  They ship in the mod's one component, which every player downloads, and run only in the
  studio and the in-game editor (Enki), never in a player's game. They replace Enki's Lua
  brush and mask scripts [E1; restated as "never runs in a player's game", decided by the
  owner, 2026-11-18; a component loaded only where the editor runs is the engine's ask
  E7].
- `on stroke(area: BrushArea)` gets everything a stroke covered, with helpers (`scatter`
  for evenly spread points at least `spacing` apart, `cells`, `contains`). The ground is
  `world.surface_at(spot)`, which answers in the stroke's columns and gives none outside
  them. A stroke's code runs while hovering for the preview and once more on release;
  `random` is seeded by the stroke, so the preview is the result [E2; the ground as
  `world.surface_at`, decided under the owner's delegation, 2026-11-18].
- A brush with `fn cell(at: BlockPos, now: Block) -> Block?` answers one position (`none`
  leaves it). It computes only, reads the world before the stroke and has a per-position
  seed, so the studio runs it in parallel across worker lanes. `fn mask(at:, now:) -> bool`
  is the same for masks [E3].
- Editor code changes the world through `edit` (the stroke): `set`, `place`, `clear`, and
  `get` for the stroke so far. Reads through `world` see the world before the stroke. A
  stroke commits on release as one write-if-unchanged transaction and one history entry;
  protections and the change log apply [E4].
- A `gizmo for Component` shows on every entity with it in the editor. `on draw(selected:)`
  runs each editor frame; `handle.arc/point/arrow/box(…).drag(sets: setting, snap:)` ties a
  handle to a setting, so dragging is typing in the inspector (undoable, saved, live in a
  development session). Handles set settings only, never state; `draw.` adds lines and
  labels [E5].
- Settings are options: a brush's settings become its Tool Options rows, as a
  component's become inspector fields. The type picks the control. A range type
  (`0.0..0.2`, `1..8`, `1m..30m`) gives a slider with those ends and keeps the value
  inside; whole-number ranges hold whole numbers only. `step` (as in T4) adds notches:
  `0..100 step 5`, `0.0..1.0 step 0.25`, `0deg..360deg step 15deg`; values snap to them
  and the default must be on one. The comment at the end of a setting's line is its
  tooltip. This replaces Enki's template tokens and applies to every setting [E6].
- Editor code runs only for players with the editor permission. The preview runs on the
  player's machine against what it has loaded; the stroke runs on the server, sliced
  across ticks within per-stroke fuel and cell budgets. Over budget or an error refuses
  the stroke with the line and reason, writing nothing. The studio shows each brush's
  cost per stroke, from the engine's cost ledger, not per cell [E7].

How rung 16 built these [decided under the owner's delegation, 2026-11-18 and 2026-11-19,
except where marked]:
- **The extender.** A mod's brushes are one extender of Enki's `enki:brush` point, written
  against Enki's published wire format (brush API 1.1). The compiler links nothing of
  Enki; golden bytes copied from Enki's tests pin the format. The driver keeps the mod's
  `[[extends]]` entry in a block of `mod.toml` it writes; a point the author's own
  `[[extends]]` names is theirs. A stroke needs `enki.use`: a Patina brush is installed
  content, as Enki's brush mods are [the permission decided by the owner, 2026-11-18].
- **Blocks.** In brush code a `Block` is the host's value: `now` keeps its state, `==`
  compares types (B6), and writing a named block writes its default state, as
  `set_block` does. Enki's request carries the values of the blocks a brush names (K10),
  and a stroke naming a block that isn't registered is refused. What a block means in game
  code is unchanged. The engine's own block keys (`@manifold:air`, `@manifold:unknown`)
  are known from its content list, with no `assets.txt` line. A dependency's blocks and
  block traits are names a mod may use, as any asset its data declares.
- **Blueprints.** `Blueprint` is a saved block structure (Enki's MBLU), shipped as a mod
  asset. A blueprint another mod ships is named in `assets.txt`
  (`blueprint game:oak_small`); the compiler doesn't read a provider's `enki:blueprints`
  list.
- **Options.** An angle option is in degrees in Tool Options (`°`) and in radians in the
  code, as `30deg` is; a distance shows `m` and a time `s`. An option a stroke sets is
  read inside its range, on the nearest step inside it, since Enki keeps a typed value
  as typed. An angle in text shows whole degrees with `°` (`90°`).
- **Cost.** The extender's fuel hint is a call's measured base plus a tenth, and per row
  the share of the most a call is granted: (8,000,000 − base) / 4,096. A brush whose
  measured cost per target passes the share is a defect in its code, never a reason to
  raise the hint. The lane gate is a full batch's time on a lane, at 1 and 2 lanes and at
  one fewer lane than the gate's CPUs (3 on the four pinned), so the test's own thread
  keeps a CPU and the gate measures lanes, not oversubscription; more lanes are timed
  but not gated. A brush mod's heap stays one page until the engine's reset of a metered instance is
  cheaper than making a new one.
- **Brush code.** `random(from: list)` gives `T` and fails the run on an empty list; a
  failed stroke is refused with its line. List indexing is built in brush code first, and
  is not built yet elsewhere (P0918). `fn mask` is not built (P0953): Enki's masks stay
  Lua for now.
- **Gizmos were left out** (P0956) until rung 18, below. `hinge_gizmo.pta` stays as
  written, its five labelled arguments on one line: R1 keeps the author's form within the
  width (the owner, 2026-11-21), so the formatter's corpus test lists no example.

How rung 18 built these [decided under the owner's delegation, 2026-11-19, except where
marked]:
- **Gizmos wait for the Studio.** A `gizmo for` compiles to a kernel the editor calls on
  the editing player's machine: it is given the component's settings, the poses of the
  parts it reads and whether the entity is selected, and answers labels and arcs, each
  arc with the setting it ties. The compiler stops at the host boundary: nothing calls the
  kernel, and no `[[extends]]` is written for it, since gizmos wait for the Manifold
  Studio, which will host them [decided by the owner, 2026-11-19]. The game never runs a
  gizmo: it takes no place in the game's frame table, and a mod's game code is the same
  with a gizmo or without.
- **What a gizmo may do.** It reads its component's settings and not its vars, which are
  the running game's state and not on the editor's machine (P0959), nor a setting that
  names an asset, whose key its sandbox can't look up (P0969). It calls only what its
  sandbox has (P0958). A handle is tied where it is drawn,
  `handle.arc(…).drag(sets: …)` (P0968). Only `handle.arc` is built.
- **Directions** (`.up` and the others) are built everywhere, as places a metre that way
  from the origin.
- **`snap: 0`** snaps to the setting's step, or not at all when it has none.
- **An arc's angles are in the entity's frame**: 0 is the entity's facing about the
  arc's axis, so an arc follows a thing placed turned [decided by the owner, 2026-11-20,
  accepting the provisional call].
- **A gizmo draws each editor tick**, not each frame: the editor drags a handle at frame
  rate, a label follows the drag a tick late, and the game sees a drag's value on
  release, where [E5] says each frame [decided by the owner, 2026-11-20, accepting the
  provisional call].

## Quests

- Quests are data and kinds are code. One `.quest.ron` per chapter holds quests (id,
  title, description, icon, map position), tasks with their numbers, rewards,
  dependencies, flags and chapter order; titles and descriptions are translatable
  `text`. Code defines what each kind of task and reward means, once, and the base
  library's questbook can be used, extended or replaced. The studio's quest map edits the
  file. A generic `Check(Script(…))` task names a compute-only world-component function
  for one-off conditions [Q1].
- `pub data Chapter in "quests/"` declares a kind of data file (every file there is a
  `Chapter`); code reads them with `data.all(Chapter)`. Data files build pub structs by
  name (`Collect(item: "base:wheat_seeds", count: 16)`); a trait-typed field takes any pub
  struct offering it from the mod and its dependencies. Struct fields may have defaults.
  The compiler checks data files like code (errors at line and column, autocomplete and
  hover). Pub struct fields are part of the published interface. Brain files name
  functions with `Script(…)`; data files build values with `TypeName(…)` [Q2].
- The base library raises `realm.happened(player:, what: Happened)` (a realm stream since O8) from the engine's own
  events (pickups, kills, zones, crafting, block edits), merged per player per tick. The
  questbook listens once and asks only the holder's open quests' tasks; `counts` is a
  struct function, so compute-only. `on_open(player)` (default 0) credits what a player
  already has. `Happened` is a fixed enum whose `.reported(key, amount)` case, raised with
  `realm.report(player, key, amount:)`, lets mods count their own progress [Q3].
- Progress is a `QuestProgress` component on its holder: the player, or their team of the
  kind a setting names (`shared_by: TeamKind? = Party`). On a team's component,
  `sync(owner)` means its members. A new party starts with the founder's progress copied;
  joining shows the party's; leaving returns to your own, kept untouched; nothing is
  merged. Changing the setting mid-world loses nothing [Q4].
- Completion belongs to the holder; each player claims their own rewards from the
  questbook screen (a `request`), giving and marking in one all-or-nothing run. Eligible
  players are the members when the quest completed, offline ones included, so joining a
  finished party can't farm rewards. Reward kinds are structs offering `QuestReward`:
  items mint with the quest as the reason and arrive by `player.receive`; coins use the
  experience's currency; `Choice`, `Loot` and team rewards (given once to the holder) are
  kinds too. `auto_claim: true` gives small rewards at once to eligible members online [Q5].
- Dependencies are data: `requires` (all) and `requires_any` (one), across chapters, and
  chapters can wait on quests. `visible` is `Always`, `WhenOpen` or `WhenDone`;
  `optional` quests don't count toward a chapter; `repeat: Every("1d")` resets on real
  time. Special conditions are `Check(…)` tasks. Chapters are checked at load (circles,
  missing quests, quests that can never open, duplicate ids). The quest map draws and
  edits them; open quests are updated when a quest completes [Q6].
- Quests, tasks and rewards have stable ids (made once from the title, kept on retitle),
  and progress is saved by id. Retitling, moving and reordering change nothing; a lowered
  goal completes tasks already past it; a raised goal or an added task keeps completed
  quests complete unless the quest is marked `reopen` for that release (applied once per
  holder); a removed task's progress is dropped; a changed task kind resets that task; a
  removed quest warns about unclaimed rewards (retiring it keeps them, below); Rename id
  records an alias. The studio previews an edit's effect on known progress before
  publishing [Q7].
- A quest that may still owe rewards is retired, not removed: `retired: true` in its
  chapter. It never opens again and its open state and counts go, but its completions,
  who may claim it and who has stay, so whoever finished it can still claim. A quest
  that requires a retired one opens only for those who finished it. A quest removed
  outright is warned about once, and its unclaimed rewards are lost [amending Q7;
  decided by the owner, 2026-11-20, accepting the provisional call].

How rung 13 built these [decided under the owner's delegation, 2026-11-16 and 2026-11-17,
except where marked]:
- **Data kinds.** `pub data Chapter in "quests/"` writes the mod's `data_kinds.ron`, and the
  engine loads, patches, checks and freezes the entries. The compiler checks every data file
  first, at line and column. A `ref T` field names a record of the same kind by id (the
  chapter's own, or `<chapter>/<id>`). A reference to nothing, a duplicate id, and a circle
  of references are errors at the reference (`a requires b, which requires a.`). In a run,
  ids are full (`<entry key>/<id>`), and an id written in data can't hold `/`. A trait-typed
  field takes the declaring mod's structs offering it and its dependencies' (trait-remainders,
  E19). A call on it is a compiled switch over the mod's own structs; another mod's struct,
  keyed by its namespace, is called in its mod through the host (`calls.call-struct`). A position in data is
  a named struct (`at: (x: 0, y: 0)`): Patina has no tuples, and the engine's data has none.
  Titles are `string` until C11 makes them `text`.
- **A rule's words.** When a trait function computes only and someone changes something in
  one, the error's reason is the first sentence of that function's doc comment, and the rest
  is the help. That is how u1 says "the questbook keeps the progress": the library author
  explains their own rule.
- **The stream.** A `sum` field on an enum case (`picked_up(kind: Item, sum amount: int)`)
  marks a raise the engine merges within a tick, so a tick's pickups of one kind arrive as one
  record with their total. A case without one (`.killed`) is never merged. Kills are heard
  on the killer's side (the engine's `killed`), and a pickup's count is what the picker
  took.
- **Holders.** A team is the engine's team (M6). `Party` is the base library's team
  component, and a component that is a team kind is what `TeamKind` means. A mod adds its
  own component at run time with `x.add(C)`: explicit, doing nothing if it's already there,
  refused for another mod's component (C3), and undone with a failed run. Nothing is ever
  created by reaching it. A new party adopts its founder's `open`, `counts` and `done` when
  the founder joins (the engine's team events). `eligible` and `claimed` stay per player.
  In a party a claim reads the party's book, then the player's own (a quest done before
  they joined). Either book's `claimed` refuses it, and it is always recorded in the
  player's own book, so each player claims a quest once; alone, the player's own book is
  the one check [amending Q5, whose rule let a quest done before joining be claimed only
  after leaving, and twice by a player who finished it alone and in the party;
  decided by the owner, 2026-11-20, accepting the provisional call].
- **Opening.** A holder's starting quests open and credit what the player holds when the
  player arrives (`player_joined`, or `player_entered_realm` for a realm change), never in
  the middle of a happening. After that a quest counts only happenings after it opened. A
  quest that nothing is short of completes as it opens.
- **Data edits.** A changed task kind resets that task's count: a trait value written in a
  `string` is its struct's name (refused in `text`). A renamed id is the questbook's own
  rule: `Quest` declares `was: [string]`, and the questbook moves the old ids' keys itself,
  with `string.starts_with` and `string.after(prefix) -> string?`. The compiler gives `was` no
  special meaning.
- **Renamed tasks and task kinds** (Q7, versioning-1). A task is renamed by the same rule:
  `TaskEntry` declares `was: [string]?`, and the questbook moves the count from each old
  id, inside a renamed quest too. It is optional for fuel: with an empty list every task
  of an open quest cost a steady happening 46 fuel more (`questbook_load`'s counts call,
  439 to 485), with an optional one 9 (448), the three cells `hear` loads. The chapter
  isn't decoded in those runs; what the other 37 were is not pinned. A task struct renamed in code with its old name in its
  `was` (`struct Gather: QuestTask was Collect`, below) is the same kind: once per data
  revision the questbook keeps a count kept under an old name (`t.kind.names`) and
  writes it under today's, so the count's hot path still compares one name. The
  alternative, comparing `names` at every count, costs a list a call. A `ref` to an
  old id is still an error, since the engine resolves refs by today's ids, but it names
  the record's id now with a fix, when a record lists the old id in a field `was:
  [string]`. That field is read for the message only; a run gives it no meaning
  [decided under the owner's delegation, 2026-11-21].
- **Rewards.** `Coins` mints the experience's currency by its owner's grant
  ([decided by the owner, 2026-11-16]: the owning mod names the mods that may mint it in
  `data/declarations/mint_grants.ron`; the minter lists `item.mint-granted`; every granted
  mint has a reason and shows as a `granted` faucet naming its minter). It deposits through
  the purse's own function, a call into another mod (X4). A player without a purse fails the
  claim in the engine's words, which is the experience's setup error, so there is no `fails`
  on the trait.
- **The stream's zones and its report key** (Patina 1.0 item 657, batch V; PROVISIONAL
  under the owner's delegation, 2026-11-22):
  - **Zones.** A zone is watched by the engine's trigger volume (10 Hz, no search of
    the script's own). The engine raises `zone-entered` and `zone-left` for the entity
    that came in or went out (feature `zone_happenings`), each naming the volume's
    archetype. A body hears them as `on zone_entered(zone: Archetype?)` and `on
    zone_left`. base-quests' `Happened.entered(zone: Archetype, sum amount: int)` and its
    `Visit(zone:, count:)` task follow, so a chapter names a zone by its archetype. The
    alternative was the script's own `Zone` sphere, searched each tick, which is what
    "without a per-tick search" ruled out.
  - **The key.** `report`'s key is a `Tag` (Q11's "an asset", whose kind was never
    named): `realm.report(user, key: @game:tag/visits, amount:)`, counted by
    base-quests' `Reported(key:, count:)`. A tag is a key a mod declares and means
    nothing else, so the build checks it. That costs a dependency: the reporter and the
    chapter both need the mod that declares the tag. The alternatives were `stat` (an
    entity's number) and a new asset kind.
- **A tag has one identity: its engine key** (the owner, 2026-11-22; batch W):
  - `@game:tag/visits` in source is compile-time syntax for the engine's key, `game:visits`.
    The build resolves it.
  - Run-time values carry the key: a comparison, a raise, a call across mods, a creature's
    memory and `entity.tags` all see the same text the engine does. Nothing converts at run
    time.
  - A data file names a tag by its key (`Report(key: "game:visits")`). The schema declares
    the field `Key("manifold:tag")`, so the engine checks it at load, and the compiler checks
    it at build. Source's spelling in a data file is P0615, with the key as its fix.
  - **Saves need no upgrade.** Every saved tag was already the engine's key:
    - a setting is an `AssetRef`, an item's field a `RegistryRef` (nested ones too), and
      a creature's memory the tag's dense id; each is saved by its key;
    - no component var can hold a tag as text (a struct, map or list var refuses one,
      P0407), and a brain task is never saved.
    - What changes is reading a saved tag back: the engine's `game:visits` now equals
      `@game:tag/visits`; before, it never did.
  - **Rejected:**
    - Patina's spelling at run time, with conversions at each host boundary: two identities,
      which the questbook's data and a creature's recall got wrong.
    - A string schema field holding Patina's spelling (the 14:40 stopgap): loses the
      engine's load-time check.

## Saved state across versions

- Component vars are saved by name. When a release changes a component, added vars start
  at their starting value, removed vars are dropped (the studio warns), and safe widening
  (`int` to `float`, `T` to `T?`, a wider range) converts automatically [O5].
- A rename is written `var load = 0.0 was items_on_belt`; the studio's Rename adds it.
  Anything else can be handled in `upgrade(old) { … }`, which runs once per saved
  component from an older release, reads old fields as maybe-nothing, only assigns
  this component's vars and can't reach the world. Nothing is ever required: a var that
  can't be converted and has no upgrade falls back to its starting value, with a warning
  before publishing [O5].
- **The language server's rename** (C5's "renaming a var updates the screens"; built
  2026-12-04, compiler-fixes) renames a component or a component's var, from a script or
  a screen's binding. A var always gets `was <old>` at the head of its list, released or
  not (a rename back takes its name out of the list, and an empty list goes), since the
  server can't know which builds a game saved. A component gets no `was`: the language
  has none for a component, and its saved values don't follow (the engine's D10); the
  rename says so in the editor and still renames, as a `pub` one says other mods break.
  An `upgrade`'s `old.<var>` keeps the released name. Screens follow by the component's
  key in bound paths and a block's subject, never in other strings (a text key can look
  like one). The alternatives: refuse a component's rename while it has vars; add `was`
  only to a var a release recorded (the ledger) [decided under the owner's delegation,
  2026-12-04].
- Changing who sees a var (`var` to `sync var`, or `sync` to `sync(owner)`) resets it to
  its starting value, because each audience is saved separately, unless an `upgrade`
  sets it from the copy the other audience saved; the studio warns on the edit and the
  publish screen lists it [O5; agreed with the script-host-access engine spec,
  2026-11-10; the upgrade's carry 2026-11-22, versioning-2].
- A release bumps the engine's persist version of each part whose saved shape changed;
  a build between releases declares that part a draft of the next version (below).
  Newer saves opened by an older release stay offline, unchanged. Before publishing, the
  studio shows what the release does to saved state. Block properties follow the same
  rules, with one exception: a block property whose range narrows clamps (age 9 under
  `0..7` becomes 7) rather than resetting; components reset as above [O5; the clamp
  exception agreed with the save-migrations engine spec, 2026-11-08; drafts built
  2026-11-19].
- A part's persist version rises when the names and types of its fields change, or when
  what the engine is told each field is changes: an enum's cases, a struct's fields, an
  optional. The shape ledger (`.patina/shapes.txt`) records both. The ledger is
  committed with the mod, and a ledger that cannot be read whole stops the build
  [decided under the owner's delegation, 2026-11-11; the ledger's rules, 2026-11-13].
- Persist versions are per release: the committed ledger holds one row per published
  release, and only `patina publish` adds rows, once the engine's packer has written the
  archive (a ledger it can't write takes the archive with it). A build only reads the
  ledger: a part whose shape no release had declares a draft of the next version, the
  same draft through every save of a session however the shape moves. The engine carries
  a draft's copies over by field name, live and in a saved world, and its publish
  refuses a component that declares a draft. `upgrade(old)` is typed against released
  shapes only and runs only when a copy's version rises: between two saves of one draft
  it doesn't run, and a var it sets is carried as any var is (P0971 says when that
  starts it again) [decided by the owner, 2026-11-11; built 2026-11-19 (final list D09,
  engine E1)].
- `patina publish` refuses when `.patina/shapes.txt` is missing and the folder's
  component or archive carries released versions the ledger would have held: rows
  recovered from an archive would give only the newest release, and `upgrade` would lose
  its older types. A development build without a ledger numbers its drafts from 1, with
  a warning when a component was built before [decided under the owner's delegation,
  2026-11-19]; only when that component carries a release's versions (a released part,
  or a draft past 1), since a mod never published has no ledger and its drafts of 1 are
  declared again [narrowed 2026-12-01, play kit finding 6].
- In `upgrade(old)`, `old.time_left` has the type the var had in the newest earlier
  release that saved it (the shape ledger holds every released shape), and is
  maybe-nothing: it is read only with `if let` (`if let t = old.time_left { … }`) or
  `??`, since a copy from another older release may not have it. A copy whose saved
  value is of another kind reads as missing. An upgrade sets vars a saved copy carries
  as plain values (ints, floats, times, angles, bools and text) and enum cases; an
  optional, a list, a `Task?` or a reference keeps its value by name or starts at its
  starting value. It reads settings at their defaults (it has no world), and can't call
  functions, emit, wait, start, fail or move amounts. One upgrade serves every part of
  the component: it runs once per part, reads the old fields of every part the copy
  saved (the engine merges them by name, this part's first), and answers that part's
  vars [decided under the owner's delegation, 2026-11-11; enums and every part's fields
  2026-11-22, versioning-2, on the engine's E1 and E2].
- An old enum var in `upgrade(old)` reads as the case its release saved. When the
  enum's cases are the release's, `old.weather` is today's `Weather?`; when they
  changed, it is the released enum, a type of its own named `Weather as saved`, whose
  cases are compared with `==` (`if w == .drizzle { weather = .storm }`). A saved case
  the release didn't have reads as missing. An upgrade sets an enum by its case's name,
  which the engine reads into whichever form the part holds. The alternative, reading an
  old case as today's enum, would have no case for one the release removed, which is
  what an upgrade most often handles [O5; decided under the owner's delegation,
  2026-11-22, versioning-2].
- An upgrade that reads an enum is declared to read the engine's `Variant` values
  (`wire: Variants`); the others keep the default, so their components are the bytes
  they were. A var that moved audience isn't warned about (P0971) when the upgrade sets
  it and the part it moved into was saved before: a new part has no saved copy to
  upgrade, so its vars start at their starting values [O5; decided under the owner's
  delegation, 2026-11-22, versioning-2].
- An enum case renamed is written `rain was drizzle`. Several old names, newest first, go
  in brackets (`storm was [gale, squall]`), since commas separate cases; a case with
  values puts `was` after them (`fired(at: Vec3) was shot`). Each part that holds the
  enum declares the rename at each place it holds it (a var, a list's item, a map's key
  or value, an optional, a struct's field), and the engine loads a saved old case as the
  new one, with its values. An old name can't be a case the enum
  has now (P0976) or be given twice (P0977). The alternative, a comma list as a var's
  `was` has, can't be told from the next case [O5; decided under the owner's delegation,
  2026-11-21, versioning-1].
- A struct renamed is written `struct Gather: QuestTask was Collect`, after its traits,
  old names newest first. No saved state holds a trait value (a var can't, P0407; data
  is read by today's names), so a struct's name is saved only as text a script kept
  (`"{x}"` in a `string`). `x.names` is a trait value's struct names, today's first, for
  code that compares such text. An old name can't be a struct's name now (P0976) or be
  given twice, in one struct or two (P0977). The alternative, a decoder that reads a
  value saved under an old name as the renamed struct, has nothing to read until a var
  may hold a trait value: it is the shape to build then. A rename changes no persist
  version: a part's shape names no struct [Q7; decided under the owner's delegation,
  2026-11-21, versioning-1].
- Old names are not aliases in data files: the engine checks data against today's
  names and cases. An old case or struct name in data is an error (P0611, P0614) that
  names it now, with a fix. The alternative, the engine's data stage reading old names,
  would keep a data file's old spelling forever [decided under the owner's delegation,
  2026-11-21, versioning-1].
- A save that a running game can't take live still compiles and is written; the
  compiler says so at the line, as a warning, before the engine refuses it: a new
  component, a component's first synced var or first setting (each adds a part), a
  change to the mod's permissions and a new amount type need a restart; a var that
  changes audience, a type change that doesn't widen with no `upgrade`, and a removed
  var lose values on every copy. It compares with the last build of the session (what
  `patina watch` and the studio hold), else with the shape ledger
  [decided under the owner's delegation, 2026-11-11].
- A session that has built nothing yet compares a save with the build the folder's
  component is: a built component carries its own shape. A changed var keeps its value
  when the engine's own conversion carries it, and the check says so when the type
  changed and the value did not (`time` to `float`: every copy keeps its number). An
  `upgrade` answers only for the vars it sets. A removed component, and a change to
  which parts are sent to players, are warned about the same way
  [decided under the owner's delegation, 2026-11-13].
- `patina watch` builds a save once its files are still for a poll. A save in which a
  script is empty or gone waits a second. A build that could not read or write a file
  says so once and is tried again each second
  [decided under the owner's delegation, 2026-11-13].
- A var that holds items or coins can't be removed. Removing it, or its component, is a
  build error (P0975) that says what would be lost ("Empty it in one release, remove it
  in the next"), and the refused save is not written. The same holds for an edit whose
  rows the engine could not convert, for a move between `var` and `sync var`, and for a
  change that makes it start again or stop holding them. Renaming it with `was` is
  allowed, because the engine moves its cells with it
  [decided by the owner, 2026-11-15; the rename and the other edits under the owner's
  delegation, 2026-11-15].

## Items

- `item Name { … }` is behaviour for an item kind, like `block`. `item.` is this stack and
  `holder` whoever holds it. Settings are per kind, with their values in the item kind's
  definition (`settings: { … }`) as for blocks (B1); `var`s are per stack, compiled into
  one of the engine's item components, so they save with the stack, travel through chests
  and trades (nothing resets on a trade), and follow the save rules (O5) [O6]. A
  stackable item has vars too: the engine's stack identity leaves script state out, so
  stacks still merge and split by their kind and data, and items-1's spec says what a
  merged stack's vars are, what each half of a split gets, what "this stack" is for a
  folded carried entry, and how tasks and `per: item` cooldowns attach to a stack
  [decided by the owner, 2026-11-20, items-1 Q1, against the spec's recommendation of
  vars on unique items only]. `sync(owner) var` works on items: item components gain an
  Owner audience, the holder only [decided by the owner, 2026-11-20, items-1 Q3]. An
  item's state is declared as an engine data file; an item's id comes later, as an
  opaque `ItemId` (equality and a map key, never an int); `upgrade` in an item is refused
  until a game needs it [decided by the owner, 2026-11-20, accepting items-1's
  recommendations Q2, Q4, Q5, Q10]. (Built: items-1; `ItemId` in item-id, below.)
- **A cooldown per item.** A cooldown is the player's by default: the holder's body keeps
  the group's time, as today. An item can be declared per-item; then the time is that
  item's: each item of a kind keeps its own, and the time follows the item to whoever
  holds it, so a used wand handed from A to B is still cooling down for B [the owner's
  decision, 2026-12-04 (O6), replacing base-lib-5's options and items-1 R5's reading of
  `per: .item` as the user's time for that item]. Three parts of it, each [the owner's
  decision, 2026-12-04]:
  - The time keeps running wherever the item is: in a chest, on the ground, in another
    player's hands. The item keeps its ready-again tick in server ticks, and it runs
    down regardless of where the item is.
  - A merged stack keeps the longer remaining time, so a merge can't clear a cooldown;
    a split gives both halves the same ready-again tick.
  - An item opts in with `per: .item` on its Cooldown. A per-player cooldown, the
    default, stays exactly as it was.

  The presser's machine still predicts the press: while the item is active on a body,
  the engine hands the stack's time to that body's reaction cooldowns. Built by
  cooldown-per-item (engine `items/cooldown-per-item`, base-logic 0.4.0, Patina
  `lang/cooldown-per-item`), each part below [decided under the owner's delegation,
  2026-12-04]:
  - The engine keeps the times in an item component of its own, `manifold:cooldowns`
    (each key in full, `<mod>:<group>`, and its ready-again server tick; at most 32 keys
    a stack). It is state: no part of the item's identity, its held stamp or its merge
    key, so starting a cooldown changes no `item.id` and stacks that differ only in it
    still merge. It is saved with the stack and never sent; the server alone reads it.
    The alternative, an engine-wide table by the stack's lasting uid, a fungible stack
    lacks.
  - The holder's machine predicts from the holder's reaction cooldowns, under the key
    `<mod>:<group>#<item.id>` (the form `item.cooldown_ready` already uses). A start
    writes both: the body's at once (predicted) and the stack's on the server. When an
    item becomes active on a body, the server gives that body the time the stack has
    left, counted from the body's next input tick. The alternative, sending the stack's
    tick to each machine, would need the server's clock on every machine.
  - Base's `Cooldown` names the item: `ready_for(user, item: item.id)` and
    `start_for(user, for: 2s, item: item.id)` (`item:` an `ItemId?`). A call with
    `per: .item` that names no item counts as `.player`; `item:` with `.player` or
    `.everyone` changes nothing. The engine calls are `Entity.item_cooldown_ready(key,
    item:)` and `Entity.start_item_cooldown(key, item:, for:)` in the prelude.
    base-logic's interface grew, so it is 0.4.0.
  - Limits, kept (limits.md): stacks of one kind and data share one `item.id`, so they
    share the body's key while held together, and a start is kept on the first of them;
    stacks that differ in their times merge when one is moved onto the other (keeping
    the longer), while a give, a quick move or a drop on the ground puts them side by
    side (those merge only equal stacks); a crash rolls the time back to the last
    save, as every stack's state; a holder who presses in the tick an item reaches them,
    before the server's time arrives, is corrected once.
- **An item's id.** Item code gets `item.id`, an `ItemId` it passes to other code [the
  owner's decision, 2026-12-04 (O6), choosing base-lib-5's first option over items
  needing a component and over keying `.item` by the main hand]. Built by item-id
  (Patina `lang/item-id`; no engine change), each part below [decided under the owner's
  delegation, 2026-12-04]:
  - Its value is the item's identity within the session (`active-item.shared`: the
    held stamp's hash of its kind, its data without wear or state, and a Unique stack's
    uid), the same as the item moves between slots and players and the same on the
    server and the holder's machine, so predicted code passes it. Two of a Unique kind
    are two items; stacks of one kind and data are one. The alternative, the server's
    lasting identity, the holder's machine doesn't have.
  - It lasts the session (a reload may change it), so a server component's var keeps
    neither one nor a map by them (P0407, which says why); a `client component`'s var,
    which doesn't save, may. The alternative, keeping it in saved state, would leave ids
    that name nothing after a reload.
  - It compares with `==`, keys a map and crosses to another mod's `pub fn` (its value);
    it is no number and has no text. A task whose item is gone reads it as no item's.
- An item's handlers run only while it is active: in an equipment slot its definition
  lists (both hands by default, as the engine's grants; armour, rings, trinkets in slots
  the experience or library declares in data), or anywhere in the holder's inventory if
  it opts in with `Carried`. Only the selected hotbar slot is the main hand, so scrolling
  equips and unequips. Elsewhere, and always in chests, it is an inert value.
  `on equipped(slot:)` and `item.slot` say which slot. Passive stats stay data (grants
  and modifiers). Items have no `on every`;
  they `start` tasks while equipped, cancelled on unequip. `on equipped` and
  `on unequipped` set up and tear down, and only a real equip or unequip runs them, not
  a load or a logout; a game wanting a load hook has `on load` on items [decided by the
  owner, 2026-11-20, items-1 Q9]. The engine's batch item hooks and script handlers
  both stay, the engine saying which one answers a use [decided by the owner, 2026-11-20,
  accepting items-1's recommendation Q6]. Input reaches the held item as well as the
  player's components, and an item's handlers can be predicted. Predicted code may read
  the held item's synced vars, and change them outside `server { }`: the write is the
  reaction's on both machines, the player's machine showing it until the server's answer,
  which takes it back if it differs [decided by the owner, 2026-11-21, item behaviour D2,
  reversing "changing them goes in `server { }` for now"; built by items-1]. Items offer
  `pub` traits on their stacks, called `stack.Trait?.method(…)` on any holder's stack named
  by its place, a clash refused at load [the owner's D3, 2026-11-21; built by items-1], and
  client code reads a held item's synced vars for a HUD (`me.Wand`) [decided by the owner,
  2026-11-20, accepting items-1's recommendations Q7, Q8; built by items-1]. Looks, icon,
  grip and stack size stay data [O6; item vars in predicted code agreed with the
  script-host-predicted engine spec, 2026-11-09].
- `inventory.take(slot)` lifts a slot's stack; the engine gives the bag's layout and the
  kind of what was lifted. `inventory.give(stack)` puts the stack in the bag and fails
  `BagFull` when the engine says it does not fit, with the stack kept by the run. It has
  no room check of its own: `has_room_for(stack)` sees this tick's earlier runs, so the
  two agree within a tick. A bag that refuses the mod fails the run in words
  [decided under the owner's delegation, 2026-11-15].
- `Item.name` is `text` (C11): each reader sees the item's name in their own language
  (since screens-text-1, the engine's `plain` with the kind as an `Item` argument), with no
  change to any script [decided under the owner's delegation, 2026-11-15].

## Gameplay patterns

- Cooldowns use the base `Cooldown` component: `per` (player, item or everyone),
  `group`, `ready_for(user)` and `start_for(user)`; a call may name its own group
  (`ready_for(user, group: "dash")`, `start_for(user, group: "dash", for: 60s)`) beside the
  component's [base-lib-3, built 2026-11-20, on parameter defaults]. A cooldown is
  predictable whatever its `per`: `per: player` keeps each user's time on their reaction
  cooldowns, and `per: everyone` one time for all users on the Cooldown's own entity's,
  which the player's machine knows too, so predicted code in another mod may ask and
  start either (K3, E8) [ladder-on-base, built 2026-11-21, the orchestrator's call; before,
  `per: everyone` kept a map of times on the server and was started in `server { }`].
- Respawning belongs to spawners, not to the things they spawn [C10].

## Debugging

- `print(…)` writes a line to the script log (the studio's console and the engine's script
  feed), with its file and line; `print.warn(…)` and `print.error(…)` write at those
  levels. In predicted code `print` runs on both machines, and the presser's copy shows
  only in that player's own log. Lines from an undone run still show, marked undone (A2)
  [agreed with the script-diagnostics engine spec, 2026-11-09].
- A fault while running, such as a value that must be there and isn't, fails the run
  (A2) and is reported with its line and the entity it was about.
- In a development session, `/scripts hold` holds the world between ticks,
  `/scripts step [n]` runs n ticks (one by default) and holds again, `/scripts resume`
  lets it run, and `/scripts break on` holds after any tick in which a run failed. They
  need the `dev.scripts` permission, and refuse outside development sessions, so players
  in a normal game are never held. A held world pauses waits as a paused game does (M2),
  players' machines stop predicting, and a code edit saved while held applies at once, so
  edit, save, step is the loop. `/time freeze` is separate and unchanged: an Admin command
  that stops only the world clock.
- Costs in the studio are per handler, hook, timer or stroke, never per entity (T6, H7,
  E7).
- Published releases keep the file names and lines that errors point at (never the
  source); publishing with `--strip-debug` leaves them out [built 2026-11-22,
  versioning-2: it drops the `manifold.debug` section with the names].

## Speed and cost

How criterion 4's cost items were fixed or accepted [perf/cost-items, built 2026-11-21;
each call below decided under the owner's delegation, with its alternative; numbers in
[performance.md](performance.md), "Criterion 4's cost items"]:
- **A client run loads what its body reads** (C07), the access summary a server run uses,
  and writes its client vars back only when the body writes one.
- **An asset setting is kept as its id until code reads it, per setting** (C05): a read
  turns it into its key once a run. The alternative: item values keeping their ids
  through compares (the end state), a representation change across the backend; it stays
  on the later list.
- **A kind of data's decoded entries are kept between runs, per `revision`** (C06), in a
  kept heap region a new revision drops.
- **The write-back's compare goes eight bytes at a time, then four, then one** (C04); the
  four-byte step stays for the common 4- to 7-byte texts. Decoding and encoding a map
  whole is accepted until the engine writes a map per entry (E33): a lazy decode wins
  nothing while the engine hands the part whole.
- **The polish list** (C08): a negative literal in a loop's list is a literal; a frame
  cache and words out of the module stay the owner's "not now" and "later"; the byte
  items are accepted as bytes.
- **The engine's sixteen cost items** (E32-E47) are engine-side, asked.

How criterion 4's speed items were measured and gated [perf/criterion-4, built
2026-11-21; each call decided under the owner's delegation, with its alternative; numbers
in [performance.md](performance.md), "Hot reload, compile tiers and calls between mods"]:
- **Hot reload is a release gate natively on the questbook and in the browser on the
  grapple and its rope**, the largest example each host runs. The alternative: one
  example both ways, which none is.
- **The gates hold the deterministic parts**: natively the build's and the reload step's
  medians (and the gates plus the watch's 500 ms under 1 s), in the browser the page's
  own work; every save is live within 1 s. The alternative: save-to-live at a tenth,
  impossible with the watch's 0-500 ms poll in it.
- **The native reload step is measured at its higher mode** (it takes about 35 or 49 ms,
  both in every run; cause not found), and **the browser's page work at the highest
  median of seven runs** (93 ms, a gate that catches a third, not a tenth). The
  alternatives: the lower mode, or the 15-save runs' 78 ms, which a measured run fails.
- **Winch is measured on Wasmtime 44** (the newest offline), beside Cranelift 44 as the
  check against the engine's 48; the two tiers are specced as the engine's ask, the
  file-system-woken code watch recommended first. Which tier ships is the owner's call.
- **One compile tier, Cranelift, for 1.0; the code watch wakes on the file system** [the
  owner, item 747, 2026-11-22; built in batch W, engine `dcfb453c23`]. The watch takes a
  save once its files have been still for 20 ms and looks every 500 ms only where no
  file-system watcher starts; the questbook's save to live went from about 470 ms to
  about 78 ms. The alternatives: Winch while editing and Cranelift at publish (about
  14 ms off a save, a second compile path to test), or the 500 ms poll.
- **Calls between mods are measured in the browser through a trait**, since browser
  singleplayer never tells baked server mods of the player's join; the direct way is
  measured natively. The bench page is canary-web with the mods baked.

## Still open

Decided by the owner, 2026-11-21, from the decide-or-cut memo (`specs/decide-or-cut-memo.md`
in the review notes), the four items this list held:
- **Senses from scripts: deferred past 1.0, nothing reserved.** The engine's AI-hooks design
  declined script sensors, a creature's `on every` timer with `brain.remember` already does
  the job, and adding one later is a new brain-file variant that old files and saves survive.
- **Gizmos for brushes and blocks: deferred with the Studio; P0945 stays an error for both.**
  Component gizmos already wait for the Studio's host, and what a block's handle may set (its
  settings are its type's, its properties state, which handles never set) is decided once that
  host exists.
- **A `pub fn` that limits its callers: `internal fn`, built for 1.0, before base publishes.**
  `internal` is a word only before `fn`: the function is callable by every component of its own
  mod and by the host, by no other mod, and is left off the published interface (the engine's
  `callers` list on a function, empty for the own mod, checked beside `[deps]`; an error where a
  dependent names one; a limit added to a released `pub fn` graded breaking). Base ships a
  `pub fn` any dependent could forge quest progress with (`Happenings.tell`), and closing it
  after base publishes would be a breaking release. Naming other mods in the list is deferred
  past 1.0; the list's shape makes it additive. (The compiler's half is built since
  `lang/internal-fn`, batch P: the parse, the surface, P0230 where a dependent calls one, the
  declarations' `callers`, gated on the engine's `internal_fns`; the engine's half landed in
  bulk-18, batch Q2, whose crossmod e2e proves another mod's call refused.)
- **Conveyors: cut from Patina 1.0, moved to the engine and base backlog.** No engine moves
  things on a surface yet (the solver's tangent velocity waits for Daedalus C and F); a
  conveyor is then a `base:conveyor` block as a data key, not a `pub` script type. Example
  09's conveyor no longer says the engine moves things on it.

Decided by the owner, 2026-11-22 (item 683), the one item left:
- **Base's `Burnable`, `Freezable` and `Powered` functions, final at base-logic 0.3.0.**
  A trait's shape is part of every offerer's key, so these are fixed before base publishes.
  base-logic has no `Wet` trait, so nothing of another mod could put a fire out or melt ice
  with the 0.2 shapes: `Burnable` gains `extinguish() acts` and `Freezable` `thaw() acts`,
  both required (no default; every offerer says what it means). `Burnable` is
  `ignite(duration: time) acts`, `extinguish() acts`, `is_burning() -> bool => false`,
  `event extinguished()`; `Freezable` is `freeze(duration: time) acts`, `thaw() acts`,
  `is_frozen() -> bool => false`, `event thawed()`. `Powered` stays as built:
  `power(on: bool) acts`, `is_powered() -> bool => false`, `event power_changed(on: bool)`;
  a power level would be a trait of its own. A breaking release: base-logic 0.3.0, its
  dependents on `^0.3` (perf-opt-1, batch W).
  Found using them from a game (base-lib-5, 2026-12-04): `on` is a word of the language,
  so an offerer writes `fn power(on state: bool)` (P0225); and this compiler gave a
  trait's event no values on the component offering it, so `power_changed(on:)` couldn't
  be raised with its value (a compiler fix, not a change of shape; fixed 2026-12-04 on
  `lang/traits`: a trait's event carries the values the trait declares, above).

Where this record and the compiler disagreed, found writing the language reference
(reference-1, 2026-11-20, against `a66a36c`; rechecked at batch G): the stale lines here
are corrected to the compiler; the compiler's wrong words and quick fixes, the codes that
never came first (P0470, P0471, P0812) and its defect (P0990 on an `Entity` success
matched or bound by `if let`) are fixed (fix/reference-contradictions, 2026-11-20). What
is decided here and refused by the compiler is a rule still to build, marked "not built
yet" beside its decision: `pub var`'s opt-out inside its mod; `.Component?`; reading
another component's var; a
distance, a speed or a rate in text (built 2026-12-04, text-areas; a bool never goes in text, and a
time of day is the same for every reader, the owner's decisions of 2026-12-04); `import`, type aliases,
`item`; running an optional dependency's `if mod` (the engine's E2); a block's
trait function that `fails`; a mod's type named like an engine enum whose cases carry
values; a typed loop binding; qualifying a clashing name; a narrower
type on a mod's own event; another entity's waiting function, and another mod's
started or raced; times in ticks outside a block timer. Functions and constants outside a component,
open here until 2026-12-02, are decided and built (D4, under "Functions and constants at the
top of a file").
