# Getting started

This chapter takes you from nothing to a script you wrote, running. You build the
`patina` command from source and run the toy host's example. Then you make a project
of your own, write a first actor, read an error and fix it, and edit the script and run
it again.

## Build the toolchain from source

Patina has no release yet: no installer, no downloadable binary. You build the command
from the `patina-lang` repository with Rust's `cargo`.

You need:

- [Git](https://git-scm.com/);
- Rust, installed with [rustup](https://rustup.rs/). Any version will do: the
  repository names the one it builds with (`rust-toolchain.toml`, Rust 1.96.1), and
  rustup downloads it the first time you build.

Clone the repository, then install two programs from it: `patina`, the command you
type, and `patina-toy`, the toy host it runs for the book's projects:

```sh
git clone https://github.com/Manifold-Game/patina-lang
cd patina-lang
cargo install --path crates/patina-cli --locked
cargo install --path crates/patina-toy --locked
```

Cargo puts both in its own folder (`~/.cargo/bin`), which rustup put on your `PATH`.
Check that they run:

```sh
patina --version
```

```text
patina 0.0.0 (the front-end at /home/you/.cargo/bin/patina)
toy (sibling, /home/you/.cargo/bin/patina-toy): host toy (contract 0.1.0, `toy:host@0.1.0`)
```

`patina` carries no host. For each command it finds the project's `patina.toml`, reads
the host it names (`host = "toy"`), and runs that host's program, `patina-toy`, with
the command unchanged. `patina which <folder>` shows the host, program and project it
would use.

If you'd rather build without installing, `cargo build -p patina-cli -p patina-toy`
writes both to `target/debug`, side by side, and `target/debug/patina` finds the toy
beside it. If you already have a `patina` on your `PATH`, such as Manifold's, point it
at the toy you built:

```sh
patina hosts link toy target/debug/patina-toy
```

(`target\debug\patina-toy.exe` on Windows.) A link is kept until you remove it with
`patina hosts unlink toy`, and always runs the latest build of that file. `patina hosts`
lists the hosts `patina` can find and how it found each.

> [!NOTE]
> Manifold's installer puts its own host, `patina-manifold`, beside the same `patina`
> command. Its commands, such as `watch` and `publish`, run on mods. You don't need it
> for this book.

## Run the counter example

The repository holds a project the toy runs, in `hosts/toy/examples/counter`. A toy
project is a folder with a `patina.toml` and its scripts under `scripts/`:

```toml
[package]
name = "counter"
host = "toy"
```

Its one script, `scripts/counter.pta`:

```patina
// A counter that the toy host keeps between runs: `saved` asks the host to store
// `count`, so each run carries on from the last.

actor Counter {
    saved var count = 0
    var ticks_this_run = 0

    on start {
        print("starting at {count}")
    }

    on tick {
        count += 1
        ticks_this_run += 1
        print("tick {clock.now()}: count {count}")
    }

    on every 2t {
        console.print("every other tick")
    }

    fn total() -> int {
        return count
    }
}
```

Run it, naming the function to call at the end:

```sh
patina run hosts/toy/examples/counter Counter.total
```

```text
starting at 0
tick 1: count 1
tick 2: count 2
every other tick
tick 3: count 3
= 3
store Counter--version = 1
store Counter.count = 3
```

`run` builds the project, then runs it the way the toy host runs a game:

1. Every actor's `on start` runs once.
2. The toy's clock ticks 3 times, unless `--ticks` says how many. Each tick runs every
   `on tick` handler, and each timer that is due. `t` is the toy's unit for a tick, so
   `on every 2t` runs every second tick.
3. The function you named runs. Its answer is the `= 3` line.
4. The command prints the toy's store: the numbers the host keeps between runs.

Run the same command again. The first line is now `starting at 3`, and the count goes
on to 6. `saved var count` asked the host to keep `count`, and the toy keeps its store
in the project's `target/store.txt`. `ticks_this_run` isn't saved, so it starts at 0
every run. Add `--fresh` to start from an empty store.

The script writes a line two ways. `print(…)` is the language's own. `console.print(…)`
is the toy's call that `print` goes through, so the two show the same.

## Write a first actor

> [!NOTE]
> Set up your editor before you write: [Editor setup](editor-setup.md) connects it to
> `patina lsp`, so it marks each mistake as you type and formats the file when you
> save. Any text editor works without it.

Make a project of your own. In a folder outside the repository, run:

```sh
patina new garden
```

```text
made the toy project "garden" in garden
  garden/patina.toml
  garden/scripts/main.pta
next: `patina run garden`
```

`patina new` made the folder `garden` and two files in it. `patina.toml` names the
project and its host:

```toml
[package]
name = "garden"
host = "toy"
```

The name is the folder's. It must be a lowercase word: a letter, then letters, digits,
`-` and `_`. For a folder named otherwise, give one with `--name`, as in
`patina new "My Garden" --name my-garden`. `new` never writes into a folder that already
holds files.

`scripts/main.pta` is a first actor that prints a line on each tick. Run it, as `new`
said:

```sh
patina run garden
```

```text
hello from a new toy project
tick 1
tick 2
tick 3
```

> [!NOTE]
> If `patina` finds more than one host, such as Manifold's beside the toy, `patina new`
> lists them and makes nothing: name the host, as in `patina new garden --host toy`. In
> VS Code, **Patina: New project…** asks which host and where, then makes the project:
> see
> [Editor setup](editor-setup.md#commands-and-buttons).

Every `.pta` file under `scripts/` is part of the project. Replace what
`scripts/main.pta` holds with an actor of your own:

```patina file=scripts/main.pta
actor Sunflower {
    let growth = 5cm               // a distance: how much it grows each day
    saved var days = 0             // the toy host keeps it between runs
    var height = 0cm               // starts again every run

    on start {
        print("planted, {days} days old")
    }

    on every 1s {                  // the toy runs 10 ticks a second
        days += 1
        height += growth
        print("day {days}: {height} tall")
    }
}
```

The parts:

- `actor Sunflower { … }` declares a **unit**: a piece of game logic with its own state
  and handlers. `actor` is the toy's word for it.
- `let growth = 5cm` is a **setting**. Code reads it and can't change it.
- `var` declares state, which code changes. Its type comes from its starting value:
  `days` is an `int`, `height` a distance.
- `saved` asks the host to keep `days` between runs. The toy keeps plain values like
  numbers, distances and strings, so `saved var height = 0cm` would work too.
- `on every 1s` is a timer. The toy runs 10 ticks a second, so it runs every tenth tick.

Check it, then run it for 30 ticks, 3 seconds of the toy's clock:

```sh
patina check garden
patina run garden --ticks 30
```

```text
garden: 1 script checked
```

```text
planted, 0 days old
day 1: 0.05 m tall
day 2: 0.1 m tall
day 3: 0.15 m tall
store Sunflower--version = 1
store Sunflower.days = 3
```

A distance prints in metres, whatever unit you wrote it in. With no function named,
`run` prints no answer line.

Run it a second time. `days` carries on and `height` starts again:

```text
planted, 3 days old
day 4: 0.05 m tall
day 5: 0.1 m tall
day 6: 0.15 m tall
store Sunflower--version = 1
store Sunflower.days = 6
```

## Read an error and fix it

Change the timer's second line to `height += 5`, forgetting the unit:

```patina file=scripts/main.pta fails=P0324
actor Sunflower {
    let growth = 5cm               // a distance: how much it grows each day
    saved var days = 0             // the toy host keeps it between runs
    var height = 0cm               // starts again every run

    on start {
        print("planted, {days} days old")
    }

    on every 1s {                  // the toy runs 10 ticks a second
        days += 1
        height += 5
        print("day {days}: {height} tall")
    }
}
```

`patina check garden` refuses it:

```text
scripts/main.pta:12:19 P0324 `height` must be a distance, but `5` is a plain number.
  help: Only `0` works without a unit. Write `5m`.
  fix: Change to 5m
```

Every error the command prints has the same parts:

- **Where:** the file, line and column, `12:19`, the `5`.
- **What:** the code, `P0324`, and a sentence that says what is wrong.
- **`help:`** what to do about it.
- **`fix:`** a change the compiler can make for you. An editor connected to
  `patina lsp` offers it as a quick fix: see [Editor setup](editor-setup.md).

A script with an error never runs. `patina run` prints the same error and runs nothing,
so the store keeps what the last good run saved.

Here the fix the compiler offers, `5m`, would compile, but a sunflower that grows five
metres a day is not what you meant. Write `5cm`, or put back `growth`. The compiler
can't know your intent; it only knows a bare `5` has no unit. Every code has an entry
in the [error catalogue](../reference/errors/README.md), with an example that gives it
and the fix: this one is
[P0324](../reference/errors/p03b.md#p0324-a-plain-number-is-given-where-a-quantity-is-wanted).

## Edit and run again

Put `height += growth` back, then make three edits: a faster `growth`, a message once
a week, and a function that answers the sunflower's age.

```patina file=scripts/main.pta
actor Sunflower {
    let growth = 8cm               // a distance: how much it grows each day
    saved var days = 0             // the toy host keeps it between runs
    var height = 0cm               // starts again every run

    on start {
        print("planted, {days} days old")
    }

    on every 1s {                  // the toy runs 10 ticks a second
        days += 1
        height += growth
        print("day {days}: {height} tall")
        if days % 7 == 0 {
            print("a week has gone by")
        }
    }

    fn age() -> int => days
}
```

Run it and call `age` at the end:

```sh
patina run garden Sunflower.age --ticks 30
```

```text
planted, 6 days old
day 7: 0.08 m tall
a week has gone by
day 8: 0.16 m tall
day 9: 0.24 m tall
= 9
store Sunflower--version = 1
store Sunflower.days = 9
```

The new code picked up the saved `days` from the earlier runs. `fn age() -> int => days`
is a one-line function: `=>` gives its value.

The toy's command line builds the project and starts it fresh on every run. Only the
store carries over. A host with live reload goes further. It swaps the new build into
the running game when you save, and every `var` keeps its value by name, `height`
included. [Tooling](tooling.md#hot-reload-with-watch) says which hosts do.

## Build a component

`check` and `run` are what you use while you write. `build` writes the WebAssembly
component a host loads:

```sh
patina build garden
```

```text
garden: built garden\target\garden.wasm (11679 bytes)
```

That run was on Windows; elsewhere the path has `/`. The size depends on your script
and the compiler's version.

## Make a game mod for Manifold

Manifold is a game engine that runs Patina mods. Its scripts use the language you have
seen here, with Manifold's own words. A unit is a `component`, and `sync` marks state
the players see. Blocks, items and screens are Manifold's own too.

To make a mod for a Manifold game, start from Manifold's documentation at
[docs.manifold.quest](https://docs.manifold.quest/). Manifold's words, and what each
does, are in
[its Patina reference](https://github.com/Manifold-Game/patina-manifold/blob/main/docs/reference/README.md).

## Where to go next

- [Units and state](units-and-state.md): what an actor holds, and what the host keeps.
- [Values and types](values-and-types.md): numbers, units, strings and optionals.
- [Tooling](tooling.md): the `patina` command, the formatter and your editor.
- [Editor setup](editor-setup.md): errors, completion and formatting in your editor.
- A coming-from page for a language you know: [Luau](coming-from-luau.md),
  [GDScript](coming-from-gdscript.md), [Python](coming-from-python.md) or
  [Rust](coming-from-rust.md).

## In the reference

- [Items: units](../reference/items.md#units): settings, vars and handlers
- [Lexical structure: quantities](../reference/lexical.md#quantities): every unit and how
  it is written
- [Events and handlers: timers](../reference/events.md#timers): `on every` and its
  interval
- [A host's words](../reference/host-words.md): the toy's words beside other hosts'
- [Error codes](../reference/errors/README.md): every diagnostic, with an example and
  the fix
- [The toy host](../../hosts/toy/README.md): its project format, its commands and what
  it runs
