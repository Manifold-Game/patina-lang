# Slice 2: the locked door, and declared entity-event handlers

The second slice takes the next rung of the example ladder, the locked door and its
hinge (`examples/scripts/01-door`), through every stage from source to a running,
live-reloading Manifold mod, and closes the engine gap the first slice found: entity
events now reach a mod through a declared handler, with acks and redelivery, instead of
a runtime subscription. It also settles what `int` overflow does. This page records
each part, what was verified and how, the ladder before and after, what changed in the
architecture, the engine gaps seen, and the next rung.

## 1. Declared handlers for entity events (engine)

### The change

Engine worktree `.worktrees/patina-slice`, branch `claude/patina-slice`, on
`c6daafb97` (slice 1's reload fix). Local commits, not pushed:

- `ded5687ed` script host: declared handlers take entity events
- `bdfa07e35` mod test harness: serve a world over a saves folder the test keeps
- `1937c8b70` mod test harness: open the world a kept saves folder holds

A handler system declared in `ScriptDecls.handlers` now takes entity-event kinds
(`interacted`, `touched`, `given`, `equipped`, `unequipped`, `spawned`, `died`, block
hits, settings changed, motion ended: every `event-kinds` flag) as well as host-event
kinds, with the same acks, undo and redelivery host events have:

- **Declared in the existing mask.** `HandlerDecl.kinds` keeps host-event kinds in its
  low half and takes entity kinds in its high half: bit `32 + n` is `event-kinds` flag
  `n` (`ENTITY_KINDS_SHIFT`, `HandlerDecl::mask`, `entity_kinds()`). No field was added,
  so every v14 declarations payload means what it meant; the checked-in E3 probe still
  loads and runs (`e3_built_mod` passes), and the v13 path is untouched. Host kinds have
  room for 32 (24 today) before the split needs a field of its own.
- **They ride the handler's host-events inbox.** An entity event arrives as
  `HostEvent::Entity { event }` (variant 24, appended; `event` is the postcard
  `EntityEvent` exactly as `entity.take-events` carries it). So there is one ordered inbox,
  one `handled(count)` and the redelivery rule unchanged, and no WIT change. This differs
  from §1.1's design (a second inbox behind `entity.take-events`, acked with
  `handled(1, count)`), which would have needed a WIT change and a second redelivery
  cursor; the spec's As built section records it. `entity.take-events` keeps its rings
  for subscriptions.
- **What arrives.** Every entity's events of the declared kinds (the `all` scope),
  filtered by the handler's `spaces` against the subject's space. `route_events`
  delivers them after the rings (`ScriptRegistry::deliver_entity`), so they count
  against the mod's inbox limit and overflow like host events.
- No protocol bump: nothing on the network wire changed. `contract-describe`
  regenerated `contract.json`, `host.json` and the payload reference; its gate passes.

The harness commits are small: `ServeOptions::saves_in(dir)` serves a world over a folder
the test keeps and opens the world already there, so a second server is a restart.

### Tests and the redelivery proof

- Unit: `script_host::tests::entity_events_reach_handlers_declared_with_their_kind` (kinds,
  spaces, entity records never reach host handlers nor host records entity-only ones);
  `entity_contract::tests::a_handler_declared_with_entity_kinds_takes_them_in_its_inbox`
  (a real `interact` op reaches a declared handler's inbox with no subscription made, as
  a decodable `EntityEvent::Interacted`); the mod-types mask and round-trip tests.
- Engine end to end, `script_host_e2e` (real server, one client): `script-probe` gains
  `on_entity`, declared with `spawned` and no subscription, and spawns a `trap_stub` and
  two `stub`s in one atomic batch. The handler traps on the trap stub's record inside its
  nested run. **Proof of redelivery:** the call that took all three records failed, so its
  resource writes were never kept; the two stubs are nevertheless heard, in the trap's
  own tick (`stubs_heard_tick == problem.tick`), and the trap stub is not (its record was
  dropped with a strike, the `on_entity` problem in the feed).
- Ran: `manifold-mod-types` (48), `manifold-wasm-host-core` lib (245),
  `manifold-server-state` entity contract (20), `script_host_e2e`, `e3_built_mod`, and the
  `manifold-wasm-abi` and `manifold-contract` suites. Not run: the full workspace suite
  (this is local, unpushed work).

### The compiler side

The backend declares its handler system `entity_events` with the `interacted` kind and
reads its records through `host-events.take-events`; each record runs in its own nested
run and is marked handled there. The runtime resource and the subscription are gone.
The headless test (`e2e/manifold/tests/counter.rs`) gained:

- **Step 5, redelivery.** With code that fails a use taking a post to 3, two posts at 2
  and 0 are used before one step, so both uses reach one call: exactly one problem
  (`% by zero`), the first post stays at 2 (undone), and the second post counts to 1
  (delivered again). Under slice 1's subscription the second use was lost.
- **Step 6, save and restart.** After the edits, the server shuts down (it saves) and a
  second server opens the same saves folder: the three posts' counts are loaded as they
  were, and a use still counts. Nothing is subscribed at run time any more, so there is
  no subscription to lose; this is the check slice 1 did not make.

All four slice 1 checks still pass in the same test.

## 2. Integer overflow traps

Recorded in `docs/decisions.md` ("Types and values") with the coordinator's reason:
silent wrapping corrupts game state quietly, and behaviour that differed between dev and
release would break replays and determinism.

Built in PIR lowering: `+`, `-` and `*` on `int` check their result (`+`: both operands
share a sign the result lacks; `-`: the operands' signs differ and the result's differs
from the left's; `*`: zero cannot overflow, `-1` overflows only with the smallest int,
otherwise `r div a != b`, a division that cannot trap), and `-x` faults on the smallest
int; `div` keeps its own fault for `MIN div -1`. A fault is a run failure like `div` by
zero: `diagnostics.failing` with the source position, then a trap, so the run is undone
and counts a strike. It is the same code in every build and on every host.

- `crates/patina-ir/tests/overflow.rs`: a PIR evaluator with wasm's semantics runs the
  lowered handler at the int range's edges (both ends for each operator; `-1 * MIN`,
  whose check would trap if it divided, and its mirror `MIN * -1`; compound assignment;
  negation), checking the fault's reason and line.
- In the engine (`counter.rs`): `clicks += 9223372036854775807` on a post at 1 is a
  problem `` `+` overflowed `` at that line, and the post stays at 1.

No strong reason against it turned up. One cost to plan for: code that wants wrapping on
purpose (hashes, seeded generators) will need explicit operations (`wrapping_add` and
friends) in the standard library.

## 3. Rung 2: the locked door

The door's two scripts compile together into one component. The test mod
`tests/mods/patina-door` holds them with only the asset keys changed (`@base:` to
`@test:`); the stand-in content is `tests/mods/test-patina` (mod id `test-patina`, keys in
the engine's `test:` fixture namespace): `test:brass_key`, `test:iron_key`,
`test:door_creak` (a copy of the engine's generated 0.1 s sine), its bus, and a
`test:pockets` container layout. No flagship, base-pack or third-party content.

What the door needed, stage by stage, is in the architecture page ("The second slice").
The highlights:

- **Settings** (`let`) are a settings-only part per component
  (`patina-door:hinge--settings`), each setting with its metadata: its tooltip from the
  line's comment, the control its type picks (a number with its unit for `90deg`, a
  model-part picker for `entity.model.part("hinge")`, an enum dropdown for `Axis.yaw`).
  Assets are kept as key strings for now (see gaps). The engine edits them
  (`/entity set`, the inspector); code reads them.
- **`needs` and calls between components.** A run gets a frame table, one slot per
  component of the mod; the dispatch loads the door's and the hinge's frames from the
  entity, so `hinge.toggle()` is a direct wasm call, and the hinge's changed `open` is
  written back with the run.
- **Units and floats.** Angles in radians and times in seconds, as `f64`; a bare `0`
  takes the unit wanted (`if open { open_angle } else { 0 }`).
- **The host prelude in Patina** (below, "Architecture").
- **The most specific handler.** `on use(player: Player)` and `on use(other)` live
  together; a player's use goes to the first.
- **Host calls.** `player.inventory.has(key)` asks `containers.count` over every
  container of the player's body; `pivot.turn(…)` submits the entity op `TurnPart`
  (`gameplay.presentation`), its time made ticks at the world's rate; `play_sound` emits
  the sound event at the entity; `emit opened` compiles to nothing, since nothing in the
  mod listens (see gaps); `other.has_tag(…)` has no host target yet, so it warns at the
  call and fails the run that reaches it.

A full build of the door takes about 25 ms (23 KiB).

### Done check 1: the door works in a dev session

- **Headless** (`e2e/manifold/tests/door.rs`, a development session with the model
  catalog and a player whose body carries `test:pockets` holding the brass key): the
  door starts closed; a use opens it (the hinge's `open` is true), the door's `hinge`
  part turns (its `manifold-anim:part-poses` holds a rotation), and the creak reaches the
  player's client (a `SoundEvent` of `test:door_creak`); a second use closes it, with a
  second creak; no script problems. Passed.
- **In the game:** see "In the game" below.

### Done check 2: live edits keep state

- **A setting edited live** (headless): with the door open, its `key` set to
  `test:iron_key` as an editor writes it (`settings::apply`, the path `/entity set` and the
  inspector take): the hinge stays open, and the next use does nothing (the brass key no
  longer fits, read at once); the key set back, the next use closes it. Passed.
- **A code edit live** (headless): with the door open, `locked_door.pta`'s message edited
  and saved: the engine reloaded the code 130 to 180 ms after the save, the hinge was
  still open, and the next use (new code) closed it. Passed.
- **A setting's default edited in source** (`let open_angle = 90deg` to `110deg`): the
  reload happened (about 460 ms) with the state kept and the door working. The placed
  door still reads 90deg: the engine does not carry a reload's new default to placed
  things nobody tuned (an engine gap, below). The decisions say it should.

### Done check 3: each designed mistake gives its diagnostic

All five, word for word against their `expect.json` (line, token, message, help and the
quick fix's title), in `crates/patina-db/tests/door.rs`, each mistake put in the mod in
place of the script it changes:

| Mistake | Line | Token | Message |
|---|---|---|---|
| `h1` | 17 | `open` | `` `open` already belongs to `Hinge`. `` (fix: Rename to opening) |
| `h2` | 7 | `90` | `` `open_angle` is used as an angle, but `90` is a plain number. `` (fix: Change to 90deg) |
| `k1` | 7 | `@base:brass_kye` | ``There is no item named `base:brass_kye`.`` (fix: Use @base:brass_key) |
| `k2` | 9 | `player` | `` `player` could be any entity, but this block calls `player.tell` and `player.inventory`, which only players have. `` (fix: Add : Player) |
| `k3` | 11 | `toogle` | `` `Hinge` has no function named `toogle`. `` (fix: Use toggle) |

How they work: `h1`'s new name is the name the body uses that starts with the
parameter's (`opening`); `h2` traces the angle wanted at `turn(to:)` back through the
local and the `if` to the setting whose default is a plain number, and reports at the
default; `k1` looks the key up in the mod's asset catalog and offers the nearest key;
`k2` collects what only players have on an unfiltered `Entity` parameter and reports
once at the parameter; `k3` looks in the needed component's `pub fn`s. Diagnostics are
sorted by position, so `k2`'s comes before the duplicate-handler error its missing
filter also causes.

### Done check 4: the counter still passes

All four slice 1 checks pass in `counter.rs` (with the two new steps), and the
counter's `db` tests pass.

### In the game

The engine's test game (`canary`, built at `local-release` from the engine worktree),
`MANIFOLD_TEST_LAUNCH=1 MANIFOLD_MUTE=1`, a throwaway `MANIFOLD_HOME`, with three dev
mods: a copy of `patina-door` that `patina watch` rebuilt on every save, `test-patina`,
and the engine's own fixture `test-use` (it gives canary's crew a container, so `/give`
has somewhere to put the key). `MANIFOLD_STARTUP=ready`, then the session was driven by
`MANIFOLD_STARTUP_CONSOLE` lines and one edit to the copy's `locked_door.pta` while it
ran. From the log (`[console]` replies and chat lines, in order):

```text
[console] spawned #5 patina-door:door at 0.5 33.0 -2.5
[console] Gave 1 test:brass_key to Player
[console] patina-door:hinge { open=false }
                                              (E pressed: !hold patina-door:use 3)
[console] patina-door:hinge { open=true }
[console] manifold-anim:part-poses { channels=<27 bytes> }
                                              (E)
[console] patina-door:hinge { open=false }
                                              (E: open again)
[console] patina-door:locked_door--settings.key = Str("test:iron_key")
                                              (E)
[message] chat: It's locked.
                                              (locked_door.pta saved with a new message)
[console] Code reloaded `patina-door` (generation 1)
[console] patina-door:hinge { open=true }
                                              (E)
[message] chat: Locked. Find the brass key.
[console] patina-door:hinge { open=true }
[console] patina-door:locked_door--settings.key = Str("test:brass_key")
                                              (E)
[console] patina-door:hinge { open=false }
[console] No script problems
```

- **Check 1, it opens with the key:** passed. The door spawns closed; with the brass key
  in the crew's container a press opens it and the next closes it. The hinge's turn is
  on screen: the leaf swings 90 degrees about its left edge over 0.4 s, eased out
  ([closed](slice-2/door-1-closed.png), [swinging](slice-2/door-2-swinging.png),
  [open](slice-2/door-3-open.png)).
- **Check 2, live edits keep state:** passed. `/entity set` changed the door's key to
  the iron key with the door open: it stayed open, and the next press said
  "It's locked." ([frame](slice-2/door-4-locked-iron-key.png)). Then
  `locked_door.pta` was saved with a new message: `patina watch` rebuilt it and the
  game had reloaded the code within 0.47 s of the save (the engine's watch polls twice a
  second); the door was still open, and the next press said the new text
  ([frame](slice-2/door-5-locked-new-code.png)). The key set back, the next press
  closed it ([frame](slice-2/door-6-closed-again.png)).
- No script problems all session.

The door model is an original stand-in generated by `tools/door_model.py`
(`test:props/door`, a leaf skinned to a `hinge` joint the recipe keeps). A first try
hung the mesh on a plain node under the joint; the server turned the part, but the
client drew the mesh unmoved: only a skinned mesh follows a kept joint (see gaps).

## Ladder

| Rung | Before | After |
|---|---|---|
| 1. parses (tree parser) | 0 of 25 | 2 of 25 |
| 2. checks with no errors | 0 of 25 | 2 of 25 |
| 3. mistakes: expected first error | 0 of 34 | 5 of 34 |
| 4. compiles to a component | 0 of 0 | 2 of 25 |

The ladder now compiles each example folder as one mod (the door is two files) through
the build's own database, against the asset catalog the corpus assumes
(`examples/assets.txt`); a mistake replaces the script declaring the same component.
Rungs 2 to 4 need the engine linked.

## Architecture changes

- **The host's surface is Patina source.** `patina-manifold/prelude/manifold.pta`
  declares the host's types, enums, events, fields and functions as `host` items, each
  naming its target (`"Player.tell"`, `"Entity.interacted"`, `"guest:part"`, or none).
  The checker reads only the prelude; the backend resolves every target against the
  bundle at start-up and keeps each target's argument mapping in Rust. This is the
  architecture's first step toward the prelude-over-FFI end state, as far as the
  language allows without records, variants and lists; the old Rust table is gone. The
  prelude ships with the backend until the engine ships it in the host bundle.
- **Declared handlers replace the runtime subscription** (part 1).
- **The frame table.** A body takes `(ctx, entity, id, params…)`, where `ctx` holds one
  frame address per component, instead of one frame pointer. It is what makes calls
  between components on one entity plain calls, and it stays right when a run reaches
  further (`entity.Component` reads, later).
- **Settings parts** with the engine's settings metadata (`settings_only`,
  `settings_of`), declared as parts like the audiences' (`--` keys are kept for parts).
- **PIR has floats**: `f64` values and ops, `f32` only as host arguments.
- **The asset catalog** is a build input: the driver reads a mod's `data/` (and its
  `--with` mods') and an optional `assets.txt`, so the compiler itself still needs no
  file system.
- **Diagnostics are sorted by position** in each file.

## Engine gaps seen

- **No entity tags for scripts.** `other.has_tag(@…:tag/…)` has no host function (only
  the predicted run's own `has-tag`), and tags have no registry. The prelude declares it
  without a target; it fails the run that reaches it. The door's `on use(other)` path
  therefore cannot open for a tagged creature yet.
- **A reload's new setting default does not reach placed things.** A setting default
  edited in source reloads, but untuned entities keep the old value; settings
  declarations §4 (and decision "settings tuned while the game runs") say the new base
  should reach them, with `settings_changed`.
- **Only skinned meshes follow a kept joint.** A model whose mesh hangs on a plain
  node under a `keep_joints` joint imports, and the server turns the part, but the
  client draws the mesh unmoved. The stand-in door skins its leaf to the joint instead.
  Either rigid parts should follow their joint, or the model importer should say so.
- **A mod's own permission nodes come from its declarations.** `mod.toml`'s
  `[permissions] uses` is approved at launch, but a mod's `mod-self` operations are
  scoped by the `uses` its declarations carry (`#[mod_entry]` bakes them for SDK mods).
  The compiler now copies them from `mod.toml`; until it did, the hinge's `turn-part`
  was refused at apply with no sign to the script. A refused op from a script's run
  reaches nobody: the backend does not read batch results yet.
- **Events have no listeners yet.** `emit opened` compiles to nothing, because nothing
  in the mod handles it and the engine has no route for a mod's own non-synced events to
  other mods or the wiring panel.
- **Asset settings are strings.** The settings part keeps an item or sound key as a
  string (a text field in the inspector), because an `AssetRef` field holds a dense id
  the guest cannot turn back into the key the host calls take. A registry read from the
  guest (or keys in `AssetRef` reads) would let it be a real asset picker.
- **A sound needs its entity known.** A sound placed on an entity is dropped
  (`entity_unknown`) unless the entity has a tracked position; doors spawned from data
  have one, but it is a quiet failure for others.

## Commits

patina-lang (`main`, local):

- `8afb2b6` Take entity events through a declared handler, not a subscription
- `808b95d` Make int overflow a run failure
- `ae0a77b` Compile the locked door: rung 2 end to end
- `ea676ef` Declare a mod's permission uses, and give the test door a model
- this report, the frames and the architecture and README updates

Engine (`claude/patina-slice` in `.worktrees/patina-slice`, local): `ded5687ed`,
`bdfa07e35`, `1937c8b70` (part 1).

## The next rung

The coin and the coin purse (`examples/scripts/02-coin`): it brings `pub` items outside
components (`pub amount Coins`), conserved amounts with `fails` and `try`/`??`, `match`,
a `Player` component (`player.CoinPurse?.add`), `sync(owner)`, `on touch`, a
`start`/`wait`-free countdown, and `despawn`. It exercises the failure path (A1, A2)
that the door never touched, and the second entity event (`touched`) through the new
declared handlers. Its mistakes become rung 3's next targets. Before it, a cheap
engine follow-up: carry a reload's new setting defaults to untuned placed things.

## How to run it

```sh
tools/link-engine.ps1 <engine checkout>
cargo test                                          # every stage; the door's mistakes
cargo run -p patina -- build tests/mods/patina-door --engine engine --with tests/mods/test-patina
cargo run -p patina-corpus -- --ladder              # docs/ladder.md
cd e2e/manifold && cargo test -- --nocapture        # counter and door, headless
```
