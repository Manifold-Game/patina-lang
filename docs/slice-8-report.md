# Slice 8: trait objects across mods, the freeze spell

The eighth rung of the ladder: `examples/scripts/09-freeze-spell`. The base library
declares a trait, `Freezable`; one mod's frost nova asks the world for everything near
that offers it and calls `freeze` on each; another mod's conveyor offers it. Neither mod
has heard of the other. This rung builds what that needs: a trait as a value's type and a
list of them, components that offer a trait (with default functions and events),
dispatch inside a mod and across mods, a mod built against the `pub` surface of the mods
it depends on, `world.all`, an `on press` that is plain server code, and `match` on a
case's values and on what an entity is.

The work is on `rung/8-freeze-spell`, cut from `main` at `20ce048`, against the engine
at `6dad5ac3d` (`claude/patina-slice`, with the one function this rung asked for,
section 1). All builds, tests and clippy ran on the laptop under the lease; nothing was
built on the PC.

## 1. The engine

This rung changed nothing in the engine itself. It asked for one function, which the
engine session built: `manifold:interop/calls`, `offers: func(method: u64) -> list<u64>`,
the component types for which a loaded mod offers a method. With it a mod can find who
offers a trait; everything else was already there (`calls.call` with an `offer` target,
`CallDecls.offers`, `CallRef::Method`, `entity.query-in`).

The belt and the nova are the engine's first real proof of an offer with no `[deps]`
between caller and offerer: section 4's tests run exactly that, and found no defect in
the offer path.

## 2. The compiler

### A mod's `pub` surface

A mod is built against **the `pub` surface of each mod it lists under `[deps]`, and
nothing else of it**. The surface is one value from one query (`Db::interface`, a
`patina_sema::Interface`): the text of the mod's `pub` declarations, which is its `pub`
enums whole, its `pub` structs' fields, and its `pub` traits whole, default functions
included. A dependent is given the surfaces (`Db::set_interfaces`), they are part of its
build's keys, and it never reaches into the dependency's trees: a surface is checked as a
file of declarations of its own (`deps/<mod>.pta`). Today the driver makes a surface
from the dependency's scripts (the `--with` folder whose `mod.toml` has the id); the
value is what a built package would have to carry for a dependent to build without the
source. That packaging is not built.

- **`[deps]` decides what exists.** A `--with` folder that is not under `[deps]` gives
  nothing, so its trait "does not exist" (P0421). A dependency that is listed but whose
  folder was not given is a mod the build knows, with nothing in it.
- **`mod.Type`** names a dependency's type by its mod. Where a type is written, a first
  word that is no dependency is `r1`'s error: "frostcraft doesn't depend on beltworks."
  (P0608). In a value position an unknown first word stays "there is nothing called …
  here", so a misspelt local is never called a mod.
- **`pub` goes all the way down** (P0417): a `pub` struct, enum or trait may name only
  `pub` types, since a dependent sees the surface alone. A mod's own names win over a
  dependency's; a name two dependencies share is an error where it is used, naming both.
- **A match on another mod's enum needs `else`** (P0715): its mod may add a case.
- `patina watch` reads a dependency's scripts through the same reads as the mod's own,
  so a save of a dependency's script is a change to the dependent's build. An edit that
  leaves the surface as it was rebuilds to the same component, byte for byte.

### Offering a trait

`component Conveyor: Freezable { … }`: the list after a component's name was parsed and
ignored until now.

- **Conformance is exact** unless the trait gives a default. A missing function is asked
  for with its signature (P0425); a parameter that differs is P0426; a result that
  differs is `r2`'s error, at the result type: "`is_frozen` must return `bool`, as
  `Freezable` says.", with the example's help and the fix "Return bool".
- **A default is compiled into each offerer that leaves the function out**, as that
  component's own function. It is checked once, in the trait, against the trait alone:
  it may use its parameters, literals and the trait's other functions (P0435 otherwise).
  A changed default changes the trait's surface, so its offerers are rebuilt.
- **A trait's events are the offerer's own.** `emit thawed()` in `Conveyor` raises the
  component's event, heard in the component and in a component of its mod that needs it
  (`on belt.thawed`). Hearing an event *through the trait* from another mod is not built.
- **A trait's function cannot wait** (P0818, at the `wait`: "put the waiting part in its
  own function and `start` it", which is what the conveyor does). A trait function that
  `fails`, and one whose signature names a type that cannot cross mods yet (P0443), are
  refused with words.

### Things

A value whose type is a trait is a **thing**: one component of one entity that offers
the trait. It holds the entity (its session handle and its lasting id) and the offering
component's type id, 24 bytes in a list; nothing in it is a pointer or a position, so a
reload of either mod leaves it meaningful.

- **What can be done with one**: call what the trait promises, `.entity`, `.position`.
  Anything else: "A `Freezable` has no `melt`." with the list of what can be called.
- **An entity that carries two components that offer the trait is two things.** In the
  language's words: `world.all(Freezable)` gives a list of things, a thing is one
  offering component of one entity, and such an entity is in the list once for each;
  `thing.entity` is the same entity for both, and each is asked on its own
  (`an_entity_with_two_offering_components_is_two_things`).
- **A function that takes a thing is one body**, whatever offers (measured, section 6).
- **Things live inside one run.** A thing, or a list, cannot be a `var`, be kept across
  a `wait`, or be handed to a task (P0407, P0819: "find it again after the wait"). The
  rule for when they can is in the spec (a lasting id and the component's key) and is
  not built.
- **A list** comes only from a query and is only looped over (`for thing in …`) or
  counted (`.count`); building, indexing or changing one is refused with words. A loop
  over a list holds no `wait`.

### `world.all`

`world.all(X)` and `world.all(X, within: distance, of: place)`, where `X` is a trait or
a component of the mod: `[X]` for a trait, entities for a component, nearest first when
a place is given and in id order when not. Also `entity.position`.

For a trait other mods can name, the mod asks the host once which component types offer
it (`calls.offers` with the trait's `#is` id, section 3), searches once per type
(`entity.query-in` with that component, or `entity.all`), and merges the answers by
distance in its own code. For a trait only the mod can name, the offering types are its
own and known when it is built, and the host is asked nothing about offers.

### Dispatch

- **Inside a mod: a compiled switch**, one function per trait function the mod calls
  (`patina.trait.<Trait>.<fn>`). It compares the thing's component with the mod's own
  offerers and calls the match directly, as a call onto another entity's component
  always has. There is no wasm table and no `call_indirect`.
- **Across mods: one host call per thing** (`calls.call`, an `offer` target, the
  method's id). The arguments and the result travel as postcard bytes (section 3). The
  offerer's side is an entry per offered function behind the mod's one `plugin-calls`
  export: it loads the entity's parts, decodes, calls, writes back what changed, and
  encodes the result.
- **What is not `pub` stays inside.** A trait that is not `pub` is dispatched by the
  switch alone and never appears in the host's offer table or in the mod's declared
  calls; a `pub` trait's offers are the only functions another mod can reach on a
  component (a test for each).
- **A failure** follows the engine's rules. An offered function that fails undoes the
  caller's whole run, and the problem is the offerer's, at its line (section 4). A call
  the host refuses fails the run at the caller's line with the reason: "a call through a
  trait: it can't be called: …", or "the thing is gone, or no longer offers it".

### A press that is server code

`on press(@action)` without `predicted` is an ordinary handler: it runs once, on the
server, for the body of the player who pressed; it may reach other entities and other
mods, `emit`, `start` and `wait`. Nothing of it runs on the player's machine and nothing
is undone. The decision "`on press` and `on release` run only as predicted handlers" is
replaced (P0839 stays for `on entity.motion.ended`).

The engine gives a mod a press only as a predicted reaction, so the compiler makes a
relay: a hidden predicted handler whose whole body is `server { raise }` of a hidden
event, and the creator's body is that event's handler in the ordinary handler system,
which is the system that declares the trait functions it may call. None of this shows
in the language: the handler reads, checks and behaves as a server handler, and a direct
delivery later would change only the tick it runs on (it runs one tick after the press
today).

**The P0844 case did not arise.** A server press works on a component with no setting
and no synced var: the relay hangs on the component's base part, which only the server
holds, and the server runs it (`Bare` in the test mod, pressed end to end). P0844 was
not extended. `on release(@a, held: …)` without `predicted` is refused with words: the
relay carries no value.

### Predicted code

In a `predicted` handler, `world.all` is refused outside `server { }` ("`world.all` asks
the server's world, so in predicted code it goes in `server { }`", P0848), and a call
through a trait is refused in either half ("… is called through a trait, which isn't
built in a `predicted` handler in this compiler yet", P0849), found through the calls a
handler makes as well. That includes a call the switch would settle inside the mod: the
engine gives a predicted run only the presser's own components, and I could not show the
in-mod call predicts, so it is refused for this rung with the others.

### `match`

- **A case's values**: `.go(steps, fast) => …`, the values in order under the arm's own
  names, `_` for one not wanted, a label where one is written. Too many or too few names
  is an error that says how many the case carries (P0714).
- **What an entity is**: over an `Entity`, the arms `Player =>`, `who: Player =>` and
  `else =>` (required). That is all `match.pta` needs; `Entity with X` as an arm is not
  built.

### Syntax, and the rest

The tree parser reads `[Type]` (lists, nested at most four deep), `mod.Type`, a case's
values in a pattern, and `pub enum`. The reload check says when a save stops a component
offering a trait other mods can ask for: "`Conveyor` no longer offers `Freezable`: other
mods will stop finding it." (P0974, a warning; the engine applies such a reload
silently).

## 3. Ids, and the bytes across a call

*Since this rung:* the `#is` and `#any` offers below are gone. "Offers this trait in this
shape" is now declared (`traits`), and a search names the trait by its key's id and its
shape's: [slice-8-costs.md](slice-8-costs.md), section 3. A method's id, a component's
type id, a type's spelling and the bytes of a call are as written here.

Everything two mods must agree on comes from the trait's source, never from a position.
`id(s)` below is the engine's type id of a string: 64-bit FNV-1a over its UTF-8 bytes
(`manifold_mod_types::type_id_hash`; `patina_manifold::decls::type_id`).

| What | The string hashed |
|---|---|
| A trait function (what a call names, what an offerer offers) | `<trait's mod>::<Trait>::<fn>`, as `base::Freezable::freeze` |
| "Offers this trait, in this shape" (`#is`: what a query asks for) | `<trait's mod>::<Trait>::#is(<shape>)` |
| "Offers this trait, in any shape" (`#any`) | `<trait's mod>::<Trait>::#any` |
| A component's type | `<its mod>:<component_in_snake>`, as `beltworks:conveyor` (the component's base part) |
| An offered function, as the offering mod declares it | `<its mod>::<Component>.<fn>`, as `beltworks::Conveyor.freeze` |

`<trait's mod>` is the id of the mod that declares the trait, as its dependents list it
under `[deps]`.

**The shape** is the trait's functions in the order written, each as
`fn <name>(<T1>,<T2>)-><R>;` with no spaces and no parameter names, then its events in
order, each as `event <name>;`. For the example:

```text
fn freeze(time)->nothing;fn is_frozen()->bool;event thawed;
```

so the id a query asks for is
`id("base::Freezable::#is(fn freeze(time)->nothing;fn is_frozen()->bool;event thawed;)")`.

**A type is spelled by its structure, all the way down**:

| Type | Spelling |
|---|---|
| A plain value or a quantity | its name: `int`, `float`, `bool`, `string`, `time`, `distance`, `speed`, … |
| No result | `nothing` |
| A host type | its prelude name: `Vec3`, `Entity` |
| An enum of plain cases | `enum <Name>{<case>,<case>}` |
| An enum whose cases carry values | `enum <Name>{<case>(<field>:<Type>,…),<case>(),…}` |
| A struct | `struct <Name>{<field>:<Type>,…}` |

Adding a case to a `pub` enum that a trait's function takes therefore changes `#is`
(tested): an offerer built against the old enum is not found, and is never handed an
index it cannot decode.

**The bytes** of a call's arguments, and of its result, are the values in parameter
order in postcard, as the engine writes it: an `int` is a zigzag varint; a `float` or a
quantity is 8 bytes, little-endian; a `bool` is one byte; a `string` is a varint length
and its UTF-8 bytes; an enum is its case's index as a varint, followed by that case's
values if it carries any; a struct is its fields in order; a `Vec3` is three `f64`s; an
`Entity` is its session handle and its lasting id, a varint each. No result is no bytes.

**What an offerer declares**: for each offering component and each function of the
trait, an offer `(component type, method id) -> its function`; one `#is` offer per
offering component and trait; and one `#any` offer, whose function answers
`"<mod>:<component>\n<shape>"`. A mod written against the SDK that declares the same
offers for the same strings, and reads and writes the same bytes, is found and called by
a Patina mod, and the reverse. No SDK work was done in this rung.

## 4. Rung 8: the done checks

The headless checks are `e2e/manifold/tests/freeze.rs`, with three test mods as the
example has them: the trait in the base stand-ins (`tests/mods/base-standins/scripts/
freezable.pta`, the example's file in a data pack that has nothing to run),
`tests/mods/patina-nova` (the example's frost nova with the mod's own action and the
stand-ins' sound, the Cooldown stand-in, a `Puddle` that offers the trait in the
caster's own mod, and two test-only components) and `tests/mods/patina-belt` (the
example's conveyor as a component with a synced `frozen`, a `Crate` that leaves
`is_frozen` to the default, and a `BeltLog` that counts the trait's event). The nova and
the belt each depend on the stand-ins and not on each other. The session is a
development session with a predicting player whose messages wait 6 ticks each way.

- **`a_nova_freezes_what_any_mod_offers`.** A puddle 1 m off, a conveyor 2 m, a crate
  3 m, and a conveyor 9 m off (the radius is 6 m). One press: the puddle is iced, the
  conveyor frozen, the crate chilled, the far conveyor is not, and the recharge runs on
  the caster's body; no script problem, nothing predicted taken back on the player's
  machine. A second press at once is refused by the recharge. Five seconds on, the
  conveyor's own task has thawed it and raised `thawed`, which the belt's log heard, once.
  A second cast freezes them again. Then a key heard by a component with no setting and
  no synced var (the P0844 case) reaches its server handler. Passed.
- **`the_default_answers_for_an_offerer_that_leaves_it_out`.** A census through the
  trait finds the four things in range (two crates, a puddle, a conveyor; a fifth is out
  of range), nearest first whoever offers, none frozen; after a cast, two answer that
  they are frozen with their own `is_frozen`, and the crates answer with the trait's
  default. Passed.
- **`a_live_edit_to_an_offerer_reaches_the_next_cast`.** The crate's `freeze` is saved
  with another body. The belt mod reloads; the nova's mod runs the code it had (the same
  loaded code, checked); the next cast runs the new body and the crate's count is kept.
  The edit built in 24 ms. Passed.
- **`a_nova_with_no_offerer_loaded_finds_nothing`.** The session without the belt mod: a
  cast with nothing near is no problem; its own mod's puddle is found and frozen with no
  other mod loaded. Passed.
- **`an_offerer_that_crashes_undoes_the_cast`.** A thing whose `freeze` divides by zero,
  behind a puddle that is nearer and so asked first. The caster's whole run is undone
  (the puddle is not iced, the recharge did not start) and there is one script problem,
  the offerer's, at its line: "patina-belt: call patina-belt::Brittle.freeze failed at
  scripts/brittle.pta:7:18: `%` by zero (strike 1 of 3)". With the thing out of range
  the next cast goes through. Passed.
- **`the_cost_of_a_call_across_mods`.** Section 6. Passed.
- **`a_match_takes_a_cases_values_apart`** (`probes_server.rs`, a probe in
  `tests/mods/patina-probes`): each arm taken for its own case, its names holding that
  case's values. Passed.

The compiler's own tests for the rung: 9 in `patina-syntax`
(`freeze_types_and_patterns.rs`), 9 in `patina-ir` (`freeze_lowering.rs`, run in the
interpreter), 23 in `patina-db/tests/freeze.rs` (the three mods built as the ladder
builds them; `r1` against its `.expect.json`, line, token and message word for word, its
help and fix the compiler's own; `r2`'s rule on a component twin of the file, in full,
and its fix applied; every refusal of section 2), 18 in `freeze_backend.rs` (the
declarations a caller and an offerer write, the ids, every kind of value across a call,
the nova on a scripted host, the costs), 3 in the driver (`freeze_driver.rs`), and the
ladder's.

**The whole suite.** `patina-verify` on the laptop, under the lease, at `9bc60e1`
(everything but one more compiler test and this report): `cargo fmt --all --check`
clean; the compiler's tests 517 passed, none failed (453 at the base); the ladder holds
at 15 / 11 / 17 / 10; the engine end-to-end suite 55 passed, none failed, in its 12 test
binaries (48 at the base, the six of `freeze.rs` and the probe). The commits after it
were checked with the quick run (formatting, the compiler's tests, the ladder): clean,
518 passed, none failed, and the ladder holds. Clippy with warnings denied passes over
the whole workspace (section 11).

## 5. In the game

**Not run.** The orchestrator arranges the in-game run; no window was opened for this
rung, and `/scripts cost` for a cast in the game is not measured.

## 6. Costs

*Since this rung:* these are the numbers the rung ended with. What they became, and the
budgets now asserted, are in [slice-8-costs.md](slice-8-costs.md).

Bytes are from the compiler's own tests (`freeze_backend.rs`, printed with
`--nocapture`); fuel and times from the end-to-end cost test, read from the server's
cost ledger, with the engine at its `dev` profile (guest code is compiled by Cranelift
either way; the host side is unoptimised, so the times are upper bounds).

| What | Measured | The spec's budget |
|---|---|---|
| A mod that neither offers nor calls a trait | the grapple: 27,988 bytes as a component, core 16,075, at the base and now; the same bytes | no cost: **held** |
| The caller, once (asks the world for what offers a trait and calls one function on each) | core +3,778 bytes (component +5,758). Bodies 2,546: the search within a distance 609, the search everywhere 682, the merge by distance 695, the call through the host 230, the switch 82, the query's wrapper 77, the call site 171. The rest, 1,232, is imports, types, names and the refusals' words | 1,024 + 150: **over** |
| A second trait function called | +266 bytes: its switch 96, the call site 103, names and types 67 | 150: **over** |
| The search within a distance instead of everywhere | +902 bytes (`entity.position` is 450 of it) | |
| An offerer of the mod's own in a switch | +32 and +36 bytes in the two switches (42 to 74, 47 to 83), +16 in the query | 60: **held** |
| The offerer: a first offering component, two functions, one left to the default | core +1,631 bytes (component +3,829, most of it the `plugin-calls` export's world). Bodies 653: an entry per function 170 and 173, the export's arms 276, the default's copy 16, the two hidden functions 18. The rest, 978, is declarations, names and types | 512 + 2 × 350 = 1,212: **over** |
| A second offering component | +1,176 bytes: entries 170 and 173, the export's arms +157, the default 16; the rest 650 | 2 × 350 = 700: **over** |
| A function that takes a thing, two offerers in the mod and any number outside | one body, 36 bytes | one body: **held** |
| One call, on a function of the handler's own component | 7 fuel; no time measurable (5 steps in the interpreter) | |
| One call onto another entity's component in the mod | 1,834 fuel, 15.0 µs (243 steps) | |
| One call through the trait to a thing of the mod's own | 1,846 fuel, 12.8 µs (247 steps): 1.01 times the call above | at most 2 times: **held** |
| One call through the trait to another mod's thing | 2,008 fuel in all, of which the offerer's side is 1,186 (corrected: the engine adds the offerer's fuel to its caller's, and this row first read as if the two were apart); 33.0 µs in all, of which 20.6 µs is the offerer's function (in the interpreter: 61 steps for the caller, 397 for the offerer's entry) | 50 µs at `dev`: **held**; 10 µs in the game: not run |
| One nova with N things across K offering types | 1 question, K searches, N calls: 1 + K + N host calls. 461 steps with nothing offered, +129 a thing, +137 a type; 9,325 at K = 8, N = 32; 85,805 at K = 64, N = 64 | |
| Region queries a cast | K, one per offering type. One cast a tick meets the engine's 64 at K = 64 (a 65th type's search fails the run); two casts in one tick at K = 32 | |
| A full build of `patina-nova` (46,247 bytes) and of `patina-belt` (32,825 bytes) | 26 to 50 ms and 22 to 35 ms; an edit to an offered body 24 ms | rung 7's 27 to 43 ms and 26 ms, plus half: **held** |

Each call was timed as 2,000 calls in one run, less the same loop without the call.

**Over budget, and why.** The budgets were mine, proposed before anything was built,
and are reported, not gating.

- *The caller's shared part* is three times its budget because finding things is most of
  it: both searches and the merge are emitted whenever a mod asks at all (1,986 bytes of
  bodies). A mod that only ever asks one way could carry one search (about 0.6 KiB less);
  that is a small change to the backend, not made. The merge is what gives "nearest
  first, whoever offers" across types, and has to be the mod's own code while the engine
  searches one type at a time.
- *The offerer* is within budget as code (an entry is about 170 bytes a function, half
  of the 350, and a third of rung 7's motion entry) and over it as a module, because each
  offer is also a declaration the host reads, a name, and an arm of the export.
- *A call across mods* is 33 µs with the host at `dev`, against the 0.1 to 0.3 µs
  `docs/performance-goals.md` projects for a native call into another mod. Two thirds of
  it is the offerer's function as the host runs it. A cast over a few dozen things is
  about a millisecond; a spell over thousands wants the calls batched, which the engine
  does not do (section 9).
- *A call onto another entity's component costs 1,834 fuel*, in the mod or through the
  switch: the callee's parts are read from the host and written back each time. That is
  rung 3's design, measured here for the first time; the switch adds 12 fuel to it.

## 7. Ladder

| Rung | Before | After |
|---|---|---|
| 1. parses (tree parser) | 14 of 25 | 15 of 25 |
| 2. checks with no errors | 9 of 25 | 11 of 25 |
| 3. mistakes: expected first error | 16 of 34 | 17 of 34 |
| 4. compiles to a component | 7 of 25 | 10 of 25 |

New passes: `frost_nova.pta` and `12-frost-staff/match.pta` check and compile;
`base__freezable.pta` compiles (as its own mod); `r1` passes (its help and fix differ,
as agreed); `07-creature-hook/magpie.pta` parses, one more than the spec expected (a
list type was its first error).

**How rung 4 is counted changed, and the page says so.** A folder whose `mod.toml`
sketches several mods is read as those mods: `<mod>__<name>.pta` belongs to `<mod>`, the
rest to the first; each mod is built on its own against the surfaces of the mods it
lists; and a script compiles when its own mod links, whatever the folder's other mods
do. The page has a "mods" section beside its stand-ins section naming each such folder
(`09-freeze-spell`: `base`, `frostcraft` (depends on `base`), `beltworks` (depends on
`base`)). This only ever counts more.

Still red in the folder: `beltworks__conveyor.pta` and `r2`, which are a `block`
(section 10). `r2`'s rule is built and proved word for word on a component twin, so it
turns green the day `block` parses.

## 8. Calls made

Decided under the owner's delegation in the spec's answers (2026-11-14) or made while
building; none is recorded in `decisions.md` by this rung, which is the orchestrator's
to do.

1. **A trait as a value's type is a thing**: one offering component of one entity,
   holding the entity and the component's type id. An entity with two offering components
   is two things.
2. **Things and lists live inside one run**: not in a `var`, not across a `wait`, not
   handed to a task.
3. **Dispatch**: a compiled switch inside a mod; the host's offer table across mods. No
   wasm table.
4. **Identity comes from the trait's source** (section 3): method ids, and a hidden
   `#is` offer whose id covers the trait's whole shape, the structure of every type
   included. A mod built against another shape is not found; it is never called with
   the wrong bytes.
5. **Values cross mods as postcard**, in parameter order. Allowed in a `pub` trait's
   signature: plain values and quantities, `bool`, `string`, places, `Entity`, and `pub`
   enums and structs of those.
6. **A default function is compiled into each offerer** that leaves it out, and may use
   only what the trait itself promises.
7. **A trait's events are the offerer's own**, heard inside the offerer's mod. Through
   the trait: later.
8. **A trait's function cannot wait**, and cannot `fail`, in this compiler.
9. **`world.all(X)` and `world.all(X, within:, of:)`**, for a trait or a component of the
   mod: nearest first with a place, id order without.
10. **`on press` and `on release` without `predicted` are server handlers**, delivered
    by a hidden relay; the old decision is replaced. No value (`held`) reaches a server
    release.
11. **Predicted code may not ask the world or call through a trait**, in-mod calls
    included, for now.
12. **A mod's `pub` surface is one value**, and all a dependent sees; `pub` goes all the
    way down; own names win; a shared name is an error where used; a match on another
    mod's enum needs `else`.
13. **`[deps]` decides what exists**; `mod.Type` names a dependency's type; `r1`'s error
    is given only where a type is written; its help and fix are the compiler's own.
14. **`match`** takes a case's values apart by position, and an entity by `Player`.
15. **The ladder reads a folder with several mods as several mods.**
16. **A save that drops an offer is warned about** (P0974).
17. **A data pack may hold a script that only declares** (`base-standins`' trait): the
    driver reads it for its surface and the engine loads the pack as before.
18. **`block`**: the component stand-in; `block`, the conveyor and `r2` stay red.

## 9. The engine's list

Relied on, slow or awkward; none was worked around in a way that hides it.

1. **A server press reaches a mod only as a reaction.** The relay costs one more guest
   call (about 2,300 fuel) and a tick, and runs a do-nothing call on the presser's
   machine. **The relay is a predicted trigger, so under the engine's current playback
   rule a tick's playback ends at it.** A server-side delivery of a press to a declared
   handler would remove the relay; nothing in the language would change.
2. **A public event reaches only mods that list the raiser under `[deps]`**, so a
   trait's event cannot be heard through the trait by a mod that knows only the trait's
   mod.
3. **Region queries are all-of only**: one search per offering type, against 64 a mod a
   tick (section 6: K = 64 for one cast a tick, 32 for two). A query for "any of these
   components" would make it one.
4. **One host crossing per thing per call, with no batch form**: 33 µs a call at `dev`.
5. **The cost ledger has one row for a mod's whole handler system** (`entity_events`), so
   `/scripts cost` cannot say which handler a cast's cost belongs to; the offerer's side
   has a row per function (`call patina-belt::Crate.freeze`). The cost test had to press
   one key at a time and subtract.
6. **Blocks cannot be the target of a call and are not in entity queries**: a `block`
   that offers a trait could not be found or frozen by any mod.
7. **Dropping an offer at a reload is applied silently** by the engine; the compiler
   warns at the save.
8. **A mismatch of shapes is silent at run time** (section 10).
9. Calls take session handles and `raise` takes lasting ids, so a thing carries both.
10. The browser host has no spare instances for a call back into a mod already in the
    chain; not exercised here.

## 10. Not built

- **The notice for a shape mismatch.** Asked for if it fit in two hours; it does not
  quite. Built: every offerer also offers `#any`, whose function answers its key and the
  shape it was built against. Not built: the asking side. A caller would ask the host for
  `#any` as well as `#is`, and for each type in the first answer and not the second,
  call the key function on one entity of it and record a problem once: "`beltworks:
  conveyor` offers another version of `Freezable`, so it isn't found". That needs a
  second question per query (or once per run), an entity of the type to call, a
  host-side log from glue code, and "once" needs something kept between runs, which a
  Patina module's memory is not. About three hours with its tests; the cheaper place is
  the host, at load, where both tables are in hand.
- **Things kept**: in a `var`, across a `wait`, in a task's arguments. A struct held as a
  trait value. A list built, indexed, changed, or kept.
- **Through a trait**: an event heard, a function that `fails`, events with values,
  `entity.Freezable?`, `with Freezable`, a trait call or `world.all` in predicted code.
- **`world.count`, `entity.nearby`, `if mod`, a glue mod's `extend dep.Type: Trait`.**
- **`block` scripts**: the conveyor as the example writes it, and `r2` on its own file.
- **In `match`**: `where` on an arm, patterns inside a case's values, literals as
  patterns, `Entity with X` as an arm.
- **A surface read from a built package** (today it is made from the dependency's
  scripts), and the engine's joint swap of a provider and its dependents: after a change
  to a trait's shape the mods' reloads land one by one, and until an offerer is rebuilt
  it is not found.
- **The in-game run.**

## 11. Against the spec

- A thing is 24 bytes, not 16: it carries the entity's lasting id as well as its handle,
  as every `Entity` in this compiler does.
- Rung 1 of the ladder is 15, not 14 (`magpie.pta`).
- The cost test is in `crates/patina-db/tests/freeze_backend.rs`, beside the scripted
  host it runs on, not in `freeze.rs`.
- `pub enum` was not in the spec; the parser now reads it, since a `pub` trait's
  signature may name one.
- P0417 (`pub` all the way down) made one earlier test's script types `pub`
  (`review_ir_motion.rs`). The predicted tests that asserted P0839 for a press changed
  with the decision, as planned.
- The code budgets for the caller and the offerer are exceeded (section 6).
- **Toolchain.** The nine clippy notes that predate this rung are fixed in a commit of
  their own, so `cargo clippy --workspace --all-targets -- -D warnings` passes on the
  laptop's default 1.96 as on 1.92; no `+1.92.0` is needed.

## 12. Commits

`rung/8-freeze-spell` (local; pushed only to the laptop as `lane/rung-8`), on `main`'s
`20ce048`:

- `bf690e9` rung 8 (1): the parser reads list types, a type's mod, and a case's values in a pattern
- `97dd5e1` rung 8 (1): the parser reads `pub enum`
- `afa3f5e` rung 8 (2): a mod's pub surface, and components that offer a trait
- `9d41f3e` rung 8 (3, 4): things, queries and lists, and a match on values or on an entity
- `a9336a9` rung 8 (5): the backend's offering side
- `f66d979` rung 8 (6): the backend's calling side, queries, and a server press
- `0b5dccc` rung 8 (7): a mod is built against its dependencies' surfaces, and the ladder's mods
- `57bf476` rung 8 (8): what a trait costs, measured
- `d7eeb04` rung 8 (9): the freeze spell end to end, across mods
- `538af71` clippy: the nine notes that predate rung 8
- `9bc60e1` rung 8 (10): the ladder at 15 / 11 / 17 / 10, and the end-to-end README
- `2b0de6b` rung 8: an entity with two offering components is two things

and the commit with this report and the architecture's section for the slice.

Nothing was pushed to `origin`, and the engine checkout was never written to.

## 13. The next rung

**The tower defense (`examples/scripts/04-tower-defense`).** It is the earliest example
still red, and it starts where this rung stops. Its tower asks the world for what is
near (`entity.nearby(Enemy, within: range)`) and picks one with a function over the list
(`foes.max_by(foe => foe.Health.current)`, `foes.first`); its waves count (`world.count`),
spawn, and loop with waits in the loop. So it needs lists as values with functions that
take a function, ranges (`1..n`), a handler on a timer (`on every`), `world.spawn` and
`despawn`, and an entity kept across a `wait`, which is the "things kept" rule this rung
wrote down and did not build. It also puts numbers on the query path under load (every
tower, every tick of its timer), which is where section 9's "one search per type" and
"one crossing per call" will show first.
