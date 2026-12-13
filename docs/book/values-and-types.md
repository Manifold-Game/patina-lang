# Values and types

Every value in Patina has a type, and the compiler knows it before the game runs. This
chapter covers the everyday types: numbers, quantities with units, `bool`, two kinds of
words, and values that might be missing. You also learn which conversions happen on
their own and which you write.

## Types are inferred, then enforced

You rarely write a type. A var, a setting or a local takes its type from its starting
value. `var lit = false` is a `bool`, and `let reach = 20m` is a `distance`. Once a
value has a type, it keeps it.

```patina fails=P0301
actor Lamp {
    var lit = false

    on start {
        lit = 1
    }
}
```

`lit` is a `bool`, and `1` is an `int`. No value quietly turns into another type, except
for the few [conversions](#conversions) the language lists. Write a type when the
starting value can't say it: `var best: int? = none`.

| Type | Holds | Written |
|---|---|---|
| `int` | whole numbers, 64-bit | `3`, `-1`, `3_600` |
| `float` | fractions, 64-bit | `0.5`, `-2.25` |
| `time`, `distance`, `angle`, `speed`, `acceleration`, `spin`, `rate` | quantities | `1.5s`, `20m`, `90deg`, `18m/s`, `9.8m/s/s`, `180deg/s`, `30/min` |
| `bool` | `true` or `false` | |
| `string` | words for code: keys, ids, log lines | `"gate-7"` |
| `text` | words for players | `"Welcome!"` |
| `T?` | a `T`, or `none` | `int?`, `time?` |

Lists, maps and ranges are in [Collections](collections.md). Structs and enums are in
[Structs and enums](structs-and-enums.md).

## Whole numbers and fractions

`int` holds whole numbers and `float` holds fractions. An `int` used where a `float` is
wanted becomes that float. A `float` never quietly becomes an `int`.

```patina
actor Coins {
    var coins = 7

    on start {
        let half = coins / 2        // a float: 3.5
        let whole = coins div 2     // an int: 3
        let left = coins % 2        // the remainder: 1
        print("{half} {whole} {left}")
        let share = coins * 1.5     // a float: 10.5
        coins = round(share)        // back to an int: 11
    }
}
```

The `print` line shows `3.5 3 1`.

- `/` always divides exactly, so `7 / 2` is `3.5`. Whole-number division is `div`.
  `//` starts a comment, so it can't be the operator.
- `div` and `%` round down, towards minus infinity. `-1 div 16` is `-1` and `-1 % 16`
  is `15`, so grid maths works at negative coordinates too.
- `round(x)`, `floor(x)` and `ceil(x)` make a float a whole number. `round` takes halves
  away from zero.
- There is no `++` or `--`. Write `count += 1`.

Putting the result of `/` into an `int` is an error (P0304). The compiler's quick fix
writes `div` instead:

```patina fails=P0304
actor Pot {
    var coins = 10

    on start {
        coins = coins / 2
    }
}
```

Integer arithmetic that overflows is a fault: it stops the run at that line. It doesn't wrap around.
This var starts near the largest `int`:

```patina
actor Tally {
    var big = 9_223_372_036_854_775_800

    on tick {
        big += 3
        print("still fits: {big}")
    }
}
```

On the toy, the third tick goes past the largest `int`:

```text
still fits: 9223372036854775803
still fits: 9223372036854775806
! fault in Tally.tick: scripts/tally.pta:5: `+` overflowed: the result doesn't fit in an int
```

Wrapping around would corrupt your game's state without a sign. Patina stops the run
instead, the same way in development and release builds and on every host. The
[Failure](failure.md) chapter says what a failed run undoes.

## Quantities carry their units

A number glued to a unit is a **quantity**. Its type is the unit's kind: `20m` is a
`distance`, `1.5s` a `time`.

```patina
actor Turret {
    let reach = 20m
    let reload = 1.5s
    let fire_rate = 30/min
    let swing = 90deg
    let bolt_speed = 18m/s

    on start {
        print("{reach} {reload} {fire_rate} {swing} {bolt_speed}")
        let flight = reach / bolt_speed     // a distance over a speed: a time
        let shots = fire_rate * 1min        // a rate times a time: a plain number
        print("{flight} {shots}")
    }
}
```

The toy prints:

```text
20.0 m 1.5 s 0.5/s 90° 18.0 m/s
1.111111 s 30.0
```

| Kind | Units |
|---|---|
| `time` | `ms`, `s`, `min`, `h`, `d` |
| `distance` | `m`, `cm` |
| `angle` | `deg`, `rad`, `turn` |
| `speed` | a distance over a time: `18m/s`, `5m/min` |
| `acceleration` | a speed over a time: `9.8m/s/s` |
| `spin` | an angle over a time: `180deg/s` |
| `rate` | a plain number over a time: `2/s`, `30/min` |

- The unit is glued to the number: `8min`, never `8 min`.
- A quantity is kept in its kind's base unit, so `1500ms == 1.5s` is true. That is why
  `30/min` prints as `0.5/s`.
- A bare `0` works for any kind, so `if heat > 0` reads as you'd expect. Any other plain
  number needs its unit.
- There is no percent unit. Write a fraction as a decimal (`0.05`). `%` is the
  remainder.

### Units carry through arithmetic

| You write | You get |
|---|---|
| a quantity times or over a plain number | the same kind: `8min / 2` is `4min` |
| a quantity over the same kind | a plain `float`: `30s / 10s` is `3.0` |
| a distance over a time | a `speed` |
| a speed times a time | a `distance` |
| an angle over a time | a `spin` |
| a plain number over a time | a `rate` |
| a rate times a time | a plain number |

To make a quantity plain, divide it by its unit: `round(t / 1s)` is the whole seconds
in `t`. `sin`, `cos` and `tan` take an angle, not a plain number.

### Why units are checked

A game is full of numbers that mean different things: seconds, metres, degrees. Mixing
them is a common bug, and it is hard to spot by reading. Patina catches it where you
write it:

```patina fails=P0311
actor Fuse {
    let reach = 20m
    let burn = 1.5s

    on start {
        let total = reach + burn
    }
}
```

```text
scripts/fuse.pta:6:29 P0311 `+` doesn't work on a distance and a time
  scripts/fuse.pta:6:27: the operator
```

A plain number where a quantity belongs is an error too. The compiler says which unit
to add:

```patina fails=P0324
actor Fuse {
    var burn = 3s

    on start {
        burn = 2
    }
}
```

```text
scripts/fuse.pta:5:16 P0324 `burn` must be a time, but `2` is a plain number.
  help: Only `0` works without a unit. Write `2s`.
  fix: Change to 2s
```

The `fix:` line is a quick fix an editor can apply for you.

Units also remove guesswork. `wait 2s` and `wait 2min` can't be confused, and nobody
has to remember whether an angle is in degrees or radians.

A host may add units of its own. The toy's `t` counts its ticks, and it is allowed only
in a timer's interval, `on every 4t`. Anywhere else a tick count is refused (P0902),
because how long a tick lasts is the host's choice. Write times in a time unit, such as
`s` or `min`, instead.

## Booleans

A `bool` is `true` or `false`. The operators are symbols: `!` (not), `&&` (and) and `||`
(or).

```patina
actor Gate {
    var open = false
    var guests = 3

    on start {
        open = guests > 0 && !open
        let word = if open { "open" } else { "shut" }
        print("The gate is {word}.")
    }
}
```

This prints `The gate is open.`

- A condition must be a `bool`. A number is never true or false on its own: write
  `if clicks > 0`, not `if clicks` (P0301).
- A `bool` never goes into text or a string with `{…}` (P0328). Choose the words with
  it, as `word` does in the example.

A `bool` stays out of text because players read text. `true` means nothing to a player,
and it can't be translated. The words you choose can.

## Words: `text` and `string`

Patina has two types of words, and they have different jobs.

- **`text`** is words for players. A host may show it in each player's own language.
- **`string`** is words for code: keys, ids, names in data, lines for a log. A string
  reads the same for everyone and is never translated.

A literal in quotes becomes whichever one its place wants:

```patina
actor Sign {
    let title: text = "Welcome"
    var code: string = "gate-7"
    var visits = 0

    on start {
        visits += 1
        let shown: text = "{title}, visitor {visits}"
        print("{shown} at {code}")
        print(code.uppercased)
    }
}
```

The toy prints:

```text
Welcome, visitor 1 at gate-7
GATE-7
```

- `{…}` puts a value in: a number, a quantity, a string, text or an enum case.
- `print` writes a line to the host's log, and takes a `string`. Where the line goes is
  the host's.
- A string has `length`, `trimmed`, `lowercased`, `uppercased`, `contains(s)`,
  `split(by:)` and more. The [reference](../reference/types.md#strings-and-text) lists
  them.
- On a host that translates text for each player, text can't go into a `string`
  (P0328). The toy translates nothing, so it allows it.

The split matters most on a host like Manifold. Its text is collected for translators,
and `{visits}` becomes a slot they keep in their sentence. Keys and ids are strings, so
a translation can never break them.

A float put into a string is written the same on every host. It is rounded to six
places, with at least one digit after the point: `3.5`, `2.0`, `0.333333`. A quantity
shows its number in its base unit, then the unit: `1.5min` shows as `90.0 s`. An angle
shows whole degrees (`90°`). In text, a host that translates may write values the
reader's way instead: Manifold writes a time as `1:30`.

## Values that might be missing

`T?` is a `T`, or `none`. Every type has one: `int?`, `string?`, `time?`. Some values
come as optionals on their own. A list's `first` is `none` when the list is empty, and
the toy's `store.get(key)` is `none` when nothing is kept under the key.

An optional can't be used as if it were there:

```patina fails=P0329
actor Roster {
    var names: [string] = []
    var longest = 0

    on start {
        longest = names.first.length
    }
}
```

```text
scripts/roster.pta:6:19 P0329 this might be none.
  help: Check it first with `if let`, or give a value for when it is missing with `??`.
```

You read an optional in one of four ways. Each says what happens when it is `none`.

| Write | Means |
|---|---|
| `v ?? fallback` | the value, or `fallback` when it is `none` |
| `if let x = v { … } else { … }` | run the first block with the value as `x`, else the second |
| `v?.member` | the member, or `none` when `v` is `none` |
| `match v { none => …, x => … }` | one arm for each |

```patina
actor Scoreboard {
    var best: int? = none
    var scores: [int] = []

    on tick {
        scores.add(clock.now() * 10)
        let newest = scores.last ?? 0
        if let old = best {
            if newest > old {
                best = newest
            }
        } else {
            print("First score: {newest}")
            best = newest
        }
        print("Best so far: {best ?? 0}")
    }
}
```

Three ticks on the toy print:

```text
First score: 10
Best so far: 10
Best so far: 20
Best so far: 30
```

- `??` may also be followed by `return`, `continue`, `break` or `fail`. So
  `let first = names.first ?? return` leaves the handler when the list is empty.
- `var best: int? = none` writes the type, since `none` alone doesn't say it.
- A plain value goes wherever its optional is wanted: `best = newest` puts an `int`
  into an `int?`.

`?.` reaches through an optional and gives an optional. What follows it in the chain is
read only when the value is there:

```patina
actor Roster {
    var names: [string] = []

    on start {
        names.add("ada")
        let size = names.first?.length ?? 0
        let loud = names.first?.uppercased ?? "nobody"
        match names.last {
            none => print("no names"),
            name => print("last is {name}, {size} letters, {loud}"),
        }
    }
}
```

This prints `last is ada, 3 letters, ADA`. Using `?.` on a value that is always there is
an error (P0327), with a fix that writes `.` instead.

Why not let any value be `none`, as Luau's `nil` or Python's `None` can be? A value that
might be missing is a different type, so the compiler finds every place that reads one.
You decide what happens there, once, instead of finding out from a crash in a playtest.

## Conversions

A value becomes another type only in these places:

| From | To | Where |
|---|---|---|
| `int` | `float` | wherever a float is wanted |
| `T` | `T?` | wherever an optional is wanted |
| `0` | any quantity | wherever a quantity is wanted |
| a `float` | `int` | `round(x)`, `floor(x)`, `ceil(x)`; a value past the largest int saturates |
| a quantity | `float` | dividing by a quantity of its kind: `t / 1s` |
| an optional | its value | `??`, `if let`, `?.` or `match` |

You write every other conversion yourself. The compiler's message names the fix when it
knows one:

```patina fails=P0301
actor Pot {
    var coins = 10
    let share = 0.5

    on start {
        coins = coins * share
    }
}
```

```text
scripts/pot.pta:6:17 P0301 `coins` must be an int, but this is a float
  help: a float never quietly becomes an int: make it a whole number with `round(x)`, `floor(x)` or `ceil(x)`, or divide whole numbers with `div`
  fix: Round it to a whole number
```

## In the reference

- [Types](../reference/types.md): numbers, quantities, strings and text, optionals,
  conversions
- [Lexical structure: literals and quantities](../reference/lexical.md#literals)
- [Expressions: arithmetic](../reference/expressions.md#arithmetic)
- [Statements: `if`](../reference/statements.md#if)
- [Error codes](../reference/errors/README.md): P0301, P0304, P0311, P0324, P0327,
  P0328, P0329, P0902
