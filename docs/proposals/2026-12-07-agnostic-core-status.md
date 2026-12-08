# Agnostic core: the final state (2026-12-08, after stages 18 to 25)

The status page of the [agnostic-core proposal](2026-12-06-agnostic-core.md), whose stage
log has the detail: every commit, test count and design call. This page says what is
done, what is deferred and how each deferred item would be built, and the decisions
taken.

## Done

Patina is a host-neutral language with three hosts: the toy, Bevy and Manifold, and a
second test host, the net host, on which the error catalogue's examples build. The core
names no host: `cargo tree -i patina-manifold` is empty, and the game-word guard
(`crates/patina-syntax/tests/game_words.allow`) counts 3 Manifold words left in the core,
from 923, each the core's own sense of the word (the IR printer's wasm `block`, the
language server's `items` field twice). Stage 25 added Manifold's brain words to the
guard (122 uses in the core) and took them all out.

| | Where | Proof |
|---|---|---|
| Core language | `patina-lang`, branch `exp/agnostic-core` | `cargo test --workspace`: 598 tests (stage 25), the reference and catalogue test and the toy's conformance among them |
| Net host | `hosts/net`, `crates/patina-net` | the error catalogue's examples that need a host of instances, a local side, replication, rollback, records, input or a host that lacks the toy's print, random numbers and ledger, built by the reference test |
| Toy host | `hosts/toy` (`patina` binary) | the programs and deliberate mistakes in `conformance/core`, run on the interpreter, on wasmi and as a wasmtime component, with identical results |
| Bevy host | `Manifold-Game/patina-bevy`, branch `exp/agnostic-core`, pins the core by rev (Bevy 0.20.1 on Rust 1.97) | 24 tests (3 ignored): scripts as components, several on an entity, another entity's scripts, `Transform` fields, time, input, spawning, waits, a stopped runaway loop, signals, swapped code |
| Manifold host | `Manifold-Game/patina-manifold`, branch `exp/agnostic-core`, pins the core by rev | its workspace's 2,113 tests; the compatibility oracle, no difference in 261 cases against the stage 16 baseline |
| Mod interfaces | the core, and the engine's `exp/agnostic-interop` | a Patina mod and a Rust mod call each other through the interfaces `cargo mod` writes and reads ([the mod-interfaces proposal](2026-12-07-mod-interfaces.md)) |

What the stages built, in order:

- **Stages 0 to 11: the split.** The oracle (stage 0) compiled 261 Manifold sources after
  every stage and found no difference: the host seams, the surface (the parser knows no
  host word), the `Dialect` trait, host kinds and forms, the typed tree, the host-neutral
  IR, the generic backend, the toy host, the cut (the core's crates stop depending on
  Manifold's), the Bevy host, waits and tasks on generic hosts, and documentation for
  readers outside Manifold.
- **Stage 12: the oracle re-cut.** Readable messages and host-neutral entry names
  changed Manifold's recorded output on purpose; every difference was classified against
  its cause, and a new baseline recorded.
- **Stages 13 to 16: the words.** Game words left the core for the host profile (roles,
  lasting, receivers, the run's own handle); events, carried state and swapped code came
  to generic hosts; interfaces got their second format; and the rename sweep gave every
  core name its own word and made the formats the core writes say the core's words.
- **Interop: mods in any language.** The value encoding (`patina-wire 1` and its crate),
  signatures, interface format v2 with `patina interface check`, and on the engine typed
  `#[pub_fn]` and `cargo mod` interfaces and bindings.
- **Stage 17: documentation and the last cleanup.** The error catalogue gained toy
  examples, the language's decisions moved to the core with their proofs, Manifold's
  prose links the core's rules instead of repeating them, the core's messages say the
  host's words, and the interface version 1 reader is gone.
- **Stage 18: calls between mods on generic hosts.** `guest.mods` gives a data-only host
  calls between mods (ids from the interface, patina-wire bytes, a `call` import and a
  `serve` export routed by id, dependencies checked when mods load), traits offered
  across mods and finding by trait, and `if mod`. The toy runs several mods at once, the
  same on the interpreter, wasmi and wasmtime (`conformance/mods/`).
- **Stage 21: Manifold's last rules, and the core's decisions proved.** The rules the
  core held for Manifold (a trait's byte limit, data scripts, local-only members) and
  its globals, types and events became profile data: `types.traits`, `types.script`,
  `local_gives`, `acts_at_place`, then the role tables `globals`, `types.roles` and
  `event_roles`, with `types.type_calls`, `part_waits` and the lowering's `bare`. 18 of
  the 19 untested core decisions gained a proof.
- **Stage 19: a data-only host's lacks, lifted by what it declares.** `guest.random`
  draws numbers; `guest.find` (`all`, `near`) finds carriers, by distance too; saved state
  (`patina-state 3`) carries a struct field by field and an enum by its case's name; a
  unit's persisted vars are a saved part the shape ledger versions, so the reload checks
  run and `upgrade(old)` runs on a release (`release N` in a conformance plan). The toy
  declares all of it, the same on its three runners.
- **Stage 23: the interop leftovers.** Another toolchain's interface may declare what the
  host keeps: functions that wait, conserved amounts, the host's unique values, and units
  that offer a trait (checked as a Patina offer is). Only what the Patina checker alone
  keeps is still refused: a unique struct, a struct's trait offer, and code. The trait
  shape is published (`TraitShape`). On the engine, a Rust mod's functions can wait
  (`Answer<R>`) and its components declare events (`#[pub_event]`); `cargo mod bindings`
  writes the host's value types as Rust from the profile's roles; `cargo mod publish`
  grades a Rust release; and the engine's `docs/architecture/call-abi.md` writes up the
  ABI as built.
- **Stage 20: what mods share on a data-only host.** `guest.mods.raise` and `hear` carry
  another mod's events; `guest.tasks.signals` carries an answer from one mod's run to
  another's paused call, so a mod calls a dependency's function that waits; and
  `guest.transactions` makes every run a transaction the host sees, so a call into
  another mod is part of the caller's run and is undone with it (`docs/decisions.md`,
  Failure). The toy declares all three, the same on its three runners.
- **Stage 22: the second test host.** `hosts/net` is a data-only host that declares what
  the toy doesn't (nodes with a copy of each part, a local side, replication, rollback,
  records, input, a per-handle kind, calls from another side, summing cases, crews) and
  lacks what the toy has (print, random numbers, a ledger). The reference test builds
  a fence on the host it names, with the data files and assets a mod folder would hold.
  57 of the 72 codes with no example gained one (47 on the net host, 10 on the toy,
  whose lines were stale); 15 are left, each with its reason.
- **Stage 22b: calls and waits across carriers.** On a host of instances that routes
  calls (`guest.mods.call`), a call onto another carrier's unit goes through the host,
  which serves it in a run of its own about that handle: the function may wait, start
  a task and `emit` there, each on its own carrier. With `guest.tasks.signals`, a
  waiting call onto another carrier answers the caller from a task on it, and a wait
  for another carrier's event is woken by the run that raises it. The net host's
  runner (`crates/patina-net/src/run`) runs a mod on many nodes on the interpreter and
  wasmi (a pool of instances, one for each depth of calls), and `conformance/net/`
  holds each of these the same on those and on wasmtime.
- **Stage 24: the generic host's leftovers.** Every fault the module says names its
  file and line on all three tiers (a site table in the debug section, and a site
  register set before calls that can fail the run); a host member that `refuses` is
  answered with a `result` and faults at the call's line with the host's reason (the
  last untested decision proved); a swap moves the ledger cells of a var renamed with
  `was`, and the host refuses one that would lose an amount (P0975); a wait on a
  carrier that goes away ends with `none` (`guest.instances.gone`); finding what
  offers a trait near a place (`guest.mods.near`); and the toy's `patina run` takes a
  project of several mods.
- **Stage 25: brains leave the core, and the editor's marks.** Manifold's creatures'
  brains (`Brain`, `Tag`, `recall`/`remember`/`forget`, the memory kinds, a brain file's
  `params`, `senses` and `memories`, and P0487 to P0489) are Manifold's: kept in its
  asset data and its units' `ext`, typed by its dialect's `call_member`, followed by a
  rename through the new `data_refs` hook. The last host names went into role tables
  (`asset_roles`, `saved_kinds`). Code builds the host's place type from three distances
  (`Vec3(x: 1.5m, y: 0m, z: -2m)`). The language server marks spent values and a host's
  unchecked ones as token modifiers, and P0425's quick fix writes the missing function.

How a host plugs in:

- **Data:** `host.json` with a `surface` section (its words, kinds, sides, triggers, types,
  marks), plus WIT and a prelude. A data-only host is complete.
- **`Dialect`** (optional): checker rules too semantic for data.
- **`HostBackend`:** lowering and linking. `GenericBackend` gives any data-only host
  canonical-ABI calls from WIT, an instance per handle, bounded memory, paused calls
  resumed by the host, events the host fires, and state carried by name into a new
  build, so a host swaps a running mod's code, and, with `guest.mods`, calls between
  mods, traits across them and `if mod`, with `raise` and `hear` each other's events,
  and on a host of instances calls onto another carrier as runs of their own; with
  `guest.tasks.signals`, waiting calls between mods and across carriers, and waits on
  another carrier's events; with `guest.random`,
  `guest.find` and `guest.persist`, random numbers, finding carriers, and upgrades
  across releases; with `guest.transactions`, each run a transaction, a call into
  another mod part of the caller's; with `guest.ledger` (stage 19b), conserved amounts
  and the unique values vars keep.

[Writing a host](../hosts.md) is the guide, with the toy's and Bevy's READMEs.

## Deferred, each with its plan

- **Codes with no example.** 14 of the 270 (17 of 273 before stage 25, 72 before stage
  22, 86 before stage 17), each with a line saying why:
  - the compiler's invariants (P0990, P0991) and the prelude's own errors (P0801 to
    P0803, P0823), which no mod writes;
  - text that can't hold it (P0100, a byte that isn't UTF-8) or that no one writes
    (P0102, 257 levels deep);
  - Manifold's own: a rule only its dialect raises (P0514);
  - limits the generic backend's formats never reach: one saved part per unit (P0971),
    65,535 releases (P0973), amounts in ledger cells rather than saved parts (P0975);
  - waits across carriers on a host of instances that carries no answers (P0980,
    P0981): since stage 22b the net host carries them, and no test host keeps
    instances without `guest.tasks.signals`.
- **What a data-only host can't do yet** (the checker refuses each where it is written):
  - *`upgrade` on a host of instances* (P0986). *Plan* (stage 24 left it, the largest
    item): the saved part of a unit on a host of instances is all its vars; the state
    bytes gain a record of the release the copy was kept at (a key no var has,
    `--version`, beside the vars: no host change), the decoder reads it, and where it
    is older than the build's the copy's first load runs the `upgrade(old)`, `old.x`
    read from the loaded bytes' record of `x` (`patina.state.find` and the record's
    type key) instead of the store. A swap must not run it (a running mod is carried
    by name alone), so a swap re-keys the record to the new build's version before it
    loads, which the host does by loading through a `release: bool` the entry is told.
    Lift `Lack::Upgrades` for `instances`, then the net runner's plan gains `release`
    (a new build, every copy's bytes kept), proved on its three tiers;
  - *carrying what a list or a map holds by its parts' names*: their items are in the
    cell codecs Manifold's engine shares, so it waits for a format change on both sides;
  - *several mods on Bevy*: Bevy needs mods as assets with manifests, routed by its own
    `calls::Router`;
  - *several mods, and timers, on the net runner*. *Plan:* the net `Plan` takes the
    conformance/mods `// mod` lines as the toy's does (`patina_toy::mods::parse` and
    `build_all`, the router `by_handle` with each mod registered); `NetWasm` keeps a
    pool for each mod, as the toy's `Wasm::together` keeps one instance for each, with
    the router choosing the pool; `Schedule` names bodies by mod and takes `on every`
    timers as the toy's does (`tick % every == 0` on the beat). The interpreter tier is
    `InterpMods::on_carriers` given several `ModCode`s, one world for each (mod, node).
- **Decisions not yet proved.** None: stage 24 proved the last (a host call's
  refusal, read with the host's reason); `decision-proofs.md` says 0 untested.
- **Host names the core still holds:** none. Stage 21, part 2 moved the globals, types
  and events into the profile's role tables (`globals`, `types.roles`, `event_roles`,
  `types.type_calls`, `part_waits`, lowering `bare`), and stage 25 Manifold's brains (to
  Manifold), its asset kinds (`asset_roles`) and the reload shape's kinds (`saved_kinds`).
- **The editor's other views.** The language server's marks are token modifiers only:
  the `Unnecessary` tag on a hint, which greys in an editor without custom modifiers,
  would work the marks out on every check rather than when a file is coloured. *Plan:*
  send it from the colouring request's results, if an editor without modifiers needs it.
- **Interop** (stage 23 built the rest), each with its plan in the
  [mod-interfaces proposal](2026-12-07-mod-interfaces.md#deferred):
  - conserved amounts and traits written from Rust: the core reads both from any
    producer, but the Rust SDK has no `Amount<K>` type and keeps no trait records;
  - a Rust mod hearing another mod's events through its bindings;
  - line tables for a Rust trap. *Plan:* the core's site table is the `patina.debug`
    section (`patina_wasm::debug`), and its line rows (kind 4) map a code offset to a
    file and line. A Rust mod's toolchain writes the same section from its DWARF
    lines, a host whose runtime gives a trap's code offset (wasmtime's backtrace)
    reads it with `SiteTable::line_at(function, offset)`, and a Rust panic hook says
    its message through the host's `guest.fault(none, why)` before it traps, as a
    Patina run's end-of-run check does;
  - `patina-wire` on crates.io: the owner's to publish.
- **The Bevy plugin doesn't watch its script files:** a game compiles and calls
  `PatinaControl::swap`. *Plan:* a file watcher behind a feature, for the community to
  add to the starter.
- **`e2e/manifold`** last ran at stage 16 (545 passed, the 2 known `magpie` flakes);
  stage 17 changed no format the engine reads, so it didn't run again. The release gates
  and browser tests weren't run in this migration.
- **Pins.** Core `249a8dc3` and later (stage 24 on `7dcfa00e`, nothing pushed);
  Manifold `40dcb55` pins core `0c0a8663`; Bevy `1ff70cc`; engine `10a5124188`.

## Decisions taken under the owner's delegation

Each is recorded with its reason in the proposal's stage log:

- The parser recognises host words by shape, not spelling. `every` stays a core word.
- Who owns a word: the core keywords, plus the future words `const`, `dyn`, `impl`,
  `macro`, `static` and `yield`, can't be claimed by a host; the core takes a new keyword
  only in a new edition; conflicting profile declarations are a load error.
- Conserved values (make, merge, split, burn) are core, not a host op.
- Each binary registers its host with `main_with`, rather than through dylib plug-ins.
- Bevy scripts compile at startup. Fuel, not epochs, stops a runaway handler. Instance
  state belongs to the host.
- What a generic host can't carry is a lack its backend fills from what `host.json`
  declares, never a rule for one host.
- A generic host keeps amounts in a ledger it names (`guest.ledger`): every run a
  transaction, every call that can fail one inside it; a sole struct needs no cell of
  its own (stage 19b).
- A member the checker treats specially carries a role in the profile, never a target
  name; a handle type's lifetime is profile data.
- Before launch, backward compatibility keeps nothing (the owner, 2026-12-07): the formats
  the core writes say its words, and the readers of older formats are gone, interface
  version 1's last.
- The core's examples build on real hosts, never a mutated one: a second test host
  (the net host, stage 22) declares what the toy doesn't and lacks what it has, in
  neutral words, so each refusal and each host feature has a host that shows it.
- A host keeps its own data in the core's generic stores (asset data, a unit's `ext`,
  `exports`) and its rules in its dialect; the core gains a hook only where a host-neutral
  question is asked (stage 25: `data_refs`, `value_marks`, `names_fn`).
- A message names a host's things through the profile's `words` roles, with the core's
  neutral noun where a host gives none.
- A code belongs to one catalogue, and a decision to one `decisions.md`: the language's in
  the core, a host's in its own, which links the core's.
- An interface is Patina declaration text (the `.d.ts` model), the same for every
  producer. What the host keeps (a wait, an amount, its own unique value) any producer
  may declare; what only the Patina checker keeps (a unique struct, a struct's trait
  offer) is refused from another.
