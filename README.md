# Patina

Patina is a scripting language for games. It is meant to be as easy to pick up as
GDScript while reading like Rust, to compile to WebAssembly, and to apply edits to
a running game the moment you save. It is built for
[Manifold](https://github.com/Manifold-Game/manifold) and designed so other engines
could host it.

> **Status: on the way to 1.0.** Every script of the design's twelve example games
> (a door, a coin purse, a round-based minigame, a tower defense, an auction house,
> crops, a creature's hooks, a grapple, a freeze spell across mods, editor brushes and
> gizmos, a questbook and a predicted frost staff) compiles to a component Manifold
> loads, and each deliberate mistake gives its designed first error
> ([conformance ladder](docs/ladder.md): 27 of 27 scripts, 36 of 36 mistakes). Code
> reloads live on save with its state kept; paused calls (`wait`, `wait first`, tasks)
> survive reloads, saves and releases; predicted code runs on the player's machine and the
> server from one source, natively and in the browser; blocks, creatures' brain hooks,
> traits across mods, lists, maps, conserved amounts and items, data files and screens
> are checked against the scripts. The tools are `patina build`, `check`, `watch`,
> `publish`, `fmt` and `lsp` (a language server), installable as one archive with its SDK
> ([install](docs/install.md)). What is left before 1.0 is the
> [1.0 checklist](docs/patina-1.0.md).
>
> **The language** is described as it is in the [reference](docs/reference/README.md),
> whose every example is compiled by the test suite, with every error code explained in
> its [catalogue](docs/reference/errors/README.md); the syntax is [the grammar](docs/grammar.md),
> and what a script meets at the compiler's and the engine's limits is
> [limits](docs/limits.md). The design record, with the reasons, is
> [decisions](docs/decisions.md); the [example corpus](examples/README.md) holds every
> script and expected error from the design, generated from the sketchbook
> (`design/sketchbook.html`). How the compiler works is its
> [architecture](docs/compiler-architecture.md), and how it was built the slice reports
> ([1](docs/slice-1-report.md) to [17](docs/slice-17-report.md)).
> [The host API page](docs/host-api.md) says how Patina compiles onto Manifold's host;
> [performance](docs/performance.md) measures it against its
> [goals](docs/performance-goals.md) (`bench/`).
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

## Unit tests live under `tests/src`

A Rust file under `src/` holds product code only. The unit tests of `src/<path>/<file>.rs`
are in `tests/src/<path>/<file>_test.rs` of the same crate, and the source file ends with a
pointer to them:

```rust
#[cfg(test)]
#[path = "../tests/src/<path>/<file>_test.rs"]
mod tests;
```

The path climbs one `../` per folder between the source file and the crate. The tests stay a
child module of the source file, so `use super::*;` and private items work as in an in-file
module. A test module inside an inline module (`mod store { .. }`) points the same way, and
the inline module carries `#[path = "."]`.

`python3 tools/split_tests.py <paths>` moves a file's test modules there, and corrects the pointer and
the test file's place after a source file moves. Run `cargo fmt` afterwards. `python3 tools/split_tests.py --check .`
only reports and exits 1 when something would move; CI runs it. The script is a copy of the
engine's `tools/dev/split_tests.py` (Manifold-Game/manifold); change it there.
