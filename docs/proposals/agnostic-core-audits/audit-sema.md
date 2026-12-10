# Audit: patina-sema (the checker), for the agnostic core / Manifold layer split

Read-only audit, 2026-12-06. Repository `E:/manifold-worktrees/patina-combined`. The working
tree is at `bb24861f` (branch `r6/all`); `git log 207b5c6a..HEAD` is empty and
`git diff 207b5c6a HEAD -- crates/patina-sema` is empty, so every `path:line` below holds for
origin/main `207b5c6a` too. All paths are relative to the repository root. sema = `crates/patina-sema`.

Summary of findings:

- sema's `src/` is **52,430 lines** in 26 files, plus 1,909 test lines. `Cargo.toml` depends only
  on `patina-host` and `patina-syntax` (`crates/patina-sema/Cargo.toml:8-9`). No code imports
  patina-manifold. Only comments, and a few `manifold:` keys inside game modules, mention it
  (`blocks.rs:10,418`, `editor.rs:553`, `prelude.rs:336`).
- The game is in sema's **data model**, not in its dependencies.
  - `Holder` (`items.rs:830`) has Block, Brush, Gizmo and Item.
  - `ComponentSig` (`items.rs:925`) carries block, item, brain, gizmo and client fields.
  - `Ty` (`ty.rs:278`) has `Player`, `Amount`, `BlockState`, `FoundBlock`, `TimeOfDay` and `Moment`.
  - `Repr` (`ty.rs:13`) has `Stack`, `BlockPos`, `Hit` and `Placed`.
  - THIR (`thir.rs:101`) has `BlockProp`, `Mint`, `OwnTeam`, `Stmt::Server` and others.
  - The body checker's state (`check.rs:462-617`) has about 25 game flags: `predicted`,
    `in_server`, `broken`, `catch_up`, `cell`, `mask`, `ticks_ok`, `fill_at`, `brush_fix`, and more.
- **About 17,500 lines (~33%) should move out. About 35,000 stay**, and the staying code needs
  rewiring at about 100 `is_block()`/`is_item()`/`is_brush()`-style sites.
- Nine whole modules are game rules. Seven of them are already separate passes that `patina-db`
  calls from outside, one after another. That gives a ready-made hook point. Most of what stays
  is general language machinery.
- A small trait covers the rest: **one declarative `HostProfile` plus 8 code hooks**.

---

## 1. Module map

Classification key:
- **core**: core-general (types, generics, traits, control flow, waits and tasks, modules,
  events, data kinds, linear values, versioning).
- **host-desc**: already driven by host.json or the prelude.
- **game**: rules that name game concepts in code.

"Moves" is the estimated share that goes to the Manifold layer (detail in §4).

| Module | Lines | Class | What it is | Moves |
|---|---:|---|---|---:|
| `check.rs` | 18,626 | core + **game** mixed | The body checker: name resolution, inference, calls, match, loops, waits, text. About 3,330 lines are whole game functions and about 4,100 are mixed (list below). | ~4,800 |
| `items.rs` | 9,815 | core + **game** mixed | Item trees and signatures: `Holder`, `ComponentSig`, `HandlerSig`, `VarSig`/`Audience`, settings, mod-wide passes. | ~2,700 |
| `prelude.rs` | 3,526 | **host-desc** + core | Reads the host prelude `.pta`, declares mod and dependency types, aliases, imports, data kinds. Game: `Predicted`, `server_assets`, `screens`, `component_keys`, team, `ItemId`. | ~400 |
| `thir.rs` | 2,807 | core + game nodes | Typed bodies. Game nodes listed in §2.13. | ~350 |
| `unique.rs` | 2,230 | **core** (linear flow), game sources | A6 flow pass. Game: `Loot.roll` (`unique.rs:973`), stack burns (`:1467`), amount wording. | ~250 |
| `data.rs` | 2,188 | **core** (typed data files, Q2), some game | Game: `realm_listed`, `check_scripts` (brain `Script(...)` fields). | ~350 |
| `blocks.rs` | 1,670 | **game** | Block definitions B1/B2, definition-file cross-checks, 18 codes. | 1,670 |
| `brains.rs` | 1,654 | **game** | Creature brain files H1/H2, 9 codes. | 1,654 |
| `predict.rs` | 1,474 | **game** | Predicted handlers P2/P3, `server { }`, effect sites for `manifold.debug` (`predict.rs:40-64`), 16 codes. | 1,474 |
| `client.rs` | 851 | **game** (mostly data-able) | Client components P6, 5 codes. Hard-codes host targets (`client.rs:454-476`). | 851 |
| `interface.rs` | 829 | **core** (pub surface X4) + game marks | Game: `// viewers` (`interface.rs:46-58`), `pub block` keys (`:40,64`), predicted marks. | ~150 |
| `hooks.rs` | 802 | split | Computes-only purity H3 is core. Brain task rules H4 (`// task`, `Outcome`, `wait until` refused) are game. | ~450 |
| `ty.rs` | 774 | **core** + game variants | `Repr` and `Ty` game variants (above). `BLOCK_STATES` interner (`ty.rs:176`). | ~120 |
| `ranges.rs` | 710 | **game** | Interval analysis over block properties (B2). | 710 |
| `grade.rs` | 697 | **core** (semver grading X6) + game marks | `// predicted` marks (`grade.rs:339-355`), `pub block` and `amount` items (`:198,275`). | ~100 |
| `editor.rs` | 600 | **game** | Brush and gizmo rules E1-E7. Hard-coded target allowlists (`editor.rs:91-105`). | 600 |
| `screen_values.rs` | 553 | **game** | Taint from `on request` values (A7). | 553 |
| `permissions.rs` | 453 | **game** (node data is host-desc) | `needs "node"` comes from the prelude. Act-as-player reachability (B6) and parsing `mod.toml` (`permissions.rs:355`) are game. | 453 |
| `instances.rs` | 432 | **core** | Generic copies per struct (X3). | 0 |
| `effects.rs` | 416 | **core** (published effects) + small game | `Coins.mint`, `block` words. | ~60 |
| `access.rs` | 374 | **core** (read and write summary per body) | Used by the Manifold backend's frames. Names no game rule beyond "amounts are everything". | ~30 |
| `diag.rs` | 255 | **core** | One diagnostic type. "engine's" and `engine.` wording (`diag.rs:52-82`) should come from the host's namespace name. | 0 |
| `waiting.rs` | 243 | **core** | Callee half of a cross-mod call that waits (M3). | 0 |
| `data_traits.rs` | 217 | **core** | `pub` traits that data kinds hold. | 0 |
| `remote_starts.rs` | 194 | **core** | Starting or racing a dependency's function that waits. | 0 |
| `lib.rs` | 40 | core | Re-exports. | 0 |

### check.rs: game functions (whole functions move, line = start)

| Area | Functions |
|---|---|
| Host-target constants | `REQUEST_SEND`, `PLAY_CUE`, `TAGS_*`, `LOOT_ROLL`, `WORLD_FILL/REPLACE`, `EDIT_REVERT`, `ANALYTICS_*`, `SPAWN*`, `SCREEN_OPEN`, `SCREEN_SUBJECTS`; `is_world_edit` 998, `is_host_form` 1020 (lines 975-1036) |
| Prediction | `server_stmt` 2750 |
| Blocks | `block_property` 3598, `found_block_member` 10011, `block_as_member` 10091, `block_screen` 10742, `block_of` 10772, `block_timer` 15451, `near_within` 15505, `direction` 15159 |
| Teams and realm | `team_kind_named` 4165, `own_team_kind` 8125, `names_realm`/`realm_member`/`bare_realm`/`realm_call` 8136-8295, `team_change` 15268 |
| Items | `held_item_expr`/`held_member`/`held_plain_var` 8335-8399, `item_trait_call` 13926, `on_item_trait` 13978, `item_waits` 16521 |
| Spawning | `is_spawn` 8683, `prefab_carries` 8692, `world_component` 8718, `spawn_form` 8750, `spawn_start` 8789, `spawn_one` 8846, `opt_world_call` 8935 |
| Loot, analytics, requests, screens | `loot_roll` 10171, `analytics_emit` 10198, `request_send` 10340, `screen_open` 10487, `component_keyed` 10641, `screen_shows_viewers` 10665, `on_carries` 10707 |
| Creatures | `memory_member` 10866, `script_call` 11177 |
| Amounts | `amount_op` 12218, `mint_call` 14757, `amount_value` 16285 |
| Editor | `edit_in_cell` 15053, `cell_edit_set` 15065, `brush_world_change` 15109, `editor_call_refused` 15189, `drag_sets` 15330, `brush_edit_fix` 17897, `cell_edit` 18537 |
| Host preconditions and input | `host_precheck` 15210, `input_action` 15297, `random_from` 15391 |
| Timers | `timer_run` 16697, `tick_run` 16794 |
| World queries and waits | `world_count` 7941, `query`/`query_of` 7760/7834, `nearby` 9531, `fill_wait` 17272, `fill_not_waited` 7132 |
| Other | `player_only_errors` 17714, `source_filter` 17766, `rung13_member` 7394 |

Mixed functions keep their general part and gain hook calls:

- `check_body` 92: the body-kind flags at 175-229, and the calls to `ranges` and `unique` at 372-396.
- `name` 6518: the implicit names `block`, `team`, `item`, `holder` and `entity` at 6672-6787.
- `member_of` 9615, `call_target` 12550, `callee` 13346, `free_call` 13505 (`now`/`random_offset` → `world`).
- `may_wait` 16536: item, catch_up and timer refusals.
- `for_stmt` 2098, `place` 3441, `equatable` 16151, `list_set` 14408, `list_edit` 14487, `arithmetic` 16313.
- `host_form` 7053, `host_fn_end` 7195, `event_ref` 17109, `shown` 17587.

### items.rs: game parts

| Area | Location (lines) |
|---|---|
| Audiences | `Audience` 18-58 |
| Block timers | `BlockTimer`/`Interval` 578-660 |
| Prediction marks | `Predictable` 742-776 |
| Items | `MergeRule`/`ItemSig` 860-896, `item_var` 9710, `item_member`/`item_keepable`/`item_number` 9641-9709 |
| Blocks | `BlockSig` 914, `block_part`/`host_part` 8554-8569, `is_glue_block` 3975 |
| Kind dispatch | the `Runs` dispatch inside `file_items` (2491-3507): about half is game |
| Handler forms | `handler_sig` 8579 (727 lines): press, release, tick, start, every, request, catch_up, frame, stroke, draw, item events, block events; about 70% game |
| Requests | `request_*` 9306-9598, `predicted_on_wrong_event` 9599 |
| Mod-wide game passes | `realm_events` 4619, `placed_things` 2180, `waiting_timers` 2266, `held_calls` 1225 (spawn-held calls) |
| Mixed | `var_sig_in` 5284 (sync modifiers), `place_setting` 7253, `team_kind`/`no_team_kind` 7179-7215, `carried_fields`/`MOTION_BYTES` 4049-4143, `needs_and_events` 4233 |
| Constants | `tag_engine_key` 7589, `in_ticks` 7834 |

---

## 2. Hard-coded game rule families and what replaces each

Three mechanisms are possible:

- **(D) host-declared data**: an extension of the host prelude `.pta` and host.json, read into a
  `HostProfile`.
- **(H) a code hook**: a method of a `Dialect` trait that the Manifold layer implements.
- **(G) genuinely general**: stays in core and is renamed only through the profile's words.

The "why" column cites the rule's justification in `docs/decisions.md`.

### 2.1 Declaration kinds and their implicit names (component, client component, block, item, brush, gizmo)

- **Where:**
  - `Holder` (`items.rs:830-856`) and the `is_*` predicates (`items.rs:1013-1048`).
  - The `Runs` dispatch over `sf.components()`, `sf.blocks()`, `sf.item_kinds()`, `sf.brushes()`
    and `sf.gizmos()` (`items.rs:2491-2620`).
  - Implicit names in `name()` (`check.rs:6672-6787`): `block`, `team`, `item`, `holder` and
    `entity`, with P0465 and P0441.
  - Per-kind member refusals: P0455 a block `var`, P0457 a block `upgrade`, P0880/P0881 items,
    P0930/P0931/P0940 editor code.
- **Why:** decisions "Components" (`docs/decisions.md:112`), "Blocks" (`:1894`), "Items"
  (`:4406`), "Editor code" (`:3792`).
- **Mechanism:**
  - **(D)** A `KindSpec` per declaration keyword covers most of it:
    - `keyword` and `noun` (the word messages use);
    - `members_allowed` (var, setting, needs, upgrade, handler, fn, pub, client-modifier, offers traits);
    - `state` (per carrier, per stack, definition-backed, none);
    - `implicit` names, each a type and a THIR source, for example `entity: Carrier`,
      `holder: Carrier`, `block: ThisBlock`, `item: ItemStack`, with the "not available here"
      diagnostic for each;
    - `default_context` (2.2), `hears` (own events only, carrier events, host-kind events),
      `persistent`, `can_wait_in_handlers`.
  - **(H)** `Dialect::item` handles what one kind needs beyond that: a block's definition join,
    an item's merge rules, `gizmo for X`, a brush's `cell`/`mask` shape. These read files or
    have bespoke shapes.
  - **(G)** `Holder::Struct`, `Extend` and `Free`, and the general idea of a stateful unit
    attached to a carrier with vars, settings, needs, handlers and functions, stay core. The
    words "component", "needs" and "setting" come from the profile.

### 2.2 Execution contexts and sides (server, client, predicted, `server { }`, editor sandboxes, computes-only/read mode)

- **Where:**
  - `predict.rs` (whole); `client.rs` (whole).
  - The `editor.rs` allowlists (`editor.rs:91-105`, `:303-352`).
  - `server_stmt` (`check.rs:2750`); `Cx.predicted` and `in_server` (`check.rs:535-541`).
  - `prelude::Predicted` (`prelude.rs:40`) and the `HostMember` fields `predicted`, `reads`,
    `client` (`prelude.rs:94-107`).
  - `host_computes` (`client.rs:454`). `hooks.rs` read-mode rules.
- **Why:** "Input and prediction" (`decisions.md:2632`, P2 at `:2649`, P3 at `:2672`),
  "What client code reads" (`:1827`), "Editor code" (`:3792`), H3 (`:2488`).
- **Mechanism:**
  - **(D)** for the rule tables. A `ContextSpec` per context (server, client, predicted, editor.brush,
    editor.gizmo, read) has:
    - how a body enters it: kind default, kind modifier `client`, handler modifier `predicted`,
      or a context block whose keyword the grammar audit makes host-declared (`server`);
    - a table **effect atom → verdict**. Each verdict is allowed, refused (code, message
      template, optional fix), or allowed-only-on-own-carrier.
  - Effect atoms are a fixed core enum: VarRead/VarWrite with audience, SettingRead,
    Emit, Start, Wait, RemoteCall, AddUnit, TraitCall, Random, HostCall with the member's
    attribute set, LinearMove, Print.
  - Host members carry a free attribute bag instead of the three hard-coded fields:
    `predicted=route|read|server`, `sides=client|server|both`, `call_modes=read`,
    `contexts=[editor.gizmo,...]`, `pure`. That replaces `client.rs:454-476` and
    `editor.rs:91-105` with data. Most of this already arrives from host.json
    (`crates/patina-host/src/description.rs:48-52`). sema stores it in fixed fields set by
    `set_predicted`, `set_reads` and `set_client` (`prelude.rs:487-511`).
  - **(G)** Core provides one **effect-summary engine**: per function, the first site of each
    atom, closed over the mod's call graph. Today there are at least seven separate fixpoint loops:

    | Fixpoint loop | Location |
    |---|---|
    | predict | `predict.rs:784-990` |
    | client | `client.rs:782-830` |
    | hooks | `hooks.rs:339-366` |
    | access | `access.rs:347` |
    | screen_values | `screen_values.rs:147-160` |
    | `held_calls` | `items.rs:1484-1501` |
    | `mark_waits` | `items.rs:2200-2240` |

    "Computes only" (H3) is general purity and stays core.
  - **(H), too semantic for data:**
    - predict's divergence **effect sites** (`predict.rs:40-64`: synced write, cooldown, tag,
      motion start and stop, cues), which feed `manifold.debug`;
    - the "asks the press's reaction on its own body" parameter flow (`on_params`, `predict.rs:96`);
    - `aim` provenance (P0842, P0847);
    - the rule that a synced var changed inside `server { }` disagrees (P0834);
    - loop-exit across `server { }` (`check.rs:2765-2770`).

    These go to `Dialect::mod_bodies`.

### 2.3 Replicated state (sync audiences)

- **Where:**
  - `Audience` (`items.rs:18-58`): `Team(u64)` is the FNV-1a of a `base:party` key.
  - `var_sig_in` (`items.rs:5284`); `synced_value_ok` (`items.rs:5739`).
  - `prelude::crosses`, `travels` and `carries` (`prelude.rs:926-1100`): the `ItemId`
    special case is at `:963`.
  - Client reads of a need's var (P0856, P0857). `// viewers` marks (`interface.rs:46-58`).
- **Why:** C4 (`decisions.md:604`), M6 (`:534`).
- **Mechanism:**
  - **(D)** A `ModifierSpec` per var modifier (`sync`, `sync(owner)`, `sync(viewers)`, `sync(<kind>)`) has:
    - its argument kind (none, or a unit kind's key);
    - an audience id, by part suffix or by hash of the key (data: `id = fnv1a(key)`);
    - the contexts that may read it;
    - a type predicate drawn from per-repr wire flags. Types get `travels`/`crosses` flags
      instead of the `Repr` matches.
  - **(H)** `surface_marks` for `// viewers`; P0891 (a screen showing viewers state) lives in the plugin.

### 2.4 Linear values: unique, amounts, stacks, loot rolls

- **Where:**
  - `Ty::is_unique` (`ty.rs:510-520`): `Amount`, `Repr::Stack` and `unique struct`.
  - `unique.rs` (whole flow pass).
  - `Ty::Amount` (`ty.rs:346`) and the `amount` declarations (`items.rs:2479`).
  - `amount_op` (`check.rs:12218`), `mint_call` (`:14757`), `AmountOp` (`thir.rs:1497`).
  - `rolls_loot` (`unique.rs:973`).
- **Why:** "Things that can't be copied" (`decisions.md:1406`, A6 at `:1410`), O7 (`:1436`).
- **Mechanism:**
  - **(G)** The flow pass and `unique struct` stay core. Linear and affine values are a
    language feature a Bevy host also wants.
  - **(D)** Where uniqueness comes from:
    - a host type attribute `unique` replaces `Repr::Stack`;
    - a host-declared **conserved kind** (`host kind amount ... conserved`) declares
      `pub amount Coins` items whose values are linear;
    - its operations (mint, split, merge, burn, value) become host members of that kind, not
      `ExprKind::Mint` or `AmountOp`;
    - `Loot.roll` becomes a member attribute `gives: fresh-unique`.
  - **(H)** Plugin-only checks: P0467 (a mint's reason is not fixed text), P0330, P0701, P0707,
    and the amount grant check that db runs today.

### 2.5 Quantities, time and ticks

- **Where:** `Ty::{Angle, Time, Distance, Speed, Acceleration, Spin, Rate, Squared, Moment, TimeOfDay}`
  (`ty.rs:286-311`); `quantity` (`items.rs:7734`); `in_ticks` (`items.rs:7834`); `ticks_ok`
  (`check.rs:603`); `time_of_day_named` (`check.rs:1055`).
- **Why:** P4, P7, T5, A8 (`decisions.md:1201`, "Time and waiting").
- **Mechanism:**
  - **(D)** A dimension table: dimension, suffixes, canonical unit, derived rates, words for
    messages. Core keeps dimensional checking generic, with `Ty::Quantity(dim)` in place of
    the fixed variants.
  - **(D)** `Moment` and `TimeOfDay` become host types, plus a host literal form for `20:00`.
  - **(H)** Ticks (`20t`, P0902) are "timed by the engine" and plugin-only.

### 2.6 Handler forms and timers

- **Where:**
  - `handler_sig` (`items.rs:8579-9305`): `on tick`, `on start`, `on every`, `on press(@a)`,
    `on release`, `on request`, `on catch_up`, `on frame`, `on stroke`, `on draw`,
    `settings_changed`, `broken`, item events.
  - `BlockTimer` and `Interval` (`items.rs:578-660`).
  - `timer_run`, `tick_run`, `start_run` and `timer_start` (`check.rs:16697-16904`).
  - `waiting_timers` (`items.rs:2266`); `catch_up` and `broken` flags (`check.rs:181-182`).
- **Why:** "Timers" (`decisions.md:1758`, T5 at `:1761`), B4 (`:1945`), B5.
- **Mechanism:**
  - **(D)** A `HandlerFormSpec` per special event name has:
    - its parameter shape (an interval expression, an action key, request values);
    - which kinds may hear it and which context the body runs in;
    - `can_wait` (P0885, P0806);
    - the codes for misuse.
  - **(H)** `Dialect::finish_body` desugars the body: timer → task restart, `source` filter,
    `with`-trait wrapper. The `BlockTimer` interval arithmetic also goes there. Both are code.

### 2.7 Blocks (B1-B7)

- **Where:**
  - `blocks.rs`, `ranges.rs`; `Holder::Block`.
  - `Ty::BlockState` and `Ty::FoundBlock` (`ty.rs:352-357`).
  - THIR `BlockProp`, `BlockOf`, `ThingBlock`, `BlockAs`, `BlockCentre`, `BlockCell`
    (`thir.rs:299-445`), and `Place::BlockProp` (`thir.rs:1555`).
  - `block_property` (`check.rs:3598`), `block_of` (`:10772`), `found_block_member` (`:10011`).
  - The `ThisBlock` and `BlockPos` lookups (`check.rs:3522, 6590, 13744`).
  - The `ranges::check` call (`check.rs:376`).
- **Why:** "Blocks" (`decisions.md:1894`), B2 (`:1908`).
- **Mechanism:** **(H)**, entirely in the Manifold layer. The rules join definition files
  (properties, states, loot, traits) and are too semantic for data. They hook in at four
  points:
  - `item` (join the definition);
  - `resolve` (`block`, `block.prop`, found-block members);
  - `finish_body` (ranges);
  - `mod_signatures`.

  A possible later generalisation: a "definition-backed state" kind, where the host supplies
  fields of `self` from asset data. It is not needed for the split.

### 2.8 Items (O6)

- **Where:** `Holder::Item`, `ItemSig`, `MergeRule` (`items.rs:860-896`); `item_var` (`items.rs:9710`);
  `held_*` (`check.rs:8335-8399`); `item_waits` (`check.rs:16521`); P0872-P0884.
- **Why:** "Items" (`decisions.md:4406`, `:4412`).
- **Mechanism:**
  - **(D)** A KindSpec (`item`: per-stack state, implicit `item` and `holder`, hears its own events).
  - **(H)** Merge rules and the per-stack var restrictions, through `item`, `resolve` and `effect`.

### 2.9 Editor code (E1-E7)

- **Where:** `editor.rs` (whole); `Cx.cell`, `mask`, `cell_at`, `quiet`, `drag_refused`,
  `brush_fix` (`check.rs:582-613`); `brush_world_change` (`:15109`); `drag_sets` (`:15330`).
- **Why:** "Editor code" (`decisions.md:3792`, E1 at `:3797`).
- **Mechanism:**
  - **(D)** KindSpecs for `brush` and `gizmo`, editor contexts, and member `contexts=` attributes.
    These replace `GIZMO_TARGETS` and `BRUSH_TARGETS`.
  - **(H)** The rest goes to `effect` and `mod_bodies`:
    - the `cell`/`mask` signatures (P0944);
    - "handle tied where drawn" (P0968);
    - "reads only `at`/`now`" (P0954);
    - the stroke-edit quick fix.

### 2.10 Creatures and brains (H1-H7)

- **Where:** `brains.rs` (whole); the task half of `hooks.rs`; `memory_member` (`check.rs:10866`);
  `script_call` (`:11177`); `ComponentSig.brains`, `hooks`, `brain_events` (`items.rs:950-962`);
  `data::check_scripts`.
- **Why:** "Creatures" (`decisions.md:2454`), H3 (`:2488`).
- **Mechanism:**
  - **(H)** Everything goes to `mod_signatures` and `mod_bodies`. It reads brain files.
  - Slot shapes are already host-described (`crates/patina-host/src/description.rs:113-121`, `BrainHooks`).
  - The plugin uses the core purity summary (2.2) for H3.

### 2.11 Screens, requests and player input (A7, C5, P1)

- **Where:** `request_send` (`check.rs:10340`), `screen_open` (`:10487`), `screen_values.rs`;
  `request_sig` (`items.rs:9445`); `input_action` (`check.rs:15297`); the implicit
  `me`/`camera`/`pointer` (P0859); `HostPrelude.screens` (`prelude.rs:253`).
- **Why:** "Networking and UI" (`decisions.md:598`), A7 (`:677`), "What a request carries" (`:1812`).
- **Mechanism:**
  - **(H)** `resolve` for the host forms `requests.send` and `open_screen`, and `mod_bodies` for the taint pass.
  - **(D)** `on request` is a HandlerFormSpec. `me`/`camera`/`pointer` are host globals with a context restriction.

### 2.12 World, realm, teams, spawn, placed things, analytics, permissions

- **Where:**
  - realm (`check.rs:8125-8295`); `realm_events` (`items.rs:4619`); teams P0871 and `OwnTeam`.
  - spawn (`check.rs:8683-9017`); `placed_things` (`items.rs:2180`); analytics (`check.rs:10198`).
  - `is_host_form` (`check.rs:1020-1031`).
  - `permissions.rs`, with B6's act-as-player and the `mod.toml` parse.
- **Why:** "Entities, players and teams" (`decisions.md:486`), M6 (`:534`).
- **Mechanism:**
  - **(H)** Core keeps a **host-form registry**: a map from target string or prefix
    (`guest:spawn`, `guest:loot.roll`, `guest:screen.open*`, ...) to the plugin. `is_host_form`
    is already this seam, hard-coded.
  - **(D)** The permission node data stays as is (`HostMember.needs`, `prelude.rs:107-118`).
  - **(H)** Act-as-player reachability and reading `mod.toml` go to `mod_bodies`.
- **Carrier and players:**
  - `Ty::Entity` becomes the profile's **carrier** type (spelled "Entity" by Manifold, and
    naturally by Bevy).
  - `Ty::Player` becomes a host-declared refinement of the carrier.
  - `Pat::Player` (`thir.rs:1523`) becomes a general refinement pattern.
  - `Holder` = Entity (`ty.rs:393`) becomes a host type alias.

### 2.13 THIR game nodes (sema's output, so the IR audit must agree)

| Game node | Location | Replacement |
|---|---|---|
| `OwnTeam` | `thir.rs:123` | host call |
| `HeldItem` | `:263` | host call |
| `BlockProp`, `BlockOf` | `:299-308` | host call |
| `Mint`, `AmountVar`, `AmountHeld` | `:314-333` | host call |
| `ThingBlock`, `BlockAs`, `BlockCentre`, `BlockCell` | `:434-448` | host call |
| `WaitKind::Fill` | `:1453` | **waitable host call** (member attribute) |
| `AmountOp` | `:1497` | host members (2.4) |
| `Pat::Player` | `:1523` | refinement pattern (2.12) |
| `Place::BlockProp` | `:1555` | host place: a `host set` member, as `MemberKind::Set` already exists at `prelude.rs:58` |
| `Stmt::Server` | `:1680` | `Stmt::Context { ctx, body }` |

Most of these become `ExprKind::HostCall` on a `guest:` target, which the backend already
lowers. Where a node must stay structural, use one generic `ExprKind::Ext { op: u16, args }`,
lowered by the IR's own host hook.

### 2.14 Determinism bans

sema has **none** to move:

- It gives maths functions the deterministic names `MATHS_NAMES` (`check.rs:17930`). The IR
  lowers them to `manifold-det` versions (`thir.rs:1382`).
- `random` is a builtin drawn from the world's seed (`check.rs:13523`).
- `now()` and `random_offset` resolve to `world.*` (`check.rs:13526-13550`). That becomes a
  **(D)** "ambient free function → global member" alias table.
- `random` becomes an effect atom (computes-only refuses it, H3).

Determinism lives in the IR and backend.

### 2.15 Genuinely general (G): stays in core unchanged apart from words

- Types and inference.
- Structs, enums with payloads, traits, `extend`, generics by copy (`instances.rs`, X3).
- Optionals, `fail`/`try`/`??` (A1/A2); `match` and exhaustiveness; loops and `break`/`continue` (M8).
- Lists, maps and ranges (T3/T4/A5), closures, text vs string (C11, already host-flagged by `text_per_reader`).
- Events and `emit`; `wait`, `start`, tasks, `wait first`, `defer` (M2/M3/H5).
- Modules, imports, aliases, deps and clashes (X1). The `pub` surface and grading (X4/X6),
  with game marks through a hook.
- Data kinds (Q2/K5); `upgrade`/`was` (O5); settings with ranges (E6).
- Linear flow (A6); purity (H3); read and write access summaries; cross-mod waits (M3).

---

## 3. Proposed trait and hook points

### 3.1 Shape

One declarative profile plus eight methods, grouped by compiler phase. The trait is called at
leaves, never inside the recursive descent's hot path. That keeps the stack-depth budget
(call K: 256 levels on 1 MiB, `check.rs:7-15`, `tests/review_depth.rs`).

```rust
pub struct HostProfile {             // built from host.json + prelude `.pta` extensions
    pub words: Words,                // "component", "entity", "engine" (namespace), "setting", ... for message templates
    pub kinds: Vec<KindSpec>,        // 2.1
    pub contexts: Vec<ContextSpec>,  // 2.2: effect atom -> Verdict{allow | refuse(code, template, fix) | own_carrier_only}
    pub modifiers: Vec<ModifierSpec>,// 2.3
    pub handler_forms: Vec<HandlerFormSpec>, // 2.6
    pub dimensions: Vec<Dimension>,  // 2.5
    pub ambient_fns: Vec<(String, String)>,  // now -> world.now
    pub host_forms: Vec<TargetPattern>,      // 2.12: targets the Dialect resolves itself
    pub codes: &'static [CodeInfo],  // every code the Dialect raises: code, severity, one-line summary
}

pub trait Dialect: Sync {
    fn profile(&self) -> &HostProfile;

    // Signatures (items.rs). Called from file_items at each declaration (today items.rs:2491-2620,
    // handler_sig 8579, var_sig_in 5284, request_sig 9445). Receives the kind, the item's AST
    // node, the UnitSig built so far (mutable: fill kind data in an `ext: KindData` slot) and a sink.
    fn item(&self, cx: &ItemApi, kind: KindId, node: &SyntaxNode, sig: &mut UnitSig, out: &mut Diags);

    // Mod-wide signatures. Called once all files' items exist, where db calls realm_events,
    // check_mod, editor::check_brushes, brains::check_mod, waiting_timers, placed_things
    // today (crates/patina-db/src/lib.rs:1545-1624). Receives every UnitSig (mutable), the
    // prelude, the assets (block and brain defs) and a sink.
    fn mod_signatures(&self, m: &mut ModSigs<'_>, assets: &Assets, out: &mut Diags);

    // Body entry. Called at check_body's start (check.rs:175-229). Receives the unit, the body
    // head (handler form, fn name, kind). Returns the initial context stack and the plugin's
    // opaque per-body state (replacing Cx's ~25 game flags, check.rs:462-617).
    fn enter_body(&self, head: &BodyHead<'_>) -> BodyStart;

    // Resolution fallback and host forms. Called where core resolution ends:
    //   name()    check.rs:6672-6787 (before "unknown name"),
    //   member_of check.rs:9615, free_call 13505, callee 13346, place 3441, query 7760,
    //   and for any HostMember whose target matches profile.host_forms (is_host_form, check.rs:1020).
    // Receives a narrow BodyApi (report, lookup, declare local, check_expr(ast, expected),
    // type names, the unit, the context stack, plugin state) and the query.
    fn resolve(&self, cx: &mut BodyApi<'_>, q: Query<'_>) -> Option<Expr>;
    //   Query = Name(&Token) | Member{receiver:&Expr, name:&Token, called} | FreeCall{name, args}
    //         | HostForm{member:&HostMember, args:&[ast::Arg]} | Place(ast::Expr)

    // Inline effects. Called where the checker meets an effect it must judge at the site
    // because the THIR loses it: assign_stmt 1443, emit_stmt 1715, start 4933, wait 16915 /
    // may_wait 16536, host_fn_end 7195, remote_call 12105, add_component 7617, the context
    // block (server_stmt 2750). Receives the atom, its range and the context stack. Core
    // applies profile.contexts first; the hook handles what the table can't.
    fn effect(&self, cx: &mut BodyApi<'_>, atom: &EffectAtom, at: TextRange);

    // Body exit. Called at check.rs:283-396: desugar handler forms (timer_run, tick_run,
    // source_filter), per-body flow passes (ranges), player_only_errors. Receives the typed
    // body (mutable) and the unit.
    fn finish_body(&self, cx: &mut BodyApi<'_>, body: &mut TypedBody);

    // Whole-mod body passes. Called where db runs predict / client / editor / screen_values /
    // hooks / data::check_scripts / permissions today (crates/patina-db/src/lib.rs:2245-2490).
    // Receives every typed body with its unit and file, the source texts, the core's
    // EffectSummaries (2.2) and AccessSummaries, and the manifest. Returns diagnostics plus
    // opaque outputs the host backend reads (predicted effect sites, predictable fns, effects lines).
    fn mod_bodies(&self, m: &ModBodies<'_>, sums: &Summaries, out: &mut ModOutputs);

    // Published surface. Called by Interface::of and grade (interface.rs, grade.rs:339-355).
    // Receives a pub fn or item and its summaries; returns comment marks ("// predicted",
    // "// viewers A.b", "// key belts:conveyor"), each with whether losing it is breaking.
    fn surface_marks(&self, item: SurfaceItem<'_>, sums: &Summaries) -> Vec<Mark>;
}
```

`HostProfile` is plain data. A small headless host or a Bevy host can supply it from
host.json alone, through a `DataOnlyDialect` whose hooks return `None` or nothing. That is the
acceptance test in owner decision 2.

### 3.2 What core must expose for the hooks

- `UnitSig` (today `ComponentSig`) with an `ext` slot for kind data. Block, item, brain and gizmo
  fields move behind it (`items.rs:955-985`).
- A stable THIR walk (`thir::walk`, `Node`, which db already uses).
- `BodyApi`, a narrow facade over `Cx`. Plugins never see `Cx`.
- `EffectSummaries`: per-function first sites of each atom, closed over calls, with an API for
  custom lattices (`summarize<S: Lattice>`). This retires the seven fixpoint loops (§2.2).
- `FileItems::shape()` (`items.rs:1094`) must hash the plugin's kind data, so incremental
  rebuilds stay correct.

### 3.3 Too semantic for data, honestly

These need code (H). Everything else can be a table.

| Rule | Why it needs code |
|---|---|
| Block definition joins and property range analysis | `blocks.rs`, `ranges.rs` read external files and do interval analysis |
| Brain file cross-checks | `brains.rs` reads external files |
| Predicted divergence effect sites, aim provenance, the reaction-on-own-body parameter flow | `predict.rs` |
| Request taint | `screen_values.rs` |
| Timer desugaring and block-timer interval maths | changes bodies and does arithmetic on settings |
| Item merge rules | per-kind semantics |
| Gizmo handle tie and brush cell/mask shapes | editor-specific shapes |
| Act-as-player reachability and parsing `mod.toml` | reachability analysis and packaging |
| Team-kind audience ids | expressible as data, but only with an id-hash rule |
| The host forms | spawn `with:`, analytics field limits, screen subjects (`check.rs:1007-1033`), loot roll |

---

## 4. Diagnostics: keeping exact text

Facts:

- sema raises **372 distinct codes** from about 757 construction sites. The largest are
  `check.rs` (353 sites, 186 codes), `items.rs` (223, 113) and `prelude.rs` (38, 22).
- Codes are `&'static str` (`diag.rs:35`), so any crate can raise any code.
- The generated index (`docs/reference/errors/README.md`) lists the raising file per code. It
  is built by `crates/patina-db/tests/reference.rs` from the sources.
- Messages are matched word for word in `crates/patina-db/tests` (about 1,059 code references)
  and in `e2e/manifold/tests` (185 files).

About 207 of the construction sites in check, items, prelude and unique name host words
(component, entity, player, setting, engine, server, world).

Mechanism, in three tiers:

1. **Game rules moved to the plugin keep their construction code verbatim.** The plugin builds
   `Diagnostic::error("P0835", range, format!(...))` exactly as today, with the same code
   literal and the same `format!`. That is the simplest way to guarantee byte-identical text.
   The plugin declares its codes in `HostProfile.codes`. In debug builds, core asserts at
   registration that no code is owned twice.
2. **Core rules whose text names a host word** get one message template per rule with
   `{noun}` slots filled from `profile.words`. Examples: P0210 "no component by that name",
   P0441, P0465, P0212, and the "the engine's `Aim`" rewriting in `diag.rs:52-82`, where
   `engine` becomes `words.host_namespace`. The Manifold profile's words reproduce today's
   strings exactly.

   Gate: before anything moves out of the tree, run the existing message-matching suites in
   place with the profile wired in. Zero diffs is the acceptance criterion. Wording that
   doesn't fit a template, such as plural or article agreement ("a block type" at
   `items.rs:4404`), uses a per-noun phrase table, not string surgery.
3. **Codes raised from both sides.** Some codes are raised both by game code and by core:
   P0201, P0501, P0502, P0503 and P0506 appear in `handler_sig` and in core. They stay
   core-owned. Core exports constructors (`patina_sema::diag::common::no_event(..)` and similar)
   that the plugin calls, so the text has one source.

The error index splits in two:

- The core repository's generator indexes core codes.
- The Manifold repository generates its own pages from `HostProfile.codes` and its sources.
- Numbers never change. The P08xx and P09xx hundreds become mostly Manifold-owned.
- New host codes may later take a host prefix. Existing ones keep `P0xxx` for compatibility.
- The LSP and studio read code metadata from both registries.

---

## 5. Rough sizing

| | Lines |
|---|---:|
| sema `src/` today | 52,430 |
| Whole modules out: blocks, brains, predict, client, editor, ranges, screen_values, permissions | 7,965 |
| hooks.rs, brain half | ~450 |
| check.rs, game functions (3,333) + ~35% of mixed functions (4,101) | ~4,800 |
| items.rs, game parts (§1) | ~2,700 |
| prelude 400, thir 350, data 350, unique 250, interface 150, ty 120, grade 100, effects 60, access 30 | ~1,800 |
| **Moves to the Manifold layer** | **~17,700 (~34%)** |
| **Stays in core** | **~34,700 (~66%)** |
| New core machinery: `HostProfile` loader, `Dialect` trait, `BodyApi`, generic `EffectSummaries` (replacing about 7 loops), message templates, code registry, `Ty`/THIR generalisation | +2,500 to 3,500 |
| New Manifold-side glue: the Manifold profile data, the Dialect impl wiring moved passes to `BodyApi` | +1,500 to 2,000 |
| Rewiring inside staying code: `is_block`, `is_item`, `is_brush`, `is_gizmo`, `is_editor` and similar (~93 sites across items, check, editor, client, permissions, interface, predict); `Ty::Player`, `Ty::Amount` and the `Repr` game variants | edits, not moves |
| sema tests: `tests/check.rs` (a 2-line test prelude) and `tests/review_depth.rs` stay | 1,909 |

The game-feature cases in `review_items.rs` and `tests/src/*` follow their rules to the
Manifold repository.

### Suggested order

Each step keeps every e2e message test green in-tree before any repository move.

1. Profile, words and code registry. Same text, no behaviour change.
2. Move the whole-module passes behind `mod_bodies`. Lowest risk, since db already calls them
   one after another.
3. Host-form registry plus `resolve`.
4. Kinds and implicit names (`item`, `enter_body`).
5. Generalise `Ty` and THIR, together with the patina-ir audit.
6. Move the Manifold implementation to its repository.

### Risks to flag

- The recursion stack budget, when hooks are called inside `expr`/`name`. Keep calls at leaves
  and `#[inline(never)]`.
- Incremental shape hashing of plugin data.
- The THIR and `Ty` changes ripple into patina-ir and the backend: game nodes and `Ty` variants.
