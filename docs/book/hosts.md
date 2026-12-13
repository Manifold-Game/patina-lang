# Hosts

This chapter explains what a host is and how its words reach your scripts. You will be
able to read the same idea on the toy, Manifold and Bevy hosts and find each host's
documentation. You will also know where to start to host Patina in your own engine.

## A host runs your scripts

A **host** is the program that runs Patina code: an engine, a game or a tool. Patina's
compiler knows no host. Each host describes itself in data, and the compiler builds
your scripts against that description into a WebAssembly component the host loads.

A host's description is its **host bundle**, three files:

| File | What it says |
|---|---|
| a WIT package | the functions the engine gives a script, and what the script gives back |
| a prelude (`.pta`) | those functions named in Patina, with their documentation |
| `host.json` | which WIT function each name is, the words scripts write, and how the host runs a script |

The toy host, which runs this book's examples, is these three files and a Rust crate.
The crate loads the files, hands them to the compiler's generic backend, and runs what
comes out. None of its Rust compiles Patina.

## Language words and host words

Some words in a script are the language's, the same on every host. Others are the
host's own. This toy script uses both:

```patina
actor Lantern {
    let fuel = 3
    saved var burnt = 0

    on start {
        print("fuel for {fuel} ticks, {burnt} burnt so far")
    }

    on tick {
        if burnt < fuel {
            burnt += 1
            print("tick {clock.now()}: burnt {burnt}")
        }
    }

    fn left() -> int => fuel - burnt
}
```

| Word | Whose | What it is |
|---|---|---|
| `actor` | the toy's | a **kind**: the word that declares a unit |
| `saved` | the toy's | a **modifier**: the host keeps this var between runs |
| `on tick` | the toy's | a **handler form**: code the host runs every tick |
| `clock.now()` | the toy's | a function from its prelude |
| `let`, `var`, `fn`, `on start`, `if` | the language's | the same on every host |
| `print` | the language's | a line sent where the host says; the toy shows it |

Run it twice on the toy. The first run, with `--fresh` for an empty store:

```text
$ patina run lantern Lantern.left --ticks 4 --fresh
fuel for 3 ticks, 0 burnt so far
tick 1: burnt 1
tick 2: burnt 2
tick 3: burnt 3
= 0
store Lantern--version = 1
store Lantern.burnt = 3
```

The second run starts from what the store kept:

```text
$ patina run lantern Lantern.left --ticks 2
fuel for 3 ticks, 3 burnt so far
= 0
store Lantern--version = 1
store Lantern.burnt = 3
```

`saved` told the toy to keep `burnt` in its store. On another host the same mechanism
has another word, or none.

## How a host adds words

Each word a host declares names one of the language's mechanisms. The word is the
host's; what it does is the language's. So `saved var` on the toy and `sync var` on
Manifold sit in the same place in a script. The compiler checks each through its host's
description.

| A host may add | Written as | Toy | Manifold |
|---|---|---|---|
| kinds of unit | `<kind> Name { … }` | `actor` | `component`, `block`, `item`, `brush`, … |
| modifiers | `<modifier> var`, `<modifier> struct` | `saved`, `sole` | `sync`, `client`, `predicted`, `unique`, … |
| handler forms | `on <form>` | `tick` | `tick` |
| units of measure | `4<unit>` | `t` (ticks) | `t` (ticks) |
| events | `on <event>(…)` | `knock` | `use`, `placed`, … |
| functions and types | from its prelude | `clock`, `store`, `Vec3` | `Entity`, `Player`, … |

The full list, with context blocks, trigger families and more, is
[A host's words](../reference/host-words.md).

Patina's parser knows no host's words. It finds them by where they stand. A word
before `Name { … }` is a kind, and a word after `on` is an event or a handler form.
Three rules follow from that:

- A host can't claim the language's keywords (`fn`, `var`, `on`, `match`, …). A
  description that tries is refused when the host loads.
- A host lists its words in `reserved`, and no script may use one of those as a name.
- A host that gains a new word breaks no script that used it as a name, unless it
  reserves the word.

The toy reserves `actor` and `saved`:

```patina fails=P0101
actor Shelf {
    var saved = 0
}
```

The compiler gives `P0101`, saying `saved` is a keyword and can't be a name.

Error messages use the host's nouns too. A message says "this actor" on the toy and
"this component" on Manifold, from the same rule in the compiler.

## The same idea on three hosts

Three hosts run Patina today:

- **The toy** is the language's own test host. It runs one copy of each actor on a
  single stage, ten ticks a second.
- **Manifold** is a game engine and Patina's first game host. Its units sit on entities,
  blocks and items, and its code runs on a server and on players' machines.
- **Bevy** runs Patina scripts as components on Bevy entities. It is a starter host,
  for the community to grow.

| Idea | Toy | Manifold | Bevy |
|---|---|---|---|
| a unit of code and state | `actor Counter { … }` | `component Counter { … }`, and `block`, `item` | `script Spinner { … }` |
| where a unit lives | one copy on the toy's stage | one copy on each entity that has it | one copy on each entity that has it |
| the thing it runs for | nothing to name | `entity` | `entity` |
| code every tick or frame | `on tick`, ten a second | `on tick` | `on update`, every frame |
| state the host keeps | a `saved var`, in the toy's store | every var, saved by name with the world | every var, in the entity's `Scripts` component |
| state other machines see | none: one machine | `sync var` | none |
| a value never copied | `sole struct` | `unique struct` | none |
| an amount kept whole | `stock Coins` | `amount Coins` | none |
| the command line | `patina check`, `build`, `run`, `fmt`, `interface check` | `patina`, with `publish` and `watch` | not covered here |

Here is one small counter on the toy. It counts the knocks the toy fires as its event
`knock`:

```patina
actor Counter {
    saved var clicks = 0

    on knock(times: int, who: string) {
        clicks += times
        print("{who} knocks, {clicks} in all")
    }

    fn total() -> int => clicks
}
```

```text
$ patina run counter Counter.total --ticks 3 --fresh --fire "2 knock 2 ada"
ada knocks, 2 in all
= 2
store Counter--version = 1
store Counter.clicks = 2
```

The same counter on Manifold counts players using the entity. `sync` sends `clicks` to
every player who can see it:

```text
component Counter {
    sync var clicks = 0

    on use(by: Player) {
        clicks += 1
    }
}
```

On Bevy, a script turns its entity every frame:

```text
script Spinner {
    let speed = 90deg/s

    on update {
        entity.rotate_y(by: speed * time.delta)
    }
}
```

This book's test builds the toy examples on this page, not the other two. The Manifold
example is from Manifold's reference, which Manifold's own test builds. The Bevy example
is from Patina's README.

> [!NOTE]
> Some features need a host to carry them: `print`, random numbers, calls between mods,
> waits.
> When a host can't, the compiler refuses the feature where you write it, with an
> error from P0980 to P0989. A script that checks on a host also links there.

## Where each host's docs live

| Host | Its documentation | Its prelude |
|---|---|---|
| Toy | [the toy host's README](../../hosts/toy/README.md) | [`hosts/toy/toy.pta`](../../hosts/toy/toy.pta) |
| Manifold | [docs.manifold.quest](https://docs.manifold.quest/), and [Patina on Manifold](https://github.com/Manifold-Game/patina-manifold/blob/main/docs/reference/README.md), its language reference | `crates/patina-manifold/prelude/manifold.pta` in the patina-manifold repository |
| Bevy | the patina-bevy repository, private for now | in that repository |

The language itself is the same on all three, and [the language
reference](../reference/README.md) describes it for any host. A host's own pages cover
its words, its types and how its engine runs your code.

There is also a second test host, [the net host](../../hosts/net/README.md). It has
what the toy lacks (many nodes, a local side, replication, rollback) and none of the
toy's `print`. The error catalogue builds some of its examples there.

## Writing your own host

To run Patina in your own engine, start from [Writing a host](../hosts.md). It takes you
from nothing to scripts running, in six steps:

1. Say what your engine gives a script, as a WIT package.
2. Name each function in Patina, in a prelude.
3. Join the two in `host.json`, with the words your scripts write.
4. Build scripts with the compiler's generic backend.
5. Run the component: its starts, then its ticks or frames.
6. Wrap it as a `patina` command line, if you want one.

A host that is data alone is a complete host. A host with rules too subtle for tables
adds a `Dialect` for the checker or a `HostBackend` of its own, as Manifold does. Copy
the toy to start: it is small enough to read in a sitting.

## In the reference

- [A host's words](../reference/host-words.md): kinds, modifiers, handler forms, sides,
  units, handles and the prelude, as scripts see them
- [Writing a host](../hosts.md): the host bundle, the surface profile, instances,
  paused calls, transactions and calls between mods
- [Lexical structure](../reference/lexical.md): the language's own keywords, which no
  host may claim
- [The toy host](../../hosts/toy/README.md): a complete host in four files
- [Error codes](../reference/errors/README.md): P0101 and P0980 to P0989, each with an
  example and its fix
