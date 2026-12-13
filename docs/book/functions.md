# Functions

Functions hold the code your units run and the sums your data needs. This chapter
shows you how to declare and call them and how to give a value back. It also covers
closures, generic functions, `extend`, top-level functions, and who may call each one.

## Declaring and calling a function

A **function** is a named piece of code. In a unit it is a member, like a var, and the
unit's own code calls it by its bare name.

```patina
actor Turret {
    var shots = 0

    fn fire(at: string) {
        shots += 1
        print("Fired at {at}.")
    }

    on start {
        fire("the gate")
        fire("the wall")
    }
}
```

- `fn fire(at: string)` declares the function. Each parameter is `name: Type`.
- `fire("the gate")` calls it by its bare name. Writing `self.fire(…)` is an error
  (P0204): `self` only hands the whole unit to something.
- A unit's function reads and changes its unit's vars. Here `fire` counts `shots`.

## Labels name every argument after the first

A call gives its first argument bare and labels the rest with their parameters' names.
Patina names functions so the first argument is clear from the name. Every other value
says what it is at the call.

```patina
actor Cannon {
    var shots = 0

    fn fire(at: string, power: int = 3, times: int = 1) -> int {
        shots += times
        print("fired at {at}, power {power}, {times} times")
        return power * times
    }

    fn go() -> int {
        let a = fire("the tower")
        let b = fire("the gate", times: 2)
        let c = fire(at: "the wall", power: 5)
        return a + b + c
    }
}
```

Running it on the toy (`patina run <folder> Cannon.go`) prints:

```text
fired at the tower, power 3, 1 times
fired at the gate, power 3, 2 times
fired at the wall, power 5, 1 times
= 14
```

- `power: int = 3` gives the parameter a **default**. A call may leave it out. A
  default is a value written out, such as `3`, `"north"` or `2s`.
- A labelled argument binds by its label, so `times: 2` skips `power`. Labelled
  arguments still come in the parameters' order.
- The first argument may say its own parameter's name when that reads better:
  `fire(at: "the wall")`. Any other label on it is an error (P0314).
- Any word can be a label, `for` and `in` included.

A call that leaves a label out doesn't build:

```patina fails=P0315
actor Shop {
    var stock = 10

    fn sell(count: int, buyer: string) {
        stock -= count
    }

    on start {
        sell(1, "Ada")
    }
}
```

The compiler says `P0315` and offers to add `buyer:`. Labels stop two values of one
type from swapping without a word. For the same reason a struct labels every field when
you build it ([Structs and enums](structs-and-enums.md)).

### Keyword labels and lists of values

A parameter whose label is a keyword takes a second name, the one its body reads. A
parameter written `..T` takes any number of values, given bare.

```patina
actor Timer {
    var longest = 0s

    fn hold(for length: time) -> time => length * 2

    fn most(values: ..int) -> int {
        var best = 0
        for v in values {
            best = max(best, v)
        }
        return best
    }

    on start {
        longest = hold(for: 2s)
        print("{most(3, 9, 4)}")
    }
}
```

- Callers write `hold(for: 2s)`. The body reads `length`, since `for` starts a loop.
- `most(3, 9, 4)` hands the body a list, `values`, of three `int`s.

A name is one function. Patina has no overloading, so a second `fn fire` in one unit is
an error (P0402). To give a function a new form, add a parameter with a default.

## Giving a value back

`-> Type` after the parameters says what a function gives back. Each way out of its
body is a `return` with a value of that type.

```patina
actor Shop {
    var takings = 0

    fn price(level: int) -> int {
        if level > 3 {
            return 50
        }
        return 10 + level * 10
    }

    fn doubled(n: int) -> int => n * 2

    on start {
        takings += doubled(price(2))
    }
}
```

- `=> expression` is a one-line body. Its value is the result: `doubled` gives `n * 2`.
- A function with no `->` gives nothing. A call to it is a statement of its own.
- `->` points at a type and `=>` points at a value, read "gives". The two arrows keep
  these meanings everywhere: `=>` also gives a closure's value and a `match` arm's.

The compiler checks every path. Leave the last `return` out of `price` and the function
doesn't build:

```patina fails=P0319
actor Shop {
    fn price(level: int) -> int {
        if level > 3 {
            return 50
        }
    }
}
```

A function that can fail says so with `fails`, and its callers must handle that. The
[Failure](failure.md) chapter covers it. A function that waits makes its caller wait,
which [Waits and tasks](waits-and-tasks.md) covers.

## Closures

A **closure** is a small function written in place: `hp => hp > 80`. The list
functions take one, to say which items to keep, sort by or change.

```patina
fn is_boss(hp: int) -> bool => hp > 100

actor Arena {
    var bosses = 0

    on start {
        let health = [40, 250, 90, 120]
        let wounded = health.map(hp => hp - 10)
        let strong = hp => hp > 80
        bosses = health.filter(is_boss).count
        if wounded.any(strong) {
            print("{bosses} bosses, and some foes are strong")
        }
    }
}
```

- The parameter's type comes from where the closure is used. Here `hp` is an `int`,
  because `health` is a list of `int`s.
- Two parameters are written `(a, b) => …`.
- A closure may be kept in a `let` (`strong`) and given to a list function later.
- A function that takes one value may stand for a closure: `filter(is_boss)`.
- A closure computes a value. It reads anything in reach and may call functions. It
  can't assign to a var, and it can't wait (P0822). Keep its calls to functions that
  only compute. To do something to every item, use a `for` loop.

A closure is given only to the list functions. Passing one to a function of your mod,
returning one or keeping one in a `var` doesn't build:

```patina fails=P0914
actor Dice {
    var total = 0

    fn twice(n: int) -> int => n * 2

    on start {
        let double = n => n * 2
        total = twice(double)
    }
}
```

The [Collections](collections.md) chapter lists the functions that take closures:
`filter`, `map`, `any`, `count`, `sort_by`, `max_by` and `min_by`.

## Generic functions

Patina has no type parameters. A function is generic by taking a **value trait**: a
parameter of that type accepts any struct that offers the trait.

```patina
value trait Priced {
    fn price() -> int
}

struct Sword: Priced {
    damage: int

    fn price() -> int => damage * 10
}

struct Potion: Priced {
    size: int

    fn price() -> int => 25 * size
}

actor Shop {
    var takings = 0

    fn sell(item: Priced) {
        takings += item.price()
    }

    on start {
        sell(Sword(damage: 4))
        sell(Potion(size: 2))
    }
}
```

- `sell` takes a `Sword` and a `Potion`, since both offer `Priced`.
- Inside, `item` has only what the trait promises: `item.price()`.
- The compiler makes a copy of `sell` for each struct type it is called with. Each
  call of `item.price()` goes straight to that struct's function, with no lookup while
  the game runs. A generic function that no code calls costs nothing.

The [Traits](traits.md) chapter covers declaring traits and the two kinds of trait.

## Adding functions to a type with `extend`

`extend Type { … }` adds functions to a struct, or to one of the host's types. Other
code calls them on a value, like the type's own.

```patina
struct Price {
    cents: int
}

extend Price {
    fn whole() -> int => self.cents div 100
}

extend Clock {
    fn later(by: int) -> int => now() + by
}

actor Till {
    var due = 0

    on start {
        let p = Price(cents: 1250)
        due = clock.later(by: p.whole())
    }
}
```

- Inside, the value is `self`. The type's own functions are called bare: `now()`.
- `Clock` is the toy's clock type, from its prelude. `extend` works on a host's type
  you can't edit.
- An extension's function can't wait (P0815). The reference counts it as code that only
  computes, but this compiler doesn't check that yet. Keep changes out of it.
- An extension belongs to its mod. Another mod that uses the same type doesn't get your
  `Price.whole`.

## Functions and constants at the top of a file

A file may declare `fn` and `let` outside any unit. Every file of the mod calls the
function and reads the constant by its bare name.

```patina
let base_cost = 40
let max_level = 5

fn cost(level: int) -> int => base_cost + min(level, max_level) * 10

actor Tower {
    var spent = 0

    on start {
        spent += cost(2)
    }
}

actor Wall {
    var spent = 0

    on start {
        spent += cost(7)
    }
}
```

- A top-level function only computes. It has no `self`, reads no unit's vars and can't
  wait.
- A top-level constant is a value written out: a number with its unit, a word, a yes or
  no, or an enum case. A list or a worked-out sum is a unit's setting instead (P0419).
- The closest name wins: a unit's own member before the top of a file.
- A top-level name is declared once in the mod. It can't take the name of one of the
  language's own functions, such as `min` or `print` (P0420).

Top-level functions and constants belong to their mod. `pub` on one doesn't build yet:

```patina fails=P0419
pub fn cost(level: int) -> int => 40 + level * 10

actor Tower {
    var spent = 0

    on start {
        spent += cost(2)
    }
}
```

To offer a function to other mods, make it a `pub fn` of a `pub` unit.

## Type aliases

`type Name = Type` gives a type a second name. The name stands wherever a type is
written.

```patina
type Scores = [string: int]
type Best = int?

actor Ladder {
    var scores: Scores = [:]
    var best: Best = none

    fn record(who: string, points: int) {
        scores[who] = points
        best = max(best ?? 0, points)
    }

    on start {
        record("ada", points: 3)
    }
}
```

An alias is the type it names, not a new type: a `Scores` is a `[string: int]`. Use
one to shorten a long type, or to name what a type means in your game. Unlike a
top-level function, an alias may be offered to other mods: `pub type Scores = …`. What
it names must be `pub` too (P0417). On Manifold an alias also names an entity with a set
of components ([Manifold docs](https://docs.manifold.quest/)).

## Where a function lives

Where you declare a function decides what it may touch.

| Declared in | Reads | Changes | May wait | Called as |
|---|---|---|---|---|
| a unit | anything | its unit's vars | yes | `fire()` in the unit; `turret.fire()` elsewhere, when `pub` or `internal` |
| a struct | its fields, `self`, anything | nothing | no | `sword.price()` |
| `extend` | `self`, anything | nothing (not checked yet) | no | like the type's own |
| the top of a file | anything but a unit's vars | nothing | no | `cost(2)`, in any file of the mod |

Code that only computes changes nothing in the game, so it is safe to call anywhere. A
host may even run it inside a calculation that scores or decides, such as a Manifold
creature weighing its choices. The compiler checks a struct's function and a top-level
function, and names the first change it finds (P0491).

A unit's function that waits is called the same way. Its caller waits with it.

## Who may call a function

A unit's function is private to its unit unless it says otherwise.

| Written | Called by |
|---|---|
| `fn` | its own unit only (P0214) |
| `internal fn` | every unit of its mod, and the host; no other mod (P0230) |
| `pub fn` | every unit of its mod; other mods that depend on it too, when the unit is `pub` |

The mod `bank` keeps a vault:

```patina mod=bank id=bank
pub actor Vault {
    var gold = 100

    pub fn withdraw(amount: int) -> int {
        gold -= amount
        note("withdrew {amount}")
        return amount
    }

    internal fn refill() {
        gold = 100
    }

    fn note(text: string) {
        print(text)
    }
}

actor Banker {
    needs vault: Vault

    on start {
        vault.refill()
    }
}
```

Another mod that depends on `bank` calls only what is `pub`:

```patina mod=thief deps=bank
actor Thief {
    needs vault: Vault
    var loot = 0

    on start {
        loot += vault.withdraw(10)
    }
}
```

- `needs vault: Vault` reaches the `Vault` unit. Its `pub fn`s are called through the
  name: `vault.withdraw(10)`.
- `Banker` may call `refill`, an `internal fn`, because it is in the same mod. `Thief`
  can't.
- Only `Vault` itself calls `note`.

Start with plain `fn`. Make a function `internal` when another unit of your mod needs it,
and `pub` when other mods should rely on it. A `pub fn` is part of your mod's public
surface, and changing its parameters later breaks the mods built against it
([Mods](mods.md)).

## In the reference

- [Items: functions](../reference/items.md#functions): parameters, defaults, `..T`,
  `fails`, `internal`
- [Expressions: calls](../reference/expressions.md#calls) and
  [closures](../reference/expressions.md#closures)
- [Items: generic functions](../reference/items.md#generic-functions)
- [Items: extending a type](../reference/items.md#extending-a-type)
- [Items: functions and constants at the top of a file](../reference/items.md#functions-and-constants-at-the-top-of-a-file)
- [Items: type aliases](../reference/items.md#type-aliases)
- [Modules: the public surface](../reference/modules.md#the-public-surface)
- [Error codes](../reference/errors/README.md)
