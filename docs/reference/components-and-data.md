# Components and data

A **component** is behaviour and state on an entity; a **block** is behaviour for a type of
block; **data files** hold what the game's designers write by hand. This page covers what
each holds and how they meet the engine. The members' syntax is in [Items](items.md).

## Components

A component is one thing on an entity. An entity has at most one of each component.
Code reaches its own entity as `entity` (`entity.position`, `entity.despawn()`), and a
sibling component it `needs` by the name it gave it.

A component goes on the thing whose state it holds. A player's data goes on the player's
body: the experience's player archetype lists the components every player carries, and a
component every player carries needs no `with` on a `Player`. Logic for a whole world is a
**world component**, one per world, listed in the experience's data
(`data/scope_components/<name>.ron`); it hears `player_joined`, `player_left`, `dawn` and
`dusk`. A **realm** component is one per realm (a named group of worlds), and an
**experience** component one overall. Code reaches them as `world.Waves`,
`realm.Questbook` (the realm its world is in; `player.realm.Questbook` is the player's)
and `experience.Ledger`.

`entity.add(C)` adds one of the mod's own components to an entity at run time: it does
nothing if the entity already has one, it can't add another mod's component, and a failed
run undoes it. Nothing is ever created by reaching it.

## Settings

A setting (`let`) is tuned for each placed thing in the inspector, and code reads it but
never changes it. Other components of the mod read it too (`turret.reach`); other mods
read only a `pub let` ([Mods and dependencies](mods.md#what-crosses-between-mods)). Its
type picks the inspector's control:

| Setting | Control |
|---|---|
| `let count = 3`, `let reach = 20m`, `let on = true` | a number, a quantity, a switch |
| `let density: 0.0..0.2 = 0.02` | a slider between those ends |
| `let size: 0..100 step 5 = 20` | a slider with notches; the value is on one |
| `let axis = Axis.yaw` | a dropdown of the enum's cases |
| `let sound = @base:door_creak` | a picker of that kind of asset |
| `let hill: Zone`, `let spawn: Marker` | a thing placed in the world, chosen in the viewport |
| `let ids: [int] = [1, 2]` | a list of written-out values |
| `let rule: Rule = Rule(count: 3, delay: 2s)` | a struct, field by field |
| `let spawn_at = Vec3(x: 0m, y: 1m, z: 2m)` | a place in the entity's frame |

A setting with no value points at a placed thing. The studio flags it until it is set,
and the engine won't let code despawn a thing a setting points at. Its type stays `Zone`,
never `Zone?`: reading one that is unset, or whose thing is gone, fails the run with a
message naming the setting. `let goblin: Prefab with Enemy` holds a prefab to what its
things must carry. A setting may be a list of numbers, asset keys, bools or enum cases;
a list of placed things, entities or text is refused.

A setting may be a struct whose fields are values written out (numbers with their units,
bools, enum cases, strings, ones that may be `none`, and structs of those). Its default
is the struct written out, each field labelled: `let rule: Rule = Rule(count: 3, delay:
2s)`, and a field left out takes the struct's default; a field with no default must be
given (P0433). A struct holding anything else, such as a place or an asset, isn't a
setting (P0418), and a struct setting is never `none` (P0414). The engine keeps it as a
record of its fields, which data sets like any setting; the inspector's form for one
comes with the Studio.

A setting may be a place: `let spawn_at = Vec3(x: 0m, y: 1m, z: 2m)`, each axis
labelled and a distance, all three given (P0433). It is in the entity's frame: x east, y
up and z south of the entity as it was placed, turned with it. Code reads it as written,
an offset from the entity; `entity.world_place(of: spawn_at)` is where it is in the world
now, turned about the up axis by the way the entity faces and moved to its feet (server
code's). The engine keeps it as a record of three distances in metres; a gizmo's
`handle.point` and `handle.box` drag one ([The editor](editor.md#gizmos)).

```patina
struct Wave {
    count: int
    gap: time = 2s
    boss: bool = false
}

component Gate {
    let first: Wave = Wave(count: 3)
    let last = Wave(count: 10, boss: true)
    let spawn_at = Vec3(x: 0m, y: 1m, z: 2m)
    var sent = 0

    on use(by: Player) {
        sent += first.count + last.count
        by.look_at(at: entity.world_place(of: spawn_at))
    }
}
```

A setting tuned while the game runs takes effect at once: code reads the new value next
time, and timers re-read their intervals. The component then hears `on settings_changed`
([Events](events.md#settings-changing)). The comment at the end of a setting's line is its
tooltip.

```patina
component Spawner {
    let spawn_point: Marker      // where they appear
    let every: 1s..30s = 5s      // how often
    let batch: 1..8 = 2
    let rare: 0.0..1.0 step 0.25 = 0.25
    var made = 0

    on every every {
        made += batch
    }
}
```

## Vars and who sees them

A `var` stays on the server. `sync var` is sent to every player who can see the entity,
`sync(owner)` only to the player who owns it, and `sync(viewers)` only to players with a
screen open on it (on a block, its cell). `sync(Party)`, where `Party` is a [team
kind](types.md#entities-players-and-teams), is sent to the owner and to the players who
share a team of that kind with them; on a team's own entity, to its members. Each
audience is a part of its own (`hall--viewers`, `hall--team-…`). An item's vars are
`sync` or `sync(owner)`, and a block's cell has no owner and no team (P0406, P0456). A
synced value notifies players' machines when it changes; screens bind to synced vars
only. [Client code](events.md#client-code) reads the `sync` vars and the settings of
what it needs on every machine, and the `sync(owner)` vars on the owner's machine (not
the `sync(viewers)` or `sync(Party)` ones, P0856); it reads them too on an entity it holds (`tower.Part.reach`) and on its world's,
realm's and experience's carriers (`world.Board.wave`).

A var's starting value is a literal. A var of an entity, player or thing type is kept by
lasting id and reads `none` once the thing is gone. A var may be optional (`var anchor:
Vec3? = none`, `var corner: BlockPos? = none`, `var zone: Area? = none`), a list, a map,
or a struct of plain values that may be missing.

## Traits

A component, block or struct offers a trait with `: Trait` after its name, and must have
each function the trait promises with exactly its parameters and result (a default from
the trait counts). A struct's offered functions are called directly, with no table; a
component's are reached through **things**.

A value whose type is a trait is a thing: one component of one entity, or one block,
that offers it. A thing can be asked what the trait promises, plus `.entity`,
`.position` (an entity's position, or a block's cell centre) and `.block`: the block it
is, `none` when it is an entity's component. A
block is asked whether it is a block type by the type's name, the mod's own or a
dependency's `pub block` (two dependencies' blocks of one name are told apart by the
mod's name, `thing.block?.rollers.Conveyor`, or an `import`), giving the same block or `none` (`thing.block?.Conveyor`),
and where it is (`.position`, its cell's centre). `world.all(Trait)` finds every thing that offers it in loaded mods, nearest
first with `within:` and `of:`; a thing may be kept in a `var`, a list or across a wait,
and reads `none` once its entity is gone.

```patina
pub trait Warm {
    fn heat() -> int
}

component Stove: Warm {
    let power = 3

    fn heat() -> int => power
}

component Thermometer {
    var reading = 0

    on every 2s {
        reading = 0
        for w in world.all(Warm, within: 8m, of: entity.position) {
            reading += w.heat()
        }
    }
}
```

## Blocks

`block Name { … }` is behaviour for one type of block. One script serves every block of
the type and costs nothing until something happens to one. Inside, `block` is the block
the run is about (`block.position`). `pub block` puts it on the mod's surface with the
traits it offers and its type's key, for mods that depend on it.

A block type's definition is a file under the mod's `assets/` (`assets/blocks/lantern.block.ron`),
listed in the mod's `data/declarations/blocks.ron`, a list of paths under `assets/`:

```ron
["blocks/lantern.block.ron", "blocks/crop.block.ron"]
```

The definition is the engine's block RON, `Block(name: "game:lantern", properties: [ … ],
settings: { … }, traits: { … }, states: [ … ], …)`. The script is matched to it by its name
in snake case (`block Lantern` is `…:lantern`). The compiler reads `name`, `properties`,
`settings` and `traits`, and of `states` and the model's parts each `when` and a state's
loot table; every other field is the engine's to check. A listed file that isn't there, or
that has no `name:` at its top, is a warning, and the block's script has no definition
(P0453).

- **State** is the block's **properties**, declared in its definition (the `.block.ron`
  file), where its models, collision and light switch on them. Code reads and changes a
  property as `block.stage`, typed from the definition (`0..4`), and the compiler keeps
  every write in range. A `var` in a block is an error, whose quick fix adds the property
  to the definition. Changing a property needs `build.state` in the mod's `uses`.
- **Settings** belong to the type: their values live in the definition's `settings: { … }`
  and fall back to the script's defaults.
- **Looks, light and loot per state** are the definition's, and no script says them. A
  definition's `states: [(when: (props: {"stage": "3"}), …)]` gives the values its `when`
  names:
  - their own light (`light_level: Some(7)`, `light_color: Some("#40C0FF")`);
  - their own model (`shape: Some(Model(…))`, for a type whose shape is a model or a cross),
    or their own textures (`textures: Some(…)`, for a cube);
  - the loot table a break of them rolls (`loot: Some("game:glowcap_ripe")`), in place of
    the type's one item.

  A part of a model may take a `when` too, and is drawn only on those values. A script
  changes the property, and the block looks, lights and drops as its new value says.
  - Each `when` names properties of the definition, and a value each takes, as a string
    (P0625).
  - A state's `loot` names a table the mod knows (P0615).
  - The hover on `block.stage` lists the states that switch on it.
- **Timers** take four forms: `on every 2s` exactly; `on every ~8min`, a chance each tick
  averaging that; `on every 1s, chance: 0.05`, a roll each second; and
  `on every 6min..10min`, a random wait. A block's timer may count in ticks
  (`on every 20t`, a whole count of at least one; elsewhere ticks are refused, P0902). An
  interval that is a setting, or a setting times or over a number (`~grow_time`,
  `stages * 20t`), follows the setting when a data patch or a live edit changes it; one
  that uses a setting any other way is worked out when the mod loads, and the build
  warns (P0446). A chance written as an `if` that is the whole handler, or its
  opening line that leaves it (`if random(in: 0..99) < 5 { … }`), is rolled every time the
  timer runs: the build warns, and its fix moves the chance into the header (P0518).
  A timer whose code opens with a check that reads only the world
  (`if !world.clock.is_night { return }`: the world's own values, such as its clock's,
  values written out and comparisons) has the check asked once for the blocks due in one
  world in one tick, and the code of those blocks runs only where it goes on. Where the
  check returns, the timer is held in that world: none of its blocks there runs, and the
  check is asked again, once a tick, when some of them would have run; once it goes on,
  the timer runs there again. A random wait (`on every 6min..10min`) is not held: its
  check is asked each tick it has blocks due. Every timer of a block stops while the
  game is paused, and each block keeps the time it had left.
- **`needs` on a block** keeps a component of the mod on the block's cell, read when the
  block's run starts and written back when it changed; the block calls its functions. The
  component keeps plain vars, hears no events, has no settings and doesn't wait (P0456),
  and its code names no `entity` (P0465). In `on broken` it reads as it was when the
  block broke; what `on broken` changes in it is not kept, since the block is gone. It
  may also keep coins (`var coins: Coins`) and maps of items or coins keyed by ints
  (`var stacks: [int: ItemStack]`), in the engine's item cells on the block: `on
  broken` reads and takes what the block held (`stacks.remove(0)`), and the engine
  drops what is left once it has run, stacks on the ground and coins to
  lost-and-found. An editor's revert of the block brings back a component that keeps
  only plain vars; one that keeps coins or items comes back with its starting values,
  as a container comes back empty.
- **`Loot.roll(@table)`** rolls a loot table (`data/loot_tables/`) and gives its stacks,
  a list: a `for` loop's list, where each turn holds one stack and hands it on and the
  loop can't `break`, `return` or `wait` (P0726), or kept in a local
  (`let drops = Loot.roll(@game:chest_loot)`), a list of unique stacks (see
  [Things that can't be copied](#things-that-cant-be-copied)). It needs `item.give`.
- `on catch_up(missed: int, away: time)` runs once per block when its chunk loads, with
  how many timer runs it missed and how long it was away.
- `on use(player: Player)` runs for a block whose definition marks it `manifold:usable`.
- **Its events**: `on placed(by: Player?)` when a block of the type now
  stands where another type was; `on broken(by: Player?)` when it is gone; and
  `on neighbour_changed(at: BlockPos, was: Block, now: Block, by: Player?)` when a block
  a face away changed type or state. A handler names as many of the values as it wants,
  in order. `by` is the player who did it: none for the world, a mod, a creature, or a
  player who has left since. A run whose event names a player acts as that player for
  its edits, as `on use` does.
- **In `on broken`**, `block` reads as it was, and writing one of its properties is an
  error (P0498): its cell holds what replaced it. `world.set_block(block.position, …)`
  is an ordinary edit.
- Reading the world: `world.block_at(pos)`, `world.is_empty(pos)`, `block.near(@kind,
  within: n)`. `world.block_at(pos, as: @kind)` reads the cell as that type, its
  properties typed by the type's definition (the mod's own or a dependency's): none
  where it isn't loaded or holds another type. The type is written out (P0450), and one
  with no definition known can't be read (P0499). Read it through `if let` or
  `?? return`; nothing changes the cell through it.
- Editing it: `world.set_block(pos, to: @kind)` and `world.break_block(pos, drops: true)`
  can `fail EditError` (`.unloaded`, `.protected(reason)`, `.busy`); `break_block` gives
  nothing back, so read `world.block_at` first to know what was there.
  `world.can_edit(pos, by: Player? = none)` asks without editing: `false` for any
  refusal, a place not loaded included. Asking `by:` a player needs
  `build.act-as-player` in `mod.toml`'s `uses`. An edit in a run a player caused (a
  use, a touch, a gift, a press, a request, and every call those make or `start`)
  acts as that player: the mod needs `build.act-as-player`, and `build.edit` to lend
  them, and the build says so (P0445). A call into another mod's function runs under
  that mod's permissions, and the player follows it: the callee's edits act as the
  player too, so a function another mod can call that edits needs the same nodes. `world.drop(stack, at: pos)` puts items on the
  ground at the place's middle; ground that can't take them fails the run, which is
  undone. A run's edits are drafts that every later run this tick sees,
  and apply together when it succeeds.
- **Filling an area**: `wait world.fill(area, with: @kind)` fills an `Area` with the
  type's default value over ticks, acting as `set_block` does, and gives how many cells
  changed. It is only waited (P0824). It fails `FillError`: `.refused(reason)`, the
  engine's words (a protection's own, else the case and its code, such as `other:
  too-large`), or `.conflict`, another edit having changed its cells first, with nothing
  written. Handle it where it stands: `?? 0`, `?? return`, or a `match` whose arms don't
  wait, its success named with its type (`n: int => { … }`). `try` can't pass it up,
  since a function that waits can't fail (P0807). A refusal at the call (a place not
  loaded, more than 32,768 cells, 64 of the mod's fills already running) fails the wait
  at once.
- A run that fails is undone, and only that run: each cell a timer or `on catch_up`
  reaches runs on its own, so a failing cell leaves the others' changes standing. Cells
  past the engine's limit of reruns in a tick run in the next tick.
- A block can start tasks and wait; the task belongs to its cell and is cancelled when
  the cell stops being that type.

Blocks are not entities.

```ron mod=paver file=assets/blocks/paver.block.ron
Block(
    name: "game:paver",
    properties: [(name: "count", kind: Int(min: 0, max: 15), default: 0)],
)
```

```ron mod=paver file=assets/blocks/slab.block.ron
Block(
    name: "game:slab",
    properties: [],
)
```

```patina mod=paver file=scripts/paver.pta uses=build.state
block Paver {
    fn pave() {
        let far = block.position.above.above.north.east
        match wait world.fill(Area.box(far, to: block.position.above), with: @game:slab) {
            n: int           => { block.count = min(max(n, 0), 15) }
            .refused(reason) => { block.count = 0 }
            .conflict        => { block.count = 0 }
        }
    }

    on placed(by: Player?) {
        start pave()
    }
}
```

```ron mod=hedge file=assets/blocks/hedge.block.ron
Block(
    name: "game:hedge",
    properties: [(name: "seen", kind: Int(min: 0, max: 3), default: 0)],
)
```

```ron mod=hedge file=assets/blocks/bud.block.ron
Block(
    name: "game:bud",
    properties: [(name: "stage", kind: Int(min: 0, max: 3), default: 0)],
)
```

```patina mod=hedge file=scripts/hedge.pta uses=build.state,item.give
block Hedge {
    let clipping = @game:night_petal

    on placed(by: Player?) {
        block.seen = 1
    }

    on neighbour_changed(at: BlockPos, was: Block, now: Block) {
        if now == @base:water {
            block.seen = 2
        }
        if let bud = world.block_at(at, as: @game:bud) {
            if bud.stage == 3 && world.can_edit(at) {
                world.break_block(at) ?? return
            }
        }
    }

    on broken {
        world.drop(ItemStack.mint(clipping, count: 1, reason: "hedge cut"), at: block.position)
    }
}
```

```ron mod=bloom file=assets/blocks/glowcap.block.ron
Block(
    name: "game:glowcap",
    properties: [(name: "stage", kind: Int(min: 0, max: 3), default: 0)],
    settings: { "grow_time": 300.0 },
    traits: { "manifold:usable": true },
    states: [
        (when: (props: {"stage": "3"}), light_level: Some(7), light_color: Some("#40C0FF"),
         loot: Some("game:glowcap_ripe")),
    ],
)
```

```ron mod=bloom file=data/loot_tables/glowcap_ripe.ron
LootTable(
    id: "game:glowcap_ripe",
    pools: [
        Pool(rolls: Const(1), entries: [
            Item(item: "game:night_petal", functions: [SetCount(Const(3))]),
        ]),
    ],
)
```

```patina mod=bloom file=scripts/glowcap.pta uses=build.state,item.give
block Glowcap {
    let grow_time = 5min
    let spore = @game:night_petal

    on every ~grow_time {
        if block.stage < 3 {
            block.stage += 1
        }
    }

    on catch_up(missed: int, away: time) {
        block.stage = min(block.stage + missed, 3)
    }

    on use(player: Player) {
        if block.stage < 3 { return }
        player.receive(ItemStack.mint(spore, count: 2, reason: "glowcap picked"))
        block.stage = 0
    }
}
```

## Items

`item Lantern { … }` is behaviour for the mod's item kind of that name in snake case
(`game:lantern`), as `block` is for a block type. One script serves every stack of the
kind, and runs only while a stack is active: in an equipment slot its kind lists (both
hands by default; the main hand is the selected hotbar slot), or anywhere in its
holder's inventory with `Carried`. In a chest a stack is an inert value.

```patina
item Lantern: Carried {
    let burn_rate = 1.0
    sync var fuel = 100.0 merge .mean
    var lightings = 0

    on equipped(slot: Slot) {
        lightings += 1
        if item.count > 1 {
            fuel -= burn_rate
        }
    }
    on unequipped {
        fuel -= 0.5
    }
    on load(slot: Slot) {
        lightings += 1
    }
}
```

- `item` is the stack the run is about (`item.kind`, `item.count`, `item.slot`) and
  `holder` the entity holding it. An item is no entity: `entity` is an error (P0465).
- Its `let`s are its kind's settings, valued in the kind's `settings: { … }`.
- Its vars are per stack. A `var` is the server's, a `sync var` every viewer's, a
  `sync(owner) var` the holder's alone. They save with the stack and travel with it
  through chests and trades.
- Stacks of one kind still merge, by the kind and their other data. Each var says what
  a merged stack holds: `.keep` (the default: the stack merged into keeps its value),
  `.mean`, `.min` or `.max` for a number, or `.equal`, which keeps stacks with different
  values apart (a `sync var` only). A split gives both halves the same vars.
- It hears `on equipped(slot:)` and `on unequipped` when its stack becomes active and
  stops, and `on load(slot:)` when its holder comes into the world holding it. A
  logout runs nothing, and its vars are still there at the next load.
- What a var can hold: numbers, quantities, text, enums, places, assets, records and
  lists of them (P0877).
- A function it `start`s may wait: the task belongs to the item and is cancelled when
  the item stops being active, so its `defer` runs (its vars are gone by then). Its
  handlers don't wait in their own code (P0882).
- `predicted on press(@…)` and `on release` run for each of the presser's active items
  carrying it, on both machines. They read and change its synced vars as the player's
  machine shows them: the player sees a change at once, and the server's answer keeps
  it or takes it back. Its plain vars are read and changed only inside `server { }`.
  A plain `on press` is server code: it runs on the server, in the press's own
  reaction, for that stack.
- Its predicted code may start a motion on its holder (`holder.motion.start(…)`), and
  its `predicted on entity.motion.ended(why:)` hears the end of a motion its own
  handlers started, for the stack that started it alone: not its holder's own motions,
  nor another item's.
- It offers traits as a component does (`item Lamp: Carried, Glowing { … }`). Another
  mod's call runs the function on one stack, as `item`, inside the caller's run: it
  reads and changes that stack's vars. Inside an item's code, `item.Glowing?.glow()`
  calls `glow` on the item's own stack through whichever other item on its kind offers
  `Glowing`, and does nothing when none does. Two items on one kind can't offer the
  same function: the later mod is refused when the mods load.
- `item.cooldown_ready("zap")` and `item.start_cooldown("zap", for: 2s)` are a reaction
  cooldown on the holder for this item alone: two stacks of one kind and the same data
  share it, and two Unique items never do. In predicted code the presser sees it at
  once.
- `item.id` is the item's id (`ItemId`): the same for that item as it moves between
  slots and between players, and the same on the server and the holder's machine, so
  predicted code may hand it on. It compares with `==`, keys a map and crosses to
  another mod's `pub fn` (`holder.Tracker.saw(item: item.id)`); it is no number. It
  lasts the session (a reload may change it), so a server component's var keeps neither
  one nor a map by them (P0407); a `client component`'s var may.
- A cooldown kept on the item itself, which follows it to its next holder, is base's
  `Cooldown` with `per: .item`, given the item's id:
  `holder.Cooldown.ready_for(holder, item: item.id)` and
  `holder.Cooldown.start_for(holder, for: 2s, item: item.id)`. The engine keeps the
  time on the stack: it runs down wherever the item is (a chest, the ground, another
  player's hands), a merged stack keeps the longer time, and a split gives both halves
  the same. The holder's machine still sees it at once. Underneath are the body's
  `holder.item_cooldown_ready("zap", item: id)` and
  `holder.start_item_cooldown("zap", item: id, for: 2s)`.

```patina
item Candle: Carried {
    sync var wax = 10.0
    var burnt = 0

    on equipped(slot: Slot) {
        start burn()
    }
    fn burn() {
        defer { world.tell("The candle went out.") }
        while wax > 0.0 {
            wait 1s
            burnt += 1
            wax -= 0.1
        }
    }
    predicted on press(@game:cast) {
        if wax > 1.0 && item.cooldown_ready("flare") {
            item.start_cooldown("flare", for: 3s)
            wax -= 1.0
        }
    }
}
```

The build writes the item's state as the mod's item components
(`data/item_components/lantern.ron`) and the patch that lists them on its kind
(`data/items/lantern.update.ron`). The kind's own file is the mod's, as a block's
definition is.

An item's `upgrade(old)` runs as a component's does: once for each part of a stack saved
by an older release, when the stack loads. A development build's vars carry over by name
and never run it.

Client code reads what the player at its machine holds: `me.Wand` is their first active
wand, or `none`, with its `sync var`s as fields, as their machine shows them (P0883 outside
client code; a plain `var` never reaches it, P0884).

```patina
item Wand: Carried {
    sync var charges = 3
}

client component WandHud {
    on frame {
        if entity != me { return }
        if let w = me.Wand {
            draw.text("{w.charges} charges", at: camera.position + 2m * camera.forward, colour: .yellow)
        }
    }
}
```

**Not built yet:** `on every` on an item (P0872: start a task in `on equipped`) and traits
offered by items.

## Things that can't be copied

An `ItemStack` and a conserved amount are **unique**: they can't be copied, only handed
over, and using one after handing it over is an error. A struct holding one is unique
too, and so is a struct marked `unique struct` (`unique struct Ticket { seat: int }`).
A unique value can't vanish either: it must be given, stored, merged, mailed or
burned, and leaving one unspent is an error at the first line after its last use, with a
quick fix that inserts the hand-over. A value given away in only one branch "might be
gone" after it. A unique value the run holds can't be held across a `wait`.

A list of stacks (`let drops = Loot.roll(@game:chest_loot)`) is unique as a whole: it is
given to a function that takes it, returned, or spent by a `for` over it, each turn
handing its stack on. Reading an item (`drops[0]`, `drops.first`) gives a look, and
`drops.remove(at: 0)` takes one out to hand on (see [Lists](types.md#lists)).

`ticket.destroy()` spends a `unique struct`'s value on purpose. One that holds an item
stack or coins isn't destroyed (P0727): the engine keeps count of those, so burn the
coins or hand the stack on, and what is left then ends with nothing to keep. A `unique
struct` is kept in flight, in a map (`var seats: [int: Ticket] = [:]`, taken out with
`remove`), not in a plain `var`: nothing would take it out of one.

```patina
unique struct Ticket {
    seat: int
}

component Booth {
    var seats: [int: Ticket] = [:]

    pub fn sell(seat: int) {
        seats[seat] = Ticket(seat: seat)
    }

    pub fn tear(seat: int) {
        let ticket = seats.remove(seat) ?? return
        ticket.destroy()
    }
}
```

`amount Coins` declares a conserved amount. Each one has `Coins.mint(n, reason:)`,
`burn(reason)`, `split(n)`, `merge(other)`, `value` and `Coins.zero`. Amounts are whole
numbers, compare with plain numbers, and never do arithmetic. `split` of a value the run
holds gives the new value, and asking for more than it holds fails the run; `split` of a
`var` can fail with `AmountError` (`.not_enough`, or `.busy` while another run holds the
amount). A run's amount and item moves are drafted and apply together when it succeeds.

Items: `ItemStack.mint(kind, count:, reason:)` makes a stack under a fixed reason,
`player.receive(stack)` puts it in the player's bag (the rest at their feet, or kept for
them if the ground refuses), `inventory.give(stack)` fails `BagFull` when it doesn't fit,
and `stack.burn(reason)` ends one. A stack splits and merges as an amount does, and keeps
its count: `stack.split(n)` gives a new stack of `n` of its kind and leaves the stack `n`
fewer (asking for all it holds, or more, fails the run), and `stack.merge(other)` hands
`other` over into it, which must be the same kind of item (a stack kept in a `var` is
taken out first).

```patina
pub amount Coins

component Purse {
    sync(owner) var balance: Coins = Coins.zero

    pub fn deposit(coins: Coins) {
        balance.merge(coins)
    }

    pub fn withdraw(count: int) -> Coins fails AmountError {
        let taken = try balance.split(count)
        return taken
    }
}

component Fountain {
    on use(by: Player with Purse) {
        by.Purse.deposit(Coins.mint(1, reason: "fountain wish"))
    }
}
```

## Data files

A mod's data files are RON, read by the compiler as the engine reads them: a comment or
the inside of a string is never data. `pub data Chapter in "quests/"` declares that every
file under `data/quests/` is a `Chapter`, a `pub struct` of the mod. The compiler checks
each file against it, with errors at line and column; code reads them with
`data.all(Chapter)`.

- A record is the struct's fields in brackets: `(id: "a", count: 3)`. A field with a
  default may be left out.
- Where a field's type is a trait, the data names the struct it builds:
  `kind: Collect(item: "base:wheat_seeds", count: 16)`. It names it by its own name,
  never by its mod, even where code names it `base_quests.Collect`: the struct of the
  name in the kind's mod comes first (P0610 on a qualified name).
- A `time` is written as code writes one, in a string: a number and `ms`, `s`, `min`,
  `h` or `d` (`"1d"`, `"12h"`, `"1.5s"`). Code reads it as a `time`. Text that is no
  time (`"1dd"`, `"1x"`, ticks) is an error at the build (P0611); a data pack no build
  checked that holds one fails the run that reads it, in words. Handed to another mod
  inside a struct a trait value names, a time keeps whole milliseconds.
- An asset is its key as a string (`icon: "game:wheat"`), an enum case its name. The
  compiler checks the key (P0615), and the engine checks it again when it loads the
  data. A kind's files reach every player's machine, and a loot table or a team kind
  only the server's: the server checks such a key, and a key that names none fails its
  load, at the file and field (a data pack's, which no build checked).
- A `ref T` field names a record of the same kind by its `id`; a reference to nothing, a
  duplicate id, or a circle of references is an error at the reference.
- A list of `ref`s marked `any` before its name (`any requires_any: [ref Quest] = []`)
  is one-of: a record comes first once each of its other references can and one of each
  `any` list can, so a circle through an `any` list with a way out is no error, and one
  without is (P0619). `any` on a field that isn't a list of `ref`s is P0631. Marking a
  field `any` in a release is compatible, and taking it off breaking.
- A record whose struct has an `id: string` and leaves it out is an error (P0613) whose
  fix writes one, made once from the record's `title` (`"Seeds of Change"` is
  `seeds_of_change`), else from the struct it builds in a trait's field (a task's
  `kind: Collect(…)` is `collect`), and none of its list's others (`collect_2`). Once
  written it is the file's, so a retitle keeps it: saved progress is keyed by ids.
- A struct of one field may be written with its value alone: `repeat: Every("1d")` is
  `Every(period: "1d")`. A struct of more fields names each.
- A `Script` field names a world component's function that computes only, given a
  `Player` and giving a `bool`, as `Script("world.Homes.has_bed")`: a quest's one-off
  condition. The data file is checked against the scripts it names, both ways: a
  misspelled or deleted function, one that changes something, or one of another shape is
  an error in the data file (P0624). Code calls the field with a player for a `bool`,
  `condition(player)` in the struct's own function or `check.condition(player)` on a
  value: the function the data names, on the world's carrier, as
  `world.Homes.has_bed(player)` would be. The value read alone is the name, a `string`.
- A dependent's data may put a `Script` in a dependency's struct: it names the
  dependent's own world component's function, checked as above, and the dependency's
  code calls it the same way, `condition(player)`. The engine keys the value by the mod
  that wrote it and runs the call in that mod, on the world the calling code's entity is
  in, given the player, for a `bool`; the function changes nothing. A name no mod offers
  as a script, and an engine that can't make the call, give `false`.

```patina mod=book file=scripts/book.pta
pub data Chapter in "quests/"

pub struct Chapter {
    id: string
    title: string
    icon: Item
    stages: [Stage]
}

pub struct Stage {
    id: string
    after: [ref Stage] = []
    count: int = 1
}

component Book {
    var chapters = 0

    on use(by: Player) {
        chapters = data.all(Chapter).count
    }
}
```

```ron mod=book file=data/quests/harvest.ron
Chapter(
    id: "game:harvest",
    title: "The First Harvest",
    icon: "game:wheat",
    stages: [
        (id: "sow", count: 16),
        (id: "reap", after: ["sow"]),
    ],
)
```

A quest's one-off condition, a task of one field written with its value alone:

```patina mod=homes file=scripts/quests.pta
pub data Chapter in "quests/"

pub struct Chapter {
    id: string
    title: text
    tasks: [TaskEntry]
}

pub struct TaskEntry {
    id: string
    kind: QuestTask
}

pub trait QuestTask {
    fn goal() -> int => 1
}

pub struct Check: QuestTask {
    condition: Script

    // Code calls it with a player, for a `bool`.
    fn met(player: Player) -> bool => condition(player)
}

component Homes {
    let bed = @base:bread

    fn has_bed(player: Player) -> bool => player.inventory.count(bed) > 0
}
```

```ron mod=homes file=data/quests/home.ron
Chapter(
    id: "game:home",
    title: "A Place to Sleep",
    tasks: [
        (id: "bed", kind: Check(Script("world.Homes.has_bed"))),
    ],
)
```

A dependency's `pub data` kind is the mod's to write too. A game that depends on a pack
declaring `pub data Chapter in "quests/"` writes chapters in its own `data/quests/`,
each checked against the pack's structs as the pack's own are, its id in the game's own
namespace (`"game:orchard"`). A field whose type is one of the pack's traits takes the
pack's `pub` structs that offer it and the game's own structs that do; a field of the
game's own kinds takes only the game's. The game offers such a struct's functions for
the pack's code to call on the game's record, which the pack's code calls through the
engine. Such a trait is a value even when no struct of the pack offers it: a `pub` trait
a `pub data` kind's records hold is one any mod that depends on the pack may offer.

```patina mod=questbook id=questbook file=scripts/quests.pta
pub data Chapter in "quests/"

pub struct Chapter {
    id: string
    title: string
    tasks: [TaskEntry]
}

pub struct TaskEntry {
    id: string
    kind: QuestTask
}

pub trait QuestTask {
    fn goal() -> int => 1
}

pub struct Collect: QuestTask {
    item: Item
    count: int = 1

    fn goal() -> int => count
}
```

```patina mod=orchard deps=questbook file=scripts/orchard.pta
pub struct Harvest: QuestTask {
    crop: Item
    count: int = 1

    fn goal() -> int => count
}
```

```ron mod=orchard file=data/quests/orchard.ron
Chapter(
    id: "game:orchard",
    title: "The Orchard",
    tasks: [
        (id: "seeds", kind: Collect(item: "base:wheat_seeds", count: 16)),
        (id: "pick", kind: Harvest(crop: "game:wheat", count: 5)),
    ],
)
```

Brain files name script code with `Script("name")` ([Creatures](#creatures)).

## Screens

A screen is data: a `.ui.ron` file, named like an asset. It binds to synced state by a
path that says whose state it is (`me/game:quest_progress.open`, an entity in a list) and
can list the entities with a component (`all(game:counter, first: 4)`). The compiler
checks each binding against the scripts: a wrong component or var is an error in the
screen file, and binding a var that isn't synced is an error whose quick fix adds `sync`
to the var. A `sync(owner)` var reaches its owner only, so binding one under a subject
other than the reader (`me`, or a team of theirs, whose members own it) is a warning
(P0626). A `client component`'s vars are each machine's own, kept on the entity there,
so a HUD layer or a screen on that machine binds them too (`me/game:scope.zooms`): they
show what client code counts on that machine and never reach the server. A synced
optional that holds none is nothing on a screen, whatever it holds when it holds a value
(a `Task?`, a `Team?` or a `WorldSpace?` as much as an `int?`): a comparison with it is
false and `Present` is false. Scripts never push to a screen; the screen follows the state. A player's screen reaches
the server only through [requests](events.md#requests).

A script opens a screen for a player with `player.open_screen(@game:board)`, for each
player on a team with `team.open_screen`, or for every player with `world.open_screen`;
a zone has none, so a game opens one for each player standing in it (`for p in
hill.players() { p.open_screen(@game:score) }`, base-logic's `Zone.players()`);
`close_screen` and `has_screen_open` complete the set. The screen is written out, and its
file's `subject:` says what it is about: a screen about an entity is opened `on:` that
entity, one about a team only on the team, and one about the player, the world, the realm
or the experience takes no `on:`. Opening waits for the run to succeed. A mod opens its own
screens and its dependencies'. `on screen_closed(player: Player, screen: Screen)` hears a
screen the server opened close, on the components of what it is about. A screen about a
block opens for one player from that block's own code, `player.open_screen(@game:oven,
on: block)`: its document's `Block(with:)` names a component the mod's blocks need, by
the engine's key (`game:heat--public`), and its `subject/…` bindings that component's
synced vars. The block doesn't hear its screen close.

```patina mod=stall file=scripts/stall.pta
component Stall {
    sync var looks = 0

    on use(by: Player) {
        by.open_screen(@game:stall, on: entity)
    }

    on screen_closed(player: Player, screen: Screen) {
        looks += 1
    }
}
```

```ron mod=stall file=assets/ui/screens/stall.ui.ron
UiDocument(format_version: 1, root: Screen(
    title: Literal("Stall"),
    subject: Entity(with: "game:stall"),
    root: Label(text: Literal("For sale")),
))
```

```patina mod=hud file=scripts/counter.pta
component Counter {
    sync var clicks = 0

    on use(by: Player) {
        clicks += 1
    }
}
```

```ron mod=hud file=assets/ui/hud/counter.ui.ron
UiDocument(
    format_version: 1,
    root: HudLayer(
        root: ForEach(
            binding: "all(game:counter, first: 4)",
            item_var: "e",
            direction: Vertical,
            spacing: 4.0,
            template: Label(text: Bind("e/game:counter.clicks")),
        ),
    ),
)
```

## Saved state across versions

Component vars are saved by name. When a release changes a component, added vars start
at their starting values, removed vars are dropped, and a safe widening (`int` to
`float`, `T` to `T?`) converts by itself. Changing who sees a var (`var` to `sync var`)
starts it again, since each audience is saved separately. A var that holds items or coins
can't be removed: empty it in one release, remove it in the next.

- `var load = 0.0 was items_on_belt` renames a var and keeps its values. The editor's
  Rename writes the `was` for you, and the new name everywhere the mod writes the old
  one: its scripts, its screens' bindings, its brain files' and data files'
  `Script("…")`s, and its archetypes' fields that set the var
  (`"game:belt--public": (load: 2.0)`). Renaming a component renames its keys in the
  archetypes too, and warns that things a game already saved keep the old key.
- `let reach = 4m was range` renames a setting the same way: a placed thing's saved
  value of `range` loads into `reach`. The editor's Rename writes it, and the new name
  in the archetypes' fields of the settings part (`"game:lamp--settings": (reach: 6m)`).
- `rain was drizzle` in an enum renames a case and keeps its saved values, wherever the
  mod's vars hold the enum (in a list, a map, an optional or a struct's field). Several old names go in brackets, newest first: `storm was [gale, squall]`.
- `struct Plate: Shape was Square` renames a struct. A struct's name is saved only as
  text a script kept (`"{shape}"` in a `string`), so `x.names` gives a trait value's
  struct names, today's first (`["Plate", "Square"]`), for code that compares one.
- Data files use today's names: an old case or struct name in one is an error that
  names it now and offers to write it.
- `upgrade(old) { … }` runs once per saved component from an older release. It reads the
  old fields as optionals (`if let t = old.time_left { … }`, `old.x ?? 0`), every part's
  (a var that moved from `var` to `sync var` too), sets only this component's vars, and
  can't call functions, wait, emit or reach the world. It sets ints, floats, times,
  angles, bools, text and enum cases. An old enum var reads the case its release saved:
  when the enum's cases changed since, it is a type of its own (`Weather as saved`),
  compared with `==` (`if w == .drizzle { weather = .storm }`).

A save that a running game can't take live (a new component, a first synced var or
setting, a var that changes audience) still compiles, with a warning at the line. The
mod's `.patina/shapes.txt` records each released shape, and `patina publish` adds to it.

The example below is built against a ledger whose one release saved `items_on_belt` and
`speed`, both then `int`s:

```text mod=belt file=.patina/shapes.txt
belt 1 items_on_belt:int,speed:int
```

```patina mod=belt file=scripts/belt.pta
component Belt {
    var load = 0.0 was items_on_belt
    var speed = 1.0

    upgrade(old) {
        if let s = old.speed {
            speed = s * 2.0
        }
    }

    on use(by: Player) {
        load += 1.0
    }
}
```

Renamed cases and structs:

```patina
enum Weather { clear, rain was drizzle, storm was [gale, squall] }

trait Shape {
    fn area() -> int => 0
}

struct Plate: Shape was Square {
    side: int = 1
    fn area() -> int => side * side
}

component Sky {
    var weather = Weather.clear
    var squares = 0

    fn count(shape: Shape) {
        if shape.names.contains("Square") { squares += 1 }
    }

    on use(by: Player) {
        count(Plate(side: 2))
        weather = .rain
    }
}
```

## Creatures

A creature's brain is data: the engine's brain files declare its senses, memories,
activities and how it chooses. A script fills in only what data can't say, named from
the brain file with `Script("name")`:

| Place in the brain file | Script code | Shape |
|---|---|---|
| a consideration's `input` | a function that computes only | `fn score(target) -> float` |
| a step in a state tree | a function that may wait | `fn step(target) -> Outcome` |
| a target | a setting, a var, or a function that computes only | an entity or a place |
| a condition | a function that computes only | `-> bool` |
| an impulse | an `event` | |

A name is a function, setting or var of one of the creature's components (`shininess`,
or `Magpie.shininess` when two have it), another mod's `pub` function
(`Script("base-logic:flee_score")`), or a world component's function, written with
`world.` (`Script("world.Seasons.grazing_factor")`): a score, a condition or a target that
the hook calls on the world's carrier, as `world.Seasons.grazing_factor()` in a score
would. A world component's task, setting or var isn't built yet (P0484).

A brain is checked per creature. It runs on each archetype that names it
(`"manifold-ai:brain": (def: "game:owl")`, or a patch of the archetype that changes it),
and on each archetype running a brain that extends it (`parent: "game:bird"`): the child
is its parent merged with what the child changes, as the engine merges it (an activity
the child writes again patches the parent's field by field, `"-game:rest"` drops one,
memories add up). A name in the brain, or in the state tree one of its activities runs,
must be on a component every such archetype carries (P0628); an `abstract` brain runs
only through the brains that extend it. A brain no archetype runs yet is checked against
all the mod's components.

Code that **computes only** may read anything (settings, vars, the target, memories,
world queries) and change nothing: no `wait`, var changes, `emit`, edits, items, `tell`,
`start` or `random`. The compiler follows this through every function called. A step
returns `.done` or `.failed(reason)`, and is stopped at its current wait like a cancelled
task when the brain switches activity. Scripts talk to a brain through memories:
`brain.remember(kind, value:, for:)`, `brain.recall(kind)` and `brain.forget(kind)`.

A component that `needs brain: Brain` follows what the brain does:

- `brain.activity` is the activity it runs, an `Activity?` named by its key in the brain's
  data (`@game:take`), none while it idles; `brain.target` is the entity the activity is
  about, none when it is about a place. Both may be read anywhere, a score included.
- `on brain.activity_changed(from: Activity?, to: Activity?)` and
  `on brain.target_changed(from: Entity?, to: Entity?)` hear the changes; none is idle,
  or no target.
- `brain.keep_awake = true` pins the creature awake: its brain keeps thinking and its
  components' timers keep running while no player is near. It is set and never read
  (P0226), with `=` only (P0227); setting it is a change, so a score can't.
- A memory holds an entity, a list of entities (`[Entity]`; a longer list than its kind
  holds fails the run), a place, a flag, an int, a number, a tick, read as how long ago it
  was (a `time`, remembered as `value: 0s` for now), or a tag, by its key (a `Tag`;
  remembering one the world's data doesn't declare fails the run).
- `brain.style` is the style the brain runs under, a `BrainStyle?` named by its key in
  `data/styles/` (`brain.style = @game:tame`; `none` for no style). It takes effect when
  the run succeeds; a key the world lacks fails the run at the line.
- A score, a condition or a target may call another entity's function that computes
  only: the mod's own, as its body shows, or another mod's, as its surface says. A
  function that changes something is P0491.
- A brain's impulse names an event of one of the creature's components
  (`Event([Script("spooked")])`): `emit spooked` raises the brain's signal on the
  emitting entity, without the event's values. A brain hears its own mod's events only
  (P0484).

**Not built yet:** a score calling a trait's function, which counts as a change until a
trait's functions can say they compute only.

```patina mod=bird file=scripts/bird.pta
component Bird {
    needs brain: Brain
    let home: Marker

    fn appeal(drop: ItemDrop) -> float {
        if drop.kind == @base:gold_nugget { return 1.0 }
        return 0.2
    }

    var switches = 0

    fn calm() -> float {
        if brain.activity == @game:take { return 0.0 }
        return 0.1
    }

    fn snatch(drop: Entity) -> Outcome {
        wait 0.5s
        return .done
    }

    on brain.activity_changed(from: Activity?, to: Activity?) {
        switches += 1
        brain.keep_awake = to == @game:take
    }
}
```

```ron mod=bird file=data/brains/bird.ron
Brain(
    id: "game:bird",
    senses: [Items(radius: 8.0, interval_ticks: 20, write: "game:seen", filter: Unreserved)],
    memories: ["game:seen"],
    kind: Some(Full(activities: [
        (id: "game:take", tree: "game:take_tree", rank: Fixed(2), targets: Memory("game:seen"),
         considerations: [(input: Script("appeal"), max: 1.0)]),
        (id: "game:rest", tree: "game:rest_tree", rank: Fixed(1), targets: None,
         considerations: [(input: Script("calm"), max: 1.0)]),
    ])),
)
StateTree(id: "game:take_tree", root: State(name: "go",
    tasks: [MoveTo(target: Script("home"), stop_within: 1.0), Script("snatch")]))
```

```ron mod=bird file=data/memories/bird.ron
[
    MemoryKind(id: "game:seen", value: Entity, ttl: Some(2.0)),
]
```
