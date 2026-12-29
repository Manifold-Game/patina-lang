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
| `template/` | The first script of a project `patina new` makes |

The crate `crates/patina-toy` is the rest: about the code a host writes, and none of it
compiles Patina. It loads this bundle, hands it to the generic backend, and runs what
comes out.

## 1. Say what your engine gives a script: the WIT

A host's functions are a [WIT](https://component-model.bytecodealliance.org/design/wit.html)
package. The toy's is `toy:host@0.1.0`:

- `console.print(msg: string)` shows a line;
- `console.fault(site: option<u32>, why: string)` is where a run that faults says
  where and why, just before it traps: the site is a number the module's site table
  (its debug section) turns into a file and line;
- `store.get(key: string) -> option<s64>` and `store.set(key: string, value: s64)` keep
  numbers past the run, for a script that keeps its own;
  `store.load(key: string) -> option<list<u8>>` and `store.save(key: string, value: list<u8>)`
  keep the bytes of a `saved` var (section 5); `store.spend(key: string, count: s64) -> result<s64, string>`
  takes from one, and the toy refuses it, with its reason, when the key keeps less
  (`host.json` says the member `refuses`): the run ends at the call's line
  (`conformance/core/refused.pta`);
- `clock.now() -> s64` is the tick the host is on;
- `tasks.wake(at: s64)` is how the module says when its paused calls are next due
  (section 7);
- `mods.call`, `mods.call-struct`, `mods.loaded`, `mods.things` and `mods.things-near` are how mods running together reach
  each other (section 10).

Its world, `toy-guest`, imports the five interfaces and exports
`run(entry: string) -> s64`: the host calls it with the name of the body to run
(`Counter.tick`), and gets back that body's `int`, or 0. It also exports `resume`,
`save-state` and `load-state` (sections 7 and 8), `fire` (section 7a) and `serve`
(section 10).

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
`=` is the member's name in `host.json`. `world` is a unit type with no functions of its
own: it is what a script finds through (`world.all(Named)`, section 10).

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
- `fault`: `console.fault`, where a run that faults says its site and reason before
  it traps; the toy reads the site's file and line in the module's site table
  (`patina_link::generic::sites::SiteTable`) and shows them after `! fault in
  <body>:`;
- `persist`: the members that load and save a var the host keeps (below);
- `tasks` and `snapshot`: how the host resumes paused calls and saves a mod's
  state (sections 7 and 8);
- `random` and `find`: the host's seeded draw and how it finds carriers (section 11);
- `mods` and `transactions`: how mods call each other and hear each other's events,
  and how a run that fails undoes what it did, in its own mod and in those it called
  (section 10);
- `ledger`: where stocks, the toy's conserved amounts, are kept (section 12).

## 4. Choose the words scripts write: `surface`

The parser knows no item words. Each one is the profile's:

- **`kinds`**: `actor` is an item with a body (`actor Counter { … }`), attached to the
  host's one stage, with vars, settings, functions, events and handlers. `hears` lists
  the handler forms it may use besides the core's (`on start`, `on every 3t`, events).
- **`handler_forms`**: `tick` is `on tick`, run every tick (`every_tick`).
- **`types.units`**: `t` counts the toy's ticks, so a timer may be `on every 4t`. The
  toy steps 10 times a second (`guest.tasks.rate`), and runs a timer every whole count
  of ticks nearest its interval: `on every 1s` every tenth tick.
- **`modifiers`**: each is a word for one of the core's mechanisms, by its `class`.
  `saved` is `persist`: a var the host keeps between runs. `sole` is `affine`: a struct
  that can't be copied, only handed over or destroyed.
- **`stock`** is a kind of class `conserved`: `stock Coins` declares an amount
  (section 12), and the role `conserved_error` names `StockError`, what a var's
  `split` fails with.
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

The generic backend loads it through `guest.persist.load` (`store.load("Counter.count")`)
when the actor's frame is made, and saves it through `guest.persist.save` after every
run. The key is `<unit>.<var>`, and the value is the var's bytes: one record of the
unit-state format, the var's name, its type and its value, so a value of any plain type
round-trips exactly, a float to its last bit. The store keeps numbers, quantities,
bools, strings and enums, and structs, optionals, lists and maps of them. A var marked
`saved` whose type means something only while the mod runs (a `Task`, a handle, a
thing, a `sole` value, a function) is refused where it is declared (P0987).

The toy keeps its store in `target/store.txt`, one key a line. A whole number is
written as its digits (`Counter.count = 3`), so a store from before the toy kept other
types still loads; any other value is written as `bytes` and its hex. A release that
changes a saved var's type reads the kept value as a swap carries a var: an `int` kept
for a `float` var widens, and a value the new type can't take starts the var again at
its starting value (P0971), unless `upgrade(old)` sets it
(`conformance/core/saved_types.pta`, `conformance/core/saved_changed_type.pta`).

Beside each unit's saved vars the store keeps the release they were kept at
(`Counter--version`). A unit that writes `upgrade(old)` runs it on the mod's first run
when the store's release is older than the build's, reading `old.count` from the store
([Releases and upgrades](../../docs/hosts.md#releases-and-upgrades)). A conformance
case releases with `release 4` in its `// run:` line: the next version starts from the
store, as a game started again would (`conformance/core/release_upgrade.pta`).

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

The `unit` is the unit's identity, `<mod>::<Unit>` (`counter::Counter`): its mod's id
and its own name there, however the script wrote it, so a host never guesses which
mod's `Counter` is meant ([Writing a host](../../docs/hosts.md#instances)).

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

The bytes keep each var under its name. If the vars have changed since the bytes were
saved (a script was edited), a new build reads each var by its name and carries it
over, as [section 8](#8-saving-a-game-snapshot) says of a swap.
A host can't keep both `instances` and `persist`.

The Bevy host ([patina-bevy](https://github.com/Manifold-Game/patina-bevy)) is built
this way. It keeps each copy on the entity's `Scripts` component. So is the core's
second test host, [the net host](../net/README.md): a copy of each part on each node,
on which the error catalogue's examples that need other carriers build.

## 7. Paused calls: `tasks`

`wait`, `wait first` and `start` are the core's. A call that waits pauses, and the
module keeps it in its unit's state, after the vars. What the host adds is time:

```json
"tasks": { "resume": "resume", "wake": "toy:host/tasks#wake", "rate": 10, "cancel": "Task.cancel" }
```

```wit
interface tasks { wake: func(at: s64); }
world toy-guest { import tasks; export resume: func(now: s64); }
```

- `rate` is how many of the host's ticks make a second. The toy has 10, so `wait 1s` is
  ten ticks. Bevy counts milliseconds and says 1000.
- At the end of a run or a resume, when the earliest wake has changed, the module calls
  `wake`: `-1` when nothing waits, `0` for "at your next resume" (a call just started or
  cancelled, or a `wait until`), else the tick. The host keeps that one number.
- When its clock reaches the number, the host calls `resume(now)`. The module runs every
  paused call that is due, in the order they were started, then hears what they raised
  and saves the persisted vars, as after a run.
- A started call's first stretch runs in a resume, never inside the run that started
  it. A handler or a timer whose code waits starts that code as a call of its own; a
  timer skips its runs while its last call is still going.
- `cancel` names the prelude member a script cancels a task with
  (`host fn Task.cancel() = "Task.cancel"` in `toy.pta`). The backend answers it; it has
  no `types` entry.

The toy runner resumes after each tick's bodies. On a host of instances, both functions
take the handle first (`wake(handle: u64, at: s64)`, `resume(handle: u64, now: s64)`), and
the paused calls are saved in the bytes `instances.save` is given.

While what a mod's units are on is away (out of the world for a while), the host
resumes none of its calls, runs none of its timers and fires it no events; going away
cancels nothing. Back, it resumes as usual: a call whose time came while it was away
wakes once, and its next wait counts from then. A conformance case takes the toy's
actors away with `// run: …, away 3 12` (ticks 3 to 12; `conformance/core/away.pta`).

A call may wait for an event: its own actor's (`wait opened`), one of an actor it needs
(`wait door.opened`), or one the toy fires (`wait knock`, section 7a). The run that
raises the event wakes it, and it goes on at the next
resume. A `wait until` polls: while one waits, the module says `wake(0)` and the toy
resumes each tick (`conformance/core/wait_event.pta`, `wait_first.pta`).

On a host with no `guest.tasks`, code that waits is refused where it waits (P0980), and
a wait for an event at the event (P0981). A wait for an event of a unit on another
carrier is refused on any generic host (P0981).

The toy also carries an answer from one mod's run to another's paused call, so a mod
may call a dependency's function that waits (section 10):

```json
"signals": { "send": "toy:host/tasks#send", "listen": "toy:host/tasks#listen", "deliver": "deliver" }
```

The callee starts the function as a task of its own and answers at once with the key
its result will come on; the caller's call pauses on that key, and tells `listen` the
keys it waits for. When the callee's task returns, its run `send`s the result on the
key, and after that run the toy hands it to the `deliver` export of each mod that
listens for it (`conformance/mods/wait_call.pta`, `wait_call_cancel.pta`).

## 7a. Telling scripts something happened: `events` and `fire`

The toy fires one event of its own, `knock`, declared in the profile with its values:

```json
"surface": { "events": { "knock": { "values": [
  { "name": "times", "type": "int" }, { "name": "who", "type": "string" } ] } } },
"guest": { "fire": "fire" }
```

```wit
world toy-guest { export fire: func(event: string, payload: list<u8>); }
```

A script hears it and waits for it without the prelude declaring it:

```patina
actor Porch {
    on knock(times: int, who: string) {
        print("{who} knocks {times} times")
    }

    fn answer() {
        let k = wait knock
        print("{k.who} knocked")
    }

    on start {
        start answer()
    }
}
```

The host fires it with the values as bytes, in order: `fire("knock",
Payload::new().int(2).string("ada").into_bytes())`
(`patina_link::generic::Payload`). A fire is a run: after it the toy runs the event's handlers, then
those of what they raised, and the paused calls that wait for it wake at the next resume. On a
host of instances `fire` takes the handle after the event's name, and only that
carrier's units hear it. A conformance case fires one with `// run: …, fire 3 knock 2
ada`, and `patina run <dir> --fire "3 knock 2 ada"` does the same.

## 8. Saving a game: `snapshot`

A host of singletons keeps a mod's state in the module. `guest.snapshot` names two
exports that carry it out and back in:

```json
"snapshot": { "save": "save-state", "load": "load-state" }
```

```wit
export save-state: func() -> list<u8>;
export load-state: func(state: list<u8>);
```

`save-state` gives every unit's vars and paused calls as one list of bytes. A fresh
instance given them through `load-state` goes on where the first left off, and calls
`wake` with when its paused calls are next due. An empty list starts the mod fresh.
Each saved call names the function and the place it paused; a call whose place a new
build doesn't have is dropped, so a call never resumes into code that moved. A
`// run: …, reload 5` line in a conformance case saves and loads the mod after tick 5.

The same two exports swap a running mod's code for a new build of it: save the state
from the old instance, make an instance of the new build, and load the state there.
The new build's decoders carry each var by its name (or a `was` name), kept, widened
(`int` to `float`, `T` to `T?`) or started again, a struct field by field and an enum
by its case's name, and each paused call where the new build has its wait;
`GenericLinked::carried_from` gives the notes to show
([Writing a host](../../docs/hosts.md#swapping-a-running-mods-code)). A conformance
case writes its next version after a line `// next version`, and `swap 4` in its
`// run:` line swaps it in after tick 4: `conformance/core/swap_vars.pta`,
`swap_parts.pta` and `swap_paused.pta`, whose transcripts show each note as a line
`~ …`.

## 9. Running for a long time

A host runs a module many times, once each frame, for as long as the game runs. The
generic backend keeps that bounded:

- **Memory.** The heap is reset after every run and every resume. A singleton
  host's vars and paused calls live in a kept region; an instance host's vars live in the host's bytes. A module's memory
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

## 10. Mods working together: `mods`

Several mods run on the toy at once, each its own component, and call each other:

```json
"mods": {
  "call": "toy:host/mods#call",
  "serve": "serve",
  "call-struct": "toy:host/mods#call-struct",
  "loaded": "toy:host/mods#loaded",
  "things": "toy:host/mods#things",
  "near": "toy:host/mods#things-near",
  "raise": "toy:host/mods#raise",
  "hear": "hear"
},
"transactions": "toy:host/transactions"
```

- A call of a dependency's function (`vault.store(5)`, where `vault: Bank` is `bank`'s)
  goes to the host's `mods.call` with the unit's and function's ids and the arguments as
  patina-wire bytes. The host routes it to the mod that serves the unit and calls that
  mod's `serve` export, which runs the function as a run of its own: undone when it
  fails, and the failure is the caller's to handle.
- A call is part of the caller's run: what the callee changed is kept only as long as
  the caller's run is. Every run is a transaction (`transactions.begin` and `end`), and
  so is each call that can fail. Before the first call into a mod within a
  transaction, the toy keeps the mod's state (`save-state`) and the store; when the
  transaction is undone (the caller fails after the call, or the run faults), it puts
  them back (`load-state`) and drops what the mod raised since
  (`conformance/mods/fails_after_call.pta`, `acts_undone.pta`,
  `fault_after_call.pta`). `src/run/entered.rs` keeps them for all three runners.
- A module `raise`s an event with its id and values, and after the outermost run ends
  the toy runs each handler of it through its mod's `hear`, each a run of its own, in
  the order raised: the raising mod's handlers, then, for a `pub` event of a `pub`
  actor, those of the mods that depend on its mod (`on belt.carried(load: int, by:
  string)`; `conformance/mods/events.pta`). A handler that faults undoes its own run
  alone (`conformance/mods/handler_faults_alone.pta`).
- A trait's event is heard through the trait (`on Weighs.tipped(w, by: int)`) from
  whatever offers it: the offerer's module also `raise`s it under the trait's id, the
  raising thing before its values, and the toy hands it to the `hear` of every other mod
  that hears it, which needs only the trait's mod (`conformance/mods/trait_events.pta`).
  Within a mod its handlers hear it as they hear the mod's own events
  (`conformance/core/trait_events.pta`).
- A call of a dependency's function that waits pauses until the callee's task sends
  the result (section 7, `conformance/mods/wait_call.pta`).
- `world.all(Named)` asks `mods.things` for every loaded mod's actor that offers the
  trait, and a call through what it finds (`n.name()`) goes to the offering mod. A
  project run alone is registered with the router too, so it finds its own actors
  (`conformance/core/find_own_trait.pta`), and a trait without `pub` finds its own
  mod's (`conformance/mods/find_own_trait.pta`);
  `world.all(Named, within: 5m, of: place)` asks `mods.things-near` for those near a
  place, which is all of them or none, on the toy's one spot
  (`conformance/mods/find_trait_near.pta`).
- `if mod belts { … }` asks `mods.loaded("belts")`.
- A struct crosses to another mod as a trait value, keyed by the mod that declares it
  (`shop::Tile`). A call through the trait on another mod's struct goes to
  `mods.call-struct` with the key, the function's id, and the value's fields with the
  call's arguments; the toy routes it to the struct's mod, or, for a function the
  struct leaves to the trait's default, to the trait's mod with the value as the
  default's receiver (`conformance/mods/struct_values.pta`).

Each component names what it serves, calls and offers in its custom section
`patina:calls`. The toy's runner registers each mod's table with the dependencies its
manifest declares (`patina_link::generic::calls::Router`): a mod that calls a mod it
doesn't declare is refused before anything runs, and so is a call into a mod that is
already running, but for a struct's own function, which runs in a spare instance of its
mod (`conformance/mods/struct_values_kept.pta`). The programs in `conformance/mods/` run several mods on the
interpreter, wasmi and wasmtime alike (`crates/patina-toy/tests/mods.rs`); each `// mod
<id> [uses <dep>, <optional dep>?] [unloaded]` line starts a mod's script. Hosts that want this follow
[Calls on a data-only host](../../docs/hosts.md#calls-on-a-data-only-host).

## 11. Numbers and places: `random` and `find`

```json
"random": "toy:host/random#draw",
"find": { "all": "toy:host/find#all", "near": "toy:host/find#near" }
```

- `random(in: 1..6)`, `random(in: 0.0..1.0)` and `random(from: list)` take their
  numbers from `random.draw(site, subject, low, high)`. The toy draws from its seed,
  the call's site and how many draws it has given, so a run draws the same numbers on
  every runner and every time (`conformance/core/random.pta`).
- Every actor stands on the toy's one `Spot` (handle 0), at the origin.
  `world.all(Counter)` asks `find.all`, and `world.all(Counter, within: 5m, of: .east *
  3m)` asks `find.near` with the place's three axes and the distance
  (`conformance/core/find.pta`). The prelude's `Vec3` is the place: `.east`, `.up` and
  `.south`, one metre long, scaled and added.

Section 6's host of instances names `find` the same way, its `all` listing every entity
that carries the unit, which it names by the unit's identity as `load` does.

## 12. Stocks: `ledger`

```json
"ledger": "toy:host/ledger"
```

A stock (`stock Coins`) is made only by `Coins.mint(n, reason:)` and ended only by
`burn`; `split` and `merge` move it. The generic backend turns each of these into a
call of the WIT's `ledger` interface, and the toy answers them from
`src/run/ledger.rs`, so the three runners keep stocks alike:

- each var or map entry that keeps a stock is a cell (`Bank.vault`,
  `Bank.boxes/4`), and among several mods the toy names it by the mod
  (`bank::Bank.vault`);
- the ledger changes as part of each run's transaction (section 10's
  `transactions`), and each call that can fail is one inside it: a failed call puts
  back what it took, and a failed call into another mod undoes only its own part
  (`conformance/mods/stocks.pta`);
- a run that would end still holding a stock is undone, and fails
  (`conformance/core/stock_lost.pta`); a run that traps is undone too;
- a `sole` struct is kept in a map's entry, its stocks in cells
  (`conformance/core/sole_kept.pta`).

A transcript ends with every cell the ledger holds, one `ledger <cell> = <n>` line
each, after the store's lines (`conformance/core/stocks.pta`,
`conformance/core/stock_undone.pta`).

## What the generic backend runs, and what it doesn't yet

It runs every core rule: fails and their undoing (a failed call leaves no trace),
optionals, structs, enums, lists, maps, strings, traits and generic functions, unique
values, events (heard after the run that raised them, in the order raised), `on start`,
`on tick` and `on every <n>t` timers (the runner calls them by name), and paused calls:
`wait` for a time, a condition or an event, `wait first`, `start` and cancel, and the
events the host fires. It carries a mod's state into a new build of it, its code
swapped while it runs. It draws numbers, finds carriers and keeps stocks through the
host.

It can't carry, and the checker refuses where each is written (the backend's limits,
`GenericBackend::limits`):

- a wait for an event of a unit on another carrier (P0981);
- finding what offers a trait by distance (P0989);
- a var that would keep a trait value (P0985).

On a host that declares less than the toy, more is refused: a handler of an event without
`mods.raise` and `hear` (P0984), and a call of another mod's function that waits
without `tasks.signals` (P0980).

## Try it

The toy's program is `patina-toy` (`crates/patina-toy`). The `patina` command, the
front-end in `crates/patina-cli`, runs it for every project whose `patina.toml` says
`host = "toy"`. Install both from the repository root, then run the counter:

```
cargo install --path crates/patina-cli --locked
cargo install --path crates/patina-toy --locked
patina run hosts/toy/examples/counter Counter.total
```

With a `patina` already installed (Manifold's, say), `patina hosts link toy
target/debug/patina-toy` uses a build of your own instead. From a checkout,
`cargo run -p patina-toy -- run hosts/toy/examples/counter Counter.total` runs the toy's
program directly, without the front-end.

A toy project is a folder with a `patina.toml` naming the host:

```toml
[package]
name = "counter"
host = "toy"
```

and its scripts under `scripts/`. `patina new <path>` makes one: the folder, its
`patina.toml` and `scripts/main.pta`, a copy of `template/main.pta`, an actor that
prints over a few ticks. It prints the files it made and the next command,
`patina run <path>`:

```text
$ patina new garden
made the toy project "garden" in garden
  garden/patina.toml
  garden/scripts/main.pta
next: `patina run garden`
```

The name is the folder's, else `--name <name>`'s, and is the mod's id: a lowercase word,
a letter then letters, digits, `-` and `_`, at most 64 characters (`patina check` refuses
a `patina.toml` whose name isn't one). `new` makes a project only in a new or empty
folder, so it never overwrites a file. With other hosts installed beside the toy,
`patina new garden --host toy` says which makes it. `<dir>` names the project: its folder, or a folder or
file inside it (the nearest folder above with a `patina.toml` is the project). Leave it
out and the project is the one around the current folder, so inside a project
`patina check` and `patina run Counter.total` need no folder. For `run`, a first
argument is the project when it is a file or folder that is there, or a path with a `/`
or `\`; anything else is the entry. `patina check <dir>` checks it, `build` builds the
component, and `run <dir> <entry> [--ticks N]` runs every actor's `on start`, N ticks
(resuming paused calls as they come due), then the entry, and prints what the run
printed, its answer and the store. A line printed by a run that faulted, and so was
undone, starts `undone: `. A mistake is shown as an editor shows it:
`file:line:col CODE message`, then, indented, each place it points at, its help
(`help: …`) and each fix it offers (`fix: …`).
A project whose one script is written as several mods (a `// mod lamps` line before
each, `// mod door uses lamps`, the `conformance/mods/` format) is checked, built (a
component per mod, `target/<mod>.wasm`) and run as mods together: each built against
the interfaces of those it uses, a body named by its mod (`patina run <dir>
lamps::Panel.names`).
`patina interface check <file>` reads an interface another toolchain wrote as a
dependent's build would, and lists what it refuses
([interfaces](../../docs/reference/interfaces.md)).
`patina lsp` serves the language server on stdin and stdout for an editor, checking
each open file with the project of the nearest `patina.toml` above it
([editor setup](../../docs/book/editor-setup.md)).

The conformance cases in `conformance/core/` run on the toy in three ways (the
interpreter, the core module on wasmi, the component on wasmtime) and must agree.
