# Statements

A body (a handler's, a function's) is a block of statements in `{ }`, one per line or
separated by `;`. Things are worked out left to right as written, and nothing else runs
between two lines of a run: no other code sees a run half done.

## Locals

`let name = value` declares a local that never changes; `var name = value` one that may.
A type may be written (`var best: int? = none`). A local can't reuse the name of a
member of its component, and neither can a parameter, a loop's name or an `if let`
name, so a bare name always means one thing.

```patina
component Scorer {
    var total = 0

    on use(by: Player) {
        let base = 10
        var bonus = 0
        if total > 100 { bonus = 5 }
        total += base + bonus
    }
}
```

## Assignment

`place = value` replaces what a place holds; `+=`, `-=`, `*=` and `/=` change it by a
value. There is no `++` or `--`. In `x op= e`, `e` is worked out first, then `x` is read
and changed. A place is a local declared with `var`, one of the component's own vars, a
list's item (`xs[i]`), a map's entry (`m[k]`, `m[k, or: 0]`) or a block's property
(`block.stage`). `x /= 2` on an `int` is an error: use `x = x div 2`.

## `if`

`if condition { … } else if … { … } else { … }`. The condition is a `bool`; there is no
truthiness. An `if` with an `else` can be a value ([Expressions](expressions.md#if-and-match-as-values)).

`if let name = optional { … } else { … }` runs the first block when the value is there,
with `name` holding it. `if let name: Type = value` runs it when the value is of that
type, or carries the components named: `if let p: Player with Purse = who`. A trait
alone binds the thing on the entity that offers it: `if let f: Freezable = who` runs
when `who` offers `Freezable`, with `f` the thing.

```patina
component Purse {
    var balance = 0

    pub fn add(n: int) {
        balance += n
    }
}

component Fountain {
    var wishes = 0

    on use(by: Player) {
        if let p: Player with Purse = by {
            p.Purse.add(1)
        } else if wishes > 10 {
            by.tell("The fountain is tired.")
        } else {
            wishes += 1
        }
    }
}
```

`if mod pumps { … } else { … }` runs its block when the optional dependency `pumps` is
loaded, and its `else` when it isn't; the dependency's names exist only in the first
block. Whether it loaded is the engine's answer for the load
([Mods and dependencies](mods.md#dependencies)), which only the server is given: in a
`predicted` handler an `if mod` goes in `server { }` (P0835).

## `match`

`match value { arms }` runs the first arm whose pattern fits. An arm is
`pattern => expression` or `pattern => { statements }`, and may add `where condition`.
A `match` covers every case: an enum's every case, a `bool`'s two, an optional's `none`,
or `else` for the rest. `else => {}` says the rest do nothing. A match on another mod's
enum always needs `else`, so that mod can add a case. The quick fix "Add the missing arms"
writes one arm for each case not covered.

| Pattern | Fits |
|---|---|
| `.case`, `Enum.case` | that case |
| `.case(a, _, count: n)` | that case, its values by position (`_` skips one, a label picks one) |
| `none` | a missing value |
| `else` | anything not fitted above |
| `_` | anything, as one of a case's values |
| `3`, `true`, `"red"` | that literal |
| `name: Type`, `Type`, `Entity with C` | a value of that type, named in the arm |
| `name` | anything, named in the arm |

Matching on a name narrows it in each arm, and a `match` on a function that can fail
takes its success as a type arm ([Failure](#fail)).

```patina
enum Weather { clear, rain(heavy: bool), storm }

component Forecast {
    var umbrellas = 0

    on use(by: Player) {
        let w = Weather.rain(heavy: true)
        match w {
            .clear => by.tell("Clear skies.")
            .rain(heavy) where heavy => { umbrellas += 2 }
            .rain(_) => { umbrellas += 1 }
            .storm => by.tell("Stay inside.")
        }
    }
}
```

## Loops

`for name in list { … }` runs once for each item; `for key, value in map { … }` for each
entry; `for n in a..b { … }` for each whole number from `a` to `b`, both in (none when
`b` is below `a`). A loop goes over the list as it was when it began, so changing the
list (or despawning what's in it) inside the loop is safe. A type after the loop's name
skips the items that don't match it: `for foe: Entity with Health in found` runs only for
the entities that carry `Health`. The filter names the type of the list's items, or
`Entity` with components when they are entities (P0906). A trait works where a component
does: over entities, `for f: Freezable in found` runs for those that offer it, `f` the
thing on each that does, and `for e: Entity with Freezable in found` the same with
`e.Freezable` the thing.

`while condition { … }` runs while the condition holds. A `while` that nothing in it can
end (nothing inside changes what its condition reads) is an error (P0821). One none of
whose turns waits is a warning (P0890), where a wait could stand: all its turns run in
one tick, so a loop that waits for something should pause, and one that counts reads
better as a `for`. `break` leaves the innermost loop and `continue` goes to its next
turn. There is no `loop`, C-style `for` or `repeat`; fuel metering stops any loop that
runs too long, and the rest of the world keeps running.

```patina warns=P0890
component Countdown {
    var shown: [int] = []

    on use(by: Player) {
        for n in [3, 2, 1] {
            shown.add(n)
        }
        var left = 5
        while left > 0 {
            left -= 1
            if left == 2 { continue }
            if left == 0 { break }
        }
    }
}
```

A `for` over a list may `wait` inside it, and goes on over the list as it was when it
began; over a list of entities or things, or over a map, it may not
([Waits and tasks](waits-and-tasks.md)).

## `return`

`return` leaves the function, with a value when it gives one (`return total`). A body in
`{ }` gives its result only with `return`: ending it with a bare value is an error, with a
quick fix. Early exit is `if … { return }`; there is no `guard`.

## `fail`

A function declared `fails E` stops with a reason by `fail .reason`, and everything it
did is undone. Its caller must handle the failure, in one of three ways:

- `match` every case, with the success as a type arm (`n: int =>`);
- `?? fallback`, as for `none` (`?? return`, `?? 0`, `?? fail .other_reason`);
- `try f()`, which passes the failure up unchanged, in a function that `fails` with the
  same enum.

`if let x = f()` takes the success alone. Dropping the result is an error. Event
handlers can't fail; they handle failures themselves.

```patina
enum Refusal { closed, too_poor }

component Toll {
    let open = true
    let fee = 3
    var collected = 0

    fn charge(purse: int) -> int fails Refusal {
        if !open { fail .closed }
        if purse < fee { fail .too_poor }
        return fee
    }

    fn charge_all(purse: int) -> int fails Refusal {
        let paid = try charge(purse)
        return paid
    }

    on use(by: Player) {
        match charge(10) {
            paid: int => { collected += paid }
            .closed => by.tell("The gate is closed.")
            .too_poor => by.tell("You can't pay.")
        }
        collected += charge_all(5) ?? 0
    }
}
```

A failure that is handled undoes the failed call together with the work of its
arguments. A run that fails without a handler (a value that had to be there and wasn't,
an `int` that overflowed, an engine refusal) is undone whole and reported with its line.

## `emit`

`emit name` or `emit name(values)` raises one of the component's events. Handlers run
after the emitting run, never inside it ([Events](events.md)).

## `defer`

`defer { … }` runs its block when the block it is written in ends, however it ends: a
`return`, reaching the end, a `break`, or being stopped while it waits (a cancelled task,
a lost `wait first` arm, a resume that failed). An entity that unloads stops nothing: its
paused calls go on when it's back ([Waits and tasks](waits-and-tasks.md#away-then-back)).
It counts only once reached, several run last first, and in a loop each turn's runs at
the end of that turn. A `defer` can't wait, and `return` and `fail`
are errors inside one. If the function fails, the undo covers its defers too.

```patina
component Forge {
    var busy = false
    var made = 0

    pub fn make() {
        busy = true
        defer { busy = false }
        wait 2s
        made += 1
    }
}
```

## `server`

`server { … }` in predicted code runs only on the server ([Events](events.md#predicted-handlers)).

## Other statements

`wait …` and `start f()` are covered in [Waits and tasks](waits-and-tasks.md). Any
expression may stand as a statement (a call). `print(…)`, `print.warn(…)` and
`print.error(…)` write a line to the script log with the file and line; text printed
shows its key and its arguments.
