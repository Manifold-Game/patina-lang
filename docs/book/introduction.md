# Introduction

Patina is a scripting language for games. This page says what it is, who it is for and
what sets it apart. It ends with a map of the book, so you can pick the chapters you
need.

## What Patina is

Patina is a typed language you write game logic in. On a host that reloads, you save a
script and the running game takes the new code. Patina is meant to be as quick to pick up as GDScript, to read like
Rust, and to compile to WebAssembly.

The compiler knows no engine. A **host** is the program that runs Patina code: a game
engine, a game, or a tool. The host describes itself in data: the kinds of thing a
script declares, what a script may call, and how code is run. The compiler builds your
scripts against that description.

So the language is one, and the words differ by host. This book teaches the language
on the **toy host**, the compiler's own small test host. Its words are few:

| Toy word | What it does |
|---|---|
| `actor` | declares a unit of game logic, with state, functions and handlers |
| `on tick` | runs every tick of the toy's clock |
| `saved` | marks a `var` the host keeps between runs |
| `sole` | marks a struct that can't be copied, only handed over |
| `t` | a unit that counts the toy's ticks, for a timer: `on every 2t` |
| `clock.now()`, `store` | the toy's calls: the tick it is on, and a store of numbers |

`print(…)` is the language's own: it writes a line, and the toy shows it.

Manifold, a game engine, writes `component` for a unit and `unique` for a struct that
is handed over. Its `sync` marks a var that reaches the players' machines, which the toy
has no word for. The Bevy host writes `script` and `on update`. The [Hosts](hosts.md) chapter shows how
to read another host's words.

## Who it is for

Patina is for people who write game logic: gameplay programmers, modders and designers
who script. Many readers come from Roblox Luau, GDScript, Python or C#. You don't need
to know Rust or how compilers work.

This book assumes you have programmed before. If you haven't, start with
[Learn to program with Patina](../learn/README.md): it teaches programming from nothing,
in Patina, and hands you back to this book at the end.

Patina is also for people who build engines. A host is a few data files and some glue
code. The [Hosts](hosts.md) chapter starts you on that.

## What makes it different

### Edits apply on save

A host swaps a running script's code for the new build when you save. Each `var` keeps
its value, matched by name. A paused call goes on in the new code when the edit left its
function's waits and locals alone. Otherwise the host lets it finish on the old code, or
drops it.

When an edit loses something, the compiler says so at the line, as a warning. A removed
`var`, or an edit the host can take only after a restart, gets one. You see it before the
game does.
How a host offers this is its own: Manifold's `patina watch` and its studio build each
save, and the Bevy host swaps code on request. The toy's command line builds fresh on
every run; [Getting started](getting-started.md) shows what it keeps.

### A run that fails is undone

Code runs in **runs**: a handler, a timer, or a call the host makes. A function that can
fail says so in its signature, and the caller must handle it. A call that fails leaves
no trace: what it changed is put back, events it raised included.

A mistake the code didn't foresee, such as an `int` that overflows, is a **fault**. The
whole run is undone and the host reports the file and line. The game goes on from the
state the last good run left. Your saved state is never half-written. See
[Failure](failure.md).

### Numbers carry units

`2s`, `500ms`, `90deg`, `5cm` and `4cm/s` are values with units. The units carry
through arithmetic: a distance over a time is a speed. Units of one kind convert, so
`1s + 500ms` is 1.5 seconds and `90deg + 0.5turn` is 270 degrees. The compiler refuses
a distance added to a time, and a plain `5` where a distance is wanted. A value in the
wrong unit can't slip through as a bare number. See
[Values and types](values-and-types.md).

### Waits survive saves

`wait 2s` pauses the code it stands in, and nothing else. There is no `async` and no
callback. Between two lines of your code, nothing else runs, so there are no races.

A paused call is part of the game's state. The host saves it with everything else, and
a loaded game resumes it where it stopped. See [Waits and tasks](waits-and-tasks.md).

### Mods call mods safely

A **mod** is a folder of scripts built into one component. A mod calls another mod's
`pub` functions and hears its `pub` events. Its units can offer that mod's `pub` traits.
It reaches nothing else of it.

Each function between mods has a signature: a hash of its name and its types. The host
compares the caller's with the callee's when it loads them. So a mod is never called with
values it can't read. A call that fails is undone in the mod it called, and the caller
handles the failure as it would one of its own. A mod written in another language can
take part through the same published interface. See [Mods](mods.md).

### One language on every host

`let`, `var`, `fn`, `on start`, `wait`, `match` and quantities are the language's. So is
everything the book teaches, apart from the toy's words in
[What Patina is](#what-patina-is). They work the same on every host. What you learn on the toy
carries to Manifold, Bevy, or a host you write.

## A taste

A door that opens with the right key, on the toy host:

```patina
enum OpenError { wrong_key }

actor Door {
    let code = 7
    let swing = 90deg
    let speed = 45deg/s            // a spin: an angle per second
    saved var opens = 0            // the host keeps it between runs

    fn unlatch(key: int) fails OpenError {
        opens += 1
        if key != code { fail .wrong_key }   // undoes the call, `opens += 1` too
    }

    fn open(key: int) {
        unlatch(key) ?? return
        wait swing / speed         // an angle over a spin is a time: 2s
        print("open at {swing}; opens so far: {opens}")
    }

    on start {
        start open(3)              // the wrong key: nothing changes
        start open(7)
    }
}
```

Run for 25 ticks of the toy's clock, from an empty store, it prints:

```text
open at 90°; opens so far: 1
store Door--version = 1
store Door.opens = 1
```

The points to notice:

- `let` is a setting, which code reads and never changes. `var` is state.
- `unlatch` can fail, and says so with `fails OpenError`. `?? return` handles the
  failure by leaving `open`.
- The wrong key's `opens += 1` was undone with its failed call, so the count is 1.
- `wait swing / speed` pauses only this call, for 2 seconds of the host's clock.
- `start` runs `open` alongside the handler, as a task.
- The last two lines are the toy's store: `saved` kept `opens` for the next run.

## How this book is organised

The chapters build on each other. Each ends with links to the exact rules in the
[reference](../reference/README.md).

| Chapter | What you learn |
|---|---|
| [Getting started](getting-started.md) | build the toolchain, run an example, write and fix a first script |
| [Units and state](units-and-state.md) | units, settings, vars, handlers, and what the host keeps |
| [Values and types](values-and-types.md) | numbers, quantities, strings, text and optionals |
| [Collections](collections.md) | lists, maps and ranges |
| [Structs and enums](structs-and-enums.md) | your own types, and `match` |
| [Functions](functions.md) | parameters and labels, one-line functions, closures |
| [Traits](traits.md) | what several types offer alike |
| [Events](events.md) | `event`, `emit`, `on`, timers, and when handlers run |
| [Failure](failure.md) | `fails`, `try`, `??`, and what a failure undoes |
| [Waits and tasks](waits-and-tasks.md) | `wait`, `wait first`, `start`, and paused calls |
| [Unique values](unique-values.md) | values that can't be copied, and conserved amounts |
| [Mods](mods.md) | files, `pub`, and building against other mods |
| [Hosts](hosts.md) | how hosts differ, and how to write one |
| [Effective Patina](effective-patina.md) | habits that make scripts clear and safe |
| [Tooling](tooling.md) | the command line, the formatter and the language server |
| [Editor setup](editor-setup.md) | errors, completion and formatting in VS Code and other editors |

Four pages compare Patina with a language you may know:
[Luau](coming-from-luau.md), [GDScript](coming-from-gdscript.md),
[Python](coming-from-python.md) and [Rust](coming-from-rust.md).

## Where to start

- **New to Patina, from Luau, GDScript, Python or C#.** Read
  [Getting started](getting-started.md), then the coming-from page for your language,
  if there is one. Then read the chapters in order, from
  [Units and state](units-and-state.md) to [Waits and tasks](waits-and-tasks.md).
- **From Rust.** Read [Coming from Rust](coming-from-rust.md) first. It names what
  looks familiar and works differently, such as `/` and `0..n`.
- **Making a mod for Manifold.** Read [Getting started](getting-started.md) for the
  language, then Manifold's documentation at [docs.manifold.quest](https://docs.manifold.quest/).
- **Running Patina in your engine.** Read [Hosts](hosts.md), then
  [Writing a host](../hosts.md).
- **Calling Patina mods from another language.** Read [Mods](mods.md), then the
  reference's [Interfaces](../reference/interfaces.md) and
  [Value encoding](../reference/value-encoding.md).

## In the reference

- [The language reference](../reference/README.md): every construct, type and rule
- [A host's words](../reference/host-words.md): how a host's words appear in code
- [Failure](../reference/failure.md): what a failure undoes, and faults
- [Waits and tasks](../reference/waits-and-tasks.md): paused calls through saves
- [Modules](../reference/modules.md): a mod's namespace and its dependencies
- [Error codes](../reference/errors/README.md): every diagnostic, with an example and the fix
- [Design decisions](../decisions.md): why the language works as it does
