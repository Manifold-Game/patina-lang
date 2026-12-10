# Verification, 2026-12-04: what the proofs and the conformance programs found

Items 1 and 2 of the verification plan, run on `lang/combined-tonight` (round 2 merged).
Item 1 gave every entry of [decisions.md](https://github.com/Manifold-Game/patina-manifold/blob/HEAD/docs/decisions.md) a proof, read against the tests
by five auditors that did not build what they checked; the counts are
[decision-proofs.md](https://github.com/Manifold-Game/patina-manifold/blob/HEAD/docs/decision-proofs.md). Item 2 wrote each decided sketch of the
sketchbook out whole in [conformance/](https://github.com/Manifold-Game/patina-manifold/blob/HEAD/conformance/README.md); the ladder is
[ladder.md](https://github.com/Manifold-Game/patina-manifold/blob/HEAD/docs/ladder.md). The auditors' notes per entry are under "Audit notes" below.
Each finding here is the auditors' or the conformance writers' claim, checked by the
compiler where a program shows it; read the cited test or program before acting on one.

## The numbers

- **Decisions (646 entries):** at the audit 298 wholly proved (46%), 20 with a part not
  built, 8 with no code to test, 320 with a part no test was found for: 279 of them partly
  proved, 41 with nothing proving them. After the overtaken entries were settled the same
  day: 309 proved, 17 not built, 8 no code, 312 with an untested part. 1,710 test citations, 278 error codes, 64 ladder entries.
- **Conformance (114 folders, 117 decided sketches):** the ladder went from 28/27/36/27
  to 170/177 parse, 146/176 check, 63/63 designed mistakes, 129/176 compile. C5, E7 and
  X7 have no code to write out.

## Compiler gaps: a decided construct the compiler refuses, not marked not built

Each is a failing conformance program (kept failing on purpose) or an auditor's finding.

- `?.` reading a value (`x?.players`, `foes.first?.Health.current`): P0908, only a call
  that gives nothing is taken. F11, T8, X5.
- Comparing an enum's value-less case when other cases carry values (`reason == .gone`):
  P0903. A3.
- `ItemStack.split` and `merge`: only amounts have them. A6; decisions 1236.
- A block's `needs storage: Inventory` and `drop_all()`. B3.
- A var typed by a component (`var hill: Zone?`, even the mod's own): "there is no type".
  M1. `Prefab with Zone` naming a dependency's component. M1.
- `sync(Party) var`. M6.
- `team.tell`; `world.tell(…, for:)`; base's `Zone.tell(as:)`. M7; decisions 542/583.
- A world component's hook in a brain file, `Script("world.X.fn")`: P0484. H2; decisions
  2180.
- `Check(Script(…))` in quest data: no type `Script` in data. Q1; decisions 3392/3424.
- A data struct from one positional value (`Every("1d")`). Q6, Q1.
- A mod's struct named like a host type hides the host's (`Loot` hides `Loot.roll`). Q5.
- A `was` old name refused when a dependency has a struct of that name, against X1's
  "the mod's own names win". Q7.
- A bare name two dependencies share resolves silently to one of them (no error). X1.
- `entity.Freezable?.f()`, a trait asked of an entity in an expression. X3.
- `pub let` doesn't parse; reading a dependency's setting gives a misleading message.
  X4.
- `pub` before `block`: another mod can't name a block type. X5.
- No overloading by label: a deprecated `reset()` beside `reset(hard:)`. X6 (nothing
  decides overloading; the sketch assumes it).
- Maths functions (`sin`) don't exist, though P7 decides deterministic maths. P7.
- A rate of an angle over time (`180deg/s`, `0.5turn/s`): P0902. D10.
- `Part.turn` needs `ease:`; the decided sketch and the reference leave it out. D16.
- A `with` type list swallows the next parameter (`target: Entity with Effects, for
  length: time`), so it can only be the last parameter. F5, F16.
- `Entity with Brain` is refused (no component `Brain`). F12, F13.
- `f(x ?? return)` doesn't parse (`exit_expr` doesn't stop at `)`). Found writing A-sketches.
- A struct's fields on one line with commas doesn't parse in the tree parser. Q2.
- A brush of only `fn mask` "paints nothing" rather than P0953. E3.
- A call through a trait inside `server { }` in predicted code is refused (P0849); the
  owner decided it is allowed (decisions 2512, 2026-12-04).
- `examples/assets.txt` still has the stand-in socket line `socket base:hand_r`, which
  decisions 3178 says is gone (sockets come from the dependency's models).
- Smaller: B8's `div`/`round`/`floor`/`ceil` help is missing on P0301 (D17); writing
  another mod's `pub var` gives a generic message (X4).

## Decided and not built, the entries say so (confirmed)

`import` and `import … as` (D6, X1, P0101); type aliases (F12, F13, F16); a `for`
filter `x: T with C in …` (M8, decisions 1488); `.Name?` on components (C2, P0229);
`pub var` opting out inside its own mod (C3); `sync(viewers)` (C4, P0406); sending an
`Area`/`BlockPos` (decisions 1970); hover and completion inside a block definition
(2149, 2158); function renames into brain files (2194).

## Decisions the code or later decisions overtook: settled

The owner confirmed every change on 2026-12-04, and decisions.md now says each:

- **Brought up to the code:** ranges as values, with a step, counting down (1496);
  distances, speeds and rates in text as number and unit (685); data text keyed and a
  live countdown, the time of day built (689, 702); trait values and things crossing mods
  (1429, 2706); trait events carrying values and what a trait's signature takes (3073,
  2910); an unmarked trait function computing only, C16 (2209, 2332); a `sync(owner)` var
  read on its owner's machine (2416); components on items (2536); quest titles as `text`
  (3447); `upgrade` in an item (3689); `pause_path` reached (2316); the camera's mode
  (472); not-built notes that were stale (68, 113, 1891, 2853, 2900, 2905, 2922, the X1
  note on qualifying, 3031, 3356); a function rename into brain files marked not built
  (2186); `.Component?`'s code P0229 (109, 269); "might be gone" (1277); the stand-ins
  and the superseded B6 entry marked replaced (419, 427, 1825); 2686 and 2719 told apart.
- **The owner's choices where code and decision disagreed:** auction listings stay
  `sync(viewers)`, not built until the engine has it (519); a task whose wait changed on a
  reload fails without running its `defer`s, as built (2225); a trait call inside
  `server { }` is to be allowed, a compiler gap (2512, below); `has_tag` is refused in
  predicted code, where `tags.contains` is the one spelling (2375).

## Built, but nothing tests it

Error codes no test or expected mistake names (only the reference's examples, if
anything): P0820 (the O4 refusal decided today), P0865, P0507, P0509, P0831, P0837,
P0839, P0840, P0843, P0960–P0965, P0967. The release-gate tests for hot reload
(`reload_load`, `browser_reload`, `compile_tiers`) and `browser_grapple` are
`#[ignore]`d: they run on demand only. Quest options (visible, optional, repeat,
auto_claim, Choice, Loot) have no test or example. `.name` (1041) has no test.

## Not in this repository, or a Studio's

The `/scripts hold`, `step`, `resume`, `break on` commands (3824; in the engine), a
studio's per-handler costs (3832, 1594, 1743), the editor's colouring of enum values
(306: the language server has no semantic tokens), the per-dependent "uses" list of an
interface (2818), gizmo hosting in an editor (3307, 3382, 3385), the `0..list.count`
and never-waiting `while` warnings (1480, 1503).

## Audit notes

The five auditors' notes, per group of sections, as written:

<details><summary>g1: Files and names to Time and waiting</summary>

### g1 findings (docs/decisions.md lines 11-515, 1036-1186)

#### STALE

- 68: says a handler of another mod's `pub` event is "recorded and not built" because no script can name another mod's component. Now built: crossmod.rs `d_a_mod_not_under_deps_gives_no_event_to_hear`, `d0_a_dependencys_trait_event_is_heard_through_needs`, and e2e `needs_across_mods.rs::a_component_needs_another_mods_and_hears_its_event`. This is the only check_tsv complaint (no not-built item given on purpose).
- 113 (partly): reading another entity's var is built (tower_defense.rs `another_entitys_var_is_read`); reading a needed component's var is still refused (P0909, check.rs), so not-built kept for that part.
- 109 and 269 (partly): `.Name?` is built for pub traits (crossmod.rs `t_a_dependencys_trait_is_asked_of_one_entity`, worlds e2e `crypt.WorldWatch?.mark()`); on components it is refused with P0229, not the codes the entries name.
- 472 (text out of date, no "not built"): camera mode is now read (reach_camera.rs `the_mode_is_read_as_the_engine_writes_it`).
- 1157 (partly): the compiler reads an entity's owner through `patina.host.entity.owner` (tower_backend.rs `an_owner_is_read_only_where_it_is_asked`); whether the engine rows supply it is unverified.

#### UNBUILT

- 306: enum values coloured in the editor. The LSP has no semantic tokens; lsp_protocol.rs `the_protocol_rules_hold` asserts `textDocument/semanticTokens/full` is unknown (-32601).
- 419: the stand-ins it describes (Team red/blue, Zone.only_team in the prelude, patina-koth scoreboard.pta) no longer exist; superseded by base_teams/base_zone e2e tests.
- 427: Cooldown and Effects stand-ins in tests/mods/patina-frost are gone (only frost_staff.pta).
- 137: an unset setting's read fails with "the setting isn't set: pick its placed thing in the viewport" (patina-manifold/src/world.rs:1207), which does not name the setting as the entry says.
- 1041: `.name` on an enum value is built (patina-ir lower.rs display_name) but no test reads it.

#### DOUBTFUL

- 16: the compiler refuses engine structs (Body) and traits too, broader than the entry's not-built text.
- 177, 230, 314: part of the proof rests on reference.rs `every_example_in_the_reference_compiles` (catalogue examples with `fails=` codes), not a dedicated test.
- 229: the `++` refusal is tested only in the recognising corpus parser (parser.rs / lib_test.rs), not the compiler's tree parser.
- 151: emit timing (events after the run, not inside the call) has weak evidence.
- 85: the timer interval re-read proof (timer_system.rs) is indirect.
- 325: creatures_check.rs `failed_is_failed_other` only checks that it compiles.
- 117: enemy.pta uses `by.owner?.CoinPurse?`, a component `.Name?` that check.rs refuses (P0229); the ladder lists every example as pass regardless.

#### Contradictions

- 54 vs 56: 54 says imports use `import`; 56 relies on qualifying or renaming through it. The tree parser has no `import` (only the recognising parser does), so both are unbuilt.
- 109: names P0212/P0327 for `.Component?`; the compiler gives P0229.

#### Counts

- Entries: 130
- Proved (at least one test, error or ladder item): 124
- With not-built items: 11 (16, 54, 56, 109, 113, 169, 221, 269, 410, 1053, 1157)
- With no-code items: 5 (54, 173, 195, 354, 380)
- With untested parts: 55
- No proof at all: 54, 173, 354, 380, 1041

</details>

<details><summary>g2: Networking and UI to Maps</summary>

### g2 findings (decisions.md: Networking and UI, Records, Things that can't be copied, Lists, Maps)

#### STALE

- 702: "Not built: a live countdown on a screen (E4)" is built: e2e/manifold/tests/screens_text.rs::a_screen_counts_down_on_the_players_clock (the player's clock alone moves `Until`), crates/patina-manifold/tests/src/screens_test.rs::a_countdown_counts_down_to_a_moment (P0605).
- 702: "Not built: ... data text keyed" is built (data-text-keys): crates/patina-db/tests/data_text_keys.rs (a_mods_data_words_are_its_catalogs_keyed_by_their_words, with_data_words_a_text_field_is_the_engines_message, with_component_words_a_text_setting_is_the_engines_message), e2e/manifold/tests/data_text_keys.rs. Still not built: a time of day for each reader (A8 makes it HH:MM for all).
- (not stale) 1307: string indexing (`s[i]`) is still not built, true (crates/patina-sema/src/check.rs:6562 refuses it "in this compiler yet").

#### UNBUILT

(1429 and 685/689 are entries whose text is overtaken by later work, not missing code.)

- 519: `sync(viewers)` is refused: P0406 at the declaration (owner_vars.rs::an_owner_s_var_is_read_and_the_rest_is_still_refused asserts it; docs/reference/errors/p04.md P0406 "no other is built yet"). 667 agrees (waits for blocks and entities together), so 519's auction example can't be written today.
- 542 / 583: no `tell` or `open_screen` on a zone, and no `Team.tell`: the prelude (crates/patina-manifold/prelude/manifold.pta) has `Player.tell(message)` (no `as:`), `World.tell(message, as:)`, and `open_screen` on Player, Team, World only. So `as:` on a player's tell and a team's/zone's tell are not built; styles an experience adds aren't either (`enum Style { chat, title, subtitle, hint }` is fixed).
- 536: "deleting or un-syncing a bound var is an error in the script": the build reports it in the screen file (counter.rs::a_hud_binding_to_an_unsynced_var_is_an_error_in_the_screen asserts `file == assets/ui/hud/counter.ui.ron`, P0603).
- 685: "a distance, a speed, a rate ... stay P0328": no longer so; C11 (2026-12-04) put quantities in text as number and unit (text_per_reader.rs::a_quantity_reads_as_its_number_then_its_unit, floats_and_times_are_written_for_the_reader accepts `{d}` of 3m in a tell). Only a bool and text-into-string stay P0328. Entry 583 already says the new rule; 685 contradicts it.
- 689: "a text setting and a data file's text are shown as written for now": superseded by data-text-keys on an engine with `data_words`/`component_words` (data_text_keys.rs); shown as written only on an engine without them.
- 1236 "Stacks `split` and `merge` and keep their counts": the prelude's `ItemStack` (crates/patina-manifold/prelude/manifold.pta:529-633) has `kind`, `count`, `mint`, `burn`, but no `split` or `merge`; the compiler's `split`/`merge` (check.rs `amount_op`) are on amounts only. Only amounts split and merge in scripts.
- 1429 (a mod's own generic functions): "A `pub fn` taking a trait value can't be called by another mod, and the compiler says so" no longer holds. lists-seams S3 lets one cross: crates/patina-db/tests/crossmod.rs::s3_trait_values_cross_a_call calls a dependency's `pub fn goal_of(t: Goal)` with a struct and asserts it works (e2e/manifold/tests/crossmod.rs::trait_values_cross_a_call too). The refusal is gone, not missing; the entry text is stale.

#### DOUBTFUL

- 618: P0865 (a record not sent from client code) is named by no test; cited through crates/patina-db/tests/reference.rs::every_example_in_the_reference_compiles, which compiles docs/reference/errors/p08.md's `fails=P0865` example.
- 524: "synced values notify clients when they change" proved only as change reaching a viewer's machine (lang_core_2 e2e) and `Replicated { mode: OnChange }` in decls; no test of a change notification as such.
- 526: "scripts never push to the UI" is an absence; only the binding half is tested.
- 580: `player.online` is only compiled (quests_data.rs, the questbook ladder script); no test reads its answer.
- 652: a summary entry; each cited test is the named feature's, not this entry's own.
- 677/694: the `text` var as the engine's message is shown by its List kind and the literal's key in its bytes; the `Text` role is asserted only for a setting.
- 699: "in text a span fixed when sent" rests on floats_and_times_are_written_for_the_reader (a `time` accepted in text), not on a countdown's value.
- 709 (HUD value is a client component's var): the claim that "the screen check accepts it" is shown only because the e2e mod `tests/mods/patina-input` (HUD `Bind("me/patina-input:sight.frames")`) builds. No unit test asserts the screen check accepts a client var.
- 819 (the move happens at the call and stays): `feet_become_the_eye_in_one_move` shows the move is asked during the run and the place comes back at once. Nothing tests that a later failure of the run leaves the move in place.
- 869 (notice): `e2e perms.rs` only asserts the frame put up the notice and carried on. It does not check what was shown, that it is translated, or that server code is refused.
- 876 (protected areas): the e2e protects one sphere (centre and rim protected, corner of its bounds not) and lets it go. The script re-protects the same area ("replaced, not added"), but the test asserts nothing that tells replace from add. Columns are only checked to build (`protect.rs`).
- 1013 (a screen compares numbers): only `Ge` and `Lt` are exercised (e2e screen_rows, through the engine). `Ne`/`Le`/`Gt`, "a side with no value is false" and "a non-number pair is false" belong to the engine and have no test in this repository. Marked untested.
- 1220 (a component var may be a place or a struct of plain values that may be missing): the struct case is proven only by its declaration (lang_core_1 `var spot: Spot? = none` declared as a record with element defaults). The place case is proven by save and restart (e2e areas, `Area?`/`BlockPos?`), and grapple.pta's `sync var anchor: Vec3?` is on the ladder. Nothing saves and loads, or syncs, an optional struct var end to end.
- 1196: `==` and saving inside a map are proven. Syncing a struct, and the inspector's form for it, are not.
- 892: the e2e checks that `stat` gives `none` for an entity with no such stat. "A key the game has no stat of fails the run" has no test.
- 1205: recorded as no-code (guidance on when to use a struct and when a map, with no behaviour of its own).
- 1343 `upgrade(old)` can't read an older list, map or thing var: the ledger feeds the upgrade only plain-typed and enum fields (crates/patina-db/src/lib.rs ~1500, `ledger_type`), so `old.list_var` would get P0963 "no earlier version ... saved a var", which is words but not words about lists. Only the optional-var case is tested (lang_core_1.rs::an_upgrade_cant_read_an_optional_vars_older_copy); left untested.
- 1268 zero amounts: proven only through the auction's fee of round(9 * 5%) = 0 (e2e auction nothing_is_made_or_lost, "9: none burned"); mint/take of 0 and "merging into it fails the run" have no test.
- 1255 the e2e two_buyers_on_one_tick is two buyers of ONE listing (one succeeds); the entry's "two buyers paying the same seller in one tick both succeed" is not what it shows. Cited for the drafts' at-the-call check only, with the claim left untested.
- 1237 base's `Coins`/`CoinPurse` live in manifold-base; the e2e auction runs on base-items' coins ("amount base:coins"), which is the only evidence here.
- 1293 synced list "sent as its value": screen_rows test proves the declared shape (engine List of records in the owner part), not the send itself.
- 1376: the 257th-cell e2e asserts the problem "the entity holds as many cells as it may", which doesn't name map entries as the entry says; "a cell holding less than its row" and "a row shows a stack's kind and count, coins as 0" have no test.
- 1388: "a part none of whose vars the run wrote is left as it is" is proved through a call onto another entity (access.rs), not a handler's own run; the "written back from its first changed row" half rests on lang_core_4's gone-entity test (the row before keeps its stale handle), since auction_backend's write-back test's bytes would match either way.
- 1401: only a float key is tested as refused; struct, bool and text keys are not. `==` on a map is proved through a struct holding one and a list of maps, not a bare `m == m`.
- 1364: teams as keys are proved only by a mod that declares `[Team: int]` building (x4_calls.rs::a_pub_fn_of_a_team_is_no_hook).
- 1455 (two trait parameters) and 1452's "a function that waits keeps the generic itself": no test; the code (crates/patina-sema/src/instances.rs) implements per-parameter copies, but nothing exercises them.

#### Counts (141 entries)

- Proved (at least one test, error or ladder entry): 133
- Not built, all or part: 4 (702, 957, 1307, 1368)
- No code: 2 (797, 1205)
- With untested parts: 80
- No proof at all (only untested): 5 (692, 697, 844, 1343, 1455)

Expected checker complaints: none (702 is STALE in part but keeps a true not-built item, a time of day for each reader).

</details>

<details><summary>g3: Counting to Debugging (Loops, Blocks)</summary>

### g3 findings (decisions.md: Counting, Loops, Timers, What a request carries, What client code reads, Top-level functions, Blocks, Gameplay patterns, Debugging)

#### STALE (the entry says "not built", but it is built)

- Line 1891 ("**Not built yet:** items held in a block component (E3(c)). Ticks, an interval following its setting, `Loot.roll` and `needs` on a block are blocks-1b's, and `wait world.fill` is world-fill's..."): everything it lists is built now.
  - Items held in a block component, built by block-cells on 2026-12-04: `crates/patina-db/tests/blocks_1b.rs::items_and_coins_a_block_needs_are_kept_in_its_cells` and `e2e/manifold/tests/crops.rs::a_broken_jar_gives_part_of_what_it_held_and_drops_the_rest`. Line 2033 ("E3's items held in a block component since block-cells") already says so.
  - Ticks: `blocks_1b.rs::a_block_timer_in_ticks_is_the_engines_count_of_ticks`. Fill: `crops.rs::a_fill_is_waited_for_and_gives_its_count`. Per-state looks: `crops.rs::a_states_looks_follow_the_property_its_script_changes`.
  - The check script complains about this line, as expected.

#### UNBUILT (the entry reads as built, but it is not)

- 1480: "the studio warns about `0..list.count`". Neither `patina-sema` nor `patina-lsp` has such a warning. The only `.count` special case is the `>`/`==` fix in `check.rs` `is_count`.
- 1503: "The studio warns about a `while` that never waits." The only diagnostic is P0821, an error for a loop whose condition nothing inside can change. A `while` that can end but never waits gets nothing (`tower_defense.rs::a_loop_that_can_end_is_left_alone` asserts no diagnostic).
- 1496: "A range is written only there: as a value, with a step or counting down it is refused with words". Counting (1474) and lang-core-1 contradict and replace this. Ranges are values in locals, `in` and `random(in:)`, and `step` and `down_to` are built (`ranges.rs`). The 2026-11-14 decision was overtaken but never marked as replaced.
- 1771: "Engine note: a handler that opens with a check reading only the world can be checked once per type, with its timer paused." Nothing in `patina-sema`, `patina-ir` or `patina-manifold` does this. It is worded as "can be", so it may be meant as a later option.
- 3824: `/scripts hold`, `step`, `resume` and `break on`, with the `dev.scripts` permission. Nothing in this repository implements or tests them. They may be engine-side, which can't be checked from here.
- 3832 and parts of 1594 and 1743: the studio's cost display. No studio in this repository shows these costs.

#### DOUBTFUL (the proofs may not cover the claim)

- 1491: the only test (`maps.rs::a_loop_reads_the_map_it_began_with`) is about a map. Nothing tests a list changed, or entities despawned, while a loop goes over them. `waves.pta`'s `clear()` only compiles; no test runs it.
- 1550: every P0820 refusal is in `check.rs`, but no test or expected mistake names P0820. P0492 is tested only for a brain's task doing `wait until`, not for an event wait.
- 1644: the pointer and non-modal screen rule is engine-side. `reach_pointer.rs` only decodes the `over_view` bit.
- 1724: "a write the engine refuses fails the run in the engine's words". The e2e proof (`beltworks.rs::a_mod_without_build_state_is_refused_at_the_line`) is a permission refusal, not a refusal of the property's value.
- 1825: this entry is mostly history, replaced by 1814. The test proves only that refusals arrive at the call.
- 1834: `a_reward_is_received_and_nothing_is_no_call` covers receiving an empty stack, not `ItemStack.mint` of 0.
- 2147: "the rest of a state stays the engine's" is shown only by a good definition with light, a model and loot passing. No test shows a bad light value going unchecked.
- 1566, 1568, 1570: the e2e tower tests show the towers' shots spread apart and keeping their interval. They don't show that the spread is seeded.

#### Counts (137 entries)

- 67 fully proved: only test, error or ladder items.
- 4 have a not-built item: 1488, 1970, 2149 and 2158. All four are still not built.
- 3 have a no-code item: 2036 and 3813 are no-code only, and 2093 also has a test.
- 63 have untested parts. 14 of them are only `untested`: 1550, 1558, 1561, 1644, 1771, 1889, 1962, 1966, 1968, 2078, 2091, 2126, 3824 and 3832.
- 1 STALE (1891) and 6 UNBUILT (1480, 1496, 1503, 1771, 3824, 3832).

</details>

<details><summary>g4: Creatures to Still open</summary>

### g4 findings (creatures, input and prediction, quests, saved state, items, speed, still open)

#### STALE
None. The one entry that says "not built" (2194, renaming a function does not update brain files) is still not built: lsp_rename handles vars and components only.

#### UNBUILT (decisions describe it as settled, the code lacks it)
- 2180: a world component hook `Script("world.…")` is refused with P0484 "isn't built in this compiler yet".
- 3392/3424: `Check(Script(…))` quest tasks: Script(...) is handled only in brain files (patina-sema/src/brains.rs), no quest test or example.
- 3424 (Q6): visible / optional / repeat / auto_claim / Choice / Loot are not exercised (Visible is declared in examples/scripts/11-questbook/quests.pta and unused).
- 2186: shared and parent brains checked per creature: nothing mentions parent brains.

#### DOUBTFUL (contradictions or weak proofs)
- 2186 says a rename updates brains and scripts, 2194 says function renames into brains are not built.
- 2209/2332: a trait call counts as a change, but creatures_check.rs::a_score_calls_a_trait_function_that_isnt_marked_acts admits an unmarked trait fn.
- 2225: the engine stops a mismatched task on old code so its defers run, but creatures_reload.rs::a_task_whose_wait_changed_fails_and_says_why asserts the defers do not run.
- 2316: Brain.pause_path is said left out, but reach_path.rs uses it for follower.pause().
- 2375: has_tag called the older spelling, yet p6_server_only_reads_are_refused_in_predicted_code_outside_a_block refuses entity.has_tag in predicted code.
- 2416: reading a sync(owner) var is said refused, but rope.rs::a_var_only_its_owner_has_is_read admits it.
- 2512: server { } has ordinary server powers, but freeze.rs::predicted_code_and_the_world refuses trait calls (P0849) inside server { }.
- 2536: components on bodies only is stale (items carry components).
- 3447: titles are string until C11, but data_text_keys shows text titles.
- 3689: an upgrade in an item is said refused, but items_behaviour::an_items_upgrade_is_declared_for_its_parts builds one.
- 3843: proof is rope_load::ropes_in_view, an indirect gate for C07.
- 3863-3877: the release-gate tests (reload_load, browser_reload, compile_tiers) are #[ignore]d and run only on demand.
- Codes P0507, P0509, P0831, P0837, P0839, P0840, P0843, P0960-P0965, P0967 are proved only by reference.rs::every_example_in_the_reference_compiles.

#### Counts (130 entries)
- proved (at least one test, error or ladder item): 120
- not-built: 1 (2194)
- no-code only: 3 (3858, 3891, 3909)
- untested only, no proof: 7 (2235, 2316, 2360, 2577, 2642, 3798, 3855)
- entries with untested parts: 70

</details>

<details><summary>g5: Mods working together, Editor code</summary>

### g5 findings: Mods working together, Editor code (docs/decisions.md 2667-3388)

Repository: E:/manifold-worktrees/patina-combined (read only). 108 entries.

#### STALE (the entry says "not built", but it is built)

- 2853 (a thing kept): "a thing as a struct's field or a map's value" is built:
  crates/patina-db/tests/lang_core_4.rs::a_thing_is_a_map_s_value_and_a_struct_s_field and
  a_gone_thing_drops_out_of_a_kept_map. The other half (a thing whose offering mod is no longer
  loaded reads as kept and fails at the call) has no test and looks still not built.
- 2900 (call-each "is not built"): built by lists-seams S6,
  crates/patina-db/tests/crossmod.rs::s6_a_loop_of_trait_calls_is_one_call_each and
  e2e/manifold/tests/crossmod.rs::a_loop_of_trait_calls_is_one_call_each.
- 2905 (batch call and bulk read "to be built ... not built"): both built: S6 above and S7,
  crates/patina-db/tests/bulk_read.rs::a_closure_reading_one_var_reads_it_for_every_entity_at_once,
  e2e/manifold/tests/bulk_read.rs::a_bulk_read_gives_what_reading_each_would.
- 2922 ("`mod.Type` names a dependency's type (not built yet, P0609)"): built,
  crates/patina-db/tests/freeze.rs::a_dependencys_type_may_be_named_by_its_mod (`base.Reason`
  builds; P0609 is now "two dependencies both have a type by that name").
- 3031 ("Not built: a list or a map in an event's values or a trait's call"): built by X4 (b),
  crates/patina-db/tests/x4_compound.rs::b_a_traits_calls_and_events_carry_lists_maps_things_and_trait_values
  (the entry right after, 3039, says so).
- 3356 (brush code): "`fn mask` is not built (P0953)" is stale: a cell brush's own `fn mask` is
  built (crates/patina-db/tests/brushes_build.rs::a_brushs_own_mask_narrows_where_it_paints) and
  P0953 now means "an `on stroke` brush has a `fn mask`". "List indexing ... not built yet
  elsewhere (P0918)" is stale too: game code indexes lists (`shelf[0] ?? 0` in
  e2e/manifold/tests/crossmod.rs::a_trait_call_and_its_event_carry_lists_maps_and_things; P0918's
  catalogue example is a component's `prizes[0]`). Still not built: a mask of its own for Enki's
  masks, which stay Lua (no `mask` item in the grammar).

#### UNBUILT (the entry reads as built, but it isn't, or apparently isn't)

- 2818: the interface is said to give, for each `pub fn`, "what it reads and changes"; the surface
  marks only `// waits`, `// computes only`, `// predicted` (grade_test, crossmod D0). No
  dependent-package "uses" list and no development-session swap of dependents together found
  (crates/patina/src/driver.rs has nothing of the kind).
- 3307: `handle.point/arrow/box` are not built (3374 says only `handle.arc` is), and nothing
  shows a gizmo in an editor or drags it (3366: nothing calls the kernel until the Studio).
  3382 and 3385 (arc frame, draw per editor tick) likewise have no host that runs them.
- 3178: "the examples' stand-in socket line is gone" is false: examples/assets.txt still lists
  `socket base:hand_r` (twice, the second under a plain "# Sockets" heading). The driver's model
  walk (crates/patina/src/driver.rs:811-814) is built but no test drives it.
- 3091: the refusal of a host bit past the shift is built (crates/patina-manifold/src/decls.rs:1715)
  but no test names it (reported untested, not unbuilt).

#### DOUBTFUL

- 2706 and 2759 cite e2e tests (kept.rs, freeze.rs) that keep an entity / call across mods in
  general; they show the claim's shape, not every limit (256 m, 32-deep nesting).
- 3271 e2e/manifold/tests/browser_grapple.rs::the_grapple_and_its_rope_run_in_the_browser is
  `#[ignore]` (a release gate run by hand).
- 2680 cites base_traits e2e as evidence base's `ignite` says `acts` (an offerer marked `acts`
  builds against it); the base packs themselves live in manifold-base.
- 3124, 3155, 3181, 3252 rest on e2e tests that load a manifold-base checkout.
- 3348: the fuel hint (8032, 1951) is pinned in brushes_driver and e2e brushes; the formula
  is consistent with it, but no test computes it.

#### Contradictions between entries

- 2706 says a thing "never crosses into another mod, since a `pub` function can't take one";
  lists-seams S2 (3031, crossmod.rs::s2_things_cross_a_call) and X4 (b) (3039) carry things
  across a `pub fn` and a trait's call.
- 3073 says a trait's event carries "no values" and rejects values as the alternative; 2691
  and 3039 (2026-12-04) give a trait's event the trait's values.
- 2686 says a function's parameter can't name a trait (P0210, `with`), while 2719 lets a
  parameter typed by a trait take any struct offering it: consistent only if read as "a
  component-offered trait in `with`" vs "a struct-offered trait"; the wording invites confusion.
- 2910's allowed list for a `pub` trait's signature is narrower than what 3039 now allows.

#### Counts

- Entries: 108
- Proved by at least one test, error or ladder entry: 97 (52 with no untested or not-built part)
- With not-built parts: 7 (2837, 2853, 2900, 2905, 2922, 3031, 3356; of these 2900, 2905,
  2922, 3031 are STALE outright, 2853 and 3356 in part)
- No-code: 0
- With untested parts: 52 (11 of them proved by nothing: 2768, 2827, 2860, 3233, 3260, 3263,
  3268, 3277, 3381, 3382, 3385)

</details>

## Questions the gap build left for the owner (2026-12-04, evening)

Each is something the build needed that nothing decides. The owner agreed to every
recommendation the same evening; 8, 12, 13 and 15 change nothing built, and the rest are
built on branches off `gaps/all` (round 3).

1. **Struct fields on one line** (`Pos(x: int, y: int)` style, Q2's sketch) against A4's
   one field per line. Recommended: a `,` or a newline between fields, as enum cases
   take; amend A4.
2. **A `pub type` naming components that aren't `pub`** (F12). Allowed today.
   Recommended: refused, as a `pub struct` with a non-`pub` field type is (P0417).
3. **A trait in a `for` filter** (`for f: Freezable in …`): P0906 today. Recommended:
   allowed, as `if let x: Freezable` is.
4. **`thing.block?` on a thing a trait query found** (X5's `frost_nova.pta`).
   Recommended: the block it is, `none` for an entity.
5. **How code names a mod whose id has a `-`** (`import base-logic.Zone`, `if mod`,
   `base-logic.Zone`). Nothing parses it today. Recommended: the id with `_` for `-`
   (`base_logic.Zone`).
6. **Reaching the engine's type when the mod's own type hides it** (Q5: `Loot.roll`
   under `struct Loot`). Recommended: an `engine.` qualifier (`engine.Loot.roll`).
7. **A bare name after a qualified query** (`world.all(beltworks.Conveyor)`, then
   `belt.Conveyor`): P0609 today. Recommended: the query's qualification carries.
8. **Another component's settings read directly**, as its vars now are (the 2026-12-02
   entry said through its functions). Built that way; confirm.
9. **How code calls a quest's `Script` value**: read as a `string` today. Recommended:
   a host call, `(Player) -> bool`.
10. **The angle-rate type's name** (`180deg/s`). Recommended: `spin`.
11. **Which maths functions besides `sin`.** Recommended: `cos`, `tan`, `asin`, `acos`,
    `atan`, `atan2`, `exp`, `ln`, `pow`, `sqrt`, each a port of the engine's libm.
12. **`sin` above about 1.6 million radians**: the same on every host, but not libm's
    bits (its large-argument reduction isn't ported). Recommended: leave it.
13. **Adding a defaulted parameter** (X6's `reset(hard: bool = false)`) grades as
    breaking, since a dependent's compiled call passes every argument. Recommended:
    breaking until the compiler keeps an entry of the old arity.
14. **A block's container** (B3): the engine's containers take entity hosts only, and a
    block's `manifold:container_layout` spills its items before `on broken` runs.
    Recommended: the block definition names its layout, the checker requires one when a
    block `needs` an `Inventory`, the engine holds the items for `on broken`, and
    `drop_all()` spills (engine work).
15. **Client code reading a `sync(Party)` var**: refused today. Recommended: keep it
    refused.

Decided, not built yet (no question): shared and parent brains checked per creature (each
slot resolved against every archetype that runs the brain), and a type two dependencies
share named bare (needs a type table per mod).

