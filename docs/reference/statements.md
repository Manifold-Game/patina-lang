# Statements

A body (a handler's, a function's) is a block of statements in `{ }`, one per line or
separated by `;`. Things are worked out left to right as written, and nothing else runs
between two lines of a run: no other code sees a run half done.

## Locals

`let name = value` declares a local that never changes (P0309); `var name = value` one
that may. A type may be written (`var best: int? = none`). A local can't reuse the name
of a member of its unit, and neither can a parameter, a loop's name or an `if let` name
(P0202), so a bare name always means one thing.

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

## Assignment

`place = value` replaces what a place holds; `+=`, `-=`, `*=` and `/=` change it by a
value. There is no `++` or `--`. In `x op= e`, `e` is worked out first, then `x` is read
and changed. A place is a local declared with `var`, one of the unit's own vars, a
list's item (`xs[i]`) or a map's entry (`m[k]`, `m[k, or: 0]`); anything else is P0310.
A struct's field is not a place: `pet.hunger += 1` is P0310, and the struct is changed
whole, `pet = Pet(name: pet.name, hunger: pet.hunger + 1)`
([Structs](items.md#structs)). `x /= 2` on an `int` is an error: use `x = x div 2`
(P0304).

## `if`

`if condition { … } else if … { … } else { … }`. The condition is a `bool`; there is no
truthiness. An `if` with an `else` can be a value
([Expressions](expressions.md#if-and-match-as-values)).

`if let name = optional { … } else { … }` runs the first block when the value is there,
with `name` holding it. `if let name: Type = value` runs it when the value is of that
type: the success of a call that can fail ([Failure](failure.md)), or on a host with
handles, a carrier of a narrower kind or one carrying the units named.

```patina
actor Fountain {
    var wishes = 0
    var last: string? = none

    on tick {
        if let who = last {
            print("{who} made a wish.")
        } else if wishes > 10 {
            print("The fountain is tired.")
        } else {
            wishes += 1
        }
    }
}
```

## `match`

`match value { arms }` runs the first arm whose pattern fits. An arm is
`pattern => expression` or `pattern => { statements }`, and may add `where condition`.
A `match` covers every case (P0712): an enum's every case, a `bool`'s two, an optional's
`none`, or `else` for the rest. `else => {}` says the rest do nothing. A match on
another mod's enum always needs `else` (P0715), so that mod can add a case. The quick
fix "Add the missing arms" writes one arm for each case not covered.

| Pattern | Fits |
|---|---|
| `.case`, `Enum.case` | that case |
| `.case(a, _, count: n)` | that case, its values by position (`_` skips one, a label picks one) |
| `none` | a missing value |
| `else` | anything not fitted above |
| `_` | anything, as one of a case's values |
| `3`, `true`, `"red"` | that literal |
| `name: Type`, `Type` | a value of that type, named in the arm |
| `name` | anything, named in the arm |

Matching on a name narrows it in each arm, and a `match` on a call that can fail takes
its success as a type arm ([Failure](failure.md#handling-a-failure)).

```patina
enum Weather { clear, rain(heavy: bool), storm }

actor Forecast {
    var umbrellas = 0

    on start {
        let w = Weather.rain(heavy: true)
        match w {
            .clear => print("Clear skies.")
            .rain(heavy) where heavy => { umbrellas += 2 }
            .rain(_) => { umbrellas += 1 }
            .storm => print("Stay inside.")
        }
        let roll = 3
        match roll {
            1 => print("one")
            2 => print("two")
            else => print("many")
        }
    }
}
```

## Loops

`for name in list { … }` runs once for each item; `for key, value in map { … }` for each
entry; `for n in a..b { … }` for each whole number from `a` to `b`, both in (none when
`b` is below `a`). A loop goes over the list as it was when it began, so changing the
list inside the loop is safe. A type after the loop's name skips the items that don't
match it: on a host with handles, `for e: Entity with Health in found` runs only for the
entities that carry `Health`.

`while condition { … }` runs while the condition holds. A `while` that nothing in it can
end (nothing inside changes what its condition reads) is an error (P0821). One none of
whose turns waits is a warning (P0890), where a wait could stand: all its turns run in
one run, so a loop that waits for something should pause, and one that counts reads
better as a `for`. `break` leaves the innermost loop and `continue` goes to its next
turn. There is no `loop`, C-style `for` or `repeat`. A host stops a run that goes on too
long (fuel, on a wasm host), and the rest of the host keeps running.

```patina warns=P0890
actor Countdown {
    var shown: [int] = []

    on start {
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
began; over a map it may not (P0819, [Waits and tasks](waits-and-tasks.md)).

## `return`

`return` leaves the function, with a value when it gives one (`return total`). A body in
`{ }` gives its result only with `return`: ending it with a bare value is an error, with a
quick fix that adds the `return` (P0319). Early exit is `if … { return }`; there is no `guard`.

## `fail`

`fail .reason` stops a function declared `fails E`, and undoes what it did. See
[Failure](failure.md).

## `emit`

`emit name` or `emit name(values)` raises one of the unit's events. Handlers run after
the emitting run, never inside it ([Events](events.md)).

## `defer`

`defer { … }` runs its block when the block it is written in ends, however it ends: a
`return`, reaching the end, a `break`, or being stopped while it waits (a cancelled task,
a lost `wait first` arm). It counts only once reached, several run last first, and in a
loop each turn's runs at the end of that turn. A `defer` can't wait (P0805), and
`return` and `fail` are errors inside one (P0816). If the function fails, the undo
covers its defers too.

```patina
actor Forge {
    var busy = false
    var made = 0

    pub fn make() {
        busy = true
        defer { busy = false }
        wait 2s
        made += 1
    }

    on start {
        make()
    }
}
```

## A host's context blocks

A host may declare a word that opens a block of code on another of its sides (Manifold's
`server { … }` in predicted code). The toy has none. See
[A host's words](host-words.md#sides-and-context-blocks).

## Other statements

`wait …` and `start f()` are covered in [Waits and tasks](waits-and-tasks.md). Any
expression may stand as a statement (a call); a value left unused on its own line is
an error (P0308). `print(…)` writes a line where the host's `guest.print` sends it.

### Printing

`print("…")` writes one line, `print.warn("…")` and `print.error("…")` write it at
those levels. Each takes one string, with the values in it (P0221).

`print.memory("after the build")` writes a line at `print`'s level: the words, then
how many bytes the run's heap holds, as `after the build: 18432 bytes in use`;
`print.memory()` writes the count alone. It is for finding what fills a run's memory:
put one before and after each step of the run and compare. The heap is scratch that
starts again after each run, and nothing is freed during one, so the count only grows:
each line is also the most the run has held so far. The heap holds what the run made;
the module's own constant data lies below it and isn't counted.

Compare lines of one run: the difference between two is what the run made between
them. The count itself also holds what the host put there. On a host that keeps a
thing's state in the module, a run whose heap reaches the kept state goes on past it,
so from that line on the count includes the kept state and the space below it. The
reference interpreter's test world never starts its heap again, so its counts run on
from one run to the next.

The count depends on the compiler's build (what it allocates, what its optimiser
leaves out), not only on the code, so it is never a value: `print.memory` gives
nothing, and a `let`, a var or a `return` that takes it is an error. The count goes only to the log, where it can't change what a run does.
Reading it adds nothing to an allocation; the line costs what a `print` of a number
costs.
