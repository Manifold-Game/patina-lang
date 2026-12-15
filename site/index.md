# Patina

Patina is a scripting language for games. It is meant to be as easy to pick up as
GDScript while reading like Rust. It compiles to WebAssembly, and it applies your edits to
a running game the moment you save.

**[Get started](book/getting-started.md)** · **[Editor setup](book/editor-setup.md)** ·
**[Learn to program](learn/index.md)** · **[Reference](reference/index.md)**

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

## What makes it different

- **A run that fails is undone.** Every handler runs as one unit of work. If it fails
  partway, everything it changed is put back, so a bug can't leave the game half-updated.
- **Quantities carry their units.** `20m`, `1.5s` and `30/min` are checked, so a distance
  can't be passed where a time belongs.
- **Waiting is part of the language.** `wait 3s` pauses a task, and a paused task survives
  saves and reloads.
- **Mods call mods safely.** A mod offers a public surface, and the compiler checks every
  call against it.
- **One language, any engine.** The compiler knows no engine. A host describes itself in
  data, so the same language runs in Manifold, in Bevy and in your own engine.

## Where to start

| I want to… | Go to |
|---|---|
| Learn to program, starting from nothing | [Learn to program with Patina](learn/index.md) |
| See what Patina is and who it is for | [Introduction](book/introduction.md) |
| Build the toolchain and run my first script | [Getting started](book/getting-started.md) |
| Get errors, completion and formatting in my editor | [Editor setup](book/editor-setup.md) |
| Learn the language chapter by chapter | [The Patina book](book/units-and-state.md) |
| Map what I know from another language | Coming from [Luau](book/coming-from-luau.md), [GDScript](book/coming-from-gdscript.md), [Python](book/coming-from-python.md) or [Rust](book/coming-from-rust.md) |
| Look up an exact rule | [The language reference](reference/index.md) |
| Find out what an error code means | [Error codes](reference/errors/index.md) |
| Make a game mod for Manifold | [Manifold's modding docs](https://docs.manifold.quest/) |

Patina is open source under the MIT licence:
[github.com/Manifold-Game/patina-lang](https://github.com/Manifold-Game/patina-lang).
