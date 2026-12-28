# Traits

A trait is a promise of functions that many types keep, each in its own way. This
chapter shows you how to declare a trait, offer it and pass trait values. It also covers
defaults, finding everything that offers a trait, and choosing between a trait and an
enum.

## Declaring and offering a trait

A **trait** lists functions by their signatures. A unit or a struct **offers** the trait
by naming it after a `:`, and has each function the trait lists.

```patina
trait Named {
    fn name() -> string
}

actor Lamp: Named {
    var lit = false

    fn name() -> string => "lamp"
}

actor Bell: Named {
    fn name() -> string => "bell"
}
```

- A trait holds no state. It lists functions and events, and may give a function a
  body ([defaults](#defaults)).
- Each offerer writes each function with the trait's parameter types and result
  (P0426). The parameters' names may differ.
- A type offers several traits with commas: `actor Lamp: Named, Lit`.

An offerer that leaves a function out doesn't build:

```patina fails=P0425
trait Named {
    fn name() -> string
}

actor Lamp: Named {
    var lit = false
}
```

The error names the signature to add: `fn name() -> string`.

## Two kinds of trait: things and values

A trait's declaration says which kind it is. Every mod reads it the same way.

| Declared | Offered by | A parameter of it holds |
|---|---|---|
| `trait Named` | units | a **thing**: a unit in the world that offers it |
| `value trait Shape` | structs, and units too | a struct's value that offers it |

A trait of things is for what lives in the world: lamps, doors, enemies. Your code finds
them while the game runs and calls them. A value trait is for data: prices, shapes,
rewards. Your code builds the values and passes them around.

A struct offers only a value trait:

```patina fails=P0436
trait Hot {
    fn heat() -> int
}

struct Ember: Hot {
    glow: int

    fn heat() -> int => glow
}
```

Write `value trait Hot` to let structs offer it. The kind is never guessed from the
types that happen to offer a trait. A mod that declares a value trait and no struct
still takes the structs of mods that depend on it.

## Passing trait values

A parameter whose type is a trait takes anything that offers it. Inside, you call only
what the trait promises.

```patina
value trait Shape {
    fn area() -> int
}

struct Square: Shape {
    side: int

    fn area() -> int => side * side
}

struct Rect: Shape {
    w: int
    h: int

    fn area() -> int => w * h
}

actor Board {
    var total = 0

    fn add(s: Shape) {
        print("{s} of {s.area()}")
        total += s.area()
    }

    on start {
        add(Square(side: 3))
        add(Rect(w: 2, h: 5))
    }
}
```

- `add` takes a `Square` and a `Rect`. Each `s.area()` runs that struct's own function.
- `"{s}"` shows the struct's name: `Square of 9`, then `Rect of 10`.
- The compiler makes a copy of `add` for each struct type, so the call has no lookup
  at run time ([generic functions](functions.md#generic-functions)).

A unit passes itself with `self` where a trait it offers is wanted:

```patina
trait Named {
    fn name() -> string
}

actor Guard: Named {
    fn name() -> string => "guard"

    fn greet(n: Named) -> string => "hello, {n.name()}"

    on start {
        print(greet(self))
    }
}
```

A trait value is a way to call something, and no bytes keep that. The toy keeps only
data between runs, so a var there can't hold one (P0985):

```patina fails=P0985
trait Named {
    fn name() -> string
}

actor Roll {
    var names: [Named] = []
}
```

Keep what the trait value gives instead: `var names: [string] = []`. A host with
entities can do more. Manifold, for one, keeps a thing in a struct's optional field
([Hosts](hosts.md)).

A function that makes a struct gives back the struct's own type, not a value trait
(P0301 otherwise). Its caller hands the struct on where the trait is wanted.

## Defaults

A trait may give a function a body. That body is the **default**: an offerer that
leaves the function out gets it, and one that writes its own replaces it.

```patina
value trait Shape {
    fn area() -> int
    fn describe() -> string => "a shape of {area()}"
}

struct Square: Shape {
    side: int

    fn area() -> int => side * side
}

struct Circle: Shape {
    r: int

    fn area() -> int => 3 * r * r
    fn describe() -> string => "a circle"
}

actor Board {
    fn show(s: Shape) {
        print("{s}: {s.describe()}")
    }

    on start {
        show(Square(side: 2))
        show(Circle(r: 1))
    }
}
```

This prints `Square: a shape of 4`, then `Circle: a circle`.

- `Square` leaves `describe` out, so it gets the default. The default's `area()` is
  `Square`'s own.
- `Circle` writes its own `describe`, which replaces the default.
- A default uses only the trait's own functions, its parameters, and values written out
  or worked out from those (`.gold`, `Point(x: 1)`, `max(a, b)`).
  It can't read an offerer's fields or vars, since it is every offerer's code (P0435).

## Finding everything that offers a trait

`world.all(Named)` gives a list of every thing that offers a trait of things. Your code
loops over it and calls each one through the trait. It finds offerers in every loaded
mod, not only your own. A trait without `pub` is found the same way, but only your own
mod can name it, so only your own mod's offerers are found.

Here three mods work together. `shapes` declares the trait, `garden` offers it, and
`yard` finds every offerer:

```patina mod=shapes id=shapes
pub trait Shape {
    fn area() -> int
    fn describe() -> string => "a shape of {area()}"
}

pub actor Disc: Shape {
    fn area() -> int => 3
}
```

```patina mod=garden id=garden deps=shapes
pub actor Bed: Shape {
    fn area() -> int => 12
}

pub actor Pond: Shape {
    fn area() -> int => 20
    fn describe() -> string => "a pond"
}
```

```patina mod=yard deps=shapes
actor Survey {
    fn go() -> int {
        var total = 0
        for s in world.all(Shape) {
            print(s.describe())
            total += s.area()
        }
        return total
    }
}
```

To run the three on the toy, put them in one script, each after a line that names its
mod: `// mod shapes`, `// mod garden uses shapes`, `// mod yard uses shapes`. Then
`patina run <folder> yard::Survey.go` prints:

```text
a shape of 3
a shape of 12
a pond
= 35
```

- `yard` depends only on `shapes`, yet it finds `garden`'s `Bed` and `Pond`. A mod
  finds what offers a trait without knowing who offers it.
- The things come in the order the mods were loaded.
- `world.all(Shape, within: 5m, of: place)` finds those near a place. On the toy every
  actor stands at the origin, so it finds all or none.

## A default runs in the trait's mod

`Bed` is in `garden`, and it leaves `describe` out. The default still printed
`a shape of 12`. It ran in `shapes`, the mod that declared the trait, with `Bed` as its
receiver. Its `area()` call reached `Bed`'s own function.

This is the rule for every default: it runs in the mod that declares the trait, whoever
offers it. The reasons:

- The compiler checks a default once, in the trait, against the trait alone. No
  offerer's code can change what it means.
- `garden` holds none of the default's code. A mod written in another language that
  offers the trait gets the same default.
- A default reaches its offerer only through the trait's functions. That is why a
  default can't read an offerer's fields.

So a default is one rule, wherever the trait is offered. Offerers in the trait's own
mod get it built in as their own function; the behaviour is the same.

## Functions that change things: `acts`

A trait's function computes only, unless the trait marks it `acts`. Mark it in the
trait and in every type that offers it.

```patina
trait Resettable {
    // Puts the count back to zero.
    fn reset() acts
    fn count() -> int
}

actor Tally: Resettable {
    var n = 0

    fn reset() acts {
        n = 0
    }

    fn count() -> int => n

    on tick {
        n += 1
        if count() > 10 {
            reset()
        }
    }
}
```

- `reset` changes `n`, so the trait declares it `acts`.
- `count` only reads. Any caller knows a call to it changes nothing, whoever offers it.
- The comment lines above a trait's function are its documentation. Write the rule
  there: an editor shows it to everyone who offers the trait.

An offerer that changes something in a function the trait didn't mark `acts` doesn't
build:

```patina fails=P0491
trait Counted {
    fn count() -> int
}

actor Tally: Counted {
    var n = 0

    fn count() -> int {
        n += 1
        return n
    }
}
```

A trait's function may also fail, with `fails` and an enum, as any function may
([Failure](failure.md)). It can't wait (P0818). Mark it `acts` and `start` a task from
it instead, since starting one is a change ([Waits and tasks](waits-and-tasks.md)).

## Events on a trait

A trait may declare events. Each offerer raises them with `emit`, and code anywhere
hears them on whatever offers the trait.

```patina
pub trait Weighs {
    event tipped(by: int)

    fn weight() -> int
}

actor Scale: Weighs {
    var held = 0

    fn weight() -> int => held

    on tick {
        held += 2
        emit tipped(by: 2)
    }
}

actor Watcher {
    on Weighs.tipped(w, by: int) {
        print("tipped by {by}, now {w.weight()}")
    }
}
```

Run for two ticks on the toy, it prints `tipped by 2, now 2`, then `tipped by 2, now 4`.

- The handler's first value, `w`, is the thing that raised the event, written without
  a type. A call through it reaches that offerer, as a call through `world.all` does.
- `Watcher` doesn't name `Scale`. It hears every offerer of `Weighs`, in every loaded mod.
- A trait without `pub` works the same within its mod.
- The other mods hear an event after the run that raised it, each in a run of its own,
  as they hear a dependency's event ([Mods](mods.md)). The trait's mod is the only one
  the hearer needs.

The [Events](events.md) chapter covers handlers in full.

## Choosing a trait or an enum

Both let one name stand for several kinds of thing. They differ in who may add a kind.

An enum is a closed set. You list every case in one place, and a `match` handles
each one. Add a case, and the compiler shows every `match` that must handle it.

```patina
enum Reward {
    coins(count: int)
    gem(colour: string)
}

fn worth(r: Reward) -> int => match r {
    .coins(count) => count
    .gem(_) => 50
}

actor Chest {
    var gold = 0

    on start {
        gold += worth(.coins(5)) + worth(.gem("red"))
    }
}
```

A trait is an open set. Any unit or struct can offer it, in your mod or in mods you
have never seen. Each offerer carries its own behaviour, and your code calls it without
knowing which one it has.

| Ask | Use |
|---|---|
| Do I know every kind now, and own them all? | an enum |
| Should other mods add kinds? | a trait |
| Is the difference mostly data (a count, a colour)? | an enum whose cases carry values |
| Is the difference behaviour that each kind writes? | a trait |
| Do I find them in the world while the game runs? | a trait of things, with `world.all` |

Another mod may match your `pub enum`, but its `match` always needs `else` (P0715). So
adding a case doesn't break it, and it never learns what the new case does. When other
mods should add kinds and say what each one does, use a trait.

## In the reference

- [Items: traits](../reference/items.md#traits): offering, defaults, `acts`, events, the
  two kinds
- [Items: generic functions](../reference/items.md#generic-functions)
- [Types: structs, enums and traits](../reference/types.md#structs-enums-and-traits)
- [Modules: building against another mod](../reference/modules.md#building-against-another-mod)
- [Interfaces](../reference/interfaces.md): how a trait and its defaults appear to other
  mods and other languages
- [Error codes](../reference/errors/README.md): P0421, P0423, P0425 to P0429 and P0435 to
  P0438 cover traits
