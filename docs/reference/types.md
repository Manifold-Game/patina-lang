# Types

Every value has a type, known when the code is written. A local, a setting or a var
takes its type from its starting value (`let reach = 20m` is a `distance`), or from a type
written after its name (`var best: int? = none`). Once known, a type is enforced: no
value turns into another type unless a rule below says so.

| Type | Values | Written |
|---|---|---|
| `int` | whole numbers, 64-bit | `3`, `-1`, `3_600` |
| `float` | numbers, 64-bit | `0.5`, `-2.25` |
| `bool` | `true`, `false` | |
| `time`, `angle`, `distance`, `speed`, `acceleration`, `spin`, `rate` | quantities | `2s`, `90deg`, `20m`, `18m/s`, `9.8m/s/s`, `180deg/s`, `2/s` |
| `string` | internal words, never translated | `"key"` |
| `text` | words for readers | `"Hello"` |
| `T?` | a `T` or `none` | |
| `[T]` | a list | `[1, 2, 3]` |
| `[K: V]` | a map | `[1: "a"]`, `[:]` |
| `Task` | a call running alongside | `start f()` |
| structs, enums, traits | declared by a mod ([Items](items.md)) | |
| the host's types | declared in its prelude (`host type`) | the toy's `Clock`, `Store` |

A host's types, functions and events are declared in its **prelude**, a `.pta` file of
`host type`, `host fn` and `host let` lines that the host ships
([A host's words](host-words.md#the-prelude)). The toy's is
[`hosts/toy/toy.pta`](../../hosts/toy/toy.pta).

A mod's own type may take the name of one of the host's, a handle type (the toy's
`Spot`) included: in the mod's code the name is the mod's, so a name the host gains later
never breaks it, and the host's is written with the host's qualifier (`toy.Spot`). Only
the language's own types can't be taken (P0404).

## Numbers

An `int` used where a `float` is wanted becomes that float. A float never quietly
becomes an int: `round(x)`, `floor(x)` and `ceil(x)` make a whole number of a plain
float (`round` takes halves away from zero), and a value past the largest int saturates.
`int` arithmetic that overflows fails the run ([Expressions](expressions.md#arithmetic)).

```patina
actor Splitter {
    let share = 0.25
    var pot = 10
    var each = 0

    on start {
        let part = pot * share       // a float: 2.5
        each = round(part)           // an int: 3
        pot = pot div 4              // whole-number division: 2
        let longest = max(2s, 500ms, 1min)
        print("{min(3, 8, 1)} and {round(longest / 1s)}s")
    }
}
```

`min(a, b, …)` and `max(a, b, …)` take two or more numbers, or quantities of one kind:
`min(3, 8, 1)` is `1`, and `max(wait_for, 1s)` a time.

## Quantities

A quantity is a number with a unit ([Lexical structure](lexical.md#quantities)). Units
carry through arithmetic:

- a quantity times or over a plain number keeps its unit (`8min / 2` is `4min`);
- a quantity over the same kind is a plain `float` (`30s / 10s` is `3.0`);
- a distance over a time is a `speed`, and a speed for a time is a `distance`;
- a speed over a time is an `acceleration`, and an acceleration for a time is a `speed`;
- an angle over a time is a `spin` (`180deg/s`), a spin for a time is an `angle`, and an
  angle over a spin is a `time`;
- a number over a time is a `rate` (`2/s`), a number over a rate is a `time`, and a rate
  times a time is a plain number;
- a quantity times its own kind is that kind squared (`dx * dx`, a squared distance):
  squared quantities of one kind add, compare and scale as their kind does, and `sqrt`
  of one is its kind. No type is written for a squared quantity: a local holds it;
- adding or comparing two quantities needs the same kind, and a plain number is not a
  quantity, except `0`.

A quantity becomes plain by dividing by its unit: `round(t / 1s)` is the whole seconds
in `t`.

| Function | Takes | Gives |
|---|---|---|
| `sin(a)`, `cos(a)`, `tan(a)` | an angle | a `float` |
| `asin(x)`, `acos(x)`, `atan(x)` | a `float` | an angle |
| `atan2(y, x)` | two values of one unit, or two `float`s | the angle of the point (x, y) from the x axis, -180° to 180° |
| `sqrt(x)` | a `float`, or a squared quantity | a `float`, or the quantity's kind |
| `exp(x)`, `ln(x)` | a `float` | a `float` |
| `pow(x, y)` | two `float`s | `x` to the `y` |

`sin` takes an angle, not a plain number (`sin(x * 1rad)` reads a number as radians). A
whole number is taken as a float (`sqrt(n)`). Any other quantity is made plain first, by
dividing by its unit (`exp(t / 1s)`). Each function gives the same bits on every
machine, so a host may replay or predict code that uses them.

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

```patina
actor Compass {
    var heading = 0deg
    var reach = 0m

    on start {
        let dx = 3m
        let dz = 4m
        heading = atan2(dz, dx)               // an angle
        reach = sqrt(dx * dx + dz * dz)       // a distance: 5m
    }
}
```

## Strings and text

`string` is internal: keys, ids, names in data, lines for a log. `text` is for readers,
and a host may show it in each reader's own language. A literal is `text` or `string` by
where it goes.

- **Text never goes into a `string`** (P0328): a string's words are the same for every
  reader. A `string` in text is shown as written.
- **`{…}` puts a value in:** an `int`, a `float`, a quantity, a `string`, `text`, an
  enum case (by its name), an `angle` (in whole degrees, `90°`), a moment and a time of
  day, and a host's own values where its profile says so. A `bool` never goes in
  (P0328): choose the words with it (`if open { "open" } else { "shut" }`). A trait
  value goes in a `string`, as its struct's name.
- **A float is written the same on every host:** rounded to six places, with the
  zeros after its last other digit left off but one digit after the point always
  (`3.5`, `2.0`, `0.333333`); from 10^12 up, one digit before the point and the power
  of ten (`1.5e12`); `NaN`, `inf` and `-inf`. A quantity is its number in its own unit
  and the unit: `90.0 s`, `3.0 m`, `5.0 m/s`, `0.5/s`, a spin as `180.0°/s`. A host
  that shows text in each reader's own language writes the values in text for its
  reader instead.
- **`print("…")`** writes a line for the host's log. It takes one `string`, its values
  put in as a string writes them; a `text` value shows as it stands. Where the line
  goes is the host's (`guest.print` in `host.json`; the toy shows it).

A `string` has `length`, `trimmed`, `lowercased` and `uppercased` (ASCII letters only),
`starts_with(s)`, `ends_with(s)`, `contains(s)`, `after(prefix)` and `before(suffix)`
(each `none` when it doesn't apply), `first(n)` and `last(n)` (clamped to the string),
and `split(by:)`, a list. Lengths count Unicode scalar values. `s[i]` is the character
at place `i`, counted from 0 in those same characters, as a one-character `string?`:
`"Zoë"[2]` is `"ë"`, and a place outside the string gives `none`. A string isn't
sliced by place: `first(n)` and `last(n)` take characters from either end.

```patina
actor Nameplate {
    let label: string = "  Tower-7  "
    var code: string = ""

    on start {
        let clean = label.trimmed.lowercased
        code = clean.after("tower-") ?? clean
        let initial = clean[0] ?? "?"
        print("Tower {code} has {clean.length} letters, from {initial}.")
    }
}
```

## Optionals

`T?` is a `T` or `none`, and every type has one: `int?`, `time?`, `[string]?`. A value
is accepted where its optional is wanted. An optional is read only through a way that
says what happens when it is `none`:

- `if let x = v { … } else { … }` runs the first block with the value;
- `v ?? fallback` gives the value or the fallback, which may also be `return`,
  `continue`, `break` or `fail …`;
- `v?.member` and `v?.f()` reach through it, giving `none` when it is missing (a call
  that gives nothing does nothing); what follows in the chain is read only when it is
  there, and a member that is optional itself isn't wrapped again;
- `match v { none => …, x => … }`.

Using an optional as if it were there is an error that says why it might be missing
(P0329).

```patina
actor Lookout {
    var sightings: [int] = []
    var last: int? = none

    on tick {
        let first = sightings.first ?? return
        last = first
        if let seen = last {
            print("first sighting at {seen}")
        }
    }
}
```

## Lists

`[T]` is a list of `T`s, written `[5, 8, 12]`. An empty list is the one place its type
must be written: `var queue: [string] = []`. A list is a value: copying one copies it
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
first two. A `sort_by` key is a number, a quantity or a string; a `bool` or an enum key
is refused. Two lists are `==` when they have as many items and each is `==` to the
other's at its place, so a list compares when its items do (P0903).

A list is kept in a `var`, across a `wait` and handed to a task; a kept list holds at
most 65,536 items.

```patina
actor Queue {
    var waiting: [string] = []
    var served = 0

    on tick {
        if !waiting.contains("ada") {
            waiting.add("ada")
        }
        let next = waiting.remove(at: 0) ?? return
        print("Your turn, {next}.")
        served += 1
    }
}
```

## Maps

`[K: V]` maps keys to values, written out with its entries (`[1: "a", 2: "b"]`), or `[:]`
empty with its type (`var scores: [string: int] = [:]`). A var's map starts empty
(P0920): code fills it. A map keeps the order its keys
were added in, so loops, saves and replays match. Keys are `int`s, `string`s, enum cases
and a host's handles; struct, `float`, `text` and `bool` keys are refused (P0920). A map
that keeps [unique or conserved values](unique.md) has `int` keys, since each entry is
kept under its number (P0920).

| | |
|---|---|
| `m[k]` | the value, or `none` |
| `m[k, or: d]` | the value, or `d`; also a place: `m[k, or: 0] += 1` |
| `m[k] = v` | add or replace; a replaced key keeps its place |
| `m.remove(k)` | take the value out: the value, or `none` |
| `m.contains(k)`, `m.count`, `m.keys`, `m.values` | |

`for k, v in m` loops over both. A map is a value like a list: kept in a local, passed,
in a struct's field or another map's value, and across a `wait`. `==` on a map, or on a
struct holding one, is refused.

A run whose maps, lists or text grow past the memory a run may have fails at the line
it was on, and its words say so.

```patina
actor Tally {
    var hits: [string: int] = [:]

    on tick {
        hits["ada", or: 0] += 1
        for who, count in hits {
            if count >= 3 {
                print("{who} has been counted {count} times.")
            }
        }
    }
}
```

## Ranges

`a..b` counts from `a` to `b` with both ends in; `a until b` leaves `b` out;
`a down_to b` counts down; `step` skips. An editor's hover on a range says whether its
end is included, and `0..xs.count`, which counts one past a list's last place, is a
warning whose fix writes `0 until xs.count` (P0922). A range is used by `for` and by `in`
(`if wave in 15..20`). A setting's range type (`let density: 0.0..0.2 = 0.02`) bounds the
values a host may tune it to ([Items](items.md#settings-let)). A range is no other
declaration's type: a var, a parameter, a result, a struct's field, a case's value or an
event's value is of the type its values have, and a range written there is refused
where it is written (P0933).

```patina
actor Waves {
    var wave = 1
    var spawned = 0

    on tick {
        if wave in 15..20 {
            print("Boss waves!")
        }
        for n in 1..wave {
            spawned += n
        }
        for n in 10 down_to 1 step 3 {
            spawned += n
        }
        wave += 1
    }
}
```

## Structs, enums and traits

A **struct** is plain data with named fields; an **enum** is one of a fixed set of
cases, which may carry values; a **trait** is a set of functions that structs and units
offer. All three are declared in [Items](items.md).

- A struct is a value: copied when assigned, compared field by field with `==`, kept as
  part of whatever holds it. A struct can't hold itself. A struct with a field `==`
  doesn't compare (an `int?`, a map) is refused, and the error names the field (P0903).
- An enum case is written `.case` where its type is known, and `Enum.case` where it
  isn't. A case's values are given like a call's arguments: `.too_poor(need: 5)`. Cases
  without values compare with `==`, also in an enum whose other cases carry values
  (`reason == .gone`); two values of such an enum, or a case with its values, don't
  (P0903): take them apart with `match`.
- A var may hold an enum whose cases carry values. It starts at the case written out,
  with its values when it carries some (`var phase: Phase = .running(3)`), or at its
  first case when none is written and that case carries nothing (P0434).
- A parameter whose type is a `value trait` takes any struct offering it
  ([generic functions](items.md#generic-functions)). A trait value is its struct's name
  in a `string` (`"{shape}"` is `"Square"`). One whose type is any other trait holds a
  thing found in the world that offers it ([Traits](items.md#traits)).

```patina
enum Phase { waiting, playing, done }

struct Score {
    points: int
    best: int = 0
}

actor Match {
    var phase = Phase.waiting
    var last: Score? = none

    on tick {
        if phase == .waiting {
            phase = .playing
        }
        let before = last ?? Score(points: 0)
        let now = Score(points: before.points + 1, best: before.best)
        last = now
        print("Phase {phase}: {now.points} points.")
    }
}
```

## A host's handles

A host that runs a unit's code on things (entities, nodes, objects) declares a
**handle** type for them in its profile (`types.handles`): Manifold's `Entity`, Bevy's
`Entity`. A handle is a reference to the thing by its lasting id: `==` compares ids, a
handle kept in a var reads `none` once the thing is gone, and a handle is carried to the
host as a 64-bit number. A host may also declare a **narrowed** handle, a kind of
carrier a `match` or an `if let` can find (Manifold's `Player`, whose body is an
`Entity`). The toy runs singletons and has no handles. See
[A host's words](host-words.md#handles-and-host-types).

## Task

`start f()` runs a function that waits alongside the code that started it, and gives a
`Task`: kept in a `var` (`var job: Task? = none`) and stopped with `cancel()`. See
[Waits and tasks](waits-and-tasks.md).

## Conversions

A value becomes another type only where the language says so:

| From | To | Where |
|---|---|---|
| `int` | `float` | wherever a float is wanted |
| `T` | `T?` | wherever an optional is wanted |
| a narrowed handle | its carrier | wherever the carrier is wanted |
| `0` | any quantity | wherever a quantity is wanted |
| a number | `int` | `round`, `floor`, `ceil` |
| a quantity | `float` | dividing by a quantity of its kind |
