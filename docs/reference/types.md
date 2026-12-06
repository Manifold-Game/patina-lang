# Types

Every value has a type, known when the code is written. A local, a setting or a var
takes its type from its starting value (`let reach = 20m` is a `distance`), or from a type
written after its name (`var target: Entity? = none`). Once known, a type is enforced: no
value turns into another type unless a rule below says so.

| Type | Values | Written |
|---|---|---|
| `int` | whole numbers, 64-bit | `3`, `-1`, `3_600` |
| `float` | numbers, 64-bit | `0.5`, `-2.25` |
| `bool` | `true`, `false` | |
| `time`, `angle`, `distance`, `speed`, `acceleration`, `spin`, `rate` | quantities | `2s`, `90deg`, `20m`, `18m/s`, `9.8m/s/s`, `180deg/s`, `2/s` |
| `Moment` | a point in real-world time | `now()` |
| `TimeOfDay` | a time of the world's day | `20:00` |
| `string` | internal text, never translated | `"key"` |
| `text` | words for players | `"Hello"` |
| `T?` | a `T` or `none` | |
| `[T]` | a list | `[1, 2, 3]` |
| `[K: V]` | a map | `[1: "a"]`, `[:]` |
| `Entity`, `Player`, `Team` | things in the world, by their lasting id | |
| `Task` | a call running alongside | `start f()` |
| structs, enums, traits, amounts | declared by a mod ([Items](items.md)) | |
| the host's types | `Vec3`, `BlockPos`, `Item`, `Sound`, `Marker`… | |

The host's types, functions and events (everything a script can ask of Manifold) are
listed with their documentation in the host's prelude,
[`crates/patina-manifold/prelude/manifold.pta`](../../crates/patina-manifold/prelude/manifold.pta).

A mod's own type may take the name of one of the host's: in the mod's code the name is
the mod's, so a name the engine gains later never breaks it. `engine.` before the name
reaches the engine's: under the mod's `struct Loot`, `engine.Loot.roll(table)` rolls a
loot table, and `engine.Style.hint` is a case of the engine's `Style`. An enum whose
cases carry values takes a name the same way: under the mod's `enum Step`, a motion's
`step` gives an `engine.Step`. So do a struct and a trait: under the mod's `struct Body`
and `trait Motion`, `engine.Body` and `engine.Motion` name the engine's wherever a type
is written, `engine.Body(…)` builds one, and `struct Fall: engine.Motion` offers the
engine's trait. The engine's struct and the mod's are two types, even with the same
fields. Only the language's own words (`int`, `Entity`, `Player`…) can't be taken
(P0404).

## Numbers

An `int` used where a `float` is wanted becomes that float. A float never quietly
becomes an int: `round(x)`, `floor(x)` and `ceil(x)` make a whole number of a plain
float (`round` takes halves away from zero), and a value past the largest int saturates.
`int` arithmetic that overflows fails the run ([Expressions](expressions.md#arithmetic)).

```patina
component Splitter {
    let share = 0.25
    var pot = 10
    var each = 0

    on use(by: Player) {
        let part = pot * share       // a float: 2.5
        each = round(part)           // an int: 3
        pot = pot div 4              // whole-number division: 2
    }
}
```

## Quantities

A quantity is a number with a unit ([Lexical structure](lexical.md#quantities)). Units
carry through arithmetic:

- a quantity times or over a plain number keeps its unit (`8min / 2` is `4min`);
- a quantity over the same kind is a plain `float` (`30s / 10s` is `3.0`);
- a distance over a time is a `speed`, and a speed for a time is a `distance`;
- a speed over a time is an `acceleration`, and an acceleration for a time is a `speed`;
- an angle over a time is a `spin` (`180deg/s`), a spin for a time is an `angle`, and an
  angle over a spin is a `time`; text shows a spin once it is a plain number
  (`{round(s / 1deg/s)}`);
- a number over a time is a `rate` (`2/s`), a number over a rate is a `time`, and a rate
  times a time is a plain number;
- a quantity times its own kind is that kind squared (`dx * dx`, a squared distance,
  m²): squared quantities of one kind add, compare and scale as their kind does, over
  their kind are that kind again, and `sqrt` of one is its kind. No type is written for
  a squared quantity: a local holds it;
- adding or comparing two quantities needs the same kind, and a plain number is not a
  quantity, except `0`.

A quantity becomes plain by dividing by its unit: `round(t / 1s)` is the whole seconds
in `t`.

`sin(a)` is the sine of an angle, a plain `float`: `sin(30deg)` is `0.5`. It takes an
angle, not a plain number (`sin(x * 1rad)` reads a number as radians). The maths
functions are these:

| Function | Takes | Gives |
|---|---|---|
| `sin(a)`, `cos(a)`, `tan(a)` | an angle | a `float` |
| `asin(x)`, `acos(x)`, `atan(x)` | a `float` | an angle |
| `atan2(y, x)` | two values of one unit, or two `float`s | the angle of the point (x, y) from the x axis, -180° to 180° |
| `sqrt(x)` | a `float`, or a squared quantity | a `float`, or the quantity's kind |
| `exp(x)`, `ln(x)` | a `float` | a `float` |
| `pow(x, y)` | two `float`s | `x` to the `y` |

A whole number is taken as a float (`sqrt(n)`). `atan2` takes two values of the same
unit, whatever it is (`atan2(dz, dx)` of two distances), and a bare `0` takes the
other's. `sqrt` of a squared quantity is its kind: `sqrt(dx * dx + dz * dz)` of two
distances is a distance. Any other quantity is made plain first, by dividing by its
unit (`exp(t / 1s)`, `ln(d / 1m)`). Each is the engine's deterministic version, the
same bits on every machine, so predicted code may use them ([Predicted
handlers](events.md#predicted-handlers)).

```patina
component Runner {
    let speed = 6m/s
    let lap = 400m
    var laps = 0

    on use(by: Player) {
        let lap_time = lap / speed          // a time
        let per_minute = 1min / lap_time    // a float
        laps = floor(per_minute)
    }
}
```

```patina
component Compass {
    var heading = 0deg
    var reach = 0m

    on use(by: Player) {
        let dx = 3m
        let dz = 4m
        heading = atan2(dz, dx)               // an angle
        reach = sqrt(dx * dx + dz * dz)       // a distance: 5m
    }
}
```

## Time

There are three clocks:

- **real-world time**, `now()`, a `Moment`. It keeps going while the server is off, is
  fixed for a tick and recorded for replays. A `Moment` plus a `time` is a `Moment`, and
  a `Moment` minus a `Moment` is a `time`. Time units stop at `d`: there are no months
  or years.
- **play time**, which `wait` and timers count. It stops while the server is off or the
  game is paused.
- **the time of day**, `world.clock.now`, a `TimeOfDay` (`20:00`), with `on dawn` and
  `on dusk`. A world with no day reads `12:00`.

```patina
component Shop {
    var opened_at: Moment? = none

    on use(by: Player) {
        if world.clock.now > 20:00 {
            by.tell("The shop is closed for the night.")
            return
        }
        opened_at = now()
    }
}
```

## Text and strings

`text` is for players, and each player reads it in their own language. `string` is
internal: keys, ids, names in data. A literal is `text` or `string` by where it goes.

- **A text literal is a message of the mod's catalog.** The build writes the catalog,
  `locales/en/patina-text.ftl`, one message for each text the scripts write, keyed by its
  words: the same words are one message, and words that change are a new one. A
  translation is a file of the same keys in `locales/<language>/`; where it has none, a
  player reads the mod's own words.
- **Words in data are in the catalog too:** the `text` fields of the mod's data files (a
  quest's title), the defaults of its data structs' `text` fields, and the text its
  archetypes give its components' settings and vars. A chapter the mod writes for
  another mod's kind of data is the mod's own, so its words are in the mod's catalog. A
  key starts with the mod's id. Until the engine translates words in data, players read
  a data file's text and a text setting as written.
- **Each `{…}` is put in for each reader**, on their machine:
  - an `int` or a `float`, in the reader's way of writing numbers;
  - a `time`, as a span (`1:30`);
  - a `Moment`, as a date and time in the reader's form;
  - a `string`, as written;
  - `text`, itself translated;
  - an enum case, by its name, which is a message of the catalog too.

  - a distance, a speed, an acceleration or a rate, as its number in the reader's form
    and its unit as the language writes it (`12.5 m`, `4 m/s`, `9.8 m/s²`, `2/s`), never
    converted to the reader's units: to show another unit, divide by it and write its
    words (`"{far / 1cm} cm"`).

  Others are words the same for every reader: an `angle` (whole degrees, `90°`) and a
  `TimeOfDay` (`20:00`, 24-hour). A `bool` is never shown in text (P0328): choose the
  words with it. In the catalog a value is a variable named for what it shows:
  `{petals}` is `$petals`, `{p.name}` is `$p_name`, `{winner}` (a case) is
  `$winner_name`.
- **Text never goes into a `string`** (P0328): a string's words are the same for every
  reader. A `string` in text is shown as written.
- **Words written for the log**, `print("…")`, are a string, and never in the catalog.
  Text printed (`print(title)`) shows in the log as its key and its arguments
  (`game.text.t1a2b3c4d {n: 3}`), the same for every reader.

An enum's `.name` is its case as players read it (`in_out` is "In out"), a message of
the catalog, so it is translated too.

A `string` has `length`, `trimmed`, `lowercased` and `uppercased` (ASCII letters only),
`starts_with(s)`, `ends_with(s)`, `contains(s)`, `after(prefix)` and `before(suffix)`
(each `none` when it doesn't apply), `first(n)` and `last(n)` (clamped to the string),
and `split(by:)`, a list. Lengths count Unicode scalar values. `s[i]` is the character
at place `i`, counted from 0 in those same characters, as a one-character `string?`:
`"Zoë"[2]` is `"ë"`, and a place outside the string gives `none`. A string isn't
sliced by place: `first(n)` and `last(n)` take characters from either end.

```patina
component Nameplate {
    let label: string = "  Tower-7  "
    var code: string = ""

    on use(by: Player) {
        let clean = label.trimmed.lowercased
        code = clean.after("tower-") ?? clean
        let initial = clean[0] ?? "?"
        by.tell("Tower {code} has {clean.length} letters, from {initial}.")
    }
}
```

## Optionals

`T?` is a `T` or `none`, and every type has one: `int?`, `time?`, `Entity?`, `Coins?`.
A value is accepted where its optional is wanted. An optional is read only through a
way that says what happens when it is `none`:

- `if let x = v { … } else { … }` runs the first block with the value;
- `v ?? fallback` gives the value or the fallback, which may also be `return`,
  `continue`, `break` or `fail …`;
- `v?.member` and `v?.f()` reach through it, giving `none` when it is missing (a call
  that gives nothing does nothing); what follows in the chain is read only when it is
  there (`foes.first?.Health.current` is a `float?`), and a member that is optional
  itself isn't wrapped again;
- `match v { none => …, x => … }`.

Using an optional as if it were there is an error that says why it might be missing
("there may be no enemy in range").

```patina
component Intruder {}

component Sentry {
    var target: Entity? = none
    var shots = 0

    on every 1s {
        let foe = entity.nearby(Intruder, within: 12m).first ?? return
        target = foe
        if let t = target {
            shots += 1
        }
    }
}
```

## Lists

`[T]` is a list of `T`s, written `[5, 8, 12]`. An empty list is the one place its type
must be written: `var queue: [Player] = []`. A list is a value: copying one copies it
(cheaply, copy-on-write), so two names never share a list.

| | |
|---|---|
| `xs.count` | the number of items |
| `xs.first`, `xs.last`, `xs[i]` | an item, or `none`; `xs[i]` counts from 0 |
| `xs.contains(x)` | whether an item `==` `x` is in it |
| `xs.any(f)`, `xs.filter(f)`, `xs.map(f)` | with a closure |
| `xs.max_by(f)`, `xs.min_by(f)` | the item with the largest or smallest key, or `none`; a tie keeps the earlier |
| `xs.sort_by(f)` | a new list, least key first; equal keys keep their order |
| `xs.add(v)`, `xs.insert(v, at: i)` | add at the end, or at `i` (0 to `count`) |
| `xs.remove(at: i)` | take the item out: the item, or `none` |
| `xs[i] = v`, `xs[i] += v` | replace an item |

Writing or inserting at a place outside the list fails the run at that line. There is
no `remove(v)` by value, `clear` or `reversed`: `xs = xs.filter(…)` and `xs = []` do the
first two. A `sort_by` key is a number, a quantity, a moment or a string; a `bool` or
an enum key is refused. Two lists are `==` when they have as many items and each is
`==` to the other's at its place, so a list compares when its items do (a list of
`Vec3`s, of `int?`s or of maps doesn't, P0903).

A list is kept in a `var`, across a `wait` and handed to a task; a kept list holds at
most 65,536 items. An entity in a kept list that is gone drops out when a run reads the
list.

A list of item stacks, `[ItemStack]`, is what `Loot.roll(@table)` gives. It is unique as a
whole (see [unique values](#amounts-and-unique-values)): kept in a local, given to a
function that takes it or returned, never copied and never left to vanish, and not held
across a `wait`. `xs[i]`, `first`, `last`, `max_by`, `min_by` and a closure's item give a
look at a stack, to read; `remove(at: i)`, in a `var` list, takes one out to hand on. A
`for` over the list spends it: each turn hands its stack on, and the loop can't `break`,
`return` or `wait` while stacks are still to come (P0726). `filter` and `sort_by` would
copy the stacks (P0906), and `xs[i] = v` would lose the stack there (P0706). It isn't
kept in a component's `var`.

```ron mod=kept-roll file=data/loot_tables/chest_loot.ron
LootTable(
    id: "game:chest_loot",
    pools: [Pool(rolls: Const(2), entries: [Item(item: "base:diamond")])],
)
```

```patina mod=kept-roll uses=item.give
component Chest {
    on use(player: Player) {
        var drops = Loot.roll(@game:chest_loot)
        if let first = drops.remove(at: 0) {
            first.burn("the chest keeps one")
        }
        for stack in drops {
            player.receive(stack)
        }
    }
}
```

```patina
component Queue {
    var waiting: [Player] = []
    var served = 0

    on use(by: Player) {
        if !waiting.contains(by) {
            waiting.add(by)
        }
        let next = waiting.remove(at: 0) ?? return
        next.tell("Your turn.")
        served += 1
    }
}
```

## Maps

`[K: V]` maps keys to values, written out with its entries (`[1: "a", 2: "b"]`), or `[:]`
empty with its type (`var scores: [int: int] = [:]`). A map keeps the order its keys were
added in, so loops, saves and replays match. Keys are `int`s, `string`s, players,
entities, teams and enum cases; an entity key whose entity is gone drops out when the
map is read from its var. Struct, `float`, `text` and `bool` keys are refused.

| | |
|---|---|
| `m[k]` | the value, or `none` |
| `m[k, or: d]` | the value, or `d`; also a place: `m[k, or: 0] += 1` |
| `m[k] = v` | add or replace; a replaced key keeps its place |
| `m.remove(k)` | take the value out: the value, or `none` |
| `m.contains(k)`, `m.count`, `m.keys`, `m.values` | |

`for k, v in m` loops over both. A map is a value like a list: kept in a local, passed,
in a struct's field or another map's value, and across a `wait`. `==` on a map, or on a
struct holding one, is refused. A `sync var` map sends players only the entries that
changed.

A run whose maps, lists or text grow past the memory a run may have fails at the line
it was on, and its words say so: in a mod with a map, that its maps hold too much to
read and write in one run.

```patina
component Tally {
    var hits: [Player: int] = [:]

    on use(by: Player) {
        hits[by, or: 0] += 1
        for who, count in hits {
            if count >= 3 {
                who.tell("You have used this {count} times.")
            }
        }
    }
}
```

## Ranges

`a..b` counts from `a` to `b` with both ends in; `a until b` leaves `b` out;
`a down_to b` counts down; `step` skips. The editor's hover on a range says whether its
end is included, and `0..xs.count`, which counts one past a list's last place, is a
warning whose fix writes `0 until xs.count` (P0922). A range is used by `for`, by `in`
(`if wave in 15..20`) and by `random(in:)`, and over a quantity (`random(in: 1s..3s)`).
A setting's range type (`let density: 0.0..0.2 = 0.02`) gives the inspector a slider
([Components and data](components-and-data.md#settings)).

```patina
component Waves {
    var wave = 1
    var spawned = 0

    on use(by: Player) {
        if wave in 15..20 {
            by.tell("Boss waves!")
        }
        for n in 1..wave {
            spawned += n
        }
        wave += 1
    }
}
```

## Structs, enums and traits

A **struct** is plain data with named fields; an **enum** is one of a fixed set of
cases, which may carry values; a **trait** is a set of functions and events that
structs, components and blocks offer. All three are declared in [Items](items.md).

- A struct is a value: copied when assigned, compared field by field with `==`, saved and
  synced as part of whatever holds it. A struct can't hold itself. `==` compares a
  struct whose every field compares; one with a field `==` doesn't compare (a `Vec3`,
  an `int?`, a map) is refused, and the error names the field (P0903).
- An enum case is written `.case` where its type is known, and `Enum.case` where it
  isn't. A case's values are given like a call's arguments: `.too_poor(need: 5)`. Cases
  without values compare with `==`, also in an enum whose other cases carry values
  (`reason == .gone`); two values of such an enum, or a case with its values, don't
  (P0903): take them apart with `match`.
- A component var may hold an enum whose cases carry values (`sync var phase =
  Phase.idle`): saved and synced as its case and that case's values, which are what a
  saved struct's field may be or a block's place (P0407). It starts at the case written
  out, with its values when it carries some (`var phase: Phase = .running(3)`, each
  value written out and one left out at its default), or at its first case when none is
  written and that case carries nothing (P0434). A screen binds its case's name,
  `….phase.case`, and its values by their names, `….phase.left`.
- A value whose type is a trait is a **thing**: one component of one entity, or one
  block, that offers the trait. Only what the trait promises can be called on it, plus
  `.entity`, `.position` and `.block` (the block it is, or `none`; a block is asked its
  type by name, `thing.block?.Conveyor`, and `.position`). A thing may be a struct's field and a map's value; a struct
  kept in a var holds one as optional (`t: Hot?`), which reads `none` once its entity is
  gone, and a map entry whose thing is gone drops out. A struct's field of a trait that a
  struct offers holds any struct offering it instead (a data record's), and so does a
  field of a `pub` trait that a `pub data` kind's records hold, which a mod that depends
  on this one offers with a struct of its own though no struct of this mod does. Any
  other trait a kind of data holds is P0632: no data file can write a thing.
- A parameter whose type is a trait that structs offer takes any struct offering it
  (`fn add(s: Shape)` called with a `Square` or a `Rect`): inside, only what the trait
  promises is called on it, and each call is its struct's own function. The function
  has a copy for each struct type it is called with, so a call on the parameter goes
  straight to that struct's function, as a call on a struct value does. A trait value
  whose struct isn't known where it is passed (a field's) is found by its struct's name
  instead, once a call. A data record's trait value is found once a revision: a kind the
  mod keeps holds its trait values decoded, so a call through one costs neither a name
  compare nor a decode. A trait no struct offers is a thing there. Another mod can't call such a
  function.
- A trait value that structs offer is its struct's name in a `string` (`"{shape}"` is
  `"Square"`), and `shape.names` is its struct's names, today's first, then the ones it
  had before (a struct's `was`, [Saved state](components-and-data.md#saved-state-across-versions)).

```patina
enum Phase { waiting, playing, done }

struct Score {
    points: int
    best: int = 0
}

component Match {
    sync var phase = Phase.waiting
    var last: Score? = none

    on use(by: Player) {
        if phase == .waiting {
            phase = .playing
        }
        let before = last ?? Score(points: 0)
        let now = Score(points: before.points + 1, best: before.best)
        last = now
        by.tell("Phase {phase}: {now.points} points.")
    }
}
```

## Entities, players and teams

The built-in kinds of thing are `Entity`, `Player` and `Team`. Everything else about a
thing is said by its components: `Entity with Health` is an entity that carries
`Health`. A type alias names a combination (`type Critter = Entity with Health`).
A `pub` trait may stand in a `with` too (`if let e: Entity with Freezable = it`, `on
use(by: Entity with Freezable)`): `e.Freezable` is then the thing on the entity that
offers it, any mod's, found as `e.Freezable?` is, and the code runs only where there
is one (an `if let`'s `else` block runs where there isn't; a handler does nothing). A
function's parameter can't name a trait in its `with` (P0210). The engine's parts of
an entity (`Brain`) stand in a `with` as components do; a build with one waits for the
engine to say whether an entity has it, and says so.

- A `Player` where an `Entity` is wanted is the player's body.
- `thing.Health` is the `Health` component on another entity. The thing's type must say
  it carries one: a handler's parameter filters by it (`on use(by: Player with Health)`
  runs only for players who carry one), and `if let x: Player with Health = thing`
  narrows. Without a `with`, it might be missing: `thing.Health?` is the component or
  `none`, and so are `thing.Health?.heal(1.0)` and `if let h = thing.Health { … }`. A call
  on another entity's component calls its `pub fn`s, and its vars and settings are read
  (`thing.Health.current`).
- A var keeps a component on a thing as `var hill: Zone? = none` (the mod's component or
  a dependency's): it is kept as an `Entity?` is, by the entity's lasting id, and is
  `none` once the entity is gone.
- A player has no name a script can read yet.
- `player.teleport(to: spot)` moves the player's body so its feet stand at `spot` and
  gives back where they stand (a body that doesn't fit stands nearby); `yaw: 180deg`
  and `pitch: 0deg` turn them (yaw 0deg looks north, positive turns left), and without
  them they keep looking the way they were. It fails with `TeleportError` (`.away`,
  `.no_body`, `.unloaded`, `.no_room`), the mod lists `entity.teleport` in its
  `mod.toml`, and the move is not undone if the run fails after it.
  `player.walk_speed`, `sprint_speed` and `sneak_speed` are the speeds their body moves
  at now, `none` when they have no body.
- A player's body has movement settings, the lever beside motions [P4]:
  `entity.movement.gravity` is the gravity it falls under as a multiple of its world's
  (`1` the world's own, `0` floats), `none` for a body no player controls. Server code
  sets it from 0 to 4 (`entity.movement.gravity = 0.25`; in predicted code, in
  `server { }`): it takes effect when the run succeeds, from the player's next press on
  both machines (the player's machine predicts with it, so nothing jumps), and a motion
  running then steps with it (`input.gravity`). It lasts until set again or the player
  leaves, and isn't saved. A value outside 0 to 4, or a body no player controls, fails
  the run; the mod lists `entity.movement` in its `mod.toml`.
- In client code, `me.would_use` is a `Use?`, the struct `Use { prompt: string, action:
  Action, needs_hold: bool, hold: float? }` of what the crosshair would use now;
  `me.device` is a `Device` (`.keyboard_and_mouse`, `.gamepad`, `.touch`) and
  `me.gamepad` a `Gamepad?` (`.xbox`, `.playstation`, `.switch_pro`, `.joycon_pair`,
  `.joycon`, `.gamecube`, `.steam_controller`, `.steam_deck`, `.other`), none while no
  pad is connected. Server code reads none of them.
- A reference to an entity is its lasting id: a reference kept in a `var` becomes `none`
  when the thing goes, and a player kept in a var or a map is kept by id while offline.
- `==` compares entities by their lasting ids, and assets by their keys.
- A team is a group of players with components of its own; a component named where a
  kind of team is wanted is its key (`Party` is `game:party`, declared in the mod's
  `data/team_kinds/`). `player.team(Party)` is the player's team of that kind, if any,
  and `player.teams(Party)` every team of the kind they are on, in the order they
  joined. Only a team kind's own component changes a team's members (P0871):
  `team.join(player)` fails with `TeamError` (`.gone`, `.already_member`,
  `.one_per_player`, `.too_many_teams`); `team.leave(player)` and `team.disband()` do
  nothing to a team that is gone. Each change is drafted: the run reads it back at once,
  and a failed run undoes it.
- `player.tell(message)`, `team.tell(message)` and `world.tell(message)` show a message
  to the player, to the team's members or to everyone in the world. `as:` is its
  `Style` (`.chat`, the default, `.title`, `.subtitle` or `.hint`) and `for:` how long a
  title, subtitle or hint stays up (`for: 3s`). Messages are sent when the run succeeds;
  a failed run sends none. The base library's `Zone.tell` tells the players in a zone
  the same way, and `Zone.players()` lists them.

```patina
component Counter {
    var count = 0

    pub fn bump() -> int {
        count += 1
        return count
    }
}

component Clicker {
    on use(by: Player) {
        if let c: Player with Counter = by {
            let n = c.Counter.bump()
            by.tell("Count: {n}")
        }
    }
}

component Button {
    on use(by: Player with Counter) {
        by.Counter.bump()
    }
}
```

### Places

`Vec3` is a place or a direction, in metres: `v.x`, `v.y` and `v.z` are distances, and
`v.length` and `v.normal` its length and direction. `v.dot(w)` is a plain number, the sum
of their coordinates' products, and `v.without(along: w)` is `v` less its part along `w` (a
swing round a rope's anchor that doesn't stretch it; all of `v` when `w` is zero). Places
add and take away, and scale by a number or a quantity. `.up`, `.down`, `.north`, `.south`, `.east` and `.west` are
places a metre that way from the origin. `BlockPos` is a block's cell, with `above`,
`below`, `north` and the rest, and `+ offset`; any code makes one from its numbers,
`BlockPos(x: 4, y: 64, z: -2)`, each labelled as a struct's fields are.

`Area` is an area of the world: a shape and its parts. So far it is a box,
`Area.box(a, to: b)` (or `.box(a, to: b)` where an `Area` is wanted), holding the cells
from the smaller to the larger of each coordinate, both ends in, whichever corner comes
first. Other shapes will come as cases of their own, so a `match` over an area has
`else` (P0715). An area is made, handed to functions and matched, and a var keeps one
that may be missing (`var zone: Area? = none`), as it keeps a `BlockPos?`. An event
carries an area or a `BlockPos`, and another mod's function takes and gives them. Two areas
are `==` when they hold the same cells, so a box written either corner first is the
same box; two `BlockPos` are `==` axis by axis. `area.contains(pos)` says whether it
holds a place, `area.cells` lists every cell it holds (from its smaller corner, along
`x`, then `z`, then up `y`; at most 32,768, as a fill takes, or the run fails), and
`area.bounds` is the smallest box that holds it, its smaller corner first.
`wait world.fill(area, with: @kind)` fills one
([Components and data](components-and-data.md)).

## Assets

An asset literal (`@base:door_creak`) is typed by the kind the place wants: a `Sound`,
an `Item`, an `Action`, a `Block`, a `Prefab`, a `Tag`, an `Effect`, a `Screen`. The
compiler checks that an asset of that kind with that key exists, in the mod's data or a
dependency's.

## Amounts and unique values

Some values can't be copied: an `ItemStack`, a conserved amount (`pub amount Coins`),
a struct marked `unique` or holding one, and a list of stacks. A unique value is handed over (stored,
given, mailed, destroyed) exactly once, and code that would copy it, drop it or use it
after handing it over is an error. See [Components and data](components-and-data.md#things-that-cant-be-copied).

## Task

`start f()` runs a function that waits alongside the code that started it, and gives a
`Task`: kept in a `var` (`var rounds: Task? = none`) and stopped with `cancel()`. See
[Waits and tasks](waits-and-tasks.md).

## Conversions

A value becomes another type only where the language says so:

| From | To | Where |
|---|---|---|
| `int` | `float` | wherever a float is wanted |
| `T` | `T?` | wherever an optional is wanted |
| `Player` | `Entity` | wherever an entity is wanted: the body |
| `0` | any quantity | wherever a quantity is wanted |
| a number | `int` | `round`, `floor`, `ceil` |
| a quantity | `float` | dividing by a quantity of its kind |
