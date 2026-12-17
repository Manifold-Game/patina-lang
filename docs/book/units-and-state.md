# Units and state

Patina code lives in units: the toy host's `actor`, Manifold's `component`, Bevy's
`script`. In this chapter you declare units, give them state with `var` and settings
with `let`, and keep state between runs. You also learn who may change a var, and how
the compiler wants things named.

## Units hold your code

A **unit** is a declaration that holds state and the code that works on it. The word
that declares it is the host's. On the toy host it is `actor`:

```patina
actor Lamp {
    let brightness = 0.8     // a setting: the host tunes it, code reads it
    var lit = false          // a var: state that changes
    var switched = 0

    on start {               // a handler: code the host runs
        flip()
    }

    fn flip() {              // a function
        lit = !lit
        switched += 1
    }
}
```

- `Lamp` is the unit's name. A unit's name is Capitalized, like every type's.
- The things inside are its **members**: settings, vars, events, functions and handlers.
- Members are used by their bare names: `lit`, not `self.lit`.

Each host has its own words for units. The language inside them is the same.

| Host | Declares a unit with | Runs its code for |
|---|---|---|
| Toy | `actor` | one copy of each actor |
| Manifold | `component` (and `block`, `item` and others) | each entity that has the component |
| Bevy | `script` | each entity that has the script |

The [Hosts](hosts.md) chapter covers what else each host adds. Manifold's kinds of unit
are in [the Manifold docs](https://docs.manifold.quest/).

## One copy, or one per carrier

A unit's code always runs on a copy of the unit's state. How many copies there are is
the host's choice.

- **A host of singletons**, such as the toy, has one copy of each unit. The toy's
  `Lamp` has one `lit`.
- **A host of instances**, such as Manifold or Bevy, gives each entity its own copy. Ten
  lamps in a level are ten copies, each with its own `lit`.

The thing a copy belongs to is its **carrier**: on Manifold and Bevy, an entity. Your
code reads the same either way. You write `lit = !lit`, and the host runs it on the
right copy.

## Vars hold state

`var name = value` declares state. A var changes while the game runs, and the host keeps
it with the copy.

```patina
actor Scoreboard {
    var score = 0                 // an int, from its starting value
    var leader = "nobody"         // a string
    var best: int? = none         // the type is written: `none` says nothing
    var names: [string] = []      // and so is an empty list's

    on start {
        score += 10
        best = score
        names.add("ada")
        leader = names.first ?? "nobody"
    }
}
```

- A var takes its type from its starting value. `var score = 0` is an `int`, and it
  stays one: `score = "ten"` is an error.
- When the starting value is `none` or empty, write the type after the name.
- A local or a parameter can't reuse a member's name (P0202). A bare name always means
  one thing.

A var's starting value is a value written out: a number, a quantity, a bool, text, an
enum case, `none`, a list such as `[]` or `[5, 8]`, or an empty map `[:]`. A calculation
or another member is not allowed (P0409):

```patina fails=P0409
actor Torch {
    let fuel = 60s
    var left = fuel
}
```

Start the var at a written-out value, and set it in code:

```patina
actor Torch {
    let fuel = 60s
    var left = 0s

    on start {
        left = fuel
    }
}
```

Why this rule? Starting values are known when the mod loads, before any code runs. That
lets a host make a fresh copy of a unit at any moment. It also matters when you save an
edit while the game runs. A host that swaps code live keeps each var's value by its
name, and a var you added starts at its starting value. To rename a var and keep its
value, write its old name after `was`: `var load = 0.0 was items_on_belt`.

## Settings are tuned, not changed

`let name = value` in a unit declares a **setting**: a value the host may tune for each
copy, which code reads and never changes.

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

- A comment at the end of a setting's line is its tooltip, where a host shows settings
  to tune.
- A range as the type bounds the setting. `density` is a `float` from 0 to 0.2, and
  `level` an `int` from 1 to 10.
- How a setting is tuned is the host's. Manifold shows it in an inspector for each
  placed thing.

Code that changes a setting is an error:

```patina fails=P0323
actor Door {
    let locked = true

    on start {
        if locked {
            locked = false
        }
    }
}
```

If a value changes while the game runs, make it a `var`. Because code never changes a
setting, the value a designer tunes is the value your code reads.

Inside a body, `let` and `var` declare locals. A local `let` never changes (P0309), and a
local `var` may:

```patina
actor Scorer {
    var total = 0

    on tick {
        let base = 10
        var bonus = 0
        if total > 100 { bonus = 5 }
        total += base + bonus
    }
}
```

## Keep state with the host's modifiers

A **modifier** is a host word written before a declaration that says more about it.
Most often it stands before a `var`. The toy has `saved`: the host keeps the var in its
store, so the next run starts from the value the last run left.

```patina
actor Visitor {
    saved var visits = 0       // the host keeps it between runs
    var this_run = 0           // starts again at 0 each run

    on start {
        print("visits so far: {visits}")
    }

    on tick {
        visits += 1
        this_run += 1
    }

    fn total() -> int {
        return visits
    }
}
```

Running it twice on the toy for two ticks each time
(`patina run <folder> Visitor.total --ticks 2`) prints this. The `=` line is the value
`total()` gave, and the `store` lines are what the toy kept:

```text
visits so far: 0
= 2
store Visitor--version = 1
store Visitor.visits = 2
```

```text
visits so far: 2
= 4
store Visitor--version = 1
store Visitor.visits = 4
```

The toy's store keeps plain values: numbers, quantities such as `0cm`, bools, strings
and enums, and structs, optionals, lists and maps made of them. Each comes back exactly
as it was saved.

```patina
actor Plant {
    saved var height = 0cm
    saved var name = "sprout"
    saved var watered = false
}
```

A value that only means something while the script runs can't be kept, because the
next run couldn't use it. A `Task` is one: it is a call paused in this run. A `saved`
var of such a type is refused:

```patina fails=P0987
actor Waiter {
    saved var job: Task? = none
}
```

Each host names its own modifiers, and each word stands for one of the language's
mechanisms:

| Host | Modifier | Means |
|---|---|---|
| Toy | `saved var` | the host keeps the var between runs |
| Toy | `sole struct` | a struct that is never copied, only handed over: see [Unique values](unique-values.md) |
| Manifold | `sync var` | the var's value reaches the players' machines |
| Manifold | `client`, `predicted`, `unique` and others | see [the Manifold docs](https://docs.manifold.quest/) |
| Bevy | none | |

A modifier is a word only where it stands. The toy also reserves `saved`, so you can't
name a local `saved` on the toy. See [Hosts](hosts.md).

## Who may change a var

Any code in the mod can read a var. Only the unit's own code can change it. Another
unit asks it to, by calling one of its `pub fn`s:

```patina
actor Health {
    var current = 10

    pub fn hurt(damage: int) {
        current -= damage
    }
}

actor Spikes {
    needs health: Health

    on tick {
        health.hurt(2)
    }
}
```

`needs health: Health` says `Spikes` works with the `Health` on the same carrier, reached
as `health`. Changing `health.current` from `Spikes` directly is an error:

```patina fails=P0213
actor Health {
    var current = 10
}

actor Spikes {
    needs health: Health

    on tick {
        health.current -= 2
    }
}
```

This keeps each unit in charge of its own rules. If `current` goes wrong, the code that
changed it is in `Health`. A `pub var` opts out: any unit of the same mod may change
it, and other mods may only read it (when its unit is `pub` too).

```patina
actor Purse {
    pub var coins = 0
    var spent = 0

    pub fn spend(amount: int) -> bool {
        if coins < amount { return false }
        coins -= amount
        spent += amount
        return true
    }
}

actor Shop {
    needs purse: Purse
    let price = 3

    on tick {
        purse.coins += 2
        if purse.spend(price) {
            print("Sold one. {purse.coins} coins left.")
        } else {
            print("Not enough yet: {purse.coins} coins.")
        }
    }
}
```

Two ticks on the toy print:

```text
Not enough yet: 2 coins.
Sold one. 1 coins left.
```

| Who | Reads a `var` | Changes a `var` | Changes a `pub var` |
|---|---|---|---|
| its own unit | yes | yes | yes |
| another unit of the mod | yes | through a `pub fn` or `internal fn` | yes |
| another mod | a `pub var` only | through a `pub fn` | no |

Functions follow the same idea. A plain `fn` is called only by its own unit (P0214).
An `internal fn` is called by any unit of its mod, and a `pub fn` by other mods too. The
[Functions](functions.md) chapter has the rest, and [Mods](mods.md) covers what crosses
between mods.

## Names say what a thing is

The case of a name's first letter says whether it is a type or a value. The compiler
enforces it.

| Capitalized | lowercase |
|---|---|
| units (`actor Lamp`), structs, enums, traits | vars, settings, locals, parameters |
| type aliases | functions, events, fields, enum cases |

So `Lamp` is always a type and `lit` always a value. The compiler checks only the first
letter. By convention, multi-word types use `CamelCase` and values use
`snake_case`.

```patina fails=P0405
actor Counter {
    var Clicks = 0

    on start {
        Clicks += 1
    }
}
```

The fix is `var clicks = 0`. A type named in lowercase, such as `actor treasureChest`,
is P0401.

A few more rules apply to names:

- A name that code reads bare can't be a keyword, such as `fn`, `let` or `return`.
  Fields, parameters and enum cases may be any word, since they are written as labels
  or after a `.`.
- A host's words, such as `tick`, are names everywhere else: `let tick = 1` is a local
  on the toy. A host's word is known by where it stands, so a host can add words later
  without breaking your scripts.
- A host can also reserve words, which no name may be. The toy reserves `actor` and
  `saved` (P0101).

## In the reference

- [Items: units, settings and vars](../reference/items.md#units)
- [Statements: locals](../reference/statements.md#locals)
- [A host's words: kinds and modifiers](../reference/host-words.md)
- [Lexical structure: names and words of the language](../reference/lexical.md#names)
- [Writing a host: instances](../hosts.md#instances)
- [Error codes](../reference/errors/README.md): P0101, P0202, P0213, P0214, P0309, P0323,
  P0401, P0405, P0409, P0987
