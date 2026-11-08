# Host API inventory: what Patina needs from Manifold

Every engine call, type and event the design uses, checked against the Manifold engine
as of 2026-11-08 (`Manifold-Game/manifold`, `main` at `c164a4e43`). It answers two
questions: what does the engine already do, and what would Manifold have to build so
that the example scripts could run.

How it was made: `tools/host_inventory.js` lists every name the example corpus uses
without defining it (158 names: types, members, functions, events; written to
`examples/host-names.json`). Those were grouped into 74 mechanisms and each was searched
for in the engine's code, base packs and docs. The engine's own
`docs/handbook/capabilities.md` is partly out of date (last checked 2026-10-01); this
audit went by the code.

**Status:** **exists** (the mechanism is there) · **partial** (part of it, or only in a
narrower form) · **missing** · **base content** (a base pack or the Enki mod provides it,
not the engine). "Needed by" names the Patina decisions that rely on it.

## The short version

1. **The engine already does most of it, natively.** Of 74 mechanisms, 28 exist, 2 are
   base content (Enki), 37 exist partly and 7 are missing. The partial ones are mostly the right
   mechanism with a narrower shape (ability-only prediction, physics-only raycasts,
   party state kept by the game).
2. **Almost none of it is reachable from guest code.** The 0.2 WIT has no function-bearing
   interfaces for entities, spatial queries, players, world time, the world seed, items,
   gameplay, animation, motion, traces or AI. Patina scripts are guest code, so **the
   single biggest piece of work is a host binding layer**: Patina's view of `world`,
   `entity`, `player`, `block`, `item`, `brain` and the rest, implemented in the engine.
3. **Eleven things are genuinely missing:** the seven missing mechanisms, plus four
   whose existing part doesn't cover what Patina needs. They are engine work regardless
   of Patina:

   | Missing | Needed by |
   |---|---|
   | Block random and scheduled ticks (`on_random_tick` is never dispatched) | B4 |
   | Block catch-up when a chunk reloads | B5 |
   | Realms (groups of worlds, per-realm player data) | O8 |
   | A deterministic real-time clock for simulation (`now()`) | A8 |
   | Hot reload of guest code | M4, development sessions |
   | Inspector editing of component settings, with ranges and steps | E6, D1 |
   | Scoreboards | M1 (base library) |
   | Engine side of runtime world open/close (spaces exist, nothing opens them) | O8 |
   | Saving paused script calls with the world | M4 |
   | A journal to undo a failed run's changes | A2 |
   | Save migrations between component persist versions | O5 |

4. **Several decisions stretch existing mechanisms**, the largest being:
   - prediction for script code, not only abilities (P2, P3);
   - motion step functions the movement code calls each tick, with motion-ended reasons
     (P4; pull, tether and launch are then base library code);
   - messaging styles and team targeting (M7);
   - team and party state with a `Party` audience (M6, Q4);
   - interact, touch and "given" events (C1, H6);
   - procedural part animation, the door's hinge (D12);
   - equipped and unequipped events (O6);
   - conserved amounts separate from items (A9, O7);
   - script considerations and tasks for brains (H2–H4, Talos D5);
   - writing brain memories from outside (H6);
   - immediate client drawing and camera shake (P6).

## World, blocks and platform

| Mechanism | Status | Evidence | Gap | Needed by |
|---|---|---|---|---|
| Players in a world; join and leave events | partial | `manifold-server-state/src/connection_set.rs`; `DespawnReason::PlayerLeft` | No per-space player list or join/leave event for guests | M1, `world.players` |
| Entities with a component near a point, closest first; counts | partial | `manifold-ecs/src/spatial.rs` `SpatialIndex` | Filters by spatial layer, not component; guests only get `query-entities(type)` | T1 |
| Block at a position; is a cell empty | exists | WIT `world/block-read.wit` `get-block` | Non-resident chunk reads as none (matches B6) | B6 |
| Top surface at x/z with slope | partial | mask predicates `surface`, `slope`; `manifold-nav` `nearest_standable` | No column scan or slope value | E2 |
| Place or break a block through transactions | partial | `block-transactions.md` `transaction::submit`, `BlockOps`; break-with-drops only on the player path | No one-call set/break for scripts | B6 |
| "May this actor edit here?" | partial | `protections.rs` `Protections::first_blocking` | No combined query (nodes, protections, reviewers); no WIT | B6 |
| Bulk fill over several ticks | exists | `fill` op, multi-tick apply | — | B6 |
| Raycast blocks and entities | partial | WIT `physics.wit` `raycast`; `manifold-anim/src/hit.rs` | Physics bodies only; characters use separate hit volumes | P5 |
| Block of type X within N | exists | mask `near(r)` | Radius capped at 16 | B1 |
| Block state properties read and write | exists | `block-states.md` stored properties | Writes go through a transaction | B2 |
| Random and scheduled block ticks | **missing** | `block_behavior.rs`: trait, never dispatched | No tick system | B4 |
| Catch-up when a chunk reloads | **missing** | only agents (`coord/offline.rs`) and processor maths | — | B5 |
| Sparse block components | partial | `block-components.md`; ops 5/6 | Guests can't read them; default space only | B3 |
| Several world spaces, open/close at runtime | partial | `world_space.rs` `WorldSpaces::create_space` | Only `DEFAULT` is created; no runtime route | O8 |
| Realms and per-realm player data | **missing** | player records are per world | — | O8 |
| World clock: time of day, night, dawn | partial | `world_time.rs` `WorldTime`; `WorldClock` | No `is_night`, no dawn/dusk events | A8, B1 |
| Real-time clock for simulation | **missing** | `core/clock.wit` is tick-derived by design | — | A8 |
| Seeded random and deterministic maths | exists | `manifold-det` `DerivedRandom`, `det_sin` | World seed not exposed to guests | P7 |
| Saving script state with the world | partial | WIT `blob-store`; player record keeps guest components | Nothing saves paused calls | M4 |
| Fuel metering | exists | `manifold-wasm-meter`; `MAIN_CALL_FUEL` | Baked (non-sandboxed) mods aren't metered | A2, H3, H7 |
| Undo a failed run | partial | a trapping system's writes are dropped; transactions all-or-nothing | No journal; the mod is disabled after a trap | A2 |
| Hot reload of mod code | **missing** | capabilities.md "design" | Only assets, UI, shaders and models reload | M4 |
| Mod dependencies, versions, optional | exists | `manifold-modloader/src/resolver.rs`, `manifest.rs` `optional` | — | X5, X6 |
| Keep a removed mod's data | exists | unknown blocks keep state strings; offline records | Restores at spawn or boot, not mid-session | X7 |
| Data registries; a mod declaring a new kind | partial | `data-stage.md`; `extension-points.md` `kind = "data"` | New kinds are engine-only; a mod's data point is opaque | Q2 |
| Economy ledger with reasons and alarms | exists | `manifold-item/src/ledger.rs`; `CapVerdict::SpawnAlarm` | Alarms are log diagnostics | B7, A9 |
| Persist versions; mismatch behaviour | partial | `PersistMeta::Codec{version}`; mismatches stay offline | No migrations | O5 |

## Entities, players and gameplay

| Mechanism | Status | Evidence | Gap | Needed by |
|---|---|---|---|---|
| Position, despawn, spawn a prefab | exists | `archetype/spawn.rs` `spawn_archetype`; `despawn_with` | Engine-only; no entity WIT | C7, T1 |
| Animate a named model part with easing | partial | `manifold-anim` `AnimOp` | Only authored clips or graph params; no procedural part tween | D12 (the door) |
| Socket position; look at a point | partial | `manifold-anim/src/socket.rs`; AI `Look` | No general socket query; look-at only for AI | P6, H4 |
| Gameplay tags; entity owner | exists | `tags.rs` `TagContainer`; `EntityOwner` | — | D1, T5 |
| Add and query components from guest code | exists | WIT `ecs/resource-bundle.wit` | Limited to the system's declared access | C2 |
| Interact, touch and "given" events | partial | `UseAction::Interact`; `PhysicsEvent::ContactStarted` | Interact only opens containers; no touch sensor; no "given" | D4, C1, H6 |
| Messages in styles to a player, everyone, a team | partial | `S2C::ChatBroadcast`, `ActionRefused` | No title, subtitle or hint styles; no team target; no tell API | M7 |
| Teams and parties; member-only sync | partial | `set_party_resolver`; `factions.rs` | Game keeps party state; `Party` audience refused | M6, Q4 |
| Inventory has, take, give, room, count, give-or-drop | partial | `manifold-item/src/ops.rs` `ItemOp`, `Overflow`; drop policies | No count or has-room helpers; item WIT deferred | A5, B7 |
| Containers; equipment slots; equip events; hotbar | partial | `items/{host,block_host,hold}.rs`; slot roles | No equipped/unequipped event (reserved) | O6, H4 |
| Ground drops with dropper; carrier socket | exists | `drop.rs` `ItemDrop{origin}`; AI `Carrying` | — | H3 |
| Item kinds, per-stack data, mint with reason, split, merge, unique | exists | `manifold-item` `stack`, `patch`, `merge`, `uid` | — | A6, B7, O6 |
| Loot tables from code | exists | `loot.rs` `roll_loot` | — | B7, Q5 |
| Conserved amounts separate from items | partial | container `Balance` sections; ledger | Only as fungible item kinds | A9, O7 |
| Timed effects; stats | exists | `apply_effect`; `effects.rs`; `stats.rs` | No per-call duration override (`for: 5s`) | F4 |
| Health, damage with a source, died event | exists | `damage-receiver` + base-vitals `base:health`; `Died` | — | T7 |
| Cooldowns; abilities with costs and charges | exists | `abilities/` | Cooldowns are ability effects; base `Cooldown` component is ours to write | F4, F14 |
| Sound, data cue, one-shot animation, noise for AI | exists | `emit_cue`; `S2C::SoundCue`; `AnimOp::PlaySlot`; `StimulusBus` | Engine-only routes | D1, P2, H4 |
| Zones: who's inside, entered and left, team holding | partial | `TriggerVolume`; base-logic `trigger_volume` | No team-hold; filters only players or tags | M1 |
| Scoreboard | **missing** | — | Base library work | M1 |
| Follow a placed path with progress and arrival | partial | `manifold-nav` corridors | Goal pathfinding only, no authored path | T5 |
| Offline mail | partial | `CustodyPurpose::Mail` declared; trade returns | Mail unused | A5 |
| Saved player components; owner-only sync | exists | entity persistence "Players"; `Audience::Owner` | — | C1, C4 |
| Prefabs; player archetype | exists + base content | `archetype/def.rs`; `base-player` designation | — | C1, C10 |
| Wiring events to functions in data | exists | `manifold-ai:io-link`; `coord/io.rs` | No wiring panel UI | D4 |

## Input, motion, client, AI and editor

| Mechanism | Status | Evidence | Gap | Needed by |
|---|---|---|---|---|
| Input actions in data, scopes, rebinding, edges on input ticks | exists | `manifold-input/src/decl.rs` `ActionDecl`; `PlayedFrame` | — | P1 |
| Held state and axis values from simulation code | exists | `PlayedInputView` | No key-based helper on the server | P1 |
| A player's binding inside a message | partial | `InputSystem::prompt`; UI key hints | `LocArg` has no action variant | P1 |
| Own-action prediction with rollback | partial | `abilities/predict.rs` `PredictionLedger` | Ability-only; no general prediction | P2, P3 |
| Motion step functions: the movement code calls a script's `step` each tick, on both machines | partial | `MotionOverride` (fixed velocity for N ticks); `CharacterImpulses::push` | Needs a call-out to a compute-only guest function per step, replayed on correction; pull, tether and launch then live in the base library | P4 |
| Motion ended, with reason | partial | `OverrideReport`, `StopMask` | Folded into ability outcomes; no event | P4 |
| Movement settings, prediction-safe | partial | `MovementParams` | Fly speed, no-clip, momentum only; no gravity or walk speed | P4 |
| Aim from an input frame; lag-compensated traces | partial | `PlayedStepView.view`; `AnimBridge::trace` | Rewound traces are ability-only | P5 |
| Client-only per-frame code, immediate drawing, camera shake, HUD | partial | WIT `world-overlay.wit` (retained); `ClientUiDriver` | Retained not immediate; no camera shake | P6 |
| Requests from a screen to the server | exists | WIT `mod-channel.wit`; `ChannelLimits` | No typed request/reply | A7 |
| Sync to owner, viewers, team; synced events | partial | `Audience{Owner,Public,Viewers,Party}` | `Party` refused; no audience-scoped events | C4, C9, M6 |
| Brain memories; writing one from outside; change events | partial | `Memories::set`; impulses `on: Event` | No external write API | H6 |
| Styles from outside; running activity; activity changed | partial | `ai::set_style`; `Brain.activity` | No activity-changed event | H6 |
| Script considerations and tasks; signals; pin awake | partial | `send_signal`, `schedule_wake`, `AiPins` | `Custom` (Talos D5) refused at load; no task hooks | H2–H4, H7 |
| AI detail tiers and budget | exists | `manifold-ai/src/lod.rs` | "Skip guest hooks" defined, no hooks yet | H7 |
| Brush scripts: strokes, edit buffer, one undo, preview, budgets | base content | Enki `enki-script` (Lua) | Patina replaces the Lua (E1) | E1–E4, E7 |
| Blueprint placement; spread-out scatter | base content | Enki `stamp.rs` | Spacing along dabs only, no area scatter | E2 |
| Viewport handles bound to settings, undoable | partial | overlays "Manipulators" (`Dial`, `Radius`) | Mod wires values and undo itself | E5 |
| Inspector editing with ranges and steps | **missing** | `entity_inspector.rs` read-only | No write path, no range metadata | E6, D1 |
| Live edits in development sessions | partial | asset, UI and model hot reload | No data-stage live reload; no code reload | M4 |
| Localised text with variables | exists | `LocalizedText`; Fluent | — | C11 |
| Network time and effective ticks | exists | `effective_tick`; `server_tick_of_input` | — | P2, P7 |

## Regenerating

```
node tools/host_inventory.js
```

refreshes the name list (`examples/host-names.json`). The engine audit itself was done
by hand against the engine repository; redo it when the engine moves on, or when new
scripts add names.
