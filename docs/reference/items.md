# Items

A script is a list of **items**: declarations at the top level of a file. Each type's
name is Capitalized, and the mod's items make one namespace across its files. A file may
also declare functions and constants at its top, named in lowercase
([below](#functions-and-constants-at-the-top-of-a-file)).

| Item | Declares |
|---|---|
| `component Name { … }` | behaviour and state on an entity ([Components and data](components-and-data.md)) |
| `client component Name { … }` | behaviour on every player's machine that sees the entity |
| `block Name { … }` | behaviour for a type of block |
| `struct Name { … }` | plain data |
| `enum Name { … }` | one of a fixed set of cases |
| `trait Name { … }` | functions and events that others offer |
| `amount Name` | a conserved amount, such as a currency |
| `data Name in "folder/"` | a kind of data file |
| `extend Type { … }` | functions added to a type |
| `type Name = Type` | a name for a type and its components |
| `brush Name { … }`, `gizmo for Name { … }` | editor code ([Editor code](editor.md)) |
| `fn name(…) { … }`, `let name = value` | a function or a constant any of the mod's code names |

`pub` before an item puts it on the mod's public surface, for mods that depend on it
([Mods and dependencies](mods.md)). `import beltworks.Conveyor`, or `import
beltworks.Conveyor as Belt`, at a file's top names a dependency's `pub` component or type
in that file ([Mods and dependencies](mods.md#dependencies)).

**Not built yet:** `item Name { … }` (an item kind's behaviour). It is decided and parses in no file
today. (`if mod name { … }` is built: [Mods and dependencies](mods.md).)

## Components and blocks

A component holds **members**: settings, vars, needs, events, functions and handlers.

```patina
component Lamp {
    let brightness = 0.8          // a setting: tuned per placed thing, read-only to code
    sync var lit = false          // a var: state, saved, here sent to players too
    var switched = 0
    event toggled                 // raised with `emit`, heard with `on`

    on use(by: Player) {          // a handler
        flip()
    }

    pub fn flip() {               // a function other scripts may call
        lit = !lit
        switched += 1
        emit toggled
    }
}
```

A `block` has the same members, with `block` for the block a run is about; its state is
the block's properties. See [Components and data](components-and-data.md#blocks).

### Settings: `let`

`let name = value` declares a setting: a value tuned for each placed thing in the
inspector (or for each block type in its definition), which code reads and never
changes. Its type comes from its value or is written (`let hill: Zone`); a setting with
no value points at a placed thing chosen in the world. A comment at the end of its line
is its tooltip. See [settings](components-and-data.md#settings).

### State: `var`

`var name = value` declares state: it changes while the game runs and is saved with the
entity. `sync var` sends it to the players who can see the entity, `sync(owner)` to the
owning player only, and `sync(viewers)` to players with a screen open on it. A var's
starting value is a literal: a number, a quantity, a bool, text, an enum case, `none`,
`[]` or `[:]`.

A var is read anywhere in its mod, and changed only by its own component's code. A
`pub var` is changed by any component of the mod (`purse.coins += 5`), and only read by
other mods.

`var load = 0.0 was items_on_belt` renames a var while keeping its saved values
([saved state](components-and-data.md#saved-state-across-versions)).

### Needs

`needs hinge: Hinge` declares that the component works with a sibling component on the
same entity, reached by the name given: its `pub fn`s are called (`hinge.toggle()`) and
its vars and settings read (`hinge.open`). The studio adds the needed component when
this one is added.

```patina
component Hinge {
    var open = false

    pub fn toggle() {
        open = !open
    }
}

component LockedDoor {
    needs hinge: Hinge
    let unlocked = false

    on use(by: Player) {
        if unlocked {
            hinge.toggle()
        } else {
            by.tell("It's locked.")
        }
    }
}
```

### Events

`event name` or `event name(values)` declares an event the component raises with
`emit`. `pub event` reaches other mods. `sync event` and `sync(owner) event` also reach
players' machines. See [Events](events.md).

## Functions

```text
(pub | internal)? fn name(parameters) -> Result fails Error acts? { body }
(pub | internal)? fn name(parameters) -> Result => expression
```

- **Parameters** are `name: Type`. A call gives its first argument bare and labels the
  rest with their parameters' names ([Expressions](expressions.md#calls)).
- A parameter whose name is a word of the language takes a second name, the one its
  body reads: `fn hold(for length: time)` is called `hold(for: 2s)`, and its body reads
  `length`.
- `name: ..T` takes any number of `T`s, given bare, as a list: `fn min(values: ..int)`.
- A parameter's type may be one of the mod's own components, `fn take(d: Door)` or `d:
  Door?`: it takes the component on an entity (`take(by.Door)`, `take(self)`, a `var
  kept: Door?`), and the body uses it as `entity.Door` is used: its `pub fn`s called, its
  vars read, its `pub var`s changed, and handed on where a trait it offers is wanted, as
  the thing of it. A dependency's component isn't one (P0201): take the entity that
  carries it, `e: Entity with Gauge`, and reach it as `e.Gauge`.
- `-> T` gives a value: every way out of the body is a `return` of one, or a `fail`.
- `fails E` says the function can fail with a case of the enum `E`
  ([Statements](statements.md#fail)).
- `=> expression` is a one-line body whose value is the result.
- `pub fn` can be called by other components, other mods and the wiring panel; a plain
  `fn` only from its own component.
- `internal fn` can be called by every component of its own mod and by the engine, and
  by no other mod: another mod's call is an error when it is built (P0230) and refused
  by the engine when it runs. Its mod's surface names it but doesn't declare it, so a
  released `pub fn` made `internal` is a breaking change ([Mods](mods.md#versions)).
  `internal` is a word of the language only before `fn`. A function that is a trait's
  can't be `internal` (P0429): any mod that names the trait calls it through the trait.

```patina
pub component Happenings {
    var told = 0

    // Its own mod's components report what happened; no other mod forges it.
    internal fn tell(what: string) {
        told += 1
    }

    pub fn count() -> int => told
}
```

```patina
enum BuyError { too_poor, sold_out }

component Stall {
    let price = 5
    var stock = 3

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

    on use(by: Player) {
        let paid = sell(1) ?? 0
        let wait_for = hold(for: 2s)
        if paid > 0 && in_stock() {
            by.tell("Sold for {paid}.")
        }
    }
}
```

A function that waits makes its caller wait ([Waits and tasks](waits-and-tasks.md)); a
function that can fail can't wait.

## Structs

A struct is plain data: named fields, each with a type and, optionally, a default. A `,`
or the end of the line parts them, as it parts an enum's cases, so a short struct fits on
one line (`struct Pos { x: int, y: int }`). It is built by labelling every field (`Listing(seller: by, price: 5)`), and a
local with a field's name is written once (`Listing(seller, price)`). A struct is a
value, compared field by field with `==`.

A struct may have functions. They compute from its fields, which they read by their bare
names (`self` is the whole value), and change nothing. A struct offers traits after a
`:`, with each function the trait promises.

```patina
struct Pos { x: int, y: int }

struct Listing {
    seller: Player
    price: int
    fee: float = 0.05

    fn takings() -> float => price * (1.0 - fee)
}

component Board {
    var sales = 0

    on use(by: Player) {
        let price = 40
        let l = Listing(seller: by, price)
        if l.takings() > 30.0 {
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
    item(kind: Item, count: int = 1)
    nothing
}

component Chest {
    sync var phase = Phase.waiting
    var given = 0

    on use(by: Player) {
        let r = Reward.item(@base:bread, count: 3)
        match r {
            .coins(n) => { given += n }
            .item(_, count) => { given += count }
            .nothing => {}
        }
        phase = .playing
    }
}
```

A `match` on an enum names every case, or has `else` ([Statements](statements.md#match)).

## Traits

A trait lists functions (each a signature, or with a default body) and events, and no
state. Components, blocks and structs offer it with `: Trait`, and must have each
function it promises with exactly its parameters and result, unless the trait gives a
default. A default uses only the trait's own functions. Trait functions can't wait.

A trait function that may change the world is marked `acts`, in the trait and in each
type that offers it (`fn freeze(duration: time) acts`); every other one computes only,
whatever offers it: a struct's, a component's or a block type's function offering it
changes nothing (P0491). So a score, a condition or a target may call one that isn't
marked through a thing that offers the trait. The documentation comment of a trait's
function is its rule's words: when code that computes only breaks it, the first
sentence is the error's reason.

```patina
pub trait Scored {
    fn points() -> int
    fn bonus() -> int => points() * 2
}

struct Kill: Scored {
    weight: int

    fn points() -> int => weight
}

component Tracker {
    var total = 0

    on use(by: Player) {
        let k = Kill(weight: 3)
        total += k.bonus()
    }
}
```

## Amounts

`amount Coins` declares a conserved amount: a unique value that only `Coins.mint(n,
reason:)` makes and only `burn(reason)` ends, which keeps its total through `split` and
`merge`. See [things that can't be copied](components-and-data.md#things-that-cant-be-copied).

```patina
pub amount Coins

component Purse {
    sync(owner) var balance: Coins = Coins.zero

    pub fn earn(count: int, from: string) {
        balance.merge(Coins.mint(count, reason: from))
    }
}
```

## Data kinds

`pub data Chapter in "quests/"` declares that every file under the mod's `data/quests/`
is a `Chapter`, a struct the mod declares. Code reads them with `data.all(Chapter)`. See
[data files](components-and-data.md#data-files).

## Type aliases

`type Critter = Entity with Stats, Mood` names a type and its components. The name stands
wherever a type is written: a parameter, a `var`, an `if let`, a match arm, a loop's
filter, a struct's field, an enum case's value. An alias may build on another (`type
StoneCritter = Critter with Stone`), may be optional (`type Maybe = Critter?`) and may
name a struct whose fields name aliases, in any order in any file. Its `with` list is checked once, where it
is declared. `pub type` puts it on the mod's surface, and a dependent names it like a
dependency's struct; what it names is `pub` too, its components included (P0417). An alias names no value filter: `where` goes on a match arm
(P0101 at a `where` in an alias).

```patina
type Critter = Entity with Stats, Mood

component Stats {
    pub var health = 100

    pub fn hurt(by amount: int) {
        health -= amount
    }
}

component Mood {
    pub var calm = true
}

component Trainer {
    on use(trainer: Player) {
        if let foe: Critter = trainer.entity_within(8m) {
            foe.Stats.hurt(by: 10)
        }
    }
}
```

An alias takes a name no other type of the mod has (P0404) and can't name itself,
through other aliases or through a struct that holds it (P0201):
`type Chain = Link` with `struct Link { next: Chain? }` names no type.

## Extending a type

`extend Type { … }` adds functions to a type of the host's or a struct. Inside, the value
is `self` and the type's own functions are called bare; outside, they are called on a
value like the type's own.

```patina
struct Score {
    points: int
}

extend Score {
    fn doubled() -> int => self.points * 2
}

component Board {
    var best = 0

    on use(by: Player) {
        best = Score(points: 4).doubled()
    }
}
```

## Functions and constants at the top of a file

A file may declare `fn` and `let` at its top. Any of the mod's code, in any of its files,
calls the function and reads the constant by its bare name.

```patina
let base_cost = 40

fn cost(level: int) -> int => base_cost + level * 10

component Tower {
    var spent = 0

    on use(by: Player) {
        spent += cost(2)
    }
}
```

- A function there only computes: it has no `self` and no `entity`, and it can't wait.
- A constant is a value written out: a number (with its unit), a word, a yes or no, an
  asset or an enum case. A value a creator changes is a component's setting.
- The closest name wins: a component's own function or setting before the top of a file.
- A name is declared once in the mod, and not as one of the language's own functions
  (`min`, `max`, `random`, `print`, …).
- Neither is offered to other mods: `pub` is refused.
