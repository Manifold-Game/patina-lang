# Host API: what Patina gets from Manifold

Manifold now describes its host surface in one generated file, **`host.json`**
(`crates/manifold-wit/wit/host.json` in the engine repository, written by
`cargo run -p contract-describe` beside `contract.json`, golden-checked, and embedded in
the SDK, where `cargo mod host-description` prints it). It is the authority for every
host name a script uses: the built-in kinds and their members, events with their channel,
scope and payload, asset namespaces, each function's effect class, sides and call modes,
the payload schemas, the field kinds a component compiles to, and the features (`sync`,
`predicted`, `calls`, `upgrade`). The compiler reads it; this page only summarises where
things stand and how Patina compiles onto it.

This page replaces the first host audit (2026-11-08, against `main` at `c164a4e43`), which
found almost nothing reachable from guest code. That was out of date: the engine stack
already reached most of it, and the script-host-access layer (engine spec
`2026-11-09-script-host-access-design.md`, built 2026-11-10 on branch
`claude/script-host-access`) built the rest. Its re-check, against the stack at
`046b9d878`, is the source of the tables below.

## Already reachable before script-host-access

| Script surface | Guest path |
|---|---|
| `Entity.position`, `Body.velocity`, owner, archetype | `entity.read-entities` rows |
| `World.spawn`, `Entity.despawn`, damage, heal, stats, effects, `Effects.apply(for:)` | `entity.submit` ops |
| `Health.current`, stat values | `gameplay.read-stats` |
| `on died`, `on touch`, `on given`, `on use` of an entity, equip and unequip, `brain.activity_changed`, `PathFollower.arrived` | `entity.subscribe-mask` bits; `take-events` |
| `Entity.look_at`, part turns (the door's hinge), `Entity.socket` | ops `Face`, `TurnPart`; `model-pose.frame-of` |
| `World.players` (all), what a player aims at | `entity.players`, `entity.aim-of` |
| Server `on press` and `on release` (not predicted) | bridged resource `manifold:played_input_view` |
| `World.block_at` (committed state) | `block-read.get-block` |
| `wait world.fill(area, with:)` | `world-edit.fill`, or `world-edit.edit-area` where the engine has it (a shape's mask, `undo:`); `tasks.pause-on` on its job until `World.fill_done` |
| `wait world.replace(@a, with: @b, in: area)` | `world-edit.edit-area` with `replace`; paused as a fill |
| `wait edit.revert()` | `world-edit.revert` of the edit's job; paused as a fill |
| Rays against physics bodies | `physics.raycast`, `shape-cast`, `overlap` |
| `Player.receive`, `Container.put`, count | `containers.submit`, `containers.count` |
| `play_sound` from the server | `sound-events.emit` |
| `on frame`, `Draw.label`, `Draw.rope`, camera shake | client frame systems, `world-overlay.draw-frame`, `camera.add-shake` |
| Component vars, `world.X` state | `resource-bundle` reads and writes |
| `wait`, failed runs, reload, `data` kinds | guest-runtime (`journal`, `tasks`, code reload, `data-kinds`) |
| Calls to another mod's `pub fn` | mod-calls (`manifold:interop/calls`) |

## Built by script-host-access

| Area | Patina names | What guests got |
|---|---|---|
| World queries and time | `entity.nearby(Component)`, `world.all`, `world.count`, `world.players`, join and leave, `world.clock`, `on dawn`, `now()`, the seeded `random` | component filters on queries, `all` and `count`, players by world, play time, time of day, real time stable within a tick, the seed |
| Block edits | `set_block`, `break_block`, `can_edit`, `block_at` | failing at the call, reads through this tick's drafts, late reviewer refusals as a diagnostic (B6) |
| Block ticks and events | `on every` on blocks, `on catch_up`, `on placed`, `on broken`, `on use` | declared timers and catch-up, batches delivered, pausing a timer |
| Worlds and realms | `realm.open_world`, `experience.worlds`, `closing` | `manifold:world/world-spaces`, world events, the `world.manage` permission |
| Conserved amounts and stacks | `mint`, `split`, `merge`, `burn`, `withdraw`, stacks held in state | `manifold:item/amounts`, drafted at the call, `.busy`, an unbalanced run undone |
| Teams and messages | `player.team`, `team.players`, `tell`, synced events | `manifold:entity/teams` (drafted, undoable), `messages` with whole text, `team.manage`, `message.send` |
| Motion | `entity.motion.start`, `stop`, `on entity.motion.ended` | guest motion kinds whose `step` the movement code calls; `motion_ended` (entity event 18, bit 29); since rung 7 `motion.start-until-released` (the motion ends `released` when its player lets an action go) and `MotionStepCall.dt` |
| Looks | `play_cue`, local sounds and effects | `manifold:render/local-cues` with stoppable cue ids, `effect-cues` |
| Brains | `Script("…")` hooks, `brain.remember`, `recall`, `forget`, `mover.*` | hooks as callable functions, memories lent to a hook's call |
| Saves | `was`, `upgrade(old)` | persist declarations and the upgrade call, per part |
| Requests | `on request` | one request queue for screens and client code; `requests.send` |
| Kind settings | block and item `let`s | values in the kind's data entry, read with `kind-settings.of` |
| Spawning | a spawned entity kept in a var | reserved ids (`SpawnAs`) |
| Live settings edits (settings-declarations) | `on settings_changed` | entity event 17, mask bit 28, raised once per entity and component an edit, reset, new default or cleared reference changed |

**Built by script-host-predicted** (engine spec `2026-11-09-script-host-predicted-design.md`,
built 2026-11-10): `predicted on press`, `on release` and `on entity.motion.ended`, as the
host description's `Reaction` kind. The handler's own component writes, motions, local
cues, traces and `manifold:entity/predicted` (`server-begin`, `server-end`, cooldowns and
tags by key) run on the presser's machine; everything else fails the presser's copy and
runs as server code. Not built yet: rewound entity traces in predicted runs, and sending
new client code to remote players after a development-session reload.

Later layers add their own rows to `host.json`: `print`, faults and costs
(script-diagnostics, `manifold:core/diagnostics`), and opening screens
(screens-from-scripts).

## Still missing or different

- **Four partial rows** stay follow-ups outside these layers: `Loot.roll`, `make_noise`,
  `Mail.send_item` and `Carrier.take` / `drop_here`. `Inventory.drop_all` drops a block's
  own container (B3); an entity's inventory isn't dropped, and the run fails in words.
- **Teams:** a team created in a run can't be used by that run (its id is reserved at
  the call, and the team exists from the next tick); joins, leaves and disbands are seen
  at once.
- **Amounts:** a run whose amount changes come from several mods is submitted under one
  rule actor.
- **Kind settings:** values in a data entry are checked against the script's ranges when
  the declarations load, and used as written.
- **Not engine work:** brush strokes, viewport handles and the inspector are studio and
  Enki work; `Scoreboard`, `Quest`, `Guild`, `Zone` and `Cooldown` are base library code
  written in Patina.

## Compiling onto the host

How Patina's constructs lower onto Manifold, as agreed with the engine specs. The
language rules are in [decisions](decisions.md); these are the compiler's side of them.

- **The prelude** names each host member a script reaches: `host fn` (called),
  `host let` (read) and `host event` (heard), and `host set` (set with `=`, never read:
  `host set Brain.keep_awake: bool`, for a member the engine keeps no answer to; reading
  it is P0226, `+=` P0227). New bindings go last, so every binding above keeps its
  place.
- **Handlers** become declared handler systems. Each event is its own nested run, and the
  handler acknowledges each event it handled, so events after a trap are delivered again.
  Events about one entity come on the entity channel; the rest on the host-events
  channel. An `emit`'s handlers run after the emitting run, never inside the call.
- **Components compile to parts**, one engine component per audience in use: the base
  part `<mod>:<component>` holds the server-only vars, and each synced audience is
  `<mod>:<component>--<audience>` (`--public`, `--owner`, `--party`, `--viewers`,
  `--team-<kind>`, where `<kind>` is the team kind's type id, the FNV-1a of its key, in
  16 lowercase hex digits: `sync(Party)` with `Party` keyed `base:party`). Bindings, the inspector and diagnostics use the component's own name.
  `--` in a component key is reserved for parts: the engine refuses a declared key
  containing `--` that names no part. A var whose audience changes moves to another part
  and starts again from its starting value (reported as unconvertible in the persist
  report; the compiler warns on the edit).
- **Field kinds:** `Entity` vars are `EntityRef`, `Player` `PlayerRef` (the durable id),
  `text` `Text` (a `LocalizedText`), `Moment` `Moment` (Unix ms), an amount `Amount` and
  an `ItemStack` `HeldStack`. An amount or stack var is a cell at path `<var>`
  (`<var>/<key>` inside maps and lists); the truth is the cell, and the part's field of the
  same name is a mirror the host keeps, so a synced var shows its value.
- **Purity is the host's too.** Scores, conditions and targets run in `read` mode; motion
  steps and `upgrade` in `pure` mode. The checker's H3 and P4 rules take their effect
  classes from `host.json`, not from a hand list.
- **Upgrades** lower onto the persist-upgrade call: old fields read by name as
  maybe-nothing, assignment only, no world access. A component's `upgrade` runs once per
  part, with that part's old shape; all parts share one persist version.
- **Messages** take whole text with `{@action}` arguments (the `text-bytes` payload).
- **Brain hooks** are named bare in brain files when they are the brain's own mod's
  (`Script("shininess")`, or `Script("Magpie.shininess")` when two components have the
  name), and `mod:name` when they are another mod's [H2; engine ask E5: a bare name
  links in the mod whose data declared the brain]. Hooks and motion steps are a mod's
  callable functions with the fixed signatures `host.json` lists, so a base pack can
  provide them to other mods; the engine calls them as itself. A brain file's
  `mod:name` is checked against that mod's `pub` surface, which lists each `pub`
  component's `pub` functions as signatures and marks those that compute only
  (`// computes only`, from the mod's own check): a score, a condition or a target must
  be one of those [H3, X4].
- **Calls between mods** (engine spec `2026-11-09-mod-calls-design.md`: owner-run calls)
  run as the callee's mod: every host call inside acts as the callee, and held amounts
  and stacks cross calls freely. Each mod is its own sandboxed instance; the host routes a
  call into the callee's instance as a nested run that spends the caller's fuel, at most
  32 calls deep, with a re-entry depth of 2 per mod (a second instance serves a call back
  into a mod already in the chain). The compiler's side:
  - code for calls to dependencies and traits (`manifold:interop/calls`), and the dispatch
    table a mod exports (`manifold:ecs/plugin-calls`), with each function's id a hash of
    its qualified name, so editing its body keeps it;
  - the value encoding of arguments, results and failures, and a signature hash per
    function so caller and callee agree;
  - `offers` and `extend`s, and each function's effect summary (access, the functions it
    calls, waits, fails, compute-only, safe in predicted code), declared in the mod's
    declarations;
  - a waiting call: the engine as built links tasks rather than joining frames, so a
    `pub fn` that waits continues in a task of its own mod (`calls.wait-in`) and the
    caller's task waits on its finishing; cancelling either side cancels the other,
    innermost `defer`s first;
  - the interface file and the uses list in each package, and recompiling local
    dependents when a used item changes. As built, the engine refuses a provider reload
    that changes or removes a function another loaded mod uses ("needs a restart"); the
    joint swap is still to come.
- **Predicted handlers** are callable functions named in the declarations
  (`predicted_handlers`), each with a stable slot, and need `scratch` memory, which
  Patina always uses. `random` in them is seeded from the call's seed, a hash of the
  world's prediction salt, the player, the input tick and the handler's slot. Each `pub fn`
  says whether it is safe in predicted code; the engine refuses an unmarked call from a
  predicted run on the presser's machine. A predicted write to an item's vars fails the
  presser's run, so the compiler reports one, with a quick fix that wraps it in
  `server { }`.
- **Teams** take players by durable id, so offline members work; a team value is its
  stable id.
- **Screens** (engine spec `2026-11-09-screens-from-scripts-design.md`): the compiler
  checks a screen's bindings with the engine's `check_path`, naming the component and
  var, never a part. `sync(viewers)` is the `--viewers` part (the engine's
  `Audience::Viewers`). `open_screen`, `close_screen` and `has_screen_open` are the
  screens layer's rows in `host.json`; `on screen_closed` arrives as the host event
  `screen_closed`, and screen buttons write into the one request queue.
- **Diagnostics** (engine spec `2026-11-09-script-diagnostics-design.md`; the host
  description lists `manifold:core/diagnostics`):
  - The compiler writes a `manifold.debug` section: files with their hashes and a
    `library` flag, each function's qualified name (`Turret.on_tick`), a line table at
    statement level, the sites of every `print` and runtime fault, and one label per
    handler, task function, timer, brain hook and editor stroke. Function numbers must be
    the ones in the component the engine loads, so the section is written after the
    module becomes a component (or the renumbering is turned off). The name section uses
    the same qualified names. Publishing keeps the section; `--strip-debug` removes it.
  - `print` lowers to `diagnostics.log(info, message, site)`; `print.warn` and
    `print.error` to those levels.
  - A runtime fault (an index past the end, `none` where a value is required, a failed
    conversion) calls `diagnostics.failing(reason, site, subject)` before it traps, with
    the `entity` in scope as the subject when there is one.
  - Cost marks, `enter(label, 0)` … `leave(0)`, go around each handler batch, task
    resume, hook, timer and stroke slice: per batch, not per entity.
- **Permissions:** `world.manage`, `team.manage` and `message.send` are held by every
  game module by default; any other mod needs them granted by the operator and listed in
  its `uses`.

## Every host name, reached or not

Patina 1.0's criterion 2: every member, event and resource of `host.json` is reachable
from Patina or left out on purpose. Each is in exactly one of three places:

- **bound**: the prelude (`crates/patina-manifold/prelude/manifold.pta`) names it
  (`host fn … = "Player.tell"`, `host event … = "Entity.interacted"`);
- **reached by the compiled code**: the backend calls or hears it for a construct a
  script writes, though no prelude item names it (below);
- **not reached** (below): `left out` on purpose, or `waits` for what builds it (an
  item of criterion 1, the base library of criterion 3, or an engine ask).

`crates/patina-db/tests/host_reach.rs` holds this: it fails on a `host.json` name in
none of the three or in two, on a name below that `host.json` doesn't have, on a prelude
target that isn't a `host.json` name (what the backend makes is a `guest:` name), and on
a "reached" row the backend's source no longer bears out. It prints the counts per kind.
Names are `Kind.name`; a bare name takes the kind before it.

## Reached by the compiled code

### Members

| Member | What reaches it |
|---|---|
| `Amount.burn`, `merge`, `split`, `mint`, `held_value` | An amount held in a run: `x.burn(reason:)`, `held.merge(other)`, `held.split(n)`, `Coins.mint(n, reason:)`, `.value` [O7]. |
| `Amount.put`, `take`, `value_of` | An amount kept in a var, or a map entry holding one: `self.coins.merge(x)`, `.split(n)`, `.value` [O7]. |
| `Amount.take_from_block`, `put_into_block`, `block_value_of` | Coins, or a map of items or coins, in a component a block needs: its cell ops in a block's run are the run's own cell's, in the engine's item cells on the block, and in the `on broken` of the block that stood there what it held when it broke (`crates/patina-manifold/src/block_cells.rs`) [B3]. |
| `Amount.held_kind`, `lift` | `inventory.take(slot)`, `carrier.take()`, a `given` stack [A6, H6]. |
| `Amount.mint_stack` | `ItemStack.mint(kind, count:, reason:)`. |
| `Amount.roll_loot` | `Loot.roll(@table)`, a loop's list or a local's (`let drops = …`), each stack read with `held_kind` and `held_value` [B7; blocks-1b]. |
| `Amount.place` | `inventory.give(stack)`, `container.put`, `put_or_drop`, `world.drop`. |
| `Block.pause_timer_in`, `resume_timer_in` | A block's `on every` whose code opens with a check of the world: held in a world where the check returns, and let go there once the check, asked again, goes on (feature `block_timer_guards`; owner, 2026-12-05) [B4]. |
| `Block.default_value` | `world.set_block(at, to: @…)` [B6]. |
| `Block.prop`, `prop_slot`, `with_prop` | Reading and writing a block's properties: `block.lit`, `block.lit = true` [B1]. |
| `Block.raise` | `emit` inside a block's code [B3]. |
| `Block.settings` | A block type's settings [B1]. |
| `Block.type_of` | `world.block_at(p)`, `block_as`, a block event's value [B6]. |
| `Brain.carried`, `take_carried`, `put_down` | `entity.Carrier.held`, `carrier.take()`, `carrier.drop_here()` [H6]. |
| `Brain.follow_path`, `path_progress` | `entity.PathFollower.follow(path)`, `.progress` [H6]; `follow(path, speed: 2.5m/s)`, the speed passed in metres a second (0 when none is given, which the engine reads as "keep its speed") [tier 1]. |
| `Brain.pause_path` | `entity.PathFollower.pause()`: the follower stops where it stands and keeps its place, which `follow` of the same path goes on from [tier 1]. A mod that pauses isn't built against an engine that publishes no `Brain.pause_path`. A creature's brain's own path is still the brain's: this pauses the follower a script started. |
| `Brain.path_points` | `path.points`: a `Path`'s corners as places in the world, in order [tier 1]. A mod that asks for them isn't built against an engine that publishes no `Brain.path_points`. |
| `Brain.raise_event` | `emit` of an event a creature's brain names (`Event([Script("spooked")])`) [H6; creatures-1]. |
| `Client.add_shake`, `play_fx`, `request`, `stop_cue` | `camera.shake(…)`, `entity.play_particles(@fx, at:)` and `requests.send(Component.request, …)` in client code [P6, A7; items-screens-1]; `cue.stop()` of the `Cue` client code's `play_cue` and `play_particles` give, kept in a client component's var [P6; owner 2026-11-21; tags-and-cues]. |
| `Client.draw_frame` | A client component's `on frame` drawing [P6]: ropes, lines, rings, words, and boxes (`draw.box`, `FrameShape::Box`) [tier 1]; markers (`draw.marker`) as three `FrameShape::Line`s, not the engine's `FrameShape::Marker` [tier 1]. |
| `Data.entries`, `revision` | `data.all(Chapter)`, and knowing when a kind changed [Q1]. |
| `Diagnostics.enter`, `leave`, `failing`, `print`, `report` | Every run's frame, its failure, `print`, and a fault in client code [D11]. |
| `Entity.apply_effect_for` | `entity.apply_effect(effect, for: 3s)`, and base's `Effects.apply(e, for:)`: the `ApplyEffectFor` op the glue writes for an effect given a time (reach-1); its own member since bulk-14 (base-lib-1's ask E9). |
| `Entity.asset_id`, `asset_key` | An asset named or read as a setting: `@base:stone`, `world.set_block(at, to:)`, `block.near`. |
| `Entity.call_each` | A loop whose body only calls one trait function on each thing it found, with arguments that don't change in the loop (`for t in world.all(Counted) { t.tick(3) }`): one `call-each` for other mods' things, in the order given, an outcome a thing (lists-seams S6, `c43bebeb`; e2e `crossmod::a_loop_of_trait_calls_is_one_call_each`). The owner's batch call, `specs/trait-calls.md` B1 (2026-11-15), is this loop: no form of its own is written [reach, 2026-12-04]. |
| `Entity.call_on` | A call on a thing found by `world.all(Trait, within:, of:)`, or on a cell [X3]. |
| `Entity.check_ops` | Every entity op, checked at the call before it is submitted [A2]. |
| `Entity.emit` | `emit` of a `sync` event [C9]. |
| `Entity.face` | `entity.look_at(at)` [H6]. |
| `Entity.frame_of` | `entity.socket(@…)` in client code [P6]. |
| `Entity.hit` | `entity.damage(amount, kind:, by:, region: r)` with a region: an exact hit on that region of the entity's rig, `DealDamage` and the region's key (`EntityOp::DealHit`); its tag and per-region resource apply and the entity's `Vitals.hit` follows its `damaged`. A region that is `none` when the call runs is area damage, and a call that leaves `region:` out is the area damage it always was, byte for byte [P5; owner-hits, 2026-12-05]. |
| `Entity.input_held`, `input_value` | `entity.input.held(@a)` and `entity.input.value(@a)` (and `player.input`'s) in server and predicted code; client code's reads are this machine's own action states [P1, D5; client-team]. |
| `Entity.offering`, `offering_near` | `world.all(Component)`, `world.all(Trait, within:, of:)` [dec:1459-1461]. |
| `Entity.play` | `entity.play_animation(@…)` [H6]. |
| `Entity.raise`, `raise_summed` | `emit` of an event, summed when its value says so [T7; rung 13]. |
| `Entity.read` | `entity.position`, `owner`, `player.online`. |
| `Entity.read_drop` | `drop.kind`, `drop.count`, `drop.dropped_by` [H6]. |
| `Entity.ref_of` | `world.carrier`, `player.realm`. |
| `Entity.reserve_ids`, `spawn_as` | `world.spawn(prefab, at:)`, which keeps the entity it will be [dec:369-372]. |
| `Entity.spawn_with` | `world.spawn(prefab, at:, with: Bug(speed: 2.0))`: the spawn, its new thing carrying the mod's component `Bug` from its first tick, each var as given or as declared, written as the run writes the component's parts back (`EntityOp::SpawnWith`) [TIER-2 D6; reach, 2026-12-04]. |
| `Entity.world_space` | `world`, `realm` and what reads them (`world.space`, `world.players`, `world.carrier`, `world.spawn`, `world.tell`, a query's region): the world the code's entity is in (`space-of`, `manifold:world/world-spaces`), the default world for code with none [O8; reach, 2026-12-04]. |
| `Entity.resolve` | An entity kept across a `wait`, found again [T6]. |
| `Entity.start_motion_until_released` | `entity.motion.start(m, until: .released(@action))` [P4]. |
| `Events.take`, `handled`, `handled_parts` | Every declared handler's events; a block's timer and catch-up cells, each run alone [D06]. |
| `Inventory.of`, `layout`, `room_for` | `inventory.has`, `count`, `take(slot)`, `has_room_for` [A6]. |
| `Inventory.block_count`, `block_room_for`, `lift_from_block`, `place_into_block`, `drop_all_from_block` | A block's container, which its code names by needing an `Inventory` (`needs storage: Inventory`), its layout the definition's (`manifold:container_layout`): `has`, `count`, `has_room_for`, `take(slot)`, `give` and `drop_all()` on it in a block's run are the run's own cell's, and in the `on broken` of the block that stood there read and take what it held when it broke (`crates/patina-manifold/src/block_inventory.rs`) [B3; the owner's decision, 2026-12-04]. |
| `Item.read_state`, `write_state` | An item's vars (`item Lantern { var fuel = … }`): read from the run's stack when it starts, each changed part written back when it ends [O6; items-1]. |
| `Item.active_with`, `state_of` | The run's item found among its holder's active items: an item task's by its lasting identity, a predicted handler's by the call's ordinal; a predicted handler's synced vars read as the player's machine shows them [O6; items-1]. |
| `Item.call_on` | `item.Trait?.f(…)` in an item's code: a trait's function on the run's own stack, through the one item component of its kind that offers it; nothing when none does [items-1, R12.5]. |
| `Client.held_items`, `held_state` | `me.Wand` in client code: the local player's first active wand and its synced vars, as their machine shows them [items-1, R12.3]. |
| `Camera.set_mode`, `set_pose`, `set_fly_speed` | `camera.set_mode(.top_down)`, `camera.move_to(place, yaw:, pitch:, fov:, over:)` and `camera.set_fly_speed(speed)` in client code [tier 1]: angles in radians as the engine takes them (a `yaw` or `pitch` left out is the camera's own, worked out from the view's forward), the field of view held to 10..150 degrees, the blend to 10 s, the speed to 1,000. A refusal is a problem in the script log with its line and the engine's reason, and ends the handler. |
| `Input.push_context`, `pop_context`, `context_active` | `me.input.enter(@game:placing)`, `leave` and `in` in client code: the context's key, an `InputContext` asset of the mod's `data/declarations/contexts.ron` [tier 1]. A refused `enter` is a problem in the script log with its line and the engine's reason, and ends the handler. |
| `Client.trace` | `camera.trace(toward:, within:, hits:)` and `pointer.entity(within:)` in client code [tier 1]: from the camera's eye or along the pointer's ray, the direction made one long, `within` held to 4,096 blocks, overlays not asked for; the hit's point worked out from the distance, its entity by this machine's handle. |
| `Input.rumble` | `me.rumble(low:, high:, for:)` in client code: a `rumble`, each motor held to 0..1 and the time to a `u16` of milliseconds [tier 1]. No host plays one yet. |
| `Input.use_target` | `me.would_use` in client code: a `Use?` of the volume's prompt as the engine gives it (a `string`), the action that uses it (an `Action`, by its key), whether a hold is needed (its ticks above 0) and a hold's progress (`float?`); none with nothing to use. The volume's index is not read [tier 1]. |
| `Player.teleport`, `body_speeds` | `player.teleport(to:, yaw:, pitch:)` and `player.walk_speed`, `sprint_speed`, `sneak_speed` in server code [tier 1]: `to` is the feet, the eye measured by a first move (and a second when the body's eye isn't a standing one), the look the body's own (`read-entities`) when none is given; four refusals are `TeleportError`'s cases. |
| `Player.realm` | `player.realm` [O8; rung 13]. |
| `Player.receive` | `player.receive(stack)`. |
| `Reaction.server_begin`, `server_end` | `server { }` in predicted code [P2]. |
| `Reaction.has_tag`, `set_tag` | `entity.tags.contains(@t)` in predicted code outside `server { }`, and `entity.tags.add(@t)` and `remove(@t)`, only on its own body [P3; owner 2026-11-21; tags-and-cues]. |
| `Screen.open`, `open_for`, `open_local`, `close`, `close_local`, `is_open`, `is_open_local` | `player.open_screen(@s, on:)`, `team.open_screen`, `world.open_screen` (`open_for`), `me.open_screen`, `me.close_screen` and `me.has_screen_open` in client code (`open_local`, `close_local`, `is_open_local`), `close_screen`, `has_screen_open` [C5; items-screens-1; client-screen-open]. |
| `Team.members` | `entity.players` on a team's entity [M6]. |
| `World.block_at`, `set_block`, `break_block`, `can_edit`, `count_near` | `world.block_at`, `is_empty`, `set_block`, `break_block`, `can_edit`, `block.near` [B6]. |
| `Entity.offering_on` | `entity.Trait?`: the entity's offering component for a `pub` trait, as a thing, or none [C2, X3; crossmod-1 T, the engine's E6]. |
| `Mods.loaded` | `if mod name { … }`: whether an optional dependency loaded, as the engine says for the load [X5; crossmod-1 O, the engine's E2]. |
| `Entity.raise_trait` | `emit` of an event a trait other mods can name promises, by a component offering the trait: the trait's event too, keyed `<trait key>.<event>` (feature `trait_events`) [X3; crossmod-1 E1]. |
| `World.fill`, `edit_area`, `revert` | `wait world.fill(area, with: @kind)`: the area's cells filled over ticks, the task paused on the job until `World.fill_done`, given the count changed or failing `FillError` [B6; world-fill]. Where the engine has `edit_area`, every fill goes through it: a sphere's or a column's cells as a mask of its bounds, `undo: true` (given an `Edit`), and `wait world.replace(@a, with: @b, in: area)`, each cell holding a block of the first type given the second. `wait edit.revert()` is `revert`: the edit undone over ticks, the count changed back [TIER-2 A6]. |
| `World.component_at`, `set_component` | A block's `needs`: the component's record on the cell, read when a run starts and written back when it changed [B3; blocks-1b]. |
| `World.now`, `tick`, `tick_rate`, `sun`, `random` | `now()`, `wait`, `on every`, `world.clock`, `random` [A8, T5]. |
| `World.day`, `set_time_of_day` | `world.clock.day`, `world.clock.day_length` and `world.clock.set(.noon)` (needs `world.set-time`) [TIER-2 A5]. |
| `World.player_by_id`, `player_by_peer`, `player_of` | A player kept across a `wait`, or handed by an event (feature `player_lookup`). |
| `World.players`, `scope_carrier` | `world.players`, a list of the world's players (`.count`, `for p in world.players`) [FL C01], and `world.carrier`; `experience.Ledger` and `crypt.Waves` on the experience's and a world's carriers [O8; experience-worlds]. |

### Events

| Event | What reaches it |
|---|---|
| `Block.event`, `timer_runs`, `catch_ups`, `script_event` | A block's `on use`, `placed`, `broken`, `neighbour_changed`, `on every`, `on catch_up` and its own events, in their whole-id shapes [B3, B4, B5]. |
| `Block.timer_held` | A held block timer would have run in a world: its check is asked again there (feature `block_timer_guards`) [B4]. |
| `Entity.motion_ended` | `predicted on entity.motion.ended(why:)`, a predicted handler's trigger [P4]. |
| `Entity.equipped`, `unequipped` | An item's `on equipped`, `on unequipped` and `on load`: the bits of its item scope, whose records are `EntityEvent::ItemActive` [O6; items-1]. |
| `Entity.request`, `Screen.request` | A component's `request` handler, from client code or a screen [A7]. |
| `Entity.script_event`, `script_event_summed` | `on <event>` for an event a component emits [T7]. |
| `Entity.synced` | A client component's handler of a `sync` event [C9]. |
| `Entity.trait_event` | `on Trait.event(thing: Trait)`: a trait's event from whatever offers it, in any mod, the thing rebuilt from the record's entity and offering component; the key is named in the handler system's scope and the trait declared used [X3; crossmod-1 E1]. |
| `Screen.closed` | `on screen_closed(player:, screen:)`: its record (`HostEvent::ScreenClosed`), which the glue routes to the components of what the screen is about (the prelude binds the event as `Entity.screen_closed`) [C5; items-screens-1]. |

### Resources

| Resource | What reaches it |
|---|---|
| `frame_clock` | `dt` and `on frame(dt:)` in client code [P6]. |
| `local_player` | `me` in client code [P6]. |
| `camera_view` | `camera` in client code: its `position`, `forward`, `up` and `fov` [P6; reach-1], and its `mode` [tier 1]. |
| `pointer_view` | `pointer` in client code: its `free`, `over_view`, `origin`, `direction`, `block` and `face`, and `on_ground(at:)`, worked out from the ray. Its buttons, wheel, modifiers and the cursor's pixels aren't read [P6; tier 1]. |
| `cursor_target` | `crosshair` in client code: its `block` (the block hit, what breaking acts on) and `place` (the cell in front of the face hit, what placing acts on), each `none` with nothing in reach [reach, 2026-12-04]. |
| `input_device` | `me.device` (its `prompt_device`, a `Device`) and `me.gamepad` (its `family`, a `Gamepad?`) in client code, and a client component's `on device_changed(to:)`, heard in the frame system on a frame the device differs from the one before. A number past the cases reads as the first `Device` and as `Gamepad.other`; `ui_mode` and `bindings_generation` are not read [tier 1]. |
| `action_catalog`, `action_states` | Client code's `on press(@a)` and `on release(@a)`, once per input tick, and `me.input.held(@a)` and `.value(@a)`: an action's view handle found by its key in the catalog, its bits and value in the tick's states [P1, P6; client-team]. |

## Not reached

### Members

| Member | Status | Why |
|---|---|---|
| `Entity.all`, `count`, `nearby` | left out | Finding is one `entity.offering` question: `world.all`, `entity.nearby(Component)`. |
| `Entity.spawn` | left out | A spawned entity is made `SpawnAs` with reserved ids, so a script can keep it. |
| `Events.log` | left out | `print` goes to `Diagnostics.log`. |
| `Item.call_on_waiting` | left out | A trait's function on a stack that may wait: `item.Trait?.f()` gives nothing and doesn't wait (P0908), and an item's handler doesn't wait (P0882). |
| `Item.offering_on` | left out | Which item component of a stack's kind offers a trait's function: `item.Trait?.f()` calls it and does nothing when none does, so nothing asks first; no stack is kept as a thing. |
| `Reaction.cooldown_ready`, `start_cooldown` | left out | The `_of` forms, which name the entity. |
| `Brain.hold_look` | left out | `entity.look_at` turns a creature's head; a task's look is let go when the task ends (dec:1121-1123). A look held past every task is the brain's data, not a script's (creatures-1). |
| `Amount.read`, `read_block` | left out | An amount is read where it is kept (a var's `.value`, a held one's, a block's cell's through `block_value_of`); a cell's whole value as bytes has no construct. PROVISIONAL, reach-1; `read_block` B3, 2026-12-04. |
| `Block.pause_timer`, `resume_timer` | left out | A block's timers run while its chunk is loaded and are the engine's (B4, dec:962-963, 893-896); no decision pauses one from a script. PROVISIONAL, reach-1. |
| `Block.sim_clock` | left out | Time away reaches block code as `on catch_up(missed:, away:)` (B5). PROVISIONAL, reach-1. |
| `Data.entry` | left out | Code reads a kind's files with `data.all(Chapter)` (dec:1795-1796); no decision reads one by key. PROVISIONAL, reach-1. |
| `Entity.motion` | left out | No decision reads which motion runs: `on entity.motion.ended(why:)` says when one ends, and the engine answers a kind's key, which no Patina value is. PROVISIONAL, reach-1. |
| `Entity.play_effect`, `stop_effect` | left out | No decision plays a particle cue from server code: client code plays local effects (P6, dec:1292-1293), and `host.json`'s assets have no particle kind, so a script couldn't name one checked. PROVISIONAL, reach-1. |
| `Player.allied` | left out | Which teams are allied is the team kinds' data; no decision asks it of a script. PROVISIONAL, reach-1. |
| `Player.teams` | left out | Every team of any kind: no decision asks it. `player.teams(Party)` (M6) is `Player.teams_of_kind`, bound (client-team). |
| `World.send_entity` | left out | A world is sent its players (`player.send_to(world)`); no decision moves another entity between worlds from a script. PROVISIONAL, experience-worlds. |
| `World.downtime` | left out | How long the server was off is `now()` against a kept `Moment` (dec:477-485); code that was away is handed `away:` in `on catch_up`. PROVISIONAL, reach-1. |
| `World.seed` | left out | Randomness is `random`, seeded by the engine (dec:962-963); predicted code never sees the terrain seed (dec:1359-1360). |
| `World.remove_component` | left out | A needed component's record goes with its block (the engine removes it on a break); no decision removes one from a script while the block stands (blocks-1b). |
| `World.surface_at` | left out | In a brush, `world.surface_at` reads the stroke's own area (rung 16), never the live world; no decision reads the surface from server code. PROVISIONAL, reach-1. |

### Events

| Event | Status | Why |
|---|---|---|
| `Block.timer` | left out | A block's `on every` hears `timer_runs`, its whole-id shape. |
| `Entity.ability_started`, `ability_ended` | left out | Abilities are the engine's verbs, declared in data; no decision hears one from a script. PROVISIONAL, reach-1. |
| `Entity.block_hit` | left out | No decision hears a hit stopping on a block. PROVISIONAL, reach-1. |
| `Entity.despawned` | left out | A despawned entity drops out of every list and var on its own (dec:701-702); no decision has a component hear its own end. PROVISIONAL, reach-1. |
| `Entity.lod_changed` | left out | A creature's components hear its wake as `on catch_up` (H7; B5): the engine delivers a wake from dormancy as `Entity.catch_up`, as it does a reload (catch-ups). No decision hears a detail tier itself. |
| `Entity.spawned` | left out | No decided form hears it: the examples that wrote `on spawned` are rejected (T5, T7), and a component starts from its vars' values. PROVISIONAL, reach-1. |
| `Team.created`, `disbanded` | left out | A team is made and ended by its own kind's code (M6, dec:387), which knows; no decision hears it elsewhere. PROVISIONAL, reach-1. |
| `World.player_changed_realm` | left out | `on player_entered_realm` is the same move, with the player's lasting id. |
| `World.edit_refused` | left out | An edit is checked in its run (`set_block` fails `EditError`, `can_edit`); this event says the engine let one through that it then refused, an engine defect (its own words). |
| `World.overflow` | left out | Records dropped past a handler inbox's limit: the engine's to report, not a script's to hear. PROVISIONAL, reach-1. |

### Resources

None: every resource client code is given is read.

## Checking the corpus against the host

```
node tools/host_inventory.js
node tools/host_inventory.js --host <path to host.json>
```

The first refreshes the list of names the corpus uses without defining them
(`examples/host-names.json`). The second also checks each one against a host description
and lists those it doesn't describe. Run against `host.json` on the engine's
`claude/script-host-predicted` branch (contract 0.2.0, hash `80077c2909192d7e`), 34 of
the corpus's 162 names match directly. Most of the rest are base library code (`Cooldown`,
`Zone`, `Scoreboard`, `PathFollower`), Patina spellings of host members read through rows
rather than named functions (`Entity.position`), or the partial rows above. Read the list
by hand; it is not a pass or fail.
