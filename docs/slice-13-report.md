# Slice 13: the questbook

The thirteenth rung of the ladder: quests as data, kinds of task and reward as code, and
progress that any mod can add to. One example, `examples/scripts/11-questbook`: a realm
component (`Questbook`) hears what happens to players (`realm.happened`), counts it toward
the open quests of each player's book (`QuestProgress`, or their party's), opens the next
quests as others complete, and pays rewards on a claim. Chapters are data
(`harvest.quest.ron`), checked like code. Two mistakes: u1 (a struct function that acts
without saying so) and u2 (quests that require each other in a circle).

**What is true at the end, in short.**

- **The questbook checks, compiles, links and runs against the engine** as written:
  pickups (merged in a tick by the summed raise), kills on the killer's side, a report
  from another mod through a call between mods, completion and the next quest opening with
  what is held, claims of items and of coins minted into the purse through the currency's
  mod (once, the whole claim undone when a reward fails, the bag's overflow on the ground),
  a book that opens when its player arrives, data edits followed (a lowered goal
  completes, renamed quests keep their progress), and every count kept across a restart.
- **u1 and u2 pass**: each first error has its line, token and message exactly; u1's fix
  and u2's help and fix differ from what their `.expect.json` say. Every script of folder
  11 parses, checks and compiles.
- **End to end** (section 4): all six tests of `e2e/manifold/tests/questbook.rs` pass,
  the party's among them, once the engine fixed the two defects it found (E9, E10).
- **Nothing unused costs a byte:** the pinned mods are byte for byte what they were, or
  smaller where a compiler defect this rung fixed shrank them (section 6).
- **Bytes** are gated (section 6). **Fuel** is gated per run and over a load window
  (section 7). Several rows are over the spec's guesses, each with its reason; the largest
  is a `happened` run's chapter decode, which the spec named as the term to watch.
- **1,000 players** picking up are measured and gated (E12 let the harness join them), and
  a pickup's fuel is flat in the players connected (E13: a player found directly, not in
  the list of everyone): 34,621 at 100 players, 34,599 at 1,000.
- **The in-game run: not run.**

The work is on `rung/13-questbook` (the laptop's `patina-lang-rung8`), built against the
engine at `9f274b2086` (stage 0), `243a56ed20` (E0, E1, E8), `ff43d974f7` (E3, E5, E6),
`13a6cd5f48` (E4, E7), `bd77444565` (E4's signature), `09fcd5bd34` (E9 to E12) and
`07155eef37` (E13; the final head, `contract_hash` `a2b196d7cc5f68f2`). All builds,
tests and clippy ran on the laptop under the lease; nothing was pushed; the engine checkout
was never written to. `docs/decisions.md` is not edited: the calls made are in section 9.

## 1. The engine

| Ask | What | State |
|---|---|---|
| E0 | the harness keeps the frames after a join's accept for the presser | merged (`243a56ed20`) |
| E1 | data kinds on the published surface (`Data.entries`, `revision`) | merged |
| E3 | a kill heard on the killer's side, with the victim's archetype key | merged (`ff43d974f7`) |
| E4 | a summed raise (`raise-summed`, `ScriptEventSummed`) | merged (`13a6cd5f48`; its signature `bd77444565`) |
| E5 | `PickedUp.count` is what the picker took | merged |
| E6 | a realm change carries the player's lasting id (`PlayerEnteredRealm`) | merged |
| E7 | a currency's owner grants minting in data (`mint_grants.ron`, `item.mint-granted`) | merged |
| E8 | the loader accepts `data/declarations/data_kinds.ron` | merged |
| E9 | a run's write to a component it inserted the same run is lost (writes applied before inserts) | merged (`09fcd5bd34`) |
| E10 | an `Option` field can't take a data default (`shared_by: TeamKind? = Party` is none at run time) | merged (`09fcd5bd34`) |
| E11 | `teams.members` of a non-team answers `Ok([])` where the contract says `gone` | merged (`09fcd5bd34`) |
| E12 | the harness joins at most 256 distinct players (`Identity::seeded(u8)`): the 1,000-player load row | merged (`09fcd5bd34`) |
| E13 | one player found directly (`player-of` a body, `player-by-id`, `player-by-peer`), not in the list of everyone connected | merged (`07155eef37`) |

E2 (tuples in the data schema) was refused: Patina has no tuple type.

## 2. The compiler

- **Data kinds** [Q2]: `pub data Chapter in "quests/"`; every file of the folder read and
  checked like code against the mod's structs (values, fields, a trait's field filled by a
  struct offering it, asset keys, ids, `ref`s, circles); the schema declared to the engine;
  `data.all(Chapter)` and `data.revision(Chapter)` through E1.
- **Trait fields** [Q2]: a record's field of a trait type holds any struct offering it;
  `task.kind.counts(what)` switches on the struct's name; a struct gets the trait's defaults.
  A struct function computes only (H3's one rule), unless the trait's function says `acts`.
- **`where` on a match arm**, **`ref T`**, **local lists built and returned**, **maps keyed by
  strings and players**, `player.id`, `string.starts_with` and `string.after`, `print`.
- **The realm** [O8]: `on realm.<event>` on a realm component, `player.realm`,
  `player_entered_realm` (E6) and, for a component the mod's data lists in a realm's scope,
  `player_joined` heard on the carrier of the player's realm.
- **Teams** [M6, Q4]: `Team` (a placed thing), `TeamKind` (a component named where a kind
  is wanted is its key), `player.team(kind)`, `Holder`, `x.add(C)`, `team_joined` and
  `team_left` heard on the realm's carrier; a placed thing or a team compares with `==` and
  has what an entity has (`team.players`).
- **Requests carrying a record by id**, an optional and defaults; full ids in a run.
- **The summed raise** (E4): `sum` on an enum case's field; a raise of a summing case goes by
  `raise-summed`, and the handler hears one merged record.
- **Calls between mods by component** (X4): a dependency's `pub` component's `pub fn` called
  on another entity (`to.CoinPurse.deposit(…)`), through `calls.call`; a held amount moves
  across the call; a dependency's `pub amount` minted under its owner's grant (E7).
- **A mod walks only the host events it declares**: a mod's host-event decoder holds cases
  only for the variants it handles, so the engine adding a variant moves no other mod's
  bytes (it had cost every mod 93 bytes a variant).

## 3. Corpus edits

Each named in its commit: `quests.pta` (`sum` on two cases; `was` on `Quest`),
`rewards.pta` (`acts`; `Coins` deposits a minted `Gold`), `tasks.pta` (u1's line),
`progress.pta` (`QuestProgress`, `arrive`, `share_with` and `adopt_*`; a quest nothing is
short of is done as it opens; a quest counts only happenings after it opened),
`questbook.pta` (`holder_for` adds `QuestProgress` to a team; `player_joined`,
`player_entered_realm` and `team_joined` handlers), the folder's `assets.txt`.

## 4. The done checks

The final run, at `e6f3ff9` against `09fcd5bd34`, the lease alone:

- **fmt**: clean, the workspace and `e2e/manifold`.
- **The compiler suite**: 897 passed, 0 failed, 0 ignored. (The run before, at `e9ecf3d`,
  had one failure: `creatures_unchanged`, which pinned what main built. This rung's decoder
  fix, `05d12b8`, took 2.7 to 3.9 KB off every mod that hears a host event, and that
  crate's tests had been left out of the per-stage runs. Re-pinned to the lower values in
  `ac0b83a`; grapple, which hears none, is main's byte for byte.)
- **Clippy**: clean, the workspace and `e2e/manifold`.
- **The ladder check**: holds, 25 / 23 / 33 of 36 / 22.
- **The whole e2e suite** (dev): 153 passed, 0 failed, 0 ignored. The 1,000-player load row
  runs at release only (`e6f3ff9`: at dev its server ran past half an hour).
- **The gates of rungs 8 to 13 at release**, pinned: every one holds, the 1,000-player
  row's among them. Rung 8's call across mods reads 732 / 788 / 1,520 against budgets of
  700 / 800 / 1,500, within the tenth its check allows, as at rung 12's end. Rung 13's
  `happened` runs and claim read up to 284 more than when they were gated (section 7),
  each within its gate.
- **Since then, for E13** (`5ad2b83`, on `07155eef37`): the touched crates (patina-manifold,
  patina-db, patina, patina-corpus) 617 passed, 0 failed, clippy clean; the questbook e2e 6
  of 6, the first guest calls through the three reads; `questbook_load.rs` at release,
  pinned, every gate holding, and e2e clippy clean on it.

End to end, `questbook.rs`: collecting (10 seeds in two stacks, one run, ten counted),
completing and opening the next with the 3 petals held, a golem the player kills counted
once and another player's not, the claims (4 bread; the lantern and 50 gold; a second claim
nothing; a player who did nothing nothing); a report from another mod counted once and
completing; a claim the bag can't hold (the bread on the ground, the coins in the purse); a
failed reward undoing the claim (no bread, no mark); a restart keeping every count, then a
lowered goal completing on arrival; a party, which starts with its founder's progress (her
two seeds, nothing eligible), completes with a member's pickup, can't be claimed by a
player who joined after, can by an offline member once back, and gives its founder her
own book back, as she left it, when she leaves.

Scripted (`questbook_run.rs`, 24 tests): among them, arriving holding 10 seeds then picking
up 6 completes the 16-seed quest at the sixth; a first kill counts once; a quest a
completion opens whose credit covers it is done at once; a party's founder brings their
progress and who joins later doesn't.

## 5. In the game

Not run.

## 6. Costs: bytes

Shipped bytes (a component without its names), measured in `crates/patina-db/tests/quests.rs`
and `x4_calls.rs`, each gated at measured + 10%, rounded down.

| What | First use | A further use | Spec's guess (first / further) |
|---|---|---|---|
| A data kind read (`Data.entries` and its decoder; a further struct) | 1,581 | 234 | 2,500–5,000 / 300–800 |
| A trait field's switch | 279 | 108 | 300–800 / 80–200 |
| A `where` guard | 39 | 4 | 20–60 / 20–60 |
| An optional setting | 65 | 62 | 100–300 / 30–80 |
| A realm event handler | 472 | 444 | 1,500–3,000 / 400–800 |
| `realm.report` and its raise | 1,509 | 169 | 600–1,200 / 60–150 |
| `Holder` and `player.team` | 859 | 110 | 400–900 / 50–100 |
| A string-keyed map (beside an int-keyed one) | 1,761 | 1,726 | 1,000–2,000 / 150–300 |
| A local list built and returned | 425 | 411 | 400–900 / 60–150 |
| A request with a record by id and an optional | 779 more | | 800–1,500 more |
| `Inventory.count` | 1,502 | 107 | 300–700 / 40–80 |
| `mint_stack` and `receive` | 1,731 | 73 | 1,200–2,500 / 100–200 |
| A call between mods (the caller's first; a second function) | 1,110 | 186 | (rung 8's trait call: 2,300 / 250) |
| A component's three `pub fn`s offered | 2,716 | | |
| **The questbook's mod, shipped** | **71,676** (85,328 in all) | | 45,000–70,000 |

Over the guesses, with the reason: `realm.report`'s first use (the raise's encoder and the
realm's carrier lookup), a further string-keyed map (each map has its own inline codec),
`Inventory.count`'s first use (the sum over `containers-of`), a further local list (a whole
function), and the questbook's mod (2% over; it carries the stand-ins `Happenings`, `Party`
and the `Report` errands).

Pins: the decoder fix shrank nova, coin and towers by about 3.9 KB each (re-pinned lower);
the two block first-use rows were re-gated with the orchestrator's word, every block mod's
total smaller. Every other pin holds byte for byte.

E13 (`5ad2b83`) moved the pins of every mod that looks a player up (component / shipped):
nova and belt −31 / −39, coin −16 / −24, towers +285 / +104, auction +38 / +7; grapple,
crops and beltworks use none. The towers' two lookups (a body's player, a kept player by
lasting id) shared one `players` import and now import `player-of` and `player-by-id`, two
function types in the component; the auction swaps `players` for `player-by-id`. The two
that grew were re-pinned by the orchestrator: the trade for lookups constant in the players
connected.

## 7. Load, measured

`e2e/manifold/tests/questbook_load.rs`, at release, the test binary pinned to CPUs 0-3, the
lease alone; gated against engine `bd77444565`, and read again on `09fcd5bd34`. Fuel from the engine's cost ledger, each run with the
ledger's window to itself. Times are the wall time of the system run that held the handler
(it includes the run's set-up), printed, not gated.

| Run | Fuel | On `09fcd5bd34` | Gate | Time | Spec's guess |
|---|---|---|---|---|---|
| A `happened` run, 1 open quest of 1 task, nothing counts | 6,080 | 6,364 | 6,688 | 179–238 µs | 4,000–9,000, 10–25 µs |
| A `counts` call (a `Collect`) and its guard | 1,269 | 1,269 | 1,395 | | 150–400 |
| A `happened` run, 5 open quests of 2 tasks, one counts | 37,066 | 37,350 | 40,772 | 191–202 µs | 12,000–30,000, 25–60 µs |
| A run that completes a quest and opens the next | 32,277 | 32,387 | 35,504 | 223–255 µs | 15,000–35,000, 40–80 µs |
| A claim, two rewards (items; coins through the currency's mod) | 13,158 | 13,442 | 14,473 | 228–354 µs | 10,000–25,000, 40–100 µs |
| A call between mods (`realm.report`, against the same request without it) | 1,459–1,482 | 1,459 | 1,630 | 30 µs | rung 8's call through a trait: 2,008 |

On `09fcd5bd34` a `happened` run and a claim cost 284 more: the questbook's `shared_by`
now has its default, `Party` (E10), so `holder_for` asks the player's party
(`player.team`), which it skipped while the engine lost the default. A completion reads
only 110 more; that difference isn't traced (a completion also calls `entity.players`,
whose answer for a body changed with E11). The
gates set against `bd77444565` stand, each new reading within its own.

Every run's fuel is the same in two boots but the call between mods': the player's handles
go into its bytes as varints, whose length follows the boot's entity ids.

**Load**: each player with 3 open quests of 2 tasks, a pickup each every 2 s (staggered), one
realm, no parties, over 2,400 ticks, players on a square grid five metres apart. Every
drop was picked up and counted once. 1 player was gated against `bd77444565` (it reads
1,044,917 on `07155eef37`, within its gate, which only ratchets down); 100 and 1,000 against
`07155eef37`, after E13. Before E13 the two read 106,934,254 and 1,436,889,511, the mod's
wall time at 1,000 players 1.12 ms a tick: a body's player was found by scanning the list
of everyone connected, about 14 fuel a player a pickup.

| Players | `happened` runs a tick | The mod's fuel over the window (gate) | A tick | The mod's wall time a tick | Spec's guess (fuel a tick) |
|---|---|---|---|---|---|
| 1 | 0.0125 | 1,041,467 (1,145,613); 1,048,427 on `09fcd5bd34` | 434 | 1.1–1.6 µs | 100–250 |
| 100 | 1.245 | 103,446,398 (113,791,037) | 43,103 | 114–126 µs | 12,000–30,000 |
| 1,000 | 12.448 | 1,033,604,421 (1,136,964,863) | 430,669 | 283–285 µs | 120,000–300,000 |

A pickup costs about 34,600 fuel in all (the body's `picked_up` and the realm's `happened`
run): 34,831 at 1 player, 34,621 at 100 and 34,599 at 1,000, so 1,000 against 100 is
−0.07%; the test asserts within 3%. The run decodes the chapter's quests each time (no cache this rung, as
decided); that and a `counts` call's struct decode (1,269 against a guess of 150–400) are
the terms over the guesses. A cache per `revision` is on the later list.

## 8. Ladder

25 parse, 23 check, 33 of 36 mistakes, 22 compile (`docs/ladder.md`), from 21 / 18 / 31 of
36 / 17 at rung 12's end. Folder 11 is compiled with the stand-ins of
`tests/mods/patina-quests` and the currency's `gold.pta`.

## 9. Calls made

For `docs/decisions.md`, which this rung did not edit. The answers' decisions are built as
decided; these are mine.

1. Ids are unique among siblings in a list (a quest's per chapter, a task's per quest).
2. A data struct (one with a list, trait or `ref` field) can't be written in code (P0433).
3. u2's help: "Quests can't depend on each other in a circle: neither could ever come
   first."
4. A struct function failing is an answer, not a change; `random` is refused in one that
   doesn't act.
5. `Archetype` is a second name for the `prefab` asset kind.
6. A placed thing (or a team) fits where an `Entity` is wanted, found by its lasting id;
   it compares with `==` by that id and has what an entity has (`team.players`).
7. `Holder` is a built-in name for `Entity`.
8. `realm` in `on realm.happened` is a word, not a need.
9. The quest's task struct is `TaskEntry` (`Task` is the language's word).
10. A run's ids are full (`<entry key>/<id>`); a `ref` written short is completed so; an id
    can't hold `/` (P0620). A request's record goes as its full id; a default may be left
    out with every one after it.
11. `player.id` is the UUID text of the player's lasting id.
12. A map that holds items or coins keeps int keys.
13. `QuestProgress` credits `on_open` from the most any online player of the holder holds.
14. `entity.players`: a team's members, else the connected player whose body it is (a
    team only when the engine lists members).
15. `x.add(C)` refuses a component with settings.
16. An asset key takes the wanted type of its kind, either side of `==`.
17. The questbook's test mod's id is `game` (a mod may declare only its own namespace, or
    one its id extends); its errands add a task kind of its own, `Report`.
18. An optional asset setting (`TeamKind?`) is kept as its tag and the key; its default goes
    as data (applied since E10).
19. A realm component is one the mod's data lists in a realm's scope
    (`data/scope_components/`); only `player_joined` reads it this rung.
20. Team events are heard on the carrier of the realm the player is in; a player who isn't
    here is heard by none.
21. The founder of a party is its first member, as the engine lists members
    (`team.players.first`).
22. `follow_edits` returns what it opened; a quest that opens during a happening counts from
    the next one (the orchestrator's rule, built so).
23. A fourth lookup of the same kind, a handler's `Player` from the body that used it
    (`FIND_PLAYER`), uses E13's `player-of` too. The old scans stay for an engine without
    `player_lookup`, chosen when a mod is built.
24. A load row's gate only ratchets down: the 1-player row, which reads 0.3% over its
    measurement since E10's default asks the party, keeps its gate.

## 10. Not built, and the later list

- `player_left` on a realm component (the realm is gone by then).
- **A decoded chapter cached per `revision`** (polish, decided 2026-11-17; the current
  gates stand). A `happened` run decodes every quest of every chapter, and each `counts`
  call decodes its task's struct, every time. What was measured (section 7):

  | Run | Fuel |
  |---|---|
  | 1 open quest of 1 task, nothing counts | 6,080 |
  | a further task: its `counts` call and guard | 1,269 |
  | 5 open quests of 2 tasks, one counts | 37,066 |
  | a pickup at load (3 open quests of 2 tasks), the body's run included | about 34,600 |
  | 100 players, a tick | 43,103 |

  **An estimate, not measured.** Past the first quest and its nine further `counts` calls
  (9 × 1,269), the four further quests of the 5-quest run cost about 19,600, or about 4,900
  each: their records decoded and found open. Most of that is decoding, as is most of a
  `counts` call's 1,269 (the spec guessed 150 to 400 without it). With quests and task
  structs kept decoded per `revision`, a further quest would cost a few hundred and a
  `counts` call about 300 to 400, putting the 5-quest run near 11,000 to 13,000 and a
  pickup at load near 12,000 to 15,000: about a third of today, in line with the spec's
  "by half or more". It needs a module's memory kept between runs (the mods run with scratch
  memory today; question 8: no cache this rung), and should be measured when it is built.
- `@key` for a struct's name (`was` for struct names), crafting facts, zone entries, block
  edits as happenings (E-later-2), loot rolls and mail (E-later-3), a dependency's struct in
  a trait field (E-later-1).

## 11. The base library

The example names base content the base library doesn't have yet; the e2e ships stand-ins:

| The example names | Stands in |
|---|---|
| `Happened`, `Happenings` (the stream) | `tests/mods/patina-quests/scripts/happenings.pta` |
| `Party` (a team kind and its component) | `tests/mods/patina-quests` (`party.pta`, `data/team_kinds/party.ron`) |
| the currency (`Gold`, `CoinPurse`) | `tests/mods/patina-quests-gold` (with `mint_grants.ron`) |
| `base:wheat_seeds`, `base:bread` | the e2e's `base-e2e-items` pack |
| `frostcraft:ice_golem` | the e2e's `frostcraft-e2e` pack |

## 12. Commits

`6cb0621` e2e clippy · `3ead3e8` stage 0's probe · `caaa1aa` `where`, `pub data`, `ref` ·
`3fe76ef` the questbook folder made whole · `d6fec49` `4ad214f` data kinds read, checked and
declared · `7eba876` `acts`, H3's one rule, u1 · `424d6b7` E8 named · `65af2da`
`Inventory.count` · `9865327` teams, `Party`, a setting that may be `none` · `3f6b055`
`Holder` · `3c6306e` the realm's events · `450c13b` calls through a trait on a record's struct
· `bb1ef07` `data.all` · `00f67d6` local lists · `db5267f` maps keyed by strings and players
· `1d5e985` `QuestProgress`, `Happenings` · `5064b7c` full ids, requests with a record ·
`e9d3b81` fmt · `badf306` a trait's defaults · `0591a53` rustfmt · `82ceb0a` a team's kind is
its component · `301a9cc` the questbook on the scripted host · `d74229a` `x.add(C)` · `c11c9d8`
the cross-world probe · `e00d196` `print` · `0e0bee4` `7ab401f` `4db81e3` data edits followed
· `093872c` an optional number setting · `24ec48c` stage 7's first rows · `cfcadbd`
`starts_with`, `after` · `fd4240b` the trait switch and a request with a record · `56c75aa`
E1, E8, pickups heard · `b46769a` a data kind's read, gated · `0b981b0` E3, E5, E6 ·
`05d12b8` a mod walks only the host events it declares · `a54d9db` E4, X4, `Coins` ·
`e262346` the questbook's first boot · `ea48897` team events, a party's founder · `163cfec`
the questbook end to end · `a59d35c` a book opens on arrival · `96a334a` the questbook's mod,
gated · `e9ecf3d` load, gated · `ac0b83a` the eight mods re-pinned down · `f388401`
`32d8f19` `4a1d91f` this report · `c4b1446` the party test passes (E9, E10) · `54865fc` the
1,000-player row, gated (E12) · `e6f3ff9` that row at release only · `5ad2b83` a player found
directly (E13) · the last, this report after E13.
