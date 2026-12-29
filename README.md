# Patina

Patina is a host-neutral scripting language for games. It is meant to be as easy to
pick up as GDScript while reading like Rust, to compile to WebAssembly, and to apply
edits to a running game the moment you save. The compiler knows no engine: a host
describes itself in data, and the compiler builds against that description.

Packages and crates are named `patina-lang`.

## A taste

On the toy host, the core's own small test host:

```rust
actor Counter {
    saved var count = 0          // `saved`: the host keeps it between runs

    on start { print("starting at {count}") }

    on tick {
        count += 1
        print("tick {clock.now()}: count {count}")
    }
}
```

```sh
cargo run -p patina-toy -- run hosts/toy/examples/counter Counter.total --ticks 3
```

On the Bevy host, the same language with Bevy's words: a script component turns its
entity every frame.

```rust
script Spinner {
    let speed = 90deg/s

    on update {
        entity.rotate_y(by: speed * time.delta)
    }
}
```

`actor`, `saved`, `on tick`, `script` and `on update` are words a host declares; `let`,
`var`, `fn`, `on start`, quantities such as `90deg/s` and everything else are the
language's, the same on every host.

## Documentation

- **[The language reference](docs/reference/README.md)**: every construct, type and
  rule, for any host. Every example on it is built by the test suite on the toy host.
- **[Error codes](docs/reference/errors/README.md)**: each core diagnostic, with a toy
  example that gives it and the fix, or why no toy script can give it.
- **[Interfaces](docs/reference/interfaces.md)**, **[the value
  encoding](docs/reference/value-encoding.md)** and **[signatures](docs/reference/signatures.md)**:
  what another language's toolchain writes and reads so its mods and Patina's call each
  other.
- **[Editor setup](docs/book/editor-setup.md)**: the VS Code extension, and `patina lsp`
  in Neovim, Helix, Emacs and other editors.
- **[Writing a host](docs/hosts.md)**: from nothing to scripts running in your engine:
  the host bundle, the profile of words, instances, paused calls, memory, and mods that
  call each other across languages.
- **[Design decisions](docs/decisions.md)**: why the language is as it is, each decision
  with the test that proves it.
- **[The toy host](hosts/toy/README.md)** and **[the Bevy
  host](https://github.com/Manifold-Game/patina-bevy)**: two hosts to copy.
- **[Conformance](conformance/core/)**: programs with their expected output, run on the
  interpreter, the core module on wasmi and the component on wasmtime, which must agree.
- **[The grammar](docs/grammar.md)** and **[the compiler's
  architecture](docs/compiler-architecture.md)**.
- **[`llms.txt`](llms.txt)**: a compact summary of the language and the host model for
  AI assistants.

## Hosts

A host is the program that runs Patina code. It gives the compiler a **host bundle**:
the WIT of the functions a script may call, a prelude naming them in Patina, and a
`host.json` joining the two, with the words its scripts write and how it runs a script.

- **The toy host** (`hosts/toy`, `crates/patina-toy`) is a complete host in four files,
  small enough to read in a sitting. It is the core's own test host, and its program is
  `patina-toy` (`check`, `build`, `run`, `lsp`), which the `patina` command runs for a
  toy project.
- **The Bevy host** runs scripts as components on Bevy entities: per-entity state,
  `Transform`, time, input, spawning, waits. It lives in its own repository,
  [patina-bevy](https://github.com/Manifold-Game/patina-bevy), and depends on this one
  by git. It is a starter that shows hosting Patina is easy; full Bevy support is for
  the community to grow from it.
- **Manifold** is the first game host. Its layer (the Manifold backend, its `patina`
  command with `publish` and `watch`, its conformance ladder and its end-to-end tests)
  lives in its own repository,
  [patina-manifold](https://github.com/Manifold-Game/patina-manifold), which depends on
  this one by git.
- **Your own.** [Writing a host](docs/hosts.md) says how; copy the toy to start.

## What lives here

| Piece | Purpose |
|---|---|
| `patina-syntax` | Lossless syntax trees, the parser and the formatter for `.pta` files |
| `patina-host` | The host bundle a host gives the compiler, as typed tables |
| `patina-sema` | Names, type checking, errors and quick fixes; the dialect a host's words form |
| `patina-ir` | PIR, the mid-level IR, and the runtime library |
| `patina-interp` | The PIR interpreter: the reference tier every program is checked on |
| `patina-wasm` | Code generation to WebAssembly and components, and the debug section |
| `patina-backend` | What the core sees of a host's backend (`HostBackend`) |
| `patina-link` | The generic half of a backend: codecs, glue and the link for any host bundle |
| `patina-db` | The incremental database the build and the language server share |
| `patina-lsp` | The language server: diagnostics, completion, hover, definition and formatting |
| `patina-cli` | The `patina` command: the front-end that runs each project's host program (`patina-<id>`), and `main_with`, a host program's command line |
| `patina-toy` | The toy host, and its program, `patina-toy` |
| `patina-depth` | How deep a program may nest in every stage before the compiler's stack runs out |
| `patina-fuzz` | Never-crash and differential testing on generated inputs ([fuzzing](docs/fuzzing.md)) |
| `editors/vscode` | The VS Code extension: the `.pta` language, its colouring, and `patina lsp` started for it |
| `conformance/core` | Programs with their expected output, run on every tier of the toy host |
| `bench/` | Compute kernels in native Rust, Lua, Luau, Python and GDScript, for comparison |
| `docs/` | The grammar, the compiler's architecture, the slice reports and the proposals |

The compiler must itself compile to `wasm32-unknown-unknown`, so a studio and the
browser can run it. The runtime stays with the host: it loads Patina's WebAssembly,
carries values across the sandbox, saves paused code and swaps code into a running game.

How the compiler was built is in the slice reports ([1](docs/slice-1-report.md) to
[17](docs/slice-17-report.md)) and the [proposals](docs/proposals/).

## A guard on game words

The core names no game. `crates/patina-syntax/tests/game_words.rs` counts the game words
and old names each core crate still holds (`game_words.allow`), and a count may only
fall: `PATINA_REGEN_GAME_WORDS=1` lowers the file after a change removes some.

## Licence

MIT: see [LICENSE](LICENSE).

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
