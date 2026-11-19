# Patina

Patina is a scripting language for games. It is meant to be as easy to pick up as
GDScript while reading like Rust, to compile to WebAssembly, and to apply edits to
a running game the moment you save. It is built for
[Manifold](https://github.com/Manifold-Game/manifold) and designed so other engines
could host it.

> **Status: sixth slice running.** The compiler goes end to end for a click counter,
> the locked door and its hinge (example 1), the coin and the coin purse (example 2),
> the round-based minigame (example 3) and the predicted frost staff (example 12): source to a component that Manifold loads,
> reloads live on save with its state kept, keeps the old code on a compile error, and
> reports a runtime fault at its source line; settings, components that need each
> other, units, conserved amounts, calls that can fail, events between components,
> host calls, world components and `wait` (paused calls that survive a live reload,
> `wait first`, `defer` on a cancel) work in the game; edits that change a component's
> fields apply live and across a restart (new vars, `was` renames, `upgrade(old)`), a
> paused call such an edit loses is restarted by `on load`, and an edit the game can't
> take live is reported at its line; a `predicted on press` handler runs at once on the
> player's machine and on the server from one source, its `server { }` only on the
> server, checked for what only the server may do at the line, undone cleanly when the
> server disagrees (with the line it disagreed at), and reloaded on both machines when
> it is edited; and each example's deliberate mistakes give their designed diagnostics
> ([architecture](docs/compiler-architecture.md), slice reports
> [1](docs/slice-1-report.md), [2](docs/slice-2-report.md),
> [3](docs/slice-3-report.md), [4](docs/slice-4-report.md),
> [5](docs/slice-5-report.md) and [6](docs/slice-6-report.md),
> [conformance ladder](docs/ladder.md)). Most of the language is still ahead. The draft
> recogniser (`crates/patina-syntax`) checks the full grammar against the design, and
> `cargo run -p patina-corpus` writes the [gap report](docs/gap-report.md). [The host API page](docs/host-api.md) says how much of
> the design Manifold's host description covers, and how Patina compiles onto it. The language was designed one example
> script at a time: [decisions](docs/decisions.md) records what is settled,
> [the grammar](docs/grammar.md) is a first draft of the syntax, the
> [example corpus](examples/README.md) holds every script and expected error from the
> design, [performance goals](docs/performance-goals.md) records what we expected it to
> achieve, and [performance](docs/performance.md) measures it (`bench/`). The design
> sketchbook itself is `design/sketchbook.html`.
>
> **Patina is a working name.** It has not been cleared as a trademark, so keep this
> repository private and don't announce the name before legal review. Use `patina-lang`
> for package and crate names.

## A taste

```rust
// A door that opens for players carrying the right key.
component LockedDoor {
    needs hinge: Hinge
    let key = @base:brass_key        // a setting: pick a different item in the inspector

    on use(player: Player) {
        if player.inventory.has(key) { hinge.toggle() } else { player.tell("It's locked.") }
    }
}
```

## What lives here, and what doesn't

This repository will hold the language itself:

| Piece | Purpose |
|---|---|
| `patina-syntax` | Lossless syntax trees, the parser and the formatter (`patina fmt`) for `.pta` files |
| `patina-host` | The host bundle a host gives the compiler, as typed tables |
| `patina-sema` | Names, type checking, errors and quick fixes |
| `patina-ir` | PIR, the mid-level IR, and the runtime library |
| `patina-wasm` | Code generation to WebAssembly and components, and the debug section |
| `patina-manifold` | Manifold's backend: bindings, parts, declarations, glue, the package |
| `patina-db` | The incremental database the build and the language server share |
| `patina` | The command: `build`, `check`, `watch`, `publish`, `fmt`, `lsp` |
| `patina-lsp` | The language server (`patina lsp`): diagnostics as you type with their quick fixes, completion and signature help, hover and go to definition (in scripts, data and screen files; into the host's prelude and a dependency) and formatting, over the same database as the build |
| `std/` | The standard library, mostly written in Patina |
| `docs/` | The specification and design records |
| `tests/` | Source files paired with their expected errors or output; `tests/mods/` holds mods the tests build |
| `e2e/` | End-to-end tests against a host engine, in their own workspace |
| `examples/` | The design corpus: example scripts, deliberate mistakes with their expected errors, and decision fragments |
| `design/`, `tools/` | The design sketchbook, and the script that exports it into `examples/` |

The compiler must itself compile to `wasm32-unknown-unknown`, so the studio and the
browser can run it.

The runtime stays with the host. In Manifold's case, that is the engine repository: it
loads Patina's WebAssembly, carries components and events across the sandbox, saves
paused code with the world, and swaps code into a running game.

## Hosts

The compiler knows nothing about any particular engine. A host gives it a
**host description**: which built-in kinds exist (Manifold has `Entity`, `Player` and
`Team`, and the scopes `World`, `Realm` and `Experience`) and their members, which events
the engine raises (with their channels, scopes and payloads), which asset namespaces `@`
literals may name, the effect class, side and call modes of every host function, the
payload schemas, and which features are available (`sync` is one; `predicted` joins it).
Manifold is the first host; its description is `host.json`, generated in the engine
repository. Until Manifold ships with Patina, it is the only host we support.

## Licence

Not chosen yet.
