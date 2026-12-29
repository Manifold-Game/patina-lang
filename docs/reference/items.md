# Items

A script is a list of **items**: declarations at the top level of a file. Each type's
name is Capitalized, and the mod's items make one namespace across its files. A file may
also declare functions and constants at its top, named in lowercase
([below](#functions-and-constants-at-the-top-of-a-file)).

| Item | Declares |
|---|---|
| `<kind> Name { … }` | a **unit**: state and behaviour of one of the host's kinds (the toy's `actor`) |
| `struct Name { … }` | plain data |
| `enum Name { … }` | one of a fixed set of cases |
| `trait Name { … }` | functions that units offer; `value trait Name { … }`: that structs offer |
| `extend Type { … }` | functions added to a type |
| `type Name = Type` | another name for a type |
| `fn name(…) { … }`, `let name = value` | a function or a constant any of the mod's code names |

`pub` before an item puts it on the mod's public surface, for mods built against it
([Modules](modules.md)).

## Units

The words that declare units are the host's: the toy has `actor`, Manifold has
`component`, `block` and more, the Bevy host has `script`. What each kind may hold, and
when its code runs, is the host's profile ([A host's words](host-words.md#kinds)). A
unit holds **members**: settings, vars, events, functions and handlers.

```patina
actor Lamp {
    let brightness = 0.8          // a setting: tuned by the host, read-only to code
    var lit = false               // a var: state
    var switched = 0
    event toggled                 // raised with `emit`, heard with `on`

    on start {                    // a handler
        flip()
    }

    pub fn flip() {               // a function other code may call
        lit = !lit
        switched += 1
        emit toggled
    }
}
```

On a host of singletons, such as the toy, each unit has one copy. On a host of
instances, such as Bevy or Manifold, each carrier (an entity) that carries the unit has
a copy of its own, with its own vars ([A host's words](../hosts.md#instances)).

### Settings: `let`

`let name = value` declares a setting: a value the host may tune for each copy, which
code reads and never changes (P0323). Its type comes from its value or is written
(`let reach: distance = 4m`). A comment at the end of its line is its tooltip. A range
as its type bounds it: `let density: 0.0..0.2 = 0.02` is a `float` from 0 to 0.2, and
`let level: 1..10 step 1 = 3` an `int` (P0933 to P0939).

```patina
actor Sprinkler {
    let density: 0.0..0.2 = 0.02   // how much of the lawn each tick wets
    let level: 1..10 step 1 = 3
    var wet = 0.0

    on tick {
        wet += density * level
    }
}
```

### State: `var`

`var name = value` declares state: it changes while the host runs and is kept with the
copy. A var's starting value is written out: a number, a quantity, a bool, text, an enum
case, `none`, `[]` or `[:]` (P0409); a var that starts `none` or empty says its type
(`var target: int? = none`).

A var is read anywhere in its mod, and changed only by its own unit's code. A `pub var`
is changed by any unit of the mod, and only read by other mods (P0213).

A host's modifiers say more of a var: the toy's `saved var best = 0` is kept in the
host's store between runs of the program, Manifold's `sync var` reaches its players'
machines. Each modifier is a word for one of the core's mechanisms
([A host's words](host-words.md#modifiers)).

`var load = 0.0 was items_on_belt` renames a var while keeping its kept values, on a host
that keeps them across versions. A new version reads each var's kept value by its name,
else its old names, newest first; a value of the same type is kept, an `int` read into
a `float` and a `T` into a `T?` are widened, and any other type starts the var again
at its starting value. A var no name of the new version reads is dropped. A host may
carry more: the generic backend carries a struct field by field and an enum by its
case's name ([Writing a host](../hosts.md#swapping-a-running-mods-code)).

### Needs

`needs hinge: Hinge` declares that the unit works with another unit on the same carrier,
reached by the name given: its `pub fn`s are called (`hinge.toggle()`) and its vars read
(`hinge.open`). On a host of singletons the other unit is its one copy.

```patina
actor Hinge {
    pub var open = false

    pub fn toggle() {
        open = !open
    }
}

actor Door {
    needs hinge: Hinge
    let unlocked = true

    on start {
        if unlocked {
            hinge.toggle()
        } else {
            print("It's locked.")
        }
    }
}
```

### Events

`event name` or `event name(values)` declares an event the unit raises with `emit`.
`pub event` reaches other mods. See [Events](events.md).

## Functions

```text
(pub | internal)? fn name(parameters) -> Result fails Error acts? { body }
(pub | internal)? fn name(parameters) -> Result => expression
```

- **Parameters** are `name: Type`. A call gives its first argument bare and labels the
  rest with their parameters' names ([Expressions](expressions.md#calls)).
- A parameter whose name is a keyword takes a second name, the one its body reads:
  `fn hold(for length: time)` is called `hold(for: 2s)`, and its body reads `length`.
- `name: ..T` takes any number of `T`s, given bare, as a list: `fn total(values: ..int)`.
- A parameter may have a default, a value written out: `fn greet(who: string, loud: bool
  = false)` is called `greet("ada")`.
- `-> T` gives a value: every way out of the body is a `return` of one, or a `fail`
  (P0319).
- `fails E` says the function can fail with a case of the enum `E`
  ([Failure](failure.md)).
- `=> expression` is a one-line body whose value is the result.
- `pub fn` can be called by other units and other mods; a plain `fn` only from its own
  unit (P0214).
- `internal fn` can be called by every unit of its own mod and by the host, and by no
  other mod (P0230). `internal` is a word only before `fn`. A function that is a trait's
  can't be `internal` (P0429).

```patina
enum BuyError { too_poor, sold_out }

actor Stall {
    let price = 5
    var stock = 3
    var takings = 0

    pub fn in_stock() -> bool => stock > 0

    fn total(each: int, count: int) -> int {
        return each * count
    }

    fn sell(count: int) -> int fails BuyError {
        if stock < count { fail .sold_out }
        stock -= count
        return total(price, count: count)
    }

    fn hold(for length: time) -> time => length * 2

    fn sum(values: ..int) -> int {
        var n = 0
        for v in values { n += v }
        return n
    }

    internal fn audit(note: string, loud: bool = false) {
        if loud { print(note) }
    }

    on start {
        let paid = sell(1) ?? 0
        let held = hold(for: 2s)
        takings += sum(paid, 1, 2)
        audit("sold one, held for {round(held / 1s)}s")
        if paid > 0 && in_stock() {
            audit("Sold for {paid}.", loud: true)
        }
    }
}
```

A function that waits makes its caller wait ([Waits and tasks](waits-and-tasks.md)); a
function that can fail can't wait (P0807).

## Structs

A struct is plain data: named fields, each with a type and, optionally, a default. A `,`
or the end of the line parts them, so a short struct fits on one line
(`struct Pos { x: int, y: int }`). It is built by labelling every field
(`Listing(seller: "ada", price: 5)`), and a local with a field's name is written once
(`Listing(seller, price)`). A struct is a value, compared field by field with `==`, and
changed whole: a field isn't assigned on its own (`l.price = 5` is P0310), so code
builds a new value and assigns that
(`l = Listing(seller: l.seller, price: 5, fee: l.fee)`).
A field's type is its values' type: a range is a setting's type only (P0933). This
compiler can't yet hold a field that is a list of lists or a list of optionals, or a
case's value that is a list or a map; each is refused at the field (P0201).

A struct may have functions. They compute from its fields, which they read by their bare
names (`self` is the whole value), and change nothing. A struct offers value traits
after a `:`, with each function the trait promises.

```patina
struct Pos { x: int, y: int }

struct Listing {
    seller: string
    price: int
    fee: float = 0.05

    fn takings() -> float => price * (1.0 - fee)
    fn moved(by: Pos) -> Pos => Pos(x: by.x + price, y: by.y)
}

actor Board {
    var sales = 0

    on start {
        let price = 40
        let seller = "ada"
        let l = Listing(seller, price)
        if l.takings() > 30.0 && l.moved(by: Pos(x: 1, y: 2)) == Pos(x: 41, y: 2) {
            sales += 1
        }
    }
}
```

## Enums

An enum is one of a fixed set of lowercase cases, separated by commas or newlines. A case
may carry named values, which may have defaults. `.case` is enough where the type is
known; `Enum.case` elsewhere. A case's values are given like a call's arguments, the
first bare and the rest labelled.

```patina
enum Phase { waiting, countdown, playing }

enum Reward {
    coins(count: int)
    gem(colour: string, count: int = 1)
    nothing
}

actor Chest {
    var phase = Phase.waiting
    var given = 0

    on start {
        let r = Reward.gem("red", count: 3)
        match r {
            .coins(n) => { given += n }
            .gem(_, count) => { given += count }
            .nothing => {}
        }
        phase = .playing
    }
}
```

A `match` on an enum names every case, or has `else` ([Statements](statements.md#match)).

## Traits

A trait lists functions, each a signature or with a default body, and no state. Structs
and units offer it with `: Trait`, and must have each function it promises with exactly
its parameters and result, unless the trait gives a default (P0425, P0426). A default
uses only the trait's own functions, what it is given, and values written out or worked
out from those: an enum's case, a struct built there, `max(a, b)` (P0435). Trait functions
can't wait (P0818).

A trait function's parameter may have a default (`fn grow(by: int = 1)`), which a call
through the trait that leaves it out gives, whatever the offerer's own function says.

A trait function that may change what its offerer holds is marked `acts`, in the trait
and in each type that offers it (`fn freeze(duration: time) acts`); every other one
computes only, whatever offers it. The documentation comment of a trait's function is
its rule's words: when an offerer breaks it, the first sentence is the error's reason.

A trait's default runs in the mod that declares the trait, whoever offers it: an
offerer in another mod that leaves the function out gets the trait's body, run by the
trait's mod with the offerer as its receiver, reaching it only through the trait's
functions. Another language's mod offering the trait gets the same body, so the default
is one rule wherever the trait is offered.

A trait may declare events (`event tipped(by: int)`), which what offers it raises with
`emit` as its own and any mod that names the trait hears on whatever offers it:
`on Weighs.tipped(w, by: int)`, the thing that raised it first, written without a type. A
handler hears each offerer's raise in its own mod, `pub` trait or not, in the mod's order
with the event's other handlers; and, for a `pub` trait or a dependency's, every other
mod's offerer's, after the run that raised it, as a dependency's event is heard
([Events](events.md#declaring-and-raising)). The hearer depends on the trait's mod
alone, never on the offerer's.

A trait is a trait of **things** unless its declaration says `value trait`. Units
offer a trait of things, and a parameter, var or field of it holds a thing found in the
world that offers it (`world.all(Glows)` finds them in every loaded mod; one of a trait
without `pub`, which only its mod names, in that mod). A **value trait** is offered by
structs, and a parameter of it takes any struct that offers it, a dependent mod's too.
Units may offer a value trait as well: such a thing is found and called through the
trait, and raises its events, but what is written with the trait's name holds a struct's
value. A struct offers only a value trait (P0436). Every mod reads a trait as its
declaration says, so a mod that declares `pub value trait Shape` and no struct of its own
takes a dependent's struct in `fn measure(s: Shape)`.

A result is written as its own type: a function that makes a struct returns the struct,
and its caller hands it on where the trait is wanted.

```patina
value trait Scored {
    fn points() -> int
    fn bonus() -> int => points() * 2
}

trait Resettable {
    // Puts the count back to zero.
    fn reset() acts
}

struct Kill: Scored {
    weight: int

    fn points() -> int => weight
}

actor Tracker: Resettable {
    var total = 0

    fn reset() acts {
        total = 0
    }

    on start {
        let k = Kill(weight: 3)
        total += k.bonus()
    }
}
```

## Generic functions

Patina has no type parameters. A function is generic by taking a value trait: a
parameter whose type is a `value trait` takes any struct offering it. Inside, only what the trait promises
is called on it, and each call is its struct's own function. The compiler makes a copy
of the function for each struct type it is called with, so a call on the parameter goes
straight to that struct's function, with no lookup at run time. Two trait parameters may
be given two different structs.

```patina
value trait Shape {
    fn area() -> int
    fn name() -> string => "shape"
}

struct Square: Shape {
    side: int

    fn area() -> int => side * side
    fn name() -> string => "square"
}

struct Rect: Shape {
    w: int
    h: int

    fn area() -> int => w * h
}

actor Board {
    var total = 0

    fn add(s: Shape) {
        print("a {s.name()} of {s.area()}")
        total += s.area()
    }

    fn larger(a: Shape, b: Shape) -> int => max(a.area(), b.area())

    on start {
        add(Square(side: 3))
        add(Rect(w: 2, h: 5))
        total += larger(Square(side: 2), b: Rect(w: 1, h: 3))
    }
}
```

A trait value whose struct isn't known where it is passed (a struct's field of the
trait's type) is found by its struct's name instead, once a call. A trait value is its
struct's name in a `string`.

A generic function has a copy for each struct type it is called with. One that no code
calls has no copy and costs nothing: it builds, and is left out of the module.

## Type aliases

`type Name = Type` names a type: `type Scores = [string: int]`, `type Maybe = int?`. The
name stands wherever a type is written: a parameter, a `var`, an `if let`, a match arm,
a struct's field. An alias may build on another, and may name a struct whose fields
name aliases, in any order in any file. `pub type` puts it on the mod's surface, and what
it names must be `pub` too (P0417). On a host with handles an alias names a combination
of units on a carrier (Manifold's `type Critter = Entity with Health`).

```patina
type Scores = [string: int]
type Best = int?

actor Ladder {
    var scores: Scores = [:]
    var best: Best = none

    on start {
        scores["ada"] = 3
        best = scores["ada"]
    }
}
```

An alias takes a name no other type of the mod has (P0404) and can't name itself,
through other aliases or through a struct that holds it (P0201).

## Extending a type

`extend Type { … }` adds functions to a struct or a host type. Inside, the value is
`self` and the type's own functions are called bare; outside, they are called on a
value like the type's own. An extension's functions compute only, and can't wait
(P0815).

```patina
struct Score {
    points: int
}

extend Score {
    fn doubled() -> int => self.points * 2
}

actor Board {
    var best = 0

    on start {
        best = Score(points: 4).doubled()
    }
}
```

A mod may offer a trait for a dependency's `pub` unit: `extend candles.Candle: Glows
{ … }`. `self` is that unit, reached through its mod's `pub` surface, and the mod writes
every function of the trait that has no default (P0425). A unit offers a trait once,
whichever mod declares the offer: a second `extend` in the same mod is P0402, and the
host refuses a second mod when it loads it. A
type of the mod's own offers its traits where it is declared (P0447).

## Functions and constants at the top of a file

A file may declare `fn` and `let` at its top. Any of the mod's code, in any of its files,
calls the function and reads the constant by its bare name.

```patina
let base_cost = 40

fn cost(level: int) -> int => base_cost + level * 10

actor Tower {
    var spent = 0

    on start {
        spent += cost(2)
    }
}
```

- A function there only computes: it has no `self`, reads no unit's state, and can't
  wait.
- A constant is a value written out: a number (with its unit), a word, a yes or no, or
  an enum case (P0419). A value a host tunes is a unit's setting.
- The closest name wins: a unit's own function or setting before the top of a file.
- A name is declared once in the mod (P0420), and not as one of the language's own
  functions (`min`, `max`, `round`, `print`, …).
- Neither is offered to other mods: `pub` is refused.
