# Design decisions

The language's decisions: each rule of Patina that holds on every host, with the reason
it was chosen where one was recorded. Most were settled by working an example script
through; the ID in brackets is the decision's number in the design sketchbook, and a
date says when the owner, or an agent under the owner's delegation, decided it. A
host's own decisions (its words, its engine, its tools) are in its documentation:
Manifold's are in
[patina-manifold](https://github.com/Manifold-Game/patina-manifold/blob/HEAD/docs/decisions.md).
The [language reference](reference/README.md) says what the rules are today; this page
says why.

Each entry names what shows it is built, in a comment the rendered page doesn't show
(`<!-- proof: … -->`). [decision-proofs.md](decision-proofs.md) counts them, and the
toy host's `decisions` test checks every one.

## Files and names

- Files end in `.pta` [D8]. <!-- proof: conformance conformance/core/hello.pta -->
- Types and units are Capitalized; values, fields and functions are lowercase, and the
  compiler enforces it [C8]. In full: types, enums, structs, traits, conserved kinds and
  units are Capitalized; cases, fields, functions, parameters, locals, `needs` names and
  events are lowercase [decided under the owner's delegation, 2026-11-13]. <!-- proof: error P0401; error P0405 -->
- A mod's own type may take the name of one of the host's types: inside the mod the
  mod's type wins, and the host's is reached with the host's qualifier, its profile's
  `host` word (`toy.Clock`, Manifold's `engine.Aim`), wherever a type is written, in a
  struct's build and in what a struct offers. The host's struct and the mod's are two
  types even with the same fields, and a message that must name both says whose each
  is. Only the language's own words stay reserved (P0404). This replaced a rule under
  which any name a host gained could break a mod that was fine the day before [decided
  under the owner's delegation, 2026-11-14; the qualifier the owner's decision,
  2026-12-04; enums, structs and traits built 2026-12-05; handle types 2026-12-08]. <!-- proof: error P0404; conformance conformance/core/host_type_name.pta -->
- A function cannot be named like an event its unit handles [decided under the owner's
  delegation, 2026-11-13]. <!-- proof: error P0416 -->
- A name that code reads bare (a local, a setting, a var, a function, a `needs` name, an
  event, a type) cannot be a keyword. A parameter, a field and an enum case can be any
  word: they are labels, or written after a `.` [decided under the owner's delegation,
  2026-11-13]. <!-- proof: error P0101; test crates/patina-syntax/tests/review_names.rs::sy12_a_keyword_cannot_be_a_name_that_is_read_bare; test crates/patina-syntax/tests/review_names.rs::sy12_labels_fields_and_cases_may_be_any_word -->
- A function's parameter whose label is a keyword takes a second word, the name its body
  reads: `fn hold(for length: time)` is called `hold(for: 2s)`, and its body reads
  `length`. A keyword label without one is an error at the parameter (P0225) [decided by
  the owner, 2026-11-20]. <!-- proof: test crates/patina-syntax/tests/review_names.rs::a_keyword_label_takes_a_name_for_the_body; error P0225 -->
- Code may nest 256 levels. A level is an expression, a block or an `else` branch around
  a piece of code, so each operator of a chain counts, and an interpolation counts on
  from the text it is in. Deeper code is one error at the place it goes too deep, P0102
  [decided under the owner's delegation, 2026-11-11; what a level is, 2026-11-12; its
  own code, 2026-11-21]. <!-- proof: test crates/patina-syntax/tests/review_nesting.rs::where_the_limit_falls; test crates/patina-syntax/tests/review_nesting.rs::the_error_is_at_the_place_it_goes_too_deep; error P0102 -->
- Every host runs the compiler on 16 MiB of stack (`patina_syntax::COMPILER_STACK`): a
  command line and a language server on a thread of that size, a wasm build of the
  compiler linked with it. Each stage (the parser, the checker, lowering, the backend's
  link, a drop) may use a quarter of it on the deepest code the language allows, in a
  debug build, which a test measures for every stage and shape (`crates/patina-depth`).
  The nesting limit stays the bound; the stack is sized to it. Not chosen: a lower limit
  (it would change the decided 256 and still break as levels grow dearer), and making
  the deep passes iterative (a large rewrite every later feature would pay for, with the
  depth already bounded) [decided under the owner's delegation, 2026-11-21]. <!-- proof: test crates/patina-depth/tests/every_stage.rs::every_stage_fits_its_share_of_the_stack_at_the_limit -->
- A line that starts with `.` or `?.` continues the line above. When `x.case` fails on a
  line that began with `.`, the error says so and offers `Enum.case` [decided by the
  owner, 2026-11-11]. <!-- proof: test crates/patina-syntax/tests/src/lex_test.rs::newlines_end_statements_unless_the_line_continues; test crates/patina-syntax/tests/review_slips.rs::sy11_an_optional_chain_may_start_a_line -->
- Imports use `import`, which leaves `use` free for a host's words (Manifold has a `use`
  event). <!-- proof: no-code why `use` is not the word; test crates/patina-syntax/tests/surface_syntax.rs::an_import_names_a_mod_and_one_of_its_names -->
- A mod is one namespace across its files. Its dependencies' `pub` names are visible
  bare too; the mod's own names win, so adding a dependency never changes existing code.
  A name two dependencies share is an error where it is used (P0609), fixed by
  qualifying (`belts.Conveyor`) or importing (`import belts.Conveyor as Belt`); that
  holds for types too, which the mod keeps in a table naming each by its own mod. A mod
  the build doesn't depend on is unknown (P0608). The host's built-in names are always
  visible, and mod names are reserved in the code that can name them: a name read bare
  is never the mod's own name nor a dependency's (P0232); a field, a case and a label
  may be any word [X1]. A mod whose id has a `-` is named in code with `_` there
  (`import base_logic.Zone`), and an id with `_` and one with `-` that code writes alike
  are an error where named, naming both (P0609) [the owner's decisions, 2026-12-04 and
  2026-12-05]. A conserved amount is named so too: two mods' `Coins` are two amounts,
  and neither is handed where the other is wanted. <!-- proof: error P0609; error P0608; error P0232; conformance conformance/mods/stocks_same_name.pta; test crates/patina-toy/tests/stock_names.rs::one_mods_stock_is_not_anothers -->

## Units and their members

- `let` is a setting: code reads it but can't change it (P0323). `var` is state: it
  changes while the program runs, and a host may keep it. How a setting is tuned (an
  inspector, data) is the host's. <!-- proof: conformance conformance/core/settings.pta; error P0323 -->
- A member is used by its bare name. A local or parameter may not reuse a member's name,
  so there is never any ambiguity; neither may a loop's name or an `if let` name [the
  last two decided under the owner's delegation, 2026-11-13]. `self` only passes the
  whole unit: `self.clicks`, read, changed or called, is P0204, and so is `self` in code
  with no unit of its own (a top-level function) [built 2026-12-05]. <!-- proof: error P0202; error P0204; error P0201; conformance conformance/core/self_as_trait.pta -->
- `var`s can be read anywhere, but only their own unit changes them, through `pub fn`.
  `pub var` opts out [C3]: any unit of its mod changes it, through a function the
  compiler makes for it, so the var's layout stays its unit's own. <!-- proof: error P0213 -->

## Events and functions

- One event concept: `event` declares, `emit` fires, `on` reacts. A host's events are
  ordinary events. <!-- proof: conformance conformance/core/events.pta -->
- `emit` never runs handlers inside the call. They run after the emitting run, each as
  a run of its own, so no handler sees half of another run, and a failed run's events are
  dropped with the rest of it [D4]. <!-- proof: conformance conformance/core/events.pta -->
- A handler that faults undoes its own run alone. What raised the event is kept, the
  event's other handlers still run, in every mod that hears it, and the fault names the
  handler [D4]. <!-- proof: conformance conformance/core/handler_faults_alone.pta; conformance conformance/mods/handler_faults_alone.pta -->
- A handler whose code waits runs as a task its event starts, owned by its unit, as
  `start` of a function holding its body would: its first lines run in a run of their
  own when the host next resumes paused calls. Paused, it is a paused call like any
  other [decided under the owner's delegation, 2026-11-11]. <!-- proof: conformance conformance/core/wait_event.pta -->
- An event a unit emits reaches handlers in its own mod, and handlers in other mods only
  when it is a `pub event`, since across mods only `pub` things exist (X4) [decided under
  the owner's delegation, 2026-11-10]. <!-- proof: test crates/patina-toy/tests/mods_and_files.rs::another_mod_finds_a_pub_event_and_not_a_private_one; conformance conformance/core/events.pta -->
- Event parameters are matched by position. The name is the handler's; an optional type
  filters, and the most specific handler runs, none if nothing fits. A value of the
  mod's own events narrows as a host event's does [built 2026-12-05]. <!-- proof: error P0503 -->
- Handlers filter by type only; there is no `where` on handlers. A value condition is
  the handler's first line (`if !… { return }`), which keeps "the most specific handler
  runs" well defined [O3]. <!-- proof: no-code there is no `where` on a handler to test -->
- Arguments: the first is bare and the rest are labelled. Functions are named so the
  first argument is obvious. Any word can be a label (`for: 5s`). The first may say its
  parameter's name when that reads better; any other label on it is a mistake [decided
  under the owner's delegation, 2026-11-11]. A function that takes a list of the same
  thing (`fn min(values: ..int)`) takes its arguments bare [C12]. A labelled argument
  binds by its label, so a call or a struct may leave out any parameter or field that
  has a default [D61.5; decided by the owner, 2026-11-20]. A parameter's default is a
  value written out, filled in at the call. <!-- proof: conformance conformance/core/functions.pta; test crates/patina-syntax/tests/review_names.rs::sy12_labels_fields_and_cases_may_be_any_word -->
- A call with three or more labelled arguments keeps the form its author wrote, on one
  line or one argument per line, up to the line width (100 characters of code). Past the
  width it always goes one per line [decided by the owner, 2026-11-21]. The formatter
  reads one argument per line when any argument or the `)` starts a line. A language
  server gives labels as their own semantic tokens (`label`). <!-- proof: test crates/patina-syntax/tests/format_rules.rs::r1_three_labels_on_one_line_stay_there; test crates/patina-syntax/tests/format_rules.rs::r1_past_the_width_goes_one_per_line; test crates/patina-syntax/tests/format_rules.rs::r1_a_line_break_after_the_paren_means_one_per_line -->
- Early exit is `if … { return }`. There is no `guard`. <!-- proof: no-code there is no `guard` to test -->
- The two arrows have one meaning each. `->` points at a type: `fn spend(n: int) -> bool`.
  `=>` points at a value and reads as "gives": match arms, closures (`x => x.speed`, the
  parameter's type taken from the list) and one-line functions [T2]. <!-- proof: conformance conformance/core/functions.pta -->
- A one-line `=>` function is a body like any other: it is checked and run, and its
  value is the result [decided under the owner's delegation, 2026-11-11]. <!-- proof: conformance conformance/core/functions.pta -->
- Things are worked out left to right as written: operands, arguments, list items and a
  struct literal's fields. A value is what it was when it was worked out, so a later
  operand that changes a local does not change an earlier one. In `x op= e`, `e` is
  worked out first; then `x` is read and the operator applied, so `x` is never held
  across a call or a wait [decided under the owner's delegation, 2026-11-11]. <!-- proof: conformance conformance/core/order.pta -->
- A call onto another unit sees what the caller has done so far, and the caller sees what
  the call did, its changes to the caller's own unit included. A call that fails leaves
  both as they were before it [decided under the owner's delegation, 2026-11-13]. <!-- proof: test crates/patina-link/tests/generic_remote.rs::a_call_that_comes_back_to_the_callers_own_carrier_sees_and_keeps_its_changes -->

## Types and values

- Types are inferred from starting values but always enforced. Numbers are `int` and
  `float`. <!-- proof: conformance conformance/core/numbers.pta; error P0301 -->
- A `var`'s starting value, a setting's default and a struct field's default are values
  written out (P0409): a number with its unit, a string, a bool, `none` or an enum case.
  Anything worked out is set in code [recorded to match the compiler, 2026-11-20]. <!-- proof: error P0409 -->
- Operators are symbols: `!`, `&&`, `||`. <!-- proof: conformance conformance/core/numbers.pta -->
- Units are part of numbers: time `ms s min h d`, angle `deg rad turn`, distance `m cm`,
  and rates by division (`m/s`; an angle over a time, `180deg/s`, is a spin, written
  `spin` as a type [the owner's decision, 2026-12-04]). A bare `0` works for any unit. A
  host may add a unit of its own, as the toy's and Manifold's tick `t`, and say where it
  may stand; anywhere else it is P0902. <!-- proof: test crates/patina-syntax/tests/src/lex_test.rs::quantities_and_errors; error P0902 -->
- `2/s` is a rate: a number over a time is a rate, a number over a rate is a time, and a
  rate times a time is a number [decided under the owner's delegation, 2026-11-14]. Rates
  take any time unit (`30/min`, `5/h`, `5m/min`). <!-- proof: conformance conformance/core/rates.pta; error P0902 -->
- `+=`, `-=`, `*=` and `/=` exist; `++` and `--` don't [C6]. <!-- proof: test crates/patina-syntax/tests/src/lib_test.rs::rejected_syntax_is_refused -->
- `round(x)`, `floor(x)` and `ceil(x)` make a plain float a whole number; `round` takes
  halves away from zero, exactly, for every float. A quantity is made plain first
  (`round(t / 1s)`), and a value past the largest int saturates [decided under the
  owner's delegation, 2026-11-11]. <!-- proof: conformance conformance/core/rounding.pta -->
- `/` always divides exactly: `7 / 2` is 3.5. Whole-number division is `div` (`//` is a
  comment) and the remainder is `%`; both round down, towards minus infinity, so
  `-1 div 16` is -1 and `-1 % 16` is 15 and grid maths works at negative coordinates. A
  float never quietly becomes an int: the checker offers `div`, `round`, `floor` or
  `ceil`. Units carry through (`8min / 2` is `4min`, `30s / 10s` is `3.0`). There is no
  percent unit: fractions are plain decimals [B8]. <!-- proof: test crates/patina-ir/tests/opt.rs::a_power_of_two_is_a_shift_and_a_mask; error P0304 -->
- An int used where a float is wanted in arithmetic becomes that float. A quantity over
  or times a plain number keeps its unit (`t *= 2`); `t *= 2s` is an error. A whole
  number is accepted where a float or a quantity's `0` is wanted in a starting value, as
  in a body; negative literals work in every starting value, and the smallest int can be
  written [decided under the owner's delegation, 2026-11-11]. <!-- proof: conformance conformance/core/numbers.pta -->
- `int` arithmetic that overflows fails the run: `+`, `-`, `*`, `-x` and `div` past the
  largest or smallest int are a run failure like `div` by zero, the same in development
  and release builds and on every host. Silent wrapping would corrupt state quietly, and
  behaviour that differed between builds would break replays and determinism [decided
  under the owner's delegation, 2026-11-10]. <!-- proof: test crates/patina-ir/tests/overflow.rs::addition_faults_past_either_end; test crates/patina-ir/tests/overflow.rs::compound_assignment_and_negation_fault_too -->
- Assets are literals: `@ns:name`, for the hosts that declare assets. <!-- proof: test crates/patina-syntax/tests/marks_syntax.rs::an_asset_key_is_still_an_asset_and_a_bare_at_an_error -->
- `text` is for words people read: it is collected for translation, and `{count}`
  becomes a variable. `string` is internal and never translated [C11]. A float, a time
  and the other quantities go in text for the reader; a bool never does (P0328) [the
  owner's decision, 2026-12-04]. The core writes them the same on every host where the
  host doesn't write them for each reader; `print` takes a string [the audit's fixes,
  2026-12-08]. <!-- proof: conformance conformance/core/text_values.pta; error P0328 -->
- Text knows the escapes `\n`, `\t`, `\"`, `\\`, `\{`, `\}` and `\u{hex}`; any other is
  an error at the escape. A backslash never continues text onto the next line, and text
  that never closes on its line is one error. A `}` with nothing to close is text. Text
  inside `{…}` is a literal of its own with the same rules [decided under the owner's
  delegation, 2026-11-11; the last two, 2026-11-12]. <!-- proof: test crates/patina-syntax/tests/review_strings.rs::sy5_the_known_escapes_give_their_characters; test crates/patina-syntax/tests/review_strings.rs::sy5_an_unknown_escape_is_an_error_at_the_escape; test crates/patina-syntax/tests/review_strings.rs::sy9_a_backslash_never_carries_text_onto_the_next_line; test crates/patina-syntax/tests/review_strings.rs::text_with_no_closing_quote_is_one_error_at_the_quote; test crates/patina-syntax/tests/review_strings.rs::sy8_the_end_of_a_literal_and_of_each_interpolation; test crates/patina-syntax/tests/review_strings.rs::sy5_escapes_are_checked_wherever_a_string_stands -->
- "Maybe nothing" is `Type?` with `none`, `if let`, `?.` and `??`. An optional chain
  gives an optional, the members after a `?.` go on in the chain, and a member that is
  optional itself is not wrapped again [F11; decided 2026-12-04]. <!-- proof: test crates/patina-ir/tests/optional_vars.rs::optional_vars_are_written_and_read; test crates/patina-ir/tests/optional_chains.rs::an_optional_chain_gives_an_optional_and_goes_on_to_its_end; test crates/patina-ir/tests/optional_chains.rs::what_a_chain_does_not_take -->
- A member of an optional used as if it were there is one error (P0329) for every kind of
  optional, and each `T?` knows why it might be none, so the message can say it. An
  optional in arithmetic is P0311, and one given where a plain value is wanted P0301;
  `?.` on a value always there is P0327 [decided under the owner's delegation,
  2026-11-14; the codes corrected to the compiler, 2026-11-20]. <!-- proof: test crates/patina-ir/tests/strings.rs::a_split_list_keeps_the_list_rules; error P0329; error P0327; error P0311 -->
- Every type has an optional, plain values included (`int?`, `time?`): a value where a
  `T?` is wanted is there, and `if let`, `??` (with a value, `return` or `fail`) and `?.`
  read one. Underneath, a `T?` whose `T` has a value it never takes (a task's id 0, an
  enum's -1) is carried as a `T`; any other carries whether it is there first [decided
  under the owner's delegation, 2026-11-11 and 2026-11-13]. A struct's field may be
  optional wherever the struct is kept [the audit's fixes, 2026-12-08]. <!-- proof: conformance conformance/core/optionals.pta; conformance conformance/core/struct_fields.pta; test crates/patina-ir/tests/optional_vars.rs::optional_vars_are_written_and_read -->
- `a ?? b ?? c` is the first of them there is, read as `a ?? (b ?? c)`: `b` may be missing
  or fail as `a` may, and each is worked out only when the ones before it gave nothing
  [the audit's fixes, 2026-12-28]. <!-- proof: conformance conformance/core/or_else_chain.pta -->
- `match` uses `=>`, `none =>` and `else =>`. Matching on a name narrows it in each arm.
  `match` can produce a value. The formatter aligns a run of arms' arrows, `else =>`
  included; an arm much wider than the others starts a new run, as gofmt does: two arms
  in a row whose patterns are both at most 20 characters align, otherwise an arm 2.5
  times the run's width, or a 2.5th of it, starts a run. If any arm needs braces, every
  arm gets them [decided by the owner, 2026-11-21]. `_` only skips a value. <!-- proof: test crates/patina-ir/tests/match_full.rs::none_is_an_arm_of_a_value_that_may_be_none; test crates/patina-syntax/tests/format_rules.rs::r2_arrows_line_up; test crates/patina-syntax/tests/format_rules.rs::r2_a_much_wider_arm_starts_a_new_run; test crates/patina-syntax/tests/format_rules.rs::r2_patterns_up_to_twenty_wide_always_align; test crates/patina-syntax/tests/format_rules.rs::r2_a_wider_arm_within_the_ratio_joins_the_run; test crates/patina-syntax/tests/format_rules.rs::r3_one_arm_with_statements_braces_them_all -->
- Every `match` covers every case, statements included; `else => {}` says the rest do
  nothing. Values without a fixed set of cases need `else`. A match on another mod's enum
  always needs `else`, so adding a case to a `pub enum` is a compatible change [O1]. <!-- proof: test crates/patina-ir/tests/match_full.rs::what_a_match_in_full_refuses; error P0712; error P0715 -->
- Function bodies in `{ }` give their result with `return`; ending one with a bare value
  is an error. One-line functions use `=>`. An `if` or `match` used as a value gives each
  branch's last expression [O2]. A function that gives a value ends every path in
  `return` or `fail` [decided under the owner's delegation, 2026-11-13]. <!-- proof: error P0319 -->
- Value filters are a plain `if`, plus `where` on match arms. `where` is never allowed
  in type aliases. <!-- proof: test crates/patina-ir/tests/match_full.rs::a_where_on_a_success_arm_is_read; test crates/patina-ir/tests/match_full.rs::none_is_an_arm_of_a_value_that_may_be_none; test crates/patina-syntax/tests/gaps_parser.rs::where_is_never_part_of_a_type_alias -->
- Enum values are lowercase. `.countdown` is enough wherever the type is already known;
  the full name (`Phase.waiting`) is needed only where nothing says which enum. A
  language server gives enum values their own semantic tokens (`enumMember`) [M5]. <!-- proof: conformance conformance/core/enums.pta; error P0209 -->
- Enum cases can carry named values: `too_poor(need: int)`. You make one like a function
  call, with the first value bare and the rest labelled; a match gives the values in
  order, under names you choose: `.too_poor(need) =>`. `_` skips a value. Cases without
  values compare with `==`, beside cases that carry values too [A3]. <!-- proof: test crates/patina-ir/tests/fail_values.rs::a_cases_values_reach_the_arm_that_names_them; test crates/patina-ir/tests/match_full.rs::patterns_inside_a_cases_values_test_and_name_them; test crates/patina-ir/tests/optional_chains.rs::a_case_without_values_compares_beside_cases_with_values; test crates/patina-ir/tests/optional_chains.rs::a_case_with_values_and_two_values_still_do_not_compare -->
- `match` takes a case's values apart by position, and an arm may add `where`, take a
  case's values apart with patterns of their own, match literals (ints, bools and
  strings), and `none =>` matches a missing value. A float or a quantity isn't matched
  (compare with `if`). A name arm takes the rest, as `else` does. `where` on `else` or `_`
  is refused (P0717), and a pattern inside a case's value can't bind a unique value
  (P0719) [decided under the owner's delegation, 2026-11-14; decided by the owner,
  2026-11-20]. <!-- proof: test crates/patina-ir/tests/match_full.rs::literal_arms_take_their_values; test crates/patina-ir/tests/match_full.rs::patterns_inside_a_cases_values_test_and_name_them; test crates/patina-ir/tests/match_full.rs::what_a_match_in_full_refuses; error P0717; error P0903 -->
- A case's values may have defaults (`failed(reason: Fail = .other)`), so `.failed` is
  `.failed(.other)` [decided under the owner's delegation, 2026-11-16]. <!-- proof: conformance conformance/core/case_defaults.pta -->
- An enum value's `.name` is its case as people read it: `red` is "Red", `in_out` is
  "In out", with values in it or not [decided under the owner's delegation, 2026-11-11]. <!-- proof: conformance conformance/core/enum_names.pta -->

## Failure

- A function that can fail says so in its signature, and with what: `-> Item fails
  BuyError`, or `fails NotEnough` when it gives nothing back. The error is an ordinary
  enum. `fail .gone` stops the function with that reason [A1]. <!-- proof: conformance conformance/core/fails_handled.pta; test crates/patina-ir/tests/fail_values.rs::a_cases_values_reach_the_arm_that_names_them -->
- Callers must handle a failure; dropping the result is an error. There are three ways:
  `match` every case (the success is a type arm), `??` as "or else" (`?? return`,
  `?? fail .other`), and `try`, which passes the failure up unchanged. `if let` takes the
  success alone, checked as the `match` it means [built 2026-11-16]. <!-- proof: conformance conformance/core/fails_match.pta; conformance conformance/core/mistakes/unhandled_failure.pta; test crates/patina-ir/tests/fail_values.rs::a_cases_values_reach_the_arm_that_names_them; test crates/patina-ir/tests/fail_values.rs::or_else_drops_what_a_failure_carries; error P0703 -->
- Use `Type?` when there's nothing to explain, and `fails` when the reasons differ.
  Event handlers can't fail; they handle failures themselves. <!-- proof: conformance conformance/core/mistakes/handler_fails.pta -->
- Every host call's answer is read: a refusal fails the run at the line, with what was
  refused and the host's reason. A host may declare an answer that is no refusal, and
  then the call returns normally [decided under the owner's delegation, 2026-11-10 and
  2026-11-13]. A host's member that may refuse says so (`"refuses": true`), its function
  answering a `result` whose error is the host's reason [stage 24, 2026-12-08]. <!-- proof: conformance conformance/core/refused.pta; test crates/patina-link/tests/generic_limits.rs::a_refusing_member_answers_a_result_with_a_reason -->
- Write failing functions check-first. It is reliable, because nothing runs between a
  check and the action [A2]. <!-- proof: no-code a way of writing code -->
- Undoing is the safety net. A function that fails leaves no trace: its changes, and those
  of everything it called, are undone, started tasks included. A failure that is handled
  undoes the failed call together with the work of its arguments: the arguments and the
  call are one nested run, undone together, however the failure is handled [decided by
  the owner, 2026-11-16; amends A2]. A run stopped by fuel metering is undone back to its
  last `wait`, and a paused call whose stretch fails is cancelled at that wait, so its
  `defer`s run [accepted 2026-11-10]. Every change to a map a var holds is undone with
  the rest, a value put in place of a key's included: the frames a failed call puts back
  name the map's rows as they were, since a nested run marks its maps' rows read and a
  change inside it is made in new rows. A host's call that can fail puts the frames
  back the same way when the work of its arguments is undone with it [fixed
  2026-12-13]. <!-- proof: conformance conformance/core/fail_undoes.pta; conformance conformance/core/fail_drops_task.pta; conformance conformance/net/carrier_fails.pta; conformance conformance/core/map_replace_undone.pta; test crates/patina-ir/tests/proofs_kept.rs::a_failed_host_call_undoes_the_work_of_its_arguments -->
- A function that can fail can't `wait`, so its half-done state is never seen. <!-- proof: error P0807 -->
- A fault while running, such as a value that must be there and isn't, fails the run
  and is reported with its file, its line and its reason. A data-only host hears it
  through `guest.fault` before the run traps [the host member decided under the owner's
  delegation, 2026-12-08]. <!-- proof: conformance conformance/core/fault.pta; conformance conformance/mods/fault_after_call.pta -->

## Waits and tasks

- `wait 7s` pauses only that code. Nothing else runs between two of your lines, so there
  are no races, and no `async` is needed. Waits use the host's clock, and pausing it
  pauses them [M2]. Code that schedules a later call instead (`after(7s, then: f)`) is
  refused with the reason: code waits where it stands (P0861) [decided by the owner,
  2026-11-20]. <!-- proof: conformance conformance/core/wait_time.pta; error P0861; error P0902 -->
- A paused call waits with its owner. While the owner is away nothing of it runs and
  time goes on; going away cancels nothing, so no `defer` runs. Back after its time, the
  call wakes once and doesn't catch up: its next wait counts from then. An event raised
  while it was away isn't seen. `on every` keeps its place in its interval and never runs
  twice to make up [accepted 2026-11-10]. <!-- proof: conformance conformance/core/away.pta; test crates/patina-ir/tests/proofs_kept.rs::an_owner_away_and_back_wakes_its_call_once_and_its_next_wait_counts_from_then -->
- `on every` takes a time (`2s`, `1 / rate`) or a count of the host's ticks (`4t`), from
  literals, settings, `*` and `/`. The core works out its length and tells the host,
  whose clock it runs on: a host that steps in ticks runs it every whole count of ticks
  nearest that length, at least one, so `on every 1s` runs every tenth tick on the toy
  [decided under the owner's delegation, 2026-12-08]. <!-- proof: conformance conformance/core/every.pta -->
- Calling a function that waits makes the caller wait. `start f()` runs it alongside
  instead and returns a `Task` you can keep and `cancel()`. A unit's tasks stop when it
  goes away [M3]. Starting a function that doesn't wait is an error, since it would be
  the same as calling it [decided under the owner's delegation, 2026-11-11]. <!-- proof: conformance conformance/core/tasks.pta; test crates/patina-link/tests/generic_tasks.rs::a_started_task_runs_until_cancelled; error P0813 -->
- A call that waits may be nested 32 deep; the call that would make a 33rd frame fails
  at that call [decided under the owner's delegation, 2026-11-13]. <!-- proof: conformance conformance/core/deep_waits.pta -->
- `wait until condition` pauses until the condition is true. It checks the condition
  first and doesn't pause when it already holds. A backend rechecks it only when
  something it reads changes where it can tell, and once a tick otherwise [T6; decided
  under the owner's delegation, 2026-11-11]. <!-- proof: test crates/patina-ir/tests/proofs_b_time.rs::a_wait_until_that_already_holds_does_not_pause -->
- `wait e` waits for an event and gives back its values: one as itself, several as
  named fields. If the thing being waited on goes away, the wait ends with `none`; a
  wait on an event that can't fail to come (the unit's own) is not optional. An event
  raised before the wait began is not seen. <!-- proof: conformance conformance/core/wait_event.pta; conformance conformance/core/wait_fired.pta; conformance conformance/net/carrier_event.pta; test crates/patina-link/tests/generic_tasks.rs::a_wait_for_an_event_wakes_when_it_is_raised_across_saves -->
- `at_most: 2min` sets a time limit: `wait until` then gives `true` if the condition came
  true, and an event wait gives `none` if time ran out. `at_most:` works on `wait until`
  and an event wait only; a time, a call or a `wait first` races a time arm instead
  (P0908). <!-- proof: error P0908 -->
- `??` after a wait applies to what the wait gives, in every form: `let hit = wait
  landed ?? return`, `wait until a ?? b`, `wait x, at_most: 5s ?? return`. `wait
  (cooldown ?? 1s)` writes the other meaning. `try x ?? y` is read the same way, as
  `(try x) ?? y` [decided by the owner, 2026-11-20]. <!-- proof: test crates/patina-syntax/tests/review_grammar.rs::or_else_after_a_wait_is_what_the_wait_gives; test crates/patina-syntax/tests/proofs_b_syntax.rs::try_then_or_else_is_read_as_the_try_first -->
- `wait first { … }` waits for whichever arm happens first: an event (its arm binds none
  of its values), `until` a condition, a time, or a call to a function that waits. The
  winning arm gives the value; the others are cancelled as with `cancel()`, so their
  `defer`s run. Ties go to the first arm listed, and an arm that already holds wins
  before any call arm starts [O4; decided under the owner's delegation, 2026-11-13]. A
  `wait first` that wakes late finds every time arm whose time passed has happened, and
  the first written wins [decided 2026-11-20]. A race checks every tick when one of its
  calls waits on something other than time. <!-- proof: conformance conformance/core/wait_first.pta; test crates/patina-link/tests/generic_tasks.rs::wait_first_takes_the_arm_that_ends_first; test crates/patina-ir/tests/proofs_b_time.rs::a_race_over_a_call_that_waits_until_checks_every_tick -->
- Paused calls are kept with the host's state. An edit that leaves a function's waits and
  locals alone continues paused calls in the new code; any other edit lets them finish
  on the old version, or a host that can't keep the old version drops them [M4]. <!-- proof: conformance conformance/core/swap_paused.pta; test crates/patina-link/tests/generic_instance_tasks.rs::a_paused_call_whose_place_moved_is_dropped_and_the_vars_kept -->
- A wait is named by what it says: `wait 7s`, a `wait first` by what its arms wait for,
  or the call of a function that waits. Waits that say the same thing in one function
  are a group, and a wait's id is made of its function, what it says, its place in its
  group and the group's size. Its layout names the locals it keeps and spells each
  one's type by name. Edits to other lines and a newer compiler keep every id and
  layout; changing what a wait says or keeps, or adding or removing a wait of a group,
  is an edit to it. Two waits of one function that come out with one id stop the build
  [decided under the owner's delegation, 2026-11-11 and 2026-11-13]. <!-- proof: test crates/patina-db/tests/proofs_b_waits.rs::two_waits_of_one_function_with_one_id_stop_the_build -->
- A resumed call whose saved frame matches none of its function's waits fails the run;
  it never runs from the function's first line. A task cancelled before its first lines
  run never runs them [decided under the owner's delegation, 2026-11-11]. <!-- proof: test crates/patina-ir/tests/proofs_kept.rs::a_frame_that_matches_no_wait_fails_the_run_and_never_runs_the_first_line; conformance conformance/core/cancel_first.pta -->
- A wait stands on a line of its own: a statement, or a `let`, assignment or `return`
  value (`let winner = wait first { … }`), anywhere in blocks, or at the top of an arm
  of a `match` or `wait first` that is itself such a statement; never inside an
  expression. A `defer` can't wait, and a function that can fail can't [decided under
  the owner's delegation, 2026-11-11 and 2026-11-13]. <!-- proof: error P0805; error P0807 -->

## Structs

- `struct Pos { x: int, y: int }` is plain data attached to nothing. A `,` or the end of
  the line parts fields, as it parts enum cases [A4; the owner's decision, 2026-12-04].
  Fields may have defaults, each a value written out (P0409) [decided by the owner,
  2026-11-20]. <!-- proof: conformance conformance/core/structs.pta; test crates/patina-syntax/tests/names_syntax.rs::struct_fields_on_one_line_are_parted_by_commas; error P0409 -->
- A struct is built by labelling every field: `Listing(seller: who, item, price)`. A
  variable with the field's name is written once. This is a deliberate exception to the
  label rule, because look-alike fields would otherwise swap silently. <!-- proof: conformance conformance/core/structs.pta; error P0430 -->
- Structs are values. A struct holding something unique is unique too. `==` compares
  every field. A struct is kept as part of whatever holds it, and a struct setting's
  default is written out, each field labelled, its fields of the kinds a setting holds
  (P0418) [the owner's decision, 2026-12-05]. <!-- proof: error P0418 -->
- A struct's functions read its fields by their bare names, and the whole value as
  `self`; they compute only: they may read anything and change nothing. Failing is an
  answer, not a change; `random` is a change [decided under the owner's delegation,
  2026-11-16]. The one exception is a trait function declared `acts`, which may change
  the world, runs inside the caller's run and is undone with it [decided by the owner,
  2026-11-16]. A struct is carried as its fields' values, one after another, never by
  reference, so a struct can't hold itself [decided under the owner's delegation,
  2026-11-11]. <!-- proof: error P0491 -->
- A struct is a shape known when you write the code. A map is a collection whose keys
  come from the program. <!-- proof: no-code a way of choosing a type -->

## Unique values and conserved amounts

- A unique value can't be copied, only handed over, and using it afterwards is an error
  (P0721). A host marks its own unique types, and code marks a struct `unique` (Manifold's
  `unique struct`, the toy's `sole struct`). A struct that holds a unique value is unique
  too [A6]. <!-- proof: conformance conformance/core/sole.pta; conformance conformance/core/mistakes/sole_used_twice.pta; error P0721 -->
- A unique value can't vanish either. It must be handed on or destroyed with
  `destroy()`, so it is conserved unless code says otherwise. Leaving one unspent at the
  end of a run is a compile error. <!-- proof: error P0706 -->
- Reading parts of a unique value is always fine. Reading one out of a list or map gives
  a read-only look; `remove` takes it out so it can be handed over. <!-- proof: error P0720 -->
- A value given away in only one branch counts as "might be gone" afterwards. <!-- proof: error P0722 -->
- A conserved amount is unique, keeps its total through `split` and `merge`, and only
  appears through `mint` and disappears through `burn`, each with a reason, and is never
  `destroy`ed (P0727). An amount's `mint` takes any `string` reason; the mint of a host's
  unique layout takes fixed text (P0467) [B7, corrected to the compiler, 2026-11-20].
  Amounts compare with plain numbers (`vault == 10`) but never do arithmetic, and are
  whole numbers. Conserved values are the core's, not a host operation; a host declares
  which kinds it keeps [A9, O7; the core's since 2026-12-06].
  <!-- proof: error P0983; conformance conformance/core/stocks.pta; error P0727 -->
- `split` of a value the run holds can't fail: asking for more than it holds fails the
  run at the line, with both numbers. `split` of a `var` keeps `fails` [decided by the
  owner, 2026-11-15]. <!-- proof: test crates/patina-ir/tests/proofs_kept.rs::a_runs_split_of_more_than_it_holds_fails_the_run_with_both_numbers; conformance conformance/core/split_too_much.pta; error P0703 -->
- None of an amount is a value of its own: a split of 0 gives it at once, and a merge or
  burn of it does nothing [decided under the owner's delegation, 2026-11-15]. <!-- proof: test crates/patina-ir/tests/proofs_kept.rs::an_amount_of_nothing_splits_merges_and_burns_to_no_change -->
- A function's parameter of a unique type takes what it is given, always: the body must
  hand it on, on every path, or it "would vanish". The mode is never worked out from the
  body, since then editing a `pub fn`'s body could change what another mod compiled
  against [decided under the owner's delegation, 2026-11-15]. <!-- proof: error P0706; error P0918 -->
- A unique value the run holds can't be held across a `wait` (P0724): a wait ends the
  run. A unique part of a struct is named by its path (`sold.item`), each place once. A
  value never handed on "would vanish here" at the first statement after the last one
  that names it, where nothing can hand it on any more [decided under the owner's
  delegation, 2026-11-15]. <!-- proof: error P0724 -->
- A unique struct is held as an amount is: a copy is P0721, and one never handed on
  "would vanish here". `destroy()` spends one; a struct holding a counted unique value
  isn't destroyed (P0727), and a unique struct isn't kept in a plain `var` (P0407),
  since nothing takes it out of one. It is kept in flight and in a map's entry. <!-- proof: conformance conformance/core/sole_kept.pta; error P0721; error P0407 -->
- An enum with a unique value in a case is unique too. A match takes the value out of
  its case, so the arm names it and hands it on; no list and no var holds such an enum
  (P0906, P0407). <!-- proof: conformance conformance/core/sole_flows.pta; conformance conformance/core/mistakes/sole_case_twice.pta; conformance conformance/core/mistakes/sole_case_unnamed.pta; conformance conformance/core/mistakes/sole_case_listed.pta; conformance conformance/core/mistakes/sole_case_kept.pta -->
- A `defer` is followed on each way out of its block, after what the code there handed
  over: it may be where a value goes, and can't use one that is gone. <!-- proof: conformance conformance/core/sole_flows.pta; conformance conformance/core/mistakes/sole_defer_twice.pta; conformance conformance/core/mistakes/sole_defer_lost.pta -->
- The right side of `&&` and `||` may not run, so a value handed over only there might
  vanish (P0706). An arm's `where` tests and hands nothing over (P0725), and `k?.f()`
  hands over what `k` holds. <!-- proof: conformance conformance/core/mistakes/sole_after_or.pta; conformance conformance/core/mistakes/sole_in_where.pta; conformance conformance/core/mistakes/sole_chained_twice.pta -->
- `start` takes no unique value (P0724): the task runs later, or never if it is
  cancelled first, and nothing holds the value until then. <!-- proof: conformance conformance/core/mistakes/sole_to_task.pta -->
- No reason a function fails with holds a unique value (P0702): a failed call is undone,
  so its caller still has what it gave. <!-- proof: conformance conformance/core/mistakes/sole_in_reason.pta -->
- Putting a unique value into a map's entry that already holds one faults the run at the
  line, which is undone: a unique struct of plain values as an amount or an item stack
  already did (Q8), since the value put in its place would end the old one unseen. The
  key is known only when the code runs, so the checker can't refuse it; a fault, not a
  silent replace, keeps the rule that a unique value never vanishes, and the run's undo
  puts everything back [decided 2026-12-13, when the owner asked for the book's defects to be fixed]. <!-- proof: conformance conformance/core/sole_overwrite.pta -->

## Lists

- A list's type and value both use square brackets: `[int]`, `[5, 8, 12]`. An empty list
  is the one place you write the type: `var queue: [int] = []` [T3]. <!-- proof: conformance conformance/core/lists.pta; test crates/patina-ir/tests/lists_values.rs::a_copy_keeps_its_own_items; test crates/patina-ir/tests/lists_values.rs::what_list_changes_refuse; test crates/patina-syntax/tests/freeze_types_and_patterns.rs::a_list_type_is_read_wherever_a_type_is -->
- Anything that might not be there gives a `?` rather than crashing: `first`, `last`,
  `queue[2]`, `max_by`. <!-- proof: test crates/patina-ir/tests/lists_values.rs::a_copy_keeps_its_own_items -->
- Lists are values. Copying a list copies it (cheaply, copy-on-write), so two names never
  share one list. <!-- proof: test crates/patina-ir/tests/lists_values.rs::a_copy_keeps_its_own_items; test crates/patina-ir/tests/lists_values.rs::a_copy_shares_its_rows_until_it_changes -->
- The list functions take closures: `filter`, `sort_by`, `max_by`, `min_by`, `any`,
  `map`; on a tie `max_by` and `min_by` keep the earlier item. There is no built-in
  `sum`. A closure may be kept in a `let`, and a function that takes one value may stand
  for one; a closure can't be passed, returned or kept in a `var` [decided under the
  owner's delegation, 2026-11-14; decided by the owner, 2026-11-20]. <!-- proof: test crates/patina-ir/tests/lists_values.rs::sort_by_is_stable_and_matches_rust; test crates/patina-ir/tests/ranges.rs::a_kept_closure_and_a_named_function_fit_where_a_closure_does; error P0914; conformance conformance/core/top_level.pta -->
- Closures compute a value and nothing else. They can't `wait` or assign to variables
  outside themselves (they may call functions). There is no `each`: to do something to
  every item, use `for`. <!-- proof: conformance conformance/core/mistakes/closure_wrong_type.pta; conformance conformance/core/mistakes/closure_changes.pta; error P0822 -->
- A `string` has `length`, `trimmed`, `lowercased` and `uppercased` (ASCII letters
  only), `starts_with`, `ends_with`, `contains`, `after(prefix)` and `before(suffix)`
  (each `none` when it doesn't apply), `first(n)` and `last(n)` (clamped), and
  `split(by:)` into a list, which keeps empty pieces. Counts are in Unicode scalar values,
  the same on every host, and nothing traps at run time. `s[i]` is a `string?`, the
  character at index `i` from 0 [decided by the owner, 2026-11-20 and 2026-12-05]. <!-- proof: test crates/patina-ir/tests/strings.rs::every_operation_agrees_with_rusts_strings; test crates/patina-ir/tests/strings.rs::any_bytes_are_read_inside_and_never_trap; test crates/patina-ir/tests/strings.rs::a_string_is_asked_in_its_own_words; test crates/patina-ir/tests/strings.rs::each_operation_on_cases_picked_by_hand; test crates/patina-fuzz/tests/regressions.rs::a_string_is_indexed_by_character_on_every_path; error P0918 -->
- A list is written out anywhere and is kept: in a `var`, across a `wait`, and handed to
  a task, and in a struct's field built in code. A kept list holds at most 65,536 items. A `..T` parameter (`fn min(values:
  ..int)`) is a list of its arguments, taken by the mod's own functions only: a top-level one, a
  unit's and a struct's; a handler, an event, a request, an enum's case and a trait's
  function take each value by name [decided under the owner's delegation, 2026-11-14 and
  2026-11-16; decided by the owner, 2026-11-20; top-level functions under the owner's
  delegation, 2026-12-08]. <!-- proof: test crates/patina-ir/tests/variadics.rs::values_given_bare_are_the_list_inside; error P0319; conformance conformance/core/struct_fields.pta; conformance conformance/core/top_level.pta -->
- `xs[i]` counts from 0 and gives a `T?`, `none` outside the list. `xs[i] = v` and
  `insert(v, at: i)` fail the run at the line when the place is outside the list;
  `remove(at: i)` gives the item, or `none`. A list changes by `add`, `insert`,
  `remove(at:)` and `xs[i] = v`; there is no `remove(v)`, `clear` or `reversed`:
  `xs = xs.filter(…)` and `xs = []` do the first two [decided by the owner, 2026-11-20]. <!-- proof: test crates/patina-ir/tests/lists_values.rs::changes_by_place_match_a_vec; test crates/patina-ir/tests/lists_values.rs::a_set_outside_the_list_fails_the_run; test crates/patina-ir/tests/lists_values.rs::a_copy_keeps_its_own_items; test crates/patina-ir/tests/lists_values.rs::what_list_changes_refuse -->
- `sort_by(key)` gives a new list, least key first, and items with equal keys keep their
  order. A key is a number, a quantity, a moment or a string; a float that is not a
  number goes last; a `bool` or an enum key is refused. There is no descending form
  [decided by the owner, 2026-11-20]. Two lists are `==` when they have as many items and
  each is `==` to the other's at its place; a field or an item `==` doesn't compare is
  P0903 [built 2026-12-01]. <!-- proof: test crates/patina-ir/tests/lists_values.rs::sort_by_is_stable_and_matches_rust; test crates/patina-ir/tests/lists_values.rs::sort_by_strings_floats_and_map; test crates/patina-ir/tests/lists_values.rs::what_list_changes_refuse; error P0903; test crates/patina-ir/tests/proofs_b_time.rs::sort_by_puts_a_nan_last_and_orders_quantities_and_moments; test crates/patina-ir/tests/proofs_b_time.rs::sort_by_refuses_an_enum_key -->
- A `for` over a list may `wait` inside it, and goes on over the list as it was when it
  began; over a list of a host's handles it may not, since one gone while it waits would
  move the items after it [decided by the owner, 2026-11-20]. <!-- proof: test crates/patina-ir/tests/proofs_kept.rs::a_loop_over_handles_may_not_wait_and_one_over_numbers_may; error P0819 -->
- `upgrade(old)` can't read an older list, map or handle var, and says so with words
  [decided by the owner, 2026-11-20]. <!-- proof: test crates/patina-toy/tests/kept_state.rs::an_upgrade_cant_read_an_older_list_or_map_and_says_so; error P0963 -->

## Maps

- A map is written `[Key: Value]`, with `[:]` for an empty one (whose type you write)
  [A5]. <!-- proof: conformance conformance/core/maps.pta; test crates/patina-ir/tests/maps.rs::an_entry_is_read_by_its_key; test crates/patina-ir/tests/maps_values.rs::what_map_values_refuse -->
- `map[key]` gives a `?`, never a crash. `map[key] = v` adds or replaces, and
  `remove(key)` takes the value out (`?`) and may stand alone as a statement. There are
  also `contains`, `count`, `keys` and `values`. `m[k, or: 0] += 1` supplies a default
  for a missing key and is a place. `for key, value in map` loops over both. <!-- proof: test crates/patina-ir/tests/maps.rs::an_entry_is_read_by_its_key; test crates/patina-ir/tests/maps.rs::an_entry_set_again_keeps_its_place; test crates/patina-ir/tests/maps.rs::an_entry_taken_out_is_gone_and_the_rest_keep_their_order; test crates/patina-ir/tests/maps.rs::keys_and_values_are_lists; test crates/patina-ir/tests/maps.rs::a_map_of_ints; test crates/patina-ir/tests/maps_values.rs::a_map_and_its_copies_match_an_ordered_map; test crates/patina-ir/tests/maps.rs::what_a_map_is_not; test crates/patina-ir/tests/maps.rs::a_loop_reads_the_map_it_began_with -->
- Maps keep the order things were added, so loops, saves and replays match, and setting
  a key that is there keeps its place. Maps are values, copied at their first change
  after a copy, and loops run over a snapshot [decided under the owner's delegation,
  2026-11-15]. <!-- proof: test crates/patina-ir/tests/maps.rs::an_entry_taken_out_is_gone_and_the_rest_keep_their_order; test crates/patina-ir/tests/maps_values.rs::maps_are_values; test crates/patina-ir/tests/maps.rs::a_loop_reads_the_map_it_began_with; test crates/patina-ir/tests/maps.rs::an_entry_set_again_keeps_its_place; test crates/patina-ir/tests/maps.rs::a_loop_that_changes_every_entry_reads_what_it_began_with -->
- A map's keys are ints, strings, enum cases and the host's handles that say they key a
  map (P0920). `==` on a map, or on a struct holding one, is refused, and so are struct,
  float, `text` and `bool` keys. A map is kept in a local, passed, given back, in a
  struct's field, a list's item or another map's value, and across a `wait` and into a
  task. A `for` over a map may not `wait` inside it; a loop over its keys may [decided
  by the owner, 2026-11-20]. A map that keeps unique or conserved values has `int` keys:
  each entry is a cell named by its key, and a number names it the same in every save
  and on every host [decided under the owner's delegation, 2026-12-08]. <!-- proof: error P0920; conformance conformance/core/sole_kept.pta; test crates/patina-ir/tests/maps_values.rs::maps_are_values; test crates/patina-ir/tests/map_index.rs::narrowed_keys_are_found_by_their_lasting_id; test crates/patina-ir/tests/maps_values.rs::a_map_and_its_copies_match_an_ordered_map; test crates/patina-ir/tests/maps.rs::what_a_map_is_not; error P0903; test crates/patina-ir/tests/maps_values.rs::a_loop_over_a_map_that_waits_is_refused -->
- A map written out with entries (`[1: "a", 2: "b"]`) is typed by the map wanted, else
  by its first entry, and its entries go in in written order. A repeated key is no
  error: the later value replaces the earlier and keeps its place, as `m[k] = v` would. <!-- proof: conformance conformance/core/map_repeated.pta -->

## Ranges

- `1..20` counts 1 to 20, including 20, as in Kotlin. `0 until n` counts from 0 up to but
  not including n. Count down with `3 down_to 1`, and skip with `0..100 step 10` [T4]. <!-- proof: test crates/patina-ir/tests/ranges.rs::a_for_over_every_range_counts_what_it_holds -->
- Ranges are values: `if wave in 15..20`, and `random(in: 1s..3s)`. Units work inside
  ranges. A range lives in locals and in `in`, `for` and `random(in:)`; no range type is
  written, so a range is no parameter, field or var. `down_to` and `step` on a float
  range are refused, and a step worked out below 1 fails the run at the line [decided by
  the owner, 2026-11-20]. <!-- proof: test crates/patina-ir/tests/ranges.rs::in_asks_whether_a_value_is_in_a_range; test crates/patina-ir/tests/ranges.rs::random_draws_from_every_range; test crates/patina-ir/tests/ranges.rs::a_float_range_says_whether_its_high_end_is_in; test crates/patina-ir/tests/ranges.rs::a_range_is_kept_across_a_wait; test crates/patina-ir/tests/ranges.rs::what_a_range_refuses; test crates/patina-ir/tests/ranges.rs::a_for_over_every_range_counts_what_it_holds; error P0921; test crates/patina-ir/tests/proofs_b_time.rs::a_step_worked_out_below_1_fails_the_run_at_the_line; error P0933; test crates/patina-ir/tests/declared_or_refused.rs::a_range_as_a_fields_type_is_refused_at_the_field -->
- A tool says whether a range's end is included, and the checker warns about
  `0..list.count` (P0922), which a Rust developer writes expecting the end left out, with
  `0 until list.count` as its fix [built 2026-12-05]. <!-- proof: error P0922 -->
- `..` before a type means "any number of these" (C12). `..` between two values is a
  range. <!-- proof: test crates/patina-ir/tests/variadics.rs::values_given_bare_are_the_list_inside; test crates/patina-ir/tests/ranges.rs::a_for_over_every_range_counts_what_it_holds -->

## Loops

- There are two loops: `for … in` and `while`, plus `break` and `continue`. There is no
  `loop`, no C-style `for` and no `repeat` [M8]. <!-- proof: conformance conformance/core/loops.pta; test crates/patina-syntax/tests/src/lib_test.rs::rejected_syntax_is_refused; test crates/patina-syntax/tests/proofs_b_syntax.rs::loop_and_repeat_are_no_statements -->
- The `name: Type` filter works in `for` and `if let`: items that don't match are
  skipped. A trait in the filter runs for the items that offer it [the owner's decision,
  2026-12-04]. <!-- proof: test crates/patina-syntax/tests/gaps_parser.rs::a_for_loop_filters_by_a_type; error P0906 -->
- A loop goes over the list as it was when the loop started. `for x in [a, b]` works
  every item out once, in order, before the first pass, and in a function that waits the
  items are kept with the paused call [decided under the owner's delegation,
  2026-11-11]. <!-- proof: test crates/patina-ir/tests/maps.rs::a_loop_reads_the_map_it_began_with -->
- `for i in a..b` counts whole numbers with both ends in; an end below the start is no
  turn [decided under the owner's delegation, 2026-11-14]. <!-- proof: test crates/patina-ir/tests/ranges.rs::a_for_over_every_range_counts_what_it_holds; test crates/patina-ir/tests/ranges.rs::a_range_is_kept_across_a_wait; test crates/patina-ir/tests/ranges.rs::what_a_range_refuses -->
- A `while` that nothing inside it can end is an error, exactly when the checker can see
  that nothing in the loop changes what its condition reads (P0821) [decided under the
  owner's delegation, 2026-11-14]. A `while` that never waits is a warning (P0890) where
  a wait could stand, broad on purpose, the help pointing to `for`; fuel metering stops
  any loop that slips through [the owner's decision, 2026-12-05]. <!-- proof: error P0821; error P0890 -->
- A `while` that waits, but whose condition reads only locals, plain vars, settings and
  literals that no code of the mod can change, is a warning (P0825): it repeats forever.
  It is said only when the checker is sure, so anything that may change from outside (the
  host, another unit, the world, a call) keeps it quiet, and `while true` repeats on
  purpose [the owner's request, 2026-12-13]. <!-- proof: error P0825 -->

## Functions and constants at the top of a file

- A file may declare `fn` and `let` at its top, beside its items. Any of the mod's code
  calls such a function and reads such a constant by its bare name, from any file [D4;
  decided under the owner's delegation, 2026-12-02]. <!-- proof: conformance conformance/core/top_level.pta; test crates/patina-toy/tests/mods_and_files.rs::a_top_level_function_and_constant_are_read_from_another_file -->
- The closest name wins: a local, then the unit's (or struct's) own member, then the top
  of the files, then the host's. A top-level function may not take the name of one of
  the language's own (`min`, `max`, `random`, `print`, `round`, …): that is P0420 where it
  is declared, as is a name two files declare at their tops. <!-- proof: error P0420 -->
- A top-level function only computes: it has no `self`, and it can't wait (P0815). <!-- proof: error P0815 -->
- A top-level constant is a value written out, worked out when the mod is built: a
  number with its unit, a word, a yes or no, an asset or an enum case. Its name is
  lowercase [C8]. Neither is offered to other mods yet: `pub` (or `internal`) on one is
  P0419. <!-- proof: error P0419; test crates/patina-syntax/tests/proofs_b_syntax.rs::pub_and_internal_on_a_top_level_item_are_read -->

## Traits and generic functions

- A `trait` lists functions and events, no state. Defaults may use only the trait's own
  functions and values written out or worked out from what they are given. Trait functions can't `wait` (use `start`) and may `fail` if the trait says
  so. A unit or a struct offers traits with `: Name, Other` and must have every function
  with exactly its types (P0425, P0426) [X3]. When two of its traits each give a default
  for a function of the same name, neither answers for both: the offerer writes its own
  (P0425). <!-- proof: conformance conformance/core/traits.pta; conformance conformance/core/trait_default_values.pta; conformance conformance/core/mistakes/trait_two_defaults.pta; error P0425; error P0426; error P0435; error P0818; error P0101 -->
- A trait's kind is its declaration's. `value trait Shape` is offered by structs, and
  what holds a `Shape` holds a struct's value; any other trait is a trait of things,
  offered by units, and what holds it holds a thing found in the world. A unit may offer
  a value trait too, found and called through it. Every mod reads the kind from the
  declaration or its interface (`pub value trait`), never from the structs it happens
  to see. A struct offering a trait of things is P0436; a struct held as a thing, or a
  thing held as a value trait's value, is P0437 [the owner approved the fix of the
  defect stage 40 found, 2026-12-09; explicit over inferred decided in stage 41]. <!-- proof: conformance conformance/mods/value_trait.pta; error P0436; error P0437; test crates/patina-toy/tests/trait_kinds.rs::a_value_trait_with_no_struct_of_its_mods_takes_a_dependents_struct; test crates/patina-toy/tests/trait_kinds.rs::a_dependents_struct_offering_a_trait_of_things_is_refused -->
- A trait's function that may change the world is marked `acts`, in the trait and in
  each type that offers it; every other one computes only, for every offerer (P0491)
  [extends the owner's 2026-11-16 `acts` to every offerer, 2026-11-22]. <!-- proof: error P0444; error P0491 -->
- A call on a struct value goes straight to its type's function: static dispatch, no
  table [decided under the owner's delegation, 2026-11-11]. Generics go as far as traits
  need: a parameter whose type is a trait takes any struct offering it, and a mod's own
  function taking one has a copy for each struct type it is called with, whose trait
  calls go straight to the struct's function. The function itself stays only for a call
  with no struct type, and is left out when nothing calls it so [per-type copies decided
  by the owner, 2026-11-20]. A trait value may be passed where the same trait is wanted
  (P0423 otherwise). A unique struct isn't passed where a trait is wanted (P0729): whether
  a call compiles must depend on the signature, not the function's body. <!-- proof: conformance conformance/core/generics.pta; error P0423; error P0729 -->
- A struct's own function reads its parameters, `self` among them: a call leaves the
  value where it was, and handing one on inside is P0720. `extend` functions keep the
  move rules, since they may change things. <!-- proof: error P0720 -->
- `extend T { fn … }` adds functions to a host's type or a struct within a mod: inside,
  the value is `self` and the type's functions are called bare; outside they are called
  on a value like the type's own [decided under the owner's delegation, 2026-11-11]. <!-- proof: conformance conformance/core/extend.pta -->
- A trait's default function runs in the mod that declares the trait, whoever offers
  it, and is checked once, in the trait, against the trait alone. An offerer in that
  mod has it compiled in as its own function; an offerer in another mod, of any
  language, serves nothing for it, and the host runs the trait's mod's default with the
  offering thing as its receiver, reached only through the trait's functions, so an
  offerer's own function is the one a default's bare call reaches. The interface marks
  the function `@default` and carries none of its code. A trait's events are the
  offerer's own, and a handler of one through the trait hears every offerer raise it,
  in any mod that names the trait, given the raising thing first [decided under the
  owner's delegation, 2026-11-14; the default's mod, the owner's decision, 2026-12-09,
  stage 39]. <!-- proof: conformance conformance/core/traits.pta; conformance conformance/mods/defaults.pta; conformance conformance/mods/defaults_reenter.pta; test crates/patina-toy/tests/interfaces.rs::a_traits_default_is_marked_and_its_code_stays_home; conformance conformance/core/trait_events.pta; conformance conformance/mods/trait_events.pta -->

## Mods working together

- Across mods only `pub` things exist (units, functions, events, settings, vars, traits,
  enums, structs); everything else is private. Other mods read a `pub var` but never
  write it, calling a `pub fn` instead, through a getter the compiler makes, so the var's
  layout stays its mod's own. Public signatures must be public all the way down (P0417)
  [X4; decided by the owner, 2026-11-20]. <!-- proof: test crates/patina-syntax/tests/surface_syntax.rs::a_block_may_be_pub; error P0417; test crates/patina-syntax/tests/surface_syntax.rs::a_setting_may_be_pub; error P0231 -->
- A mod is built against the `pub` surface of each mod it depends on and nothing else of
  it: the dependency's interface, made from its scripts or read from its built
  component. A mod not depended on gives nothing (P0608); a name two dependencies share
  is an error where it is used (P0609); a match on another mod's enum needs `else`
  [decided under the owner's delegation, 2026-11-14]. <!-- proof: error P0608; error P0609; error P0715 -->
- An optional dependency is used inside `if mod x { … } else { … }`, an `if` whose
  condition is a dependency, standing where a statement does. Its names exist only inside
  (P0621); a mod not depended on is P0622, and a required one warns (P0623) and builds
  with its block always run. The host says at run time whether the mod is there [X5; O]. <!-- proof: error P0621; error P0622; error P0623 -->
- Each release publishes its interface: everything `pub` with its types, trait contracts
  and event parameters, written by the compiler. Grading compares it with the last
  release's as breaking, compatible or internal, and publishing refuses a version that
  understates the change; below 1.0 each grade moves down one place, as Cargo reads
  versions. `deprecated("…")` keeps an item working with a warning where a dependent uses
  it (P0449). There is no overloading by label: a name is one function, so a new form of
  it is a parameter with a default, and a second function of the name is P0402 [X6; the
  owner's decisions, 2026-12-04 and 2026-12-05]. <!-- proof: test crates/patina-toy/tests/interfaces.rs::grading_reads_an_interface_without_what_its_functions_read_and_change; error P0449 -->
- `internal fn` is one level between a unit's own `fn` and `pub fn`: every unit of its mod
  calls it, and the host, and no other mod. A dependent naming one is told why (P0230),
  and a trait's function can't be one (P0429). `internal` is a keyword only before `fn`
  [the owner, 2026-11-21]. <!-- proof: error P0230; error P0429 -->
- The interface says what each `pub fn` does: whether it waits or fails, whether it
  computes only, and what it reads and changes. A dependent builds without the last, and
  grading ignores it [X6; the owner's decision, 2026-12-05]. <!-- proof: test crates/patina-toy/tests/interfaces.rs::grading_reads_an_interface_without_what_its_functions_read_and_change -->
- What two mods must agree on comes from the trait's source, never from a position: a
  function's id is the hash of `<trait's mod>::<Trait>::<fn>`, a trait's key is
  `<trait's mod>::<Trait>`, and its shape is the id of its functions and events as
  written, the structure of every type in its signatures included. A mod built against
  another shape is not found and is never called with bytes it cannot read, so a mod
  written in another language can offer or call a Patina trait [decided under the
  owner's delegation, 2026-11-14]. <!-- proof: test crates/patina-wire/tests/signature.rs::examples -->
- A call between mods that can fail answers with its error's value, so the host undoes
  that call alone and the caller handles it as its own mod's; what it fails with is part
  of the function's signature. <!-- proof: test crates/patina-wire/tests/golden.rs::fails; error P0703 -->
- A trait's call and an event carry what a call to a `pub fn` carries: plain values,
  quantities, strings, the host's values that say they cross, `pub` enums and structs of
  those, lists, maps, things and trait values [X4(b), the owner's decision, 2026-12-04].
  A unique value stays out of an event and a trait's call, since an event is heard by
  every handler and a unique value is in one place at a time; a `pub fn`'s call moves
  one. A `text` stays out of an event's values (P0511) [decided under the owner's
  delegation, 2026-12-04]. <!-- proof: error P0443; error P0511 -->
- A mod hands its own struct to another mod's function that takes a value trait, and that
  function calls the struct while the first mod's run is still going: the struct's
  functions read the value and touch no state, so they run in a spare instance of the
  mod, where any other call of a running mod is refused [2026-12-28]. <!-- proof: conformance conformance/mods/struct_values_kept.pta; conformance conformance/core/trait_value_found.pta -->
- An import's name stands wherever the type's own name does, and a name two mods share is
  never taken for the other's: what a file names is settled by its imports, then the
  mod's own, then its dependencies' [X1; 2026-12-28]. <!-- proof: conformance conformance/mods/names_imported.pta; conformance conformance/mods/names_shared.pta; conformance conformance/net/import_names.pta -->
- A mod that offers a trait for another's unit may use that unit as any dependent does.
  Functions added to one with no trait are refused, since nothing could call them
  [2026-12-28]. <!-- proof: conformance conformance/mods/glue_needs.pta; error P0424 -->

## Interfaces and the value encoding

- An interface is a Patina file (`patina-interface 4`) with a header naming its producer,
  edition and namespace; a bad header or an unknown edition is P0239. Marks are syntax
  (`@waits`, `@computes_only`, `@key(ns:name)`, a host's own in its profile), written
  only in an interface: a mark in a mod's own script is P0234, since the checker works
  out what each says from the code [stage 15, 2026-12-07]. <!-- proof: test crates/patina-toy/tests/interfaces.rs::patina_writes_a_version_4_header_and_marks_as_syntax; test crates/patina-syntax/tests/marks_syntax.rs::a_mark_stands_before_an_item_and_names_a_key; test crates/patina-toy/tests/interfaces.rs::a_header_that_cant_be_read_is_p0239; error P0234 -->
- Another toolchain may write an interface. Its producer is named in diagnostics but
  graded alike, and it says what a Patina mod's says: a unique struct (its side keeps
  the rule, never copying one), a struct's offer of a trait, and a unit's function left
  to a trait's default (which runs in the trait's mod) cross as a Patina mod's do; only
  code is refused (P0239) [stage 39, 2026-12-09]. A mark no one declares
  is P0238 from any producer. A dependency with no interface is P0233 at each use that
  needs it [stage 15, 2026-12-07]. <!-- proof: test crates/patina-toy/tests/interfaces.rs::another_toolchains_plain_interface_reads_clean; test crates/patina-toy/tests/interfaces.rs::another_toolchain_may_declare_a_unique_struct; test crates/patina-toy/tests/interfaces.rs::another_toolchains_struct_may_offer_a_trait; test crates/patina-toy/tests/interfaces.rs::another_toolchains_unit_may_leave_a_function_to_its_traits_default; test crates/patina-toy/tests/interfaces.rs::another_toolchains_interface_holds_no_code; test crates/patina-toy/tests/interfaces.rs::a_mark_no_one_declares_is_refused_whoever_wrote_it; test crates/patina-toy/tests/interfaces.rs::a_dependency_with_no_interface_fails_only_its_uses -->
- What the host keeps, another toolchain's interface may say: a conserved amount and a
  host's unique value cross as the handle the run holds them by, kept by the host's
  ledger, not the producer; a function marked `@waits` waits whoever built it, and a
  host whose calls between mods can't pause refuses the call where the dependent makes
  it (P0980), as it does a Patina mod's; a unit offers a trait, checked as a Patina offer
  is, and may leave a function to the trait's default, which runs in the trait's mod. A trait's shape, what offerer and
  caller agree on, is a published text hashed as a signature is [stage 23, 2026-12-08,
  decided under the owner's delegation]. <!-- proof: test crates/patina-toy/tests/interfaces.rs::another_toolchains_function_may_wait; test crates/patina-toy/tests/interfaces.rs::a_call_of_another_toolchains_waiting_function_is_the_hosts_to_allow; test crates/patina-toy/tests/interfaces.rs::another_toolchains_unit_may_offer_a_trait_it_keeps_whole; test crates/patina-toy/tests/interfaces.rs::another_toolchain_may_take_or_give_a_unique_struct; test crates/patina-wire/tests/signature.rs::trait_shapes -->
- Values cross between mods in patina-wire, a positional encoding with no tags: every
  integer a zigzag varint, a `T?` untagged only where its type has a niche, a case by its
  position. It is published as a versioned spec with a Rust crate, so a mod in another
  language reads and writes the same bytes [interop A1, the owner accepting the
  direction, 2026-12-07]. <!-- proof: test crates/patina-wire/tests/golden.rs::int; test crates/patina-wire/tests/golden.rs::optional_niche; test crates/patina-wire/tests/golden.rs::enums; test crates/patina-link/tests/wire_agrees.rs::scalars_agree; test crates/patina-link/tests/wire_agrees.rs::composites_agree -->
- A host's value types are encoded from its profile: a flat layout declares its `wire`
  parts, and a code generator in another language reads the same lists. A type's spelling
  in a signature asks the host first, at every depth [interop A1, 2026-12-07]. <!-- proof: test crates/patina-link/tests/wire_agrees.rs::host_types_agree; test crates/patina-wire/tests/golden.rs::host_values; test crates/patina-wire/tests/golden.rs::spellings -->
- An interface names another mod's types by their mod, and a mod that reads it depends on
  that mod too (P0608) [2026-12-28]. <!-- proof: conformance conformance/mods/interface_names.pta; test crates/patina-toy/tests/interfaces.rs::a_type_of_a_mod_the_dependent_doesnt_list_is_said_once -->

## Hosts and their words

- The parser knows no host's words: it recognises a host's words by their shape, never
  their spelling, and the checker reads each through the host's profile. `every` stays a
  core word [decided under the owner's delegation, 2026-12-06]. <!-- proof: test crates/patina-syntax/tests/game_words.rs::the_core_names_no_more_of_manifolds_words; error P0101 -->
- The core's keywords, and the words it may want (`const`, `dyn`, `impl`, `macro`,
  `static`, `yield`), can't be claimed by a host. The core takes a new keyword only in a
  new edition. Two profile declarations of one word that differ are a load error naming
  both; identical ones merge [decided under the owner's delegation, 2026-12-06]. <!-- proof: test crates/patina-host/tests/src/words_test.rs::a_profile_may_declare_no_core_word; test crates/patina-host/tests/src/words_test.rs::different_declarations_name_both_sources; test crates/patina-host/tests/src/words_test.rs::identical_declarations_merge; test crates/patina-syntax/tests/src/words_test.rs::the_keywords_are_the_parsers_reserved_words -->
- A host reserves only the words its profile lists as `reserved` (the toy's `actor` and
  `saved`): no name in its scripts may be one (P0101). Its other words are known by
  their shape, as the parser knows every host word, so a name may be spelled as one
  (`let tick = 1` on the toy). A host that gains a word then breaks no script that
  named something so, as a host's type names don't [decided under the owner's
  delegation, 2026-12-08: the shape rule of 2026-12-06 stands over the older "a host's
  words are its keywords"]. <!-- proof: conformance conformance/core/mistakes/reserved_name.pta; conformance conformance/core/host_words_as_names.pta -->
- A message names the host's things in the host's words: its nouns fill the core's
  messages, and a host that declares none reads the core's neutral ones [stage 12,
  2026-12-07]. <!-- proof: test crates/patina-sema/tests/src/surface_test.rs::a_noun_is_the_hosts_word_else_the_cores_neutral_one -->
- A member the checker treats specially carries a role in the profile's lowering, never
  a target name, and a handle type's lifetime is profile data [stage 15, 2026-12-07]. <!-- proof: test crates/patina-host/tests/src/lowering_test.rs::a_member_says_the_role_the_checker_finds_it_by -->
- What a generic host can't carry is a lack its backend fills from what its `host.json`
  declares, never a rule for one host; until it is filled, the checker refuses each where
  the script writes it (P0980 to P0989) [decided under the owner's delegation,
  2026-12-07]. <!-- proof: error P0982; error P0985; error P0986; error P0987; test crates/patina-link/tests/generic_reach_limits.rs::a_wait_for_an_event_of_another_carriers_unit_is_refused_at_the_event -->
- A generic host keeps conserved amounts and the unique values its vars keep in a ledger
  its `host.json` names (`guest.ledger`, a WIT interface of ten fixed functions). Every
  run is a transaction, and every call that can fail one inside it, so a failed call
  between mods undoes only its own part; a run that would end still holding a value is
  undone and traps. A host without a ledger refuses amounts (P0983) and unique values in
  vars (P0985) [stage 19b, 2026-12-08]. <!-- proof: conformance conformance/core/stocks.pta; conformance conformance/core/stock_undone.pta; conformance conformance/core/stock_lost.pta; conformance conformance/mods/stocks.pta; test crates/patina-link/tests/generic_limits.rs::a_ledger_keeps_amounts_and_unique_values -->

## Saved state across versions

- A unit's vars are kept by name. When a release changes a unit, added vars start at their
  starting value, removed vars are dropped, and safe widening (`int` to `float`, `T` to
  `T?`) converts automatically [O5]. A rename is written `var load = 0.0 was
  items_on_belt`. A struct is carried field by field, each field as a var is, and an
  enum by its case's name, a case's values as fields; a case the enum lost starts again
  [stage 19, decided under the owner's delegation, 2026-12-08]. A field or a case's
  value the saved one lacks starts at its default, its starting value [the audit's
  fixes, 2026-12-08]. What a list or a map holds is carried the same way, item by item;
  an item has no starting value of its own, so one with a part that has nothing to
  carry and no default around it drops out of its list or map, as an entity that is
  gone does [stage 32, decided under the owner's delegation, 2026-12-08]. <!-- proof: conformance conformance/core/swap_vars.pta; conformance conformance/core/swap_parts.pta; conformance conformance/core/swap_renames.pta; conformance conformance/core/swap_lists.pta; conformance conformance/core/swap_widen.pta; conformance conformance/core/release_rename.pta; test crates/patina-db/tests/src/reload_test.rs::kinds_convert_as_the_host_converts_them; test crates/patina-db/tests/src/reload_test.rs::a_hosts_saved_kinds_convert_by_their_roles; error P0966 -->
- Anything else is handled in `upgrade(old) { … }`, which runs once per kept copy from
  an older release, reads old fields as maybe-nothing (`if let` or `??`), only assigns
  this unit's vars and can't reach the world, call, emit, wait, start or fail. Nothing is
  ever required: a var that can't be converted and has no upgrade falls back to its
  starting value, with a warning before publishing [O5; decided under the owner's
  delegation, 2026-11-11]. A data-only host runs it when its store keeps a unit's
  persisted vars and an older release they were kept at [stage 19, decided under the
  owner's delegation, 2026-12-08]. <!-- proof: error P0986; error P0966; conformance conformance/core/release_upgrade.pta; conformance conformance/core/saved_changed_type.pta -->
- A host of instances releases over the copies it keeps when it names the export it
  calls (`guest.instances.upgrade`): every var of a copy crosses, the copy's bytes say
  the version they were kept at, and the host calls the module's `upgrade(handle)` for
  each carrier when it releases, which runs the upgrade of each copy an older release
  kept; a swap never runs it. An upgrade that traps refuses the release: every copy is
  put back and the version running runs on, and a paused call outlives a release
  [stage 24b, decided under the owner's delegation, 2026-12-08]. <!-- proof: conformance conformance/net/release_upgrade.pta; conformance conformance/net/release_refused.pta; conformance conformance/net/release_waiting.pta -->
- A setting has a `was`, as a var does: its old names, newest first. An old name is free
  (no member has it now, P0961) and given once across the unit's vars and settings
  (P0962) [decided by the owner, 2026-12-05]. <!-- proof: error P0961; error P0962 -->
- An old enum var in `upgrade(old)` reads as the case its release saved: today's enum
  when the cases are the release's, else the released enum, a type of its own named
  `Weather as saved`, whose cases are compared with `==`. Reading an old case as today's
  enum would have no case for one the release removed, which is what an upgrade most
  often handles [O5; decided under the owner's delegation, 2026-11-22]. <!-- proof: test crates/patina-toy/tests/kept_state.rs::an_old_enum_var_reads_as_the_case_its_release_saved -->
- An enum case renamed is written `rain was drizzle`; several old names, newest first,
  go in brackets (`storm was [gale, squall]`), since commas separate cases. A struct
  renamed is written `struct Gather: Task was Collect`, after its traits. An old name
  can't be a name in use now (P0976) or be given twice (P0977) [O5, Q7; decided under the
  owner's delegation, 2026-11-21]. A value saved under an old name is carried as the
  case or struct it was renamed to [the audit's fixes, 2026-12-08]. <!-- proof: error P0976; error P0977; conformance conformance/core/swap_renames.pta -->
- A save that a running program can't take live still compiles and is written; the
  compiler says so at the line, as a warning, comparing with the last build of the
  session, else with the shape ledger [decided under the owner's delegation,
  2026-11-11]. <!-- proof: test crates/patina-toy/tests/kept_state.rs::a_save_that_cant_be_taken_live_is_written_with_a_warning -->

## Debugging

- `print(…)` writes a line to the host's log, with its file and line; `print.warn(…)`
  and `print.error(…)` write at those levels; where a host's print takes one string,
  a warning's line starts `warning: ` and an error's `error: `. Lines from a run that
  faults, and is undone, still show, marked `undone: `. A failure that is handled is
  the code's own path, so what its call printed stands as written, though its changes
  are undone [marks and handled failures decided under the owner's delegation,
  2026-12-08]. A host with nowhere to print refuses `print` (P0988). <!-- proof: conformance conformance/core/hello.pta; conformance conformance/core/fault.pta; test crates/patina-ir/tests/print.rs::print_writes_a_line_at_its_level -->
