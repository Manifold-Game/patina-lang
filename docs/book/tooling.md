# Tooling

This chapter covers the tools around the language. You will check, build, run and format
a project with the `patina` command, and connect an editor to the language server.
You will also learn what hot reload keeps, and how to read an error or a fault and find
its code in the catalogue.

## The `patina` command

`patina` is one command for every host. It finds the project a command names (or the
current folder's), reads which host it belongs to, and runs that host's own program,
`patina-<id>`, with the command unchanged: `patina-toy` for a project whose
`patina.toml` says `host = "toy"`, `patina-manifold` for a mod with a `mod.toml`. The
commands that need no host (`fmt`, `--version`) are the same everywhere, and each host
adds the commands it can run. `--host <id>` names the host instead.

`patina new <path>` makes a project: the folder, its manifest and a first script, from
the host's own template. It asks the only host installed, or the one `--host <id>`
names, and the host must have a `new` command (the toy's does). `patina which <path>`
shows the host, program and project a path gets, and `patina hosts` lists the hosts it
can find. `patina hosts link <id> <path>` points a
host at a build of your own, such as `target/debug/patina-toy` in a patina-lang
checkout.

| Command | What it does | Toy | Manifold |
|---|---|---|---|
| `patina check <dir>` | checks every script, builds nothing | yes | yes |
| `patina build <dir>` | builds the mod into a WebAssembly component | yes | yes |
| `patina run <dir> [<entry>]` | builds, then runs the project on the toy | yes | no |
| `patina watch <dir>` | rebuilds on every save, for a running game to take | no | yes |
| `patina publish <dir>` | grades and packs a release | no | yes |
| `patina fmt [paths]` | formats `.pta` files | yes | yes |
| `patina lsp` | serves the language server on stdin and stdout, for your editor | yes | yes |
| `patina interface check <file>` | reads another toolchain's interface file | yes | yes |
| `patina --version` | names `patina`'s version, then each host's and its bundle | yes | yes |

The toy host is the one this book uses. You install it, and `patina`, from the
[patina-lang](https://github.com/Manifold-Game/patina-lang) repository, as
[Getting started](getting-started.md#build-the-toolchain-from-source) shows:

```text
patina check hosts/toy/examples/counter
```

`patina help` lists its own commands, then each host's. The toy's are:

```text
       patina new <path> [--name <name>]
       patina check [<dir>]
       patina build [<dir>]
       patina run [<dir>] [<entry>] [--ticks <n>] [--fresh] [--fire "<tick> <event> <values>"]
       patina interface check <file> [--mod <id>]
       patina lsp
```

On the toy, `<dir>` may be left out: the project is then the one around the current
folder, so inside a project `patina check` and `patina run Counter.total` are enough.
For `run`, a first argument that is a file or folder there, or a path with a `/`, is
the project; anything else is the entry.

> [!NOTE]
> The toy host has no `watch` or `publish` command. Manifold's `patina` has both;
> see [Manifold's documentation](https://docs.manifold.quest/). The output on this page
> is from the toy on Windows, so its paths use `\`.

### A toy project

`patina new <path>` makes one ([Getting started](getting-started.md#write-a-first-actor)
shows it). A toy project is a folder with a `patina.toml` and its scripts under
`scripts/`:

```toml
[package]
name = "counter"
host = "toy"
```

Every `.pta` file under `scripts/` belongs to the mod. A Manifold mod is a folder with a
`mod.toml` instead; see [Hosts](hosts.md).

### Check, build and run

`check` reads every script and reports what is wrong, without writing anything:

```text
$ patina check counter
counter: 1 script checked
```

`build` writes the component to `target/<name>.wasm`:

```text
$ patina build counter
counter: built counter\target\counter.wasm (11360 bytes)
```

`run` builds, runs every actor's `on start`, then three ticks (or `--ticks <n>`). It
then calls the entry you name and prints its answer after `=`, and finally what the
store keeps:

```text
$ patina run counter Counter.total --ticks 3
starting at 0
tick 1: count 1
tick 2: count 2
every other tick
tick 3: count 3
= 3
store Counter--version = 1
store Counter.count = 3
```

The store lives in `target/store.txt`, so a `saved` var carries on into the next run.
Run again and the count goes on from 3:

```text
$ patina run counter Counter.total --ticks 2
starting at 3
tick 1: count 4
tick 2: count 5
every other tick
= 5
store Counter--version = 1
store Counter.count = 5
```

`--fresh` starts from an empty store. The entry is optional: name a handler or a function
that takes nothing, and an `int` it returns is printed. `--fire "<tick> <event> <values>"`
fires the toy's own event, `knock(times: int, who: string)`, at a tick:

```patina
actor Porch {
    var knocks = 0

    on knock(times: int, who: string) {
        knocks += times
        print("{who} knocks {times} times")
    }

    fn total() -> int {
        return knocks
    }
}
```

```text
$ patina run porch Porch.total --ticks 4 --fire "2 knock 3 ada" --fire "4 knock 1 bo"
ada knocks 3 times
bo knocks 1 times
= 4
```

| Exit code | Means |
|---|---|
| 0 | it checked, built or ran; warnings don't change this |
| 1 | the scripts have errors, the run faulted, or `fmt --check` found a file to change |
| 2 | the command line is wrong, or a file couldn't be read (for `fmt`, or parsed) |

### Format with `patina fmt`

`patina fmt` rewrites each `.pta` file that isn't formatted. It takes files or folders. A
folder means every `.pta` file below it, outside `target/` and hidden folders, and no
path means the current folder. `--check` writes nothing: it lists what would change, and
exits 1 if anything would.

```text
$ patina fmt --check fmt
fmt\scripts\messy.pta:1: not formatted
  -actor   Lamp{
  -  var lit=false
  +actor Lamp {
  +    var lit = false
fmt\scripts\messy.pta:4: not formatted
  -  if lit {print("on")} else {print("off")}
  -       lit = !lit
  +        if lit { print("on") } else { print("off") }
  +        lit = !lit
patina fmt: 1 of 1 would change
$ patina fmt fmt
patina fmt: 1 of 1 reformatted
```

`patina fmt -` formats standard input to standard output, for editors that pipe a
buffer through a formatter. A file with a syntax error is left as it is. What the
formatter decides is in [Effective Patina](effective-patina.md#let-patina-fmt-decide-the-layout).

### Check an interface another toolchain wrote

A mod written in another language ships an interface: its `pub` declarations as Patina
text ([Mods](mods.md#interfaces-what-a-dependent-reads)). `patina interface check` reads one as a dependent would, and says what is
wrong with it:

```text
$ patina interface check belts.pta
belts.pta: the interface of `belts` reads clean
$ patina interface check lamps.pta
lamps.pta:1:1 P0239 the interface's header can't be read: `3` is not an interface version this compiler reads (4)
  help: a header is `patina-interface 4 producer=<tool>/<version> edition=<edition> ns=<namespace>`
```

The mod's id is the file's name unless `--mod <id>` says otherwise. The format is in
[Interfaces](../reference/interfaces.md).

### Watch and publish on Manifold

Manifold's `patina watch <mod folder>` builds the mod, then rebuilds it each time you
save. It waits until the files stop changing, so a save of several files builds once.
Some editors empty a file for a moment before they write it. A save that leaves a script
empty waits a second before it builds, so the script's units aren't removed.
`--dependent <mod folder>` rebuilds a mod that depends on this one alongside it.

`patina publish <mod folder>` builds a release. It compares the mod's interface with the
last release's and grades the change as breaking, compatible or internal. It refuses a
version number that understates the change. `--strip-debug` leaves out file names and
lines, so a fault in that release names its reason alone. For the rest, see
[Manifold's documentation](https://docs.manifold.quest/).

## Set up your editor

Both builds of `patina` serve Patina's language server with `patina lsp`, so your
editor can check scripts as you type, offer quick fixes, complete names, show types on
hover, go to definitions, rename and format. VS Code has an extension; Neovim, Helix,
Emacs and other editors connect with a few lines of settings. See
[Editor setup](editor-setup.md) for each editor, and for what the server gives you.

The server finds a file's project by walking up to the nearest folder with a
`patina.toml` (or a Manifold mod's `mod.toml`). It checks exactly what `patina check`
would if every open buffer were saved.

## Hot reload with watch

On a game host you edit a script while the game runs. With Manifold's `patina watch`
running, each save is built, and the host swaps the running mod's code for the new
build. The game doesn't restart, and every copy of every unit keeps its vars as the
rules in this section say. A save that doesn't compile writes nothing, so the game keeps
the last code that compiled.

What crosses a swap:

- Vars cross by name. A var of the same type keeps its value. An `int` that became a
  `float`, or a `T` that became a `T?`, is widened. A var of another type starts again.
- A new var starts at its starting value. A var the new build doesn't have is dropped.
- A unit the new build adds starts fresh, and its `on start` doesn't run. A host may
  instead need a restart for it ([What needs a restart](#what-needs-a-restart)).
- `var left = 0 was stock` keeps the value `stock` held.
- A paused call goes on from its wait when the new build still has that wait, with the
  same locals. Otherwise it is dropped, so a call never resumes into code that moved.
- Functions and handler bodies run as the new build writes them.

A var keeps its value across a swap, so editing its starting value doesn't reach a
running copy. The toy's conformance programs swap code mid-run. One of them,
`conformance/core/swap_vars.pta`, swaps after two of its four ticks. Its new version
changes `var price = 3` to `var price = 0.5`, renames `stock` to `left`, adds a var and
removes another. The `~` lines say what became of each var, and the new code finds
`price` still 3:

```text
sold 1, 9 left
sold 2, 8 left
~ `Shop.price` was `int` and is `float`: its value is kept
~ `Shop.name` was `string` and is `string?`: its value is kept
~ `Shop.left` kept the value of `stock`
~ `Shop.label` was `string` and is `int`, which can't hold it: it starts again
~ `Shop.fresh` is new: it starts at its starting value
~ `Shop.gone` is gone: its value is dropped
sold 3, 7 left
sold 4, 6 left
corner: label 1, fresh 5
the price is still 3
still busy
= 4
```

### What needs a restart

Some edits can't be taken live. The save still compiles and is written, and the
compiler warns at the line with P0970. Until you restart, the host keeps running the code
it has. Which edits wait is the host's. Manifold's include a change to which of a unit's
parts are sent to players. The toy adds actors only when it starts.

A save of this script:

```patina mod=reload-before
actor Oven {
    saved var heat = 0
}
```

then of this one, with a new actor, needs a restart:

```patina mod=reload-after after=reload-before warns=P0970
actor Oven {
    saved var heat = 0
}

actor Lamp {
    saved var lit = 0
}
```

An edit inside a body reloads with no warning:

```patina mod=body-before
actor Oven {
    saved var heat = 0

    on tick {
        heat += 1
    }
}
```

```patina mod=body-after after=body-before
actor Oven {
    saved var heat = 0

    on tick {
        heat += 2
    }
}
```

The reload checks, each said at its line when you save:

| Code | Says |
|---|---|
| [P0970](../reference/errors/p09b.md#p0970-the-edit-needs-a-restart) | the edit needs a restart |
| [P0971](../reference/errors/p09b.md#p0971-a-var-starts-again-on-every-copy-or-keeps-only-its-raw-value) | a var starts again on every copy |
| [P0972](../reference/errors/p09b.md#p0972-a-save-removes-a-var-or-a-unit) | a save removes a var or a unit, and what it held |
| [P0974](../reference/errors/p09b.md#p0974-a-unit-no-longer-offers-a-trait) | a unit no longer offers a trait |
| [P0975](../reference/errors/p09b.md#p0975-a-save-would-lose-a-hosts-conserved-amounts-a-var-holds) | a save would lose conserved amounts a var holds |

The Bevy host swaps code through its own API; see [Hosts](hosts.md).

## Read an error

Every diagnostic has the same parts. A warning prints the same way, but the build goes
on. Here a script assigns to a setting:

```text
scripts/shop.pta:6:9 P0323 `price` is a setting: code reads it but can't change it
  scripts/shop.pta:2:9: the setting
  help: make it a `var` if it changes while the game runs
```

| Part | Here | Means |
|---|---|---|
| Place | `scripts/shop.pta:6:9` | file, line and column of the mistake |
| Code | `P0323` | the diagnostic's stable number |
| Message | `` `price` is a setting: … `` | what is wrong |
| Labels | `scripts/shop.pta:2:9: the setting` | other places that matter |
| Help | ``help: make it a `var` …`` | what to do about it |
| Fix | none here | a change the compiler can make for you, listed as `fix:` |

A fix is a quick fix your editor applies in one step. On the command line it is listed
by its title:

```text
scripts/split.pta:6:22 P0304 `/` divides exactly, which gives a float; on ints use `div`
  help: for whole-number division, use `div` (`7 div 2` is 3)
  fix: use `div`
```

### Find a code in the catalogue

A code never changes across releases, so you can search for it. The
[error catalogue](../reference/errors/README.md) lists every core code with its page.
Each entry has an example that gives the code, and its fix. P0323 is under
[P0320–P0399](../reference/errors/p03b.md#p0323-a-setting-is-changed).

| Codes | Cover |
|---|---|
| P01xx | files: text that isn't Patina |
| P02xx | names that don't exist, and what crosses between mods |
| P03xx | types: values of the wrong type, settings, quantities, optionals |
| P04xx | declarations: names, vars, structs, enums, traits |
| P05xx | events and handlers |
| P06xx | assets, dependencies and data |
| P07xx | failure, `match`, unique values |
| P08xx | the host's prelude, waits and tasks |
| P09xx | values the compiler doesn't build, reloads, saved shapes, limits |

A host's own rules have codes of their own, in its documentation:
[Manifold's catalogue](https://github.com/Manifold-Game/patina-manifold/blob/main/docs/reference/errors/README.md).

## Read a fault

A fault is a mistake the code didn't foresee, such as an `int` that overflows. It stops
the run and undoes it ([Failure](failure.md)). The host reports it with the file and
line it happened at:

```patina
actor Doomed {
    saved var ticks = 0
    var big = 9223372036854775806

    on tick {
        ticks += 1
        print("tick {clock.now()}")
        big += 1
    }

    fn after() -> int {
        return ticks
    }
}
```

```text
$ patina run fault Doomed.after --ticks 3 --fresh
tick 1
undone: tick 2
! fault in Doomed.tick: scripts/doomed.pta:8: `+` overflowed: the result doesn't fit in an int
store Doomed--version = 1
store Doomed.ticks = 1
```

- `! fault in Doomed.tick` names the body that faulted: the actor and its handler.
- `scripts/doomed.pta:8` is the line of the `+=` that overflowed, followed by the reason.
- `undone: tick 2` is a line the faulted run printed. It still shows, marked, though the
  run left no other trace.
- The store keeps `Doomed.ticks = 1`: the second tick's `ticks += 1` was undone with the
  rest of its run.
- The toy's `patina run` ends at the first fault, so tick 3 and the entry call don't run,
  and it exits 1. A game host goes on running from the state the last good run left.

The build carries a table from each fault site to its file and line, which the host
reads. A release built without it (Manifold's `publish --strip-debug`) still faults at
the same place, but says its reason alone.

## Test your scripts

Patina has no test syntax and no `patina test` command yet. What you can use today:

- `patina check` in CI. It exits 1 when any script has an error, and needs no game.
- `patina fmt --check` in CI, which exits 1 when a file isn't formatted.
- `patina run` on the toy, as a scripted test. `--fresh` starts from an empty store,
  `--ticks` sets how long to run, and `--fire` fires the toy's events at chosen ticks.
  Name an entry function that returns an `int`, and its answer is printed after `=`.
  Compare the whole output with a file you saved from a good run. This works for code
  that builds on the toy; code that uses a game host's words is tested with that host's
  tools.

The compiler's own tests work the same way. Each program in `conformance/core/` of the
patina-lang repository has a `// run:` line that says how to run it. Beside it, a `.out`
file holds its expected output. The suite runs each program on three runners, and all
three must print that output.

## In the reference

- [The language reference](../reference/README.md): every construct, and how its
  examples are tested
- [Error codes](../reference/errors/README.md): every core diagnostic, its example and
  its fix
- [Upgrades and reloads](../reference/errors/p09b.md): P0950 to P0999, the reload checks
  among them
- [Failure](../reference/failure.md#faults): faults and what they undo
- [Interfaces](../reference/interfaces.md): the format `patina interface check` reads
- [Writing a host](../hosts.md): swapping a running mod's code, and how a host reports
  faults
