# Coming from Python

This page maps what you know from Python onto Patina. You will be able to read a Patina
script with Python eyes. You will also know the five places where a Python habit leads
you wrong.

## Who this page is for

You write Python: game scripts, Pygame or Ren'Py projects, tools, or Python at work. You
know functions, classes, dicts, exceptions and perhaps `async`. You don't need to know a
typed language.

The examples run on the **toy host**, the small test host this book uses. Its words are
`actor` for a unit of game logic, `on tick`, `saved`, `print(…)` and `clock.now()`.
[Getting started](getting-started.md) sets it up. Another host has other words for the
same ideas; the [Hosts](hosts.md) chapter shows how to read them.

## Side by side

| Python | Patina | Notes |
|---|---|---|
| `# comment` | `// comment` | `#` is not a comment |
| a block by indentation | a block in `{ }` | indentation is style, and the formatter sets it |
| `x = 3`, a new name | `let x = 3`, or `var x = 3` to change it later | a name is declared before it is used |
| `def add(a, b):` | `fn add(a: int, b: int) -> int { … }` | parameters always say their types |
| `class Shop:` with `self.stock` | `actor Shop { var stock = 3 }` | members by their bare name, no `self.` |
| `@dataclass class Pos` | `struct Pos { x: int, y: int }` | |
| `class Phase(Enum)` | `enum Phase { waiting, playing }` | a case may carry values |
| `None` | `none`, only in an optional `T?` | [surprise 2](#2-none-lives-only-in-optionals) |
| `True`, `False` | `true`, `false` | |
| `and`, `or`, `not` | `&&`, `\|\|`, `!` | |
| `f"hp {hp}"` | `"hp {hp}"` | every string literal puts values in with `{…}` |
| `7 / 2` is `3.5` | `7 / 2` is `3.5` | the same |
| `7 // 2` is `3` | `7 div 2` is `3` | `//` starts a comment |
| `len(xs)`, `len(s)` | `xs.count`, `s.length` | |
| `xs.append(v)` | `xs.add(v)` | |
| `[x * 2 for x in xs]` | `xs.map(x => x * 2)` | |
| `[x for x in xs if x > 3]` | `xs.filter(x => x > 3)` | |
| `lambda x: x * 2` | `x => x * 2` | |
| `for i in range(n):` | `for i in 0 until n { … }` | `1..10` counts 1 to 10, both ends in |
| `{}`, `d.get(k, 0)` | `[:]`, `d[k] ?? 0` | [surprise 4](#4-dicts-split-into-maps-and-structs) |
| `raise`, `try` / `except` | `fail`, `fails`, then `match`, `??` or `try` | [surprise 3](#3-failures-are-declared-and-undone) |
| `await asyncio.sleep(2)` | `wait 2s` | no `async` keyword: [surprise 5](#5-waiting-is-a-line-not-a-coroutine) |
| `import helpers` | nothing: a mod's files share one namespace | `import` names another mod's items |
| `x += 1` | `x += 1` | no `++`, as in Python |

Here is a Python class and the Patina unit that does the same work:

```python
class Shop:
    def __init__(self):
        self.stock = 3
        self.sold = 0

    def sell(self, count):
        if self.stock < count:
            return False
        self.stock -= count
        self.sold += count
        return True
```

```patina
actor Shop {
    var stock = 3
    var sold = 0

    fn sell(count: int) -> bool {
        if stock < count {
            return false
        }
        stock -= count
        sold += count
        return true
    }

    on start {
        if sell(2) {
            print("sold 2, {stock} left")
        }
    }
}
```

- Braces mark each block, and a newline ends a statement. There are no colons after
  `if` or `fn`.
- `stock` is read and changed by its bare name. Writing `self.stock` is an error
  (P0204): `self` only passes the whole unit on.
- There is no `__init__`. Each `var` starts at the value written beside it, and the host
  runs `on start` once for each copy of the unit.
- `sell` says its parameter's type and its result's (`-> bool`). Locals inside a body
  need no types: `let left = stock - 1` is an `int`.

> [!NOTE]
> `//` is a comment in Patina, so `half = 7 // 2` builds and sets `half` to `7`. The
> compiler gives no warning: the rest of the line is a comment. Write `7 div 2` for
> whole-number division.

## Five surprises

### 1. Types are checked when you save

Python finds a wrong type when the line runs. Patina finds it when you save, before the
game runs the code. Types are inferred from starting values, so you rarely write one,
but each name keeps its type for good:

```patina fails=P0301
actor Greeter {
    var name = "ada"

    on start {
        name = 3
    }
}
```

The compiler reports ``P0301 `name` must be a string, but this is an int``.

- **No truthiness.** A condition is a `bool`. `if sightings.count { … }` is P0301 too:
  write `if sightings.count > 0`.
- **Empty collections say their type.** `var queue: [string] = []` and
  `var scores: [string: int] = [:]`. So does a var that starts at `none`:
  `var best: int? = none`. Every other var takes its type from its value.
- **An `int` is 64 bits.** Python's integers grow without limit. A Patina `int` that
  overflows is a fault, which stops the run at that line, the same in every build.
- **A float never quietly becomes an int.** `round(x)`, `floor(x)` or `ceil(x)` make one.

Type hints in Python are notes a checker may read. In Patina the types are the
language. The compiler uses them to make fast code, and to keep saved state across your
edits ([Values and types](values-and-types.md)).

### 2. `none` lives only in optionals

In Python any name may hold `None`, and you find out when an attribute lookup fails.
In Patina only an optional, written `T?`, can be `none`. Anything that might be missing
gives one: `xs.first`, `xs[i]`, `m[k]`. You read an optional in a way that says what
happens when it is missing:

```patina
actor Scores {
    var best: [string: int] = [:]
    var shown = 0

    on start {
        best["ada"] = 12
        shown = best["ada"] ?? 0
        if let bo = best["bo"] {
            print("bo has {bo}")
        } else {
            print("no score for bo")
        }
    }
}
```

- `??` gives a fallback, like Python's `d.get(k, 0)` or `x or default`. The fallback may
  be `return` to leave early.
- `if let` runs its block only when the value is there, with the value named.
- `v?.points` reads through an optional and gives `none` when it is missing.

Using an optional as if it were there is an error at save, not a crash later:

```patina fails=P0311
actor Scores {
    var best: [string: int] = [:]

    on start {
        best["ada"] = 12
        let next = best["ada"] + 1
    }
}
```

The compiler reports ``P0311 `+` doesn't work on an int? and an int``.

### 3. Failures are declared, and undone

Python raises an exception, and any caller up the stack may catch it, or none. A
Patina function that can fail says so in its signature, with an enum of reasons. Every
caller must handle it (P0703).

Python also leaves behind what a function changed before it raised:

```python
class Bank:
    def take(self, n):
        self.balance -= n
        self.withdrawals += 1
        if self.balance < 0:
            raise ValueError("short")   # balance is already negative
        return self.balance
```

In Patina a function that fails leaves no trace:

```patina
enum NoFunds { short }

actor Bank {
    var balance = 10
    var withdrawals = 0

    fn take(n: int) -> int fails NoFunds {
        balance -= n
        withdrawals += 1
        if balance < 0 {
            fail .short
        }
        return balance
    }

    on start {
        let a = take(4) ?? -1
        print("took 4: {a}, balance {balance}, withdrawals {withdrawals}")
        let b = take(20) ?? -1
        print("took 20: {b}, balance {balance}, withdrawals {withdrawals}")
    }
}
```

On the toy host, `on start` prints:

```text
took 4: 6, balance 6, withdrawals 1
took 20: -1, balance 6, withdrawals 1
```

- `fails NoFunds` is part of the signature, so a reader sees every way the call can go.
- `fail .short` stops the function with that reason.
- The caller handles it with `??` here. It may also `match` each reason, pass it up with
  `try`, or take only the success with `if let`.
- The failed call's changes to `balance` and `withdrawals` are undone, though the
  caller handled the failure.

A mistake the code didn't foresee, such as an overflow, is a **fault**. It is like an
uncaught exception, except that the whole run is undone and the game keeps running. The
host reports the line. [Failure](failure.md) covers both.

### 4. Dicts split into maps and structs

A Python dict does two jobs. It is a record with known keys (`{"name": "Ada", "hp": 10}`),
and it is a collection keyed by data (`scores[player]`). Patina has a type for each:

- a **struct** for a record whose fields you know when you write the code;
- a **map**, `[K: V]`, for entries whose keys come from the running game.

```patina
struct Player {
    name: string
    hp: int = 10
}

actor Roster {
    var players: [string: Player] = [:]

    on start {
        players["ada"] = Player(name: "Ada")
        players["bo"] = Player(name: "Bo", hp: 3)
        for key, p in players {
            print("{key}: {p.name} has {p.hp}")
        }
    }
}
```

- A struct is built with every field labelled, and a field with a default may be left
  out. A misspelt field is an error at save, not a `KeyError` at run time.
- A map has one key type and one value type. Keys are `int`s, `string`s or enum cases.
- A map keeps the order its keys were added in, like a Python 3.7 dict.
- `m[k, or: 0] += 1` counts into a missing key, as a `defaultdict(int)` does.
- Lists, maps and structs are values: assigning one copies it, so two names never share
  one. Python's two-names-one-list surprise can't happen.
- A struct's field isn't changed on its own: `players["bo"].hp -= 1` is an error
  (P0310). Build the new value and assign it whole:
  `players["bo"] = Player(name: "Bo", hp: 2)`.

[Collections](collections.md) and [Structs and enums](structs-and-enums.md) cover them.

### 5. Waiting is a line, not a coroutine

In Python, code that waits is a generator or an `async def`, and every caller must
`await` it. In Patina, `wait 2s` pauses the code it stands in. The rest of the game runs
on. There is no `async`: a function that waits is an ordinary function.

```python
async def open_slowly(door):
    print("opening")
    await asyncio.sleep(2)
    door.open = True
```

```patina
actor Door {
    var open = false

    fn open_slowly() {
        print("opening at tick {clock.now()}")
        wait 2s
        open = true
        print("open at tick {clock.now()}")
    }

    on start {
        start open_slowly()
    }
}
```

Run on the toy host, which steps ten ticks a second, it prints:

```text
opening at tick 0
open at tick 20
```

- Calling a function that waits makes the caller wait too. No keyword marks the call.
- `start open_slowly()` runs it alongside instead, like `asyncio.create_task`, and gives
  a `Task` you can keep and `cancel()`.
- `wait until aboard >= 4` pauses until a condition holds, and `wait opened` until an
  event is raised.
- Nothing else runs between two lines of a run, so there are no races and no locks.
- A paused call is kept with the game's state, so a saved game keeps it. An edit that
  leaves the function's waits and locals alone carries it on in the new code.

[Waits and tasks](waits-and-tasks.md) covers all the forms.

## Where to go next

- [Getting started](getting-started.md): build the toolchain and run a script.
- [Units and state](units-and-state.md): what replaces a class, and what the host keeps.
- [Values and types](values-and-types.md): `int`, `float`, quantities, `string` and `text`.
- [Collections](collections.md): lists, maps and ranges in place of lists and dicts.
- [Failure](failure.md): `fails` and undoing, the biggest change from exceptions.
- [Effective Patina](effective-patina.md): how experienced Patina code is written.

## In the reference

- [Lexical structure](../reference/lexical.md): comments, lines and literals.
- [Types](../reference/types.md): numbers, optionals, lists, maps and conversions.
- [Items](../reference/items.md): units, functions, structs and enums.
- [Statements](../reference/statements.md): locals, `if`, `match` and loops.
- [Expressions](../reference/expressions.md): operators, calls and closures.
- [Failure](../reference/failure.md): `fails`, `fail`, `try`, `??` and what a failure
  undoes.
- [Waits and tasks](../reference/waits-and-tasks.md): `wait`, `start` and `Task`.
- [Error codes](../reference/errors/README.md): every error with an example and its fix.
