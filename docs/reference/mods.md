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
changed only by its own code, through its functions.

## Dependencies

A mod lists the mods it builds on under `[deps]` in its `mod.toml`. It is built against
the `pub` surface of each, and nothing else of them: a mod it doesn't list is unknown
("frostcraft doesn't depend on beltworks").

- A dependency's `pub` names are visible bare. The mod's own names win, so adding a
  dependency never changes code that worked.
- A name two dependencies share is in scope from neither, and using it is an error.
  Naming which one (`beltworks.Conveyor`, or renaming with `import`) is decided and not
  built yet.
- A script names its own mod's assets and its dependencies'. An asset that only a mod it
  doesn't list declares is an error where it is named.
- A `match` on another mod's enum always needs `else`, so adding a case to a `pub enum` is
  a compatible change.

## What crosses between mods

Across mods only `pub` things exist: components, functions, events, traits, enums,
structs, amounts and `pub var`s. A public signature must be public all the way down: a
`pub fn` can't take a type that isn't `pub`.

- **Calls.** `by.Purse.add(1)` calls another mod's `pub fn` on a `pub` component. The call
  runs as that mod, under its permissions, inside the caller's run and on its fuel. A
  failure it reports undoes only that call; a crash undoes the caller's whole run and
  counts against the callee. Calls nest at most 32 deep, and a chain may come back into a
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
  write it.
- **Events.** A `pub event` reaches handlers in mods that depend on its raiser.
- **Traits.** A `pub trait` in one mod can be offered by components, blocks and structs of
  any mod that depends on it, and `world.all(Trait)` finds things of every loaded mod
  that offers it. Values cross as plain values and quantities, `bool`, `string`, `text`,
  places, `Entity`, a `Team` or another placed thing (by its lasting id), a `T?` of any
  of these, and `pub` enums and structs of those. Lists, maps and trait values don't
  cross yet.
- **Data.** Data files may build a dependency's `pub` structs by name; its keys stay
  addressable, and its models' sockets are sockets a script names
  (`entity.socket(@base:hand_r)`, base-humanoid's hand).

Contracts between mods live in a mod both sides depend on: the base library for common
words (`Freezable`, `Burnable`), or a contract mod (`kind = "contract"` in `mod.toml`)
holding only traits, events, enums and structs.

In the examples below, the first group is the mod `base` and the second a mod that lists
it under `[deps]`:

```patina mod=base id=base file=scripts/base.pta
pub trait Freezable {
    fn freeze(length: time)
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

    fn freeze(length: time) {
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

A glue mod that depends on two others can add a function to a type, `extend Type { … }`,
using only their `pub` surfaces ([Items](items.md#extending-a-type)).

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

**Not built yet:** `import`, to rename a dependency's name; optional dependencies and
`if mod name { … }`; `deprecated("…")`; grading a release's changes against the last one
as breaking, compatible or internal; hearing a trait's
events from another mod. Still open: letting a `pub fn` limit which mods may call it.
