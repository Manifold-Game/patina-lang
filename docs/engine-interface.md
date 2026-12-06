# The engine's mod interface, function by function

[host-api.md](host-api.md) accounts for every name of the engine's script list
(`host.json`). That list is not the engine: it was written for the examples, and the
engine offers a mod more than it names. This page accounts for the rest, so that what
Patina can't reach is written down and not merely absent.

Every function of every interface under the engine's
`crates/manifold-wit/wit/` is in exactly one place:

- **on the script list**: a `host.json` member names it, and host-api.md says whether
  Patina reaches that member;
- **used by the compiled code**: the compiler's output calls it, and no script names it;
- **not for a game's script**: it serves another kind of mod, or the engine's own tests;
- **not reached**: an author could want it and Patina has no way to it, with the tier
  it is planned in;
- **unsorted**: part of an interface the compiled code uses, which it doesn't call;
  nobody has yet said whether Patina loses something by that.

`crates/patina-db/tests/interface_reach.rs` holds the page to the linked engine: a
function the engine adds fails the test by name until it has a row here, a row naming a
function the engine dropped fails, and a "used by the compiled code" row must still be
true of the compiler's source.

The tiers (decided 2026-11-24): **1** is what any game that isn't first-person needs,
built first, with the tower defence as its example; **2** follows, each subject with a
small example of its own; **3** waits for something that needs it; **out** is proposed
as left out on purpose.

## Used by the compiled code

| Interface | Functions | What reaches them |
|---|---|---|
| `manifold:core/plugin-lifecycle` | `declarations`, `start` | Every mod: what it declares, and its start. |
| `manifold:core/journal` | `begin`, `commit`, `rollback` | A run that fails is undone; a `fails` call is a nested run. |
| `manifold:core/tasks` | `take-due`, `take-lost`, `pause`, `pause-on`, `finish`, `start`, `cancel`, `start-on-block`, `take-due-on-blocks` | `wait`, `start`, a task's `cancel`, and a block's tasks. |
| `manifold:core/timers` | `take-due`, `ran` | `on every`. |
| `manifold:ecs/plugin-systems` | `run-system` | Every handler runs in a system. |
| `manifold:ecs/resource-bundle` | `read-resource`, `query-entities`, `read-entity-component`, `write-entity-component`, `insert-entity-component`, `read-entity-components` | A component's vars and parts, read and written by a run. |
| `manifold:ecs/plugin-calls` | `call` | A `pub fn` another mod calls. |
| `manifold:perms/permissions` | `has`, `level`, `limit`, `own-has`, `own-level`, `own-limit` | `player.may`, `player.is_admin` and `player.limit`, from the server and of `me` from client code (TIER-2 A2). |
| `manifold:ui/client-ui` | `notify-bytes` | `me.notify` (TIER-2 A3). |
| `manifold:core/analytics` | `emit` | `analytics.emit` (TIER-2 A4). |
| `manifold:core/diagnostics` | `log-text` | `print` of a `text`: the log shows its key and arguments (screens-text-1 E5). |
| `manifold:world/protections` | `protections-of-bytes`, `set-protections-bytes` | `world.protect` and `world.unprotect`: the mod's set read, changed by one area and set again (TIER-2 A7). |
| `manifold:world/world-edit` | `broken-component-at` | A component a block needs, read in the `on broken` of the block that stood there as it was when the block broke (B3). |
| `manifold:ecs/plugin-block-calls` | `call-on-block` | A trait a block type offers. |
| `manifold:ecs/plugin-item-calls` | `call-on-item` | A trait an item offers. |
| `manifold:interop/calls` | `call`, `offers`, `call-waiting`, `wait-in`, `finish-waiting`, `call-struct`, `call-script`, `carry-player`, `run-player` | Calls between mods, the ones that wait, a dependent's struct, and a `Script` a dependent's data names; the player whose run a call is part of, carried to the callee and taken there (B6, Q34). |
| `manifold:interop/plugin-extensions` | `describe`, `invoke` | A `brush`, compiled as an extender of the editor's point. |
| `manifold:entity/entity` | `archetype-id`, `players`, `submit`, `take-results`, `take-events` | Entity ops as a run's batch, their results, and the engine's events. |
| `manifold:entity/teams` | `create` | `world.create_team`. |
| `manifold:entity/brain` | `has-brain` | `Entity with Brain`: whether an entity has a brain (F12, F13). |
| `manifold:item/containers` | `submit`, `take-results` | Item ops as a run's batch. |

## Not for a game's script

| Interface | Functions | Why |
|---|---|---|
| `manifold:internal/probe` | `bump`, `record-reading`, `echo`, `read` | The engine's own probe of the contract's shapes. |
| `manifold:internal/plugin-probe` | `run`, `name` | The same probe's export. |
| `manifold:ui/plugin-draw` | `plugin-manifest`, `build`, `handle-interaction` | The export of a client plugin, another kind of mod. |
| `manifold:ui/plugin-ui` | `ui-manifest`, `build-ui-state`, `handle-ui-event` | The export of a UI backend written as code. A Patina mod's screens are data. |
| `manifold:ui/client-ui` | `notify`, `open`, `close`, `mark-dirty`, `is-open` | The plain-string notice (`me.notify` sends the engine's text, which is translated), and UIs the client owns written as code. A Patina mod's screens are data. |
| `manifold:world/protections` | `set-protections`, `protections-of` | The plain-string reasons: `world.protect` sends the engine's text, which is translated. |
| `manifold:ui/ui` | `read-entity-component`, `read-resource`, `write-entity-component`, `write-resource` | What that UI backend reads and writes. |
| `manifold:entity/gameplay` | `stat-id`, `damage-type-id`, `effect-id` | Id lookups: a script names a stat, damage type or effect by its key, and the compiler resolves it. |
| `manifold:world/plugin-content-reload` | `content-reload` | A development session's block content reload, followed by the mods that own block content in code. |

## Not reached

| Interface | Functions | Tier | What an author would want it for |
|---|---|---|---|
| `manifold:input/input` | `set-base-context`, `set-context-cursor`, `cursor-grabbed`, `submit-command`, `take-events` | 1 | A game's base context and a context's cursor set from code, whether the cursor is grabbed, commands, and the input events (a context suspended or resumed, the device changed). |
| `manifold:render/camera` | `set-camera-bindings` | 1 | Drags of the detached camera (look, orbit, pan, dolly) on the mod's own actions. |
| `manifold:render/world-overlay` | `apply`, `take-events`, `supports-op` | 1 | Shapes that stay, and clicks and hovers on them. |
| `manifold:entity/settings` | `submit`, `take-results` | 2 | Changing another entity's settings from code. |
| `manifold:perms/permissions` | `actor-has`, `declared` | 2 | Whether the player behind a run may do something, and the permissions every mod declares. |
| `manifold:world/block-read` | `get-block`, `read-region`, `chunk-states`, `registry-snapshot`, `registry-hash`, `tables-snapshot` | 2 | Reading many blocks at once, on either side. |
| `manifold:world/block-transaction` | `submit`, `take-results`, `cancel`, `supports-op`, `hold-chunks`, `release-chunks`, `set-detail-focus` | 2 | Many block edits as one that lands whole or not at all. |
| `manifold:world/props-view` | `kinds`, `kind`, `get`, `query-box`, `raycast` | 2 | Reading the props placed in the world. |
| `manifold:world/plugin-edit-policy` | `decide` | 2 | Deciding or refusing each block edit a player asks for. |
| `manifold:world/plugin-review` | `review-transaction` | 2 | Refusing another mod's or player's bulk edit. |
| `manifold:world/block-world` | `take-results` | 2 | What the edit policy's own proposals came to. |
| `manifold:storage/blob-store` | `read`, `write`, `delete`, `list`, `take-completions`, `quota` | 2 | Data kept in the save beyond a component's vars. |
| `manifold:ui/hud-catalog` | `enumerate-hookable-layers` | 2 | Which built-in HUD layers there are. |
| `manifold:ui/hud-layout` | `apply-layout` | 2 | Moving or hiding a built-in HUD layer. |
| `manifold:ui/hud-reskin` | `apply-reskin` | 2 | Restyling a built-in HUD layer. |
| `manifold:ui/client-state` | `read-value` | 2 | A few facts of the player's client. |
| `manifold:ui/client-command` | `submit-command` | 2 | A few commands of the player's client. |
| `manifold:item/items` | `kind-component`, `view` | 2 | An item kind's data, and a stack as it is shown. |
| `manifold:core/clock` | `now-instant`, `now-system-millis` | 2 | The host's clock. |
| `manifold:physics/physics` | `raycast`, `cast-rays`, `shape-cast`, `overlap`, `body-state`, `body-mass-properties`, `read-bodies`, `joint-state`, `resolve-id`, `usage`, `submit`, `take-results`, `supports-op` | 3 | Rigid bodies, joints, and asking the physics world what is where. |
| `manifold:interop/jobs` | `submit`, `submit-kernel`, `cancel`, `cancel-group`, `take-completed`, `take-completed-ext`, `lane-count` | 3 | Work done off the tick. |
| `manifold:interop/plugin-jobs` | `run-job` | 3 | The export that runs such a job. |
| `manifold:interop/extensions` | `providers`, `invoke`, `invoke-metered`, `call-grant` | 3 | Calling into a point another mod offers to be extended. |
| `manifold:storage/local-files` | `read`, `write`, `delete`, `list`, `take-completions`, `quota`, `export-to-user` | 3 | Files on the player's own machine. |
| `manifold:storage/persistent-storage` | `read-config`, `write-config`, `read-log`, `append-log`, `read-history`, `append-history` | 3 | A mod's own configuration and log. |
| `manifold:storage/asset-source` | `read` | 3 | Reading a file the mod ships. |
| `manifold:ui/text-shape` | `faces`, `register-face`, `shape` | 3 | Text as outlines, for modelling. |
| `manifold:ecs/component-reads` | `entities`, `read` | 3 | Client code reading components it names at run time. Added for editor gizmos, which no host runs yet. |
| `manifold:entity/client-ids` | `of`, `resolve-id` | 3 | An entity id a client can send its server. Added for the same. |
| `manifold:net/mod-channel` | `send`, `send-to`, `broadcast`, `take-inbound`, `begin-transfer`, `transfer-chunk`, `take-transfers`, `set-accepting-players`, `take-inbound-timed`, `input-tick` | out | Messages between a mod's two halves. Patina gives requests, synced vars and synced events in their place; large transfers have no counterpart. |

## Unsorted

| Interface | Functions | What it is |
|---|---|---|
| `manifold:core/tasks` | `declare`, `signal`, `take-lost-on-blocks`, `take-dropped`, `take-dropped-on-blocks` | Declaring wait sites by call; waking every task waiting on a key; the block tasks lost to a code change; the tasks dropped after a failed clean-up. |
| `manifold:ecs/resource-bundle` | `write-resource`, `remove-entity-component`, `write-entity-components` | Writing a resource; taking a component off an entity; writing several at once. |
| `manifold:entity/entity` | `archetype-key`, `supports-op`, `subscribe`, `subscribe-ext`, `subscribe-mask`, `unsubscribe` | An archetype's key from its id; whether the host applies an op; subscribing to entity events by call. |
| `manifold:core/diagnostics` | `log-target` | A log line with its target. |
| `manifold:interop/calls` | `declare`, `call-on-waiting` | Declaring offered functions by call; a call on an entity's trait that may wait. |
| `manifold:item/containers` | `list-containers`, `read-slot`, `supports-op` | An entity's containers, with why when they can't be read; what one slot holds; whether the host applies an op. |

## Client views

Beside its functions the engine serves a mod's client half read-only views of the
client's state. It registers 23 (`PLATFORM_CLIENT_SPEC_IDS` in the engine's
`crates/manifold-client-state/src/bridged_specs.rs`). The mod contract publishes eight
of them (`[resources]` in `PAYLOADS.toml`): the camera view, the frame clock, the local
player, the action states, the action catalog, the pointer view, the cursor target view
and the input device view, which `host.json` lists and host-api.md accounts for. The
other fifteen are served and not published, so
no mod outside the engine's own is promised them. Each needs the engine to publish it
before Patina can bind it. The test holds this table to the engine's list.

| View | Tier | What it is |
|---|---|---|
| `manifold:input_ownership_view` | 1 | Which mod's input context holds the keys and the pointer. |
| `manifold:client_press_edges` | 1 | The presses and releases of this frame. |
| `manifold:role_handles` | 1 | The actions bound to the engine's input roles. |
| `manifold:held_item_view` | 2 | What the player holds, as the client has it. |
| `manifold:water_target_view` | 2 | The fluid under the crosshair. |
| `manifold:permissions_view` | 2 | What this player may do. |
| `manifold:block_catalog` | 2 | Every block kind and its states. |
| `manifold:fluid_catalog` | 2 | Each block's fluid. |
| `manifold:world_clock` | 2 | The world's time. |
| `manifold:planet_params` | 2 | The planet the sky is drawn for. |
| `manifold:time_scale` | 2 | How fast the world's time runs. |
| `manifold:tick_rate` | 2 | The session's ticks a second. |
| `manifold:sim_control` | 2 | Whether the simulation is paused or stepped. |
| `manifold:outbound_block_edit_queue` | 3 | Block edits client code asks for. |
| `manifold:outbound_bui_open_queue` | 3 | Block screens client code asks to open. |
