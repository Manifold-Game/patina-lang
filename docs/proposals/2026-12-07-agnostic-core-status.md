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
  (`patina-state 4` since stage 32) carries a struct field by field and an enum by its
  case's name, in a var, a field, a list or a map; a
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
- **Stage 24b: releases on a host of instances, and the net runner's mods and timers.**
  A host of instances that names `guest.instances.upgrade` releases new builds over the
  copies it keeps: each copy's bytes carry a record of the version they were kept at,
  and the host calls the module's `upgrade(handle)` for each carrier, which runs each
  older copy's `upgrade(old)` (P0986 lifted there). A release whose upgrade faults is
  refused, every copy put back, and a paused call outlives a release. The net runner
  runs one mod's versions or several mods
  at once, and timers at the core's interval, the same on all three tiers.
- **Stage 32: lists and maps carried by their parts' names, and the fuzzers' two
  findings.** A data-only host's saved state (`patina-state 4`) carries a list's items
  and a map's entries by their parts' names, as a var's struct and enum are; an item
  with a part that has nothing to carry and no default drops out. Every `patina-wire`
  read is bounded: a length is at most the bytes left, and a list's items take a byte
  or more (P0215 refuses a list of a struct with no fields across mods). `Coins.zero`
  in code was already P0701 (D34); a second mistake keeps the fuzzer's form.
- **Stage 34: Rust's side of the interop.** On the engine, a Rust mod declares and
  passes conserved amounts (`Amount<K>`, `#[pub_amount]`), declares, offers and finds
  traits (`#[pub_trait]`, `#[pub_fn(offers = …)]`), and hears another mod's public
  events through its bindings (`hears!`), under the rules a Patina mod's follow. A Rust
  trap names its source line: `cargo mod build` writes the debug section from DWARF
  through the core's `patina_wasm::debug::Writer`. A Rust mod and a Patina mod trade all
  three both ways in a served session.
- **Stage 39: everything else crosses, both ways.** A trait's default runs in the mod
  that declares the trait, whoever offers it and in whichever language (interface
  version 3 marks it `@default`). A trait's events are raised by an offerer of either
  language and heard by the other on whatever offers the trait. A struct offers a trait
  in either language, and its value crosses keyed by its mod, so a call through the trait
  on it runs in that mod. Unique structs and the host's item stacks cross with their
  ownership, and a refused or trapped call loses and duplicates none of them. Another
  toolchain's interface may now declare all of it; only code is refused.
- **Stage 40: struct values on the generic backend.** A data-only host that names
  `guest.mods.call-struct` carries a struct's value to another mod, keyed by its mod
  as on Manifold: a call through the trait on another mod's struct runs in the
  struct's mod, and a function it leaves to the trait's default runs in the trait's
  mod with the value as its receiver. The toy declares it (`conformance/mods/
  struct_values.pta`); a host without it still refuses the struct (P0984).
  A quantity and `text` reach Rust too: the engine's SDK has a type for each quantity
  kind (`quantity::Time` …, its float in the base unit) and for text
  (`words::Text`, the engine's message), and `cargo mod` bindings spell them.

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
  `guest.find` and `guest.persist` (or `guest.instances.upgrade`), random numbers,
  finding carriers, and upgrades across releases; with `guest.transactions`, each run a transaction, a call into
  another mod part of the caller's; with `guest.ledger` (stage 19b), conserved amounts
  and the unique values vars keep.

**A trait's kind is its declaration's** (stage 41, resolving what stage 40 found). A
trait was a value only where a struct the mod could see offered it, so a `pub trait`
whose mod had no struct offering it was a thing there, and a dependent's struct passed
to it faulted when it ran. Now `value trait Shape` declares a trait structs offer, whose
slots hold a struct's value, and any other trait is a trait of things. The interface
(format version 4) writes `pub value trait`, and every mod, the Rust SDK
(`#[pub_trait(value)]`, `PubTrait::VALUE`) and `cargo mod` bindings read the kind from
there. A struct offering a trait of things is P0436, at its declaration, a dependency's
surface included; a struct held as a trait of things, or a thing as a value trait, is
P0437. The stage 41 log has the design calls.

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
  - *several mods on Bevy*: Bevy needs mods as assets with manifests, routed by its own
    `calls::Router`.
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
- **Interop** (stages 23, 34, 39 and 40 built the rest), each with its reason in the
  [mod-interfaces proposal](2026-12-07-mod-interfaces.md#deferred):
  - a free function callable from Patina: out by the owner's decision (stage 39's
    brief); an interface declares functions of units, and of structs through traits;
  - `patina-wire` on crates.io: the owner's to publish.
- **The Bevy plugin doesn't watch its script files:** a game compiles and calls
  `PatinaControl::swap`. *Plan:* a file watcher behind a feature, for the community to
  add to the starter.
- **`e2e/manifold`** last ran at stage 16 (545 passed, the 2 known `magpie` flakes);
  stage 17 changed no format the engine reads, so it didn't run again; stages 34 to 41
  ran the suites they touch (stages 40 and 41: defaults, `horde_port`, crossmod and
  `base_traits`, the last after the base's code packs were rebuilt with
  `e2e/manifold/rebuild-base.sh`). The release
  gates and browser tests weren't run in this migration.
- **Pins** (stage 41). The core's commits are pushed on `exp/agnostic-core`; Manifold
  (`exp/agnostic-reach`) pins `CORE_PIN`; the engine (`exp/agnostic-interop`) pins the
  core and Manifold, one copy of each core crate; the base's code packs
  (`exp/agnostic-base`) are built for that engine, with interface version 4. The stage
  41 log has the revisions. Bevy is as stage 38 left it (pinned to `80f1d1eb`): it
  reads no interface and runs one mod.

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
  producer. Any producer may declare what the host keeps (a wait, an amount, its own
  unique value) and, since stage 39, a unique struct and a struct's trait offer, whose
  rules each side keeps in its own code; only code is refused.
- A trait's default runs in the mod that declares the trait (the owner, 2026-12-09):
  the offerer is its receiver, reached only through the trait's functions and the host,
  one rule for every language.
