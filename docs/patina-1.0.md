# Patina 1.0: the finish line

Patina is 1.0 when all seven criteria below hold. Each has its items, their state and
where the evidence is. Tick an item when it is done, with the commit that did it; an item
that is cut instead is struck through with the decision that cut it.

As of 2026-11-19: patina-lang `main` at `0600940` (rung 15), the engine's
`claude/patina-slice` at `d3bc73a70b`. Everything here was found by reading; nothing was
built or run. Batch A (`batch/2026-11-19a`: the formatter, the language server's
milestone 1, the speed benchmark and lang-core-1, against engine `ef041bfd4f`) ticked
the items it built, each with its commit; the counts and the table follow. Batch B
(`batch/2026-11-19b`: the compiler's first optimisations, the strings, rung 17 and the
language server's milestone 2, against engine `6d2df9a353`) did the same. Batch C
(`batch/2026-11-19c`: the compiler's data defects, brain hooks' declarations and rung 16,
against engine `cabf7f86c3` and Enki `fc8cd2b`) did the same. Batch D
(`batch/2026-11-20d`: lang-core-2's lists, maps and kept things, and rung 18's gizmos up
to the host, against engine bulk-5 `49143d361c`) did the same. Batch F
(`batch/2026-11-20f`: lang-core-3b's `wait until` rechecked on change, blocks-1 and
creatures-1, against the slice `7dca445032`) did the same, and ticked what earlier batches
built but left unticked. Reach-1 (`lang/reach-1`: criterion 2's list and its test,
damage, healing and effects, the camera, against the slice `c9414b931f`) did the same and
recounted criterion 2 from its test.

**Sources.** `dec:N` is a line of [decisions.md](decisions.md), `lim:N` of
[limits.md](limits.md), `sN §x` a section of `docs/slice-N-report.md`, `prelude:N` a line
of `crates/patina-manifold/prelude/manifold.pta`. `FL` ids (`C01`, `D09`, `B03`…) are items
of the triaged final list, kept outside this repository at
`~/Documents/manifold/.scratch/patina-review-2026-11-11/specs/FINAL-LIST.md` (215 items,
checked at `ef80ac4` and rung 15's `8667bd6`).

## Where it stands

| # | Criterion | State | Measured | Next step |
|---|---|---|---|---|
| 1 | Every decision built or cut | open | 334 decided entries; 40 of the 91 sketchbook IDs (44%) have a part not built; 6 entries still open; the built rules' PROVISIONAL calls are marked in decisions.md, owner to confirm | maps' entity keys (C03), then the rest by section |
| 2 | Every engine call reachable or left out on purpose | open | every name of `host.json` accounted for and held by a test (reach-1); 101 of 147 members reached (69%), 22 left out, 24 waiting; 31 of 55 events reached (56%), 11 left out, 13 waiting; all 3 resources read | the waiting names: screens and client calls (items-and-screens), team changes (engine asks reach-1 E1, E2), O8's worlds |
| 3 | The base library in Patina, no stand-ins | open | 0 Patina files in the base library; 7 of 12 example folders build on 12 stand-in scripts and 3 prelude stand-ins | spec the base library (backlog 10) |
| 4 | Speed targets measured and met | partly | hot reload measured at 92–594 ms on native (met on the examples); compute measured ([performance.md](performance.md)) after the compiler's first optimisations: against a Rust wasm mod and against native all five kernels hold; against CPython four of five and Lua 5.4 three of five | hot reload as a gate; Luau and GDScript measured |
| 5 | The minimum tools | in progress | the formatter and the language server's milestones 1 and 2 (diagnostics, fixes, hover, definition, formatting; completion and signature help in scripts, definitions into the prelude and dependencies, hover and definition in data and screen files) built; lists' and maps' operations in hover and completion (batch D); block events, a block read `as:` a type, the brain's members and events, and host calls' defaults (batch F) | completion in data files; the studio connection |
| 6 | Outside creators built real things | open | 0 outside creators; the name is not cleared and the repository is private | the owner's: name, landing, a first creator |
| 7 | A written reference and a promise about change | open | no reference; the draft grammar stops at rung 7; no change policy | write the reference from decisions.md |

The checklist below holds 150 items: 53 done, 97 not (50 of them under criterion 1).

The ladder after batch F ([ladder.md](ladder.md)): 27 of 27 example scripts compile, and
36 of 36 mistakes give their designed first error. The gizmo's `hinge_gizmo.pta` compiles
to the editor's kernel (rung 18), which no host calls yet. `nowait.pta` is a comparison
now (rung 17: `03-minigame/compare/`, on rung 1 alone), the option M2 rejected.

## 1. Every decision in decisions.md is built or explicitly cut

[decisions.md](decisions.md) holds 334 decided entries and 7 still open. The items below
are what is decided and not built yet. Each needs building, or cutting with a recorded
decision. Studio and editor promises are under criterion 5; base library content is under
criterion 3.

The sketchbook IDs with a part below not built (40 of 91; batch A finished A4, C12 and
T4): A5 A6 A8 B2 B3 B4 B5 B6 B7 C5 C9 C11 E1-E7 H3 H6 H7 M3 O4 O5 O6 O8 P1 P5 P6 Q2 Q7 T3
T5 T6 X2 X3 X4 X5 X6. Counted by
reading this list against the IDs; entries without an ID (those "decided under the owner's
delegation") aren't in the 91.

**Values and types**
- [x] Lists as values: kept in a `var`, across a `wait` or in a task; `queue[2]`;
  `sort_by`, `map`; lists written out or changed (T3, dec:669-698). FL C01. lang-core-2
  `dad0ea7`, `3902bd3`, `2322a51` (batch D); `==` on lists isn't built, and a `for` over
  a list of entities or things can't `wait` inside it.
- [ ] Maps in full: keys of enums, teams and entities; any value type; `m[k, or: d]` and
  `+=` through a key; a map as a value (A5, dec:702-740). FL C03. Built in lang-core-2
  `aaf52bc`, `269bd1f` (batch D): keys of ints, strings, players, enum cases and teams,
  maps as values, holding maps and lists, `m[k, or: d]`, kept across a `wait`. Not
  built: entity keys, a map written out with entries (only `[:]`), `==` on maps.
- [ ] A synced map sent entry by entry (A5, dec:712-714). Engine E4; FL C04.
- [x] Ranges: `until`, `down_to`, `step`, a range as a value (`wave in 15..20`,
  `random(in: 1s..3s)`) (T4, dec:744-750). lang-core-1 `17ef43b` (batch A); a range
  lives in locals, `in`, `for` and `random(in:)`, with no written type (PROVISIONAL).
- [x] Closures anywhere a function value fits, not only in a list call (dec:683-686,
  696-698). lang-core-1 `17ef43b` (batch A): with no function type decided, "anywhere"
  is a closure kept in a `let` and a component function named where one fits; a closure
  is no value to pass, return or keep (PROVISIONAL).
- [x] `match`: `where` on an arm, patterns inside a case's values, literal patterns,
  `Entity with X` arms (dec:247, 259-261). lang-core-1 `22fbb4b`, and `none =>` over a
  `T?` `bb90280` (batch A).
- [x] Struct fields with defaults (A4, dec:572-573): they reach the engine as element
  defaults. lang-core-1 `faafc1d` (batch A); a default is a value written out.
- [ ] `unique struct` and `destroy()` (A6, dec:605-611). Only the draft parser knows
  `unique` (`patina-syntax/src/parser.rs:277`); the checker has neither.
- [ ] An amount as a struct's field, and more than one stack in a struct (A6, dec:663-665).
  FL C25, lim:215-216.
- [x] `fn min(values: ..int)`: a parameter taking any number of values (C12, dec:154),
  and `min`/`max` of two or more. lang-core-1 `5bc37ee` (batch A); on the mod's own
  components' and structs' functions.
- [ ] A mod's own generic functions, and a trait as a `var`'s, field's or list's type
  (dec:1351-1356). FL C17, C19. A thing in a `var` and a list of things are built
  (lang-core-2 `09b0812`, batch D); a thing as a struct's field or a map's value, and the
  mod's own generic functions, are not.
- [ ] `text` translated for each reader; `Item.name` and quest titles as `text` (C11,
  dec:213-214, 1728-1730). lim:220-221.
- [x] A `Moment` in text and as a setting (A8, dec:469-472). lang-core-3 (I9): UTC date
  and time for every reader until text is formatted per reader (C11); a setting is `Moment?`.
- [x] Optional component vars of any type, not only tasks and enums (dec:226-234).
  lang-core-1 `2ae3772` (batch A); `upgrade(old)` can't read an optional var's older
  copy yet.
- [x] `sync` events (C9, dec:394-395). lang-core-3 (I7): `sync` and `sync(owner)`; heard by
  client code that needs the component; plain values only.
- [x] Rates over units other than seconds (dec:180-184). lang-core-3 (I1); ticks refused.

**Time and waiting**
- [x] Time of day: `world.clock.now`, `on dawn` (A8, dec:182, 464-468). lang-core-3 (I6):
  `TimeOfDay` (`20:00`), `on dawn`/`on dusk` on the world's components; an entity's
  `on dawn` and `day_length` are not built.
- [x] `on tick` (T5, dec:776, 803-804). lang-core-3 (I2): a timer of one tick.
- [x] A timer's code that waits (T5, dec:779-780). lang-core-3 (I3): a task its run starts;
  runs skip while it waits.
- [ ] `wait first` with `at_most:`, event arms and several call arms (O4, dec:496-504).
  lang-core-3 (I4): `wait until …, at_most:` and several call arms built; event waits and
  event arms wait on engine E1 (`lang-core-3-engine-asks.md`).
- [x] `wait until` rechecked only when what it reads changes (T6, dec:490-493).
  lang-core-3 (I5): over its component's own vars and settings, on engine E2
  (`task_watch_same_tick`); any other read, or a race, checked each tick.
- [ ] A call on another entity's function that waits (M3, dec:479-489). FL C13.
- [ ] Held calls on a just-spawned entity outside the function that spawned it
  (dec:362-367). s9 §11.
- [ ] A paused call on a player's body survives a rejoin (dec:536-538). Engine; the
  owner's call is owed (FL O08, D80).

**Components, scopes and things kept**
- [ ] Experience components, `experience.worlds(kind)`, `realm.open_world(…)` (O8,
  dec:94-105). None is bound in the prelude.
- [x] `on settings_changed` (dec:66-71). lang-core-3 (I8): hands `why: SettingsChange`
  (PROVISIONAL, dec:1873 open).
- [ ] A component's `on catch_up` when its entity reloads (B5, dec:893-896). Only
  `Block.catch_up` is bound (prelude:474).
- [x] A thing found through a trait kept in a `var`; a `sync` entity var (dec:1432-1438).
  FL C19. lang-core-2 `09b0812` and engine E1 (bulk-5 `a79940f1ae`), batch D: a player's
  machine reads a synced entity var as its own entity. Not built: "nothing loaded offers
  it" for another mod's offer (a call on such a thing fails at the call).

**Screens, input and client code**
- [ ] Screens from scripts: `open_screen`, `close_screen`, `has_screen_open`,
  `on screen_closed` (C5, dec:412-422). s10 §11. The screen files' bindings are checked
  already (`patina-manifold/src/screens.rs`).
- [ ] Client code beyond drawing: `requests.send`, `me.open_screen`, Local actions,
  sounds, local effects, camera shake, HUD values, `draw.text`, colours and widths (P6,
  dec:1118-1126, 1184-1187). FL C22, lim:316-346.
- [ ] `entity.input.held(…)` and `entity.input.value(…)`, and a server `on release`'s
  `held` (P1, dec:1068-1074, 1249-1250). Not bound.
- [ ] `world.trace(from:, to:)` (P5, dec:1115-1116). Only `Aim.trace` is bound
  (prelude:162).
- [ ] Item behaviour: `item Name { }`, per-stack vars, `on equipped`, `Carried`,
  predicted handlers on items (O6, dec:1703-1721). FL C24; the engine side is unbuilt too.
- [ ] A shared value for the entity a predicted trace hit (dec:1230-1234). The owner's
  call is owed (FL O08).
- [ ] A warning when a request's values don't decode (dec:440-444). Engine; FL D06 builds
  "report without failing" (in progress, defects-d). A string that isn't UTF-8 is refused
  with a warning the mod's own glue writes (N08, batch B `a48a41c`).

**Blocks**
- [ ] A block's states look different: per-state models, light and drops (B2,
  dec:815-823). Engine E14 (blocks-1 ask E6; no compiler work).
- [ ] Block timers counted in ticks (`20t`); an interval felt when its setting changes
  (B4, dec:864-872). Engine E10 (blocks-1 asks E4, E5).
- [x] A failed block run undone alone and said once with a count (dec:873-877). blocks-1
  `70c1b1b` (batch F), on the engine's D06 `handled-parts`: each cell of a timer's or
  catch-up's record runs alone, and the feed says a repeat once with a count.
- [x] Reading another block's properties (B6, dec:900-902). FL C23. blocks-1 `70c1b1b`
  (batch F): `world.block_at(p, as: @kind)`, typed by the kind's definition, the mod's own
  or a dependency's (PROVISIONAL).
- [ ] `world.can_edit`, `world.break_block`, `wait world.fill` (B6, dec:911-917).
  blocks-1 `0c9319b` (batch F): `world.can_edit` and `world.break_block`. `wait
  world.fill` waits on the engine (blocks-1 ask E1).
- [ ] `Loot.roll` and `world.drop` (B7, dec:938-945). blocks-1 `0c9319b` (batch F):
  `world.drop`. `Loot.roll` waits on the engine (blocks-1 ask E2).
- [ ] `needs` on a block, and `on placed`, `on broken`, `on neighbour changed` (B3,
  dec:843-849). FL C23. blocks-1 `70c1b1b` (batch F): the three events, by `by:` the
  player who did it (PROVISIONAL). `needs` on a block waits on the engine (blocks-1 ask
  E3).

**Creatures**
- [ ] `brain.style`, `brain.activity`, `brain.target`, `on brain.activity_changed` (H6,
  dec:1052-1056). creatures-1 `c025b22`: `brain.activity`, `brain.target`,
  `on brain.activity_changed` and `on brain.target_changed` (PROVISIONAL). `brain.style`
  waits for the engine's member (creatures-1 ask E1).
- [x] `brain.keep_awake` (H7, dec:1061-1062). creatures-1 `c025b22`: `host set`, set and
  never read (PROVISIONAL).
- [ ] Memories of a tick, a tag or a list of entities (H6). FL C26 (P0488), lim:458-459.
  creatures-1 `c025b22`: a tick (how long ago, a `time`; PROVISIONAL) and a list of
  entities. A tag waits for the engine to say what its number names (ask E2).
- [ ] A score calling another entity's or a trait's read-only function (H3,
  dec:998-1002). FL C16; engine E16. creatures-1 ask E3: `call_on` in read mode.
- [x] A reload runs a stopped brain task's old `defer`s (dec:1014-1018): the engine stops a
  task whose frames aren't at the new code's waits on the old code first (engine
  `cabf7f86c3`, defects-b), and each task hook declares its waits and a hook its
  component (D13, D15; batch C `de98448`).

**Mods working together**
- [ ] Contract mods, `kind = "contract"` (X2, dec:1323-1327). No compiler support found.
- [ ] Traits: events heard through a trait from another mod; trait functions that
  `fail`; `entity.Freezable?` and `with Freezable` (X3, dec:1328-1334, 1485-1489). FL C15.
- [ ] Glue mods: `extend beltworks.Conveyor: Freezable { … }` (X3, dec:1335-1337). FL C15.
- [ ] Optional dependencies and `if mod beltworks { … }` (X5, dec:1384-1389). FL C15, s8 §10.
- [ ] Cross-mod calls that fail or wait, or carry lists, maps, text, optionals or traits;
  a dependency's component in `needs`; reading its `pub var`s (X4). FL C14, lim:249-254.
- [ ] Each release's interface graded against the last (breaking, compatible, internal),
  a version number that understates it refused, `deprecated("…")`, data-key aliases (X6,
  dec:1390-1396). Only the draft parser knows `deprecated`.
- [ ] Building against a published package instead of the dependency's source; a joint
  swap of a provider and its dependents at reload (X6, dec:1397-1405, 1490-1494). FL C15.
- [ ] A handler of another mod's `pub event` checked against `[deps]` (dec:49-52):
  recorded, not built.
- [x] A mod plays only its own sounds or a dependency's (dec:1424-1425). FL D40: engine
  defects-b `d8715aeaec`; another mod's sound is refused at the call
  (`other("not-a-dependency")`).
- [ ] One call for a list of things (`call-each`) and a bulk read of one value from many
  entities (dec:1472-1481): decided to build after the ladder.

**Editor code**
- [x] Brushes (E1-E4, E6, E7; dec:1505-1536): rung 16, batch C `8eefada` (engine E1-E4,
  E8; Enki K1-K7, K10). A brush ships in its mod's one component and never runs in a
  player's game (q7); a stroke's cost is in Enki's commit answer, and showing it is the
  studio's (criterion 5).
- [ ] A brush's own `fn mask` (E3, dec:1512-1515). FL C32 (P0953).
- [x] Gizmos (E5, dec:1520-1524), up to the host. Rung 18 compiles a gizmo to the
  editor's kernel (`9552963`, batch D) and the engine's half is built (E5, E6, E9 in
  bulk-5). No host calls the kernel yet: the owner put gizmos with the Manifold Studio
  (2026-11-19), so the compiler stops at that boundary and the host is the studio's
  (criterion 5).

**Quests, saved state and debugging**
- [ ] A trait-typed data field takes its structs from dependencies too (Q2,
  dec:1593-1595). Waits on the engine (s13 §10, E-later-1).
- [ ] `was` for struct names and for quest tasks; an alias for a renamed id (Q7,
  dec:1578-1584). FL C21, lim:276-284.
- [x] Persist versions per release: one ledger row per published release, live state
  carried by field name in a development session, `upgrade(old)` typed against released
  shapes (dec:1656-1661). FL D09: defects-c `2293082`, engine E1 (batch C). A world
  component's draft carried into the next draft (batch D's gap) is fixed on the engine's
  `patina/draft-nested-migration`, not merged yet. D10, a renamed or new component
  keeping its values, is the engine's and open.
- [ ] `upgrade(old)` across parts and for enums; an enum case renamed keeps its values
  (O5, dec:1662-1672). FL C21 (`variants_were` is always empty, `decls.rs:873`).
- [ ] `patina publish --strip-debug` (dec:1758-1759).

**Still open in decisions.md: decide or cut** (dec:1761-1770)
- [ ] Senses from scripts, once the engine opens sensor hooks.
- [ ] Gizmos for brushes and blocks, not only components.
- [ ] Screens whose subject is a block.
- [ ] Countdowns on screen.
- [ ] A `pub fn` that limits which mods may call it.
- [x] What `on settings_changed` hands its handler: `why: SettingsChange` (lang-core-3
  I8, batch E; PROVISIONAL, owner to confirm, the alternative also hands which settings
  changed).
- [ ] Conveyors, as an engine-backed base behaviour.

**Provisional calls waiting for the owner** (`OWNER-QUEUE.md` in the review folder)
- [ ] Rung 17: `after(…, then:)` stays out and the compiler explains M2 at the line (B,
  taken provisionally).
- [x] A keyword-named parameter gets a separate inner name (`for length: time`; D62).
  Built: defects-c `ad4aa0d` (batch C), P0225 for a keyword label with no name;
  PROVISIONAL in decisions.md, owner to confirm.
- [x] In `wait x ?? y` and `try x ?? y`, `??` applies to what the wait gives (D63).
  Built: defects-c `ad4aa0d` (batch C); PROVISIONAL in decisions.md, owner to confirm.
- [x] A removed quest is retired, not removed (D19); claims read both the player's and the
  party's book (D60a). Built: defects-c `1d09dea` (batch C); PROVISIONAL in decisions.md,
  owner to confirm.
- [ ] The formatter's rules R1 (three labels go one per line) and R2 (align `else =>`).
- [ ] The string functions' names (`stdlib/strings`, FL C02).

## 2. Every published engine call is reachable from Patina or left out on purpose

The engine's published surface is `host.json` (`crates/manifold-wasm-abi/wit/host.json` at
the `engine` link, contract 0.2.0): at the slice `c9414b931f`, 14 kinds with 147 members
(`Events.handled_parts` came with D06) and 55 events, and 3 client resources. Every one
is now in exactly one place ([host-api.md](host-api.md), "Every host name, reached or
not"), and `crates/patina-db/tests/host_reach.rs` fails on one that isn't, so a new engine
call can't go unnoticed (reach-1, batch G):

- **bound**: the prelude names it;
- **reached by the compiled code**: the backend calls or hears it for a construct a
  script writes (`emit` raises with `Entity.raise`; a run's frame is
  `Diagnostics.enter`), though no prelude item names it;
- **waits**: decided, or needed by the base library, and not built: the item that
  builds it is named;
- **left out**: on purpose, with why.

Counted by the test at reach-1's head:

| Kind | Members | Bound | Reached | Waits | Left out | Events | Bound | Reached | Waits | Left out |
|---|---|---|---|---|---|---|---|---|---|---|
| Amount | 13 | 0 | 12 | 0 | 1 | 0 | | | | |
| Block | 10 | 0 | 7 | 0 | 3 | 10 | 5 | 4 | 0 | 1 |
| Brain | 14 | 6 | 6 | 0 | 2 | 0 | | | | |
| Client | 6 | 1 | 1 | 4 | 0 | 0 | | | | |
| Data | 3 | 0 | 2 | 0 | 1 | 0 | | | | |
| Diagnostics | 5 | 0 | 5 | 0 | 0 | 0 | | | | |
| Entity | 35 | 9 | 19 | 0 | 7 | 27 | 9 | 5 | 8 | 5 |
| Events | 4 | 0 | 3 | 0 | 1 | 0 | | | | |
| Inventory | 4 | 1 | 3 | 0 | 0 | 0 | | | | |
| Player | 7 | 3 | 2 | 1 | 1 | 0 | | | | |
| Reaction | 8 | 2 | 2 | 2 | 2 | 0 | | | | |
| Screen | 6 | 0 | 0 | 6 | 0 | 2 | 0 | 1 | 1 | 0 |
| Team | 5 | 0 | 1 | 4 | 0 | 4 | 2 | 0 | 0 | 2 |
| World | 27 | 1 | 15 | 7 | 4 | 12 | 5 | 0 | 4 | 3 |
| **Total** | **147** | **23** | **78** | **24** | **22** | **55** | **21** | **10** | **13** | **11** |

The resources: `frame_clock`, `local_player` and `camera_view` are all read by client
code. So 101 of 147 members (69%) and 31 of 55 events (56%) are reached, and the 37 names
that wait are the criterion's remaining work: Screen and Client members (C5, P6: the
items-and-screens batch), Team changes and `player.teams` (M6: engine asks reach-1 E1,
E2), worlds opened at runtime (O8), `Reaction.has_tag`/`set_tag` (P3, no decided
spelling), the base library's `Health` (`damaged`, `healed`, `died`, `hit_region`), item
behaviour (`equipped`, `unequipped`: O6), a creature's `on catch_up` (`lod_changed`: H7)
and screens' `closed`.

**Keeping it true**
- [x] A written left-out list: each member and event not reached, with why.
  [host-api.md](host-api.md), "Not reached" (reach-1 `1f40061`).
- [x] A test that reads `host.json` and fails on a member or event neither bound nor on
  the list, so a new engine call can't go unnoticed. `host_reach.rs` (reach-1 `1f40061`);
  it also fails on a listed name `host.json` lacks and on a "reached" row the backend's
  source no longer bears out.
- [x] Every prelude target checked against `host.json`: `Part.turn` and `World.tell`
  name what the backend makes (`guest:part.turn`, `guest:world.tell`; reach-1 `8cebf03`),
  and the test holds every other target. The block system's event bits come from
  `host.json` now, not constants (`1f40061`).
- [x] `Entity.spawned` was resolved and never used: dropped, no decision hears it
  (reach-1 `8cebf03`).

**Left out on purpose** (a written reason exists)
- [x] `Entity.all`, `count`, `nearby`: finding is one `entity.offering` question
  (dec:1459-1461); `calling.rs:7`'s comment naming `query-in` is out of date.
- [x] `Entity.spawn`: `SpawnAs` with reserved ids instead (host-api.md).
- [x] `Events.log`: `print` goes to `Diagnostics.log`.
- [x] `Reaction.cooldown_ready`, `start_cooldown`: the `_of` forms instead (s7 §1).
- [x] Reach-1's: `Amount.read`, `Block.pause_timer`, `resume_timer`, `sim_clock`,
  `Data.entry`, `Entity.motion`, `play_effect`, `stop_effect`, `Player.allied`,
  `World.downtime`, `seed`, `set_time_of_day`, `surface_at`; events `Block.timer`,
  `Entity.ability_started`, `ability_ended`, `block_hit`, `despawned`, `spawned`,
  `Team.created`, `disbanded`, `World.player_changed_realm`, `edit_refused`, `overflow`
  (each reason in host-api.md; most PROVISIONAL).

**Decided, not built** (criterion 1 holds the item)
- [ ] `Screen`: all 6 members (`open`, `open_for`, `open_local`, `close`, `close_local`,
  `is_open`) and `Screen.closed` / `Entity.screen_closed` (C5, P6).
- [ ] `Client.add_shake`, `play_fx`, `request`, `stop_cue` (P6; lim:316, 345).
- [x] `Brain.activity`, `target`, `keep_awake` (H6, H7). creatures-1 `c025b22`.
  `host.json` has no member for the decided `brain.style`: that one is the engine's to
  add first (ask E1).
- [ ] `World.open`, `reopen`, `close`, `of_kind`, `info`, `send_entity`, `send_player`
  and the events `opened`, `closing`, `closed`, `player_changed_space` (O8:
  `realm.open_world`, `experience.worlds`). `can_edit` and `break_block` (B6) are reached
  (blocks-1 `0c9319b`) and `dawn`/`dusk` handled (lang-core-3).
- [x] `Block.placed`, `broken`, `neighbour_changed` (B3). blocks-1 `70c1b1b` (batch F).
- [ ] `Entity.settings_changed`, `equipped`, `unequipped` (dec:66-71; O6).
  `settings_changed` is handled (lang-core-3, batch E); `equipped` and `unequipped` wait
  for item behaviour (O6).
- [ ] `Team.create`, `join`, `leave`, `disband` and `player.teams(Party)` (M6,
  dec:384-394): engine asks reach-1 E1 (a run reads its own team changes back) and E2 (a
  player's teams of one kind).
- [ ] `Reaction.has_tag`, `set_tag`: predicted code may change tags on its own body (P3,
  dec:1261-1262), but no decision spells setting one.

**Bound or listed by reach-1** (were "no source either way")
- [x] `Entity.damage`, `heal`, `apply_effect`: `entity.damage(amount, kind:, by:)`,
  `entity.heal(amount, by:)`, `entity.apply_effect(effect, for:, by:)`, the engine's
  pipeline the base library's `Health` and `Effects` are written on (PROVISIONAL; reach-1
  `818c6b2`). Their events (`damaged`, `healed`, `died`, `hit_region`) wait for the base
  library's `Health` (T7: `on health.died`).
- [x] `Entity.emit`: reached, `emit` of a `sync` event (C9).
- [x] The resource `camera_view`: `camera.position`, `forward`, `up`, `fov` in client code
  (P6; PROVISIONAL; reach-1 `6f7d7a1`).
- [x] Brain: `hold_look`, `pause_path` left out, `raise_event` reached (creatures-1).
- [x] Everything else listed in host-api.md, reached or left out (reach-1 `1f40061`).

## 3. The base library is written in Patina, with no stand-ins

Decided: reusable behaviour lives in base library components written in Patina
(dec:118-119), and the stand-ins go when the base library comes (dec:344-358). Today no
base pack has a Patina file: the engine's slice has no `game/base` (the base library moved
to the owner's `manifold-base` repository, which is not on this laptop: FL B01-B05 are
unverified), and the root checkout's 14 base packs are data only. The ladder builds 7 of
its 12 example folders on stand-ins ([ladder.md](ladder.md), "stand-ins").

**Behaviour to write in Patina**
- [ ] `Cooldown` (`per`, `group`, `ready_for`, `start_for`; dec:1734-1736). Stand-in:
  `tests/mods/patina-frost/scripts/cooldown.pta` (copies in `patina-grapple` and
  `patina-nova`).
- [ ] `Effects` (dec:352-358). Stand-in: `tests/mods/patina-frost/scripts/effects.pta`.
- [ ] `Coins` and `CoinPurse` on conserved amounts (A9, O7). Stand-ins:
  `patina-coin/scripts/coin_purse.pta`, `patina-towers/scripts/coin_purse.pta`,
  `patina-quests-gold/scripts/gold.pta`.
- [ ] `Scoreboard` and `Sides` (dec:344-351). Stand-in: `patina-koth/scripts/scoreboard.pta`.
- [ ] Team kinds `Party`, `Guild` and `Side` (M6, dec:373-378). Stand-ins:
  `patina-quests/scripts/party.pta`; `MatchSide`, `Side` and `Zone.only_team` in the
  prelude (prelude:285-380). FL B03, C31 (king of the hill on the engine's real teams).
- [ ] Motions `Pull`, `Tether`, `Dash`, `Leap`, `Launch` with their shortcuts (P4,
  dec:1105-1108). Stand-in: `patina-grapple/scripts/pull.pta`.
- [ ] `Health`, `Button` and mail. Stand-ins: `patina-towers/scripts/health.pta`,
  `patina-towers/scripts/button.pta`, `patina-auction/scripts/mail.pta`.
- [ ] The happenings stream, `realm.happened` and `realm.report` (Q3, dec:1554-1559).
  Stand-in: `patina-quests/scripts/happenings.pta`. FL B02.
- [ ] The questbook (O8, Q1): `examples/scripts/11-questbook` moved into the base library.
- [ ] `Freezable` and the base vocabulary of traits (X2). Today
  `tests/mods/base-standins/scripts/freezable.pta` and the example's `base__freezable.pta`.
- [ ] `Hinge` and `Zone` (dec:118).

**Data the examples borrow** (FL B01, B03-B05; unverified)
- [ ] The magpie's `patina-magpie:` stand-ins for `base:follow`, `base:flee`, an LOD and an
  awareness profile, `Carrier` and four item kinds (B01).
- [ ] Message styles `base:title`, `subtitle`, `hint` (dec:459-461; B03).
- [ ] A placeable `base:logic/path` (B04); `base:hand_r` on the humanoid model (B05).

**What the language must give first:** lists of players and teams (dec:344; FL C01),
maps with team and entity keys (FL C03), screens from scripts (criterion 1).

## 4. The speed targets are measured and met

The targets ([performance-goals.md](performance-goals.md)): about 2-5× native on compute,
5-20× faster than Lua, Python or GDScript, and sub-second hot reload. That page still
says "no compiler exists yet": every speed figure on it is a projection.

- [x] A compute benchmark suite (tight loops, maths, a list walk) in Patina, Rust native
  and Rust-to-wasm: `bench/` (ints, floats, structs, strings, maps, a gameplay kernel;
  CPython, Lua 5.4 and LuaJIT too), `bench/run.sh`. perf-speed `fb9de2e` (batch A).
- [x] Measured against native: goal about 2-5× slower. Measured ([performance.md](performance.md),
  after the compiler's first optimisations): ints 2.58×, floats 2.53×, structs 2.47×, maps
  1.77×, strings 1.19× (structs 6.0× and maps 41× before). perf-opt-1 `dcd399e` (batch B).
- [x] Measured against a Rust wasm mod: goal about 2-4× on tight loops, 1-1.5× on gameplay
  code. Measured: ints 1.57×, structs 1.01×, maps 1.20×, floats 0.98×, strings 0.44× (maps
  28× before); gameplay 0.68× (Patina faster). perf-opt-1 `dcd399e` (batch B).
- [ ] Measured against Lua, Luau, Python and GDScript: goal 5-20× faster. Measured against
  CPython (ints 25×, floats 17×, structs 74×, maps 7.1×; strings 4.0× misses) and Lua 5.4
  (ints 6.8×, strings 6.3×, structs 93×; floats 3.4× and maps 0.77× miss); Luau and
  GDScript not measured.
- [x] Sub-second hot reload on native, measured on the examples: a save reaches live code
  in 92-594 ms headless and 0.46-0.7 s in the game, the watch polling twice a second; a
  build takes 22-50 ms (s3:233, s4:320, s5:302-303, s6:311, s7:350-351, s8:340).
- [ ] Hot reload as a gate: a pinned test on the largest example, native and browser.
  The browser reload works (rung 15's E4) and is untimed (s15 §4, §7).
- [ ] The two compile tiers: Winch while editing, Cranelift at publish (performance-goals.md,
  "Iteration"). The engine has no Winch configuration.
- [ ] A run's wall time read at all: the cost ledger's `measured_us` is never set, so costs
  are fuel only (FL D42, T04).
- [ ] The known cost items fixed or accepted: maps decoded whole and searched in order
  (FL C04; a map of more than 8 entries keeps an index since perf-opt-1 `dcd399e`), item settings decoded on every read (C05), quest chapters decoded on every run
  (C06), client runs reading every part (C07), the byte and fuel polish list (C08), and the
  engine's 16 cost items.
- [ ] Cross-mod calls: 1.1 µs native and 2.35 µs Patina to Patina are measured
  (`docs/slice-8-costs.md`); the browser's 0.5-2 µs is a projection.
- [ ] performance-goals.md rewritten with the measured numbers.

## 5. The minimum tools exist

Today a creator has `patina check`, `build`, `watch` (errors at save, the world keeping
the last good build) and `publish` (`crates/patina/src/main.rs:111-137`). The checker
already attaches fixes to its errors (`patina-sema/src/diag.rs:15-43`).

- [x] Errors as you type: the language server's diagnostics (`patina lsp`, the front end
  per edit and `patina check`'s full build once edits stop). tools-lsp `fd67c79`
  (batch A).
- [x] Hover with types and docs, and each name's mod and version (X1, dec:44). tools-lsp
  `fd67c79`; lang-core-1's syntax (nested cases, ranges, `..T`) in batch A.
- [x] Completion and signature help in scripts (Q2, dec:1551-1552): members by the
  receiver's type, cases, asset keys by kind, events after `on`, names; the string
  operations too (batch B). tools-lsp-2 `e522f16`; lists' and maps' operations, and a
  gizmo's names as rung 18 checks them (batch D); a block's events by their short names,
  a block read `as:` a type, `world.block_at`'s two forms, the brain's members and events
  through its need, and host calls' defaults (batch F).
- [ ] Completion in data files (Q2, dec:1551-1552): it needs an error-tolerant read of a
  file being typed. Hover and definition in data and screen files are built (tools-lsp-2
  `e522f16`).
- [x] Quick fixes as code actions (milestone 1), covering the decided ones: missing match
  arms (dec:239), a bare value into `return` (dec:242-243), wrap in `server { }`
  (dec:1200-1201), add `sync` to a bound var (dec:408), add a block property (dec:818-819),
  move a chance into the timer's header (dec:860-861), insert the hand-over of a unique
  value (dec:661-662). Code actions built (tools-lsp `fd67c79`, batch A): each fix the
  checker attaches is one. The last two, the missing arms (O1, P0712) and `sync` (C5,
  P0603), in milestone 2 (tools-lsp-2 `e522f16`).
- [ ] Interpolations as nodes of the syntax tree, for hover and rename inside text (FL C33).
- [x] The formatter: `patina fmt [--check]` and `patina_syntax::format::format`,
  `tools/fmt` `02973f7` (3.3 ms per 1,000 lines, idempotent over 155 files), with
  lang-core-1's syntax, in batch A. The owner's review of rules R1 and R2 is pending.
- [ ] The studio connection. Built: the development session (`patina watch --dev-mod`,
  live reload on native and browser clients), `/scripts problems`, `/scripts hold`,
  `step`, `resume` and `break on` (engine `manifold-engine/src/script_hold.rs`), and
  brushes through Enki (rung 16, batch C). Not built: the studio itself (the owner's
  Manifold Studio session; FL K06), the inspector's list control (K01) and placed-thing
  picker (K02), renames that follow into screens and brain files (T03), costs per handler,
  hook, timer and stroke (dec:1756-1757), and the problems view's filter (K05).
- [ ] The build checks a mod's `[permissions] uses` against the calls it makes (FL C09):
  today a forgotten permission fails in the game.

## 6. Outside creators have built real things without compiler changes

Nobody outside the project has written Patina: all 18 test mods and 28 example scripts are
in-house. The criterion is met when outside creators ship real mods and a release cycle
passes with none of them needing a compiler change; the owner sets how many creators and
how long.

- [ ] The name cleared, or a new one chosen (README: a working name, not cleared as a
  trademark; keep the repository private).
- [ ] The engine work landed: `claude/patina-slice` into `next` (FL O01, needs
  `layer-approved`) and Enki's `claude/enki-patina` (O04).
- [ ] The rungs played in the game: none of rungs 8 to 16 has been launched (FL O02).
- [ ] The top defects fixed before strangers meet them: the final list's ten to do first
  (D01-D15, D27, D36, D38, D40, D42, D67, D68), several in progress tonight.
- [ ] A toolchain a creator can install: a released `patina` binary, and publishing without
  cargo, Node, jco and Chromium on the creator's machine (FL T02).
- [ ] A creator's guide on the public modding docs (`docs.manifold.quest`). The engine's
  `docs/publication.toml` publishes no Patina page.
- [ ] Criteria 3, 5 and 7 met, so a creator meets the language through its tools, its
  library and its reference.
- [ ] A log of every compiler change outside creators asked for, so the release cycle with
  none can be shown.

## 7. The language is written down as a reference, with a promise about change

What exists is a design record, not a reference: [decisions.md](decisions.md) (1,770
lines, by topic, with history), [grammar.md](grammar.md) (a draft), [limits.md](limits.md),
[host-api.md](host-api.md), [compiler-architecture.md](compiler-architecture.md) and 15
slice reports.

- [ ] A language reference: every construct, type and rule as it is, without history,
  each with an example that compiles.
- [ ] grammar.md complete: it stops at rung 7 (no traits as values, lists, closures,
  ranges or timers; FL C38).
- [ ] limits.md current: its header still says rung 12 and the engine at `97dc000041`
  (FL C39).
- [ ] Every error code (P0xxx) explained in one place, with its fix.
- [ ] The language notes still owed (FL C40).
- [ ] The README's status current: it says "sixth slice running".
- [ ] A promise about change: what a new compiler may and may not break (source, built
  mods, saves, paused calls), how long a deprecation lasts, and how mods built by an older
  compiler keep loading. Today only parts exist: wait ids and layouts survive a newer
  compiler (dec:509-524), saved state follows O5 (dec:1632-1650), and a mod's own interface
  versioning is decided and unbuilt (X6).
- [ ] The provisional calls of criterion 1 confirmed and marked final in decisions.md.
