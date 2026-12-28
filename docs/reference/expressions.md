# Expressions

## Precedence

From loosest to tightest. Operators of one level group left to right; comparisons don't
chain (`a < b < c` is an error).

| Level | Operators | |
|---|---|---|
| 1 | `x => …`, `(a, b) => …` | closures |
| 2 | `??` | or else |
| 3 | `\|\|` | or |
| 4 | `&&` | and |
| 5 | `==` `!=` `<` `<=` `>` `>=` `in` | compare, not chained |
| 6 | `..` `until` `down_to` `step` | ranges |
| 7 | `+` `-` | |
| 8 | `*` `/` `div` `%` | |
| 9 | `!` `-` (prefix), `try` | |
| 10 | `f(…)`, `.name`, `?.name`, `[i]` | calls, members, indexing |

A `??` after a `wait` or a `try` applies to what they give: `try f() ?? 0` is
`(try f()) ?? 0`. Write `wait (cooldown ?? 1s)` for the other meaning.

## Names

A bare name is, in this order: a local or parameter, a member of the unit (a setting, a
var, a function, a `needs` name, an event), a function or constant at the top of a file,
a type, or one of the host's globals (the toy's `clock`, `store` and `console`, from its
prelude's `host let` lines). The language gives these values:

| Name | Is |
|---|---|
| `self` | in a struct's or an extension's function, the whole value; in a unit, the unit, to pass on where a trait it offers is wanted |
| `none`, `true`, `false` | |

A host gives its kinds names their code reads without declaring them, its
**receivers**: Bevy's `script` code reads `entity`, the entity it runs on; Manifold's
block code reads `block` ([A host's words](host-words.md#kinds)).

## Arithmetic

- `+`, `-`, `*` add, take away and multiply; `/` always divides exactly, so `7 / 2` is
  `3.5`.
- `div` is whole-number division and `%` the remainder. Both round down, towards minus
  infinity: `-1 div 16` is `-1` and `-1 % 16` is `15`, so grid maths works at negative
  coordinates. (`//` is a comment.)
- `int` arithmetic past the largest or smallest `int` (`+`, `-`, `*`, `-x`, `div`) fails
  the run, as `div` by zero does, the same in every build and on every host.
- Units carry through as [Types](types.md#quantities) says.
- Strings don't add: put values into one with `{…}` (`"{first} {last}"`).

```patina
actor Grid {
    let cell = 16
    var column = 0
    var offset = 0

    on start {
        let x = -1
        column = x div cell     // -1
        offset = x % cell       // 15
        let half = 7 / 2        // 3.5
        if half > 3.0 { column += 1 }
    }
}
```

## Comparison and logic

`==` and `!=` compare values of one type (P0312): numbers and quantities by value,
strings by their characters, structs field by field, lists item by item (as many items,
each the same at its place), enum cases (without values) and a host's handles by
lasting id. `<`, `<=`, `>`, `>=` order numbers and quantities. `x in range` asks whether
a range holds `x`. `!`, `&&` and `||` take `bool`s, and `&&` and `||` stop as soon as the
answer is known. Values that can't be compared are P0903.

## Optionals

`a ?? b` is `a` when it is there, else `b`; `b` may be `return`, `continue`, `break` or
`fail …`. `a?.name` reads through an optional, giving `none` when it is missing: an
optional chain gives an optional, not wrapped again when the member is optional itself.
The members and calls after a `?.` go on in the chain, so `best?.points` reads `points`
only when there is a best; a chain in parentheses ends there. `x?.f()` of a function that
gives nothing does nothing when `x` is missing.

```patina
struct Score {
    points: int

    fn doubled() -> int => points * 2
}

actor Board {
    var best: Score? = none
    var shown = 0

    on start {
        shown = best?.points ?? 0
        let twice = best?.doubled() ?? 0
        if let b = best {
            shown += b.points + twice
        }
    }
}
```

## Calls

A call's first argument is bare and the rest are labelled with their parameters' names:
`turn(axis, to: 90deg, over: 0.4s)`. Any word can be a label (`for: 5s`). The first
argument may say its parameter's name when that reads better (`trace(within: 20m)`);
any other label on it is an error (P0314). Labelled arguments are given in order
(P0315, P0316). A parameter with a default may be left out; a default is a value
written out. A function that takes `..T` takes its arguments bare: `min(3, 8, 1)`.

A function of the unit is called bare (`flip()`); a `needs` name's, through it
(`hinge.toggle()`); a host type's, on the value (`clock.now()`); a struct's, on the
value (`score.doubled()`).

## Members and indexing

`v.name` reads a field, a var through a `needs` name, or a host member. `xs[i]` and
`m[k]` give an item or `none`; `m[k, or: d]` gives `d` for a missing key. An index is
one bare value (P0918).

## Building values

- **Lists and maps:** `[1, 2, 3]`, `["a": 1]`; `[]` and `[:]` where the type is known.
- **Structs:** `Listing(seller: "ada", price: 5)`, every field labelled (P0430); a local
  named like the field is written once: `Listing(seller, price)`.
- **Enum cases:** `.case`, `.case(value, label: value)`, or `Enum.case(…)` where the
  type isn't known (P0209).
- **Ranges:** `1..20`, `0 until n`, `3 down_to 1`, `0..100 step 10`.

## `if` and `match` as values

An `if` with an `else`, or a `match`, is a value: each branch gives its last expression,
and the branches give one type (P0322).

```patina
enum Size { small, large }

actor Crate {
    let size = Size.small
    var weight = 0

    on start {
        let base = if size == .large { 20 } else { 5 }
        weight = match size {
            .small => base
            .large => base * 2
        }
    }
}
```

## Closures

`x => expression` (or `(a, b) => expression`) is a closure, a small function written in
place, whose parameter types come from where it is used. A closure computes a value and
nothing else: it can't wait, change anything outside itself or ask `random` (P0822),
though it may call functions. It may be kept in a `let`; it can't be passed to a function of the mod,
returned or kept in a `var` (P0914). The list functions take closures:

```patina
actor Scores {
    var best = 0

    on start {
        let points = [12, 40, 7, 25]
        let big = points.filter(p => p > 10)
        let top = points.max_by(p => p) ?? 0
        let doubled = points.map(p => p * 2)
        let over = p => p > 30
        if big.any(over) { best = top + doubled.count }
    }
}
```

## Randomness

`random(in: a..b)` gives a whole number (both ends in) or a quantity in a range, and
`random(from: list)` an item. Where the numbers come from is the host's: a host that
replays or predicts seeds them so every machine draws the same. A data-only host names
its seeded draw in its `host.json` (`guest.random`); on one that names none, a call of
`random` is refused at the call (P0982). Code that computes only (a closure, a struct's
function) can't draw.

## Expressions that can't be used as values

A `wait` stands on a line of its own: as a statement, or as the value of a `let`, an
assignment or a `return`; never inside another expression (P0811,
[Waits and tasks](waits-and-tasks.md#where-a-wait-may-stand)).
