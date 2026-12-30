# Collections

This chapter covers the three ways Patina holds many values: lists, maps and ranges.
You will be able to build them, loop over them, search them, change them, and predict
what happens to them when a run fails.

## Lists hold items in order

A **list** is a row of values of one type, written `[T]`. You write one out in square
brackets, and its items count from 0.

```patina
actor Party {
    var members = ["ada", "bo"]
    var invited: [string] = []

    on start {
        members.add("cy")
        invited.add("dee")
        let leader = members.first ?? "nobody"
        print("{leader} leads {members.count} members.")
    }
}
```

- `["ada", "bo"]` is a `[string]`: the type comes from the items.
- An empty list is the one place you write the type yourself: `var invited: [string] = []`.
  With no items, nothing else says what it holds.
- `count` is the number of items. `first` and `last` are the ends.

## Reading an item gives an optional

`members[1]`, `members.first` and `members.last` might not be there: the list could be
shorter, or empty. So each gives an optional (`string?`), and you say what happens when
it is `none`. Patina never crashes on a read outside a list. Instead the type makes you
decide, the same way it does for any other value that may be missing
([Values and types](values-and-types.md)).

Using an item as if it were always there doesn't build. Here `times[0]` is an `int?`, and
`best` wants an `int`:

```patina fails=P0301
actor Podium {
    var times = [52, 48, 61]
    var best = 0

    on start {
        best = times[0]
    }
}
```

The fix reads the item with `??`, `if let` or `match`:

```patina
actor Podium {
    var times = [52, 48, 61]
    var best = 0

    on start {
        best = times[0] ?? 0
        if let slowest = times.max_by(t => t) {
            print("Slowest lap: {slowest}s")
        }
    }
}
```

`?? return` and `?? continue` are common too: they leave the handler, or skip a loop's
turn, when the item is missing.

## Changing a list

You change a list in place with four operations.

| Operation | What it does |
|---|---|
| `xs.add(v)` | adds `v` at the end |
| `xs.insert(v, at: i)` | puts `v` at place `i` (0 to `count`) and moves the rest along |
| `xs.remove(at: i)` | takes the item at `i` out and gives it, or `none` |
| `xs[i] = v`, `xs[i] += v` | replaces the item at `i` |

```patina
actor Queue {
    var waiting: [string] = []

    on tick {
        waiting.add("ada")
        waiting.insert("vip", at: 0)
        let next = waiting.remove(at: 0) ?? return
        waiting = waiting.filter(name => name != "bo")
        print("Serving {next}, {waiting.count} still waiting.")
    }
}
```

- There is no `remove(v)` by value and no `clear`. Keep the items you want with
  `xs = xs.filter(…)`, and empty a list with `xs = []`.
- `remove(at:)` outside the list gives `none`. Writing or inserting outside it is a
  mistake in the code, and it stops the run at that line
  ([Collections in a run that fails](#collections-in-a-run-that-fails)).

## Lists are values

Assigning a list copies it. Two names never share one list, so a change through one name
never shows up through another.

```patina
actor Lineup {
    var starters = ["ada", "bo", "cy"]

    on start {
        let before = starters
        starters[0] = "zed"
        print("{before.first ?? ""} then {starters.first ?? ""}")
    }
}
```

This prints `ada then zed`. In Luau, Python or C#, `before` and `starters` would be one
table or object, and both would start with `zed`. Patina copies instead, so a list
handed to a function, kept in a struct or sent with an event can't be changed behind your
back. The copy is cheap: the two names share the items until one of them changes.

Building a list is cheap too. `add` puts the item after the others, in place when
nothing has been kept after the list since, so a list of n items built one `add` at a time
costs memory and fuel in proportion to n. Another name for the same list keeps seeing its
own items: the new one is past its end. Anything made between two adds is kept after
the list, though, and then the next `add` copies the whole list: `names.add("item {i}")`
makes its string first, so a list of n such strings built that way costs in proportion
to n squared.

`xs[i] = v` on a local `var` (one in a function or a handler) writes the item where it
is when that `var` alone holds the list. A unit's var copies its list on each such
write, as `starters[0] = "zed"` above does: write the items in a local `var` and assign
the list to the unit's var once.
The first write to a list the `var` got from somewhere else (another name, a unit's var,
a parameter, a field, another list, a call, or across a `wait`) copies it once, and the
source keeps its items. The `var` gives the list up again whenever the whole list is
read: passed to a function, assigned or kept anywhere, walked by `for x in xs`, or held
across a `wait`. Reading its `count` or one item (`xs[i]`) keeps it.

```patina
actor Tally {
    fn sum(xs: [int]) -> int {
        var total = 0
        for x in xs {
            total += x
        }
        return total
    }

    fn fast(n: int) -> int {
        var xs = [0, 0, 0, 0]
        for i in 0 until n {
            xs[i % 4] = i
        }
        return sum(xs)
    }

    fn slow(n: int) -> int {
        var xs = [0, 0, 0, 0]
        var last = 0
        for i in 0 until n {
            xs[i % 4] = i
            last = sum(xs)
        }
        return last
    }
}
```

`fast` reads only the finished list: its first write copies the list written out once,
and every write after it lands in place. `slow` passes the
whole list to `sum` on every turn, so the next write copies it. Read the count or single
items inside the loop, or keep a running total, and read the whole list once it is done.

Two lists are `==` when they have as many items and each pair at the same place is `==`.

## Maps look values up by key

A **map** ties keys to values, written `[K: V]`. In a local you may write the entries
out: `let prices = ["rope": 40, "lamp": 12]`. A map that is a var starts empty, as `[:]`
with its type, and your code fills it (P0920).

```patina
actor Tally {
    var hits: [string: int] = [:]

    on tick {
        hits["ada"] = 3
        hits["bo", or: 0] += 1
        let ada = hits["ada"] ?? 0
        hits.remove("ada")
        print("ada had {ada}, {hits.count} left.")
    }
}
```

- `m[k]` gives the value or `none`, as a list's item does.
- `m[k] = v` adds an entry, or replaces the value of a key the map has.
- `m[k, or: d]` gives `d` for a missing key. It is also a place you can change:
  `hits["bo", or: 0] += 1` counts from 0 the first time.
- `m.remove(k)` takes the entry out and gives its value, or `none`.
- `m.contains(k)`, `m.count`, `m.keys` and `m.values` read it. `keys` and `values` are
  lists.

Keys are `int`s, `string`s, enum cases, and the handles a host allows. A `float`, `text`,
`bool` or struct key is refused (P0920). A map is a value like a list: assigning one
copies it.

### Maps keep the order keys were added in

A map remembers the order of its keys. Replacing a value keeps the key where it was, and
removing one closes the gap. Loops, saves and replays all see the same order on every
machine, which matters when a host replays or predicts your code. In Luau, `pairs` gives
no fixed order; in Patina the order is part of the value.

## Looping over a collection

`for` runs once for each item of a list, and once for each entry of a map.

```patina
actor Scoreboard {
    var names = ["ada", "bo", "cy"]
    var scores: [string: int] = [:]

    on start {
        for name in names {
            scores[name] = name.length
        }
        for name, score in scores {
            print("{name}: {score}")
        }
        for i in 0 until names.count {
            let name = names[i] ?? continue
            print("{i + 1}. {name}")
        }
    }
}
```

- A loop over a map names the key and the value. `for score in scores` is an error
  (P0920): Python would give the keys and Luau's `pairs` both, so Patina makes you say.
- There is no `enumerate`. When you need the place, count it with a range and read the
  item.
- `0 until names.count` leaves the count out. `0..names.count` includes it, one past the
  last place, and the compiler warns about it:

```patina warns=P0922
actor Roll {
    var names = ["ada", "bo"]

    on start {
        for i in 0..names.count {
            print("{names[i] ?? "?"}")
        }
    }
}
```

### A loop reads the collection as it began

A loop goes over the list or map as it was when the loop started. Adding to the list
inside the loop is safe: the new items are kept, and the loop doesn't visit them.

```patina
actor Echo {
    var heard = ["hi", "bye"]

    on start {
        for word in heard {
            heard.add(word.uppercased)
        }
        print("{heard.count} words")
    }
}
```

This prints `4 words`: the loop ran twice, over the two words it began with.

A loop over a list may `wait` inside it ([Waits and tasks](waits-and-tasks.md)). A loop
over a map may not (P0819); loop over `m.keys` instead and read each value. On a host
with handles, such as Manifold or Bevy, a loop over a list of handles may not wait
either. A thing that left while it waited would move the items after it.

## Ranges count numbers

A **range** is a run of whole numbers between two ends. You use it in `for`, in `in`,
and in `random(in:)`.

| Written | Counts |
|---|---|
| `1..5` | 1, 2, 3, 4, 5: both ends in |
| `0 until 5` | 0, 1, 2, 3, 4: the end left out |
| `5 down_to 1` | 5, 4, 3, 2, 1 |
| `0..20 step 5` | 0, 5, 10, 15, 20 |

```patina
actor Waves {
    var wave = 1
    var spawned = 0

    on tick {
        if wave in 15..20 {
            print("Boss wave {wave}!")
        }
        for n in 1..wave {
            spawned += n
        }
        wave += 1
    }
}
```

A range isn't a list, and it has no type you can write. A local may name one
(`let laps = 1..3`), but a unit's var, a struct's field and a parameter can't hold one.
A `for` over a range whose end is lower than its start runs no turns.

## Building a collection

Start empty and add in a loop, or make one list from another with a closure
([Functions](functions.md)).

```patina
actor Loot {
    var drops = [12, 40, 7, 25]
    var report: [string] = []

    on start {
        let big = drops.filter(d => d > 10)
        let doubled = drops.map(d => d * 2)
        let ordered = drops.sort_by(d => d)
        var total = 0
        for d in drops {
            total += d
        }
        report.add("{big.count} big, {doubled.count} doubled, total {total}")
        report.add("smallest {ordered.first ?? 0}")
    }
}
```

- `filter`, `map` and `sort_by` each give a new list; the old one is unchanged.
- `sort_by` puts the least key first, and items with equal keys keep their order. Its key
  is a number, a quantity, a moment or a string (P0917). For the largest first, sort by the negative
  (`d => -d`).
- There is no `sum` in this compiler. Add the items up in a `for` loop.
- A closure only computes. It can't change a var or wait, so to do something to every
  item, use `for`.

## Searching a collection

| To find | Write | Gives |
|---|---|---|
| whether an item is there | `xs.contains(x)` | `bool` |
| whether any item passes a test | `xs.any(x => …)` | `bool` |
| how many pass a test | `xs.count(x => …)` | `int` |
| every item that passes | `xs.filter(x => …)` | a list |
| the first that passes | `xs.filter(x => …).first` | an optional |
| the item with the largest or smallest key | `xs.max_by(x => …)`, `xs.min_by(x => …)` | an optional; a tie keeps the earlier |
| whether a key is in a map | `m.contains(k)` | `bool` |
| a random item | `random(from: xs)` | an item; an empty list faults. Only on a host that draws numbers |

```patina
actor Lookout {
    var seen = ["crow", "owl", "crow", "hawk"]

    on start {
        let crows = seen.count(s => s == "crow")
        let longest = seen.max_by(s => s.length) ?? "nothing"
        if seen.contains("owl") && !seen.any(s => s == "bat") {
            print("{crows} crows, longest name {longest}.")
        }
    }
}
```

## Collections in a run that fails

Code can stop partway in two ways: a function fails with a reason, or the run faults.
Either way, what the stopped code changed in your collections is undone
([Failure](failure.md)).

A function declared `fails` leaves no trace when it fails. The items it added, removed or
replaced in the unit's vars go back to what they were, even when the caller handles the
failure.

```patina
enum Full { no_room }

actor Backpack {
    var items: [string] = []
    var weights: [string: int] = [:]

    fn stow(item: string, weight: int) fails Full {
        items.add(item)
        weights[item] = weight
        if items.count > 2 { fail .no_room }
    }

    on start {
        stow("rope", weight: 3) ?? print("No room for the rope.")
        stow("lamp", weight: 2) ?? print("No room for the lamp.")
        stow("anvil", weight: 40) ?? print("No room for the anvil.")
        print("{items.count} items, {weights.count} weights")
    }
}
```

The toy prints:

```text
No room for the anvil.
2 items, 2 weights
```

The anvil was added to both collections, then the failure took it out of both. Every
change is undone the same way: an item or key added, one removed, and a new value for a
key the map already holds, by `m[k] = v` or `m[k, or: 0] += 1`. So a failing function
may change things first and check last. Checking first still reads more clearly.

A **fault** is a mistake the code didn't foresee, such as writing to a list at a place it
doesn't have. The whole run is undone, and the host reports the line:

```patina
actor Roster {
    var names: [string] = ["ada"]

    on tick {
        names.add("bo")
        print("{names.count} names")
        names[5] = "cy"     // there is no place 5: the run faults here
    }
}
```

The toy marks what the undone run printed, then reports the fault:

```text
undone: 2 names
! fault in Roster.tick: scripts/main.pta:7: the list has no item at that place: its places count from 0 to one less than its count
```

`names` still holds only `"ada"` afterwards: the next run starts from the state the last
good run left.

## How big a collection may grow

A list kept in a var holds at most 65,536 items. A run may use only so much memory.
When its lists, maps or text grow past that, the run stops, and the error says so. A host may keep fewer kinds of value in a var than the toy does. The
[Hosts](hosts.md) chapter says where hosts differ.

## In the reference

- [Types: lists, maps and ranges](../reference/types.md#lists)
- [Statements: loops](../reference/statements.md#loops)
- [Expressions: building values and closures](../reference/expressions.md#building-values)
- [Failure: what a failure undoes](../reference/failure.md#what-a-failure-undoes)
- [Waits and tasks](../reference/waits-and-tasks.md)
- [Error codes](../reference/errors/README.md): P0301, P0819, P0917, P0920, P0922
