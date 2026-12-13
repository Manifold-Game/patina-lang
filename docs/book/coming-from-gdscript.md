# Coming from GDScript

This page maps what you know from Godot and GDScript onto Patina. You will be able to
write nodes, signals, `@export` and `await` in their Patina forms. You will also know
the five differences that catch GDScript programmers first.

## Who this page is for

You write Godot games in GDScript. You attach scripts to nodes, connect signals, tune
`@export` vars in the inspector, and pause with `await`. Patina aims to be as quick to
pick up as GDScript, and much of it will feel close. A script is a set of vars and
handlers, types can be inferred, and code pauses where it waits. It reads more like
Rust: blocks in braces, `fn`, and labels on arguments.

The examples run on the toy host, the small test host this book uses. On the toy, an
`actor` is a script, `on tick` runs every tick, and `print` writes a line. On the Bevy
host a script is a `script`, and `on update` runs each frame. Manifold, a game engine,
has words of its own. [Hosts](hosts.md) says how hosts differ.

## Variables and functions

| GDScript | Patina | Notes |
|---|---|---|
| `var hp := 40` | `var hp = 40` | the type comes from the value |
| `var target: String = ""` | `var target: string = ""` | a type may be written |
| `const MAX_HP = 100` | `let max_hp = 100` | `let` never changes: a constant at the top of a file, a setting in a unit |
| `@export var speed := 2.0` | `let speed = 2m/s` | a setting: the host tunes it, code only reads it |
| `func heal(amount: int) -> int:` | `fn heal(amount: int) -> int { … }` | braces instead of indentation |
| `heal(30, 80)` | `heal(30, limit: 80)` | the first argument is bare, the rest labelled |
| `"hp: %d" % hp`, `str(hp)` | `"hp: {hp}"` | every string interpolates |
| `and`, `or`, `not` | `&&`, `\|\|`, `!` | only the symbols |
| `for i in range(3):` | `for i in 0 until 3 { … }` | `0..3` would include 3 |
| `7 / 2` between ints | `7 div 2` | `7 / 2` is 3.5 in Patina |

```gdscript
extends Node

const MAX_HP = 100
var hp := 40

func heal(amount: int, limit: int = 100) -> int:
    var before := hp
    hp = mini(mini(hp + amount, limit), MAX_HP)
    return hp - before

func _ready() -> void:
    var gained := heal(30)
    var capped := heal(30, 80)
    print("healed %d then %d, now %d" % [gained, capped, hp])
```

```patina
actor Healer {
    let max_hp = 100
    var hp = 40

    fn heal(amount: int, limit: int = 100) -> int {
        let before = hp
        hp = min(hp + amount, limit, max_hp)
        return hp - before
    }

    on start {
        let gained = heal(30)
        let capped = heal(30, limit: 80)
        print("healed {gained} then {capped}, now {hp}")
    }
}
```

- `on start` takes the place of `_ready`. It runs once for each copy of the unit.
- A local is `let` when it never changes and `var` when it does. The compiler refuses a
  change to a `let`.
- A body in braces gives its value with `return`. A one-line function writes
  `=> value` instead: `fn alive() -> bool => hp > 0`.

## Settings replace @export

An `@export` var is a value the editor tunes and code may also change. A Patina
**setting** is a unit's `let`: the host may tune it for each copy, and code reads it but
never writes it. Settings carry units, so a speed is a speed and not a bare float.

```gdscript
extends Node2D

@export var speed := 2.0
var travelled := 0.0

func _process(delta: float) -> void:
    travelled += speed * delta
```

```patina
actor Mover {
    let speed = 2m/s
    var travelled = 0m

    on every 1s {
        travelled += speed * 1s
        print("travelled {travelled} by tick {clock.now()}")
    }
}
```

Run on the toy for 30 ticks, it prints:

```text
travelled 2.0 m by tick 10
travelled 4.0 m by tick 20
travelled 6.0 m by tick 30
```

- A speed times a time is a distance, so `travelled` is in metres. Adding seconds to
  metres is an error.
- The toy has no frame time. On Bevy, `on update` reads `time.delta` the way
  `_process` reads `delta`.
- A comment at the end of a setting's line is its tooltip, as `##` is for an `@export`.
- A range type bounds a setting, as `@export_range` does: `let level: 1..10 step 1 = 3`.

## Arrays, Dictionaries and classes

| GDScript | Patina |
|---|---|
| `var items: Array[String] = []` | `var items: [string] = []`, a list |
| `items[0]` | `items[0]`, which may be `none` |
| `items.size()` | `items.count` |
| `items.append(v)` | `items.add(v)` |
| `items.pop_front()` | `items.remove(at: 0)` |
| `var counts: Dictionary = {}` | `var counts: [string: int] = [:]`, a map |
| `counts.get(k, 0)` | `counts[k, or: 0]` |
| `counts.has(k)` | `counts.contains(k)` |
| an inner `class` or a `Resource` used as data | a `struct` |
| `enum State { IDLE, RUNNING }` | `enum State { idle, running }` |

```patina
struct Pos { x: int, y: int }

enum Pickup { coin(value: int), key, nothing }

actor Backpack {
    var items: [string] = []
    var counts: [string: int] = [:]
    var gold = 0

    on start {
        items.add("rope")
        items.add("lamp")
        for item in items {
            counts[item, or: 0] += 1
        }
        let first = items[0] ?? "nothing"
        let spot = Pos(x: 3, y: 4)
        match Pickup.coin(5) {
            .coin(value) => { gold += value }
            .key => print("a key")
            .nothing => {}
        }
        print("{items.count} items, first {first}, at {spot.x}, {spot.y}, {gold} gold")
    }
}
```

- A list or a map holds one type, written when it starts empty.
- A Godot enum is a set of named ints. A Patina enum case may carry values
  (`coin(value: int)`), and a `match` must cover every case.
- A struct is plain data, built with every field labelled: `Pos(x: 3, y: 4)`.
- A map keeps its keys in the order they were added, as a Dictionary does.

[Collections](collections.md) and [Structs and enums](structs-and-enums.md) cover them
in full.

## null becomes none

| GDScript | Patina |
|---|---|
| `var target = null` | `var target: string? = none` |
| `if target != null:` | `if let who = target { … }` |
| `target if target else "nobody"` | `target ?? "nobody"` |
| `is_instance_valid(node)` | a handle kept in a var reads `none` once its thing is gone |

```patina
actor Lookout {
    var target: string? = none
    var letters = 0

    on tick {
        if let who = target {
            print("watching {who}")
        } else {
            target = "ada"
        }
        letters += target?.length ?? 0
    }
}
```

Only a type with a `?` may be `none`, and the compiler makes you say what happens when
it is. Using an optional as if it were there is an error that says why it might be
missing:

```patina fails=P0329
actor Lookout {
    var target: string? = none

    on start {
        print("{target.length} letters")
    }
}
```

## Signals become events

| GDScript | Patina |
|---|---|
| `signal hurt(amount: int)` | `event hurt(amount: int)` |
| `hurt.emit(3)` | `emit hurt(3)` |
| `hurt.connect(_on_hurt)` and `func _on_hurt(amount)` | `on hurt(amount: int) { … }` |
| `$Player.hurt.connect(_on_player_hurt)` | `needs player: Player`, then `on player.hurt(amount: int) { … }` |
| `await hurt` | `wait hurt` |
| `hurt.disconnect(_on_hurt)` | no equivalent: a handler lasts as long as its unit |

```patina
actor Player {
    var hp = 10
    event hurt(amount: int)

    fn take(amount: int) {
        hp -= amount
        emit hurt(amount)
        print("took {amount}, hp {hp}")
    }

    on start {
        take(3)
    }

    on hurt(amount: int) {
        print("player: ouch, {amount}")
    }
}

actor Hud {
    needs player: Player

    on player.hurt(amount: int) {
        print("hud: hp now {player.hp}")
    }
}
```

Run on the toy, it prints:

```text
took 3, hp 7
player: ouch, 3
hud: hp now 7
```

- A handler is declared in the unit with `on`. There is no `connect` call to forget.
- `emit` queues the event. Its handlers run after the code that emitted it ends, so
  `took 3` prints first. In Godot, `emit` calls the connected functions at once, unless
  a connection is deferred.
- `Hud` reads `player.hp`. A var is read anywhere in its mod, but only its own unit's
  code changes it. Other units call one of `Player`'s functions instead. A `pub var` is
  the exception: any unit of the mod may change it.
- A handler has no condition of its own. Put the check on its first line:
  `if amount < 1 { return }`.

[Events](events.md) explains the order handlers run in.

## await becomes wait

| GDScript | Patina |
|---|---|
| `await get_tree().create_timer(2.0).timeout` | `wait 2s` |
| `await hurt` | `wait hurt` |
| `await bake()` | `bake()`: calling a function that waits makes the caller wait |
| `bake()` without `await` | `start bake()`: it runs alongside |
| a `Timer` node and its `timeout` signal | `on every 2s { … }` |
| `while not door.is_open: await get_tree().process_frame` | `wait until door.open` |

```patina
actor Oven {
    event baked(item: string)

    fn bake() {
        print("in the oven at tick {clock.now()}")
        wait 2s
        emit baked("bread")
    }

    fn serve() {
        let item = wait baked
        print("served {item} at tick {clock.now()}")
    }

    on start {
        start serve()
        start bake()
    }
}
```

Run on the toy for 30 ticks, it prints:

```text
in the oven at tick 0
served bread at tick 21
```

- There is no `await` keyword. A function that waits is marked by its editor, not by its
  signature, and every call to it waits.
- `start` gives a `Task`. Keep it in a var (`var job: Task? = none`) to `cancel()` it
  later.
- A started call's first lines run when the host next resumes paused calls. Godot runs a
  coroutine called without `await` at once, up to its first `await`.
- The toy steps ten ticks a second, so `wait 2s` is twenty ticks. `bake` emits at tick
  20, and `serve` takes the event at the next resume, tick 21.
- Other code runs only while yours waits, never between two of its lines, so there are
  no races to guard against. After a wait, read state again: it may have changed.

[Waits and tasks](waits-and-tasks.md) covers `wait first`, timeouts and cancelling.

## Nodes and scripts become units

| GDScript | Patina |
|---|---|
| a script attached to a node | a unit: `actor` on the toy, `script` on Bevy, `component` in Manifold |
| `class_name Shop` | the unit's name, `actor Shop`, seen by every file of the mod |
| `_ready()` | `on start { … }` |
| `_process(delta)` | `on tick` on the toy and Manifold, `on update` on Bevy |
| `extends` another script | no inheritance: share behaviour through traits |
| `$Door`, `get_node("Door")` | `needs door: Door`, for a unit on the same carrier |
| `preload("res://prices.gd")` | nothing: every file of a mod shares one namespace |

A mod is a folder of scripts. What one file declares, every other file names bare:

```patina mod=shop file=scripts/prices.pta
let base_price = 40

fn price(level: int) -> int => base_price + level * 10
```

```patina mod=shop file=scripts/shop.pta
actor Shop {
    var takings = 0

    on start {
        takings += price(2)
        print("sold for {takings}")
    }
}
```

- Patina has no scene tree. A unit runs on a **carrier**, the thing its host runs it on,
  such as an entity. `needs` reaches another unit on the same carrier, not a child node.
- On the toy every actor has one copy. On Bevy and Manifold each entity that carries a
  unit has its own copy, with its own vars ([Units and state](units-and-state.md)).
- A type shares behaviour by offering a trait, a set of functions it promises
  ([Traits](traits.md)).

## Error codes become fails

Godot functions often return an `Error` code that the caller may check or ignore. A
Patina function that can fail says so in its signature, and the compiler makes every
caller handle it.

| GDScript | Patina |
|---|---|
| `func buy(price: int) -> Error:` | `fn buy(price: int) -> int fails BuyError` |
| `return ERR_UNAVAILABLE` | `fail .sold_out` |
| `if buy(5) != OK:` | `match buy(5) { … }` |
| ignoring the returned `Error` | refused: every call that can fail is handled |
| a fallback value | `buy(5) ?? 0` |
| passing the error up | `try buy(5)` |
| a script error that stops the function | a fault: the whole run is undone and reported |

```patina
enum BuyError { too_poor(need: int), sold_out }

actor Shop {
    var gold = 3
    var stock = 1

    fn buy(price: int) -> int fails BuyError {
        if stock < 1 { fail .sold_out }
        stock -= 1
        if gold < price { fail .too_poor(need: price - gold) }
        gold -= price
        return stock
    }

    on start {
        match buy(5) {
            left: int => print("bought one, {left} left")
            .too_poor(need) => print("need {need} more gold")
            .sold_out => print("sold out")
        }
        print("stock is still {stock}")
    }
}
```

Run on the toy, it prints:

```text
need 2 more gold
stock is still 1
```

- `buy` lowered `stock` before it failed, and the failure undid that. A Godot function
  that returns early keeps what it already changed.
- A reason may carry values (`too_poor(need: int)`), which the `match` arm reads.

[Failure](failure.md) covers `try`, `??` and faults.

## Five things that will surprise you

### `/` divides exactly

`7 / 2` is 3.5, even between two ints. Write `7 div 2` for whole-number division, and
`%` for the remainder. `/=` on an int var is an error, since it would make a float:

```patina fails=P0304
actor Halver {
    var n = 7

    on start {
        n /= 2
    }
}
```

### Lists, maps and structs are values

A GDScript Array or Dictionary assigned to a second name is the same one. In Patina `var
b = a` makes a copy, and changing `b` leaves `a` alone.

```patina
actor Party {
    on start {
        let a = [1, 2]
        var b = a
        b.add(3)
        print("a has {a.count}, b has {b.count}")
    }
}
```

This prints `a has 2, b has 3`.

### `emit` doesn't call handlers

Handlers run after the emitting code ends, in the order events were raised, never nested
inside each other. Code after an `emit` still sees the state the handlers haven't
changed yet.

### Settings are read-only to code

An `@export` var is often changed by its own script. A Patina setting never is; keep
changing state in a `var`:

```patina fails=P0323
actor Mover {
    let speed = 2m/s

    on tick {
        speed = speed * 2
    }
}
```

### A failed call leaves no trace

What a function changed before it failed is undone, with the events it raised. You don't
put things back by hand.

## Where to go next

- [Getting started](getting-started.md): build the toolchain and run a script.
- [Units and state](units-and-state.md): units, carriers and what the host keeps.
- [Values and types](values-and-types.md): `int`, `float`, quantities and text.
- [Events](events.md) and [Waits and tasks](waits-and-tasks.md): signals and `await`,
  the Patina way.
- [Hosts](hosts.md): the toy, Bevy and Manifold side by side.
- [Effective Patina](effective-patina.md): how experienced Patina code is written.

## In the reference

- [Types](../reference/types.md): numbers, quantities, optionals, lists, maps and structs
- [Items](../reference/items.md): units, settings, vars, functions, structs and enums
- [Statements](../reference/statements.md): `if`, `match`, loops and `defer`
- [Expressions](../reference/expressions.md): arithmetic, `div`, calls and labels
- [Failure](../reference/failure.md): `fails`, `try`, `??` and what a failure undoes
- [Events and handlers](../reference/events.md)
- [Waits and tasks](../reference/waits-and-tasks.md)
- [Modules](../reference/modules.md): a mod's files and namespace
- [A host's words](../reference/host-words.md): how `actor` and `on tick` come from the host
- [Error codes](../reference/errors/README.md)
