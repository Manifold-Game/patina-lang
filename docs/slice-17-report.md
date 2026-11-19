# Slice 17: nowait

The seventeenth rung of the ladder: `examples/scripts/03-minigame/nowait.pta`, the minigame's
countdown written without `wait`, each step scheduling the next with `after(7s, then: say_three)`.
The sketchbook shows it "only to compare": it pictures the option decision M2 rejected for
`wait` ("Schedule the next step"). The orchestrator answered the spec's first question **B,
provisionally** (the owner's call, queued with A and C): M2 stands, and the compiler explains
it at the line where someone writes `after`.

**What is true at the end, in short.**

- **`after(…, then: …)` is taught, not built.** A call to an `after` the component doesn't
  have gives one error, at `after`: P0861 "Patina doesn't schedule calls: code waits where it
  stands", with the help "write `wait 7s` and the steps after it, in one function; `start`
  that function to run it alongside" (the delay as written). A component's own `fn after` is
  an ordinary call.
- **A function's name where a value goes says to call it** (Q7): P0224 "`say_three` is a
  function: call it with `say_three()`", with a fix that adds `()` when the function takes
  nothing. It said "there is nothing called `say_three` here", and there is.
- **The example is a comparison**: it moves to `03-minigame/compare/`, beside its script as
  `mistakes/` is, and counts on rung 1 alone (it parses). Laid over the minigame (a compiler
  test reads both files), it gives P0861 at each of its four `after`s and nothing else, the
  first at `count_down`'s.
- **The ladder**: 25 / 24 / 33 / 24, the totals of rungs 2 and 4 from 28 to 27; no pass count
  lower.
- **Nothing costs a byte**: the rung adds two diagnostics and moves a file.
- **What `after` would have done, measured** (stage 0, section 7): built by hand through
  `start`, the countdown lands 1, 2, 3 and 4 ticks late, and over the real minigame it starts
  the round twice, the race M3 rejects.
- **The in-game run: not run.**

The work is on `rung/17-nowait` (the laptop's `patina-lang-rung17`), cut from `8667bd6` and
rebased onto main at `e590002`. Stage 0's probes ran against the engine at `b4f4b39ff4`; every
later stage against `6d2df9a353` (`claude/patina-slice`'s head, never written to). Every
build and test ran on the laptop under the lease, each job after the power check; one clippy
run went to the desktop (`patina-desktop-run`, untimed) while the laptop was held by timed
gates. Nothing was pushed. `docs/decisions.md` is not edited: the calls made are in section 9.

## 1. The engine

No asks. B needs nothing of the engine; the spec's optional E1 (`tasks.start` with a first
wake) was for A only, and is not asked.

## 2. The compiler

- **P0861, the scheduled call** (`patina-sema`, `Cx::after_call`): a bare `after(…)` in
  component code, when the component has no function of that name, reports M2's lesson at
  `after` and checks the call's other arguments; the function handed over as `then:`, when it
  is one of the component's, is part of the form refused and is not reported again. Methods
  named `after` (a motion's `.after(t)`, a string's `after(prefix)`) never reach it, nor does
  a struct's or extended type's code.
- **P0224, a function's name as a value** (`Cx::name`'s last step, before "nothing
  called"): the component's function by that name, called with `()` (a fix) or `(…)` (when it
  takes something; no fix).
- **The ladder reads `compare/`** (`patina-corpus`): a script in a folder's `compare/` is
  parsed for rung 1, listed under "comparisons" in `docs/ladder.md`, and on no other rung;
  its folder's mod is built without it. The ladder's own doc names 12's `match.pta` as the
  alternative a folder builds in a mod of its own (it named `nowait.pta`).
- **Clippy failures on main, fixed**, each in a commit of its own (batch B carries the
  same lines): `World::players` in `patina-interp` is a named type, `PlayersHook`
  (`type_complexity`, since `22fbb4b`, batch A's match in full); `patina-ir/tests/ranges.rs`
  matches `3..=5` (`manual_range_patterns`, since `17ef43b`, batch A's ranges); and
  `patina-ir/tests/match_full.rs`'s none-arm test allows `identity_op`, whose table writes
  each digit of a result as a term (`10 * 1` is the tens digit; since `bb90280`).

## 3. Corpus edits

- `scripts/03-minigame/nowait.pta` to `scripts/03-minigame/compare/nowait.pta`, unchanged.
- `INDEX.md` and `corpus.json` by hand (kind `comparison`): the exporter no longer reproduces
  `examples/` (C7 of the spec, the later list), so it is not rerun.
- `tools/export_corpus.js` writes a view the sketchbook labels "(comparison)" to `compare/`,
  so an export keeps the move; `tools/host_inventory.js` skips comparisons, which ask nothing
  of a host. `examples/host-names.json` regenerated: `after()` leaves it, and it takes in the
  corpus changes of earlier rungs since it was last generated (the questbook's scripts, the
  crops, the magpie).
- `examples/README.md`: a row for `compare/`.

## 4. The done checks

What this session ran, each under a lease after the power check
(`~/patina-logs/r17-end-quick.sh` and `r17-end-e2e.sh` on the laptop), on engine `6d2df9a353`:

- **The compiler suite**: 1,054 passed, 0 failed, 2 ignored (the two measurements run alone:
  `format_costs`, `questbook_costs`), at `608635f` (the three commits after it change a
  test's formatting and two lints' forms, which clippy and the e2e build compiled); fmt
  clean in both workspaces at `0116065`; clippy
  clean over the workspace (at `0116065`, on the desktop, untimed; the laptop's run at `3fecc44`
  found only the `identity_op` lint fixed since); **the ladder** holds (25 / 24 / 33 / 24); `patina`
  builds.
- **The e2e suite once at `test-fast`**, at `0116065`: 147 passed, 0 failed, 32 ignored (the
  release gates), in 5 minutes; e2e clippy clean. Its release gates were not
  run: the rung changes no byte and no time.
- New tests: `patina-sema/tests/check.rs` (`a_scheduled_call_is_taught_as_a_wait`,
  `a_components_own_after_is_an_ordinary_call`, `a_functions_name_as_a_value_says_to_call_it`),
  `patina-db/tests/minigame.rs` (`the_countdown_without_wait_is_taught_at_after`, with the
  host bundle), `patina-corpus/tests/review_ladder.rs` (`a_comparison_counts_on_rung_one_alone`,
  and `the_ladder_holds` asserting nowait is on rung 1 alone and the minigame compiles).

The example laid over the minigame (its four functions in place of `count_down`), as the test
builds it:

| Line | Token | Code | Help's `wait` |
|---|---|---|---|
| 47:9 (`count_down`) | `after` | P0861 | `wait 7s` |
| 52:9 (`say_three`) | `after` | P0861 | `wait 1s` |
| 57:9 (`say_two`) | `after` | P0861 | `wait 1s` |
| 62:9 (`say_one`) | `after` | P0861 | `wait 1s` |

Alone, as the ladder used to build it, it gave 6:9 P0203 `phase` first: the minigame's own
`var`, outside the excerpt.

## 5. In the game

Not run.

## 6. Costs: bytes

None: two diagnostics and a moved file. No component the compiler builds changes; the e2e
suite's byte pins hold (section 4).

## 7. Stage 0: what `after` would have been

The spec's stage 0 (`specs/rung-17.md`, section 0 C), kept here for the owner's A/B/C call.
The probe (`e2e/manifold/tests/nowait_stage0.rs`, `26608ef`, retired in `608635f`) ran the
minigame in the engine harness at 40 ticks a second with two players, its countdown as written
and as `nowait.pta`'s chain built by hand through `start` (each `after(d, then: f)` as `start`
of a function that waits `d` and calls `f`), on engine `b4f4b39ff4`:

| Ticks from "Round starting!" | `wait` | the chain through `start` |
|---|---|---|
| "3", "2", "1" | 280, 320, 360 | 281, 322, 363 |
| "Take the hill!" | 400 | 404, and at 0 too |
| tasks alive at most | 1 | 2 |
| the component | 42,517 B | 44,550 B (+2,033 B) |

- Each step lands a tick later than the last: the engine's `start` runs a new task at the
  next tick, and a timed wait counts from when it is reached. A lowering handing the started
  function its due tick would not drift (A only).
- Over the real minigame, `count_down` no longer waits, so `run_rounds` plays the round at
  once ("Take the hill!" at 0) and `say_one`'s `after` starts a second: the race M3 rejects.
- Not run: whether `rounds?.cancel()` stops a chain in flight (by reading, nothing can: each
  `after` starts a task of its own, and the sketch returns none). Time per tick was not
  measured (the run was not pinned, and the tick report names no system for the task system).

## 8. Ladder

25 parse, 24 check, 33 of 36 mistakes, 24 compile (`docs/ladder.md`), the totals of rungs 2
and 4 now 27: `nowait.pta` is a comparison, on rung 1 alone, where it passes as it did.

## 9. Calls made

1. **Two new codes**, the next free in their ranges: P0861 (waits and tasks, P08) and P0224
   (names, P02), not new wordings of P0208 and P0203: each is a different mistake, which the
   studio and tests can name.
2. **P0861 fires only for a bare `after(…)` in component code with no `after` of the
   component's own**: a mod that defines `after` keeps it; methods named `after` and code that
   can't start tasks are untouched.
3. **One error a line**: the `then:` function, when it is the component's, isn't reported as a
   value too; the other arguments are checked (a misspelled delay still says so).
4. **The help names the delay as written** (`wait 7s`), or `wait` when there is none: the
   proposed words, PROVISIONAL (Q5).
5. **P0224's fix only when the function takes nothing**; with parameters it shows `say_three(…)`
   and offers no fix.
6. **`compare/` is the ladder's** (Q2): rung 1 alone, listed, its folder's mod built without
   it. The overlay is a compiler test, not a ladder mechanism.
7. **The exporter and the host inventory follow the move** (keyed on the sketchbook's own
   "(comparison)" label), and `host-names.json` is regenerated, not edited, though that brings
   in other rungs' corpus.
8. **Main's clippy failures are fixed in this rung**, each in a commit of its own, since the
   end stage holds clippy clean.
9. **No `m4`** (Q5): mistakes are the owner's design.

## 10. Not built, and the later list

- **The owner's call**: A (`after` joins the language), B (taken provisionally) or C; in
  `docs/patina-1.0.md`'s provisional calls.
- **The exporter's drift** (Q6, the spec's C7): `node tools/export_corpus.js` no longer
  reproduces `examples/`: nine files differ (the magpie and its `g1`, `g2`; the questbook's
  `questbook.pta`, `tasks.pta`, `harvest.quest.ron`, `u1` with its `.expect.json`, `u2`), and
  six exist only in `examples/` (`magpie.memories.ron`, `beltworks__conveyor.block.ron`, the
  questbook's `progress.pta`, `quests.pta`, `rewards.pta`, `assets.txt`). Earlier rungs made
  them by hand.
- **Seen in passing, the machines'**: the lease's Bellows run sees no cache budget
  (`BELLOWS_MAX_MB` set inside a job doesn't reach the wrapper), and its cache holds 418.8 GiB
  and grows. The laptop ran on battery for a while: the power check refused one of this rung's
  runs, rerun once it was back on AC.

## 11. The base library

Untouched.

## 12. Commits

`26608ef` stage 0, the probe · `8c9be6d` stage 1, P0861 and P0224 (first committed as work in
progress) · `d8fcb84` stage 1's tests, green (it also carries `nowait.pta`'s move, staged with
it) · `09c3ec6` main's clippy failure in `patina-interp` · `bd2220c` stage 2, the comparison
and the ladder · `608635f` the probe retired · `c0cdb8b` the ladder test formatted ·
`3fecc44` and `0116065` main's clippy failures in `patina-ir`'s tests · the last: this
report (`done: rung 17`).
