# Slice 11: blocks

The eleventh rung of the ladder: blocks that run code. Two examples:
`examples/scripts/06-crops`, the nightbloom, a crop that grows at night near water,
spreads onto grass, is picked for petals and catches up on the time it was away; and
the conveyor of `examples/scripts/09-freeze-spell`, a block of one mod that offers a
trait another mod's spell finds and calls, and thaws itself with a task owned by its
cell.

**What is true at the end, in short.**

- **Both examples check, compile, link and run end to end** as written, against the
  engine's final head for the rung, `bc0cc1761`, and again on `4e9c3f626`. Folders 06 and 09 pass every rung of
  the ladder, and it rises on all four (21 / 17 / 28 / 16).
- **`b1`, `b2`, `b3` and `r2` are said word for word**, message, help and fix.
- **A block** is a holder like a component, typed from its definition (the engine's
  block RON, of which the compiler reads `name`, `properties`, `settings` and
  `traits`). Its properties are the engine's block values; its `on every` is one of
  the engine's four block timer forms; `on use`, `on catch_up` and the events it
  raises on its own cells (`emit`) are heard by one server system; its settings are
  its kind's, read when it runs; it offers traits to other mods, starts tasks that its
  cell owns, and calls the world (`block_at`, `is_empty`, `set_block`, `is_night`,
  `random`, `random_offset`, `mint`, `receive`).
- **End to end**, every test the spec lists passes (section 4): eleven in
  `e2e/manifold/tests/crops.rs`, four in `beltworks.rs`, and a probe in
  `probes_server.rs`. They found one engine defect (a property write without
  `build.state` refused only when the edit applied, after the run had committed),
  fixed by the engine session in `2c95bd0a0`, and three defects of this compiler's,
  fixed here, and a check it lacks (section 4).
- **Nothing unused costs a byte:** the nova, the belt, the grapple and the towers are
  byte for byte what this compiler built before the rung, against the same engine;
  their pins moved only by the engine's contract (section 6). The coin mod and the
  auction house's mod are 320 and 492 bytes more, for one thing they use: an amount
  call's refusal now says the engine's words (a defect fix; the coin mod's pin re-set
  by the orchestrator for it).
- **Bytes** are 2 to 8 times the spec's guesses (section 6); each is gated at what was
  measured and a tenth. **Fuel** is gated the same way (section 7).
- **The in-game run: not run.**

The work is on `rung/11-blocks` (the PC worktree `rung-8`), pushed to the laptop as
`lane/rung-11`, cut from `main` at `a6989f2`, and built against the engine at
`f2c04f991` (E1, E4, E5), `c2d2dda82` (E18, E9), `538e84f47` (E6 to E8), `6ca32c3db`
(E2, E3, 3b), `3767329359` (`found-thing`'s `offer` and `lasting`), `2c95bd0a0` (the
`build.state` fix), `bc0cc1761` (the final head) and `4e9c3f626` (`offering-near`
without its 32-cell cap, after the final run found it). All builds, tests and clippy ran
on the laptop under the lease; nothing was built on the PC. Nothing was pushed to
`origin`; the engine checkout was never written to. `docs/decisions.md` is not
edited: the calls made are in section 9.

## 1. The engine

**Stage 0** (`side-session-notes/…/rung-11-stage0.md`) changed nothing in the spec, and
gave stage 8 its routes: a use queued with `block_events::queue_use`, a cell's state
through `script_edit::block_at` and `BlockRegistry::prop_text`, the time of day on
the world's clock, and two routes for a chunk away (one of which works, section 4).

**Asked of the engine, and where each stands.** All are in.

| | What | Where it stands |
|---|---|---|
| E1 | Block values: a value's type, a type's default, a property read and set by a slot | **In** `f2c04f991` |
| E2, E3 | The player on a block use; whole world-space ids in block events (host events 27 to 29) | **In** `6ca32c3db` |
| E4 | A block search (`count-near`) | **In** `f2c04f991` |
| E5 | `receive`: the bag, the rest at the player's feet, else custody | **In** `f2c04f991` |
| E6 | Tasks owned by a block cell, saved with the chunk, cancelled when it is gone | **In** `538e84f47` |
| E7 | Blocks offering traits across mods; `offering-near` and `call-on`; `found-thing`'s `offer` and `lasting` | **In** `538e84f47`, `3767329359` |
| E8 | `raise` on a block cell, heard as host event 26 | **In** `538e84f47` |
| E9 | The block event bits' doc; `World.block_at`'s `fails` | **In** `c2d2dda82` |
| E18 | A run's block edits checked at the call and applied with the run; `busy` only for a run not finished | **In** `c2d2dda82` |

**Found here:** a property write by a mod without `build.state` was refused when the
edits applied, after the run had committed: an alarm, with nothing applied and the
creator told nothing at the line. Reported, not worked around; the engine checks it
at the call since `2c95bd0a0`, and `beltworks.rs` asserts the run fails at the line in
words, with no alarm.

## 2. The compiler

By stage, each with its commit (section 12).

- **Syntax** (stage 1): `block Name [: Traits] { … }`; `on every ~x`, `on every x,
  chance: y` and `on every a..b`.
- **Names and types** (stage 2): the block holder and its refusals, its definition read
  and matched (the driver from `data/declarations/blocks.ron`, the ladder from a
  folder's `*.block.ron`), properties typed, b2 with a two-file fix, r2, the prelude's
  block section.
- **Ranges** (stage 3): a pass that keeps each whole-number property in its range (b1,
  P0473, P0474); b3's place and help.
- **Lowering** (stage 4): property reads and writes, draws, a place's arithmetic,
  `Block?` equality; the interpreter runs both examples.
- **The backend** (stage 5), against the engine job as it landed:
  - a property through its slot (`prop-slot`, asked once a type), then `prop`, or
    `with-prop` and `set-block` as the mod;
  - `near` (`count-near`), `receive`, `mint-stack`, `burn`, `random` (the run's
    subject, a site of the call's place and the mod, the run's draw count);
  - the block handler system (`block_events`) on host events 26 to 29: a use (27), a
    timer's runs (28), a type's catch-ups (29), and the events a block raises on its
    own cells (26), each heard by the type's own handlers, each cell in a run of its
    own with the cell as `block`;
  - `position`, `block_at`, `is_empty`, `set_block` (as the player who caused the run,
    else as the mod: B6), `is_night`;
  - a block's settings are its kind's, read with `kind-settings.of` once for a batch of
    runs, and only for a block whose code reads one while it runs; a block whose
    settings are read only for its timer's interval links nothing for them;
  - offers, tasks and `emit` on a block (E6 to E8), and the nova's search finding
    blocks;
  - **a thing's width is the mod's:** 48 bytes (handle, offer, lasting) in a mod that
    keeps a found thing past the tick or whose own blocks offer a trait it searches,
    24 everywhere else; a mod's own blocks are called directly, never through
    `call-on`.
- **Saves and reload** (stage 6): section 3.

## 3. Saves and reload

A block has no parts: a block-only mod's ledger (`.patina/shapes.txt`) has only its
timers, and the probes' tracked ledger is unchanged by the plot it gained. A block's
task is the engine's, saved with its chunk (`a_frozen_conveyor_survives_a_restart`).
The engine takes a block's timers when the mod loads (E10, on its final list), so a
live edit that changes a timer's form, or takes one away, is warned (P0970: "this edit
needs a restart") and runs as it did until then; a body edit applies at the next run
(`a_live_edit_reaches_the_next_run`).

## 4. The done checks

One run at `bd4d7f1` on `bc0cc1761`, the lease alone, and again on `4e9c3f626`
(`~/patina-logs/r11-final.log`):

- **Compiler:** 706 passed, none failed. **Ladder:** 21 / 17 / 28 / 16, the check holds.
  **Clippy:** clean over the workspace. **fmt:** clean over the workspace; in the
  end-to-end crate (a workspace of its own) this rung's files are clean, and five older
  ones are not (`auction.rs`, `auction_load.rs`, `kept.rs`, `tower_load.rs`,
  `towers.rs`), left as they were. Clippy there finds only older files, as rung 10's
  hand-over listed (`koth.rs`, `grapple.rs`, `towers.rs`, `freeze.rs`, `fields.rs`).
- **End to end at dev:** 115 of 116. The one is rung 9's `tower_load`
  `what_each_step_of_a_firing_costs`: its `bench_across` searches 60 m for a trait,
  and since this rung such a search is the engine's `offering-near`, which refuses a
  shape reaching past 32 cells (`other("too-large")`), so each run fails. Decided
  2026-11-16: the cause is the engine's (`offering-near` scanned every cell in its
  shape), and the engine removes the cap by scanning only chunks that hold a cell whose
  type offers a trait; the compiler changes nothing. Run again on that fix
  (`4e9c3f626`): the compiler 706 of 706, the ladder, workspace fmt and clippy as
  before, and the end-to-end suite **116 of 116** at dev.
- **At release, pinned:** rung 8's gates pass (the cross-mod call prints over its
  budget, 1,520 against 1,500, as in rung 10's final); rung 10's and this rung's load
  tests pass, every gate held, with the same figures on both engines. Rung 9's load
  test, on the fixed engine, holds `bench_across`'s fuel within its pins (3,357,
  185,867 and 1,877,552 at 1, 100 and 1,000 in reach: 2.2 to 2.4% over rung 9's, the
  same in three runs alone), but its engine time is 6 to 10% over rung 9's time pins
  (2,554 to 2,566 µs at 1,000 against 2,365), close enough that one row crossed its
  check (a tenth and 3 µs) in the whole run. The search builds a found thing per
  entity now (handle, position, distance, offer, lasting): +0.2 µs and 40 fuel an
  entity. Decided 2026-11-16: the fuel pins stay; the time pins are re-set to the
  highest of the three runs (10.0, 253.1 and 2,565.8 µs), the check unchanged, with
  the cause in the test's comment (rung 9's were measured unpinned). Run again at
  release, pinned: 4 of 4 pass (`bench_across` 9.9, 261.7 and 2,636.1 µs, against
  checks of 14.0, 281.4 and 2,825.4).

**End to end**, on `bc0cc1761`:

| Test | Shows |
|---|---|
| `crops.rs` `a_bloom_grows_at_night_near_water` | rises stage by stage, never past 4; far from water it stands still |
| `a_bloom_stands_still_by_day` | by day nothing grows |
| `a_grown_bloom_spreads_onto_grass` | new blooms only on empty cells over grass |
| `a_spread_into_a_claim_is_left_alone` | a protection over every cell it could spread to: `.protected`, taken by `?? return`, nothing changes, nothing said |
| `picking_a_grown_bloom_gives_petals` | 2 to 4 petals minted as "nightbloom picked", in the bag, stage 1; below 4 a use does nothing; the mint is the bag's count |
| `petals_overflow_at_the_feet` | with the bag full, the ledger lands them on the ground at the player's feet |
| `a_pick_and_a_growth_in_one_tick` | a use and a timer run write one cell in one tick (E18) |
| `a_bloom_catches_up` | the server off ten seconds with the world's offline credit: `min(stage + missed div 2, 4)` |
| `a_restart_keeps_the_blooms` | stage kept, the timer carries on |
| `a_live_edit_reaches_the_next_run` | a body edit at the next run; an interval edit warned (P0970, E10) |
| `a_setting_changed_in_data_reaches_the_built_script` | the definition's `petal` changed to another kind, the mod not built again (its component's bytes the same): after a restart a pick gives that kind |
| `beltworks.rs` `the_nova_freezes_a_conveyor_block` | the nova's press freezes the conveyor in range and not one out of it; the cell's task thaws it; `thawed` heard once |
| `a_broken_conveyor_drops_its_thaw` | broken while frozen: nothing runs on the empty cell, nothing said |
| `a_frozen_conveyor_survives_a_restart` | the thaw is saved with the chunk and thaws it after |
| `a_mod_without_build_state_fails_its_run_at_the_line` | in words, at the line, no alarm |
| `probes_server.rs` `what_rung_11_added_runs` | a place's arithmetic, `random(in:)`, `random_offset`, `is_night`, `block_at`, `is_empty`, one line each |

Notes on how some of them are reached:

- **Nothing made or lost** is asserted in the two petal tests (the mint against the
  bag, and against the ground), not as a test of its own.
- **The catch-up** goes by a restart with `manifold:offline-credit` set. Stage 0's
  other route, the player going far off, does not work in the harness: a chunk leaves
  only once it is saved, and the harness autosaves once an hour. "Before a client sees
  the chunk" is the engine's hold on a returning chunk; it is not asserted.
- **A setting changed in data** reaches the script through a restart, not live: the
  harness's session declares no block sources, so it applies no live block edit (the
  content watch needs them; the real hosts declare them). A constant built into the
  code would have failed the test either way.
- **The ground** a `receive` spills onto needs a world's drop archetype; the test's
  player pack gives one, as the engine's own E5 test does (the base library's content
  is not in the engine repo).

**What they found of this compiler's:**

1. A block's settings read nothing at run time (no frames): the pick's `mint` named an
   empty kind. Fixed by reading them with `kind-settings.of` (`d8146a8`).
2. A block's `on thawed` (an event it raises on its own cells) was dropped without a
   word: only `every`, `use` and `catch_up` reached the block system. Fixed by hearing
   host event 26 (`20432d1`).
3. An amount call's refusal dropped the engine's own words: the pick's failure said
   "the amount call failed" and not the engine's `unknown-target`. Fixed: each
   refusal that carries words says them after this compiler's (`7f3d171`; section
   9, 16).
4. Not fixed, a check it lacks: the probe block's first property name, `up`, is
   reserved by the engine, which refused the mod at boot though the build took it. The
   probe uses `rise`; checking the reserved names at build time is on the later list
   (section 10).

## 5. In the game

Not run. In the game a nightbloom's stages do not look different until E14 (per-state
models), and a data patch of `grow_time` waits for a restart (E10): `docs/limits.md`.

## 6. Costs: bytes

**Nothing unused costs a byte.** The mods the spec names are byte for byte what this
compiler built before the rung, against the same engine, but for the amount fix's
words in the two that make amount calls (the coin mod and the auction house's). The
nova and the belt
(`freeze_backend.rs`), the grapple (`grapple.rs`), the coin mod and the towers
(`rung10_bytes.rs`) are pinned exactly. Their pins moved only with the engine's
contract: from `538e84f47` and `6ca32c3db` the nova and the belt are 1,156 bytes more
(1,072 shipped), the coin mod 1,156 and the towers 1,165, in the contract each
component carries; this compiler at `56d2a54`, before it built on those engines, gives
the same bytes against them. The nova offers the trait it searches (its puddle), so it
searches as it did. The coin mod's pin moved once for this compiler: 320 bytes (36,338
to 36,658), for its amount calls' refusals saying the engine's words (section 9, 16),
re-set by the orchestrator for that cause. The auction house's mod is held by its gate in its test, not
pinned; built at the rung's start (`a6989f2`) and before the amount fix against
`bc0cc1761` it was 57,196 bytes both times, as were the coin mod (36,338), the towers
(76,829) and the door (36,236). The amount fix makes it 57,688 (shipped 46,909, under
its gate of 48,183); the towers and the door don't move.

**Each row** is the shipped bytes one mod has more than another that differs from it
by one thing (`crates/patina-db/tests/blocks.rs`), gated at what was measured and a
tenth, rounded down, in the commit that measured it (`ddef6af`; the last four rows at
the end of the rung). Measured at the end, first use / a further use:

| What | Expected | Measured | Gate |
|---|---|---|---|
| A block (the handler system) / a further type | 2,000 to 3,500 / 600 to 1,000 | 3,435 / 1,338 | 3,774 / 1,467 |
| A property read | 300 to 500 / 30 to 60 | 1,771 / 25 | 1,948 / 27 |
| A property write | 400 to 700 / 60 to 120 | 2,656 / 8 | 2,921 / 8 |
| A property read / write, of a further type | | 807 / 1,276 | 887 / 1,403 |
| A further block timer | 100 to 200 | 990 | 1,084 |
| `on catch_up` | 400 to 700 | 1,351 | 1,477 |
| A block's `on use(player)` | 300 to 500 | 2,495 | 2,742 |
| `block_at` / `is_empty` / `set_block` | 300 / 150 / 600, then 40 to 120 | 2,140 / 558 / 2,399, then 72 / 36 / 65 | 2,354 / 613 / 2,638, then 79 / 39 / 71 |
| `block.near` | 200 to 400 / 40 to 80 | 1,157 / 25 | 1,272 / 27 |
| `is_night` | 150 to 250 / 30 | 435 / 18 | 478 / 19 |
| `random(in:)` / `random_offset` | 250 to 400 / 150 | 520 (69 more) / 548 | 572 (75) / 602 |
| `mint` and `receive` | 600 to 1,100 | 1,776 | 1,837 |
| A block offering a trait | 800 to 1,500 | 3,711 | 4,082 |
| A task on a block | 500 to 1,000 | 8,097 | 8,906 |
| An entity task / a task on a block beside it | | 4,284 / 3,921 | 4,712 / 4,313 |
| `emit` from a block | 200 to 400 | 902 | 992 |
| The nightbloom's mod, shipped | 12,000 to 20,000 | 28,409 | 29,656 |
| The conveyor's mod, shipped | 10,000 to 16,000 | 21,646 | 23,810 |

Since stage 7, reading a block's settings with `kind-settings.of` added 1,343 bytes to
the nightbloom (26,960 then): it reads `petal` while it runs. A block whose settings
are read only for its timer's interval links none of it ("a block, first" moved by 4).
The amount fix added 106 more, to its mint and receive.

**The spec's guesses were 2 to 8 times low**, for three things the guesses left out:

- **The refusal words.** Every host call that can fail is followed by the words for
  each way it can, in the run's failure: what was refused, how, and the engine's own
  words. Built with every refusal a bare trap instead (before the amount fix), the
  nightbloom is 23,256 bytes, not 28,303: the words are 5,047 bytes of it (18%), and
  the conveyor's 3,121 of 21,646. A first `block_at` is 1,109 without them, `is_empty` 266, a property read
  1,045, a write 1,629.
- **The cell entry.** Each handler run, offered call and resumed task reads its cell
  through this tick's drafts (`block-at`) into the run's cell record, with its
  refusals: one function, but in every block mod.
- **The decoders.** The block system reads the engine's records (host events 26 to 29)
  field by field, with a skip for every field and variant it does not read, and a
  block's settings arrive as RON text that is parsed by type.

**The polish list**, each with its target shape and what it would save; none is done
in this rung.

1. **One table of refusal words per module**, shared by every property, `block_at`,
   `set_block` and the other host calls: each call names its error's case and a row of
   the table, and one function says it. Today each call site's refusal is its own
   chain of cases and texts. At most the 5,047 bytes above for the nightbloom (3,121
   for the conveyor); with the table and a call a site left, about 3,000.
2. **One settle routine per module**, shared by entity tasks and block tasks. Measured:
   a mod's first entity task costs 4,284 bytes, and a task on a block in a mod that
   has entity tasks already costs 3,921 more (8,097 alone): the two loops share the
   task runtime but each has its own stack, wake and settle steps. One routine taking
   the owner's form would save most of the 3,921, less the block side's own (taking its
   due tasks, entering the cell): about 3,000.
3. **A property read and write through one helper per mod.** Today each block type and
   property has its own slot cache and its own read and write, with their refusals: a
   property of a second type costs 807 bytes to read and 1,276 to write. One helper
   taking the slot's cache would make that about 100 each: about 700 and 1,150 saved
   for each further type and property.
4. **Where `offering-near`'s cost an entity goes.** Against `entity.offering`, rung
   9's search across mods costs 40 fuel and 0.2 µs more for each entity it finds
   (1,877,552 against 1,837,512 fuel, 2,566 against 2,365 µs at 1,000): the engine
   builds a found thing per entity (the tick's handle table, the distance) and the
   caller reads 88-byte rows where it read 24. To measure, split between the two,
   before deciding what to cut.

## 7. Load, measured

`e2e/manifold/tests/crops_load.rs` and `beltworks_load.rs`, at release, the test
binaries pinned with `taskset -c 0-3`: CPUs 0 to 3 are four of the laptop's full-speed
Zen 5 cores (5.16 GHz; their SMT siblings are 12 to 15, and 4 to 11 and 16 to 23 are
the Zen 5c cores at 3.29 GHz). The lease held the machine alone. The server runs at 40
ticks a second. Fuel is gated at what was measured and a tenth, rounded down, in the
commit that measured it; times are printed. The engine's ledger reads 0 for a run's
wall time (rung 10's list), so the only times here are a tick's.

**Each run** (its label's fuel; "all in" adds the block system around it: the record
read, the nested run, the kind's settings once a batch):

| Run | Expected | Measured | Gate |
|---|---|---|---|
| A growth run that grows | 5,000 to 9,000 | 741 (1,863 all in) | 815 |
| A growth run that returns by day | 2,000 to 3,500 | 284 | 312 |
| A growth run at stage 4 (it spreads when its draw lands on an empty cell over grass: 4 of 30 did) | 7,000 to 12,000 | 696 | 765 |
| A use at stage 4 (a mint of 2 to 4, a receive, a write) | 7,000 to 12,000 | 596 | 655 |
| A catch-up run | 3,000 to 5,000 | 409 | 449 |
| The nova's press, 1 conveyor / 50 | +5,000 a conveyor | 1,580 / 16,868: +312 a conveyor to the caster | 1,738 / 18,554 |
| A conveyor's `freeze`, called from the nova (the conveyor mod's fuel) | | 4,176 (4,691 for the first, which asks its slot) | 4,593 |
| A thaw resuming | 2,500 to 4,000 | 447 | 491 |

**The growth tick** at the example's 8-minute mean, over 2,400 ticks (the block
system's fuel; runs a tick = N / (480 x 40)):

| Blooms | Runs a tick | Fuel a tick, mean / worst | Expected | Gate (mean) | A tick, mean / worst |
|---|---|---|---|---|---|
| 1 | 0.00005 (1 run in the window) | 1 / 4,414 | under 10 | 1 | 2.5 / 5.8 ms |
| 992 | 0.05 (137 runs) | 238 / 5,744 | about 600 | 261 | 2.9 / 6.8 ms |
| 99,200 | 5.2 (12,483 runs) | 10,420 / 23,348 (0.01% of a mod's 100 million) | about 60,000 | 11,462 | 3.2 / 5.8 ms |

A tick's time is the whole server's, the player's connection included: 2.5 ms with
one bloom, 3.2 ms with 99,200. All in, a run costs 2,003 fuel at 99,200 blooms and 4,174
at 992: each call of the block system has its own cost (taking the records, the
kind's settings), shared by the runs of its tick. Three runs at release gave the same
fuel, figure for figure (the window's draws are seeded and its ticks the same); only
the chunk's catch-up moved, 429,578 then 429,432, as its missed runs are counted
from the time the server was off.

**A stress figure:** 99,200 blooms at a 5-second mean, about 500 runs a tick (the
engine's run budget is 4,096). 645,429 fuel a tick in the mean, 775,782 at worst (0.8%
of a mod's 100 million); a tick 4.6 ms in the mean, 7.4 at worst. The engine counted 297,675 runs over 600
ticks: none late (a tick or more after it was due), none refused at the edit step, no
batch left untaken, and no run's edits still waiting after its tick; no problem was
said. At this size a creator meets neither the run budget nor the edit-apply budget.

**A chunk of 1,000 catching up in one tick** (992 blooms, the server off ten seconds
with the world's offline credit set): 992 catch-ups, 429,578 fuel in their labels (433
each; gate 472,535), and the block system's tick 2,891,870 fuel all in (expected 3 to
5 million). About 2,400 a catch-up is the system around the handler, not the handler:
worth a look with the polish list.

**Why the fuel is a tenth of the guess.** Fuel counts the module's own instructions. A
host call (`block-at`, `sun-of`, `count-near`, `set-block`, `mint-stack`) costs the
caller only the instructions that make and read it; the engine's work is not fuel. The
spec's guesses priced the calls as if they were.

## 8. Ladder

21 parse, 17 check, 28 mistakes, 16 compile (`docs/ladder.md`): the nightbloom and the
conveyor compile; b1 to b3 and r2 pass with help and fix.

## 9. Calls made

For `docs/decisions.md`, which this rung did not edit. The answers to the spec's
eighteen questions are built as answered; these are mine.

1. A definition is found by the driver from `data/declarations/blocks.ron`, and by
   the ladder from a folder's `*.block.ron`, by the `<mod>__` prefix.
2. A component's timer with `~` or `chance:` is refused (P0451): an entity's timer
   runs exactly.
3. The range pass: `missed` is at least 0; `random(in:)`, `min` and `max` are
   followed; a call of the block's own functions, a block edit, a loop and a wait each
   forget what was known.
4. A timer is named by how often it runs as written, its form included: `every
   ~8min` and `every 8min` are two timers.
5. A block's interval counted in ticks is refused (P0475): how long a tick is, is the
   world's to say.
6. `random`'s subject is the run's (an entity's lasting id, or a hash of the block's
   world and place); its site mixes the call's place, the mod's name and the run's
   count of draws, which each run starts again.
7. `ItemStack.mint` of 0 gives none without asking the engine; below 0, or past what
   the engine counts, fails the run in words.
8. Setting a property to what the cell holds is no edit; a write is kept in the run's
   cell record, so the run reads what it wrote.
9. A block's settings are read with `kind-settings.of` once for a batch of runs (a
   handler record, an offered call, a resumed task), and only for a block whose code
   reads one while it runs. A setting the interval reads is the definition's at load
   (E10). The defaults are declared as RON text.
10. The block system's handler declares only the bits of the events its blocks hear
    (26 to 29).
11. A block's event is heard on its cell by the handlers of the type the cell held
    when it was raised (the event's `block_type`); it is not checked again when it
    is heard.
12. A block hears only the events it raises on its own cells; hearing another
    holder's is refused by the build.
13. A block's handlers never reach the entity system: the entity dispatch passes
    blocks over.
14. `world.set_block`'s `unloaded`, `protected(reason)` and `busy` are the script's
    `EditError`; any other refusal fails the run in words.
15. Things never cross mods: the wire has no case for `Ty::Thing` (a `pub` trait's
    function can't take one), so a thing's call never depends on either mod's width.
16. An amount call the engine refuses with words of its own (`other(code)`,
    `not-permitted`'s reason) says them after this compiler's ("the amount call
    failed: unknown-target"), as every other host call's refusal does. Before, the
    amount glue dropped them, against the rule for a host call's answer (decisions,
    Failure). The coin mod's pin moves by 320 bytes for it (section 6).
17. The e2e mods key their blocks under their own ids (the namespace rule for kind
    settings), and their player packs give a bag and a drop archetype.

## 10. The later list

**The compiler's:**

- A build-time check of every host call's permission against `[permissions] uses`
  (decided 2026-11-16: not `build.state` alone).
- The engine's reserved block property names (`RESERVED_NAMES` in
  `manifold-block-model`, `up` among them) checked when the definition is read;
  today the engine refuses the mod at boot.
- A block hearing another holder's event is refused by the backend in words; it
  belongs in the checker.
- A block event heard after its cell changed runs on what the cell holds.
- The polish list (section 6).

**The engine's:** E10 (a timer's interval felt when its setting changes; a reload
that re-registers a changed timer), E11, E12 (`on use` makes a type usable), E13,
E14 (per-state models, light and drops), E15, E17, and question 6's claim question.
Found here:

- **`offering-near`'s reach** (found by the final run): it refused a shape past 32
  cells, so a trait search wider than 32 m, which worked through `entity.offering`
  before this rung, failed its run. The engine is fixing it at the source (a
  per-chunk count of offering cells; no cap). **In** `4e9c3f626`: it takes any shape
  the region query does (up to 256 m), reading only chunks that hold a cell of a type
  a loaded mod offers on; a cell of a type no loaded mod offers on is not found.

- **A failed block run takes its record with it.** A timer's runs of one tick (or a
  type's catch-ups) are one record, and a failed call drops the record it failed on.
  To undo only the run and say it once with a count, as the spec says, the engine
  would blame a cell within a record, or hand one cell a record.
- **The test harness:** a way to save (or evict a chunk) inside a test, for the
  catch-up's "far off" route; today it autosaves once an hour. And block sources
  declared in its session (`declare_block_sources`, as the hosts do), so a test can
  edit a block's definition live; today a data change reaches a block only across a
  restart there.
- The cost ledger's wall time for a run reads 0 (rung 10's list), so section 7's
  times are a tick's.

## 11. Not built

Reading another block's properties (`world.block_at(p)?.stage`); hearing a
trait's event from another mod; a block's `on placed`, `on broken` and `on neighbour
changed` (neither example has one; the engine delivers them in event 27); a run
undone alone and said once with a count (the engine's, section 10); a block's stages
looking different (E14); a timer's interval felt on a setting's change (E10).

## 12. Commits

`449f5b1` syntax · `42ad60b` names and types · `ccc419e` ranges, b3's place ·
`d742fc5` `set_block`'s label · `e6362df` lowering · `1b48d2d` draws, mints, timer
forms · `6b774e4` P0970 · `56d2a54` properties, `near`, `receive` · `839cef3` offers,
tasks, events, the nova finds blocks · `1dccf7a` the e2e lock · `bb4d393` `build.state`
at the line · `7f99efa` the block system on 27 to 29 · `9f7262a` `set_block`'s actor ·
`50076e6` a thing's width · `ddef6af` bytes · `d8146a8` the nightbloom end to end, kind
settings · `20432d1` event 26 · `cb0c43f` the rest of stage 8 · `3bfb1a0` ladder ·
`7dd8c8d` load, gated; fmt · `7f3d171` the amount words, a setting from data ·
`bd4d7f1` fmt · `5992633` this report and `docs/limits.md` · the last, `bench_across`'s
time pins re-set.
