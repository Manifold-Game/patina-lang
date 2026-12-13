# Structs and enums

Structs and enums are the two kinds of data type you declare yourself. You will be able
to declare and build them, and take an enum apart with `match`. You will also know when
to choose a struct, an enum or a map.

## Structs group named fields

A **struct** is plain data: a set of named fields, each with a type. It is attached to
nothing and has no state or handlers of its own, unlike a unit such as the toy's `actor`.

```patina
struct Pos { x: int, y: int }

struct Listing {
    seller: string
    price: int
    fee: float = 0.05
}

actor Market {
    var sold = 0

    on start {
        let corner = Pos(x: 0, y: 0)
        let seller = "ada"
        let rope = Listing(seller, price: 40)
        let lamp = Listing(seller: "bo", price: 12, fee: 0.1)
        sold = rope.price + lamp.price + corner.x
    }
}
```

- A comma or the end of a line separates fields, so a short struct fits on one line.
- You build a struct by naming it like a function and labelling every field:
  `Pos(x: 0, y: 0)`.
- A local with the field's name is written once: `Listing(seller, price: 40)` takes
  `seller` from the local `seller`.
- A field with a default may be left out. `fee` is `0.05` unless you give it.
- You read a field with a dot: `rope.price`.

### Every field is labelled

Calls in Patina label every argument after the first. Building a struct labels the first
too. Two fields of one type, such as `x` and `y`, would otherwise swap places with no
error.

```patina fails=P0430
struct Reward {
    coins: int
    gems: int = 0
}

actor Chest {
    var paid = 0

    on start {
        let r = Reward(5)
        paid += r.coins
    }
}
```

The fix is `Reward(coins: 5)`.

### Defaults are written out

A field's default is a value written out, such as a number with its unit, a string, a
bool, `none`, an enum case or `[]`. In this compiler it can't be worked out from other
values, even `1 + 2` (P0409): the compiler knows it before any code runs. A struct whose fields all have defaults is built
with nothing: `Settings()`.

### A field's type is its values' type

A field holds values of one type: `int`, `float`, a quantity such as `distance`, a
list, another struct. A range is not a field's type. Only a unit's setting takes a range
as its type, to bound what a host may tune it to ([Units and state](units-and-state.md)).
A field written with one is an error at the field (P0933). The same goes for an enum
case's values.

```patina fails=P0933
struct Band {
    level: 1..10
}
```

The fix is the type the values have, `level: int`. To keep a level from 1 to 10, keep
it in bounds where you build the struct: `Band(level: min(max(n, 1), 10))`.

## Structs are values

A struct behaves like a number: assigning it copies it, and `==` compares it field by
field.

```patina
struct Score {
    points: int
    best: int = 0
}

actor Board {
    var games = 0

    on start {
        let mine = Score(points: 7)
        let yours = mine
        if yours == mine {
            games += 1
        }
    }
}
```

`yours` is a copy. Nothing done to one can reach the other. Some fields can't be
compared, such as a map or an optional. A struct with one of them doesn't compare as a
whole, and the error names the field (P0903).

### A changed struct is a new value

You don't assign to one field of a struct. Build a new value with the field changed, and
assign it whole.

```patina fails=P0310
struct Prize {
    coins: int
}

actor Chest {
    on start {
        var prize = Prize(coins: 1)
        prize.coins = 10
        print("You found {prize.coins} coins.")
    }
}
```

The fix is `prize = Prize(coins: 10)`. For a struct with many fields, give it a function
that returns the changed copy ([Functions on a struct](#functions-on-a-struct)).

### Keeping a struct in a var

In this compiler a var's starting value is written out, and a struct is built in code
(P0409). So a struct var starts as `none`, with its type written, and code fills it. A list or a map of structs
starts empty.

```patina
struct Pos { x: int, y: int }

actor Walker {
    var here: Pos? = none
    var trail: [Pos] = []

    on tick {
        let now = here ?? Pos(x: 0, y: 0)
        trail.add(now)
        here = Pos(x: now.x + 1, y: now.y)
    }
}
```

A struct is kept as part of whatever holds it: the var, the list, the map. It can't hold
itself, not even as an optional or in a list, and not through another struct (P0201). It
is stored as its fields' values one after another, so it would never end.

## Functions on a struct

A struct may declare functions. They read its fields by their bare names, and the whole
value as `self`. They compute and return a value: they change nothing, not even the
struct.

```patina
struct Score {
    points: int
    best: int = 0

    fn beaten() -> bool => points > best
    fn plus(n: int) -> Score => Score(points: points + n, best)
}

actor Board {
    var last: Score? = none

    on start {
        let s = Score(points: 3).plus(4)
        last = s
        if s.beaten() {
            print("New best: {s.points}")
        }
    }
}
```

`plus` returns a new `Score`, which is how a struct "changes". A struct can also offer a
value trait, `struct Square: Shape { … }`, so one function can take many kinds of struct
([Traits](traits.md)).

## Enums are one of a fixed set of cases

An **enum** is a type whose value is one of the cases you list. Case names are
lowercase.

```patina
enum Phase { waiting, in_play, done }

actor Round {
    var phase = Phase.waiting

    on tick {
        if phase == .waiting {
            phase = .in_play
        }
        print("Phase: {phase}")
    }
}
```

- `Phase.waiting` names the enum. Where the type is already known, `.waiting` is enough:
  `phase` is a `Phase`, so `phase == .waiting` and `phase = .in_play` need no more.
- Cases without values compare with `==`.
- A case in text shows as people read it: this prints `Phase: In play`.

## Cases can carry values

A case may carry named values. Different cases carry different values, so one enum can
describe several shapes of data.

```patina
enum Reward {
    coins(count: int)
    gem(colour: string, count: int = 1)
    nothing
}

actor Chest {
    var coins = 0
    var gems = 0

    on start {
        let rewards = [Reward.coins(5), .gem("red"), .gem("blue", count: 3), .nothing]
        for r in rewards {
            match r {
                .coins(n) => { coins += n }
                .gem(_, count) => { gems += count }
                .nothing => {}
            }
        }
    }
}
```

- You build a case like a call: the first value bare, the rest labelled.
- A value with a default may be left out: `.gem("red")` has `count` 1.
- You read the values with `match` ([Match picks the arm that fits](#match-picks-the-arm-that-fits)).
  There is no `r.count`, since not every case has one.

A case with values doesn't compare with `==`, and doesn't go into text (P0903, P0328).
Cases without values still compare beside it: `r == .nothing` works.

A var may hold an enum whose cases carry values. It starts at a case written out, with
its values: `var phase: Phase = .running(1)`. In this compiler, the cases of a var's enum
may carry numbers, quantities and bools. An enum with a `string` in a case can't be a var
yet (P0407), so `Reward` can't. Keep such a value in a local, or keep its parts in vars
of their own.

## Match picks the arm that fits

`match` tries each arm in order and runs the first whose pattern fits.

```patina
enum Hit {
    miss
    body(damage: int)
    head(damage: int, crit: bool)
}

actor Target {
    var health = 100

    fn take(hit: Hit) {
        match hit {
            .miss => print("Missed.")
            .head(dmg, crit) where crit => { health -= dmg * 3 }
            .head(dmg, _) => { health -= dmg * 2 }
            .body(damage: dmg) => { health -= dmg }
        }
    }

    on start {
        take(.head(10, crit: true))
        take(.body(4))
    }
}
```

| Pattern | Fits |
|---|---|
| `.miss`, `Hit.miss` | that case |
| `.head(dmg, crit)` | that case, naming its values in order |
| `.body(damage: dmg)` | that case, picking a value by its label |
| `_` | any one of a case's values, unnamed |
| `… where condition` | the pattern, when the condition holds too |
| `3`, `true`, `"red"` | that literal |
| `none` | a missing optional |
| `name` | anything, named in the arm |
| `else` | anything no arm before it fits |

An arm is `pattern => expression`, or `pattern => { statements }` for more than one line.

## Every case is covered

A `match` must cover every case the value can be. Leave one out and the code doesn't
build.

```patina fails=P0712
enum Phase { waiting, playing, done }

actor Round {
    var phase = Phase.waiting

    on tick {
        match phase {
            .waiting => { phase = .playing }
            .playing => { phase = .done }
        }
    }
}
```

The fix adds `.done => {}`, or `else => {}` for "every other case does nothing". An
editor offers a quick fix that writes the missing arms.

This makes a match safer than a chain of `if`s. When you add a case to an enum, every
match that doesn't handle it stops building. The errors list the places to update. A
match on a number or a string, which has no fixed set of cases, needs `else`.

A match on another mod's enum always needs `else` (P0715). That mod may add a case in its
next version, and your mod keeps building when it does ([Mods](mods.md)).

### Match gives a value

A `match` can stand where a value is wanted. Each arm gives one value, all of one type.

```patina
enum Size { small, large }

actor Crate {
    let size = Size.small
    var weight = 0

    on start {
        weight = match size {
            .small => 5
            .large => 20
        }
    }
}
```

The same works on optionals. A `none` arm covers the missing value, and a name arm
takes the rest: `match best { none => 0, b => b }`.

## Choosing a struct, an enum or a map

| You have | Use |
|---|---|
| several values that always go together | a struct |
| one of a few named states | an enum |
| one of a few states, each with its own data | an enum whose cases carry values |
| a reason a function can fail | an enum, in `fails` ([Failure](failure.md)) |
| a value that may be missing | an optional, `T?` |
| entries whose keys come from the game, such as player names | a map ([Collections](collections.md)) |
| state that changes and runs handlers | a unit ([Units and state](units-and-state.md)) |

A struct is a shape you know when you write the code; a map's keys arrive while the game
runs. Two bools that can't both be true are usually one enum. A `phase` with three cases
reads better than `started` and `finished`, and it can't be in a state that makes no sense.

Hosts add their own uses. A host may mark a struct so it can't be copied: the toy's
`sole struct`, Manifold's `unique struct`. Use it for items that must exist exactly once
([Unique values](unique-values.md)). Manifold also reads its data files as records of a
struct ([Hosts](hosts.md), [Manifold's docs](https://docs.manifold.quest/)).

## In the reference

- [Items: structs](../reference/items.md#structs) and [enums](../reference/items.md#enums)
- [Types: structs, enums and traits](../reference/types.md#structs-enums-and-traits)
- [Statements: match](../reference/statements.md#match)
- [Expressions: building values](../reference/expressions.md#building-values) and [`if` and `match` as values](../reference/expressions.md#if-and-match-as-values)
- [Items: extending a type](../reference/items.md#extending-a-type)
- [Error codes](../reference/errors/README.md): P0201, P0310, P0328, P0407, P0409, P0430, P0712, P0715, P0903
