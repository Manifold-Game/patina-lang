# Audit: everything after the checker, and the tools (Patina agnostic split)

Read-only audit, 2026-12-06. Repository: `E:/manifold-worktrees/patina-combined`. The worktree's HEAD is
`bb24861f`, one commit behind `origin/main` = `207b5c6a` (`git log HEAD..207b5c6a` = 1 commit).
Paths are relative to the repository root unless a path names another checkout.
Engine checkout read: `E:/manifold-worktrees/hit-region`. Base library checkout read: `E:/manifold-worktrees/base-combined-r2`.

## Headline findings

1. `patina-manifold` is almost all Manifold binding. About **5k of its 62.5k lines** (around 8%,
   estimated per module below) are generic machinery that belongs in core:
   - postcard value codecs;
   - the cross-call value wire;
   - starting values;
   - the link "finish" tail;
   - the host-instruction rewrite walk;
   - atomic writes and custom-section helpers.

   Generic codegen and component glue already live in core, in `patina-wasm` (assemble,
   canonical ABI, componentize, debug section, ship).
2. **There is no generic host-call lowering.** Every one of the roughly 100 host bindings has a
   bespoke `Lowering` variant (`crates/patina-manifold/src/bindings.rs:279-586`). The prelude says
   so itself (`crates/patina-manifold/prelude/manifold.pta:8-10`: argument lowering "stays in the
   Manifold backend until the language has the records, variants and lists a foreign-function form
   needs"). A toy host therefore needs one **generic direct canonical-ABI lowering** in core. This is
   the largest new piece of core work on the backend side.
3. **`patina-ir` is game-shaped in several places**, all with path:line below:
   - host targets matched by string;
   - `Ty::Player` and the `Repr` flat layouts;
   - `Inst::Amount` and `Inst::World`;
   - `server {}` lowering;
   - areas, fills, upgrades and held items;
   - entry names for brushes, players, owner and remote parts.

   `patina-wasm` hard-codes the `manifold.debug` section name and its predicted-effect record.
   `patina-interp` has a hidden `include_str!` of the Manifold prelude (`crates/patina-interp/src/front.rs:20`).
4. **db, lsp, the CLI, corpus, fuzz and web** hold the concrete `patina_manifold::Backend`.
   - The driver already has the right seams: a `Host` trait (`crates/patina/src/driver.rs:326-331`)
     and a `Packer` trait (`crates/patina/src/publish.rs:18`). They return the concrete type.
   - **Recommendation:** a `HostBackend` trait in core, and a `patina-cli` library with
     `main_with(&[&dyn HostFactory])`. The core repo's `patina` binary registers only the toy host.
     The Manifold repo builds its own binary, still named `patina`, that registers Manifold.
5. **The engine depends on nothing of Patina.** The arrow runs one way: Patina reads an engine
   checkout, and `patina publish` runs the engine's `cargo-mod`. Base packs commit their built
   components, and their CI runs only `cargo mod check`. So the move needs **no engine or base
   change**, except two stale doc and spec paths.
6. **Tests:** every conformance folder (114 of 114), every `examples/` script and every
   `tests/mods` mod (42) is written as a Manifold mod. Today the core repo has no host-neutral test
   host, no `host.json` and no `*.wit`. The pieces for a toy host already exist, in
   `patina-interp::Machine` and the fuzz crate's wasmi runner.

---

## 1. patina-manifold, module by module

Crate: `crates/patina-manifold` has 62,495 `.rs` lines (src 61.6k, tests 0.9k across 8 files) plus
`prelude/manifold.pta` (1,690 lines, 374 `host` items). Its dependencies are host, ir, sema, syntax,
wasm, wasmparser and wit-parser (`crates/patina-manifold/Cargo.toml`). The module list is at
`src/lib.rs:10-57`.

Legend:
- **C** = generic machinery that should move to core.
- **M** = Manifold binding: host profile, WIT world, `.mod`/contract packaging, manifest, engine lowering.
- **C/M** = split, with the core share estimated.

| Module | Lines | Class | What it is (evidence) | Seam / mechanism |
|---|---|---|---|---|
| `lib.rs` | 5,511 | M, with a C tail (~150) | The `Backend` struct (`:73-100`) and the 13 Patina guest WIT worlds, written as strings that `include manifold:worlds/imports` (`:103-160`, built in `new` `:795-918`). `LinkInput` (`:181-252`) carries game fields: `amounts`, `amount_owners`, `realm_listed`, `memory_types`, `player_frame_kept`, `niche_carries`, `uses`/`manifest` permissions. The text catalog `.ftl` is at `:611-670`. **Generic tail** (`:5272-5336`): inline (`patina_ir::opt::inline`), runtime libraries (`strings::used`, `maths::used`, `maps::used`, `lists::used`), `patina_wasm::assemble`, `componentize`. Helpers `say_at_traps` `:407`, `first_pos` `:479`, `remote_calls` `:523` look generic. | Move the tail to core as `patina_ir::link::finish(&mut Module, Finish { inline_set, keeps_memory })`, then `patina_wasm::assemble` and `componentize(world)`. Split `LinkInput` into a generic part (mod id, files, decls, bodies, persist fn, access, effects, prelude) and a backend-owned extension (`Box<dyn Any>` from `HostBackend::prepare`). World selection (`:5314-5335`) stays in M. |
| `glue.rs` | 5,666 | M, with a C walk (~100) | Engine exports, the `entity_events` system (`:25`, `:2806`), dispatch of entity, item, zone, vital, crafted and brain events (`:3464-4605`), and `lower_host` (`:861`). **Generic:** the iterative rewrite of host instructions over nested blocks (`rewrite` `:1356-1435`). Faults and prints (`:2532-2720`) call Manifold diagnostics imports. | Core gets `patina_ir::visit::rewrite_flat_insts(body, \|inst, out\| …)`. The backend supplies only `rewrite_flat`. |
| `bindings.rs` | 2,126 | M | The prelude include (`:20`). `Lowering` has about 100 bespoke variants and **no direct form** (`:279-586`). `resolve` (`:1234`ff) hard-codes engine names: `use` must be `Entity.interacted` on the `entity` channel (`:1237-1250`), `EntityEvent`/`HostEvent`/`InteractKind`/`LocalizedText` schemas (`:1256-1273`), and a server-sides check (`:1275-1283`). | M. Core needs a new `Lowering::Direct{iface, func}`-style lowering driven by host.json plus WIT (patina_wasm::abi already computes core signatures, `crates/patina-wasm/src/abi.rs:1-3,47`). The toy host and any Bevy host use only that. |
| `codec.rs` | 2,299 | C/M (~1,900 C) | Postcard codecs generated as PIR from host payload schemas (`:1-4`): varint read/write (`:26-176`), schema skippers (`:186-367`), rows, maps and cells encode/decode (`:829-2052`), and data decoders and trait offers (`:1464-1690`). **M:** `part_decoder`/`part_encoder` over Manifold `Part`s (`:394`, `:550`, using `crate::decls::Part` `:14`) and `asset_setting_fn` (`:776`). | Move to a core crate (`patina-codec`, or `patina_ir::codec`) keyed on `patina_host::schema` (already core). Part codecs stay in M and call the core cell codecs. Only fully generic once `Repr` layouts come from the host (§2). |
| `wire.rs` | 1,031 | C | Postcard of language values across a call (`:1-10`). Uses only ir, sema `Ty`/`Repr` and codec varints (`:27-33`). | Core, beside the codec. It depends on `Repr` flat layouts, so it follows the §2 change. |
| `start.rs` | 380 | C | One definition of a member's starting value as cells and bytes (`:1-14`). Pure ir, sema and host::value (`:15-19`). | Core. |
| `frames.rs` | 1,270 | C/M (~300 C) | The frame table and what it is a copy of (`:1-40`). The core protocol (`SAVE/RESTORE/FLUSH/RELOAD_FRAMES`, `crates/patina-ir/src/lib.rs:472-481`) is implemented here over engine **parts**: `bulk_part_name`, `Part`, `type_id` (`:48`, `:79`). `Touch`/`Layout` (`:138-280`) are generic access bookkeeping. | Core keeps the frame protocol and `Touch`/`Layout`. Loading and flushing frames from host storage becomes a backend hook (`HostBackend::frame_io`). |
| `tasks.rs` | 2,766 | C/M (~800 C) | Implements `patina_ir::lower::task_rt` (`crates/patina-ir/src/lower.rs:8918`ff). The heap state block (`:6-25`: frame stacks, cancelling, wake, tick) is the generic state machine. The record store is the engine's `manifold:core/tasks`, and the module also carries `world.tell`, team and player tell (`:39-77`) and `PLAYER_FRAME` (`:98-124`). | Core gets a reference task runtime in PIR (frame push/next, cancel, wake) over a small `TaskStore` host import set. M keeps the engine store, tell, and the player frame. `patina-interp/src/world.rs` already mirrors it (`:1-9`). |
| `calling.rs` | 1,718 | C/M (~300 C) | Trait dispatch entries (`patina_ir::trait_entry`, `query_*`) (`:1-20`). In-module trait dispatch is generic. Queries go through `entity.query-in`/`entity.all`, and position, owner and place are Manifold (`:114-443`). | Core: dispatch of a trait value to the mod's own impls. M: queries over the engine. |
| `package.rs` | 890 | C/M (~60 C) | **C:** `with_custom_section`/`custom_section` (`:213-243`), `temp_path`/`write_atomic` (`:244-268`). **M:** `contract_toml` (`:159`), the persist `ShapeLedger` (`:355-680`), `held_without_asking`, `uses_of_mod_toml`, `declared_of_mod_toml` (`:739-890`, all `mod.toml`). | Utilities go to `patina-wasm` or the core driver. The ledger and manifest stay M. The ledger concept, versioned state for reload with state kept, could later become a core `PersistPolicy` trait, but its row format is the engine's. |
| `decls.rs` | 2,476 | M | Components as parts `<mod>:<c>--<audience>` and the declaration blob (`:1-10`). | M (host profile: declaration kinds and parts). |
| `client.rs` | 4,742 | M | The `ClientFrame` system, drawing and sockets (P6). | M. |
| `blocks.rs` | 3,899 | M | Block runs, `block-values`, `world-edit`. | M. |
| `world.rs` | 2,517 | M | Spawn, place and path follower (`manifold:entity/brain`). | M. |
| `brushes.rs` + `brushes/area.rs` | 2,463 + 912 | M | Enki `enki:brush` extension point, postcard wire. | M. |
| `glue_ext.rs` | 1,931 | M | Amounts, `messages.raise`, entity ops, refusals. | M. |
| `item_kinds.rs` | 1,822 | M | Item kinds; writes `data/item_components/*.ron`. | M. |
| `requests.rs` | 1,249 | M | Screen and client requests. | M. |
| `xcalls.rs` / `offers.rs` / `carry.rs` | 1,233 / 600 / 290 | M | Cross-mod calls through the host's offer table and `calls.carry-player`. The id hashing in `offers.rs` is generic, but the call path is the engine's. | M. `wire.rs` (C) is what they share. |
| `creature.rs` / `hooks.rs` / `brain_defs.rs` | 1,201 / 1,014 / 613 | M | Brains, memories, hooks, brain RON. | M. |
| `predicted.rs` / `motion.rs` / `upgrade.rs` | 1,113 / 378 / 910 | M | Predicted handlers via `plugin-calls` (`ReactionCallWire`), motions, and the upgrade wire. | M. The *concept* of host-declared sides is §2's hook. |
| `gizmos.rs` | 1,079 | M | Editor gizmo kernel. | M. |
| `screens.rs` | 944 | M | Screen and HUD binding checks. Also used by the LSP. | M. Exposed to the LSP through a host trait (§3). |
| `timers.rs` / `event_waits.rs` / `fill.rs` | 538 / 457 / 564 | M | Entity timers, `tasks.pause-on`, `world-edit.fill`. | M. |
| `assets.rs` / `block_defs.rs` / `data_kinds.rs` / `data_time.rs` / `ron.rs` | 512 / 423 / 502 / 192 / 370 | M | Asset catalog from Manifold data, block RON, data-kind schema, RON tokens (`ron.rs:1-7`). | M. They feed the CLI (§3), so the CLI's asset gathering moves with them. |
| `items.rs`, `block_cells.rs`, `block_inventory.rs`, `body.rs`, `perms.rs`, `protect.rs`, `analytics.rs`, `day.rs`, `worlds.rs`, `zones.rs`, `shapes.rs` | 364, 159, 329, 437, 215, 361, 126, 112, 472, 79, 124 | M | Each wraps one engine interface (see each module's `//!` header). | M. |

**Seams named.** They are the points where the backend must plug into core, in pipeline order:

1. **Prelude / host surface:** `Backend::prelude()` (`src/lib.rs:921`) and `bindings::prelude`
   (`src/bindings.rs:23`).
2. **Names hooks:** core lowering's `patina_ir::lower::Names` already has backend-filled fields
   (`watch_parts`, `text`, `kept_assets`: `crates/patina-ir/src/lower.rs:158-171`; filled by db at
   `crates/patina-db/src/lib.rs:2607,2677-2683`).
3. **Entry-name protocol:** `patina.*` functions the backend must define
   (`crates/patina-ir/src/lib.rs:472-670`; `lower.rs:591-593,729-777,8918`ff).
4. **Host-instruction rewrite:** `Inst::HostCall/Fault/Amount/World/Emit/RunBegin/RunEnd`
   (`crates/patina-ir/src/lib.rs:218-290`) are rewritten by `glue::lower_host`
   (`src/glue.rs:861`).
5. **Link:** `Backend::link(&LinkInput) -> Linked` (`src/lib.rs:925`).
6. **Packaging:** `Linked` (`src/lib.rs:255-277`) and `package::contract_toml`, plus the `.ftl`
   catalog and data files.
7. **Persist / reload:** `package::ShapeLedger`, used by db (`crates/patina-db/src/lib.rs:1637-1760`;
   `crates/patina-db/src/reload.rs:45-46,65,303`).

## 2. patina-ir, patina-wasm, patina-interp: game concepts and generic hooks

### patina-ir (33.1k lines with tests; src 22k. `lower.rs` alone is 12,984)

Game concepts found:

| Concept | Where | Replacement hook |
|---|---|---|
| Host targets matched by **string**: `"guest:pos.x"`, `"guest:vec.north"`, `"guest:shape.contains"`, `"guest:block"`, … | `Pure::of_target` `lower.rs:222-252` | The backend fills `Names::pure` (the field exists, `lower.rs:98`), or the prelude marks members `inline` with a core-known pure kind. Core keeps the `Pure` evaluators only for core types (vectors, if `Vec3` becomes core; else move them too). |
| Draw points and socket (`"guest:draw.rope"`, `"guest:socket"`) | `lower.rs:349-364` | The backend fills `Names::draw_points`/`socket` (`lower.rs:137-138`). Delete them from `Names::of`. |
| `reports_refusal` (`"guest:client.input.enter"`, camera) | `lower.rs:1150-1158` | The backend fills `Names::sited` (`lower.rs:143`). |
| `HERE_WORLD`/`HERE_REALM` (`"guest:world"`, `"guest:realm"`) | `lower.rs:1145-1146` | The backend fills `Names::here` (`lower.rs:146`). |
| `Names::block`/`blueprint` (`prelude.host_ty("Block")`) | `lower.rs:76-79`, `:279-280` | A backend-filled `Names::host_roles: BTreeMap<&str, Ty>`, or move brush lowering out. |
| Flat layouts of game types: `Ty::Player` = 5×i64, `Ty::FoundBlock` 5×i64, `Repr::Hit` 17 values, `Repr::Stack`, `Repr::BlockPos`, `Repr::Point` | `flat` `lower.rs:438-530` (sema `Repr`: `crates/patina-sema/src/ty.rs:13-38`) | **Host-declared layouts:** the prelude's `host type X: <repr>` (today 9 repr words, e.g. `hit`, `stack`, `blockpos`) becomes `host type X: layout(i64, i64, f64…)`, or derives from a WIT record. `flat`, `field_span`, codec and wire then read the layout. `Ty::Player` becomes a host type with a layout. |
| `Ty::Thing` width (24 vs 48 bytes, a thread-local) for block lasting forms | `lower.rs:779-797`; `lib.rs:666-675` | A host-declared "thing" layout. The thread-local becomes a field of `Names`. |
| `Inst::Amount{AmountInst::Mint/Take/Put/…}` (conserved amounts) | `lib.rs:236-259`, `:436-466`; lowered at `lower.rs:1727,1965,1976,7360-7410` | Replace with a generic `Inst::HostOp{family, op, args, results}`, or lower straight to `HostCall` on host-declared bindings. The **linearity** (unique/amount) rule is sema's; IR needs no amount concept. |
| `Inst::World{GetProp/SetProp/PropOf/Random}` (block properties) | `lib.rs:260-274`, `:419-432`; `lower.rs:2490-2537,3467,6783,7332` | Same: block props are a backend family. `Random{site}` (deterministic, per-site) could be a core op. |
| `server { }` → `patina.predicted.server_begin/_end` | `lower.rs:589-593`, `stmt_server` `:2315-2336` | **Host-declared sides/execution contexts:** `Stmt::SideBlock{side}` lowers to `patina.side.begin.<side>`/`end`. The host lists its sides (Manifold: `server`, `client`, predicted). |
| Predicted effect records (`EffectRecord`: synced write, cooldown, tag, motion, sound, effect) | `lib.rs:740-752`, `Module.effects` `:781` | Make it an opaque host debug record, `Module.host_records: Vec<(u8 kind, Vec<u8>)>`. The kind numbers are the host's. |
| World fill, replace and revert entries, `FILL_EVENT = "World.fill_done"`, area constants | `lower.rs:211-220`, `:729-741`; `Names.edits` `:299-309` (via `patina_sema::check::WORLD_FILL` etc.) | Backend. Area maths can live in the Manifold prelude as library code, or as backend `Pure`s. |
| Upgrades, held items | `lower.rs:767-777` | Backend hooks (upgrade = state migration; could become core "migrate" later). |
| Entry names, host-only: `PLAYER_OF`, `OWNERS_PART`/`REMOTE_PART` (`sync(owner)`), `ADD_COMPONENT`, `BRUSH_NAMED`/`BRUSH_RANDOM`, `MOD_LOADED` | `lib.rs:486`, `:573`, `:635-663` | Split the entry-name protocol into **core entries** (frames, remote/trait dispatch, data decode, print, task runtime) and **host entries**, which are reachable only from host-declared constructs. Document both in one `BackendEntries` list. |
| THIR node kinds from sema with game meaning, lowered here: `Mint`, `AmountVar`, `AmountHeld`, `BlockProp`, `BlockOf`, `BlockAs`, `BlockCentre`, `BlockCell`, `ThingBlock`, `HeldItem`, `OwnTeam`, `PlacedEntity`, `ModLoaded`, `ListDraw`, `Stmt::Server` | dispatch at `lower.rs:3046-3149`, `:1394` | Follows the sema split: each becomes either a generic node or a host-call node. |

Already generic, keep in core:
- `maths.rs` (deterministic libm port; only cites `manifold-det` as the oracle, `maths.rs:1-3`);
- `strings.rs`, `maps.rs`, `lists.rs`, `runtime.rs`, `opt.rs`, `verify.rs`, `print.rs`, `build.rs`;
- `suspend.rs` (wait → state machine);
- `text.rs` (per-reader text is already a backend-supplied `TextForm`, `Names::text` `lower.rs:169-171`);
- `frame.rs` ("component" frames).

`patina-ir` depends only on host, sema and syntax (`crates/patina-ir/Cargo.toml`). Its dev-dependency
`libm = "=0.2.16"` is pinned "as manifold-det pins it". That is fine to keep.

### patina-wasm (1.7k)

Already the generic backend: assemble, canonical ABI, component wrap, ship (`crates/patina-wasm/src/lib.rs:1-4`).
Manifold leaks:

- `debug::SECTION = "manifold.debug"` (`crates/patina-wasm/src/debug.rs:27`). It is emitted
  unconditionally in `assemble` (`lib.rs:205-216`), and `ship.rs` drops it by name (`ship.rs:6-11,99-101`).
  - **Hook:** `assemble(module, &AssembleOptions { producer, debug_section: Option<&str> })`.
    The host profile supplies the name: Manifold passes `"manifold.debug"`, and the core default is
    `"patina.debug"`.
  - The engine reads the section by that exact name in five places (`manifold-wasm-meter/src/offsets.rs:284,319`;
    `manifold-wasm-host-core/src/diagnostics/debug_info.rs:1,456`; `manifold-client-state/src/script_feed.rs:159,386`;
    `manifold-host-core/src/predicted.rs:1040`). So Manifold must keep emitting `manifold.debug` byte for byte.
- Debug record kind 7 "effect" is predicted-specific (`debug.rs:15,18-21`; it writes `module.effects` at `:122`).
  - **Hook:** host records with kind ≥ 64 reserved for the host, payload opaque. Manifold keeps 7 as
    its own.
- Doc examples name `manifold:entity/entity@0.2.0` (`abi.rs:12,47`). These are comments only.

The `patina:reload-shape` section is defined in db (`crates/patina-db/src/reload.rs:51`). Its name
is neutral, but its content is Manifold parts and persist rows. See §3.

### patina-interp (3.0k), "a dev-dependency only" (Cargo description)

- `lib.rs` (684) is **generic**: `Machine` with wasm semantics, the `Host` trait
  (`call` + `inst`, `lib.rs:166-190`) and `NoHost` (`:193`). This is the core of the toy host's
  tier-1 runner.
- `front.rs` (464) runs the real pipeline without a backend, but against
  `include_str!("../../patina-manifold/prelude/manifold.pta")` (`front.rs:20`), the fail-code splice
  (`:24-46`) and fixed test assets `item test:key …` (`:49`). This is a **hidden file dependency on
  patina-manifold** that Cargo does not show.
  - **Fix:** `front::compile_with(prelude_text, assets, src)`. The core default prelude is the toy
    host's. The Manifold repo calls it with `manifold.pta`.
- `world.rs` (1,270) is a stub host: the task runtime `patina.task.*` mirrors patina-manifold's
  `tasks.rs` (`world.rs:1-9`), plus `patina.pc.varint_*` (`:202-216`), guard, `has` and `remote`
  routing (`:346-399`). It is mostly generic. The Manifold bits are blocks (`:66`, `:145`, `:453`),
  players (`:64`, `:139`, `:577`, `:1122`) and amounts (`:79-107`).
  - Split it into core `world.rs` (tasks, frames, remote, varints) and a Manifold test extension.
- `creature.rs` (246) and `scripted.rs` (383) are **M**. `scripted.rs` answers
  `manifold:entity/entity#…`, `manifold:ecs/resource-bundle` and `manifold:core/journal`
  (`scripted.rs:1-20`). Both move to the Manifold repo.

## 3. db / lsp / CLI / corpus / depth / fuzz / web: why they depend on patina-manifold, and the inversion

Cargo dependencies on patina-manifold (normal dependencies):
- patina-db, patina-lsp, patina (CLI), patina-corpus, patina-fuzz, patina-web;
- patina-depth has a dev-dependency only.

Uses in `src`:

- **patina-db** (4.9k src).
  - It stores `pub backend: Arc<Backend>` (`crates/patina-db/src/lib.rs:660`, `new` `:746`) and
    imports `Backend, BodyRef, LinkInput, Linked, ShapeLedger, screens` (`:39`).
  - `build_all` (`:1131-3020`, ~1,900 lines) mixes the generic incremental pipeline (parse, items,
    check and lower caches; `:1-31` docs) with Manifold steps:
    - amount gathering (`:1141-1217`);
    - brain checks (`:1603-1614`);
    - persist versioning by Manifold parts, item parts, part schemas and the ledger
      (`:1637-1760`, which calls `item_kinds::item_parts`, `decls::parts`/`part_schema`/`component_words`,
      `package::kinds_text`, `upgrade::niche_carries`);
    - `resolved.calls_in_read` (`:2384`);
    - `kept_asset_types`, `task_watch_same_tick` and `text_form` (`:2607-2683`);
    - `backend.link` (`:2884`);
    - `reload::Live::of(features)` (`:2957`).
  - `reload.rs` uses `decls::{parts, snake}` and `ShapeLedger` (`reload.rs:45-46`) and the
    `PLAYER_FRAME_ROW` (`:303`).
- **patina-lsp** (7.6k).
  - `BodyRef` keys the analysis (`complete.rs:28`, `nav.rs:26`).
  - Screen and archetype files: `screens::bound_paths`/`block_subject` and `ron::{tokens, component_keys, component_fields}`
    (`data.rs:122`; `rename.rs:524-525,770-861`).
  - A hard-coded `"manifold.pta"` names the prelude location (`server.rs:865`).
  - The crate already has the right abstraction for mods: the `Mods` trait (`lib.rs:60-90`, with
    `prelude_text`).
- **patina (CLI)** (4.0k src).
  - `driver.rs` holds `Backend`, `ShapeLedger` and brush `Extends` (`:24-25,64-85`), the asset
    gathering from Manifold data (`assets::add_*`, `block_defs::read`, `brain_defs::read`:
    `driver.rs:647-1016`), and the custom sections and atomic writes (`:1324-1361`).
  - The `Host` trait returns `Arc<Backend>` (`:326-331`). `EngineCheckout` hashes the
    `crates/manifold-wit/wit` paths (`:335-372`).
  - `publish.rs` runs the engine's `cargo-mod` (`publish.rs:65-73,113-122`). `install.rs` carries the
    SDK host bundles and `bin/cargo-mod` (`install.rs:5-20`). `archive.rs` reads `.mod` zips
    (`archive.rs:1-6`). `main.rs` reads `--engine` and `PATINA_MANIFOLD_ENGINE` (`main.rs:32-36,105`).
  - Generic: `fmt.rs`, `disk.rs`, the watch loop, the session cache.
- **patina-corpus.** `ladder.rs` needs `Backend`, block and brain defs, assets and the engine
  checkout (`ladder.rs:55,530,598-630`). The ladder is Manifold, and so are `PATINA_MANIFOLD_BASE`
  conformance runs on base.
- **patina-fuzz.** `stages.rs:9,95-115` builds a Manifold `Backend` and assets from the engine
  checkout. `lsp.rs:12` does the same. The exec path (`exec.rs:220-260`) is host-neutral already
  (core module in wasmi).
- **patina-web.** `lib.rs:39` uses `Backend`, and `WIT_DIR`/`SIGNATURES` are Manifold paths (`:57-59`).
- **patina-depth.** A dev-dependency, for an engine-bundle stage (`every_stage.rs:25-28`).

**Inversion: recommended design.**

1. A new core trait, in `patina-host` or a small new `patina-backend` crate:
   ```rust
   pub trait HostBackend: Send + Sync {
       fn id(&self) -> &str;                                   // "manifold", "toy"
       fn prelude(&self) -> HostPrelude;
       fn debug_section(&self) -> &str;
       fn fill_names(&self, names: &mut patina_ir::lower::Names, m: &ModView); // pure, sited, here, text, watch, kept…
       fn prepare(&self, m: &ModView) -> Result<HostPrep, Vec<Diagnostic>>;      // extra checks (screens, brains, data), persist versions
       fn link(&self, input: &LinkInput, prep: &HostPrep) -> Result<Linked, String>;
       fn data_files(&self) -> Option<&dyn DataFileSupport> { None }            // LSP: screen/archetype paths, rename
   }
   ```
   - `Db` holds an `Arc<dyn HostBackend>`.
   - `build_all` keeps only parse, items, check, lower, cache and link.
   - The Manifold steps listed above move behind `prepare`/`fill_names`.
   - `BodyRef` (`crates/patina-manifold/src/lib.rs:162-180`) moves to core (db).
   - `Linked` becomes `{ component, core, pir, files: Vec<(path, bytes)>, sections }`. Manifold's
     `contract_toml`, `replicated_parts`, `extends` and `player_frame` ride in `files` or in a
     host-typed extra.
2. **The CLI: the core library knows no host; binaries register hosts.**
   - Core ships `patina-cli` (driver, `Session`, `Disk`, watch, fmt, lsp wiring) with
     `pub fn main_with(hosts: &[&dyn HostFactory]) -> i32`.
   - A `HostFactory` reads a host bundle from a path, an env var or an installed SDK, and says
     whether it claims a project (by manifest name, e.g. `mod.toml`, or a `[package] host = "…"`
     key).
   - The core repo's `patina` binary is `main_with(&[&ToyHost])`.
   - The Manifold repo's binary, released as `patina` (the name its docs, its release scripts and
     the engine's `cargo-mod` messages use: `tools/cargo-mod/src/data_pack.rs:70-80` in the engine),
     is `main_with(&[&ManifoldHost])`. `--host <id>` overrides the choice.
   - `Packer`/`publish`/`install`/`archive` are Manifold and move.

   Why not a runtime plugin registry inside the core binary? Rust has no stable ABI, so dylib
   plugins are fragile, and wasm plugins would be a large project. Why not a host chosen only by
   manifest inside one core binary? That needs the core binary to link Manifold, which decision 3
   forbids. The `main_with` registry gives the same user experience and keeps the core free of
   Manifold.
3. **The LSP.** `patina-lsp` takes the backend's `DataFileSupport` for `.ui.ron` and archetype
   files. `Mods::prelude_name()` replaces the `"manifold.pta"` literal (`server.rs:865`).
4. **corpus / fuzz / depth / web.**
   - Fuzz and depth switch to the toy host. They keep their wasmi and interp paths, which are
     already neutral.
   - The ladder half of corpus moves to the Manifold repo. The parser-gap half stays and runs over
     the core corpus.
   - `patina-web` becomes generic over `HostFactory`. The Manifold repo builds the studio's web
     module.

## 4. Tests: core versus Manifold, and the toy host

Classification. Counts are from a delegated sweep. I spot-checked `front.rs:20`, the conformance
README and the workflow.

| Tree | Class | Evidence |
|---|---|---|
| `conformance/` (114 decision folders, 179 `.pta`) | **M in form**: all 114 use game constructs (component, sync, Player, block, brush, world). The rules they prove (fails, maps, strings, generics…) are core rules. | Run by `crates/patina-corpus/src/ladder.rs:637-662` with a Manifold backend and base (`:530,791`). |
| `examples/` (12 scripts and 117 decision folders) | M (door, coin, tower defence, auction, crops, brush…), generated from the sketchbook by `tools/export_corpus.js`. | `examples/scripts/*`. |
| `tests/mods` (42 Manifold `mod.toml` mods) | M | Used by e2e, db and CLI tests. |
| `e2e/manifold` (185 entries), `e2e/browser` | M | Path dependencies into `../../engine/crates/manifold-*` (`e2e/manifold/Cargo.toml:15-40`). |
| `bench/` | Split | Neutral: kernels, native, kernels-wasm, python, lua, luau, gdscript. M: `rust-guest`, `browser-calls`, `compile-tiers`, `patina`, and `run.sh`, which needs the engine and cargo-mod. |
| `tools/` | Split | Neutral: `split_tests.py`. M: `link-engine.ps1`, `door_model.py`, `host_inventory.js`, `release/`, `web/build.sh` (engine bundle). `export_corpus.js` is neutral code with game content. |
| `.github/workflows/unit-test-layout.yml` | Neutral (runs only `tools/split_tests.py --check`) | Keep in core, and copy to the Manifold repo. |
| `crates/*/tests` | Mixed | <ul><li>Core and clean: syntax (except two tests reading the prelude: `review_lossless.rs:46`, `review_linebreaks.rs:178`), sema (an inline prelude with `Entity`/`Player` words), wasm, lsp.</li><li>Core but runs through the Manifold prelude: ir (37 of 43 files use `patina_interp::front`).</li><li>Mostly M: db (141 of 229 files import `patina_manifold`), the CLI's driver, brush, creature, publish, install and base tests, corpus, depth, web, and `host/tests/manifold_bundle.rs`.</li></ul> |

There is no `host.json` or `*.wit` in the repository. Every bundle comes from
`HostBundle::read_manifold_checkout` (`crates/patina-host/src/lib.rs:171-176`).

**The toy host the core repo needs.** Minimal, and host-neutral by construction:

- **Bundle**, checked in at `hosts/toy/`:
  - `toy.pta`: a prelude that declares its own declaration kind(s), e.g. a `counter`/`actor`
    kind. Which declaration-kind and side syntax to use is the sema/syntax audit's call.
  - `host.json`: kinds `Console.print`, `Store.get/set`, `Clock.now`; one event channel;
    `features` empty; no `brain_hooks`.
  - WIT package `toy:host@0.1.0`: `interface console { print: func(msg: string); }`,
    `interface store { get: func(key: string) -> s64; set: func(key: string, v: s64); }`,
    `world toy-guest { import console; import store; export run: func(entry: string) -> s64; }`.
  - Prerequisite core change: `HostBundle::from_texts` (`crates/patina-host/src/lib.rs:80-117`)
    takes text, not paths. Make `contract.json` (payload schemas) and `signatures.txt` optional.
    Also make `brain_hooks` optional in the backend contract; today `Backend::new` refuses without
    it (`crates/patina-manifold/src/lib.rs:795-798`).
- **`patina-toy` backend** (estimated 1-2k lines): implements `HostBackend` with
  - the new generic direct canonical-ABI lowering (`patina_wasm::abi::export_sig`/`CoreSig`
    exist);
  - the core reference task runtime;
  - frames kept in linear memory (no persistence);
  - `export run(entry)` dispatch;
  - `debug_section = "patina.debug"`.
- **Runner, two tiers:**
  1. **Tier 1, the interp:** `patina_interp::Machine` plus a `Host` impl for the toy imports.
     Machine, the `Host` trait and the task stub already exist (`crates/patina-interp/src/lib.rs:166-190`;
     `world.rs`). This is fast, and runs every conformance case.
  2. **Tier 2, wasm:**
     - Core-module level: wasmi, as `crates/patina-fuzz/src/exec.rs:220-260` already does. It
       answers `patina.rt.alloc`, frames and fault through a `Linker`, and `wasmi` is already a
       workspace dependency (root `Cargo.toml`).
     - Component level: wasmtime with `component-model`, as a dev-dependency of the toy-host test
       crate only, so the component glue (`componentize` plus the WIT world) is proven end to end.
- **Conformance:** port the language-rule decisions (A, C, F, T, X families…) to the toy prelude as
  a `conformance/core/` set run on both tiers. The current 114 folders move to the Manifold repo as
  its source-compatibility regression suite. That is decision 1's proof: they must keep passing
  unchanged.

## 5. Repo-move plan (new repository `patina-manifold`)

**Moves to the new repo:**

- **Crate:** `crates/patina-manifold/**` (src, `prelude/manifold.pta`, tests).
- **Code extracted from core crates:**
  - The Manifold halves of `patina-db` `build_all` (as a `ManifoldBackend::prepare`), and
    `reload.rs`'s parts and ledger use.
  - From the CLI: `publish.rs`, `install.rs`, `archive.rs`, the Manifold asset gathering in
    `driver.rs`, `EngineCheckout`, and the `main.rs` flags `--engine`, `--cargo-mod`,
    `--allow-uncompared`, `--strip-debug`.
  - From the LSP: the screen and archetype parts of `data.rs`/`rename.rs`.
  - From interp: `creature.rs`, `scripted.rs`, and the block, player and amount parts of
    `world.rs`.
  - The ladder half of `patina-corpus`, and patina-web's Manifold bundle layout (`WIT_DIR`,
    `SIGNATURES`).
- **Tests and corpora:**
  - `tests/mods/`, `conformance/` (as is), `examples/`, `e2e/manifold`, `e2e/browser`;
  - about 141 db test files and the Manifold CLI tests (driver, brushes, creatures, gizmo, publish,
    install_cli, base_release, lsp_support).
- **Benches and tools:**
  - `bench/rust-guest`, `bench/browser-calls`, `bench/compile-tiers`, `bench/patina`, `bench/run.sh`;
  - `tools/link-engine.ps1`, `tools/door_model.py`, `tools/host_inventory.js`, `tools/release/`,
    and the engine half of `tools/web`.
- **Docs:** `docs/engine-interface.md`, `docs/host-api.md`, and Manifold sections of
  `docs/compiler-architecture.md` ("The Manifold backend", `:384`ff; the crate table `:74,85`).

**How it depends on core:**
- A git dependency pinned by rev:
  `patina-syntax = { git = "https://github.com/<org>/patina", rev = "<sha>" }`, and so on for host,
  sema, ir, wasm, interp, db, lsp and cli.
- For co-development, a `[patch."https://github.com/<org>/patina"]` table pointing at a local
  `core/` link, made by a `tools/link-core.ps1` script like the existing `tools/link-engine.ps1`.
  Keep the patch commented out or in a `.cargo/config.toml` that is not committed.
- This mirrors how `e2e/manifold` already patches the engine (`[patch."https://github.com/Manifold-Game/manifold"]`,
  `e2e/manifold/Cargo.toml:136`).
- Bump the pin with the lockfile in the same commit.

**What stays as it is:**
- `PATINA_MANIFOLD_ENGINE` and the `engine/` link. The crates and tests that read the engine
  checkout already all move, so the variable stays a Manifold-repo variable and is not renamed.
- `e2e/manifold`'s path dependencies `../../engine/crates/*`: they work unchanged if `e2e/` keeps
  its relative position next to `engine/` in the new repo. Its `patina-*` dev-dependencies switch
  from `../../crates/…` paths to the core git pin, and `patina-manifold` stays a path dependency.
- `PATINA_MANIFOLD_BASE` and `PATINA_SKIP_ENGINE_TESTS` move with the tests that read them.

**Engine and base side** (checked read-only):
- **Engine.** The engine embeds no Patina crate: none in any `Cargo.toml`, and none in `Cargo.lock`.
  No engine workflow builds or fetches Patina. `cargo-mod` never runs Patina; the call goes the other
  way. The engine reads only:
  - the `manifold.debug` section, by name (files listed in §2);
  - `interface.pta` in contract packs (`tools/cargo-mod/src/data_pack.rs:21,70-80`);
  - `.component.wasm` and `contract.toml`.
- **Base.** Base packs commit the component that `patina build --ship` wrote. Base CI runs only
  `cargo mod check --component` (`E:/manifold-worktrees/base-combined-r2/.github/workflows/ci.yml:87-95`;
  `base-items/mod.toml:10-11`).
- **Result:** there is **no engine or base code change**. Two text fixes in the engine repo:
  - `docs/scripting/getting-started.md:49,280` (`PATINA_MANIFOLD_ENGINE` install instructions: point
    them at the new repo);
  - `docs/superpowers/specs/2026-12-01-motion-step-input-design.md:29` (cites
    `patina-manifold/src/motion.rs`).

**Order that keeps everything green:**
1. Add `HostBackend` and switch `Db`, the driver `Host` and the LSP to `dyn HostBackend`, with
   Manifold still in-tree.
2. Parameterize the `patina-wasm` debug section, the interp `front` prelude, and the IR `Names`
   hooks, `Repr` layouts and side blocks.
3. Move the generic codec, wire, start, link tail and rewrite walk into core.
4. Land the toy host, its prelude and WIT, the tiered runner, and `conformance/core`.
5. Add `patina-cli::main_with`.
6. Cut the repo: `git mv` the M list into a fresh repo, depending on core by git rev. Verify with
   `cargo tree -i patina-manifold` = empty in core, and the full Manifold suite (ladder, e2e, base
   release) green against the pin.
