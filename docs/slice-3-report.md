# Slice 3: the coin and the coin purse, and the door's engine gaps

The third slice takes rung 3 of the example ladder, the coin and the coin purse
(`examples/scripts/02-coin`), through every stage from source to a running,
live-reloading Manifold mod, and closes the six engine gaps the locked door found. This
page records the rebase, each engine gap (what changed, its commits and tests, and the
calls made), the coin's done checks with their evidence, the ladder before and after,
the gaps this slice found, and the next rung.

## 1. The rebase

The engine branch `claude/patina-slice` (worktree `.worktrees/patina-slice`) sat on
`29266343a`, the engine-gaps stack's tip before it merged. `origin/next` had since taken
the stack (#557) and the `queue-now` change (#558); between the two tips only CI
scripts, the merge-queue tool and a browser assert inventory changed. The branch's four
commits rebased onto `origin/next` (`8e8236bde`) with no conflicts and no generated
files to resolve:

| Before | After | Commit |
|---|---|---|
| `c6daafb97` | `b85dbbbc5` | code reload: keep a v14 mod's declared persist rows at a reload |
| `ded5687ed` | `48308017d` | script host: declared handlers take entity events |
| `bdfa07e35` | `6410daeb2` | mod test harness: serve a world over a saves folder the test keeps |
| `1937c8b70` | `de1bce4e1` | mod test harness: open the world a kept saves folder holds |

Re-run after the rebase: the door's end-to-end test (it passed, and with the next
section's fix it was the first proof that the new default reaches the door).

## 2. The engine gaps

Every change is additive: five new functions beside the old (`signatures.txt` gains
five rows and changes none), one appended host-event variant, no type, wire or
declarations-format change. No protocol bump: nothing on the network wire changed. The
checked-in E3 probe still loads (the full affected-tests run below includes
`e3_built_mod`). Each change's spec has an As built entry.

### Setting defaults on reload

**What was wrong.** Two things kept a default edited in source from reaching placed
things: the reload classifier compared a component's `default` bytes but not its
`settings` or `default_data`, and an archetype's values (a placed thing's base) were
encoded once, at the data stage, and never again.

**What changed** (`12e5ffb13`). `live_migration::plan_component` plans a metadata-only
change for a changed setting or authored default. After the commit the reload compiles
the archetype templates again (`archetypes::recompile_templates`) and rebases each
changed guest component's template values onto the new declaration
(`ArchetypeTemplates::rebase_novel`): a field the archetype wrote keeps its value, every
other takes the new default; a default given as data (an asset key) is resolved through
the frozen registries (`archetype::novel_base_value`). `settings::refresh_all`, which
the reload already ran, then gives every field nobody tuned the new base and raises
`SettingsChanged { cause: BaseChanged }`; tuned fields keep their values. A side benefit:
spawns after a reload that changed a layout now build the new layout.

**Tests.** `settings::tests::a_reloaded_default_reaches_the_placed_things_nobody_tuned`
(one untuned and one tuned placed thing; only the untuned takes 30 and hears
`BaseChanged`), `live_migration::tests::a_changed_setting_or_authored_default_replaces_the_metadata`.
End to end: the door's test edits `open_angle` from 90deg to 110deg in source and now
asserts the placed door reads 110deg after the reload (it read 90deg in slice 2).

**Spec:** settings-declarations, As built item 9.

### Entity tags for scripts

**What changed** (`b6ec6af35`, `b57a33fe9`). `entity.has-tag(entity, tag) ->
result<bool, query-error>`: whether a live entity carries a gameplay tag or one of its
descendants (the `manifold-gameplay:tags` container AI conditions and touch filters
already read); an undeclared tag is `invalid`. `host.json` names it `Entity.has_tag`, and
`tag` joins the asset types (`manifold:tag`).

**The call.** The decisions name no server-side tag writes (only a predicted handler's
`set-tag` on its own body), so this adds the read alone. Patina spells a tag with its
kind, `@test:tag/opens_doors`; the engine's key is `test:opens_doors`. The asset
catalog reads `data/tags/` and keys each tag `ns:tag/a/b`; the backend turns the
literal into the host key in the guest (and in declarations).

**Found on the way.** The predicted `has-tag` and `set-tag` read and wrote a plain
`TagContainer`, which no entity carries (the registered component is
`Tracked<TagContainer>`), so the server's copy always read false and wrote nothing.
Fixed in the same commit.

**Tests.** `entity_contract::tests::scripts_read_tags_and_turn_asset_ids_into_keys`. End
to end: test-patina gains `data/tags/doors.ron` and a `test:golem` archetype carrying the
tag; in the door's test the golem uses the door and its `on use(other)` path opens and
closes it (`other.has_tag(@test:tag/opens_doors)`).

### Meshes on a turned joint

**What was wrong.** A clip-less model drew `SkinMode::Static`, which ignores the pose
palette, so a mesh on a plain node under a kept joint stayed put while the server
turned the part. Everything else was already right: the importer binds such a mesh to
its joint (a rigid skin), and the client computes the posed palette.

**What changed** (`6b92fc2c3`). `collapse_mesh` draws a model `Static` only when its
skeleton has no joint but the synthetic root; any other clip-less model is `Rigid`, so
its meshes follow their joints in the main and shadow passes. A clip-less model's cull
bounds (`AnimatedBounds::union`) also cover each part turned any way about each real
joint above it, so a swung door is not culled at the screen's edge.

**Tests.** `collapse_parity::a_rigid_mesh_under_a_kept_joint_follows_the_joint`, over a
new fixture `hinged_door_prop` (a clip-less door with `keep_joints: ["hinge"]` and an
unskinned leaf): `Rigid`; parity at rest; the leaf's far edge at z -1 after a 90 degree
turn of the hinge; the cull bounds cover the swing. **Spec:** presentation, As built.

### `emit`

**What changed** (`b6ec6af35`). `messages.raise(entity, event, args, public)` raises a
script event; host event 25, `ScriptEvent { entity, id, key, args, public }`
(`HOST_EVENT_KINDS_KNOWN` gains bit 25). It is journaled: when the raising run commits,
the record goes straight into the inboxes of the declared handlers whose kinds name it,
so a handler system later in the walk takes it the same tick and an earlier one the
next (script-host-access §1.5's timing; the decisions' "after the emitting run, each as
a run of its own"). A failed run raises nothing.

**The call** (recorded in `decisions.md`, "Events and functions"). A mod's own handlers
hear its events; another mod's hear only a `pub event`, since across mods only `pub`
things exist (X4). In Patina a component hears an event of a component it needs
(`on hinge.opened`) or its own (`on opened`). No permission: nothing leaves the server.

**Compiler.** `emit` lowers to PIR `Emit`, then to `messages.raise` with the key
`<component>.<event>`; a handler of a script event is dispatched by its full key
`<mod>:<component>.<event>` on the entity the record names.

**Tests.** `script_host::script_event_tests::a_script_event_reaches_its_own_mod_and_others_only_when_public`,
`script::tests::host_event_kinds_are_their_schema_indices_and_round_trip`. End to end:
the door's test mod gains `door_log.pta` (a `DoorLog` that needs the hinge and counts
`on hinge.opened`); the door's test asserts the count after each opening, from a
player and from the golem. The coin purse's `emit changed` runs on every earn and spend.

### Asset settings

**What changed.** An asset setting is now a real asset reference: the settings part's
field is `AssetRef(<registry>)` (from `host.json`'s asset types), its control
`Asset { with: [] }`, which is what the inspector offers as a picker, and its default is
authored data (`default_data: (key: "test:brass_key")`), resolved by key when the part
is built. The guest turns the dense id back into its key with `entity.asset-key`
(`entity.asset-id` goes the other way; `b6ec6af35`, ids looked up through the
registry in `c159a121d`); the part decoder calls it for each asset slot. `/entity set`
now takes an asset setting's key and answers with the key (`e4873ef7e`).

**The call.** There is no inspector UI in the engine yet (a non-goal of
settings-declarations), so "the inspector can offer a picker" means the declaration
names the picker control; the console is the editing path tested.

**Tests.** `entity_contract::tests::scripts_read_tags_and_turn_asset_ids_into_keys`. End
to end: the door's key is checked as the brass key's dense id, set live to the iron
key's id (it no longer opens) and back; the coin's sound and the hinge's creak are asset
settings and play.

### Refused entity ops

**What changed** (`b6ec6af35`, `fecfde5fb`). `entity.check-ops(actor, ops)` runs an
atomic batch's checks (`submit`'s and the apply pass's) against the world now and
queues nothing: `op N: reason` for the first op that would be refused, in words that
name the missing `[permissions] uses` node.

**The call** (recorded in `decisions.md`, "Failure"). Both a failure and a report: a
refusal that can be known at the call fails the run there (A2), undoing it, with the
reason and the line; a refusal only the apply pass can see (the target went away in
between) is a warning in the script log, since the run has already succeeded. The
backend asks `check-ops` before each `submit` (a turn, a despawn) and fails the run
with the reason; the handler system starts by reading `entity.take-results` and logs
each refused batch with its reason as a warning.

**Tests.** `entity_contract::tests::check_ops_answers_what_apply_would_refuse_and_queues_nothing`.
End to end: `coin.rs::a_refused_op_fails_the_run_at_the_call` boots the coin without
`entity.others`; touching a coin is the problem
`Coin.touch failed at scripts/coin.pta:10:9: op 0: the mod has no Structure right on the
target: it is not the mod's own (list entity.others in mod.toml's [permissions] uses
…)`, the coin stays and the purse keeps nothing (the earn was undone with the run).

### Two more found by the coin

- **Parts' audiences** (`c80e7a44a`). A script component's `--owner` part replicated
  to everyone: nothing gave a part the audience its key names, so every replicated
  guest component was public. `register_novel` now takes it from the key (`--owner` is
  `Audience::Owner`, `--viewers` `Audience::Viewers`). Test:
  `component_meta::tests::a_script_parts_key_names_its_audience`; end to end, the
  coin's test checks both clients (below).
- **A sound on an entity the same run despawns** (`c80e7a44a`). The coin chimes and
  despawns in one run; the sound-event server placed the sound after the despawn
  applied and dropped it `entity_unknown`. `emit_sound` now records where the entity
  stood when the sound was queued, and delivery plays it there. Test:
  `sound_events::tests::an_entity_removed_after_queueing_plays_where_it_stood`.
- **The test harness** (`be002b831`): `Client::component_values` and
  `Server::component_handle`, so a test can check what each client is sent.

## 3. Rung 3: the coin and the coin purse

The test mod `tests/mods/patina-coin` holds the example's two scripts with only the
sound key changed (`@base:coin_pickup` to `@test:coin_pickup`), and a third script, a
wishing well, that spends coins (`withdraw` handled by `match`). Its stand-in content is
test-patina's: `test:coin_pickup` (a copy of the generated 0.1 s sine), a tag and a
golem. `tests/mods/test-patina-crew` gives the test game's crew the purse's parts. No
flagship, base-pack or third-party content.

What the coin needed, stage by stage, is in the architecture page ("The third slice").
The highlights:

- **Amounts.** `pub amount Coins` is an amount type; the build declares its kind as data
  (`data/amount_kinds/coins.ron`, `patina-coin:coins`). `Coins.mint(n, reason:)`,
  `balance.merge(c)` (a `put` into the var's cell `patina-coin:coin_purse`/`balance`),
  `balance.split(n)` (a `take`, failing `.not_enough` or `.busy`), `coins.burn(reason:)`
  and `.value` lower to `manifold:item/amounts`. The `sync(owner)` balance's field in
  the owner part is a `U64` mirror (`ScriptDecls.field_roles`), which the host writes
  from the cell; the guest never writes it.
- **Failure.** `fails AmountError`, `try`, `??` (with a value, `return` or `fail`),
  `match` with a success arm and every case, and `fail .x`. A call that can fail runs in
  a nested run with the frames saved, undone when it fails. A failing call nobody
  handles is an error at the call (`P0703`).
- **A player component.** `player: Player with CoinPurse` filters the handler to
  entities with the component; `player.CoinPurse.earn(…)` calls the purse on the
  player's body through a backend entry that loads and writes back its parts.
- **The touch event,** through the declared handler system, as the door's use.
- **`entity.despawn()`,** checked at the call and submitted as the mod.

A full build of the coin mod takes about 30 ms (32 KiB).

### Done check 1: touching a coin earns, and only the owner sees the balance

**Headless** (`e2e/manifold/tests/coin.rs::the_coin_end_to_end`, a development session,
two players whose bodies carry the purse): a coin moved onto the first player's body is
touched; the coin despawns, the first player's balance is 1, the second's 0, and the
pickup chime is sent. Of the two clients, the owner's is sent the owner part with `1`
and the other client is sent only its own purse (`0`), never that balance:
`ada was sent [(3, [1])]; bo was sent [(3, [0])]` (each client's own body). Passed.

**In the game:** see "In the game" below.

### Done check 2: live edits keep state

**Headless** (same test): the first player earns two coins (balance 2), then
`coin_purse.pta` is edited and saved; the engine reloaded it 92 to 594 ms after the save
(across runs), the balance was still 2, and a third coin made it 3 under the new code.
A coin's `value` setting set live to 5 (as an editor writes it) made the next touch
worth 5: balance 8. Before that, the wishing well spent the first player's coin
(balance 1 to 0, `withdraw` matched on success, the coins burned) and refused the
second player, who had none (`.not_enough`): nothing was spent or kept. Passed.

### Done check 3: each designed mistake gives its diagnostic

All three, against their `expect.json` in `crates/patina-db/tests/coin.rs`, each mistake
in place of `coin.pta`:

| Mistake | Line | Token | Message | Fix |
|---|---|---|---|---|
| `c1` | 7 | `player` | `` `player` might not have a CoinPurse. `` | Add with CoinPurse |
| `c2` | 8 | `balance` | ``Only CoinPurse can change `balance`, and coins can only be minted or merged, never added to.`` | Use earn |
| `c3` | 4 | `0.5` | `` `value` is passed to `earn`, which takes an `int`, but `0.5` has decimals. `` | Change to 1 |

Line, token, message and fix match word for word; so does `c3`'s help ("Coins are whole
numbers. Write `1`.", from the amount `earn` mints). `c1`'s and `c2`'s help match in
their first sentence only: `c1`'s second sentence names the experience's player
components ("Studio › Experience › Player components"), which a compiler reading the
mod cannot know, and `c2`'s quotes the reason the original line gave (`"coin pickup"`),
which the mistake has replaced; the compiler writes `"…"` there.

How they work: `c1` checks a component reached on an entity parameter against the
parameter's `with` and reports at the parameter, with a fix inserting ` with CoinPurse`
after its type; `c2` looks at an assignment to another entity's component's var and,
for an amount, names the pub function that mints it; `c3` traces an int argument back
to a setting with decimals and reports at its default, the help naming what the callee
mints.

### Done check 4: the counter and the door still pass

`counter.rs` (all its steps) and `door.rs` (all slice 2's checks, the new default now
asserted, the DoorLog's openings, the golem's tag and the asset key) pass, as do the
compiler's own tests (`cargo test` in the workspace).

### In the game

The engine's test game (`canary`, built at `local-release` from the engine worktree),
`MANIFOLD_TEST_LAUNCH=1 MANIFOLD_MUTE=1`, a throwaway `MANIFOLD_HOME`, a frame strip
(`MANIFOLD_FRAME_STRIP`, one a second), and three dev mods: a copy of `patina-coin` that
`patina watch` rebuilt on every save, `test-patina`, and `test-patina-crew` (the crew's
purse). `MANIFOLD_STARTUP=ready`, then the session was driven by
`MANIFOLD_STARTUP_CONSOLE` lines (coins and a well spawned where the player stands,
`!hold patina-coin:use 3` for the use key) and one edit to the copy's
`wishing_well.pta` while it ran. From the log (`[console]` replies and chat lines, in
order; the whole excerpt is [`slice-3/game-log.txt`](slice-3/game-log.txt)):

```text
[console] patina-coin:coin_purse--owner { balance=0 }
[console] spawned #5 patina-coin:coin at 0.5 33.0 0.5
[console] patina-coin:coin_purse--owner { balance=1 }
[console] spawned #6 patina-coin:coin at 0.5 33.0 0.5
[console] spawned #7 patina-coin:coin at 0.5 33.0 0.5
[console] patina-coin:coin_purse--owner { balance=3 }
[console] spawned #8 patina-coin:well at 0.5 33.0 0.5
                                              (E)
[message] chat: Your wish is granted.
[console] patina-coin:coin_purse--owner { balance=2 }
[console] patina-coin:wishing_well--settings.price = I64(2)
                                              (E)
[message] chat: Your wish is granted.
[console] patina-coin:coin_purse--owner { balance=0 }
                                              (wishing_well.pta saved with a new message)
[console] Code reloaded `patina-coin` (generation 1)
[console] spawned #9 patina-coin:coin at 0.5 33.0 0.5
[console] spawned #10 patina-coin:coin at 0.5 33.0 0.5
                                              (E)
[message] chat: The well hums: wish granted.
[console] patina-coin:coin_purse--owner { balance=0 }
[console] No script problems
```

- **Check 1, touching a coin earns and the HUD shows it:** passed. Each coin spawned
  where the player stands is touched, despawns and adds 1; the HUD's purse layer, bound
  to `me/patina-coin:coin_purse.balance`, shows the owner-synced balance:
  [0](slice-3/coin-1-none.png), [1](slice-3/coin-2-one.png),
  [3](slice-3/coin-3-three.png). (The coin and the well draw nothing: their
  archetypes name no model. The other-client half of the check is the headless test's,
  since a test launch is one player.)
- **Check 2, live edits keep state:** passed. The well's `price` set live with
  `/entity set` from 1 to 2 kept the balance (2) and the next wish cost 2
  ([2 after the first wish](slice-3/coin-4-wish-two.png),
  [0 after the second](slice-3/coin-5-price-two-zero.png)). `wishing_well.pta` saved
  with a new message: `patina watch` rebuilt it (28 ms, one body checked and lowered,
  four reused) and the game reloaded the code within a second of the save (its watch
  polls twice a second); two more coins earned under the new code
  ([2](slice-3/coin-6-new-code-two.png)) and the next wish said the new text
  ([0, "The well hums: wish granted."](slice-3/coin-7-new-code-wish-zero.png)).
- No script problems all session.

## Ladder

| Rung | Before | After |
|---|---|---|
| 1. parses (tree parser) | 2 of 25 | 5 of 25 |
| 2. checks with no errors | 2 of 25 | 4 of 25 |
| 3. mistakes: expected first error | 5 of 34 | 8 of 34 |
| 4. compiles to a component | 2 of 25 | 4 of 25 |

The coin's two scripts parse, check and compile, and its three mistakes pass. The fifth
parse is `03-minigame/nowait.pta`, which `.case` shorthand lets through; it does not
check, because it is a comparison fragment: it redeclares `KingOfTheHill` beside the
real one and uses names (`phase`, `world.tell`, `after`) it does not declare. No other
example needs only what exists now: each next failure is a feature still ahead (`wait`,
`for`, `struct`, `block`, lists and maps, `?.`, `on every`, `predicted`, brushes, the
`world` scope), so the ladder was not widened further.

## New gaps

- **Unique values are not tracked by the compiler.** An amount in flight that is never
  merged, put or burned is not a compile error yet (decisions, things that can't be
  copied); the engine's backstop catches it at run end (`unbalanced`, the run undone).
  The checker needs the flow analysis the architecture plans for A6.
- **The help of `c1` and `c2`** needs what the compiler cannot see from the mod: the
  experience's player components, and a reason string from the line before the edit.
- **Player components are archetype patches.** A player component is listed on the
  player's body archetype (a patch of `canary-station:crew` in the test game); the
  engine has no experience-level "player components" list the compiler could check
  `with CoinPurse` against.
- **Asset ids are this world's.** An asset setting holds the registry's dense id; a
  guest call per read turns it back into a key. Cheap, but each read of a setting costs
  one host call; a key-holding field kind, or the host translating in the bundle read,
  would avoid it.
- **`match` covers failing calls only.** Matching on plain enums, `none` and values is
  still ahead.
- **A refusal only the apply pass sees** is a warning in the script log, not tied to
  the line that asked (the batch result names no site).

## Commits

Engine (`claude/patina-slice`, local, not pushed): `6b92fc2c3`, `12e5ffb13`,
`b6ec6af35`, `e4873ef7e`, `b57a33fe9`, `c159a121d`, `c80e7a44a`, `be002b831`,
`fecfde5fb`, `00e5a47eb`, on the rebased `b85dbbbc5`, `48308017d`, `6410daeb2`, `de1bce4e1`.

patina-lang (`main`, local): `aec720c` (the coin's language and the engine's new
surface, the door's DoorLog and tests), `178044e` (rung 3 end to end), and the commit
with this report, its frames, the architecture, decisions and README updates, and the
test game's crew pack (`tests/mods/test-patina-crew`).

## Affected tests over the branch

`python scripts/affected-tests.py --no-gpu --base origin/next -- --no-fail-fast`,
through `bellows run` (its daemon was not running, so every compile fell back to plain
rustc), with `CARGO_BUILD_JOBS=12` and `NEXTEST_TEST_THREADS=12`, after building the
engine's test mods (`scripts/build-test-mod-cached.sh`; without them two canary
web-parity tests cannot find a test mod's component): **11,381 tests run, 11,381
passed, 69 skipped** (the selection is most of the workspace: the WIT and
`manifold-mod-types` changed). The first full run found two of this branch's own
mistakes, both fixed in `00e5a47eb`: two new tests called hecs directly, which the
structural funnel guard refuses, and the generated data reference's archetype example
was stale (it now comes from script-probe's stubs, which slice 2 added; regenerated with
`MANIFOLD_REGEN_REFERENCE=1`). Among the passes: `e3_built_mod` (the checked-in E3
mod still loads and runs) and `script_host_e2e`.

## The next rung

The round-based minigame (`examples/scripts/03-minigame`, king of the hill). It needs
`wait` (suspended calls that survive a reload: the architecture's first spike), `for`
loops, a world component (`world.KingOfTheHill`), enums with `.case` in state and
`match` on them, `world.tell(…, as: .title)`, teams, and zones as settings that point at
placed things. `wait` is the language's biggest remaining risk, so it should come
next, through every stage, before widening.

## How to run it

```sh
tools/link-engine.ps1 <engine checkout>
cargo test                                          # every stage; the door's and coin's mistakes
cargo run -p patina -- build tests/mods/patina-coin --engine engine --with tests/mods/test-patina
cargo run -p patina-corpus -- --ladder              # docs/ladder.md
cd e2e/manifold && cargo test -- --nocapture        # counter, door and coin, headless
```
