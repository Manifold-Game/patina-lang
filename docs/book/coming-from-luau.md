# Coming from Luau

This page maps what you know from Roblox and Luau onto Patina. You will be able to
find the Patina form of each Roblox habit. You will also know the five differences
that catch Luau programmers first.

## Who this page is for

You write Roblox games in Luau. You know Scripts and ModuleScripts, tables, `task.wait`,
BindableEvents and RemoteEvents, `pcall` and DataStores. Parts of Patina will feel
familiar: strings interpolate, code pauses where it waits, and a script reacts to
events. Other parts differ on purpose. Patina checks every type before the game runs,
and it undoes a failed call instead of leaving its work half done.

The examples run on the toy host, the small test host this book uses. On the toy, an
`actor` is a script, `on tick` runs every tick, and `print` writes a line. Roblox's engine words
(Parts, Players, the client and the server) belong to a host, not to the language.
Manifold is the game host whose words come closest to Roblox's; its documentation is at
[docs.manifold.quest](https://docs.manifold.quest/). [Hosts](hosts.md) says how hosts
differ.

## Variables and functions

| Luau | Patina | Notes |
|---|---|---|
| `local hp = 40` | `var hp = 40` | `var` may change |
| `local MAX_HP = 100` | `let max_hp = 100` | `let` never changes: a constant at the top of a file, a setting in a unit |
| `local function heal(n: number): number` | `fn heal(amount: int) -> int` | types are checked before the game runs |
| `heal(30, 80)` | `heal(30, limit: 80)` | the first argument is bare, the rest labelled |
| `` `healed {n}` `` | `"healed {n}"` | every string interpolates |
| `number` | `int`, `float`, `2s`, `20m` | whole numbers, decimals, and quantities with units |
| `a ~= b`, `not a` | `a != b`, `!a` | |
| `a and b`, `a or b` | `a && b`, `a \|\| b` | both take `bool`s only |
| `n // 2` | `n div 2` | `//` starts a comment in Patina |
| `"a" .. name` | `"a{name}"` | `..` makes a range in Patina |

```luau
local MAX_HP = 100
local hp = 40

local function heal(amount: number, limit: number?): number
    local before = hp
    hp = math.min(hp + amount, limit or 100, MAX_HP)
    return hp - before
end

print(`healed {heal(30)} then {heal(30, 80)}, now {hp}`)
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

- State lives in a unit (`actor Healer`), not in a script's top-level locals. A file may
  also hold top-level functions and constants. Those only compute: they read no unit's
  state ([Functions](functions.md)).
- A local is `let` when it never changes and `var` when it does. Changing a `let` is an
  error (P0309).
- A parameter with a default may be left out. When it is given, its label names it, so
  `heal(30, limit: 80)` can't be misread as `heal(30, 80)`.
- `min` and `max` take any number of values. There is no `math` table.

## Tables become lists, maps and structs

Luau has one table type for every shape of data. Patina has three, and each says what
it holds.

| Luau | Patina |
|---|---|
| `{"rope", "lamp"}` | `["rope", "lamp"]`, a list: `[string]` |
| `t[1]` | `items[0]`, which may be `none` |
| `#t` | `items.count` |
| `table.insert(t, v)` | `items.add(v)` |
| `table.remove(t, 1)` | `items.remove(at: 0)` |
| `{gold = 5}` used as a dictionary | `["gold": 5]`, a map: `[string: int]` |
| `t[k] = (t[k] or 0) + 1` | `counts[k, or: 0] += 1` |
| `{x = 3, y = 4}` used as a record | `Pos(x: 3, y: 4)`, a `struct Pos` |
| `for _, v in ipairs(t)` | `for v in items` |
| `for k, v in pairs(t)` | `for k, v in counts` |
| `for i = 1, 10 do` | `for i in 1..10` |

```patina
struct Pos { x: int, y: int }

actor Backpack {
    var items: [string] = []
    var counts: [string: int] = [:]

    on start {
        items.add("rope")
        items.add("lamp")
        for item in items {
            counts[item, or: 0] += 1
        }
        let first = items[0] ?? "nothing"
        let spot = Pos(x: 3, y: 4)
        print("{items.count} items, first {first}, kept at {spot.x}, {spot.y}")
        for name, count in counts {
            print("{name}: {count}")
        }
    }
}
```

- An empty list or map is the one place you write its type: `var items: [string] = []`.
- Lists count from 0, and reading an item gives an optional, since the place may be
  empty.
- A map keeps its keys in the order they were added, so a loop over it gives the same
  order every time. `pairs` promises no order.
- `1..10` includes both ends, like `for i = 1, 10`. `0 until n` leaves `n` out.

[Collections](collections.md) and [Structs and enums](structs-and-enums.md) cover the
three in full.

## nil becomes none

In Luau any value may be `nil`. In Patina a value may be missing only when its type says
so: `string?` is a `string` or `none`. The compiler makes you say what happens when it is
`none`.

| Luau | Patina |
|---|---|
| `local target = nil` | `var target: string? = none` |
| `if target then … end` | `if let who = target { … }` |
| `target or "nobody"` | `target ?? "nobody"` |
| `target and #target` | `target?.length` |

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

Using an optional as if it were there is an error, and the message says why it might be
missing:

```patina fails=P0329
actor Lookout {
    var target: string? = none

    on start {
        print("{target.length} letters")
    }
}
```

## BindableEvents become event, emit and on

| Luau | Patina |
|---|---|
| `local opened = Instance.new("BindableEvent")` | `event opened(by: string)` |
| `opened:Fire("ada")` | `emit opened("ada")` |
| `opened.Event:Connect(function(by) … end)` | `on opened(by: string) { … }` |
| connecting to another script's event | `needs door: Door`, then `on door.opened(by: string) { … }` |
| `local by = opened.Event:Wait()` | `let by = wait opened` |
| `connection:Disconnect()` | no equivalent: a handler lasts as long as its unit |

```patina
actor Door {
    event opened(by: string)

    on start {
        emit opened("ada")
        print("emitted")
    }

    on opened(by: string) {
        print("door: opened by {by}")
    }
}

actor Bell {
    needs door: Door

    on door.opened(by: string) {
        print("bell: rings for {by}")
    }
}
```

Run on the toy, it prints:

```text
emitted
door: opened by ada
bell: rings for ada
```

- `emit` queues the event. Its handlers run after the code that emitted it ends, each in
  a run of its own, so `emitted` comes first.
- `needs door: Door` names another unit on the same carrier. On the toy every actor has
  one copy, so `door` is the one `Door`.
- A handler has no condition of its own. Put the check on its first line:
  `if by != "ada" { return }`.

[Events](events.md) explains the order handlers run in.

## task.wait becomes wait

| Luau | Patina |
|---|---|
| `task.wait(1)` | `wait 1s` |
| `repeat task.wait() until door.open` | `wait until door.open` |
| `local thread = task.spawn(countdown)` | `job = start countdown()` |
| `task.cancel(thread)` | `job?.cancel()` |
| `task.delay(1, f)` | `start` a function whose first line is `wait 1s` |
| `RunService.Heartbeat:Connect(f)` | `on tick { … }` on the toy, `on update { … }` on Bevy |
| `while true do task.wait(2) … end` | `on every 2s { … }`, a timer on any host |

```patina
actor Launch {
    var job: Task? = none

    fn countdown() {
        for n in 3 down_to 1 {
            print("{n} at tick {clock.now()}")
            wait 1s
        }
        print("go at tick {clock.now()}")
    }

    on start {
        job = start countdown()
    }
}
```

Run on the toy for 35 ticks, it prints:

```text
3 at tick 0
2 at tick 10
1 at tick 20
go at tick 30
```

- A wait takes a time with its unit: `wait 1s`, `wait 500ms`. The toy steps ten ticks a
  second, so `wait 1s` is ten ticks.
- Calling a function that waits makes the caller wait with it, as in Luau. `start` runs
  it alongside instead, like `task.spawn`, and gives a `Task` you can keep and cancel.
- There is no `coroutine` library and no `async`. A function that waits is an ordinary
  function, and the host pauses and resumes it.

Patina has no `task.delay`. A call scheduled for later is refused, because code waits
where it stands:

```patina fails=P0861
actor Countdown {
    var left = 3

    fn tick_down() {
        left -= 1
    }

    on start {
        after(1s, then: tick_down)
    }
}
```

[Waits and tasks](waits-and-tasks.md) covers `wait first`, waiting for events and
cancelling.

## Scripts and ModuleScripts become units and files

| Luau | Patina |
|---|---|
| a `Script` | a unit: `actor` on the toy, `component` in Manifold, `script` on Bevy |
| the script's top-level `local`s | the unit's `var`s, and `let` settings |
| code at the top of a Script | `on start { … }` |
| a ModuleScript's functions | `fn`s at the top of a file |
| `require(script.Parent.Prices)` | nothing: every file of a mod shares one namespace |
| a ModuleScript shared between games | another mod's `pub` items, used as a dependency ([Mods](mods.md)) |
| `setmetatable` classes | structs with functions, and traits for shared behaviour |
| `script.Parent.Door`, a script beside this one | `needs door: Door`, for a unit on the same carrier |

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

A struct takes the place of a metatable class. Its functions read its fields and change
nothing; state that changes lives in a unit's vars.

```patina
struct Weapon {
    name: string
    damage: int

    fn hit(armour: int) -> int => max(damage - armour, 0)
}

actor Armoury {
    var dealt = 0

    on start {
        let sword = Weapon(name: "sword", damage: 7)
        dealt += sword.hit(3)
        print("the {sword.name} deals {dealt}")
    }
}
```

- A struct is built with every field labelled: `Weapon(name: "sword", damage: 7)`.
- There is no inheritance. Types share behaviour by offering a trait
  ([Traits](traits.md)).
- Patina has no instance tree to walk. A unit reaches a unit on its own carrier through
  `needs`, and a host gives handles for the rest. [Units and state](units-and-state.md)
  explains units and carriers.

## pcall becomes fails and match

| Luau | Patina |
|---|---|
| a function that may call `error` | `fn buy(price: int) -> int fails BuyError` |
| `error("too poor")` | `fail .too_poor(need: 2)` |
| `local ok, result = pcall(buy, 5)` | `match buy(5) { … }` |
| `pcall` and a fallback value | `buy(5) ?? 0` |
| letting the error pass up | `try buy(5)` |
| a runtime error, such as indexing `nil` | a fault: the whole run is undone and reported |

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

- The reasons are an enum, so a `match` names each one, and the compiler checks that
  none is missed.
- `buy` lowered `stock` before it failed. The failure undid that, so `stock` is still 1.
  After a `pcall` in Luau, `stock` would stay lowered.
- A caller must handle a call that can fail. Dropping the result is an error.

[Failure](failure.md) covers `try`, `??` and faults.

## DataStores become the host's saved state

Patina has no data store API. Keeping state between sessions is the host's job, and a
var says it wants that with a host's word. On the toy, `saved` asks the host to load
the var before each run and store it after:

```patina
actor Profile {
    saved var coins = 0

    on start {
        coins += 10
        print("coins: {coins}")
    }
}
```

Run it twice with `patina run` and the second run prints `coins: 20`. The toy kept
`coins` in its store between the two runs.

- There is no `GetAsync`, no retry loop and no key to build. The host loads and saves.
- In Manifold, a player's data goes in a component every player carries, and component
  vars are saved by name. Its documentation says what it keeps and where.
- Vars are kept by name. When you edit a script while the game runs, a var keeps its
  value if its name and type stay the same ([Units and state](units-and-state.md)).

## RemoteEvents belong to the host

The language has no client and no server. A host that has both declares where code runs.
In Manifold, client code sends a request, and a component hears it with
`on request buy(player: Player, …)`. The engine fills in the real sender and limits how
often each player sends. State reaches players through `sync var`. In place of
`Players.PlayerAdded`, a world component hears `player_joined`. None of that builds on
the toy, so this page shows no example. See Manifold's
[events reference](https://github.com/Manifold-Game/patina-manifold/blob/main/docs/reference/events.md#requests)
and [docs.manifold.quest](https://docs.manifold.quest/).

## Five things that will surprise you

### Lists count from 0

`items[0]` is the first item, and `items[items.count]` is past the end. Reading an item
gives an optional, and the compiler makes you say what happens when it is `none`.
Writing to a place past the end is a fault, which undoes the run.

### A list is copied, not shared

A Luau table assigned to a second name is the same table. A Patina list, map or struct
is a value: `var b = a` makes a copy, and changing `b` leaves `a` alone.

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

### Nothing is truthy

A condition must be a `bool`, and only a `T?` may be `none`. `if target then` becomes
`if let who = target`, and `if alive then` needs `alive` to be a `bool`. Luau treats
every value but `nil` and `false` as true. In Patina only a `bool` is a condition.

```patina fails=P0301
actor Guard {
    var target: string? = none

    on tick {
        if target {
            print("halt")
        }
    }
}
```

### A failed call leaves no trace

What a function changed before it failed is undone, with the events it raised. You don't
clean up after a failure by hand.

### `emit` doesn't call handlers

Handlers run after the emitting code ends, in the order events were raised, never nested
inside each other. Code after an `emit` still sees the world as it was.

## Where to go next

- [Getting started](getting-started.md): build the toolchain and run a script.
- [Units and state](units-and-state.md): what replaces a Script, and what the host keeps.
- [Values and types](values-and-types.md): `int`, `float`, quantities and text.
- [Waits and tasks](waits-and-tasks.md) and [Events](events.md): the two places Roblox
  habits need the most care.
- [Effective Patina](effective-patina.md): how experienced Patina code is written.

## In the reference

- [Types](../reference/types.md): numbers, optionals, lists, maps and structs
- [Statements](../reference/statements.md): `if`, `match`, loops and `defer`
- [Expressions](../reference/expressions.md): operators, calls and labels
- [Items](../reference/items.md): units, settings, vars, functions and structs
- [Failure](../reference/failure.md): `fails`, `try`, `??` and what a failure undoes
- [Events and handlers](../reference/events.md)
- [Waits and tasks](../reference/waits-and-tasks.md)
- [Modules](../reference/modules.md): a mod's files and namespace
- [A host's words](../reference/host-words.md): how `actor`, `saved` and `on tick` come from the host
- [Error codes](../reference/errors/README.md)
