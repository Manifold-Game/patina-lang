# Mods and dependencies

A **mod** is a folder with a `mod.toml`, scripts under `scripts/`, data under `data/` and
assets under `assets/`. Its id (`beltworks`) is the namespace of its keys
(`@beltworks:conveyor`), unless its `mod.toml` names another `namespace`: every base
library pack (`base-items`, `base-logic`) keys what it declares under `base:`
(`@base:door_creak`, the component `base:coin_purse`). Its functions are still named by
its id. It builds into one component the engine loads.

## One namespace

A mod's scripts make one namespace: what one file declares, every other file uses by its
bare name. Inside a mod, `pub` matters only for what other mods see; a component's vars are
changed only by its own code, through its functions, except a `pub var`, which any
component of the mod changes (`purse.coins += 5`, `p.Purse.coins = 0`).

## Dependencies

A mod lists the mods it builds on under `[deps]` in its `mod.toml`. It is built against
the `pub` surface of each, and nothing else of them: a mod it doesn't list is unknown
("frostcraft doesn't depend on beltworks").

- A dependency's `pub` names are visible bare. The mod's own names win, so adding a
  dependency never changes code that worked.
- Code writes a mod's id with `_` for each `-` in it: base-logic is `base_logic`
  (`import base_logic.Zone`, `base_logic.Zone`, `if mod base_logic`), since `-` is
  subtraction in code. Two mods it could be, one with `_` there and one with `-`, are an
  error where named (P0609).
- A mod's name, its own or a dependency's as code writes it, is reserved: no local,
  parameter, var, setting, function, `needs` name or event takes it (`let base_logic =
  3` is P0232), since `base_logic.Zone` names that mod's type. A field, a case and a
  label may be any word.
- A name two dependencies share, a component's or a type's, is in scope from neither,
  and using it bare is an error where it is used (P0609). Say which by its mod (`needs
  belt: beltworks.Conveyor`, `world.all(minecarts.Conveyor)`, `beltworks.Speed.fast`,
  `beltworks.Pos(x: 1)`, a found block's `thing.block?.beltworks.Conveyor`, an entity's
  component `by.belta.Gauge`, `by.belta.Gauge?`, a var's `var kept: belta.Gauge? =
  none`), or rename one for a file. A mod named there with no such `pub component` is
  P0438. Each dependency's own surface still
  names its types bare: `beltworks`' `fn set(s: Speed)` takes beltworks' `Speed`, and its
  `pub type Pace = Speed` is beltworks' `Speed` too. A value a qualified query
  found carries the qualification: in `for belt in world.all(beltworks.Conveyor)`,
  `belt.Conveyor` is beltworks', as long as the value is known to carry only one
  `Conveyor`.
- A dependency's type that the mod's own type of the name hides is held under its mod's
  name too: with the mod's own `struct Pos`, beltworks' is `beltworks.Pos` in the mod's
  code (or imported under another name), and bare `Pos` is always the mod's own. What
  the dependency's type is to the engine (a motion's kind, what a struct offers) stays
  that mod's to declare: the mod declares only its own.
- A data file names a struct by its own name, never by its mod: the engine reads the
  file as written and finds the struct of that name in the kind's mod first, then in
  the mod writing the file and the trait's mod. `beltworks.Pos(…)` in a data file is an
  error that says to write `Pos(…)` (P0610).
- `import beltworks.Conveyor` at the top of a file names a dependency's `pub` component
  or type bare in that file, and `import beltworks.Conveyor as Belt` names it `Belt`
  there instead. An import names only a dependency's `pub` name, never takes one of the
  mod's own names, and holds only in its own file; the mod's own names need none.
- A script names its own mod's assets and its dependencies'. An asset that only a mod it
  doesn't list declares is an error where it is named.
- A `match` on another mod's enum always needs `else`, so adding a case to a `pub enum` is
  a compatible change.
- A dependency marked `optional = true` (`pumps = { version = "^0.1", optional = true }`)
  may be missing. Its names exist only inside `if mod pumps { … } else { … }`, whose block
  runs when it is loaded, as the engine says for the load (P0621); a component can't
  `needs` one of its components. The block is checked against its surface. Naming a
  required dependency there is a warning, since its block always runs (P0623).

## What crosses between mods

Across mods only `pub` things exist: components, blocks, functions, events, traits,
enums, structs, amounts, `pub let` settings and `pub var`s. A public signature must be public all the way down: a
`pub fn` can't take a type that isn't `pub`.

An `internal fn` stays its own mod's: every component of the mod calls it, and so does
the engine, and no other mod does. A dependent that names it gets P0230 when it is built,
and the engine refuses another mod's call of it however it is reached, so a dependent
built while it was `pub` can't call it either. Its mod's surface names it in a comment
(`// internal fn tell`) and doesn't declare it.

- **Calls.** `by.Purse.add(1)` calls another mod's `pub fn` on a `pub` component. The call
  runs as that mod, under its permissions, inside the caller's run and on its fuel. When
  a player caused the run (a use, a request, a press), the player follows the call: the
  callee's edits are checked as them, within what the callee may do itself. A
  `fails` function's failure undoes only that call and is the caller's to handle, as a
  mod's own is (`p.Purse.withdraw(5) ?? return`); a crash undoes the caller's whole run
  and counts against the callee. Calls nest at most 32 deep, and a chain may come back into a
  mod already in it at most twice. Unique values (amounts, stacks) pass across such calls,
  and using one after passing it is an error. A function that can fail is called and
  handled as the mod's own (`p.CoinPurse.withdraw(2) ?? return`), when what it fails with
  crosses; a parameter with a default may be left out, as in the mod itself. A function
  that waits isn't called from another mod yet.
- **Needs.** A component may `needs` a dependency's `pub` component (`needs hinge:
  Hinge`): its runs go only where the entity carries both, `hinge.toggle()` calls the
  dependency's `pub fn` on the same entity, and `on hinge.opened` hears its `pub event`.
  Client code and a block's code need only their own mod's components (P0223).
- **World components.** `world.Mail` names a dependency's world component as
  `world.Waves` names the mod's own; its calls go through the host to the world's
  carrier.
- **Vars.** A `pub var` of a `pub` component is read by other mods (`v.Vault.visits`, or
  `vault.visits` through `needs`), through a function its mod makes for it, so its
  layout stays the mod's own; an amount reads as how much it holds. Other mods never
  write it (P0213).
- **Settings.** A `pub let` of a `pub` component is read by other mods as a `pub var`
  is (`belt.speed`); a plain `let` is its own mod's (P0231).
- **Events.** A `pub event` reaches handlers in mods that depend on its raiser, and so do
  the events of the `pub` traits a dependency's component offers (`on belt.thawed`, through
  `needs`). A trait's event is heard from whatever offers the trait, in any mod:
  `on Watched.changed(thing: Watched)` runs on the entity that raised it, given the thing
  that offers the trait there. A component offering the trait raises it with `emit`.
- **Traits.** A `pub trait` in one mod can be offered by components, blocks and structs of
  any mod that depends on it, and `world.all(Trait)` finds things of every loaded mod
  that offers it. Values cross as plain values and quantities, `bool`, `string`, `text`,
  places, `Entity`, a `Team` or another placed thing (by its lasting id), a `T?` of any
  of these, and `pub` enums and structs of those, a `text` inside them too. A call to a
  `pub fn` also carries lists and maps of those, each side building its own, of entities
  and players too, in an optional or an enum's case too, and things and trait values. A
  trait's call and an event carry the same: lists, maps, things and trait values.
- **Waiting.** A dependency's function that waits (its surface marks it `// waits`) is
  called where the caller may wait, and the caller waits with it as one task: the
  callee's body runs in a task of its own mod, from the next tick, and the caller resumes
  with what it gave back. `start`ing one, or racing one in `wait first`, isn't built.
- **Data.** Data files may build a dependency's `pub` structs by name, and the mod writes
  files of a dependency's `pub data` kind in its own `data/` folder, where a field of the
  dependency's trait takes the mod's own structs that offer it too
  ([Data files](components-and-data.md#data-files)); its keys stay
  addressable, and its models' sockets are sockets a script names
  (`entity.socket(@base:hand_r)`, base-humanoid's hand).

Contracts between mods live in a mod both sides depend on: the base library for common
words (`Freezable`, `Burnable`), or a contract mod (`kind = "contract"` in `mod.toml`)
holding only traits, enums and structs (a trait's events and defaults included, a struct's
functions not: a contract ships no code, P0448). A contract mod builds no component: its
package holds its surface (`interface.pta`), which dependents build against as they would
against its scripts, and `patina publish` packs it as a mod without code. It loads only so
that a dependency on it resolves; its `mod.toml` names no `wasm`, `[runtime]` or
`[permissions]`.

In the examples below, the first group is the mod `base` and the second a mod that lists
it under `[deps]`:

```patina mod=base id=base file=scripts/base.pta
pub trait Freezable {
    fn freeze(length: time) acts
}

pub enum Element { fire, frost, storm }

pub component Purse {
    var coins = 0

    pub fn add(count: int) {
        coins += count
    }
}
```

```patina mod=frost deps=base file=scripts/frost.pta
component Pond: Freezable {
    var frozen_for = 0s

    fn freeze(length: time) acts {
        frozen_for = length
    }
}

component FrostStaff {
    let element = Element.frost
    var hits = 0

    on use(by: Player with Purse) {
        for f in world.all(Freezable, within: 10m, of: entity.position) {
            f.freeze(5s)
            hits += 1
        }
        match element {
            .frost => by.Purse.add(hits)
            else => {}
        }
    }
}
```

## Extending another mod's type

A **glue mod** depends on two others and makes them work together, using only their `pub`
surfaces. `extend Pump: Watched { … }` offers a trait for a dependency's `pub component`:
a search by the trait (`world.all(Watched)`) finds the component, and a call of the trait's
function on it runs the glue's. Its name may be qualified by its mod (`pumps.Pump`).

Inside, `self` is the component on the entity, as a needed one is: its `pub` functions are
called and its `pub var`s read through the host, and nothing of it can be written, which
stays its own mod's. The glue holds nothing on the entity. It writes every function of the
trait it offers that has no default, as a component does (P0425). The trait's events are
the component's own to raise, so a glue doesn't raise them.

A glue mod extends a dependency's `pub block` the same way: `extend belta.Conveyor: Shiny
{ … }` offers the trait for that block type, under the type's key the dependency's surface
names, so a search by the trait finds its blocks and a call runs the glue's function on
one of them. Inside, `self` is that block as a search finds it: asked where it is
(`self.position`, its cell's centre; `self.cell`, its `BlockPos`, which `world.set_block`
and `world.block_at` take) and what type it is. Its state, the block's properties, stays
its own mod's. There is no entity there, so a function that acts at a place it is given
reaches the world: `play_cue(@glue:crackle, at: self.position)` plays the sound at the
block for the players near it, as it would from an entity. A function that acts on an
entity (`make_noise`) is no block's (P0438). A block's own code is the same.

```ron mod=belta id=belta file=assets/blocks/conveyor.block.ron
Block(
    name: "belta:conveyor",
    properties: [(name: "running", kind: Bool, default: true)],
)
```

```patina mod=belta id=belta file=scripts/belta.pta
pub trait Shiny {
    fn shine() -> int
}

pub block Conveyor {
}
```

```patina mod=glue deps=belta file=scripts/glue.pta
extend belta.Conveyor: Shiny {
    fn shine() -> int => self.cell.y + round(self.position.y / 1m)
}
```

A name no dependency gives a `pub component` or a `pub block` is P0424, and a mod's own
component or block type offers its traits where it is declared. Each type offers a trait
once per server: when two mods offer one trait for one component or block type, the engine
keeps the mod loaded first and refuses the later one, naming both.

## Permissions

What a mod may do beyond its own entities is the engine's to grant: a mod lists the
permissions its own operations use under `[permissions] uses` in `mod.toml`
(`build.state` to change block properties, `item.give`, `world.manage`, `team.manage`,
`message.send`). An experience's own game mods hold the common ones by default; any other
mod needs the server operator to grant them. The build checks the calls that always need
a node against the list (P0445: `ItemStack.mint` needs `item.give`, `Inventory.take`
`item.edit`, a block's property write `build.state`), with a quick fix that adds it. Safety is the engine's to enforce, never the
compiler's; but where a call always needs a node (`ItemStack.mint` needs `item.give`,
changing a block's properties `build.state`), the build of a mod folder holds the call
against `uses` and says what is missing, with the fix that adds it (P0445).

## Versions

Each build writes the mod's interface: everything `pub` with its types, trait contracts
and event values. A trait's identity comes from its source (its mod, its name and the
shape of its functions), never a position, so mods built separately agree on it, and a mod
built against another shape of a trait is never called with values it can't read.

A component built to ship (`patina build --ship`, `patina publish`) carries the interface
(its `patina:interface` section), so a dependency given as a folder with its `mod.toml`
and that component, and no `scripts/`, is built against as its scripts would be. So is its
published package: `--with pumps.mod` reads the archive as the folder it was packed from, its
component being `mod.wasm`. A contract mod's package carries its surface as `interface.pta`
at its root, which the engine's packer packs beside `mod.toml` (and refuses a contract
without).
A published component keeps its `manifold.debug` section, so an error in a release names
its file and line (never the source); `patina publish --strip-debug` leaves it out.

`patina publish` grades each release's interface against the last release's, which it
keeps in `.patina/interface.pta` with the version it went out as:

- **breaking:** something a dependent may use is gone or changed: a `pub` item, a
  function's signature or its marks, an enum's case, a struct's field, a trait's
  function, or a trait function or struct field added with no default; a `pub fn` made
  `internal` is gone; a public data key is gone; a `pub type` alias gone, no longer
  `pub`, or naming another type;
- **compatible:** only additions (a public data key among them), or something newly
  marked `deprecated("…")`; a `pub type` alias written another way that spells out the
  same type (`Entity with Mood, Stats` for `Entity with Stats, Mood`, or an alias it
  names written out);
- **internal:** the interface is the same (an `internal fn` added or changed is).

A type qualified by a mod is graded by the mod's id, so `base_logic.Zone` and
`base-logic.Zone` are one type.

A version that understates the grade is refused before anything is packed, and the
refusal names the least version that says it. From 1.0, breaking needs a new major
version and compatible a new minor one. Below 1.0 each moves down one place, as Cargo
reads versions: breaking (a removal or a change) needs a new minor version, and
compatible (an addition) a new patch, so `0.4.1` with a function added goes out as
`0.4.2`, and with one removed as `0.5.0`. The same version packed again is the same
release only if its interface is.

The recorded interface says what each `pub fn` reads and changes, on a comment line
just above it, worked out from its body and everything of its own mod it calls:

```text
pub component Gauge {
    // reads level; changes nothing
    pub fn level_now() -> int // computes only
    // reads level, peak; changes event filled, level, peak
    pub fn fill(n: int)
}
```

A var or a setting of the function's own component is named alone (`level`), one of
another of the mod's components with it (`Meter.peak`); a host member by its type
(`Entity.position`), reading when the host admits it in `read` mode and changing
otherwise; `event filled` for an event it emits, `adds Frozen` for a component it adds,
`Coins.mint` for an amount it makes, `random`, `block` for a block's properties; another
mod's function by that mod (`belts.Belt.push`), reading when its surface says it
computes only. Each side is sorted, `nothing` when empty. The line is for the people
who read the release: a dependent builds without it, and grading ignores it, so a
function that comes to read or change something else is internal, unless that costs it
its `// computes only`, which is breaking.

`patina build` and `patina watch` don't write `.patina/interface.pta`: it is the
record of the last release, what the next publish is graded against, and a build is no
release. A dependent beside the mod (`--with`) reads its surface from its scripts, or
from the `patina:interface` section of a built component, whichever the folder has.

In a development session, `patina watch <provider> --dependent <folder>` builds each
dependent again whenever the provider changes. An edit that breaks a dependent is
refused: the dependent's errors are reported at its own call sites, and nothing is
written, so the game keeps the last provider and dependents that compiled. An edit that
changes nothing a dependent uses writes the provider alone; one that changes what a
dependent is built with writes both, and the engine swaps them in together.

The interface includes the mod's public data keys: every key its own data and assets
declare in its namespace (`@pumps:pump` as an item, `@pumps:pipe` as a block), with its
kind. A dependent's data and scripts name them, and saves keep them, so a key removed or
renamed is a breaking change, unless the renamed entry keeps its old key:

```ron
// pumps 0.3.0: data/items/pump.ron, released in 0.2 as pumps:old_pump
ItemKind(id: "pumps:pump", was: ["pumps:old_pump"], components: {})
```

A script or data file that names `@pumps:old_pump` still builds, as `@pumps:pump`, with a
warning (P0449) and a fix; the engine reads data, patches and saves the same way. A
rename that keeps its old key is compatible; dropping the old key before the next major
version is breaking. Keys listed by hand in `assets.txt` aren't the mod's own and aren't
graded. A release recorded before keys were graded compares none.

`deprecated("why")` before an item or a member (on its line or the one before) keeps it
working, on the interface with its words, until the mod's next major version. A member is
a component's function, event or `pub var`, a struct's field or a trait's function. A
dependent that names it, calls it, hears it, reads the field or gives it in a struct's
value gets a warning, P0449, with those words.

```patina
pub component Bank {
    var held = 0

    deprecated("use `put`") pub fn deposit(n: int) {
        held += n
    }

    pub fn put(n: int) {
        held += n
    }
}
```

**Not built yet:** running an `if mod` block,
which waits for the engine;
aliases for renamed data keys, which the engine's data registry keeps; hearing a trait's
events from a mod this one doesn't depend on, which waits for the engine. Still open: naming other mods an `internal fn` admits besides its own (after 1.0; the
engine's declaration already holds a list).
