# Design decisions

Each decision was settled by working through an example script. The example scripts and
the options each decision rejected are in the design sketchbook. Entries are grouped by
topic; the ID in brackets is the decision's number in the sketchbook (door and frost
staff decisions have no ID; O-numbers settle items left open after the scripts). Anything
not listed here is still open.

## Files and names

- Files end in `.pta` [D8]. <!-- proof: test crates/patina/tests/fmt_cli.rs::check_lists_what_would_change_and_writes_nothing; test crates/patina/tests/review_driver_build.rs::a_build_writes_the_package_component_last; ladder examples/scripts/01-door -->
- Types and components are Capitalized; values, fields and functions are lowercase. The
  compiler enforces this [C8]. In full: types, enums, structs, traits, amounts and
  components are Capitalized; cases, fields, functions, parameters, locals, `needs` names
  and events are lowercase [decided under the owner's delegation, 2026-11-13]. <!-- proof: test crates/patina-db/tests/review_sema_names.rs::s11_types_are_capitalized_and_values_lowercase_wherever_declared; test crates/patina-sema/tests/check.rs::component_names_are_capitalized; error P0401; error P0405 -->
- A mod's own type may take the name of one of the engine's types (`enum Aim` beside the
  engine's `Aim`): inside the mod the mod's type wins, and a message that must name both
  says "the engine's `Aim`". The language's own words stay reserved. This replaces the
  rule of 2026-11-13 (a mod's type could not take an engine type's name), under which
  any name the engine gains could break a mod that was fine the day before
  [decided under the owner's delegation, 2026-11-14]. The engine's type the mod's own
  hides is reached with an `engine.` qualifier: `engine.Loot.roll(table)` under the
  mod's `struct Loot`, `engine.Style.hint`, a field `style: engine.Style`; a message that
  already says "the engine's `Aim`" stays as it is [the owner's decision, 2026-12-04].
  An enum whose cases carry values takes the engine's name too (`enum Step`, and a
  motion's `step` gives an `engine.Step`) [built 2026-12-05, r4/lang-small]. So do a
  struct and a trait (`struct Body`, `trait Motion`): `engine.Body` and `engine.Motion`
  name the engine's wherever a type is written, in a struct's build (`engine.Body(…)`)
  and in what a struct offers (`struct Fall: engine.Motion`); the engine's struct and the
  mod's are two types even with the same fields, and a message shows the engine's as
  code writes it (`fn step(body: engine.Body, …)`) [built 2026-12-05, r5/lang-names]. Only
  the language's own words are P0404. <!-- proof: test crates/patina-db/tests/qualified_names.rs::engine_reaches_the_type_the_mods_own_hides; test crates/patina-db/tests/qualified_names.rs::the_bare_name_is_the_mods_own_and_the_error_offers_engine; test crates/patina-db/tests/qualified_names.rs::engine_names_the_engines_type_where_a_type_is_written_and_its_cases; test crates/patina-db/tests/qualified_names.rs::engine_names_no_type_the_engine_does_not_have; ladder conformance/Q5; test crates/patina-db/tests/review_sema_names.rs::s11_a_mod_s_type_takes_a_name_the_engine_has; test crates/patina-db/tests/review_sema_names.rs::s11_the_words_of_the_language_stay_reserved; error P0404; test crates/patina-db/tests/qualified_names.rs::a_mods_enum_with_values_takes_an_engine_enums_name; test crates/patina-db/tests/qualified_names.rs::a_message_names_the_engines_enum_the_mods_own_hides; test crates/patina-db/tests/engine_struct_names.rs::a_mods_struct_and_trait_take_the_engines_names; test crates/patina-db/tests/engine_struct_names.rs::the_mods_trait_is_not_the_engines_and_the_message_says_whose; test crates/patina-db/tests/engine_struct_names.rs::an_offer_written_with_the_mods_struct_shows_the_engines_as_code; test crates/patina-db/tests/engine_struct_names.rs::the_engines_struct_and_a_mods_of_the_same_fields_are_two_types; test crates/patina-db/tests/engine_struct_names.rs::engine_names_the_hidden_struct_wherever_a_type_is_written -->
- A function cannot be named like an event its component handles
  [decided under the owner's delegation, 2026-11-13]. <!-- proof: test crates/patina-db/tests/review_sema_rules.rs::bk1_a_function_is_not_named_like_an_event_its_component_handles; test crates/patina-db/tests/review_backend_link.rs::bk1_a_function_named_like_a_handled_event_links_nothing; error P0416 -->
- A name that code reads bare (a local, a setting, a var, a function, a `needs` name, an
  event, a type) cannot be a keyword. A parameter, a field and an enum case can be any
  word: they are labels, or written after a `.`
  [decided under the owner's delegation, 2026-11-13]. <!-- proof: test crates/patina-syntax/tests/review_names.rs::sy12_a_keyword_cannot_be_a_name_that_is_read_bare; test crates/patina-syntax/tests/review_names.rs::sy12_labels_fields_and_cases_may_be_any_word; test crates/patina-db/tests/review_sema_names.rs::d61_a_keyword_as_a_name_is_said_once -->
- A function's parameter whose label is a keyword takes a second word, the name its body
  reads: `fn hold(for length: time)` is called `hold(for: 2s)`, and its body reads
  `length`. A keyword label without one is an error at the parameter (P0225)
  [decided by the owner, 2026-11-20, accepting the provisional call]. <!-- proof: test crates/patina-db/tests/review_sema_names.rs::d62_a_keyword_label_gives_its_body_a_name; test crates/patina-syntax/tests/review_names.rs::a_keyword_label_takes_a_name_for_the_body; error P0225 -->
- Code may nest 256 levels. A level is an expression, a block or an `else` branch around
  a piece of code, so each operator of a chain counts, and an interpolation counts on
  from the text it is in. Deeper code is one error at the place it goes too deep, P0102
  [decided under the owner's delegation, 2026-11-11; what a level is, 2026-11-12; its
  own code, 2026-11-21]. <!-- proof: test crates/patina-syntax/tests/review_nesting.rs::where_the_limit_falls; test crates/patina-syntax/tests/review_nesting.rs::the_error_is_at_the_place_it_goes_too_deep; test crates/patina-manifold/tests/review_depth.rs::text_inside_text; test crates/patina/tests/review_driver_depth.rs::deeper_than_the_limit_is_an_error_not_a_crash; error P0102 -->
- Every host runs the compiler on 16 MiB of stack (`patina_syntax::COMPILER_STACK`): the
  command line and the language server on a thread of that size, a wasm build linked
  with it. Each stage (the parser, the checker, lowering, the backend's link, a drop) may
  use a quarter of it on the deepest code the language allows, in a debug build, which a
  test measures for every stage and shape (`crates/patina-depth`). The nesting limit
  stays the bound; the stack is sized to it with room to grow. Not chosen: a lower
  limit (it would change the decided 256 and still break as levels grow dearer), and
  making the deep passes iterative (the checker, lowering and the backend's passes
  rewritten as loops over explicit stacks: a large rewrite that every later feature
  would pay for, with the depth already bounded) [decided under the owner's delegation,
  2026-11-21, `specs/compiler-depth.md`; the stack was 1 MiB, call K, until then]. The Studio will host the compiler's wasm build [decided by the owner, 2026-12-05 (A11)]. The build itself is built ahead of the Studio, and only the Studio hosting it waits [R10-2; decided (owner, 2026-12-05)] (r10/rest, 2026-12-05): `crates/patina-web`, for `wasm32-unknown-unknown`, linked with `COMPILER_STACK` by its `build.rs` (the stack laid out first, its pointer starting 16 MiB up), takes a mod folder and a host bundle as files and gives back what `patina build` gives (the same component, byte for byte, and the diagnostics), with no file system, clock or import; `tools/web/build.sh` builds it and builds a mod with it in node (`tools/web/compile.mjs`). <!-- proof: test crates/patina-depth/tests/every_stage.rs::every_stage_fits_its_share_of_the_stack_at_the_limit; test crates/patina/tests/review_driver_depth.rs::the_build_thread_has_the_stack_the_stages_are_measured_against; test crates/patina/tests/proofs_a_lsp.rs::the_language_server_checks_the_deepest_code_on_the_compilers_stack; test crates/patina-web/tests/in_wasm.rs::the_compilers_wasm_build_has_its_stack_and_builds_a_mod_in_a_wasm_runtime; test crates/patina-web/tests/compile.rs::a_request_builds_what_patina_build_builds_from_the_same_folder; test crates/patina-web/tests/compile.rs::the_module_is_linked_with_the_compilers_stack -->
- A line that starts with `.` or `?.` continues the line above. When `x.case` fails on a
  line that began with `.`, the error says so and offers `Enum.case`
  [decided by the owner, 2026-11-11]. <!-- proof: test crates/patina-syntax/tests/src/lex_test.rs::newlines_end_statements_unless_the_line_continues; test crates/patina-syntax/tests/review_slips.rs::sy11_an_optional_chain_may_start_a_line; test crates/patina-db/tests/review_sema_text.rs::sy6_a_case_on_a_line_of_its_own_says_it_was_read_with_the_line_above -->
- The compiler reads a mod's data files as RON: a comment or the inside of a string is
  never data [decided under the owner's delegation, 2026-11-13]. <!-- proof: test crates/patina-db/tests/review_backend_assets.rs::bk5_data_is_read_as_ron_not_searched_as_text; test crates/patina-db/tests/review_backend_screens.rs::bk10_screen_bindings_are_read_as_ron -->
- Imports use `import`. Rust's `use` would clash with the engine's `use` event. <!-- proof: test crates/patina-syntax/tests/surface_syntax.rs::an_import_names_a_mod_and_one_of_its_names; test crates/patina-db/tests/surface.rs::an_import_names_a_dependencys_component_in_its_file; test crates/patina-db/tests/surface.rs::an_import_holds_in_its_own_file; test crates/patina-db/tests/surface.rs::what_an_import_cannot_name; no-code why `use` is not the word -->
- A mod is one namespace across its files. Its dependencies' `pub` names are visible bare
  too (`mod.toml` already lists them); the mod's own names win, so adding a dependency
  never changes existing code. A clash between two dependencies is an error where used,
  fixed by qualifying (`beltworks.Conveyor`) or renaming (`import beltworks.Conveyor as
  Belt`). A mod you don't depend on is unknown to the compiler. Engine built-ins are
  always visible; mod names are reserved; hover shows each name's mod and version [X1].
  A mod whose id has a `-` is named in code with `_` there: `import base_logic.Zone`,
  `if mod base_logic { … }`, `base_logic.Zone`. An id with `_` and one with `-` that
  code writes alike are an error where named, naming both (P0609) [the owner's
  decision, 2026-12-04]. After a qualified query (`for belt in
  world.all(beltworks.Conveyor)`) the value carries the qualification: `belt.Conveyor`
  is beltworks', where the value is known to carry exactly one component of that name
  [the owner's decision, 2026-12-04]. A type (an enum, a struct or a trait) two
  dependencies share is the same: written bare it is an error where used (P0609), and
  qualifying it (`beltworks.Speed`, `beltworks.Speed.fast`, `beltworks.Pos(x: 1)`) or
  importing it says which. The mod keeps a table of its dependencies' types for it:
  one whose name another dependency or the mod itself also has is held under its mod's
  name, and each dependency's surface names its own types bare, whatever the mod calls
  its own (its `pub type` aliases too); a call between the mods spells the type as its
  own mod does [decided, 2026-12-04]. A data file names a struct by its own name, as
  the engine reads the file as written: the kind's mod's struct of the name first, then
  the writing mod's and the trait's; a qualified name there is P0610. The release
  grader names a qualifying mod by its id, so `base_logic.Zone` and `base-logic.Zone`
  are one type [decided, 2026-12-04]. (Built: qualifying a dependency's component or type, `import` and
  `import … as`, and the error where a component or a type two dependencies share is
  used bare: in a `needs`, a `with`, a query, a member, a type, a case and a struct's
  build.) A component is named by its mod in member position as a found block's type
  is: `by.belta.Gauge` is belta's `Gauge` on the entity (`by.belta.Gauge?` too, and a
  var keeps one as `var kept: belta.Gauge? = none`); a mod named there with no such
  `pub component` is P0438 [the owner's decision, 2026-12-05; built 2026-12-05,
  r6/cross-mod]. A mod's name is reserved in the code that can name it: a name read bare (a
  local, a parameter, a var, a setting, a function, a `needs` name, an event) is never
  the mod's own name nor a dependency's as code writes it (`let base_logic = 3` is
  P0232); a field, a case and a label may be any word [built 2026-12-05, r5/lang-names].
  That holds against the usual way of naming a needed component after its mod, too:
  `needs ledger: Ledger` beside a dependency named `ledger` is P0232, and the `needs`
  takes another name [the owner's decision, 2026-12-05]. <!-- proof: test crates/patina-db/tests/qualified_names.rs::a_type_two_dependencies_share_is_named_by_its_mod_or_an_import; test crates/patina-db/tests/qualified_names.rs::a_type_two_dependencies_share_written_bare_is_p0609_where_used; test crates/patina-db/tests/qualified_names.rs::a_dependencys_surface_names_its_own_types_whatever_the_mod_calls_its_own; test crates/patina-db/tests/qualified_names.rs::a_held_type_is_spelled_as_its_own_mod_spells_it; test crates/patina-db/tests/qualified_names.rs::a_data_file_names_a_held_struct_by_its_own_name; test crates/patina-db/tests/qualified_names.rs::a_data_file_cant_qualify_a_struct_by_its_mod; test crates/patina-db/tests/qualified_names.rs::in_the_mods_own_kind_its_own_struct_of_the_name_is_the_one_named; test crates/patina-db/tests/qualified_names.rs::a_dependencys_alias_names_its_own_held_type; test crates/patina-db/tests/qualified_names.rs::surfaces_sharing_a_component_name_each_name_their_own; test crates/patina-db/tests/qualified_names.rs::a_mods_own_motion_named_like_a_dependencys_is_the_only_one_it_declares; test crates/patina-sema/tests/src/grade_test.rs::a_qualifier_is_graded_by_the_mods_id; test e2e/manifold/tests/qualified_names.rs::a_type_two_dependencies_share_is_named_by_its_mod_and_crosses_a_call; test crates/patina-db/tests/qualified_names.rs::a_hyphenated_dependency_is_named_with_an_underscore; test crates/patina-db/tests/qualified_names.rs::if_mod_names_an_optional_hyphenated_dependency_with_an_underscore; test crates/patina-db/tests/qualified_names.rs::an_underscore_id_and_a_hyphen_id_that_meet_are_one_error_naming_both; test crates/patina-db/tests/qualified_names.rs::after_a_qualified_query_the_bare_name_is_the_one_queried; test crates/patina-db/tests/qualified_names.rs::a_value_that_carries_no_qualification_is_still_the_clash; ladder conformance/X1; test crates/patina-db/tests/freeze.rs::own_names_win_and_a_name_two_dependencies_share_is_an_error_where_used; test crates/patina-db/tests/surface.rs::a_component_two_dependencies_share_is_an_error_where_used; test crates/patina-db/tests/surface.rs::the_mods_own_component_wins_over_a_dependencys; test crates/patina-db/tests/surface.rs::an_import_names_a_dependencys_component_in_its_file; test crates/patina-db/tests/freeze.rs::a_mod_that_is_no_dependency_is_unknown_wherever_a_type_is_written; test crates/patina-db/tests/freeze.rs::a_dependencys_type_may_be_named_by_its_mod; error P0609; error P0608; ladder examples/scripts/11-questbook; test crates/patina/tests/proofs_a_lsp.rs::hover_names_a_dependencys_mod_and_version; test crates/patina-db/tests/mod_names_reserved.rs::a_name_code_reads_bare_is_no_dependencys_name; test crates/patina-db/tests/mod_names_reserved.rs::the_mods_own_name_is_reserved; test crates/patina-db/tests/mod_names_reserved.rs::a_field_a_case_and_a_label_may_be_a_mods_name; error P0232; test crates/patina-db/tests/audit_deps.rs::an_enum_case_named_by_its_mod_or_the_engine_is_a_starting_value; test crates/patina-db/tests/audit_deps.rs::a_starting_value_naming_a_mod_that_is_no_dependency_is_p0608; test crates/patina-db/tests/audit_values.rs::a_type_of_a_mod_that_is_no_dependency_is_p0608_in_code_too; test crates/patina-db/tests/crossmod.rs::x1_a_component_two_dependencies_share_is_named_by_its_mod_on_an_entity; test crates/patina-db/tests/crossmod.rs::x1_a_mod_named_on_an_entity_with_no_such_component_is_p0438; ladder conformance/X1/belt_member.pta -->
- A script names its own mod's assets and its dependencies'. An asset that only a mod
  it does not list under `[deps]` declares is an error where it is named, by which
  mod's data declared it, never by the key's namespace. What `assets.txt` lists by hand
  is not checked [decided under the owner's delegation, 2026-11-14]. <!-- proof: test crates/patina/tests/review_driver_inputs.rs::an_asset_of_a_mod_that_is_no_dependency_is_an_error_where_it_is_named; error P0606 -->
- A handler of another mod's `pub` event will be an error when that mod is not under
  `[deps]`: the engine delivers such an event only to mods that list its raiser and
  name its key [decided under the owner's delegation, 2026-11-14]. (Built since, by
  crossmod: a handler of a mod not under `[deps]` hears nothing, and a dependency's
  event is heard through `needs`.) <!-- proof: test crates/patina-db/tests/crossmod.rs::d_a_mod_not_under_deps_gives_no_event_to_hear; test crates/patina-db/tests/crossmod.rs::d0_a_dependencys_trait_event_is_heard_through_needs; test e2e/manifold/tests/needs_across_mods.rs::a_component_needs_another_mods_and_hears_its_event -->

## Components

- A component is declared with an explicit block: `component Name { … }`. One file may
  hold several components and shared helpers. <!-- proof: test e2e/manifold/tests/worlds.rs::a_lever_opens_a_crypt_sends_its_user_and_closes_it; ladder examples/scripts/03-minigame/king_of_the_hill.pta -->
- `let` is a setting: you tune it per entity in the inspector, and code can read it but
  not change it. `var` is state: it changes while the game runs and is saved. (Not built yet: the studio's inspector; a setting is tuned per entity in archetype data today.) <!-- proof: test crates/patina-db/tests/review_driver_reuse.rs::a_label_on_a_setting_follows_it_when_the_body_moves; error P0323; test e2e/manifold/tests/counter.rs::the_click_counter_end_to_end; not-built the inspector tuning a setting per entity -->
- A setting may point at a thing placed in the world (`let spawn_point: Marker`,
  `let road: Path`, `let start_button: Button`): it is the thing's lasting id, as `Zone`
  is, and a handler may hear its events (`on start_button.pressed`).
  `let goblin: Prefab with Enemy` is declared to the engine, which holds the prefab to
  what it must carry, in the mod's defaults and in the editor
  [decided under the owner's delegation, 2026-11-14]. <!-- proof: test crates/patina-db/tests/tower_defense.rs::settings_point_at_placed_things_and_prefabs; test crates/patina-db/tests/tower_backend.rs::a_prefab_setting_says_what_it_carries; test crates/patina-db/tests/crossmod.rs::m1_a_prefab_and_a_var_name_a_dependencys_component -->
- A setting tuned while the game runs (in the studio or with the console) takes effect at
  once: code reads the new value next time, and timers re-read their intervals (T5). The
  component then gets `on settings_changed`, which also runs when a new default from a
  release or a live code edit reaches a placed thing nobody tuned by hand, and when a
  setting is cleared because the placed thing it pointed at was destroyed
  [agreed with the settings-declarations engine spec, 2026-11-09]. It is
  `on settings_changed(why: SettingsChange)`: `why` says an edit, a reset, a new default or a
  cleared reference, not which settings changed [built 2026-11-20 (lang-core-3); decided by
  the owner, 2026-11-20, accepting the provisional call]. <!-- proof: test crates/patina-db/tests/lang_core_3.rs::settings_changed_is_heard_as_the_entity_s_event; test e2e/manifold/tests/lang_core_3.rs::settings_changed_hears_an_editor_s_change; test e2e/manifold/tests/door.rs::the_locked_door_end_to_end; test crates/patina-db/tests/timer_system.rs::a_due_timer_runs_and_says_its_interval; test e2e/manifold/tests/proofs_e_world.rs::settings_hear_a_new_default_and_an_unset_read_fails_the_run; test e2e/manifold/tests/proofs_e_world.rs::a_pointed_at_thing_is_not_despawned_by_code_and_destroyed_clears_the_setting -->
- `needs hinge: Hinge` declares a sibling component. The studio adds it for you, and you
  reach it by the name you gave it. (Not built yet: the studio's adding it; data lists it today.) <!-- proof: ladder examples/scripts/01-door/locked_door.pta; test e2e/manifold/tests/door.rs::the_locked_door_end_to_end; not-built the studio adding a needed component -->
- A member is used by its bare name. A local or parameter may not reuse a member's name,
  so there is never any ambiguity; neither may a loop's name or an `if let` name
  [the last two decided under the owner's delegation, 2026-11-13]. `self` only passes the
  whole component: in a component's code it is the component as `entity.Door` is, kept
  in a `var kept: Door?`, and handed where a trait the component offers is wanted as the
  thing of it on its own entity; `self.clicks`, read, changed or called, is P0204, and
  so is `self` in code with no component of its own (a top-level function, client code)
  [built 2026-12-05, r5/lang-names]. A function's parameter may take one of the mod's own
  components (`fn take(d: Door)`, `d: Door?`): a call passes the component on an entity
  (`take(by.Door)`, `take(self)`, a kept `Door?`), and the body uses it as `entity.Door`
  is used, its `pub fn`s called, its vars read and its `pub var`s changed through the
  functions made for them, and handed where a trait it offers is wanted as the thing of
  it, as `self` is. A dependency's component is no parameter's type (P0201): the
  parameter takes the entity that carries it [the owner's decision, 2026-12-05; built
  2026-12-05, r6/cross-mod]. <!-- proof: test crates/patina-db/tests/review_sema_rules.rs::s11_no_local_takes_a_member_s_name; test crates/patina-sema/tests/check.rs::self_dot_is_refused_and_members_are_bare; error P0202; ladder examples/scripts/01-door/mistakes/h1.pta; test crates/patina-db/tests/self_whole_component.rs::self_is_handed_where_a_trait_it_offers_is_wanted; test crates/patina-db/tests/self_whole_component.rs::self_is_kept_as_the_component_and_as_a_thing; test crates/patina-db/tests/self_whole_component.rs::what_self_isnt; error P0204; test crates/patina-db/tests/audit_values.rs::a_member_changed_through_self_is_p0204; test crates/patina-db/tests/component_params.rs::a_parameter_takes_the_mods_own_component; test crates/patina-db/tests/component_params.rs::a_component_parameter_is_handed_on_where_a_trait_is_wanted; test crates/patina-db/tests/component_params.rs::a_component_parameter_may_be_missing; test crates/patina-db/tests/component_params.rs::what_a_component_parameter_isnt; test crates/patina-db/tests/crossmod.rs::a_dependencys_component_is_no_parameters_type; error P0201 -->
- A component is one thing. An entity that carries it but lacks one of its parts reads
  that part's vars at their starting values, and the part is added when code first
  changes one [decided under the owner's delegation, 2026-11-13]. In archetype data a
  script component is named once, by its key, and means every part of it; a part named
  beside it merges into it, and a var no part has is the engine's error at the value.
  The build no longer checks an archetype's parts (replaces "an archetype that lists a
  component without all its parts is an error") [second engine wave, 2026-11-14]. <!-- proof: test crates/patina-db/tests/review_backend_values.rs::bk7_a_part_the_entity_lacks_reads_its_declared_values; test crates/patina-db/tests/review_backend_values.rs::bk7_a_change_to_a_part_the_entity_lacks_inserts_it; test crates/patina/tests/review_driver_inputs.rs::an_archetype_that_names_a_component_without_listing_its_parts_builds; test e2e/manifold/tests/probes_server.rs::a_component_named_once_in_an_archetype_is_all_of_it; test e2e/manifold/tests/proofs_f_things.rs::a_part_named_beside_its_component_merges_into_it; test e2e/manifold/tests/proofs_f_things.rs::a_var_no_part_has_is_the_engines_error_at_the_value -->
- The entity a component sits on is reached through `entity.`: `entity.despawn()`,
  `entity.position`, `entity.model.part("hinge")` [C7]. <!-- proof: ladder examples/scripts/02-coin/coin.pta; ladder examples/scripts/01-door/hinge.pta; test e2e/manifold/tests/coin.rs::the_coin_end_to_end -->
- Another entity's component is `thing.ComponentName`: `player.CoinPurse.add(1)`, or
  `player.CoinPurse?.add(1)` when it might be missing [C2]. (Built since gaps-optionals:
  `.Name?` on a component, the mod's or a dependency's, as on a `pub` trait (crossmod), and
  `if let purse = player.CoinPurse`; a `with` filter or `if let x: T with C` reaches a
  component a value may not carry too.) <!-- proof: ladder examples/scripts/02-coin/coin.pta; test e2e/manifold/tests/coin.rs::the_coin_end_to_end; test crates/patina-db/tests/review_sema_rules.rs::s12_a_copy_of_a_parameter_keeps_what_its_with_says; error P0212; test crates/patina-db/tests/crossmod.rs::t_a_dependencys_trait_is_asked_of_one_entity; test crates/patina-ir/tests/optional_chains.rs::an_entity_is_asked_for_a_component_it_may_not_carry; error P0229; ladder conformance/C2; test crates/patina-db/tests/audit_reads.rs::a_var_is_read_through_an_optional_chain -->
- `var`s can be read anywhere, but only their own component changes them, through
  `pub fn`. `pub var` opts out [C3]: any component of its mod changes it, through a
  function the compiler makes for it, so the var's layout stays its component's own.
  (Another entity's var is read since tower-defense, a needed component's since the
  surface batch, and another mod reads a `pub var` since base-lib-2, below.) <!-- proof: test crates/patina-db/tests/tower_defense.rs::another_entitys_var_is_read; error P0213; test crates/patina-db/tests/x4_calls.rs::a_dependencys_pub_var_is_read_through_its_function; test crates/patina-db/tests/surface.rs::a_needed_components_vars_and_settings_are_read; test crates/patina-db/tests/review_sema_rules.rs::s12_reading_a_needed_component_s_var_builds; test crates/patina-db/tests/surface.rs::a_pub_var_is_changed_anywhere_in_its_own_mod -->
- A component goes on the thing whose state it holds. Player data goes on the player
  archetype (Studio › Experience › Player components) [C1]. Logic that belongs to a whole
  world is a world component, reached as `world.KingOfTheHill` [M1]. (Not built yet: the studio's page; the player archetype's data lists them today.) <!-- proof: test e2e/manifold/tests/koth.rs::the_round_end_to_end; ladder examples/scripts/04-tower-defense/enemy.pta; ladder examples/scripts/02-coin/coin_purse.pta; not-built the studio's Player components page -->
- Three levels: a world component is one per world (`world.KingOfTheHill`); a realm
  component is one per realm, a named group of worlds declared in the experience
  (`realm.Questbook`); an experience component is one overall (`experience.Leaderboard`).
  An experience that declares no realms has one containing everything. `world` and
  `realm` mean the ones the code's entity, block or item is in. Player components are
  declared at the experience level (follow the player everywhere) or a realm level (a
  separate copy per realm, swapped in on entering it); team kinds are experience-wide or
  realm-scoped. Worlds made at runtime (`realm.open_world(@game:crypt)`) join the realm
  and raise `closing` while still readable. A world opened in a run exists once the run
  succeeds; a failed run opens nothing. Another world is reached through
  `experience.worlds(kind)`; an unloaded one reads `none` and refuses edits. The base
  questbook is a realm component [O8]. <!-- proof: test e2e/manifold/tests/worlds.rs::a_lever_opens_a_crypt_sends_its_user_and_closes_it; test e2e/manifold/tests/worlds.rs::a_counter_reaches_its_realms_own_tally; test e2e/manifold/tests/base_questbook.rs::a_games_chapter_runs_in_base_questbook; test e2e/manifold/tests/proofs_r7_3_world.rs::a_realms_player_component_is_its_own_copy_swapped_in_on_entering; test e2e/manifold/tests/proofs_r7_3_world.rs::an_unloaded_world_reads_none_and_refuses_edits -->
- Which components are world components is the experience's to say (Studio › Experience
  › World components); in a mod's data that is `data/scope_components/<name>.ron`
  (`ScopeComponents(scope: World, components: [...])`), and the engine puts them on
  every world. A component that handles `player_joined` or `player_left` hears them on
  the world it sits on [decided under the owner's delegation, 2026-11-11]. (Not built yet: the studio's page.) <!-- proof: test e2e/manifold/tests/koth.rs::the_round_end_to_end; not-built the studio's World components page -->
- Settings can point at placed things, chosen in the viewport (`let hill: Zone`). The
  studio flags them until they're set, and the engine won't let code despawn a placed
  thing a setting points at. A setting's type stays `Zone`, never `Zone?`: reading one
  that is unset, or whose thing is gone, fails the run (A2) with a message naming the
  setting. Spawned things are held in state as `Zone?`, and references never dangle: they
  become `none` when the thing goes away [M1; the unset rule agreed with the
  script-host-access engine spec, 2026-11-10]. A var holding one (`var hill: Zone? = none`,
  the mod's component or a dependency's) is kept as an `Entity?` is, by the entity's
  lasting id, and read as the component on it; a `Prefab with Zone` setting may name a
  dependency's component (built in gaps-optionals). A placed-thing setting is saved as
  the engine's entity reference (`EntityRef`), where builds before r5/engine-fixes saved
  an `I64`; the engine carries saved values by field name, so a world saved before
  resets such a pick to unset (the run reading it fails naming the setting, as above),
  and a released mod with one moves that part to a new version. Accepted before 1.0: no
  carry rule from `I64` to `EntityRef` [the owner's decision, 2026-12-05]. (Not built yet: the studio's flag.) <!-- proof: ladder conformance/M1; test crates/patina-db/tests/crossmod.rs::m1_a_prefab_and_a_var_name_a_dependencys_component; test crates/patina-ir/tests/optional_chains.rs::a_var_keeps_a_component_only_as_an_optional_of_a_component_there_is; test crates/patina-db/tests/review_sema_rules.rs::s12_what_is_not_built_says_so_where_it_is_written; error P0414; test crates/patina-db/tests/tower_defense.rs::settings_point_at_placed_things_and_prefabs; test e2e/manifold/tests/base_zone.rs::a_game_asks_base_zone_through_a_setting; test e2e/manifold/tests/proofs_e_world.rs::settings_hear_a_new_default_and_an_unset_read_fails_the_run; test e2e/manifold/tests/proofs_e_world.rs::a_pointed_at_thing_is_not_despawned_by_code_and_destroyed_clears_the_setting; not-built the studio flagging unset settings -->
- Reusable behaviour (Hinge, Cooldown, Scoreboard, Zone) lives in base library
  components written in Patina. <!-- proof: test e2e/manifold/tests/base_logic.rs::a_game_uses_base_logics_hinge_button_and_cooldown; test e2e/manifold/tests/base_zone.rs::a_game_asks_base_zone_through_a_setting; test e2e/manifold/tests/base_teams.rs::a_game_scores_its_teams_on_base_teams_scoreboard -->

## Events and functions

- One event concept: `event` declares, `emit` fires, `on` reacts. Engine events like
  `use` are ordinary events. <!-- proof: test e2e/manifold/tests/door.rs::the_locked_door_end_to_end; test e2e/manifold/tests/needs_across_mods.rs::a_component_needs_another_mods_and_hears_its_event -->
- `emit` never runs handlers inside the call. They run after the emitting run, later in
  the same tick or in the next one, each as a run of its own, so no handler sees half of
  another run, and a failed run's events are dropped with the rest of it (A2)
  [D4; timing agreed with the script-host-access engine spec, 2026-11-10]. <!-- proof: test e2e/manifold/tests/probes_predicted.rs::a_server_block_emits_and_starts_on_the_pressers_body; test crates/patina-db/tests/proofs_a_events.rs::emit_raises_the_event_and_runs_no_handler_inside_the_call; test e2e/manifold/tests/proofs_a_failed_runs.rs::a_failed_run_raises_spawns_and_tells_nothing -->
- A handler whose code waits runs as a task its event starts, owned by its component,
  as `start` of a function holding its body would: its first lines run when the task
  system next runs, in the same tick or the next, in a run of their own. Paused, it is
  a paused call like any other, through reloads and saves (M4) [decided under the owner's delegation, 2026-11-11]. <!-- proof: test e2e/manifold/tests/probes_server.rs::a_handler_that_waits_finishes_later; test crates/patina-db/tests/predicted.rs::a_handler_can_wait; test e2e/manifold/tests/proofs_e_waits.rs::a_handler_that_waits_is_paused_through_a_reload_and_a_save -->
- An event a component emits reaches handlers in its own mod (`on hinge.opened` in a
  component that needs the emitter, or `on opened` in the emitter itself), and handlers
  in other mods only when it is a `pub event`, since across mods only `pub` things
  exist (X4) [decided under the owner's delegation, 2026-11-10]. <!-- proof: test crates/patina-db/tests/x4_calls.rs::a_pub_component_and_its_pub_events_are_on_the_surface; test e2e/manifold/tests/door.rs::the_locked_door_end_to_end; test e2e/manifold/tests/needs_across_mods.rs::a_component_needs_another_mods_and_hears_its_event -->
- `pub fn` can be called by other scripts and by the wiring panel. (Not built yet: the wiring panel.) <!-- proof: test e2e/manifold/tests/needs_across_mods.rs::a_component_needs_another_mods_and_hears_its_event; test crates/patina-db/tests/internal_fn.rs::a_private_fn_is_still_its_components_alone; not-built the wiring panel -->
- Your own entity's events are plain: `on use`. An event from something you hold is reached
  through its name: a needed component (`on health.died(by: Entity)`) or a setting that
  points at a placed thing (`on start_button.pressed`). `var` references aren't included,
  because they change at runtime; for spawned things, use `wait`. Anything else is
  connected in the wiring panel, which also lists connections made in code [T7]. (Not built yet: the wiring panel.) <!-- proof: test crates/patina-db/tests/tower_defense.rs::settings_point_at_placed_things_and_prefabs; test e2e/manifold/tests/door.rs::the_locked_door_end_to_end; test crates/patina-db/tests/proofs_a_rules.rs::a_var_references_events_are_refused; error P0501; not-built the wiring panel -->
- Event parameters are matched by position. The name is the creator's; an optional type
  filters (`on use(player: Player)` runs only for players). The most specific handler runs,
  and none runs if nothing fits. A value of the mod's own events narrows as an engine
  event's does: where `died` gives `by: Entity`, `on health.died(by: Player)` runs for a
  player's body, given the player [built 2026-12-05, r4/lang-small], and so does a value of
  a trait's event (`on Alarm.rang(thing, by: Player, loud)`) [built 2026-12-05,
  r5/lang-names]. Client code's handler of a `sync` event has nothing to narrow: a `sync`
  event never carries an entity (C9, P0406), so a narrower type there is P0503. <!-- proof: test e2e/manifold/tests/door.rs::the_locked_door_end_to_end; ladder examples/scripts/01-door/locked_door.pta; test crates/patina-db/tests/tower_defense.rs::an_event_carries_values; test crates/patina-db/tests/event_filters.rs::a_player_filters_a_value_of_the_mods_own_event; test crates/patina-db/tests/event_filters.rs::what_a_value_of_the_mods_own_event_cant_be; test crates/patina-db/tests/event_filters.rs::the_handler_for_players_takes_a_players_body_and_the_other_the_rest; test crates/patina-db/tests/event_filters.rs::a_handler_for_players_alone_runs_for_none_else; error P0503; test crates/patina-db/tests/event_filters_traits.rs::a_player_filters_a_value_of_a_traits_event; test crates/patina-db/tests/event_filters_traits.rs::what_a_value_of_a_traits_event_cant_be; test crates/patina-db/tests/event_filters_traits.rs::the_handler_for_players_takes_a_players_body_and_the_other_the_rest; test crates/patina-db/tests/event_filters_traits.rs::a_handler_for_players_alone_runs_for_none_else; test crates/patina-db/tests/event_filters_traits.rs::client_code_has_no_entity_of_a_sync_event_to_narrow -->
- Handlers filter by type only; there is no `where` on handlers. A value condition is the
  handler's first line (`if !… { return }`), which keeps "the most specific handler runs"
  well defined and leaves room for the "not allowed" case. The compiler may still use an
  opening guard to skip the handler cheaply [O3]. <!-- proof: test crates/patina-db/tests/proofs_a_rules.rs::a_handler_written_with_where_is_refused; no-code skipping a handler by its opening guard is an allowed optimisation -->
- Arguments: the first is bare and the rest are labelled. Functions are named so the
  first argument is obvious. Any word can be a label (`for: 5s`). The first may say its
  parameter's name when that reads better (`aim.trace(within: 20m, hits: .blocks)`); any
  other label on it is a mistake [decided under the owner's delegation, 2026-11-11]. A
  function that takes a list of the same thing (`fn min(values: ..int)`) takes its
  arguments bare [C12]. A labelled argument binds by its label, so a call or a struct
  may leave out any parameter or field that has a default [D61.5, under C12; decided by
  the owner, 2026-11-20, accepting the provisional call]. A mod's own function's
  parameter takes a default (`group named: string = ""`), a value written out, filled in
  at the call in the mod and in a dependent [built 2026-11-20, base-lib-3, below]; so do
  the host's functions, struct fields and enum cases' values. `Part.turn(axis, to:,
  over:)` turns evenly when no `ease` is given: the prelude's `ease` defaults to
  `.linear` [the owner's decision, 2026-12-04]. <!-- proof: test crates/patina-db/tests/part_turn.rs::a_turn_without_its_ease_turns_evenly; ladder conformance/D16; ladder examples/scripts/12-frost-staff/mistakes/f2.pta; ladder examples/scripts/08-grapple/grapple.pta; test crates/patina-db/tests/review_sema_rules.rs::s12_labels_out_of_order_are_one_error_that_says_so; test crates/patina-db/tests/review_sema_rules.rs::d61_a_labelled_argument_skips_the_defaults_before_it; test crates/patina-db/tests/review_sema_rules.rs::d61_a_default_fills_the_call_that_leaves_it_out; test crates/patina-db/tests/lang_core_1.rs::values_given_bare_run_compiled; test crates/patina-db/tests/x4_calls.rs::a_dependencys_default_fills_the_call; test crates/patina-syntax/tests/review_names.rs::sy12_labels_fields_and_cases_may_be_any_word; test crates/patina-db/tests/reference.rs::every_example_in_the_reference_compiles; test crates/patina-db/tests/audit_calls.rs::a_labelled_first_argument_binds_by_its_label; test crates/patina-db/tests/audit_calls.rs::what_a_labelled_first_argument_still_refuses -->
- A call with three or more labelled arguments keeps the form its author wrote, on one
  line or one argument per line, up to the line width (100 characters of code). Past the
  width it always goes one per line. Labels are dimmed [decided by the owner,
  2026-11-21, replacing "the formatter puts one per line"]. The formatter reads one
  argument per line when any argument or the `)` starts a line (a line break after the
  `(` included). The language server gives labels as their own semantic tokens (`label`), which the editor dims [built 2026-12-05]. <!-- proof: test crates/patina-syntax/tests/format_rules.rs::r1_three_labels_on_one_line_stay_there; test crates/patina-syntax/tests/format_rules.rs::r1_past_the_width_goes_one_per_line; test crates/patina-syntax/tests/format_rules.rs::r1_a_line_break_after_the_paren_means_one_per_line; test crates/patina/tests/lsp_tokens.rs::labels_and_enum_values_are_their_own_tokens; test crates/patina/tests/lsp_tokens.rs::a_file_in_no_mod_is_coloured_from_its_tree -->
- Calls default sensibly (`play_sound` plays from the entity). <!-- proof: test e2e/manifold/tests/door.rs::the_locked_door_end_to_end -->
- Early exit is `if … { return }`. There is no `guard`. <!-- proof: ladder examples/scripts/06-crops/nightbloom.pta; no-code there is no guard keyword to build -->
- The two arrows have one meaning each. `->` points at a type: `fn spend(amount: int) -> bool`.
  `=>` points at a value and reads as "gives": match arms, closures
  (`foe => foe.PathFollower.progress`, with the parameter type taken from the list) and
  one-line functions (`pub fn progress() -> float => mover.progress`) [T2]. <!-- proof: test crates/patina-syntax/tests/tower_syntax.rs::a_closure_is_its_names_and_what_it_gives; test crates/patina-syntax/tests/tower_syntax.rs::an_arm_is_not_a_closure; ladder examples/scripts/04-tower-defense/tower.pta -->
- A one-line `=>` function is a body like any other: it is checked and run, and its
  value is the result [decided under the owner's delegation, 2026-11-11]. <!-- proof: test crates/patina-db/tests/review_sema_flow.rs::s5_a_one_line_function_runs_its_value; test crates/patina-db/tests/review_sema_flow.rs::s5_a_one_line_function_is_checked; test crates/patina-db/tests/review_sema_flow.rs::s5_a_one_line_function_gives_its_value; test e2e/manifold/tests/worlds.rs::a_counter_reaches_its_realms_own_tally -->
- Things are worked out left to right as written: operands, arguments, list items and a
  struct literal's fields. A value is what it was when it was worked out, so a later
  operand that changes a local does not change an earlier one. In `x op= e`, `e` is
  worked out first; then `x` is read and the operator applied, so `x` is never held
  across a call or a wait [decided under the owner's delegation, 2026-11-11]. <!-- proof: test crates/patina-ir/tests/review_values.rs::a_later_operand_does_not_change_an_earlier_one; test crates/patina-ir/tests/review_wait_values.rs::a_compound_assignment_from_a_call_that_waits_applies_its_operator; test crates/patina-db/tests/review_sema_flow.rs::ir_f12_a_struct_literal_s_values_are_worked_out_as_written -->
- A call on another entity sees what the caller has done to its own entity so far, and
  the caller sees what the call did, the callee's changes to the caller's entity
  included. A call that fails leaves both as they were before it
  [decided under the owner's delegation, 2026-11-13]. <!-- proof: test crates/patina-db/tests/access.rs::a_call_onto_the_callers_own_entity_still_shares_its_vars; test crates/patina-db/tests/access.rs::a_callee_that_may_touch_what_the_caller_holds_still_shares_its_frames; test e2e/manifold/tests/proofs_e_calls.rs::a_failed_call_on_another_entity_leaves_both_as_they_were -->

## Types and values

- Types are inferred from starting values but always enforced. Numbers are `int` and
  `float`. <!-- proof: test crates/patina-sema/tests/check.rs::the_counter_checks; test crates/patina-sema/tests/check.rs::adding_a_string_to_an_int_points_at_the_string -->
- A `var`'s starting value, a setting's default and a struct field's default are values
  written out (P0409): a number with its unit, a string, a bool, `none` or an enum case (a
  setting may also name an asset or `entity.model.part("name")`). Anything worked out is
  set in code [recorded to match the compiler, 2026-11-20]. <!-- proof: test crates/patina-sema/tests/review_items.rs::s4_a_field_s_default_is_checked_where_it_is_written; test crates/patina-db/tests/review_sema_rules.rs::s12_a_member_whose_declaration_failed_is_one_error; error P0409; ladder examples/scripts/01-door/hinge.pta -->
- Operators are symbols: `!`, `&&`, `||`. <!-- proof: test crates/patina-syntax/tests/tower_syntax.rs::arithmetic_and_comparisons_read_as_before; ladder examples/scripts/04-tower-defense/waves.pta -->
- Units are part of numbers: time `ms s min h d` and `t` (ticks), angle `deg rad turn`,
  distance `m cm`, and rates by division (`m/s`; an angle over a time, `180deg/s` or
  `0.5turn/s`, is a spin, kept in radians a second, built 2026-12-04, and written `spin`
  as a type [the owner's decision, 2026-12-04]). A bare `0` works for any unit. Game time
  is an API, not a unit (`on dawn`, `world.clock.now > 20:00`) [`h` and `d` listed to
  match the compiler, 2026-11-20]. A block timer's interval counts in ticks (`on every
  20t`, blocks-1b, below); a time or a rate counted in ticks anywhere else (`wait 20t`,
  `2/t`) is refused, P0902: how long a tick lasts is the world's (blocks-1b: ticks are
  taken only in a block timer's interval, the owner's decision of 2026-11-20). <!-- proof: test crates/patina-db/tests/blocks_1b.rs::a_block_timer_in_ticks_is_the_engines_count_of_ticks; test crates/patina-db/tests/spin.rs::a_spin_is_kept_in_radians_a_second; test crates/patina-db/tests/spin.rs::a_spin_for_a_time_is_an_angle; test crates/patina-db/tests/spin.rs::a_spin_and_an_angle_do_not_add; test crates/patina-db/tests/spin.rs::a_spin_is_written_spin; ladder conformance/D10; test crates/patina-db/tests/review_sema_numbers.rs::s9_a_plain_number_where_a_quantity_is_wanted_is_offered_its_own_unit; test crates/patina-syntax/tests/src/lex_test.rs::quantities_and_errors; ladder examples/scripts/03-minigame/mistakes/m2.pta; test crates/patina-db/tests/blocks_1b.rs::ticks_are_refused_outside_a_block_timer_and_when_not_whole; test crates/patina-db/tests/lang_core_3.rs::a_rate_a_tick_is_refused_with_words; error P0902; test crates/patina-db/tests/audit_values.rs::a_syntax_error_in_a_value_is_said_once; test crates/patina-db/tests/audit_values.rs::a_known_unit_and_a_remainder_still_read -->
- `2/s` is a rate: a number over a time is a rate, a number over a rate is a time, and a
  rate times a time is a number [decided under the owner's delegation, 2026-11-14]. <!-- proof: test crates/patina-db/tests/tower_defense.rs::a_rate_and_a_time; ladder examples/scripts/04-tower-defense/mistakes/t1.pta -->
- `+=`, `-=`, `*=` and `/=` exist; `++` and `--` don't [C6]. <!-- proof: test crates/patina-sema/tests/check.rs::the_counter_checks; test crates/patina-db/tests/review_sema_numbers.rs::s9_a_quantity_is_scaled_by_a_plain_number; test crates/patina-syntax/tests/src/lib_test.rs::rejected_syntax_is_refused -->
- `round(x)`, `floor(x)` and `ceil(x)` make a plain float a whole number; `round`
  takes halves away from zero, exactly, for every float. A quantity is made plain first
  (`round(t / 1s)`), and a value past the largest int saturates [decided under the
  owner's delegation, 2026-11-11]. <!-- proof: test crates/patina-ir/tests/review_values.rs::round_is_exact_at_its_edges; ladder examples/scripts/05-auction-house/mistakes/a2.pta; test crates/patina-db/tests/reference.rs::every_example_in_the_reference_compiles; test crates/patina-ir/tests/proofs_a_values.rs::floor_and_ceil_run_and_a_float_past_an_int_saturates -->
- `/` always divides exactly: `7 / 2` is 3.5. Whole-number division is `div` (`//` is a
  comment) and the remainder is `%`; both round down, towards minus infinity, so
  `-1 div 16` is -1 and `-1 % 16` is 15 and grid maths works at negative coordinates. A
  float never quietly becomes an int: the checker offers `div`, `round`, `floor` or `ceil`,
  and `x /= 2` on an int is the same error. Units carry through (`8min / 2` is `4min`,
  `10m / 2s` is `5 m/s`, `30s / 10s` is `3.0`). There is no percent unit: fractions are
  plain decimals (`let fee = 0.05`) [B8]. <!-- proof: test crates/patina-db/tests/float_to_int.rs::a_float_given_to_an_int_is_offered_a_whole_number; ladder conformance/D17; test crates/patina-db/tests/review_sema_numbers.rs::s9_slash_divides_exactly; test crates/patina-db/tests/review_sema_numbers.rs::s9_a_float_from_slash_does_not_become_an_int; test crates/patina-sema/tests/check.rs::exact_division_is_not_whole_number_division; test crates/patina-ir/tests/opt.rs::a_power_of_two_is_a_shift_and_a_mask; error P0304 -->
- Numbers follow B8 as written. An int used where a float is wanted in arithmetic becomes
  that float. A quantity over or times a plain number keeps its unit (`8min / 2`,
  `t *= 2`, `t *= 2.0`); `x /= 2.0` on a float is fine; `t *= 2s` is an error. A bare
  `0` or a whole number is accepted where a float or a quantity's `0` is wanted in a
  starting value, as it is in a body; negative literals work in every starting value,
  and the smallest int can be written
  [decided under the owner's delegation, 2026-11-11]. <!-- proof: test crates/patina-db/tests/review_sema_numbers.rs::s9_a_quantity_is_scaled_by_a_plain_number; test crates/patina-db/tests/review_sema_numbers.rs::s9_a_quantity_is_not_scaled_by_a_quantity; test crates/patina-db/tests/review_sema_numbers.rs::s9_the_smallest_int_can_be_written; test crates/patina-sema/tests/review_items.rs::s4_a_field_s_default_may_be_negative_a_case_or_none; test crates/patina-db/tests/review_sema_numbers.rs::s9_slash_divides_exactly -->
- `int` arithmetic that overflows fails the run: `+`, `-`, `*`, `-x` and `div` past
  the largest or smallest int are a run failure (A2) like `div` by zero, reported in
  `/scripts problems` with the source line, undone, and counted as a strike. It is the
  same in development and release builds and on native and browser hosts. Silent
  wrapping would corrupt game state quietly, and behaviour that differed between dev
  and release would break replays and determinism, which depend on every machine
  running the same code the same way [decided under the owner's delegation,
  2026-11-10]. On the browser host an overflow in a mod is a reported problem as on a
  native one: the browser's wasm backend recovers the failed run's instance, a fresh
  instance of the same component set back to the image `start` left
  (`memory = "scratch"`), so the mod and the session carry on [R8-1; decided (owner,
  2026-12-05)]. <!-- proof: test e2e/manifold/tests/probes_server.rs::each_int_operator_overflows_as_a_fault; test crates/patina-ir/tests/overflow.rs::addition_faults_past_either_end; test crates/patina-ir/tests/overflow.rs::compound_assignment_and_negation_fault_too; test e2e/manifold/tests/counter.rs::the_click_counter_end_to_end; test e2e/manifold/tests/proofs_r8_harness_browser_overflow.rs::an_int_overflow_fails_the_run_on_the_browser_host -->
- Assets are literals: `@base:door_creak`. <!-- proof: ladder examples/scripts/01-door/mistakes/k1.pta; test e2e/manifold/tests/door.rs::the_locked_door_end_to_end -->
- `text` is for player-facing words: it is collected for translation automatically, and
  `{count}` becomes a variable. `string` is internal and never translated [C11]. (Built
  since screens-text-1, below: a float and a `time` in text, for the reader; since
  text-areas, a distance, a speed, an acceleration and a rate, as the number for the
  reader and the unit. A bool never goes in text, P0328: the owner's decision of
  2026-12-04, under "Text shown to players and a zone's area" below.) <!-- proof: test crates/patina-db/tests/text_per_reader.rs::text_is_its_message_and_the_build_writes_its_catalog; test crates/patina-db/tests/text_per_reader.rs::floats_and_times_are_written_for_the_reader; test crates/patina-db/tests/text_per_reader.rs::a_quantity_reads_as_its_number_then_its_unit; test crates/patina-db/tests/text_per_reader.rs::a_bool_never_goes_into_text; error P0328 -->
- Text knows the escapes `\n`, `\t`, `\"`, `\\`, `\{`, `\}` and `\u{hex}`; any other is
  an error at the escape. A backslash never continues text onto the next line, and text
  that never closes on its line is one error. A `}` with nothing to close is text. Text
  inside `{…}` is a literal of its own with the same rules
  [decided under the owner's delegation, 2026-11-11; the last two, 2026-11-12]. <!-- proof: test crates/patina-syntax/tests/review_strings.rs::sy5_the_known_escapes_give_their_characters; test crates/patina-syntax/tests/review_strings.rs::sy5_an_unknown_escape_is_an_error_at_the_escape; test crates/patina-syntax/tests/review_strings.rs::sy9_a_backslash_never_carries_text_onto_the_next_line; test crates/patina-syntax/tests/review_strings.rs::text_with_no_closing_quote_is_one_error_at_the_quote; test crates/patina-syntax/tests/review_strings.rs::sy8_the_end_of_a_literal_and_of_each_interpolation; test crates/patina-syntax/tests/review_strings.rs::sy5_escapes_are_checked_wherever_a_string_stands -->
- "Maybe nothing" is `Type?` with `none`, `if let`, `?.` and `??`. An optional chain gives
  an optional: `player.team(Party)?.players` is a `[Player]?`, the members after a `?.` go
  on in the chain (`foes.first?.Health.current` is a `float?`), and a member that is
  optional itself is not wrapped again [F11; decided 2026-12-04, built in gaps-optionals]. <!-- proof: test crates/patina-ir/tests/optional_vars.rs::optional_vars_are_written_and_read; test crates/patina-db/tests/tags_and_cues.rs::particles_give_a_cue_too_and_an_optional_cue_stops_through_question_dot; ladder examples/scripts/04-tower-defense/mistakes/t3.pta; test crates/patina-ir/tests/optional_chains.rs::an_optional_chain_gives_an_optional_and_goes_on_to_its_end; test crates/patina-ir/tests/optional_chains.rs::what_a_chain_does_not_take; ladder conformance/F11; ladder conformance/T8 -->
- A member of an optional used as if it were there is one error (P0329) for every kind of
  optional, and each `T?` knows why it might be none, so the message can say it
  ("`target` might be none: there may be no enemy in range"). An optional in arithmetic is
  P0311, and one given where a plain value is wanted P0301, as any value of the wrong
  type is. `x?.Component?.f()` calls through an entity that may be missing and a
  component it may not carry [decided under the owner's delegation, 2026-11-14; the
  codes corrected to the compiler, 2026-11-20]. (`.Component?` is built since
  gaps-optionals; a name that is no component or `pub` trait there is P0229, and `?.` on a
  value always there P0327.) <!-- proof: test crates/patina-db/tests/tower_defense.rs::t3_a_value_that_might_be_none; test crates/patina-ir/tests/strings.rs::a_split_list_keeps_the_list_rules; error P0329; test crates/patina-ir/tests/optional_chains.rs::an_entity_is_asked_for_a_component_it_may_not_carry; error P0229; error P0327; test crates/patina-db/tests/proofs_a_rules.rs::an_optional_in_arithmetic_is_p0311; error P0311 -->
- Every type has an optional, plain values included (`int?`, `time?`, `Entity?`): a
  value where a `T?` is wanted is there, `if let`, `??` (with a value, `return` or
  `fail`) and `?.` read one, and an upgrade's `old.x` is an ordinary `T?`. Underneath, a
  `T?` whose `T` has a value it never takes (a task's id 0, an enum's -1, a placed
  thing's 0) is carried as a `T`; any other carries whether it is there first. A
  component var of any plain type, `string`, `text`, `Moment`, `Player` or a placed
  thing may be optional [decided under the owner's delegation, 2026-11-11; built
  2026-11-19, lang-core-1]; an upgrade's `old` doesn't read an optional var's older copy
  [lang-core-1; decided by the owner, 2026-11-20, accepting the provisional call]. A var
  that may be `none` of an enum is, to the engine, the enum or nothing [decided under
  the owner's delegation, 2026-11-13]. <!-- proof: test crates/patina-ir/tests/optional_vars.rs::optional_vars_are_written_and_read; test crates/patina-db/tests/lang_core_1.rs::optional_vars_of_any_type_are_saved_and_read_back; test crates/patina-db/tests/review_backend_values.rs::bk3_an_optional_enum_starts_as_none_and_is_declared_as_one; test e2e/manifold/tests/lang_core_1.rs::optional_vars_and_struct_defaults_through_a_save_and_a_load; test crates/patina-db/tests/lang_core_1.rs::an_upgrade_cant_read_an_optional_vars_older_copy -->
- `match` uses `=>`, `none =>` and `else =>`. Matching on a name narrows it in each arm.
  `match` can produce a value. The formatter aligns arrows, and if any arm needs braces,
  every arm gets them. A run of arms aligns its arrows, `else =>` included; an arm much
  wider than the others starts a new run, so short arms keep their arrows close, as
  gofmt does [decided by the owner, 2026-11-21]. Two arms in a row whose patterns are
  both at most 20 characters align; otherwise an arm 2.5 times the run's width, or a
  2.5th of it, starts a run. `_` only skips a value. <!-- proof: test crates/patina-ir/tests/match_full.rs::none_is_an_arm_of_a_value_that_may_be_none; test crates/patina-syntax/tests/format_rules.rs::r2_arrows_line_up; test crates/patina-syntax/tests/format_rules.rs::r2_a_much_wider_arm_starts_a_new_run; test crates/patina-syntax/tests/format_rules.rs::r2_patterns_up_to_twenty_wide_always_align; test crates/patina-syntax/tests/format_rules.rs::r2_a_wider_arm_within_the_ratio_joins_the_run; test crates/patina-syntax/tests/format_rules.rs::r3_one_arm_with_statements_braces_them_all -->
- Every `match` covers every case, statements included; `else => {}` says the rest do
  nothing, and a quick fix adds missing arms. Values without a fixed set of cases need
  `else`. A match on another mod's enum always needs `else`, so adding a case to a
  `pub enum` is a compatible change [O1]. <!-- proof: test crates/patina-ir/tests/match_full.rs::what_a_match_in_full_refuses; test crates/patina-db/tests/quests_sema.rs::a_guarded_arm_does_not_cover_its_case; test crates/patina/tests/lsp_editing.rs::the_quick_fixes_add_missing_arms_and_sync; test crates/patina-db/tests/freeze.rs::a_match_on_another_mods_enum_needs_else; error P0712; error P0715 -->
- Function bodies in `{ }` give their result with `return`; ending one with a bare value
  is an error with a quick fix. One-line functions use `=>`. An `if` or `match` used as a
  value gives each branch's last expression [O2]. A function that gives a value ends
  every path in `return` or `fail`: an `if` with an `else`, an `if let` with one, and a
  `match` whose arms all leave count [decided under the owner's delegation, 2026-11-13]. <!-- proof: test crates/patina-db/tests/review_sema_rules.rs::s12_a_function_gives_its_value_on_every_path_not_only_its_last_line; test crates/patina-db/tests/review_sema_rules.rs::s12_a_bare_last_value_is_one_error_with_its_fix; test crates/patina-ir/tests/review_values.rs::a_later_operand_does_not_change_an_earlier_one; error P0319 -->
- Value filters are a plain `if`, plus `where` on match arms. `where` is never allowed in
  type aliases. <!-- proof: test crates/patina-ir/tests/match_full.rs::a_where_on_a_success_arm_is_read; test crates/patina-ir/tests/match_full.rs::none_is_an_arm_of_a_value_that_may_be_none; test crates/patina-syntax/tests/gaps_parser.rs::where_is_never_part_of_a_type_alias -->
- Enum values are lowercase. `.countdown` is enough wherever the type is already known;
  the full name (`Phase.waiting`) is needed only where nothing says which enum. Enum
  values have their own colour in the editor [M5]: the language server gives them as their own semantic tokens (`enumMember`) [built 2026-12-05]. <!-- proof: test crates/patina-db/tests/review_sema_names.rs::s11_types_are_capitalized_and_values_lowercase_wherever_declared; ladder examples/scripts/03-minigame/mistakes/m1.pta; test crates/patina-db/tests/day.rs::the_day_reads_and_a_named_time_of_day; error P0209; test crates/patina/tests/lsp_tokens.rs::labels_and_enum_values_are_their_own_tokens; test crates/patina/tests/lsp_tokens.rs::a_file_in_no_mod_is_coloured_from_its_tree -->
- Enum cases can carry named values: `too_poor(need: int)`, `item(kind: Item, count: int)`.
  You make one like a function call, with the first value bare and the rest labelled:
  `.item(@base:iron_sword, count: 3)`. A match gives the values in order, under names you
  choose: `.too_poor(need) =>`. `_` skips a value. Cases without values compare with `==`,
  beside cases that carry values too (`reason == .gone`).
  In the inspector, an enum setting is a dropdown with fields for the chosen case [A3]. (Not built yet: the inspector's dropdown.) <!-- proof: test crates/patina-ir/tests/fail_values.rs::a_cases_values_reach_the_arm_that_names_them; test crates/patina-ir/tests/match_full.rs::patterns_inside_a_cases_values_test_and_name_them; test crates/patina-db/tests/auction_sema.rs::failing_with_values; test crates/patina-ir/tests/optional_chains.rs::a_case_without_values_compares_beside_cases_with_values; test crates/patina-ir/tests/optional_chains.rs::a_case_with_values_and_two_values_still_do_not_compare; ladder conformance/A3; not-built the inspector's dropdown with fields for an enum setting -->
- `match` takes a case's values apart by position (`.go(steps, fast) => …`, `_` for one
  not wanted, a label where one is written), and matches an entity by what it is
  (`Player =>`, `who: Player =>`, with `else` required). An arm may add `where`, take a
  case's values apart with patterns of their own, match literals (ints, bools and
  strings), match `Entity with X`, and `none =>` matches a missing value [decided under
  the owner's delegation, 2026-11-14; built 2026-11-19, lang-core-1]. A float or a
  quantity isn't matched (compare with `if`). A name arm, `Entity` and `e: Entity` (with
  no `with` or `where`) take the rest, as `else` does; over a `T?` they take the rest
  inside, not `none`. `where` on `else` or `_` is refused (P0717), and a pattern inside
  a case's value can't bind a unique value (P0719) [lang-core-1; decided by the owner,
  2026-11-20, accepting the provisional call]. <!-- proof: test crates/patina-ir/tests/match_full.rs::literal_arms_take_their_values; test crates/patina-ir/tests/match_full.rs::patterns_inside_a_cases_values_test_and_name_them; test crates/patina-ir/tests/match_full.rs::entity_arms_test_what_it_carries; test crates/patina-ir/tests/match_full.rs::what_a_match_in_full_refuses; error P0717; error P0903; test crates/patina-db/tests/reference.rs::every_example_in_the_reference_compiles -->
- A case's values may have defaults (`failed(reason: Fail = .other)`), so `.failed` is
  `.failed(.other)` [decided under the owner's delegation, 2026-11-16]. <!-- proof: test crates/patina-db/tests/creatures_run.rs::a_stopped_task_runs_its_defers_innermost_first; test crates/patina-db/tests/creatures_check.rs::failed_is_failed_other; test crates/patina-db/tests/proofs_a_rules.rs::a_mods_own_enum_takes_a_default_on_a_cases_value -->
- `==` compares assets by their key, and entities (an `Entity?` with an `Entity` too) by
  their lasting ids [decided under the owner's delegation, 2026-11-16]. <!-- proof: test crates/patina-db/tests/creatures_run.rs::a_task_waits_with_its_frames_and_its_wake; test crates/patina-db/tests/creatures_check.rs::entities_and_items_compare; test crates/patina-ir/tests/proofs_a_values.rs::assets_compare_by_their_key_at_run_time -->

## Finding things

- Queries name what they want by component, and the engine answers from its indexes:
  `entity.nearby(Enemy, within: 12m)` returns the closest first, plus `world.all(Enemy)` and
  `world.count(Enemy)`. Results are already typed (`[Entity with Enemy]`) [T1]. <!-- proof: test crates/patina-db/tests/tower_backend.rs::what_a_list_is_asked_runs; test crates/patina-db/tests/tower_defense.rs::a_list_is_asked; ladder examples/scripts/04-tower-defense/tower.pta; test e2e/manifold/tests/finds.rs::a_search_past_4096_fails_at_its_line_and_is_never_cut_short -->
- Built so far: `world.all(X)` and `world.all(X, within: distance, of: place)`, where `X`
  is a trait or a component of the mod: nearest first when a place is given, in id order
  when not. For a trait the result is a list of things, found in every loaded mod that
  offers it, with or without a dependency between the two [decided under the owner's delegation, 2026-11-14]. <!-- proof: test crates/patina-db/tests/freeze_backend.rs::the_nova_freezes_what_any_mod_offers_nearest_first; test crates/patina-db/tests/freeze_backend.rs::the_mods_own_things_are_called_directly; test e2e/manifold/tests/freeze.rs::a_nova_freezes_what_any_mod_offers -->

## Failure

- A function that can fail says so in its signature, and with what:
  `-> Item fails BuyError`, or `fails NotEnough` when it gives nothing back. The error is an
  ordinary enum. `fail .gone` stops the function with that reason [A1]. <!-- proof: test crates/patina-ir/tests/fail_values.rs::a_cases_values_reach_the_arm_that_names_them; test crates/patina-db/tests/auction_sema.rs::failing_with_values -->
- Callers must handle a failure; dropping the result is an error. There are three ways:
  - `match` every case: the success is a type arm (`kind: Item =>`), and a match on a
    failure must be complete;
  - `??` as "or else", the same as for `none`: `?? return`, or `?? fail .bag_full` to
    substitute a reason;
  - `try`, which passes the failure up unchanged.
  After `try x` or a wait, `??` handles what it gives (see "Time and waiting").
  `if let` takes the success alone. It is checked as the `match` it means: a success arm
  and `else` [built 2026-11-16]. <!-- proof: test crates/patina-db/tests/auction_sema.rs::items_in_the_prelude; test crates/patina-ir/tests/fail_values.rs::a_cases_values_reach_the_arm_that_names_them; test crates/patina-ir/tests/fail_values.rs::or_else_drops_what_a_failure_carries; test crates/patina-db/tests/review_sema_rules.rs::s12_if_let_over_a_call_that_can_fail_takes_its_success; error P0703 -->
- Use `Type?` when there's nothing to explain, and `fails` when the reasons differ. Event
  handlers can't fail; they handle failures themselves. <!-- proof: no-code choosing `T?` or `fails` is guidance; test crates/patina-db/tests/proofs_a_rules.rs::an_event_handler_that_fails_is_refused -->
- An action the host refuses fails the run at the call when the refusal can be known
  then (the mod lacks the permission, the target is not its own): the run is undone
  and the problem names the line and the reason. A refusal only the host's later
  apply step can see (the target went away in between) is reported in the script log
  as a warning, since the run that asked has already succeeded
  [decided under the owner's delegation, 2026-11-10]. <!-- proof: test e2e/manifold/tests/coin.rs::a_refused_op_fails_the_run_at_the_call; test e2e/manifold/tests/proofs_r7_3_world.rs::a_refusal_seen_only_at_the_apply_is_a_warning_and_undoes_nothing -->
- Every host call's answer is read: a refusal fails the run at the line, with what was
  refused and the engine's reason. One answer is not a refusal: a sound the engine drops
  because the tick's sound budget is spent. The call returns normally, the handler's
  changes stand, and nothing is logged for the drop, so a dropped sound never undoes
  gameplay [decided under the owner's delegation, 2026-11-13]. <!-- proof: test crates/patina-db/tests/review_backend_refusals.rs::bk8_a_refused_tell_fails_the_run; test crates/patina-db/tests/review_backend_refusals.rs::bk8_a_refused_sound_fails_the_run; test crates/patina-db/tests/review_backend_refusals.rs::bk8_a_rate_limited_sound_is_dropped_and_the_run_goes_on -->
- A pause the engine refuses is the engine's to report: it cancels the task and names
  the refused wait. The compiled code undoes the stretch just resumed and returns, so
  one refusal is one problem and the task gets its clean-up resume. The rule behind
  both: the compiled code fails the run for a refusal unless the engine has already
  reported that refusal as the task's own
  [decided under the owner's delegation, 2026-11-14]. <!-- proof: test crates/patina-db/tests/review_backend_refusals.rs::bk8_a_refused_pause_undoes_the_stretch_it_follows; test e2e/manifold/tests/probes_server.rs::a_refused_pause_is_one_failed_resume_and_the_task_cleans_up; test e2e/manifold/tests/probes_server.rs::a_refused_pause_ends_its_task -->
- When the engine refuses a find or a read because the mod has asked too much in one
  tick, or of too large an area, the failed run says that in the compiler's own words,
  not the engine's `too-large` [decided under the owner's delegation, 2026-11-14]. <!-- proof: test crates/patina-db/tests/timer_system.rs::the_timers_stop_at_one_of_the_ticks_limits; test e2e/manifold/tests/finds.rs::a_search_past_4096_fails_at_its_line_and_is_never_cut_short -->
- What a mod may raise is capped by the engine: an event's arguments at 4,096 bytes,
  and for one mod in one tick half an inbox of events (4,096) and 1 MiB of arguments.
  A raise past either is a refusal and fails the run at that raise
  [decided under the owner's delegation, 2026-11-13]. <!-- proof: test crates/patina-db/tests/review_backend_refusals.rs::a_refused_raise_names_the_engines_reason; test crates/patina-db/tests/review_backend_refusals.rs::a_raise_past_the_ticks_rate_fails_at_the_raise_that_went_over; test e2e/manifold/tests/proofs_e_caps.rs::an_events_words_and_a_ticks_raises_are_capped -->
- Write failing functions check-first. It is reliable, because nothing runs between a check
  and the action (M2) [A2]. <!-- proof: no-code writing failing functions check-first is guidance -->
- Undoing is the safety net. A function that fails leaves no trace: its changes, and those
  of everything it called, are undone. That includes state, spawns, despawns, mail and
  started tasks; queued messages and sounds are dropped. Lines it printed still show in
  the script log, marked undone. A failure that is handled undoes the failed call together
  with the work of its arguments: the arguments and the call are one nested run, undone
  together. So `nest.put(beak.take()) ?? return .failed(.full)` leaves the stack in the
  beak. The rule is the same however the failure is handled, with `??`, `match` or
  `if let`; with `try` the whole function is undone anyway [decided by the owner,
  2026-11-16; amends A2's "a failure that is handled undoes only the failed call"]. A
  run stopped by fuel metering is undone back to its last `wait`. A paused call whose
  stretch fails or runs out of fuel is then cancelled at that wait: it is resumed once
  more, on a fresh grant of fuel, only to stop, so its `defer`s run, innermost first,
  and it ends. If that resume fails too, the call is dropped and the problem says so;
  the function's other paused calls go on [guest-runtime Q1, accepted 2026-11-10; as
  built in the engine `cf51a64ea5`: `manifold-server-state/src/guest_tasks.rs:680-740`,
  and the rerun at `manifold-wasm-host-core/src/orchestrator.rs:1982-1986`, which comes
  in the same tick unless the task system has rerun eight times (`journal.rs:112`); held
  by the engine's
  `a_failed_resume_cancels_its_task_and_a_second_failure_drops_it` and the compiler's
  `a_refused_pause_is_one_failed_resume_and_the_task_cleans_up`]. <!-- proof: test crates/patina-ir/tests/handled_failure.rs::a_failed_put_undoes_the_take_in_its_argument; test crates/patina-ir/tests/handled_failure.rs::a_failed_call_undoes_what_its_arguments_changed; test e2e/manifold/tests/probes_server.rs::a_refused_pause_is_one_failed_resume_and_the_task_cleans_up; test e2e/manifold/tests/counter.rs::the_click_counter_end_to_end; test e2e/manifold/tests/proofs_e_caps.rs::a_line_printed_by_a_run_that_fails_stays_in_the_log_marked_undone; test e2e/manifold/tests/proofs_f_runs.rs::a_stretch_out_of_fuel_is_undone_to_its_wait_and_cancelled_there; test e2e/manifold/tests/proofs_f_runs.rs::a_cancel_that_runs_out_of_fuel_too_is_dropped -->
- A predicted run (P2) follows the same rule on both machines. When it fails on the
  server, nothing it did happens and the presser's copy is undone; when it fails only on
  the presser's machine, nothing shows until the server's answer. No `defer` runs in
  either case [A2, P2; agreed with the script-host-predicted engine spec, 2026-11-09]. <!-- proof: test e2e/manifold/tests/probes_predicted.rs::a_refusal_in_a_server_block_names_its_line_and_reason; test e2e/manifold/tests/frost.rs::a_cast_the_server_refuses_is_undone; test e2e/manifold/tests/proofs_r7_3_predicted.rs::a_run_failing_only_on_the_pressers_machine_shows_nothing_and_runs_no_defer -->
- A function that can fail can't `wait`, so its half-done state is never seen. <!-- proof: test crates/patina-db/tests/minigame.rs::waits_stand_where_they_can; error P0807 -->

## Entities, players and teams

- The only built-in kinds are `Entity`, `Player` and `Team`, plus the scopes `World`,
  `Realm` and `Experience` (O8). Everything else is described by components:
  `Entity with Effects`. Creators name combinations with type aliases
  (`pub type StoneCritter = Critter with Stone`). A `pub type` names only `pub` types and
  `pub` components, as a `pub struct`'s fields do (P0417) [the owner's decision,
  2026-12-04]. Blocks are not entities [F6; the scopes
  added with the script-host-access engine spec, 2026-11-10]. `with Brain` asks the
  engine whether an entity has a brain (`brain.has-brain`) [built 2026-12-04, gaps;
  tested 2026-12-05]. <!-- proof: ladder examples/scripts/12-frost-staff/mistakes/f1.pta; test crates/patina-db/tests/blocks_check.rs::what_a_block_cant_have; error P0465; test e2e/manifold/tests/worlds.rs::a_lever_opens_a_crypt_sends_its_user_and_closes_it; test crates/patina-syntax/tests/gaps_parser.rs::type_aliases_name_a_type_and_its_components; test crates/patina-db/tests/gaps_types_with.rs::an_alias_is_its_type_and_its_components_wherever_it_is_named; test crates/patina-db/tests/gaps_types_with.rs::a_handlers_parameter_may_be_an_alias; test crates/patina-db/tests/gaps_types_with.rs::what_an_alias_refuses; test crates/patina-db/tests/gaps_types_with.rs::a_pub_alias_names_only_what_is_pub; error P0417; test crates/patina-db/tests/gaps_types_with.rs::a_pub_alias_is_on_the_surface_and_a_dependent_names_it; test crates/patina-db/tests/gaps_types_with.rs::an_engine_part_is_a_with_the_checker_takes; test crates/patina-db/tests/gaps_types_with.rs::a_structs_field_may_name_an_alias; test crates/patina-db/tests/gaps_types_with.rs::a_struct_holding_an_alias_builds; test crates/patina-db/tests/gaps_types_with.rs::an_alias_may_name_a_struct_whose_field_names_another_alias; test crates/patina-db/tests/gaps_types_with.rs::an_alias_that_names_itself_through_a_struct_is_refused; ladder conformance/F16; test crates/patina-db/tests/creatures_asks.rs::with_brain_asks_the_engine_whether_an_entity_has_a_brain; test crates/patina-db/tests/creatures_asks.rs::a_mod_without_with_brain_imports_no_question; test crates/patina-db/tests/audit_pub_surface.rs::a_pub_components_pub_members_name_only_pub_types; test crates/patina-db/tests/audit_pub_surface.rs::pub_types_in_a_pub_components_members_build; test crates/patina-db/tests/audit_pub_surface.rs::a_surface_naming_a_private_type_is_refused_not_a_crash -->
- A `Player` where an `Entity` is wanted means the player's body, wherever a value
  flows: a call argument, a `let`, an assignment, a `return`, an `if` or `match` value,
  `??` [decided under the owner's delegation, 2026-11-11]. <!-- proof: test crates/patina-db/tests/review_sema_flow.rs::s1_a_player_kept_as_an_entity_is_its_body; test crates/patina-db/tests/review_sema_flow.rs::s1_a_player_assigned_to_an_entity_is_its_body; test crates/patina-db/tests/review_sema_flow.rs::s1_a_player_in_an_if_value_is_its_body; test crates/patina-db/tests/review_sema_flow.rs::s1_a_player_after_or_else_is_its_body; test crates/patina-db/tests/review_sema_flow.rs::s1_a_player_given_back_as_an_entity_is_its_body; test crates/patina-db/tests/review_sema_flow.rs::s1_a_player_in_a_match_arm_is_its_body -->
- **Replaced: the base library came (base-teams), and these stand-ins are gone.** Until the base library is written in Patina (it needs lists of players and teams),
  the pieces the examples use stand in: the Manifold prelude gives `Team` as two sides
  (`red`, `blue`), the team kind `Side`, and `Zone.only_team` (the 6 m cube around the
  placed thing a `Zone` setting points at; a player's side follows the order the host
  lists players in); `Scoreboard` and `Sides` are Patina in the test mods
  (`tests/mods/patina-koth/scripts/scoreboard.pta`), which the ladder also compiles
  examples with. They go when the base library comes
  [decided under the owner's delegation, 2026-11-11]. <!-- proof: test e2e/manifold/tests/base_teams.rs::a_game_scores_its_teams_on_base_teams_scoreboard; no-code a replaced entry: its stand-ins are gone -->
- A component every player's body carries needs no `with` on a `Player`: the
  experience's player archetype (its data: `data/player/designate.ron` and the
  archetype it names, with the patches other mods make to it) says which, so
  `caster.Effects.apply(…)` checks when the base library gives every player Effects.
  The base library's Cooldown and Effects stood in as Patina in the frost staff's test
  mod until the base library came; those stand-ins are gone [decided under the owner's delegation, 2026-11-11]. <!-- proof: test crates/patina-db/tests/review_backend_assets.rs::bk5_the_order_files_are_read_in_does_not_matter; ladder examples/scripts/12-frost-staff/frost_staff.pta -->
- `world.spawn(…)` gives the new entity at once, so the run can keep it in a var or pass
  it on, but the entity exists from the next tick: reading its components before then
  gives nothing. A failed run spawns nothing. <!-- proof: test crates/patina-db/tests/tower_defense.rs::a_call_on_what_was_just_spawned_is_held; test e2e/manifold/tests/m3_waiting_calls.rs::a_read_of_a_just_spawned_entity_in_another_function_still_fails; test e2e/manifold/tests/hits_spawns.rs::a_spawn_gives_two_components_their_first_values; test e2e/manifold/tests/proofs_a_failed_runs.rs::a_failed_run_raises_spawns_and_tells_nothing -->
- A call that gives nothing, on an entity spawned in this run, is made when the entity
  exists (the next tick), in the order written; anything that needs an answer from it
  fails the run at that line, wherever the call is written: in the function that spawned
  the entity, or in one of the component's functions it was handed to as an `Entity`
  parameter, or on an `Entity` `var` it was put in (built since
  m3-waiting-calls; before, only the spawning function's calls were held). An entity spawned this tick and put in a `var` reads back in that tick as still
  to come and, if it never came to be, later as `none` [decided under the owner's delegation, 2026-11-14]. <!-- proof: test crates/patina-db/tests/m3_calls.rs::a_call_on_an_entity_a_parameter_holds_is_held_when_it_is_still_to_come; test e2e/manifold/tests/m3_waiting_calls.rs::a_call_on_a_just_spawned_entity_in_another_function_is_held; test e2e/manifold/tests/m3_waiting_calls.rs::a_read_of_a_just_spawned_entity_in_another_function_still_fails; test crates/patina-db/tests/tower_backend.rs::an_entity_in_a_var_is_found_again -->
- `Entity with Enemy` also has everything Enemy needs, including what those components need.
  Outsiders use the component's name (`foe.Health`); the names a component gives its
  needs are private. An entity has at most one of each component, and needs share it. If
  a component stops needing something, every script relying on it gets an error on save
  [T8]. <!-- proof: test crates/patina-db/tests/tower_defense.rs::a_list_is_asked; ladder conformance/T8; test crates/patina-db/tests/proofs_a_rules.rs::needs_of_needs_are_carried_their_names_are_private_and_a_dropped_need_is_an_error -->
- A team is a group of players with components of its own. The word is for developers;
  each experience decides what players call it. A team's components say what kind it is,
  a player can be on several teams at once, and each kind sets its own rules, such as one
  per player. Membership is the team's own state, so only its components change it.
  `player.team(Guild)` finds one, and `sync(Party)` shows a value to players who share a
  team of that kind. The base library ships Party, Guild and Side [M6]. <!-- proof: test crates/patina-db/tests/client_team.rs::a_team_kind_s_code_changes_its_teams_and_reads_them_back; test crates/patina-db/tests/client_team.rs::only_a_team_kind_s_code_changes_a_team_s_members; error P0871; test e2e/manifold/tests/client_team.rs::a_team_kind_s_code_changes_its_team_and_reads_the_changes_back; test e2e/manifold/tests/base_teams.rs::a_game_finds_its_players_base_party; test crates/patina-db/tests/sync_audiences.rs::a_team_kinds_var_is_named_by_the_kinds_type_id; test crates/patina-db/tests/sync_audiences.rs::a_name_that_is_no_team_kind_names_no_audience; ladder conformance/M6/teams.pta; test e2e/manifold/tests/gaps_engine.rs::a_party_var_reaches_the_party_and_no_one_else -->
- A team holds its players by their lasting ids, so offline members stay members, and a
  `Team` value is the team's lasting id, safe to keep in state. Joins, leaves and
  disbands are drafted like block edits: the run sees its own changes at once, and a
  failed run undoes them. A team created in a run can't be used by that run; it exists
  once the run succeeds [M6; agreed with the script-host-access engine spec, 2026-11-10]. <!-- proof: test crates/patina-db/tests/client_team.rs::a_team_kind_s_code_changes_its_teams_and_reads_them_back; test crates/patina-db/tests/client_team.rs::a_team_created_from_code_is_named; test e2e/manifold/tests/proofs_e_teams.rs::a_made_team_is_seen_from_the_next_run_and_keeps_its_offline_members -->
- `if let x: T with C = v` narrows a player or an entity that is always there to one
  that carries `C` [decided under the owner's delegation, 2026-11-15]. <!-- proof: test crates/patina-db/tests/x4_calls.rs::a_pub_component_and_its_pub_events_are_on_the_surface; test crates/patina-ir/tests/review_values.rs::if_let_with_a_component_asks_about_the_players_body; test crates/patina-db/tests/traits_with.rs::an_if_lets_with_names_a_trait_and_its_block_calls_through_it -->

How reach-1 reached the engine's calls [built 2026-11-20; each call below PROVISIONAL,
owner to confirm, with its alternative]:
- **`entity.damage(amount, kind: @damage_type, by:)`, `entity.heal(amount, by:)` and
  `entity.apply_effect(@effect, for:, by:)`** are the engine's damage pipeline, which the
  base library's `Health` and `Effects` are written on. They are an entity's members,
  server code's and a change (predicted code puts them in `server { }`, and a score can't
  call them), checked at the call and sent when the run succeeds. `by:` is an `Entity?`
  on all three (who dealt, healed or applied it; none is the world's), and an effect's
  level is 1. The alternatives: names only the base library reaches; a level to give. <!-- proof: test crates/patina-db/tests/reach_ops.rs::each_op_reaches_the_engine_as_it_reads_it; test crates/patina-db/tests/reach_ops.rs::predicted_code_puts_them_in_server_blocks; test crates/patina-db/tests/proofs_a_rules.rs::a_score_is_refused_the_damage_pipelines_calls; error P0491 -->
- **`camera` in client code** is this machine's camera this frame: its `position`,
  `forward`, `up` and `fov` [P6], and its `mode` since (reach); its aspect, viewport and
  controller aren't read.
  In server code it is P0859. The alternative: all of the engine's camera view. <!-- proof: test crates/patina-db/tests/reach_camera.rs::the_frame_reads_the_camera_as_the_engine_writes_it; test crates/patina-db/tests/reach_camera.rs::server_code_has_no_camera; test crates/patina-db/tests/reach_camera.rs::the_mode_is_read_as_the_engine_writes_it; error P0859 -->
- **Every name of the engine's `host.json` is bound, reached or listed** in
  [host-api.md](host-api.md), each listed one `left out` or `waits` with why, and a test
  holds it. A "left out" row marked PROVISIONAL is reach-1's call; its alternative is to
  bind the name. <!-- proof: test crates/patina-db/tests/host_reach.rs::every_host_name_is_reached_or_listed; test crates/patina-db/tests/host_reach.rs::a_new_engine_member_fails_by_name -->
- **Team changes and a player's teams of a kind** are built: see client-team, below. <!-- proof: test crates/patina-db/tests/client_team.rs::a_team_kind_s_code_changes_its_teams_and_reads_them_back; test e2e/manifold/tests/client_team.rs::a_team_kind_s_code_changes_its_team_and_reads_the_changes_back -->

How client-team reached the team calls [built 2026-11-21 on the engine's reach-1 E1 and
E2; each call below decided within the rules while the owner was away, owner to
confirm, with its alternative]:
- **`team.join(player)` fails with `TeamError`** (`.gone`, `.already_member`,
  `.one_per_player`, `.too_many_teams`): the engine refuses at the call, through the
  run's own changes, every join its commit would refuse. **`team.leave(player)` and
  `team.disband()` give nothing**: a team that is gone is nothing to leave or end, and
  any other refusal fails the run. The alternative: all three failing with `TeamError`. <!-- proof: test crates/patina-db/tests/client_team.rs::a_team_kind_s_code_changes_its_teams_and_reads_them_back -->
- **Only a team kind's component changes a team's members** (M6's "only its components
  change it"): the code of a component whose key is a declared team kind (P0871). The
  alternative: only the components on the team's own entity, which the build can't know. <!-- proof: test crates/patina-db/tests/client_team.rs::only_a_team_kind_s_code_changes_a_team_s_members; error P0871 -->
- **No `needs "team.manage"` mark**: an experience's game modules hold the node by
  default, so the build doesn't ask `mod.toml` for it; another mod's run is refused by
  the engine at the call. The alternative: mark it, and every game module lists it. <!-- proof: test crates/patina-db/tests/client_team.rs::a_team_kind_s_code_changes_its_teams_and_reads_them_back; test e2e/manifold/tests/proofs_r7_3_world.rs::the_engine_refuses_a_team_change_by_a_mod_that_is_not_a_game_module -->
- **`player.teams(Party)`** is every team of the kind the player is on, in join order,
  a realm-scoped kind's in every realm (`teams-of-kind`). Every team of any kind
  (`Player.teams`) is left out: no decision asks it. <!-- proof: test crates/patina-db/tests/client_team.rs::a_team_kind_s_code_changes_its_teams_and_reads_them_back -->
- **A team made from a script** is `world.create_team(kind, in_realm_of: player)`: a
  team of `kind` in the realm the player is in (for a kind scoped to a realm), else the
  experience's. It gives back the team's lasting id, reserved at the call; the team
  exists from the next tick, and the run that made it doesn't see it, so a join waits
  for a later run. No script hears `Team.created`: the code that made the team holds its
  id [base-lib-4 on the engine's E14, batch P; replaces "isn't built", whose alternative
  was `on team_created(team:)` heard on the world's carrier]. <!-- proof: test crates/patina-db/tests/client_team.rs::a_team_created_from_code_is_named; test e2e/manifold/tests/proofs_e_teams.rs::a_made_team_is_seen_from_the_next_run_and_keeps_its_offline_members -->

- **What a player may do** (TIER-2 A2): `player.may("node")`, `player.is_admin` and
  `player.limit("name")` are the engine's `permissions` calls by the player's
  connection; client code's same calls answer for `me` alone, from the set the server
  last sent, and fault for another player rather than answer for the wrong one. A
  player not connected holds nothing, rather than failing the run: a game asks about
  players who may have just left. The mod's own nodes and limits are declared in
  `mod.toml` as the engine's own mods declare them, and the build bakes them into the
  component's declarations, where the engine reads them; a node or limit written as
  text that the mod neither declares nor lists is P0442, since asking would always
  answer no [decided under the owner's delegation, 2026-12-02]. <!-- proof: test e2e/manifold/tests/perms.rs::a_player_may_or_may_not_and_an_admin_may; test crates/patina-db/tests/limit_names.rs::a_limit_is_named_as_the_engine_names_limits; error P0442; test e2e/manifold/tests/proofs_e_teams.rs::a_made_team_is_seen_from_the_next_run_and_keeps_its_offline_members; test crates/patina-db/tests/proofs_f_client.rs::client_code_faults_when_asked_about_another_player -->

## Networking and UI

- State stays on the server unless it is marked `sync` (everyone who can see the entity),
  `sync(owner)` (the owning player) or `sync(viewers)` (players who have a screen open on
  this entity). An auction house's listings are `sync(viewers)`, so players walking past
  don't receive every listing; opening the screen from the server is what lets a player
  see them [C4; `viewers` agreed with the screens-from-scripts engine spec, 2026-11-09].
  Each audience is a part of its own the engine sends to its players (`--viewers`);
  client code reads neither a `sync(viewers)` var nor a `sync(Party)` one (P0856), and an
  item has neither (P0406) [built 2026-12-04, gaps/engine-backed; client code's refusal
  kept by the owner's decision, 2026-12-04]. <!-- proof: test e2e/manifold/tests/lang_core_2.rs::a_synced_entity_var_names_its_entity_on_a_players_machine; test e2e/manifold/tests/coin.rs::the_coin_end_to_end; test crates/patina-db/tests/screen_rows.rs::the_owners_part_is_sent_and_the_servers_is_not; test crates/patina-db/tests/sync_audiences.rs::a_viewers_var_is_a_part_of_its_own; test crates/patina-db/tests/sync_audiences.rs::client_code_reads_neither; test crates/patina-db/tests/sync_audiences.rs::an_item_has_neither; ladder conformance/C4/stall.pta; test e2e/manifold/tests/gaps_engine.rs::a_viewers_var_reaches_the_player_with_the_screen_open -->
- Synced values notify clients when they change. Events stay on the server unless they
  are marked `sync` [C9]. <!-- proof: test e2e/manifold/tests/lang_core_2.rs::a_synced_entity_var_names_its_entity_on_a_players_machine; test crates/patina-db/tests/lang_core_3.rs::a_sync_event_is_declared_and_sent_to_players_machines_too; test crates/patina-db/tests/lang_core_3.rs::client_code_hears_only_sync_events; error P0853 -->
- The UI binds to state; scripts never push to the UI [C5]. <!-- proof: test crates/patina-manifold/tests/src/screens_test.rs::a_synced_var_binds; test e2e/manifold/tests/screens_text.rs::a_block_screen_draws_its_record; test crates/patina-db/tests/proofs_f_rules.rs::no_script_call_pushes_to_a_screen -->
- Screens are data: a `.ui.ron` file under `ui/screens/`, named like an asset
  (`@game:auction_screen`). A screen binds to synced state by a path that says whose state
  it is: `me`, the screen's subject, `world`, `realm`, `experience`, `team(Party)`, or an
  entity in a list. It can list the lists and maps in state, the entities with a component
  (`all(Score, by: points, desc, first: 10)`) and a team's members. `|` picks the first
  that has the state: the questbook binds `team(Party)|me/QuestProgress.open`, the party's
  progress if the player has one, else their own. Only `sync` state reaches a screen, so
  binding a plain `var` is impossible. The studio's UI editor offers bindings from a list
  [C5; screens agreed with the screens-from-scripts engine spec, 2026-11-09]. (Not built yet: the studio's UI editor.) <!-- proof: test crates/patina-manifold/tests/src/screens_test.rs::an_owners_var_under_another_subject_is_a_warning; test crates/patina-manifold/tests/src/screens_test.rs::a_synced_var_binds; test crates/patina-manifold/tests/src/screens_test.rs::an_unsynced_var_cannot_be_shown; test e2e/manifold/tests/screen_rows.rs::a_screen_repeats_a_row_per_synced_struct; error P0603; test e2e/manifold/tests/proofs_r7_3_screens.rs::all_sorts_by_a_field_descending_cuts_to_first_and_a_teams_members_are_a_list; not-built the studio's UI editor offering bindings -->
- The compiler checks screens both ways, as it does brain files (H2) and data files (Q2):
  a wrong component or var name is an error in the screen file at its line and column;
  binding a var that isn't `sync` is an error whose quick fix adds `sync`; binding a
  `sync(owner)` var under a subject other than `me` is a warning ("only its owner sees
  this"); renaming a var updates the screens; deleting or un-syncing a bound var is an
  error in the script. Built 2026-12-05 (r5/text-screens) as brain files' P0490 is: in
  `patina watch` and the studio, which hold the last build, an edit that takes a shown var
  away or takes its `sync` off is P0630 at the component or the var (the quick fix puts
  `sync` back), beside the screen file's own P0602 or P0603; a single build gives the
  screen file's alone. <!-- proof: test crates/patina-manifold/tests/src/screens_test.rs::a_misnamed_var_is_an_error_in_the_screen; test crates/patina-manifold/tests/src/screens_test.rs::an_unsynced_var_cannot_be_shown; test crates/patina-manifold/tests/src/screens_test.rs::an_owners_var_under_another_subject_is_a_warning; test crates/patina/tests/lsp_rename.rs::a_var_and_a_component_renamed_follow_into_scripts_and_screens; test crates/patina-db/tests/counter.rs::a_hud_binding_to_an_unsynced_var_is_an_error_in_the_screen; error P0602; error P0626; test crates/patina-db/tests/screens_both_ways.rs::a_shown_var_made_unsynced_is_an_error_at_the_var; test crates/patina-db/tests/screens_both_ways.rs::a_shown_var_taken_away_is_an_error_at_its_component; test crates/patina-db/tests/screens_both_ways.rs::the_script_says_nothing_without_a_build_that_showed_the_var; error P0630 -->
- `player.open_screen(@game:auction_screen, on: house)` opens a screen for a player;
  `on:` is needed when the screen's subject is an entity, and must be one with what the
  screen needs (`Entity with AuctionHouse`). `player.close_screen(@…)` and
  `player.has_screen_open(@…)` complete the set. Like `tell`, `open_screen` works on
  anything that has players: a team, the world. Opening waits for the run to
  succeed and is dropped if it fails (A2). A mod opens its own screens and any of its
  dependencies': a screen has no `pub` (items-screens-1, below). The build checks that
  `on:` carries what the screen's document says it is about (`subject: Entity(with:
  "game:auction_house")`), as a parameter's `with` is checked: P0212 where the value is
  known not to (built 2026-12-05, r6/client). There is no zone `open_screen`: a game
  opens a screen for the players in a zone by opening it for each, `for p in
  hill.players() { p.open_screen(@game:score) }`, with base-logic's `Zone.players()`
  [A4; decided by the owner, 2026-12-05]. <!-- proof: test crates/patina-db/tests/items_screens.rs::a_player_is_shown_a_screen_about_an_entity_and_about_them; test crates/patina-db/tests/items_screens.rs::a_screen_opened_is_written_out_and_takes_what_it_is_about; test e2e/manifold/tests/base_questbook.rs::the_questbook_screen_opens_and_its_claim_gives_the_reward; error P0866; test crates/patina-db/tests/client_time_screens.rs::on_carries_what_the_screen_needs; error P0212; test e2e/manifold/tests/r7_answers.rs::a_game_opens_a_screen_for_each_player_a_zone_holds; test e2e/manifold/tests/proofs_e_screens.rs::the_worlds_screen_opens_for_everyone_and_its_close_is_heard_on_the_world; test e2e/manifold/tests/proofs_e_teams.rs::a_teams_screen_opens_for_its_members_and_its_close_is_heard_on_the_team -->
- `on screen_closed(player: Player, screen: Screen)` runs on the subject's components (the
  entity's; the world's or realm's components for their screens; the team's; the player's
  for `me` screens and the experience's) whenever a screen the server opened closes, for
  any reason. A realm's screen is heard on the realm's carrier, the realm the player was
  in when it opened [the owner's decision, 2026-12-05]. Closing is
  how a chest screen hands back a stack the player was carrying. <!-- proof: test crates/patina-db/tests/items_screens.rs::a_screen_closing_is_heard_on_the_players_body; test e2e/manifold/tests/items_screens.rs::a_press_opens_a_screen_about_the_player_the_next_closes_it_and_it_is_heard; test e2e/manifold/tests/proofs_e_screens.rs::a_request_is_rate_limited_and_reaches_only_a_near_entity_or_one_with_a_screen_open; test e2e/manifold/tests/proofs_e_screens.rs::the_worlds_screen_opens_for_everyone_and_its_close_is_heard_on_the_world; test e2e/manifold/tests/proofs_e_teams.rs::a_teams_screen_opens_for_its_members_and_its_close_is_heard_on_the_team; test e2e/manifold/tests/proofs_e_screens.rs::a_realms_screen_close_is_heard_on_the_realms_carrier; test crates/patina-db/tests/client_time_screens.rs::a_realms_screen_close_needs_an_engine_that_names_the_realms_carrier -->
- On screen, a `Player` shows as their name, a `Moment` as a date and time in the reader's
  format, an amount as its number, an enum by its case name with its values, and a map as
  key and value rows. A component var may hold an enum whose cases carry values, saved and
  synced as its case and that case's values; a screen binds it as its case's name
  (`….phase.case`) and its values by their names (`….phase.left`) [A9; the owner's
  decision, 2026-12-05]. <!-- proof: test crates/patina-db/tests/auction_backend.rs::a_map_is_declared_as_rows_with_roles_at_their_paths; test crates/patina-db/tests/review_backend_values.rs::bk3_an_optional_enum_starts_as_none_and_is_declared_as_one; test crates/patina-db/tests/proofs_f_rules.rs::an_amount_is_shown_as_its_number; test crates/patina-db/tests/payload_vars.rs::an_enum_with_values_is_kept_in_a_var_as_its_case_and_values; test crates/patina-db/tests/payload_vars.rs::the_engine_knows_it_as_an_enum_of_its_cases_values_starting_at_its_case; test e2e/manifold/tests/r7_answers.rs::a_screen_shows_an_enum_var_by_its_case_and_values -->
- **A var of an enum whose cases carry values starts at the case written out**, with its
  values when it carries some (`var phase: Phase = .running(3, at: Vec3(x: 0m, y: 2m,
  z: 0m))`, `var phase = Phase.running(left: 3)`): each value written out, the first
  bare or labelled and the rest labelled, a place as a place setting's is, and one left
  out at the default its case gives it (P0433 when it has none). Saved and synced vars
  alike are declared to the engine starting at that case and its values, which a screen
  shows as its case and values before any code runs. With no starting value written it
  starts at its first case, when that case carries nothing (P0434 otherwise). A case's
  values are what a saved record's field may be, or a block's place (P0407 otherwise), as
  for one that may be missing [Q45; the owner's decision, 2026-12-05, replacing "starts
  at a case that carries nothing", decided under the owner's delegation the same day].
  <!-- proof: test crates/patina-db/tests/payload_vars.rs::a_var_of_an_enum_with_values_starts_at_a_case_written_out_or_its_first_bare_case; test crates/patina-db/tests/payload_vars.rs::a_var_starts_at_a_case_with_its_values_saved_and_synced_as_case_and_values; test crates/patina-db/tests/payload_vars.rs::a_var_that_starts_at_a_case_with_values_runs_from_there; test crates/patina-db/tests/payload_vars.rs::a_case_written_out_gives_each_value_it_carries_as_a_value_written_out; test crates/patina-db/tests/payload_vars.rs::a_value_a_case_written_out_leaves_out_takes_its_default; test e2e/manifold/tests/r8_lang.rs::a_screen_shows_a_var_at_the_case_and_values_it_starts_at; test crates/patina-db/tests/areas.rs::a_var_keeps_an_area_or_a_place_only_as_one_that_may_be_missing; error P0434 -->
- A player's screen reaches the server only through `on request name(player: Player, …)`
  handlers. The engine fills in `player` with the real sender, drops values of the wrong
  type, rate-limits each request (5 a second by default, adjustable), and delivers requests
  to an entity's component only within that entity's use range, or while a screen the
  server opened on that entity is open for the sender, so a mailbox opened from a menu
  works anywhere. A button names its request with the component
  (`AuctionHouse.buy`; in the screen file, `Request("game:auction_house.buy", args: [..])`).
  A `pub fn` is never reachable from a screen. Values a player chose are marked "from a
  player's screen" until checked. Requests return nothing; answers come back through
  `tell` or synced state [A7; screens agreed with the screens-from-scripts engine spec].
  The checker's mark: a number or a place a request carries (`int`, `float`, `Vec3`,
  `BlockPos`, or one with `?`), and what is worked out of it, is marked until the
  handler compares it with something (a comparison, `min`/`max`, `in`, a condition, a
  `match`); kept while marked, in the component's or the block's state, as money minted,
  or handed to the mod's own function that keeps it, it is P0519, a warning. "Where it
  matters" is these kept numbers and places; strings, bools, enums and entities carry no
  mark [R10-1; decided (owner, 2026-12-05): keep as built]. (Not built yet: the editor
  showing the mark.) <!-- proof: test crates/patina-db/tests/auction_sema.rs::requests; test crates/patina-db/tests/auction_sema.rs::what_a_request_is_not; test crates/patina-db/tests/auction_backend.rs::a_request_is_declared_and_its_values_decoded_in_either_form; test e2e/manifold/tests/auction.rs::a_tampered_sell_changes_nothing; test e2e/manifold/tests/screen_rows.rs::a_rows_press_asks_for_its_own_value; error P0513; error P0512; test e2e/manifold/tests/proofs_e_screens.rs::a_request_is_rate_limited_and_reaches_only_a_near_entity_or_one_with_a_screen_open; test crates/patina-db/tests/screen_values.rs::a_value_from_the_screen_kept_unchecked_is_said_where_it_is_kept; test crates/patina-db/tests/screen_values.rs::a_value_compared_with_something_is_kept_without_a_word; test crates/patina-db/tests/screen_values.rs::what_carries_no_mark_and_what_doesnt_keep_one; test crates/patina-db/tests/screen_values.rs::only_a_requests_values_are_marked; test crates/patina-db/tests/screen_values.rs::the_auction_houses_requests_check_what_they_keep; error P0519; not-built the editor showing a value's "from a player's screen" mark (editor work) -->
- Screens and `client component` code send requests into one queue, so an `on request`
  handler serves both alike, with the player taken from the connection and the same
  checks. Client code sends one with `requests.send(…)` [A7, P6; agreed with the
  script-host-access engine spec, 2026-11-10]. <!-- proof: test crates/patina-db/tests/auction_backend.rs::a_request_is_declared_and_its_values_decoded_in_either_form; test crates/patina-db/tests/items_screens.rs::client_code_sends_a_request_its_handler_reads; test e2e/manifold/tests/client_team.rs::client_code_s_request_reaches_the_server_s_handler -->
- A request's sender with no written type is a `Player`. A string a request carries is
  at most 256 bytes. A screen sends an int or a case as `U16`/`U32` and a float as `F32`;
  an int may also come as an `F32` that is a whole number, as the engine sends a number
  written in a screen's document and a script's number a screen shows (one with a fraction,
  an infinity or NaN is no int) [A2, 2026-11-30].
  A request whose values do not decode is dropped and marked handled [decided under the
  owner's delegation, 2026-11-15]. The mod's own code says so in its script log, a
  warning at the handler, not a reported problem (items-screens-1, below). A request
  whose `string` isn't valid UTF-8 is refused before the handler runs, with a warning the
  mod's own code writes [built 2026-11-19, N08]. <!-- proof: test crates/patina-db/tests/auction_sema.rs::requests; test crates/patina-db/tests/request_values.rs::a_screen_sends_an_int_as_a_whole_f32; test crates/patina-db/tests/auction_backend.rs::a_request_is_declared_and_its_values_decoded_in_either_form; test crates/patina-db/tests/items_screens.rs::a_request_whose_values_are_not_its_handlers_is_dropped_in_words; test crates/patina-db/tests/request_strings.rs::a_request_with_a_string_that_is_not_utf8_is_refused_in_words; test e2e/manifold/tests/request_strings.rs::a_request_string_that_is_not_utf8_is_refused_with_words; test crates/patina-db/tests/proofs_a_client.rs::a_request_string_is_at_most_256_bytes; test e2e/manifold/tests/proofs_e_screens.rs::a_request_that_does_not_decode_is_dropped_and_marked_handled -->
- `player.online` says whether the player is connected. A player kept in a var or a map
  row is kept by id and found when their body is needed
  [decided under the owner's delegation, 2026-11-15]. <!-- proof: test crates/patina-db/tests/quests_data.rs::maps_keyed_by_strings_and_players_build; ladder examples/scripts/11-questbook/progress.pta; test e2e/manifold/tests/auction.rs::an_offline_seller_is_paid_when_they_come_back; test e2e/manifold/tests/proofs_a_failed_runs.rs::player_online_answers_at_run_time -->
- Messages use one verb, `tell`, called on anything that has players: a player, a team, the
  world or a zone. `as:` picks the style: `.chat` (the default), `.title`, `.subtitle`,
  `.hint`, or one the experience adds. The engine delivers the message only to the players
  it is for, and the experience's HUD decides what each style looks like. Each player reads
  the message in their own language: variables are translated too, and numbers are
  formatted for the reader. A message is sent as whole text, so `{@game:grapple}` inside
  it shows each reader's own binding. Messages leave when the run succeeds; a failed run
  sends none [M7]. (Built since screens-text-1: a message is the engine's, a key and its
  arguments, formatted on each reader's machine. A time of day reads `HH:MM` for everyone
  and a quantity as its number and unit; a bool never goes in text, P0328: the owner's
  decisions of 2026-12-04, built at text-areas.) `Style` stays the prelude's closed enum
  (chat, title, subtitle, hint) for 1.0: an experience adds no style of its own [decided
  by the owner, 2026-12-05 (A10)]. <!-- proof: test crates/patina-db/tests/text_per_reader.rs::text_is_its_message_and_the_build_writes_its_catalog; test crates/patina-db/tests/text_per_reader.rs::an_action_in_text_is_the_readers_binding; test crates/patina-db/tests/text_per_reader.rs::a_quantity_reads_as_its_number_then_its_unit; test crates/patina-db/tests/text_per_reader.rs::a_time_of_day_in_text_is_the_same_for_every_reader; test crates/patina-db/tests/text_per_reader.rs::a_bool_never_goes_into_text; test e2e/manifold/tests/text_forms.rs::a_quantity_and_a_time_of_day_read_for_each_reader; test e2e/manifold/tests/screens_text.rs::a_tell_reaches_the_player_as_the_mods_message; error P0328; test crates/patina-db/tests/tell_everyone.rs::a_team_the_world_and_a_player_are_told; test crates/patina-db/tests/tell_everyone.rs::each_tell_is_its_recipients; test crates/patina-db/tests/tell_everyone.rs::as_takes_a_style_and_for_a_time; test crates/patina-db/tests/tell_everyone.rs::a_zone_tells_the_players_in_it_in_a_style; ladder conformance/M7/hill.pta; test e2e/manifold/tests/gaps_engine.rs::a_team_and_a_player_are_told_in_a_style; test e2e/manifold/tests/proofs_a_failed_runs.rs::a_failed_run_raises_spawns_and_tells_nothing -->

How items-screens-1 built screens, requests and client code's looks [built 2026-11-20;
each call below PROVISIONAL, owner to confirm, with its alternative]:
- **Screens from scripts** [C5]: `player.open_screen(@s, on:)`, `close_screen(@s)` and
  `has_screen_open(@s)`; `team.open_screen` and `world.open_screen`; `me.open_screen` and
  `me.close_screen` in client code open and close on this machine at once. The screen is
  written out (P0870), so what it is about is known at the call: a screen about an entity
  is opened `on:` one (P0866), and one about anything else takes no `on:` (P0867); a
  screen about a team opens only on the team (P0868), never from client code; a screen
  about a block isn't opened from scripts (P0869). A dependency's screen needs no `pub`.
  `close_screen` gives nothing back. The alternatives: a screen chosen at run time and
  checked by the engine; `pub` on screens; `close_screen` saying whether one was open. <!-- proof: test crates/patina-db/tests/items_screens.rs::a_screen_opened_is_written_out_and_takes_what_it_is_about; test crates/patina-db/tests/items_screens.rs::a_player_is_shown_a_screen_about_an_entity_and_about_them; test crates/patina-db/tests/items_screens.rs::client_code_asks_whether_this_machine_has_a_screen_open; test e2e/manifold/tests/base_questbook.rs::the_questbook_screen_opens_and_its_claim_gives_the_reward; error P0866; error P0867; error P0868; error P0869; error P0870; test e2e/manifold/tests/proofs_e_screens.rs::the_worlds_screen_opens_for_everyone_and_its_close_is_heard_on_the_world; test e2e/manifold/tests/proofs_e_teams.rs::a_teams_screen_opens_for_its_members_and_its_close_is_heard_on_the_team; test crates/patina-db/tests/proofs_f_rules.rs::a_teams_screen_is_refused_from_client_code -->
- **A screen about a block** (a chest's own block component) is the block's: the engine
  opens it when a player uses the block, and a script will open it `on:` the block, as
  one about an entity `on:` the entity (built since screens-text-1, below; P0869
  elsewhere): the engine takes a block cell as a screen's subject (engine `cf51a64ea5`:
  `manifold-wasm-abi/wit/ui/screens.wit` `screen-subject.block`, passed on by
  `manifold-server-state/src/script_host/screens_port.rs:42`) [decided 2026-11-20 from
  the code, writing criterion 7's notes, closing the still-open item; the alternative:
  only the engine opens a block's screen, on use]. <!-- proof: test e2e/manifold/tests/screens_text.rs::a_blocks_use_opens_its_screen_for_the_player; test crates/patina-db/tests/screens_text.rs::a_blocks_screen_opens_on_block_from_its_own_code; test crates/patina-db/tests/screens_text.rs::a_blocks_screen_opened_anywhere_else_is_p0869; error P0869 -->
- **`on screen_closed(player:, screen:)`** is heard on what the screen is about: an entity's
  or a team's screen by its lasting id, a world's screen on the world's carrier (by the
  mod's own knowledge of its screens), a realm's on the realm's carrier (the engine names
  it as the close's subject, `realm_screen_closed`; a build for an engine that doesn't is
  refused in words; the owner's decision, 2026-12-05), anything else (a screen about the
  player or the experience) on the player's body. The alternative: every close heard on
  the player's body. <!-- proof: test crates/patina-db/tests/items_screens.rs::a_screen_closing_is_heard_on_the_players_body; test e2e/manifold/tests/items_screens.rs::a_press_opens_a_screen_about_the_player_the_next_closes_it_and_it_is_heard; test e2e/manifold/tests/proofs_e_screens.rs::a_request_is_rate_limited_and_reaches_only_a_near_entity_or_one_with_a_screen_open; test e2e/manifold/tests/proofs_e_screens.rs::the_worlds_screen_opens_for_everyone_and_its_close_is_heard_on_the_world; test e2e/manifold/tests/proofs_e_teams.rs::a_teams_screen_opens_for_its_members_and_its_close_is_heard_on_the_team; test e2e/manifold/tests/proofs_e_screens.rs::a_realms_screen_close_is_heard_on_the_realms_carrier; test crates/patina-db/tests/client_time_screens.rs::a_realms_screen_close_needs_an_engine_that_names_the_realms_carrier -->
- **`requests.send(Component.request, values…, on:)`** from client code [A7, P6]: the
  request is the mod's own component's (P0863) and handler's (P0864), named written out
  (P0862); its values go by their names, and `on:` is the entity it is about, this
  component's own when left out. A record of a kind of data isn't sent from client code
  yet (P0865). The alternative: the request named by a string. <!-- proof: test crates/patina-db/tests/items_screens.rs::client_code_sends_a_request_its_handler_reads; test crates/patina-db/tests/items_screens.rs::a_request_sent_is_named_written_out_and_is_the_mods_own; test e2e/manifold/tests/client_team.rs::client_code_s_request_reaches_the_server_s_handler; error P0862; error P0863; error P0864; test crates/patina-db/tests/error_codes.rs::p0865_client_code_sends_a_record; error P0865; test crates/patina-db/tests/items_screens.rs::a_request_sent_on_another_entity_is_about_it -->
- **A dropped request** is said in the mod's script log, one warning text at its handler,
  not a reported problem. The alternative: a `report`ed problem. <!-- proof: test crates/patina-db/tests/items_screens.rs::a_request_whose_values_are_not_its_handlers_is_dropped_in_words -->
- **A server `on release`'s `held`** comes through the press's relay, a tick after the
  release. The alternative: wait for the engine to deliver a release directly. <!-- proof: test crates/patina-db/tests/items_screens.rs::a_server_release_is_given_how_long_it_was_held; test e2e/manifold/tests/items_screens.rs::a_server_release_is_given_how_long_and_a_trace_finds_the_floor -->
- **`world.trace(from:, to:, hits: = .anything)`** gives the nearest `Hit?` on the segment
  [P5]; in predicted code it goes inside `server { }`. <!-- proof: test crates/patina-db/tests/items_screens.rs::a_world_trace_asks_along_the_segment_and_reads_the_nearest_hit; test crates/patina-db/tests/items_screens.rs::a_world_trace_that_hits_nothing_is_none; test crates/patina-db/tests/items_screens.rs::a_world_trace_computes_only_and_waits_for_server_code_in_predicted_code -->
- **Client code's looks** [P6]: a `Colour` is a named colour (`brass`, the rope's and the
  default, `white`, `black`, `grey`, `red`, `orange`, `yellow`, `green`, `cyan`, `blue`,
  `purple`, `pink`) or `.rgb(r, g, b, alpha: = 1.0)`, fixed sRGB, not the player's theme.
  Every shape takes `colour:`, `width:` (screen pixels, 2 when none, held to 0.5 to 64)
  and `on_top:`. `draw.text(words, at:, colour: = .white, size: = .body, on_top:)` draws one
  centred line; words past 256 bytes, and a frame's labels past 128, are left out. The
  alternatives: the theme's colours; widths in metres. <!-- proof: test crates/patina-db/tests/items_screens.rs::client_code_draws_in_a_colour_a_width_and_on_top_and_draws_words; test crates/patina-db/tests/items_screens.rs::words_past_their_most_are_left_out; test e2e/manifold/tests/items_screens.rs::client_code_draws_in_a_colour_a_width_and_words; test crates/patina-db/tests/proofs_a_client.rs::a_shapes_width_is_held_to_half_a_pixel_and_64; test crates/patina-db/tests/proofs_a_client.rs::a_frames_labels_past_128_are_left_out -->
- **Sounds, particles and shake in client code**: `entity.play_cue` plays on this machine
  only (volume and pitch 1), though in a plain function client code calls it is still the
  server's sound; `entity.play_particles(@fx, at:, facing:, scale:)` names a particle
  file's key; `camera.shake(strength:, for:, rate:, at:, within:)` is 15 Hz and 16 m when
  none, scaled by the player's own setting. Each is P0860 in server code. The
  alternative: client sounds by a call of their own. <!-- proof: test crates/patina-db/tests/items_screens.rs::client_code_plays_a_sound_and_particles_here_and_shakes_the_camera; test crates/patina-db/tests/items_screens.rs::shaking_playing_and_drawing_words_are_client_codes; error P0860; test crates/patina-db/tests/proofs_a_client.rs::a_cue_in_a_function_shared_with_the_server_is_the_servers_sound -->
- **A cue client code keeps** [P6; decided by the owner, 2026-11-21; built by
  tags-and-cues]: in a client component, `play_cue` (and `play_particles`) gives the
  `Cue` it played, kept in a client component's var (`var hum: Cue? = none`) and stopped
  with `hum.stop()` or `hum?.stop()`. Elsewhere a cue can't be kept: a server component's
  var is P0407, keeping server code's `play_cue` P0303, and `stop` there P0860. `Cue` is
  a new kind of host value, a handle the host gave this machine (an int; 0, a refused
  cue, is `none`). "A client-side var" is a client component's var: no `client var`
  keyword [the representation, `play_particles` and the var's place decided under the
  owner's delegation, 2026-11-21; the alternative, a `client var` in a server component,
  would put a machine's own value in the server's component]. <!-- proof: test crates/patina-db/tests/tags_and_cues.rs::client_code_keeps_the_cue_it_played_and_stops_it; test crates/patina-db/tests/tags_and_cues.rs::particles_give_a_cue_too_and_an_optional_cue_stops_through_question_dot; test crates/patina-db/tests/tags_and_cues.rs::a_cue_is_kept_and_stopped_only_in_client_code; test e2e/manifold/tests/tags_and_cues.rs::a_press_tags_the_body_the_server_reads_it_and_a_kept_cue_stops; error P0407; error P0303 -->
- **Built since (items-1):** item behaviour (O6); `item.id` (`ItemId`) since item-id
  and base `Cooldown`'s `per: .item`, the item's own time, since cooldown-per-item (both
  2026-12-04, in Items below). HUD values, Local actions
  and `entity.input` are built (client-team, below), and `requests.send` runs end to end. <!-- proof: test e2e/manifold/tests/items_behaviour.rs::a_wands_cast_is_predicted_and_its_cooldown_is_the_items; test crates/patina-db/tests/items_behaviour.rs::an_items_id_crosses_to_another_mods_function_as_its_value; test e2e/manifold/tests/base_cooldown_item.rs::an_items_own_time_follows_it_runs_down_anywhere_and_survives_a_merge; test e2e/manifold/tests/client_team.rs::a_hud_shows_a_var_client_code_keeps_on_this_machine; test e2e/manifold/tests/client_team.rs::client_code_hears_a_local_key_pressed_and_held_on_its_machine; test e2e/manifold/tests/client_team.rs::server_code_reads_the_key_a_body_s_player_holds; test e2e/manifold/tests/client_team.rs::client_code_s_request_reaches_the_server_s_handler -->

How screens-text-1 built block screens, text for each reader and countdowns in text
[built 2026-11-21; each call below decided under the owner's delegation, with its
alternative; the engine asks E1-E7 in the screens-text-1 engine asks]:
- **A block's screen opens `on: block` from its own code** (`player.open_screen(@k, on:
  block)`, P0869 anywhere else). The alternative: `on: pos` from any code, which needs a
  space and a way to name a cell's component outside its run. <!-- proof: test crates/patina-db/tests/screens_text.rs::a_blocks_screen_opens_on_block_from_its_own_code; test crates/patina-db/tests/screens_text.rs::a_blocks_screen_opened_anywhere_else_is_p0869; test e2e/manifold/tests/screens_text.rs::a_block_screen_opens_in_the_run_that_writes_its_record; error P0869 -->
- **Its document's `with:` names a component the mod's blocks need, by the engine's key**
  (`game:jar--public`; P0601 otherwise), and `subject/<key>.<var>` is checked against its
  vars (P0602, P0603). The alternative: a Patina-side name the build translates, which
  makes the document differ from what the engine reads. <!-- proof: test crates/patina-db/tests/screens_text.rs::a_blocks_screen_shows_a_component_its_blocks_need; test e2e/manifold/tests/screens_text.rs::a_block_screen_draws_its_record; error P0601; error P0602; error P0603 -->
- **A block's screen binds its `sync` component; `sync(viewers)` waits for blocks and
  entities together** (P0406). The alternative: `sync(viewers)` for blocks alone now.
  Built for both together 2026-12-04 (gaps/engine-backed): a block's cell keeps a
  component whose vars are all `sync(viewers)` as a record for the cell's viewers
  (`audience: Viewers`); `sync(owner)` and `sync(Party)` aren't kept on a cell (P0456). <!-- proof: test e2e/manifold/tests/screens_text.rs::a_block_screen_draws_its_record; test crates/patina-db/tests/owner_vars.rs::an_owner_s_var_is_read_and_the_rest_is_still_refused; test crates/patina-db/tests/sync_audiences.rs::a_block_keeps_a_viewers_record_for_its_viewers; error P0406; error P0456 -->
- **`on screen_closed` on a block is a block event**, built on the engine's E3 (a block
  screen's close is queued to the cell, whole space, by the engine's block events) [decided
  under the owner's delegation, 2026-12-04]: it runs on the cell's type at the close, not
  the one that opened it (a cell changed since hears it as what it is now); it runs as
  the mod (`By::Nobody`), since a close may be the server's or the player leaving, and
  the player is a value; a build for an engine without `block_screen_closed` refuses it
  naming the feature. The alternative: the glue routing the broadcast `ScreenClosed` by
  cell, which needs the space the broadcast truncates. <!-- proof: test e2e/manifold/tests/screens_text.rs::a_block_hears_its_screen_close; test crates/patina-db/tests/screens_text.rs::a_block_hears_its_screen_close; test crates/patina-db/tests/proofs_a_text.rs::a_blocks_screen_close_needs_an_engine_that_tells_it; test e2e/manifold/tests/proofs_r7_3_blocks.rs::a_block_screens_close_runs_on_the_cells_type_at_the_close_as_the_mod -->
- **A `text` value is the engine's `LocalizedText`**, a key and its arguments, at run
  time. The alternative: a string translated where it leaves (a `tell`), which loses
  the words kept in a var, an event or a screen. <!-- proof: test crates/patina-db/tests/text_per_reader.rs::text_is_its_message_and_the_build_writes_its_catalog; test e2e/manifold/tests/screens_text.rs::a_tell_reaches_the_player_as_the_mods_message; test crates/patina-db/tests/lang_core_1.rs::optional_vars_of_any_type_are_saved_and_read_back -->
- **A literal's key is a hash of its words** (`<mod>.text.t<8 hex>`), and the build writes
  the mod's catalog (`locales/en/patina-text.ftl`). The alternative: keys by file and
  line, which change at every edit and lose their translations. <!-- proof: test crates/patina-db/tests/text_per_reader.rs::text_is_its_message_and_the_build_writes_its_catalog; test crates/patina-db/tests/data_text_keys.rs::a_mods_data_words_are_its_catalogs_keyed_by_their_words -->
- **Its variables are named for what they show** (`$petals`, `$winner_name`). The
  alternative: positional `$0`, which tells a translator nothing. <!-- proof: test crates/patina-db/tests/text_per_reader.rs::text_is_its_message_and_the_build_writes_its_catalog; test crates/patina-db/tests/text_per_reader.rs::an_action_in_text_is_the_readers_binding -->
- **A float and a `time` go in text**, a `time` as a span for the reader (the countdown
  in text, fixed when sent); a bool stays P0328, and text put into a `string` is P0328
  too. A distance, a speed or a rate goes in as its number for the reader and the unit
  the mod wrote (the owner's decision 8 of 2026-12-04, which replaced their P0328 here).
  The alternative: every quantity as a number of its unit, "3.5" with no unit. <!-- proof: test crates/patina-db/tests/text_per_reader.rs::floats_and_times_are_written_for_the_reader; test crates/patina-db/tests/text_per_reader.rs::a_bool_never_goes_into_text; error P0328; test crates/patina-db/tests/text_per_reader.rs::a_quantity_reads_as_its_number_then_its_unit -->
- **A text setting and a data file's text (a quest's title) are keyed by their words**
  on an engine that takes the data files' and components' words (`data_words`,
  `component_words`; data-text-keys), and shown as written, as the engine's `plain`, on
  one that doesn't. This entry first showed them as written everywhere, with keying the
  follow-up, which is built [updated 2026-12-04]. <!-- proof: test crates/patina-db/tests/data_text_keys.rs::with_data_words_a_text_field_is_the_engines_message; test crates/patina-db/tests/data_text_keys.rs::with_component_words_a_text_setting_is_the_engines_message -->
- **A text printed shows its key and arguments** (E5). The alternative: the module
  carrying its texts' words to render them, which costs every mod that prints. Built
  2026-12-05 (r5/text-screens) on the engine's `diagnostics.log-text`, which writes the
  message language-neutral (`game.text.t1a2b3c4d {n: 3}`); on an engine without it, the
  key alone. <!-- proof: test crates/patina-db/tests/proofs_a_text.rs::a_printed_text_writes_its_key; test crates/patina-db/tests/text_screens.rs::a_printed_text_shows_its_key_and_arguments; test e2e/manifold/tests/text_screens.rs::a_printed_text_shows_its_key_and_a_synced_map_sends_the_entry_that_changed -->
- **A text var's kind is the engine's `List(U8)` with the role `Text`**, so a screen shows
  it translated; its part's persist version rises. The alternative: keep `String` and
  convert old saves by guessing their form. <!-- proof: test crates/patina-db/tests/lang_core_1.rs::optional_vars_of_any_type_are_saved_and_read_back; test crates/patina-db/tests/data_text_keys.rs::with_component_words_a_text_setting_is_the_engines_message; test crates/patina-db/tests/proofs_a_text.rs::a_text_var_is_declared_as_bytes_with_the_role_text; test crates/patina-db/tests/proofs_a_versions.rs::a_string_var_made_text_raises_its_parts_version -->
- **An enum case's name is translated**, a message of the catalog. The alternative: shown
  as written. Built with screens-text-1 and proved 2026-12-05: in text, `{phase}` is a
  `Text` argument whose message is the case as players read it ("Warm up"), keyed by
  those words, and `phase.name` as text is that message; in a `string` it stays words. <!-- proof: test crates/patina-db/tests/text_screens.rs::an_enum_cases_name_in_text_is_a_message_of_the_catalog; test crates/patina-db/tests/proofs_b_enum_names.rs::an_enum_values_name_is_its_case_as_players_read_it -->
- **A countdown's data is a `Moment` var, and its look is the screen's** (a live one asked,
  E4); in text it is a span fixed when sent. The alternative: a `Countdown` type, which
  duplicates `Moment` and still needs the client to redraw. <!-- proof: test crates/patina-manifold/tests/src/screens_test.rs::a_countdown_counts_down_to_a_moment; test e2e/manifold/tests/screens_text.rs::a_screen_counts_down_on_the_players_clock; test crates/patina-db/tests/text_per_reader.rs::floats_and_times_are_written_for_the_reader; error P0605 -->
- Built since: a live countdown on a screen (E4); data text keyed; a time of day in text,
  `HH:MM` for every reader (the owner's decision 8, 2026-12-04). Built 2026-12-04
  (lang/block-items, on the engine's E2 and E3): a block's screen opened in the run that
  first writes its record; a block's screen's close. <!-- proof: test crates/patina-db/tests/text_per_reader.rs::a_time_of_day_in_text_is_the_same_for_every_reader; test e2e/manifold/tests/screens_text.rs::a_screen_counts_down_on_the_players_clock; test crates/patina-db/tests/data_text_keys.rs::with_data_words_a_text_field_is_the_engines_message; test crates/patina-db/tests/data_text_keys.rs::a_mods_data_words_are_its_catalogs_keyed_by_their_words; test e2e/manifold/tests/screens_text.rs::a_block_screen_opens_in_the_run_that_writes_its_record; test e2e/manifold/tests/screens_text.rs::a_block_hears_its_screen_close -->

How client-team built input and HUD values [built 2026-11-21 on the engine's
items-screens-1 E1 to E4; each call below decided within the rules while the owner was
away, owner to confirm, with its alternative]:
- **A HUD value is a client component's var** [P6, D7]: kept on the entity on each
  machine, so a HUD layer or a screen there binds it as it binds a synced var
  (`Bind("me/game:scope.zooms")`), and the screen check accepts it. No new word. The
  alternative: `hud var`, so only the vars marked so bind. <!-- proof: test e2e/manifold/tests/client_team.rs::a_hud_shows_a_var_client_code_keeps_on_this_machine; test e2e/manifold/tests/client_team.rs::client_code_hears_a_local_key_pressed_and_held_on_its_machine -->
- **Client code hears this machine's presses** [P1, P6]: `on press(@a)` and
  `on release(@a)` in a client component, Local and Simulation actions alike, on the
  player's own body, once per input tick: a client tick's system of its own, reading the
  engine's action states. They are given nothing (P0517), are never predicted (P0516),
  and can't draw (they set a var `on frame` draws). The alternative: run them in the
  frame system, which would keep the last input tick it acted on in a var of its own. <!-- proof: test crates/patina-db/tests/client_team.rs::client_code_hears_this_machine_s_presses_and_reads_its_held_actions; test e2e/manifold/tests/client_team.rs::client_code_hears_a_local_key_pressed_and_held_on_its_machine; error P0516; error P0517; test crates/patina-db/tests/proofs_a_client.rs::client_code_hears_a_press_of_a_simulation_action; test crates/patina-db/tests/proofs_a_rules.rs::a_press_handler_and_a_device_change_cant_draw -->
- **`me.input.held(@a)` and `me.input.value(@a)`** in client code read this machine's
  own action states; another player's or entity's input reads nothing held. The
  alternative: refuse `input` in client code on anything but `me`. <!-- proof: test crates/patina-db/tests/client_team.rs::client_code_hears_this_machine_s_presses_and_reads_its_held_actions; test crates/patina-db/tests/proofs_a_client.rs::another_entitys_input_reads_nothing_held_in_client_code -->
- **`entity.input.held(@a)` and `entity.input.value(@a)`** in server and predicted code
  read what the server played for the body this tick (the presser's own body in
  predicted code). `player.input` is their body's. `value` is a `Vec3`, each axis -1 to
  1 of a metre. A Local action outside client code is P0514, and a button's value
  P0515. The alternatives: a value of plain numbers; a button's value as the engine
  gives it, 1 when held. <!-- proof: test crates/patina-db/tests/client_team.rs::server_code_reads_what_a_body_s_player_holds; test e2e/manifold/tests/client_team.rs::server_code_reads_the_key_a_body_s_player_holds; test crates/patina-db/tests/client_team.rs::a_local_action_is_client_code_s_alone; error P0514; error P0515; test e2e/manifold/tests/proofs_r7_3_predicted.rs::predicted_code_reads_the_pressers_own_body_input -->

How tier 1 bound input contexts [built 2026-11-24 on the engine's `0d694b25df`; the
owner decided that contexts stay data and code only switches them; each call below
decided within the rules, owner to confirm, with its alternative]:
- **A context is an `InputContext` asset**, `@game:placing`, checked at the build
  against the `id`s of the mod's and its dependencies' `data/declarations/contexts.ron`
  as an action's key is against `actions.ron` (P0601). The alternative: a plain
  string, checked only by the engine when it is pushed. <!-- proof: test crates/patina-db/tests/reach_input.rs::a_press_switches_the_context_by_its_key; test crates/patina-db/tests/reach_input.rs::a_context_the_data_does_not_declare_is_refused; error P0601; test crates/patina/tests/proofs_a_contexts.rs::a_context_a_dependency_declares_is_known -->
- **`me.input.enter(@c)`, `leave(@c)` and `in(@c)`** on `Input`, client code only
  (P0860 in server code). `in` is a member name like any other: the parser reads a
  word after `.` as a name, as `Ease.in` already is. They act on this machine's input
  whichever entity's `input` they are called on. The alternatives: `active` for `in`;
  refusing them on anything but `me`. <!-- proof: test crates/patina-db/tests/reach_input.rs::a_press_switches_the_context_by_its_key; test crates/patina-db/tests/reach_input.rs::server_code_switches_no_context; error P0860; test crates/patina-db/tests/reach_input.rs::another_entitys_input_switches_this_machines_context -->
- **A refused `enter` is reported and ends the handler**: the engine's reason, our
  words for it and the context's key are a problem in this machine's script log with
  the line (`diagnostics.report`, as a client fault is), and the handler or frame
  returns there, as at a fault. No client call had a `fails` type, a shake's refusal
  is silent, and a screen's would fail the whole run; this is the one client fault
  path, so a switch that didn't happen says why. The alternative: a `fails` type the
  code handles. <!-- proof: test crates/patina-db/tests/reach_input.rs::a_refused_push_says_why_and_ends_the_handler -->
- **`me.rumble(low:, high:, for:)`** is bound though no host plays one yet: the strengths
  held to 0..1 and the time to a `u16` of milliseconds, the answer not read. The
  alternative: leave it unbound until a host rumbles. <!-- proof: test crates/patina-db/tests/reach_input.rs::a_rumble_is_held_to_what_the_engine_takes; test crates/patina-db/tests/reach_input.rs::server_code_does_not_rumble -->

How tier 1 bound the camera's controls [built 2026-11-24 on the engine's `0d694b25df`;
each call below decided within the rules, owner to confirm, with its alternative]:
- **`camera.mode`** is a `CameraMode` of all five of the engine's view modes, the
  third-person ones included. **`camera.set_mode(m)`** takes the same type; a
  third-person mode, which the engine can't be asked for, is refused by the compiled
  code with words of ours, as an engine refusal is reported. The alternative: two
  enums, one of the modes code can ask for. <!-- proof: test crates/patina-db/tests/reach_camera.rs::the_mode_is_read_as_the_engine_writes_it; test crates/patina-db/tests/reach_camera.rs::each_call_reaches_the_engine_as_exact_values -->
- **`camera.move_to(place, yaw:, pitch:, fov: angle? = none, over: time = 0s)`**:
  `yaw` and `pitch` were required, since the camera's own can't be worked out exactly
  from `camera.forward` without trigonometry the language lacks. **Now `yaw: angle? =
  none, pitch: angle? = none`**, the alternative named here: one left out keeps the
  camera's own, which the compiled client code works out from the frame's forward with
  an `atan2` of its own (to the last bits of an `f64`; client code only, nothing in the
  tick). This one is the glue's, not the language's `atan2` (P7), which came later. Chosen over a
  `look_at:` form, which the decided syntax doesn't name and which can be written with
  angles; looking straight up or down the yaw kept is 0. Circuit's gap ("`move_to` needs
  both") [decided under the owner's delegation, 2026-12-04]. Angles pass through
  as the engine's (yaw 0 looks north, -z, positive turns left; pitch positive up); `fov`
  is held to 10..150 degrees and `over` to 10 s. The alternatives: a compass yaw
  (clockwise from north); optional angles once the language has `atan2`. <!-- proof: test crates/patina-db/tests/reach_camera.rs::each_call_reaches_the_engine_as_exact_values; test crates/patina-db/tests/reach_camera.rs::an_angle_left_out_keeps_the_cameras_own; test crates/patina-db/tests/reach_camera.rs::yaw_ninety_looks_west -->
- **`camera.set_fly_speed(speed)`**, a call: the prelude has no host member code
  assigns to. The alternative: `camera.fly_speed = 20m/s`, which needs one. <!-- proof: test crates/patina-db/tests/reach_camera.rs::each_call_reaches_the_engine_as_exact_values; test crates/patina-db/tests/reach_camera.rs::a_refused_mode_or_speed_says_why -->
- **A refusal** is reported and ends the handler, as a refused `enter` is. <!-- proof: test crates/patina-db/tests/reach_camera.rs::a_refused_call_says_why_and_ends_the_frame; test crates/patina-db/tests/reach_camera.rs::a_refused_mode_or_speed_says_why -->

How tier 1 bound a ray from client code [built 2026-11-25 on the engine's `59eb7a6b93`;
each call below decided within the rules, owner to confirm, with its alternative]:
- **`camera.trace(toward:, within:, hits: Hits = .anything) -> Hit?`** gives a server
  trace's `Hit`, so an author learns one ray: its `point` (worked out from the engine's
  distance along the direction made one long), its `distance`, and its `entity`. The
  engine's block and face are not given: a server `Hit` carries neither, and
  `pointer.block`/`pointer.face` are the pointer's. The alternatives: a client hit type
  of its own with the block and its face; or `Hit.block` and `Hit.face` on both sides,
  which needs the server's trace read wider too. <!-- proof: test crates/patina-db/tests/reach_ray.rs::a_frame_casts_from_the_eye_and_along_the_pointer; test crates/patina-db/tests/reach_ray.rs::each_call_holds_its_distance_and_reads_its_hit -->
- **`hits:` as on the server, but a block always stops a client ray**: the engine tests
  blocks on every ray, so `.entities` gives `none` when a block is nearer than any
  entity, and `.blocks` leaves entities out of the engine's test. The alternative:
  refuse `.entities` in client code. <!-- proof: test crates/patina-db/tests/reach_ray.rs::each_call_holds_its_distance_and_reads_its_hit -->
- **`pointer.entity(within:) -> Entity?`**, the one question a component's client code
  asks of the pointer ("is it on me"), over the same engine call. The alternative:
  `pointer.trace(within:, hits:) -> Hit?`, of which code reads `entity`. <!-- proof: test crates/patina-db/tests/reach_ray.rs::a_frame_casts_from_the_eye_and_along_the_pointer; test crates/patina-db/tests/reach_ray.rs::each_call_holds_its_distance_and_reads_its_hit -->
- **A hit's entity is this machine's handle twice**, as every entity value of client
  code is (`entity == me` compares them), so `hit.entity == entity` and the hit is
  usable wherever client code takes an `Entity`; the engine's durable id is not read.
  The alternative: the durable id as the value's second half, which would equal no
  other client entity. <!-- proof: test crates/patina-db/tests/reach_ray.rs::a_frame_casts_from_the_eye_and_along_the_pointer; test crates/patina-db/tests/reach_ray.rs::each_call_holds_its_distance_and_reads_its_hit -->
- **No skip of the local player's own body**: the engine never tests it (only remote
  players' boxes and the entities it animates from the server's state), so nothing of
  ours is needed; recorded in limits.md. The alternative: compare each entity hit with
  `me` and cast again past it, should the engine ever test the local body. <!-- proof: no-code nothing of Patina's is built for it: the engine never tests the local body, recorded in limits.md -->

How tier 1 bound moving a player [built 2026-11-25 on the engine's `59eb7a6b93`; each
call below decided within the rules, owner to confirm, with its alternative]:
- **`to` is the feet**, where `player.position` reads them, and the place given back
  is the feet too. The engine takes the eye and its offset is the body's (a model's
  eyes socket, a crouch), read by no host member, so the compiled code measures it: a
  first move to `to` plus a standing eye (1.62 m), the feet read back, and a second
  move with the measured offset when that wasn't it. Exact, at the cost of a second
  move for a body whose eye isn't 1.62 m straight up. The alternatives: `to` as the
  eye, as the engine has it (`eye:`); or one move with a fixed 1.62 m, off by the
  body's difference; or an engine member that gives the offset. <!-- proof: test crates/patina-db/tests/reach_body.rs::feet_become_the_eye_in_one_move; test crates/patina-db/tests/reach_body.rs::another_eye_is_measured_and_the_feet_stand_where_asked -->
- **Without `yaw:` and `pitch:` the player keeps looking the way they were**: the
  body's row (`read-entities`), read before the move. The alternative: north and
  level, which turns every player moved without a look. <!-- proof: test crates/patina-db/tests/reach_body.rs::feet_become_the_eye_in_one_move; test crates/patina-db/tests/reach_body.rs::a_look_given_is_passed_as_radians -->
- **`enum TeleportError { away, no_body, unloaded, no_room }`**: `away` as a player
  who is away is said elsewhere (`player.online`), `unloaded` as `EditError` says it.
  `invalid` and `not-permitted` fail the run in the engine's words. The alternatives:
  the engine's names (`unknown_peer`, `not_loaded`); or `not_permitted` as a case. <!-- proof: test crates/patina-db/tests/reach_body.rs::each_refusal_is_a_case_or_a_failed_run -->
- **The move happens at the call and stays**: the engine's effect is `kept`, so a
  later failure in the run doesn't undo it (limits.md says to move a player last).
  The alternative: queue the move to the run's success, which could give back no
  place and no `TeleportError`. <!-- proof: test crates/patina-db/tests/reach_body.rs::feet_become_the_eye_in_one_move; test e2e/manifold/tests/proofs_f_runs.rs::a_move_stays_when_the_run_fails_after_it -->
- **`needs "entity.teleport"`**: the node that moves any connected player, held at the
  build (P0445). The alternative: accept `entity.teleport.self` too and leave the
  refusal to the engine. <!-- proof: test crates/patina-db/tests/reach_body.rs::a_move_needs_entity_teleport_in_the_mods_uses; error P0445 -->

How tier 1 bound what the player would use [built 2026-11-25 on the engine's
`edb445040a`; each call below decided within the rules, owner to confirm, with its
alternative]:
- **`me.would_use: Use?`**, a prelude struct `Use { prompt, action, needs_hold, hold }`,
  so `if let use = me.would_use` reads it whole. The name `Use` agrees with an entity's
  `on use`, which is the use the server then decides. The alternative: a host type with
  members, as `Hit` is, which a struct's plain fields don't need. <!-- proof: test crates/patina-db/tests/reach_input.rs::what_the_player_would_use_is_read_as_the_engine_gives_it -->
- **`use.prompt` is a `string`**, the engine's words as the game's data wrote them: the
  engine says only "a catalog key or text", so the compiled code can't tell which, and a
  `text` would claim a translation it can't give. A HUD var of `string` holds it as is.
  The alternative: `text`, as the engine's `plain` words, showing a catalog key
  untranslated; or a catalog key looked up, when the engine says it is one. <!-- proof: test crates/patina-db/tests/reach_input.rs::what_the_player_would_use_is_read_as_the_engine_gives_it -->
- **`use.action` is an `Action`**, the engine's key as an asset value is (`use.action ==
  @game:use`). The alternative: a `string`, which compares with no action literal. <!-- proof: test crates/patina-db/tests/reach_input.rs::what_the_player_would_use_is_read_as_the_engine_gives_it -->
- **`use.needs_hold: bool`**, not a `time`: the engine gives the hold in ticks, and
  client code can't read the tick rate (`world-time.tick-rate` is server code's). The
  alternative: `hold_time: time` once the client is given the tick rate. <!-- proof: test crates/patina-db/tests/reach_input.rs::what_the_player_would_use_is_read_as_the_engine_gives_it -->
- **The volume's index isn't read**: nothing in the language names an entity's usable
  volumes. The alternative: `use.volume: int`. <!-- proof: test crates/patina-db/tests/proofs_a_rules.rs::a_uses_volume_is_no_member -->

How tier 1 bound the player's device [built 2026-11-25 on the engine's `edb445040a`; each
call below decided within the rules, owner to confirm, with its alternative]:
- **`me.device: Device` and `me.gamepad: Gamepad?`**, the view's `prompt_device` and
  `family`, the pad's families named plainly (`switch_pro`, `joycon_pair`, `joycon`,
  `other` for the engine's `NintendoPro`, `NintendoJoyConPair`, `NintendoJoyConSingle`
  and `Generic`). The alternative: the engine's names. <!-- proof: test crates/patina-db/tests/reach_input.rs::the_device_is_read_and_its_change_heard_once; test crates/patina-db/tests/proofs_a_client.rs::the_nintendo_pads_are_named_plainly -->
- **A number past the cases reads as the first `Device` and as `Gamepad.other`**: the
  view's fields are bytes, with no case list in the engine's description for the build
  to check against (as `camera.mode`'s `CameraModeWire` is checked: its read passes the
  number through, which that check makes safe), so the read holds them. The
  alternative: end the frame, as an absent view does, which would blank a HUD on a newer
  engine's new device. <!-- proof: test crates/patina-db/tests/reach_input.rs::the_device_is_read_and_its_change_heard_once -->
- **An absent view ends the run** at the first read, as `camera` and `pointer` do. <!-- proof: test crates/patina-db/tests/reach_input.rs::the_device_is_read_and_its_change_heard_once -->
- **`on device_changed(to: Device)`** is the compiler's own event, raised in the frame
  system from the view: the device is looked at once a frame and kept in a global of the
  module; a frame whose device differs from the last one seen runs every carrier's
  handler, before that frame's `on frame`. Not on the first frame seen, not while there
  is no view, not on a change of pad alone, and not across a reload (the global starts
  over). It can't draw, as a press handler can't. The alternatives: the engine's own
  input events (`input.take-events`, its device change), which are not on the script
  list; or no event, an author comparing `me.device` with a var of their own each frame. <!-- proof: test crates/patina-db/tests/reach_input.rs::the_device_is_read_and_its_change_heard_once; test crates/patina-db/tests/reach_input.rs::server_code_reads_no_use_and_no_device; error P0852; test crates/patina-db/tests/proofs_a_rules.rs::a_press_handler_and_a_device_change_cant_draw; test crates/patina-db/tests/reach_input.rs::a_device_change_is_not_heard_across_a_reload -->

- **A notice is client code's** (TIER-2 A3): `me.notify(text, level:)`, over the
  engine's `client-ui.notify-bytes` (a `text` is the engine's message already, so a
  notice is translated as a `tell` is). Server code keeps `tell(as: .hint)`; a notice is
  for what only the player's machine knows. The interface's other calls open UIs written
  as code, which Patina doesn't make, and are left out [decided under the owner's
  delegation, 2026-12-02]. <!-- proof: test e2e/manifold/tests/perms.rs::a_player_may_or_may_not_and_an_admin_may; test crates/patina-db/tests/proofs_a_rules.rs::server_code_is_refused_a_notice; test crates/patina-db/tests/reach_input.rs::a_notice_is_the_message_a_tell_of_its_text_is -->

- **Protected areas** (TIER-2 A7): `world.protect` and `unprotect` read the mod's
  whole set from the engine and set it again, since the engine replaces a mod's set
  whole; a protection is keyed by its area (the same shape and values replace, a
  different one adds), not by a handle the script keeps. Spheres and columns go to the
  engine as boxes (runs along `z`, merged up `y`). The engine gained `protections-of`,
  and the bytes pair `protections-of-bytes`/`set-protections-bytes` so a reason is a
  `text` [decided under the owner's delegation, 2026-12-02]. <!-- proof: test e2e/manifold/tests/protect.rs::an_area_is_protected_from_players_without_the_node_and_let_go; test crates/patina-db/tests/protect.rs::an_area_is_protected_by_a_node_the_mod_knows; test e2e/manifold/tests/proofs_f_world.rs::protections_are_keyed_by_their_area_and_a_column_reaches_the_engine_as_boxes -->
- **Protections outlive a restart** (TIER-2 A7): the engine saves them with the world
  and restores them when it loads; `world.protect(…, until_restart: true)` keeps one only
  while the server runs, for one tied to something a restart ends. Saved is the default,
  and suits a round's seal: its paused call is saved too, carries on after a restart and
  lets go of the seal itself. They are kept by the engine, not by Patina:
  Patina has no saved place of a mod's own short of a world component, and every mod,
  in any language, gets it [owner, 2026-12-04]. The alternative: the compiler adding a
  hidden world component to keep them and protect again when a world opens. <!-- proof: test e2e/manifold/tests/protect.rs::a_protection_is_saved_unless_it_lasts_until_the_restart; test e2e/manifold/tests/proofs_f_world.rs::a_seals_paused_call_lets_it_go_after_a_restart -->

- **The calls criterion 2 waited on** (reach): each is the engine's call as it stands,
  named as a script reads it. `entity.remove_effect(effect)` ends every instance of the
  effect, as the engine's op does; it takes no level and no count. `entity.stat(of:)`
  is one entity's final value of one stat, a `float?`: `none` when the entity has no
  such stat or is gone (the engine's NaN), and a key the game has no stat of fails the
  run, as an unknown effect does. It is server code's: the player's machine reads no
  stat, so predicted code reads one inside `server { }`. A list's stats in one call
  (the engine takes many entities and stats) is not written: a loop of `stat` reads
  what a script needs. Client code's `crosshair.block` and `crosshair.place` are the
  engine's cursor target: the block breaking acts on and the cell placing fills, named
  after what the player aims with, not the mouse (`pointer` is the free cursor's). With
  nothing in reach, or before the engine has one, each is `none`, and the run goes on;
  server code is refused them (P0859). The engine's `call_each` is the loop
  `for t in found { t.tick(3) }` that lists-seams S6 built: the owner's batch call
  (`specs/trait-calls.md` B1) is that loop, and no form of its own is written [decided
  under the owner's delegation, 2026-12-04]. <!-- proof: test e2e/manifold/tests/reach.rs::a_body_ends_its_effect_reads_its_stat_and_spawns_a_bug_with_values; test crates/patina-db/tests/reach_waiting.rs::server_code_ends_an_effect_and_reads_a_stat; test crates/patina-db/tests/reach_waiting.rs::client_code_reads_the_crosshair_as_the_engine_writes_it; test crates/patina-db/tests/reach_waiting.rs::the_server_has_no_crosshair; error P0859; test crates/patina-db/tests/crossmod.rs::s6_a_loop_of_trait_calls_is_one_call_each; test crates/patina-db/tests/proofs_a_rules.rs::a_stat_is_refused_outside_server_code; error P0835; test e2e/manifold/tests/proofs_e_world.rs::a_stat_key_the_game_lacks_fails_the_run -->

- **`world` is the code's own world** (O8, reach): `world` and `realm` are the world
  and realm of the entity the code runs on, as the engine's `space-of` says, and what
  reads them follows (`world.space`, `world.players`, `world.carrier`, a query's
  region, `world.spawn`, `world.tell`). A world that isn't open has no components:
  `crypt.Waves?.start()`, as a statement, calls when it is open and is nothing when it
  isn't, as `thing?.Comp?.f()` is for an entity; read as a value it is the same limit
  as an entity's (P0908). `world.Waves?.f()` is refused (P0327), since the code's own
  world is always open. `crypt.open_carrier` (an `Entity?`) is bound for it. Client
  code's `world` stays the default world: the player's machine has no `space-of`
  answer; so does predicted code's outside `server { }`, on both machines, so the two
  agree. It costs a mod whose code keeps an entity about 600 bytes once (the
  `world-spaces` import and one lookup, `patina.host.here.space`) and a call per world
  read; block code is in its cell's world and keeps none, and a mod with only blocks'
  and client code asks no one. The byte gates it crossed are re-set at measured plus a
  tenth [decided under the owner's delegation, 2026-12-04]. <!-- proof: test e2e/manifold/tests/reach.rs::world_is_the_world_the_code_is_in_and_a_closed_world_is_none; test crates/patina-db/tests/reach_waiting.rs::another_worlds_component_is_called_only_while_it_is_open; test crates/patina-db/tests/reach_waiting.rs::this_world_is_always_open_so_its_question_mark_is_refused; error P0327; test crates/patina-db/tests/proofs_a_rules.rs::another_worlds_component_read_as_a_value_is_p0908_and_its_carrier_is_bound; test crates/patina-db/tests/proofs_f_rules.rs::predicted_code_keeps_the_default_world_on_both_machines -->

- **A spawn's first values** (TIER-2 D6): `world.spawn(kind, at: place, with:
  Bug(speed: 2.0))`. What follows `with:` is the component's name and its vars by
  name, as a struct's literal is written; `Bug()` gives the thing `Bug` at its declared
  values. The thing carries `Bug` from its first tick: each var named as given, every
  other var of `Bug` as `Bug` declares it, over any value the prefab's data gave `Bug`'s
  vars, since a component's parts go to the engine whole. Its settings are not named:
  they are the prefab's data. It is the mod's own server component only (the engine
  sets a mod's own components only). The rule of D6 stays: the thing exists from the
  next tick, and can't be asked anything in the run that spawned it. One component a
  spawn; several (a list of components of different types, or a block of assignments
  after the call) is a form the language has no type or statement for, and would be the
  owner's call (the owner chose the list, 2026-12-04: the entry below). The engine gained `EntityOp::SpawnWith` (index 21): spawn-as with a list
  of starting values, each a component key and its whole bytes, laid over the
  template as its instance patch, and checked as the mod's own novel components
  [decided under the owner's delegation, 2026-12-04]. <!-- proof: test e2e/manifold/tests/reach.rs::a_body_ends_its_effect_reads_its_stat_and_spawns_a_bug_with_values; test crates/patina-db/tests/reach_waiting.rs::a_spawn_gives_its_things_first_values; test crates/patina-db/tests/reach_waiting.rs::with_names_this_mods_component_and_its_vars; error P0332; error P0333; test crates/patina-db/tests/proofs_a_spawns.rs::a_dependencys_or_client_component_is_no_with; test e2e/manifold/tests/proofs_f_things.rs::a_spawns_values_are_laid_over_the_prefabs -->

- **A spawn with several components' first values** [TIER-2 D6; the owner's decision,
  2026-12-04]: `world.spawn(kind, at: place, with: [Bug(speed: 2.0),
  Glow(level: 3)])`. Each item of the list is one of the mod's own server components,
  written as the single form writes it; the single form `with: Bug(…)` stays. This
  replaces "one component a spawn" in the entry above.
  - How it is checked and built [decided under the owner's delegation, 2026-12-04]: an
    empty list is P0332 (leave `with:` out instead), an item that isn't a component's
    values is P0332, a component given twice is P0333 (give it once with all its vars),
    and each item's vars follow the single form's rules. The components start in the
    list's order, each as the single form starts it. The engine needed nothing new:
    `EntityOp::SpawnWith` already carries a list of starting values, one a component's
    part, at most 64; a list whose components have more than 64 parts between them is
    refused when the mod is built. The call's arguments carry how many components,
    each one's index and mask, then their values, so a list of one is the single form's
    code; no byte gate moved. <!-- proof: test e2e/manifold/tests/hits_spawns.rs::a_spawn_gives_two_components_their_first_values; test crates/patina-db/tests/reach_waiting.rs::a_spawn_gives_several_components_first_values; test crates/patina-db/tests/reach_waiting.rs::a_list_of_components_names_each_once; error P0332; error P0333; test crates/patina-db/tests/proofs_a_spawns.rs::a_list_of_more_than_64_parts_is_refused_at_build -->

- **A hit's region is a key** [P5; the owner's decision, 2026-12-04]: `Hit.region` is a
  `HitRegion?`, an asset key of the rig's hit region (`@base:head`), not an index into
  one model's region table; and where an exact hit landed is heard through `Vitals` as
  `on vitals.hit(region: HitRegion, by: Entity?, killed: bool)`, the engine's
  `hit_region` event, straight after the hit's `damaged`.
  - What it is built on [decided under the owner's delegation, 2026-12-04]: the engine's
    trace answer (`TraceHitWire.region`, and gameplay's `reaction::Hit.region` on both
    machines) carries the region's key where it carried the index; the `trace-hits`
    payload changed in place (contract track 0.2 is unreleased), so a mod built before
    reads a trace's answer wrong and is rebuilt. A `HitRegion` is an asset of kind
    `hit_region`: the namespaced values of a skeleton profile's `regions:` and of a
    model's `body_regions:` (the driver reads both from a mod's `assets/` and its
    dependencies'), so `@base:head` names base-humanoid's head, and a model's content
    region (`@mymod:tail`) its own. It is server and predicted code's, as `normal` and
    `block` are (both machines name it alike); client code's `camera.trace` has none
    (P0854). The event is heard through `Vitals` with `died`, `damaged` and `healed`,
    never as a plain `on hit` (T7), and a handler names as many of its three values as
    it wants, in order. A `Hit` kept across a `wait` before this has another shape
    (its region was added), so a frame kept by an older build is not resumed as one.
  - base-vitals' `Health` re-raises the hit: `pub event hit(region: HitRegion, by:
    Entity?, killed: bool)`, heard `on health.hit(…)` by a component that needs
    `Health`, as `died` is (base-vitals 0.1.2, a compatible release) [built 2026-12-05,
    owner-hits].
  - A script deals an exact hit with `entity.damage(amount, kind:, by:, region: r)`:
    given a region it is the engine's exact hit (`EntityOp::DealHit`, the engine's
    `Entity.hit`: `DealDamage` and the region's key), which the pipeline treats as a
    traced hit (the region's context tag, `base:region.head`, and its per-region
    resource apply, and `Vitals.hit` follows `damaged`); a region that is `none` when
    the call runs (a trace's `hit.region` that met a block) is area damage, and a call
    that leaves `region:` out is the area damage it always was, byte for byte. The
    engine carries the key as given, and the region's index in the target's hit set
    where its model names the region [built 2026-12-05, owner-hits]. The form is
    `entity.damage(amount, kind:, by:, region: HitRegion? = none)`, so it takes a
    trace's `hit.region` as it is [the owner's decision, 2026-12-05]. <!-- proof: test e2e/manifold/tests/hits_spawns.rs::a_traced_hit_names_the_region_of_the_rig_by_its_key; test crates/patina-db/tests/questbook_run.rs::a_hit_is_heard_through_vitals_by_its_regions_key; test crates/patina-db/tests/trace_hits.rs::predicted_code_reads_a_region_and_client_code_is_refused; error P0854; test e2e/manifold/tests/owner_hits.rs::a_scripts_exact_hit_is_heard_on_its_region; test crates/patina-db/tests/reach_ops.rs::damage_given_a_region_is_an_exact_hit; test crates/patina-db/tests/reach_ops.rs::damage_without_a_region_is_unchanged -->

- **Area shapes and edits** (TIER-2 A6): `Area` gains `sphere(centre, radius:)` and
  `column(base, radius:, height:)` as cases, so a kept area is still one value and
  saves by case; the shapes are integer cells (`dx² + dy² + dz² <= r²`), not
  distances, so every machine agrees on a cell. The 32,768-cell cap counts a shape's
  bounds, the work a read or an edit does, not the cells it holds. `undo:` is a
  literal because it decides the wait's type (`int` or `Edit`); an `Edit` is a plain
  struct with the engine's job id in it, since the engine refuses a revert of another
  mod's job. A revert is one engine transaction that fails whole on a changed cell
  (`conflict`), never a partial undo. `world.replace` takes `undo:` too, as the same
  engine call does. The engine gained `world-edit.edit-area` (a mask of a box's cells,
  a replace, an undo record kept in the mod's world storage) and `revert`; on an engine
  without them a plain box fill still links onto `fill`. `world.place(@blueprint)` is
  left out: blueprints are the editor's data, and the engine has no blueprint asset
  it can place; that needs the owner's call [decided under the owner's delegation,
  2026-12-02]. <!-- proof: test crates/patina-db/tests/area_shapes.rs::a_sphere_and_a_column_hold_their_cells; test crates/patina-db/tests/area_shapes.rs::a_shapes_sizes_are_whole_numbers; test crates/patina-db/tests/area_shapes.rs::a_shape_past_the_cap_fails_the_run; test crates/patina-db/tests/area_edits.rs::an_edit_is_waited_and_its_failure_handled; error P0889; test crates/patina-db/tests/area_edits.rs::edits_link_onto_the_engines_edit_of_areas; test e2e/manifold/tests/area_edits.rs::an_area_is_filled_replaced_and_undone; test e2e/manifold/tests/proofs_f_world.rs::a_kept_sphere_and_column_come_back_by_case -->

- **The day** (TIER-2 A5): `world.clock.day` counts from 0, as the engine's `/time`
  does, not from 1; a game that shows "Day 1" adds one. `day_length` is the planet's
  declared length, not divided by the time scale (a scale is an admin's tool). A time
  of day has four names (`.midnight`, `.dawn`, `.noon`, `.dusk`), the sky's quarter
  points; `set` takes any time of day, and keeps the day. The engine gained
  `world-time.day-of` for this, and `sun-of`'s day fraction now reads the world clock
  that `set-time-of-day` writes [decided under the owner's delegation, 2026-12-02]. <!-- proof: test e2e/manifold/tests/day.rs::the_day_is_read_and_the_time_of_day_set; test crates/patina-db/tests/day.rs::the_day_reads_and_a_named_time_of_day; test e2e/manifold/tests/proofs_e_world.rs::dawn_and_dusk_are_heard_only_by_a_worlds_components_and_the_day_is_its_declared_length -->

- **An analytics event's fields are its call's labels** (TIER-2 A4):
  `analytics.emit("wave.end", wave: 3, won: true)`, not a map or a record. The name and
  keys are checked at build, as the engine's rules have them; the name gets 64 of the
  engine's 96 characters, so a mod id of up to 31 still fits. A unit's number is sent
  as a decimal in its base unit; an enum is not a field (its case's name, as a string,
  is). An event is best effort: a refusal is dropped, not a fault, since analytics must
  never break a game [decided under the owner's delegation, 2026-12-02]. <!-- proof: test crates/patina-db/tests/analytics.rs::an_events_name_and_fields_are_checked_at_build; error P0886; error P0887; error P0888; test e2e/manifold/tests/analytics.rs::an_event_from_server_and_client_code_is_recorded; test crates/patina-db/tests/proofs_a_rules.rs::an_analytics_name_takes_64_characters_and_an_enum_is_no_field; test crates/patina-db/tests/proofs_f_client.rs::a_refused_analytics_event_is_dropped_and_the_run_goes_on -->

- **A screen compares numbers** (TIER-2 D7, engine): a screen's conditions gain `Ne`,
  `Lt`, `Le`, `Gt` and `Ge` beside `Eq`, each written as `Eq` is, a binding on the left
  and a literal or a binding on the right (`Ge(left: "me/game:wallet.charge", right:
  Bind("o.cost"))`), rather than the proposal's `Ge(Bind(…), Literal(50))` with a
  binding or a literal on either side, so the six read alike. The orderings compare
  numbers only (a script's numbers reach a screen as `F32`); any other pair is false,
  not ordered as text. A side with no value makes any comparison false, `Ne` included,
  so a value not yet received never shows a "differs" row [decided under the owner's
  delegation, 2026-12-04]. <!-- proof: test e2e/manifold/tests/screen_rows.rs::a_rows_button_is_greyed_by_a_comparison; test e2e/manifold/tests/screen_rows.rs::a_rows_press_asks_for_its_own_value; test e2e/manifold/tests/proofs_r7_3_screens.rs::ne_le_and_gt_compare_and_a_non_number_pair_or_a_side_with_no_value_is_false; test e2e/manifold/tests/proofs_r7_3_screens.rs::ne_with_a_side_with_no_value_is_false -->

- **A screen reads a missing task, placed thing or handle as nothing** (R9-4): a synced
  var of an optional whose value has a niche (`Task?`, `Team?`, `Marker?`, `Path?`,
  `Container?`, `WorldSpace?`), which the server keeps as its value with 0 for none, goes
  to the engine as a real `Option` in each part a screen can read (any synced part but
  the server's and the settings'), as an optional enum already did: a screen reads none
  as nothing (`Ne` and `Lt` are false, `Present` is), and a value as it. The server's
  own part keeps the value alone. Declaring one so changes its part's shape: the ledger
  makes the part's next version a draft, as for any change of shape, and a row written
  before the ledger kept shapes' kinds isn't adopted for it [R9-4; decided (owner,
  2026-12-05)]. A copy a release saved before, by the value alone, loads as it was: the
  engine carries a saved value into the `Option` as that value, and the component's
  upgrade, which the compiler gives it from the ledger's rows that saved the field by its
  value, answers a saved 0 with none (the engine takes an optional from an upgrade's
  answer). A development session's drafts migrate by name only, with no upgrade (D09's
  E1): there a saved 0 is carried as a value, which the mod's code reads as none and the
  part's next write sends as none [round 10's integration, 2026-12-05]. <!-- proof: test e2e/manifold/tests/proofs_r10_old_saves.rs::a_released_save_from_before_r9_4_keeps_none_as_none; test e2e/manifold/tests/proofs_r10_old_saves.rs::a_released_save_from_before_r9_4_keeps_a_value_as_the_value; test e2e/manifold/tests/proofs_r10_old_saves.rs::a_development_save_from_before_r9_4_reads_none_and_is_none_once_written; test crates/patina-db/tests/screen_niche_optionals.rs::a_synced_optional_of_a_niche_is_declared_an_option; test crates/patina-db/tests/screen_niche_optionals.rs::a_synced_optional_of_a_niche_travels_as_a_tag_and_its_value; test crates/patina-db/tests/review_driver_versions.rs::a_synced_optional_of_a_niche_declared_by_its_value_before_raises_its_version; test crates/patina-db/tests/review_driver_versions.rs::a_row_from_when_a_synced_optional_of_a_niche_was_its_value_is_not_adopted; test e2e/manifold/tests/proofs_r10_lang_screens.rs::a_niche_optional_holding_none_reads_as_nothing_on_a_screen; test e2e/manifold/tests/proofs_r10_lang_screens.rs::a_niche_optional_holding_a_value_reads_as_it_on_a_screen -->

- **A screen repeats a row over a synced list of structs** (TIER-2 D8): no new
  mechanism. The engine's `ForEach` already stamps a row per element of a list a
  component syncs, and a struct already reaches it as a record of its fields by name, so
  a `sync var offers: [Offer]` is bound as `ForEach(binding: "me/game:wallet.offers",
  item_var: "o", …)`, each row reading `o.name` and asking with `Bind("o.kind")`. The
  compiler is unchanged; a test pins the part's declared shape, and an e2e draws the rows
  on a player's machine and presses one. Data records read into such a list are the same
  case. A var still starts at a literal, so a list of offers is filled in `on start`
  (Circuit's wallet, from a top-level `catalogue()`). The engine gained a headless read
  of what a screen shows (`screen_parts`: labels, buttons with whether they may be
  pressed and the request a press sends, rows stamped) and a press, for tests
  [decided under the owner's delegation, 2026-12-04]. <!-- proof: test crates/patina-db/tests/screen_rows.rs::a_synced_list_of_structs_is_declared_as_records_by_field_name; test e2e/manifold/tests/screen_rows.rs::a_screen_repeats_a_row_per_synced_struct; test e2e/manifold/tests/screen_rows.rs::a_rows_press_asks_for_its_own_value; test e2e/manifold/tests/proofs_r7_3_screens.rs::data_records_read_into_a_synced_list_are_repeated_as_rows -->

## Time and waiting

- `as: .title` (and `.subtitle`, `.hint`) is the base library's message style of that
  name (`base:title`); `.chat` is the chat. Which styles exist and how they look is the
  experience's (its HUD layers) [decided under the owner's delegation, 2026-11-11]. <!-- proof: ladder examples/scripts/03-minigame/mistakes/m3.pta; test e2e/manifold/tests/koth.rs::the_round_end_to_end -->
- An enum value's `.name` is its case as players read it: `red` is "Red", `in_out` is
  "In out" [decided under the owner's delegation, 2026-11-11]. <!-- proof: test crates/patina-db/tests/proofs_b_enum_names.rs::an_enum_values_name_is_its_case_as_players_read_it -->
- There are three clocks:
  - real-world time, `now()`, which keeps going while the server is off;
  - play time, used by `wait` and `on every`, which stops while the server is off or the
    game is paused;
  - time of day, `world.clock.now` and `on dawn` [A8]. A block's `on every` stops while
    the game is paused too: the engine's block timers keep the time each block had left
    [built 2026-12-05, r6/block-pause; owner 2026-12-05]. <!-- proof: test crates/patina-db/tests/lang_core_3.rs::dawn_and_dusk_are_heard_as_the_world_s_events; test e2e/manifold/tests/lang_core_3.rs::dawn_is_heard_and_the_clock_reads_the_time_of_day; test crates/patina-db/tests/auction_sema.rs::moments; test e2e/manifold/tests/proofs_b_engine.rs::now_runs_on_while_the_server_is_off_and_play_time_does_not; test e2e/manifold/tests/proofs_b_engine.rs::a_held_world_holds_its_waits; test e2e/manifold/tests/proofs_e_waits.rs::a_paused_game_pauses_waits; test e2e/manifold/tests/crops.rs::a_paused_game_holds_block_timers -->
- `now()` gives a `Moment`. A Moment plus a time is a Moment, and a Moment minus a Moment is a
  time. Moments are saved as absolute times. The time units include `h` and `d`, but not
  months or years. Moments and times shown to players are formatted per reader. `now()` is
  fixed for a tick, recorded for replays, and taken from the server's clock; in client code
  it is that machine's clock, read at the call [the owner's decision, 2026-12-05]. <!-- proof: test crates/patina-db/tests/auction_sema.rs::moments; test crates/patina-db/tests/client_time_screens.rs::client_code_reads_this_machines_real_time_where_the_engine_answers_it; test crates/patina-ir/tests/fail_values.rs::a_moment_goes_on_by_a_time; test e2e/manifold/tests/proofs_e_waits.rs::moments_are_saved_as_absolute_times_and_now_is_fixed_for_a_run; test e2e/manifold/tests/proofs_e_caps.rs::draws_and_now_replay_the_same -->

- `wait 7s` pauses only that code. Nothing else runs between two of your lines, so there
  are no races. No `async` is needed: the studio marks functions that wait. Waits use game
  time, `t` counts ticks (in a block timer's interval only, blocks-1b below: `wait 20t` is
  refused, P0902), and pausing the game pauses them. A world
  held for debugging (`/scripts hold`, in a development session) pauses waits exactly as a
  paused game does [M2]. Code that schedules a later call instead (`after(7s, then: f)`)
  is refused with an explanation of M2: code waits where it stands (P0861) [built
  2026-11-19, rung 17; decided by the owner, 2026-11-20, accepting the provisional call]. <!-- proof: test crates/patina-sema/tests/check.rs::a_scheduled_call_is_taught_as_a_wait; error P0861; test e2e/manifold/tests/probes_server.rs::a_handler_that_waits_finishes_later; test crates/patina/tests/lsp_protocol.rs::a_fill_hovers_as_a_wait; test crates/patina-db/tests/blocks_1b.rs::ticks_are_refused_outside_a_block_timer_and_when_not_whole; error P0902; test e2e/manifold/tests/proofs_b_engine.rs::a_held_world_holds_its_waits; test e2e/manifold/tests/proofs_e_waits.rs::a_paused_game_pauses_waits -->
- A paused call waits with its owner. While the owner is away (unloaded, its player
  offline, its mod not running) nothing of it runs and play time goes on; going away
  cancels nothing, so no `defer` runs. Back after its time, the call wakes once, at the
  first tick it is back, and doesn't catch up: its next wait counts from then. An event
  raised while it was away isn't seen. `on every` keeps its place in its interval: back
  after its time, it runs at the first whole interval after now, never twice to make up
  [guest-runtime Q6, accepted 2026-11-10; as built in the engine `cf51a64ea5`, in
  `manifold-server-state/src/`: a due tick at or before now wakes the task
  (`guest_tasks.rs:1280-1281`; `WokeBy::Time`'s `due` is earlier than now after an
  unload, `manifold-mod-types/src/tasks.rs:204-205`), an unloaded owner's tasks wait in
  its record (`guest_tasks.rs:59-66`), a mod not running leaves its records untouched
  (`guest_tasks.rs:1347-1349`), timers keep their place (`entity_timers.rs:31-36`,
  `keep_place` in `manifold-mod-types/src/timers.rs:140-150`); a wait's next due tick is
  now plus its time (`patina-ir/src/lower.rs` `site_wait`); held by the engine's block
  task test that loads a cell back after its due tick (`block_tasks/tests.rs:262-288`)]. <!-- proof: test e2e/manifold/tests/player_paused_calls.rs::a_paused_call_on_a_players_body_survives_a_rejoin; test e2e/manifold/tests/proofs_f_world.rs::an_every_keeps_its_place_while_its_player_is_away; test e2e/manifold/tests/proofs_r7_3_world.rs::an_event_raised_while_its_waiter_is_away_is_not_seen -->
- A `wait first` that wakes late finds every time arm whose time passed has happened, and
  the first written of them wins, as any tie does (O4), not the one due first [decided
  2026-11-20 as built (`patina-ir/src/lower.rs` `race_check`, "among arms that have
  happened, the first written wins"), writing criterion 7's notes; the alternative: the
  arm due first wins, which needs the race to compare due ticks when it resumes]. <!-- proof: test crates/patina-ir/tests/review_race_order.rs::an_arm_that_already_holds_wins_before_the_call_starts; test crates/patina-ir/tests/proofs_b_time.rs::a_late_wake_with_several_passed_time_arms_goes_to_the_first_written -->
- Calling a function that waits makes the caller wait. `start f()` runs it alongside
  instead and returns a `Task` you can keep and `cancel()`. A component's tasks stop when
  it, or its entity, goes away [M3]. <!-- proof: test e2e/manifold/tests/koth.rs::the_race_and_the_cancel; test e2e/manifold/tests/m3_waiting_calls.rs::removing_the_component_a_waiting_call_runs_in_cancels_the_caller; test crates/patina-db/tests/minigame.rs::the_minigame_checks_and_links_with_its_waits -->
- A call that waits may be nested 32 deep (the engine's limit on a paused call's frames);
  the call that would make a 33rd frame fails at that call
  [decided under the owner's delegation, 2026-11-13]. <!-- proof: test e2e/manifold/tests/probes_server.rs::a_call_that_waits_nested_too_deep_fails_at_the_call -->
- The same holds across mods: another mod's `pub fn` may wait, and its caller waits with
  it as one task. Cancelling the task, or removing the component it belongs to, stops
  every part of it; so does removing the component a waiting call is running in, since
  the call can't finish without it. Each mod's `defer`s run, innermost first [M3; agreed
  with the mod-calls engine spec, 2026-11-09]. (Built since crossmod-1 W: calling another
  mod's `pub fn` that waits where the caller may wait; since lists-seams S4,
  `start`ing one, a task of the caller's own whose cancel cancels the call; since
  m3-waiting-calls, a waiting `pub` or `internal` function of the mod's own component on
  another entity, whose task the caller starts in the module and waits on as across mods.
  Since lists-seams S5, one as an arm of `wait first`, whose losing arm is cancelled with
  the call.) <!-- proof: test e2e/manifold/tests/crossmod.rs::a_call_between_mods_waits_with_the_callee; test e2e/manifold/tests/crossmod.rs::a_call_between_mods_that_waits_is_started_cancelled_and_raced; test e2e/manifold/tests/m3_waiting_calls.rs::a_call_on_another_entitys_waiting_function_makes_the_caller_wait; test e2e/manifold/tests/m3_waiting_calls.rs::removing_the_component_a_waiting_call_runs_in_cancels_the_caller -->
- `wait until condition` pauses until the condition is true. It is rechecked only when
  something it reads changes. Anything the engine can't track is checked once a tick, and
  the studio shows the cost per handler (from the engine's cost ledger, not per entity; not built yet: there is no studio).
  Rechecks happen at a fixed point in the tick [T6]. <!-- proof: test e2e/manifold/tests/lang_core_3.rs::a_wait_until_is_rechecked_only_when_what_it_reads_changes; test crates/patina-db/tests/lang_core_3.rs::a_watched_wait_names_its_parts_and_any_other_is_checked_every_tick; not-built the studio's cost per handler -->
- `wait mover.arrived` waits for an event and gives back its values: one as itself, several
  as named fields. If the thing being waited on goes away, the wait ends with `none`; a
  wait whose event can't fail to come (the component's own, a needed component's) is not
  optional (lang-core-3's calls, below). <!-- proof: test crates/patina-db/tests/lang_core_3.rs::an_event_wait_gives_the_event_s_values; test e2e/manifold/tests/lang_core_3_events.rs::a_task_waits_for_events_and_gets_their_values -->
- `at_most: 2min` sets a time limit. `wait until` then gives `true` if the condition came
  true, and an event wait gives `none` if time ran out. <!-- proof: test crates/patina-ir/tests/lang_core_3_races.rs::at_most_ends_a_wait_until_with_whether_it_came_true; test crates/patina-db/tests/lang_core_3.rs::an_event_wait_gives_the_event_s_values; test e2e/manifold/tests/lang_core_3_events.rs::a_task_waits_for_events_and_gets_their_values -->
- `??` after a wait applies to what the wait gives, in every form: `let hit = wait
  arrow.landed ?? return` waits, then handles `none`, and so do `wait until a ?? b` and
  `wait x, at_most: 5s ?? return`. `wait (cooldown ?? 1s)` writes the other meaning.
  `try x ?? y` is read the same way, as `(try x) ?? y` [decided by the owner, 2026-11-20,
  accepting the provisional call]. <!-- proof: test crates/patina-syntax/tests/review_grammar.rs::or_else_after_a_wait_is_what_the_wait_gives; test crates/patina-syntax/tests/proofs_b_syntax.rs::try_then_or_else_is_read_as_the_try_first; test crates/patina-db/tests/audit_waits.rs::or_else_after_an_event_wait_handles_what_it_gives; test crates/patina-db/tests/audit_waits.rs::a_wait_in_the_way_out_of_a_qq_is_still_refused -->
- `wait first { … }` waits for whichever arm happens first: an event (its arm names none
  of its values; lang-core-3's calls, below), `until` a condition, a time, or a call to
  a function that waits. The winning arm gives the value (it is an expression, like
  `match`); the others are cancelled as with `cancel()`, so their `defer`s run. Ties go
  to the first arm listed. It is a wait, with the same limits [O4]. An arm that already
  holds when the wait is reached wins before any call arm starts, in written order among
  such arms, and costs no ticks [decided under the owner's delegation, 2026-11-13]. <!-- proof: test crates/patina-ir/tests/review_race_order.rs::an_arm_that_already_holds_wins_before_the_call_starts; test crates/patina-ir/tests/lang_core_3_races.rs::the_second_call_wins_and_the_first_is_cancelled; test e2e/manifold/tests/koth.rs::the_race_and_the_cancel; test e2e/manifold/tests/lang_core_3_events.rs::a_task_waits_for_events_and_gets_their_values; test crates/patina-db/tests/audit_waits.rs::a_wait_first_block_arm_gives_its_last_expression -->
- Paused calls are saved with the world. An edit that leaves a function's waits and
  locals alone continues paused calls in the new code; any other edit lets them finish on
  the old version. A release that changes where a function waits cancels that task and
  runs `on load` [M4]. <!-- proof: test e2e/manifold/tests/koth.rs::the_round_end_to_end; test e2e/manifold/tests/kept.rs::an_entity_kept_across_a_wait_survives_a_restart; test e2e/manifold/tests/fields.rs::field_changes_across_a_save_and_a_restart -->
- A wait is named by what it says: `wait 7s`, a `wait first` by what its arms wait for,
  or the call of a function that waits (`KingOfTheHill.count_down()`). Waits that say the
  same thing in one function are a group. A wait's id is made of its function, what it
  says, its place in its group and the group's size. Its layout names the locals it
  keeps (those still in scope and read after it, or anywhere in a loop around it) and
  spells each one's type by name: an enum by its name and its cases' names in order, a
  struct by its fields. Values the compiler makes are named by what they belong to: a
  loop's place and items by the loop's name, a `defer`'s flag, a race's due times by
  arm. Edits to other lines, a wait that says something else added elsewhere, and a
  newer compiler keep every id and layout. Changing what a wait says (`7s` to `8s`) or
  what it keeps is an edit to that wait. Adding or removing a wait of a group is an edit
  to every wait of the group, so calls paused at them finish on the old code and never
  resume at the wrong one. Reordering or adding an enum's cases changes the layouts that
  keep one. Two waits of one function that come out with one id stop the build
  [decided under the owner's delegation, 2026-11-11; groups, names in layouts and
  `wait first`'s name after the foundation review, 2026-11-13]. <!-- proof: test crates/patina-ir/tests/review_sites.rs::adding_a_wait_of_the_same_text_retires_its_group_and_no_other; test crates/patina-ir/tests/review_sites.rs::edits_elsewhere_keep_ids_and_layouts; test crates/patina-ir/tests/review_sites.rs::an_enums_cases_are_part_of_a_layout_that_keeps_it; test crates/patina-ir/tests/review_sites.rs::a_race_is_named_by_its_arms; test crates/patina-db/tests/minigame.rs::wait_sites_keep_their_ids_across_edits_elsewhere; test crates/patina-db/tests/proofs_b_waits.rs::two_waits_of_one_function_with_one_id_stop_the_build -->
- A resumed call whose saved frame matches none of its function's waits fails the run; it
  never runs from the function's first line. A task cancelled before its first lines run
  never runs them [decided under the owner's delegation, 2026-11-11]. <!-- proof: test crates/patina-ir/tests/review_sites.rs::a_frame_that_matches_no_site_fails_the_run; test crates/patina-ir/tests/review_sites.rs::a_task_cancelled_before_it_runs_never_runs -->
- A reference kept across a wait is saved as the thing's lasting id and found again on
  resume. Using one that is gone fails the run at that line; what makes sense for an
  offline player (`tell`) does nothing [decided by the owner, 2026-11-11]. Built
  2026-11-14 for an entity, a thing found through a trait and a `Player` across a wait,
  and for an entity in a `var` (`var target: Entity? = none` reads `none` once it is
  gone); built 2026-11-19 for lists and things kept (below). A call on the component of
  an entity that left the world while the call waited says so. On a player's machine a
  synced entity reference (a `sync var`, or one in a synced list or thing) reads as that
  machine's own entity, and `none` when the machine has none [decided under the owner's
  delegation, 2026-11-14; the machine's own entity built 2026-11-20 (engine E1,
  lang-core-2)]. <!-- proof: test e2e/manifold/tests/kept.rs::an_entity_kept_across_a_wait_survives_a_restart; test crates/patina-db/tests/tower_backend.rs::an_entity_in_a_var_is_found_again; test crates/patina-db/tests/lang_core_2.rs::a_gone_entity_drops_out_of_a_kept_list; test e2e/manifold/tests/lang_core_2.rs::a_synced_entity_var_names_its_entity_on_a_players_machine; test e2e/manifold/tests/lang_core_2.rs::a_thing_kept_in_a_var_survives_a_save_and_a_load; test e2e/manifold/tests/proofs_e_teams.rs::a_made_team_is_seen_from_the_next_run_and_keeps_its_offline_members; test e2e/manifold/tests/proofs_f_runs.rs::a_gone_reference_fails_the_run_at_its_line -->
- A paused call on a player's body survives a rejoin and a restart, as one on any other
  entity does [decided by the owner, 2026-11-15; built on the engine's bulk-19, whose
  player record keeps it (lane-5; in draft PR #591, not yet in `next`), and proven by the
  Patina e2e `player_paused_calls` (batch T)]. <!-- proof: test e2e/manifold/tests/player_paused_calls.rs::a_paused_call_on_a_players_body_survives_a_rejoin; test e2e/manifold/tests/player_paused_calls.rs::a_paused_call_on_a_players_body_survives_a_restart_and_a_rejoin -->
- `entity.owner` is the engine's own owner of an entity (the world, a player or a mod),
  which the engine records for every entity whether or not a script pays anyone by it
  [decided by the owner, 2026-11-15]. It is read from the entity's row (`read-entities`
  with its `owner` field): a player's is that player, here or away; the world's, a
  mod's and a gone entity's are `none` [built on the engine's rows from `ee4543477`;
  proven end to end 2026-12-05, owner-hits]. <!-- proof: test crates/patina-db/tests/tower_backend.rs::an_owner_is_read_only_where_it_is_asked; test e2e/manifold/tests/owner_hits.rs::an_entitys_owner_is_the_engines_own; test e2e/manifold/tests/towers.rs::an_enemy_dies_and_pays -->
- A paused call whose wait changed finishes on the old version, as above; as soon as
  every function it is paused in matches the new code again (its next wait is in a
  function the edit left alone), it carries on in the new code
  [decided under the owner's delegation, 2026-11-11]. <!-- proof: test e2e/manifold/tests/koth.rs::the_round_end_to_end; test e2e/manifold/tests/proofs_e_waits.rs::a_call_carries_on_in_new_code_once_its_functions_match_again -->
- A wait stands on a line of its own: a statement, or a `let`, assignment or `return`
  value (`let winner = wait first { … }`), anywhere in blocks; never inside an
  expression. A `defer` can't wait, and a function that can fail can't (above)
  [decided under the owner's delegation, 2026-11-11]. It may also stand at the top of an
  arm of a `match` or `wait first` that is itself such a statement. It cannot stand in
  an operand, an argument, a condition, a loop's item, a struct literal's value, a
  field's base, a branch of an `if` used as a value, or the way out of a `??`
  [decided under the owner's delegation, 2026-11-13]. <!-- proof: test crates/patina-ir/tests/review_wait_places.rs::a_wait_inside_an_expression_is_refused; test crates/patina-ir/tests/review_wait_places.rs::a_wait_at_the_top_of_a_statement_is_allowed; test crates/patina-ir/tests/review_wait_places.rs::a_wait_in_a_starts_arguments_is_refused; test crates/patina-db/tests/minigame.rs::waits_stand_where_they_can; error P0805; error P0807 -->
- `wait until c` checks `c` first and doesn't pause when it already holds
  [decided under the owner's delegation, 2026-11-11]. <!-- proof: test crates/patina-ir/tests/review_race_order.rs::an_arm_that_already_holds_wins_before_the_call_starts; test crates/patina-ir/tests/proofs_b_time.rs::a_wait_until_that_already_holds_does_not_pause -->
- `on load` runs on a component whose paused call the engine dropped: a reload or a
  release changed where the call waited, or changed the fields the call's code ran over,
  so it could not carry on (M4). It runs once per component that lost calls, on the
  entity that owns them, before that tick's due calls resume, and is handed nothing; the
  component's vars tell it what was going on (`if phase != .waiting { rounds = start
  run_rounds() }`). It does not run on a load that lost nothing, so a call that carries
  on is never started twice. A `Task?` var holding a lost call is not cleared;
  cancelling it does nothing [decided under the owner's delegation, 2026-11-11]. <!-- proof: test e2e/manifold/tests/fields.rs::fields_and_a_wait_changed_together; test crates/patina-db/tests/fields.rs::on_load_joins_the_task_system; test e2e/manifold/tests/fields.rs::field_changes_across_a_save_and_a_restart; test e2e/manifold/tests/proofs_e_waits.rs::on_load_runs_only_for_a_component_that_lost_a_call -->
- `start f()` starts a function that waits; starting one that doesn't is an error, since
  it would be the same as calling it. The task belongs to `f`'s component on the entity
  the code runs on, so it stops when that component or entity goes away (M3)
  [decided under the owner's delegation, 2026-11-11]. <!-- proof: test crates/patina-db/tests/minigame.rs::waits_stand_where_they_can; error P0813; test e2e/manifold/tests/koth.rs::the_race_and_the_cancel -->

## Records

- `struct Listing { seller: Player … }` is plain data attached to nothing. A `,` or the end
  of the line parts fields, as it parts enum cases: `struct Pos { x: int, y: int }` [A4;
  the owner's decision, 2026-12-04]. Fields may have defaults [A4]. A default is a value written out (P0409)
  [lang-core-1; decided by the owner, 2026-11-20, accepting the provisional call]. <!-- proof: test crates/patina-syntax/tests/names_syntax.rs::struct_fields_on_one_line_are_parted_by_commas; ladder conformance/Q2; test crates/patina-sema/tests/review_items.rs::s4_a_field_s_default_is_checked_where_it_is_written; error P0409; test crates/patina-db/tests/lang_core_1.rs::struct_defaults_are_the_records_element_defaults; test e2e/manifold/tests/lang_core_1.rs::optional_vars_and_struct_defaults_through_a_save_and_a_load -->
- A struct is built by labelling every field: `Listing(seller: player, item, price, …)`. A
  variable with the field's name is written once. This is a deliberate exception to the label
  rule, because look-alike fields would otherwise swap silently. <!-- proof: test crates/patina-db/tests/review_sema_rules.rs::s12_a_struct_value_that_names_no_field_is_one_error; error P0430; ladder examples/scripts/05-auction-house/auction_house.pta -->
- Structs are values. A struct holding something unique is unique too. `==` compares every
  field. A struct is saved and synced as part of whatever holds it, and a struct setting is
  a small form in the inspector. A struct setting's default is written out:
  `let rule: Rule = Rule(count: 3, delay: 2s)` (or `let rule = Rule(…)`), each field
  labelled and a value written out, a field left out at the struct's default and one
  with no default given (P0433). Its struct's fields hold numbers, bools, enum cases,
  strings, those that may be `none`, and structs of those (else P0418); it is never `none`
  (P0414). It is declared to the engine as settings are: a record of its fields in the
  component's settings part, its default bytes the value written out, read into the run
  as the entity holds it [the owner's decision, 2026-12-05]. (Not built yet: the
  inspector's form for one, which is the Studio's.) <!-- proof: test crates/patina-db/tests/equality.rs::two_structs_are_equal_when_every_field_is; test crates/patina-ir/tests/lang_core_4_maps.rs::a_struct_s_amounts_are_held_as_coins_are; test e2e/manifold/tests/lang_core_1.rs::optional_vars_and_struct_defaults_through_a_save_and_a_load; test crates/patina-db/tests/proofs_b_records.rs::a_struct_is_synced_as_a_record_of_its_fields_in_its_holders_part; test crates/patina-db/tests/struct_settings.rs::a_struct_setting_is_declared_as_a_record_with_its_written_default; test crates/patina-db/tests/struct_settings.rs::a_struct_setting_the_entity_lacks_reads_its_declared_default; test crates/patina-db/tests/struct_settings.rs::a_struct_setting_reads_what_the_entity_holds; test crates/patina-db/tests/struct_settings.rs::a_struct_settings_default_is_the_struct_written_out; test crates/patina-db/tests/struct_settings.rs::a_struct_of_anything_but_values_written_out_is_no_setting; error P0418; not-built the inspector's form for a struct setting -->
- A struct may have functions that compute from its fields, never ones that change it: if it
  acts, it's a component. The one exception is a trait function declared `acts`
  (`fn give(to: Player, choice: int?) acts`), which may change the world. It runs inside the
  caller's run and is undone with it. Called from its own mod, it runs as that mod; called
  from another mod, it runs under its own mod's permissions, as every call into another
  mod's function does, and the player whose run it is follows the call (X4) [the owner's
  Q34 and Q38, 2026-12-05]. Calling one from code that computes only is a change. Every
  other struct function still computes only [decided by the owner, 2026-11-16; amends A4
  for trait functions marked `acts`]. <!-- proof: test crates/patina-db/tests/quests_sema.rs::a_struct_function_reads_anything_and_changes_nothing; test crates/patina-db/tests/quests_sema.rs::an_unmarked_struct_function_that_changes_something; test crates/patina-db/tests/quests_sema.rs::calling_one_that_acts_from_code_that_computes_only_is_a_change; error P0491; test e2e/manifold/tests/proofs_e_world.rs::an_acts_function_is_undone_with_its_callers_run; test e2e/manifold/tests/proofs_r9_calls.rs::a_struct_acts_function_another_mod_calls_acts_as_the_player_under_its_own_permissions -->
- A struct is a shape known when you write the code. A map is a collection whose keys come
  from the game. <!-- proof: no-code a description of when to use a struct and when a map -->
- A struct's functions read its fields by their bare names, and the whole value as `self`;
  they compute only, by H3's one rule: they may read anything (their fields, what they are
  handed, the world, the host) and change nothing (the engine runs them in its compute-only
  mode as the backstop). Failing is an answer, not a change. `random` is a change [decided
  under the owner's delegation, 2026-11-16; replaces the 2026-11-11 text that made reading
  the world from one an error, which conflicted with the owner's Q3]. A struct is carried as
  its fields' values, one after another, never by reference, so a struct can't hold
  itself. Fields may hold plain values, places, enum cases and other structs [decided under the owner's delegation, 2026-11-11]. <!-- proof: test crates/patina-db/tests/quests_sema.rs::a_struct_function_reads_anything_and_changes_nothing; test crates/patina-db/tests/review_sema_rules.rs::s10_a_struct_s_function_reaches_the_world_through_nothing; error P0491; test crates/patina-db/tests/proofs_b_records.rs::a_structs_function_reads_the_whole_value_as_self; test crates/patina-db/tests/proofs_b_records.rs::random_is_a_change_and_a_struct_cant_hold_itself -->
- An enum whose cases carry values (`enum Step { keep(velocity: Vec3), end(why:
  MotionEnd) }`) is built with `.case(values)` where its type is known, the first value
  bare and the rest labelled as for a call; a case with no values is `.case`. `match`
  takes the values apart (see `match`) [decided under the owner's delegation, 2026-11-11;
  matching built 2026-11-19]. <!-- proof: test crates/patina-ir/tests/match_full.rs::patterns_inside_a_cases_values_test_and_name_them -->
- A component var may be a place or a struct of plain values that may be missing
  (`sync var anchor: Vec3? = none`): it is saved and synced as an optional record [decided under the owner's delegation, 2026-11-11]. <!-- proof: ladder examples/scripts/08-grapple/grapple.pta; test crates/patina-db/tests/lang_core_1.rs::struct_defaults_are_the_records_element_defaults; test crates/patina-db/tests/review_backend_values.rs::bk3_an_optional_enum_starts_as_none_and_is_declared_as_one; test e2e/manifold/tests/areas.rs::an_area_and_a_place_kept_in_vars_survive_a_restart -->

## Things that can't be copied

- `ItemStack` is unique: it can't be copied, only handed over, and using it afterwards is an
  error. Creators can mark their own types with `unique struct`. A struct that holds a unique
  value is unique too [A6] (built 2026-11-20, lang-core-4, below). <!-- proof: test crates/patina-db/tests/auction_unique.rs::each_rule; test crates/patina-ir/tests/lang_core_4_maps.rs::a_unique_struct_is_held_as_coins_are; test crates/patina-ir/tests/lang_core_4_maps.rs::a_struct_s_amounts_are_held_as_coins_are; error P0721 -->
- A unique value can't vanish either. It must be given, stored, mailed, or destroyed with
  `destroy()`, so it is conserved unless code says otherwise. Leaving one unspent at the
  end of a run is a compile error; as a backstop, the engine fails and undoes a run that
  ends still holding an amount or stack it never put anywhere. <!-- proof: test crates/patina-db/tests/auction_unique.rs::each_rule; test crates/patina-ir/tests/lang_core_4_maps.rs::a_unique_struct_is_held_as_coins_are; error P0706; no-code the backstop is the engine's, and no Patina build reaches it: a run that could end holding one doesn't build (P0706) -->
- Reading parts of a unique value is always fine. Reading one out of a list or map gives a
  read-only look; `remove` takes it out so it can be handed over. <!-- proof: test crates/patina-db/tests/auction_unique.rs::each_rule; test crates/patina-db/tests/auction_unique.rs::a1_a2_a3_word_for_word; error P0720 -->
- A value given away in only one branch counts as "might be gone" afterwards. The editor
  greys out spent values (not built yet: the editor's greying). <!-- proof: test crates/patina-db/tests/auction_unique.rs::each_rule; error P0722; not-built the editor greying out spent values -->
- Stacks `split` and `merge` and keep their counts. A failure (A2) undoes handovers. <!-- proof: test e2e/manifold/tests/auction.rs::each_failed_purchase_says_why_and_changes_nothing; test e2e/manifold/tests/coin.rs::a_refused_op_fails_the_run_at_the_call; test crates/patina-db/tests/stack_split.rs::a_stack_splits_and_merges_as_an_amount_does; test crates/patina-db/tests/stack_split.rs::a_split_and_a_merge_keep_the_counts; test crates/patina-db/tests/stack_split.rs::a_merged_stack_is_handed_over; test e2e/manifold/tests/gaps_engine.rs::a_stack_is_split_and_merged_in_a_bag; ladder conformance/A6/trade.pta -->
- The engine provides conserved amounts, not a currency. A conserved amount is unique, keeps
  its total through `split` and `merge`, and only appears through `mint` and disappears
  through `burn`, each with a reason. Item stacks use the same mechanism. The base library
  builds `Coins` and `CoinPurse` on it as a reference, and experiences define their own
  currencies. Named faucets and sinks give the studio an economy report (not built yet: the studio's report).
  `withdraw(amount) -> Coins fails AmountError` replaces `spend -> bool`, and beginners use
  `earn(value, from: "coin pickup")` [A9]. <!-- proof: test e2e/manifold/tests/auction.rs::nothing_is_made_or_lost; test e2e/manifold/tests/coin.rs::the_coin_end_to_end; test crates/patina-ir/tests/lang_core_4_maps.rs::each_amount_of_an_entry_is_in_its_own_cell; not-built the studio's economy report of named faucets and sinks -->
- `pub amount Coins` declares a conserved amount type. Every one has `Name.mint(n,
  reason:)`, `burn(reason)`, `split(n) fails AmountError`, `merge(other)`, `value`
  (read-only) and `Name.zero`. `split`, `take` and `withdraw` fail at the call, with
  `.not_enough`, or `.busy` when another run this tick is holding that amount; the
  amounts a run moves are drafted, like block edits, and apply together when it
  succeeds. Amounts are unique, compare with plain numbers but never do arithmetic, are
  whole numbers (a currency with cents counts cents), and each gets its own section of
  the economy report (not built yet: the studio's report). `amount` is a declaration word only, still usable as a name. Script
  2's purse holds `balance: Coins` with `earn`, `deposit` and `withdraw`; its cap is gone,
  because conserved coins can't vanish [O7; `.busy` and failing at the call agreed with
  the script-host-access engine spec, 2026-11-10]. <!-- proof: test crates/patina-db/tests/auction_sema.rs::split_of_a_held_value; test crates/patina-db/tests/auction_sema.rs::players_and_amounts_compare; test crates/patina-db/tests/auction_sema.rs::a_count_with_decimals; test crates/patina-db/tests/coin.rs::each_mistake_gives_its_designed_diagnostic; test e2e/manifold/tests/coin.rs::the_coin_end_to_end; error P0330; ladder examples/scripts/02-coin/coin_purse.pta; test crates/patina-db/tests/proofs_b_amounts.rs::a_split_of_a_var_fails_at_the_call_with_busy; not-built each amount's section of the studio's economy report -->
- Every item and amount op a run makes is checked at its call against what this tick's
  earlier runs did and what the run itself did, and it applies with the run: an op
  accepted at the call is never refused later. So "another run is holding that amount"
  (`.busy`) means a run that has not finished, which today is only a run the engine
  starts inside another one; two buyers paying the same seller in one tick both succeed.
  Reads (a slot, a count, room for a stack, a cell, a value) see those same drafts. A
  run makes at most 4,096 item and amount ops; the next one fails the run at the call
  [decided under the owner's delegation with the items-for-auction engine spec,
  2026-11-15]. <!-- proof: test e2e/manifold/tests/auction.rs::a_place_that_does_not_fit_after_its_check; test e2e/manifold/tests/auction.rs::two_buyers_on_one_tick; test e2e/manifold/tests/proofs_e_caps.rs::a_run_making_more_than_4096_amount_ops_fails_at_the_call; test e2e/manifold/tests/proofs_e_caps.rs::two_buyers_paying_one_seller_in_one_tick_both_succeed -->
- `split` of a value the run holds can't fail: it gives the new value, and asking for
  more than it holds fails the run at the line, with both numbers ("`payment` holds 50
  coins and can't give 51"). `split` of a `var` keeps `fails AmountError`
  [decided by the owner, 2026-11-15]. <!-- proof: test crates/patina-db/tests/auction_sema.rs::split_of_a_held_value; test crates/patina-ir/tests/auction_lower.rs::a_held_split_that_asks_too_much_fails_the_run; error P0703 -->
- None of an amount is a value of its own: a mint, a take or a split of 0 gives it at
  once, and a put, burn or merge of it does nothing, so a 5% fee on 9 coins can't fail
  the run. Merging into it fails the run [decided under the owner's delegation,
  2026-11-15]. <!-- proof: test e2e/manifold/tests/auction.rs::nothing_is_made_or_lost; ladder examples/scripts/05-auction-house/auction_house.pta; test crates/patina-db/tests/proofs_b_amounts.rs::none_of_an_amount_asks_the_engine_nothing; test crates/patina-db/tests/proofs_b_amounts.rs::merging_into_none_of_an_amount_fails_the_run -->
- A creator's function parameter of a unique type takes what it is given, always: the
  body must hand it on, on every path, or it "would vanish". The mode is never worked
  out from the body, since then editing a `pub fn`'s body could change what another mod
  compiled against. `look` is the prelude's word only; a creator's `look` comes, written
  out, when an example needs one [decided under the owner's delegation, 2026-11-15]. <!-- proof: test crates/patina-db/tests/auction_unique.rs::each_rule; test crates/patina-db/tests/auction_sema.rs::look_is_the_preludes; error P0918 -->
- A unique value the run holds can't be held across a `wait` (P0724): a wait ends the
  run. A unique part of a struct is named by its path (`sold.item`), each place once.
  A value given on only one branch "might be gone" at the way out. A value never handed
  on "would vanish here" at the first statement after the last one that names it (in a
  call, at the called function's name), where nothing can hand it on any more, and the
  fix inserts the hand-over there [the place decided under the owner's delegation,
  2026-11-15]. An amount, and more than one item stack, may be a struct's fields: such a
  struct is kept in flight and in a map's entry, each unique field in a cell of its own,
  not in a plain `var` or a list (lang-core-4, below). <!-- proof: test crates/patina-db/tests/auction_unique.rs::nothing_held_across_a_wait; test crates/patina-db/tests/blocks_check.rs::an_item_never_given_vanishes_where_nothing_can_give_it; test crates/patina-db/tests/lang_core_4.rs::a_struct_with_coins_and_two_stacks_is_kept_in_a_map; test crates/patina-ir/tests/lang_core_4_maps.rs::a_struct_s_amounts_are_held_as_coins_are; error P0724; test crates/patina-db/tests/proofs_b_refusals.rs::a_value_given_on_one_branch_might_be_gone_at_the_way_out; test crates/patina-db/tests/proofs_b_refusals.rs::a_unique_struct_of_coins_isnt_destroyed_or_kept_in_a_var_or_a_list -->

## Lists

- A list's type and value both use square brackets: `[Player]`, `[5, 8, 12]`. An empty list
  is the one place you write the type: `var queue: [Player] = []` [T3]. <!-- proof: test crates/patina-ir/tests/lists_values.rs::a_copy_keeps_its_own_items; test crates/patina-ir/tests/lists_values.rs::what_list_changes_refuse; test crates/patina-syntax/tests/freeze_types_and_patterns.rs::a_list_type_is_read_wherever_a_type_is -->
- Anything that might not be there gives a `?` rather than crashing: `first`, `last`,
  `queue[2]`, `max_by`. <!-- proof: test crates/patina-db/tests/tower_backend.rs::what_a_list_is_asked_runs; test crates/patina-ir/tests/lists_values.rs::a_copy_keeps_its_own_items -->
- Lists are values. Copying a list copies it (cheaply, copy-on-write), so two names never
  share one list, and a synced list is sent as its value. <!-- proof: test crates/patina-ir/tests/lists_values.rs::a_copy_keeps_its_own_items; test crates/patina-db/tests/screen_rows.rs::a_synced_list_of_structs_is_declared_as_records_by_field_name; test crates/patina-ir/tests/lists_values.rs::a_copy_shares_its_rows_until_it_changes -->
- A despawned entity drops out of any list that holds it. A `let` list is an inspector
  setting. <!-- proof: test crates/patina-db/tests/lang_core_2.rs::a_gone_entity_drops_out_of_a_kept_list; test crates/patina-db/tests/list_settings.rs::a_list_setting_is_declared_as_a_list_of_its_items -->
- A `let` may be a list of written-out values (asset keys, numbers, bools, enum cases). It
  is stored as the component's part, read into a run when code reads it, and editable in
  data like any setting (an override replaces the whole list). A `let` list of placed
  things, entities or text stays refused, each with words; a `var` list is kept (below).
  `list.contains(x)` asks by `==`, on any list [decided under the owner's delegation,
  2026-11-16; not verified: the editor's control for a list setting]. (Not built yet: the editor's control for a list setting.) <!-- proof: test crates/patina-db/tests/list_settings.rs::a_list_setting_reads_what_the_entity_holds; test crates/patina-db/tests/list_settings.rs::a_list_setting_the_entity_lacks_reads_its_declared_items; test crates/patina-db/tests/list_settings.rs::a_list_of_placed_things_or_entities_is_refused; test crates/patina-db/tests/list_settings.rs::a_var_list_is_kept; test crates/patina-db/tests/list_settings.rs::contains_takes_one_value_of_the_lists_items; error P0418; test crates/patina-db/tests/proofs_b_lists.rs::a_let_list_of_bools_is_a_setting; not-built the editor's control for a list setting -->
- The list functions take closures: `filter`, `sort_by`, `max_by`, `min_by`, `any`. <!-- proof: test crates/patina-db/tests/tower_backend.rs::what_a_list_is_asked_runs; test crates/patina-ir/tests/lists_values.rs::sort_by_is_stable_and_matches_rust -->
- Closures compute a value and nothing else. They can't `wait` or assign to variables
  outside themselves (they may call functions). There is no `each`: to do something to
  every item, use `for`. <!-- proof: test crates/patina-db/tests/tower_defense.rs::a_closure_is_only_what_a_list_function_takes; error P0822; test crates/patina-db/tests/proofs_b_refusals.rs::a_list_has_no_each_clear_reversed_or_sum_and_a_closure_assigns_nothing -->
- A `string` has `length`, `trimmed`, `lowercased` and `uppercased` (ASCII letters only),
  `starts_with`, `ends_with`, `contains`, `after(prefix)` and `before(suffix)` (each `none`
  when it doesn't apply), `first(n)` and `last(n)` (clamped), and `split(by:)` into a list.
  Counts are in Unicode scalar values, the same on every host; nothing traps at run time.
  `split` keeps empty pieces [built 2026-11-19, C02; the names, the unit and these rules
  decided by the owner, 2026-11-20, accepting the provisional call]. `s[i]` is a
  `string?`: the one-character string at scalar (character) index `i`, counting from 0,
  and `none` outside the string, so `"Zoë"[2]` is `"ë"` and `s[-1]` is `none`; the same
  on every host, in the interpreter and the wasm alike [the owner's decision,
  2026-12-05]. A string isn't sliced by place: `first(n)` and `last(n)` take its ends. <!-- proof: test crates/patina-ir/tests/strings.rs::every_operation_agrees_with_rusts_strings; test crates/patina-ir/tests/strings.rs::any_bytes_are_read_inside_and_never_trap; test crates/patina-ir/tests/strings.rs::a_string_is_asked_in_its_own_words; test crates/patina-ir/tests/strings.rs::each_operation_on_cases_picked_by_hand; test crates/patina-fuzz/tests/regressions.rs::a_string_is_indexed_by_character_on_every_path; error P0918 -->
- A list is written out anywhere (`[5, 8, 12]`; `[]` where its type is written) and is
  kept: in a `var` (a local's or a component's, synced too: the engine's `List`, sent
  whole when it changes), across a `wait`, and handed to a task. An entity in a kept list
  that is gone drops out as a run reads it, and a player is found again by who they are.
  A kept list holds at most 65,536 items [decided under the owner's delegation,
  2026-11-14 and 2026-11-16; built 2026-11-19, lang-core-2]. A `..T` parameter
  (`fn min(values: ..int)`) is a list of its arguments [built 2026-11-19]; it is taken by
  the functions of a mod's components and structs only, not by a trait's, a handler, an
  event, a request, an enum case or a host item [decided by the owner, 2026-11-20,
  accepting the provisional call]. <!-- proof: test crates/patina-ir/tests/lists_values.rs::lists_cross_a_wait_and_start_a_task; test crates/patina-db/tests/lang_core_2.rs::a_list_var_is_kept_from_run_to_run; test crates/patina-db/tests/lang_core_2.rs::a_list_var_is_declared_as_the_engines_list; test crates/patina-db/tests/lang_core_2.rs::a_gone_entity_drops_out_of_a_kept_list; test crates/patina-ir/tests/variadics.rs::values_given_bare_are_the_list_inside; test crates/patina-ir/tests/variadics.rs::what_a_parameter_of_any_number_refuses; error P0319; test crates/patina-db/tests/proofs_b_lists.rs::a_kept_list_holds_at_most_65536_items; test crates/patina-db/tests/proofs_b_refusals.rs::any_number_of_values_is_refused_on_a_request_an_enum_case_and_a_host_item -->
- `xs[i]` counts from 0 and gives a `T?`, `none` outside the list. `xs[i] = v` (and
  `xs[i] += v`) and `insert(v, at: i)` (`i` from 0 to the count) fail the run at the line
  when the place is outside the list; `remove(at: i)` gives the item, or `none`
  [decided by the owner, 2026-11-20, accepting the provisional call]. <!-- proof: test crates/patina-ir/tests/lists_values.rs::changes_by_place_match_a_vec; test crates/patina-ir/tests/lists_values.rs::a_set_outside_the_list_fails_the_run; test crates/patina-ir/tests/lists_values.rs::a_copy_keeps_its_own_items -->
- A list changes by `add(v)`, `insert(v, at: i)`, `remove(at: i)` and `xs[i] = v`. There
  is no `remove(v)` by value, `clear` or `reversed`: `xs = xs.filter(…)` and `xs = []` do
  the first two [decided by the owner, 2026-11-20, accepting the provisional call]. <!-- proof: test crates/patina-ir/tests/lists_values.rs::changes_by_place_match_a_vec; test crates/patina-ir/tests/lists_values.rs::what_list_changes_refuse; test crates/patina-db/tests/proofs_b_refusals.rs::a_list_has_no_each_clear_reversed_or_sum_and_a_closure_assigns_nothing -->
- `sort_by(key)` gives a new list, least key first, and items with equal keys keep their
  order. A key is a number, a quantity, a moment or a string (by its bytes); a float that
  is not a number goes last; a `bool` or an enum key is refused. There is no descending
  form [decided by the owner, 2026-11-20, accepting the provisional call]. `map(f)` gives a
  new list of what `f` gives. Two lists are `==` when they have as many items and each
  is `==` to the other's at its place; a list compares when its items do, and two
  structs when every field does (dec:1001), a field or an item `==` doesn't compare
  (a map, a `Vec3`, an `int?`) being P0903 still [built 2026-12-01, equality]. <!-- proof: test crates/patina-ir/tests/lists_values.rs::sort_by_is_stable_and_matches_rust; test crates/patina-ir/tests/lists_values.rs::sort_by_strings_floats_and_map; test crates/patina-ir/tests/lists_values.rs::what_list_changes_refuse; test crates/patina-db/tests/equality.rs::two_lists_are_equal_when_their_items_are_at_each_place; test crates/patina-db/tests/equality.rs::two_structs_are_equal_when_every_field_is; test crates/patina-db/tests/equality.rs::a_list_of_what_eq_does_not_compare_is_refused; error P0903; test crates/patina-ir/tests/proofs_b_time.rs::sort_by_puts_a_nan_last_and_orders_quantities_and_moments; test crates/patina-ir/tests/proofs_b_time.rs::sort_by_refuses_an_enum_key -->
- A `for` over a list may `wait` inside it, and goes on over the list as it was when it
  began; over a list of entities or things it may not, since one gone while it waits
  would move the items after it [decided by the owner, 2026-11-20, accepting the
  provisional call]. <!-- proof: test crates/patina-ir/tests/lists_values.rs::lists_cross_a_wait_and_start_a_task; test crates/patina-ir/tests/lists_values.rs::a_loop_over_entities_that_waits_is_refused; test crates/patina-ir/tests/proofs_b_time.rs::a_loop_goes_over_the_list_as_it_was_when_it_began -->
- `upgrade(old)` can't read an older list, map or thing var, and says so with words
  [decided by the owner, 2026-11-20, accepting the provisional call]. <!-- proof: test crates/patina-db/tests/proofs_b_lists.rs::an_upgrade_cant_read_an_older_list_map_or_thing_var -->
- `entity.nearby(X, within: r)` is a list, nearest first, without the entity itself. A
  list is asked `count`, `first`, `last`, `max_by`, `min_by`, `any`, `filter`,
  `contains`, `sort_by` and `map`; on a tie `max_by` and `min_by` keep the earlier item.
  A closure may be kept in a `let`, and a component function that takes one value may
  stand for one [decided under the owner's delegation, 2026-11-14; widened 2026-11-19]. A
  closure can't be passed, returned or kept in a `var`; a kept one reads its names when it
  runs, and its mistakes are reported at its first use. There is no built-in `sum`
  [lang-core-1; decided by the owner, 2026-11-20, accepting the provisional call]. <!-- proof: test crates/patina-db/tests/tower_backend.rs::what_a_list_is_asked_runs; test crates/patina-db/tests/tower_defense.rs::a_list_is_asked; test crates/patina-ir/tests/ranges.rs::a_kept_closure_and_a_named_function_fit_where_a_closure_does; test crates/patina-ir/tests/ranges.rs::what_a_kept_closure_refuses; error P0914; test crates/patina-db/tests/proofs_b_refusals.rs::a_closure_is_refused_as_a_return_value; test crates/patina-db/tests/proofs_b_refusals.rs::a_list_has_no_each_clear_reversed_or_sum_and_a_closure_assigns_nothing -->

## Maps

- A map is written `[Key: Value]`, with `[:]` for an empty one (whose type you write):
  `sync var listings: [int: Listing] = [:]` [A5]. <!-- proof: test crates/patina-syntax/tests/auction_syntax.rs::a_map_type_has_a_key_and_a_value; test crates/patina-ir/tests/maps.rs::an_entry_is_read_by_its_key; test crates/patina-ir/tests/maps_values.rs::what_map_values_refuse; ladder examples/scripts/05-auction-house/auction_house.pta -->
- `map[key]` gives a `?`, never a crash. `map[key] = v` adds or replaces, and
  `remove(key)` takes the value out (`?`). There are also `contains`, `count`, `keys` and
  `values`. `scores[team, or: 0] += 1` supplies a default for a missing key.
  `for key, value in map` loops over both. <!-- proof: test crates/patina-ir/tests/maps.rs::an_entry_is_read_by_its_key; test crates/patina-ir/tests/maps.rs::an_entry_set_again_keeps_its_place; test crates/patina-ir/tests/maps.rs::an_entry_taken_out_is_gone_and_the_rest_keep_their_order; test crates/patina-ir/tests/maps.rs::keys_and_values_are_lists; test crates/patina-ir/tests/maps.rs::a_map_of_ints; test crates/patina-ir/tests/maps_values.rs::a_map_and_its_copies_match_an_ordered_map; test crates/patina-ir/tests/maps.rs::what_a_map_is_not -->
- Maps keep the order things were added, so loops, saves and replays match. Maps are values.
  Unique values follow A6, and loops run over a snapshot. <!-- proof: test crates/patina-ir/tests/maps.rs::an_entry_taken_out_is_gone_and_the_rest_keep_their_order; test crates/patina-db/tests/auction_backend.rs::a_maps_part_travels_as_its_rows; test crates/patina-ir/tests/maps_values.rs::maps_are_values; test crates/patina-ir/tests/maps.rs::a_loop_reads_the_map_it_began_with; test crates/patina-ir/tests/lang_core_4_maps.rs::a_unique_struct_is_held_as_coins_are; test crates/patina-db/tests/proofs_b_maps.rs::a_replay_sees_the_maps_order -->
- Keys are ints, strings, enum cases, players or teams (P0920); a player key persists
  while the player is offline [corrected to the compiler and the line below, 2026-11-20].
  Entities are keys too, by their lasting id, and a key whose entity is gone drops out
  when the map is read (lang-core-4). <!-- proof: test crates/patina-db/tests/quests_sema.rs::a_map_is_keyed_by_ints_strings_or_players; error P0920; test crates/patina-ir/tests/maps_values.rs::maps_are_values; test crates/patina-db/tests/x4_calls.rs::a_pub_fn_of_a_team_is_no_hook; test crates/patina-ir/tests/map_index.rs::player_keys_are_found_by_their_lasting_id; test crates/patina-db/tests/lang_core_4.rs::a_gone_entity_key_drops_out_of_a_kept_map; test crates/patina-db/tests/proofs_b_maps.rs::a_player_key_persists_while_the_player_is_offline -->
- A synced map sends only the entries that changed. A map setting is an editable table in
  the inspector (not built yet: the inspector). The engine sends a synced map's rows
  one by one since lists-seams S8 (E4); proved and `docs/limits.md` corrected
  2026-12-05: an entry taken out moves the rows after it, which go as changed, and a
  map whose values hold an entity goes whole. <!-- proof: test crates/patina-db/tests/sync_map_entries.rs::a_synced_maps_part_is_one_the_engine_sends_entry_by_entry; test e2e/manifold/tests/text_screens.rs::a_printed_text_shows_its_key_and_a_synced_map_sends_the_entry_that_changed; not-built a map setting as an editable table in the inspector -->
- A map is stored as the engine's list of `{ key, value }` records in the order added.
  That is its final saved form, not a stopgap: the shape ledger names it a map, and the
  reload check treats it as one. Setting a key that is there keeps its place. A change to
  a map is made in place, or in new rows while a loop is reading it
  [decided under the owner's delegation, 2026-11-15]. <!-- proof: test crates/patina-db/tests/auction_backend.rs::a_map_is_declared_as_rows_with_roles_at_their_paths; test crates/patina-db/tests/auction_backend.rs::a_maps_part_travels_as_its_rows; test crates/patina-ir/tests/maps.rs::an_entry_set_again_keeps_its_place; test crates/patina-db/tests/auction_reload.rs::a_field_added_to_a_maps_value_applies_live; test crates/patina-ir/tests/maps.rs::a_loop_that_changes_every_entry_reads_what_it_began_with; test crates/patina-db/tests/proofs_b_maps.rs::the_shape_ledger_names_a_map_var_a_map -->
- A unique value in a map (an item stack, coins) is kept in the entry's own cell, named
  after the var and the key (`listings/7`), or, in a struct with more than one unique
  field, each field's own (`sales/7/price`, lang-core-4); the row shows a stack's kind and count, and
  coins as 0. Putting a unique value where the entry already holds one fails the run at
  the line ("already holds coins: putting more there would lose them"). An entry whose
  cell holds less than its row shows fails the run that takes it out, in its own words.
  An entity holds at most 256 cells (each amount it holds, each map entry's item or
  coins); the 257th put fails the run at the line, in words that name map entries
  [decided under the owner's delegation, 2026-11-15]. <!-- proof: test crates/patina-ir/tests/auction_lower.rs::an_entrys_coins_are_in_its_cell; test crates/patina-ir/tests/lang_core_4_maps.rs::each_amount_of_an_entry_is_in_its_own_cell; test crates/patina-ir/tests/auction_lower.rs::putting_an_entry_where_one_holds_coins_fails_the_run; test e2e/manifold/tests/auction.rs::the_house_under_load_and_its_257th_listing; test crates/patina-db/tests/proofs_b_cells.rs::a_map_entrys_row_shows_coins_as_0; test crates/patina-db/tests/proofs_f_rules.rs::a_stack_in_a_maps_row_shows_its_kind_and_count; test crates/patina-db/tests/proofs_b_cells.rs::an_entry_whose_cell_holds_less_fails_the_run_that_takes_it_out; test crates/patina-db/tests/proofs_b_cells.rs::the_257th_puts_words_name_map_entries -->
- `remove(k)` may stand alone as a statement. A run that runs out of memory over its
  maps says so in words, at the line the run was on; a mod with no maps pays nothing for that
  [decided under the owner's delegation, 2026-11-15]. <!-- proof: test crates/patina-ir/tests/maps.rs::a_loop_reads_the_map_it_began_with; test crates/patina-db/tests/auction_backend.rs::a_map_written_back_keeps_the_rows_a_run_did_not_change; test crates/patina-db/tests/maps_out_of_memory.rs::a_run_out_of_memory_over_its_maps_says_so_in_words; test crates/patina-db/tests/maps_out_of_memory.rs::a_run_out_of_memory_without_maps_says_so_without_them; test crates/patina-db/tests/maps_out_of_memory.rs::the_maps_words_are_in_the_allocator_and_not_in_cabi_realloc; test crates/patina-db/tests/proofs_b_maps.rs::only_a_mod_with_maps_carries_the_map_functions; test crates/patina-db/tests/proofs_b_maps.rs::only_a_mod_with_maps_carries_the_faster_map_part_reader -->
- A run writes back only what it changed: a part none of whose vars the run wrote is
  left as it is, and a map is written back from its first changed row. Map parts are
  read with a faster reader, and only a mod with maps carries it [built at the owner's
  request and kept by the owner, 2026-11-15]. <!-- proof: test crates/patina-db/tests/access.rs::a_call_reads_and_writes_the_parts_its_function_touches; test crates/patina-db/tests/lang_core_4.rs::a_gone_entity_key_drops_out_of_a_kept_map; test crates/patina-db/tests/auction_backend.rs::a_map_written_back_keeps_the_rows_a_run_did_not_change; test crates/patina-db/tests/proofs_b_maps.rs::only_a_mod_with_maps_carries_the_faster_map_part_reader -->
- A map's keys are ints, strings, players, enum cases, teams or entities. A map is a value: kept in a local, passed, given back, in a struct's field, a
  list's item or another map's value, copied at its first change after a copy, and kept
  across a `wait` and into a task. `m[k, or: d]` gives a `V` and is a place
  (`m[k, or: 0] += 1`). A map is written out with its entries (`[1: "a", 2: "b"]`, typed by
  the map wanted, else by its first entry; lang-core-4) or empty (`[:]`), and a `var`'s
  start is `[:]`, filled with `m[k] = v`; a map of unique values isn't written out (P0920).
  A map that holds items or coins stays in its component's `var` with `int`
  keys (A6) [decided under the owner's delegation, 2026-11-15 and 2026-11-16; built
  2026-11-19, lang-core-2]. <!-- proof: test crates/patina-db/tests/quests_sema.rs::a_map_is_keyed_by_ints_strings_or_players; test crates/patina-ir/tests/maps_values.rs::maps_are_values; test crates/patina-ir/tests/maps_values.rs::a_map_and_its_copies_match_an_ordered_map; test crates/patina-ir/tests/maps_values.rs::maps_cross_a_wait_and_start_a_task; test crates/patina-ir/tests/lang_core_4_maps.rs::a_map_written_out_puts_its_entries_in_order; test crates/patina-ir/tests/maps.rs::what_a_map_is_not; error P0920; test crates/patina-db/tests/proofs_b_refusals.rs::struct_bool_float_and_text_keys_and_a_unique_map_written_out_are_refused -->
- `==` on a map, or on a struct holding one, is refused, and so are struct, float,
  `text` and `bool` keys ("text" above is `string`) [decided by the owner, 2026-11-20,
  accepting the provisional call]. A `for` over a map may not `wait` inside it: a loop
  over its keys (`for k in m.keys { … m[k] … }`) may [built 2026-11-19]. <!-- proof: test crates/patina-db/tests/equality.rs::a_struct_holding_a_map_is_still_refused; test crates/patina-db/tests/equality.rs::a_list_of_what_eq_does_not_compare_is_refused; error P0903; test crates/patina-ir/tests/maps.rs::what_a_map_is_not; test crates/patina-ir/tests/maps_values.rs::a_loop_over_a_map_that_waits_is_refused; test crates/patina-ir/tests/maps_values.rs::maps_cross_a_wait_and_start_a_task; test crates/patina-db/tests/proofs_b_refusals.rs::struct_bool_float_and_text_keys_and_a_unique_map_written_out_are_refused -->

How lang-core-4 built maps in full, unique structs, things as fields, generic functions and
amounts as fields [built 2026-11-20; each call below decided by the owner, 2026-11-20,
accepting the provisional call, with its alternative]:
- **A map written out with entries** (`[1: "a", 2: "b"]`) is typed by the map wanted, else
  by its first entry, and its entries go in in written order. A repeated key is no error:
  the later value replaces the earlier and keeps its place, as `m[k] = v` would. The
  alternative: an error at the second key. <!-- proof: test crates/patina-ir/tests/lang_core_4_maps.rs::a_map_written_out_puts_its_entries_in_order; test crates/patina-ir/tests/lang_core_4_maps.rs::what_a_map_written_out_may_hold -->
- **An entity key** is the entity's lasting id. A key whose entity is gone is dropped when
  the map is read from its part, not checked on every `m[k]`, as a list's entities are.
  The alternative: checked at each read. <!-- proof: test crates/patina-ir/tests/lang_core_4_maps.rs::an_entity_key_is_found_by_its_lasting_id; test crates/patina-db/tests/lang_core_4.rs::a_gone_entity_key_drops_out_of_a_kept_map -->
- **`unique struct` and `destroy()`.** A unique struct is held as coins are: a copy is
  P0721, and one never handed on "would vanish here". `destroy()` spends one; a struct
  holding coins or a stack isn't destroyed (P0727), and a unique struct isn't kept in a
  plain `var` (P0407), since nothing takes it out of one. It is kept in flight and in a
  map's entry. The alternatives: `destroy()` burning what the struct holds; a `var` of one
  with a way to take it out. <!-- proof: test crates/patina-ir/tests/lang_core_4_maps.rs::a_unique_struct_is_held_as_coins_are; test crates/patina-ir/tests/lang_core_4_maps.rs::a_unique_struct_is_kept_handed_over_and_destroyed; test crates/patina-db/tests/lang_core_4.rs::a_unique_struct_in_a_map_is_taken_out_and_destroyed; test crates/patina-db/tests/lang_core_4.rs::where_a_unique_struct_is_kept; error P0721; error P0727; error P0407; test crates/patina-db/tests/proofs_b_refusals.rs::a_unique_struct_of_coins_isnt_destroyed_or_kept_in_a_var_or_a_list -->
- **A thing as a struct's field or a map's value** (`[int: Hot]`, `struct Pair { t: Hot }`).
  A gone thing's map entry drops out; a struct's thing field kept in a `var` is `Hot?`,
  reading `none` once gone (a required one is P0407). The alternative: a required field
  that fails the read once its thing is gone. <!-- proof: test crates/patina-db/tests/lang_core_4.rs::a_thing_is_a_map_s_value_and_a_struct_s_field; test crates/patina-db/tests/lang_core_4.rs::a_gone_thing_drops_out_of_a_kept_map; error P0407; test crates/patina-db/tests/proofs_b_maps.rs::a_structs_thing_field_kept_in_a_var_reads_none_once_gone -->
- **A trait any struct offers is a value of any struct offering it**, as a field and as a
  parameter; a trait only components or blocks offer is a thing. The alternative (the
  spec's): a trait offered by both stays a thing. <!-- proof: test crates/patina-db/tests/lang_core_4.rs::a_mod_s_generic_function_takes_any_struct_offering_its_trait; test crates/patina-db/tests/quests_data.rs::a_kept_kinds_trait_values_are_decoded_once_a_revision; ladder examples/scripts/11-questbook/quests.pta; test crates/patina-db/tests/lang_core_4.rs::a_thing_is_a_map_s_value_and_a_struct_s_field; test crates/patina-db/tests/proofs_b_generics.rs::a_trait_offered_by_both_structs_and_components_is_a_value -->
- **A mod's own generic functions** (`fn add(s: Shape)` takes any struct offering `Shape`;
  one that doesn't is P0423) were built as the host's trait parameters are: the value is
  the struct's name and its bytes, and each trait call branches on the name. The owner
  decided per-type copies (2026-11-20), and generics per type built them: a copy per
  struct type a call gives (`Board.add#Square`), its trait calls going straight to the
  struct's function. The branch stays only where no struct type is known at the call (a
  trait value passed on, a `pub fn`'s entry, a function that waits), and the function
  itself is left out of the module when nothing calls it so. A `pub fn` taking a trait
  value may be called by another mod (lists-seams S3; it was refused until then). <!-- proof: test crates/patina-db/tests/lang_core_4.rs::a_mod_s_generic_function_takes_any_struct_offering_its_trait; test crates/patina-db/tests/lang_core_4.rs::a_generic_function_takes_only_a_struct_offering_its_trait; error P0423; test crates/patina-db/tests/lang_core_4.rs::a_trait_value_calls_the_generic_function_itself; test crates/patina-db/tests/lang_core_4.rs::a_trait_value_in_bytes_is_worked_out_once_a_call; test crates/patina-db/tests/crossmod.rs::s3_trait_values_cross_a_call -->
- **An amount as a struct's field, and several stacks** (`struct Sale { price: Coins, item:
  ItemStack, extra: ItemStack }`): kept in flight and in a map's entry, each unique field
  in a cell of its own (`sales/7/price`), one of the entity's 256; a struct with one keeps
  the entry's cell (`sales/7`), so saves are unchanged. Not in a plain `var` or a list.
  The alternative: in a plain `var` too. <!-- proof: test crates/patina-db/tests/lang_core_4.rs::a_struct_with_coins_and_two_stacks_is_kept_in_a_map; test crates/patina-ir/tests/lang_core_4_maps.rs::each_amount_of_an_entry_is_in_its_own_cell; test crates/patina-db/tests/auction_reload.rs::a_save_that_moves_a_maps_items_to_other_cells_is_refused; test crates/patina-ir/tests/lang_core_4_maps.rs::a_struct_s_amounts_are_held_as_coins_are; test crates/patina-db/tests/proofs_b_refusals.rs::a_unique_struct_of_coins_isnt_destroyed_or_kept_in_a_var_or_a_list -->

How generics per type built the owner's per-type copies [built 2026-11-20; the copies are
the owner's decision of 2026-11-20; each other call below decided by the owner,
2026-11-20, accepting the provisional call, with its alternative]:
- **A copy per struct type a call gives** (`Board.add#Square`), made from the generic
  function's checked body, not checked again; a trait call in it is the struct's own
  function, called directly, and a `let` that only holds the parameter is the struct too.
  A copy's call of a generic function calls that function's copy. No limit on copies is
  set: they are named by the mod's own struct types, and no struct is generic. <!-- proof: test crates/patina-db/tests/lang_core_4.rs::a_mod_s_generic_function_takes_any_struct_offering_its_trait; test crates/patina-db/tests/lang_core_4.rs::a_copy_calls_copies -->
- **The function itself stays only for a call with no struct type**: a trait value passed
  on, a `pub fn`'s entry, a function that waits (a `start` too). It is left out of the
  module when nothing calls it so. The alternative: always kept. <!-- proof: test crates/patina-db/tests/lang_core_4.rs::a_trait_value_calls_the_generic_function_itself; test crates/patina-db/tests/lang_core_4.rs::a_mod_s_generic_function_takes_any_struct_offering_its_trait; test crates/patina-db/tests/proofs_b_generics.rs::a_function_that_waits_or_is_started_keeps_the_generic_function -->
- **A function with two trait parameters has a copy only for a call that gives a struct
  for each**; another call uses the function itself. The alternative: partial copies. <!-- proof: test crates/patina-db/tests/proofs_b_generics.rs::two_trait_parameters_are_copied_only_for_a_struct_each -->
- **A trait value may be passed where the same trait is wanted** (it was P0423), so one
  generic function calls another (`twice(s)` calling `add(s)`). The alternative: refused,
  with no nested generic functions. A trait value passed to a host function stays P0423,
  in words of its own: the host needs the struct's name. <!-- proof: test crates/patina-db/tests/lang_core_4.rs::a_copy_calls_copies; test crates/patina-db/tests/lang_core_4.rs::a_trait_value_calls_the_generic_function_itself; test crates/patina-db/tests/lang_core_4.rs::a_trait_value_isn_t_passed_to_the_host; error P0423 -->
- **A unique struct isn't passed where a trait is wanted** (P0729), as the traits
  paragraph says. The alternative: moved in, each copy held to the move rules. <!-- proof: test crates/patina-db/tests/lang_core_4.rs::a_unique_struct_isn_t_passed_as_a_trait; error P0729 -->
- **A struct's own function reads its parameters, `self` among them**: a call leaves the
  value where it was, and handing one on inside is P0720. `extend` functions keep the
  move rules, since they may change things. The alternative: parameters taken, as
  before, which made a unique struct's trait function uncallable (P0706). <!-- proof: test crates/patina-db/tests/lang_core_4.rs::a_unique_struct_isn_t_passed_as_a_trait; error P0720; test crates/patina-db/tests/proofs_b_refusals.rs::extend_functions_keep_the_move_rules -->

## Counting

- `1..20` counts 1 to 20, including 20, as in Kotlin. `0 until n` counts from 0 up to but not
  including n. Count down with `3 down_to 1`, and skip with `0..100 step 10` [T4]. <!-- proof: test crates/patina-ir/tests/ranges.rs::a_for_over_every_range_counts_what_it_holds; ladder examples/scripts/04-tower-defense/waves.pta -->
- Ranges are values: `if wave in 15..20`, and `random(in: 1s..3s)`, which is seeded so
  replays match. Units work inside ranges. <!-- proof: test crates/patina-ir/tests/ranges.rs::in_asks_whether_a_value_is_in_a_range; test crates/patina-ir/tests/ranges.rs::random_draws_from_every_range; test crates/patina-ir/tests/ranges.rs::a_float_range_says_whether_its_high_end_is_in; test e2e/manifold/tests/proofs_e_caps.rs::a_saved_world_served_twice_draws_the_same; test e2e/manifold/tests/proofs_e_caps.rs::draws_and_now_replay_the_same -->
- A range lives in locals and in `in`, `for` and `random(in:)`. No range type is
  written, so a range is no parameter, field or var. `a until <the smallest int>` is
  empty; `down_to` and `step` on a float range are refused; a step worked out below 1
  fails the run at the line; a draw from `random(in: a until b)` that rounds onto `b`
  gives `a` [lang-core-1, built 2026-11-19; decided by the owner, 2026-11-20, accepting
  the provisional call]. <!-- proof: test crates/patina-ir/tests/ranges.rs::a_range_is_kept_across_a_wait; test crates/patina-ir/tests/ranges.rs::what_a_range_refuses; test crates/patina-ir/tests/ranges.rs::a_for_over_every_range_counts_what_it_holds; test crates/patina-ir/tests/ranges.rs::random_draws_from_every_range; error P0921; test crates/patina-ir/tests/proofs_b_time.rs::a_step_worked_out_below_1_fails_the_run_at_the_line; test crates/patina-db/tests/proofs_b_refusals.rs::a_range_is_no_var_field_or_parameter -->
- The hover always says whether the end is included, and the studio warns about
  `0..list.count`, which Rust developers write expecting the end to be left out: the checker's warning P0922, which the editor shows, with `0 until list.count` as its fix [built 2026-12-05]. <!-- proof: test crates/patina/tests/lsp_protocol.rs::the_core_1_syntax_hovers_goes_to_its_cases_and_formats; test crates/patina-db/tests/warnings_loops.rs::zero_to_a_lists_count_is_warned_about_with_until_as_its_fix; test crates/patina-db/tests/warnings_loops.rs::other_ranges_to_a_count_are_left_alone; error P0922 -->
- `..` before a type means "any number of these" (C12). `..` between two values is a range. <!-- proof: test crates/patina-ir/tests/variadics.rs::values_given_bare_are_the_list_inside; test crates/patina-ir/tests/variadics.rs::what_a_parameter_of_any_number_refuses; test crates/patina-ir/tests/ranges.rs::a_for_over_every_range_counts_what_it_holds -->

## Loops

- There are two loops: `for … in` and `while`, plus `break` and `continue`. There is no
  `loop`, no C-style `for` and no `repeat` [M8]. <!-- proof: test crates/patina-ir/tests/loop_exits.rs::a_range_goes_on_and_ends; test crates/patina-ir/tests/loop_exits.rs::a_while_ends_from_inside; test crates/patina-db/tests/auction_sema.rs::break_and_continue_in_loops; test crates/patina-syntax/tests/src/lib_test.rs::rejected_syntax_is_refused; test crates/patina-syntax/tests/proofs_b_syntax.rs::loop_and_repeat_are_no_statements -->
- The `name: Type` filter works in `for`: `for foe: Entity with Effects in hill.entities`
  skips anything that doesn't match. A trait in the filter is allowed, as in an `if let`:
  `for f: Freezable in things { f.freeze(5s) }` runs for the items that offer it, `f` the
  thing on each, and `for e: Entity with Freezable in …` with `e.Freezable` the thing; `if
  let f: Freezable = e` binds the thing likewise [the owner's decision, 2026-12-04]. <!-- proof: test crates/patina-db/tests/traits_with.rs::a_loops_filter_may_name_a_trait; test crates/patina-db/tests/traits_with.rs::what_a_loops_trait_filter_refuses; test e2e/manifold/tests/crossmod.rs::a_loops_filter_runs_for_the_items_that_offer_its_trait; test crates/patina-syntax/tests/gaps_parser.rs::a_for_loop_filters_by_a_type; test crates/patina-db/tests/gaps_types_with.rs::a_for_loop_runs_for_the_items_its_filter_matches; test crates/patina-db/tests/gaps_types_with.rs::what_a_loops_filter_refuses; ladder conformance/M8; error P0906; test e2e/manifold/tests/proofs_e_world.rs::a_loop_goes_over_the_list_as_it_began_and_a_filter_skips_what_does_not_match -->
- A loop goes over the list as it was when the loop started, so despawning things while
  looping over them is safe. <!-- proof: test crates/patina-ir/tests/maps.rs::a_loop_reads_the_map_it_began_with; test crates/patina-ir/tests/proofs_b_time.rs::a_loop_goes_over_the_list_as_it_was_when_it_began; test e2e/manifold/tests/proofs_e_world.rs::a_loop_goes_over_the_list_as_it_began_and_a_filter_skips_what_does_not_match -->
- `for x in [a, b]` works every item out once, in order, before the first pass. In a
  function that waits, the items are kept with the paused call
  [decided under the owner's delegation, 2026-11-11]. <!-- proof: test crates/patina-ir/tests/review_values.rs::a_loops_items_are_worked_out_before_its_first_pass -->
- `for i in a..b` counts whole numbers with both ends in; an end below the start is no
  turn [decided under the owner's delegation, 2026-11-14]. A range is also a value, takes
  a `step` and counts down (`down_to`), as Counting above says (lang-core-1); this entry
  first refused all three, which that replaced [the owner's decision, 2026-12-04]. <!-- proof: test crates/patina-ir/tests/ranges.rs::a_for_over_every_range_counts_what_it_holds; test crates/patina-db/tests/tower_defense.rs::a_range_counts_whole_numbers; test crates/patina-ir/tests/ranges.rs::a_range_is_kept_across_a_wait; test crates/patina-ir/tests/ranges.rs::what_a_range_refuses -->
- A `while` that nothing inside it can end is an error, exactly when the checker can see
  that nothing in the loop changes what its condition reads; nothing is said of any
  other loop. The studio's warning below stands beside it
  [decided under the owner's delegation, 2026-11-14]. <!-- proof: test crates/patina-db/tests/tower_defense.rs::a_loop_that_cannot_end_is_an_error; test crates/patina-db/tests/tower_defense.rs::a_loop_that_can_end_is_left_alone; error P0821; ladder examples/scripts/04-tower-defense/mistakes/t4.pta -->
- The studio warns about a `while` that never waits: the checker's warning P0890, which the editor shows, where a wait could stand [built 2026-12-05].
  It stays broad: a counting or settle-until-nothing-changes loop that never waits is
  warned about too, whatever its condition reads, and the help points to `for` [the
  owner's decision, 2026-12-05]. Fuel metering stops any loop that
  slips through, and the rest of the world keeps running. <!-- proof: test e2e/manifold/tests/freeze.rs::a_shipped_build_fails_with_its_lines; test crates/patina-db/tests/warnings_loops.rs::a_while_that_never_waits_is_warned_about; test crates/patina-db/tests/warnings_loops.rs::a_while_where_nothing_could_wait_is_left_alone; error P0890 -->

How lang-core-3 built time and events [built 2026-11-20; each call below decided by the
owner, 2026-11-20, accepting the provisional call]:
- **Rates and speeds** take any time unit: `30/min`, `5/h`, `1/d`, `10/ms`, `5m/min`. A rate
  per tick (`2/t`) is refused. <!-- proof: test crates/patina-db/tests/lang_core_3.rs::a_rate_or_a_speed_over_any_time_unit_is_kept_a_second; test crates/patina-db/tests/lang_core_3.rs::a_rate_a_minute_compiles_to_its_rate_a_second; test crates/patina-db/tests/lang_core_3.rs::a_rate_a_tick_is_refused_with_words; error P0902 -->
- **Time of day** is the type `TimeOfDay`, written `20:00`. `world.clock.now` gives it, and a
  world with no day reads `12:00`. `on dawn` and `on dusk` are heard by the world's components
  only. <!-- proof: test crates/patina-db/tests/lang_core_3.rs::a_time_of_day_is_written_from_00_00_to_23_59; test crates/patina-db/tests/lang_core_3.rs::a_moment_and_a_time_of_day_stand_in_text; test crates/patina-db/tests/lang_core_3.rs::dawn_and_dusk_are_heard_as_the_world_s_events; test e2e/manifold/tests/lang_core_3.rs::dawn_is_heard_and_the_clock_reads_the_time_of_day; test crates/patina-db/tests/proofs_b_clock.rs::a_world_with_no_day_reads_noon; test e2e/manifold/tests/proofs_e_world.rs::dawn_and_dusk_are_heard_only_by_a_worlds_components_and_the_day_is_its_declared_length -->
- **A `Moment` in text** shows as `2026-11-20 14:05 UTC` for every reader, and a `Moment?` can
  be a setting. <!-- proof: test crates/patina-db/tests/lang_core_3.rs::a_moment_and_a_time_of_day_stand_in_text; test crates/patina-db/tests/lang_core_3.rs::a_moment_setting_is_declared_with_the_moment_role -->
- **`on tick`** is a timer of one tick and is handed nothing. <!-- proof: test crates/patina-db/tests/lang_core_3.rs::on_tick_is_a_timer_of_one_tick; test crates/patina-db/tests/lang_core_3.rs::on_tick_takes_nothing; error P0506; test e2e/manifold/tests/lang_core_3.rs::on_tick_runs_each_tick_and_a_waiting_timer_skips_while_it_waits -->
- **A timer whose code waits** runs that code as a task the timer starts. The timer's runs
  skip while the task waits, and its first lines run in the task system, as a waiting
  handler's do. <!-- proof: test crates/patina-db/tests/lang_core_3.rs::a_timer_whose_code_waits_starts_it_and_skips_while_it_runs; test crates/patina-db/tests/lang_core_3.rs::a_timer_that_waits_only_through_a_call_is_a_task_too; test e2e/manifold/tests/lang_core_3.rs::on_tick_runs_each_tick_and_a_waiting_timer_skips_while_it_waits -->
- **`wait until c, at_most: t`** gives `true` or `false`. `at_most:` works on `wait until`
  and an event wait only: a time, a call or a `wait first` races a time arm instead. <!-- proof: test crates/patina-ir/tests/lang_core_3_races.rs::at_most_ends_a_wait_until_with_whether_it_came_true; test crates/patina-ir/tests/lang_core_3_races.rs::at_most_is_for_a_wait_until; error P0908; test e2e/manifold/tests/lang_core_3_events.rs::a_task_waits_for_events_and_gets_their_values -->
- **`wait first`** races any number of calls. A race checks every tick when one of its calls
  waits on something other than time. Before this, a second call arm was accepted and never
  ran. <!-- proof: test crates/patina-ir/tests/lang_core_3_races.rs::the_second_call_wins_and_the_first_is_cancelled; test crates/patina-ir/tests/lang_core_3_races.rs::a_call_that_returns_at_once_wins_and_later_calls_do_not_start; test crates/patina-ir/tests/lang_core_3_races.rs::calls_keep_their_frames_across_passes_in_either_order; test crates/patina-ir/tests/proofs_b_time.rs::a_race_over_a_call_that_waits_until_checks_every_tick -->
- **`sync` and `sync(owner)` events** reach players' machines, where a client component hears
  them. They carry plain values only (no entity or player), and a client handler of one
  can't draw. The declaration's audience is the event's: there is no per-emit audience
  (`emit … to: player`). No other audiences are built. <!-- proof: test crates/patina-db/tests/lang_core_3.rs::a_sync_event_is_declared_and_sent_to_players_machines_too; test crates/patina-db/tests/lang_core_3.rs::client_code_hears_only_sync_events; test e2e/manifold/tests/lang_core_3.rs::a_sync_event_reaches_client_code_on_a_player_s_machine; error P0853; error P0406; test crates/patina-db/tests/proofs_b_refusals.rs::a_sync_events_client_handler_cant_draw_and_an_emit_has_no_audience -->
- **`wait until c` is rechecked only when what it reads changes** when `c` reads only its
  component's own vars and settings, locals, parameters and constants, through pure
  operations: the task pauses with a watch on each part that holds them [built 2026-11-20
  (lang-core-3b), on the engine's `task_watch_same_tick`]. Any other read (a call, the clock,
  the world, another entity, a block, data, an amount or an item stack) is checked every
  tick, and so is every `wait until` against an engine without the feature. A race stays
  every tick: an `until` arm, `at_most:`, and a raced call that waits on a watched `wait
  until`. A change to any var kept in the watched part wakes the wait, costing a recheck
  and never missing a change (the engine's watches don't name a var). A condition over
  nothing that can change is checked every tick. <!-- proof: test crates/patina-db/tests/lang_core_3.rs::a_wait_until_is_watched_only_over_its_component_s_vars_and_settings; test crates/patina-db/tests/lang_core_3.rs::a_watched_wait_names_its_parts_and_any_other_is_checked_every_tick; test crates/patina-db/tests/lang_core_3.rs::without_the_engine_s_same_tick_wake_every_wait_until_is_checked_every_tick; test e2e/manifold/tests/lang_core_3.rs::a_wait_until_is_rechecked_only_when_what_it_reads_changes -->
- **`wait e` waits for** the component's own event (`wait opened`), a needed component's
  (`wait hinge.opened`), a component's on an entity value (`wait foe.Health.died`, with
  `foe: Entity with Health`), or a needed `PathFollower`'s `arrived` [built 2026-11-20
  (lang-core-3c, I4c), on the engine's `task_event_waits`]. One value comes as itself,
  several as a struct of the event's named values. An engine without the feature doesn't
  link a mod that waits for an event, and the error names the feature. <!-- proof: test crates/patina-db/tests/lang_core_3.rs::an_event_wait_gives_the_event_s_values; test crates/patina-db/tests/lang_core_3.rs::an_event_wait_pauses_on_the_event_and_reads_it_with_its_decoder; test crates/patina-db/tests/lang_core_3.rs::an_event_wait_needs_an_engine_that_wakes_a_task_on_one; test e2e/manifold/tests/lang_core_3_events.rs::a_task_waits_for_events_and_gets_their_values -->
- **The wait is optional only where the event may not come**: on an entity value, or with
  `at_most:`. For an event with no values that is a `bool`, `true` if it came. A wait on
  the component's own or a needed component's event is not optional, since the task stops
  with its entity. <!-- proof: test crates/patina-db/tests/lang_core_3.rs::an_event_wait_gives_the_event_s_values; test e2e/manifold/tests/lang_core_3_events.rs::a_task_waits_for_events_and_gets_their_values -->
- **An event arm of `wait first`** (`door.opened => …`) wins when the event comes and binds
  none of its values: `let m = wait door.moved` reads them. <!-- proof: test e2e/manifold/tests/lang_core_3_events.rs::a_task_waits_for_events_and_gets_their_values; test crates/patina-db/tests/lang_core_3.rs::an_event_wait_gives_the_event_s_values -->
- **Refused with words (P0820)**: waiting for another mod's component's event, for a host
  event other than `PathFollower.arrived`, and from a block's code, which has no entity the
  event is about. A placed thing's event (`wait listing.bought`) isn't waited for either,
  and a brain's task is refused by its hook rule (P0492).
  This refusal is O4's last part for 1.0: `wait` on another mod's `pub` event or a placed
  thing's event stays refused with P0820's words, and O4 is closed [the owner's decision,
  2026-12-04]. Handlers hear both (`on hinge.opened`, `on listing.bought`); a task that
  needs one sets a var there and waits `until` it. <!-- proof: test crates/patina-db/tests/error_codes.rs::p0820_a_wait_for_a_dependencys_event; test crates/patina-db/tests/error_codes.rs::p0820_a_wait_for_a_host_event_other_than_arrived; test crates/patina-db/tests/error_codes.rs::p0820_a_wait_in_a_blocks_code; test crates/patina-db/tests/error_codes.rs::p0820_a_wait_for_a_placed_things_event; test crates/patina-db/tests/error_codes.rs::p0492_a_brains_task_waiting_for_an_event; error P0820; error P0492; ladder conformance/T6 -->
- **An event raised before the wait began is not seen**, and a wait matches its event by
  the event's key, two arms on one event told apart by the raise's entity: none is kept
  for a wait that comes after it. <!-- proof: test e2e/manifold/tests/proofs_b_engine.rs::a_race_sees_an_event_its_call_waits_for_at_once; test e2e/manifold/tests/proofs_b_engine.rs::two_arms_on_one_event_are_told_apart_by_the_raiser -->
- **A race over a call that waits for an event looks at that call every tick**, as a race
  over a watched `wait until` does. <!-- proof: test e2e/manifold/tests/proofs_b_engine.rs::a_race_sees_an_event_its_call_waits_for_at_once -->

## Timers

- `on every 0.5s { … }` runs a block on a repeating timer for as long as the component exists.
  Every reaction starts with `on`: `on tick`, `on every`, `on dawn`, `on load` [T5]. <!-- proof: test e2e/manifold/tests/towers.rs::timers_start_apart_and_keep_time; test crates/patina-db/tests/timer_system.rs::a_due_timer_runs_and_says_its_interval -->
- The interval may come from settings (`on every 1 / fire_rate`, where one over a rate is a
  time). It is re-read after each run. <!-- proof: test e2e/manifold/tests/towers.rs::timers_start_apart_and_keep_time; test crates/patina-db/tests/timer_system.rs::a_due_timer_runs_and_says_its_interval -->
- Each timer's first run lands at a seeded point in its interval, so things built together
  don't fire together. A run that is still waiting when the next is due makes that one skip. <!-- proof: test e2e/manifold/tests/towers.rs::timers_start_apart_and_keep_time; test crates/patina-db/tests/lang_core_3.rs::a_timer_whose_code_waits_starts_it_and_skips_while_it_runs -->
- All timers share one engine schedule, and a save stores only when each runs next. <!-- proof: test e2e/manifold/tests/towers.rs::a_towers_timer_after_a_restart; test crates/patina-db/tests/timer_system.rs::what_the_engine_is_told -->
- A timer's interval is read once each run, before its code. It must be a time above
  zero: otherwise no code runs, the words are said at the interval, and the timer looks
  again a second later (a rate of zero means never, not once a second). Code that
  changes its own interval is felt at the next run. After a failed run a timer runs a
  whole interval later, not at its old place in the interval
  [decided under the owner's delegation, 2026-11-14 and 2026-11-15]. <!-- proof: test crates/patina-ir/tests/timers.rs::a_timers_interval_is_read_first_and_then_its_code_runs; test crates/patina-db/tests/timer_system.rs::an_interval_that_is_no_time_runs_no_code; test e2e/manifold/tests/towers.rs::a_timer_with_no_interval_says_so_and_tries_again; test e2e/manifold/tests/towers.rs::a_failed_shot_does_not_stop_a_tower -->
- A timer is named by its interval as written (and which one, when two are alike): a
  live edit that rewrites the interval makes a new timer, which starts; one that edits
  only the body is the same timer and keeps its time
  [decided under the owner's delegation, 2026-11-14]. <!-- proof: test e2e/manifold/tests/towers.rs::a_live_edit_reaches_the_next_shot; test crates/patina-db/tests/timer_system.rs::what_the_engine_is_told; test crates/patina-db/tests/tower_reload.rs::a_timer_added_rewritten_or_taken_out -->
- Timers are the engine's own: a timer the engine schedules, saves and runs for an
  entity's component [decided by the owner, 2026-11-15; built the same day]. The mod
  declares each timer; the engine hands a mod its due timers once a tick in one run and
  is told each one's next interval; a timer that is not due costs nothing. The seeded
  first run is the engine's. A timer away with its entity (unloaded, a player who left,
  a dormant creature) does not run, and one that came due meanwhile keeps its place in
  its interval when it is back. At a limit of the tick the mod stops and the rest of its
  due timers run the next tick; that is not a failure. Cost is told for each declared
  timer. Until this a timer was a paused call for each component; that, and its
  exception to the rule about a task cancelled before its first lines, is gone
  [decided under the owner's delegation, 2026-11-15]. <!-- proof: test crates/patina-db/tests/timer_system.rs::a_due_timer_runs_and_says_its_interval; test crates/patina-db/tests/timer_system.rs::the_timers_stop_at_one_of_the_ticks_limits; test crates/patina-db/tests/timer_system.rs::what_the_engine_is_told; test e2e/manifold/tests/catch_up.rs::a_sleeping_hive_catches_up_when_it_wakes; test e2e/manifold/tests/towers.rs::a_towers_timer_after_a_restart; test e2e/manifold/tests/auction.rs::the_house_under_load_and_its_257th_listing -->
- Per-tick work for hundreds of entities belongs in engine-backed components (PathFollower).
  `on tick` stays available, and the studio shows its cost (not built yet: there is no studio). <!-- proof: test crates/patina-db/tests/lang_core_3.rs::on_tick_is_a_timer_of_one_tick; test e2e/manifold/tests/towers.rs::the_engines_follower_walks_a_placed_path; not-built the studio showing on tick's cost -->
- `on start { … }` runs once for each entity, on its component's first tick: after a
  spawn, an add, or a live edit that adds the component or the handler. A copy a save
  restores has started already and doesn't run it again; one saved before the mod had
  `on start` runs it once when it loads. It is a timer the compiler builds on the
  engine's starting row, so it needs no engine change: its code runs on that row
  alone, and its timer is then answered the longest interval the engine keeps. A start
  that fails is undone and tried again a second later, as a timer's first run is; one
  whose component needs something still missing waits and is asked again the next
  tick. Its code may wait, as a timer's does. It is given nothing (P0506), a block has
  none (P0475: a block's cells start at its type's values), and neither has a client
  component [D5; decided under the owner's delegation, 2026-12-02]. <!-- proof: test crates/patina-db/tests/timer_system.rs::on_start_runs_on_the_starting_row_alone; test e2e/manifold/tests/d_rules.rs::the_language_rules_d1_to_d5_on_the_engine; test e2e/manifold/tests/proofs_b_engine.rs::now_runs_on_while_the_server_is_off_and_play_time_does_not; test e2e/manifold/tests/proofs_b_engine.rs::a_failed_start_is_tried_again_a_second_later; test crates/patina-db/tests/proofs_b_refusals.rs::on_start_takes_nothing_and_client_code_has_none; test crates/patina-db/tests/proofs_b_top_level.rs::a_block_has_no_on_start -->
- A world component's `on start` runs once the world's ground is loaded where its players
  arrive, never on a first tick with nothing loaded. The engine holds a world carrier's
  first timer runs (every timer's, `on start`'s included) until the chunk columns around
  the world's arrival point (its kind's `spawn`, else its terrain's) are resident, and
  loads them for it, with or without a player; a world restored from a save, already
  started, is never held. The engine and not Patina, because only the engine knows where
  a world's ground is and when it has loaded: a start that waited in Patina would have
  to poll, and could only guess what to wait for. Ground beyond those columns is the
  script's own to wait for, as anywhere [catch-ups, Circuit's GAPS.md; decided under
  the owner's delegation, 2026-12-04]. <!-- proof: test e2e/manifold/tests/catch_up.rs::a_world_starts_once_its_ground_is_loaded; test e2e/manifold/tests/catch_up.rs::a_world_nobody_entered_still_starts; test e2e/manifold/tests/proofs_b_engine.rs::a_world_restored_from_a_save_is_never_held -->

## What a request carries

- A request may carry a `Vec3`, a `BlockPos` and an `Entity` [D1; decided under the
  owner's delegation, 2026-12-02]. A `Vec3` goes as three numbers and must be finite on
  arrival; a `BlockPos` as three whole numbers inside 32 bits; either that isn't is a
  broken client, and the request is dropped with the usual warning. <!-- proof: test crates/patina-db/tests/request_places.rs::a_request_carries_a_place_and_a_thing_found_again; test crates/patina-db/tests/request_values.rs::a_place_that_is_no_place_is_dropped; test crates/patina-db/tests/request_values.rs::a_place_and_a_thing_are_their_numbers; test e2e/manifold/tests/d_rules.rs::the_language_rules_d1_to_d5_on_the_engine -->
- An entity goes as the id this connection's server gave the client for it (the
  engine's `client-ids`, rung 18 E6c), never a handle, and the server finds it again in
  the sender's view (`resolve-id`). So a client can name only what it was sent, and
  only while it still sees it. One it no longer sees is a race, not a broken client:
  the request is let go without a word. Client code holding an entity the server never
  sent sends nothing. A `with` on the value is checked as the sender's is. <!-- proof: test crates/patina-db/tests/request_places.rs::a_request_carries_a_place_and_a_thing_found_again; test crates/patina-db/tests/request_places.rs::client_code_sends_a_place_and_its_entitys_id; test crates/patina-db/tests/request_places.rs::a_with_on_the_entity_is_checked_as_the_senders_is -->
- None of the three is optional or has a default yet, and a screen sends none: its
  bindings carry no place or entity. <!-- proof: test crates/patina-db/tests/request_values.rs::a_screen_sends_no_place_or_thing; test crates/patina-db/tests/proofs_b_refusals.rs::an_optional_or_defaulted_place_or_entity_in_a_request_is_refused -->

## What client code reads

- `me.has_screen_open(@s)` in client code asks this machine whether it has the screen
  open: one the server opened for its player or one client code opened here, as the
  engine's client-only `screens.is-open-local` answers. It was refused (P0854, "the
  server's") while client code could already open and close screens; a game kept its
  own yes or no beside its toggle, wrong for a press once anything else closed the
  screen (Circuit's `shop_shown`) [decided under the owner's delegation, 2026-12-04].
  The same name, not a new one: in client code, `me` is this machine's player and
  `open_screen` and `close_screen` already act here. Server code's `has_screen_open`
  is unchanged (the server's record of what it opened). <!-- proof: test crates/patina-db/tests/items_screens.rs::client_code_asks_whether_this_machine_has_a_screen_open; test e2e/manifold/tests/screens_text.rs::client_code_asks_whether_its_machine_has_a_screen_open -->
- The pointer over any screen counts as over the UI, not the game's view: a non-modal
  screen (a docked side panel) takes the pointer over itself, so `pointer.over_view`
  is false there and a click there reaches no game action; keys, the pad and the cursor
  the game asked for stay the game's [D9; the owner's decision, 2026-12-04]. The
  engine's: a context of its own (`manifold:ui.screen`) on the input stack while a
  non-modal screen is open; nothing changes in a script. <!-- proof: test e2e/manifold/tests/proofs_r7_3_screens.rs::a_non_modal_screens_pointer_is_over_the_ui_not_the_view -->

- `entity.position` in client code is where the entity is drawn this frame, read from
  the model's root the engine posed for the frame, so code that draws beside an entity
  meets it exactly and moves as smoothly as the picture [D2; decided under the owner's
  delegation, 2026-12-02]. The server's place, a tick behind and unsmoothed, is not
  offered to client code: there would be two `position`s. <!-- proof: test crates/patina-db/tests/client_reads.rs::client_code_reads_the_drawn_place_and_a_needs_settings; test e2e/manifold/tests/d_rules.rs::the_language_rules_d1_to_d5_on_the_engine -->
- An entity the machine doesn't draw (out of view, or with no model) has no place:
  reading one ends that entity's run for the frame, quietly, as `me` before a body and
  a `sync(owner)` var on another machine do. A model-less entity's place waits for the
  engine to offer a client read of its interpolated transform. <!-- proof: test crates/patina-db/tests/client_reads.rs::client_code_reads_the_drawn_place_and_a_needs_settings -->
- Client code reads the synced vars and settings of its world's, realm's and
  experience's components (`world.Board.playing`) and of a component on an entity it
  holds (`tower.Part.reach`) [D3; decided under the owner's delegation, 2026-12-02].
  The read is of what this machine holds, through the engine's client
  `component-reads`; its carriers are told apart by the engine's
  `manifold:scope-carrier` marker, which the engine now lets guests read (a one-line
  engine change, on its own branch). A part the machine doesn't hold ends the entity's
  run quietly, the rule `me` and `sync(owner)` already follow, so `tower.Part.reach`
  needs no `?`. The read is plain, not an optional view as `me.Wand` is: the entity is
  one the code holds, and its absence is the race of a frame, not a case to handle.
  Another mod's component waits (P0909): a part's key there is the other mod's. <!-- proof: test crates/patina-db/tests/client_remote_reads.rs::client_code_reads_its_worlds_component_and_another_entitys; test crates/patina-db/tests/client_remote_reads.rs::no_carrier_yet_ends_the_frame_quietly; test e2e/manifold/tests/d_rules.rs::the_language_rules_d1_to_d5_on_the_engine; error P0909 -->
- Client code reads the settings of what it needs, as it reads its own: settings are
  the data's, the same on every machine. Their part goes to clients only when some
  client code of the mod reads them, so a mod that doesn't pays nothing [D2; decided
  under the owner's delegation, 2026-12-02]. Server code reads another component's
  settings as it reads its vars: a needed component's directly (`turret.reach`) [C3;
  the owner's decision, 2026-12-04]. <!-- proof: test crates/patina-db/tests/client_reads.rs::client_code_reads_the_drawn_place_and_a_needs_settings; test crates/patina-db/tests/client_reads.rs::server_code_reads_a_needed_components_settings_as_its_vars -->

## Functions and constants at the top of a file

- A file may declare `fn` and `let` at its top, beside its items. Any of the mod's code
  calls such a function and reads such a constant by its bare name, from any file: a
  component's, a struct's, an `extend`'s, a block's, an item's, editor code and another
  top-level function. Shared helpers no longer have to live in `extend Vec3` [D4; decided
  under the owner's delegation, 2026-12-02]. <!-- proof: test crates/patina-db/tests/top_level.rs::a_top_level_function_and_constant_run_from_any_file; test e2e/manifold/tests/d_rules.rs::the_language_rules_d1_to_d5_on_the_engine; test crates/patina-db/tests/proofs_b_top_level.rs::an_extends_function_calls_a_top_level_function; test crates/patina-db/tests/proofs_b_top_level.rs::a_blocks_code_calls_a_top_level_function; test crates/patina-db/tests/proofs_b_top_level.rs::an_item_and_editor_code_call_a_top_level_function -->
- The closest name wins: a local, then the component's (or struct's) own member, then
  the top of the files, then a function of the entity (`play_sound`). A top-level
  function may not take the name of one of the language's own (`min`, `max`, `random`,
  `now`, `print`, `round`, …): that is P0420 where it is declared, as is a name two
  files declare at their tops, or one file twice. <!-- proof: test crates/patina-db/tests/top_level.rs::a_components_own_name_is_closer_than_the_top_of_the_file; test crates/patina-db/tests/top_level.rs::refused_top_level_declarations; error P0420; test crates/patina-db/tests/proofs_b_top_level.rs::a_local_wins_and_an_entitys_function_comes_last -->
- A top-level function only computes: it has no `self` and no `entity`, and it can't
  wait (P0815). Client code may call one that only computes, as it calls a struct's. <!-- proof: test crates/patina-db/tests/top_level.rs::refused_top_level_declarations; error P0815; test crates/patina-db/tests/proofs_b_top_level.rs::client_code_calls_a_top_level_function -->
- A top-level constant is a value written out, worked out when the mod is built: a
  number with its unit, a word, a yes or no, an asset or an enum case. A list, a slider
  range or a placed thing is a component's setting (P0419). Its name is lowercase, as
  every value's is [C8]. It is not a setting: no data file changes it. <!-- proof: test crates/patina-db/tests/top_level.rs::a_top_level_function_and_constant_run_from_any_file; test crates/patina-db/tests/top_level.rs::refused_top_level_declarations; error P0419; test crates/patina-db/tests/proofs_b_top_level.rs::a_top_level_constants_name_is_lowercase; test crates/patina-db/tests/proofs_b_top_level.rs::a_top_level_constant_is_no_setting; test crates/patina-db/tests/audit_values.rs::a_constant_at_the_top_that_is_worked_out_is_p0419 -->
- Neither is offered to other mods yet: `pub` (or `internal`) on one is P0419. A mod
  shares helpers through a `pub` component's functions until a design says how a top-level
  function crosses mods. <!-- proof: test crates/patina-db/tests/top_level.rs::refused_top_level_declarations; error P0419; test crates/patina-db/tests/proofs_b_top_level.rs::internal_on_a_top_level_item_is_refused; test crates/patina-db/tests/proofs_b_refusals.rs::pub_or_internal_on_a_top_level_constant_is_refused; test crates/patina-syntax/tests/proofs_b_syntax.rs::pub_and_internal_on_a_top_level_item_are_read; error P0419 -->

## Blocks

- `block Name { }` declares behaviour for a type of block. One script serves every block
  of that type and costs nothing until something happens to one. Inside it, `block` is the
  block this run is about (`block.position`), as `entity` is in components. Settings
  belong to the type: their values live in the block's definition
  (`settings: { … }`), checked against the script's ranges and falling back to its
  defaults, and data patches can change them. Looks, light, sounds and drops stay data in
  the block's definition. Blocks are not entities [B1]. <!-- proof: ladder examples/scripts/06-crops/nightbloom.pta; test crates/patina-db/tests/blocks_check.rs::a_definitions_settings_are_the_scripts; test crates/patina-db/tests/blocks_backend.rs::a_blocks_setting_is_read_from_its_kind; test e2e/manifold/tests/crops.rs::a_setting_changed_in_data_reaches_the_built_script; test crates/patina-db/tests/blocks_check.rs::what_a_block_cant_have; error P0461; error P0462; error P0465 -->
- A block's state is declared in its definition (`properties` in the `.block.ron`), where
  its models, collision and light already switch on it; blocks with no script use the same
  properties. Scripts read and change them as `block.stage`, typed from the definition
  (`0..4`), and the checker keeps them in range. A `var` inside a `block` is an error whose
  quick fix adds the property to the definition. The engine allows 256 values per property
  and 4,096 combinations per block type [B2]. A state's model, light and loot table switch
  on its properties too, in the definition (the engine's E6, in bulk-12; the compiler
  checks their `when`s since blocks-e6, below). <!-- proof: test crates/patina-db/tests/blocks_check.rs::a_var_in_a_block_belongs_in_its_definition; error P0455; ladder examples/scripts/06-crops/mistakes/b2.pta; test crates/patina-db/tests/blocks_backend.rs::a_property_is_read_and_set_through_its_slot; test crates/patina-db/tests/blocks_check.rs::a_write_that_could_leave_the_range_is_said_there; test e2e/manifold/tests/proofs_f_blocks.rs::a_property_takes_256_values_at_most; test e2e/manifold/tests/proofs_f_blocks.rs::a_type_takes_4096_combinations_at_most -->
- The compiler reads four fields of a block's definition: `name`, `properties`,
  `settings` and `traits`, and of `states` and the model's parts only each `when` and a
  state's loot table (blocks-e6). Every other field is the engine's to check. The definition is
  found by the type's name in snake case (`block Nightbloom` is `…:nightbloom`) among the
  mod's definitions (`data/declarations/blocks.ron`). A block's settings are read from
  its type when it runs, once for a batch of runs, so a data patch reaches the running
  script; only a timer's interval is fixed at load (below)
  [decided under the owner's delegation, 2026-11-15 and 2026-11-16]. <!-- proof: test crates/patina-db/tests/blocks_check.rs::modifiers_and_definitions; error P0453; test crates/patina-manifold/tests/src/block_defs_test.rs::every_kind_settings_and_traits; test crates/patina-db/tests/blocks_backend.rs::a_blocks_setting_is_read_from_its_kind; test e2e/manifold/tests/crops.rs::a_setting_changed_in_data_reaches_the_built_script; test crates/patina/tests/audit_blocks_list.rs::a_list_that_names_no_path_is_a_warning; test crates/patina/tests/audit_blocks_list.rs::a_definition_with_no_name_is_a_warning -->
- `block.stage = …` and `block.stage += …` are the mod's own edits of its own cell, made as
  the mod: the use, timer or call that caused the run has already passed the engine. A
  write the engine refuses fails the run in the engine's words, since a property write
  has no `fails`. Writing a property its current value is no edit. A mod that changes a
  block's properties needs `build.state` in its `uses`
  [decided under the owner's delegation, 2026-11-15 and 2026-11-16]. <!-- proof: test crates/patina-db/tests/blocks_backend.rs::a_property_is_read_and_set_through_its_slot; test crates/patina-db/tests/blocks_backend.rs::a_property_set_outside_its_range_fails_in_words; test crates/patina-db/tests/permissions.rs::a_block_write_needs_build_state; test e2e/manifold/tests/beltworks.rs::a_mod_without_build_state_is_refused_at_the_line -->
- The range pass keeps each property and each whole-number local to an interval through a
  block's code: constants, settings with a literal default, `+ - * div % min max` and
  `random(in:)` are followed, a comparison narrows its branches, and a call that can edit
  blocks forgets what was known. A write that could leave the range, and a comparison
  with a value outside it, are errors with words (b1)
  [decided under the owner's delegation, 2026-11-15]. <!-- proof: test crates/patina-db/tests/blocks_check.rs::a_property_is_kept_in_its_range; test crates/patina-db/tests/blocks_check.rs::a_write_that_could_leave_the_range_is_said_there; test crates/patina-db/tests/blocks_check.rs::a_comparison_that_can_never_hold_is_said_at_its_number; test crates/patina-db/tests/blocks_check.rs::a_break_forgets_what_was_known_and_asking_does_not; error P0474; error P0473; ladder examples/scripts/06-crops/mistakes/b1.pta -->
- A block that `needs` a component gets one of the engine's block components on its cell:
  typed data stored beside the chunk's blocks, saved, synced by changed elements, up to
  64 KB, with an audience and an undo choice. Only blocks that need one pay for one. It is
  the same `component` as on entities; the compiler writes the engine's declaration. A
  component that uses `entity.` can't be needed by a block. Unique contents drop at the
  spot when the block breaks unless `on broken` moves them. Blocks get no automatic
  entity; one that wants a body spawns an entity and links it [B3]. The undo choice
  follows what the component keeps, and no script writes it: an editor's revert brings
  back the record of one that keeps only plain vars (`undo: Include`, the engine's
  default, written out in the declaration), never that of one keeping coins or items
  (`undo: Exclude`), whose cells the engine keeps out of undo as it keeps every
  container's contents, so a revert can't bring back rows whose items dropped [built
  2026-12-05, r5/blocks]. The choice stays derived from what the component keeps, with
  no syntax for a script to write it [the owner's decision, 2026-12-05]. <!-- proof: test crates/patina-db/tests/blocks_1b.rs::a_component_a_block_needs_is_declared_on_its_cells; test crates/patina-db/tests/blocks_1b.rs::a_component_kept_on_a_cell_runs_only_when_its_block_calls_it; test e2e/manifold/tests/crops.rs::a_needed_component_is_kept_on_the_cell; test e2e/manifold/tests/crops.rs::a_broken_jar_gives_part_of_what_it_held_and_drops_the_rest; error P0465; test crates/patina-db/tests/blocks_1b.rs::a_cell_component_holding_items_is_kept_out_of_undo; test e2e/manifold/tests/crops.rs::a_cell_component_holding_items_is_kept_out_of_undo -->
- Block timers are `on every` in four forms [B4]:
  - `on every 2s`: exactly, each block offset by a hash of its position (nothing stored).
  - `on every ~8min`: the same small chance on every tick, averaging 8 min. The spread
    follows from that (half the waits under 0.7 of the average, 1 in 20 over 3 times it).
  - `on every 20t, chance: 0.05`: the same thing counted in steps.
  - `on every 6min..10min`: a random wait in a range. It stores a due time per block, and
    the studio shows that cost on blocks. (Not built yet: the studio.) <!-- proof: test crates/patina-syntax/tests/blocks_syntax.rs::every_takes_the_four_forms_of_b4; test crates/patina-ir/tests/blocks_lower.rs::a_block_timer_is_worked_out_from_its_numbers_and_settings; test e2e/manifold/tests/crops.rs::a_bloom_grows_at_night_near_water; test e2e/manifold/tests/proofs_r7_3_blocks.rs::an_exact_timer_runs_each_block_on_its_positions_phase; test e2e/manifold/tests/proofs_r7_3_blocks.rs::a_tilde_timer_is_one_shared_timer_whose_waits_spread_as_a_chance_each_tick; test e2e/manifold/tests/proofs_r7_3_blocks.rs::a_range_timer_draws_each_blocks_wait_in_its_range; not-built the studio showing a range timer's cost on blocks -->
- Because a `~` or `chance:` timer's chance never changes, a chunk's blocks of one type
  share one timer: the engine draws the group's next moment ahead, sleeps until it, runs
  one random block and draws again (placing or breaking a block redraws). Nothing is spent
  between runs and nothing is stored per block. A chance written as an `if` inside the
  handler runs every roll, so the studio offers to move it into the header [B4]. <!-- proof: test crates/patina-db/tests/blocks_check.rs::a_chance_written_as_an_if_is_moved_into_the_timers_header; error P0518; test e2e/manifold/tests/proofs_r7_3_blocks.rs::a_tilde_timer_is_one_shared_timer_whose_waits_spread_as_a_chance_each_tick -->
- Timer intervals and chances use settings only, randomness comes from the world seed,
  and block timers run while the chunk is loaded [B4]. <!-- proof: test crates/patina-db/tests/blocks_check.rs::what_a_block_cant_have; error P0471; test e2e/manifold/tests/proofs_r7_3_blocks.rs::a_blocks_timer_phase_comes_from_the_world_seed; test e2e/manifold/tests/proofs_r8_harness_blocks.rs::a_block_timer_stands_still_while_its_chunk_is_unloaded -->
- Built for blocks in all four forms. A `~` or `chance:` timer is a block's; a
  component's timer runs exactly and refuses them (P0451) [decided under the owner's
  delegation, 2026-11-15 and 2026-11-16]. A block timer's interval that is a setting, or
  a setting times or over a number (`~grow_time`, `grow_time / 2`, `stages * 20t`),
  follows the setting: the engine re-reads it when a data patch or a live edit changes
  it. Any other use of a setting is worked out when the mod loads, and the build warns
  (P0446). A block timer may count in ticks (`on every 20t`), a whole count of at least
  one [built 2026-11-20, blocks-1b, below]. <!-- proof: test crates/patina-db/tests/blocks_1b.rs::an_interval_of_a_setting_follows_it; test crates/patina-db/tests/blocks_1b.rs::a_setting_used_another_way_is_worked_out_at_load_and_said; test crates/patina-db/tests/blocks_1b.rs::a_block_timer_in_ticks_is_the_engines_count_of_ticks; test crates/patina-manifold/tests/declarations.rs::a_components_timer_runs_exactly; test e2e/manifold/tests/crops.rs::a_timer_in_ticks_runs_every_so_many_ticks; error P0451; error P0446 -->
- A failed run of a block is undone alone. The engine hands a mod one tick's runs of a
  timer (or a type's catch-ups) as one record; each cell runs in a nested run of its own,
  marked with the engine's `handled-parts`, so a cell that fails is undone and named by
  itself and the record's other cells run. The script feed says a repeated failure once,
  with a count, as for entity timers [2026-11-16; built 2026-11-20 (blocks-1, the engine's
  D06)]. <!-- proof: test e2e/manifold/tests/crops.rs::a_failing_cell_is_undone_alone; test crates/patina-db/tests/blocks_backend.rs::a_timers_cells_each_run_alone -->
- Engine note: a handler that opens with a check reading only the world
  (`if !world.clock.is_night { return }`) can be checked once per type, with its timer
  paused while the check is false. The compiler notices such a check: a block timer
  whose code's first statement is `if … { return }`, with no `else`, reading only the
  world's own values (a `host let` on `world`, or on a scope of it such as its clock),
  values written out, `!`, `&&`, `||`, `min`, `max` and comparisons. The check is made a
  function of its own, asked once for each world a timer record's cells are in (the
  check reads the run's world), and the cells of a world where it returns run nothing;
  each cell that goes on reads it again in its own code [built 2026-12-05, r5/blocks].
  Where the check returns, the type's timer is held in that world only (owner,
  2026-12-05): the block system calls the engine's `block-ticks.pause-in` for the timer
  and the world, and the engine runs none of its blocks there. When some would have run,
  the engine tells the mod (host event `BlockTimerHeld`, once a tick per timer and
  world, never while the game is paused), and the block system asks the check again in
  that world, reading no block; once it goes on, `resume-in` lets the timer run there
  again, its blocks drawn afresh from the tick before. A random-wait timer
  (`on every 6min..10min`) keeps a due per block and is not held: its check is asked for
  each record. A code reload lets every held timer run, and the new code asks its own
  check; a replay checkpoint carries the held worlds. On an engine without block-timer
  guards (`block_timer_guards`) the check is asked for each record, as before
  [built 2026-12-05, r6/block-pause]. <!-- proof: test crates/patina-db/tests/blocks_backend.rs::a_world_check_is_asked_once_for_each_world_in_a_record; test crates/patina-db/tests/blocks_backend.rs::only_an_opening_check_of_the_world_is_made_a_check; test e2e/manifold/tests/crops.rs::a_world_check_stops_a_types_cells_at_night; test crates/patina-db/tests/blocks_backend.rs::a_world_check_holds_the_timer_in_a_world_where_it_returns; test crates/patina-db/tests/blocks_backend.rs::a_held_timer_runs_again_once_its_check_goes_on; test crates/patina-db/tests/blocks_backend.rs::only_a_checked_timer_that_is_not_a_range_is_held; test e2e/manifold/tests/crops.rs::a_world_check_holds_the_types_timer_while_it_returns -->
- `on catch_up(missed: int, away: time)` runs once per block when its chunk loads, as part
  of loading on the server, before anyone sees the chunk. `missed` is drawn for each block
  from the world seed using its timer's chance (exact timers get the exact count, range
  timers an estimate); `away` is the time unloaded. A handler takes either or both. One
  call whatever the time away, so the engine needs no cap; the handler decides how far
  back counts. Blocks with no handler stand still while unloaded [B5]. In this compiler
  `missed` is the count of the block's one timer: with no timer, or with several, it is
  refused with words [decided under the owner's delegation, 2026-11-15]. <!-- proof: test crates/patina-db/tests/blocks_backend.rs::a_catch_up_hears_its_timers_missed_runs; test crates/patina-ir/tests/blocks_lower.rs::a_bloom_catches_up_half_the_runs_it_missed; test e2e/manifold/tests/crops.rs::a_bloom_catches_up; test crates/patina-db/tests/blocks_check.rs::what_a_block_cant_have; error P0459 -->
- A block's `on use(player: Player)` runs only for a block whose definition gives it
  `manifold:usable` in `traits`, in any state. A block with `on use` whose definition
  lacks it gets a warning, until the engine makes a type usable when a mod hears its use
  [decided under the owner's delegation, 2026-11-15]. <!-- proof: test crates/patina-db/tests/blocks_check.rs::use_needs_the_usable_trait; error P0460; test crates/patina-db/tests/blocks_backend.rs::a_use_runs_the_used_types_handler -->
- Missed runs count play time. An experience can count time with the server off through
  one capped world setting, shared with offline creatures. No `wait` inside `catch_up`;
  edits into unloaded neighbours fail cleanly. Components get the same event when their
  entity reloads [B5]. <!-- proof: test e2e/manifold/tests/catch_up.rs::a_hive_catches_up_after_the_server_was_off; test e2e/manifold/tests/catch_up.rs::a_sleeping_hive_catches_up_when_it_wakes; test e2e/manifold/tests/catch_up.rs::a_hive_on_a_players_body_catches_up_when_they_rejoin; test crates/patina-db/tests/blocks_check.rs::a_components_catch_up_counts_one_timer_and_doesnt_wait; error P0885; test e2e/manifold/tests/proofs_r7_3_blocks.rs::a_catch_ups_edit_into_an_unloaded_cell_fails_cleanly_and_server_off_time_is_capped -->
- Reading the world: `world.block_at(pos) -> Block?` (`none` if the chunk isn't loaded),
  `world.is_empty`, `block.near`, answered from chunk data. Positions are `BlockPos` with
  `above`, `below`, `north` and the rest, and `+ offset` [B6]. <!-- proof: ladder examples/scripts/06-crops/nightbloom.pta; test crates/patina-db/tests/blocks_backend.rs::near_asks_the_engine_once_and_stops_at_the_first; test crates/patina-ir/tests/blocks_lower.rs::a_grown_bloom_spreads_only_onto_grass; test crates/patina-db/tests/proofs_c_blocks.rs::block_at_is_none_where_the_chunk_isnt_loaded -->
- `world.block_at(p)` gives the cell's type, through this tick's drafts; `== @kind`
  compares types, so grass in any state is grass. `world.block_at(p, as: @kind)` reads a
  cell's properties as that type's (blocks-1, below). `world.is_empty(p)` is air through
  drafts, and an unloaded cell is not empty.
  `block.near(@kind, within: n)` looks in the cube of side 2n+1 around the block, the block
  left out, with `n` from 1 to 16. `random(in: a..b)` gives a whole number with both ends
  in, keyed by the run's subject, the call's place, the mod and the run's draws so far, so
  replays match and two mods never share draws. `random_offset(within: n)` is uniform over
  the cube, (0, 0, 0) included. `world.clock.is_night` is false in a world with no day
  [decided under the owner's delegation, 2026-11-15]. <!-- proof: test crates/patina-ir/tests/blocks_lower.rs::a_grown_bloom_spreads_only_onto_grass; test crates/patina-db/tests/blocks_backend.rs::a_block_read_as_a_type_reads_its_properties_through_the_types_slot; test crates/patina-db/tests/blocks_check.rs::near_looks_a_fixed_distance_from_1_to_16; error P0476; test crates/patina-db/tests/proofs_c_blocks.rs::draws_are_keyed_by_the_subject_the_place_and_the_draws_so_far; test crates/patina-db/tests/proofs_c_blocks.rs::random_offset_includes_the_blocks_own_place; test crates/patina-db/tests/proofs_c_blocks.rs::a_world_with_no_day_is_never_night; test e2e/manifold/tests/proofs_e_blocks.rs::block_at_and_count_read_this_ticks_edits -->
- `world.set_block(spot, to: @kind)` labels its second argument, as every call does after
  the first [decided under the owner's delegation, 2026-11-15]. <!-- proof: ladder examples/scripts/06-crops/nightbloom.pta; test crates/patina-db/tests/proofs_c_blocks.rs::set_block_names_its_second_argument; error P0315 -->
- Editing goes through the engine's one transaction system. `set_block` and `break_block`
  are checked at the call and `fail EditError` (`.unloaded`, `.protected(reason)`,
  `.busy`). An edit that passes is drafted: this run and every later run this tick see it,
  and all of a run's drafts apply as one engine transaction at the tick's edit step, with
  undo records and the change log. A failed run's drafts are dropped. `world.can_edit(pos,
  by:)` asks without editing; `wait world.fill(area, with: @kind)` is for edits that span
  ticks: it fills an `Area`, gives the count of cells it changed, and fails `FillError`
  [B6; the `Area` and the count with `fails` decided by the owner, 2026-11-20; built
  2026-11-20, world-fill, below]. <!-- proof: test crates/patina-db/tests/blocks_backend.rs::break_block_breaks_as_the_run_and_its_refusals_reach_the_script; test e2e/manifold/tests/crops.rs::a_spread_into_a_claim_is_left_alone; test crates/patina-db/tests/blocks_backend.rs::can_edit_asks_as_the_run_or_as_by; test e2e/manifold/tests/crops.rs::a_failing_cell_is_undone_alone; test crates/patina-db/tests/world_fill.rs::a_fill_is_waited_and_its_failure_handled; test e2e/manifold/tests/crops.rs::a_fill_is_waited_for_and_gives_its_count -->
- Since 2026-11-16 the engine checks at the call everything that could refuse a run's
  edit later, and applies the run's edits with the run, before its component writes
  stand, with no review queue. A later run this tick may build on an earlier run's edit:
  a pick and a growth of one bloom in one tick both succeed, and the later value stands.
  `.busy` means only a chunk still applying an earlier large edit, a water queue full for
  this tick, or a cell held by a run that has not finished. A cell that went A to B to A
  in one tick makes no event [decided under the owner's delegation with the
  blocks-for-rung-11 engine spec, 2026-11-15 and 2026-11-16]. <!-- proof: test e2e/manifold/tests/crops.rs::a_pick_and_a_growth_in_one_tick; test e2e/manifold/tests/proofs_r7_3_blocks.rs::a_cell_going_a_to_b_to_a_in_one_tick_makes_no_event; test e2e/manifold/tests/proofs_r7_3_blocks.rs::busy_is_a_chunk_still_applying_an_earlier_edit; test e2e/manifold/tests/proofs_r8_harness_blocks.rs::an_edit_that_would_wake_water_is_busy_while_the_intake_is_full; test e2e/manifold/tests/proofs_r8_harness_blocks.rs::an_edit_of_a_cell_a_run_holds_is_busy_until_it_lets_go -->
- A run a player caused (`use`, `request`) is checked as that player, so a script can't
  launder an edit past a claim. Runs nobody caused are checked as the experience, and
  protections can treat them separately [B6]. Built (r7/run-actor, 2026-12-05): a
  request's run edits as its sender and an entity's use as its user, as a block's did
  already, and a call such a run (or a call it started) `start`s keeps the player at
  its stack's bottom, found again by their durable id each time it goes on: its edits
  act as them, and a player who has left since is asked for by no connection, which
  the engine refuses, never as the mod. The build asks for `build.act-as-player`, and
  `build.edit` for an edit that changes cells (lent to the player), at the first edit a
  player's run can reach (P0445). Decided by the owner (Q33 to Q36, 2026-12-05) and built
  (r8/run-actor): a paused task of a player who has left still acts as them, and the
  engine refuses its edits (`actor-unknown`); it never falls back to the mod [Q33]. A
  call into another mod's function (a `pub fn`, a trait's function, an item's, a
  struct's `acts` function, or one on each thing of a list) runs under the callee mod's
  permissions, and the player whose run it is follows the call: the caller carries them
  to the engine (`calls.carry-player`) and the callee's entries take them
  (`calls.run-player`), so its edits are checked as that player, lent by the callee and
  bounded by its own grant [Q34, Q38]. A call of the mod's own component on another
  entity is not a call into another mod: it runs inside the caller's run, and a mod
  that makes no other carries no player (r9/calls). A function another mod can call is
  a player's run for P0445. A touch's run is the toucher's, a gift's the giver's, and a press's (plain
  or predicted, a component's or an item's) the presser's [Q35]. Once a release of a
  mod declares the player's frame (its shape ledger's `-patina-run-player` row, which
  `patina publish` records), every later release keeps declaring it and reading it off
  a paused task's stack, one that dropped its edits too, so no paused task is lost
  [Q36]. <!-- proof: test crates/patina-db/tests/blocks_backend.rs::set_block_acts_as_whoever_caused_the_run; test e2e/manifold/tests/crops.rs::a_spread_into_a_claim_is_left_alone; test crates/patina-db/tests/run_player.rs::a_requests_edit_acts_as_its_sender; test crates/patina-db/tests/run_player.rs::a_call_a_use_starts_keeps_its_player_and_edits_as_them_found_again; test crates/patina-db/tests/run_player.rs::a_call_a_request_starts_keeps_its_sender_and_one_that_keeps_nobody_acts_as_the_mod; test e2e/manifold/tests/proofs_f_fills.rs::a_requests_own_edit_acts_as_its_player; test crates/patina-db/tests/permissions.rs::an_edit_a_players_run_reaches_asks_to_act_as_them; test crates/patina-db/tests/permissions.rs::a_call_a_players_run_starts_asks_too_and_a_timers_edit_doesnt; test crates/patina-db/tests/run_player.rs::q34_a_function_another_mod_calls_edits_as_the_player_the_call_carries; test crates/patina-db/tests/run_player.rs::q34_a_call_into_another_mod_carries_the_run_player_before_it; test e2e/manifold/tests/proofs_r8_run_actor.rs::a_callees_edit_acts_as_the_player_whose_run_called_it; test e2e/manifold/tests/proofs_r8_run_actor.rs::a_task_the_callee_starts_keeps_the_player_and_is_refused_once_they_left; test crates/patina-db/tests/run_player.rs::q35_a_touchs_edit_acts_as_the_player_who_touched; test crates/patina-db/tests/run_player.rs::q35_a_gifts_edit_acts_as_the_player_who_gave; test crates/patina-db/tests/run_player.rs::q35_a_plain_presss_edit_acts_as_the_presser; test crates/patina-db/tests/run_player.rs::q35_a_predicted_presss_server_edit_acts_as_the_presser; test crates/patina-db/tests/run_player.rs::q36_a_release_that_drops_its_edits_keeps_declaring_the_player_frame; test crates/patina-db/tests/items_behaviour.rs::a_plain_item_presss_edit_acts_as_the_presser; test crates/patina-db/tests/run_player.rs::a_mod_that_calls_only_its_own_components_keeps_no_player_and_all_32_frames -->
- **Superseded in part on 2026-11-16 (the entry's end says how).** Engine changes for B6: everything the engine knows natively (permission nodes, protections,
  residency, locks) answers script edits at the call, and script edits apply first at the
  edit step. A refusal from a custom reviewer mod can arrive a tick late, as a refused
  result for the run; every other refusal arrives at the call. The language shows a late
  refusal only as a diagnostic on the run, with no handler to react to it [B6, amended
  2026-11-08 with the world-queries engine spec, to avoid re-entrant calls into other
  mods; the diagnostic agreed with the script-host-access engine spec]. Superseded
  2026-11-16: a run's own edits and item ops are not queued, so no reviewer sees them and
  no late refusal arrives. Every *queued* transaction is still reviewed (the bullet above). <!-- proof: test crates/patina-db/tests/blocks_backend.rs::break_block_breaks_as_the_run_and_its_refusals_reach_the_script; no-code a reviewer mod is the engine's: nothing in the compiler reviews, and a Patina mod can't be one -->
- Making items rides on the engine's items system (named sources and sinks, balanced
  transactions, the ledger, drop policies) [B7]:
  - `ItemStack.mint(kind, count:, reason:)` is the rule source, keyed by the experience
    and the reason. Its reason must be fixed text, a literal or a setting (P0467); an
    amount's `mint` takes any `string` reason [corrected to the compiler, 2026-11-20].
  - `Loot.roll(table)` gives stacks from a data loot table, logged under that table. It is
    a `for` loop's list (`for stack in Loot.roll(@game:chest) { … }`, blocks-1b, below),
    or kept as a local list of unique stacks (`let drops = Loot.roll(…)`; built
    2026-12-01, below).
  - `player.receive(stack)` follows the experience's delivery rule for script rewards
    (default: inventory, overflow at the feet). `inventory.give(stack) fails .full` and
    `world.drop(stack, at:)` are the explicit forms; `stack.burn(reason)` is a named sink.
  - A new stack the full ground can't take is not made, and logged. A run's item changes
    are part of its one engine transaction, so they always balance.
  - Built 2026-11-16: `player.receive(stack)` puts the stack in the bag, what doesn't fit
    on the ground at the player's feet, and what the ground refuses in custody the player
    claims at their next login (all of it, for a player who is not here). It never fails
    for room; it needs the bag's Deposit right. `ItemStack.mint` of 0 gives none without
    asking the engine [decided under the owner's delegation, 2026-11-15 and 2026-11-16]. <!-- proof: test crates/patina-db/tests/blocks_backend.rs::a_draw_a_mint_and_a_burn_link_onto_the_engine; test crates/patina-db/tests/blocks_backend.rs::a_gift_goes_by_the_delivery_rule; test crates/patina-db/tests/blocks_backend.rs::a_reward_is_received_and_nothing_is_no_call; test e2e/manifold/tests/crops.rs::picking_a_grown_bloom_gives_petals; test e2e/manifold/tests/crops.rs::petals_overflow_at_the_feet; test crates/patina-db/tests/blocks_check.rs::what_a_block_cant_have; error P0467; test crates/patina-db/tests/blocks_1b.rs::a_roll_is_a_loops_list_whose_turns_each_hand_on_a_stack; test e2e/manifold/tests/proofs_r7_3_blocks.rs::a_full_bag_fails_a_give_and_custody_waits_for_the_next_login -->
- A block can start tasks and `wait`: the task is owned by its cell, saved with its
  chunk, waits while the chunk is away as an entity's task does while its entity is, and
  is cancelled when the cell stops being that type (its `defer`s run, with `block`
  unreadable). A chunk keeps at most 256 tasks and 1 MiB of them; the next start fails
  the run in words. `emit` in a block raises the event on its cell, heard the next tick by
  its type's own handlers; a block hears only events raised on its own cells
  [decided under the owner's delegation with the blocks-for-rung-11 engine spec,
  2026-11-15]. <!-- proof: test crates/patina-db/tests/blocks_backend.rs::freezing_a_conveyor_sets_its_cell_and_its_thaw_waits_on_the_cell; test crates/patina-ir/tests/blocks_lower.rs::a_belt_freezes_and_thaws_by_itself; test crates/patina-db/tests/blocks_backend.rs::a_blocks_own_event_is_heard_on_its_cell; test crates/patina-db/tests/blocks_check.rs::a_block_hears_only_its_own_events; error P0478; test e2e/manifold/tests/proofs_r7_3_blocks.rs::a_blocks_task_is_saved_with_its_chunk; test e2e/manifold/tests/proofs_r7_3_blocks.rs::a_blocks_task_is_cancelled_when_its_cell_changes_type; test e2e/manifold/tests/proofs_r7_3_blocks.rs::a_chunk_keeps_at_most_256_block_tasks; test e2e/manifold/tests/proofs_r7_3_blocks.rs::a_chunk_keeps_at_most_1_mib_of_block_tasks -->

How blocks-1 built these [built 2026-11-20; each call below decided by the owner,
2026-11-20, accepting the provisional call]:
- **A block's events** are `on placed(by: Player?)`, `on broken(by: Player?)` and
  `on neighbour_changed(at: BlockPos, was: Block, now: Block, by: Player?)`, and a handler
  names as many of the values as it wants, in order. `by` is the player who did it, found
  by their connection when the run starts: none for the world, a mod, a creature, or a
  player who has left since. No entity is handed beside it. <!-- proof: test crates/patina-db/tests/blocks_check.rs::a_block_hears_its_placement_break_and_neighbours; test crates/patina-db/tests/blocks_backend.rs::a_blocks_placement_break_and_neighbour_run_its_handlers; test e2e/manifold/tests/crops.rs::a_watcher_hears_its_placement_neighbours_and_break -->
- **A run whose event names a player acts as that player** for its edits, as `on use`
  does, so a block placed beside a claim can't launder an edit into it. <!-- proof: test crates/patina-db/tests/blocks_backend.rs::a_blocks_placement_break_and_neighbour_run_its_handlers -->
- **In `on broken`, `block` reads as it was**, and writing one of its properties is an
  error (P0498): its cell holds what replaced it, and the write would put the broken block
  back. `world.set_block(block.position, …)` is an ordinary edit. <!-- proof: test crates/patina-db/tests/blocks_check.rs::a_block_hears_its_placement_break_and_neighbours; error P0498; test crates/patina-db/tests/blocks_backend.rs::a_blocks_placement_break_and_neighbour_run_its_handlers -->
- **`world.can_edit(at, by: Player? = none)` gives a `bool`**, asking as the run's edits act
  (the player who caused it, else the mod), or as `by:`. Any refusal is `false`, an
  unloaded place included. Asking `by:` a player is the mod acting as that player, so it
  needs `build.act-as-player`, and the build asks for it there (P0445): found when A7's
  test read `false` everywhere. [decided under the owner's delegation, 2026-12-02] Asking
  as the run in a run a player caused asks as them, so the build asks for it there too
  (r7/run-actor). <!-- proof: test crates/patina-db/tests/blocks_backend.rs::can_edit_asks_as_the_run_or_as_by; test e2e/manifold/tests/protect.rs::an_area_is_protected_from_players_without_the_node_and_let_go; test crates/patina-db/tests/proofs_c_blocks.rs::can_edit_by_a_player_asks_for_act_as_player_where_by_is_written -->
- **`world.break_block(at, drops: bool = true) fails EditError`** gives nothing back: what
  was there is `world.block_at` before it. <!-- proof: test crates/patina-db/tests/blocks_backend.rs::break_block_breaks_as_the_run_and_its_refusals_reach_the_script; test e2e/manifold/tests/crops.rs::a_scripts_break_rolls_the_states_loot_table -->
- **`world.drop(stack, at: BlockPos)`** puts the stack on the ground at the place's middle,
  in the code's world. It has no `fails`: ground that can't take it fails the run, which
  is undone, so nothing is lost. <!-- proof: test crates/patina-db/tests/blocks_backend.rs::a_drop_goes_on_the_ground_at_the_places_middle -->
- **`world.block_at(p, as: @kind)`** reads the cell as that type: none where it isn't loaded
  or holds another type. Its properties are typed by the kind's definition, the mod's own
  or a dependency's (P0499 when neither has one, P0450 when `as:` isn't written out). The
  value has no type a script writes, no edit goes through it, and `?.stage` isn't taken:
  it is read through `if let` or `?? return`. <!-- proof: test crates/patina-db/tests/blocks_check.rs::a_block_read_as_a_type_is_typed_from_its_definition; test crates/patina-db/tests/blocks_check.rs::what_a_block_read_as_a_type_refuses; test crates/patina-db/tests/blocks_backend.rs::a_block_read_as_a_type_reads_its_properties_through_the_types_slot; error P0499; error P0450 -->
- **A record's cells past the engine's 8 reruns in a tick** run in the next tick, rather
  than being dropped for that tick, as the whole record was before. <!-- proof: test e2e/manifold/tests/proofs_r7_3_blocks.rs::a_records_cells_past_eight_reruns_run_in_the_next_tick -->
- **Built since:** items held in a block component (E3(c); block-cells, 2026-12-04). Ticks, an interval
  following its setting, `Loot.roll` and `needs` on a block are blocks-1b's, and `wait
  world.fill` is world-fill's (below); per-state looks, light and drops are data the
  engine reads (E6), whose `when`s the compiler checks (blocks-e6, below). <!-- proof: test crates/patina-db/tests/blocks_1b.rs::items_and_coins_a_block_needs_are_kept_in_its_cells; test e2e/manifold/tests/crops.rs::a_broken_jar_gives_part_of_what_it_held_and_drops_the_rest; test crates/patina-db/tests/blocks_1b.rs::a_block_timer_in_ticks_is_the_engines_count_of_ticks; test e2e/manifold/tests/crops.rs::a_states_looks_follow_the_property_its_script_changes; test e2e/manifold/tests/crops.rs::a_fill_is_waited_for_and_gives_its_count -->

How blocks-1b built ticks, timers following a setting, `Loot.roll` and a block's `needs`
[built 2026-11-20 on the engine's blocks-1 asks E2-E5; each call below decided by the
owner, 2026-11-20, accepting the provisional call, with its alternative]:
- **Ticks are taken only in a block timer's interval** (`on every 20t`, `~200t`,
  `20t..40t`); elsewhere `20t` stays P0902. A count of ticks is whole and at least one,
  and seconds and ticks in one sum are refused (P0475). The alternative: ticks
  everywhere, turned into time at the world's rate. <!-- proof: test crates/patina-db/tests/blocks_1b.rs::ticks_are_refused_outside_a_block_timer_and_when_not_whole; error P0902; error P0475; test crates/patina-db/tests/blocks_1b.rs::a_block_timer_in_ticks_is_the_engines_count_of_ticks; test e2e/manifold/tests/crops.rs::a_timer_in_ticks_runs_every_so_many_ticks -->
- **An interval follows its setting** when it is the setting, or the setting times or over
  a number; another use of a setting (`1 / rate`, `grow_time + 30s`) is worked out at load
  and warned (P0446), not refused. A `chance:` naming a setting stays fixed at load. The
  alternatives: any use of a setting refused; a chance followed too. <!-- proof: test crates/patina-db/tests/blocks_1b.rs::an_interval_of_a_setting_follows_it; test crates/patina-db/tests/blocks_1b.rs::a_setting_used_another_way_is_worked_out_at_load_and_said; error P0446; test crates/patina-db/tests/proofs_c_blocks.rs::a_chance_naming_a_setting_is_fixed_at_load -->
- **`Loot.roll(@table)` is a `for` loop's list** (P0728 until 2026-12-01): each turn holds
  one stack and hands it on. A loop over a roll can't `break`, `return` or `wait` (P0726).
  The decided `let drops = Loot.roll(…)` is built (2026-12-01, night-loot), as a list of
  unique values under A6: the list is unique as a whole (passed, returned, never copied,
  never left to vanish, not held across a `wait`); `drops[i]`, `first`, `last`, `max_by`,
  `min_by` and a closure's item are looks; `remove(at: i)` takes one out, held; a `for`
  over the list takes it, and each turn hands its stack on, with P0726 as for a roll;
  `filter` and `sort_by` would copy and are P0906; `xs[i] = v` loses the stack there
  (P0706). P0728 is no longer raised. These details follow A6 where B7 is silent and
  wait on the owner's review. The roll's site is
  the call's place in the code (`Component@offset`), so a replay rolls the same. The
  alternatives: a list value; what a loop leaves burned; a site written by the script. <!-- proof: test crates/patina-db/tests/blocks_1b.rs::a_roll_is_a_loops_list_whose_turns_each_hand_on_a_stack; test crates/patina-db/tests/blocks_1b.rs::a_roll_kept_in_a_local_is_a_list_whose_stacks_are_each_handed_on; test e2e/manifold/tests/crops.rs::a_broken_pinata_drops_its_loot_tables_stacks; test e2e/manifold/tests/crops.rs::a_kept_roll_hands_on_each_of_its_stacks; error P0726; error P0906; error P0706 -->
- **A unique value made and only read vanishes where it is made** (P0706): a roll or a
  stack read through a property (`Loot.roll(@t).count`, `.first`), inside text, or
  handed to a struct's function, which reads what it is given. Until 2026-12-04 only the
  engine's backstop caught it, failing the run `unbalanced` at its end. The error names
  what is read and points at the call that made it; nothing is offered as a fix (a `let`
  alone doesn't hand the stacks on). The alternative: a warning, with the backstop
  still failing the run [decided under the owner's delegation, 2026-12-04]. <!-- proof: test crates/patina-db/tests/blocks_1b.rs::a_roll_only_read_through_a_property_vanishes_where_it_is_made; error P0706 -->
- **`needs` on a block** keeps the component on the block's cell, as the engine's block
  component its part's key names (`game:jar--public`): the record is read when the
  block's run starts and written when it ends, if it changed, as the mod. `on broken`
  reads it as it was when the block broke, from the record the engine keeps for that run
  (broken-record, 2026-12-04, below; before it, the starting values). A needed component hears no
  events, has no settings, raises no event, doesn't wait, names no `entity` (P0465), keeps
  vars of one audience and the engine's kinds, and its block offers no trait and doesn't
  wait (P0456). The alternatives: a record read and written at each use; the last values
  in `on broken`; limits widened as the engine's block components grow. Since
  block-cells (2026-12-04, below) it may also keep coins and int-keyed maps of items or
  coins, in the engine's item cells on the block. <!-- proof: test crates/patina-db/tests/blocks_backend.rs::a_component_kept_on_a_cell_is_read_and_written_back; test crates/patina-db/tests/blocks_backend.rs::on_broken_reads_the_record_the_block_kept_when_it_broke; test crates/patina-db/tests/blocks_1b.rs::a_component_kept_on_a_cell_runs_only_when_its_block_calls_it; test e2e/manifold/tests/crops.rs::a_needed_component_is_kept_on_the_cell; error P0456; error P0465 -->

How world-fill built the `Area` type and `wait world.fill` [built 2026-11-20 on the
engine's E1 (bulk-12); the `Area` type, its box and the count with `fails` are the owner's
decisions of 2026-11-20; each other call below decided by the owner, 2026-11-20, accepting
the provisional call, with its alternative]:
- **`Area` is a prelude enum of shapes**, `enum Area { box(from: BlockPos, to: BlockPos) }`,
  so zones, selections and brushes can share it later. A new shape is a new case, added
  at the end. The alternative: an opaque host type with members, which needs a new
  representation in the IR, the codecs and the declarations before it can be kept or sent. <!-- proof: test crates/patina-db/tests/world_fill.rs::an_area_is_a_value -->
- **A box is written `Area.box(a, to: b)`** (or `.box(a, to: b)` where an `Area` is
  wanted), either corner first, both ends in: labelled after the first value as every call
  is. The alternative: `Area.box(a, b)`, an exception to the labelling rule. <!-- proof: test crates/patina-db/tests/world_fill.rs::an_area_is_a_value; test crates/patina-db/tests/areas.rs::two_areas_are_equal_when_they_hold_the_same_cells; test crates/patina-db/tests/proofs_c_blocks.rs::a_box_is_labelled_after_its_first_corner_and_made_where_an_area_is_wanted -->
- **A `match` over an `Area` needs `else`** (P0715), so a shape added later breaks no code.
  The alternative: exhaustive matches, which break when a shape is added. <!-- proof: test crates/patina-db/tests/world_fill.rs::an_area_is_a_value; error P0715 -->
- **`world.fill` is only waited** (P0824): `wait world.fill(area, with: @kind)`. The
  alternative: a call that gives the job, for a later `wait`, which would put job ids into
  the language. <!-- proof: test crates/patina-db/tests/world_fill.rs::a_fill_is_waited_and_its_failure_handled; error P0824 -->
- **The wait gives the count of cells changed and fails `FillError { refused(reason),
  conflict }`**, handled where it stands: `??`, `?? return`, or a `match` whose arms don't
  wait, its success named with its type (`n: int => { … }`). `try` doesn't pass it up: a
  function that waits can't fail (P0807). The alternative: passing it up with `try`, which
  would first need that rule changed. <!-- proof: test crates/patina-db/tests/world_fill.rs::a_fill_is_waited_and_its_failure_handled; error P0807; test e2e/manifold/tests/crops.rs::a_fill_is_waited_for_and_gives_its_count -->
- **A refusal at the call is `refused`**, the same failure as one when the fill validates,
  and the call doesn't pause. The alternative: failing the run at the call, as `world.drop`
  does. <!-- proof: test e2e/manifold/tests/crops.rs::a_refused_fill_fails_its_wait; test e2e/manifold/tests/proofs_f_fills.rs::a_refusal_at_the_call_doesnt_pause -->
- **`refused`'s words:** `protected` says the protection's own words; another case with a
  code says `case: code` (`other: too-large`, `not-permitted: build.edit`); a case with
  nothing says its name. The alternative: a case of `FillError` per engine refusal, tying
  the language to the engine's list. <!-- proof: test e2e/manifold/tests/proofs_f_fills.rs::a_refusals_words_are_the_protections_own_case_and_code_or_the_cases_name -->
- **A fill acts as `set_block` does**: the player who caused the run, else the mod, in the
  run's world; the block is its type's default value. The alternative: always as the mod. A fill is waited, so it is always in a started call, which acts as the player whose run started it (built r7/run-actor, 2026-12-05). <!-- proof: test e2e/manifold/tests/proofs_f_fills.rs::a_fill_acts_as_the_mod_in_a_call_nobody_caused; test e2e/manifold/tests/proofs_f_fills.rs::a_fill_acts_as_the_player_who_caused_the_run; test crates/patina-db/tests/run_player.rs::a_call_a_use_starts_keeps_its_player_and_edits_as_them_found_again -->
- **A shape the engine can't fill is refused at the call in words.** No such shape exists
  yet. The alternative: refused by the checker. <!-- proof: no-code no shape the engine can't fill exists yet: every case of Area (box, sphere, column) is one it fills -->
- Built (areas, 2026-12-01): a var keeps an `Area?` and a `BlockPos?`, saved and synced,
  and with them any enum whose cases carry plain values or places, as one that may be
  missing, as it keeps a `Vec3?`. `==` on two areas compares the cells they hold (a box
  written either corner first is the same box), and on two `BlockPos` each axis.
  `area.contains(pos)`, `area.cells` (from the smaller corner, along `x`, then `z`,
  then up `y`; at most 32,768, as a fill takes, or the run fails) and `area.bounds`
  (the smallest box that holds it, its smaller corner first), worked out by the
  compiled code. Any code makes a `BlockPos` from its numbers, `BlockPos(x: 4, y: 64,
  z: -2)`, labelled as a struct's fields are (the spelling Circuit's tier 2 proposal A1
  suggested, confirmed when the owner approved TIER-2 part A, A1 to A7, on 2026-12-02). An event's values and another mod's
  call carry them too, a `BlockPos` as its three whole numbers and an `Area` as its case
  then that case's values [built 2026-12-04, gaps/engine-backed]. Not built: a
  selection's or a stroke's `area` (below). A zone's `area` is built
  (text-areas, below). <!-- proof: test crates/patina-db/tests/areas.rs::an_area_and_a_place_are_kept_in_vars; test crates/patina-db/tests/areas.rs::another_enum_with_values_is_kept_too; test e2e/manifold/tests/areas.rs::an_area_and_a_place_kept_in_vars_survive_a_restart; test crates/patina-db/tests/areas.rs::two_areas_are_equal_when_they_hold_the_same_cells; test crates/patina-db/tests/areas.rs::an_area_says_what_it_holds_its_cells_and_its_bounds; test crates/patina-db/tests/areas.rs::an_area_of_more_cells_than_a_fill_takes_fails_the_run_that_lists_them; test crates/patina-db/tests/areas.rs::an_entitys_code_makes_a_place_from_its_numbers; test crates/patina-db/tests/areas_sent.rs::an_event_carries_an_area_and_a_place; test crates/patina-db/tests/areas_sent.rs::the_caller_sends_an_area_and_a_place_as_their_numbers; test crates/patina-db/tests/areas_sent.rs::the_callee_reads_an_area_and_a_place; test e2e/manifold/tests/gaps_engine.rs::an_area_crosses_in_an_event; not-built a selection's or a stroke's area (waits for the Studio's tools that make them, the owner's decision of 2026-12-04, below) -->

Text shown to players and a zone's area [built 2026-12-04, text-areas: Patina
`lang/text-areas`, the engine's `l10n/text-areas`]:
- **A bool never goes into text** [the owner's decision, 2026-12-04]. P0328 stays: each
  reader reads words the mod chose, so the code chooses them with the value (`if lit {
  "The lamp is lit." } else { "The lamp is out." }`). Its help says so and names this
  decision. The alternative: "true"/"false" (or translated yes/no) in the text. <!-- proof: test crates/patina-db/tests/text_per_reader.rs::a_bool_never_goes_into_text; test crates/patina-db/tests/reference_contradictions.rs::p0328_says_what_text_takes_and_how_to_show_the_rest; error P0328 -->
- **A quantity reads as its number in the reader's locale plus the unit the mod wrote,
  with no unit conversion** [the owner's decision, 2026-12-04]. screens-text-1 had
  rejected "every quantity as a number of its unit" with no unit; the reader's own
  units (feet for metres) were the other alternative, refused.
  - The unit is the quantity's own as the language writes it: a distance `m`, a speed
    `m/s`, an acceleration `m/s²`, a rate `/s`, after a space except the rate's
    (`12.5 m`, `4 m/s`, `9.8 m/s²`, `2/s`). A quantity is kept in that unit, so the
    number is the value itself, the engine's float argument, written for the reader
    (`12,5 m` in French). To show another unit the mod divides and writes that unit's
    words: `"{far / 1cm} cm"`, a float [decided under the owner's delegation,
    2026-12-04]. The alternatives: the unit the value was written in at its literal
    (lost once it is a value), or a format syntax (`{far in cm}`), a new form.
  - The unit is the message's own words, after the value: the catalog reads
    `{ $far } m`, so a translator sees it and may write the unit as the language does
    (`м`); it is never converted. No engine argument kind is needed [decided under the
    owner's delegation, 2026-12-04]. The alternative: a `LocArg` of a number and a unit,
    which the engine would format, hiding the unit from translators.
  - In a `string` (words the same for every reader) a quantity stays P0328, made a whole
    number of its unit first, as before. <!-- proof: test crates/patina-db/tests/text_per_reader.rs::a_quantity_reads_as_its_number_then_its_unit; test crates/patina-db/tests/text_per_reader.rs::floats_and_times_are_written_for_the_reader; test e2e/manifold/tests/text_forms.rs::a_quantity_and_a_time_of_day_read_for_each_reader; error P0328 -->
- **A time of day in text reads `HH:MM`, 24-hour, for every reader** [the owner's
  decision, 2026-12-04]. lang-core-3 already wrote it so (`StrOp::ClockText`, `08:30`),
  and it crosses as the message's words (a string argument). Kept that way: one fixed
  form needs no reader's machine, so the compiler formats it and the engine gains no
  time-of-day argument and no wire change [decided under the owner's delegation,
  2026-12-04]. The alternatives: a `LocArg` for a time of day, which only a form per
  reader (12-hour for some) would need, or a rule through `TimestampMs`, which is a
  moment, not a time of the world's day. Its variable is named for the value now
  (`{at}` is `$at`, not `$v1`), as every other value's is. <!-- proof: test crates/patina-db/tests/text_per_reader.rs::a_time_of_day_in_text_is_the_same_for_every_reader; test crates/patina-db/tests/lang_core_3.rs::a_moment_and_a_time_of_day_stand_in_text; test e2e/manifold/tests/text_forms.rs::a_quantity_and_a_time_of_day_read_for_each_reader -->
- **An area comes from a zone's data file** [the owner's decision, 2026-12-04; B6]. A
  zone is a placed thing whose archetype's data file declares its trigger volume
  (`"manifold-ai:trigger-volume": (size: (6, 6, 6))`), the volume the engine watches for
  `zone_entered` and `zone_left`. `zone.area` (`Entity.area: Area?`) is the cells it
  holds where it stands now, an `Area.box`, usable as any area: kept, compared,
  `contains`, `cells`, `bounds`, `world.fill` and `world.protect`.
  - The engine says which cells: those whose centre is inside the box, its low ends in
    and its high ends out, so a volume `size` blocks across holds `size` cells on that
    axis wherever it stands (`entity.zone-of`, new in the engine's contract; a WIT
    function, no new engine content key). Protecting a zone's area keeps the cells its
    entering is heard in [decided under the owner's delegation, 2026-12-04]. The
    alternatives: the compiler reading the archetype file at build (wrong once a pack
    patches the size, and blind to where the zone stands), or the cells the box touches
    at all (one more on each side than its size when it stands on a cell's centre).
  - `none` for an entity with no trigger volume, one of no size, or one that is gone;
    the area is of the zone's own world, so code running there protects or fills it.
    Server code. The `on zone_entered(zone: Archetype?)` event still names the zone's
    kind only; code that wants the area is the zone's own (`entity.area`) or holds the
    zone [decided under the owner's delegation, 2026-12-04]. <!-- proof: test crates/patina-db/tests/zone_area.rs::a_zones_area_is_an_area_the_engine_answers; test crates/patina-db/tests/zone_area.rs::a_zones_area_is_protected_as_any_area; test e2e/manifold/tests/zone_area.rs::a_zones_area_from_its_data_file_is_protected -->
- **A selection's and a stroke's area wait for the Studio** [the owner's decision,
  2026-12-04]: they come with the Studio's tools that make them, not before. <!-- proof: no-code deferred: a selection's and a stroke's area come with the Studio's tools -->

Decided by the owner, 2026-11-20 (blocks-1's engine asks E3 and E6), where the language
meets them; the E6 items are built (the engine's bulk-12, the compiler's blocks-e6, below),
and E3's items held in a block component since block-cells (2026-12-04, below):
- **A block component may hold items** (item cells in the engine's ledger). On a break,
  `on broken` sees the contents first and may move them; the engine then drops whatever
  the ledger says is still held, so nothing is lost or made twice. <!-- proof: test e2e/manifold/tests/crops.rs::a_broken_jar_gives_part_of_what_it_held_and_drops_the_rest; test crates/patina-db/tests/blocks_backend.rs::coins_a_block_keeps_are_its_cells_and_on_broken_takes_what_it_held -->
- **A break drops its state's loot**: it rolls the loot table of the state broken, seeded
  by the cell and the tick the break commits, and the type's single item stays the drop
  of a state with no table. This is what `world.break_block(at, drops: true)` and a
  player's break drop. <!-- proof: test e2e/manifold/tests/crops.rs::a_break_rolls_the_states_loot_table; test e2e/manifold/tests/crops.rs::a_scripts_break_rolls_the_states_loot_table -->
- A block's looks and light per state are data and change no language: one model with
  parts per state (`when` on its elements) by default, a whole model for a state a type
  opts into, and light per state first. <!-- proof: test e2e/manifold/tests/crops.rs::a_states_light_follows_the_property_its_script_changes; test e2e/manifold/tests/crops.rs::a_states_looks_follow_the_property_its_script_changes -->

How block-cells built E3's items held in a block component [built 2026-12-04, Patina
`lang/block-cells` on the engine's `blocks/item-cells`]:
- **The engine keeps a block's items and coins in item cells of the block's own**, the
  block component `manifold-item:cells`, and a broken block's in a holding record until
  its `on broken` has run [the owner's decision, 2026-12-04: decision 10(a) approves the
  content key and the holding record, and nothing else new]. <!-- proof: test crates/patina-db/tests/blocks_1b.rs::items_and_coins_a_block_needs_are_kept_in_its_cells; test crates/patina-db/tests/blocks_backend.rs::coins_a_block_keeps_are_its_cells_and_on_broken_takes_what_it_held; test e2e/manifold/tests/crops.rs::a_broken_jar_gives_part_of_what_it_held_and_drops_the_rest -->
- **A component a block needs may keep coins vars and int-keyed maps of items or coins**
  (`var coins: Coins`, `[int: ItemStack]`, `[int: Coins]`, or a map of a struct of
  them), each coins var and each entry's value a cell of its own, named as an entity's
  are (the component's code key, `game:jar`, and the var's name or `stacks/3`). The
  record keeps the rest: never the coins, and the maps' rows (what each entry shows)
  last, as one opaque field named after the first map, since the engine takes an opaque
  field only last. A `sync var` of coins is refused (P0456): the cells aren't sent to
  players' machines. A map of plain values is still refused. The alternatives: the rows
  in a record kind of their own (the engine's block schema has none); a plain
  `ItemStack?` var (no component keeps one) [decided under the owner's delegation,
  2026-12-04]. <!-- proof: test crates/patina-db/tests/blocks_1b.rs::items_and_coins_a_block_needs_are_kept_in_its_cells; test crates/patina-db/tests/blocks_1b.rs::coins_alone_have_no_record_and_what_a_cell_cant_keep_is_refused; error P0456 -->
- **A component that keeps only coins has no record on the cell**: no declaration is
  written, and its frame starts empty in each run. The alternative: an empty record
  [decided under the owner's delegation, 2026-12-04]. <!-- proof: test crates/patina-db/tests/blocks_1b.rs::coins_alone_have_no_record_and_what_a_cell_cant_keep_is_refused -->
- **Its cell ops in a block's run are the run's own cell's**, chosen when the call runs:
  the block's when the id is the run's cell's (its subject), else the entity's, so the
  same component on an entity keeps its cells there. The alternative: choosing at build
  time, which would bar the component from entities [decided under the owner's
  delegation, 2026-12-04]. <!-- proof: test crates/patina-db/tests/blocks_backend.rs::coins_a_block_keeps_are_its_cells_and_on_broken_takes_what_it_held; test e2e/manifold/tests/proofs_r7_3_blocks.rs::the_same_cells_component_on_an_entity_keeps_its_cells_there -->
- **The first put makes the block's cells record**, which stays the block's while its
  type is the same; an emptied record is kept, and a block replaced by another type drops
  all of it. The alternative: a record made with the block [decided under the owner's
  delegation, 2026-12-04]. <!-- proof: test e2e/manifold/tests/proofs_r7_3_blocks.rs::a_blocks_cells_record_is_made_at_the_first_put_kept_emptied_and_dropped_with_its_type -->
- **A broken block's cells wait for its `on broken`**: the break moves its record into a
  holding record in the item save state; the `on broken` of the block that stood there
  reads it and takes from it, and nothing is put into it (`not-permitted("cells.broken")`);
  the engine drops what is left before the next apply slot after that walk, stacks on the
  ground at the block (as a container's spill does) and coins, or a stack the ground
  refuses, to lost-and-found custody. A second break at the same place before the drop
  drops the first's. Nothing is lost or made twice. The alternatives: dropping at the
  break, before `on broken`; letting `on broken` put back [decided under the owner's
  delegation, 2026-12-04]. <!-- proof: test e2e/manifold/tests/crops.rs::a_broken_jar_gives_part_of_what_it_held_and_drops_the_rest; test crates/patina-db/tests/blocks_backend.rs::coins_a_block_keeps_are_its_cells_and_on_broken_takes_what_it_held; test e2e/manifold/tests/proofs_r7_3_blocks.rs::a_put_into_a_broken_blocks_cells_is_refused; test e2e/manifold/tests/proofs_r8_harness_blocks.rs::a_second_break_before_the_drop_drops_the_firsts_cells -->
- **A run's block cells are in one world space, the run's**; another is
  `other("other-space")` [decided under the owner's delegation, 2026-12-04]. <!-- proof: test e2e/manifold/tests/proofs_r8_harness_blocks.rs::a_containers_op_in_another_world_space_is_refused_as_other_space -->
- **No protocol bump**: the cell's reference is in no wire or save type. The contract
  change is additive (`block-cell-ref`, `read-block-cell`, `block-value-of`,
  `take-from-block`, `put-into-block`, the feature `block_cells`), and a build whose
  block keeps items or coins against an engine without `block_cells` fails in words
  [decided under the owner's delegation, 2026-12-04]. <!-- proof: test crates/patina-db/tests/blocks_1b.rs::coins_alone_have_no_record_and_what_a_cell_cant_keep_is_refused; no-code no protocol bump: the cell's reference is in no wire or save type -->
- **A held map's entries in `on broken`** were left unbuilt here: the map's rows are the
  record's, which went with the block, so the map read empty there and its entries
  dropped. broken-record (below) reaches them. <!-- proof: test crates/patina-db/tests/blocks_backend.rs::on_broken_reads_the_record_the_block_kept_when_it_broke; test e2e/manifold/tests/crops.rs::a_broken_jar_gives_part_of_what_it_held_and_drops_the_rest -->

How broken-record reached a held map's entries in `on broken` [built 2026-12-04, Patina
`lang/broken-record` on the engine's `blocks/broken-record`]:
- **The engine keeps a broken block's record until its `on broken` has run**, the same
  way it keeps the coins, so the code reads and takes a held map's items there, and what
  is left drops after the run. No new language surface: reading a held map in `on
  broken` just works [the owner's decision, 2026-12-04]. <!-- proof: test crates/patina-db/tests/blocks_backend.rs::on_broken_reads_the_record_the_block_kept_when_it_broke; test e2e/manifold/tests/crops.rs::a_broken_jar_gives_part_of_what_it_held_and_drops_the_rest -->
- **Every record removed with a block a `broken` handler hears is kept**, by its cell and
  key, from the commit that removes it to the next block-event step after the one that
  raised its `broken` event: exactly the walk that runs its `on broken`. A record removed
  by an explicit `remove-component`, or with a block nobody hears break, is not kept; a
  second break at the same cell before that step keeps the later one's. The kept records
  are not saved: a restart between the break and its step raises no `broken` event
  either. The alternatives: keeping only records of the mod whose block broke; keeping
  them in the item save state with the broken cells [decided under the owner's
  delegation, 2026-12-04]. <!-- proof: test crates/patina-db/tests/blocks_backend.rs::on_broken_reads_the_record_the_block_kept_when_it_broke; test e2e/manifold/tests/proofs_r7_3_blocks.rs::a_removed_record_is_kept_only_for_the_walk_of_its_blocks_on_broken; test e2e/manifold/tests/proofs_r8_harness_blocks.rs::a_record_removed_by_remove_component_is_not_kept; test e2e/manifold/tests/proofs_r8_harness_blocks.rs::a_second_break_before_the_step_keeps_the_later_ones_record; test e2e/manifold/tests/proofs_r8_harness_blocks.rs::a_restart_between_a_break_and_its_step_raises_no_event -->
- **A run reads one with `world-edit.broken-component-at(space, pos, key)`**, beside
  `component-at`, under the feature `broken_records`. The compiler reads a needed
  component with it in the `on broken` of the block that stood there, and with
  `component-at` everywhere else; against an engine without `broken_records` it reads
  the cell's, as before. Additive contract, no protocol bump; the script port's
  `component_at` takes a `broken` flag rather than a new field. The alternatives: a
  `component-at` that falls back to a broken block's record (another run reading the
  cell would see it too); refusing to build against an older engine [decided under the
  owner's delegation, 2026-12-04]. <!-- proof: test crates/patina-db/tests/blocks_backend.rs::on_broken_reads_the_record_the_block_kept_when_it_broke; test crates/patina-db/tests/proofs_c_blocks.rs::on_broken_reads_the_cells_record_against_an_engine_without_broken_records -->
- **What `on broken` changes in the record is still not kept**: the block is gone, so
  nothing is written back. Only what it takes from the block's item cells moves
  [decided under the owner's delegation, 2026-12-04]. <!-- proof: test crates/patina-db/tests/proofs_c_blocks.rs::what_on_broken_changes_in_the_record_is_not_written_back; test crates/patina-db/tests/blocks_backend.rs::on_broken_reads_the_record_the_block_kept_when_it_broke -->

How B3 built a block's container [built 2026-12-04, Patina `r3/b3` on the engine's
`r3/engine`]:
- **A block that needs an `Inventory` names the container its cell holds**
  (`needs storage: Inventory`): its code's `has`, `count`, `has_room_for`, `take(slot)`
  and `give` on it are the run's own cell's container, its layout the one the block's
  definition names with `manifold:container_layout`. The checker requires one: a block
  that needs an `Inventory` and whose definition names no layout is P0629, at the need,
  naming the trait to add [the owner's decision, 2026-12-04]. <!-- proof: test crates/patina-db/tests/blocks_backend.rs::a_blocks_inventory_is_the_container_its_cell_holds; test crates/patina-db/tests/blocks_backend.rs::a_blocks_inventory_needs_a_layout_in_its_definition; error P0629; ladder conformance/B3; test e2e/manifold/tests/crops.rs::a_broken_chest_gives_its_first_slot_and_spills_the_rest -->
- **The engine holds the block's items until its `on broken` has run, then spills the
  rest**: when a handler hears the block's `broken`, the container's stacks are held in
  the item state's holding record (`manifold-item:cells`, by slot), which the run of its
  `on broken` reads and takes from; nothing is given to it; what is left spills on the
  ground at the block before the next apply slot, as a container's spill does. Bags,
  balance amounts and a container no handler hears spill at the break, as before
  [the owner's decision, 2026-12-04]. <!-- proof: test e2e/manifold/tests/crops.rs::a_broken_chest_gives_its_first_slot_and_spills_the_rest; test crates/patina-db/tests/blocks_backend.rs::a_blocks_inventory_is_the_container_its_cell_holds; test e2e/manifold/tests/proofs_r7_3_blocks.rs::a_give_into_a_broken_blocks_container_is_refused_and_one_nobody_hears_spills_at_the_break -->
- **`drop_all()` spills**: every stack of the block's container on the ground at the
  block, through the container's spill, standing or in its `on broken`; an entity's
  inventory isn't dropped, and the run fails in words [the owner's decision,
  2026-12-04]. <!-- proof: test crates/patina-db/tests/blocks_backend.rs::a_blocks_inventory_is_the_container_its_cell_holds; ladder conformance/B3; test crates/patina-db/tests/proofs_c_blocks.rs::drop_all_on_an_entitys_inventory_fails_the_run -->
- **A slot is numbered across the layout's sections in order**, balance sections left
  out, and `take(slot)` of an empty slot, or one past the last, is none (the engine's
  `not-enough(0)`). A block's container is in the run's world space, as its cells are.
  Additive contract, no protocol bump: `block-container-ref` and five `amounts`
  functions (`block-count`, `block-room-for`, `lift-from-block`, `place-into-block`,
  `drop-all-from-block`), the feature `block_containers`. A build against an engine
  whose surface has no `block_containers` refuses, in words, a mod whose block names its
  container (`needs storage: Inventory`) or calls `drop_all()`, as one naming a brain's
  style is refused without `brain_style` [the owner's decision, 2026-12-05]. <!-- proof: test crates/patina-db/tests/blocks_backend.rs::a_blocks_inventory_is_the_container_its_cell_holds; test crates/patina-db/tests/proofs_c_blocks.rs::a_slot_past_the_last_is_taken_as_none; test crates/patina-db/tests/proofs_c_blocks.rs::a_block_container_against_an_engine_without_block_containers_is_not_built -->

How blocks-e6 built per-state looks, light and loot [built 2026-11-20 on the engine's E6,
in bulk-12; each call below decided under the owner's delegation, with its alternative]:
- **No syntax**: a block's looks, light and loot per state stay its definition's; a script
  changes a property and the engine draws, lights and drops what the definition gives
  that value (the owner's call above). The alternative: a script-side declaration
  (`look when stage == 4 { light 7 }`), data in code and a declaration channel to the
  engine. <!-- proof: test e2e/manifold/tests/crops.rs::a_states_light_follows_the_property_its_script_changes; test e2e/manifold/tests/crops.rs::a_states_looks_follow_the_property_its_script_changes -->
- **A state's `when`, and a model part's, are checked at their line** (P0625): a
  property the definition doesn't declare (with the closest), a value it doesn't take, a
  number where the engine reads a string (a fix quotes it), a `when` naming nothing. The
  alternative: left wholly to the engine, which refuses the whole type at load with no
  place in the file. <!-- proof: test crates/patina-db/tests/block_states.rs::a_when_names_the_definitions_properties_and_their_values; error P0625 -->
- **Only a definition a script is typed from is checked**, as its other fields are (P0461,
  P0462, P0477). The alternative: every definition the mod lists, a validator for data
  that runs no code. <!-- proof: test crates/patina-db/tests/block_states.rs::a_definition_no_script_is_typed_from_is_the_engines; error P0461; error P0462; error P0477 -->
- **A state's loot table is checked against the catalog** (P0615), as a data file's
  asset key is. The alternative: the engine's data stage, at load. <!-- proof: test crates/patina-db/tests/block_states.rs::a_states_loot_is_a_table_the_mod_knows; error P0615 -->
- **The rest of a state stays the engine's**: light values, models, textures, the
  shape-kind rule. The alternative: the loader's rules mirrored, two copies that drift. <!-- proof: test crates/patina-db/tests/block_states.rs::a_definitions_states_are_read_and_a_good_one_passes -->
- **The hover on a property lists the states and parts that switch on it**, in the
  script and inside the definition, where a property is declared and where a `when`
  names it. <!-- proof: test crates/patina/tests/lsp_protocol.rs::a_block_property_hovers_with_its_states; test crates/patina/tests/lsp_protocol.rs::a_block_definition_hovers_and_completes -->
- **The corpus's `nightbloom.block.ron` is in the engine's form** (a cross per stage,
  light and a loot table at 4), not the design's (`models`, `light`, `drops`). <!-- proof: test crates/patina-manifold/tests/src/block_defs_test.rs::the_examples_definition_is_read; ladder examples/scripts/06-crops/nightbloom.pta -->
- **The e2e is a test-only glowcap in `patina-crops`**, broken grown as a hit breaks
  (`submit_cell_break`); its script's own break was an ignored test until the engine
  planned a script break's yield (bulk-15; it runs since screens-text-1 `044d30c`). The
  alternative: a test mod of its own, a second rig. <!-- proof: test e2e/manifold/tests/crops.rs::a_scripts_break_rolls_the_states_loot_table; test e2e/manifold/tests/crops.rs::a_break_rolls_the_states_loot_table -->
- **Inside a block definition the language server reads what the checker reads**: a
  property hovers as above; the key with the script typed from it; a `settings` key
  with the script's setting it gives a value (its definition goes there); a state's
  loot table with whether the catalog has it. Completion, inside a string, offers a
  `when`'s properties and then their values, the script's settings the definition
  doesn't give yet, and the loot tables [built 2026-12-04, gaps/data-brains]. <!-- proof: test crates/patina/tests/lsp_protocol.rs::a_block_definition_hovers_and_completes; test crates/patina-lsp/tests/src/data_test.rs::where_a_string_in_a_block_definition_stands -->

- **Asking about an area** (TIER-2 A1): `world.count(@kind, in: area)` and
  `world.find(@kind, in: area, at_most: n)` read an area's cells one by one through the
  engine's `world-edit.block-at`, so they see this tick's edits as `world.block_at`
  does, and ask a value's type only when it differs from the cell before. They don't
  use the engine's region read (`block-read.read-region`): it reads the world as the
  last tick left it, and a count that missed the run's own edits would disagree with
  `block_at` in the same run. An area is read whole or not at all (more than 32,768
  cells, a cell not loaded or a type the game lacks fails the run), as a fill is
  checked; a count that left out what isn't loaded would be wrong without saying so.
  `world.count` with an `in:` is the block count; without one it counts things, as
  before. `place.block` rounds each number down and `cell.centre` adds half a block on
  each axis [decided under the owner's delegation, 2026-12-02]. <!-- proof: test e2e/manifold/tests/area_reads.rs::an_area_is_counted_and_searched_for_a_type_of_block; test e2e/manifold/tests/proofs_e_blocks.rs::an_area_too_big_or_not_loaded_fails_the_run; test crates/patina-db/tests/blocks_backend.rs::counting_a_type_the_game_lacks_fails_the_run -->

## Creatures

- A creature's brain stays data: the engine's brain files declare senses, memories,
  activities, how it chooses and its state trees, and keep it traceable, cheap (level of
  detail and the AI budget), deterministic and hot-reloadable. Scripts fill in only what
  data can't say, and talk back through memories and events. Most creatures need no
  script [H1]. <!-- proof: test e2e/manifold/tests/magpie.rs::a_magpie_steals_its_favourite; test e2e/manifold/tests/magpie.rs::a_live_edit_of_a_hook; test e2e/manifold/tests/magpie.rs::the_hook_cost_is_the_ai_budgets; test e2e/manifold/tests/magpie.rs::never_from_a_friend; test e2e/manifold/tests/magpie.rs::a_scripted_brain_replays_the_same -->
- A brain file names script code with `Script("name")`: something on one of the
  creature's own components (`Script("Magpie.shininess")` when two have it), or on a world
  component with `world.`. Each slot expects a shape: a consideration's `input` a
  compute-only function returning a number, a task a function returning `Outcome`, a
  target a setting, `var` or compute-only function giving an entity or position, a
  condition a compute-only function returning `bool`, an impulse an `event` [H2]. <!-- proof: test crates/patina-db/tests/creatures_check.rs::a_name_two_components_have_is_written_with_its_component; test crates/patina-db/tests/creatures_check.rs::each_place_takes_its_shape; test crates/patina-db/tests/creatures_check.rs::a_hooks_signature_is_the_scripts_error; test crates/patina-db/tests/creatures_check.rs::an_event_is_heard; error P0481; error P0482; test crates/patina-db/tests/creatures_check.rs::a_world_components_function_is_a_hook; test crates/patina-db/tests/creatures_check.rs::a_world_hook_is_checked_both_ways; test crates/patina-db/tests/creatures_backend.rs::a_world_components_function_is_a_hook_on_no_component; ladder conformance/H2; test e2e/manifold/tests/magpie.rs::a_world_components_function_weighs_a_steal -->
- The compiler reads brain files and checks both ways: wrong names and shapes are errors
  in the brain file, deleting a used function is an error in the script, renaming a var,
  a function or a component updates both (the language server's rename), and a
  component's rename its keys in the archetypes too [the owner's decision, 2026-12-05].
  Shared and
  parent brains are checked per creature: a brain's names are resolved against every
  archetype that runs it, directly or through a child brain merged as the engine merges
  it, and a name some such archetype lacks is an error naming it [the owner's decision,
  2026-12-04]. Data passes no arguments; reuse comes from components. No global keys: hook names are kept per mod, so a brain
  file names its own mod's code as above and another mod's with that mod's name
  (`Script("base-logic:flee_score")`). Code in the brain's own mod needs no `pub`; a hook
  another mod's brain names must be `pub` (X4), and it runs as its own mod [H2; hooks
  from other mods agreed with the script-host-access engine spec, 2026-11-10]. <!-- proof: test crates/patina-db/tests/creatures_check.rs::a_name_no_script_has_is_the_brain_files_error; test crates/patina-db/tests/creatures_check.rs::removing_a_named_function_while_watching_is_the_scripts_error_too; test crates/patina-db/tests/creatures_check.rs::a_brain_names_another_mods_function_by_its_surface; error P0480; error P0490; test crates/patina/tests/lsp_rename.rs::a_function_renamed_follows_into_the_brain_files_that_name_it; test crates/patina-db/tests/creatures_parents.rs::a_parents_names_are_checked_against_each_creature_that_runs_it; test crates/patina-db/tests/creatures_parents.rs::a_creature_carrying_what_its_brain_names_checks; test crates/patina-db/tests/creatures_parents.rs::a_creatures_own_brain_names_what_it_lacks; test crates/patina-db/tests/creatures_parents.rs::an_activity_a_child_removes_is_not_its_creatures; test crates/patina-db/tests/creatures_parents.rs::a_patch_of_an_archetype_changes_the_brain_it_runs; test crates/patina-db/tests/creatures_parents.rs::a_child_remembers_what_its_parent_lists; test crates/patina-db/tests/creatures_parents.rs::a_brain_file_reads_its_parent_and_whether_it_is_abstract; error P0628; test e2e/manifold/tests/magpie.rs::a_hook_another_mod_offers_runs_as_its_own_mod -->
- Another mod's `Script("mod:name")` is checked against that dependency's published
  surface, which lists each `pub` component's `pub` functions with whether they compute
  only. A mod that isn't a dependency is an error naming the fix. Renaming a function updates
  the brain files of its own mod that name it (the language server's rename); another
  mod's brain files that name a `pub` one break, and the build says what broke [decided
  under the owner's delegation, 2026-11-16]. <!-- proof: test crates/patina-db/tests/creatures_check.rs::a_surface_lists_its_pub_functions_and_which_compute_only; test crates/patina-db/tests/creatures_check.rs::a_brain_names_another_mods_function_by_its_surface; test crates/patina-db/tests/creatures_check.rs::another_mods_function_needs_the_dependency; test crates/patina/tests/creatures_driver.rs::a_dependencys_verdict_reaches_the_brain_that_names_it; error P0483; test crates/patina/tests/lsp_rename.rs::a_function_renamed_follows_into_the_brain_files_that_name_it -->
- A score (consideration) takes the candidate target, typed from the brain file, or nothing,
  and returns a plain number in its natural scale; the brain file maps it with `min`,
  `max` and a curve. Values with units are made plain first (`distance / 1m`) [H3]. <!-- proof: test crates/patina-db/tests/creatures_check.rs::a_hooks_signature_is_the_scripts_error; test crates/patina-db/tests/creatures_check.rs::a_bird_whose_hooks_fit_checks; error P0485; error P0486 -->
- Scores, conditions and target functions compute only: they read anything (settings,
  vars, the target, memories, world queries) but change nothing: no `wait`, var changes,
  `emit`, world edits, items, `tell`, `start` or `random`. The checker infers this (no
  keyword; the studio shows a "computes only" badge), the same rule as closures and
  struct functions. The engine checks it too, running them in its read-only mode, and the
  checker takes what counts as a change from the host description's effect classes, not
  from a list of its own. Fuel-limited: out of fuel scores 0 and is flagged [H3]. <!-- proof: test crates/patina-db/tests/creatures_check.rs::a_score_changes_nothing; test crates/patina-db/tests/creatures_check.rs::random_is_refused_for_its_own_reason; test crates/patina-db/tests/creatures_check.rs::a_score_reads_what_it_likes; test crates/patina-db/tests/creatures_check.rs::a_target_and_a_score_with_nothing_to_score_say_when_they_run; error P0491; test e2e/manifold/tests/magpie.rs::a_score_out_of_fuel_scores_zero_and_is_flagged; test crates/patina-db/tests/creatures_backend.rs::a_score_and_a_target_run_with_their_domains_to_read_only -->
- The checker follows the rule through every function called and errors at the first
  change. What the engine's read mode admits comes from the host's `call_modes`, so a
  `kept` member counts as a change [decided under the owner's delegation, 2026-11-16]. A
  call on another entity's function that computes only is allowed, the mod's own as its
  body shows and another mod's as its surface says (creatures-1b, below). A call through
  a trait counts as a change only when the trait marks the function `acts`; an unmarked
  one computes only (C16, trait-remainders). <!-- proof: test crates/patina-db/tests/creatures_check.rs::a_change_through_a_call_is_said_at_the_call; test crates/patina-db/tests/creatures_check.rs::a_score_changes_nothing; test crates/patina-db/tests/creatures_check.rs::a_score_calls_another_entity_s_function_that_computes_only; test crates/patina-db/tests/creatures_check.rs::a_score_calls_another_mod_s_function_its_surface_says_computes_only; test crates/patina-db/tests/creatures_check.rs::a_score_calls_a_trait_function_that_isnt_marked_acts -->
- A step (task) is a function returning `Outcome`: `.done`, `.failed`, or `.failed(reason)`
  with one of the engine's fail codes (`.full`, `.target_gone`, `.timeout`…), which goes
  into the brain's trace (`other` when none is given). `.failed` counts toward the thrash
  rule and the brain chooses again. Every way out must say how it ended. It can `wait`,
  may take the target typed from the brain file, and runs beside built-in steps [H4]. <!-- proof: test crates/patina-db/tests/creatures_check.rs::failed_is_failed_other; test crates/patina-db/tests/creatures_check.rs::fail_is_the_engines_fail_codes; test crates/patina-db/tests/creatures_check.rs::every_way_out_of_a_task_says_how_it_went; test crates/patina-db/tests/creatures_check.rs::a_task_waits_for_a_time_or_a_call; test e2e/manifold/tests/magpie.rs::a_full_nest_gives_up; error P0493; test e2e/manifold/tests/magpie.rs::a_tasks_failures_count_toward_the_thrash_rule -->
- When the brain switches activity, or the creature unloads or goes offline, a running
  step is stopped at its current wait like a cancelled `Task`: changes before that wait
  stay, `defer` cleans up, and the brain chooses afresh on return. Steps return a value
  rather than `fails`, because giving up is a normal result, not something to undo [H4]. <!-- proof: test e2e/manifold/tests/magpie.rs::stopped_at_its_wait; test e2e/manifold/tests/magpie.rs::an_unload_stops_the_task; test crates/patina-db/tests/creatures_backend.rs::a_stopped_task_runs_its_defers_and_nothing_else; test e2e/manifold/tests/magpie.rs::a_restart_mid_task -->
- A task's paused state (its frames and its wake) travels to the engine with each call,
  and the engine keeps it with the running task, never saved, up to 16 KiB; past that the
  task fails `other` with words. A task asked before its wake runs nothing. `wait until`
  and `start` are refused inside a task. After a code reload, a waiting task carries on if
  its frames still match a wait the new code has: each task hook declares the waits its
  frames may be at. Otherwise the task fails (`other`), saying why, without running its
  `defer`s, and the creature chooses afresh on the new code [the owner's decision,
  2026-12-04: the old code isn't kept to run them; this entry first had the engine stop
  the task on the old code so its `defer`s ran]. Each hook also declares its
  component, and a creature without that component doesn't link the hook; the slot keeps
  its default [decided under the owner's delegation, 2026-11-16; the stop on the old code
  and the declared waits and component 2026-11-19, built 2026-11-19 (D13, D15)]. <!-- proof: test crates/patina-db/tests/creatures_backend.rs::a_task_pauses_with_its_frames_and_carries_on; test crates/patina-db/tests/creatures_check.rs::a_task_starts_no_task; test crates/patina-db/tests/creatures_check.rs::a_task_waits_for_a_time_or_a_call; test crates/patina-db/tests/creatures_reload.rs::a_task_carries_on_when_its_wait_is_still_there; test crates/patina-db/tests/creatures_reload.rs::a_task_whose_wait_changed_fails_and_says_why; test crates/patina-db/tests/creatures_backend.rs::hooks_name_their_component_and_a_task_its_waits; test crates/patina-db/tests/creatures_backend.rs::an_agent_without_the_component_is_told_in_words; error P0492; test e2e/manifold/tests/magpie.rs::a_task_paused_past_16_kib_fails_in_words -->
- When a creature is despawned, its running task's stop runs at the engine's next flush
  point in the same tick and sees the creature as it was. Writes to the gone creature are
  dropped, and "at its feet" is where it stood. A placement on the ground where no chunk
  is loaded is refused, and what the creature carried stays carried
  [decided under the owner's delegation, 2026-11-16]. <!-- proof: test e2e/manifold/tests/magpie.rs::a_despawned_magpies_task_stops_and_lets_go_where_it_stood; test e2e/manifold/tests/magpie.rs::a_despawned_magpies_stop_drops_its_own_writes_and_others_apply; test e2e/manifold/tests/magpie.rs::a_despawned_magpies_placement_where_no_chunk_is_loaded_is_refused -->
- An activity whose own step picks up its target keeps that target while the creature
  carries it, even though the pick-up cleared the memory it came from. While it carries it,
  the same activity's other targets aren't candidates; other activities compete as always
  [decided under the owner's delegation, 2026-11-16, engine asks E22 and E24]. <!-- proof: test e2e/manifold/tests/magpie.rs::a_magpie_steals_its_favourite; test e2e/manifold/tests/magpie.rs::while_it_carries_one_the_steals_other_targets_are_no_candidates -->
- `look_at` turns the creature's head; a task's look is let go when the task ends. A brain
  hook turning its own creature's head needs no `entity.others`
  [decided under the owner's delegation, 2026-11-16]. <!-- proof: test e2e/manifold/tests/magpie.rs::a_task_lets_go_of_its_look -->
- `on given(stack:, by:)` takes its values by position. A handler that names no stack
  leaves the gift where it landed; one that does lifts it from its slot inside the run, so
  a failed run puts it back [decided under the owner's delegation, 2026-11-16]. <!-- proof: test crates/patina-db/tests/creatures_check.rs::on_given_names_the_gift_and_the_giver; test crates/patina-db/tests/creatures_backend.rs::a_gift_is_lifted_from_its_slot_and_handed_on; test e2e/manifold/tests/magpie.rs::a_gift_befriends; test e2e/manifold/tests/magpie.rs::a_failed_gift_run_puts_the_lifted_stack_back -->
- `defer { … }` runs when the block it's written in ends, however it ends: any `return`,
  reaching the end, or being stopped (an activity switch, `cancel()`, unloading), in which
  case it runs at the paused wait. It counts only once reached; several run last first; it
  belongs to its block, so in a loop it runs each pass. A stopped chain of calls unwinds
  innermost first. No `wait` inside and it can't fail; if the function fails, the undo
  covers its defers too. The engine releases its own resources; `defer` is for the
  script's state. This settles clean-up when a task is cancelled [H5]. <!-- proof: test crates/patina-ir/tests/review_defer_slots.rs::a_defer_runs_when_its_block_ends; test crates/patina-ir/tests/review_defer_slots.rs::a_cancel_inside_a_block_runs_its_defer; test crates/patina-ir/tests/loop_exits.rs::the_bodys_defers_run_on_the_way_out; test crates/patina-db/tests/creatures_run.rs::a_stopped_task_runs_its_defers_innermost_first; test e2e/manifold/tests/magpie.rs::stopped_at_its_wait; error P0805; test crates/patina-ir/tests/proofs_c_defers.rs::several_defers_in_one_block_run_last_first; test crates/patina-ir/tests/proofs_c_defers.rs::a_failed_functions_undo_covers_its_defers; test crates/patina-ir/tests/proofs_c_defers.rs::a_failure_passed_up_runs_the_defers_it_leaves -->
- A `match` arm and an `if` or `else` branch are blocks: a `defer` in one runs when that
  arm or branch ends. A `defer` inside a `defer`'s body runs when the outer body ends.
  `return` and `fail` are errors inside a `defer`
  [decided under the owner's delegation, 2026-11-11]. <!-- proof: test crates/patina-ir/tests/review_defer_slots.rs::a_defer_runs_when_its_block_ends; test crates/patina-ir/tests/review_defer_slots.rs::a_defer_in_a_branch_of_a_value_if_runs_when_the_branch_ends; test crates/patina-ir/tests/review_defer_slots.rs::a_defer_inside_a_defer_runs_when_the_outer_body_ends; test crates/patina-db/tests/review_sema_rules.rs::w12b_a_defer_does_not_return_or_fail; error P0816 -->
- Scripts talk to a brain through memories: `brain.remember(kind, value:, for:)`,
  `brain.recall(kind)` and `brain.forget(kind)`, typed by the kind declared in data
  (lasting as the kind says unless `for:` overrides it). Writing one wakes the creature
  and is itself the brain's memory event, so impulses and transitions react to it [H6].
  The value is labelled, following the rule that the first argument is bare and the rest
  are labelled; it holds for the engine's prelude as for creators, as rung 11 decided for
  `set_block` [decided under the owner's delegation, 2026-11-16]. <!-- proof: test crates/patina-db/tests/creatures_check.rs::recall_and_remember_are_typed_by_the_kind; test crates/patina-db/tests/creatures_check.rs::a_memory_the_brain_doesnt_list_is_refused; test crates/patina-db/tests/creatures_backend.rs::a_gift_is_lifted_from_its_slot_and_handed_on; test e2e/manifold/tests/magpie.rs::never_from_a_friend; error P0487 -->
- `brain.style = @game:tame` sets the engine's styles (allow, forbid or scale activities):
  the lever for moods. `Event([Script("name")])` reaches the brain through engine signals
  when nothing needs remembering. `brain.activity`, `brain.target` and
  `on brain.activity_changed(from:, to:)` are for following along. Scripts never choose
  the activity; forcing behaviour is a memory with a high-rank impulse, or a style [H6]. <!-- proof: test crates/patina-db/tests/creatures_asks.rs::a_brain_s_style_is_read_and_set_by_its_key; test e2e/manifold/tests/magpie.rs::the_engine_asks_in_a_session; test e2e/manifold/tests/magpie.rs::a_gift_is_remembered_as_its_kinds_say; test e2e/manifold/tests/magpie.rs::a_magpie_is_followed_along; test crates/patina-db/tests/creatures_follow.rs::a_score_reads_the_activity_and_its_target; test crates/patina-db/tests/proofs_c_creatures.rs::scripts_cant_choose_the_activity; error P0310 -->
- Script hooks follow the brain's detail tiers (Full, Reduced, Dormant) because the brain
  calls them, and the fuel they use is charged as work units in the shared AI budget.
  Under heavy load the engine's last degradation step skips script scores for Reduced
  creatures; a skipped score counts as 0 [H7]. <!-- proof: test e2e/manifold/tests/magpie.rs::the_hook_cost_is_the_ai_budgets; test e2e/manifold/tests/magpie.rs::a_skipped_score_is_zero -->
- A component's own timers on a creature pause while it is dormant and get `on catch_up`
  on waking (dormant counts as away, as in B5). `brain.keep_awake = true` pins one awake.
  The studio, `/ai budget` and the profiler show each hook's cost, per hook rather than
  per creature [H7]. `/ai budget` prints a line per hook under the classes' totals: its
  calls and work units that tick (r7/engine-levers). (Not built: the studio.) <!-- proof: test e2e/manifold/tests/catch_up.rs::a_sleeping_hive_catches_up_when_it_wakes; test crates/patina-db/tests/creatures_follow.rs::code_pins_its_creature_awake; test e2e/manifold/tests/magpie.rs::a_gift_is_remembered_as_its_kinds_say; test e2e/manifold/tests/magpie.rs::the_hook_cost_is_the_ai_budgets; test e2e/manifold/tests/magpie.rs::ai_budget_prints_a_line_per_hook; not-built the studio; test e2e/manifold/tests/magpie.rs::the_profiler_shows_each_hooks_cost -->
- The wake's catch-up is the reload's: the engine stamps an entity carrying a component
  with a catch-up when it goes to sleep (`Dormant` added, whatever put it down: the AI's
  LOD pass for a creature) and queues the same `Entity.catch_up` (host event 33) when it
  wakes, `away` the time asleep and `missed` its timer's runs in it. No event of its own,
  no new binding: `Entity.lod_changed` is left out, and the compiler builds nothing new
  for it. One saved while asleep is saved with its sleep's stamp, so a restore counts
  the time it slept before the save too; one that unloads asleep is never also heard
  waking [catch-ups; decided under the owner's delegation, 2026-12-04]. <!-- proof: test e2e/manifold/tests/catch_up.rs::a_sleeping_hive_catches_up_when_it_wakes; test e2e/manifold/tests/proofs_c_catch_up.rs::a_hive_saved_asleep_counts_its_sleep_before_the_save -->
- A player rejoining is their body reloading (B5's "when their entity reloads"): the
  engine stamps the player record at each capture and queues the body's catch-up when
  they join again, `away` the play time (and credited server-off time) since the record
  was captured, so a component on a body hears the time its player was gone, once, before
  its timers [catch-ups; decided under the owner's delegation, 2026-12-04]. <!-- proof: test e2e/manifold/tests/catch_up.rs::a_hive_on_a_players_body_catches_up_when_they_rejoin; test e2e/manifold/tests/proofs_c_catch_up.rs::a_rejoins_away_counts_the_credited_server_off_time -->

How creatures-1 built these [built 2026-11-20; each call below decided by the owner,
2026-11-20, accepting the provisional call]:
- **`brain.activity`** is an `Activity?`, a key of the brain's data (`@game:steal`), none
  while the creature idles; **`brain.target`** is an `Entity?`, none when the activity is
  about a place. Both read anywhere, a score included. The decided H6 writes the change
  event's values as activities; here `on brain.activity_changed(from:, to:)`, heard through
  `needs brain: Brain`, hands `Activity?` values, none for idle (idle is not an activity
  of its own). <!-- proof: test crates/patina-db/tests/creatures_follow.rs::a_score_reads_the_activity_and_its_target; test crates/patina-db/tests/creatures_follow.rs::a_handler_follows_the_activity_and_its_target; test crates/patina-db/tests/creatures_follow.rs::an_activity_is_one_the_brain_declares; test e2e/manifold/tests/magpie.rs::a_magpie_is_followed_along -->
- **`on brain.target_changed(from: Entity?, to: Entity?)`** has the shape of
  `activity_changed`; the engine's activity and score beside it aren't handed on. <!-- proof: test crates/patina-db/tests/creatures_follow.rs::a_handler_follows_the_activity_and_its_target; test e2e/manifold/tests/magpie.rs::a_magpie_is_followed_along -->
- **`brain.keep_awake = true` is set and never read**: the prelude's `host set`. Reading it
  is an error (P0226), and setting it is a change, so not in a score. <!-- proof: test crates/patina-db/tests/creatures_follow.rs::keep_awake_is_set_not_read; test crates/patina-db/tests/creatures_follow.rs::code_pins_its_creature_awake; test crates/patina-db/tests/creatures_check.rs::a_score_changes_nothing; error P0226 -->
- **A memory of a tick reads as how long ago it was**, on the play clock (a `time`), and is
  remembered as how long ago (`value: 0s` is now), as the engine's memory age gives it to a
  brain. <!-- proof: test crates/patina-db/tests/creatures_follow.rs::a_list_and_a_tick_are_remembered_as_their_kinds_say; test e2e/manifold/tests/magpie.rs::a_gift_is_remembered_as_its_kinds_say -->
- **A memory of a list of entities** is `[Entity]`, and a list longer than its kind holds
  fails the run in words. <!-- proof: test crates/patina-db/tests/creatures_follow.rs::a_list_and_a_tick_are_remembered_as_their_kinds_say; test e2e/manifold/tests/magpie.rs::a_gift_is_remembered_as_its_kinds_say; test crates/patina-db/tests/proofs_c_creatures.rs::a_list_longer_than_its_kind_holds_fails_the_run -->
- **`Event([Script("name")])`** names an event a component of the creature declares, and
  `emit` of it raises the brain's signal on the emitting entity. The event's values don't
  reach the brain. A brain hears its own mod's events only: another mod's or a world
  component's is P0484. <!-- proof: test crates/patina-db/tests/creatures_check.rs::an_event_is_heard; test crates/patina-db/tests/creatures_check.rs::a_world_task_and_a_world_setting_are_not_built; test e2e/manifold/tests/magpie.rs::a_gift_is_remembered_as_its_kinds_say; error P0484; test crates/patina-db/tests/proofs_c_creatures.rs::another_mods_event_is_refused_with_p0484; test crates/patina-db/tests/proofs_c_creatures.rs::an_events_values_dont_reach_the_brain -->
- **`Brain.hold_look` is left out** ([host-api.md](host-api.md)): a script's look is
  `entity.look_at`. `Brain.pause_path`, first left out too, is reached since: a follower's
  `pause()` (reach). <!-- proof: test crates/patina-db/tests/reach_path.rs::a_follower_is_given_a_speed_and_paused_and_goes_on; test crates/patina-db/tests/proofs_c_creatures.rs::brain_hold_look_is_left_out; error P0206 -->

How creatures-1b built the rest [built 2026-11-20 on the engine's creatures-1 asks
E1-E3; each call below PROVISIONAL, owner to confirm, with its alternative]:
- **`brain.style` is a `BrainStyle?`, a style's key** (`brain.style = @game:tame`; `= none`
  clears it). The styles are the `data/styles/` files of the mod and its dependencies.
  The set takes effect when the run succeeds; a key the world's data lacks, or a body with
  no brain, fails the run at the line, and against an engine without `brain_style` a mod
  that names one isn't built. The type is named `BrainStyle` because the prelude's
  `Style` is already `tell`'s text style. The alternative: `Style` for the brain's, and
  text styles renamed. <!-- proof: test crates/patina-db/tests/creatures_asks.rs::a_brain_s_style_is_read_and_set_by_its_key; test crates/patina-db/tests/creatures_asks.rs::a_style_is_set_with_eq_and_is_a_style; test crates/patina-db/tests/creatures_asks.rs::a_style_no_data_declares_is_refused; test crates/patina-db/tests/creatures_asks.rs::a_mod_with_no_style_has_no_style_glue; test e2e/manifold/tests/magpie.rs::the_engine_asks_in_a_session; test crates/patina-db/tests/proofs_c_creatures.rs::a_style_set_to_none_is_cleared; test crates/patina-db/tests/proofs_c_creatures.rs::a_style_set_on_a_body_with_no_brain_fails_the_run; test crates/patina-db/tests/proofs_c_creatures.rs::a_style_against_an_engine_without_brain_style_is_not_built -->
- **A memory of a tag is a `Tag`**: `brain.remember(@game:mark, value: @game:tag/shiny)`,
  and `recall` gives a `Tag?`. The engine keeps the tag's id in this world and a save
  keeps its key; remembering a tag the world's data doesn't declare fails the run. <!-- proof: test crates/patina-db/tests/creatures_asks.rs::a_tag_is_remembered_as_its_id_and_recalled_as_its_key; test crates/patina-db/tests/creatures_asks.rs::a_tag_this_world_lacks_fails_the_run_at_remember; test e2e/manifold/tests/magpie.rs::the_engine_asks_in_a_session; test e2e/manifold/tests/magpie.rs::a_tag_memory_keeps_its_key_across_a_restart -->
- **A score, a condition or a target may call another entity's function that computes
  only**: the mod's own, as its body shows (one that changes something is P0491, saying
  what it does), or another mod's, as its surface says (`// computes only`) when the
  engine admits `call_on` in its read mode. Against an engine that doesn't, a call on
  another mod's entity counts as a change, while the mod's own needs nothing of the
  engine (its entry writes nothing back). A struct's function that doesn't act may make
  the same calls, sharing the rule. A trait's function counts as a change when its trait
  marks it `acts` (C16).
  The alternative: every call on another entity a change, as before. <!-- proof: test crates/patina-db/tests/creatures_check.rs::a_score_calls_another_entity_s_function_that_computes_only; test crates/patina-db/tests/creatures_check.rs::a_score_calls_another_mod_s_function_its_surface_says_computes_only; test crates/patina-db/tests/creatures_asks.rs::another_entity_s_function_that_computes_only_writes_nothing_back; test e2e/manifold/tests/magpie.rs::the_engine_asks_in_a_session; error P0491; test crates/patina-db/tests/proofs_c_creatures.rs::a_struct_function_makes_the_same_calls_a_score_does; test crates/patina-db/tests/creatures_check.rs::a_score_calls_a_trait_function_that_isnt_marked_acts -->

## Input and prediction

- Input actions are declared in data (key, kind, Simulation or Local scope, default keys
  and pad buttons, rebindable). Scripts name them like assets: `on press(@game:grapple)`,
  `on release(@game:grapple, held: time)`, `entity.input.held(…)`, and
  `entity.input.value(…)` for axes. The compiler checks the action exists and its kind;
  the studio offers to create a missing one. Local actions are handled only by client
  code. Presses go to components on the player who pressed. `{@game:grapple}` in text
  shows the player's own binding [P1]. <!-- proof: test crates/patina-db/tests/client_team.rs::server_code_reads_what_a_body_s_player_holds; test crates/patina-db/tests/client_team.rs::a_local_action_is_client_code_s_alone; test crates/patina-db/tests/client_team.rs::a_button_has_no_value; test crates/patina-db/tests/text_per_reader.rs::an_action_in_text_is_the_readers_binding; test crates/patina-db/tests/reference.rs::every_example_in_the_reference_compiles; error P0514; error P0515 -->
- Code runs on the server by default. `predicted on …` also runs on the presser's machine
  on the same input tick; if the server's answer differs, the presser's copy is undone
  (vars back to the server's, sounds cut, effects stopped, motions removed, position
  re-predicted). Predicted handlers are `predicted on press`, `predicted on release` and
  `predicted on entity.motion.ended` (of a motion predicted code started). Other events,
  including `use`, run on the server. Undoing isn't ending, so `defer` doesn't run. Only
  the presser predicts; a predicted cue plays at once for them and is sent only to the
  others. `server { }` inside predicted code is skipped on the presser's machine.
  `client` code runs on every machine and only changes looks [P2; the handler set agreed
  with the script-host-predicted engine spec, 2026-11-09]. <!-- proof: test e2e/manifold/tests/frost.rs::a_cast_is_predicted_at_once_and_kept; test e2e/manifold/tests/frost.rs::a_cast_the_server_refuses_is_undone; test crates/patina-db/tests/predicted.rs::predicted_and_server_belong_together; test e2e/manifold/tests/probes_predicted.rs::a_predicted_release_agrees_on_both_machines; test e2e/manifold/tests/probes_predicted.rs::a_cue_in_a_server_block_is_heard_by_another_player; test e2e/manifold/tests/grapple.rs::the_end_handler_is_told_why; test crates/patina-db/tests/grapple.rs::q3_client_code_changes_only_looks; error P0830; test e2e/manifold/tests/proofs_r7_a_undo.rs::an_undone_prediction_runs_no_defer_and_its_motion_is_taken_back -->
- A predicted handler has its own fuel, the same grant on the presser's machine and on
  the server, so a predicted part that runs out on the presser's machine runs out on the
  server too and both fail the run alike. No allowance is added on the server for the
  run's `server { }` blocks: neither executor can refill a guest's fuel inside an
  import, so a block's work spends from the run's one grant on the server, and a block
  that takes the server's run past it fails the run there, which the presser's machine
  then undoes [the owner's decision, 2026-12-05, replacing "the server gives its
  `server { }` blocks an allowance of their own on top, so server-only work never eats
  into the predicted part's share"; built in the engine, r7/predicted:
  `manifold-host-core/src/predicted.rs` grants `REACTION_FUEL` on both machines]. At
  most 32 predicted handlers run for one input tick of one player [P2]. <!-- proof: test e2e/manifold/tests/proofs_f_predicted.rs::a_predicted_part_runs_out_of_fuel_on_both_machines; test e2e/manifold/tests/proofs_f_predicted.rs::a_server_blocks_work_spends_the_runs_own_fuel_on_the_server; test e2e/manifold/tests/proofs_f_predicted.rs::at_most_32_predicted_handlers_run_for_one_press -->
- Predicted code reads only what the player's machine has: its own body and aim,
  settings, synced vars (anyone's) and loaded blocks; reading a plain `var` is an error.
  It changes only what the engine can predict and undo: its component's own synced vars,
  a `Cooldown` of any `per` (its time is a reaction cooldown the player's machine knows:
  the user's, or the Cooldown's own entity's for `per: everyone`; ladder-on-base,
  2026-11-21, the orchestrator's call), motions and tags on its own body, and cues. World edits, items, damage,
  other entities and players, `tell`, `start`, `emit` and `request` go in `server { }`;
  `wait` isn't allowed. `server { }` is a statement. Called functions are checked the
  same way; another mod's function may be called only if its interface marks it safe in
  predicted code (X6), and the engine refuses an unmarked one on the presser's machine as
  a backstop [P3; cooldowns and the mark agreed with the script-host-predicted engine
  spec]. <!-- proof: test crates/patina-db/tests/predicted.rs::predicted_code_that_only_the_server_may_run_is_refused; test crates/patina-db/tests/predicted.rs::a_function_predicted_code_calls_is_checked_too; test e2e/manifold/tests/frost.rs::a_cast_is_predicted_at_once_and_kept; test crates/patina-db/tests/x4_calls.rs::a_dependencys_extend_function_runs_as_its_mod; error P0832; error P0833; error P0835; error P0838; error P0845; test crates/patina-db/tests/proofs_c_input.rs::another_mods_unmarked_function_is_refused_in_predicted_code; test crates/patina-db/tests/proofs_c_input.rs::a_per_everyone_cooldown_is_started_from_predicted_code -->
- **Tags read like a list** [P3; decided by the owner, 2026-11-21; built by
  tags-and-cues]: `entity.tags.contains(@t)`, `entity.tags.add(@t)` and
  `entity.tags.remove(@t)`, the verbs lists use. Predicted code adds and removes only on
  its own body, through the press's reaction (`predicted#set-tag`), outside
  `server { }` (P0826 inside: the player's machine skips it); elsewhere a change is
  P0825. Predicted code reads its own body's tags through the press, and another
  entity's only in `server { }`, where any entity's are read (`entity#has-tag`). Client
  code has none. `tags` is a view of the entity, as `input` is, not a list value. `has_tag`
  stays as the older spelling outside predicted code; in predicted code `tags.contains`
  is the one spelling [the owner's decision, 2026-12-04; the view, the block rule and keeping `has_tag` decided
  under the owner's delegation, 2026-11-21; the alternative to keeping it, refusing it
  with a fix, breaks mods for a rename]. <!-- proof: test crates/patina-db/tests/tags_and_cues.rs::predicted_code_reads_and_changes_its_own_bodys_tags_through_the_press; test crates/patina-db/tests/tags_and_cues.rs::each_tag_mistake_says_where_tags_change; test crates/patina-db/tests/tags_and_cues.rs::another_entitys_tags_are_read_in_a_server_block_in_predicted_code; test crates/patina-db/tests/tags_and_cues.rs::client_code_has_no_tags; test crates/patina-db/tests/tags_and_cues.rs::server_code_asks_the_engine_whether_an_entity_has_a_tag; test e2e/manifold/tests/tags_and_cues.rs::a_press_tags_the_body_the_server_reads_it_and_a_kept_cue_stops; error P0825; error P0826 -->
- Motions are Patina, run by the engine. A motion is a struct offering the `Motion` trait,
  whose `step(body: Body, input: StepInput) -> Step` returns `.keep(velocity)` or
  `.end(reason)`; as a struct function it computes only (the engine runs it in its pure
  mode, with no reads of the world), and P7 keeps it deterministic. Each movement step,
  inside its movement code and on both machines, the engine calls the running motion's
  `step`, applies collisions and ground, reports `on entity.motion.ended(why:)`, and
  replays steps when the owner's machine corrects itself. One motion at a time:
  `entity.motion.start(m)`, `stop()`. The base library ships `Pull`, `Tether`, `Dash`,
  `Leap`, `Launch` and `Glide` (2026-12-04) with shortcuts (`entity.motion.pull(…)`), and
  they serve other mods,
  running as the base library; creators write their own the same way. Movement settings
  (`entity.movement.gravity`) are a second lever [P4, revised: first decided as fixed
  engine motions]: a player's body's gravity as a multiple of its world's (the engine's
  gravity scale, 0 to 4, `none` read for a body no player controls), set by server code
  (in predicted code, in `server { }`, as the engine's design for the lever has it),
  taking effect from the player's next press on both machines, so the player's machine
  predicts with it; it isn't saved, and a set needs `entity.movement` (built,
  r7/engine-levers: the engine's `motion.set-gravity-scale` and `gravity-scale`,
  feature `movement_gravity`). <!-- proof: test crates/patina-db/tests/grapple.rs::a_motions_step_is_as_the_trait_says; test crates/patina-db/tests/grapple.rs::the_grapple_links_with_its_motion; test e2e/manifold/tests/grapple.rs::a_grapple_is_predicted_pulls_and_ends_in_agreement; test e2e/manifold/tests/grapple.rs::the_end_handler_is_told_why; test e2e/manifold/tests/base_motions.rs::a_game_dashes_a_player_through_base_players_shortcut; test e2e/manifold/tests/base_motions.rs::a_game_launches_a_player_through_base_players_shortcut; test e2e/manifold/tests/base_motions.rs::a_game_leaps_a_player_through_base_players_shortcut; test e2e/manifold/tests/base_motions.rs::a_game_glides_a_player_through_base_players_shortcut; test crates/patina-db/tests/proofs_c_input.rs::tether_does_not_respond_to_the_movement_keys; test crates/patina-db/tests/proofs_c_input.rs::predicted_code_stops_its_bodys_motion_and_tethers_it; test crates/patina-db/tests/movement_settings.rs::a_set_is_the_engines_gravity_scale_of_the_body; test crates/patina-db/tests/movement_settings.rs::a_read_is_the_engines_scale_or_none; test crates/patina-db/tests/movement_settings.rs::each_refusal_of_a_set_fails_the_run; test crates/patina-db/tests/movement_settings.rs::it_is_server_codes_and_predicted_code_sets_it_in_a_server_block; test crates/patina-db/tests/movement_settings.rs::a_set_needs_entity_movement_in_the_mods_uses; test crates/patina-db/tests/movement_settings.rs::an_engine_without_movement_settings_builds_no_mod_that_uses_them; test e2e/manifold/tests/movement_settings.rs::a_game_lowers_a_players_gravity_and_her_throw_flies_higher; test e2e/manifold/tests/movement_settings.rs::a_gravity_set_in_a_server_block_applies_from_the_input_after_the_predicted_press -->
- `entity.aim` is the eye position and view direction from the press's input frame, so
  both machines cast the same ray: `entity.aim.trace(within:, hits:, shape:)` with
  `hits:` `.blocks`, `.entities` or `.anything` and `shape:` `.ray` or `.sphere(r)`. A
  `Hit` has `point`, `normal`, `distance`, `block`, `entity` and `region` (a key, the
  owner's decision of 2026-12-04 below D6's spawn). The server
  rewinds entities to where the player saw them, and its answer wins. `world.trace(from:,
  to:)` is for rays not from a player and is never rewound. The client only sends its
  aim [P5]. <!-- proof: test crates/patina-db/tests/trace_hits.rs::a_block_hit_reads_its_normal_and_its_cell; test crates/patina-db/tests/trace_hits.rs::a_hit_names_its_region_by_key; test crates/patina-db/tests/trace_hits.rs::an_aim_traces_a_ray_unless_it_is_given_a_sphere; test crates/patina-db/tests/trace_hits.rs::predicted_code_reads_them_and_client_code_is_refused; test e2e/manifold/tests/grapple.rs::a_spotters_entity_trace_agrees_on_both_machines; test crates/patina-db/tests/items_screens.rs::a_world_trace_computes_only_and_waits_for_server_code_in_predicted_code -->
- A `client component` exists on every machine that can see its entity; its `var`s belong
  to that machine and are never synced or saved. It reads settings, synced vars of what it
  `needs`, the rendered world, the camera, `me` (the player at this machine) and Local
  actions. It may draw for the frame (`draw.rope`, `line`, `ring`, `text`), play sounds
  and local effects, shake the camera, update HUD values and keep local vars; it can't
  change synced state, edit the world, touch items or call server code, and asks the
  server with a `request`. It may use real time, `random` and `dt`: `now()` in client code
  is that machine's own clock, the one its screens count down against, read at the call
  (the engine answers `world-time.now-ms` on a player's machine; against an engine that
  answers it on the server only, `now()` there is P0854) [the owner's decision,
  2026-12-05]. Server components
  can't need client ones. `on frame(dt:)` is fuel-limited per frame. Data stays the first
  choice for looks [P6]. <!-- proof: test crates/patina-db/tests/rope.rs::client_code_reads_what_its_machine_has_and_draws; test crates/patina-db/tests/rope.rs::a_client_components_var_is_its_machines_own; test crates/patina-db/tests/rope.rs::what_only_the_server_does_is_refused_at_its_line; test crates/patina-db/tests/rope.rs::a_server_component_cant_need_a_client_one; test crates/patina-db/tests/rope.rs::me_is_client_codes; test crates/patina-db/tests/rope.rs::drawing_is_client_codes; test crates/patina-db/tests/items_screens.rs::client_code_plays_a_sound_and_particles_here_and_shakes_the_camera; test e2e/manifold/tests/client_team.rs::a_hud_shows_a_var_client_code_keeps_on_this_machine; test e2e/manifold/tests/client_team.rs::client_code_s_request_reaches_the_server_s_handler; test e2e/manifold/tests/rope.rs::the_rope_is_drawn_on_the_pressers_machine_while_held; error P0854; error P0858; test crates/patina-db/tests/proofs_c_input.rs::client_code_uses_random_and_dt; test crates/patina-db/tests/client_time_screens.rs::client_code_reads_this_machines_real_time_where_the_engine_answers_it; test crates/patina-db/tests/client_time_screens.rs::the_engine_says_it_answers_real_time_on_a_players_machine; test e2e/manifold/tests/proofs_f_predicted.rs::on_frame_is_held_to_its_fuel_per_frame -->
- How rung 14 built client components [decided under the owner's delegation, 2026-11-17
  and 2026-11-18]:
  - A mod's client components compile into the same module as its server code, as the
    engine's `client` half. They don't go in a second module, and they reload the same way.
  - A client component is placed like any component, and its marker part and settings
    always replicate. Its `var`s are client-only parts of that machine's entity: never on
    the wire or in a save, gone when the entity leaves view, and untouched when a predicted
    run fails.
  - A mod has one frame system. It runs every client component's `on frame` on each
    entity carrying it, in source order, then makes one `draw-frame` call with the shapes
    the run collected.
  - A fault in one entity's `on frame` drops that entity's shapes and var changes for the
    frame and is reported in that machine's script problems with its line, without failing
    the run. The other entities still draw.
  - Fuel is the engine's per-mod frame grant, with no limit of Patina's own.
  - Client code reads its settings, its needs' synced vars, `entity`, `dt` and `me`.
  - Client code refuses each of these at its line ("Client code can only change how
    things look"):
    - server calls, a need's functions, `emit`, `start`, `wait`, amounts, and adding a
      component;
    - a write to anything but its own vars;
    - reading a `sync(viewers)` var. A `sync(owner)` var is read on its owner's machine
      since the owner's rule of 2026-11-24 (rung 14 refused it, P0855).
  - On a client an entity's id is that machine's handle, so ids compare only on one
    machine. `me` before this machine's body spawns ends that entity's frame, with no
    problem reported.
  - `entity.socket(@k)` written directly as a draw's end is the engine's socket anchor,
    resolved against the pose it draws that frame, with no engine call per frame. Used as
    a value, it asks for the drawn pose.
  - A socket key's name part is the model's socket name (`@base:hand_r` is `hand_r`),
    checked against the catalog.
  - The rope's style is fixed this rung, and looks come from data first.
  - Client code ran only on native hosts in rung 14; rung 15 (below) built the browser
    form, for predicted and client code together. <!-- proof: test crates/patina-db/tests/rope_backend.rs::the_rope_builds_with_one_client_frame_system; test crates/patina-db/tests/rope_backend.rs::a_fault_in_one_entity_drops_its_shapes_only; test crates/patina-db/tests/rope_backend.rs::a_socket_as_a_value_is_asked_of_the_drawn_pose; test crates/patina-db/tests/rope_backend.rs::me_is_the_body_at_this_machine; test crates/patina-db/tests/rope_backend.rs::a_client_var_is_kept_on_each_body; test crates/patina-db/tests/rope.rs::what_only_the_server_does_is_refused_at_its_line; test crates/patina-db/tests/rope.rs::a_var_only_the_server_has_is_refused; test e2e/manifold/tests/rope.rs::a_client_var_is_untouched_by_a_failed_predicted_run; test e2e/manifold/tests/rope.rs::a_fault_in_on_frame_is_a_problem_in_that_machines_log; test e2e/manifold/tests/rope.rs::an_observers_machine_draws_it_and_stops_when_it_leaves_view; test e2e/manifold/tests/rope.rs::me_is_the_player_at_this_machine; error P0854; test crates/patina-db/tests/rope.rs::a_var_only_its_owner_has_is_read; test crates/patina-db/tests/proofs_c_input.rs::a_socket_key_is_checked_against_the_catalog -->
- How rung 15 brought Patina mods to the browser [decided under the owner's delegation,
  2026-11-18]:
  - `patina publish` builds the mod to ship, then hands the component to the engine's own
    packer (`cargo mod publish --component`), which transpiles it for the browser, runs
    the parity gate and packs the `.mod`. The packer's SDK must match the compiler's; a
    mismatch, a missing packer or a failed gate refuses the publish with its line.
  - The parity gate proves the browser runs a mod's code as native does: it runs every
    predicted handler and client frame system in both runtimes and compares what each did,
    every engine call and its arguments included. The browser half answers each engine
    call from what the native half recorded, so the gate tests the mod's code, not a copy
    of the engine.
  - The gate runs each case on a fixed stage: the mod's data and its declared
    dependencies', a floor and a wall across the presser's aim, and a target body. The
    receipt names the stage.
  - A case the gate can't compare (the stage can't answer as a player's machine would, or
    the code calls another mod) fails the publish. `--allow-uncompared` ships it anyway,
    and the receipt says so.
  - A mod in a development session reaches browser players without the gate, and a saved
    edit reloads in the browser between ticks: the next frame draws the new code, and the
    next press predicts it.
  - A mod that declares no system carries no system export.
  - Brushes and other kernel code don't run in the browser: it has no kernel executor yet
    (the engine's own track). <!-- proof: test crates/patina/tests/publish_driver.rs::a_publish_builds_to_ship_and_its_archive_is_the_packers; test crates/patina/tests/publish_driver.rs::a_packer_of_another_sdk_or_none_is_refused_before_anything_is_built; test crates/patina/tests/publish_driver.rs::a_packer_that_refuses_publishes_nothing_and_says_why; test crates/patina/tests/publish_driver.rs::the_packers_process_is_asked_as_cargo_runs_it; test e2e/manifold/tests/publish.rs::each_example_mod_publishes_with_its_browser_form; test e2e/manifold/tests/publish.rs::every_case_of_the_examples_is_compared_and_runs; test e2e/manifold/tests/browser_dev.rs::a_dev_mod_reaches_a_browser_player; test e2e/manifold/tests/browser_dev.rs::its_saves_reload_in_the_browser; test e2e/manifold/tests/proofs_r7_a_publish.rs::a_case_the_gate_cant_compare_fails_the_publish; test crates/patina-db/tests/proofs_c_input.rs::a_mod_with_no_system_carries_no_system_export -->
- Client code can open a screen about what its machine already has, with no round trip:
  `me.open_screen(@base:questbook)` opens a screen whose subject is the player, their
  team, world, realm or experience, or an entity `on:` one. It can't open one that needs
  viewers (an entity's `sync(viewers)` state) [P6; agreed with the screens-from-scripts
  engine spec]. The refusal is of a screen whose bindings show a `sync(viewers)` var,
  which this machine may not have; a screen about an entity that shows only what this
  machine has opens. The build reads each screen's bindings: client code opening one that
  shows a `sync(viewers)` var of the mod's components is P0891 at the screen, whose help
  is to open it from server code [the owner's decision, 2026-12-05]. A mod's surface marks
  each `sync(viewers)` var of its components, `pub` or not (`// viewers Stall.bids`), so
  client code opening a dependency's screen that shows one is P0891 too [A5; the owner's
  decision, 2026-12-05]. <!-- proof: test crates/patina-db/tests/items_screens.rs::client_code_asks_whether_this_machine_has_a_screen_open; test e2e/manifold/tests/screens_text.rs::client_code_asks_whether_its_machine_has_a_screen_open; test crates/patina-db/tests/client_time_screens.rs::client_code_opens_no_screen_that_shows_viewers_state; error P0891; test crates/patina-db/tests/client_time_screens.rs::client_code_opens_no_dependencys_screen_that_shows_its_viewers_state -->
- Determinism is enforced. In predicted code `random` is seeded from the world's
  prediction salt (a per-world value every player receives; never the terrain seed), the
  player, the press's input tick and the handler, and then counts its calls; `now()` is
  an error. Maths functions compile to the engine's deterministic versions (bit-identical
  on native and browser): `sin(angle)` is libm's `sin`, as `manifold-det` routes it,
  ported into the module, so no host's own `sin` is asked. That holds for every finite
  angle: past about 1.6 million radians (2^20·π/2) libm reduces the argument by Payne
  and Hanek's method on a 1,584-bit table of 2/π (`rem_pio2_large`), and so does the
  port, its table and scratch a 728-byte data segment of a module that calls `sin`,
  `cos` or `tan` [built 2026-12-05, r5/maths; until then the port used its medium
  reduction there, the same on every host but not libm's bits, and past about 1e32 it
  gave no sine at all: `sin(1e109)` was NaN]. The exact port stays, at about 3.3 KB more
  in a module that calls them (its maths about 4.9 KB, was about 1.6 KB): `sin`, `cos`
  and `tan` are libm's bits for every finite angle [the owner's decision, 2026-12-05,
  replacing the owner's decision of 2026-12-04 to leave the medium reduction above
  about 1.6 million radians]. The other maths functions are ported the same way, each in a module only when
  its code calls it: `cos(angle)` and `tan(angle)` give a `float`; `asin`, `acos` and `atan` of a `float` and `atan2(y, x)` of two give an angle;
  `exp`, `ln` (libm's `log`), `pow(x, y)` and `sqrt` are of plain floats, and a quantity
  is made plain first by dividing by its unit [the owner's decision, 2026-12-04].
  `max` and `min` of floats never give a NaN beside a number: the number wins in either
  order (IEEE maxNum and minNum), and only two NaNs give NaN, on every backend [the
  owner's decision, 2026-12-05; until then `max(NaN, x)` was `x` and `max(x, NaN)`
  NaN].
  Quantities go through two of them: `atan2(y, x)` takes two values of the same unit
  (any unit, or both plain) and gives an angle, and `sqrt` takes a squared unit (m², a
  distance times a distance) and gives the unit; the others stay of plain numbers [the
  owner's decision, 2026-12-05]. (Built 2026-12-05, r4/units: a quantity times its own
  kind is a squared quantity, which adds, compares and scales as its kind does, is its
  kind again over its kind, and has no written type, so a local holds it; `atan2` of
  two different units is P0311, as `min` of two is, and a number written without its
  unit beside a quantity is offered it, P0324; `sqrt` of a quantity that isn't squared
  is P0217. A value is kept in its kind's own unit, so the answers are the engine's
  `atan2` and `sqrt` of the values as kept, the same bits.) A squared quantity stays
  unwritten until a script needs to keep one: a var, a setting, a field, a parameter or
  text can't hold one, and `area` is no name for it, being `Area`'s [the owner's
  decision, 2026-12-05]. Every collection and query has a fixed order. The studio
  compares predicted runs on both sides and shows where they diverged: the first effect
  that differs, in the engine's journal order, not the source's. A run's synced writes
  come first (component by component in type-id order, each component's changed vars in
  declaration order, once each with the last value; a var put back counts for nothing),
  then its cooldowns, motions, cues and tags in the order the code made them, so the
  effect named can be a line below the first line that differed [as built in the
  engine `cf51a64ea5`: `manifold-host-core/src/predicted.rs:486-530` writes the staged
  synced changes, `:563-603` replays the buffered calls,
  `manifold-wasm-host-core/src/capability/script.rs:2189-2197` buffers a cooldown;
  pinned by the compiler's `e2e/manifold/tests/frost.rs`, where `casts += 1` is effect
  0 below the cooldown it started]. The same rules
  keep server code repeatable for replays; only `now()` and client code may differ per
  machine [P7; the salt agreed with the script-host-predicted engine spec, 2026-11-09]. `random` in predicted code is the run's: the handler's own code and every function it
  calls draw from the call's seed (the hash above, which the engine hands each predicted
  run), mixed with the draw's place and the run's count of such draws, through
  SplitMix64's finaliser in the module itself, so no host is asked and the presser's
  machine and the server draw the same; a draw in `server { }` is the world's, as in
  server code, and is counted apart, so the presser's machine, which skips the block,
  counts the run's draws as the server does [built 2026-12-05, r7/predicted; until
  then the compiler refused `random(in: a..b)` there, P0835, and let the other forms
  through to the world's draw, which the presser's machine may not make]. <!-- proof: test e2e/manifold/tests/frost.rs::a_cast_the_server_refuses_is_undone; test e2e/manifold/tests/publish.rs::every_case_of_the_examples_is_compared_and_runs; test crates/patina-db/tests/predicted_random.rs::random_in_predicted_code_draws_the_same_on_both_machines; test crates/patina-db/tests/predicted_random.rs::a_predicted_runs_draws_are_counted_from_its_start; test e2e/manifold/tests/r7_predicted.rs::random_in_predicted_code_is_drawn_alike_on_both_machines; test crates/patina-ir/tests/maths.rs::sin_is_the_engines_to_the_bit; test crates/patina-db/tests/maths.rs::sin_runs_in_predicted_code; test crates/patina-db/tests/maths.rs::sin_of_an_angle_is_a_number; test crates/patina-ir/tests/maths.rs::cos_and_tan_are_the_engines_to_the_bit; test crates/patina-ir/tests/maths.rs::a_huge_angle_is_the_engines_to_the_bit; test crates/patina-fuzz/tests/maths.rs::a_huge_angle_still_has_a_sine; test crates/patina-ir/tests/maths.rs::a_module_carries_only_the_maths_it_calls; test crates/patina-ir/tests/maths.rs::the_inverse_trig_is_the_engines_to_the_bit; test crates/patina-ir/tests/maths.rs::atan2_is_the_engines_to_the_bit; test crates/patina-ir/tests/maths.rs::exp_ln_and_sqrt_are_the_engines_to_the_bit; test crates/patina-ir/tests/maths.rs::pow_is_the_engines_to_the_bit; test crates/patina-ir/tests/maths.rs::each_function_brings_only_what_it_calls; test crates/patina-db/tests/maths.rs::each_maths_function_runs_with_its_units; test crates/patina-db/tests/maths.rs::the_maths_runs_in_predicted_code; test crates/patina-db/tests/maths.rs::a_quantity_is_made_plain_first; test crates/patina-db/tests/maths.rs::atan2_takes_two_values_of_one_unit; test crates/patina-db/tests/maths.rs::sqrt_of_a_squared_quantity_is_its_kind; test crates/patina-db/tests/maths.rs::quantities_go_through_the_maths_in_predicted_code; test crates/patina-db/tests/maths.rs::atan2_of_two_units_or_sqrt_of_one_unsquared_is_refused; test crates/patina-sema/tests/check.rs::a_quantity_times_its_kind_is_squared_and_sqrt_gives_it_back; test crates/patina-sema/tests/check.rs::atan2_takes_two_values_of_one_unit; error P0311; error P0217; ladder conformance/P7; test crates/patina-fuzz/tests/regressions.rs::a_nan_never_wins_max_or_min -->

- Predicted code is checked where it is written (P3), at the line, outside `server
  { }`: reading a plain `var`, changing one, calling the host for what only the server
  may do (by the host description's `predicted` column), calling a function on another
  entity, `emit`, `start`, amounts and `wait` are errors, and the fix wraps the line in
  `server { }` where that is the answer. A function predicted code calls is checked the
  same way, through what its body does (closed over the functions it calls); the error
  is at the call and names the function's line. Changing a synced var inside `server
  { }` is an error too (the player's machine skips the block, so the two would
  disagree), and so is setting, inside the block, a local declared outside it
  [decided under the owner's delegation, 2026-11-11]. <!-- proof: test crates/patina-db/tests/predicted.rs::predicted_code_that_only_the_server_may_run_is_refused; test crates/patina-db/tests/predicted.rs::a_function_predicted_code_calls_is_checked_too; test crates/patina-db/tests/review_sema_predicted.rs::p7_a_synced_write_through_a_helper_inside_server_is_an_error; test crates/patina-db/tests/review_sema_predicted.rs::p4_a_component_on_another_entity_is_the_server_s_to_change; test crates/patina-db/tests/reference.rs::every_example_in_the_reference_compiles; error P0832; error P0833; error P0834; error P0835; error P0836; error P0838; error P0841 -->
- One source handler is one function on both machines: the engine calls it on the
  presser's machine and on the server for the same input tick, and `server { }` asks
  the host whether to run (`predicted.server-begin`). A `return` inside `server { }`
  ends the block first [decided under the owner's delegation, 2026-11-11]: it runs the
  block's own defers, ends the block, then runs the defers outside it
  [decided under the owner's delegation, 2026-11-13]. <!-- proof: test crates/patina-db/tests/predicted.rs::the_predicted_staff_links_into_one_module_for_both_machines; test crates/patina-ir/tests/review_server_defers.rs::a_return_inside_a_server_block_ends_the_block_before_the_outer_defers; test e2e/manifold/tests/frost.rs::a_cast_is_predicted_at_once_and_kept -->
- Inside `server { }`, code has the powers of an ordinary server handler: it reaches
  other entities, it acts on the body's own lasting identity (`emit`, `start`, amounts),
  and a host call there is the server's. Outside a block, predicted code makes only calls
  both machines answer, and the engine fails a predicted run that makes a server-only
  call there [decided by the owner, 2026-11-11; the engine's check, 2026-11-13]. A call
  through a trait inside `server { }` is the server's too [the owner's decision,
  2026-12-04; built the same day]. <!-- proof: test crates/patina-db/tests/freeze.rs::a_call_through_a_trait_inside_server_is_the_servers; test e2e/manifold/tests/probes_predicted.rs::a_server_block_calls_through_a_trait; test e2e/manifold/tests/probes_predicted.rs::a_server_block_emits_and_starts_on_the_pressers_body; test crates/patina-db/tests/review_backend_predicted.rs::p2_a_server_block_emits_and_starts_on_the_pressers_body; test e2e/manifold/tests/probes_predicted.rs::a_server_block_may_despawn_what_the_aim_hit; test crates/patina-db/tests/review_backend_predicted.rs::predicted_code_outside_a_block_calls_only_what_both_machines_answer; test e2e/manifold/tests/frost.rs::a_cast_slows_the_one_it_hits_on_both_machines; test e2e/manifold/tests/proofs_r7_a_refused.rs::the_engine_fails_a_predicted_run_that_makes_a_server_only_call -->
- Predicted code may change synced vars of components it `needs` on the same body,
  through their functions: the engine lets the player's machine write exactly the synced
  parts of the handler's component and of the components it needs on that body. Changes
  on other entities stay in `server { }` [decided by the owner, 2026-11-11]. <!-- proof: test crates/patina-db/tests/review_sema_predicted.rs::p4_predicted_code_may_change_a_needed_component_s_synced_var_through_its_function; test crates/patina-db/tests/review_sema_predicted.rs::p4_a_component_on_another_entity_is_the_server_s_to_change; test e2e/manifold/tests/probes_predicted.rs::predicted_code_changes_a_needed_components_synced_var; test crates/patina-db/tests/review_backend_predicted.rs::p4_a_predicted_handlers_writes_cover_what_it_needs -->
- A setting that names an asset reads as tuned in a predicted handler, on both
  machines, when the player's machine knows that kind of asset: a block, a damage type,
  an effect, an item, a prefab, a sound or a tag. A team kind, an amount and a loot
  table are known only to the server: predicted code reads such a setting inside
  `server { }`, and reading it outside is an error at the read. The host says which
  kinds are which (`assets_predicted`). No script can declare a setting of a
  server-only kind yet, so that half has no end-to-end test
  [second engine wave, 2026-11-14; replaces "reads as its declared default"]. <!-- proof: test crates/patina-db/tests/review_backend_predicted.rs::a_tuned_asset_setting_is_resolved_on_both_machines; test crates/patina-db/tests/review_backend_predicted.rs::reading_a_server_only_asset_setting_outside_a_block_is_refused; test crates/patina-db/tests/review_backend_predicted.rs::a_server_only_asset_setting_is_resolved_when_a_block_opens; test e2e/manifold/tests/probes_predicted.rs::a_tuned_asset_setting_reads_as_tuned_in_predicted_code; test crates/patina-host/tests/manifold_bundle.rs::manifold_says_which_asset_kinds_predicted_code_resolves; error P0846 -->
- The entity a predicted trace hit is a different number on each machine. Outside
  `server { }` predicted code may test whether there is one, and may not pass it to a
  function or put it into a value; inside the block it is the server's own. A value
  for it that both machines share is later work
  [decided under the owner's delegation, 2026-11-14]. That value is deferred past 1.0:
  P0847 stays, and nothing is reserved for it; adding it later breaks nothing, since
  keeping or passing a hit is an error today [decided by the owner, 2026-11-21]. <!-- proof: test crates/patina-db/tests/follow_wave2_hit_entity.rs::the_hit_entity_is_not_passed_on_outside_a_block; test crates/patina-db/tests/follow_wave2_hit_entity.rs::the_hit_entity_is_not_put_into_a_value_outside_a_block; test crates/patina-db/tests/review_backend_predicted.rs::p3_a_server_block_reaches_the_entity_it_hit_through_the_bundle; error P0847 -->
- `holder` is whoever carries the component: for a component on a body, that body;
  for one on an item (O6), the player holding it. A predicted handler's target is its
  component's part on the presser's body, or on the item it is pressed with [decided
  under the owner's delegation, 2026-11-11; items, items-1: components went on items
  too, where this entry first said bodies only]. <!-- proof: test e2e/manifold/tests/frost.rs::a_cast_is_predicted_at_once_and_kept; test e2e/manifold/tests/items_behaviour.rs::a_wands_cast_is_predicted_and_its_cooldown_is_the_items -->
- A component with a predicted handler needs something the player's machine has to
  say the handler applies there, a `sync` var or a setting; its settings, and those of
  the components it needs, reach every player's machine, since predicted code reads
  them [decided under the owner's delegation, 2026-11-11]. <!-- proof: test crates/patina-db/tests/review_sema_predicted.rs::p12c_a_predicted_handler_needs_something_the_player_s_machine_has; test crates/patina-db/tests/review_sema_predicted.rs::p12c_a_setting_or_a_synced_var_is_enough; error P0844; test crates/patina-db/tests/proofs_c_input.rs::a_predicted_handlers_settings_and_its_needs_reach_every_machine -->
- `on press` and `on release` without `predicted` are plain server handlers: they run
  once, on the server, for the body of the player who pressed, and may reach other
  entities and other mods, `emit`, `start` and `wait`. Nothing of them runs on the
  player's machine and nothing is undone. The engine gives a mod a press only as a
  predicted reaction, so the compiler relays it through a hidden predicted handler and
  the handler runs one tick after the press; none of that shows in the language, and a
  direct delivery later changes only the tick. A server `on release` is given `held`,
  how long the key was held, through the same relay a tick after the release
  (items-screens-1). This replaces "`on press` and `on release` run only as predicted
  handlers" (2026-11-11) [decided under the owner's delegation, 2026-11-14]. <!-- proof: test crates/patina-db/tests/freeze.rs::a_server_press_is_an_ordinary_handler; test crates/patina-db/tests/freeze_backend.rs::a_server_press_is_relayed_as_an_event; test crates/patina-db/tests/items_screens.rs::a_server_release_is_given_how_long_it_was_held; test e2e/manifold/tests/items_screens.rs::a_server_release_is_given_how_long_and_a_trace_finds_the_floor; test e2e/manifold/tests/freeze.rs::a_nova_freezes_what_any_mod_offers -->
- A reaction cooldown's key is in the mod's own names (`"recharge"` is
  `<mod>:recharge`), so two mods never share one, and its time is the nearest whole
  number of input ticks at the session's rate [decided under the owner's delegation, 2026-11-11].
  The host keeps the key under the mod's id, so the compiled code hands it over as
  written: `"<mod>:recharge"` and `"recharge"` are one cooldown. One mod holds at most
  32 running cooldowns on one entity; a predicted start past that fails the run on
  both machines, before anything the run did is performed [second engine wave,
  2026-11-14; the engine checked it after the run's synced writes, which the server had
  already made, until r7/predicted, 2026-12-05]. <!-- proof: test crates/patina-db/tests/review_backend_predicted.rs::a_cooldown_key_goes_to_the_host_as_written_and_its_record_is_the_hosts_key; test crates/patina-db/tests/review_backend_predicted.rs::p11_a_cooldowns_ticks_stay_in_range; test e2e/manifold/tests/proofs_e_caps.rs::a_mod_holds_at_most_32_running_cooldowns_on_one_entity; test e2e/manifold/tests/proofs_f_predicted.rs::a_predicted_cooldown_start_past_32_fails_on_both_machines -->
- A time given to the engine as ticks is rounded and kept within what the engine takes:
  a time below zero is zero. A cooldown of zero ticks is no cooldown, and a time under
  half a tick rounds to none [decided under the owner's delegation, 2026-11-13]. <!-- proof: test crates/patina-db/tests/review_backend_predicted.rs::p11_a_cooldowns_ticks_stay_in_range -->
- `play_cue(sound, at:)` in predicted code plays at once on the presser's machine and is
  sent to the others by the server, and stops if the prediction is undone; anywhere
  else it is a sound at the point for the players in range [decided under the owner's delegation, 2026-11-11].
  The presser is not sent its own predicted cue again. A cue inside `server { }` is a
  sound every player in range hears, the presser too
  [decided under the owner's delegation, 2026-11-13]. <!-- proof: test crates/patina-db/tests/review_backend_predicted.rs::p9_a_cue_inside_a_server_block_is_a_sound_event; test e2e/manifold/tests/probes_predicted.rs::a_cue_in_a_server_block_is_heard_by_another_player; test e2e/manifold/tests/frost.rs::a_cast_the_server_refuses_is_undone; test e2e/manifold/tests/frost.rs::a_cast_is_predicted_at_once_and_kept -->
- An entity trace (`hits: .entities` or `.anything`) meets one set of volumes on both
  machines: a character whose model has hit volumes by those volumes (rewound on the
  server to where the player saw it), any other body that moves as a player body by
  that body's box at its feet (not rewound: a box keeps no history). So a predicted
  trace decides alike wherever the two machines agree on where things stand, and the
  server's answer wins where they don't. (Replaces slice 6's "aim predicted code at
  `.blocks`".) [decided under the owner's delegation, 2026-11-11] <!-- proof: test e2e/manifold/tests/grapple.rs::a_spotters_entity_trace_agrees_on_both_machines; test e2e/manifold/tests/proofs_r9_presser.rs::a_characters_hit_volumes_are_traced_alike_on_both_machines -->
- A ray does not hit a body box it starts inside, on either machine
  [decided under the owner's delegation, 2026-11-13]. <!-- proof: test e2e/manifold/tests/proofs_r7_a_traces.rs::a_ray_doesnt_hit_a_body_box_it_starts_inside -->
- Entity traces agree exactly, by rewinding everything: every traceable body keeps a
  short history of where its clients drew it, the server rewinds body boxes as it does
  hit volumes, and the player's machine uses the same candidates, pose, normal, hit
  count and tie-break [decided by the owner, 2026-11-11; built in the second engine
  wave, 2026-11-14, which replaces the entry above where it says a box is not rewound].
  A player's box, a character's hit volumes (whatever it is drawn with) and an agent on
  a path or between snapshots are traced to the bit alike on both machines when the
  server tested the instant the input frame claimed and the player's machine held the
  data either side of it; outside those conditions the ordinary undo settles it. Not
  covered: an agent riding a frame, and a body with no yaw. <!-- proof: test e2e/manifold/tests/grapple.rs::a_spotters_entity_trace_agrees_on_both_machines; test e2e/manifold/tests/proofs_r9_presser.rs::a_characters_hit_volumes_are_traced_alike_on_both_machines; test e2e/manifold/tests/proofs_r9_presser.rs::an_agent_on_a_path_is_traced_alike_on_both_machines -->
- Motions [P4]: the host's surface declares `trait Motion { fn step(body: Body, input:
  StepInput) -> Step }`, `Body` (position, velocity, on the ground), `StepInput` (the
  step's length and how many steps ran), `Step`, `MotionEnd` and `Until`; a motion kind
  is a struct offering `Motion`, keyed `<mod>:<struct_in_snake>`, its fields its
  parameters (at most 64 bytes). `entity.motion.start(m, until:)` starts it:
  `.released(@action)` ends it when the player lets the action go, `.after(time)` after
  that many steps at the session's rate, `.itself` only by its own step. A step's
  `.end(why)` reaches `on entity.motion.ended(why:)` as the same `MotionEnd` case as the
  engine's own ends [decided under the owner's delegation, 2026-11-11]. <!-- proof: test crates/patina-db/tests/review_ir_motion.rs::the_step_entry_reads_back_what_the_start_wrote; test crates/patina-sema/tests/review_items.rs::d53_a_motion_past_the_engines_64_bytes_is_refused_at_its_name; test crates/patina-db/tests/review_sema_predicted.rs::p8_two_motion_structs_with_one_engine_key_do_not_build; test e2e/manifold/tests/grapple.rs::the_end_handler_is_told_why; test e2e/manifold/tests/base_motions.rs::a_game_starts_base_players_dash_itself; error P0851 -->
- A motion's step sees its player's input [P4, revised]: `StepInput` gains `move` (where
  the movement keys point in the world, flat, length 0 to 1, turned as walking turns
  them), `look` (the way the body looks), `rise` (the up and down keys), `jumped` (this
  step), `jumping`, `sprinting` and `sneaking`. A body with no player, or a downed one,
  has no keys and no buttons. The engine computes `move` and `look` deterministically
  and sends them in the step call (engine feature `motion_step_input`); a step that
  reads them against an engine without it is refused at build. Reading an arbitrary
  held action is not part of it: its shape is a motion naming up to four actions when
  it starts (`start(m, until:, reads: [@game:dive])`, `input.held(@game:dive)`), built
  later. Found playtesting the swinging grapple, which could not be steered [the owner,
  2026-12-01: "Yes, build it", on `docs/proposals/2026-12-01-motion-input.md`; the
  names `move`/`look`/`rise` over the engine's `wish`/`aim`/`move_up`]. <!-- proof: test crates/patina-db/tests/motion_step.rs::a_step_reads_the_players_input; test crates/patina-db/tests/motion_step.rs::reading_the_input_needs_an_engine_that_sends_it; test e2e/manifold/tests/steer.rs::a_motion_moves_where_its_players_keys_point; test e2e/manifold/tests/proofs_r7_a_keys.rs::a_body_with_no_player_or_a_downed_one_has_no_keys; test e2e/manifold/tests/proofs_r8_harness_keys.rs::a_motions_step_reads_jump_sprint_and_sneak_presses -->
- An `acceleration` is a quantity: a speed over a time, written `9.8m/s/s` (any time
  units: `60m/s/min`) and kept in metres a second squared. A speed over a time is one,
  an acceleration for a time is a speed, and a speed over an acceleration is a time. A
  steered motion says how fast its keys push with one. `input.gravity` stays a `float`
  for now: making it an `acceleration` breaks every step that reads it, so it waits for
  its own migration [the owner, 2026-12-01, the same proposal's option (a)]. <!-- proof: test crates/patina-db/tests/acceleration.rs::an_acceleration_is_kept_in_metres_a_second_squared; test crates/patina-db/tests/acceleration.rs::an_acceleration_for_a_time_is_a_speed; test crates/patina-db/tests/acceleration.rs::an_acceleration_and_a_speed_do_not_add; test crates/patina-db/tests/motion_step.rs::a_step_reads_the_bodys_gravity -->
- The base library's motions are final, and `Glide` is one of them [the owner's
  decision, 2026-12-04]: `Leap(toward:, lasting:)` and `Launch(velocity:)` (base-player)
  keep the shapes base-lib-4 gave them, no longer provisional. `Tether` does not respond
  to the movement keys: a rope the player steers is a game's own motion. base-player
  gains `Glide`, a slow, steered descent (the motion-input proposal's question 4). <!-- proof: test e2e/manifold/tests/base_motions.rs::a_game_leaps_a_player_through_base_players_shortcut; test e2e/manifold/tests/base_motions.rs::a_game_launches_a_player_through_base_players_shortcut; test e2e/manifold/tests/base_motions.rs::a_game_glides_a_player_through_base_players_shortcut; test crates/patina-db/tests/proofs_c_input.rs::tether_does_not_respond_to_the_movement_keys -->
- `Glide`'s shape [decided under the owner's delegation, 2026-12-04]: `Glide(sink:
  speed, speed: speed, steer: acceleration)`, started by `entity.motion.glide(sink:
  2m/s, speed: 8m/s, steer: 16m/s/s, until: .itself)` (each value the default). Each
  step the body falls on its gravity (`input.gravity`) but never sinks faster than
  `sink`; its flat velocity is held to `speed`, then turned toward the keys'
  (`input.move * speed`) by at most `steer` a second, and kept when no key is held. It
  ends `arrived` when the body lands; started on the ground, at its next step. The
  alternatives: flying along `look` (a wing steered by where the player looks), or a
  fixed glide ratio; the keys steer as walking does, which is what `input.move` is for. <!-- proof: test e2e/manifold/tests/base_motions.rs::a_game_glides_a_player_through_base_players_shortcut; test crates/patina-db/tests/proofs_c_input.rs::a_glide_started_on_the_ground_ends_at_its_next_step -->
- A game starts a dependency's motion itself (K1c) [decided under the owner's
  delegation, 2026-12-04]: `entity.motion.start(Dash(along: away, speed: 10m/s),
  until: .after(1s))` from a game's code, server or predicted. A dependency's surface
  lists the traits its `pub` structs offer but its private ones, the host's `Motion`
  among them (`pub struct Dash: Motion { … }`), so P0423 no longer refuses the struct;
  and the kind started is the struct's mod's (`base-player:dash`), not the caller's:
  the checker names the struct `<its mod>:<struct_in_snake>` and the host is handed
  that whole key, on the server and on the player's machine alike, as the predicted
  effect both machines record. The dependency's step runs it; the game sends the
  struct's bytes as the dependency reads them (its fields, from its surface). <!-- proof: test crates/patina-db/tests/x4_calls.rs::a_game_starts_a_dependencys_motion_itself; test e2e/manifold/tests/base_motions.rs::a_game_starts_base_players_dash_itself; test e2e/manifold/tests/base_motions.rs::a_game_starts_base_players_dash_itself_predicted -->
- `on entity.motion.ended` runs only as a predicted handler in this compiler: the end of
  a motion predicted code started, chained to its press on both machines [decided under the owner's delegation, 2026-11-11]. <!-- proof: test crates/patina-db/tests/reference.rs::every_example_in_the_reference_compiles; test e2e/manifold/tests/grapple.rs::the_end_handler_is_told_why -->
- Which body an end's handler sees: an end its step decides (`.end(.hit_wall)`,
  `.end(.ledge)`) sees the body that step began from, as an end decided before the step
  (the motion's time ran out) does: an ending step moves the body no further by its own
  say. An end decided by input (a stop, a replacement) sees the body of its input
  frame, as a press does [decided under the owner's delegation, 2026-11-13; the step's
  end reworded by the owner, 2026-12-05 (Q43), to match the engine, where it had seen
  the body after that step]. <!-- proof: test e2e/manifold/tests/proofs_r7_a_ends.rs::an_end_by_time_sees_the_body_its_step_began_from; test e2e/manifold/tests/proofs_r7_a_ends.rs::an_end_by_input_sees_the_body_of_its_input_frame; test e2e/manifold/tests/proofs_r7_a_ends.rs::an_end_a_step_decides_sees_the_body_that_step_began_from -->
- Every component on the body with a `predicted on entity.motion.ended` handler hears
  the end of a predicted motion, not only the component whose code started it. Each
  hearer is its own reaction: predicted, answered and undone by itself, and all of them
  are undone when the reaction that started the motion is. A hearer cannot yet tell
  which motion ended, so it hears every predicted motion's end on its body
  [decided by the owner, 2026-11-13; built in the second engine wave, 2026-11-14]. An
  item hears only the ends of the motions its own handlers started, for the item that
  started it alone: its `predicted on entity.motion.ended` hears neither its holder's
  own motions nor another item's [decided by the owner, 2026-12-05 (Q42)]. A motion
  started before a code reload has its end handled after it by the same rule, a body
  component's and an item's alike. <!-- proof: test e2e/manifold/tests/grapple.rs::another_component_hears_the_motions_end; test crates/patina-db/tests/items_behaviour.rs::an_item_hears_the_end_of_a_motion_its_reaction_started; test e2e/manifold/tests/motions_items.rs::an_item_hears_only_the_ends_of_its_own_motions; test e2e/manifold/tests/proofs_r7_a_reload.rs::a_motion_started_before_a_reload_is_handled_after_it_by_the_same_rule; test e2e/manifold/tests/motions_items.rs::an_items_motion_started_before_a_reload_is_handled_after_it_by_the_same_rule -->
- Places and speeds: `Vec3` (the place type, `hit.point`'s) has `x`, `y`, `z`
  (distances), `length` and `normal`, adds and takes away, and scales by a number or a
  quantity; `18m/s` is a `speed`, a speed for a time is a distance and a distance over a
  time a speed [decided under the owner's delegation, 2026-11-11]. <!-- proof: test crates/patina-db/tests/review_ir_motion.rs::a_vec3_dotted_and_without_its_part_along_another; test crates/patina-db/tests/proofs_c_input.rs::a_speed_for_a_time_is_a_distance_and_a_distance_over_a_time_a_speed; error P0301 -->
- A reaction cooldown server code starts or reads (`player.start_cooldown(…)` in `on
  use`) is the same engine cooldown predicted code uses, counted from the player's next
  press, so the player's machine predicts against it once it arrives [decided under the owner's delegation, 2026-11-11]. <!-- proof: test e2e/manifold/tests/frost.rs::a_cast_the_server_refuses_is_undone; test e2e/manifold/tests/proofs_f_predicted.rs::a_cooldown_server_code_starts_is_predicted_against -->
- `make_noise(loudness:)` is a sound creatures hear, as far as that many blocks away; the
  server's alone [decided under the owner's delegation, 2026-11-11]. <!-- proof: test e2e/manifold/tests/grapple.rs::the_grapples_noise_is_the_servers; test crates/patina-db/tests/grapple.rs::q1_a_server_call_in_predicted_code; ladder examples/scripts/08-grapple/mistakes/q1.pta -->

## Mods working together

- Contracts between mods live in a mod both sides depend on: the base library for common
  vocabulary (Freezable, Burnable, Powered…), or a contract mod (`kind = "contract"` in
  `mod.toml`) holding only traits, events, enums and structs. The engine provides the
  mechanism, the base library the vocabulary. The studio and registry show who offers and
  uses each contract [X2] (not built: the studio and the registry).
  (Built since crossmod-1: a contract mod's build checks it holds
  only traits, enums and structs, P0448, and writes its surface and no component; since
  crossmod-unignore, on the engine's E3 (bulk-16), it publishes, packed with no code.) <!-- proof: test crates/patina-db/tests/crossmod.rs::k_a_contract_mod_holds_traits_enums_and_structs_only; error P0448; test crates/patina/tests/publish_driver.rs::a_contract_mod_publishes_its_surface_without_code; test e2e/manifold/tests/crossmod.rs::a_contract_mod_publishes_and_a_dependent_loads; not-built the studio and registry showing who offers and uses each contract -->
- A `trait` lists functions and events, no state. Defaults may use only the trait's own
  functions. Trait functions can't `wait` (use `start`) and may `fail` if the trait says
  so. Components and blocks offer traits with `: Freezable, Burnable` and must have every
  function with exactly its types; the studio stubs missing ones [X3] (not built: the studio; P0425 names what is missing).
  (Built: a struct,
  a component since crossmod-1 T, and a block type since trait-remainders, through its
  cell export's `failed`, may offer a trait function that `fails`.) <!-- proof: test crates/patina-db/tests/freeze.rs::a_missing_function_is_asked_for_and_a_default_is_given; error P0425; error P0426; test crates/patina-db/tests/freeze.rs::a_default_uses_only_what_its_trait_promises; error P0435; test crates/patina-db/tests/freeze.rs::a_traits_function_cannot_wait; error P0818; test crates/patina-db/tests/review_sema_rules.rs::s8_a_trait_s_function_fails_as_the_trait_says; test crates/patina-db/tests/crossmod.rs::t_a_trait_function_that_fails_is_offered_and_its_failure_handled_through_the_thing; test e2e/manifold/tests/block_fails.rs::a_block_types_trait_function_that_fails_crosses_its_failure; ladder examples/scripts/09-freeze-spell/base__freezable.pta; test crates/patina-db/tests/proofs_d_crossmod.rs::a_trait_holds_no_state; error P0101; not-built the studio stubbing missing functions; test crates/patina-db/tests/audit_traits.rs::a_traits_default_cant_wait_offered_or_not; test crates/patina-db/tests/audit_traits.rs::a_traits_function_is_declared_once -->
- A trait's function that may change the world is marked `acts`, in the trait and in each
  type that offers it; every other one computes only, for a component and a block type
  as for a struct (P0491 where an offerer's function breaks it), so a score, a condition
  or a target may call it through a thing (H3, FL C16). base's `freeze`, `ignite` and
  `power` say `acts` [provisional, trait-remainders, 2026-11-22; extends the owner's
  2026-11-16 `acts` from struct functions to every offerer]. <!-- proof: test crates/patina-db/tests/quests_sema.rs::acts_is_as_the_trait_says; test crates/patina-db/tests/quests_sema.rs::acts_only_where_a_trait_acts; error P0444; test crates/patina-db/tests/creatures_check.rs::a_score_calls_a_trait_function_that_isnt_marked_acts; error P0491; test e2e/manifold/tests/base_traits.rs::a_game_lights_and_puts_out_what_any_mod_says_can_burn; ladder examples/scripts/09-freeze-spell/beltworks__conveyor.pta; test crates/patina-db/tests/proofs_d_crossmod.rs::a_block_offerers_quiet_function_computes_only -->
- A trait is used wherever a component works: queries, `with`, `entity.Freezable?`, as a
  type, and its events. Only what it promises can be called, plus `.position` and
  `.entity` / `.block` [X3]. (Built since trait-remainders: `with` a trait in an `if let`
  and a handler's parameter, `e.Freezable` the thing found; a function's parameter can't
  name a component's trait, P0210, since its callers couldn't say what they pass offers
  it. A trait that structs offer is a parameter's type, the next entries' generics.
  Since gaps-optionals, `e.Freezable?.freeze(5s)` in an expression too.) `thing.block`
  is the block the thing is, `none` for an entity's component; a block is asked whether
  it is a block type by the type's name, the mod's own or a dependency's `pub block`
  (`thing.block?.Conveyor`, the same block or `none`; a dependency's by the type key its
  surface names; one two dependencies share is P0609 written bare, and named by its mod,
  `thing.block?.rollers.Conveyor`, as `mod.Type` names a dependency's type [applying the
  owner's decision of 2026-12-04 on shared type names to blocks]), and `.position`, its
  cell's centre. A mod that asks keeps its things
  wide, with their cells [the owner's decision, 2026-12-04]. `thing.position` is a block
  thing's cell centre and an entity's position, and `thing.entity` an entity's lasting
  id, on wide things too. <!-- proof: ladder conformance/X3; test crates/patina-db/tests/traits_with.rs::an_if_lets_with_names_a_trait_and_its_block_calls_through_it; test crates/patina-db/tests/traits_with.rs::a_handlers_parameter_with_a_trait_runs_only_where_it_is_offered; test crates/patina-db/tests/traits_with.rs::a_functions_parameter_with_a_trait_is_p0210; error P0210; test crates/patina-db/tests/freeze.rs::a_thing_has_what_its_trait_promises; error P0438; test crates/patina-db/tests/crossmod.rs::t_a_dependencys_trait_is_asked_of_one_entity; test crates/patina-db/tests/freeze_backend.rs::the_nova_freezes_what_any_mod_offers_nearest_first; test e2e/manifold/tests/crossmod.rs::a_with_names_a_trait_where_a_component_would_go; ladder examples/scripts/09-freeze-spell/frost_nova.pta; test crates/patina-db/tests/blocks_backend.rs::a_things_block_is_asked_its_type_and_where_it_is; test crates/patina-db/tests/blocks_backend.rs::a_found_block_has_only_its_types_and_position; test crates/patina-db/tests/crossmod.rs::x5_a_dependencys_block_is_keyed_as_its_surface_says; test crates/patina-db/tests/crossmod.rs::x5_a_block_name_two_dependencies_share_says_which; test crates/patina-db/tests/crossmod.rs::x5_a_shared_block_name_is_said_by_its_mod; test crates/patina-db/tests/blocks_backend.rs::a_wide_things_position_and_entity_are_where_and_what_it_is; test e2e/manifold/tests/found_block.rs::a_found_conveyor_is_asked_its_type_and_where_it_is; ladder conformance/X5; test crates/patina-db/tests/audit_traits.rs::a_with_naming_a_trait_that_isnt_pub_says_so -->
- **A trait's event carries the values the trait declares** [decided under the owner's
  delegation, 2026-12-04, fixing a defect base-lib-5 found: an offerer's copy of a
  trait's event had no values]. A component offering the trait raises it with them
  (`emit power_changed(state)`), a component that declares the event itself declares the
  same values (P0511 where they differ), and a hearer is handed the thing, then the values
  in order (`on Powered.power_changed(thing: Powered, state: bool)`; a needer of the
  offerer, `on lamp.power_changed(state: bool)`). The values go in `raise-trait`'s `args`
  as a component's event's go in `raise`'s, and the trait's shape names their types (an
  event with none keeps the shape it had), so mods built against two shapes of one
  trait don't hear each other's events wrongly. The alternative: a trait's event never
  carrying values, its hearer asking the thing (`thing.is_powered()`). <!-- proof: test crates/patina-db/tests/x4_compound.rs::b_the_offerer_reads_them_and_raises_its_event_with_its_values; test crates/patina-db/tests/x4_compound.rs::b_the_hearer_reads_a_trait_events_values; test crates/patina-db/tests/x4_compound.rs::b_what_still_cant_cross_is_refused_where_it_is_written; error P0511; test e2e/manifold/tests/base_traits.rs::a_game_switches_what_any_mod_says_runs_on_power; test e2e/manifold/tests/crossmod.rs::a_trait_call_and_its_event_carry_lists_maps_and_things; test crates/patina-db/tests/freeze_backend.rs::an_offerer_declares_what_it_offers -->
- A glue mod that depends on both can `extend beltworks.Conveyor: Freezable { … }`, using
  only the other mod's pub surface. Each type offers a trait once per server; clashes are
  refused at load [X3]. (Built since crossmod-1: the glue's offer; since the engine's E5
  (bulk-19), the clash: the mod later in load order is refused, named with the other.)
  A glue mod extends a dependency's block type the same way (`extend belta.Conveyor:
  Shiny { … }` for belta's `pub block Conveyor`), under the same rules: the offer is
  declared under the type's offer id, the key the dependency's surface names, and a
  call runs the glue's function on one of its blocks, `self` the block as a search
  finds it (its `.position`, its type); the block's properties stay its own mod's
  [the owner's decision, 2026-12-05; built 2026-12-05, r6/cross-mod, on the engine as it
  was: its E5 keys an offer by the type and the method, a block's offer id as a
  component's type id, and calls the offering mod's block export with the cell]. <!-- proof: test crates/patina-db/tests/crossmod.rs::g_a_glue_mod_offers_a_dependencys_trait_for_another_dependencys_component; test crates/patina-db/tests/crossmod.rs::g_a_glue_mod_names_a_dependencys_pub_component_and_writes_the_trait; test e2e/manifold/tests/crossmod.rs::a_glue_mod_offers_a_trait_for_another_mods_component; test e2e/manifold/tests/crossmod.rs::a_second_glue_mods_clashing_offer_is_refused_at_load; test crates/patina-db/tests/audit_deps.rs::a_glue_extend_reads_a_dependencys_pub_var; test crates/patina-db/tests/crossmod.rs::g_a_glue_mod_offers_a_trait_for_a_dependencys_block_type; test crates/patina-db/tests/crossmod.rs::g_a_glue_mod_names_a_dependencys_pub_block_and_writes_the_trait; test e2e/manifold/tests/crossmod.rs::a_glue_mod_offers_a_trait_for_another_mods_block_type; test e2e/manifold/tests/crossmod.rs::a_second_glue_mods_clashing_offer_for_a_block_type_is_refused_at_load; ladder conformance/X3/emberrails__glue.pta -->
- A found block has `.cell`, its `BlockPos` (`self.cell` in such a glue, so
  `world.set_block(self.cell.above, …)` works), as well as `.position`, its centre; and
  where there is no entity (a glue on a block, a block's own code) a bare function that
  acts at a place it is given and on no entity, `play_cue(@sound, at:)`, reaches the
  world, as it would from an entity; one that acts on an entity (`make_noise`) stays
  P0438 [A6; decided by the owner, 2026-12-05]. <!-- proof: test crates/patina-db/tests/crossmod.rs::g_a_glue_on_a_block_has_its_cell_and_plays_a_cue_at_a_place; test crates/patina-db/tests/blocks_backend.rs::a_blocks_own_code_plays_a_cue_at_a_place; test e2e/manifold/tests/crossmod.rs::a_glue_on_a_block_plays_a_cue_at_it_and_knows_its_cell; ladder conformance/X3/emberrails__glue.pta -->
- Built for blocks 2026-11-16. `world.all(Freezable, within:, of:)` finds blocks and
  entities in one search, nearest first, at any distance the region query takes (up to
  256 m), and costs nothing for chunks that hold no offering block. A thing found is
  good for its tick by the engine's handle; a thing kept past the tick (in a `var`,
  across a `wait`) is kept by its lasting form: an entity's lasting id, or the block's
  cell. A mod calls its own blocks' offered functions directly, as it does its own
  components'. A thing crosses into another mod through a `pub` function's parameter and
  a trait's call or event (lists-seams S2; X4(b), the owner's decision 5 of 2026-12-04;
  it never did until then). Only a mod that keeps things, or whose own blocks offer a trait it searches, pays
  for the larger thing [decided under the owner's delegation, 2026-11-15 and 2026-11-16]. <!-- proof: test crates/patina-db/tests/blocks_backend.rs::a_mods_own_block_found_by_search_is_called_directly; test crates/patina-db/tests/blocks_backend.rs::a_found_block_kept_across_a_wait_is_called_by_its_cell; test crates/patina-db/tests/freeze_backend.rs::the_nova_freezes_what_any_mod_offers_nearest_first; test e2e/manifold/tests/beltworks.rs::the_nova_freezes_a_conveyor_block; test e2e/manifold/tests/kept.rs::an_entity_kept_across_a_wait_survives_a_restart; ladder examples/scripts/09-freeze-spell/frost_nova.pta; test crates/patina-db/tests/crossmod.rs::s2_things_cross_a_call; test e2e/manifold/tests/proofs_r7_b_blocks.rs::a_search_reaches_256_m_and_reads_only_chunks_holding_an_offering_block -->
- A struct offering a trait has each function the trait promises with exactly its
  parameters and result, unless the trait gives a default; a missing or different one
  is an error at the struct naming the signature to write. A call on a struct value
  goes straight to its type's function: static dispatch, no table [decided under the owner's delegation, 2026-11-11]. <!-- proof: test crates/patina-db/tests/grapple.rs::structs_and_traits; test crates/patina-db/tests/review_sema_rules.rs::s8_a_trait_s_function_fails_as_the_trait_says; error P0426; test crates/patina-db/tests/lang_core_4.rs::a_mod_s_generic_function_takes_any_struct_offering_its_trait -->
- Generics go as far as traits need, and no further in this compiler: a parameter whose
  type is a trait (`motion: Motion`) takes any struct offering it, and the call is made
  for the struct's type (the host's `entity.motion.start` gets the struct's name and its
  value as bytes; each struct offering `Motion` gets its own step entry) [decided under
  the owner's delegation, 2026-11-11]. A mod's own function taking one has a copy for
  each struct type it is called with (`Board.add#Square`), and a trait call in a copy
  goes straight to the struct's function, keeping the promise above. A trait value
  whose struct isn't known where it is passed (a field's) calls the function itself,
  which finds the struct by its name [per-type copies decided by the owner, 2026-11-20;
  built 2026-11-20, lang-core-4 and generics per type]. A call through such a value works
  out its struct once (its place among the offering structs, and its fields decoded) and
  branches on the place; a data record of a kind the mod keeps holds its trait values
  worked out already, once a revision, so a happening's call through each task's kind
  neither compares names nor decodes [trait-values-in-data, 2026-11-21]. A unique struct isn't passed
  where a trait is wanted (P0729): a trait parameter reads its value and takes none to
  hand on, and a unique value crosses a call only into a parameter of its own type,
  whose function must hand it on [generics per type, built 2026-11-20; decided by the
  owner, 2026-11-20, accepting the provisional call. The alternative, moving it in and
  holding each copy to the move rules, would make whether a call compiles depend on the
  function's body, not its signature, and its errors would point inside a function the
  caller didn't write for it]. A trait structs offer is a struct's field's or a map
  value's type, holding any struct offering it (lang-core-4, below). A
  trait as a `var`'s or a list's type, a thing kept, is built (below; 2026-11-19). <!-- proof: test crates/patina-db/tests/lang_core_4.rs::a_mod_s_generic_function_takes_any_struct_offering_its_trait; test crates/patina-db/tests/lang_core_4.rs::a_copy_calls_copies; test crates/patina-db/tests/lang_core_4.rs::a_trait_value_calls_the_generic_function_itself; test crates/patina-db/tests/lang_core_4.rs::a_trait_value_in_bytes_is_worked_out_once_a_call; test crates/patina-db/tests/lang_core_4.rs::a_generic_function_takes_only_a_struct_offering_its_trait; error P0423; test crates/patina-db/tests/quests_data.rs::a_kept_kinds_trait_values_are_decoded_once_a_revision; test crates/patina-db/tests/lang_core_4.rs::a_unique_struct_isn_t_passed_as_a_trait; error P0729; test crates/patina-db/tests/grapple.rs::the_grapple_links_with_its_motion; test crates/patina-db/tests/lang_core_2.rs::a_thing_is_kept_in_a_var -->
- `extend Motions { fn … }` adds functions to a type of the host's (or a struct) within
  a mod: inside, the value is `self` and the type's functions are called bare
  (`start(…)`), and outside they are called on a value like the type's own
  (`entity.motion.pull(…)`). The base library writes its shortcuts this way [decided under the owner's delegation, 2026-11-11]. <!-- proof: test crates/patina-db/tests/grapple.rs::the_grapple_links_with_its_motion; test crates/patina-db/tests/x4_calls.rs::a_dependencys_extend_function_runs_as_its_mod; ladder examples/scripts/08-grapple/grapple.pta -->
- Within a mod, C3 and D5 stand. Across mods only `pub` things exist (components,
  functions, events, settings, vars, traits, enums, structs); everything else is private.
  Other mods read a `pub var` but never write it, calling a `pub fn` instead; `pub var`'s
  C3 meaning applies only inside its own mod. Public signatures must be public all the
  way down. Data keys stay addressable. The studio lists a mod's public surface [X4].
  Another mod reads a `pub var` through a getter the compiler generates for each one, so
  the var's layout stays its mod's own [decided by the owner, 2026-11-20 (base-lib-1's
  K2b); built by base-lib-2, below].
  Built for a dependency's components in rung 13: its `pub` components, their `pub fn`
  signatures (each marked when it computes only) and its `pub amount` kinds are on its
  published surface. `with C` and `p.C.f(…)` call them through the engine's mod calls, and
  held amounts move across the call, with a use after the move a compile error
  [decided under the owner's delegation, 2026-11-17]. A `pub let` is read as a `pub var`
  is, and a `pub block` is on the surface with the traits it offers. The studio's listing of a mod's public surface is not built. <!-- proof: test crates/patina-db/tests/freeze.rs::a_mods_surface_is_what_it_declares_pub; test crates/patina-db/tests/blocks_check.rs::a_pub_block_is_on_the_surface; test crates/patina-syntax/tests/surface_syntax.rs::a_block_may_be_pub; test crates/patina-db/tests/freeze.rs::a_pub_signature_is_pub_all_the_way_down_and_crosses; error P0417; test crates/patina-db/tests/x4_calls.rs::a_dependencys_pub_var_is_read_through_its_function; test crates/patina-db/tests/x4_calls.rs::the_surface_carries_the_amount_and_the_purse; test crates/patina-db/tests/x4_calls.rs::what_is_handed_over_is_gone; test crates/patina-db/tests/surface.rs::another_mods_pub_var_is_changed_only_by_its_own_mod; test crates/patina-db/tests/surface.rs::another_mod_reads_pub_lets_and_vars_only; test crates/patina-syntax/tests/surface_syntax.rs::a_setting_may_be_pub; error P0231; not-built the studio listing a mod's public surface -->
- A call to another mod's `pub fn` runs as that mod: everything it does is that mod's
  doing, under its permissions. Unique values (amounts, stacks) pass across such calls
  freely. The call runs inside the caller's run and spends its fuel; a failure it reports
  undoes only that call (A2), while a crash undoes the caller's whole run and counts
  against the callee's function, not the caller's. Calls nest at most 32 deep, and a
  chain may come back into a mod already in it at most twice; past either limit the call
  is refused and the caller's run fails with a message naming the callee. The engine
  checks the callee's own grant as it is when the call runs, never the caller's: a
  callee refused a node its caller holds is refused (r8/run-actor found r7/proofs-4's
  test had stripped the node from a `mod.toml` after the build, which bakes the
  permissions into the module, so the grant never changed). A re-entered mod runs on a
  spare instance that knows its functions as the first does (a spare had none, so a
  trait's function called on one could not name its entity to another mod; fixed in the
  engine, r8/run-actor). Trait calls go
  to whichever mod offers the trait for that component (X3) [X4; agreed with the
  mod-calls and script-host-access engine specs, 2026-11-09 and 2026-11-10]. <!-- proof: test crates/patina-db/tests/crossmod.rs::f_a_dependencys_function_that_fails_is_handled_as_a_mods_own; test e2e/manifold/tests/crossmod.rs::a_call_between_mods_fails_carries_lists_and_its_trait_event_is_heard; test e2e/manifold/tests/freeze.rs::an_offerer_that_crashes_undoes_the_cast; test crates/patina-db/tests/x4_stacks.rs::a_dependencys_function_takes_an_item_stack; test e2e/manifold/tests/freeze.rs::a_nova_freezes_what_any_mod_offers; test e2e/manifold/tests/r7_call_depth.rs::a_call_past_32_deep_is_refused_naming_the_callee; test e2e/manifold/tests/proofs_r7_b_calls.rs::a_call_runs_under_the_callees_permissions; test e2e/manifold/tests/proofs_r7_b_calls.rs::a_crash_is_counted_against_the_callees_function; test e2e/manifold/tests/proofs_r7_b_calls.rs::calls_nest_at_most_32_deep; test e2e/manifold/tests/proofs_r7_b_calls.rs::a_chain_comes_back_into_a_mod_at_most_twice; test e2e/manifold/tests/proofs_r7_b_calls.rs::a_callee_without_the_permission_is_refused_whatever_the_caller_holds -->
- Opening worlds, changing teams and sending messages need the engine's `world.manage`,
  `team.manage` and `message.send` permissions. An experience's own game mods hold them
  by default; any other mod needs the server operator to grant them and lists them in its
  `uses` [agreed with the script-host-access engine spec, 2026-11-10]. <!-- proof: test e2e/manifold/tests/proofs_r7_b_safety.rs::a_game_mod_holds_the_script_host_nodes_by_default; test e2e/manifold/tests/proofs_r7_b_safety.rs::a_mod_not_granted_the_nodes_is_refused_them; test crates/patina-db/tests/proofs_r7_b.rs::a_game_mod_opens_worlds_makes_teams_and_tells_without_asking; test crates/patina-db/tests/proofs_r7_b.rs::another_kind_of_mod_lists_world_manage_and_world_set_time; error P0445 -->
- **The build checks a mod's `[permissions] uses`** (P0445) [built 2026-11-20,
  criterion-5; each call below decided by the owner, 2026-11-20, accepting the
  provisional call, with its alternative]. The host's prelude marks the calls that always
  need a node (`ItemStack.mint`: `item.give`; `Inventory.take` and a carrier's `take`:
  `item.edit`; `play_animation`: `gameplay.presentation`; `world.spawn`: `entity.spawn`,
  as the engine asks of every spawn [the owner's decision, 2026-12-05], and with an
  `owner:` `entity.others` too), and a write to a block's property needs `build.state`. The build
  says so at the first such call in each file, as an error, with a quick fix that adds
  the node to `mod.toml`. It checks only when it has the mod's `mod.toml`. A node needed
  only on some runs (who caused the run, whose creature it is, a bag's layout) and those
  a game module holds without asking (`message.send`) stay the engine's to refuse. The
  alternatives: every such call reported; a warning; per-call data from the engine
  (`host.json` names permissions only in prose). <!-- proof: test crates/patina-db/tests/permissions.rs::a_mint_without_item_give_is_an_error_whose_fix_asks_for_it; error P0445; test crates/patina-db/tests/permissions.rs::a_script_with_no_mod_toml_is_held_to_nothing; test crates/patina-db/tests/permissions.rs::spawning_needs_entity_others_only_with_an_owner; test crates/patina-db/tests/permissions.rs::spawning_needs_entity_spawn_whose_fix_asks_for_it; test crates/patina-db/tests/permissions.rs::a_block_write_needs_build_state; test crates/patina-db/tests/permissions.rs::taking_and_playing_name_their_nodes -->
- Optional dependencies are marked `optional = true` in `mod.toml` and used inside
  `if mod beltworks { … }`, where their pub names work and are checked against their
  published surface; outside the block they don't exist. When the mod is missing, or
  installed at an incompatible version (reported in the log and studio), the block and
  anything needing it are skipped. Optional data patches apply only when it is present;
  an installed optional dependency loads first. Glue mods suit deep integration [X5].
  A dependency installed outside the range is skipped as a missing one is: a
  `Patch(optional: true)` aimed at its entries is skipped at the data stage, with a log
  line, though its own data loads [R8-3; decided (owner, 2026-12-05)]. A patch without
  `optional: true` aimed at a skipped dependency's entries is a missing target, as any
  patch whose target doesn't exist: the load fails with an error at the patch's file and
  line naming the target, the dependency, the range the mod takes and the version
  installed [R9-2; decided (owner, 2026-12-05)].
  (Built since crossmod-1, the compiler's half: `if mod x { … } else { … }` is checked
  against the dependency's surface, its names exist only inside (P0621); since
  crossmod-unignore it runs, asking the engine whether the mod loaded (`calls.is-loaded`,
  E2, bulk-16). Optional data patches are built in the engine as `Patch(optional: true)`,
  with its test (re-audit 2026-12-01).) A dependency's `pub block` named on a found block
  (`thing.block?.Conveyor`) is one of its names; its surface names its type's key, and a
  name two dependencies' blocks share is P0609 written bare, as a component's is [the
  owner's decision, 2026-12-04]. <!-- proof: test crates/patina-db/tests/crossmod.rs::o_an_optional_dependencys_names_exist_only_inside_if_mod; error P0621; test crates/patina-db/tests/crossmod.rs::x5_a_dependencys_block_is_asked_of_a_found_block; test crates/patina-db/tests/crossmod.rs::x5_a_block_name_two_dependencies_share_says_which; test crates/patina-db/tests/crossmod.rs::x5_a_block_its_surface_names_no_key_for_is_refused; test crates/patina-db/tests/blocks_check.rs::a_pub_block_is_on_the_surface; test crates/patina-sema/tests/src/grade_test.rs::a_blocks_key_is_graded; test e2e/manifold/tests/crossmod.rs::an_if_mod_block_runs_only_when_the_mod_is_there; test e2e/manifold/tests/crossmod.rs::x5_an_optional_dependency_installed_outside_its_range_is_skipped; test e2e/manifold/tests/proofs_r7_c_load.rs::an_optional_dependency_loads_first_and_its_data_patch_applies_only_when_there; test e2e/manifold/tests/proofs_r9_answers.rs::an_optional_patch_of_a_dependency_outside_its_range_is_skipped; test e2e/manifold/tests/proofs_r9_answers.rs::a_required_patch_of_a_dependency_outside_its_range_is_a_load_error; test crates/patina-db/tests/audit_deps.rs::an_optional_dependencys_component_in_a_with_is_inside_if_mod_only -->
- Each release publishes its interface (everything `pub` with its types, trait contracts,
  event parameters and public data keys), written by the compiler. The studio grades
  changes against the last release as breaking, compatible or internal, and publishing
  refuses a version number that understates them. Servers check dependents at load and
  refuse with a clear message (an optional dependency counts as absent), never failing
  mid-game. `deprecated("…")` keeps old items working with a warning until the next
  major version; renamed data keys can carry an alias [X6]. There is no overloading by
  label: a name is one function, so a new form of it is a parameter with a default
  (`fn reset(hard: bool = false)`), and a second function of the name is P0402 [the
  owner's decision, 2026-12-04]. Adding a parameter with a default grades as breaking,
  since a dependent's compiled call passes every argument, until the compiler keeps an
  entry of the old arity [the owner's decision, 2026-12-04]. Below 1.0 each grade moves
  down one place, as Cargo reads versions: a removal or a change needs a new minor
  version, and an addition a new patch (`0.4.1` with a function added is `0.4.2`, with
  one removed `0.5.0`); `patina publish` refuses a version that says less and names the
  least one that says it [Q44; the owner's decision, 2026-12-05]. (Built since crossmod-1:
  `patina publish` grades the release against the last one's interface and refuses a
  version that understates it; `deprecated("…")` warns a dependent's use, P0449; public
  data keys are in the graded interface, 2026-11-22; renamed data keys keep their old keys
  as aliases (`was`, the engine's data stage, batch V); `deprecated` on a struct's field and
  a trait's function, warned where a dependent reads or gives the field or calls the
  function, 2026-12-01; a `pub type` alias graded by the type it spells out,
  2026-12-04. The studio's grading is not built.) <!-- proof: test crates/patina/tests/publish_driver.rs::x6_a_release_whose_version_understates_its_change_is_refused; test crates/patina-sema/tests/src/grade_test.rs::a_version_that_understates_its_grade_is_refused; test crates/patina-sema/tests/src/grade_test.rs::below_one_an_addition_is_a_patch_and_a_break_a_minor_and_the_refusal_names_the_version; test crates/patina/tests/publish_driver.rs::q40_q44_a_release_says_what_each_fn_reads_and_changes_and_an_addition_is_a_patch; test crates/patina-db/tests/crossmod.rs::i_what_a_dependency_deprecates_is_on_its_surface_and_warned_where_used; error P0449; test crates/patina/tests/publish_driver.rs::x6_a_public_data_key_gone_is_graded_breaking; test crates/patina-db/tests/creatures_asks.rs::a_renamed_style_named_by_its_old_key_is_warned_and_built_as_its_key_now; test crates/patina-db/tests/crossmod.rs::x6_a_deprecated_field_and_trait_function_are_warned_where_used; test crates/patina-db/tests/no_overloading.rs::a_function_declared_twice_is_an_error; test crates/patina-db/tests/no_overloading.rs::a_new_form_is_a_parameter_with_a_default; test crates/patina-sema/tests/src/grade_test.rs::a_pub_type_added_is_compatible_and_one_gone_breaks; test crates/patina-sema/tests/src/grade_test.rs::a_pub_type_naming_another_type_breaks_and_one_written_another_way_does_not; ladder conformance/X6; test e2e/manifold/tests/proofs_r7_c_load.rs::a_dependent_is_checked_at_load_by_exactly_what_it_uses; test e2e/manifold/tests/proofs_r7_c_load.rs::a_dependent_of_an_absent_optional_dependency_loads; not-built the studio's grading -->
- `internal fn` is one level between a component's own `fn` and `pub fn`: every
  component of its mod calls it, and the engine, and no other mod. Its mod's surface
  names it in a comment and doesn't declare it, so a dependent naming it is told why
  (P0230) and a released `pub fn` made `internal` grades breaking. The engine holds the
  limit on every route, a trait's included (a declared function's `callers`, empty for
  its own mod; declarations v18, `internal_fns`), so a trait's function can't be one
  (P0429). `internal` is a keyword only before `fn`, in `pub`'s place. On an engine
  without `internal_fns` an `internal fn` isn't declared at all: no other mod reaches it,
  nor the engine. Naming other mods it admits is past 1.0; the engine's list makes that
  additive [the owner, 2026-11-21, decide-or-cut item 3]. <!-- proof: test crates/patina-db/tests/internal_fn.rs::its_own_mod_calls_it_and_the_surface_names_it_only; test crates/patina-db/tests/internal_fn.rs::a_dependent_that_names_it_is_p0230; error P0230; test crates/patina-db/tests/internal_fn.rs::a_traits_function_cant_be_internal; error P0429; test crates/patina-db/tests/internal_fn.rs::it_is_declared_with_its_own_mod_as_its_caller_where_the_engine_reads_callers; test crates/patina-sema/tests/src/grade_test.rs::a_pub_fn_made_internal_is_gone_and_an_internal_one_added_is_nothing; test e2e/manifold/tests/crossmod.rs::an_internal_fn_is_its_own_mods_and_the_engine_refuses_another -->
- The interface also says what each `pub fn` does: what it reads and changes, whether it
  waits or fails, whether it computes only, and whether it is safe in predicted code (P3).
  A dependent's package lists what it uses from each provider, so the check at load is
  exact. In a development session, an edit to a mod that changes nothing its dependents
  use swaps in alone; one that does recompiles the dependents in the session and swaps
  them together at one tick, or is refused with the errors at their call sites while the
  world keeps the last version that compiled; a dependent installed from the registry
  refuses the edit, naming what it uses [X6; agreed with the mod-calls engine spec,
  2026-11-09]. The published interface (`.patina/interface.pta`) says it on a comment line
  just above each `pub fn`, worked out by the compiler from the body and everything of
  its own mod it calls: `// reads level, Entity.position; changes event filled, level`,
  each side sorted, `nothing` when empty; a var or setting of its own component by name,
  another component's with it, a host member by its type (reading when the host admits
  it in `read` mode), `event e`, `adds C`, `Amount.mint`, `random`, `block`, and another
  mod's function by that mod (reading when its surface says it computes only). The line
  is for the people who read the release: a dependent builds without it and grading
  ignores it, so a function that comes to read or change something else is internal,
  unless it loses `// computes only`. `patina build` writes no `.patina/interface.pta`:
  it is the last release's record; a dependent beside the mod reads the surface from its
  scripts or its component's `patina:interface` section [Q40; the owner's decision,
  2026-12-05]. `patina watch <provider> --dependent <folder>` is the session: each
  provider edit is checked against each dependent, refused with the dependent's errors
  at its call sites and nothing written, or written with the dependents it changed.
  In the game's development session, a dependent installed as a package (from the
  registry, or any mod not loaded from its folder) is never rebuilt: a provider edit
  that breaks what it uses is refused, naming each use, and waits for no save of it.
  A registry package and a mod put in the mods folder by hand are not told apart: both
  are installed (not a development mod) [R10-3; decided (owner, 2026-12-05)]. (Not built: the Studio's session, which
  will hold the same check. The engine's exact load check, its swap of a provider and
  dependents saved together, and its check of a dependent reloaded alone against the
  providers it keeps are built.) <!-- proof: test crates/patina-db/tests/crossmod.rs::d0_the_surface_marks_what_waits_and_says_what_a_component_offers; test crates/patina-sema/tests/src/grade_test.rs::a_function_gaining_a_mark_is_what_dependents_used; test crates/patina-db/tests/creatures_check.rs::a_surface_lists_its_pub_functions_and_which_compute_only; test e2e/manifold/tests/proofs_r7_c_load.rs::a_dependent_is_checked_at_load_by_exactly_what_it_uses; test e2e/manifold/tests/proofs_r7_c_load.rs::a_provider_edit_swaps_alone_or_with_its_dependents_or_is_refused; test crates/patina-db/tests/published_effects.rs::each_pub_fn_is_said_to_read_and_change_what_its_body_and_its_calls_do; test crates/patina-db/tests/published_effects.rs::a_dependent_builds_against_the_surface_without_the_lines; test crates/patina-sema/tests/src/grade_test.rs::what_a_function_reads_and_changes_grades_internal; test crates/patina/tests/publish_driver.rs::q40_q44_a_release_says_what_each_fn_reads_and_changes_and_an_addition_is_a_patch; test crates/patina/tests/dev_dependents.rs::a_provider_edit_is_checked_against_its_dependents_and_refused_at_their_call_sites; test e2e/manifold/tests/r10_rest.rs::an_installed_dependent_refuses_a_provider_edit_naming_what_it_uses; not-built the Studio's session holding the same check (Studio) -->
- When a mod is removed, its things stay offline and untouched: blocks as the unknown
  placeholder with their data (they can't be broken or overwritten), its components on
  entities as offline records, its items in inventories as unusable placeholders. Other
  mods carry on (contracts find fewer things, `if mod` blocks are skipped, hard dependents
  don't load). Its paused calls stay offline and untouched too, and are checked when the
  mod returns, as a loaded world's are (M4): those whose waits still match its code carry
  on, and the rest are cancelled and its `on load` runs. Putting it back restores
  everything. `/mods purge` removes them after confirming, destroying items through a
  "purged" sink. The server reports what's offline on start [X7; paused calls kept, not
  dropped, as agreed with the guest-runtime engine spec, 2026-11-09]. (Built since
  r7/engine-levers: the start report, which reads the save for what no loaded mod
  declares, by namespace: block names and the chunks that hold them, component records,
  stacks in containers, and paused calls of a mod not running; logged, and kept as the
  world's `OfflineReport`. Built since r8/purge, as the owner agreed on 2026-12-05: an
  entity with one component of a removed mod is restored without it, the component kept
  as an offline record beside it (as a player's held entries are) and written back by
  every save, so a world carrier with a removed mod's component stays the world's one
  carrier, its other components working, and gets the component back with its values when
  the mod returns; an entity whose components are all the mod's, or with an engine key
  the build does not know, stays offline whole. And `/mods purge <mod>`: admins and the
  server console only; it first says what the purge drops and asks for `/mods purge <mod>
  confirm`, which records it; `/mods purge <mod> cancel` takes it back before the next
  start, and `/mods purge` lists the pending ones; only a mod the start report keeps
  offline can be purged. The purge is saved with the world and applied at the next start,
  native or browser, before anything loads, in one transaction over the whole save, unloaded chunks
  and offline players' records included: the mod's blocks become air with their block
  components, its component records go from entities, players and blocks, an entity of
  its archetypes goes whole, its paused calls go, and every stack of its item kinds is
  destroyed and logged in the item ledger as a burn under the `purged` sink. The start
  report marks a mod with a pending purge as dropped now and the start logs what each
  purge dropped; a purge of a mod that is loaded again is cancelled with a warning, and a
  sweep that fails stops the start with the purge still pending. The sweep reaches the
  mod's cell layer entries, chunk props and assembly grid cells (an emptied assembly
  goes), and marks the LOD pages over swept blocks dirty (built in the engine, r8/engine-misc:
  manifold-saves `a_sweep_reaches_props_layers_and_grids_and_dirties_the_pages_over_swept_blocks`,
  manifold-server-state `a_purge_drops_its_layer_entries_and_props` and
  `a_purge_drops_its_blocks_from_assembly_grids_and_an_emptied_assembly`). The browser
  host runs the same report and sweep over its save, the same reach, and `/mods purge`
  works there (built in the engine, r10/loads-engine: manifold-host-web
  `the_browser_store_sweeps_a_purge_over_its_plain_rows` and the browser gate
  `assert-mod-purge.mjs`); a chunk row a native save compressed with its trained
  dictionary is unreadable in the browser and left as it is, as an unreadable row is
  natively; browser-written saves are plain rows, so this matters only for a native save
  opened in the browser [R10-4; decided for now (owner, 2026-12-05)].) <!-- proof: test e2e/manifold/tests/removed_mods.rs::a_removed_mods_things_are_kept_offline_reported_and_restored; test e2e/manifold/tests/proofs_r7_c_saves.rs::a_removed_mods_things_stay_offline_and_come_back; test e2e/manifold/tests/removed_mods.rs::a_purged_mods_things_are_gone_for_good -->
- Safety is the host's to enforce, never the compiler's. The rule: scope by ownership
  first, ask consent only to reach beyond, and cap every size and rate a mod controls.
  Raised messages get size and rate caps like `emit`, and handlers declare the event
  keys they hear; a `pub` event reaches only mods that list the raiser as a dependency.
  A declared entity handler hears only about entities carrying its component. Cooldown
  keys are prefixed with the calling mod's id by the host, with a cap per mod per entity
  [decided by the owner, 2026-11-11; built in the second engine wave, 2026-11-14]. A
  mod built before the wave hears its own events, and entity events about entities
  carrying any of its components. A mod plays only its own sounds, a dependency's, or a
  dependent's (a mod that lists it opened its sounds to its code): the host refuses
  another mod's sound in every path, predicted, server and client, by who declared it
  (the engine's final list D40; found built in r7/engine-levers). <!-- proof: test crates/patina-db/tests/crossmod.rs::d_a_mod_not_under_deps_gives_no_event_to_hear; test e2e/manifold/tests/sound_owners.rs::a_mod_plays_its_own_and_its_dependencies_sounds_and_no_others; test e2e/manifold/tests/proofs_r7_b_safety.rs::a_handler_hears_only_the_keys_it_declares; test e2e/manifold/tests/proofs_r7_b_safety.rs::an_entity_handler_hears_only_about_its_components_entities; test e2e/manifold/tests/proofs_r7_b_safety.rs::each_mod_holds_its_own_32_cooldowns_keyed_by_its_id; test e2e/manifold/tests/proofs_e_caps.rs::an_events_words_and_a_ticks_raises_are_capped; test e2e/manifold/tests/proofs_r8_harness_raises.rs::each_mod_raises_up_to_4096_records_a_tick; test e2e/manifold/tests/proofs_r8_harness_raises.rs::each_mod_raises_up_to_1_mib_of_arguments_a_tick -->
- A value whose type is a trait is a thing: one component of one entity that offers the
  trait. It holds the entity and the offering component's type, never a pointer or a
  position, so a reload of either mod leaves it meaningful. What can be done with one:
  call what the trait promises, `.entity`, `.position`. An entity that carries two
  components offering the trait is two things. A function that takes a thing is one
  body, whatever offers [decided under the owner's delegation, 2026-11-14]. <!-- proof: test crates/patina-db/tests/freeze_backend.rs::an_entity_with_two_offering_components_is_two_things; test crates/patina-db/tests/freeze_backend.rs::a_function_that_takes_a_thing_is_one_body; test crates/patina-db/tests/freeze.rs::a_thing_has_what_its_trait_promises; test e2e/manifold/tests/freeze.rs::a_live_edit_to_an_offerer_reaches_the_next_cast -->
- A thing is kept: in a `var` (`var kept: Hot? = none`, synced or not), as a list's item,
  across a `wait` and handed to a task. It is saved as the engine's `Option` of an
  entity's offer and reference or of a block's offer and cell, so after a save and a load
  it is the same thing; one whose entity is gone reads `none`, and drops out of a list
  (X7) [decided under the owner's delegation, 2026-11-14; built 2026-11-19, lang-core-2].
  A thing as a struct's field or a map's value is built since (lang-core-4). One whose
  offering mod is no longer loaded still reads as kept (its entity is found by its
  lasting id), and a call on it fails at the call: through a trait only the mod names,
  "nothing in this mod offers"; through one other mods offer, the engine's `missing`
  answer, "the thing is gone, or no longer offers it" [tested 2026-12-05,
  r5/lang-names; the engine's side, a save loaded without the offering mod, in the
  end-to-end test]. <!-- proof: test crates/patina-db/tests/lang_core_2.rs::a_thing_is_kept_in_a_var; test e2e/manifold/tests/lang_core_2.rs::a_thing_kept_in_a_var_survives_a_save_and_a_load; test crates/patina-db/tests/blocks_backend.rs::a_found_block_kept_across_a_wait_is_called_by_its_cell; test crates/patina-db/tests/lang_core_4.rs::a_gone_thing_drops_out_of_a_kept_map; test crates/patina-db/tests/lang_core_4.rs::a_thing_is_a_map_s_value_and_a_struct_s_field; test crates/patina-db/tests/kept_thing_unloaded.rs::a_thing_whose_offerer_is_gone_reads_as_kept; test crates/patina-db/tests/kept_thing_unloaded.rs::a_call_on_it_through_the_mods_own_trait_fails_at_the_call; test crates/patina-db/tests/kept_thing_unloaded.rs::a_call_on_it_through_a_pub_trait_fails_as_the_engine_answers; test e2e/manifold/tests/kept_unloaded.rs::a_thing_kept_past_its_offerers_mod_reads_as_kept_and_its_call_fails; test crates/patina-db/tests/proofs_d_crossmod.rs::a_gone_thing_drops_out_of_a_kept_list -->
- A kept thing's offer is saved as the offering component's type id (the `fnv1a` of its
  key, the engine's own identity of the key), not the key's text, which would make every
  save longer [decided by the owner, 2026-11-20, accepting the provisional call]. <!-- proof: test crates/patina-db/tests/proofs_f_crossmod.rs::a_kept_things_offer_is_saved_as_its_components_type_id -->
- A kept block thing reads as kept while its block type is offered; whether its cell
  still holds the block is found at the call, which fails the run at the line, not at
  every read (a world query per var) [decided by the owner, 2026-11-20, accepting the
  provisional call]. <!-- proof: test crates/patina-db/tests/blocks_backend.rs::a_found_block_kept_across_a_wait_is_called_by_its_cell; test e2e/manifold/tests/proofs_r7_b_blocks.rs::a_kept_block_whose_cell_changed_fails_the_run_at_the_call -->
- A trait call is dispatched by a compiled switch inside a mod (a direct call, no table)
  and by the host's offer table across mods (one host call per thing). A trait that is
  not `pub` never reaches the host: only a `pub` trait's offers can be called from
  another mod. An offered function that crashes undoes the caller's whole run and the
  problem is the offerer's; a call the host refuses fails the run at the caller's line
  [decided under the owner's delegation, 2026-11-14]. <!-- proof: test crates/patina-db/tests/freeze_backend.rs::the_mods_own_things_are_called_directly; test crates/patina-db/tests/freeze_backend.rs::a_trait_that_is_not_pub_is_never_offered_to_the_host; test crates/patina-db/tests/freeze_backend.rs::nothing_offered_is_nothing_found_and_a_refused_call_fails_the_run; test e2e/manifold/tests/freeze.rs::an_offerer_that_crashes_undoes_the_cast -->
- What two mods must agree on comes from the trait's source, never from a position: a
  function's id is the hash of `<trait's mod>::<Trait>::<fn>`, a trait's key is
  `<trait's mod>::<Trait>`, and its shape is the id of its functions and events as
  written, the structure of every type in its signatures included (adding a case to a
  `pub` enum a function takes changes it). Each mod declares, for every trait other mods
  can name, that it declares, offers (with which component) or uses it, with the shape
  it was built against; that declaration is what "offers this trait in this shape"
  means, and nothing hidden is offered (rung 8's `#is` and `#any` are gone). A mod built
  against another shape is not found and is never called with bytes it cannot read, and
  the engine tells the creator once, by name, when the mods load: "`beltworks:conveyor`
  offers another version of `base` `Freezable`, so `frostcraft` won't find it. Rebuild
  `beltworks` against the `base` it is installed with." The derivations are written out
  in `docs/slice-8-report.md`, section 3, and `docs/slice-8-costs.md`, section 3, so a
  mod written against the engine's SDK can offer or call a Patina trait [decided under the owner's delegation, 2026-11-14]. <!-- proof: test crates/patina-db/tests/freeze_backend.rs::an_offerer_declares_what_it_offers; test crates/patina-db/tests/freeze_backend.rs::a_traits_shape_is_the_structure_of_what_its_functions_take; test crates/patina-db/tests/freeze_backend.rs::the_engines_call_reaches_an_offered_function_by_its_id; test e2e/manifold/tests/freeze.rs::mods_built_against_different_versions_of_a_trait_are_told -->
- Finding things by a trait is one question to the engine (`entity.offering`), by the
  trait's key and shape, or by the mod's own component types for a trait only it can
  name: one region query a cast, whatever the number of offering types [decided under the owner's delegation, 2026-11-14]. <!-- proof: test crates/patina-db/tests/freeze_backend.rs::the_nova_freezes_what_any_mod_offers_nearest_first; test crates/patina-db/tests/freeze_backend.rs::the_mods_own_things_are_called_directly; test crates/patina-db/tests/freeze_backend.rs::what_one_nova_asks_of_the_host -->
- A function is summarised by what it touches (the vars it reads and writes, the
  settings it reads, whether its code can reach beyond its own entity), closed over what
  it calls; anything not modelled exactly is "everything". A call onto another entity's
  component reads and writes back only those parts, an offered function declares only
  those parts to the engine, and the caller's own frames are left alone when the callee
  cannot see them. The costs are held by gates in the cost tests (`docs/slice-8-costs.md`,
  section 4), each with a tenth of slack [decided under the owner's delegation, 2026-11-14]. <!-- proof: test crates/patina-db/tests/freeze_backend.rs::the_host_runs_an_offered_function_on_the_entitys_frames; test crates/patina-db/tests/freeze_backend.rs::the_cost_of_a_trait_in_code_for_the_caller; test crates/patina-db/tests/freeze_backend.rs::the_cost_of_a_trait_in_code_for_the_offerer; test crates/patina-db/tests/proofs_f_crossmod.rs::a_functions_summary_is_closed_over_what_it_calls; test crates/patina-db/tests/proofs_d_crossmod.rs::the_guard_leaves_the_frames_alone_in_a_mod_that_offers_no_trait -->
- `patina build --ship` writes a component without its two names sections (a fifth of a
  mod); `build` and `watch` keep them. A shipped build's problems still have their file
  and line. A refusal's words are joined from shared pieces when a run fails [decided under the owner's delegation, 2026-11-14]. <!-- proof: test crates/patina/tests/freeze_driver.rs::a_shipped_build_has_no_names; test e2e/manifold/tests/freeze.rs::a_shipped_build_fails_with_its_lines -->
- One call for a whole list of things (the engine's `call-each`, designed in the
  engine's `specs/trait-calls.md`) was weighed here, and is built since (lists-seams S6): a call into another mod is about 1.1 µs
  plus what the function does at release (2.35 µs measured, Patina to Patina, storing a
  var), and whether a batch is worth its contract is decided on the tower defense's
  numbers [decided by the owner, 2026-11-14]. <!-- proof: test crates/patina-db/tests/crossmod.rs::s6_a_loop_of_trait_calls_is_one_call_each; test e2e/manifold/tests/crossmod.rs::a_loop_of_trait_calls_is_one_call_each -->
- On those numbers (`docs/slice-9-report.md`, section 7): the batch call and a bulk read
  of one value from many entities are both to be built, after every rung of the ladder
  is done, or sooner when a rung needs one. A call onto each of 1,000 things across mods
  is 2.7 ms and picking by another entity's value 0.55 ms; for towers the pick and the
  find cost more than the call [decided by the owner, 2026-11-15; both built since, lists-seams S6 and S7]. <!-- proof: test crates/patina-db/tests/crossmod.rs::s6_a_loop_of_trait_calls_is_one_call_each; test crates/patina-db/tests/bulk_read.rs::a_closure_reading_one_var_reads_it_for_every_entity_at_once; test e2e/manifold/tests/bulk_read.rs::a_bulk_read_gives_what_reading_each_would -->
- Values cross mods as postcard, in parameter order. Allowed in a `pub` trait's
  signature: plain values and quantities, `bool`, `string`, places, `Entity`, and `pub`
  enums and structs of those [decided under the owner's delegation, 2026-11-14]; and
  lists, maps, things and trait values (X4(b), the owner's decision 5 of 2026-12-04). <!-- proof: test crates/patina-db/tests/x4_compound.rs::b_a_traits_calls_and_events_carry_lists_maps_things_and_trait_values; test crates/patina-db/tests/x4_compound.rs::b_what_still_cant_cross_is_refused_where_it_is_written; test crates/patina-db/tests/freeze_backend.rs::every_kind_of_value_crosses; test crates/patina-db/tests/freeze.rs::a_pub_signature_is_pub_all_the_way_down_and_crosses; error P0443 -->
- A trait's default function is compiled into each offerer that leaves it out, as that
  component's own function, and is checked once, in the trait, against the trait alone.
  A trait's events are the offerer's own, heard inside the offerer's mod; through a
  dependency's component a mod `needs`, it is heard (crossmod-1); and through the trait
  from a mod that doesn't depend on the offerer, `on Freezable.thawed(thing: Freezable)`
  (crossmod-unignore, on the engine's E1). A struct, a component (crossmod-1 T) and a
  block type (trait-remainders, P0439 retired) may offer a trait function that `fails`
  [decided under the owner's delegation, 2026-11-14; what is built corrected to the
  compiler, 2026-11-20 and at batch L]. <!-- proof: test crates/patina-db/tests/freeze.rs::a_missing_function_is_asked_for_and_a_default_is_given; test e2e/manifold/tests/freeze.rs::the_default_answers_for_an_offerer_that_leaves_it_out; test crates/patina-db/tests/freeze.rs::a_default_uses_only_what_its_trait_promises; test crates/patina-db/tests/crossmod.rs::d0_a_dependencys_trait_event_is_heard_through_needs; test crates/patina-db/tests/crossmod.rs::e1_a_trait_event_is_heard_from_whatever_offers_it; test e2e/manifold/tests/crossmod.rs::a_trait_event_is_heard_from_a_mod_not_depended_on; test crates/patina-db/tests/blocks_backend.rs::a_block_types_offered_function_that_fails_answers_failed; test crates/patina-db/tests/crossmod.rs::t_a_trait_function_that_fails_is_offered_and_its_failure_handled_through_the_thing; test crates/patina-db/tests/audit_traits.rs::a_default_nothing_offers_is_checked; test crates/patina-db/tests/audit_traits.rs::a_default_nothing_offers_calls_the_traits_own_functions; test crates/patina-db/tests/audit_traits.rs::a_right_default_builds_offered_or_not -->
- A mod is built against the `pub` surface of each mod it lists under `[deps]` and nothing
  else of it. The surface is one value (the mod's `pub` enums, structs' fields and traits,
  defaults included), made from the dependency's scripts, or, for a dependency given as a
  built component's folder (`mod.toml` and the component, no `scripts/`), from the
  component's `patina:interface` section (crossmod-1 P), or from its published package
  (`--with pumps.mod`, read as the folder it was packed from). `[deps]` decides what exists: a mod not listed gives nothing, and
  naming its type is "frostcraft doesn't depend on beltworks." `mod.Type` names a
  dependency's type (built since: freeze). A mod's own names win over a dependency's; a
  name two dependencies share is an error where it is used. A match on another mod's enum
  needs `else`, since its mod may add a case. A data pack may hold a script that only
  declares (a trait), read for its surface [decided under the owner's delegation,
  2026-11-14]. <!-- proof: test crates/patina-db/tests/freeze.rs::a_mod_that_is_no_dependency_is_unknown_wherever_a_type_is_written; error P0608; ladder examples/scripts/09-freeze-spell/mistakes/r1.pta; test crates/patina/tests/crossmod_driver.rs::p_a_dependency_with_no_scripts_is_read_from_its_component; test crates/patina/tests/crossmod_driver.rs::p_a_dependency_given_as_its_published_package_is_built_against; test crates/patina-db/tests/freeze.rs::a_dependencys_type_may_be_named_by_its_mod; test crates/patina-db/tests/freeze.rs::own_names_win_and_a_name_two_dependencies_share_is_an_error_where_used; error P0609; test crates/patina-db/tests/freeze.rs::a_match_on_another_mods_enum_needs_else; error P0715; test crates/patina-db/tests/freeze.rs::a_dependencys_type_may_be_named_by_its_mod; test crates/patina/tests/freeze_driver.rs::a_dependencys_pub_surface_is_in_scope -->
- Predicted code may not ask the world (`world.all` goes in `server { }`) or call
  through a trait, a call the mod's own switch would settle included, in this compiler
  [decided under the owner's delegation, 2026-11-14]. Inside `server { }` both are the
  server's, as in a server handler (the entry "Inside `server { }`" above; the trait
  call allowed by the owner's decision, 2026-12-04). <!-- proof: test crates/patina-db/tests/freeze.rs::predicted_code_and_the_world; test crates/patina-db/tests/freeze.rs::a_call_through_a_trait_outside_server_is_p0849; test crates/patina-db/tests/freeze.rs::a_call_through_a_trait_inside_server_is_the_servers; error P0848; error P0849 -->

How crossmod-1 built mods working together [built 2026-11-20 and 21, against the slice;
each call below decided under the owner's delegation, with its alternative; the engine
asks E1-E6 in the crossmod-1 engine asks]:
- **The surface says more** (D0): a function that waits is marked `// waits`, a type's
  offered traits (`: Traits`) and `optional` stay on it, and `extend T: Trait` is read.
  A `pub event` handler is checked against `[deps]` (D). Lists and maps of what crosses
  cross a call to a `pub fn` (V). <!-- proof: test crates/patina-db/tests/crossmod.rs::d0_the_surface_marks_what_waits_and_says_what_a_component_offers; test crates/patina-db/tests/crossmod.rs::d_a_mod_not_under_deps_gives_no_event_to_hear; test crates/patina-db/tests/crossmod.rs::v_lists_and_maps_cross_a_call_both_ways; test crates/patina-db/tests/crossmod.rs::g_a_glue_mod_offers_a_dependencys_trait_for_another_dependencys_component -->
- **A call between mods that can fail** (F): the callee answers the host's `failed` with
  its error's value, so the host undoes that call alone and the caller handles it as its
  own mod's (`?? return`, `match`, `try`); its error must cross. What it fails with is
  part of the function's signature, so a provider built before F is refused at load until
  rebuilt: base-items' `CoinPurse.withdraw` was (base `7141be0`, batch L). A component
  built before the engine's bulk-16 is refused at boot too, since bulk-16 changed the
  declarations in place (`item_scopes`): base `09117a2` rebuilds the four code packs
  (batch M). <!-- proof: test crates/patina-db/tests/crossmod.rs::f_a_dependencys_function_that_fails_is_handled_as_a_mods_own; test crates/patina-db/tests/crossmod.rs::f_an_unhandled_failure_of_a_dependencys_function_is_p0703; error P0703; test crates/patina-db/tests/x4_calls.rs::a_dependencys_function_that_can_fail_is_called_and_its_failure_handled; test e2e/manifold/tests/crossmod.rs::a_call_between_mods_fails_carries_lists_and_its_trait_event_is_heard; test e2e/manifold/tests/proofs_r7_c_load.rs::a_provider_built_before_f_is_refused_until_rebuilt -->
- **A failing trait function on a thing** (T) crosses as F's failure does, and a
  component may offer one (P0439 narrowed to block types, whose cell export then had no
  failure to answer; retired by trait-remainders, the export answering `failed`). The failing host call is its own function, emitted only by a mod
  that calls one, so every pin keeps its bytes. `x.T?` waited on the engine (E6; built
  since crossmod-unignore, below). The alternative: `entity.offering` over every carrier, filtered here, a cost per
  use that grows with the world. <!-- proof: test crates/patina-db/tests/crossmod.rs::t_a_trait_function_that_fails_is_offered_and_its_failure_handled_through_the_thing; test e2e/manifold/tests/crossmod.rs::a_trait_function_that_fails_crosses_its_failure; test crates/patina-db/tests/blocks_backend.rs::a_block_types_offered_function_that_fails_answers_failed; test crates/patina-db/tests/crossmod.rs::t_a_dependencys_trait_is_asked_of_one_entity -->
- **A contract mod** (K) holds traits, enums and structs (P0448), builds its surface and
  no component; its publish was refused naming the engine's contract kind (E3) until
  crossmod-unignore (below). <!-- proof: test crates/patina-db/tests/crossmod.rs::k_a_contract_mod_holds_traits_enums_and_structs_only; error P0448; test crates/patina/tests/publish_driver.rs::a_contract_mod_publishes_its_surface_without_code -->
- **A release is graded at publish** (I): the same version published again is the same
  release only if its interface grades internal (the alternative, refusing any version
  not above the last, would need a bump to repack); newly marking something `deprecated`
  grades compatible and removing a deprecated item stays breaking (the alternative,
  internal, hides the signal semver guides count as minor); `deprecated("…")` stands on
  the item's or member's line or the line before, and a dependent's use of the type,
  component, function or event warns (P0449), and since 2026-12-01 a struct field read or
  given and a trait function called (the alternative, `@deprecated`, isn't what the
  decision writes). <!-- proof: test crates/patina/tests/publish_driver.rs::x6_a_release_whose_version_understates_its_change_is_refused; test crates/patina-sema/tests/src/grade_test.rs::deprecating_is_compatible_and_keeps_what_it_marks; test crates/patina-db/tests/crossmod.rs::i_what_a_dependency_deprecates_is_on_its_surface_and_warned_where_used; test crates/patina-db/tests/crossmod.rs::i_a_mods_own_use_of_what_it_deprecates_is_no_warning; error P0449; test crates/patina-db/tests/crossmod.rs::x6_a_deprecated_field_and_trait_function_are_warned_where_used; test crates/patina-sema/tests/src/grade_test.rs::deprecating_a_field_or_a_trait_function_is_compatible -->
- **A glue holder's `self` is the dependency's component on the entity** (G), reached
  through the host as a `needs` is; its offer is declared under the dependency's
  component type; its function declares no reads or writes of its own; the trait's
  events stay the component's to raise. The alternative: `self` as the entity, with
  `self.Pump.f()`, wordier, where `extend` gives `self` the extended type everywhere
  else. <!-- proof: test crates/patina-db/tests/crossmod.rs::g_a_glue_mod_offers_a_dependencys_trait_for_another_dependencys_component; test crates/patina-db/tests/crossmod.rs::g_a_glue_mod_names_a_dependencys_pub_component_and_writes_the_trait; test e2e/manifold/tests/crossmod.rs::a_glue_mod_offers_a_trait_for_another_mods_component -->
- **`if mod x { … } else { … }` is an `if` whose condition is a dependency** (O), as
  `if let` is, standing where a statement does: an optional dependency's names outside
  its block are P0621 (a `needs` line included), a mod not in `[deps]` P0622, a required
  one warns (P0623) and builds with its block always run, and an optional one stopped the
  build at the `if mod` (P0624, retired by crossmod-unignore) until the engine said
  whether a mod is loaded (E2). The
  alternatives: the block compiled as never run until E2, which would ship code that
  silently never runs (no stand-in probe, which would need the optional mod to export a
  function); a member-level `if mod`, left out until a mod needs one. <!-- proof: test crates/patina-db/tests/crossmod.rs::o_an_optional_dependencys_names_exist_only_inside_if_mod; error P0621; error P0622; error P0623; test e2e/manifold/tests/crossmod.rs::an_if_mod_block_runs_only_when_the_mod_is_there -->
- **The surface rides in the component** (P, `patina:interface`) only when the mod has a
  `pub` surface and the build is to ship (`--ship`, publish), so a development build
  keeps every byte pin; a dependency folder with no `scripts/` is read from its
  component. The alternative: a separate file in the package, which the packer, not the
  compiler, decides on. <!-- proof: test crates/patina/tests/crossmod_driver.rs::p_a_dependency_with_no_scripts_is_read_from_its_component -->
- **A published package is read as the folder it was packed from** (2026-11-22, the
  orchestrator's Q1: the `zip` crate at the engine's pin, `=2.4.2`, with its reader's
  limits). A path inside a `.mod` file is one of its entries. A dependency given as
  `--with pumps.mod` is read as `pumps/` would be: its `mod.toml`, its surface from the
  component the package names `mod.wasm`, and its `data/`. A package replaced is a change to
  the build, which `patina watch` sees. A package is never written to, and one that can't be
  read is refused when the dependent opens. The alternative, the engine's
  `manifold-mod-archive` as a path dependency, would tie every compiler build to an engine
  checkout. A contract's package carries its surface as `interface.pta` at its root: the
  engine's packer packs it beside `mod.toml` and refuses a contract without one (EA1,
  2026-11-22). No host reads it. <!-- proof: test crates/patina/tests/crossmod_driver.rs::p_a_dependency_given_as_its_published_package_is_built_against; test crates/patina/tests/crossmod_driver.rs::p_a_contract_given_as_its_published_package_is_built_against; test crates/patina/tests/publish_driver.rs::a_contract_mod_publishes_its_surface_without_code; test crates/patina/tests/crossmod_driver.rs::p_a_packages_data_is_read_as_the_dependencys_data -->
- **A release's public data keys are graded with its interface** (2026-11-22, X6's "public
  data keys"; PROVISIONAL, owner to confirm): the release's record
  (`.patina/interface.pta`) lists, after its surface, a `// data keys` line and one
  `// data key <kind> <key>` line for each key the mod's own data and assets declare in
  its namespace, of a registry's kind (not the build's own bookkeeping). A key gone is
  breaking, one added compatible, and a key the replacing entry of the same kind lists as
  an alias (`was <old key>`) compatible; an alias dropped before the next major version
  is breaking. The aliases are the engine data stage's (EA2, batch V): an entry's
  `was: ["<ns>:<old>"]`, its own namespace only, resolved for references, patch targets
  and saves with `DATA019`; the compiler reads them into its catalog, and an old key named
  in a script or data file builds as the key now with P0449.
  Keys a mod lists by hand in `assets.txt` aren't its own and aren't graded. A record
  without the `// data keys` line was written before keys were listed, and compares none,
  so the first release after this isn't refused for keys it always had. The surface a
  dependent compiles against lists no keys: they reach it through the package's data.
  The alternative, keys in the surface itself, would put data into every dependent's
  build. <!-- proof: test crates/patina/tests/publish_driver.rs::x6_a_public_data_key_gone_is_graded_breaking; test crates/patina-sema/tests/src/grade_test.rs::a_public_data_key_gone_breaks_and_one_kept_as_an_alias_does_not; test crates/patina-db/tests/creatures_asks.rs::a_renamed_style_named_by_its_old_key_is_warned_and_built_as_its_key_now; error P0449 -->
- **A call between mods that waits** (W): the callee answers from a task of its own mod,
  a wrapper the compiler adds per waiting `pub fn` (`F~begin` starts `F~waits`, which
  calls the function and hands the result to `finish-waiting`), so its body before its
  first wait runs at the next tick's recheck, not inside the caller's run; the caller
  calls `call-waiting`, pauses on the key and reads the result when woken. Only a mod
  that serves or makes such a call has the larger task state, so every other mod builds
  byte for byte as before. A started one goes through a function the caller's
  component gets (`<Component>.<callee>~started`), which makes the call and waits with
  it: the task is the caller's, and cancelling it cancels the call (lists-seams S4). One
  racing in `wait first` goes through the same function, raced as a local waiting call
  is; a race resumes a call paused on another mod's answer whenever it is woken, since
  the answer wakes the task, not the call (lists-seams S5). <!-- proof: test crates/patina-db/tests/crossmod.rs::w_a_dependencys_function_that_waits_is_offered_and_waited_on; test e2e/manifold/tests/crossmod.rs::a_call_between_mods_waits_with_the_callee; test e2e/manifold/tests/crossmod.rs::a_call_between_mods_that_waits_is_started_cancelled_and_raced -->
- A list or a map in an event's values or a trait's call: built by X4(b) (the owner's
  decision 5, 2026-12-04). Built before (lists-seams): a list or a map of
  entities or players, a thing and a struct's trait value in a call to a `pub fn`
  (S1-S3), `call-each` for a loop of trait calls on narrow things (S6), and the bulk read
  for a list function whose closure reads one var of the mod's own component (S7: one
  shared entry a component part, `patina.bulk.part.<part>`, by the var's offset and
  width; measured in `specs/s7-measure.md`: at 100 entities `max_by`'s own cost falls
  from 92 to 50 µs). Built since (X4 batch, 2026-12-01): a list or a map in an optional,
  or in a struct an enum's case holds, in a call to a `pub fn`. <!-- proof: test crates/patina-db/tests/crossmod.rs::s1_lists_of_entities_and_players_cross_a_call; test crates/patina-db/tests/crossmod.rs::s2_things_cross_a_call; test crates/patina-db/tests/crossmod.rs::s3_trait_values_cross_a_call; test crates/patina-db/tests/crossmod.rs::s6_a_loop_of_trait_calls_is_one_call_each; test crates/patina-db/tests/bulk_read.rs::a_closure_reading_one_var_reads_it_for_every_entity_at_once; test crates/patina-db/tests/x4_compound.rs::a_a_list_or_map_crosses_in_an_optional_or_an_enums_case; test crates/patina-db/tests/x4_compound.rs::b_a_traits_calls_and_events_carry_lists_maps_things_and_trait_values -->
- **X4 (b): a trait's call and an event carry what a call to a `pub fn` carries** [the
  owner's decision, 2026-12-04; widens the limit above, "a list or a map in an event's
  values or a trait's call"]. A `pub` trait's functions take and give, and an event (a
  component's own, and a trait's) carries, lists and maps (of what crosses, of players,
  of things and of trait values), a thing found through a trait, alone or optional, and
  a struct's trait value, each as the bytes a `pub fn`'s call gives it; the
  callee calls a trait value's functions only for its own structs, as a `pub fn` does.
  Built on `lang/traits`; P0443 and P0511 refuse only what is left.
  - What stays refused is a unique value (an amount, an item stack, a list of stacks) in
    an event or a trait's call: an event is heard by every handler and a trait's call
    reaches whichever mod offers it, and a unique value is in one place at a time
    [decided under the owner's delegation, 2026-12-04]. A `pub fn`'s call still moves
    one. The alternative: a trait's call moving one as a `pub fn`'s does.
  - A `text` stays out of an event's values (P0511) [decided under the owner's
    delegation, 2026-12-04: X4 (b) names lists, maps, things and trait values, and an
    event's text is C11's]. A trait's call carried a text already (X4 batch).
  - A trait parameter's type in a trait's signature reads as a component function's
    does: a trait some struct offers is a value of any struct offering it, any other a
    thing [decided under the owner's delegation, 2026-12-04, as lang-core-4 decided it
    for functions]. <!-- proof: test crates/patina-db/tests/x4_compound.rs::b_a_traits_calls_and_events_carry_lists_maps_things_and_trait_values; test crates/patina-db/tests/x4_compound.rs::b_the_offerer_reads_them_and_raises_its_event_with_its_values; test crates/patina-db/tests/x4_compound.rs::b_the_hearer_reads_a_trait_events_values; test crates/patina-db/tests/x4_compound.rs::b_a_components_own_event_carries_them; test crates/patina-db/tests/x4_compound.rs::b_what_still_cant_cross_is_refused_where_it_is_written; error P0443; error P0511; test crates/patina-db/tests/x4_compound.rs::c_a_pub_traits_function_takes_and_gives_a_text; test e2e/manifold/tests/crossmod.rs::a_trait_call_and_its_event_carry_lists_maps_and_things -->

How crossmod-unignore built crossmod-1's engine-backed halves [built 2026-11-21 on the
engine's bulk-16; each call below decided under the owner's delegation, with its
alternative]:
- **`if mod x` asks the engine once whether `x` loaded** (`calls.is-loaded`, E2, refused
  in predicted code); P0624 is retired, and a required dependency's `if mod` warns
  (P0623) and runs. The alternative: a probe call into the optional mod, a host call per
  check and an export the optional mod would need. <!-- proof: test crates/patina-db/tests/crossmod.rs::o_an_optional_dependencys_names_exist_only_inside_if_mod; error P0623; test e2e/manifold/tests/crossmod.rs::an_if_mod_block_runs_only_when_the_mod_is_there; test crates/patina-db/tests/proofs_d_crossmod.rs::if_mod_in_predicted_code_goes_in_server; error P0835 -->
- **A contract mod publishes its interface, packed with no code** (E3,
  `Packer::pack_contract`). <!-- proof: test crates/patina/tests/publish_driver.rs::a_contract_mod_publishes_its_surface_without_code; test e2e/manifold/tests/crossmod.rs::a_contract_mod_publishes_and_a_dependent_loads -->
- **`entity.Trait?` asks `entity.offering-on`** (E6): the entity's one offering component,
  the lower type id first; a trait only the mod can name, or a name that is no trait, is
  P0229. The alternative: `entity.offering` over every carrier, a cost per use that grows
  with the world. <!-- proof: test crates/patina-db/tests/crossmod.rs::t_a_dependencys_trait_is_asked_of_one_entity; error P0229; test e2e/manifold/tests/crossmod.rs::a_trait_is_asked_of_one_entity -->
- **A component offering a crossing trait raises the trait's event with each `emit`**,
  beside the component's own event (`raise-trait`, E1), and `on Trait.event(thing:
  Trait)` hears it: run on the entity that raised it, given the thing and the values the
  trait's event declares (X4(b), the owner's decision 5 of 2026-12-04; it carried none
  until then); client code can't hear one (P0853). The alternative: a separate `emit` for
  the trait's event, which an offerer could forget. <!-- proof: test crates/patina-db/tests/x4_compound.rs::b_the_hearer_reads_a_trait_events_values; test crates/patina-db/tests/x4_compound.rs::b_the_offerer_reads_them_and_raises_its_event_with_its_values; test crates/patina-db/tests/crossmod.rs::e1_a_trait_event_is_heard_from_whatever_offers_it; test e2e/manifold/tests/crossmod.rs::a_trait_event_is_heard_from_a_mod_not_depended_on; test crates/patina-db/tests/proofs_d_crossmod.rs::client_code_is_refused_a_traits_event; error P0853 -->
- **The trait event shares bit 25 with script events** until the engine's wide handler
  mask gives it a bit of its own; a system gets trait-event records only when its scope
  names the key, so older mods never see one. Each new import is gated on its engine
  feature (`mod_loaded`, `offering_on`, `trait_events`) with a plain refusal; on an
  engine without `trait_events`, `emit` raises the component's event only. <!-- proof: test crates/patina-db/tests/host_kinds_wide.rs::a_traits_event_has_the_bit_the_engine_gives_it; test crates/patina-db/tests/proofs_f_crossmod.rs::an_engine_without_a_crossmod_feature_refuses_its_import_in_words -->

How host-kinds-wide built the wide handler mask's compiler half [built 2026-11-21 for the
engine's `host_kinds_wide`; each call decided under the owner's delegation, with its
alternative]:
- **The entity kinds' shift is the engine's**: 64 when `host.json` has `host_kinds_wide`,
  else 32, so one compiler builds for either engine, and against an engine without the
  feature every mod is byte for byte as before. The alternative: a compiler per engine. <!-- proof: test crates/patina-db/tests/host_kinds_wide.rs::a_handlers_entity_kinds_start_where_the_engine_says; test e2e/manifold/tests/host_kinds.rs::one_system_hears_an_entity_event_and_a_host_event -->
- **A host bit at or past the shift is refused in words** at build, since it would read
  as an entity kind. The alternative: masking it off, a handler that silently hears
  nothing. <!-- proof: test crates/patina-db/tests/host_kinds_wide.rs::only_entity_kinds_reach_past_the_shift; test crates/patina-db/tests/proofs_f_crossmod.rs::a_host_bit_past_the_shift_is_refused_in_words -->
- **A trait's event declares `Entity.trait_event`'s own bit** (32 with the feature; the
  script events' 25 before it, which hands over trait events too). The alternative: the
  script events' bit on both, which the wide engine never wakes a trait handler by. <!-- proof: test crates/patina-db/tests/host_kinds_wide.rs::a_traits_event_has_the_bit_the_engine_gives_it -->

How base-lib-1 built the base library's first code [built 2026-11-20; the owner's base-lib-1
answers decided L4 and L5, 2026-11-20; each other call below PROVISIONAL, owner to confirm,
with its alternative]:
- **A mod keys what it declares in its namespace** (`mod.toml`'s `namespace`, else its id):
  its components and their parts, its events, its amounts' generated kinds and its traits.
  A dependent names a namespaced dependency's things by that namespace. Everything the
  base library ships is keyed `base:` (`base:coin_purse`, `base:coins`), code included
  [the owner's L4]. Its functions stay named by its id (`base-items::CoinPurse.deposit`),
  as do its brain hooks, block timers, motion kinds, cooldown keys and script screens: a
  call is routed to a mod, and two mods may share a namespace. <!-- proof: test crates/patina-db/tests/key_namespaces.rs::an_amounts_kind_is_keyed_in_the_mods_namespace; test crates/patina-db/tests/key_namespaces.rs::a_dependent_names_a_namespaced_dependencys_things_by_its_namespace; test crates/patina-db/tests/key_namespaces.rs::a_wait_for_the_mods_own_event_is_keyed_in_its_namespace; test crates/patina-db/tests/x4_calls.rs::a_component_needs_a_dependencys_and_hears_its_event -->
- **A trait's key follows the namespace** (`base::Freezable`, whichever base pack declares
  it), reading "`<trait's mod>::<Trait>`" above as the mod's namespace. The trait
  vocabulary lives in `base-logic` [the owner's L5]. The alternative: a trait keyed by its
  pack's id, which the pack could then never leave. The owner kept the namespace
  (2026-11-20): the engine takes a trait declaration under the module's declared
  namespace (built in the engine's bulk-14, lane-4), one declaring mod per key, and a
  version notice names that mod (E13). base-logic owns `base::Freezable`, `Burnable` and
  `Powered` (batch K's base_logic and freeze e2e, no problem said). <!-- proof: test crates/patina-db/tests/key_namespaces.rs::a_trait_and_its_offers_are_keyed_by_namespace; test e2e/manifold/tests/freeze.rs::the_base_librarys_freezable_is_the_trait_both_mods_share; test e2e/manifold/tests/freeze.rs::mods_built_against_different_versions_of_a_trait_are_told -->
- **A component may `needs` a dependency's `pub` component** (`needs hinge: Hinge`): its
  runs go only where the entity carries both; `hinge.toggle()` calls the dependency's
  `pub fn` on the same entity through the host, with a mod call's checks; `on
  hinge.opened` hears its `pub event`. Client code and a block can't yet (P0223), nor can
  a wait for such an event (P0820). The alternative: a dependency's component reached
  only on an entity value, as before (`entity.Hinge.toggle()`). <!-- proof: test crates/patina-db/tests/x4_calls.rs::a_component_needs_a_dependencys_and_hears_its_event; test e2e/manifold/tests/needs_across_mods.rs::a_component_needs_another_mods_and_hears_its_event; test crates/patina-db/tests/x4_calls.rs::client_code_needs_only_its_own_mods; error P0223; test crates/patina-db/tests/error_codes.rs::p0820_a_wait_for_a_dependencys_event; error P0820; test crates/patina-db/tests/proofs_d_crossmod.rs::a_block_is_refused_a_dependencys_component -->
- **A `pub component` is on its mod's surface with its `pub event`s**, even with no
  `pub fn`, so `with Hinge` names it. <!-- proof: test crates/patina-db/tests/x4_calls.rs::a_pub_component_and_its_pub_events_are_on_the_surface -->
- **The base library's packs are what the examples build on**: the ladder and the
  end-to-end tests load them from a manifold-base checkout, as a build reads a
  dependency's data. <!-- proof: test e2e/manifold/tests/base_packs.rs::every_base_pack_boots_and_carries_what_the_examples_name; ladder examples/scripts/03-minigame/king_of_the_hill.pta; ladder examples/scripts/11-questbook/questbook.pta -->

How base-lib-2 built the base library's behaviour [built 2026-11-20; the getter is the
owner's decision of 2026-11-20 and base-teams the owner's L3; each other call below
PROVISIONAL, owner to confirm, with its alternative]:
- **A dependency's `pub var` is read through its getter.** `pub var`, `pub sync var` and
  `pub sync(owner) var` parse. A `pub` component's `pub var`s are on its mod's surface as
  written, and the mod makes a getter for each (`<mod>::<Component>.<var>#get`, among the
  functions other mods call), whether or not it reads the var itself. A dependent's read,
  on another entity (`v.Vault.visits`) or its own through `needs` (`vault.visits`), calls
  it through the host; an amount reads as how much it holds; a private var isn't on the
  surface. The alternative: a getter only for a var some dependent reads, which a mod
  can't know when it is built. <!-- proof: test crates/patina-db/tests/x4_calls.rs::a_dependencys_pub_var_is_read_through_its_function -->
- **A team (or another placed thing) and a `T?` cross a call between mods**, the part of
  K2g base's `Scoreboard` needs (`award(points, to: Team)`, `leader() -> Team?`): a placed
  value by its lasting id; a `T?` whose `T` has a value it never takes (a team's 0) as
  that `T`, any other as a byte saying whether it is there and then its value. The
  alternative: every `T?` with its byte. Lists and maps of what crosses cross a call
  to a `pub fn` since crossmod-1 V; trait values don't cross yet; a call that can fail
  does since base-lib-3 (below), in crossmod-1 F's form. <!-- proof: test crates/patina-db/tests/x4_calls.rs::a_team_and_an_optional_cross_between_mods; test e2e/manifold/tests/base_teams.rs::a_game_scores_its_teams_on_base_teams_scoreboard -->
- **`Vitals` is a host part over the engine's damage receiver**, as `PathFollower` is over
  a path: a component `needs vitals: Vitals` and hears `on vitals.died(by: Entity?)`,
  `on vitals.damaged(amount: float, by: Entity?, left: float)` and
  `on vitals.healed(…)`. A plain `on died` stays no event (T7): base's `Health` hears
  `Vitals` and re-raises a death as `on health.died(by:)`. The alternative: those events
  heard only by the base library. <!-- proof: test crates/patina-db/tests/questbook_run.rs::the_pipelines_events_are_heard_through_vitals; test e2e/manifold/tests/base_vitals.rs::a_game_hurts_and_hears_base_vitals_health -->
- **A `pub fn` of one value that isn't an entity is no brain hook**: a brain hands a hook
  only the entity it is about, so `Scoreboard.of(team: Team)` isn't offered as one. A
  function of an entity, or of nothing, still is. <!-- proof: test crates/patina-db/tests/x4_calls.rs::a_pub_fn_of_a_team_is_no_hook -->
- **The base library's behaviour in Patina** (base `97b5d0d` to `31c15ad`, local until
  the owner's L2): `Hinge` (with its gizmo), `Button` and `Cooldown` in `base-logic`;
  `Health` in `base-vitals`, on the damage pipeline; `Scoreboard` in a new `base-teams`
  pack; with base-lib-1's `CoinPurse`, `Coins` and `Freezable`. A cooldown a base pack
  starts for a game counts against the calling game's 32 per body, scoped by the game
  (the engine keys it by the call chain's first mod) [A8; decided by the owner,
  2026-12-05]. <!-- proof: test e2e/manifold/tests/base_logic.rs::a_game_uses_base_logics_hinge_button_and_cooldown; test e2e/manifold/tests/base_vitals.rs::a_game_hurts_and_hears_base_vitals_health; test e2e/manifold/tests/base_teams.rs::a_game_scores_its_teams_on_base_teams_scoreboard; test e2e/manifold/tests/base_coins.rs::a_game_pays_into_the_base_librarys_purse; test e2e/manifold/tests/freeze.rs::the_base_librarys_freezable_is_the_trait_both_mods_share; test e2e/manifold/tests/r7_answers.rs::a_base_packs_cooldown_counts_against_the_game_that_calls_it; test e2e/manifold/tests/proofs_r7_b_safety.rs::a_base_packs_cooldown_is_its_callers -->

How base-lib-3 built the base library's next behaviour [built 2026-11-20; each call below
decided by the owner, 2026-11-20, accepting the provisional call, with its alternative]:
- **A dependency's function that can fail is called from another mod** as one of the
  mod's own is (`p.CoinPurse.withdraw(2) ?? return`, a `match`), and a failure undoes
  only the callee's run. (Built twice, by crossmod-1 F and base-lib-3 K2h; at their merge
  F's form is kept: the callee answers the host's `failed` with its error's value, rather
  than K2h's status byte inside an ordinary reply.) What it fails with must cross, or the
  function isn't callable from another mod, and the compiler says why. The alternative: a
  failure across mods failing the caller's run too. <!-- proof: test crates/patina-db/tests/x4_calls.rs::a_dependencys_function_that_can_fail_is_called_and_its_failure_handled; test crates/patina-db/tests/crossmod.rs::f_a_dependencys_function_that_fails_is_handled_as_a_mods_own; test e2e/manifold/tests/base_mail.rs::a_game_withdraws_and_mails_coins_through_base_items; test crates/patina-db/tests/proofs_d_crossmod.rs::a_failure_that_cant_cross_is_said_where_the_function_is -->
- **A parameter's default is a value written out** (`""`, `0s`, `.everyone`; P0409
  otherwise, batch K), filled in at the call, in the mod and in a dependent, whose build reads it
  from the dependency's surface. A call leaves out any labelled parameter with one. The
  alternative: any expression, worked out by the callee at each call. <!-- proof: test crates/patina-db/tests/review_sema_rules.rs::d61_a_default_not_written_out_is_p0409; error P0409; test crates/patina-db/tests/x4_calls.rs::a_dependencys_default_fills_the_call -->
- **`world.X` names a dependency's world component** as well as the mod's own
  (`world.Mail`, base-items'): its calls go through the host to the world's carrier, as a
  dependency's component's calls do. The alternative: the mod's own only. <!-- proof: test e2e/manifold/tests/base_mail.rs::a_game_withdraws_and_mails_coins_through_base_items -->
- **A build learns sockets from a dependency's models** (`assets/**/*.model.ron`), and the
  ladder from the base packs', so `@base:hand_r` is base-humanoid's socket and the
  examples' stand-in socket line is gone (removed from `examples/assets.txt` 2026-12-04;
  the compiler's own tests read a stand-in of base-humanoid's model as a build reads the
  model). The alternative: sockets only from the catalog. <!-- proof: test crates/patina-manifold/tests/src/assets_test.rs::a_models_sockets_are_sockets; ladder examples/scripts/08-grapple/grapple_rope.pta; test crates/patina/tests/sockets_driver.rs::a_socket_is_a_dependencys_models -->
- **Base `c9614c4`** adds the team kinds `base:party`, `base:guild` and `base:side` (with
  `Party`, `Guild` and `Side`), `Effects.apply(effect, for length: time)` in base-vitals,
  `Mail` in base-items (a world component a game names), `Coins.withdraw` across mods, a
  group per `Cooldown` call (`ready_for(user, group named: string = "")`), base-vitals'
  `gameplay.damage`, and each code pack's `.patina/shapes.txt`. Its `Burnable` and
  `Powered` traits' functions were base-lib-3's guess (L5 names the traits, not their
  functions); decided by the owner below (item 683, base-logic 0.3.0). <!-- proof: test e2e/manifold/tests/base_teams.rs::a_game_finds_its_players_base_party; test e2e/manifold/tests/base_effects.rs::a_game_puts_an_effect_on_a_player_through_base_effects; test e2e/manifold/tests/base_mail.rs::a_game_withdraws_and_mails_coins_through_base_items; test e2e/manifold/tests/base_logic.rs::a_cooldown_per_everyone_is_one_time_for_all_its_users; test e2e/manifold/tests/base_traits.rs::a_game_switches_what_any_mod_says_runs_on_power; test crates/patina/tests/base_release.rs::each_base_code_pack_carries_its_ledger_and_vitals_its_damage_node -->

How base-lib-4 built the compiler's halves of base's next asks [built 2026-11-21 on the
engine's bulk-15 to bulk-17, merged in batch P; base-lib-4 wrote no entry here, so batch P
records each call as decided under the owner's delegation, with its alternative; the owner
flags any to change]:
- **A setting typed by a dependency's `pub component`** (`let hill: Zone`) points at a
  placed thing carrying it: its `pub event`s are heard (`on start_button.pressed`), its
  `pub fn`s called and `pub var`s read on that thing. A component's name wins over an
  engine type's there (K2d, `5ee9494`). The alternative: the setting is a plain entity,
  and the script asks it `.Zone?` itself. <!-- proof: test crates/patina-db/tests/x4_calls.rs::a_setting_typed_by_a_dependencys_component; test e2e/manifold/tests/base_zone.rs::a_game_asks_base_zone_through_a_setting -->
- **A dependency's `extend` functions are on its surface** and called as the mod's own
  are (`entity.motion.pull(…)`): through the host, as a free function of the dependency,
  run as it, the receiver first; only on a value an entity backs, and never one that waits
  (P0215) (K2c, `5ee9494`, `d47ce17`). The alternative: the extend compiled into each
  caller, run as the caller. Built since (X4 batch, 2026-12-01): on a value that crosses
  as a `pub fn`'s argument does, as its bytes, run on no entity; a player's still isn't. <!-- proof: test crates/patina-db/tests/x4_calls.rs::a_dependencys_extend_function_runs_as_its_mod; test crates/patina-db/tests/x4_compound.rs::d_a_dependencys_extend_of_a_struct_is_called; test crates/patina-db/tests/x4_compound.rs::d_the_dependency_offers_its_extend_as_a_free_function; test crates/patina-db/tests/x4_compound.rs::d_a_players_extend_is_still_refused; error P0215; test crates/patina-db/tests/proofs_d_crossmod.rs::a_dependencys_extend_function_that_waits_is_refused; error P0815 -->
- **Predicted code may call a dependency's function on the presser's own body** when the
  dependency's build marks it predictable on its surface (`// predicted`, or `// predicted
  on its first` when only its first parameter is asked of the press), and the declaration
  says so (`FunctionDecl.predicted`); anything else goes in `server { }` (P0836) (K3,
  `5ee9494`; the engine's side is E8). The alternative: every call into another mod from
  predicted code inside `server { }`. <!-- proof: test crates/patina-db/tests/x4_calls.rs::a_dependencys_extend_function_runs_as_its_mod; test crates/patina-db/tests/x4_calls.rs::a_game_starts_a_dependencys_motion_itself; test e2e/manifold/tests/base_motions.rs::a_game_starts_base_players_dash_itself_predicted; test crates/patina-db/tests/proofs_d_crossmod.rs::a_dependencys_function_its_surface_doesnt_mark_predictable_is_p0836; error P0836 -->
- **`realm.report(player, …)`** calls `report` on the realm component that declares it, the
  mod's own or a dependency's, in the realm `player` is in; the player is named first
  (P0228). `on realm.happened` hears a dependency's realm component's `pub event` (K7,
  `5ee9494`; PROVISIONAL in base-lib-4's docs). The alternative: the realm the code runs
  in, with no player named. <!-- proof: test crates/patina-db/tests/x4_calls.rs::a_dependencys_realm_event_and_function; error P0228 -->
- **A dependency's `pub data` kind** is written in the mod's own `data/` folder and checked
  against the dependency's surface (its `pub` structs, enums and traits, and which `pub`
  trait each `pub` struct offers); a trait field there takes the dependency's offering
  structs and the mod's own. The mod's structs that offer a dependency's trait are listed in
  its `data_kinds.ron` and offered as free struct calls (`calls.call-struct`: the struct's
  data bytes, then the arguments). A kind two dependencies share, or whose root the mod's
  own type names, is left to the engine's load check (K5, `fb1663e`). The alternative: a
  dependent's data checked only by the engine, at load. <!-- proof: test crates/patina-db/tests/quests_dependents.rs::a_dependents_chapter_checks_against_the_packs_structs; test crates/patina-db/tests/quests_dependents.rs::a_dependents_chapter_is_checked_like_the_packs_own; error P0614; test crates/patina-db/tests/quests_dependents.rs::the_games_schema_offers_the_packs_trait; test crates/patina-db/tests/quests_dependents.rs::the_game_offers_its_structs_functions_by_their_offer_ids -->
- **A trait field takes structs from either side of a dependency** (Q2, trait-remainders):
  the mod's own kind with a field of a dependency's trait takes that dependency's offering
  `pub` structs, and a library's code calls a dependent's struct its data holds. Another
  mod's struct is keyed by its namespace with its fields after their length (E19), and a
  call through it runs in that mod (`calls.call-struct`). A library offers its `pub`
  structs for a `pub` trait of its own only when its own kinds take that trait, and the
  mod's own kind takes the trait's own mod's structs, not a third mod's. The alternatives:
  every `pub` struct offering a `pub` trait offered (bytes in mods whose structs never
  reach data), and every loaded mod's schema searched (a file's meaning depending on what
  else is loaded). <!-- proof: test crates/patina-db/tests/quests_dependents.rs::the_games_own_kind_takes_the_packs_structs_too; test crates/patina-db/tests/quests_dependents.rs::the_pack_offers_its_pub_structs_for_its_own_trait; test crates/patina-db/tests/quests_dependents.rs::a_struct_neither_mod_offers_is_still_an_error; test e2e/manifold/tests/crossmod.rs::a_trait_field_takes_structs_from_either_side_of_a_dependency -->
- **A library's `pub` trait in its `pub data` is a value no struct of its own need
  offer.** A `pub` trait named as the type of a field that a `pub data` kind's records
  hold (through any struct or enum they hold) is a value trait, which a dependent's struct
  offers (the questbook's `CoinReward` pattern), though no struct of the library offers
  it: the library's schema names the field `Trait(…)` and declares the trait, so a
  dependent's data holding one of its structs loads at boot, and the library's code
  decodes it and calls its functions through the engine. Every mod that sees the kind
  (the library, a dependent that offers it, one that only reads) holds the trait so. Any
  other trait a kind of data holds that no struct offers (a kind only the mod writes, a
  trait components alone offer) is a build error, P0632, never a field the schema writes
  as a string; a `pub` struct's field of a trait that isn't `pub` stays P0417 [R9-1;
  decided (owner, 2026-12-05)]. <!-- proof: test crates/patina-db/tests/data_held_traits.rs::a_librarys_pub_trait_in_its_pub_data_is_a_value_no_struct_of_its_offers; test crates/patina-db/tests/data_held_traits.rs::a_dependents_data_holds_its_struct_in_the_librarys_trait_field; test crates/patina-db/tests/data_held_traits.rs::a_mod_that_offers_nothing_holds_the_librarys_trait_as_a_value; test crates/patina-db/tests/data_held_traits.rs::a_trait_no_struct_can_offer_in_a_kind_of_data_is_p0632; error P0632; test e2e/manifold/tests/proofs_r10_lang.rs::a_dependents_struct_in_a_librarys_pub_trait_field_boots_and_is_called_by_the_library -->
- **A `player_joined` handler is sent to the player's realm's carrier and to the
  world's**, each dispatch running only where the carrier carries the component, so a
  library's realm component that a dependent's data lists hears joins (`540a268`). The
  alternative: joins sent only for components the mod's own data lists. <!-- proof: test e2e/manifold/tests/base_questbook.rs::a_games_chapter_runs_in_base_questbook -->
- **What a body crafted, placed and broke is heard on that body** (`on crafted`, `on
  block_placed`, `on block_broken`, the engine's E16), and base-quests' happenings stream
  tells its realm, as it does pickups and kills (`4119975`). The alternative: heard on the
  world's carrier. <!-- proof: test crates/patina-db/tests/questbook_run.rs::a_body_hears_what_it_crafted; test crates/patina-db/tests/questbook_run.rs::a_body_hears_the_blocks_it_placed_and_broke_by_their_type; test e2e/manifold/tests/base_happenings.rs::a_game_hears_and_reports_to_base_happenings -->
- **In a team kind's component, a bare `team` is the team it is on** (`11b4700`): the
  owner's Sides decision keeps P0871 strict, so base's `Sides` puts a player on a side
  through that side's own `Side.enlist`. A team made from a script is above (Teams,
  `eacfb5a`, the engine's E14). <!-- proof: test crates/patina-db/tests/client_team.rs::a_team_kinds_component_names_its_own_team; test crates/patina-db/tests/client_team.rs::only_a_team_kind_s_code_changes_a_team_s_members; error P0871; test e2e/manifold/tests/base_sides.rs::a_game_puts_a_player_on_a_base_side -->
- **A code pack's screens are keyed in its namespace** (`@base:questbook`), its
  `mod.toml`'s namespace, else its id, as the engine keys them (E17, `ecfbfc8`). The
  alternative: keyed by the mod's id. <!-- proof: test e2e/manifold/tests/base_questbook.rs::the_questbook_screen_opens_and_its_claim_gives_the_reward -->
- **A struct, an enum case or a `T?` holding assets and players crosses between mods** as
  an event carries them (`until: .released(@game:grapple)`). `Leap` and `Launch` arc on the
  body's gravity, which a step reads (the engine's E1); their shapes are final [the owner's
  decision, 2026-12-04]. <!-- proof: test crates/patina-db/tests/x4_calls.rs::a_dependencys_extend_function_runs_as_its_mod; test crates/patina-db/tests/motion_step.rs::a_step_reads_the_bodys_gravity; test e2e/manifold/tests/base_motions.rs::a_game_leaps_a_player_through_base_players_shortcut; test e2e/manifold/tests/base_motions.rs::a_game_launches_a_player_through_base_players_shortcut; test crates/patina-db/tests/proofs_d_crossmod.rs::a_struct_holding_a_player_crosses_between_mods -->
- **Base `86bd28b`** (base-lib-4, on bulk-17): `Zone` (base-logic), `Sides` (base-teams),
  `Pull`, `Tether`, `Dash`, `Leap` and `Launch` (base-player), `Happenings` and the
  questbook running a game's chapter (base-quests), `base:flee` (base-creatures). <!-- proof: test e2e/manifold/tests/base_zone.rs::a_game_asks_base_zone_through_a_setting; test e2e/manifold/tests/base_sides.rs::a_game_puts_a_player_on_a_base_side; test e2e/manifold/tests/base_motions.rs::a_game_dashes_a_player_through_base_players_shortcut; test e2e/manifold/tests/base_happenings.rs::a_game_hears_and_reports_to_base_happenings; test e2e/manifold/tests/base_questbook.rs::a_games_chapter_runs_in_base_questbook; test e2e/manifold/tests/base_packs.rs::every_base_pack_boots_and_carries_what_the_examples_name; test e2e/manifold/tests/proofs_d_motions.rs::a_game_pulls_a_player_through_base_players_shortcut; test e2e/manifold/tests/proofs_d_motions.rs::a_game_tethers_a_player_through_base_players_shortcut -->

How rung-18's ladder-on-base follow-ups settled the ladder on base [built 2026-11-22 on the
slice `30485c3c28`, merged in batch R; the orchestrator's calls where marked, the others
decided under the owner's delegation, with their alternatives; the owner flags any to
change]:
- **`Health.hurt` skips damage of 0 or less**: it returns at once, with no damage op and no
  event (base-vitals, base `f2a5bd5`) [the orchestrator's call]. The alternative: a zero
  hurt raises its event and pays its damage op. <!-- proof: test e2e/manifold/tests/base_vitals.rs::a_hurt_of_nothing_deals_nothing -->
- **A call into a dependency leaves the caller's frames alone when nothing can come back**:
  a dependency's code reaches back into a mod's components within a call only through a
  trait one of them offers (X3), so in a mod none of whose components offers a trait the
  guard around a dependency's function doesn't write and read back the frames (`772c7ff`).
  The alternative: every call into a dependency writes its frames. <!-- proof: test crates/patina-db/tests/proofs_d_crossmod.rs::the_guard_leaves_the_frames_alone_in_a_mod_that_offers_no_trait -->
- **A `pub var`'s getter skips the entity's lasting id and the needs check**, unless the
  var holds a value kept by that id (an amount, a unique value), judged by the var's own
  type (`772c7ff`, `840d25f`, `94cbc9b`). The alternative: every getter asks the id. <!-- proof: test crates/patina-db/tests/proofs_d_crossmod.rs::a_pub_vars_getter_asks_the_lasting_id_only_for_a_value_kept_by_it -->
- **The browser gates run the grapple base-free** (its Cooldown and pull the compiler's own
  fixtures, as its native live-edit test is) until the engine hosts a game whose players
  are the installed mods' (engine ask L3: the browser host bakes canary-station, which
  base-player can't sit beside). Their subject, a mod's predicted and client code in the
  browser, stays whole. The alternative: marking them waiting, which a release gate can't
  be. publish_costs builds the grapple with what it builds on. <!-- proof: test e2e/manifold/tests/browser_grapple.rs::the_grapple_and_its_rope_run_in_the_browser -->
- **The cross-mod fuel rows are re-pinned with their cause** [the orchestrator's call]:
  what remains is the call through the host, about 240 fuel at the caller for a `pub var`
  read, 283 for the nova's Cooldown calls, about 930 for `hurt(amount, by:)`; cutting it is
  filed (`specs/cross-mod-call-overhead.md`). The 1,000-magpie row runs under
  base-creatures' coordination config (claims time out, contested ones back off) and does
  more in the window (885 of 1,000 nuggets hidden, not 759), each hook call costing what it
  did. The alternative: holding the gates until the overhead is cut. <!-- proof: test e2e/manifold/tests/beltworks_load.rs::the_nova_freezing_conveyors; test e2e/manifold/tests/tower_load.rs::what_each_step_of_a_firing_costs; test e2e/manifold/tests/magpie_load.rs::stealing -->

## Editor code

- Editor code has its own declarations: `brush Name { … }` and `gizmo for Component { … }`.
  They ship in the mod's one component, which every player downloads, and run only in the
  studio and the in-game editor (Enki), never in a player's game. They replace Enki's Lua
  brush and mask scripts [E1; restated as "never runs in a player's game", decided by the
  owner, 2026-11-18; a component loaded only where the editor runs is the engine's ask
  E7]. (Not built: a component loaded only where the editor runs, engine ask E7.) <!-- proof: test crates/patina-syntax/tests/brushes_syntax.rs::a_brush_is_an_item_with_a_components_members; test crates/patina-syntax/tests/brushes_syntax.rs::a_gizmo_names_its_component_and_has_a_components_members; test crates/patina-db/tests/gizmos_build.rs::a_gizmo_leaves_the_games_code_as_it_was; test e2e/manifold/tests/brushes.rs::strata_through_enki_commits_once_and_undoes_once; ladder examples/scripts/10-scatter-brush/scatter_trees.pta; not-built a component loaded only where the editor runs (engine ask E7) -->
- `on stroke(area: BrushArea)` gets everything a stroke covered, with helpers (`scatter`
  for evenly spread points at least `spacing` apart, `cells`, `contains`). The ground is
  `world.surface_at(spot)`, which answers in the stroke's columns and gives none outside
  them. A stroke's code runs while hovering for the preview and once more on release;
  `random` is seeded by the stroke, so the preview is the result [E2; the ground as
  `world.surface_at`, decided under the owner's delegation, 2026-11-18]. <!-- proof: test crates/patina-db/tests/brushes_stroke.rs::scatter_trees_places_trees_on_flat_dry_ground_spaced_apart; test crates/patina-db/tests/brushes_stroke.rs::scatter_trees_skips_water_and_steep_ground; test crates/patina-db/tests/brushes_build.rs::a_draw_is_the_strokes_seed_and_the_place; test e2e/manifold/tests/brushes.rs::the_preview_is_the_result_at_the_strokes_seed; test e2e/manifold/tests/brushes.rs::scatter_trees_previews_what_it_commits_and_skips_water_and_slopes; ladder examples/scripts/10-scatter-brush/scatter_trees.pta; test crates/patina-db/tests/proofs_d_editor.rs::the_ground_outside_a_strokes_columns_is_none -->
- A brush with `fn cell(at: BlockPos, now: Block) -> Block?` answers one position (`none`
  leaves it). It computes only, reads the world before the stroke and has a per-position
  seed, so the studio runs it in parallel across worker lanes. `fn mask(at:, now:) -> bool`
  is the same for masks [E3]. (Not built: a mask of its own for Enki's masks: P0953 refuses one.) <!-- proof: test crates/patina-db/tests/brushes_check.rs::s2_cell_only_works_things_out; ladder examples/scripts/10-scatter-brush/mistakes/s2.pta; ladder examples/scripts/10-scatter-brush/strata.pta; test crates/patina-db/tests/brushes_build.rs::strata_paints_bands_and_leaves_air; test e2e/manifold/tests/brushes.rs::strata_on_one_two_and_four_lanes_writes_what_the_tick_writes; test crates/patina-db/tests/brushes_build.rs::a_brushs_own_mask_narrows_where_it_paints; test crates/patina-db/tests/brushes_check.rs::a_cell_brushs_own_mask_follows_cells_rules; not-built a mask of its own for Enki's masks (P0953 refuses one) -->
- Editor code changes the world through `edit` (the stroke): `set`, `place`, `clear`, and
  `get` for the stroke so far. Reads through `world` see the world before the stroke. A
  stroke commits on release as one write-if-unchanged transaction and one history entry;
  protections and the change log apply [E4]. <!-- proof: test crates/patina-db/tests/brushes_check.rs::s1_a_brush_edits_through_its_stroke; ladder examples/scripts/10-scatter-brush/mistakes/s1.pta; test crates/patina-db/tests/brushes_stroke.rs::a_stroke_reads_the_world_before_it_and_its_own_writes; test e2e/manifold/tests/brushes.rs::strata_through_enki_commits_once_and_undoes_once; test e2e/manifold/tests/proofs_r7_d_editor.rs::a_protection_refuses_a_stroke_and_a_commit_is_in_the_change_log -->
- A `gizmo for Component` shows on every entity with it in the editor. `on draw(selected:)`
  runs each editor frame; `handle.arc/point/arrow/box(…).drag(sets: setting, snap:)` ties a
  handle to a setting, so dragging is typing in the inspector (undoable, saved, live in a
  development session). Handles set settings only, never state; `draw.` adds lines and
  labels [E5]. (Not built: an editor that shows gizmos and drags their handles; gizmos
  wait for the Studio, below.) <!-- proof: test crates/patina-db/tests/gizmos_build.rs::a_selected_hinge_shows_its_arc_and_its_angle; test crates/patina-db/tests/gizmos_build.rs::a_point_and_a_box_are_drawn_at_their_settings_in_the_entitys_frame; test crates/patina-db/tests/gizmos_build.rs::a_dragged_point_or_box_draws_at_its_value; test crates/patina-db/tests/gizmos_build.rs::a_dragged_handle_draws_at_its_value; test crates/patina-db/tests/gizmos_build.rs::an_arrow_is_drawn_from_its_place_along_its_direction_as_long_as_its_setting; test crates/patina-db/tests/gizmos_build.rs::a_gizmo_draws_arcs_and_arrows_in_its_order; test crates/patina-db/tests/brushes_check.rs::s3_a_handle_sets_a_setting_never_state; test crates/patina-db/tests/gizmos_check.rs::an_arrow_sets_a_setting_never_state; ladder examples/scripts/10-scatter-brush/mistakes/s3.pta; ladder examples/scripts/10-scatter-brush/hinge_gizmo.pta; not-built the editor showing gizmos and dragging them (nothing calls the kernel until the Studio) -->
- Settings are options: a brush's settings become its Tool Options rows, as a
  component's become inspector fields. The type picks the control. A range type
  (`0.0..0.2`, `1..8`, `1m..30m`) gives a slider with those ends and keeps the value
  inside; whole-number ranges hold whole numbers only. `step` (as in T4) adds notches:
  `0..100 step 5`, `0.0..1.0 step 0.25`, `0deg..360deg step 15deg`; values snap to them
  and the default must be on one. The comment at the end of a setting's line is its
  tooltip. This replaces Enki's template tokens and applies to every setting [E6]. <!-- proof: test crates/patina-db/tests/setting_ranges.rs::a_range_is_the_inspectors_slider_in_canonical_units; test crates/patina-db/tests/setting_ranges.rs::a_whole_number_range_holds_whole_numbers; test crates/patina-db/tests/setting_ranges.rs::the_default_sits_on_a_step_with_the_nearest_as_fixes; test crates/patina-db/tests/brushes_build.rs::a_ranges_step_and_unit_are_its_options_info_and_hold_what_it_reads; test crates/patina-db/tests/brushes_stroke.rs::scatter_trees_describes_an_area_brush_that_asks_a_trait -->
- Editor code runs only for players with the editor permission. The preview runs on the
  player's machine against what it has loaded; the stroke runs on the server, sliced
  across ticks within per-stroke fuel and cell budgets. Over budget or an error refuses
  the stroke with the line and reason, writing nothing. The studio shows each brush's
  cost per stroke, from the engine's cost ledger, not per cell [E7] (the studio is not built). <!-- proof: test e2e/manifold/tests/brushes.rs::a_fault_refuses_the_stroke_with_its_line; test e2e/manifold/tests/brushes.rs::an_over_grant_refuses_the_stroke_and_the_next_still_runs; test e2e/manifold/tests/brushes.rs::a_stroke_runs_on_the_servers_lanes_as_in_the_tick; test crates/patina-db/tests/brushes_stroke.rs::a_stroke_that_fails_says_its_line; test e2e/manifold/tests/proofs_r7_d_editor.rs::editor_code_runs_only_for_a_player_with_the_editor_permission; not-built the studio's cost per stroke -->

How rung 16 built these [decided under the owner's delegation, 2026-11-18 and 2026-11-19,
except where marked]:
- **The extender.** A mod's brushes are one extender of Enki's `enki:brush` point, written
  against Enki's published wire format (brush API 1.1). The compiler links nothing of
  Enki; golden bytes copied from Enki's tests pin the format. The driver keeps the mod's
  `[[extends]]` entry in a block of `mod.toml` it writes; a point the author's own
  `[[extends]]` names is theirs. A stroke needs `enki.use`: a Patina brush is installed
  content, as Enki's brush mods are [the permission decided by the owner, 2026-11-18]. <!-- proof: test crates/patina/tests/brushes_driver.rs::a_build_of_a_mod_with_brushes_writes_its_extends; test e2e/manifold/tests/brushes.rs::the_driver_writes_the_mods_extends; test crates/patina-db/tests/brushes_stroke.rs::placements_are_laid_out_as_enki_reads_them; test e2e/manifold/tests/proofs_r7_d_editor.rs::a_stroke_needs_enki_use -->
- **Blocks.** In brush code a `Block` is the host's value: `now` keeps its state, `==`
  compares types (B6), and writing a named block writes its default state, as
  `set_block` does. Enki's request carries the values of the blocks a brush names (K10),
  and a stroke naming a block that isn't registered is refused. What a block means in game
  code is unchanged. The engine's own block keys (`@manifold:air`, `@manifold:unknown`)
  are known from its content list, with no `assets.txt` line. A dependency's blocks and
  block traits are names a mod may use, as any asset its data declares. <!-- proof: test crates/patina-db/tests/brushes_build.rs::two_states_of_one_block_are_the_same_block; test crates/patina-db/tests/brushes_build.rs::strata_describes_its_options_and_the_blocks_it_names; test crates/patina-manifold/tests/src/assets_test.rs::the_engine_s_blocks_are_read_from_its_content_list; test crates/patina/tests/brushes_driver.rs::a_dependencys_blocks_and_traits_are_named_with_no_assets_txt; test e2e/manifold/tests/proofs_r7_d_editor.rs::a_stroke_naming_an_unregistered_block_is_refused -->
- **Blueprints.** `Blueprint` is a saved block structure (Enki's MBLU), shipped as a mod
  asset. A blueprint another mod ships is named in `assets.txt`
  (`blueprint game:oak_small`); the compiler doesn't read a provider's `enki:blueprints`
  list. <!-- proof: test crates/patina-db/tests/brushes_stroke.rs::placements_are_laid_out_as_enki_reads_them; test crates/patina-db/tests/brushes_stroke.rs::scatter_trees_describes_an_area_brush_that_asks_a_trait; ladder examples/scripts/10-scatter-brush/scatter_trees.pta -->
- **Options.** An angle option is in degrees in Tool Options (`°`) and in radians in the
  code, as `30deg` is; a distance shows `m` and a time `s`. An option a stroke sets is
  read inside its range, on the nearest step inside it, since Enki keeps a typed value
  as typed. An angle in text shows whole degrees with `°` (`90°`). <!-- proof: test crates/patina-db/tests/brushes_build.rs::a_ranges_step_and_unit_are_its_options_info_and_hold_what_it_reads; test crates/patina-db/tests/gizmos_build.rs::a_selected_hinge_shows_its_arc_and_its_angle -->
- **Cost.** The extender's fuel hint is a call's measured base plus a tenth, and per row
  the share of the most a call is granted: (8,000,000 − base) / 4,096. A brush whose
  measured cost per target passes the share is a defect in its code, never a reason to
  raise the hint. The lane gate is a full batch's time on a lane, at 1 and 2 lanes and at
  one fewer lane than the gate's CPUs (3 on the four pinned), so the test's own thread
  keeps a CPU and the gate measures lanes, not oversubscription; more lanes are timed
  but not gated. A brush mod's heap stays one page until the engine's reset of a metered instance is
  cheaper than making a new one. <!-- proof: test crates/patina/tests/brushes_driver.rs::the_block_is_written_once_and_kept_as_the_code_says; test e2e/manifold/tests/brushes.rs::the_driver_writes_the_mods_extends; test e2e/manifold/tests/brushes_load.rs::cell_throughput_across_lanes; test crates/patina-db/tests/brushes_bytes.rs::a_brush_mods_heap_is_one_page -->
- **Brush code.** `random(from: list)` gives `T` and fails the run on an empty list; a
  failed stroke is refused with its line. List indexing was built in brush code first, and
  is built everywhere since. `fn mask` is built in a cell brush; Enki's own masks are not
  built in Patina yet and stay Lua for now (a brush of only a mask is refused, P0953, at
  its mask). <!-- proof: test crates/patina-db/tests/brushes_check.rs::a_brush_of_only_a_mask_is_refused_at_its_mask; ladder conformance/E3; error P0953; test crates/patina-db/tests/brushes_stroke.rs::a_stroke_that_fails_says_its_line; test crates/patina-db/tests/brushes_check.rs::a_brushs_lists_are_read_by_index_and_drawn_from; test crates/patina-db/tests/brushes_build.rs::a_brushs_own_mask_narrows_where_it_paints; test e2e/manifold/tests/crossmod.rs::a_trait_call_and_its_event_carry_lists_maps_and_things; not-built a mask of its own for Enki's masks, which stay Lua -->
- **Gizmos were left out** (P0956) until rung 18, below. `hinge_gizmo.pta` stays as
  written, its five labelled arguments on one line: R1 keeps the author's form within the
  width (the owner, 2026-11-21), so the formatter's corpus test lists no example. <!-- proof: test crates/patina-db/tests/gizmos_check.rs::the_ladders_gizmo_builds; ladder examples/scripts/10-scatter-brush/hinge_gizmo.pta; test crates/patina-syntax/tests/format_rules.rs::a_gizmos_handle_and_directions_format -->

How rung 18 built these [decided under the owner's delegation, 2026-11-19, except where
marked]:
- **Gizmos wait for the Studio.** A `gizmo for` compiles to a kernel the editor calls on
  the editing player's machine: it is given the component's settings, the poses of the
  parts it reads and whether the entity is selected, and answers labels and arcs, each
  arc with the setting it ties. The compiler stops at the host boundary: nothing calls the
  kernel, and no `[[extends]]` is written for it, since gizmos wait for the Manifold
  Studio, which will host them [decided by the owner, 2026-11-19]. The game never runs a
  gizmo: it takes no place in the game's frame table, and a mod's game code is the same
  with a gizmo or without. <!-- proof: test crates/patina-db/tests/gizmos_build.rs::a_selected_hinge_shows_its_arc_and_its_angle; test crates/patina-db/tests/gizmos_build.rs::the_hinges_gizmo_describes_the_setting_its_handle_ties; test crates/patina-db/tests/gizmos_build.rs::a_gizmo_leaves_the_games_code_as_it_was; test crates/patina/tests/proofs_d_gizmo_driver.rs::a_gizmo_writes_no_extends -->
- **What a gizmo may do.** It reads its component's settings and not its vars, which are
  the running game's state and not on the editor's machine (P0959), nor a setting that
  names an asset, whose key its sandbox can't look up (P0969). It calls only what its
  sandbox has (P0958). A handle is tied where it is drawn,
  `handle.arc(…).drag(sets: …)` (P0968). `handle.arc`, `handle.arrow`, `handle.point`
  and `handle.box` are built (r6/editor and r7/answers, below). <!-- proof: test crates/patina-db/tests/gizmos_check.rs::an_arrow_is_tied_where_it_is_drawn; test crates/patina-db/tests/gizmos_check.rs::a_gizmo_reads_no_var; error P0959; test crates/patina-db/tests/gizmos_check.rs::a_gizmo_reads_no_asset_setting; error P0969; test crates/patina-db/tests/gizmos_check.rs::a_gizmo_calls_only_what_the_sandbox_has; error P0958; test crates/patina-db/tests/gizmos_check.rs::a_handle_is_tied_where_it_is_drawn; error P0968; test crates/patina-db/tests/brushes_check.rs::a_gizmo_reads_its_components_settings_and_entity_and_draws -->
- **Directions** (`.up` and the others) are built everywhere, as places a metre that way
  from the origin. <!-- proof: test crates/patina-db/tests/reach_body.rs::feet_become_the_eye_in_one_move; test crates/patina-syntax/tests/format_rules.rs::a_gizmos_handle_and_directions_format -->
- **`snap: 0`** snaps to the setting's step, or not at all when it has none (the kernel
  ties the handle with a snap of 0 and describes the setting's step, an arrow's as an
  arc's; the editor that snaps is not built). <!-- proof: test crates/patina-db/tests/proofs_d_editor.rs::snap_0_leaves_the_step_to_the_setting; test crates/patina-db/tests/gizmos_build.rs::an_arrow_ties_a_distance_and_says_its_range_and_step; not-built the editor snapping a drag to the setting's step -->
- **An arc's angles are in the entity's frame**: 0 is the entity's facing about the
  arc's axis, so an arc follows a thing placed turned [decided by the owner, 2026-11-20,
  accepting the provisional call]. The kernel answers the angles as the code wrote them,
  wherever the entity stands; the request carries no facing, so the editor turns the arc
  by it. That editor is not built. <!-- proof: test crates/patina-db/tests/gizmos_build.rs::an_arcs_angles_are_the_entitys_wherever_it_stands; not-built an editor turning a kernel's arc by the entity's facing (no editor draws a kernel's arcs) -->
- **A gizmo draws each editor tick**, not each frame: the editor drags a handle at frame
  rate, a label follows the drag a tick late, and the game sees a drag's value on
  release, where [E5] says each frame [decided by the owner, 2026-11-20, accepting the
  provisional call]. Each call of the kernel is one drawing of its rows from the rows
  alone, a dragged handle at the value the row gives, and nothing is kept for the next
  call, so the editor may call it each tick. Not built: no host calls the kernel yet,
  each tick or otherwise, nor sets a drag's value on release. <!-- proof: test crates/patina-db/tests/gizmos_build.rs::each_call_draws_its_rows_alone_so_the_editor_calls_it_each_tick; not-built an editor calling the kernel each editor tick and setting a drag on release (no host calls the kernel yet) -->

How r6/editor built the arrow [2026-12-05; the arrow's form as built is decided by the
owner, 2026-12-05 (A3)]:
- **`handle.arrow(from: place, along: direction, length: distance)`** draws an arrow from
  a place along a direction, `length` long; `.drag(sets: setting, snap:)` ties it to a
  distance setting of the component, which dragging its tip along the direction sets, as
  the studio editing design (2026-11-08, proposed) maps an arrow: a distance along an
  axis. An arc ties an angle and an arrow a distance; another kind is a type error at
  `sets:`. <!-- proof: test crates/patina-db/tests/gizmos_build.rs::an_arrow_ties_a_distance_and_says_its_range_and_step; test crates/patina-db/tests/gizmos_check.rs::an_arrow_builds_tied_to_a_distance_setting; test crates/patina-db/tests/gizmos_check.rs::an_arrow_sets_a_distance_not_an_angle -->
- **An arrow's direction is as written**, in the world, as `.up` and `.north` are
  everywhere and a part's `position` is; only an arc's angles are the entity's. <!-- proof: test crates/patina-db/tests/gizmos_build.rs::a_gizmo_draws_arcs_and_arrows_in_its_order -->
- **The kernel's wire is 1.1**: a handle in a reply is its case (`0` an arc, `1` an
  arrow) then its numbers (an arrow's: where it starts, its direction, its length), then
  its tie; a reply that draws no arrow reads as 1.0's. <!-- proof: test crates/patina-db/tests/gizmos_build.rs::an_arrow_is_drawn_from_its_place_along_its_direction_as_long_as_its_setting; test crates/patina-db/tests/gizmos_build.rs::the_hinges_gizmo_describes_the_setting_its_handle_ties -->
How r7/answers built the point and the box [the owner's decisions, 2026-12-05 (A2),
except where marked]:
- **A place setting** is written `let spawn_at = Vec3(x: 0m, y: 1m, z: 2m)`, each axis
  labelled and a distance, all three given (P0433; P0430, P0431, P0432 as a struct's
  fields), in the entity's frame. The engine keeps it as a record of three distances in
  metres, its default the written-out place; code reads it as written, an offset from
  the entity. (`Vec3(…)` is a place setting's default only: no expression builds a
  `Vec3` from its axes, which no decision asks for.) Server code finds where one is in
  the world with `entity.world_place(of: spawn_at)`: turned about the up axis by the
  entity's yaw as the engine keeps it (a positive yaw turns left, as the camera's does)
  and moved to its feet, with the language's own sine and cosine [r8/lang, building A2;
  named as the prelude names an entity's place, `position`, and its `socket`].
  <!-- proof: test crates/patina-db/tests/place_settings.rs::a_place_setting_is_declared_as_three_distances_with_its_written_default; test crates/patina-db/tests/place_settings.rs::a_place_setting_the_entity_lacks_reads_its_declared_default; test crates/patina-db/tests/place_settings.rs::a_place_setting_reads_what_the_entity_holds; test crates/patina-db/tests/place_settings.rs::a_place_settings_default_writes_each_axis_as_a_distance; error P0433; test crates/patina-db/tests/place_settings.rs::a_place_setting_is_found_in_the_world_turned_by_the_entitys_facing; test crates/patina-db/tests/place_settings.rs::finding_a_place_setting_in_the_world_is_server_codes; test e2e/manifold/tests/r8_lang.rs::a_place_setting_is_found_in_the_world_by_the_entitys_facing -->
- **`handle.point(at:)` and `handle.box(at:, size:)`** each `.drag(sets: place, snap:)`:
  a point sets a place, a box its size, centred on its place; another kind is a type
  error at `sets:`. A snap is a distance, for each axis. <!-- proof: test crates/patina-db/tests/gizmos_build.rs::a_point_and_a_box_are_drawn_at_their_settings_in_the_entitys_frame; test crates/patina-db/tests/gizmos_check.rs::a_point_or_a_box_sets_a_place_not_an_angle -->
- **A point's place and a box's centre and size are in the entity's frame**, as the
  place setting is, and unlike an arrow's: the kernel answers them as the code wrote
  them, and the editor places them by the entity's position and facing, which the
  request doesn't carry [decided under the owner's delegation, 2026-12-05, following
  A2's entity frame; the alternative: the kernel given the entity's place and facing
  and answering in the world]. (Not built yet: an editor placing a point or a box by the
  entity's position and facing.) <!-- proof: test crates/patina-db/tests/gizmos_build.rs::a_point_and_a_box_are_drawn_at_their_settings_in_the_entitys_frame; not-built an editor placing a kernel's point or box by the entity's position and facing -->
- **The kernel's wire is 1.2**: a handle's case `2` (a point: its place) and `3` (a box:
  its centre, then its size), three `f64`s each; a place setting's kind is `3` in
  `describe`, and a dragged place is three `f64`s in the request. A gizmo that ties no
  place reads as 1.1's apart from the version. <!-- proof: test crates/patina-db/tests/gizmos_build.rs::a_place_setting_a_handle_ties_is_described_as_a_place; test crates/patina-db/tests/gizmos_build.rs::a_dragged_point_or_box_draws_at_its_value -->

## Quests

- Quests are data and kinds are code. One `.quest.ron` per chapter holds quests (id,
  title, description, icon, map position), tasks with their numbers, rewards,
  dependencies, flags and chapter order; titles and descriptions are translatable
  `text`. Code defines what each kind of task and reward means, once, and the base
  library's questbook can be used, extended or replaced. The studio's quest map edits the
  file. A generic `Check(Script(…))` task names a compute-only world-component function
  for one-off conditions [Q1]. Code calls a `Script` as a host call taking a player and
  giving a `bool` (`condition(player)`, `check.condition(player)`): the function data
  names, on the world's carrier, so data names only a function given a `Player` that
  gives a `bool` [the owner's decision, 2026-12-04]. <!-- proof: test crates/patina-db/tests/quests_data.rs::the_harvest_chapter_checks_and_its_kind_is_declared; test e2e/manifold/tests/questbook.rs::a_player_collects_kills_and_claims; test e2e/manifold/tests/base_questbook.rs::a_games_own_task_and_reward_run_in_base_questbook_and_are_claimed_once; test e2e/manifold/tests/data_text_keys.rs::a_games_chapter_title_reads_in_a_second_language; ladder examples/scripts/11-questbook; test crates/patina-db/tests/quests_options.rs::a_check_names_a_world_components_function; test crates/patina-db/tests/quests_options.rs::a_checks_function_is_checked_both_ways; error P0624; ladder conformance/Q1; test crates/patina-db/tests/quests_options.rs::a_script_is_called_with_a_player_for_a_bool; test crates/patina-db/tests/quests_options.rs::a_script_called_wrongly_is_an_error_at_the_call; test crates/patina-db/tests/quests_options.rs::a_scripts_function_is_given_a_player_and_gives_a_bool; test crates/patina-db/tests/quests_options.rs::the_e2e_rules_mod_builds; test e2e/manifold/tests/script_calls.rs::a_rules_script_is_called_with_a_player -->
- **A dependent's data may name its own `Script` in a dependency's struct**, and the
  dependency's code calls it as its own (`condition(player)`); P0627 is retired, its
  number kept unused. The engine reads a `Script` field as its own data type, keyed by
  the mod whose data wrote it when that isn't the kind's mod (`game::world.Farm.ripe`),
  and offers a call on the existing table of calls between mods: `calls.call-script`
  takes the key and a shape and routes to the function offered under the key's script
  id (`<key>#script`) for that shape, as a free call any mod reaches, as a data
  struct's offer is, and refuses one that declares a write. The dependent offers each
  `Script` its data names in a dependency's struct, checked as its own (P0624), under
  that id, for one shape (the calling run's entity, then a `Player`; a `bool` back),
  declaring the reads of its component and no write, and its platform domains to read
  only (it may look at the world, never change it); the dependency declares the
  shape with its calls, so the host stages those reads. The call runs inside the
  caller's run on the authoritative tick, as any call between mods does, so it is as
  deterministic; the function runs as the calling run's entity's, so `world` is the
  world the caller is in and the function is called on its carrier. A name no mod
  offers as a script, a refused call and an engine without `features.script_calls`
  give `false`, as a name none of the mod's functions is; a dependent built against
  such an engine is an error at build. The three calls stay as built: a missing or
  refused call gives `false`, not a failed run; the function reads the caller's world;
  and a call of a `Script` counts as server-only in predicted code, as a call between
  mods does [the owner's decision, 2026-12-05]. <!-- proof: test crates/patina-db/tests/quests_dependents.rs::a_script_call_is_the_servers_in_predicted_code; test crates/patina-db/tests/quests_dependents.rs::a_dependents_script_in_a_dependencys_struct_is_offered_for_the_engines_call; test crates/patina-db/tests/quests_options.rs::a_name_none_of_the_mods_functions_is_goes_to_the_engine; test crates/patina-db/tests/quests_options.rs::a_check_names_a_world_components_function; test crates/patina-db/tests/quests_dependents.rs::the_e2e_script_dependents_mods_build; test e2e/manifold/tests/script_dependents.rs::a_dependencys_rule_calls_its_dependents_script -->
- `pub data Chapter in "quests/"` declares a kind of data file (every file there is a
  `Chapter`); code reads them with `data.all(Chapter)`. Data files build pub structs by
  name (`Collect(item: "base:wheat_seeds", count: 16)`); a trait-typed field takes any pub
  struct offering it from the mod and its dependencies. Struct fields may have defaults.
  The compiler checks data files like code (errors at line and column, autocomplete and
  hover). Pub struct fields are part of the published interface. Brain files name
  functions with `Script(…)`; data files build values with `TypeName(…)` [Q2]. <!-- proof: test crates/patina-syntax/tests/quests_syntax.rs::a_data_kind_is_declared; test crates/patina-db/tests/quests_data.rs::data_all_names_a_kind; test crates/patina-db/tests/quests_data.rs::a_run_reads_every_entry_of_a_kind; test crates/patina-db/tests/quests_data.rs::each_mistake_in_a_record_at_its_place; test crates/patina-db/tests/quests_dependents.rs::a_dependents_chapter_checks_against_the_packs_structs; test crates/patina-db/tests/quests_dependents.rs::a_struct_neither_mod_offers_is_still_an_error; test crates/patina-db/tests/quests_dependents.rs::the_packs_surface_carries_its_kind_and_what_its_structs_offer; test crates/patina/tests/lsp_editing.rs::data_and_screen_files_hover_and_go_to_their_declarations; error P0614; error P0611 -->
- The base library raises `realm.happened(player:, what: Happened)` (a realm stream since O8) from the engine's own
  events (pickups, kills, zones, crafting, block edits), merged per player per tick. The
  questbook listens once and asks only the holder's open quests' tasks; `counts` is a
  struct function, so compute-only. `on_open(player)` (default 0) credits what a player
  already has. `Happened` is a fixed enum whose `.reported(key, amount)` case, raised with
  `realm.report(player, key, amount:)`, lets mods count their own progress [Q3]. <!-- proof: test e2e/manifold/tests/quests_events.rs::a_ticks_pickups_are_heard_as_one; test e2e/manifold/tests/quests_events.rs::a_body_hears_its_pickups_and_kills_and_a_realm_who_came_in; test crates/patina-db/tests/questbook_run.rs::a_body_hears_what_it_crafted; test crates/patina-db/tests/questbook_run.rs::a_body_hears_the_blocks_it_placed_and_broke_by_their_type; test crates/patina-db/tests/questbook_run.rs::a_body_hears_the_zones_it_entered_and_left_by_their_kind; test crates/patina-db/tests/questbook_run.rs::a_player_arriving_with_seeds_is_credited_and_the_sixth_completes; test crates/patina-db/tests/quests_sema.rs::u1_a_task_kind_that_keeps_its_own_count; test e2e/manifold/tests/questbook.rs::a_report_from_another_mod_counts; test e2e/manifold/tests/base_happenings.rs::a_game_hears_and_reports_to_base_happenings -->
- Progress is a `QuestProgress` component on its holder: the player, or their team of the
  kind a setting names (`shared_by: TeamKind? = Party`). On a team's component,
  `sync(owner)` means its members. A new party starts with the founder's progress copied;
  joining shows the party's; leaving returns to your own, kept untouched; nothing is
  merged. Changing the setting mid-world loses nothing [Q4]. <!-- proof: test crates/patina-db/tests/questbook_run.rs::a_partys_progress_is_the_teams_and_every_member_may_claim; test crates/patina-db/tests/questbook_run.rs::a_partys_founder_brings_their_progress_and_who_joins_later_does_not; test e2e/manifold/tests/questbook.rs::a_partys_progress_is_its_own; test e2e/manifold/tests/quests_stage0.rs::a_team_component_reaches_its_members; test crates/patina-db/tests/quests_sema.rs::a_setting_that_may_be_none_and_a_players_party; test e2e/manifold/tests/questbook.rs::a_partys_progress_is_its_own; test crates/patina-db/tests/questbook_run.rs::changing_shared_by_mid_world_loses_nothing -->
- Completion belongs to the holder; each player claims their own rewards from the
  questbook screen (a `request`), giving and marking in one all-or-nothing run. Eligible
  players are the members when the quest completed, offline ones included, so joining a
  finished party can't farm rewards. Reward kinds are structs offering `QuestReward`:
  items mint with the quest as the reason and arrive by `player.receive`; coins use the
  experience's currency; `Choice`, `Loot` and team rewards (given once to the holder) are
  kinds too. `auto_claim: true` gives small rewards at once to eligible members online [Q5]. <!-- proof: test crates/patina-db/tests/questbook_run.rs::a_player_claims_a_done_quest_once; test e2e/manifold/tests/questbook.rs::a_failed_reward_undoes_the_whole_claim; test e2e/manifold/tests/questbook.rs::a_claim_the_bag_cant_hold_lands_on_the_ground; test crates/patina-db/tests/questbook_run.rs::a_coins_reward_is_minted_into_the_players_purse; test e2e/manifold/tests/questbook.rs::a_partys_progress_is_its_own; test e2e/manifold/tests/base_questbook.rs::the_questbook_screen_opens_and_its_claim_gives_the_reward; test e2e/manifold/tests/questbook.rs::a_partys_progress_is_its_own; test crates/patina-db/tests/quests_options.rs::every_option_of_a_quest_checks_and_builds; test crates/patina-db/tests/questbook_run.rs::base_choice_loot_and_team_rewards_are_given_at_a_claim; test crates/patina-db/tests/questbook_run.rs::base_a_team_reward_is_given_once_to_the_partys_team; test e2e/manifold/tests/base_questbook.rs::a_choice_a_loot_roll_and_a_team_reward_are_given_at_a_claim; test crates/patina-db/tests/questbook_run.rs::base_auto_claim_gives_at_once_to_the_eligible_online; test e2e/manifold/tests/base_questbook.rs::an_auto_claim_quest_gives_its_rewards_when_it_completes -->
- Dependencies are data: `requires` (all) and `requires_any` (one), across chapters, and
  chapters can wait on quests. `visible` is `Always`, `WhenOpen` or `WhenDone`;
  `optional` quests don't count toward a chapter; `repeat: Every("1d")` resets on real
  time. Special conditions are `Check(…)` tasks. Chapters are checked at load (circles,
  missing quests, quests that can never open, duplicate ids). The quest map draws and
  edits them; open quests are updated when a quest completes [Q6]. At run time each book
  lists what the questbook screen shows of the quests not done (`shown`: open ones but
  secrets, and `Always` ones still waiting, each optional one marked) and each chapter's
  count without its optional and retired quests (`chapter_counts`, and
  `QuestProgress.chapter_done`). A secret (`WhenDone`) quest's id doesn't reach the
  player's machine until it is revealed, done: while open, it and its tasks' counts are
  kept in the book's server-only vars, out of the synced `open` and `counts`, and each
  look sorts an open quest by its `visible` now [R8-6; decided (owner, 2026-12-05)].
  `repeat: Every("1d")` resets a quest a period after it was done, on the engine's clock
  (`now()`): the book looks each minute of play, and at its next look after that the
  quest is done no more, who may claim it and who has go with the round, and it opens
  again as any quest opens [built under the owner's delegation, 2026-12-05: the period
  counts from the quest's completion, since no calendar is decided]. The period is a
  `time`, written as code writes one (`"1d"`, `"12h"`): a period that is no time
  (`Every("1dd")`) is an error at the build, at its text (P0611), never a quest that
  silently doesn't repeat [R8-5; decided (owner, 2026-12-05)]; a data file holds a `time`
  so wherever a data struct has one. A round's rewards a player hadn't claimed when the
  quest reset stay theirs to claim: owed, listed on the questbook screen, one claim a
  round, and the holder's rewards (`give_holder`) of a round no claim gave are owed to
  the first claim of one [R8-5; decided (owner, 2026-12-05), reversing the round-8 call
  that dropped them]. A quest done again before a player claimed an earlier round owes
  one claim per completion: their claims take the rounds owed first, oldest first, then
  the round done now, each giving the quest's rewards as its data says then [built
  under the owner's delegation, 2026-12-05: nothing a player earned is lost or
  merged].
  A list of refs marked `any` in a data struct (`any requires_any: [ref Quest] = []`) is
  one-of: the circle check (P0619) accepts a circle with a way out, a record coming first
  once each of its other refs can and one of each `any` list can, and still refuses one
  that has none; `any` on a field that isn't a list of refs is P0631. base-quests marks
  `requires_any` so; marking a field `any` is a compatible release, and unmarking it
  breaking [Q39; decided (owner, 2026-12-05); the `any` spelling is provisional, after
  `sum`]. <!-- proof: test crates/patina-db/tests/questbook_run.rs::base_visible_quests_are_listed_and_optional_ones_not_counted; test e2e/manifold/tests/base_questbook/runtime.rs::the_book_lists_quests_by_visible_and_counts_a_chapter_without_its_optional_ones; test crates/patina-db/tests/questbook_run.rs::base_a_repeating_quest_resets_on_real_time_and_is_claimed_again; test e2e/manifold/tests/base_questbook/runtime.rs::a_repeating_quest_resets_on_the_engines_clock_and_is_claimed_again; test crates/patina-db/tests/quests_data.rs::a_circle_with_a_way_out_through_an_any_field_builds; test crates/patina-db/tests/quests_data.rs::a_circle_whose_any_field_has_no_way_out_is_refused; test crates/patina-db/tests/quests_data.rs::any_marks_only_a_list_of_refs; test crates/patina-db/tests/quests_dependents.rs::a_dependencys_any_field_is_a_way_out_of_a_circle_in_the_dependents_data; test crates/patina-syntax/tests/gaps_parser.rs::a_struct_field_is_marked_any; test crates/patina-sema/tests/src/grade_test.rs::a_field_gaining_any_is_compatible_and_losing_it_breaks; test e2e/manifold/tests/base_questbook/runtime.rs::a_chapter_whose_circle_has_a_way_out_builds_and_opens_through_it; error P0631; test crates/patina-db/tests/quests_data.rs::u2_quests_that_require_each_other; test crates/patina-db/tests/quests_data.rs::a_longer_circle_and_one_across_chapters; test crates/patina-db/tests/quests_data.rs::each_mistake_in_a_record_at_its_place; test crates/patina-db/tests/questbook_run.rs::a_player_collects_completes_and_opens_the_next; test crates/patina/tests/quests_driver.rs::u2_stops_the_build_at_its_circle; ladder examples/scripts/11-questbook/mistakes/u2.ron; error P0617; error P0618; error P0619; test crates/patina-db/tests/quests_options.rs::every_option_of_a_quest_checks_and_builds; test crates/patina-db/tests/quests_options.rs::a_quest_options_mistakes_are_said_at_their_place; test crates/patina-db/tests/quests_options.rs::a_struct_of_one_field_is_written_with_its_value_alone; test crates/patina-db/tests/quests_options.rs::a_check_names_a_world_components_function; ladder conformance/Q6; test crates/patina-db/tests/quests_data.rs::a_quest_that_can_never_open_stops_the_build; test crates/patina-db/tests/quests_options.rs::a_period_that_is_no_time_is_an_error_at_the_build; test crates/patina-db/tests/quests_options.rs::a_times_default_is_written_as_a_file_writes_one; error P0611; test e2e/manifold/tests/base_questbook/runtime.rs::a_period_that_is_no_time_stops_the_games_build; test crates/patina-db/tests/questbook_run.rs::base_a_time_no_build_checked_that_is_no_time_fails_the_read; test crates/patina-db/tests/questbook_run.rs::base_a_rounds_unclaimed_rewards_stay_claimable_after_it_resets; test crates/patina-db/tests/questbook_run.rs::base_a_rounds_holder_rewards_are_given_once_at_its_first_claim_after_a_reset; test e2e/manifold/tests/base_questbook/runtime.rs::a_round_done_again_before_its_claim_owes_one_claim_per_completion; test crates/patina-db/tests/questbook_run.rs::base_a_secrets_id_stays_off_the_players_machine_until_it_is_done; test e2e/manifold/tests/base_questbook/runtime.rs::a_secret_quests_id_reaches_the_players_machine_only_once_it_is_done -->
- **A `time` in data** (R9-3): a data pack whose build didn't check it (written by hand,
  or by a tool) and holds text that is no time where a `time` goes fails each read of
  that kind with a message naming the text, never a zero or a skipped record;
  `Every("0s")` builds and never resets the quest, which stays done; a `time` handed to
  another mod (in a call, an event or data a dependent reads) goes as whole milliseconds,
  rounded to the nearest, and is read back as it went [R9-3; decided (owner,
  2026-12-05)]. <!-- proof: test crates/patina-db/tests/questbook_run.rs::base_a_time_no_build_checked_that_is_no_time_fails_the_read; test crates/patina-db/tests/data_time_wire.rs::text_that_is_no_time_fails_each_read; test crates/patina-db/tests/questbook_run.rs::base_a_repeating_quest_resets_on_real_time_and_is_claimed_again; test crates/patina-db/tests/quests_options.rs::a_period_that_is_no_time_is_an_error_at_the_build; test crates/patina-db/tests/data_time_wire.rs::a_time_handed_to_another_mod_keeps_whole_milliseconds -->
- Quests, tasks and rewards have stable ids (made once from the title, kept on retitle),
  and progress is saved by id. Retitling, moving and reordering change nothing; a lowered
  goal completes tasks already past it; a raised goal or an added task keeps completed
  quests complete unless the quest is marked `reopen` for that release (applied once per
  holder); a removed task's progress is dropped; a changed task kind resets that task; a
  removed quest warns about unclaimed rewards (retiring it keeps them, below); Rename id
  records an alias. The studio previews an edit's effect on known progress before
  publishing [Q7]. (Not built: the studio's preview, which is the studio's.) <!-- proof: test crates/patina-db/tests/questbook_run.rs::progress_is_saved_and_read_back_after_a_reload; test crates/patina-db/tests/questbook_run.rs::retitled_moved_and_reordered_quests_keep_their_progress; test crates/patina-db/tests/questbook_run.rs::a_lowered_goal_completes_what_is_past_it; test crates/patina-db/tests/questbook_run.rs::a_raised_goal_or_an_added_task_leaves_a_done_quest_done; test crates/patina-db/tests/questbook_run.rs::a_removed_tasks_count_is_dropped; test crates/patina-db/tests/questbook_run.rs::a_tasks_changed_kind_starts_its_count_again; test crates/patina-db/tests/questbook_run.rs::a_removed_quest_is_dropped_and_its_unclaimed_rewards_warned_about_once; test crates/patina-db/tests/questbook_run.rs::a_renamed_quest_keeps_its_progress_through_was; test e2e/manifold/tests/questbook.rs::a_restart_keeps_the_counts_and_a_lowered_goal_completes; test crates/patina-db/tests/quests_data.rs::a_quest_without_an_id_is_given_one_made_from_its_title; test crates/patina-db/tests/quests_data.rs::a_made_id_is_none_of_its_siblings_and_a_task_is_named_by_its_kind; error P0613; test crates/patina-db/tests/questbook_run.rs::base_reopen_opens_a_done_quest_once_for_its_version; test crates/patina-db/tests/questbook_run.rs::base_reopen_leaves_a_book_new_to_the_version_alone; test e2e/manifold/tests/base_questbook.rs::a_release_reopens_a_quest_once_and_its_claim_stays; not-built the studio's preview of an edit's effect on progress -->
- A quest that may still owe rewards is retired, not removed: `retired: true` in its
  chapter. It never opens again and its open state and counts go, but its completions,
  who may claim it and who has stay, so whoever finished it can still claim. A quest
  that requires a retired one opens only for those who finished it. A quest removed
  outright is warned about once, and its unclaimed rewards are lost [amending Q7;
  decided by the owner, 2026-11-20, accepting the provisional call]. <!-- proof: test crates/patina-db/tests/questbook_run.rs::a_retired_quest_keeps_its_unclaimed_rewards_and_never_opens_again; test crates/patina-db/tests/questbook_run.rs::a_removed_quest_is_dropped_and_its_unclaimed_rewards_warned_about_once -->

How rung 13 built these [decided under the owner's delegation, 2026-11-16 and 2026-11-17,
except where marked]:
- **Data kinds.** `pub data Chapter in "quests/"` writes the mod's `data_kinds.ron`, and the
  engine loads, patches, checks and freezes the entries. The compiler checks every data file
  first, at line and column. A `ref T` field names a record of the same kind by id (the
  chapter's own, or `<chapter>/<id>`). A reference to nothing, a duplicate id, and a circle
  of references are errors at the reference (`a requires b, which requires a.`). In a run,
  ids are full (`<entry key>/<id>`), and an id written in data can't hold `/`. A trait-typed
  field takes the declaring mod's structs offering it and its dependencies' (trait-remainders,
  E19). A call on it is a compiled switch over the mod's own structs; another mod's struct,
  keyed by its namespace, is called in its mod through the host (`calls.call-struct`). A position in data is
  a named struct (`at: (x: 0, y: 0)`): Patina has no tuples, and the engine's data has none.
  Titles are `text` (C11; they were `string` until it was built). <!-- proof: test crates/patina-db/tests/data_text_keys.rs::with_data_words_a_text_field_is_the_engines_message; test crates/patina-db/tests/quests_data.rs::the_harvest_chapter_checks_and_its_kind_is_declared; test crates/patina/tests/quests_driver.rs::a_chapter_builds_and_its_kind_is_declared; test e2e/manifold/tests/quests_data_boot.rs::a_run_reads_the_mods_chapters_through_the_engine; test crates/patina-db/tests/quests_backend.rs::a_run_reads_the_chapters_with_full_ids; test crates/patina-db/tests/quests_backend.rs::a_call_through_another_mods_struct_goes_to_the_host; test crates/patina-db/tests/quests_dependents.rs::the_games_own_kind_takes_the_packs_structs_too; test crates/patina-db/tests/quests_data.rs::u2_quests_that_require_each_other; error P0617; error P0618; error P0619; error P0620 -->
- **A rule's words.** When a trait function computes only and someone changes something in
  one, the error's reason is the first sentence of that function's doc comment, and the rest
  is the help. That is how u1 says "the questbook keeps the progress": the library author
  explains their own rule. <!-- proof: test crates/patina-db/tests/quests_sema.rs::u1_a_task_kind_that_keeps_its_own_count; ladder examples/scripts/11-questbook/mistakes/u1.pta -->
- **The stream.** A `sum` field on an enum case (`picked_up(kind: Item, sum amount: int)`)
  marks a raise the engine merges within a tick, so a tick's pickups of one kind arrive as one
  record with their total. A case without one (`.killed`) is never merged. Kills are heard
  on the killer's side (the engine's `killed`), and a pickup's count is what the picker
  took. <!-- proof: test crates/patina-db/tests/questbook_run.rs::a_case_that_sums_is_raised_summed_and_one_that_doesnt_plainly; test crates/patina-db/tests/questbook_run.rs::a_summed_record_hands_its_total_to_the_summed_value; test crates/patina-db/tests/quests_sema.rs::a_cases_value_may_sum; test crates/patina-db/tests/quests_sema.rs::what_a_sum_may_be; test crates/patina-db/tests/questbook_run.rs::the_entity_system_hands_a_kill_to_the_killers_stream; test crates/patina-db/tests/questbook_run.rs::the_entity_system_hands_a_pickup_to_the_bodys_stream; test e2e/manifold/tests/quests_events.rs::a_ticks_pickups_are_heard_as_one -->
- **Holders.** A team is the engine's team (M6). `Party` is the base library's team
  component, and a component that is a team kind is what `TeamKind` means. A mod adds its
  own component at run time with `x.add(C)`: explicit, doing nothing if it's already there,
  refused for another mod's component (C3), and undone with a failed run. Nothing is ever
  created by reaching it. A new party adopts its founder's `open`, `counts` and `done` when
  the founder joins (the engine's team events). `eligible` and `claimed` stay per player.
  In a party a claim reads the party's book, then the player's own (a quest done before
  they joined). Either book's `claimed` refuses it, and it is always recorded in the
  player's own book, so each player claims a quest once; alone, the player's own book is
  the one check [amending Q5, whose rule let a quest done before joining be claimed only
  after leaving, and twice by a player who finished it alone and in the party;
  decided by the owner, 2026-11-20, accepting the provisional call]. <!-- proof: test crates/patina-db/tests/quests_sema.rs::a_component_is_a_teams_kind_only_where_the_data_declares_it; test crates/patina-db/tests/quests_sema.rs::a_mod_adds_its_own_component_without_settings; test crates/patina-db/tests/quests_sema.rs::only_a_components_own_mod_adds_it; test crates/patina-db/tests/questbook_run.rs::a_partys_founder_brings_their_progress_and_who_joins_later_does_not; test crates/patina-db/tests/questbook_run.rs::a_quest_done_alone_is_claimed_in_a_party_once; test crates/patina-db/tests/questbook_run.rs::a_partys_progress_is_the_teams_and_every_member_may_claim; test e2e/manifold/tests/proofs_e_calls.rs::a_component_added_in_a_run_that_fails_is_undone -->
- **Opening.** A holder's starting quests open and credit what the player holds when the
  player arrives (`player_joined`, or `player_entered_realm` for a realm change), never in
  the middle of a happening. After that a quest counts only happenings after it opened. A
  quest that nothing is short of completes as it opens. <!-- proof: test crates/patina-db/tests/questbook_run.rs::a_player_arriving_with_seeds_is_credited_and_the_sixth_completes; test crates/patina-db/tests/questbook_run.rs::a_player_entering_a_realm_is_heard_on_its_carrier; test crates/patina-db/tests/questbook_run.rs::a_quest_a_completion_opens_that_its_credit_covers_is_done_at_once; test crates/patina-db/tests/questbook_run.rs::a_first_kill_counts_once; test crates/patina-db/tests/questbook_run.rs::a_quest_counts_only_happenings_after_it_opened -->
- **Data edits.** A changed task kind resets that task's count: a trait value written in a
  `string` is its struct's name (refused in `text`). A renamed id is the questbook's own
  rule: `Quest` declares `was: [string]`, and the questbook moves the old ids' keys itself,
  with `string.starts_with` and `string.after(prefix) -> string?`. The compiler gives `was` no
  special meaning. <!-- proof: test crates/patina-db/tests/questbook_run.rs::a_tasks_changed_kind_starts_its_count_again; test crates/patina-db/tests/quests_sema.rs::a_trait_value_in_a_string_is_its_structs_name_and_not_in_text; test crates/patina-db/tests/questbook_run.rs::a_renamed_quest_keeps_its_progress_through_was; test crates/patina-db/tests/quests_sema.rs::a_strings_prefix_functions_take_the_prefix -->
- **Renamed tasks and task kinds** (Q7, versioning-1). A task is renamed by the same rule:
  `TaskEntry` declares `was: [string]?`, and the questbook moves the count from each old
  id, inside a renamed quest too. It is optional for fuel: with an empty list every task
  of an open quest cost a steady happening 46 fuel more (`questbook_load`'s counts call,
  439 to 485), with an optional one 9 (448), the three cells `hear` loads. The chapter
  isn't decoded in those runs; what the other 37 were is not pinned. A task struct renamed in code with its old name in its
  `was` (`struct Gather: QuestTask was Collect`, below) is the same kind: once per data
  revision the questbook keeps a count kept under an old name (`t.kind.names`) and
  writes it under today's, so the count's hot path still compares one name. The
  alternative, comparing `names` at every count, costs a list a call. A `ref` to an
  old id is still an error, since the engine resolves refs by today's ids, but it names
  the record's id now with a fix, when a record lists the old id in a field `was:
  [string]`. That field is read for the message only; a run gives it no meaning
  [decided under the owner's delegation, 2026-11-21]. <!-- proof: test crates/patina-db/tests/questbook_run.rs::a_renamed_task_keeps_its_count_through_was; test crates/patina-db/tests/questbook_run.rs::a_task_struct_renamed_with_was_keeps_every_count; test crates/patina-db/tests/questbook_run.rs::a_task_struct_renamed_without_was_starts_its_counts_again; test crates/patina-db/tests/quests_data.rs::a_ref_to_a_renamed_records_old_id_names_its_id_now; test e2e/manifold/tests/questbook_load.rs::each_run -->
- **Rewards.** `Coins` mints the experience's currency by its owner's grant
  ([decided by the owner, 2026-11-16]: the owning mod names the mods that may mint it in
  `data/declarations/mint_grants.ron`; the minter lists `item.mint-granted`; every granted
  mint has a reason and shows as a `granted` faucet naming its minter). It deposits through
  the purse's own function, a call into another mod (X4). A player without a purse fails the
  claim in the engine's words, which is the experience's setup error, so there is no `fails`
  on the trait. Every player carries a purse because base-quests' patch to the player
  archetype adds `base:coin_purse`, so its `CoinReward` asks `to.CoinPurse` with no check
  (without the patch line it is P0212); a game whose player has no purse fails the claim
  at that line, and nothing is given or marked [Q37; decided (owner, 2026-12-05)]. The
  engine refuses a call to a component the entity lacks whether or not the caller's run
  read that component, so a call to a dependency's component needs no check of its own:
  the claim fails in the engine's words, and a run on the presser's machine, where the
  component isn't staged, calls as before [R8-4; decided (owner, 2026-12-05)]. <!-- proof: test crates/patina/tests/quests_driver.rs::base_quests_patch_tells_its_code_every_player_carries_a_purse; test crates/patina-db/tests/x4_calls.rs::a_call_to_a_dependencys_component_leaves_whether_the_entity_carries_it_to_the_engine; test e2e/manifold/tests/grapple.rs::a_grapple_is_predicted_pulls_and_ends_in_agreement; test crates/patina-db/tests/questbook_run.rs::base_a_coin_reward_for_a_player_without_a_purse_fails_the_claim; test e2e/manifold/tests/base_questbook/runtime.rs::a_coin_reward_for_a_player_without_a_purse_fails_the_claim; test crates/patina-db/tests/questbook_run.rs::a_coins_reward_is_minted_into_the_players_purse; test e2e/manifold/tests/quests_x4.rs::a_dependents_mint_reaches_the_owners_purse; test crates/patina-db/tests/questbook_run.rs::a_coins_reward_for_a_player_without_a_purse_fails_the_claim; test e2e/manifold/tests/base_questbook.rs::a_games_own_task_and_reward_run_in_base_questbook_and_are_claimed_once -->
- **The stream's zones and its report key** (Patina 1.0 item 657, batch V; PROVISIONAL
  under the owner's delegation, 2026-11-22):
  - **Zones.** A zone is watched by the engine's trigger volume (10 Hz, no search of
    the script's own). The engine raises `zone-entered` and `zone-left` for the entity
    that came in or went out (feature `zone_happenings`), each naming the volume's
    archetype. A body hears them as `on zone_entered(zone: Archetype?)` and `on
    zone_left`. base-quests' `Happened.entered(zone: Archetype, sum amount: int)` and its
    `Visit(zone:, count:)` task follow, so a chapter names a zone by its archetype. The
    alternative was the script's own `Zone` sphere, searched each tick, which is what
    "without a per-tick search" ruled out.
  - **The key.** `report`'s key is a `Tag` (Q11's "an asset", whose kind was never
    named): `realm.report(user, key: @game:tag/visits, amount:)`, counted by
    base-quests' `Reported(key:, count:)`. A tag is a key a mod declares and means
    nothing else, so the build checks it. That costs a dependency: the reporter and the
    chapter both need the mod that declares the tag. The alternatives were `stat` (an
    entity's number) and a new asset kind. <!-- proof: test crates/patina-db/tests/questbook_run.rs::a_body_hears_the_zones_it_entered_and_left_by_their_kind; test crates/patina-db/tests/questbook_run.rs::a_bodys_zone_kinds_are_entity_kinds_35_and_36; test e2e/manifold/tests/base_happenings.rs::a_game_hears_and_reports_to_base_happenings; test e2e/manifold/tests/questbook.rs::a_report_from_another_mod_counts; test crates/patina-db/tests/questbook_run.rs::base_a_visit_counts_entering_a_zone_of_its_archetype -->
- **A tag has one identity: its engine key** (the owner, 2026-11-22; batch W):
  - `@game:tag/visits` in source is compile-time syntax for the engine's key, `game:visits`.
    The build resolves it.
  - Run-time values carry the key: a comparison, a raise, a call across mods, a creature's
    memory and `entity.tags` all see the same text the engine does. Nothing converts at run
    time.
  - A data file names a tag by its key (`Report(key: "game:visits")`). The schema declares
    the field `Key("manifold:tag")`, so the engine checks it at load, and the compiler checks
    it at build. Source's spelling in a data file is P0615, with the key as its fix.
  - **Saves need no upgrade.** Every saved tag was already the engine's key:
    - a setting is an `AssetRef`, an item's field a `RegistryRef` (nested ones too), and
      a creature's memory the tag's dense id; each is saved by its key;
    - no component var can hold a tag as text (a struct, map or list var refuses one,
      P0407), and a brain task is never saved.
    - What changes is reading a saved tag back: the engine's `game:visits` now equals
      `@game:tag/visits`; before, it never did.
  - **Rejected:**
    - Patina's spelling at run time, with conversions at each host boundary: two identities,
      which the questbook's data and a creature's recall got wrong.
    - A string schema field holding Patina's spelling (the 14:40 stopgap): loses the
      engine's load-time check. <!-- proof: test crates/patina-db/tests/quests_data.rs::a_tag_in_data_is_written_by_its_engine_key; test crates/patina-db/tests/tags_and_cues.rs::a_saved_tag_reads_back_as_the_literal_it_was; test crates/patina-db/tests/creatures_asks.rs::a_tag_is_remembered_as_its_id_and_recalled_as_its_key; test e2e/manifold/tests/base_happenings.rs::a_game_hears_and_reports_to_base_happenings; error P0615; test crates/patina-db/tests/proofs_d_quests.rs::a_struct_map_or_list_var_refuses_a_tag; error P0407 -->
- **Claims, auto_claim and reopen in base's questbook** (Q5, Q7; built 2026-12-05 in
  base-quests 0.4.1; the calls first made provisionally here, kept as built by the
  owner's decision of 2026-12-05: the chapter's `version` and a quest's `reopen`, a
  reopened quest opening fresh with credit, team rewards at a book's first claim, a
  missing or invalid choice refusing the claim, ids made from the title or the kind's
  struct name, and base's `Loot` named `LootReward`):
  - **All or none.** `QuestReward` gains two defaulted functions: `takes(choice: int?)
    -> bool` (true), asked of every reward before any is given, and `give_holder(holder:
    Holder) acts` (nothing). A claim one reward won't take is refused and marks nothing,
    so a `Choice` claimed without one of its options (its place in `of`, from 0) is
    claimed again with one.
  - **Team rewards.** A kind gives to the holder in `give_holder`, and the questbook
    calls it once per book, at the first claim from it (the book keeps `given`): the
    party's team when claimed from the party's book, else the player. Base's
    `TeamUnlock(name:)` adds the name to the holder's `Unlocks` (`has(name)`). Given
    at the first claim rather than at completion, so a failing team reward undoes a
    claim, never a completion [the owner's decision, 2026-12-05].
  - **Loot.** Base's kind is `LootReward(table:)`: a dependency's type named like the
    engine's is left out of a dependent's names, so a game's chapter couldn't write
    base's `Loot`, and a game's code keeps the engine's `Loot.roll`.
  - **A server-only asset in data is a registry reference** (the owner, 2026-12-05,
    question 25). Clients load a chapter (the questbook screen reads it) and only servers
    load loot tables and team kinds. The engine lets a kind clients load name an entry
    of a registry only servers load: the server checks the key at load, and a key that
    is no entry fails its load in words naming the file and field (a data pack's, which
    no build checked); a client keeps it unchecked. The entry holds the key as written
    on both sides, so their data hashes agree. So the schema writes a loot table or a
    team kind field as `Key(...)` again, on an engine that says `data_server_keys`; the
    build checks it too (P0615). On an engine without it, which refuses such a field,
    the field stays its key as a `String` (r5/e2e-fixes' stopgap, which the decided tag
    rule rejects, kept only there).
  - **auto_claim.** A completing quest marked `auto_claim` is noted in its book; after
    each happening and arrival the questbook claims it for each of the holder's players
    online, as their own claim (eligible, once, either book's record refusing). A quest
    a reward needs a choice for waits for its players' claims.
  - **The choice picker** (the owner, 2026-12-05, question 21; base-quests 0.4.3). The
    questbook screen lists each done quest's `Choice` options, a button each, and a
    press claims the quest with that option. `QuestReward` gains a defaulted
    `options() -> [string]` (none), which `Choice` gives as `1. <kind>`, one an option;
    the book syncs the rows (`options: [RewardOption]`, the quest's full id, the place
    and the label) of each done quest a player of the book may still claim. A claim
    without a valid choice is still refused, and `auto_claim` still skips such quests.
  - **reopen.** [The owner's decision, 2026-12-05.] The chapter's release is `version: int = 0` on `Chapter`,
    and a quest's mark names it, `reopen: int? = none`. Each book keeps each chapter's
    version it last followed; when a later one reaches a quest's `reopen`, a done quest
    is done no more and opens again as any quest opens (crediting what its players
    hold), once. Who may claim and who has stay, so its rewards aren't given twice. A
    book's first look (a party's new book) follows the versions it finds.
  - **Ids from the title.** P0613's fix on a record that leaves out its `id: string`
    writes one made from its `title`, else from the struct its trait field builds
    (`collect`), unique in its list; the compiler gives the fix, so the studio's quest
    map and an editor make the same id. <!-- proof: test crates/patina-db/tests/questbook_run.rs::base_choice_loot_and_team_rewards_are_given_at_a_claim; test crates/patina-db/tests/questbook_run.rs::base_a_team_reward_is_given_once_to_the_partys_team; test crates/patina-db/tests/questbook_run.rs::base_auto_claim_gives_at_once_to_the_eligible_online; test crates/patina-db/tests/questbook_run.rs::base_reopen_opens_a_done_quest_once_for_its_version; test crates/patina-db/tests/questbook_run.rs::base_reopen_leaves_a_book_new_to_the_version_alone; test crates/patina-db/tests/quests_data.rs::a_quest_without_an_id_is_given_one_made_from_its_title; test crates/patina-db/tests/quests_data.rs::a_made_id_is_none_of_its_siblings_and_a_task_is_named_by_its_kind; test e2e/manifold/tests/base_questbook.rs::a_release_reopens_a_quest_once_and_its_claim_stays; test crates/patina-db/tests/quests_options.rs::a_server_only_assets_field_is_a_key_the_server_checks_at_load; test crates/patina-db/tests/quests_options.rs::without_data_server_keys_a_server_only_assets_field_is_its_key_as_a_string; test e2e/manifold/tests/base_questbook.rs::a_choice_a_loot_roll_and_a_team_reward_are_given_at_a_claim; test e2e/manifold/tests/base_questbook.rs::a_data_packs_chapter_naming_no_loot_table_fails_the_servers_load; test crates/patina-db/tests/questbook_run.rs::base_a_choices_options_are_listed_until_its_players_have_claimed; test e2e/manifold/tests/base_questbook.rs::the_questbook_screens_picker_claims_the_option_pressed; error P0615 -->

## Saved state across versions

- Component vars are saved by name. When a release changes a component, added vars start
  at their starting value, removed vars are dropped (the studio warns), and safe widening
  (`int` to `float`, `T` to `T?`, a wider range) converts automatically [O5]. <!-- proof: test e2e/manifold/tests/fields.rs::a_synced_var_added_mid_round; test crates/patina-db/tests/fields.rs::edits_a_running_game_cant_take_live_are_reported; test e2e/manifold/tests/reload_rules.rs::changed_types_keep_or_reset_as_the_check_says; error P0972; test crates/patina-db/tests/proofs_d_versions.rs::an_int_made_a_float_keeps_its_value; test crates/patina-db/tests/src/reload_test.rs::kinds_convert_as_the_engine_converts_them; test crates/patina-db/tests/proofs_d_versions.rs::a_wider_range_keeps_its_value -->
- A rename is written `var load = 0.0 was items_on_belt`; the studio's Rename adds it.
  Anything else can be handled in `upgrade(old) { … }`, which runs once per saved
  component from an older release, reads old fields as maybe-nothing, only assigns
  this component's vars and can't reach the world. Nothing is ever required: a var that
  can't be converted and has no upgrade falls back to its starting value, with a warning
  before publishing [O5]. <!-- proof: test e2e/manifold/tests/fields.rs::a_var_renamed_with_was; test e2e/manifold/tests/fields.rs::a_var_renamed_without_was_starts_again; test e2e/manifold/tests/fields.rs::a_type_changed_with_an_upgrade; test crates/patina-db/tests/fields.rs::upgrade_mistakes_give_their_diagnostics; test crates/patina-db/tests/fields.rs::a_was_name_must_be_free; test crates/patina/tests/lsp_rename.rs::a_var_and_a_component_renamed_follow_into_scripts_and_screens; error P0966; test crates/patina-db/tests/audit_upgrades.rs::an_upgrade_cant_read_the_world_or_its_seed; error P0971 -->
- **The language server's rename** (C5's "renaming a var updates the screens"; built
  2026-12-04, compiler-fixes) renames a component or a component's var or function, from
  a script, a screen's binding, a brain file's or a data file's `Script("…")`, or an
  archetype's key or field. A var always gets `was <old>` at the head of its list, released or
  not (a rename back takes its name out of the list, and an empty list goes), since the
  server can't know which builds a game saved. A component gets no `was`: the language
  has none for a component, and its saved values don't follow (the engine's D10); the
  rename says so in the editor and still renames, as a `pub` one says other mods break.
  An `upgrade`'s `old.<var>` keeps the released name. Screens follow by the component's
  key in bound paths and a block's subject, never in other strings (a text key can look
  like one). The alternatives: refuse a component's rename while it has vars; add `was`
  only to a var a release recorded (the ledger) [decided under the owner's delegation,
  2026-12-04]. <!-- proof: test crates/patina/tests/lsp_rename.rs::a_var_and_a_component_renamed_follow_into_scripts_and_screens; test crates/patina/tests/proofs_d_rename.rs::an_upgrades_old_var_keeps_the_released_name -->
- **A renamed component's archetype keys follow**: in the mod's archetype files and its
  patches of archetypes (`data/archetypes/`), the component's key and its parts' keys
  (`game:magpie--settings`, `game:magpie--public`), each where a `components` map's key
  or a patch's path step after `"components"` writes it, so a creature still carries
  what its brain names. The archetype's own id and the keys its components' values hold
  (a brain's `def`, a profile) are other things' and stay. The rename warns, as the
  editor's other rename notes do (a warning message), that creatures and things a game
  already saved keep the old key; a rename can start from such a key too [the owner's
  decision, 2026-12-05]. <!-- proof: test crates/patina/tests/lsp_rename.rs::a_var_and_a_component_renamed_follow_into_scripts_and_screens; test crates/patina/tests/lsp_rename.rs::a_function_renamed_follows_into_the_brain_files_that_name_it; test crates/patina-manifold/tests/src/assets_test.rs::an_archetypes_component_keys_are_its_maps_keys_and_a_patchs_path -->
- **A renamed var's archetype fields follow**: where the mod's archetype files and
  patches of archetypes set the var, in a value of the part that holds it
  (`"game:sign--public": (label: "…")`, a `Set`'s or `Merge`'s value whose path ends at
  the part) or a patch's path step after the part (`["components", "game:sign--public",
  "label"]`), the field takes the new name, so the value still lands. Another part's
  field of the same name (another component's var) stays. A creature or thing a game
  already saved keeps its value through the var's `was`, which the rename writes, so
  this rename has no warning of its own; a rename can start from such a field. A
  setting's fields (`--settings`) follow its rename the same way (below) [the owner's
  decision, 2026-12-05]. <!-- proof: test crates/patina/tests/lsp_rename.rs::a_var_renamed_follows_into_the_archetype_values_that_set_it; test crates/patina-manifold/tests/src/assets_test.rs::an_archetypes_component_fields_are_its_values_names_and_a_patchs_path -->
- **A setting has a `was`, and the rename follows it**: `let reach = 4m was range`
  names a setting's old names, newest first, as a var's `was` does; they go in the
  settings part's saved shape, so a placed thing's saved value of `range` loads into
  `reach`. An old name is free (no member has it now, P0961) and given once across the
  component's vars and settings (P0962). The language server's rename renames a setting
  as it does a var: its uses, `was <old>` at the head of its list, and the archetypes'
  fields of the settings part (`"game:lamp--settings": (reach: 6m)`, a patch's path
  step after that part); a rename can start from such a field [A1; decided by the
  owner, 2026-12-05]. <!-- proof: test crates/patina/tests/lsp_rename.rs::a_setting_renamed_gets_was_and_follows_into_the_archetype_values_that_set_it; test crates/patina-db/tests/fields.rs::a_settings_was_names_reach_the_settings_parts_declaration; test e2e/manifold/tests/fields.rs::a_setting_renamed_with_was_keeps_a_placed_things_value; error P0961; error P0962 -->
- **A function a data file's `Script("…")` names follows a rename**, as a brain file's
  names do: a quest's `Check(Script("world.Homes.has_bed"))`, or any data kind's
  `Script` field, takes the function's new name, and a renamed component's name where
  it writes it (`world.Houses.has_bed`); a rename can start from either name in the
  data file [Q1; the owner's decision, 2026-12-05]. <!-- proof: test crates/patina/tests/lsp_rename.rs::a_function_renamed_follows_into_the_data_files_scripts -->
- Changing who sees a var (`var` to `sync var`, or `sync` to `sync(owner)`) resets it to
  its starting value, because each audience is saved separately, unless an `upgrade`
  sets it from the copy the other audience saved; the studio warns on the edit and the
  publish screen lists it [O5; agreed with the script-host-access engine spec,
  2026-11-10; the upgrade's carry 2026-11-22, versioning-2]. The publish screen is not
  built. <!-- proof: test crates/patina-db/tests/fields.rs::edits_a_running_game_cant_take_live_are_reported; test crates/patina-db/tests/versioning_upgrades.rs::a_moved_var_the_upgrade_doesnt_set_starts_again_and_says_how_to_carry_it; test e2e/manifold/tests/fields.rs::a_var_moved_to_another_part_is_carried_by_the_upgrade; not-built the publish screen listing it -->
- A release bumps the engine's persist version of each part whose saved shape changed;
  a build between releases declares that part a draft of the next version (below).
  Newer saves opened by an older release stay offline, unchanged. Before publishing, the
  studio shows what the release does to saved state. Block properties follow the same
  rules, with one exception: a block property whose range narrows clamps (age 9 under
  `0..7` becomes 7) rather than resetting; components reset as above [O5; the clamp
  exception agreed with the save-migrations engine spec, 2026-11-08; drafts built
  2026-11-19]. The studio's preview is not built. <!-- proof: test crates/patina-backend/tests/src/ledger_test.rs::a_changed_shape_is_a_draft_of_the_next_version_and_the_ledger_is_unchanged; test crates/patina-db/tests/review_driver_versions.rs::d09_a_sessions_saves_share_one_draft_and_a_publish_records_it; test e2e/manifold/tests/proofs_r7_c_saves.rs::newer_saves_stay_offline_in_an_older_release; test e2e/manifold/tests/proofs_r7_c_saves.rs::a_block_property_whose_range_narrows_clamps; not-built the studio's release preview -->
- A part's persist version rises when the names and types of its fields change, or when
  what the engine is told each field is changes: an enum's cases, a struct's fields, an
  optional. The shape ledger (`.patina/shapes.txt`) records both. The ledger is
  committed with the mod, and a ledger that cannot be read whole stops the build
  [decided under the owner's delegation, 2026-11-11; the ledger's rules, 2026-11-13]. <!-- proof: test crates/patina-db/tests/review_driver_versions.rs::an_enum_that_gains_a_case_raises_its_parts_version; test crates/patina-db/tests/review_driver_versions.rs::a_struct_that_gains_a_field_raises_its_parts_version; test crates/patina-db/tests/review_driver_versions.rs::an_optional_enums_cases_reordered_raise_its_parts_version; test crates/patina-db/tests/review_driver_versions.rs::an_edit_that_changes_no_field_keeps_every_version; test crates/patina/tests/review_driver_ledger.rs::r5_a_ledger_that_cannot_be_read_stops_the_build -->
- Persist versions are per release: the committed ledger holds one row per published
  release, and only `patina publish` adds rows, once the engine's packer has written the
  archive (a ledger it can't write takes the archive with it). A build only reads the
  ledger: a part whose shape no release had declares a draft of the next version, the
  same draft through every save of a session however the shape moves. The engine carries
  a draft's copies over by field name, live and in a saved world, and its publish
  refuses a component that declares a draft. `upgrade(old)` is typed against released
  shapes only and runs only when a copy's version rises: between two saves of one draft
  it doesn't run, and a var it sets is carried as any var is (P0971 says when that
  starts it again) [decided by the owner, 2026-11-11; built 2026-11-19 (final list D09,
  engine E1)]. <!-- proof: test crates/patina/tests/publish_driver.rs::d09_a_publish_records_its_drafts_and_a_refused_one_records_nothing; test crates/patina/tests/publish_driver.rs::d09_a_ledger_not_written_removes_the_archive_and_a_lost_one_is_refused; test crates/patina-db/tests/review_driver_versions.rs::d09_a_sessions_saves_share_one_draft_and_a_publish_records_it; test e2e/manifold/tests/reload_rules.rs::d09_a_draft_carries_values_by_name_through_saves_a_restart_and_a_revert; test crates/patina/tests/review_driver_ledger.rs::d09_an_upgrade_is_typed_by_the_release_through_a_sessions_saves; test e2e/manifold/tests/proofs_r7_c_saves.rs::the_engines_publish_refuses_a_draft_component -->
- `patina publish` refuses when `.patina/shapes.txt` is missing and the folder's
  component or archive carries released versions the ledger would have held: rows
  recovered from an archive would give only the newest release, and `upgrade` would lose
  its older types. A development build without a ledger numbers its drafts from 1, with
  a warning when a component was built before [decided under the owner's delegation,
  2026-11-19]; only when that component carries a release's versions (a released part,
  or a draft past 1), since a mod never published has no ledger and its drafts of 1 are
  declared again [narrowed 2026-12-01, play kit finding 6]. <!-- proof: test crates/patina/tests/publish_driver.rs::d09_a_ledger_not_written_removes_the_archive_and_a_lost_one_is_refused; test crates/patina/tests/publish_driver.rs::q9_a_component_of_drafts_past_1_without_its_ledger_is_refused; test crates/patina/tests/review_driver_ledger.rs::r5_a_ledger_missing_beside_a_built_component_is_said; test crates/patina/tests/review_driver_ledger.rs::r5_a_never_published_mod_builds_again_without_a_warning -->
- In `upgrade(old)`, `old.time_left` has the type the var had in the newest earlier
  release that saved it (the shape ledger holds every released shape), and is
  maybe-nothing: it is read only with `if let` (`if let t = old.time_left { … }`) or
  `??`, since a copy from another older release may not have it. A copy whose saved
  value is of another kind reads as missing. An upgrade sets vars a saved copy carries
  as plain values (ints, floats, times, angles, bools and text) and enum cases; an
  optional, a list, a `Task?` or a reference keeps its value by name or starts at its
  starting value. It reads settings at their defaults (it has no world), and can't call
  functions, emit, wait, start, fail or move amounts. One upgrade serves every part of
  the component: it runs once per part, reads the old fields of every part the copy
  saved (the engine merges them by name, this part's first), and answers that part's
  vars [decided under the owner's delegation, 2026-11-11; enums and every part's fields
  2026-11-22, versioning-2, on the engine's E1 and E2]. <!-- proof: test crates/patina-db/tests/fields.rs::upgrade_mistakes_give_their_diagnostics; test crates/patina/tests/review_driver_ledger.rs::d09_an_upgrade_is_typed_by_the_release_through_a_sessions_saves; test crates/patina-db/tests/versioning_upgrades.rs::an_upgrade_reads_a_saved_case_and_another_parts_var_and_sets_them; test crates/patina-db/tests/reference.rs::every_example_in_the_reference_compiles; error P0966 -->
- An old enum var in `upgrade(old)` reads as the case its release saved. When the
  enum's cases are the release's, `old.weather` is today's `Weather?`; when they
  changed, it is the released enum, a type of its own named `Weather as saved`, whose
  cases are compared with `==` (`if w == .drizzle { weather = .storm }`). A saved case
  the release didn't have reads as missing. An upgrade sets an enum by its case's name,
  which the engine reads into whichever form the part holds. The alternative, reading an
  old case as today's enum, would have no case for one the release removed, which is
  what an upgrade most often handles [O5; decided under the owner's delegation,
  2026-11-22, versioning-2]. <!-- proof: test crates/patina-db/tests/versioning_upgrades.rs::an_enum_whose_cases_didnt_change_is_read_as_itself; test crates/patina-db/tests/versioning_upgrades.rs::a_saved_case_isnt_todays_type_when_the_cases_changed; test crates/patina-db/tests/versioning_upgrades.rs::a_case_the_release_didnt_have_reads_as_missing; test e2e/manifold/tests/fields.rs::an_enum_case_removed_is_carried_by_the_upgrade -->
- An upgrade that reads an enum is declared to read the engine's `Variant` values
  (`wire: Variants`); the others keep the default, so their components are the bytes
  they were. A var that moved audience isn't warned about (P0971) when the upgrade sets
  it and the part it moved into was saved before: a new part has no saved copy to
  upgrade, so its vars start at their starting values [O5; decided under the owner's
  delegation, 2026-11-22, versioning-2]. <!-- proof: test crates/patina-db/tests/versioning_upgrades.rs::an_upgrade_that_reads_an_enum_is_declared_to_read_variant; test crates/patina-db/tests/versioning_upgrades.rs::a_moved_var_the_upgrade_doesnt_set_starts_again_and_says_how_to_carry_it; test crates/patina-db/tests/versioning_upgrades.rs::values_it_doesnt_read_are_passed_over_a_variants_values_too -->
- An enum case renamed is written `rain was drizzle`. Several old names, newest first, go
  in brackets (`storm was [gale, squall]`), since commas separate cases; a case with
  values puts `was` after them (`fired(at: Vec3) was shot`). Each part that holds the
  enum declares the rename at each place it holds it (a var, a list's item, a map's key
  or value, an optional, a struct's field), and the engine loads a saved old case as the
  new one, with its values. An old name can't be a case the enum
  has now (P0976) or be given twice (P0977). The alternative, a comma list as a var's
  `was` has, can't be told from the next case [O5; decided under the owner's delegation,
  2026-11-21, versioning-1]. <!-- proof: test crates/patina-db/tests/versioning.rs::a_renamed_case_reaches_every_place_a_part_holds_its_enum; test crates/patina-db/tests/versioning.rs::an_old_case_name_is_no_case_now_and_is_given_once; test e2e/manifold/tests/fields.rs::an_enum_case_renamed_with_was; error P0976; error P0977 -->
- A struct renamed is written `struct Gather: QuestTask was Collect`, after its traits,
  old names newest first. No saved state holds a trait value (a var can't, P0407; data
  is read by today's names), so a struct's name is saved only as text a script kept
  (`"{x}"` in a `string`). `x.names` is a trait value's struct names, today's first, for
  code that compares such text. An old name can't be the name of one of the mod's own
  structs now (P0976), a dependency's may be, or be given twice, in one struct or two
  (P0977). The alternative, a decoder that reads a
  value saved under an old name as the renamed struct, has nothing to read until a var
  may hold a trait value: it is the shape to build then. A rename changes no persist
  version: a part's shape names no struct [Q7; decided under the owner's delegation,
  2026-11-21, versioning-1]. The ledger's shape column spells a var's type as written
  (`last:Collect?`), so a build reads a struct a row names by an old name as the struct
  now: a ledger written before the rename keeps reading, and its rows keep the old
  spelling [built 2026-12-05]. <!-- proof: test crates/patina-db/tests/versioning.rs::names_lists_a_structs_names_todays_first; test crates/patina-db/tests/versioning.rs::an_old_struct_name_is_no_struct_now_and_is_given_once; test crates/patina-db/tests/surface.rs::a_was_name_may_be_a_dependencys_struct; test crates/patina-db/tests/questbook_run.rs::a_task_struct_renamed_with_was_keeps_every_count; error P0976; error P0977; test crates/patina-db/tests/versions_struct_rename.rs::a_struct_renamed_with_was_keeps_its_parts_version; test crates/patina-db/tests/versions_struct_rename.rs::a_ledger_written_before_the_rename_keeps_reading; test crates/patina-db/tests/versions_struct_rename.rs::a_struct_renamed_without_was_is_a_draft; test crates/patina-db/tests/versions_struct_rename.rs::a_shape_reads_old_struct_names_as_todays -->
- Old names are not aliases in data files: the engine checks data against today's
  names and cases. An old case or struct name in data is an error (P0611, P0614) that
  names it now, with a fix. The alternative, the engine's data stage reading old names,
  would keep a data file's old spelling forever [decided under the owner's delegation,
  2026-11-21, versioning-1]. <!-- proof: test crates/patina-db/tests/quests_data.rs::an_old_case_in_data_names_the_case_now; test crates/patina-db/tests/quests_data.rs::an_old_struct_name_in_data_names_the_struct_now; error P0611; error P0614 -->
- A save that a running game can't take live still compiles and is written; the
  compiler says so at the line, as a warning, before the engine refuses it: a new
  component, a component's first synced var or first setting (each adds a part), a
  change to the mod's permissions and a new amount type need a restart; a var that
  changes audience, a type change that doesn't widen with no `upgrade`, and a removed
  var lose values on every copy. It compares with the last build of the session (what
  `patina watch` and the studio hold), else with the shape ledger
  [decided under the owner's delegation, 2026-11-11]. <!-- proof: test crates/patina-db/tests/fields.rs::edits_a_running_game_cant_take_live_are_reported; error P0970; error P0971; error P0972 -->
- A session that has built nothing yet compares a save with the build the folder's
  component is: a built component carries its own shape. A changed var keeps its value
  when the engine's own conversion carries it, and the check says so when the type
  changed and the value did not (`time` to `float`: every copy keeps its number). An
  `upgrade` answers only for the vars it sets. A removed component, and a change to
  which parts are sent to players, are warned about the same way
  [decided under the owner's delegation, 2026-11-13]. <!-- proof: test crates/patina-db/tests/review_driver_reload.rs::r8_a_built_component_carries_its_shape_and_is_still_a_component; test crates/patina-db/tests/review_driver_reload.rs::r9_what_becomes_of_a_value_is_decided_on_declared_kinds; test crates/patina-db/tests/review_driver_reload.rs::r9_an_upgrade_carries_only_the_vars_it_sets; test crates/patina-db/tests/review_driver_reload.rs::r4_a_component_that_a_save_removes_is_said; test crates/patina-db/tests/review_driver_reload.rs::r9_a_part_that_starts_or_stops_being_sent_to_players_needs_a_restart; test e2e/manifold/tests/reload_rules.rs::changed_types_keep_or_reset_as_the_check_says -->
- `patina watch` builds a save once its files are still for a poll. A save in which a
  script is empty or gone waits a second. A build that could not read or write a file
  says so once and is tried again each second
  [decided under the owner's delegation, 2026-11-13]. <!-- proof: test crates/patina/tests/review_driver_settle.rs::r4_a_save_is_built_once_its_files_are_still; test crates/patina/tests/review_driver_settle.rs::r4_a_script_empty_for_a_moment_is_not_the_save; test crates/patina/tests/review_driver_settle.rs::r4_a_script_left_empty_is_built_after_a_second_and_says_what_is_lost; test crates/patina/tests/review_driver_retry.rs::r6_a_write_that_fails_is_tried_again_and_the_save_is_not_lost; test crates/patina/tests/review_driver_retry.rs::r6_a_script_that_cannot_be_read_is_tried_again -->
- A var that holds items or coins can't be removed. Removing it, or its component, is a
  build error (P0975) that says what would be lost ("Empty it in one release, remove it
  in the next"), and the refused save is not written. The same holds for an edit whose
  rows the engine could not convert, for a move between `var` and `sync var`, and for a
  change that makes it start again or stop holding them. Renaming it with `was` is
  allowed, because the engine moves its cells with it
  [decided by the owner, 2026-11-15; the rename and the other edits under the owner's
  delegation, 2026-11-15]. <!-- proof: test crates/patina-db/tests/auction_reload.rs::a_var_that_holds_items_or_coins_cannot_be_removed; test crates/patina-db/tests/auction_reload.rs::a_var_that_holds_items_or_coins_can_be_renamed; test crates/patina-db/tests/auction_reload.rs::a_var_that_holds_items_cannot_start_again; test crates/patina-db/tests/auction_reload.rs::a_component_whose_vars_hold_items_cannot_be_removed; test crates/patina-db/tests/auction_reload.rs::a_save_that_moves_a_maps_items_to_other_cells_is_refused; error P0975 -->

## Items

- `item Name { … }` is behaviour for an item kind, like `block`. `item.` is this stack and
  `holder` whoever holds it. Settings are per kind, with their values in the item kind's
  definition (`settings: { … }`) as for blocks (B1); `var`s are per stack, compiled into
  one of the engine's item components, so they save with the stack, travel through chests
  and trades (nothing resets on a trade), and follow the save rules (O5) [O6]. A
  stackable item has vars too: the engine's stack identity leaves script state out, so
  stacks still merge and split by their kind and data, and items-1's spec says what a
  merged stack's vars are, what each half of a split gets, what "this stack" is for a
  folded carried entry, and how tasks and `per: item` cooldowns attach to a stack
  [decided by the owner, 2026-11-20, items-1 Q1, against the spec's recommendation of
  vars on unique items only]. `sync(owner) var` works on items: item components gain an
  Owner audience, the holder only [decided by the owner, 2026-11-20, items-1 Q3]. An
  item's state is declared as an engine data file; an item's id comes later, as an
  opaque `ItemId` (equality and a map key, never an int) [decided by the owner,
  2026-11-20, accepting items-1's recommendations Q2, Q4, Q5, Q10]. `upgrade` in an item
  upgrades a stack's values saved by an older release, as a component's does (it was to
  be refused until a game needed it, and was built). (Built: items-1; `ItemId` in
  item-id, below.) <!-- proof: test crates/patina-db/tests/items_behaviour.rs::an_items_state_is_written_as_its_item_components_and_its_kind_carries_them; test e2e/manifold/tests/items_behaviour.rs::an_items_state_is_kept_on_its_stack_and_merges_by_its_rules; test e2e/manifold/tests/items_behaviour.rs::a_split_gives_both_halves_the_stacks_vars_and_they_are_one_item; test e2e/manifold/tests/items_behaviour.rs::a_unique_items_vars_save_and_its_holders_return_runs_on_load; test crates/patina-db/tests/items_behaviour.rs::what_an_item_may_not_have_is_said_where_it_is_written; test crates/patina-db/tests/proofs_d_items.rs::an_items_sync_owner_var_is_the_holders; test crates/patina-db/tests/items_behaviour.rs::an_items_upgrade_is_declared_for_its_parts -->
- **A cooldown per item.** A cooldown is the player's by default: the holder's body keeps
  the group's time, as today. An item can be declared per-item; then the time is that
  item's: each item of a kind keeps its own, and the time follows the item to whoever
  holds it, so a used wand handed from A to B is still cooling down for B [the owner's
  decision, 2026-12-04 (O6), replacing base-lib-5's options and items-1 R5's reading of
  `per: .item` as the user's time for that item]. Three parts of it, each [the owner's
  decision, 2026-12-04]:
  - The time keeps running wherever the item is: in a chest, on the ground, in another
    player's hands. The item keeps its ready-again tick in server ticks, and it runs
    down regardless of where the item is.
  - A merged stack keeps the longer remaining time, so a merge can't clear a cooldown;
    a split gives both halves the same ready-again tick.
  - An item opts in with `per: .item` on its Cooldown. A per-player cooldown, the
    default, stays exactly as it was. <!-- proof: test e2e/manifold/tests/base_cooldown_item.rs::an_items_own_time_follows_it_runs_down_anywhere_and_survives_a_merge; test e2e/manifold/tests/base_cooldown_item.rs::a_cooldown_per_player_is_shared_by_a_players_items; test crates/patina-db/tests/items_behaviour.rs::an_items_own_cooldown_is_read_and_started_on_its_body_by_its_id; test crates/patina-db/tests/items_behaviour.rs::an_items_cooldown_is_its_holders_keyed_by_the_item; test e2e/manifold/tests/items_behaviour.rs::a_wands_cast_is_predicted_and_its_cooldown_is_the_items; test e2e/manifold/tests/proofs_r7_e_cooldowns.rs::a_split_gives_both_halves_the_same_ready_again_tick; test e2e/manifold/tests/proofs_r7_e_cooldowns.rs::per_item_naming_no_item_counts_as_per_player -->

  The presser's machine still predicts the press: while the item is active on a body,
  the engine hands the stack's time to that body's reaction cooldowns. Built by
  cooldown-per-item (engine `items/cooldown-per-item`, base-logic 0.4.0, Patina
  `lang/cooldown-per-item`), each part below [decided under the owner's delegation,
  2026-12-04]:
  - The engine keeps the times in an item component of its own, `manifold:cooldowns`
    (each key in full, `<mod>:<group>`, and its ready-again server tick; at most 32 keys
    a stack). It is state: no part of the item's identity, its held stamp or its merge
    key, so starting a cooldown changes no `item.id` and stacks that differ only in it
    still merge. It is saved with the stack and never sent; the server alone reads it.
    The alternative, an engine-wide table by the stack's lasting uid, a fungible stack
    lacks.
  - The holder's machine predicts from the holder's reaction cooldowns, under the key
    `<mod>:<group>#<item.id>` (the form `item.cooldown_ready` already uses). A start
    writes both: the body's at once (predicted) and the stack's on the server. When an
    item becomes active on a body, the server gives that body the time the stack has
    left, counted from the body's next input tick. The alternative, sending the stack's
    tick to each machine, would need the server's clock on every machine.
  - Base's `Cooldown` names the item: `ready_for(user, item: item.id)` and
    `start_for(user, for: 2s, item: item.id)` (`item:` an `ItemId?`). A call with
    `per: .item` that names no item counts as `.player`; `item:` with `.player` or
    `.everyone` changes nothing. The engine calls are `Entity.item_cooldown_ready(key,
    item:)` and `Entity.start_item_cooldown(key, item:, for:)` in the prelude.
    base-logic's interface grew, so it is 0.4.0.
  - Limits, kept (limits.md): stacks of one kind and data share one `item.id`, so they
    share the body's key while held together, and a start is kept on the first of them;
    stacks that differ in their times merge when one is moved onto the other (keeping
    the longer), while a give, a quick move or a drop on the ground puts them side by
    side (those merge only equal stacks); a crash rolls the time back to the last
    save, as every stack's state; a holder who presses in the tick an item reaches them,
    before the server's time arrives, is corrected once.
- **An item's id.** Item code gets `item.id`, an `ItemId` it passes to other code [the
  owner's decision, 2026-12-04 (O6), choosing base-lib-5's first option over items
  needing a component and over keying `.item` by the main hand]. Built by item-id
  (Patina `lang/item-id`; no engine change), each part below [decided under the owner's
  delegation, 2026-12-04]:
  - Its value is the item's identity within the session (`active-item.shared`: the
    held stamp's hash of its kind, its data without wear or state, and a Unique stack's
    uid), the same as the item moves between slots and players and the same on the
    server and the holder's machine, so predicted code passes it. Two of a Unique kind
    are two items; stacks of one kind and data are one. The alternative, the server's
    lasting identity, the holder's machine doesn't have.
  - It lasts the session (a reload may change it), so a server component's var keeps
    neither one nor a map by them (P0407, which says why); a `client component`'s var,
    which doesn't save, may. The alternative, keeping it in saved state, would leave ids
    that name nothing after a reload.
  - It compares with `==`, keys a map and crosses to another mod's `pub fn` (its value);
    it is no number and has no text. A task whose item is gone reads it as no item's. <!-- proof: test crates/patina-db/tests/items_behaviour.rs::an_items_id_crosses_to_another_mods_function_as_its_value; test crates/patina-db/tests/items_behaviour.rs::an_items_id_is_kept_only_where_a_reload_cannot_outlive_it; error P0407; test crates/patina-db/tests/proofs_d_items.rs::a_client_components_var_keeps_a_map_by_item_ids; test crates/patina-db/tests/audit_items.rs::a_client_components_var_keeps_a_map_by_item_ids; test crates/patina-db/tests/audit_items.rs::a_server_components_var_still_cant -->
- An item's handlers run only while it is active: in an equipment slot its definition
  lists (both hands by default, as the engine's grants; armour, rings, trinkets in slots
  the experience or library declares in data), or anywhere in the holder's inventory if
  it opts in with `Carried`. Only the selected hotbar slot is the main hand, so scrolling
  equips and unequips. Elsewhere, and always in chests, it is an inert value.
  `on equipped(slot:)` and `item.slot` say which slot. Passive stats stay data (grants
  and modifiers). Items have no `on every`;
  they `start` tasks while equipped, cancelled on unequip. `on equipped` and
  `on unequipped` set up and tear down, and only a real equip or unequip runs them, not
  a load or a logout; a game wanting a load hook has `on load` on items [decided by the
  owner, 2026-11-20, items-1 Q9]. The engine's batch item hooks and script handlers
  both stay, the engine saying which one answers a use [decided by the owner, 2026-11-20,
  accepting items-1's recommendation Q6]. Input reaches the held item as well as the
  player's components, and an item's handlers can be predicted. Predicted code may read
  the held item's synced vars, and change them outside `server { }`: the write is the
  reaction's on both machines, the player's machine showing it until the server's answer,
  which takes it back if it differs [decided by the owner, 2026-11-21, item behaviour D2,
  reversing "changing them goes in `server { }` for now"; built by items-1]. Items offer
  `pub` traits on their stacks, called `stack.Trait?.method(…)` on any holder's stack named
  by its place, a clash refused at load [the owner's D3, 2026-11-21; built by items-1], and
  client code reads a held item's synced vars for a HUD (`me.Wand`) [decided by the owner,
  2026-11-20, accepting items-1's recommendations Q7, Q8; built by items-1]. Looks, icon,
  grip and stack size stay data [O6; item vars in predicted code agreed with the
  script-host-predicted engine spec, 2026-11-09]. <!-- proof: test crates/patina-db/tests/items_behaviour.rs::an_equip_runs_on_equipped_with_the_stacks_state_and_writes_back_what_changed; test crates/patina-db/tests/items_behaviour.rs::an_unequip_runs_on_unequipped_and_a_load_or_an_unload_runs_neither; test crates/patina-db/tests/items_behaviour.rs::an_items_started_function_is_a_task_the_item_owns; test crates/patina-db/tests/items_behaviour.rs::a_predicted_press_reads_and_writes_the_items_synced_state_on_both_machines; test crates/patina-db/tests/items_behaviour.rs::a_predicted_items_synced_write_inside_server_is_refused; test crates/patina-db/tests/items_behaviour.rs::an_item_offers_a_trait_on_its_stacks_through_its_own_export; test crates/patina-db/tests/items_behaviour.rs::an_item_calls_a_trait_on_its_own_stack_by_its_place; test crates/patina-db/tests/items_behaviour.rs::client_code_reads_the_synced_vars_of_an_item_the_player_holds; test e2e/manifold/tests/items_behaviour.rs::an_items_task_runs_while_it_is_active_and_its_defer_when_it_stops; test e2e/manifold/tests/items_behaviour.rs::a_wands_charge_is_spent_on_the_pressers_machine_at_once; test e2e/manifold/tests/items_behaviour.rs::client_code_reads_the_wand_its_player_holds; error P0872; error P0882; test e2e/manifold/tests/proofs_r7_e_items.rs::a_ring_is_active_only_in_the_slot_its_data_lists; test e2e/manifold/tests/proofs_r7_e_items.rs::a_second_mod_offering_a_trait_on_one_kind_is_refused_at_load -->
- `inventory.take(slot)` lifts a slot's stack; the engine gives the bag's layout and the
  kind of what was lifted. `inventory.give(stack)` puts the stack in the bag and fails
  `BagFull` when the engine says it does not fit, with the stack kept by the run. It has
  no room check of its own: `has_room_for(stack)` sees this tick's earlier runs, so the
  two agree within a tick. A bag that refuses the mod fails the run in words
  [decided under the owner's delegation, 2026-11-15]. <!-- proof: test e2e/manifold/tests/auction.rs::a_place_that_does_not_fit_after_its_check; test e2e/manifold/tests/auction.rs::a_listing_expires_and_goes_home; test crates/patina-db/tests/x4_stacks.rs::a_dependencys_function_takes_an_item_stack; test e2e/manifold/tests/proofs_r7_e_items.rs::a_bag_that_refuses_the_mod_fails_a_take_in_words; test e2e/manifold/tests/proofs_r7_e_items.rs::a_bag_that_refuses_the_mod_fails_a_give_in_words -->
- `Item.name` is `text` (C11): each reader sees the item's name in their own language
  (since screens-text-1, the engine's `plain` with the kind as an `Item` argument), with no
  change to any script [decided under the owner's delegation, 2026-11-15]. <!-- proof: test crates/patina-db/tests/proofs_d_items.rs::an_items_name_is_the_engines_text_of_its_kind; test e2e/manifold/tests/proofs_r7_e_items.rs::an_items_name_goes_out_as_its_kind_for_each_reader; test e2e/manifold/tests/proofs_r7_e_items.rs::an_items_name_reads_in_each_readers_language -->

## Gameplay patterns

- Cooldowns use the base `Cooldown` component: `per` (player, item or everyone),
  `group`, `ready_for(user)` and `start_for(user)`; a call may name its own group
  (`ready_for(user, group: "dash")`, `start_for(user, group: "dash", for: 60s)`) beside the
  component's [base-lib-3, built 2026-11-20, on parameter defaults]. A cooldown is
  predictable whatever its `per`: `per: player` keeps each user's time on their reaction
  cooldowns, and `per: everyone` one time for all users on the Cooldown's own entity's,
  which the player's machine knows too, so predicted code in another mod may ask and
  start either (K3, E8) [ladder-on-base, built 2026-11-21, the orchestrator's call; before,
  `per: everyone` kept a map of times on the server and was started in `server { }`]. <!-- proof: test e2e/manifold/tests/base_logic.rs::a_game_uses_base_logics_hinge_button_and_cooldown; test e2e/manifold/tests/base_logic.rs::a_cooldown_per_everyone_is_one_time_for_all_its_users; test e2e/manifold/tests/base_cooldown_item.rs::a_cooldown_per_player_is_shared_by_a_players_items; test e2e/manifold/tests/base_cooldown_item.rs::a_cooldown_per_player_is_shared_by_a_players_items -->
- Respawning belongs to spawners, not to the things they spawn [C10]. <!-- proof: no-code a design pattern for games: respawning is the spawner's job -->

## Debugging

- `print(…)` writes a line to the script log (the studio's console and the engine's script
  feed), with its file and line; `print.warn(…)` and `print.error(…)` write at those
  levels. In predicted code `print` runs on both machines, and the presser's copy shows
  only in that player's own log. Lines from an undone run still show, marked undone (A2)
  [agreed with the script-diagnostics engine spec, 2026-11-09]. <!-- proof: test crates/patina-ir/tests/print.rs::print_writes_a_line_at_its_level; test crates/patina-db/tests/proofs_d_debugging.rs::a_printed_line_names_its_file_and_line; test crates/patina-db/tests/proofs_d_debugging.rs::a_print_in_predicted_code_runs_on_the_pressers_machine; test e2e/manifold/tests/proofs_d_debugging.rs::a_print_says_its_line_an_undone_runs_print_is_marked_and_a_fault_names_its_entity -->
- A fault while running, such as a value that must be there and isn't, fails the run
  (A2) and is reported with its line and the entity it was about. <!-- proof: test e2e/manifold/tests/coin.rs::a_refused_op_fails_the_run_at_the_call; test e2e/manifold/tests/freeze.rs::a_shipped_build_fails_with_its_lines; test e2e/manifold/tests/proofs_d_debugging.rs::a_print_says_its_line_an_undone_runs_print_is_marked_and_a_fault_names_its_entity -->
- In a development session, `/scripts hold` holds the world between ticks,
  `/scripts step [n]` runs n ticks (one by default) and holds again, `/scripts resume`
  lets it run, and `/scripts break on` holds after any tick in which a run failed. They
  need the `dev.scripts` permission, and refuse outside development sessions, so players
  in a normal game are never held. A held world pauses waits as a paused game does (M2),
  players' machines stop predicting, and a code edit saved while held applies at once, so
  edit, save, step is the loop. `/time freeze` is separate and unchanged: an Admin command
  that stops only the world clock. <!-- proof: test e2e/manifold/tests/proofs_b_engine.rs::a_held_world_holds_its_waits; test e2e/manifold/tests/proofs_b_engine.rs::a_held_world_steps_n_ticks_and_holds_again; test e2e/manifold/tests/proofs_b_engine.rs::break_on_holds_after_a_tick_in_which_a_run_failed; test e2e/manifold/tests/proofs_b_engine.rs::outside_a_development_session_the_hold_commands_are_refused -->
- Costs in the studio are per handler, hook, timer or stroke, never per entity (T6, H7,
  E7). The studio is not built. <!-- proof: not-built the studio's costs per handler, hook, timer or stroke -->
- Published releases keep the file names and lines that errors point at (never the
  source); publishing with `--strip-debug` leaves them out [built 2026-11-22,
  versioning-2: it drops the `manifold.debug` section with the names]. <!-- proof: test crates/patina/tests/publish_driver.rs::a_publish_with_strip_debug_ships_no_debug_section; test crates/patina-wasm/tests/src/ship_test.rs::strip_debug_takes_the_debug_section_too; test e2e/manifold/tests/freeze.rs::a_shipped_build_fails_with_its_lines -->

## Speed and cost

How criterion 4's cost items were fixed or accepted [perf/cost-items, built 2026-11-21;
each call below decided under the owner's delegation, with its alternative; numbers in
[performance.md](performance.md), "Criterion 4's cost items"]:
- **A client run loads what its body reads** (C07), the access summary a server run uses,
  and writes its client vars back only when the body writes one. <!-- proof: test e2e/manifold/tests/rope_load.rs::ropes_in_view -->
- **An asset setting is kept as its id until code reads it, per setting** (C05): a read
  turns it into its key once a run. The alternative: item values keeping their ids
  through compares (the end state), a representation change across the backend; it stays
  on the later list. <!-- proof: test crates/patina-db/tests/review_backend_predicted.rs::a_predicted_entry_resolves_its_asset_settings_on_both_machines -->
- **A kind of data's decoded entries are kept between runs, per `revision`** (C06), in a
  kept heap region a new revision drops. <!-- proof: test crates/patina-db/tests/questbook_run.rs::a_chapter_is_decoded_once_a_revision; test crates/patina-db/tests/quests_data.rs::a_kept_kinds_trait_values_are_decoded_once_a_revision; test crates/patina-ir/tests/kept_heap.rs::a_calls_heap_goes_around_the_kept_region -->
- **The write-back's compare goes eight bytes at a time, then four, then one** (C04); the
  four-byte step stays for the common 4- to 7-byte texts. Decoding and encoding a map
  whole is accepted until the engine writes a map per entry (E33): a lazy decode wins
  nothing while the engine hands the part whole. <!-- proof: test crates/patina-ir/tests/str_eq.rs::texts_are_equal_exactly_when_their_bytes_are; no-code the map decode cost is accepted as it is -->
- **The polish list** (C08): a negative literal in a loop's list is a literal; a frame
  cache and words out of the module stay the owner's "not now" and "later"; the byte
  items are accepted as bytes. <!-- proof: test crates/patina-db/tests/proofs_d_debugging.rs::a_negative_literal_in_a_loops_list_is_a_literal; no-code the rest is deferred -->
- **The engine's sixteen cost items** (E32-E47) are engine-side, asked. <!-- proof: no-code engine-side items asked of the engine -->

How criterion 4's speed items were measured and gated [perf/criterion-4, built
2026-11-21; each call decided under the owner's delegation, with its alternative; numbers
in [performance.md](performance.md), "Hot reload, compile tiers and calls between mods"]:
- **Hot reload is a release gate natively on the questbook and in the browser on the
  grapple and its rope**, the largest example each host runs. The alternative: one
  example both ways, which none is. <!-- proof: test e2e/manifold/tests/reload_load.rs::the_largest_example_is_live_within_a_second_of_a_save; test e2e/manifold/tests/browser_reload.rs::its_saves_are_live_in_the_browser_within_a_second -->
- **The gates hold the deterministic parts**: natively the build's and the reload step's
  medians (and the gates plus the watch's 500 ms under 1 s), in the browser the page's
  own work; every save is live within 1 s. The alternative: save-to-live at a tenth,
  impossible with the watch's 0-500 ms poll in it. <!-- proof: test e2e/manifold/tests/reload_load.rs::the_largest_example_is_live_within_a_second_of_a_save; test e2e/manifold/tests/browser_reload.rs::its_saves_are_live_in_the_browser_within_a_second -->
- **The native reload step is measured at its higher mode** (it takes about 35 or 49 ms,
  both in every run; cause not found), and **the browser's page work at the highest
  median of seven runs** (93 ms, a gate that catches a third, not a tenth). The
  alternatives: the lower mode, or the 15-save runs' 78 ms, which a measured run fails. <!-- proof: test e2e/manifold/tests/reload_load.rs::the_largest_example_is_live_within_a_second_of_a_save; no-code how the gate is measured is a choice -->
- **Winch is measured on Wasmtime 44** (the newest offline), beside Cranelift 44 as the
  check against the engine's 48; the two tiers are specced as the engine's ask, the
  file-system-woken code watch recommended first. Which tier ships is the owner's call. <!-- proof: test e2e/manifold/tests/compile_tiers.rs::what_compiling_each_example_costs; no-code which tier ships is a choice -->
- **One compile tier, Cranelift, for 1.0; the code watch wakes on the file system** [the
  owner, item 747, 2026-11-22; built in batch W, engine `dcfb453c23`]. The watch takes a
  save once its files have been still for 20 ms and looks every 500 ms only where no
  file-system watcher starts; the questbook's save to live went from about 470 ms to
  about 78 ms. The alternatives: Winch while editing and Cranelift at publish (about
  14 ms off a save, a second compile path to test), or the 500 ms poll. <!-- proof: test e2e/manifold/tests/compile_tiers.rs::what_compiling_each_example_costs; test e2e/manifold/tests/reload_load.rs::the_largest_example_is_live_within_a_second_of_a_save -->
- **Calls between mods are measured in the browser through a trait**, since browser
  singleplayer never tells baked server mods of the player's join; the direct way is
  measured natively. The bench page is canary-web with the mods baked. <!-- proof: test e2e/manifold/tests/call_costs.rs::what_a_call_between_mods_costs_natively; test e2e/manifold/tests/proofs_r7_e_browser_calls.rs::what_a_call_through_a_trait_costs_in_the_browser -->

## Still open

Decided by the owner, 2026-11-21, from the decide-or-cut memo (`specs/decide-or-cut-memo.md`
in the review notes), the four items this list held:
- **Senses from scripts: deferred past 1.0, nothing reserved.** The engine's AI-hooks design
  declined script sensors, a creature's `on every` timer with `brain.remember` already does
  the job, and adding one later is a new brain-file variant that old files and saves survive. <!-- proof: no-code senses from scripts are deferred past 1.0 -->
- **Gizmos for brushes and blocks: deferred with the Studio; P0945 stays an error for both.**
  Component gizmos already wait for the Studio's host, and what a block's handle may set (its
  settings are its type's, its properties state, which handles never set) is decided once that
  host exists. <!-- proof: error P0945; no-code gizmos are deferred with the Studio -->
- **A `pub fn` that limits its callers: `internal fn`, built for 1.0, before base publishes.**
  `internal` is a word only before `fn`: the function is callable by every component of its own
  mod and by the host, by no other mod, and is left off the published interface (the engine's
  `callers` list on a function, empty for the own mod, checked beside `[deps]`; an error where a
  dependent names one; a limit added to a released `pub fn` graded breaking). Base ships a
  `pub fn` any dependent could forge quest progress with (`Happenings.tell`), and closing it
  after base publishes would be a breaking release. Naming other mods in the list is deferred
  past 1.0; the list's shape makes it additive. (The compiler's half is built since
  `lang/internal-fn`, batch P: the parse, the surface, P0230 where a dependent calls one, the
  declarations' `callers`, gated on the engine's `internal_fns`; the engine's half landed in
  bulk-18, batch Q2, whose crossmod e2e proves another mod's call refused.) <!-- proof: test crates/patina-db/tests/internal_fn.rs::its_own_mod_calls_it_and_the_surface_names_it_only; test crates/patina-db/tests/internal_fn.rs::a_dependent_that_names_it_is_p0230; test crates/patina-db/tests/internal_fn.rs::a_traits_function_cant_be_internal; test crates/patina-db/tests/internal_fn.rs::it_is_declared_with_its_own_mod_as_its_caller_where_the_engine_reads_callers; test crates/patina-sema/tests/src/grade_test.rs::a_pub_fn_made_internal_is_gone_and_an_internal_one_added_is_nothing; test crates/patina-syntax/tests/review_grammar.rs::internal_is_a_keyword_only_before_fn; error P0230; no-code naming other mods as callers is deferred -->
- **Conveyors: cut from Patina 1.0, moved to the engine and base backlog.** No engine moves
  things on a surface yet (the solver's tangent velocity waits for Daedalus C and F); a
  conveyor is then a `base:conveyor` block as a data key, not a `pub` script type. Example
  09's conveyor no longer says the engine moves things on it. <!-- proof: no-code conveyors are cut from 1.0 -->

Decided by the owner, 2026-11-22 (item 683), the one item left:
- **Base's `Burnable`, `Freezable` and `Powered` functions, final at base-logic 0.3.0.**
  A trait's shape is part of every offerer's key, so these are fixed before base publishes.
  base-logic has no `Wet` trait, so nothing of another mod could put a fire out or melt ice
  with the 0.2 shapes: `Burnable` gains `extinguish() acts` and `Freezable` `thaw() acts`,
  both required (no default; every offerer says what it means). `Burnable` is
  `ignite(duration: time) acts`, `extinguish() acts`, `is_burning() -> bool => false`,
  `event extinguished()`; `Freezable` is `freeze(duration: time) acts`, `thaw() acts`,
  `is_frozen() -> bool => false`, `event thawed()`. `Powered` stays as built:
  `power(on: bool) acts`, `is_powered() -> bool => false`, `event power_changed(on: bool)`;
  a power level would be a trait of its own. A breaking release: base-logic 0.3.0, its
  dependents on `^0.3` (perf-opt-1, batch W).
  Found using them from a game (base-lib-5, 2026-12-04): `on` is a word of the language,
  so an offerer writes `fn power(on state: bool)` (P0225); and this compiler gave a
  trait's event no values on the component offering it, so `power_changed(on:)` couldn't
  be raised with its value (a compiler fix, not a change of shape; fixed 2026-12-04 on
  `lang/traits`: a trait's event carries the values the trait declares, above). <!-- proof: test e2e/manifold/tests/base_traits.rs::a_game_lights_and_puts_out_what_any_mod_says_can_burn; test e2e/manifold/tests/base_traits.rs::a_game_switches_what_any_mod_says_runs_on_power; test crates/patina-db/tests/freeze.rs::a_traits_event_is_the_offerers_to_raise; error P0225; test e2e/manifold/tests/proofs_r7_e_thaw.rs::a_game_thaws_what_any_mod_says_can_freeze -->

Where this record and the compiler disagreed, found writing the language reference
(reference-1, 2026-11-20, against `a66a36c`; rechecked at batch G): the stale lines here
are corrected to the compiler; the compiler's wrong words and quick fixes, the codes that
never came first (P0470, P0471, P0812) and its defect (P0990 on an `Entity` success
matched or bound by `if let`) are fixed (fix/reference-contradictions, 2026-11-20). What
is decided here and refused by the compiler is a rule still to build, marked "not built
yet" beside its decision: `pub var`'s opt-out inside its mod; `.Component?`; reading
another component's var; a
distance, a speed or a rate in text (built 2026-12-04, text-areas; a bool never goes in text, and a
time of day is the same for every reader, the owner's decisions of 2026-12-04); `import`,
`item`; running an optional dependency's `if mod` (the engine's E2); a block's
trait function that `fails`; a mod's type named like an engine enum whose cases carry
values; `with Brain` against the engine; qualifying a clashing name; a narrower
type on a mod's own event; another entity's waiting function, and another mod's
started or raced. Times in ticks outside a block timer, listed here until 2026-12-05,
are a decided refusal (P0902; blocks-1b: ticks are taken only in a block timer's
interval). Functions and constants outside a component,
open here until 2026-12-02, are decided and built (D4, under "Functions and constants at the
top of a file").
