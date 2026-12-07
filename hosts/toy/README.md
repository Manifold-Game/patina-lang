# The toy host: how to describe your engine to Patina

Patina's compiler knows no engine. A host, the program that runs Patina code, describes
itself in data: what its scripts may call, the words they write, and the component it
runs. This folder is a complete host in four files, small enough to read in a sitting.
Copy it to start your own.

| File | What it says |
|---|---|
| `wit/toy.wit` | The functions the host gives a script, and what the script gives back |
| `host.json` | Which WIT function each script member is, the words scripts write, and how the host runs a script |
| `toy.pta` | The signatures a script calls, in Patina |
| `examples/` | A project the toy runs |

The crate `crates/patina-toy` is the rest: about the code a host writes, and none of it
compiles Patina. It loads this bundle, hands it to the generic backend, and runs what
comes out.

## 1. Say what your engine gives a script: the WIT

A host's functions are a [WIT](https://component-model.bytecodealliance.org/design/wit.html)
package. The toy's is `toy:host@0.1.0`:

- `console.print(msg: string)` shows a line;
- `store.get(key: string) -> option<s64>` and `store.set(key: string, value: s64)` keep
  numbers past the run;
- `clock.now() -> s64` is the tick the host is on.

Its world, `toy-guest`, imports the three interfaces and exports one function,
`run(entry: string) -> s64`: the host calls it with the name of the body to run
(`Counter.tick`), and gets back that body's `int`, or 0.

The generic backend carries strings, numbers, bools, records, options and results across
the boundary the canonical ABI's way. It also carries three of a profile's own values:

- the carrier, the handle a unit runs for, as a `u64`;
- a quantity, as a float in its SI unit (metres, radians, seconds);
- a host type of a flat layout, such as a vector, as a `record` of as many fields.

A WIT type it can't carry is refused when the host loads, with the reason, never when a
mod builds.

## 2. Give each function a name in Patina: the prelude

`toy.pta` declares what a script calls:

```
host type Clock: unit
host let clock: Clock = "toy:clock"
host fn Clock.now() -> int = "Clock.now"
```

A `unit` type has one value, `clock`, so a script writes `clock.now()`. The string after
`=` is the member's name in `host.json`.

## 3. Join the two: `host.json`

`types` names the WIT function behind each member, the side that may call it, and
whether a call reads or writes:

```json
"Clock": { "members": {
  "now": { "function": "toy:host/clock#now", "sides": "stage", "call_modes": ["read", "write"] }
} }
```

`guest` says how the host runs a script:

- `world` and `entry`: the world the component is built for, and its export;
- `print`: the member the language's own `print(…)` goes through;
- `persist`: the members that load and save a var the host keeps (below).

## 4. Choose the words scripts write: `surface`

The parser knows no item words. Each one is the profile's:

- **`kinds`**: `actor` is an item with a body (`actor Counter { … }`), attached to the
  host's one stage, with vars, settings, functions, events and handlers. `hears` lists
  the handler forms it may use besides the core's (`on start`, `on every 3t`, events).
- **`handler_forms`**: `tick` is `on tick`, run every tick (`every_tick`).
- **`modifiers`**: each is a word for one of the core's mechanisms, by its `class`.
  `saved` is `persist`: a var the host keeps between runs. `sole` is `affine`: a struct
  that can't be copied, only handed over or destroyed.
- **`sides`**: where code runs. The toy has one, `stage`.
- **`reserved`**: words no script may use as a name.
- **`words`**: how messages name the host's things ("this actor", "the toy's").
- **`lowering.members`**: how a member's receiver is passed. A `unit` value carries
  nothing (`inline: "nothing"`).

The core's own words (`fn`, `var`, `on`, `start`, `every`, `self`, …) can't be declared:
a profile that tries is refused when it loads.

## 5. Keep state the host's way: `saved`

A var marked by a `persist` modifier is the host's to keep:

```
actor Counter {
    saved var count = 0
}
```

The generic backend loads it through `guest.persist.load` (`Store.get("Counter.count")`)
when the actor's frame is made, and saves it through `guest.persist.save` after every
run. The key is `<unit>.<var>`. The load member must give an option of the var's type
and the save member take it; a mod that persists a var of another type fails to link,
with the reason.

## 6. One copy per entity: `instances`

The toy has one stage, so each actor has one copy. An engine with entities wants a
copy of a script on each entity that carries it. `guest.instances` names two
functions the host gives:

```json
"instances": { "load": "my:host/instances#load", "save": "my:host/instances#save" }
```

```wit
load: func(unit: string, handle: u64) -> option<list<u8>>;
save: func(unit: string, handle: u64, state: list<u8>);
```

The entry then takes the handle a run is for: `run(entry: string, handle: u64) -> s64`.
The kind names the handle in `receivers` (`"entity": "carrier"`), so a script writes
`entity.translate(…)`.

A run works through these steps:

1. It asks `load` for each unit's bytes on that handle.
   - `none` means the handle doesn't carry the unit. That unit runs on a fresh copy
     that is kept nowhere and hears no events.
   - An empty list means the unit was just attached, so it starts at its starting
     values.
2. It runs the entry.
3. It calls `save` for each copy the run changed.

To attach a unit, the host keeps an empty list for it. To detach it, the host drops
the list.

The bytes start with a hash of the unit's vars. If the vars have changed since the
bytes were saved (a script was edited), the copy starts again at its starting values.
A host can't keep both `instances` and `persist`.

`hosts/bevy` is a host built this way. It keeps each copy on the entity's `Script`
component.

## 7. Running for a long time

A host runs a module many times, once each frame, for as long as the game runs. The
generic backend keeps that bounded:

- **Memory.** The heap is reset after every run. A singleton host's vars live in a
  kept region; an instance host's vars live in the host's bytes. A module's memory
  stops growing once warmed up. `crates/patina-toy/tests/memory.rs` and
  `crates/patina-link/tests/generic_instances.rs` each run a handler 100,000 times and
  check this.
- **Faults.** A run that faults (an overflow, an unhandled fail) saves nothing. Its
  vars stay as they were. Under wasmtime, though, a trap leaves the instance
  unusable. Make a fresh instance before the next run. No state is lost, because the
  state is the host's.
- **Runaway code.** A handler that never ends is the host's to stop. Under wasmtime,
  give each run a fuel budget (`Config::consume_fuel`, `Store::set_fuel`), and treat
  running out of fuel as a fault. Starting an instance spends fuel too.

## What the generic backend runs, and what it doesn't yet

It runs every core rule: fails and their undoing (a failed call leaves no trace),
optionals, structs, enums, lists, maps, strings, traits and generic functions, unique
values, events (heard after the run that raised them, in the order raised), `on start`,
`on tick` and `on every <n>t` timers (the runner calls them by name).

It refuses, at link, with the reason:

- code that waits (`wait 1s`): a task needs a host that wakes it, and the toy has no way
  to say how yet;
- host ops (`random`) and conserved amounts, which need a host's own backend.

## Try it

```
cargo run -p patina-toy --bin patina -- run hosts/toy/examples/counter Counter.total
```

A toy project is a folder with a `patina.toml` naming the host:

```toml
[package]
name = "counter"
host = "toy"
```

and its scripts under `scripts/`. `patina check <dir>` checks it, `build` builds the
component, and `run <dir> <entry> [--ticks N]` runs every actor's `on start`, N ticks, then
the entry, and prints what the run printed, its answer and the store.

The conformance cases in `conformance/core/` run on the toy in three ways (the
interpreter, the core module on wasmi, the component on wasmtime) and must agree.
