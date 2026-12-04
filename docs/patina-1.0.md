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
built but left unticked. Batch G (`batch/2026-11-20g`: I4c's event waits, the draft-nested
tests and the language reference, against engine bulk-10 `07b8001e8b`) did the same.
The owner then accepted every provisional language call as final (2026-11-20,
`docs/provisional-final`). Batch H (`batch/2026-11-20h`: the reference's fixes,
creatures-1b, reach-1, items-screens-1 and base-lib-1's compiler side, against the slice
`03da7ea01d` and the base library's `patina/base-lib-1`) ticked what it built, recounted
criterion 2 from reach-1's test, and marked its own calls PROVISIONAL again in
decisions.md for the owner. Batch I (`batch/2026-11-20i`: base-lib-2's compiler side and
base's code packs end to end, against the engine's bulk-11 `654aa0764a`, which keys a code
module's components in its namespace (E7), and base `31c15ad`) did the same. Batch J
(`batch/2026-11-20j`: lang-core-4, blocks-1b and criterion-5, against bulk-12) did the
same; the sketchbook IDs' count is lang-core-4's, not recounted for blocks-1b.
`docs/criterion-7` (from `d0f4149`, against the slice `cf51a64ea5`, found by reading
the engine) wrote the three language notes still owed, rewrote performance-goals.md
with the measured numbers, closed block screens from the code, and ticked the wall time
the slice already records. Batch K (`batch/2026-11-20k`: generics per type, world-fill and
base-lib-3, against bulk-14 `cf51a64ea5` and base `c9614c4`) and batch L
(`batch/2026-11-21l`: criterion 7's docs, crossmod-1, blocks-e6 and client-team, against
bulk-14 and base `7141be0`, which is `c9614c4` with base-items' component rebuilt for
crossmod-1's failing calls) did the same, and so did batch M (`batch/2026-11-21m`:
cost-items, criterion-4 and screens-text-1, against bulk-16 `e4bd64faca` and base
`09117a2`, its four code packs rebuilt for bulk-16's declarations), and so did batch N
(`batch/2026-11-21n`: crossmod-unignore and host-kinds-wide, against the same). Batch O
(`batch/2026-11-21o`: compiler-depth and the owner's decide-or-cut decisions, against
bulk-17 `9d6c963cf2`) and batch P (`batch/2026-11-21p`: the formatter's R1 and R2,
versioning-1, base-lib-4's compiler halves and `internal fn`'s compiler half, against
bulk-17 and base `86bd28b`) did the same; batch P recorded base-lib-4's calls in
decisions.md and recounted criterion 2 from `host_reach`. Batch Q2 (`batch/2026-11-21q2`:
trait values decoded once a revision, tags and cues, and `internal fn`'s engine half proven,
against bulk-18 `7a5f8818d7` and base `6086a82`, base-lib-4's packs rebuilt for bulk-18's
declarations) did the same; ladder-on-base waits for batch R. Batch R (`batch/2026-11-22r`:
ladder-on-base with rung-18's follow-ups, against `next`'s slice `30485c3c28` and base
`a2b617e`) did the same, and ticked the engine work landed (#583, #587). Batch S
(`batch/2026-11-22s`: items-1's item behaviour and versioning-2, against bulk-19
`7dd998da91` and base `a2b617e`) did the same. Batch T (`batch/2026-11-22t`: D80's Patina
e2e, the gates' median of three windows, data-text-keys' compiler half and the creator
toolchain built locally, against the same) did the same.

**Sources.** `dec:N` is a line of [decisions.md](decisions.md), `lim:N` of
[limits.md](limits.md), `sN §x` a section of `docs/slice-N-report.md`, `prelude:N` a line
of `crates/patina-manifold/prelude/manifold.pta`. `FL` ids (`C01`, `D09`, `B03`…) are items
of the triaged final list, kept outside this repository at
`~/Documents/manifold/.scratch/patina-review-2026-11-11/specs/FINAL-LIST.md` (215 items,
checked at `ef80ac4` and rung 15's `8667bd6`).

## Where it stands

| # | Criterion | State | Measured | Next step |
|---|---|---|---|---|
| 1 | Every decision built or cut | open | **measured since 2026-12-04 by [decision-proofs.md](decision-proofs.md)**, each entry's proof checked by a test: of 646 entries 298 wholly proved, 20 with a part not built, 8 no code, 320 with a part untested (41 with no proof at all); gaps and overtaken entries in [verification-2026-12-04.md](verification-2026-12-04.md). The counts below are the earlier hand count: 357 decided entries; 11 of the 91 sketchbook IDs (12%) have a part not built (re-audited 2026-12-01, 16; catch-ups built B5 and H7, reach O8, block-cells and broken-record B3, cooldown-per-item O6, 2026-12-04; 37 before); no entry still open (the four decide-or-cut items decided by the owner, 2026-11-21, base's trait functions 2026-11-22); the built rules' calls accepted by the owner, who flags exceptions (2026-11-20) | the rest by section |
| 2 | Every engine call reachable or left out on purpose | open | every name of `host.json` accounted for and held by a test (reach-1); 171 of 197 members reached (87%), 26 left out, none waiting; 50 of 62 events reached (81%), 12 left out, none waiting (hits-spawns, 2026-12-04: `hit_region` bound as `on vitals.hit(region:, by:, killed:)`, the owner's decision 6; catch-ups, 2026-12-04: `lod_changed` left out, a creature's wake heard as `Entity.catch_up`); 8 of 8 resources read (recounted 2026-12-04 by cooldown-per-item: `Reaction.item_cooldown_ready_of` and `start_item_cooldown_of`, bound as `Entity.item_cooldown_ready` and `start_item_cooldown` for base's `Cooldown`; recounted 2026-12-04 by hits-spawns, `lang/hits-spawns` on the engine's `reach/hit-region`; recounted 2026-12-04 by client-screen-open: the engine's `Screen.is_open_local`, client code's `me.has_screen_open`; recounted 2026-12-04 by reach, `lang/reach` on the engine's `reach/patina-waiting`: `Entity.remove_effect`, `stat` and `call_each`, client code's `crosshair` on the `cursor_target` view, O8's worlds on the engine's new `space-of`, and TIER-2 D6's `spawn(…, with:)` on its new `spawn-with`; recounted 2026-11-25 after tier 1 bound `me.would_use` and the input device view; recounted 2026-11-24 after the engine's `0d694b25df` put input contexts, the camera, a client ray, a player's teleport and two views on the list, and tier 1 bound input contexts, rumble, the camera's controls, the client ray and moving a player; batch V, item 657: the engine's `zone_entered` and `zone_left`; items-1: item state, `Item.call_on`, `Client.held_items`, `equipped`/`unequipped`, on bulk-19; tags-and-cues: `Reaction.has_tag`, `set_tag` and `Client.stop_cue`; base-lib-4: E16's `crafted`, `block_placed` and `block_broken`, E14's `Team.create`; crossmod engine-backed: `Mods.loaded`, `Entity.offering_on`, `raise_trait` and `trait_event`; batch M, bulk-16; batch L, bulk-14: world-fill reaches `World.fill`, `apply_effect(…, for:)` `Entity.apply_effect_for`; client-team binds `entity.input`, client code's action states, the team changes and `player.teams(Kind)`) | no name waits (hits-spawns, 2026-12-04: the last, a hit's region, is bound) |
| 3 | The base library in Patina, no stand-ins | open | Patina code in four base packs on the local base branch (`09117a2`): `CoinPurse`, `Coins` and `Mail` (base-items), `Freezable`, `Hinge`, `Button`, `Cooldown` (a group per call), `Burnable` and `Powered` (final at 0.3.0, the owner's item 683; base-logic), `Health` and `Effects` (base-vitals), `Scoreboard`, `Party`, `Guild` and `Side` (base-teams); each behaviour used by a game in an e2e (batches I, K; `Burnable`, `Powered`, `Launch` and `Leap` since base-lib-5; `Glide`, and base's `Dash` started by a game itself (K1c), since motions); no example folder builds on a stand-in (03 and 11 build on base's code since ladder-on-base 2; 04, 05, 08, 09, 10 and 12 since ladder-on-base) | none listed: `per: .item` built by cooldown-per-item (O6, the owner's decisions of 2026-12-04: the item's own time, kept by the engine, running wherever the item is; base-logic 0.4.0, `base_cooldown_item`) |
| 4 | Speed targets measured and met | partly | hot reload a release gate, native and browser (the largest examples live in 253–812 ms); compute measured ([performance.md](performance.md)) after the compiler's first optimisations: against a Rust wasm mod and against native all five kernels hold; against CPython four of five and Lua 5.4 three of five; a run's wall time in the cost ledger; the known cost items fixed or accepted; performance-goals.md on measured numbers; calls between mods measured in the browser | Luau and GDScript measured (the owner's installs); the compile tiers (the owner's call); calls between mods in the browser cost ten times native (15–19 µs) |
| 5 | The minimum tools | in progress | the formatter and the language server's milestones 1 and 2 (diagnostics, fixes, hover, definition, formatting; completion and signature help in scripts, definitions into the prelude and dependencies, hover and definition in data and screen files) built; lists' and maps' operations in hover and completion (batch D); block events, a block read `as:` a type, the brain's members and events, and host calls' defaults (batch F); screens, client code's looks, requests, damage and a brain's style held by tests (batch H); completion in data files (criterion-5); maps written out, unique structs, ticks and `Loot.roll` (batch J); an `Area`, a fill's failure cases in its `match` and a mod's own parameter defaults in hover, signature help and completion (batch K); a body's input, client code's presses and a team's changes (client-team) and `if mod`'s dependencies (batch L); a block's screen opened `on: block`, hovered as `open_screen` (batch M) | the studio connection |
| 6 | Outside creators built real things | open | 0 outside creators; the name is not cleared and the repository is private | the owner's: name, landing, a first creator |
| 7 | A written reference and a promise about change | in progress | the reference ([reference/](reference/README.md)): ten pages and the error catalogue (370 codes), every example compiled by the suite; grammar.md complete; limits.md current; a change policy drafted for the owner (batch G); the language notes all written (late wakes, a cancelled out-of-fuel call, a divergence's effect order) | the owner adopts or changes the change policy |

The checklist below holds 155 items: 146 done, 9 not (none under criterion 1; recounted 2026-12-01).

The ladder after batch F ([ladder.md](ladder.md)): 27 of 27 example scripts compile, and
36 of 36 mistakes give their designed first error. The gizmo's `hinge_gizmo.pta` compiles
to the editor's kernel (rung 18), which no host calls yet. `nowait.pta` is a comparison
now (rung 17: `03-minigame/compare/`, on rung 1 alone), the option M2 rejected.

## 1. Every decision in decisions.md is built or explicitly cut

[decisions.md](decisions.md) holds 357 decided entries and none still open (the owner decided the four decide-or-cut items on 2026-11-21, and base's `Burnable`, `Freezable` and `Powered` functions on 2026-11-22). The items below
are what is decided and not built yet. Each needs building, or cutting with a recorded
decision. Studio and editor promises are under criterion 5; base library content is under
criterion 3.

The sketchbook IDs with a part below not built (37 of 91; batch A finished A4, C12 and
T4, lang-core-4 A6, versioning-1 Q7, versioning-2 O5): A5 A8 B2 B3 B4 B5 B6 B7 C5 C9 C11 E1-E7 H3 H6 H7 M3 O4 O6 O8 P1 P5 P6 Q2 T3
T5 T6 X2 X3 X4 X5 X6. Counted by
reading this list against the IDs; entries without an ID (those "decided under the owner's
delegation") aren't in the 91.

**Re-audited 2026-12-01** (the overnight run, branch `night/all`; each ID read against the
code and tests on `main` `9defadd6`, evidence in `~/patina-logs/overnight-2026-12-01/audit-*.md`
on the laptop). Fifteen of the 37 were already built and the list was stale: B2 C9 E1 E2 E4
E6 H6 M3 P6 Q2 T5 T6 X2 X3 X5. The night built B4 (the chance's hint and fix, P0518), B7
(`let drops = Loot.roll(…)`), T3 (`==` on lists, and on structs, dec:1001), X6
(`deprecated` on a struct field and a trait function), and pinned H3 and P1 with tests.
It built parts of B6 (an `Area`/`BlockPos` in a var, `==`, `contains`/`cells`/`bounds`,
`BlockPos(x:, y:, z:)`, which awaits the owner's TIER-2 A1), C5 (the `sync(owner)` warning,
P0626), P5 (`Hit.normal`, `Hit.block`, `shape: .sphere(r)`) and O8 (`realm.Comp`; the
rest at reach, 2026-12-04). Still
with a part not built: A5 A8 B6 C5 C11 E3 E5 E7 P5, 9 (cooldown-per-item built O6's last, `per: .item`, 2026-12-04; catch-ups built B5's and
H7's last parts, 2026-12-04; `lang/traits` closed O4, P0820's refusal being the owner's
decision of 2026-12-04, and built X4's last part, (b); block-cells built B3's items and coins
held by a block, and broken-record its last part, a held map's entries in `on broken`,
2026-12-04); what each lacks,
and whether it is the engine's, the Studio's or the owner's, is in the audits.
**2026-12-04** (`lang/text-areas`, on the owner's decisions 8 and 9 of that day): A8 and
C11 are built (a time of day in text `HH:MM` for every reader, a quantity as its number
for the reader and its unit, a bool never in text), and so is B6's zone's `area`; B6
keeps only a selection's and a stroke's area, which wait for the Studio (the owner's).
**2026-12-04** (`lang/hits-spawns`): P5's last part is built: `Hit.region` names the
region of the rig a trace hit by its key (`@base:head`), and a hit is heard as `on
vitals.hit(region:, by:, killed:)` (the owner's decision 6); and a spawn gives several
components' first values, `with: [Bug(…), Glow(…)]` (the owner's decision 7, TIER-2 D6).
**2026-12-04** (`lang/compiler-fixes`): what of B6, C5 and X4 the compiler could build
without a decision is built or ticked here with its commits. B6 keeps only a zone's,
selection's or stroke's `area` (where it comes from is the owner's); X4 only (b), lists,
maps, things and trait values in events and trait calls (it widens dec:2381, P0210: the
owner's); C5 the engine's E2 and E3 and rename into brain files' `Script(…)` (T03).
The same branch fixed what the overnight run found and left: `patina publish` without
its ledger refuses a component of drafts past 1 (`carries_release`, Q9); a unique value
made and only read (`Loot.roll(@t).count`) is P0706 where it is made, not only the
engine's backstop; `docs/grammar.md` no longer lists `deprecated`, `unique`, `item`,
`if mod` and `pub var` as unparsed; and `camera.move_to`'s `yaw` and `pitch` may be left
out, keeping the camera's own (Circuit's gap). Commits: grammar `9c5cb9f5`, publish
`d4fc48e8`, P0706 `69c60e15`, camera `da713cb3`, rename `3eae6f4c`. The `dec:`
line numbers in this file are from before decisions.md grew; the audits cite current ones.

**Values and types**
- [x] Lists as values: kept in a `var`, across a `wait` or in a task; `queue[2]`;
  `sort_by`, `map`; lists written out or changed (T3, dec:702-731). FL C01. lang-core-2
  `dad0ea7`, `3902bd3`, `2322a51` (batch D); `==` on lists isn't built, and a `for` over
  a list of entities or things can't `wait` inside it.
- [x] Maps in full: keys of enums, teams and entities; any value type; `m[k, or: d]` and
  `+=` through a key; a map as a value (A5, dec:710-749). FL C03. Built in lang-core-2
  `aaf52bc`, `269bd1f` (batch D): keys of ints, strings, players, enum cases and teams,
  maps as values, holding maps and lists, `m[k, or: d]`, kept across a `wait`.
  lang-core-4 (I1): entity keys (a gone one drops out) and a map written out with
  entries. `==` on maps is refused (dec:810-811).
- [x] A synced map sent entry by entry (A5, dec:720-722). Engine E4; FL C04. lists-seams
  S8 (engine `patina/lists-seams`, for the stack): a replicated guest record with list
  fields (a synced map is a list of `{ key, value }` records) is sent as element changes,
  one a field and one a list item, when its revisions can travel alike; no compiler
  change.
  Built: lists-seams S8 (lang-core-2, engine `114b76f442`): the engine's
  `component_elements` tests and `a_replicated_record_with_lists_is_sent_as_elements`; every
  Patina e2e with a synced list or map, `lang_core_2`'s list vars among them.
  Verified in batch U: patina-lang `619fe8c` on bulk-20 `4456b2f4eb` (the engine in the queued PR #593): the suite, the e2e and the release gates green.
- [x] Ranges: `until`, `down_to`, `step`, a range as a value (`wave in 15..20`,
  `random(in: 1s..3s)`) (T4, dec:778-782). lang-core-1 `17ef43b` (batch A); a range
  lives in locals, `in`, `for` and `random(in:)`, with no written type (decided 2026-11-20).
- [x] Closures anywhere a function value fits, not only in a list call (dec:716-719,
  696-698). lang-core-1 `17ef43b` (batch A): with no function type decided, "anywhere"
  is a closure kept in a `let` and a component function named where one fits; a closure
  is no value to pass, return or keep (decided 2026-11-20).
- [x] `match`: `where` on an arm, patterns inside a case's values, literal patterns,
  `Entity with X` arms (dec:270, 261-263). lang-core-1 `22fbb4b`, and `none =>` over a
  `T?` `bb90280` (batch A).
- [x] Struct fields with defaults (A4, dec:604-605): they reach the engine as element
  defaults. lang-core-1 `faafc1d` (batch A); a default is a value written out.
- [x] `unique struct` and `destroy()` (A6, dec:613-619). lang-core-4 (I2): kept in
  flight and in a map's entry, not in a plain `var`; one holding a stack or coins isn't
  destroyed (P0727).
- [x] An amount as a struct's field, and more than one stack in a struct (A6, dec:671-673).
  lang-core-4 (I5): in flight and in a map's entry, each in a cell of its own
  (`sales/7/price`); not in a plain `var`.
- [x] `fn min(values: ..int)`: a parameter taking any number of values (C12, dec:152),
  and `min`/`max` of two or more. lang-core-1 `5bc37ee` (batch A); on the mod's own
  components' and structs' functions.
- [x] A mod's own generic functions, and a trait as a `var`'s, field's or list's type
  (dec:1350-1355). FL C17, C19. A thing in a `var` and a list of things are built
  (lang-core-2 `09b0812`, batch D). lang-core-4: a thing as a struct's field or a map's
  value (I3), and the mod's own functions taking a trait that structs offer, called
  with any struct offering it (I4), a copy per struct type (generics per type `a2ebeda`,
  batch K); which traits are things decided by the owner, 2026-11-20, accepting the
  provisional call.
- [x] `text` translated for each reader; `Item.name` and quest titles as `text` (C11,
  dec:230-231, 1726-1728). lim:220-221. screens-text-1 `fd34c31` (batch M): a text is the
  engine's message, a key (a hash of its words) and its arguments, translated and
  formatted on each reader's machine, with the catalog the build writes; floats and
  times in text; `Item.name` for the reader; an enum case's name translated. A quest's
  title and a text setting are `text` shown as written (next item).
- [x] A data file's text (a quest's title) and a text setting keyed for translation, which
  needs the data files' words in the link step (screens-text-1's follow-up).
  data-text-keys built the compiler's half: the catalog holds the data files' words (a
  dependent's chapter of a pack's kind is the dependent's), the schema's defaults and
  the archetypes' text, keys start with the mod id, and the reading code takes the
  engine's message behind its features `data_words` and `component_words`. The engine
  keys words in data as their writer's (data-text-keys E1, E2, engine `a76e8ec978`): in
  the e2e `data_text_keys` a game's chapter of base-quests' kind reads in English and
  French, and a data pack's chapter and patched quest title are shown as written.
  Verified in batch U: patina-lang `619fe8c` on bulk-20 `4456b2f4eb` (the engine in the queued PR #593): the suite, the e2e and the release gates green.
- [x] A `Moment` in text and as a setting (A8, dec:500-503). lang-core-3 (I9); since
  screens-text-1 its date and time are written on the reader's machine (the engine's
  `TimestampMs`); a setting is `Moment?`.
- [x] A quantity in text, and a bool never (C11; the owner's decision, 2026-12-04).
  text-areas: a distance, a speed, an acceleration or a rate reads as its number, written
  for the reader (`12,5` in French), then its unit as the language writes it (`m`,
  `m/s`, `m/s²`, `/s`), the message's own words, never converted; another unit is the
  mod's to write (`"{far / 1cm} cm"`). A bool stays P0328, whose help says the words are
  the mod's to choose. Held by `crates/patina-db/tests/text_per_reader.rs` and the e2e
  `text_forms`.
- [x] Optional component vars of any type, not only tasks and enums (dec:245-256).
  lang-core-1 `2ae3772` (batch A); `upgrade(old)` can't read an optional var's older
  copy yet.
- [x] `sync` events (C9, dec:423-424). lang-core-3 (I7): `sync` and `sync(owner)`; heard by
  client code that needs the component; plain values only.
- [x] Rates over units other than seconds (dec:191-195). lang-core-3 (I1); ticks refused.

**Time and waiting**
- [x] Time of day: `world.clock.now`, `on dawn` (A8, dec:193, 471-475). lang-core-3 (I6):
  `TimeOfDay` (`20:00`), `on dawn`/`on dusk` on the world's components. In text it reads
  `HH:MM`, 24-hour, the same for every reader (the owner's decision, 2026-12-04;
  text-areas: the compiled code writes it, no engine argument; e2e `text_forms`).
- [x] `on tick` (T5, dec:811, 811). lang-core-3 (I2): a timer of one tick.
- [x] A timer's code that waits (T5, dec:814-815). lang-core-3 (I3): a task its run starts;
  runs skip while it waits.
- [x] `wait first` with `at_most:`, event arms and several call arms (O4, dec:527-535).
  lang-core-3 (I4): `wait until …, at_most:`, several call arms, event waits and event
  arms (I4c, on engine E1 `task_event_waits`); another mod's events and a placed
  thing's are not waited for: P0820's refusal closes O4 for 1.0 (the owner's decision,
  2026-12-04).
- [x] `wait until` rechecked only when what it reads changes (T6, dec:521-524).
  lang-core-3 (I5): over its component's own vars and settings, on engine E2
  (`task_watch_same_tick`); any other read, or a race, checked each tick.
- [x] A call on another entity's function that waits (M3, dec:510-520). FL C13.
  m3-waiting-calls (editor-r16, `6d06384`): `m3_calls` and the e2e `m3_waiting_calls`
  (`a_call_on_another_entitys_waiting_function_makes_the_caller_wait`,
  `removing_the_component_a_waiting_call_runs_in_cancels_the_caller`); P0804 retired.
  Verified in batch U: patina-lang `619fe8c` on bulk-20 `4456b2f4eb` (the engine in the queued PR #593): the suite, the e2e and the release gates green.
- [x] Held calls on a just-spawned entity outside the function that spawned it
  (dec:391-396). s9 §11.
  m3-waiting-calls (editor-r16): the e2e `m3_waiting_calls`
  (`a_call_on_a_just_spawned_entity_in_another_function_is_held`,
  `a_read_of_a_just_spawned_entity_in_another_function_still_fails`).
  Verified in batch U: patina-lang `619fe8c` on bulk-20 `4456b2f4eb` (the engine in the queued PR #593): the suite, the e2e and the release gates green.
- [x] A paused call on a player's body survives a rejoin (dec:568-570). Decided by the
  owner 2026-11-15 (dec:818). The engine's half is bulk-19's (lane-5: the player record
  keeps the call; bulk-19 is in draft PR #591, not yet in `next`), and the Patina e2e
  `player_paused_calls` (editor-r16, `d4f87cb`, batch T) proves it: a rejoin, and a restart
  and a rejoin.

**Components, scopes and things kept**
- [x] Experience components, `experience.worlds(kind)`, `realm.open_world(…)` (O8,
  dec:120-131). experience-worlds: `experience.Ledger` on the experience's carrier,
  `realm.open_world(@kind)` and `experience.worlds(@kind)` give `WorldSpace` values (kept
  in any var), `crypt.Waves` reaches an open world's components; the engine's E1 adds the
  `world_kind` asset. `realm.Comp` built 2026-12-01 (`night/traces` `320458bd`). reach
  (2026-12-04, `lang/reach`, on the engine's `space-of`): `world`/`realm` are the world
  the code's entity is in, and `crypt.Waves?.f()` is nothing while that world isn't open
  (without the `?`, a closed world's component still fails the run). e2e `worlds` and
  `reach`.
- [x] `on settings_changed` (dec:68-73). lang-core-3 (I8): hands `why: SettingsChange`
  (decided 2026-11-20).
- [x] A component's `on catch_up` when its entity reloads (B5, dec:1341-1343).
  catchup-countdown: `Entity.catch_up` (host event 33, the engine's E-C1 to E-C5): an
  entity carrying a declared component is stamped when saved; when it comes back (a
  restart, a space opened, an offline load) its component hears the time away and its
  one timer's missed runs once, before its timers; P0459 and P0885 as for blocks.
  e2e `catch_up`.
  Verified in batch U: patina-lang `619fe8c` on bulk-20 `4456b2f4eb` (the engine in the queued PR #593): the suite, the e2e and the release gates green.
  catch-ups (2026-12-04): a player's body hears it when they join again, and an entity
  waking from dormancy (H7: a creature the AI put down) hears it with its time asleep
  (engine `sim/catch-ups-world-start` `08b4e27722`; decisions "The wake's catch-up is
  the reload's" and "A player rejoining is their body reloading"); e2e `catch_up`
  `a_sleeping_hive_catches_up_when_it_wakes` and
  `a_hive_on_a_players_body_catches_up_when_they_rejoin` (patina-lang `lang/catch-ups`
  `8cf8411f`). No compiler change: both arrive as `Entity.catch_up`.
- [x] A world component's `on start` once the world's ground is loaded (D5; Circuit's
  GAPS.md). catch-ups (2026-12-04): the engine holds a world carrier's first timer runs
  until the ground around the world's arrival point is resident, and loads it for them
  (engine `sim/catch-ups-world-start` `af136ba79a`, `world_start`); the start's spawn is
  never refused `ChunkNotLoaded`. e2e `catch_up` `a_world_starts_once_its_ground_is_loaded`
  and `a_world_nobody_entered_still_starts` (patina-lang `8cf8411f`).
- [x] A thing found through a trait kept in a `var`; a `sync` entity var (dec:1459-1465).
  FL C19. lang-core-2 `09b0812` and engine E1 (bulk-5 `a79940f1ae`), batch D: a player's
  machine reads a synced entity var as its own entity. Not built: "nothing loaded offers
  it" for another mod's offer (a call on such a thing fails at the call).

**Screens, input and client code**
- [x] Screens from scripts: `open_screen`, `close_screen`, `has_screen_open`,
  `on screen_closed` (C5, dec:441-451). s10 §11. The screen files' bindings are checked
  already (`patina-manifold/src/screens.rs`). items-screens-1 `6301c67` (batch H): a
  player's, a team's and the world's, `me.open_screen` in client code, the close heard on
  what the screen is about; a block's screen is decided (below).
- [x] A screen about a block opened from a script, `on:` the block (decided 2026-11-20;
  P0869 refuses it). The engine takes a block cell as a screen's subject
  (`ui/screens.wit` `screen-subject.block`, `screens_port.rs:42`): the compiler's half.
  screens-text-1 `272d8e0` (batch M): from the block's own code, the document's
  `Block(with:)` checked against the mod's block components, its `sync` component shown;
  the close doesn't reach the block yet (engine ask E3). block-items (lang/block-items,
  2026-12-04, engine `blocks/items-screens-fixes`): the screen opens in the run that first
  writes the record (E2), and the block hears its close, `on screen_closed` (E3).
- [x] A live countdown on a screen: a `Moment` var the screen shows as time left, redrawn
  from the client's clock (decided by screens-text-1; the engine's ask E4, then the
  screen check's half). In text, a `time` is a span for the reader (built).
  catchup-countdown: `Until("…")` (the engine's `TextArg::Until`, drawn every frame from
  the player's machine's clock, 0 once passed); the screen check takes it only on a
  `Moment` or `Moment?` (P0605). e2e `screens_text::a_screen_counts_down_on_the_players_clock`.
  Verified in batch U: patina-lang `619fe8c` on bulk-20 `4456b2f4eb` (the engine in the queued PR #593): the suite, the e2e and the release gates green.
- [x] Client code beyond drawing: `requests.send`, `me.open_screen`, Local actions,
  sounds, local effects, camera shake, HUD values, `draw.text`, colours and widths (P6,
  dec:1148-1155, 1185-1188). FL C22, lim:316-346. items-screens-1 `117214e`, `6301c67`
  (batch H): all but Local actions and HUD values. client-team: HUD values (a client
  var a HUD binds), Local actions (`on press` in client code, `me.input`), and
  `requests.send` end to end.
- [x] `entity.input.held(…)` and `entity.input.value(…)`, and a server `on release`'s
  `held` (P1, dec:1103-1109, 1248-1249). items-screens-1 `117214e` (batch H): a server
  release's `held`; client-team: `entity.input` (the engine's E3).
- [x] `world.trace(from:, to:)` (P5, dec:1145-1146). Only `Aim.trace` is bound
  (prelude:162). items-screens-1 `117214e` (batch H): `world.trace(from:, to:, hits:)`.
- [x] Item behaviour: `item Name { }`, per-stack vars, `on equipped`, `Carried`,
  predicted handlers on items (O6, dec:1735-1753). FL C24. items-1 (rung-16, batch S, on
  bulk-19's lane-8): items and their stacks' vars, item runs and tasks, predicted item
  handlers and their var writes (the owner's D2), cooldowns, plain presses, upgrades,
  traits on items (D3), client reads of held items (`me.Wand`); the items e2e. item-id
  (2026-12-04): `item.id` (`ItemId`). cooldown-per-item (2026-12-04): Cooldown's `per: .item` (below).
- [x] A shared value for the entity a predicted trace hit (dec:1259-1263). Decided and
  deferred: past 1.0, by the owner 2026-11-21; P0847 stays, nothing reserved.
- [x] A warning when a request's values don't decode (dec:470-474). Engine; FL D06 builds
  "report without failing" (in progress, defects-d). A string that isn't UTF-8 is refused
  with a warning the mod's own glue writes (N08, batch B `a48a41c`). items-screens-1
  `117214e` (batch H): the mod's glue says a dropped request in its script log.

**Blocks**
- [x] A block's states look different: per-state models, light and drops (B2,
  dec:854-863). Engine E14 (blocks-1 ask E6; no compiler work). The engine's bulk-12
  (blocks asks 2: E6.1 `0dd75f2a11`, E6.2 `de7d69d8ea`, E6.3 `aff25a6ee1`): block RON
  the compiler doesn't read (batch J). blocks-e6 `a73d89b` (batch L): the compiler checks
  each state's and part's `when` (P0625) and a state's loot table (P0615), the hover on a
  property lists them, and the crops' glowcap lights, changes looks and drops its state's
  loot through the engine (a script's own break with drops since bulk-15, its test run by
  screens-text-1 `044d30c`, batch M).
- [x] Block timers counted in ticks (`20t`); an interval felt when its setting changes
  (B4, dec:905-911). Engine E10 (blocks-1 asks E4, E5). blocks-1b `f67719b` (batch J):
  ticks in a block timer's interval; an interval that is a setting, or one times or over
  a number, followed; another use warned (P0446).
- [x] A failed block run undone alone and said once with a count (dec:912-916). blocks-1
  `70c1b1b` (batch F), on the engine's D06 `handled-parts`: each cell of a timer's or
  catch-up's record runs alone, and the feed says a repeat once with a count.
- [x] Reading another block's properties (B6, dec:934-936). FL C23. blocks-1 `70c1b1b`
  (batch F): `world.block_at(p, as: @kind)`, typed by the kind's definition, the mod's own
  or a dependency's (decided 2026-11-20).
- [x] `world.can_edit`, `world.break_block`, `wait world.fill` (B6, dec:945-951).
  blocks-1 `0c9319b` (batch F): `world.can_edit` and `world.break_block`. world-fill
  `9174185` (batch K): `wait world.fill(area, with: @kind)` over an `Area`, giving the
  count and failing `FillError` (the owner's decisions of 2026-11-20), on bulk-12's E1.
  The rest, built 2026-12-01 (night-areas) and checked against the code 2026-12-04
  (compiler-fixes): an `Area?` and a `BlockPos?` kept in a var, saved and synced
  (`614c9c61`); `==` on two areas, by their cells, and on two places (`47e280f8`);
  `contains`, `cells` and `bounds` (`d71f9018`); any code, an entity's included, making a
  `BlockPos` from its numbers, `BlockPos(x:, y:, z:)` (`4ad1052e`; the spelling TIER-2 A1
  proposed, confirmed when the owner approved A1 to A7 on 2026-12-02). TIER-2 A1
  (`08935e2c`: `world.count`/`world.find` in an area, `place.block`, `cell.centre`) and
  A6 (`4945faea`: sphere and column areas, undoable fills) widen it. e2e `areas`,
  `area_reads`, `area_edits`. A zone's `area` (the owner's decision, 2026-12-04: from its
  data file) built at text-areas: `zone.area`, the cells the trigger volume its archetype
  declares holds where it stands (the engine's `entity.zone-of`), an `Area?` box;
  `crates/patina-db/tests/zone_area.rs` and the e2e `zone_area` (protected). Not built: a
  selection's or a stroke's `area` (they wait for the Studio, the owner's decision of
  2026-12-04), and an area sent in an event or another mod's call (X4 (b)).
- [x] `Loot.roll` and `world.drop` (B7, dec:972-979). blocks-1 `0c9319b` (batch F):
  `world.drop`. blocks-1b `f67719b` (batch J): `Loot.roll(@table)` as a `for` loop's list.
- [x] `needs` on a block, and `on placed`, `on broken`, `on neighbour changed` (B3,
  dec:883-889). FL C23. blocks-1 `70c1b1b` (batch F): the three events, by `by:` the
  player who did it (decided 2026-11-20). blocks-1b `f67719b` (batch J): `needs` on a
  block, kept on its cell (E3b). block-cells (`lang/block-cells`, engine
  `blocks/item-cells`, the owner's decision 10(a), 2026-12-04): items and coins held in
  one, coins vars and int-keyed maps of items or coins, are kept in the engine's item
  cells on the block (`manifold-item:cells`); a run reaches them as its own cell's, and
  the `on broken` of the block that stood there takes from what it held, which the engine
  drops once it has run (stacks on the ground, coins to lost-and-found). broken-record
  (`lang/broken-record`, engine `blocks/broken-record`, the owner's decision of
  2026-12-04): the engine keeps a broken block's records for its `on broken`
  (`world-edit.broken-component-at`), so a needed component reads there as it was when
  the block broke, a held map's entries with it. `blocks_1b.rs`, `blocks_backend.rs`
  (`on_broken_reads_the_record_the_block_kept_when_it_broke`), e2e `crops`
  (`a_broken_jar_gives_part_of_what_it_held_and_drops_the_rest`).

**Creatures**
- [x] `brain.style`, `brain.activity`, `brain.target`, `on brain.activity_changed` (H6,
  dec:1086-1090). creatures-1 `c025b22`: `brain.activity`, `brain.target`,
  `on brain.activity_changed` and `on brain.target_changed` (decided 2026-11-20). creatures-1b
  (item 7, engine E1): `brain.style`, a `BrainStyle?` read and set by key.
- [x] `brain.keep_awake` (H7, dec:1095-1096). creatures-1 `c025b22`: `host set`, set and
  never read (decided 2026-11-20).
- [x] Memories of a tick, a tag or a list of entities (H6). FL C26 (P0488), lim:458-459.
  creatures-1 `c025b22`: a tick (how long ago, a `time`; decided 2026-11-20) and a list of
  entities. creatures-1b (item 8, engine E2): a tag, by its key.
- [x] A score calling another entity's or a trait's read-only function (H3,
  dec:1032-1036). FL C16; engine E16. creatures-1b (item 9, engine E3): another entity's
  function that computes only, the mod's own by its body and another mod's by its
  surface. A trait's waits for C16 (which of its functions compute only).
  trait-remainders (perf-opt-1, C16, PROVISIONAL): a trait's function not marked `acts`
  computes only, for every offerer (P0491 where one breaks it), so a score may call it
  (`crossmod.rs`, `freeze.rs`, `internal_fn.rs`, `quests_*`).
  Verified in batch U: patina-lang `619fe8c` on bulk-20 `4456b2f4eb` (the engine in the queued PR #593): the suite, the e2e and the release gates green.
- [x] A reload runs a stopped brain task's old `defer`s (dec:1048-1052): the engine stops a
  task whose frames aren't at the new code's waits on the old code first (engine
  `cabf7f86c3`, defects-b), and each task hook declares its waits and a hook its
  component (D13, D15; batch C `de98448`).

**Mods working together**
- [x] Contract mods, `kind = "contract"` (X2, dec:1350-1354). crossmod-1: traits, enums
  and structs only (P0448), no component, its surface in the package (`interface.pta`),
  published as a mod without code on the engine's contract kind (E3); a dependent loads
  against it (e2e).
- [x] Traits: events heard through a trait from another mod; trait functions that
  `fail`; `entity.Freezable?` and `with Freezable` (X3, dec:1355-1361, 1484-1488). FL C15.
  trait-remainders (perf-opt-1): a block type's function that `fails` (P0439 retired;
  `blocks_backend`, e2e `block_fails::a_block_types_trait_function_that_fails_crosses_its_failure`),
  `with` a trait in an `if let` and a handler's parameter (e2e
  `crossmod::a_with_names_a_trait_where_a_component_would_go`); trait events across mods
  and `entity.Freezable?` since crossmod-1 and crossmod-unignore.
  Verified in batch U: patina-lang `619fe8c` on bulk-20 `4456b2f4eb` (the engine in the queued PR #593): the suite, the e2e and the release gates green.
- [x] Glue mods: `extend beltworks.Conveyor: Freezable { … }` (X3, dec:1362-1364). FL C15.
  crossmod-1: built (the offer is declared under the dependency's component type, its
  entry loads no frame, `self` reaches the component through the host); the e2e is
  `e2e/manifold/tests/crossmod.rs`. Clashing offers: engine ask E5.
  Clashing offers: trait-remainders (280) on the engine's E5 (bulk-19): the later mod is
  refused at load, named with the other (e2e
  `crossmod::a_second_glue_mods_clashing_offer_is_refused_at_load`).
  Verified in batch U: patina-lang `619fe8c` on bulk-20 `4456b2f4eb` (the engine in the queued PR #593): the suite, the e2e and the release gates green.
- [x] Optional dependencies and `if mod beltworks { … }` (X5, dec:1411-1416). FL C15, s8 §10.
  crossmod-1: parsed, formatted, the names scoped to the block (P0621-P0623), run on the
  engine's `is-loaded` (E2); its e2e passes.
- [x] Cross-mod calls that fail or wait, or carry lists, maps, text, optionals or traits;
  a dependency's component in `needs`; reading its `pub var`s (X4). FL C14, lim:249-254.
  base-lib-1 `13a946d`, `3321634` (batch H): a dependency's `pub` component in `needs`,
  its `pub fn`s called and its `pub event`s heard (K2a, K2b's events, K2e). base-lib-2
  `7356ae2`, `d5611a9` (batch I): its `pub var`s read through a getter each (the owner's
  decision, 2026-11-20), and a team (or another placed thing) and a `T?` across a call.
  Not yet: lists, maps and traits across a call, and a call that fails or waits.
  crossmod-1: a call that fails (its failure crosses as its error's value and undoes
  only the call; the signature names the error), and lists and maps across a call to a
  `pub fn`; and a call that waits (W: the caller waits with the callee's task). Not yet:
  lists of entities, trait values, a started or raced call that waits. lists-seams
  (lang-core-2, for the stack): lists and maps of entities and players (S1), things
  alone, in lists and optionals (S2), a struct's trait value alone and in a list (S3), a
  started waiting call (S4), and one raced in `wait first` (S5, batch W: a race resumes a
  call paused on another mod's answer when it is woken); crate tests in `crossmod.rs`,
  e2e `crossmod`'s new tests (`a_call_between_mods_that_waits_is_started_cancelled_and_raced`).
  The rest verified in batch U (patina-lang `619fe8c` on bulk-20 `4456b2f4eb`, PR #593).
  night-x4 (2026-12-01), its e2e run 2026-12-04 (compiler-fixes): a list or a map in an
  optional or an enum case across a `pub fn` call (`94b970f4`); text inside a struct, an
  optional, an enum case, a list or a map, and in a `pub` trait's signature, where P0443
  refused it (`1cf90e81`); a dependency's `extend` of a struct, a place or a number called
  from another mod, where P0215 refused it (`4d7b2d4e`); crate tests `x4_compound.rs`, e2e
  `crossmod` (`e047c4df`). X4 (b), a list, a map, a thing or a trait value in an
  event's values or a trait's call, the owner's decision of 2026-12-04, built on
  `lang/traits` (P0443 and P0511 refuse only a unique value, and a text in an event):
  crate tests `x4_compound.rs` (`b_*`), e2e `crossmod`'s
  `a_trait_call_and_its_event_carry_lists_maps_and_things`. The same branch gives a
  trait's event its values on the component offering it (base-lib-5's defect), e2e
  `base_traits` (`power_changed(on:)` raised and heard).
- [x] Each release's interface graded against the last (breaking, compatible, internal),
  a version number that understates it refused, `deprecated("…")`, data-key aliases (X6,
  dec:1417-1423).
  - Built (crossmod-1): grading at `patina publish` (`.patina/interface.pta`), a contract's
    release included, and `deprecated("…")` on items and members (P0449).
  - An understated version refused: built and tested (`grade.rs`'s
    `a_version_that_understates_its_grade_is_refused`, `publish_driver`'s
    `x6_a_release_whose_version_understates_its_change_is_refused`, and, for a contract,
    `a_contract_mod_publishes_its_surface_without_code`, 2026-11-22).
  - Public data keys in the graded interface (2026-11-22, `tools/published-packages`): the
    release's record lists the keys its own data declares, by kind; one gone is breaking,
    one added compatible (`grade.rs`'s
    `a_public_data_key_gone_breaks_and_one_kept_as_an_alias_does_not`, `publish_driver`'s
    `x6_a_public_data_key_gone_is_graded_breaking`).
  - Data-key aliases (batch V, `tools/data-key-aliases`; engine EA2 on
    `patina/data-key-aliases`): an entry lists the keys it was released under
    (`was: ["pumps:old_pump"]`). The engine's data stage resolves a reference, a patch
    target and a saved key by an old key to the entry, with a `DATA019` warning, and
    refuses an alias that is a key or another entry's alias (`data::tests`'
    `a_renamed_entry_keeps_its_old_key_as_an_alias`, `an_alias_is_one_key_of_one_entry`).
    The compiler reads `was` into its catalog: a script or data file naming an old key
    builds as the key now, with P0449 and its fix (`creatures_asks`'
    `a_renamed_style_named_by_its_old_key_is_warned_and_built_as_its_key_now`,
    `assets::tests::an_entrys_was_keys_are_renames_of_its_key`). Grading: a rename that
    keeps its alias is compatible, an alias dropped breaking (`publish_driver`'s
    `x6_a_public_data_key_gone_is_graded_breaking`).
- [x] Building against a published package instead of the dependency's source; a joint
  swap of a provider and its dependents at reload (X6, dec:1424-1432, 1489-1493). FL C15.
  - crossmod-1: a component built to ship carries its surface (`patina:interface`, only for
    a mod with a `pub` surface), and a folder with `mod.toml` and the component is built
    against.
  - 2026-11-22 (`tools/published-packages`): a `.mod` is read as the folder it was packed
    from (`--with pumps.mod`, `patina::archive`, the `zip` crate at the engine's pin, as the
    orchestrator answered Q1). A replaced package rebuilds a watched dependent. The joint swap
    is the engine's and built.
  - A contract's package carries its surface: the engine's packer packs `interface.pta` at
    the root and refuses a contract without one (EA1, engine `patina/published-packages`,
    `data_pack`'s `a_contract_packs_its_surface_at_the_root_and_is_refused_without_it`);
    `crossmod_driver`'s `p_a_contract_given_as_its_published_package_is_built_against`.
  Verified in batch U: patina-lang `619fe8c` on bulk-20 `4456b2f4eb` (the engine in the queued PR #593): the suite, the e2e and the release gates green.
- [x] A handler of another mod's `pub event` checked against `[deps]` (dec:49-54):
  recorded, not built. crossmod-1: built by construction: a handler names another mod's
  event only through `needs` on its component, which only a `[deps]` surface gives
  (`crossmod.rs`'s `d_…`); the engine delivers a `pub` raise only to mods listing the
  raiser. A dependency's component's trait events are heard the same way (its surface
  now says what it offers). A trait's own event (`on Watched.changed(thing: Watched)`)
  is heard from whatever offers the trait, in any mod (crossmod engine-backed, the
  engine's E1).
- [x] A mod plays only its own sounds or a dependency's (dec:1451-1452). FL D40: engine
  defects-b `d8715aeaec`; another mod's sound is refused at the call
  (`other("not-a-dependency")`).
- [x] One call for a list of things (`call-each`) and a bulk read of one value from many
  entities (dec:1499-1508): decided to build after the ladder. lists-seams S6: a loop of
  trait calls on narrow things is one `call-each` (e2e
  `a_loop_of_trait_calls_is_one_call_each`, freeze_lowering, freeze_backend). S7 (batch V,
  the owner's rule on `specs/s7-measure.md`: 51-62% of `max_by`'s fuel saved from 10
  entities up, 46% of its time at 100): a list function's closure reading one var of the
  mod's own component reads it for every entity at once, one shared entry a component
  part (crate `bulk_read`, e2e `a_bulk_read_gives_what_reading_each_would`); tower_costs'
  `max_by`, `min_by`, `any` and `filter` budgets re-gated at measured + 10%.

**Editor code**
- [x] Brushes (E1-E4, E6, E7; dec:1532-1564): rung 16, batch C `8eefada` (engine E1-E4,
  E8; Enki K1-K7, K10). A brush ships in its mod's one component and never runs in a
  player's game (q7); a stroke's cost is in Enki's commit answer, and showing it is the
  studio's (criterion 5).
- [x] A brush's own `fn mask` (E3, dec:1539-1542). FL C32 (P0953).
  brush-mask (rung-16, `a06727d`): an `on cell` brush's own `fn mask` (P0953 now an
  `on stroke` brush's, P0944 its signature); e2e
  `brushes::a_brushs_own_mask_paints_only_where_it_holds`.
  Verified in batch U: patina-lang `619fe8c` on bulk-20 `4456b2f4eb` (the engine in the queued PR #593): the suite, the e2e and the release gates green.
- [x] Gizmos (E5, dec:1547-1551), up to the host. Rung 18 compiles a gizmo to the
  editor's kernel (`9552963`, batch D) and the engine's half is built (E5, E6, E9 in
  bulk-5). No host calls the kernel yet: the owner put gizmos with the Manifold Studio
  (2026-11-19), so the compiler stops at that boundary and the host is the studio's
  (criterion 5).

**Quests, saved state and debugging**
- [x] A trait-typed data field takes its structs from dependencies too (Q2,
  dec:1624-1626). Waits on the engine (s13 §10, E-later-1).
  trait-remainders (337, perf-opt-1): both ways across a dependency (`calls.call-struct`, the
  engine's E19 delimited fields, its `guest_kind_tests`); `quests_dependents.rs`, e2e
  `crossmod::a_trait_field_takes_structs_from_either_side_of_a_dependency`; a library pays
  the fallback only when its own kinds take its trait (quests' gates re-set with it).
  Verified in batch U: patina-lang `619fe8c` on bulk-20 `4456b2f4eb` (the engine in the queued PR #593): the suite, the e2e and the release gates green.
- [x] `was` for struct names and for quest tasks; an alias for a renamed id (Q7,
  dec:1607-1613). FL C21: versioning-1 (`05be937`). A struct's `was` gives its
  old names to `x.names` (a struct's name is saved only as text a script kept); the
  questbook's `TaskEntry.was` moves a renamed task's count, and its counts follow a
  renamed task struct. A `ref` to an old id listed in a
  record's `was` names the id now, with a fix (the engine resolves refs by today's
  ids, so it is no run-time alias).
- [x] Persist versions per release: one ledger row per published release, live state
  carried by field name in a development session, `upgrade(old)` typed against released
  shapes (dec:1686-1691). FL D09: defects-c `2293082`, engine E1 (batch C). A world
  component's draft carried into the next draft (batch D's gap): engine
  `patina/draft-nested-migration` (`ee1fdfee23`, in bulk-9), lang_core_2's two-drafts
  tests run (`bf52f9b`, batch G). D10, a renamed or new component keeping its values, is
  the engine's and open.
- [x] An enum case renamed keeps its values (O5, dec:1692-1702). FL C21: versioning-1
  (`05be937`): `rain was drizzle` declares `variants_were` at every place a
  part holds the enum, and the engine loads a saved `drizzle` as `rain`.
- [x] `upgrade(old)` across parts and for enums (O5, dec:1692-1702). versioning-2, on
  the engine's E1 and E2 (bulk-18, the slice `30485c3c28`): an upgrade reads every part
  the copy saved, merged by name, so it carries a var that moved audience; it reads an
  old enum by its saved case (`Weather as saved` when the cases changed) and sets one by
  its case's name; an upgrade that reads an enum is declared `wire: Variants`.
- [x] `patina publish --strip-debug` (dec:1790-1791). versioning-2: the release drops
  `manifold.debug` with the names sections; a plain publish keeps it.

**Still open in decisions.md: decide or cut** (dec:2794-2821)
- [x] Senses from scripts, once the engine opens sensor hooks. Deferred past 1.0, nothing
  reserved: decided by the owner, 2026-11-21 (the engine's design declined script sensors; a
  timer and `brain.remember` do the job).
- [x] Gizmos for brushes and blocks, not only components. Deferred with the Studio, P0945
  an error for both: decided by the owner, 2026-11-21.
- [x] Screens whose subject is a block. Decided from the code (`docs/criterion-7`): the
  block's own, opened by the engine on use, and by a script `on:` the block (not built,
  under Screens above); the engine's screen subject already takes a block cell.
- [x] Countdowns on screen. Decided by screens-text-1 (batch M): the data is a `Moment`
  var and its look the screen's (asked, E4, under Screens above); in text a span.
- [x] A `pub fn` that limits which mods may call it. Decided 2026-11-21: `internal fn`,
  callable by its own mod and the host only, off the published interface; named mods
  deferred past 1.0. The compiler's half is built (`lang/internal-fn`, batch P: the parse,
  the surface, P0230, the declarations' `callers`, gated on the engine's `internal_fns`);
  the engine's half landed in bulk-18 (`internal_fns`, declarations v18), and crossmod's
  `an_internal_fn_is_its_own_mods_and_the_engine_refuses_another` proves another mod's call
  refused on it (batch Q2: the clerk built while `tell` was `pub` boots, and the engine
  refuses its call, "is internal to `patina-e2e-vault`").
- [x] What `on settings_changed` hands its handler: `why: SettingsChange` (lang-core-3
  I8, batch E; decided by the owner, 2026-11-20).
- [x] Conveyors, as an engine-backed base behaviour. Cut from Patina 1.0, moved to the engine
  and base backlog: decided by the owner, 2026-11-21 (example 09's comment no longer promises
  engine motion).

**Provisional calls, accepted by the owner** (2026-11-20, every one as final; the list
reviewed for exceptions is `PROVISIONAL-CALLS.md` in the review folder)
- [x] Rung 17: `after(…, then:)` stays out and the compiler explains M2 at the line
  (P0861, option B).
- [x] A keyword-named parameter gets a separate inner name (`for length: time`; D62).
  Built: defects-c `ad4aa0d` (batch C), P0225 for a keyword label with no name.
- [x] In `wait x ?? y` and `try x ?? y`, `??` applies to what the wait gives (D63).
  Built: defects-c `ad4aa0d` (batch C).
- [x] A removed quest is retired, not removed (D19); claims read both the player's and the
  party's book (D60a). Built: defects-c `1d09dea` (batch C).
- [x] The string functions' names (`stdlib/strings`, FL C02).
- [x] The formatter's rules R1 (three labels go one per line) and R2 (align `else =>`):
  decided by the owner, 2026-11-21. R1: a call with three or more labelled arguments
  keeps its author's form within the width (100), one per line past it. R2: a run of arms
  aligns its arrows, `else =>` included, and a much wider arm starts a new run (gofmt's
  rule, its small width 20). Built: `tools/fmt-r1-r2`; every example script is formatted.

## 2. Every published engine call is reachable from Patina or left out on purpose

**Corrected 2026-11-24: the figures below are against the script list, not the engine.**
`host.json` was written for the examples and names 176 of the 377 functions of the
engine's mod interface (`crates/manifold-wit/wit/`). Function by function
([engine-interface.md](engine-interface.md), held by
`crates/patina-db/tests/interface_reach.rs`): 176 on the list, 42 used by the compiled
code, 20 not for a game's script, 20 unsorted, and **119 an author could want that
Patina cannot reach**: 9 in tier 1 (a base context, a context's cursor, commands and
input events; the camera's drags; overlays that stay), 54 in tier 2, 46 in tier 3, 10
proposed as left out. Of the 23 views the engine serves client code, its contract
publishes 8 (the mouse pointer since 2026-11-24, which client code reads as `pointer`;
the cursor target and the input device since the engine's `0d694b25df`); the other 15
wait on the engine. So of the 295 functions that are an author's business (176 + 119),
the list covers 60%, and Patina reaches 82% of the list's members: under half of what a
mod can do.
The criterion is met when engine-interface.md has no row left in tiers 1 to 3 and no
unsorted row.

The engine's published surface is `host.json` (`crates/manifold-wit/wit/host.json` at
the `engine` link, contract 0.2.0): at the slice `7dd998da91` (bulk-19), 16 kinds with 173
members (`Item.call_on`, `call_on_waiting`, `offering_on`, `Client.held_items` and
`held_state` with bulk-19; `Events.handled_parts` came with D06, `Brain.style` and
`set_style` with creatures-1's E1, `Amount.roll_loot` and `World.component_at`,
`set_component`, `remove_component` with blocks-1's E2 and E3(b), `Entity.input_held`,
`input_value`, `Player.teams_of_kind` and `World.fill` with bulk-12,
`Entity.apply_effect_for`, `remove_effect` and `stat` with bulk-14, `Entity.call_each`,
`offering_on`, `raise_trait`, `Item.active_with`, `read_state`, `state_of`, `write_state`
and `Mods.loaded` with bulk-16) and 59 events (`Entity.crafted`, `block_placed` and
`block_broken` with bulk-15, `trait_event` with bulk-16), and 5 client resources
(`action_catalog` and `action_states` with bulk-12). Every one is now in exactly one place
([host-api.md](host-api.md), "Every host name, reached or not"), and
`crates/patina-db/tests/host_reach.rs` fails on one that isn't, so a new engine call can't
go unnoticed (reach-1, batch G):

- **bound**: the prelude names it;
- **reached by the compiled code**: the backend calls or hears it for a construct a
  script writes (`emit` raises with `Entity.raise`; a run's frame is
  `Diagnostics.enter`), though no prelude item names it;
- **waits**: decided, or needed by the base library, and not built: the item that
  builds it is named;
- **left out**: on purpose, with why.

Counted at batch S (the slice `7dd998da91`, bulk-19, which adds five members), with item
657's two zone events (batch V; batch Q2
counted 168 on bulk-18, batch P counted on bulk-17 before tags-and-cues' three, batch M the
same totals on bulk-16, batch L 160 members and 55 events on bulk-14, batch J 157 members
on bulk-12, batch I 153 members and 3 resources on bulk-11):

| Kind | Members | Bound | Reached | Waits | Left out | Events | Bound | Reached | Waits | Left out |
|---|---|---|---|---|---|---|---|---|---|---|
| Amount | 14 | 0 | 13 | 0 | 1 | 0 | | | | |
| Block | 10 | 0 | 7 | 0 | 3 | 10 | 5 | 4 | 0 | 1 |
| Brain | 16 | 8 | 6 | 0 | 2 | 0 | | | | |
| Client | 8 | 1 | 7 | 0 | 0 | 0 | | | | |
| Data | 3 | 0 | 2 | 0 | 1 | 0 | | | | |
| Diagnostics | 5 | 0 | 5 | 0 | 0 | 0 | | | | |
| Entity | 43 | 9 | 24 | 3 | 7 | 33 | 18 | 8 | 2 | 5 |
| Events | 4 | 0 | 3 | 0 | 1 | 0 | | | | |
| Inventory | 4 | 1 | 3 | 0 | 0 | 0 | | | | |
| Item | 7 | 0 | 5 | 0 | 2 | 0 | | | | |
| Mods | 1 | 0 | 1 | 0 | 0 | 0 | | | | |
| Player | 8 | 4 | 2 | 0 | 2 | 0 | | | | |
| Reaction | 8 | 2 | 4 | 0 | 2 | 0 | | | | |
| Screen | 6 | 0 | 6 | 0 | 0 | 2 | 0 | 2 | 0 | 0 |
| Team | 5 | 4 | 1 | 0 | 0 | 4 | 2 | 0 | 0 | 2 |
| World | 31 | 1 | 18 | 7 | 5 | 12 | 5 | 0 | 4 | 3 |
| **Total** | **173** | **30** | **107** | **10** | **26** | **61** | **30** | **14** | **6** | **11** |

The resources: `frame_clock`, `local_player`, `camera_view`, `action_catalog`,
`action_states` and `pointer_view` are read by client code. So 137 of 173 members (79%), 44
of 61 events (72%) and 6 of 6 resources are reached (items-1: an item's vars `Item.read_state` and
`write_state`, its runs `active_with` and `state_of`, `item.Trait?.f()` `Item.call_on`,
`me.Wand` `Client.held_items` and `held_state`, `on equipped` and `on unequipped`;
tags-and-cues: `entity.tags` reaches `Reaction.has_tag` and `set_tag`, a client `Cue`
`Client.stop_cue`; base-lib-4: E16's `crafted`, `block_placed` and `block_broken`, E14's
`Team.create`; crossmod engine-backed: `if mod` asks `Mods.loaded`, `entity.Trait?`
`Entity.offering_on`, a trait's event `raise_trait` and `trait_event`; batch L: world-fill
reaches `World.fill`, `apply_effect(…, for:)` the `ApplyEffectFor` op bulk-14 lists as
`Entity.apply_effect_for`), and the 16 names that wait are the criterion's remaining work:
crossmod's `Entity.call_each`, bulk-14's `Entity.stat` (for base-vitals' `Health` in
base-lib-4) and `remove_effect` (no decided form), worlds opened at runtime (O8), a hit's
region (`hit_region`, bound at hits-spawns as `Vitals.hit`); a creature's `on catch_up` (H7) arrives as `Entity.catch_up`, so
`lod_changed` is left out (catch-ups, 2026-12-04); items-1 leaves
out `Item.call_on_waiting` and `offering_on` (bulk-19's). client-team bound `entity.input`,
client code's action states, the team changes and `player.teams(Kind)`, and left out
`Player.teams` (every team of any kind). blocks-1b reaches `Amount.roll_loot`,
`World.component_at` and `set_component`, and leaves out `remove_component`.

Recounted at reach (2026-12-04; Patina `lang/reach` against `combined/patina-tonight` with
the engine's `reach/patina-waiting`, which adds `Entity.world_space` (`space-of`) and
`Entity.spawn_with`), from `host_reach`'s own totals; client-screen-open (2026-12-04, on the engine's `ui/screen-pointer-close`) adds `Screen.is_open_local`, reached:

| Kind | Members | Bound | Reached | Waits | Left out | Events | Bound | Reached | Waits | Left out |
|---|---|---|---|---|---|---|---|---|---|---|
| Amount | 14 | 0 | 13 | 0 | 1 | 0 | | | | |
| Block | 10 | 0 | 7 | 0 | 3 | 10 | 5 | 4 | 0 | 1 |
| Brain | 17 | 8 | 8 | 0 | 1 | 0 | | | | |
| Camera | 3 | 0 | 3 | 0 | 0 | 0 | | | | |
| Client | 9 | 1 | 8 | 0 | 0 | 0 | | | | |
| Data | 3 | 0 | 2 | 0 | 1 | 0 | | | | |
| Diagnostics | 5 | 0 | 5 | 0 | 0 | 0 | | | | |
| Entity | 45 | 11 | 27 | 0 | 7 | 34 | 19 | 8 | 2 | 5 |
| Events | 4 | 0 | 3 | 0 | 1 | 0 | | | | |
| Input | 5 | 0 | 5 | 0 | 0 | 0 | | | | |
| Inventory | 4 | 1 | 3 | 0 | 0 | 0 | | | | |
| Item | 7 | 0 | 5 | 0 | 2 | 0 | | | | |
| Mods | 1 | 0 | 1 | 0 | 0 | 0 | | | | |
| Player | 10 | 4 | 4 | 0 | 2 | 0 | | | | |
| Reaction | 8 | 2 | 4 | 0 | 2 | 0 | | | | |
| Screen | 7 | 0 | 7 | 0 | 0 | 2 | 0 | 2 | 0 | 0 |
| Team | 5 | 4 | 1 | 0 | 0 | 4 | 2 | 0 | 0 | 2 |
| World | 34 | 7 | 22 | 0 | 5 | 12 | 9 | 0 | 0 | 3 |
| **Total** | **191** | **38** | **128** | **0** | **25** | **62** | **35** | **14** | **2** | **11** |

Eight resources, all read by client code. So 166 of 191 members (87%), 49 of 62 events
(79%) and 8 of 8 resources are reached, and no member waits. reach (`lang/reach`): the
prelude binds `entity.remove_effect(effect)` (the engine's `RemoveEffect` op) and
`entity.stat(of:) -> float?` (`stat-id`, `read-stats`; a stat the entity doesn't have is
`none`); client code's `crosshair.block` and `crosshair.place` read `cursor_target`
(server code is refused, P0859); `Entity.call_each` is the loop of trait calls lists-seams'
S6 built, now counted; `world` and `realm` are the world the code's entity is in (asked of
`space-of`), and `crypt.Waves?.f()` is nothing while that world isn't open; and
`world.spawn(kind, at:, with: Bug(speed: 2.0))` spawns a thing that carries `Bug` with
those first values from its first tick (`spawn-with`, TIER-2 D6; P0332, P0333). Held by
`crates/patina-db/tests/reach_waiting.rs` and the e2e `e2e/manifold/tests/reach.rs`. The
two names that wait are events this criterion does not close alone: a hit's region
(`hit_region`, the owner's) and a creature's `on catch_up` (`lod_changed`, H7).

Recounted at the round-2 merge (2026-12-04; `lang/combined-tonight` against
`combined/patina-tonight`, with text-areas' `Entity.area` (`zone-of`) and block-cells'
`Amount.read_block`, `block_value_of`, `take_from_block` and `put_into_block`,
cooldown-per-item's `Reaction.item_cooldown_ready_of` and `start_item_cooldown_of`, and
hits-spawns' `Hit.region` and `Vitals.hit` on the engine's `reach/hit-region`), from
`host_reach`'s own totals:

| Kind | Members | Bound | Reached | Waits | Left out | Events | Bound | Reached | Waits | Left out |
|---|---|---|---|---|---|---|---|---|---|---|
| Amount | 18 | 0 | 16 | 0 | 2 | 0 | | | | |
| Block | 10 | 0 | 7 | 0 | 3 | 10 | 5 | 4 | 0 | 1 |
| Brain | 17 | 8 | 8 | 0 | 1 | 0 | | | | |
| Camera | 3 | 0 | 3 | 0 | 0 | 0 | | | | |
| Client | 9 | 1 | 8 | 0 | 0 | 0 | | | | |
| Data | 3 | 0 | 2 | 0 | 1 | 0 | | | | |
| Diagnostics | 5 | 0 | 5 | 0 | 0 | 0 | | | | |
| Entity | 46 | 12 | 27 | 0 | 7 | 34 | 20 | 8 | 0 | 6 |
| Events | 4 | 0 | 3 | 0 | 1 | 0 | | | | |
| Input | 5 | 0 | 5 | 0 | 0 | 0 | | | | |
| Inventory | 4 | 1 | 3 | 0 | 0 | 0 | | | | |
| Item | 7 | 0 | 5 | 0 | 2 | 0 | | | | |
| Mods | 1 | 0 | 1 | 0 | 0 | 0 | | | | |
| Player | 10 | 4 | 4 | 0 | 2 | 0 | | | | |
| Reaction | 10 | 4 | 4 | 0 | 2 | 0 | | | | |
| Screen | 6 | 0 | 6 | 0 | 0 | 2 | 0 | 2 | 0 | 0 |
| Team | 5 | 4 | 1 | 0 | 0 | 4 | 2 | 0 | 0 | 2 |
| World | 34 | 7 | 22 | 0 | 5 | 12 | 9 | 0 | 0 | 3 |
| **Total** | **197** | **41** | **130** | **0** | **26** | **62** | **36** | **14** | **0** | **12** |

So 171 of 197 members (87%), 50 of 62 events (81%) and 8 of 8 resources are reached. The
prelude binds `Entity.area` (`zone.area`, B6), `Hit.region: HitRegion?` on the trace's
answer and `host event Vitals.hit(region: HitRegion, by: Entity?, killed: bool)` on
`Entity.hit_region` (the owner's decision 6), and catch-ups left `lod_changed` out (`on
catch_up` arrives as `Entity.catch_up`), so no name of `host.json` waits. The hit's region
is held by `crates/patina-db/tests/trace_hits.rs` (`a_hit_names_its_region_by_key`) and
`questbook_run.rs` (`a_hit_is_heard_through_vitals_by_its_regions_key`).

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
  (dec:1486-1488); `calling.rs:7`'s comment naming `query-in` is out of date.
- [x] `Entity.spawn`: `SpawnAs` with reserved ids instead (host-api.md:56).
- [x] `Events.log`: `print` goes to `Diagnostics.log` (host-api.md:171).
- [x] `Reaction.cooldown_ready`, `start_cooldown`: the `_of` forms instead (s7 §1).
- [x] Reach-1's: `Amount.read`, `Block.pause_timer`, `resume_timer`, `sim_clock`,
  `Data.entry`, `Entity.motion`, `play_effect`, `stop_effect`, `Player.allied`,
  `World.downtime`, `seed`, `set_time_of_day`, `surface_at`; events `Block.timer`,
  `Entity.ability_started`, `ability_ended`, `block_hit`, `despawned`, `spawned`,
  `Team.created`, `disbanded`, `World.player_changed_realm`, `edit_refused`, `overflow`
  (each reason in host-api.md; most PROVISIONAL).

**Decided, not built** (criterion 1 holds the item)
- [x] `Screen`: all 7 members (`open`, `open_for`, `open_local`, `close`, `close_local`,
  `is_open`, and `is_open_local`, client code's `me.has_screen_open`, client-screen-open
  2026-12-04) and `Screen.closed` / `Entity.screen_closed` (C5, P6). items-screens-1
  `6301c67` (batch H).
- [x] `Client.add_shake`, `play_fx`, `request`, `stop_cue` (P6; lim:316, 345).
  items-screens-1 `117214e` (batch H) reaches all but `stop_cue`; tags-and-cues
  (`20d9a15`) reaches `stop_cue`: client code's `play_cue` and `play_particles` give a
  `Cue`, kept in a client component's var and stopped with `cue.stop()` (the owner's call,
  2026-11-21).
- [x] `Brain.activity`, `target`, `keep_awake`, `style` (H6, H7). creatures-1 `c025b22`;
  `style` creatures-1b (item 7, engine E1 `brain_style`).
- [x] `World.open`, `reopen`, `close`, `of_kind`, `info`, `send_entity`, `send_player`
  and the events `opened`, `closing`, `closed`, `player_changed_space` (O8:
  `realm.open_world`, `experience.worlds`). `can_edit` and `break_block` (B6) are reached
  (blocks-1 `0c9319b`) and `dawn`/`dusk` handled (lang-core-3). experience-worlds: all
  bound (`realm.open_world`, `crypt.close()`, `reopen()`, `experience.worlds`,
  `crypt.is_open`, `player.send_to`; `on opened`, `on closing`, `on world_closed`,
  `on player_changed_world`) but `send_entity`, left out in host-api.md. e2e `worlds`.
- [x] `Block.placed`, `broken`, `neighbour_changed` (B3). blocks-1 `70c1b1b` (batch F).
- [x] `Entity.settings_changed`, `equipped`, `unequipped` (dec:68-73; O6).
  `settings_changed` is handled (lang-core-3, batch E); `equipped` and `unequipped` are an
  item's `on equipped` and `on unequipped`, the bits of its item scope (items-1, batch S).
- [x] `Team.create`, `join`, `leave`, `disband` and `player.teams(Party)` (M6,
  dec:384-394). client-team: `join`, `leave`, `disband` from a team kind's code, read
  back in the run (the engine's reach-1 E1), and `player.teams(Party)` (E2). base-lib-4
  (`eacfb5a`, batch P): `world.create_team(kind, in_realm_of:)` gives the new team's
  lasting id (the engine's E14); `Team.created` stays left out.
- [x] `Reaction.has_tag`, `set_tag`: predicted code may change tags on its own body (P3,
  dec:1261-1262). tags-and-cues (`20d9a15`): `entity.tags.contains`, `add` and `remove`,
  the list's verbs (the owner's call, 2026-11-21), predicted on the presser's own body.
  The engine's half of prediction (tags-and-cues' ask E1) is in bulk-19: a body's owner
  tags reach its player's machine when one lands at runtime, so a press that reads a tag
  an earlier press changed on the same body is predicted alike (the e2e's second press,
  lang/tags-e1-done).

**Bound or listed by reach-1** (were "no source either way")
- [x] `Entity.damage`, `heal`, `apply_effect`: `entity.damage(amount, kind:, by:)`,
  `entity.heal(amount, by:)`, `entity.apply_effect(effect, for:, by:)`, the engine's
  pipeline the base library's `Health` and `Effects` are written on (PROVISIONAL; reach-1
  `818c6b2`). Their events: `damaged`, `healed` and `died` bound through `Vitals`, which
  base's `Health` hears (base-lib-2 `9f076a1`, batch I; T7: `on health.died`);
  `hit_region` is bound as `Vitals.hit` (hits-spawns, the owner's decision 6).
- [x] `Entity.emit`: reached, `emit` of a `sync` event (C9).
- [x] The resource `camera_view`: `camera.position`, `forward`, `up`, `fov` in client code
  (P6; PROVISIONAL; reach-1 `6f7d7a1`).
- [x] Brain: `hold_look`, `pause_path` left out, `raise_event` reached (creatures-1;
  `4117300`; decided 2026-11-20).
- [x] Everything else listed in host-api.md, reached or left out (reach-1 `1f40061`).

## 3. The base library is written in Patina, with no stand-ins

Decided: reusable behaviour lives in base library components written in Patina
(dec:123-124), and the stand-ins go when the base library comes (dec:372-387). The base
library is the owner's `manifold-base` repository; base-lib-1 (batch H) wrote its first
Patina code on a local branch (`patina/base-lib-1`, unpushed until the owner's L2):
`base-logic`'s `Freezable` (`68b9c86`) and `base-items`' `CoinPurse` and `Coins`
(`f0b06f6`), keyed `base:` (K1, the owner's L4). base-lib-2 (batch I) added `Hinge`,
`Button` and `Cooldown` to base-logic (`97b5d0d`), `Health` in base-vitals (`92fe790`) and
`Scoreboard` in a new base-teams pack (`31c15ad`). The ladder and the e2e load the base
packs from that checkout (K10a), and on the engine's E7 (bulk-11) a game uses each in an
e2e: `base_coins`, `base_logic`, `base_teams` and `base_vitals`. base-lib-3 (base
`patina/base-lib-3`, compiler `lang/base-lib-3`, both local) added base-vitals'
`gameplay.damage`, the packs' shape ledgers (`.patina/shapes.txt`, written by
`crates/patina/tests/base_release.rs`), the team kinds, `Effects`, mail, `Coins.withdraw`
across mods (K2h), a group per `Cooldown` call (parameter defaults, which P0911 refused), models'
sockets (K6) and two provisional traits; each has an e2e (`base_effects`, `base_mail`,
`base_teams`). base-lib-4 (base `patina/base-lib-4`, compiler `lang/base-lib-4`, both local)
built the compiler halves K2d (a setting typed by a dependency's component), K7 (`on
realm.<event>` from a dependency, `realm.report(player, …)`), K2c (a dependency's `extend`
functions, run as it) and K3 (predictable marks on a surface), then `Zone` (base-logic), the
happenings stream (a new base-quests pack) and the motions `Pull`, `Tether` and `Dash`
(base-player, now a code pack), each with an e2e: `base_zone` passes; `base_happenings` and
`base_motions` boot but their effect doesn't arrive, unexplained, and are ignored with what is
known (base-lib-4's report). base-lib-5 (base `patina/base-lib-5`: `63f7052`, and the code
packs rebuilt with this compiler in `a43dd44`; compiler `lang/base-lib`, its e2e from
`72415ba2`, both local) used `Burnable`, `Powered`, `Launch` and `Leap` from games end to end
(`base_traits`, `base_motions`, both passing now) and found what the rest waits on: O6's
`per: .item` an owner's call, K1c and a trait's event values the compiler's. Verified on the
laptop against the engine `f4631880a3` (`combined/patina-tonight`): the base release
(`cargo test -p patina --test base_release -- --ignored`), then `base_traits`,
`base_motions`, `base_logic`, `base_coins`, `base_effects`, `base_happenings`, `base_mail`,
`base_packs`, `base_questbook`, `base_sides`, `base_teams`, `base_vitals`, `base_zone`,
`freeze` and `grapple` on the rebuilt packs: 34 passed, 1 ignored (freeze's, as before).
Since ladder-on-base 2 no example folder of the ladder builds on a stand-in
([ladder.md](ladder.md)): 03 builds on base-teams and base-logic, 11 on base-quests,
base-teams and base-items.

**Behaviour to write in Patina**
- [x] `Cooldown` (`per`, `group`, `ready_for`, `start_for`; dec:1766-1768). base-lib-2 (base
  `97b5d0d`): in base-logic, `per: .player` and `.everyone`, used by a game in `base_logic`
  on E7 (batch I). base-lib-3: a group per call (`ready_for(user, group: "dash")`;
  parameter defaults are built, P0911). ladder-on-base: `per: .everyone` keeps its time on
  the reaction cooldowns of the Cooldown's own entity (the orchestrator's call; base
  `7286e31`), so both functions are predicted on their first, and predicted code in
  another mod calls them on both machines (the frost and grapple e2e; compiler `4692946`).
  The ladder's 08, 09 and 12 and the test mods `patina-frost`, `patina-nova` and
  `patina-grapple` build on it; the stand-ins are gone (the compiler's one-mod tests keep a
  fixture, `crates/patina-db/tests/fixtures/cooldown.pta`). `per: .item` (O6) since cooldown-per-item, below.
  base-lib-5 found it is not base work alone: the decided key is the item's identity on
  the holder's body (`<group>#<shared>`, as `item.cooldown_ready` builds it), but base's
  `Cooldown` is a component, and component code has no value naming an item (the decided
  opaque `ItemId` isn't built), while an item keeps no `needs` (items-1). The owner's
  call: build `ItemId` (`item.id`, crossing as a `pub fn`'s argument; recommended), let
  items `needs` a component kept on the holder, or key `.item` by the main hand.
  item-id (2026-12-04, Patina `lang/item-id`) built `ItemId`. The owner then decided
  (2026-12-04) that a per-item cooldown's time is the item's: each item keeps its own,
  and it follows the item to its next holder, so the `<group>#<id>` key on a holder's
  body alone is not it. The owner settled the rest the same day: the time runs
  wherever the item is (a chest, the ground, another player's hands), a merged stack
  keeps the longer time and a split gives both halves the same, and an item opts in
  with `per: .item`. cooldown-per-item (2026-12-04) built it: the engine keeps each
  stack's ready-again ticks in server ticks (`manifold:cooldowns`, engine
  `items/cooldown-per-item`) and hands the time left to the body an item becomes
  active on, so the presser still predicts; `Entity.item_cooldown_ready` and
  `start_item_cooldown` read and start it; base-logic 0.4.0's `ready_for` and
  `start_for` take `item: item.id`. `base_cooldown_item` covers two wands of a kind, a
  hand-over, a chest, a merge and the default per-player time (limits in limits.md).
- [x] `Effects` (dec:381-387). base-lib-3: in base-vitals (`p.Effects.apply(effect, for:
  3s)`, on the player archetype), used by a game in `base_effects`. ladder-on-base: the
  ladder's 12 and its test mod `patina-frost` build on base-vitals' (the stand-in
  `patina-frost/scripts/effects.pta` gone; the compiler's own tests keep a one-mod fixture,
  `crates/patina-db/tests/fixtures/effects.pta`). Two of the frost e2e's predicted casts wait
  on engine ask L1 (`specs/ladder-on-base-engine-asks.md`), and its publication on L2.
- [x] `Coins` and `CoinPurse` on conserved amounts (A9, O7). base-lib-1: written in `base-items` (base
  `f0b06f6`); `base_coins` passes on E7 (batch I), and another mod reads `balance`
  (base-lib-2's K2b). base-lib-3: `withdraw`, which fails, is called from another mod
  (K2h: the call's status, then its values; a refused call undoes its nested run), used in
  `base_mail`. ladder-on-base: the ladder's 05 and `patina-auction` build on base-items'
  purse (the auction's copy gone). `patina-coin/scripts/coin_purse.pta` is example 02's
  own script, which no folder takes as a stand-in any more. The ladder's 04 builds on
  base-items' purse too: its sketch mints with a reason (`earn(bounty, from: "bounty")`, the
  orchestrator's A1), and so does its test mod `patina-towers`, whose e2e reads the bounty in
  base's purse. ladder-on-base 2: the ladder's 11 and its test mod `patina-quests` earn a
  `CoinReward` into base-items' purse (`to.CoinPurse.earn(amount, from: "quest reward")`);
  `patina-quests-gold` and its `gold.pta` are gone, the last stand-in.
  Verified in batch U: patina-lang `619fe8c` on bulk-20 `4456b2f4eb` (the engine in the queued PR #593): the suite, the e2e and the release gates green.
- [x] `Scoreboard` and `Sides` (dec:372-379). base-lib-2 (base `31c15ad`): `Scoreboard` in base-teams, used by a game in `base_teams`
  on E7 (batch I). base-lib-4 (base `88b70bb`): `Sides` in base-teams (0.1.1) makes a
  match's two sides in a player's realm (`world.create_team(Side, in_realm_of:)`, E14's
  compiler half) and puts a player on the side with fewer players through that side's own
  `Side.enlist`, which names its team as `team` (the owner's decision: P0871 stays strict,
  so membership has one owner per team; base packs manage teams, E15); used by a game in
  `base_sides`; a side gets its `Side` from `Sides` when its first player joins (the
  engine leaves a made team's components to its kind's code). ladder-on-base 2 (base-teams
  0.1.2): `sides.balance()` over a world's players (FL C01: `world.players` is a
  `[Player]`), the sides made at a player's first join (`on player_joined`) and
  `name_of(team)`; the ladder's 03 and `patina-koth` build on base-teams' `Scoreboard` and
  `Sides`, and the stand-in `scoreboard.pta` is gone.
  Verified in batch U: patina-lang `619fe8c` on bulk-20 `4456b2f4eb` (the engine in the queued PR #593): the suite, the e2e and the release gates green.
- [x] Team kinds `Party`, `Guild` and `Side` (M6, dec:402-407). FL B03, C31 (king of the hill on the engine's real teams).
  base-lib-3: the kinds `base:party`, `base:guild`, `base:side` and their components
  `Party`, `Guild`, `Side` in base-teams; a game finds its player's party in `base_teams`.
  ladder-on-base 2: the stand-ins are gone. `patina-quests` uses base-teams' `Party` (its
  `party.pta` and team kind data deleted), the prelude's `MatchSide`, `SideKind`, `Side`
  and `Zone.only_team` are removed, and king of the hill plays on the engine's teams
  through base-teams' `Side` (C31).
  Verified in batch U: patina-lang `619fe8c` on bulk-20 `4456b2f4eb` (the engine in the queued PR #593): the suite, the e2e and the release gates green.
- [x] Motions `Pull`, `Tether`, `Dash`, `Leap`, `Launch`, `Glide` with their shortcuts (P4,
  dec:1137-1139). base-lib-4: `Pull`,
  `Tether` and `Dash` with `entity.motion.pull`, `tether` and `dash` in base-player, which a
  game calls through K2c (run as base-player) and, on its own body, in predicted code (K3;
  the engine's side is E8); a game dashes a player in `base_motions`. Tether swings as the
  decided sketch does (`velocity.without(along:)`, K14, built). `Leap` and `Launch` arc on the
  body's gravity, which a step now reads (`input.gravity`, the engine's E1; `motion_step`
  tests the decoding), with shortcuts `leap(toward:, for:)` and `launch(velocity)`; their shapes
  are final (the owner's decision, 2026-12-04). ladder-on-base: the ladder's 08 and the test mod `patina-grapple` pull
  with base-player's, from predicted code on both machines (the grapple e2e: E8 end to
  end); the stand-in `pull.pta` is gone (the compiler's one-mod tests keep a fixture,
  `crates/patina-db/tests/fixtures/pull.pta`). base-lib-5: a game launches and leaps a player through base-player's shortcuts
  (`base_motions`: thrown up and east it rises, lands on the floor and the motion ends; a
  leap to a point 4 m off lands on it), beside the dash; `Tether` is used by no game end to
  end (still, with no input, it holds a body where it is). motions (the owner's decisions,
  2026-12-04): `Tether` doesn't respond to the movement keys; base-player gains `Glide`, a
  slow descent the keys steer (`entity.motion.glide(sink:, speed:, steer:, until:)`), and a
  game glides a player in `base_motions`. K1c is built: a dependency's surface says which
  host traits its structs offer (`pub struct Dash: Motion`), and a started motion is keyed
  by the struct's mod, so a game starts base's `Dash` itself, from predicted code too
  (`base_motions`), as `base-player:dash` on both machines (`x4_calls`).
- [x] `Health`, `Button` and mail. ladder-on-base: the ladder's 04 and its test mod
  `patina-towers` build on base-vitals' `Health` (over the engine's damage pipeline: an enemy
  carries its stats and damage receiver) and base-logic's `Button`, the sketch writing `let
  damage = 5.0` (the orchestrator's A2); the towers' stand-ins are gone, and a game finds what
  carries another mod's component (`world.all(Health)`, C3). base-lib-2:
  `Button` in base-logic (`97b5d0d`, used in `base_logic` on E7); `Health` in base-vitals
  (`92fe790`), used in `base_vitals` (base-lib-3: the pack lists `gameplay.damage`).
  base-lib-3: `Mail` in base-items (`send_coins`, `send_item`), a world component a game
  names, used in `base_mail`. ladder-on-base: the ladder's 05 and its test mod
  `patina-auction` build on base-items' `Mail` and `CoinPurse`, an expired listing mailed
  home through `Mail.send_item` (an item stack in a call between mods, C1; compiler
  `ladder-on-base`); the mail's stand-in is gone (the compiler's one-mod tests keep a
  fixture, `crates/patina-db/tests/fixtures/mail.pta`).
- [x] The happenings stream, `realm.happened` and `realm.report` (Q3, dec:1582-1587).
  FL B02. base-lib-4: `Happenings` and
  `Happened` in a new base-quests pack (L3), on the realm's carrier and every player's body
  (a patch of `base:player`); a game hears `realm.happened` and reports with
  `realm.report(user, key:, amount:)` in `base_happenings` (K7). base-lib-4 (E16): crafting
  and block edits are cases (`crafted`, `placed`, `broken`), heard on the acting body
  (`on crafted`, `on block_placed`, `on block_broken`) and told to its realm; a block ada
  places and breaks reaches the game's tally in `base_happenings`. ladder-on-base 2:
  the stand-in `patina-quests/scripts/happenings.pta` is gone; the ladder's 11 and
  `patina-quests` hear base-quests' `Happened` (its six cases).
  defects-j (batch V): zones are watched by the engine, with no search of the script's
  own. A trigger volume's membership, which the engine evaluates itself at 10 Hz, is
  raised for the entity that came in or went out (`zone-entered` and `zone-left`, entity
  bits 35 and 36, feature `zone_happenings`; engine `patina/happenings-zones`). Patina
  binds them as `on zone_entered(zone: Archetype?)` and `on zone_left` on a body
  (`questbook_run`). base-quests 0.3.0 adds `Happened.entered(zone: Archetype, sum
  amount: int)` and a `Visit` task, and a hill placed where ada stands reaches the
  game's tally in `base_happenings`. The report's key is a `Tag` (Q11, PROVISIONAL): the
  reporting mod's data declares it, `realm.report(user, key: @game:tag/visits,
  amount:)`, and base-quests' `Reported` task counts it. `base_happenings` and the
  questbook's reporter report by a tag.
- [x] The questbook (O8, Q1): `examples/scripts/11-questbook` moved into the base library.
  base-lib-4 (K5, the compiler's half, on the engine's E5): a pack's `pub data` kind is on
  its surface, a dependent's files of it are checked against the pack's structs (ids in
  the dependent's namespace), a trait-typed field takes the pack's offering structs and
  the dependent's own, and the dependent writes those structs in its `data_kinds.ron`
  (offering `base::QuestTask`) and offers their trait functions by struct offer id for
  `calls.call-struct` (`crates/patina-db/tests/quests_dependents.rs`). base-lib-4 (base
  base-quests 0.1.2): the questbook is base's: `Questbook` (a realm component a game lists),
  `QuestProgress` on every player's body (a party's on its team's entity), `Chapter` and its
  records, the tasks `Collect` and `Kill`, the rewards `Items` and `CoinReward` (base's
  `Coins`, earned into the player's `CoinPurse`: ladder ask A4); in `base_questbook` a game's
  chapter of base's tasks opens in ada's book when she arrives and a told kill completes it.
  A component another mod's data lists for a realm hears `player_joined` there (the glue
  sends a join to the realm's carrier and the world's, and each runs it only if it carries
  the component). questbook-rest (batch V, on trait-remainders' E19 `data_delimited` and
  its compiler half): a game's own task and reward kinds run in base's code, beside
  base's in the same lists, and ada claims once
  (`a_games_own_task_and_reward_run_in_base_questbook_and_are_claimed_once`: the game's
  `Hunt` counted, base's `Kill` after it, the game's `Medal` given, a second claim gives
  nothing). A library's call on a dependent's struct is declared (`CallRef::Method`), so
  the engine stages the game's writes in `give`
  (`quests_dependents::the_packs_calls_on_its_datas_structs_declare_the_trait_function`).
  The questbook's screen (K8, base-quests' `assets/ui/screens/questbook.ui.ron`,
  `@base:questbook`): the book's open and done quests (the party's, else the player's),
  and a Claim button per done quest; the screen is about the realm, and the engine sends
  such a screen's requests to that carrier (`manifold-client-state` `send_request`), so
  the claim reaches the realm's `Questbook`
  (`the_questbook_screen_opens_and_its_claim_gives_the_reward`). Titles are `text` (K9,
  base-quests 0.2.0, data-text-keys): `Chapter.title` and `Quest.title`, keyed as their
  writer's by the engine (`data_words`).
  ladder-on-base 2: the example's own copy builds on base-quests' stream, base-teams'
  `Party` and base-items' purse, with no stand-in.
- [x] `Freezable` and the base vocabulary of traits (X2). base-lib-1 `c299fc4` (batch H):
  `Freezable` in `base-logic` (base `68b9c86`, the owner's L5), shared by two mods in the
  freeze e2e. ladder-on-base: the stand-ins are gone. `patina-nova`, `patina-belt` and
  `patina-beltworks` build on base-logic's, the base-standins copy is gone, and the
  ladder's 09 builds frostcraft and beltworks against base-logic. The example's
  `base__freezable.pta`, base-logic's trait as it shows it, is still checked as a mod of its
  own. base-lib-3: `Burnable` and `Powered` in base-logic (L5). Their functions, which no
  decision gave (spec 3.10), were decided by the owner on 2026-11-22 (item 683) and built at
  base-logic 0.3.0 (perf-opt-1, batch W): `Burnable` is `ignite(duration: time) acts`,
  `extinguish() acts`, `is_burning()`, `extinguished`; `Freezable` gains `thaw() acts`
  beside `freeze` (both required: base-logic has no `Wet` to put a fire out or melt ice);
  `Powered` stays `power(on: bool) acts`, `is_powered()`, `power_changed(on)`, a power
  level a trait of its own. Every offerer (the nova's puddle, the belt's conveyor and crate,
  beltworks' conveyor block, example 09, the e2e) has its `thaw`; dependents are on `^0.3`.
  base-lib-5: games use both end to end (`base_traits`): two mods on base-logic that
  know nothing of each other, one offering (a bale and a wick that burn, a lamp and a fan
  on power), the other lighting, putting out and switching them through the traits; the
  bale's `extinguished` is heard, put out by hand and burned out by its own `wait`, and
  the wick's and fan's defaults answer. `on` is a word of Patina, so an offerer writes
  `fn power(on state: bool)` (P0225's fix; base-logic's `powered.pta` says so). Not yet:
  `power_changed(on:)` with its value. This compiler gives a trait's event no values on
  the component offering it, for any trait (`emit power_changed(state)` is P0318 "takes 0
  argument(s)", a needer's handler P0502), so no offerer can raise it with its value: a
  compiler fix (`Freezable.thawed` and `Burnable.extinguished` carry none).
- [x] `Hinge` and `Zone` (dec:123). base-lib-2 (`97b5d0d`): `Hinge`, with its gizmo, in
  base-logic, used by a game in `base_logic` on E7 (batch I). base-lib-4: `Zone` in
  base-logic (`holds(player)`), which a game reaches through a setting typed by it (`let
  hill: Zone`, K2d) in `base_zone`. ladder-on-base 2 (base-logic 0.1.1): `only_team(kind) ->
  Team?` over a world's players (`world.players` is a `[Player]`, FL C01, from the
  engine's `players-in`); the prelude's `Zone` is retired, and the ladder's 03 and
  `patina-koth` call base's. Rung 18 (V; in base-logic's 0.2.0): `tell(message: text)`
  tells every player standing in the zone. A `text` now crosses as a `pub fn`'s argument
  or result (its message's bytes), so base-logic tells the game's message, which each
  player reads from the game's catalog (C11). In `base_zone` the judge's `hill.tell("You hold the hill.")`
  reaches ada in the hill and not 20 m away. ladder-on-base C2: a `pub component`'s settings are on its surface, so a
  gizmo for another mod's component builds, keyed in its namespace (`base:hinge--settings`);
  the ladder's 10 builds its `hinge_gizmo.pta` on base-logic's `Hinge`, and the Hinge
  stand-in is gone.

**Data the examples borrow** (FL B01, B03-B05; unverified)
- [x] The magpie's `patina-magpie:` stand-ins for `base:follow`, `base:flee`, an LOD and an
  awareness profile, `Carrier` and four item kinds (B01). In base since base-lib-1 (base
  `be40da9`): `base:follow` (base-creatures), the LOD and awareness profile, and the item
  kinds (base-items' `treasure.ron`); `Carrier` stays an engine-backed host part and
  leaves this criterion (the owner's L6). base-lib-4: `base:flee` in base-creatures on the
  engine's E4 flee task, running from what last hurt the creature (`base_packs` checks it).
  ladder-on-base: `patina-magpie` names base-items' treasure and base-creatures' follow,
  flee, LOD, awareness and spatial layer, and its e2e loads them (the ground's drops are
  base-items' `base:item_drop`); base's flee runs where the copy only waited. The pebble
  it leaves is the test's own.
- [x] Message styles `base:title`, `subtitle`, `hint` (dec:489-491; B03). base-lib-1
  (base `be40da9`, batch H): in `base-player`, which `base_packs` boots and checks.
  ladder-on-base: base-standins' copies of them, their HUD layer and the frost effects are
  gone; the tests that tell titles or slow a target load base-player.
- [x] A placeable `base:logic/path` (B04); `base:hand_r` on the humanoid model (B05).
  `base:logic/path` is in base-logic (base `be40da9`, base-lib-1; `base_packs` checks it).
  base-lib-3: a build learns sockets from a dependency's `*.model.ron` (K6), so
  `base:hand_r` comes from base-humanoid wherever the base checkout is linked; the examples'
  `assets.txt` keeps the line for the compiler's own tests, which build without it
  (base-lib-4: base-lib-3 had removed it, which broke `grapple`'s `the_rope_builds`).

**What the language must give first:** lists of players and teams (dec:372; FL C01),
maps with team and entity keys (FL C03), screens from scripts (criterion 1).

## 4. The speed targets are measured and met

The targets ([performance-goals.md](performance-goals.md)): about 2-5× native on compute,
5-20× faster than Lua, Python or GDScript, and sub-second hot reload. It now gives each
target's measured figure ([performance.md](performance.md), the slice reports), and says
which are not measured.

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
  GDScript not measured: they are the owner's installs (`sudo pacman -S luau godot`),
  and `bench/run.sh` runs them once installed. perf-speed `115d8ec`.
- [x] Sub-second hot reload on native, measured on the examples: a save reaches live code
  in 92-594 ms headless and 0.46-0.7 s in the game, the watch polling twice a second (the
  file system wakes it since 747); a
  build takes 22-50 ms (s3:233, s4:320, s5:302-303, s6:311, s7:350-351, s8:340).
- [x] Hot reload as a gate: a pinned test on the largest example, native and browser.
  `e2e/manifold/release-gates.sh`, rung crit4: the questbook natively (saves live in
  76–81 ms since 747, 372–500 ms before; the build's, the watch's and the reload step's
  medians gated) and the grapple in the
  browser (saves live in 253–812 ms; the page's own work gated)
  ([performance.md](performance.md)). perf-speed `43df944`, `73d3db8`.
- [x] The compile tiers, decided (747, the owner, 2026-11-22): one tier (Cranelift) for
  1.0; the code watch wakes on the file system. Winch was measured without building it
  (it compiles the examples 1.5–3.3× faster, its code runs 1.06–1.43× slower: about
  14 ms off a save of the largest example); the watch the file system wakes took the
  questbook's save to live from 372–500 ms to 76–81 ms, its part now gated at 23.4 ms
  ([performance.md](performance.md)). It looks every 500 ms only where no file-system
  watcher starts. perf-speed `49d83c8`; rung-18, engine `dcfb453c23` (batch W).
- [x] A run's wall time read at all: the cost ledger's `measured_us` is never set, so costs
  are fuel only (FL D42, T04). Engine D42 (`864347ef3e`, merged with defects-a
  `291e429fb1`): every server-side guest call, label and timer row carries wall time, and
  the AI block sets `measured_us` (`manifold-server-state/src/ai/systems.rs:186-215`); lane-7 (`981d77645d`, merged `a94dd28444`, in bulk-12):
  client tick and frame systems have cost rows, and samples carry nanoseconds, so a call
  under 1 µs counts (`diagnostics/costs.rs`). Wall time is a report; the budget decides
  by fuel. The compiler reads a brush kernel's in `brushes_load` (`83c69e3`).
- [x] The known cost items fixed or accepted ([performance.md](performance.md), "Criterion
  4's cost items"; `perf/cost-items`): quest chapters kept per `revision` (C06, a
  `happened` run −51 to −61%); an item setting's key fetched when it is read (C05, the
  magpie's target call −23%); a client run loading what its body reads (C07, a further rope
  −25%); the write-back's compare eight bytes at a time (C04: a map's index since
  perf-opt-1 `dcd399e`; decoding whole accepted until the engine's E33); C08's loop item
  fixed and the rest accepted with numbers. The engine's 16 cost items (E32–E47) are all
  engine-side, asked in `specs/criterion-4-engine-asks.md`. Item values keeping their ids
  through compares (C05's end state) stays on the later list.
- [x] Cross-mod calls: 1.1 µs native and 2.35 µs Patina to Patina are measured
  (`docs/slice-8-costs.md`); the browser's 0.5-2 µs was a projection. Measured
  (`bench/browser-calls`): Patina to Patina natively 2.09 µs (stores) and 1.57 µs
  (answers) direct, 2.02 and 1.48 µs through a trait; in the browser 19.4 and 14.8 µs
  through the trait, ten times native, most of it in the callee's own entry. The direct
  way doesn't run in browser singleplayer: the page's server never tells baked server
  mods of the player's join (an engine finding) ([performance.md](performance.md)).
  perf-speed `bbc5966`.
- [x] performance-goals.md rewritten with the measured numbers. `docs/criterion-7`: each
  target beside its measure (compute after batch 1, reloads from s3-s8 and s15, calls
  from slice-8-costs.md and the trait-call figure, about 1.1 µs plus the function's
  work), the misses with their causes, and what isn't measured (Luau, GDScript, the
  browser's cross-mod calls and reload, Winch).

## 5. The minimum tools exist

Today a creator has `patina check`, `build`, `watch` (errors at save, the world keeping
the last good build) and `publish` (`crates/patina/src/main.rs:111-137`). The checker
already attaches fixes to its errors (`patina-sema/src/diag.rs:15-43`).

- [x] Errors as you type: the language server's diagnostics (`patina lsp`, the front end
  per edit and `patina check`'s full build once edits stop). tools-lsp `fd67c79`
  (batch A).
- [x] Hover with types and docs, and each name's mod and version (X1, dec:44). tools-lsp
  `fd67c79`; lang-core-1's syntax (nested cases, ranges, `..T`) in batch A.
- [x] Completion and signature help in scripts (Q2, dec:1579-1580): members by the
  receiver's type, cases, asset keys by kind, events after `on`, names; the string
  operations too (batch B). tools-lsp-2 `e522f16`; lists' and maps' operations, and a
  gizmo's names as rung 18 checks them (batch D); a block's events by their short names,
  a block read `as:` a type, `world.block_at`'s two forms, the brain's members and events
  through its need, and host calls' defaults (batch F).
- [x] Completion in data files (Q2, dec:1579-1580): it needs an error-tolerant read of a
  file being typed. Hover and definition in data and screen files are built (tools-lsp-2
  `e522f16`). tools/criterion-5: specified in docs/compiler-architecture.md
  ("Completion in data files") and built in the language server alone: the text before
  the cursor is read as typed into what stands open, walked with the kind's structs, and
  completes a record's unwritten fields, the structs a trait-typed value takes, an
  enum's cases, an asset's keys (inside its quotes too), `true`/`false`, and
  `None`/`Some` (`lsp_protocol`'s `a_data_file_being_typed_…`). Screens are not
  completed.
- [x] Quick fixes as code actions (milestone 1), covering the decided ones: missing match
  arms (dec:261), a bare value into `return` (dec:264-265), wrap in `server { }`
  (dec:1229-1230), add `sync` to a bound var (dec:437), add a block property (dec:857-858),
  move a chance into the timer's header (dec:901-902; not built until 2026-12-01, P0518,
  `night/hints` `69b137c3`), insert the hand-over of a unique
  value (dec:694-695). Code actions built (tools-lsp `fd67c79`, batch A): each fix the
  checker attaches is one. The last two, the missing arms (O1, P0712) and `sync` (C5,
  P0603), in milestone 2 (tools-lsp-2 `e522f16`).
- [x] Interpolations as nodes of the syntax tree, for hover and rename inside text (FL C33).
  tools/criterion-5: a `{…}` of text where a value stands is an `Interp` node of a `Text`
  node, its code parsed in place; the checker types it from the tree, and the language
  server hovers, goes to definition and completes inside text (`lsp_protocol`'s
  `the_code_in_text_…`). Rename, inside text too, is the item below.
- [x] Rename in the language server: a component, or a component's var, renamed in the
  scripts and in the screens that bind it (C5, dec:527: "renaming a var updates the
  screens"). compiler-fixes (2026-12-04, `3eae6f4c`): `textDocument/prepareRename` and
  `rename` (`patina_lsp::rename`). Every name of the mod's own files that goes to the declaration
  follows, a `{…}` in text included, and nothing of the same name that goes elsewhere (a
  local, another component's var, an `upgrade`'s `old.<var>`); a screen's bound paths
  follow, the component's key (`e/game:counter.clicks`, `all(game:score, by: points)`, a
  block's `game:jar--public`) and the var; a renamed var gets `was <old>` so saved values
  load into it (dec:3188). A renamed component says its saved values don't follow (the
  engine's D10), and a `pub` one that other mods break. Anything else is refused with why.
  `crates/patina/tests/lsp_rename.rs`. Not built: brain files' `Script(…)` names (T03),
  and renaming functions, settings, events, locals and types other than components.
- [x] The formatter: `patina fmt [--check]` and `patina_syntax::format::format`,
  `tools/fmt` `02973f7` (3.3 ms per 1,000 lines, idempotent over 155 files), with
  lang-core-1's syntax, in batch A. Rules R1 and R2 as the owner decided them
  (2026-11-21): `tools/fmt-r1-r2`.
- [ ] The studio connection. Built: the development session (`patina watch --dev-mod`,
  live reload on native and browser clients), `/scripts problems`, `/scripts hold`,
  `step`, `resume` and `break on` (engine `manifold-engine/src/script_hold.rs`), and
  brushes through Enki (rung 16, batch C). Not built: the studio itself (the owner's
  Manifold Studio session; FL K06), the inspector's list control (K01) and placed-thing
  picker (K02), renames that follow into brain files (T03), costs per handler,
  hook, timer and stroke (dec:1788-1789), and the problems view's filter (K05).
  Left to the Studio (tools/criterion-5). What it would need of the compiler: the
  language server as its connection (a browser studio implements `patina_lsp::Mods`
  over its own files, a native one runs `patina lsp`); rename into brain files'
  `Script(…)` names (T03; the typed bodies and screens' bound paths are built,
  compiler-fixes); costs read back
  to their source through the debug section's labels, once the engine measures wall
  time; and the settings' parts the build already declares (`<mod>:<component>--settings`)
  for the inspector's list control and picker (K01, K02). The problems view's filter
  (K05) is the studio's alone.
- [x] The build checks a mod's `[permissions] uses` against the calls it makes (FL C09):
  today a forgotten permission fails in the game. tools/criterion-5: P0445 at the call,
  naming the node, with a quick fix that adds it to `mod.toml`. The host's prelude marks
  what always needs a node (`needs "item.give"`; `when owner` for `world.spawn`'s
  `entity.others`), and a block's property write needs `build.state`. Left to the
  engine: nodes a call needs in some runs only (`build.act-as-player`, `look_at`'s
  `entity.others`, `container.access`, a gift's lift) and the script host's nodes a
  game module holds without asking. The engine's host description names no node per
  function yet: once it does, the prelude's marks can be checked against it.

## 6. Outside creators have built real things without compiler changes

Nobody outside the project has written Patina: all 18 test mods and 28 example scripts are
in-house. The criterion is met when outside creators ship real mods and a release cycle
passes with none of them needing a compiler change; the owner sets how many creators and
how long.

- [ ] The name cleared, or a new one chosen (README: a working name, not cleared as a
  trademark; keep the repository private).
- [x] The engine work landed: `claude/patina-slice` into `next` (FL O01): #583 (2026-11-21,
  host support for rungs 8-18 and the final list's defect batches A-K) and #587 (2026-11-22,
  bulk-17's wide handler mask and bulk-18: `internal fn`, upgrades across parts, the ladder's
  asks, the settings cache, and the queue fixes). Main `4b8603e` is verified on `next`'s slice
  `30485c3c28`.
- [x] Enki's `claude/enki-patina` into Enki's `next` (FL O04): merged as Enki #10 (`480bfd1`,
  2026-11-23).
- [ ] The rungs played in the game: none of rungs 8 to 16 has been launched (FL O02).
- [x] The top defects fixed before strangers meet them: the final list's ten to do first
  (D01-D15, D27, D36, D38, D40, D42, D67, D68), several in progress tonight.
  top-defects (defects-j, `8adef52`, `effd3b3`): all 22 fixed, each with its test (the lane's
  status report): the compiler halves of D01 and D11 in batch U, D08 closed by audit, the
  rest earlier.
  Verified in batch U: patina-lang `619fe8c` on bulk-20 `4456b2f4eb` (the engine in the queued PR #593): the suite, the e2e and the release gates green.
- [ ] A toolchain a creator can install: a released `patina` binary, and publishing without
  cargo, Node, jco and Chromium on the creator's machine (FL T02).
  - Built locally (2026-11-21, `tools/creator-toolchain`, [install](install.md)):
    - an archive per platform (Linux, Windows) with `patina`, the engine's packer and the
      SDK's host bundle;
    - install scripts that check every file;
    - an installed `patina` needs no engine checkout or cargo.
  - The engine's packer transpiles in process (E-a, engine branch `patina/creator-toolchain`):
    no jco or Node for the bundle.
  - Ready to release, not released (2026-11-22, `tools/release-prep`, the owner's Q2 and Q3):
    - both archives built from one commit (Linux and Windows x86_64);
    - `SHA256SUMS` signed with an `ssh-keygen -Y` key kept on the release machine; its public
      half is in `install.sh` and `install.ps1`, which verify the signature before installing,
      and install from a hosted release folder with `--from` (`-From`);
    - the hosting layout for `docs.manifold.quest/patina/<version>/`, staged locally
      (`tools/release/stage-site.sh`), with the Caddy route the docs site needs
      (`tools/release/hosting/`);
    - `tools/release/publish.sh`, which would upload it: never run, a dry run by default;
    - `tools/release/test-release.sh`: staging, signing, installing, and refusing tampering.
  - Waits on the owner:
    - publishing, with the name (Q8);
    - where the parity gate's browser half runs, so Chromium leaves the creator's machine (Q1).
- [ ] A creator's guide on the public modding docs (`docs.manifold.quest`). The engine's
  `docs/publication.toml` publishes no Patina page.
- [ ] Criteria 3, 5 and 7 met, so a creator meets the language through its tools, its
  library and its reference.
- [ ] A log of every compiler change outside creators asked for, so the release cycle with
  none can be shown.

## 7. The language is written down as a reference, with a promise about change

The [reference](reference/README.md) says what the language is, without history, and its
[error catalogue](reference/errors/README.md) every code; [decisions.md](decisions.md) is
the design record, by topic, with history; [grammar.md](grammar.md) the syntax;
[limits.md](limits.md) what a script meets today. A promise about change is drafted for
the owner ([reference/change.md](reference/change.md)).

- [x] A language reference: every construct, type and rule as it is, without history,
  each with an example that compiles. reference-1 (`f9f7b36`): `docs/reference/`, its
  examples compiled by `patina-db`'s `reference` test; batch G added blocks-1's,
  creatures-1's, I5's and I4c's rules; batch H screens from scripts, client code's looks
  and requests, a brain's style and tag memories, and keys in a namespace and needs
  across mods.
- [x] grammar.md complete: it stops at rung 7 (no traits as values, lists, closures,
  ranges or timers; FL C38). reference-1 (`891d8f7`), from the tree parser.
- [x] limits.md current: its header still says rung 12 and the engine at `97dc000041`
  (FL C39). reference-1 (`f6ef04b`) and batch G: header, and a "Decided, not built yet"
  section with each code. C39's `@key == victim` line and a test's stale P0407 comment
  are left.
- [x] Every error code (P0xxx) explained in one place, with its fix. reference-1
  (`b73fcf0` and the pages before it): `docs/reference/errors/`, one entry per code with
  a failing example and the fix, held to the compiler's codes by the same test.
  fix/reference-contradictions (2026-11-20) mended the words and quick fixes the
  reference found wrong (P0306, P0324, P0328, P0405, P0508, P0806, P0853, P0946), made
  P0470, P0471 and P0812 come first (P0471 and P0812 now have examples), and fixed P0990
  on a failing call's `Entity` success; decisions.md's stale lines are corrected and each
  decided rule the compiler refuses says "not built yet" beside it. Batch H gave P0328's
  second meaning (`if let` naming the wrong type) its own code, P0331, and wrote
  items-screens-1's P0862-P0870: 331 codes.
- [x] The language notes still owed (FL C40). Written: block screens and `pub fn` callers
  (still open), `settings_changed`'s value, `wait 0s` against a `0s` race arm, the
  trait-call figure (performance-goals.md). Then still owed: late wakes, an out-of-fuel
  task cancelled, a divergence's effect order. `docs/criterion-7`, each read from the engine
  at the slice `cf51a64ea5` and written into the reference with an example its test
  compiles: late wakes (waits-and-tasks.md, "Away, then back": one wake at the first
  tick back, no catch-up, the first written of a late race's passed time arms wins),
  a failed or out-of-fuel resume (waits-and-tasks.md, "When a resume fails": undone to
  its wait, resumed once more on fresh fuel to run its `defer`s), and a divergence's
  effect order (events.md, "Predicted handlers": synced writes first, then calls in
  order); decisions.md cites the engine for each. Block screens are decided from the
  code (`on:` the block, not built, P0869); `pub fn` callers stay open, since the
  engine passes the caller's mod (`plugin-calls.wit` `caller`) and nothing in the
  language reads it.
- [x] The README's status current: it says "sixth slice running". reference-1
  (`f9f7b36`).
- [ ] A promise about change: what a new compiler may and may not break (source, built
  mods, saves, paused calls), how long a deprecation lasts, and how mods built by an older
  compiler keep loading. Drafted for the owner: [reference/change.md](reference/change.md)
  (reference-1 `f51a881`), with its questions. Today only parts exist: wait ids and layouts survive a newer
  compiler (dec:541-558), saved state follows O5 (dec:1663-1680), and a mod's own interface
  versioning is decided and unbuilt (X6).
- [x] The provisional calls of criterion 1 confirmed and marked final in decisions.md.
  The owner accepted every one as final on 2026-11-20; each now reads "decided by the
  owner, 2026-11-20, accepting the provisional call" (docs/provisional-final), and the
  list the owner reviews for exceptions is `PROVISIONAL-CALLS.md` in the review folder.
