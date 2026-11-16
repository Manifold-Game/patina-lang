# Slice 12: the creature hook

The twelfth rung of the ladder: a creature whose brain is data and whose script fills
in what data can't say. One example, `examples/scripts/07-creature-hook`, the magpie: its
brain (`magpie.brain.ron`) senses drops, chooses to steal the shiniest, and flies it home;
its script (`magpie.pta`) weighs a drop (`shininess`, a score), hides the treasure
(`hide_treasure`, a task that waits and can be stopped), and befriends whoever gives it
something (`on given`). Three mistakes: g1 (a score that changes something), g2 (a task
with a way out that doesn't say how it went) and g3 (a brain naming a function the
script hasn't got).


**What is true at the end, in short.**

- **The magpie checks, compiles, links and runs against the engine** as written: it weighs
  drops, steals its favourite, flies it home and hides it, gives up at a full nest, flees
  when hurt mid-hide, takes gifts, befriends the giver and never steals from them, across a
  rejoin too. Folder 07 passes every rung of the ladder.
- **g1, g2 and g3 are said word for word**, message, help and fix, and each fix applied
  checks.
- **A brain file is checked against the script both ways** [H2]: every `Script("…")` names
  a member of the right shape, in this mod or (`mod:name`) a dependency's `pub` surface,
  and a function a brain names can't be taken away unnoticed.
- **A score, a condition or a target changes nothing** [H3], checked through every
  function it calls; **a task** says how every way out went [H4], and its stop runs its
  `defer`s [H5]. Memories are typed by the kind data declares [H6].
- **End to end** (section 4): all 15 tests of `e2e/manifold/tests/magpie.rs` pass;
  `probes_server.rs` gains the jay, a creature probe. They found three defects of this
  compiler's (a value read only by an `emit` after a wait was not kept; `look_at` held the
  look a task should let go; a misleading refusal) and two of the engine's (E22, E24), and
  showed the engine's E7 report was the compiler's own.
- **Nothing unused costs a byte:** the eight pinned mods are byte for byte what `main`
  builds against the same engine (section 6).
- **Bytes** are under or near the spec's guesses, five rows over with the reason
  (section 6); **fuel** is gated (section 7). A score call is 2,944 fuel against a guess of
  400 to 1,000, measured part by part; most of it is decoding the item settings to text,
  on the later list.
- **The in-game run: not run.**

The work is on `rung/12-creature-hook` (the PC worktree `patina-lang-rung8`), cut from
`main` at `be904c2`, built against the engine at `e1e4c209e2` (E5, E1, E2, E3),
`2cb56edc43` (E6, E7, E8, E21), `f3b1684d04` (E4, E9 to E12, E18) and `3d6c4da4b0` (the
costs, the ground's loaded-chunk refusal), `4c326d67a4` (E22, the E7 tests, E23) and
`97dc000041` (E24, E25: the final head; `contract_hash` `0f056068c1ff26af`). All builds, tests and clippy ran on the laptop under the lease; nothing
was pushed to `origin`; the engine checkout was never written to. `docs/decisions.md` is
not edited: the calls made are in section 9.

## 1. The engine

**Stage 0** (`specs/rung-12-stage0.md`) found: a magpie with nothing worth doing scored
every think (E18 fixed it: an idle selection waits for its heartbeat); the corpus's brain
form is not the engine's (the corpus keeps the design form, the e2e mod ships the
engine's); a player's body keeps its lasting id across a rejoin; a `face` on an agent was
held past its task (E9). Its probe went in stage 8, its findings settled.

**Asked of the engine, and where each stands.**

| | What | Where it stands |
|---|---|---|
| E1 | A hook stages its agent's declared components, pending writes laid over | **In** `e1e4c209e2` |
| E2 | A task's frames and wake on the wire, kept in the task's slot (16 KiB cap) | **In** `e1e4c209e2` |
| E3 | A stop goes to its own hook, under the hook fuel cap, charged to the AI | **In** `e1e4c209e2` |
| E4 | A running task stops when its creature leaves (despawn, reload, unload) | **In** `f3b1684d04` |
| E5 | A bare `Script("name")` links in the brain's own mod; `mod:name` in another | **In** `e1e4c209e2` |
| E6 | The carry from guest code: `carried`, `put-down`, `take-carried` | **In** `2cb56edc43` |
| E7 | A drop read: kind, count, `dropped-by` (a player's body by its stored id) | **In** `2cb56edc43`; the three variants' tests in `ca323b2170` |
| E8 | A play on an entity, checked at the call | **In** `2cb56edc43` |
| E9 | A task's own look is not held, and is let go when it ends | **In** `f3b1684d04`; through guest code since `2ef9584` |
| E10, E12 | Fail and exit codes, and where a brain may name script code, in `host.json` | **In** `f3b1684d04` |
| E11 | A bundle write in a `read` or `pure` call fails its run | **In** `f3b1684d04` |
| E18 | An idle selection waits for its heartbeat or a wake | **In** `f3b1684d04` |
| E21 | A list setting written in data | **In** `2cb56edc43` |
| E22 | A running activity keeps the target its own `PickUp` took while it carries it | **In** `675487031d` |
| E23 | The test harness joins as a chosen identity (`Server::join_as`) | **In** `4c326d67a4` |
| E24 | While a carrying run holds its target, the same activity's other targets aren't candidates | **In** `97dc000041` |
| E25 | A brain hook's presentation ops on its own agent are authorized by the brain link, not the owner | **In** `97dc000041` |

**Found here:**

- **The steal ended at its own pick-up** (stage 8): `PickUp` clears the memory the steal
  targets, and with no candidate left selection halted the running activity before the
  flight home. Asked as E22; the example stays as written.
- **E7's `gone` was the compiler's**, not the engine's (section 4).
- The harness gave a joining client its identity by the order it connected, so a rejoin in
  one session came back as someone else. Asked as E23.

## 2. The compiler

By stage, each with its commit (section 13).

- **Brain files** (stage 1): read in both forms (the engine's one value or list a file,
  the corpus's several values a file); the driver reads `data/brains`,
  `data/state_trees` and `data/memories` (memory kinds from dependencies too); the ladder
  hands a folder's `*.brain.ron` and `*.memories.ron` to its mod and counts a `.ron`
  mistake.
- **Names and types** (stage 2): the prelude's creatures section (`Brain`, `Memory`,
  `Animation`, `ItemDrop`, the `Carrier` stand-in, `Container`, `look_at`,
  `play_animation`, `Fail`, `Outcome`, `given`); a brain checked against the scripts both
  ways (P0480 to P0490, g3); memories typed by their kind; `Outcome`'s `failed` with a
  case default; a `let` list as a setting, and `list.contains`.
- **Rules** (stage 3): the compute-only pass (P0491, g1), through every function called,
  from the host's `call_modes`; every way out of a task (P0493, g2); no `wait until` or
  `start` in a task (P0492); question 2's rule A, a handled failure undoing its arguments'
  work too. Then `mod:name` against a dependency's surface, `if let` over a failing call,
  and the false "might vanish" after `else`.
- **Lowering and the interpreter** (stage 4): the magpie runs in the interpreter, hooks
  answering as the engine's wire does.
- **Saves and reload** (stage 6): section 3.
- **The backend** (stage 5), against the engine as it landed: hook entries for a score,
  a condition, a target and a task's start, resume and stop; `brain_hooks` declared with
  each function's access; the frames and the wake on the wire; the creature's members
  (memories, drop reads, the carry, `put`, `put_or_drop`, `look_at`, `play_animation`);
  `on given` heard, its stack lifted from its slot inside the handler's run. The slot
  table and the `Fail` list are the host's (E10, E12): the compiler keeps no list of its
  own.
- **After the end-to-end run**: a value read only by an `emit` after a wait is kept
  across it (`d36d558`).

## 3. Saves and reload

A brain task is never saved: its frames are the engine's while it waits, and a component
with a waiting hook adds nothing to its saved parts (the ledger is the same with and
without the wait). A hook's body edit applies live. Code reloaded under a waiting task
carries on when its wait, and what it keeps across it, is as it was; otherwise the task
fails `other`, the problem says why, and the old code's `defer`s don't run (E17). A
restart mid-task: nothing resumes, the carry is released, the brain chooses afresh
(`a_restart_mid_task`: the restored magpie's first task is the steal's claim, and its
pick-up succeeds).

## 4. The done checks

One run at `2d77e9d` on `97dc000041`, the lease alone (`~/patina-logs/r12-final.log` on the
laptop):

- **fmt:** clean. The e2e workspace's own check lists five files of rungs 9 and 10
  (`auction`, `auction_load`, `kept`, `tower_load`, `towers`), untouched by this rung, as
  at rung 11's end.
- **The compiler suite:** 786 passed, 0 failed, 0 ignored. (The spec counted 706 before
  the rung.)
- **The ladder:** holds, 21 / 18 / 31 / 17.
- **Clippy over the workspace:** clean.
- **The whole end-to-end suite:** 137 passed, 0 failed, 0 ignored. (118 before stage 8;
  the stage 0 probe's two went, and magpie.rs's 15, magpie_load.rs's 5 and the jay came.)
- **Clippy over the e2e workspace:** it fails on lints in six older test files (`freeze`,
  `frost`, `koth`, `towers`, `counter`, `fields`). All but `counter.rs:46` were listed at
  rung 11's end too. This rung's test files are clean. Not fixed here.
- **At release, pinned:** rung 8's gates, rung 9's and rung 10's load tests, rung 11's and
  rung 12's. Every gate holds. One run of rung 11's `a_stress_figure` failed
  `support::watch`'s check that the presser compares its predictions within 20 steps.
  Three reruns pass (alone, and with its target in order), with its counts as at rung 11's
  end.

**End to end** (`e2e/manifold/tests/magpie.rs`, `tests/mods/patina-magpie`):

| Test | Shows | Stands |
|---|---|---|
| `a_magpie_leaves_dull_things` | a pebble scores 0 (the trace's `shininess` input); the steal is never chosen | passes |
| `a_favourite_is_claimed_and_grabbed` | a nugget scores 1; claimed, reached, picked up into the `mouth` socket | passes |
| `a_gift_befriends` | into the nest; `befriended` heard; the friend is the giver's body; the impulse follows; a gift to a full nest lands beside it; nothing made or lost | passes |
| `a_gift_needs_item_edit` | without `item.edit` the lift is refused, "the mod may not take what the creature was given: item.edit"; the coin stays in the crop | passes |
| `never_from_a_friend` | Ada's drop scores 0 and is left; Bob's is taken | passes |
| `the_hook_cost_is_the_ai_budgets` | `AiHookReport` names `shininess` with its calls, fuel and work units | passes |
| `a_skipped_score_is_zero` | at degradation 4 a Reduced magpie's score is skipped, traced, and counts 0 | passes |
| `a_live_edit_of_a_hook` | `shininess` edited: the next selection steals the pebble it left | passes |
| `a_magpie_steals_its_favourite` | into the nest; `hid` heard once with the nugget; the drop gone; nothing made or lost | passes |
| `a_full_nest_gives_up` | the hide fails `full`; the nugget at the magpie's feet; the brain chooses again | passes |
| `stopped_at_its_wait` | hurt while waiting (a damage stimulus): it flees; the hide stops at its wait; the `defer` drops the nugget; no `hid` | passes |
| `a_task_lets_go_of_its_look` | `look_at` turns the head without holding it, and the look is let go when the task ends (E9) | passes |
| `a_restart_mid_task` | nothing resumes: the restored magpie's first task is the claim, and its pick-up succeeds (the carry was released); beside its nest, it hides the nugget again once | passes |
| `an_unload_stops_the_task` | taken offline mid-wait and brought back (as the engine's E4 tests do; the harness can't evict a chunk): the nugget lies once, nothing hidden | passes |
| `never_from_a_friend_across_a_rejoin` | Ada leaves and joins again as herself (`join_as`): her nuggets from before and after are left; Bob's is taken | passes |

`probes_server.rs`'s `what_rung_12_added_runs` (the jay, `tests/mods/patina-probes`): a
condition hook gates its activity; it flies to a target held in a `var`; `remember` and
`recall` of a flag, an int, a number, a place and an entity come back as written, and the
engine holds the same values; `forget`; `for: 0.5s` lasts 20 ticks, not the kind's ten
seconds.

**Defects found and fixed here:**

- **A value read only by an `emit` after a wait was not kept** (`d36d558`). The analysis
  that decides what a wait keeps skipped an `emit`'s values. The magpie's hide reads
  `loot` before its wait and only in `emit hid(loot.kind)` after it, so the resume read
  handle 0, and the engine rightly answered `gone`. Reported first as an engine defect
  (E7); the engine couldn't reproduce it, and the trace showed the compiler's. Tests in
  the interpreter and at the module level, each failing before the fix.
- **`look_at` held its look** (`2ef9584`). It lowered to `brain.hold-look`, a look held
  from outside the brain, which outlived the task: the very thing E9 prevents. It is now
  the `face` entity op toward the point, as spec 1.8 says, and E9 lets it go when the task
  ends. The magpie is the world's, so the engine first asked `entity.others` for it; since
  E25 a hook's face on its own agent is the brain link's to authorize, and the test mod
  lists no `entity.others` (`f63661e`).
- **A gift's refused lift blamed the container's access list** when the engine's reason
  was a node the mod's `uses` lacks (`c866d0e`). It now says what happened and the
  engine's reason after.

**The engine's, found here:** E22 (a steal ended at its own pick-up, its target memory
cleared) and E24 (a carrying steal replaced by another target of the same activity that
scored the same, after which its pick-up fails `full` for good; one magpie with ten nuggets
hid one in 2,400 ticks).

Three of this session's test assumptions were wrong, and the engine right: writing
`last_hurt_by` alone wakes no selection while an activity runs (real damage sets the
damaged bit, so the test hurts with a damage stimulus); a halted activity traces no task
exit; a restored magpie beside its nest re-steals at once.

## 5. In the game

Not run (no game launch, by the rules).

## 6. Costs: bytes

Shipped bytes (a component without its names), each row the difference between two mods
that differ by one thing (`crates/patina-db/tests/creatures.rs`), gated at measured and a
tenth, rounded down, asserted in the commit that measured them (`a30ef5f`).

| Row | Measured | Gate | Spec's guess |
|---|---|---|---|
| the hook entry and a first score | 2,324 | 2,556 | 3,000–5,000 entry + 1,200–2,500 score |
| a score hook, further | 529 | 581 | 300–600 |
| a condition hook, further | 384 | 422 | 300–600 |
| a target hook from a setting, first | 774 | 851 | 1,000–2,000 |
| a target hook from a setting, further | 487 | 535 | 200–400 |
| a task hook, first, no entity task | 3,907 | 4,297 | 7,000–11,000 |
| a task hook, further | 2,147 | 2,361 | 1,000–2,000 |
| a task hook beside entity tasks, first | 3,218 | 3,539 | 3,000–5,000 |
| `Outcome`'s failure and its fail code, more | 37 | 40 | 100–300 |
| `brain.recall` (an Entity kind), first / further | 1,017 / 73 | 1,118 / 80 | 800–1,500 / 60–150 |
| `brain.remember`, first / further | 1,017 / 44 | 1,118 / 48 | 800–1,500 / 60–150 |
| `ItemDrop.kind`, first / further | 1,857 / 67 | 2,042 / 73 | 800–1,500 / 40–80 |
| `ItemDrop.dropped_by`, first | 1,229 | 1,351 | 800–1,500 |
| `Carrier.held` and `drop_here`, first | 1,269 | 1,395 | (1,500–3,000 with `take`) |
| `Carrier.take` with `Container.put`, first | 3,305 | 3,635 | (`put` 1,500–2,500) |
| `Container.put`, further | 100 | 110 | 60–120 |
| `put_or_drop` beside `put`, more | 1,558 | 1,713 | 600–1,000 |
| `on given(stack, by: Player)` | 3,825 | 4,260 | 2,500–4,500 |
| `look_at`, first / further | 3,993 / 16 | 4,392 / 17 | 600–1,200 / 50 |
| `play_animation`, first / further | 829 / 15 | 911 / 16 | 600–1,200 / 50 |
| the magpie's mod | 35,948 | 39,542 | 35,000–55,000 |

Over the spec's range: `ItemDrop.kind`, first (the first thing in a mod to turn an item
id back into its key brings that code), `put_or_drop` beside `put` (the ground placement
reads the container's row for its world space and feet), a task further (three entries
and their declarations), a target further, and `look_at`'s first use (below). Before gating, what each task entry repeated
was shared once a mod (a further task 4,165 → 2,147). Since the gates: `on given` is 48
bytes smaller (the refusal's words, `c866d0e`) and the magpie 96 larger (its hide keeps
`loot` across its wait, `d36d558`). `look_at`'s first use is now the `face` entity op,
which brings the checked submit every entity op shares (`2ef9584`): 3,993, and the magpie
35,948. The orchestrator re-set those two gates (`d229dfe`).

**Nothing unused costs a byte** (`crates/patina/tests/creatures_unchanged.rs`): the nova,
the belt, the grapple, the towers, the coin mod, the auction house's mod, the nightbloom
and the conveyor are each byte for byte what `main` (`be904c2`) builds against the same
engine, component and shipped.

## 7. Load, measured

`e2e/manifold/tests/magpie_load.rs`, at release (against `3d6c4da4b0`, then
`4c326d67a4`), the test binary pinned to CPUs 0-3, the lease held alone; runs repeat to
the unit of fuel. Fuel is gated at measured and a tenth; times are printed. A task run's
fuel is read from a tick whose only hook call it was, or with another hook's call in that
tick taken out at what it costs alone.

| Run | Fuel | Gate | Spec's guess |
|---|---|---|---|
| a score call (`shininess`, a dull drop) | 2,944 | 3,238 | 400–1,000 |
| a score call (`shininess`, the favourite) | 3,374 | 3,711 | 400–1,000 |
| a target call (`nest`, a setting's entity) | 2,489 | 2,737 | 200–500 |
| a task's start to its wait (`held`, `look_at`, a play, the wait) | 4,386 | 4,824 | 600–1,500 |
| a task's resume to done (`take`, `put`, `emit`) | 4,740 | 5,214 | 800–2,000 |
| a stop at the wait (its `defer`) | 3,735 | 4,108 | 200–600 |
| `on given` (the lift, `put_or_drop`, `remember`, `emit`) | 3,016 | 3,317 | 800–2,000 |

The target call is 2,457 while the tick still fits a one-byte varint. A resume before its
wake doesn't happen: E2 keeps the wake.

**What a score call is made of** (`a_score_call_by_part`, and a diagnostic run):

| `shininess` | Fuel a call |
|---|---|
| the entry and an answer | 1,105 |
| + `brain.recall(@friend)`, no friend | +84 |
| + `drop.kind == favourite` | +1,434 |
| + `liked.contains(drop.kind)` | +321 |
| (diagnostic) the entry + `drop.kind ==` a literal | +214 |
| (diagnostic) the entry + `favourite ==` a literal | +1,022 |

Most of the cost is reading the settings: a run that reads one decodes the settings part,
and every item setting in it (`favourite`, the three `liked`) is turned from its id into
its key with a host call. Every mod with an item setting has paid this since the crops
and the auction house. The fix is on the compiler's later list (section 10).

**Idle among dull drops**, over a window of 2,400 ticks. **The 100 and 1,000 rows are a
flock near one player, with the engine's `AI_FULL_RANK` = 64:** the engine thinks the 64
agents nearest each player at Full and the rest of a crowd Reduced. The spec's rows
guessed every magpie at Full.

| Magpies | Score calls a tick | Hooks' fuel, window (gate) | Work units, window (gate) | WU a tick, of 720 | At Full | Think step a tick | Tick step, median |
|---|---|---|---|---|---|---|---|
| 1 | 0.025 | 176,640 (194,304) | 240 (264) | 0.10 | 1 | 14.7 µs | 0.51 ms |
| 100 | 2.27 | 16,030,080 (17,633,088) | 21,780 (23,958) | 9.07 | 64 | 154.5 µs | 1.25 ms |
| 1,000 | 19.0 | 135,531,360 (149,084,496) | 182,400 (200,640) | 76.0 | 64 | 1,040 µs | 7.91 ms |

E18 holds: an idle magpie scores at its heartbeat, 0.025 a tick at Full. The AI block's
own measured time reads 0, so the think step's time is the `think` systems' from the
server's own tick report.

**Stealing**, over the same window, each magpie with a nest of its own and nuggets in
reach (against `97dc000041`, two runs the same). Before E24, one magpie with ten nuggets hid
one, stuck carrying the next.

| Magpies | Nuggets hidden | Hook calls a tick (targets, scores, hides) | Hooks' fuel, window (gate) | Work units, window (gate) | WU a tick, of 720 | Think step a tick | Tick step, median |
|---|---|---|---|---|---|---|---|
| 1 | 10 of 10 | 0.54 (1,214, 68, 20) | 3,341,666 (3,675,832) | 5,316 (5,847) | 2.21 | 31 µs | 0.55 ms |
| 100 | 100 of 100 | 4.40 (9,757, 607, 200) | 27,557,226 (30,312,948) | 43,263 (47,589) | 18.0 | 169 µs | 1.43 ms |
| 1,000 | 759 of 1,000 | 18.2 (36,982, 5,127, 1,518) | 118,847,404 (130,732,144) | 182,671 (200,938) | 76.1 | 1,301 µs | 9.96 ms |

The flight's `nest` target, asked every executed tick, is most of the calls. At 1,000 the
crowd's Reduced magpies hide more slowly, and 759 nuggets are hidden in the window.

## 8. Ladder

21 parse, 18 check, 31 of 36 mistakes, 17 compile (`docs/ladder.md`): the magpie compiles;
g1, g2 and g3 pass with help and fix. The mistakes now count `.ron` mistakes; the
questbook's `u2.ron` is one of the misses (quest data is not read by this compiler).

## 9. Calls made

For `docs/decisions.md`, which this rung did not edit. The answers to the spec's sixteen
questions, and the orchestrator's later decisions, are built as decided; these are mine.

1. **Brain files.** The reader takes both forms; a `Script`'s shape comes from the field
   it is given to or the constructor around it (the host's table since E12). The driver
   reads a dependency's memory kinds, but not its brains or trees. The prelude's
   creatures section is last in the file, so every binding above keeps its number.
2. **Error codes P0480 to P0493**: a name no script has (P0480, with the near name and
   its fix in the brain file), two components (P0481), the wrong kind of thing for the
   place (P0482), another mod's function not a dependency (P0483), a world component's
   hook and the event slot, left out with words (P0484), a quantity as a score (P0485),
   what a hook takes (P0486), a kind the brain doesn't list (P0487), a Tick, Tag or
   EntityList kind (P0488), a kind not written out (P0489), a function a brain names
   taken away while watching (P0490), a change in code that only works things out
   (P0491), `wait until` or `start` in a task (P0492), a task's way out that doesn't say
   how (P0493). P0491 is reused for a dependency's function not marked computes only.
3. **Help words** for a condition, a target, an idle score and `random` (the spec gave
   only a score's), and for `wait until` and `start` in a task.
4. **Which `guest:` members only read** comes from the host's `call_modes`; a call on
   another entity, and a call through a trait, count as changes (accepted as
   conservative).
5. **`==`** compares assets by key, and entities (and an `Entity?` with an `Entity`) by
   their lasting ids. A component's event may carry an asset (its key, as text) and a
   `Player`.
6. **A case's values may have defaults** (`failed(reason: Fail = .other)`), so
   `.failed` is `.failed(.other)`.
7. **A `let` list**: refused for placed things, entities and text (P0418), a mixed list
   (P0301); a list of assets declares its keys as data, which the engine reads with E21.
8. **`on given`'s parameters** are matched by position; a handler that names no stack
   leaves the gift where it landed.
9. **`if let` over a failing call** is checked as the `match` it means; P0910 refuses
   only `with` on it. A dependency with an error marks no function computes only.
10. **Hook function names** are `<mod>::<Component>.<fn>#hook`, and `#start`, `#resume`,
    `#stop` for a task; the entries `patina.hook.<Component.fn>#<part>`. A `pub`
    component's `pub` functions that fit a shape are declared as hooks, so another mod's
    `mod:name` links.
11. **A task's frames** are its wake tick, then the engine's own task-stack encoding.
    Asked before its wake, a task answers the same frames and runs nothing. Frames the
    code no longer has fail the task `other`, with the problem's words and a warning; a
    stop with such frames runs nothing (E17's case).
12. **A brain task gets no task system** unless code `start`s it.
13. **A mod with hooks writes back each component's data separately**, as a mod that
    offers trait functions already did.
14. **What every task entry repeated is shared once a mod** (the runtime's state, the
    answer with its frames, the frame check, the call's read).
15. **A carried drop with no lasting id fails the run in words.** (I had given it id 0;
    the orchestrator refused that as a silent wrong answer.)
16. **A refusal's words name what happened**, and the engine's reason follows them ("the
    mod may not take what the creature was given: item.edit").
17. **The e2e mod** ships the brain in the engine's form, stand-in follow and flee trees
    (flee only waits: the engine has no flee task), stand-in item kinds, and the engine's
    fixture pet as its model, written into the test's copy at test time; its graph names
    its play `patina-magpie:magpie_tuck`, the key the script plays. A hurt in a test is a
    damage stimulus from a player, as the engine's AI tests deliver one; an unload is the
    engine's `entity_persistence::unload` and `load_offline`, as its E4 tests do;
    degradation 4 is forced on the AI's scheduler each tick; every brain is traced from
    boot.
18. **The stage 0 probe** went in stage 8, its findings settled elsewhere.
19. **The idle load** is measured with one player: the test asserts the engine's 64-agent
    front and prints the mix, and asserts that every call costs the same only for one
    magpie (more magpies have longer lasting ids to read).
20. **`look_at` is the `face` entity op** (spec 1.8), submitted through the checked
    submit every entity op shares, so a mod that faces logs the ops the apply pass
    refuses, as `turn_part` and `despawn` do.
21. **A task run's fuel** is read from a tick whose only hook call it was, or with another
    hook's call in that tick taken out at what it costs alone.

## 10. The later list

**The compiler's:**

- **Item values keep their ids** (decided C for this rung, A as the end state). Where the
  engine gives an id (a setting, `read-drop`), the value keeps it; its key is fetched only
  where text is needed (a host call that takes a key, an event's or a mod call's wire, a
  string), each such place tested; settings are decoded only when a run reads them.
  Measured: a score call's 2,944 fuel is 1,022 decoding the item settings to text and 214
  for the drop's kind and its compare (section 7). It changes the bytes of every mod with
  an item setting (the crops and the auction house's among the pinned), so their pins are
  set again. Estimate: 4 to 6 hours.
- A build-time check of every host call's permission against `[permissions] uses`
  (rung 11's list; `item.edit` for a gift's lift is one this rung met).
- Memories of a tick, a tag or a list of entities (P0488 today).
- Renaming a function in the studio renames it in the brain files that name it
  (question 11; today P0480 and P0490 say what broke).
- A trait's functions with a declared verdict, so a score may call one (a language
  question).
- `with` on an `if let` over a failing call (P0910 today).

**The engine's:**

- E14 (a hook on an archetype without its component doesn't link, logged once; today
  each call fails in words), E15 (a target hook not skipped under load, only scores),
  E16 (`read` mode may call another mod's compute-only function), E17 (a reload stops the
  old code's running brain tasks first, so their `defer`s run), E19 (a remembered entity
  whose body is not loaded at restore is dropped), E20 (agents whose brains call hooks
  think on the tick thread).
- From the engine job's own list: the ground's residency check for every flow; the
  16 KiB frames' double copy; `take-carried`'s first run of a tick growing with the
  world; a despawned agent's claims and paths; a `face` a task submits on the tick it ends
  outlives the task; three strikes disable a hook for every agent of the mod; the
  inspector's list control (E21); a play's section, rate and duration.
- Found here: the AI block's measured time reads 0.

## 11. The base library

What the example names that the base library doesn't have yet. The e2e mod ships each as
a stand-in under its own keys, and the prelude stands in for `Carrier`, as it does for
`PathFollower`:

| The example names | Stands in |
|---|---|
| `Carrier` (a component: what a creature holds in its mouth) | the prelude's `Carrier`, over the engine's carry (a brain's `PickUp`, E6) |
| `base:follow` (a state tree) | `patina-magpie:follow`: `Follow(target: Target, band: (2.0, 4.0))` |
| `base:flee` (a state tree) | `patina-magpie:flee`: a `Wait` (the engine has no flee task) |
| `base:ambient_creature` (an LOD profile) | `patina-magpie:ambient` (Full to 48, Reduced to 128, dormant) |
| `base:gold_nugget`, `base:copper_coin`, `base:diamond`, `base:glass_bead` (item kinds) | `patina-magpie:` kinds of the same names, and a dull `pebble` |
| an awareness profile for creatures (the engine needs one for a brain with senses; the corpus's form names none) | `patina-magpie:creature` |

The magpie's model, its `magpie_tuck` play and its `mouth` socket are game content, not
the base library's; the e2e mod uses the engine's fixture pet.

## 12. Not built

Memories of a tick, a tag or a list of entities; a score calling another mod's function
(E16) or another entity's or a trait's (counted as a change); a play's section, rate or
duration; renaming across the brain files; a hook on a world component, and the event
slot (P0484, left out with words).

## 13. Commits

`741e979` `1e05caa` stage 0's probe · `b55fbf5` the magpie's memory kinds · `be6b044`
brain files read · `90bdb1f` the prelude's creatures section · `7305f30` checked both
ways · `7c18499` P0490 · `f703bae` `remember`'s label · `f43d146` a brain names its own
hooks bare · `221798d` a `let` list, `contains` · `73ff0ad` fmt · `79e7fe0` `on given`'s
parameters · `f8f2330` a hook's rules · `946145b` the probe on the merged engine ·
`578f4ed` `mod:name` · `a55ac48` `if let`, `else` · `6efb9d3` limits · `ae4fcb6` the
interpreter · `2a5aed9` saves and reloads · `9193b4d` the host's tables · `5bb10da` hook
entries · `b17e9b5` the creature's members · `d3c40d1` `on given` · `d653312` the
component validates · `24ad9e2` no lasting id · `a30ef5f` bytes · `c866d0e` the refusal's
words · `e7022af` the magpie end to end · `c368444` the jay · `bb5f606` the probe goes ·
`69c6543` load · `d36d558` a value an emit reads after a wait · `9305d7e` the waits ·
`927c6db` these drafts · `2ef9584` `look_at` is the `face` op · `f232835` the steal to its
end · `39337f1` each task run's fuel · `d229dfe` two gates re-set by the orchestrator ·
`77eac79` the drafts after E22 · `f63661e` no `entity.others` (E25) · `3bc3945` stealing,
gated (E24) · `2d77e9d` the drafts after E24 · the last, this report's done checks.
