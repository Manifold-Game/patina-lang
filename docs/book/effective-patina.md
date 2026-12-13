# Effective Patina

This chapter collects the habits that make Patina code read well and behave the way you
expect. Each idiom comes with a pair of examples that both compile: the one to avoid,
then the one to write. Read it after the language chapters, or come back to it when a
script starts to feel awkward.

## Name things the way the compiler reads them

The compiler reads a name's first letter. Types start with a capital and values with a
small letter. It refuses the other way round (P0401 for a type, P0405 for a value), so a
name alone tells you which it is.

| Thing | Style | Example |
|---|---|---|
| Units, structs, enums, traits | `CamelCase` | `actor TreasureChest`, `enum Mood` |
| Vars, settings, functions, fields, locals | `snake_case` | `times_opened`, `fn hold(…)` |
| Enum cases | `snake_case` | `.calm`, `.too_poor(need: 3)` |
| Events | a fact, in the past tense | `event opened(by: string)` |
| Functions | a verb that makes the first argument obvious | `sell(3)`, `hold(for: 2s)` |

Avoid:

```patina fails=P0405
actor Gate {
    var TimesOpened = 0

    on start {
        TimesOpened += 1
    }
}
```

Write:

```patina
enum Mood { calm, angry }

actor Gate {
    let max_hold = 5s
    var mood = Mood.calm
    var held_for = 0s
    var times_opened = 0
    event opened(by: string)

    pub fn hold(for length: time) {
        held_for = min(length, max_hold)
    }

    pub fn open(who: string) {
        times_opened += 1
        emit opened(by: who)
    }

    on start {
        hold(for: 8s)
        open("ada")
    }
}
```

- A call passes its first argument bare and labels the rest. Name a function so its first
  argument is obvious: `open("ada")` reads as "open for Ada".
- The first argument may say its parameter's name when that reads better, as
  `hold(for: 8s)` does.
- A parameter whose name is a keyword takes a second name for the body to read. So
  `fn hold(for length: time)` is called `hold(for: 8s)`, and its body reads `length`.
- The quick fix for P0405 rewrites the name in snake case (`TimesOpened` becomes
  `times_opened`).

## Keep each run small

A run is one piece of work the host starts: a handler, a timer, a call into your mod
([Failure](failure.md#the-run-is-the-unit-of-work)). Nothing else runs between two lines
of a run, and the whole run happens inside one tick of the game. A run that loops for a
long time holds up that tick. A host may stop a run that goes on too long. The run then
faults, and is undone.

Avoid a loop that does all its work at once:

```patina warns=P0890
actor Kiln {
    var heat = 0

    on start {
        while heat < 100 {
            heat += 10
        }
    }
}
```

Write the work so each tick does a share of it:

```patina
actor Kiln {
    var heat = 0

    on tick {
        if heat < 100 {
            heat += 10
        }
    }
}
```

- A `while` whose turns never wait gives the warning P0890. Either pause inside it
  (`wait 1s`) or let a timer or `on tick` carry the work. A loop that only counts reads
  better as a `for` over a range.
- A backlog works the same way: take a fixed number of items each tick.

```patina
actor Mailroom {
    let per_tick = 3
    var queue: [int] = []
    var delivered = 0

    on start {
        for n in 1..7 {
            queue.add(n)
        }
    }

    on tick {
        for n in 1..per_tick {
            let letter = queue.first ?? break
            queue.remove(at: 0)
            delivered += 1
            print("tick {clock.now()}: letter {letter}")
        }
    }
}
```

Three ticks on the toy deliver three letters a tick, until the queue is empty:

```text
tick 1: letter 1
tick 1: letter 2
tick 1: letter 3
tick 2: letter 4
tick 2: letter 5
tick 2: letter 6
tick 3: letter 7
```

## Design for runs that are undone

A function that fails leaves no trace. Its changes to the mod's vars, and the events it
raised, are undone, even when the caller handles the failure. A run that faults is undone
whole. This is what makes Patina code safe to write check-first: nothing runs between
your check and your change.

It also means a failing function can't record that it was tried. Avoid:

```patina
enum Refusal { sold_out }

actor Shop {
    var stock = 1
    var tries = 0

    fn sell() -> int fails Refusal {
        tries += 1                         // undone when the sale fails
        if stock < 1 { fail .sold_out }
        stock -= 1
        return stock
    }

    on tick {
        let left = sell() ?? -1
        print("left {left}, tries {tries}")
    }
}
```

Three ticks on the toy print:

```text
left 0, tries 1
left -1, tries 1
left -1, tries 1
```

Count where the failure is handled instead:

```patina
enum Refusal { sold_out }

actor Shop {
    var stock = 1
    var tries = 0

    fn sell() -> int fails Refusal {
        if stock < 1 { fail .sold_out }
        stock -= 1
        return stock
    }

    on tick {
        tries += 1                         // counted where the failure is handled
        let left = sell() ?? -1
        print("left {left}, tries {tries}")
    }
}
```

```text
left 0, tries 1
left -1, tries 2
left -1, tries 3
```

- What the host has already answered is the host's to undo. On the toy, a `store.set`
  stays done when the function fails, and a `print` still shows.
- So check first, then change: `fail` before you call the host, not after.
- A function that can fail can't wait (P0807), so no other code ever sees it half done.

## Choose settings, vars, constants and data

Each kind of value has one home. Pick it by asking who changes the value, and when.

| Home | Written | Changes | Use it for |
|---|---|---|---|
| Setting | `let` in a unit | never by code; the host may tune it per copy | tuning: speeds, ranges, prices |
| Var | `var` in a unit | by its unit's code, while the game runs | state: health, stock, what was seen |
| Constant | `let` at the top of a file | never | one fixed value the whole mod shares |
| Data | a host's data files | when the files change | many records of one shape: items, quests |

Avoid a var that never changes:

```patina
actor Turret {
    var range = 20m          // never changes: a setting in disguise
    var shots = 0

    on tick {
        if range > 10m {
            shots += 1
        }
    }
}
```

Write it as a setting:

```patina
actor Turret {
    let range = 20m          // how far it sees
    var shots = 0

    on tick {
        if range > 10m {
            shots += 1
        }
    }
}
```

- A setting is read-only to code: an assignment to one is P0323. A comment at the end of
  its line is its tooltip in a host's inspector.
- A var is state. When the host swaps in a new build, a running copy keeps the value its
  var holds. A new starting value reaches only fresh copies
  ([Hot reload](tooling.md#hot-reload-with-watch)).
- Data files belong to the host: Manifold reads records from its mods' data folders, and
  the core's net test host has `table` kinds. The toy has none. See
  [Hosts](hosts.md).

## Announce with events, ask with calls

Call a function when you need its answer now, or when its change must be part of your
run and undone with it. Emit an event when you announce that something happened, and
other code may react.

Avoid a unit that calls everything that cares about it:

```patina
actor Bell {
    var rings = 0

    pub fn ring() {
        rings += 1
    }
}

actor Lamp {
    var lit = false

    pub fn light() {
        lit = true
    }
}

actor Door {
    needs bell: Bell
    needs lamp: Lamp
    var open = false

    pub fn open_up() {
        open = true
        bell.ring()
        lamp.light()
    }
}
```

Emit the fact, and let each listener say what it does:

```patina
actor Door {
    var open = false
    event opened

    pub fn open_up() {
        open = true
        emit opened
    }
}

actor Bell {
    needs door: Door
    var rings = 0

    on door.opened {
        rings += 1
    }
}

actor Lamp {
    needs door: Door
    var lit = false

    on door.opened {
        lit = true
    }
}
```

- The door no longer changes when a new listener is added.
- Handlers run after the emitting run ends, each as a run of its own. A run that fails
  drops its events with the rest of it, so nobody hears about a door that didn't open.
- An event reaches other mods only when it is a `pub event`.

## Say "maybe nothing" with an optional

A sentinel value such as `-1` or `""` is a promise only comments keep. An optional
(`T?`) is a promise the compiler keeps: you can't use one as if it were there (P0329).

Avoid:

```patina
actor Guard {
    var target = -1          // -1 means "no target"

    on tick {
        if target >= 0 {
            print("chasing {target}")
        }
    }
}
```

Write:

```patina
actor Guard {
    var target: int? = none

    on tick {
        if let t = target {
            print("chasing {t}")
        }
    }
}
```

- Read an optional with `if let`, `??`, `?.` or `match`. The right side of `??` may also
  be `return`, `continue`, `break` or `fail`.
- Use `T?` when there is nothing to explain. When the reasons differ, give the function a
  `fails` enum instead ([Failure](failure.md)).

## Put units on every measure

A quantity is a number with its unit: `6m/s`, `400m`, `2s`, `90deg`. Units carry through
arithmetic, so a distance over a speed is a time, and the compiler checks every step.

Avoid plain numbers whose units live in comments:

```patina
actor Runner {
    let speed = 6.0          // metres a second
    let lap = 400.0          // metres
    var laps = 0

    on start {
        let lap_time = lap / speed          // seconds, if every comment is right
        laps = floor(60.0 / lap_time)
    }
}
```

Write the units:

```patina
actor Runner {
    let speed = 6m/s
    let lap = 400m
    var laps = 0

    on start {
        let lap_time = lap / speed          // a time
        let per_minute = 1min / lap_time    // a float
        laps = floor(per_minute)
    }
}
```

Now a slip is an error at its line:

```patina fails=P0311
actor Runner {
    let speed = 6m/s
    let lap = 400m

    on start {
        let total = lap + speed
    }
}
```

- Units also make a host's tick rate irrelevant to your code: `wait 2s` is two seconds on
  every host.
- A quantity becomes a plain number by dividing by its unit: `round(t / 1s)`.

## Share contracts between mods as traits

When mods work together, agree on a trait, not on each other's units. A trait names what
every offerer promises. A mod that uses it depends on the trait's mod alone, and finds
every offerer at run time.

Avoid depending on another mod's concrete unit:

```patina mod=coins-direct id=coins
pub actor Coin {
    let value = 5

    pub fn points() -> int => value
}
```

```patina mod=board-direct deps=coins-direct
actor Board {
    needs coin: Coin
    var total = 0

    on tick {
        total = coin.points()
    }
}
```

Declare the contract in a small mod of its own:

```patina mod=scoring id=scoring
pub trait Scored {
    // How many points this thing is worth.
    fn points() -> int
}
```

```patina mod=coins id=coins deps=scoring
pub actor Coin: Scored {
    let value = 5

    fn points() -> int => value
}
```

```patina mod=board deps=scoring
actor Board {
    var total = 0

    on tick {
        total = 0
        for thing in world.all(Scored) {
            total += thing.points()
        }
    }
}
```

- The board now scores coins, gems and anything a later mod adds, without a new
  dependency.
- An offerer and a caller agree on the trait's shape: its functions' signatures and its
  events. A mod written in another language can offer it too.
- A trait's default function runs in the mod that declares the trait, so the contract's
  author decides what it does.

## Let `patina fmt` decide the layout

Patina has one style and no formatter settings. Run `patina fmt`, or format on save in
your editor ([Tooling](tooling.md#format-with-patina-fmt)), and stop deciding layout by
hand.

Before:

```patina
enum Sky { clear, rain(heavy: bool), thunderstorm }

actor   Weather{
  var sky=Sky.clear
    var wet=0


    on tick {
  match sky {
      .clear=>{ sky = .rain(heavy: false) }
      .rain(heavy) => {wet+=1}
      .thunderstorm => {}
  }
    }
}
```

After `patina fmt`:

```patina
enum Sky { clear, rain(heavy: bool), thunderstorm }

actor Weather {
    var sky = Sky.clear
    var wet = 0

    on tick {
        match sky {
            .clear        => { sky = .rain(heavy: false) }
            .rain(heavy)  => { wet += 1 }
            .thunderstorm => {}
        }
    }
}
```

What the formatter decides:

- Indentation: four spaces a level, and one level more for a line that continues the
  one before it.
- Spacing within a line: around operators, after commas and colons, inside braces.
- `match` arms: their arrows line up in runs. A much wider arm starts a new run. Once
  one arm needs braces, every arm gets them.
- Calls with three or more labelled arguments: they keep the form you wrote, on one
  line or one argument per line. Past 100 characters of code they go one per line, with
  a trailing comma.
- Blank lines: at most one in a row, and none directly inside brackets.
- Comments: a comment at the end of a line stays there, at its column.

What it leaves to you:

- Line breaks. It never joins two lines, so where you break a long expression is
  yours.
- Meaning. It parses its output again and compares the trees. If they differ, it
  leaves the file as it was and says so.
- A file that doesn't parse. It is left as it is, with its syntax error.

## In the reference

- [Lexical structure](../reference/lexical.md): names, keywords, quantities and units
- [Items](../reference/items.md): settings, vars, needs, traits and top-level constants
- [Events and handlers](../reference/events.md): when handlers run
- [Failure](../reference/failure.md): what a failure undoes, and faults
- [Types](../reference/types.md): quantities and optionals
- [Modules](../reference/modules.md): `pub`, dependencies and the public surface
- [Error codes](../reference/errors/README.md): P0311, P0323, P0329, P0401, P0405, P0807, P0890
  and the rest
- [Design decisions](../decisions.md): why each of these rules was chosen
