# Modules

A **mod** is Patina's module: a folder of scripts the compiler builds into one
WebAssembly component the host loads. Its scripts are under `scripts/`; what else the
folder holds (a manifest, data, assets) is the host's. The toy's manifest is
`patina.toml`, naming the mod and its host; Manifold's is `mod.toml`.

```toml
[package]
name = "counter"
host = "toy"
```

A mod's **id** (`counter`, `beltworks`) is how other mods and the host name it.

## One namespace

A mod's scripts make one namespace: what one file declares, every other file uses by its
bare name, in any order. There is no `mod` tree inside a mod and no import between its
own files. A name is declared once in the mod (P0402, P0404, P0420).

```patina mod=two-files file=scripts/scores.pta
struct Score {
    points: int
}

fn doubled(s: Score) -> int => s.points * 2
```

```patina mod=two-files file=scripts/board.pta
actor Board {
    var best = 0

    on start {
        best = doubled(Score(points: 4))
    }
}
```

Inside a mod, `pub` matters only for what other mods see. A unit's vars are changed only
by its own code, through its functions, except a `pub var`, which any unit of the mod
changes.

## The public surface

`pub` before an item, or before a unit's member, puts it on the mod's **surface**: what
another mod built against this one may name. A public signature is public all the way
down: a `pub fn` can't take or give a type that isn't `pub` (P0417).

| | Across mods |
|---|---|
| `pub struct`, `pub enum`, `pub trait`, `pub type` | named, built, matched, offered |
| a `pub` unit's `pub fn` | called |
| a `pub` unit's `pub var`, `pub let` | read, never written (P0213, P0231) |
| `pub event` | heard |
| `internal fn` | its own mod's only (P0230) |
| a plain `fn`, `var`, `let`, event | its own unit's or mod's only |

The compiler writes the surface as text: the `pub` items' signatures, which a dependent
is built against and a release is graded by. A change that would break a dependent built
against the last release (a removed `pub fn`, a changed parameter) is a breaking change;
adding things never is.

## Building against another mod

A mod lists the mods it builds on (Manifold's `[deps]` in `mod.toml`; a host's command
reads its own manifest). It is built against the surface of each, and nothing else of
them: a mod it doesn't list is unknown (P0608).

- A dependency's `pub` names are visible bare. The mod's own names win, so adding a
  dependency never changes code that worked.
- A name two dependencies share is in scope from neither, and using it bare is an error
  where it is used (P0609). Say which by its mod: `beltworks.Speed.fast`,
  `beltworks.Pos(x: 1)`.
- A dependency's unit is named by its mod the same way wherever code names a unit, and
  reached on a carrier by that name: `needs belt: beltworks.Conveyor`,
  `world.all(beltworks.Conveyor)`, `if let e: Entity with beltworks.Conveyor = x { …
  e.beltworks.Conveyor.speed … }`. The bare name stays the mod's own: after `with
  beltworks.Conveyor`, `e.Conveyor` is the mod's own `Conveyor`, which `e` isn't known
  to carry (P0212 says which one the `with` names).
- Code writes a mod's id with `_` for each `-` in it: `base-logic` is `base_logic`, since
  `-` is subtraction in code. A mod's name, its own or a dependency's, is reserved: no
  local, var, function or event takes it (P0232).
- `import beltworks.Conveyor` at the top of a file names a dependency's `pub` type bare in
  that file, and `import beltworks.Conveyor as Belt` names it `Belt` there instead. An
  import holds only in its own file.
- A name an import gives stands wherever the type's own name does: in an offer
  (`: Belt`), a `with`, a `match` arm, an `extend`, or a var's starting value.
- A dependency may give a value of a third mod's type (`pub fn at() -> shapes.Pos`). The
  third mod is then one this mod lists too (P0608).
- A `match` on another mod's enum always needs `else` (P0715), so adding a case to a
  `pub enum` is a compatible change.

```patina mod=shapes id=shapes
pub enum Speed { slow, fast }

pub struct Pos {
    x: int
    y: int = 0
}
```

```patina mod=yard deps=shapes
actor Yard {
    var at: Pos? = none
    var pace = Speed.slow

    on start {
        at = Pos(x: 3, y: 4)
        pace = .fast
        match pace {
            .fast => print("fast")
            else => print("not fast")
        }
    }
}
```

```patina mod=renamed deps=shapes
import shapes.Pos as Spot

struct Pos {
    a: int
}

actor Map {
    on start {
        let mine = Pos(a: 1)          // the mod's own `Pos`
        let theirs = Spot(x: 2)       // the dependency's, by its import
        let also = shapes.Pos(x: 3)   // and by its mod
        print("{mine.a} {theirs.x} {also.x}")
    }
}
```

**On the generic backend** a mod calls a dependency's units, and through a trait any
loaded mod's, when its host links calls between mods (`guest.mods`,
[Calls on a data-only host](../hosts.md#calls-on-a-data-only-host)); the toy does. A
host that doesn't refuses the call (P0984). A mod hears a dependency's `pub` events, and
a trait's events raised in any mod, when its host carries events between mods
(`guest.mods.raise` and `hear`,
[Events between mods](../hosts.md#events-between-mods)); the toy does. A host that
doesn't refuses a handler of a dependency's event (P0984), and a handler of a trait's
event there hears its own mod's offerers alone. Manifold's engine runs calls between
mods (each under its own mod's permissions); its reference says how.

## Versions

A mod's surface is what a release promises. Adding to it is always compatible. Removing
or changing a `pub` item, making a `pub fn` `internal`, or losing a mark a host's dialect
writes on the surface (Manifold's `@predicted`) breaks a dependent built against the
last release, and the host's publishing command says so.

The surface a dependent reads is the mod's **interface**: its `pub` declarations, written
as Patina text, which the build carries in the component (or `interface.pta` beside a mod
with no code). Another toolchain writes the same format for its mods, and Patina mods call
them with full checking: [Interfaces](interfaces.md) is the format.
