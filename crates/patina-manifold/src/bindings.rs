//! The Patina surface of Manifold's host, and how each binding lowers onto it
//! (docs/compiler-architecture.md, "Bindings: Patina names to host functions").
//!
//! The surface is Patina source: the host prelude `prelude/manifold.pta`, whose
//! `host fn`, `host let` and `host event` items each name their target by the host
//! description's own names (`Player.tell`, `Entity.interacted`). [`resolve`] reads the
//! prelude and the host bundle together: every target must exist in the bundle, and
//! every number the backend needs (event bits, variant indices, interfaces) comes from
//! the bundle, never from constants here. What stays in Rust is each target's argument
//! mapping ([`Lowering`]), until the language has the records, variants and lists a
//! foreign-function form needs.

use std::collections::BTreeMap;

use patina_host::{BindingId, HostBundle, SurfaceProfile};
use patina_sema::HostPrelude;
use patina_sema::prelude::Predicted;

/// The Manifold host prelude, as shipped with this backend.
pub const PRELUDE: &str = include_str!("../prelude/manifold.pta");

/// What the checker sees: the prelude, read, in the host's words `surface`.
pub fn prelude(fail_codes: &[String], surface: &SurfaceProfile) -> HostPrelude {
    let (p, diags) = patina_sema::prelude::read(&prelude_text(fail_codes), surface);
    debug_assert!(diags.is_empty(), "the Manifold prelude: {diags:?}");
    p
}

/// Manifold's surface profile, as shipped with this backend ([`crate::SURFACE`]):
/// the words its scripts are written in.
pub fn surface() -> SurfaceProfile {
    SurfaceProfile::parse(crate::SURFACE).expect("Manifold's surface profile reads")
}

/// What stands in the prelude's text for the host's fail codes.
pub const FAIL_CODES: &str = "enum Fail { host_fail_codes }";

/// The prelude's text with `Fail`'s cases the host's fail codes, in code order
/// (`exports.brain_hooks.fail_codes`, E10): the compiler keeps no list of its own.
pub fn prelude_text(fail_codes: &[String]) -> String {
    PRELUDE.replace(
        FAIL_CODES,
        &format!("enum Fail {{ {} }}", fail_codes.join(", ")),
    )
}

/// What the backend makes for client code [P6; rung 14]: drawing into the frame and
/// a socket of the entity's drawn model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClientMember {
    /// `draw`: the frame being drawn.
    Draw,
    /// `draw.rope(from:, to:, sag:)`.
    Rope,
    /// `draw.line(from:, to:)`.
    Line,
    /// `draw.ring(at:, normal:, radius:)`.
    Ring,
    /// `entity.socket(@k)`.
    Socket,
    /// `me`: the player at this machine.
    Me,
    /// `camera`: this machine's camera this frame (`manifold:camera_view`), carried
    /// as nothing [P6; reach-1].
    Camera,
    /// `camera.position`: the eye.
    CameraPosition,
    /// `camera.forward`: the unit view direction.
    CameraForward,
    /// `camera.up`: the unit up direction.
    CameraUp,
    /// `camera.fov`: the vertical field of view, as rendered.
    CameraFov,
    /// `draw.text(words, at:, …)`: a label [items-screens-1].
    Text,
    /// `camera.shake(…)`: `camera.add-shake` [items-screens-1].
    Shake,
    /// `entity.play_particles(…)`: `local-cues.play-fx` [items-screens-1].
    Particles,
    /// `requests`: what client code asks the server for [items-screens-1].
    Requests,
    /// `requests.send(Component.name, …)`: `requests.send` [A7; items-screens-1].
    Request,
    /// `cue.stop()`: `local-cues.stop` [P6; tags-and-cues].
    StopCue,
    /// `pointer`: this machine's pointer this tick (`manifold:pointer_view`), carried
    /// as nothing [P6; tier 1].
    Pointer,
    /// `pointer.free`: the cursor is free, not grabbed for looking.
    PointerFree,
    /// `pointer.over_view`: it is over the game's view, not a menu or a panel.
    PointerOverView,
    /// `pointer.origin`: where the ray through it starts.
    PointerOrigin,
    /// `pointer.direction`: the ray's unit direction.
    PointerDirection,
    /// `pointer.on_ground(at:)`: where the ray crosses the level plane at a height.
    PointerOnGround,
    /// `pointer.block`: the block under the ray.
    PointerBlock,
    /// `pointer.face`: the way the face the ray met faces.
    PointerFace,
    /// `draw.box(at:, size:, …)`: a box's edges, square to the world [tier 1].
    Box,
    /// `draw.marker(at:, …)`: three lines through a place, one along each axis
    /// [tier 1].
    Marker,
    /// `me.input.enter(@ctx)`: `input.push-context` [tier 1].
    InputEnter,
    /// `me.input.leave(@ctx)`: `input.pop-context` [tier 1].
    InputLeave,
    /// `me.input.in(@ctx)`: `input.context-active` [tier 1].
    InputActive,
    /// `me.rumble(low:, high:, for:)`: `input.play-haptic` [tier 1].
    Rumble,
    /// `camera.mode`: the camera's mode this frame [tier 1].
    CameraMode,
    /// `camera.set_mode(…)`: `camera.request-camera-mode` [tier 1].
    CameraSetMode,
    /// `camera.move_to(…)`: `camera.request-camera-pose` [tier 1].
    CameraMoveTo,
    /// `camera.set_fly_speed(…)`: `camera.set-spectator-speed` [tier 1].
    CameraFlySpeed,
    /// `camera.trace(toward:, within:, hits:)`: `world-overlay.raycast` from the eye
    /// [tier 1].
    CameraTrace,
    /// `pointer.entity(within:)`: `world-overlay.raycast` along the pointer's ray,
    /// its entity [tier 1].
    PointerEntity,
    /// `me.would_use`: `input.use-target` [tier 1].
    WouldUse,
    /// `me.device`: `manifold:input_device_view`'s prompt device [tier 1].
    Device,
    /// `me.gamepad`: its pad's family [tier 1].
    Gamepad,
    /// `me.notify(text, level:)`: `client-ui.notify-bytes` [TIER-2 A3].
    Notify,
    /// `crosshair`: the block under the crosshair this frame
    /// (`manifold:cursor_target_view`), carried as nothing [reach].
    Crosshair,
    /// `crosshair.block`: the block hit, what breaking acts on.
    CrosshairBlock,
    /// `crosshair.place`: the cell in front of the face hit, where placing puts one.
    CrosshairPlace,
}

impl ClientMember {
    pub fn of_target(target: &str) -> Option<Self> {
        Some(match target {
            "guest:draw" => Self::Draw,
            "guest:draw.rope" => Self::Rope,
            "guest:draw.line" => Self::Line,
            "guest:draw.ring" => Self::Ring,
            "guest:socket" => Self::Socket,
            "guest:me" => Self::Me,
            "guest:camera" => Self::Camera,
            "guest:camera.position" => Self::CameraPosition,
            "guest:camera.forward" => Self::CameraForward,
            "guest:camera.up" => Self::CameraUp,
            "guest:camera.fov" => Self::CameraFov,
            "guest:draw.text" => Self::Text,
            "guest:client.shake" => Self::Shake,
            "guest:client.particles" => Self::Particles,
            "guest:client.requests" => Self::Requests,
            "guest:client.request" => Self::Request,
            "guest:client.stop_cue" => Self::StopCue,
            "guest:pointer" => Self::Pointer,
            "guest:pointer.free" => Self::PointerFree,
            "guest:pointer.over_view" => Self::PointerOverView,
            "guest:pointer.origin" => Self::PointerOrigin,
            "guest:pointer.direction" => Self::PointerDirection,
            "guest:pointer.on_ground" => Self::PointerOnGround,
            "guest:pointer.block" => Self::PointerBlock,
            "guest:pointer.face" => Self::PointerFace,
            "guest:draw.box" => Self::Box,
            "guest:draw.marker" => Self::Marker,
            "guest:client.input.enter" => Self::InputEnter,
            "guest:client.input.leave" => Self::InputLeave,
            "guest:client.input.active" => Self::InputActive,
            "guest:client.rumble" => Self::Rumble,
            "guest:camera.mode" => Self::CameraMode,
            "guest:camera.set_mode" => Self::CameraSetMode,
            "guest:camera.move_to" => Self::CameraMoveTo,
            "guest:camera.set_fly_speed" => Self::CameraFlySpeed,
            "guest:camera.trace" => Self::CameraTrace,
            "guest:pointer.entity" => Self::PointerEntity,
            "guest:client.would_use" => Self::WouldUse,
            "guest:client.device" => Self::Device,
            "guest:client.gamepad" => Self::Gamepad,
            "guest:client.notify" => Self::Notify,
            "guest:crosshair" => Self::Crosshair,
            "guest:crosshair.block" => Self::CrosshairBlock,
            "guest:crosshair.place" => Self::CrosshairPlace,
            _ => return None,
        })
    }
}

/// What a brush's code reads and writes [E2 to E4; rung 16]: the stroke's area, the
/// world before the stroke, a block's traits and the stroke's edits. A brush runs in
/// the editor's sandbox, so each is a function of the brush's own, over the call's
/// data ([`crate::brushes`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditorMember {
    /// `area.scatter(density:, spacing:)`.
    Scatter,
    /// `area.cells`.
    Cells,
    /// `area.contains(at)`.
    Contains,
    /// `world.surface_at(at)`.
    SurfaceAt,
    /// `world.block_at(at)`, in a brush's code.
    BlockAt,
    /// `block.has_trait(@t)`.
    HasTrait,
    /// `edit.set(at, block)`.
    Set,
    /// `edit.clear(at)`.
    Clear,
    /// `edit.place(blueprint, at:, turns:)`.
    Place,
    /// `edit.get(at)`.
    Get,
    /// A gizmo's `handle`: what its handles are drawn from [E5; rung 18].
    Handle,
    /// `handle.arc(around:, axis:, from:, to:, radius:)`.
    Arc,
    /// `handle.arrow(from:, along:, length:)` [r6/editor].
    Arrow,
    /// `handle.point(at:)` [A2].
    Point,
    /// `handle.box(at:, size:)` [A2].
    Box,
    /// `….drag(sets:, snap:)`: the setting's index, and the snap.
    Drag,
    /// A part's `position`, as the editor draws the model.
    PartPosition,
    /// `draw.label(text, at:)`.
    Label,
}

impl EditorMember {
    pub fn of_target(target: &str) -> Option<Self> {
        Some(match target {
            "guest:area.scatter" => Self::Scatter,
            "guest:area.cells" => Self::Cells,
            "guest:area.contains" => Self::Contains,
            "guest:world.surface_at" => Self::SurfaceAt,
            "guest:block.has_trait" => Self::HasTrait,
            "guest:edit.set" => Self::Set,
            "guest:edit.clear" => Self::Clear,
            "guest:edit.place" => Self::Place,
            "guest:edit.get" => Self::Get,
            "guest:handle" => Self::Handle,
            "guest:handle.arc" => Self::Arc,
            "guest:handle.arrow" => Self::Arrow,
            "guest:handle.point" => Self::Point,
            "guest:handle.box" => Self::Box,
            "guest:handle.drag" => Self::Drag,
            "guest:part.position" => Self::PartPosition,
            "guest:draw.label" => Self::Label,
            _ => return None,
        })
    }

    /// A brush's member, not a gizmo's.
    pub fn brush(self) -> bool {
        !matches!(
            self,
            Self::Handle
                | Self::Arc
                | Self::Arrow
                | Self::Point
                | Self::Box
                | Self::Drag
                | Self::PartPosition
                | Self::Label
        )
    }
}

/// How one binding becomes host calls.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lowering {
    /// Client code's own members [P6; rung 14].
    Client(ClientMember),
    /// A brush's own members [rung 16]: lowered in its code only, before the host's
    /// ([`crate::brushes::lower_members`]).
    Editor(EditorMember),
    /// `messages.tell` to a player, the world or a team, the text as a
    /// `LocalizedText`, in a style and for a time [M7].
    Tell {
        iface: String,
        func: String,
        /// The `Style` cases, by index.
        styles: Vec<String>,
        to: crate::tasks::TellTo,
    },
    /// A player's inventory: the containers its body carries (the body).
    Inventory,
    /// Worked out by the compiled code before the backend sees it
    /// (`patina_ir::lower::Pure`): a block's place's parts and steps,
    /// `random_offset`, and what is carried as nothing.
    Lowered,
    /// The block a run is about: where it is, and what is near it [B1, B6].
    BlockPosition,
    /// The run's stack's count, kind and slot (`item.count`, `item.kind`,
    /// `item.slot`) [items-1].
    ItemCount,
    ItemKindKey,
    ItemSlot,
    /// The run's item's id (`item.id`): its identity within the session, which
    /// both machines know [O6, the owner's decision of 2026-12-04].
    ItemId,
    BlockNear,
    /// What a player may do: `player.may`, `is_admin`, `limit` [TIER-2 A2].
    Perm(crate::perms::PermCall),
    /// The world's day: `world.clock.day`, `day_length` and `set` [TIER-2 A5].
    ClockDay,
    ClockDayLength,
    ClockSet,
    /// `world.protect` (`false`) and `world.unprotect` (`true`) [TIER-2 A7].
    Protect(bool),
    /// `analytics` (`false`: nothing) and `analytics.emit` (`true`: its call's own
    /// glue, by the checker's string) [TIER-2 A4].
    Analytics(bool),
    /// The world's blocks, through this tick's edits [B6].
    BlockAt,
    /// `world.count(kind, in:)` (`false`) and `world.find(kind, in:, at_most:)`
    /// (`true`): an area's cells read through this tick's edits [TIER-2 A1].
    AreaScan(bool),
    IsEmpty,
    SetBlock,
    /// Whether a place may be edited now, and a block broken [B6; blocks-1].
    CanEdit,
    BreakBlock,
    /// Items put on the ground at a place [B7; blocks-1].
    WorldDrop,
    /// A screen opened, closed or asked about [C5; items-screens-1].
    Screen(crate::screens::ScreenCall),
    /// `world.trace(from:, to:)`: `entity.trace` along a segment [P5; items-screens-1].
    WorldTrace {
        func: (String, String),
    },
    /// A block read as a type: `world.block_at(p, as: @kind)` [B6; blocks-1].
    BlockAs,
    /// Whether the sun is down where the run is [A8].
    IsNight,
    /// `world.clock.now`: the world's time of day [A8].
    ClockNow,
    /// New items from the experience; items given by the experience's rule; items
    /// ended on purpose [B7].
    StackMint,
    PlayerReceive,
    StackBurn,
    /// `Loot.roll(table)`: the table's stacks, held [B7; blocks-1 E2].
    LootRoll,
    /// An entity's model: the entity.
    Model,
    /// A model's part: the entity and the part's name.
    Part,
    /// Whether any of an entity's containers holds a kind of item, or (`sum`) how
    /// many of it they hold in all.
    InventoryHas {
        containers_of: (String, String),
        count: (String, String),
        sum: bool,
    },
    /// An entity op `TurnPart`, submitted as the mod, its time in ticks.
    TurnPart {
        submit: (String, String),
        tick_rate: (String, String),
        op: u32,
        target_entity: u32,
        rotate: u32,
        /// The engine's ease index for each case of the prelude's `Ease`.
        eases: Vec<u32>,
    },
    /// A sound event played at an entity.
    PlaySound {
        emit: (String, String),
    },
    /// Whether an entity carries a gameplay tag.
    HasTag {
        func: (String, String),
    },
    /// `tags.contains(@t)` [P3; tags-and-cues]: `entity#has-tag` (`has`) on the
    /// server and in `server { }`, `predicted#has-tag` (`pred`) in a predicted run.
    TagsContains {
        has: (String, String),
        pred: (String, String),
    },
    /// `tags.add(@t)` (`on`) and `tags.remove(@t)`: `predicted#set-tag`.
    TagsSet {
        on: bool,
        func: (String, String),
    },
    /// An entity op `Despawn` of the entity, checked at the call, submitted as the mod.
    Despawn {
        op: u32,
        target_entity: u32,
    },
    /// An op of the gameplay pipeline on the entity: damage, healing or an effect,
    /// checked at the call and submitted as the mod, as `Despawn` is [reach-1].
    Gameplay(GameplayOp),
    /// Something carried as nothing: the world, a query of it, a team kind.
    Unit,
    /// `entity.position`: the entity's row, read for its pose.
    Position,
    /// `entity.world_place(of:)`: the entity's row, read for its pose, and a place
    /// in its frame turned by its facing and moved to it [A2; r8/lang].
    WorldPlace,
    /// `world.players`: the world's players as a list, from `entity.players-in` for
    /// the world [FL C01; ladder-on-base 2].
    WorldPlayers,
    /// `task.cancel()`: `tasks.cancel` [M3].
    TaskCancel,
    /// `entity.timer_runs(interval)`: a timer's interval, read before its code,
    /// and whether the code runs [T5] ([`crate::timers`]).
    TimerRuns,
    /// `entity.timer_starts()`: whether `on start`'s code runs, on the timer's
    /// starting row alone [D5] ([`crate::timers`]).
    TimerStarts,
    /// `marker.position`: where a placed thing a setting points at is [M1].
    PlacedPosition,
    /// `world.spawn(prefab, at:)`: a reserved lasting id and a spawn op [T1].
    Spawn,
    /// `entity.pending`: spawned in this run, with no handle yet.
    Pending,
    /// `entity.owner`: the player an entity belongs to, from its row.
    Owner,
    /// `world.carrier`: the entity a world's components are on.
    WorldCarrier,
    /// `player.team(kind)`: the engine's `teams.team-of`, the team's lasting id or
    /// 0 [M6; rung 13].
    TeamOf,
    /// `player.teams(kind)`: the engine's `teams.teams-of-kind` [M6; client-team].
    TeamsOfKind,
    /// `team.join(p)`, `team.leave(p)`, `team.disband()`: the engine's drafted team
    /// changes, which a run reads back at once [M6; client-team].
    TeamJoin,
    TeamLeave,
    TeamDisband,
    /// `world.create_team(kind, in_realm_of:)`: the engine's `teams.create-team`,
    /// the new team's lasting id [base-lib-4, E14].
    TeamCreate,
    /// Worlds, realms and the experience: `world-spaces` [O8; experience-worlds].
    Worlds(crate::worlds::WorldsCall),
    /// `input.held(@a)` (`value` false) and `input.value(@a)`: in server and
    /// predicted code the body's played input, `entity.input-held`/`input-value`
    /// (`func`); in client code this machine's action states
    /// (`manifold:action_states_view`) [P1, D5; client-team].
    Input {
        value: bool,
        func: (String, String),
    },
    /// `entity.stat(@base:stat/max_health)`: the stat's id (`gameplay.stat-id`, `id`),
    /// then the entity's final value of it (`Entity.stat`, `gameplay.read-stats`,
    /// `read`); `none` where the engine gives NaN [reach: bulk-14's E10].
    Stat {
        id: (String, String),
        read: (String, String),
    },
    /// `zone.area`: the cells the entity's trigger volume holds where it stands
    /// (`Entity.area`, `entity.zone-of`), an `Area?` box [B6; text-areas].
    ZoneArea {
        read: (String, String),
    },
    /// `player.realm`: the carrier of the player's realm, as an entity [O8].
    PlayerRealm,
    /// `entity.players`: a team's members (`teams.members`), or the connected
    /// player whose body it is [M6; rung 13].
    EntityPlayers,
    /// `follower.follow(path)`: the engine's `brain.follow-path`.
    PathFollow,
    /// `follower.progress`: the engine's `brain.path-progress`.
    PathProgress,
    /// `follower.pause()`: the engine's `brain.pause-path` [tier 1].
    PathPause,
    /// `player.teleport(to:, yaw:, pitch:)`: `player-body.teleport-player` [tier 1].
    PlayerTeleport,
    /// `player.walk_speed`, `sprint_speed`, `sneak_speed` (0, 1, 2):
    /// `player-body.body-speeds` [tier 1].
    PlayerSpeeds(u8),
    /// `entity.movement.gravity`, read and set: `motion.gravity-scale` and
    /// `set-gravity-scale` (P4's movement settings).
    MovementGravity,
    SetMovementGravity,
    /// `thing.path`: the entity as a path, when it carries the engine's
    /// `manifold-nav:path` (`entity.offering-on` by that one component) [tier 1].
    EntityPath,
    /// `path.points`: the path's corners as places in the world, the engine's
    /// `brain.path-points` [tier 1].
    PathPoints,
    /// `entity.aim`: the press's aim, which the predicted entry keeps [P5].
    Aim,
    /// `player.entity_within(range)`: `entity.aim-of`'s entity, if it hit one.
    EntityWithin {
        func: (String, String),
    },
    /// `aim.trace(within:, hits:, shape:)`: `entity.trace` from the press's eye.
    Trace {
        func: (String, String),
    },
    /// A hit's point, entity and distance; the way the surface faces and the block's
    /// cell [P5].
    HitPoint,
    HitEntity,
    HitDistance,
    HitNormal,
    HitBlock,
    /// `Hit.region`: the region of the rig it hit, a `HitRegion?` [P5; the owner's
    /// decision 6, 2026-12-04].
    HitRegion,
    /// `play_cue(sound, at:)`: a local cue in predicted code, else a sound event
    /// at the point.
    PlayCue {
        local: (String, String),
        emit: (String, String),
    },
    /// The entity's reaction cooldown: whether it ran out, and starting it, its
    /// time in ticks.
    CooldownReady {
        func: (String, String),
    },
    StartCooldown {
        func: (String, String),
        tick_rate: (String, String),
    },
    /// An item's own cooldown, read and started on the body it is active on
    /// (`entity.item_cooldown_ready(key, item:)`, `start_item_cooldown`): the
    /// host keeps its time on the item, which follows it to its next holder
    /// [O6].
    EntityItemCooldownReady {
        func: (String, String),
    },
    EntityStartItemCooldown {
        func: (String, String),
        tick_rate: (String, String),
    },
    /// The item's reaction cooldown on its holder (`item.cooldown_ready`,
    /// `item.start_cooldown`): the holder's, by a key for the item alone
    /// [items-1, R5].
    ItemCooldownReady {
        func: (String, String),
    },
    ItemStartCooldown {
        func: (String, String),
        tick_rate: (String, String),
    },
    /// `entity.motion.start(m, until:)`: the motion's kind and bytes, ended as
    /// `until` says (`motion.start`, or `start-until-released`) [P4].
    StartMotion {
        start: (String, String),
        released: (String, String),
        tick_rate: (String, String),
    },
    /// `entity.motion.stop()`.
    StopMotion {
        func: (String, String),
    },
    /// `make_noise(loudness:)`: a hearing stimulus at the entity.
    MakeNoise {
        func: (String, String),
    },
    /// `now()`: `world-time.now-ms`, Unix milliseconds fixed for the tick [A8].
    NowMs {
        func: (String, String),
    },
    /// `player.online`: they have a connection, as they were found.
    PlayerOnline,
    /// `player.id`: their lasting id as text, the engine's `PlayerUuid` written
    /// as a UUID is: worked out from the values code holds [rung 13].
    PlayerId,
    /// A stack's kind and count, and a kind's name for players (its key, until
    /// translation [C11]): read from the values code holds.
    StackKind,
    StackCount,
    ItemName,
    /// A player's bag: a slot's stack taken into the run, whether a stack fits,
    /// and a stack given ([`crate::items`]).
    ItemTake,
    ItemRoom,
    ItemGive,
    /// A block's own container, and every stack of one laid on the ground
    /// ([`crate::block_inventory`]) [B3].
    BlockInventory,
    InventoryDropAll,
    /// This host has nothing for it: the call fails the run.
    Missing,
    /// One of a creature's members [H6, `crate::creature`].
    Creature(crate::creature::Member),
}

/// The host facts the backend lowers onto, read from the bundle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resolved {
    /// The contract version imports name (`0.2.0`).
    pub version: String,
    /// The prelude's event of an entity reaching the end of its path
    /// (`PathFollower.arrived`): its binding, `path_done`'s bit,
    /// `EntityEvent::PathDone`'s variant and `PathDoneKind::Arrived`'s.
    pub arrived: Option<(BindingId, u32, u32, u32)>,
    /// The `use` event: `interacted`'s bit in the entity channel's kinds.
    pub interacted_bit: u32,
    /// The engine runs items' code (`features.item_scopes`, items-1): item scopes,
    /// `EntityEvent::ItemActive` and `amounts.read-state` / `write-state`.
    pub item_scopes: bool,
    /// The engine keeps tasks an item owns and answers `amounts.active-with` and
    /// `state-of` (`features.item_tasks`, `item_predicted`; items-1, I-E5).
    pub item_tasks: bool,
    pub item_predicted: bool,
    /// `amounts.write-state` in a predicted run is the reaction's: the server
    /// applies it at once and the player's machine shows it until the container
    /// covers it (`features.item_predicted_writes`; items-1, R12.4).
    pub item_predicted_writes: bool,
    /// Items offer traits on their stacks: `plugin-item-calls`,
    /// `calls.call-on-item` (`features.item_offers`; items-1, R12.5).
    pub item_offers: bool,
    /// A data kind's field may be a `Script`, keyed by its writer when that is not
    /// the kind's mod, and `calls.call-script` calls a function a dependent's data
    /// names (`features.script_calls`; Q1, the owner's decision of 2026-12-05).
    pub script_calls: bool,
    /// The engine refuses a search past its 4,096 instead of cutting it, and says
    /// a tick's limits as `other("tick-limit")`, not `too-large`
    /// (`features.tick_limit_refused`; engine D01 + D44).
    pub tick_limit_refused: bool,
    /// `Entity.equipped`'s and `Entity.unequipped`'s bits in the entity channel's
    /// kinds: what an item scope hears (0 on an engine without them).
    pub equipped_bit: u32,
    pub unequipped_bit: u32,
    /// `EntityEvent::Interacted`'s variant index in the `entity-events` payload.
    pub interacted_variant: u32,
    /// `HostEvent::Entity`'s variant index in the `host-events` payload: how a
    /// declared handler receives an entity event.
    pub entity_record_variant: u32,
    /// The `InteractKind`s that are a use: a press, and a hold that completed.
    pub use_kinds: Vec<u32>,
    /// The text payload's type (`LocalizedText`), and the key whose single `text`
    /// argument is shown as written in every language.
    pub text_type: String,
    pub plain_key: String,
    /// Each binding of the prelude, by id.
    pub lowerings: BTreeMap<BindingId, Lowering>,
    /// The prelude's `use` event.
    pub use_event: BindingId,
    /// The prelude's `touch` event, with its entity-channel bit and its
    /// `EntityEvent::Touched` variant, and `TouchKind::Started`'s index.
    pub touch_event: Option<(BindingId, u32, u32, u32)>,
    /// The prelude's `given` event [H6, rung 12], with its entity-channel bit and
    /// its `EntityEvent::Given` variant.
    pub given_event: Option<(BindingId, u32, u32)>,
    /// The prelude's `picked_up` event [rung 13, spec 1.9], with its entity-channel
    /// bit and its `EntityEvent::PickedUp` variant.
    pub picked_up_event: Option<(BindingId, u32, u32)>,
    /// The prelude's `killed` event, heard on the killer's side (E3) [rung 13, spec
    /// 1.9], with its entity-channel bit and its `EntityEvent::Killed` variant.
    pub killed_event: Option<(BindingId, u32, u32)>,
    /// The prelude's `crafted`, `block_placed` and `block_broken` events, heard on
    /// the acting body [base-lib-4, E16]: each with its binding, its entity-channel
    /// bit and its `EntityEvent` variant.
    pub crafted_event: Option<(BindingId, u32, u32)>,
    pub block_placed_event: Option<(BindingId, u32, u32)>,
    pub block_broken_event: Option<(BindingId, u32, u32)>,
    /// The prelude's `zone_entered` and `zone_left` events, heard on the entity that
    /// came into or went out of a trigger volume the engine watches (Patina 1.0 item
    /// 657): each with its binding, its entity-channel bit and its `EntityEvent`
    /// variant. None on an engine without `zone_happenings`.
    pub zone_entered_event: Option<(BindingId, u32, u32)>,
    pub zone_left_event: Option<(BindingId, u32, u32)>,
    /// The prelude's `Vitals` events (`died`, `damaged`, `healed`), heard on the
    /// entity they happened to [base-lib-2]: each with its binding, its
    /// entity-channel bit and its `EntityEvent` variant.
    pub vitals_events: Vec<(crate::glue::Vital, BindingId, u32, u32)>,
    /// `on settings_changed`: its binding, its entity-channel bit and its
    /// `EntityEvent::SettingsChanged` variant [dec:71-76].
    pub settings_changed_event: Option<(BindingId, u32, u32)>,
    /// `on brain.activity_changed` and `on brain.target_changed` [H6;
    /// creatures-1]: each its binding, its entity-channel bit and its
    /// `EntityEvent` variant.
    pub activity_changed_event: Option<(BindingId, u32, u32)>,
    pub target_changed_event: Option<(BindingId, u32, u32)>,
    /// A `sync` event a player's machine heard (`HostEvent::SyncedEvent`, client
    /// side): its host-channel bit and its variant [C9].
    pub synced_event: Option<(u32, u32)>,
    /// `HostEvent::ScriptEvent`'s variant index and its kind bit: how a declared
    /// handler hears the mod's own events.
    pub script_event: Option<u32>,
    /// `HostEvent::ScriptEventSummed`'s variant index, which is its bit (31): a
    /// tick's summed raises of one event on one entity, as one record [rung 13,
    /// E4].
    pub script_event_summed: Option<u32>,
    /// `HostEvent::TraitEvent`'s variant index and the host bit a handler declares
    /// to hear it (`Entity.trait_event` in `host.json`): a trait's event raised for
    /// mods that offer the trait [X3; crossmod-1 E1]. Its own bit, 32, on an engine
    /// with `host_kinds_wide`; the script events' bit before it, which also hands
    /// over a trait's events.
    pub trait_event: Option<(u32, u32)>,
    /// A component's `on catch_up`: its binding, the host bit a handler declares to
    /// hear it (`Entity.catch_up`, 33) and `HostEvent::ComponentCatchUps`' variant
    /// [B5; catchup-countdown]. `None` on an engine without it.
    pub component_catch_up: Option<(BindingId, u32, u32)>,
    /// `HostEvent::Request`'s variant index and its kind bit: how a declared
    /// handler hears a client's request [A7].
    pub request_event: Option<u32>,
    /// The host-channel bits a block system declares, by what its blocks hear:
    /// `Block.event` (a use, a placing, a breaking, a neighbour's change),
    /// `timer_runs`, `catch_ups` and `script_event`, from the bundle; `None` from
    /// an engine with no block events [B3, B4, B5; reach-1].
    pub block_bits: Option<BlockBits>,
    /// Block-timer guards (feature `block_timer_guards`): `Block.timer_held`'s
    /// host bit and `HostEvent::BlockTimerHeld`'s variant. A block timer whose
    /// code opens with a check of the world is then held in a world where the
    /// check is false (`block-ticks.pause-in`), and asked again when the engine
    /// says it would have run there. `None` on an engine without it.
    pub block_timer_held: Option<(u32, u32)>,
    /// `on screen_closed`: the prelude's event and `HostEvent::ScreenClosed`'s
    /// variant [C5; items-screens-1].
    pub screen_closed: Option<(BindingId, u32)>,
    /// Each asset type's registry (`sound` → `manifold-audio:sound-event`).
    pub asset_registries: BTreeMap<String, String>,
    /// The asset kinds only the server can resolve: predicted code outside
    /// `server { }` must not ask the host for the key of one. Every kind with a
    /// registry that the host's `assets_predicted` does not mark as known to the
    /// player's machine too, so all of them for a host without the table.
    pub server_assets: std::collections::BTreeSet<String>,
    /// Whether the host said which kinds are which (`assets_predicted`): only then
    /// does the checker refuse reading a server-only kind's setting outside a block.
    pub assets_told: bool,
    /// The world events the prelude names (`player_joined`): each binding's
    /// `HostEvent` variant index and kind bit.
    pub world_events: BTreeMap<BindingId, (u32, u32)>,
    /// The variants of [`Self::world_events`] that are a team's (`Team.joined`,
    /// `Team.left`): the team, then the player by their lasting id, heard on the
    /// carrier of the player's realm [Q4; rung 13].
    pub team_events: std::collections::BTreeSet<u32>,
    /// The prelude's `load` event: a component's paused call was lost
    /// (`tasks.take-lost`) [M4].
    pub load_event: Option<BindingId>,
    /// The prelude's `press` and `release` events [P1].
    pub press_event: Option<BindingId>,
    pub release_event: Option<BindingId>,
    /// The prelude's `entity.motion.ended` event [P4].
    pub motion_ended_event: Option<BindingId>,
    /// What predicted code may do with each binding, from the host description's
    /// `predicted` column (and, for what the backend makes in the guest, from what
    /// it calls) [P3].
    pub predicted: BTreeMap<BindingId, Predicted>,
    /// Whether code that computes only (a brain's score, condition or target)
    /// may call each binding: the host admits what it calls in `read` mode [H3].
    pub reads: BTreeMap<BindingId, bool>,
    /// The bindings whose targets the prelude names but this backend doesn't
    /// build yet: unavailable where they are used, as a member with no target.
    pub pending: Vec<BindingId>,
    /// Whether client code may call each binding: a host member the host answers
    /// on a player's machine (`sides` `client` or `both`), what the guest computes,
    /// and what the backend makes for client code (drawing, sockets) [P6; rung 14].
    pub client: BTreeMap<BindingId, bool>,
    /// The host's kinds of data, as its description lists them (`Data.entries`,
    /// `Data.revision`, feature `data_kinds`): none for a host without them
    /// [Q2; rung 13, E1].
    pub data_kinds: Option<DataFns>,
    /// The host finds one player directly, by body, lasting id or connection
    /// (`entity.player-of`, `player-by-id`, `player-by-peer`, feature
    /// `player_lookup`, E13). Without it, a player is found in `entity.players`'
    /// list of everyone connected [rung 13].
    pub player_lookup: bool,
    /// The engine runs a call on another entity in `read` mode, its callee in
    /// `read` mode too (`Entity.call_on` admitted in `read`, creatures-1's E3): a
    /// brain's score may call another mod's function that computes only.
    pub calls_in_read: bool,
    /// The host wakes a task paused with `changed` watches for a change to a
    /// watched script part made at or after the tick it paused in (feature
    /// `task_watch_same_tick`, lang-core-3's E2): a `wait until` over its
    /// component's state is then rechecked only when that state changes [I5].
    pub task_watch_same_tick: bool,
    /// The host wakes a task on an event about an entity (`tasks.pause-on`,
    /// feature `task_event_waits`, lang-core-3's E1): `wait mover.arrived` and an
    /// event arm of `wait first` [I4c].
    pub task_event_waits: bool,
}

/// The host-channel bits of the block events a block system hears
/// ([`Resolved::block_bits`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockBits {
    /// `Block.event`: placed, broken, a neighbour changed or used, in one record.
    pub event: u32,
    /// `Block.timer_runs`: a timer's due cells, by their whole ids.
    pub timer_runs: u32,
    /// `Block.catch_ups`: a catch-up's cells, by their whole ids.
    pub catch_ups: u32,
    /// `Block.script_event`: an event a mod raised on a cell.
    pub script_event: u32,
}

/// The functions behind a mod's kinds of data ([`Resolved::data_kinds`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataFns {
    /// `Data.entries`: every entry of a kind, as (key, canonical bytes).
    pub entries: (String, String),
    /// `Data.revision`: a number that changes whenever the kind does.
    pub revision: (String, String),
}

/// What the compiled code of rung 12's creature members calls ([`crate::creature`]):
/// each `guest:` target and the host function behind it, by which code that
/// computes only may call it or not [H3]. (`Brain.recall`, `remember` and
/// `forget` name the host's members themselves.)
const CREATURE_CALLS: &[(&str, &str)] = &[
    ("guest:drop.kind", "manifold:item/amounts#read-drop"),
    ("guest:drop.count", "manifold:item/amounts#read-drop"),
    ("guest:drop.dropped_by", "manifold:item/amounts#read-drop"),
    ("guest:carrier.held", "manifold:entity/brain#carried"),
    ("guest:carrier.take", "manifold:item/amounts#take-carried"),
    ("guest:carrier.drop", "manifold:entity/brain#put-down"),
    ("guest:container.put", "manifold:item/amounts#place"),
    ("guest:container.put_or_drop", "manifold:item/amounts#place"),
    ("guest:face", "manifold:entity/entity#submit"),
    ("guest:play", "manifold:entity/model-pose#play"),
];

/// Editor code's targets [E1 to E5; rung 16]: what a brush or a gizmo reads. The
/// rest of [`EDITOR_TARGETS`] change something (the stroke, a setting, the frame).
const EDITOR_READS: &[&str] = &[
    "guest:block.has_trait",
    "guest:area.scatter",
    "guest:area.cells",
    "guest:area.contains",
    "guest:world.surface_at",
    "guest:edit",
    "guest:edit.get",
    "guest:part.position",
    "guest:handle",
    "guest:handle.arc",
    "guest:handle.arrow",
    "guest:handle.point",
    "guest:handle.box",
    "guest:vec.up",
    "guest:vec.down",
    "guest:vec.north",
    "guest:vec.south",
    "guest:vec.east",
    "guest:vec.west",
];

/// Every target of the prelude's editor code [E1 to E5; rungs 16, 18]. A brush's and a
/// gizmo's members lower in its own code ([`EditorMember`]; `brushes`, `gizmos`), and
/// the directions as places the compiled code works out (`patina_ir::lower::Pure`).
pub const EDITOR_TARGETS: &[&str] = &[
    "guest:block.has_trait",
    "guest:area.scatter",
    "guest:area.cells",
    "guest:area.contains",
    "guest:world.surface_at",
    "guest:edit",
    "guest:edit.set",
    "guest:edit.place",
    "guest:edit.clear",
    "guest:edit.get",
    "guest:part.position",
    "guest:draw.label",
    "guest:handle",
    "guest:handle.arc",
    "guest:handle.arrow",
    "guest:handle.point",
    "guest:handle.box",
    "guest:handle.drag",
    "guest:vec.up",
    "guest:vec.down",
    "guest:vec.north",
    "guest:vec.south",
    "guest:vec.east",
    "guest:vec.west",
];

/// Whether code that computes only may call what the compiled code makes for a
/// `guest:` target [H3]: it counts as the host functions it calls, and `read_mode`
/// says whether the host admits one in `read` mode. A target this table doesn't
/// know counts as a change.
fn guest_reads(target: &str, read_mode: &dyn Fn(&str) -> bool) -> bool {
    match target {
        // Worked out by the compiled code, or a value the run already has: a
        // handle, its own entity, the press's aim.
        "guest:world"
        | "guest:experience"
        | "guest:realm"
        | "guest:data"
        | "guest:aim"
        | "guest:hit.point"
        | "guest:hit.entity"
        | "guest:hit.distance"
        | "guest:hit.normal"
        | "guest:hit.block"
        | "guest:hit.region"
        | "guest:model"
        | "guest:motion"
        | "guest:part"
        | "guest:inventory"
        | "guest:world.carrier"
        | "guest:path.follower"
        | "guest:vitals"
        | "guest:brain"
        | "guest:carrier"
        | "guest:stack.kind"
        | "guest:stack.count"
        | "guest:player.id"
        | "guest:block.position"
        | "guest:block.inventory"
        | "guest:item.count"
        | "guest:item.kind"
        | "guest:item.slot"
        | "guest:item.id"
        | "guest:entity.pending"
        | "guest:input"
        | "guest:player.input"
        | "guest:tags"
        | "guest:movement" => true,
        "guest:item.cooldown_ready" => read_mode("manifold:entity/predicted#cooldown-ready-of"),
        "guest:input.held" => read_mode("manifold:entity/entity#input-held"),
        // A tag's question: the server's, or a press's [P3; tags-and-cues].
        "guest:tags.contains" => {
            read_mode("manifold:entity/entity#has-tag")
                && read_mode("manifold:entity/predicted#has-tag")
        }
        "guest:input.value" => read_mode("manifold:entity/entity#input-value"),
        "guest:world.players" => read_mode("manifold:entity/entity#players-in"),
        "guest:position"
        | "guest:entity.world_place"
        | "guest:placed.position"
        | "guest:owner"
        | "guest:player.online" => read_mode("manifold:entity/entity#read-entities"),
        "guest:now" | "guest:clock.is_night" | "guest:clock.now" => {
            read_mode("manifold:world/world-time#now-ms")
        }
        t if crate::worlds::WorldsCall::of_target(t).is_some() => {
            crate::worlds::WorldsCall::of_target(t)
                .expect("one of the worlds' calls")
                .reads(read_mode)
        }
        "guest:player.realm" => {
            read_mode("manifold:world/world-spaces#realm-of-player")
                && read_mode("manifold:world/world-spaces#scope-carrier")
        }
        "guest:entity.players" => {
            read_mode("manifold:entity/teams#members")
                && read_mode("manifold:entity/entity#players")
        }
        "guest:inventory.count" => {
            read_mode("manifold:item/containers#containers-of")
                && read_mode("manifold:item/containers#count")
        }
        "guest:path.progress" => read_mode("manifold:entity/brain#path-progress"),
        "guest:player.walk_speed" | "guest:player.sprint_speed" | "guest:player.sneak_speed" => {
            read_mode("manifold:entity/player-body#body-speeds")
        }
        "guest:entity.path" => read_mode("manifold:entity/entity#offering-on"),
        "guest:path.points" => read_mode("manifold:entity/brain#path-points"),
        // Editor code's [E1 to E5; rung 16]: what a stroke covered and the world
        // before it, and what a gizmo reads, are worked out from the call's own
        // input; the stroke's edits, a handle's drag and a label are changes.
        t if EDITOR_READS.contains(&t) => true,
        "guest:item.name"
        | "guest:inventory.room_for"
        | "guest:timer.runs"
        | "guest:timer.starts"
        | "guest:block.near"
        | "guest:world.block_at"
        | "guest:world.count"
        | "guest:world.find"
        | "guest:world.block_as"
        | "guest:world.is_empty" => true,
        "guest:world.can_edit" => read_mode("manifold:world/world-edit#may-edit"),
        "guest:clock.day" | "guest:clock.day_length" => {
            read_mode("manifold:world/world-time#day-of")
        }
        "guest:player.may" => read_mode("manifold:perms/permissions#has"),
        "guest:player.is_admin" => read_mode("manifold:perms/permissions#level"),
        "guest:player.limit" => read_mode("manifold:perms/permissions#limit"),
        "guest:world.trace" => read_mode("manifold:entity/entity#trace"),
        "guest:screen.is_open" => read_mode("manifold:ui/screens#is-open"),
        t => CREATURE_CALLS
            .iter()
            .find(|(p, _)| *p == t)
            .is_some_and(|(_, f)| read_mode(f)),
    }
}

/// Which op of the gameplay pipeline a [`Lowering::Gameplay`] submits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gameplay {
    /// `entity.damage(amount, kind:, by:)`: `EntityOp::DealDamage`; with a
    /// `region:`, `EntityOp::DealHit` [P5; owner-hits].
    Damage,
    /// `entity.heal(amount, by:)`: `EntityOp::Heal`.
    Heal,
    /// `entity.apply_effect(effect, for:, by:)`: `EntityOp::ApplyEffect`, or
    /// `ApplyEffectFor` with a time.
    Effect,
    /// `entity.remove_effect(effect)`: `EntityOp::RemoveEffect`, every instance of
    /// the effect the entity has, ended now [reach: bulk-14's E9].
    RemoveEffect,
}

/// What a gameplay op's glue writes, every number the bundle's [reach-1].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GameplayOp {
    pub what: Gameplay,
    /// The op's `EntityOp` variant.
    pub op: u32,
    /// `ApplyEffectFor`'s variant, for an effect given a time (0 otherwise).
    pub timed: u32,
    /// `Target::Entity`: the entity, by its handle.
    pub target_entity: u32,
    /// `Target::Stable`: who did it, by lasting id, resolved when the op applies.
    pub target_stable: u32,
    /// The registry the op's asset is looked up in (`manifold:damage-type`,
    /// `manifold:effect`); empty for healing, which names none.
    pub registry: String,
    /// `world-time.tick-rate`, for an effect's time in ticks.
    pub tick_rate: (String, String),
    /// `EntityOp::DealHit`'s variant, for damage given a region (an exact hit, the
    /// engine's `Entity.hit`): `DealDamage`'s fields, then the region's key. None for
    /// the other ops, and on an engine without it [P5; owner-hits].
    pub exact: Option<u32>,
}

/// The gameplay op `target` (`Entity.damage`, `heal`, `apply_effect`) submits,
/// after checking the engine writes its record as this backend does: its fields,
/// in order, and the ones written as raw bytes of the type written [reach-1].
fn gameplay_op(bundle: &HostBundle, target: &str, version: &str) -> Result<GameplayOp, String> {
    use patina_host::schema::{Prim, Ty as S};
    let d = &bundle.description;
    let s = &bundle.schemas;
    let (what, member, record, asset) = match target {
        "Entity.damage" => (
            Gameplay::Damage,
            "damage",
            "DealDamage",
            Some("damage_type"),
        ),
        "Entity.heal" => (Gameplay::Heal, "heal", "Heal", None),
        "Entity.apply_effect" => (
            Gameplay::Effect,
            "apply_effect",
            "ApplyEffect",
            Some("effect"),
        ),
        "Entity.remove_effect" => (
            Gameplay::RemoveEffect,
            "remove_effect",
            "RemoveEffect",
            Some("effect"),
        ),
        other => return Err(format!("`{other}` is no gameplay op")),
    };
    let m = d.member("Entity", member)?;
    if m.record != format!("EntityOp::{record}") {
        return Err(format!(
            "`Entity.{member}` is `{}`, not `EntityOp::{record}`",
            m.record
        ));
    }
    // The checks before submitting: without them a refused op couldn't fail at
    // the call.
    d.member("Entity", "check_ops")?;
    let target_ty = S::Ref("Target".into());
    let by_ty = S::Option(Box::new(target_ty.clone()));
    let want = |name: &str, fields: &[(&str, S)]| -> Result<(), String> {
        let have = s.fields(name)?;
        let same = have.len() == fields.len()
            && have
                .iter()
                .zip(fields)
                .all(|(h, (n, t))| h.name == *n && h.ty == *t);
        if same {
            Ok(())
        } else {
            let have: Vec<String> = have
                .iter()
                .map(|f| format!("{}: {:?}", f.name, f.ty))
                .collect();
            Err(format!(
                "the engine's `{name}` is {have:?}, which this compiler does not write"
            ))
        }
    };
    let u32_ = S::Prim(Prim::U32);
    let f32_ = S::Prim(Prim::F32);
    match what {
        Gameplay::Damage => want(
            record,
            &[
                ("target", target_ty.clone()),
                ("attacker", by_ty.clone()),
                ("damage_type", u32_.clone()),
                ("amount", f32_.clone()),
            ],
        )?,
        Gameplay::Heal => want(
            record,
            &[
                ("target", target_ty.clone()),
                ("healer", by_ty.clone()),
                ("amount", f32_.clone()),
            ],
        )?,
        Gameplay::Effect => {
            let mut fields = vec![
                ("target", target_ty.clone()),
                ("effect", u32_.clone()),
                ("source", by_ty.clone()),
                ("level", S::Prim(Prim::U8)),
            ];
            want(record, &fields)?;
            fields.push(("ticks", u32_.clone()));
            want("ApplyEffectFor", &fields)?;
        } // A struct variant: its fields are the variant's own, not a record's.
        Gameplay::RemoveEffect => {
            let v = s.variant("EntityOp", record)?;
            let want_fields = [("target", target_ty.clone()), ("effect", u32_.clone())];
            let same = match &v.payload {
                patina_host::schema::Payload::Struct(fields) => {
                    fields.len() == want_fields.len()
                        && fields
                            .iter()
                            .zip(&want_fields)
                            .all(|(h, (n, t))| h.name == *n && h.ty == *t)
                }
                _ => false,
            };
            if !same {
                return Err(format!(
                    "the engine's `EntityOp::RemoveEffect` carries {:?}, not a target and an effect",
                    v.payload
                ));
            }
        }
    }
    let one_tuple = |variant: &str, inner: &str| -> Result<u32, String> {
        let v = s.variant("EntityOp", variant)?;
        match &v.payload {
            patina_host::schema::Payload::Tuple(t) if t == &[S::Ref(inner.into())] => Ok(v.index),
            other => Err(format!(
                "the engine's `EntityOp::{variant}` carries {other:?}, not `{inner}`"
            )),
        }
    };
    let registry = match asset {
        Some(a) => d
            .assets
            .get(a)
            .cloned()
            .ok_or_else(|| format!("this engine names no registry for `{a}` assets"))?,
        None => String::new(),
    };
    Ok(GameplayOp {
        what,
        op: match what {
            Gameplay::RemoveEffect => s.variant("EntityOp", record)?.index,
            _ => one_tuple(record, record)?,
        },
        timed: match what {
            Gameplay::Effect => one_tuple("ApplyEffectFor", "ApplyEffectFor")?,
            _ => 0,
        },
        target_entity: s.variant("Target", "Entity")?.index,
        target_stable: s.variant("Target", "Stable")?.index,
        registry,
        tick_rate: split_function("manifold:world/world-time#tick-rate", version)?,
        exact: match what {
            Gameplay::Damage => exact_hit(bundle)?,
            _ => None,
        },
    })
}

/// The engine's exact hit, `Entity.hit` (`EntityOp::DealHit`): its variant, after
/// checking it carries `DealDamage` and the region's key as this compiler writes
/// them. None on an engine without it (a mod that gives a region is refused there
/// when it is built) [P5; owner-hits].
fn exact_hit(bundle: &HostBundle) -> Result<Option<u32>, String> {
    use patina_host::schema::{Prim, Ty as S};
    let Ok(m) = bundle.description.member("Entity", "hit") else {
        return Ok(None);
    };
    if m.record != "EntityOp::DealHit" {
        return Err(format!(
            "`Entity.hit` is `{}`, not `EntityOp::DealHit`",
            m.record
        ));
    }
    let v = bundle.schemas.variant("EntityOp", "DealHit")?;
    if !matches!(&v.payload, patina_host::schema::Payload::Tuple(t) if t == &[S::Ref("DealHit".into())])
    {
        return Err(format!(
            "the engine's `EntityOp::DealHit` carries {:?}, not `DealHit`",
            v.payload
        ));
    }
    let have = bundle.schemas.fields("DealHit")?;
    let want = [
        ("damage", S::Ref("DealDamage".into())),
        ("region", S::Prim(Prim::String)),
    ];
    let same = have.len() == want.len()
        && have
            .iter()
            .zip(&want)
            .all(|(h, (n, t))| h.name == *n && h.ty == *t);
    if !same {
        return Err(format!(
            "the engine's `DealHit` is {:?}, which this compiler does not write",
            have.iter().map(|f| &f.name).collect::<Vec<_>>()
        ));
    }
    Ok(Some(v.index))
}

fn split_function(function: &str, version: &str) -> Result<(String, String), String> {
    let (iface, func) = function
        .split_once('#')
        .ok_or_else(|| format!("`{function}` names no function"))?;
    Ok((format!("{iface}@{version}"), func.to_string()))
}

/// `in_out` to `InOut`.
fn camel(case: &str) -> String {
    case.split('_')
        .map(|w| {
            let mut c = w.chars();
            c.next()
                .map(|f| f.to_ascii_uppercase().to_string() + c.as_str())
                .unwrap_or_default()
        })
        .collect()
}

pub fn resolve(bundle: &HostBundle, prelude: &HostPrelude) -> Result<Resolved, String> {
    let d = &bundle.description;
    let version = d.contract_version.clone();
    let use_event = prelude
        .event("use")
        .ok_or("the prelude has no `use` event")?;
    let target = use_event.target.as_deref().unwrap_or_default();
    let (kind, name) = target
        .split_once('.')
        .ok_or_else(|| format!("the `use` event names `{target}`, not a host event"))?;
    let interacted = d.event(kind, name)?;
    if interacted.channel != "entity" {
        return Err(format!(
            "`{target}` arrives on the {} channel; this backend expects entity",
            interacted.channel
        ));
    }
    let variant_name = interacted
        .payload
        .rsplit("::")
        .next()
        .unwrap_or(&interacted.payload)
        .to_string();
    let variant = bundle.schemas.variant("EntityEvent", &variant_name)?;
    // A declared handler takes entity events as `HostEvent::Entity` records
    // (script-host-access §1.1, as built); an engine without it has no declared
    // entity-event handlers.
    let entity_record_variant = bundle
        .schemas
        .variant("HostEvent", "Entity")
        .map_err(|e| format!("this engine takes no declared entity-event handlers: {e}"))?
        .index;
    let mut use_kinds = Vec::new();
    for kind in ["Used", "HoldCompleted"] {
        use_kinds.push(bundle.schemas.variant("InteractKind", kind)?.index);
    }
    // The text payload: a key and named arguments (`LocalizedText`), whose first
    // argument kind is plain text.
    bundle.schemas.fields("LocalizedText")?;
    bundle.schemas.variant("LocArg", "Str")?;

    let member_fn = |kind: &str, name: &str| -> Result<(String, String), String> {
        let m = d.member(kind, name)?;
        if m.sides != "server" {
            return Err(format!(
                "`{kind}.{name}` runs on {}; this backend expects the server",
                m.sides
            ));
        }
        split_function(&m.function, &version)
    };
    // A member's own function, wherever it runs (`both`, `client`).
    let any_fn = |kind: &str, name: &str| -> Result<(String, String), String> {
        split_function(&d.member(kind, name)?.function, &version)
    };
    let class = |s: &str| match s {
        "route" => Predicted::Route,
        "read" => Predicted::Read,
        _ => Predicted::Server,
    };
    let mut predicted = BTreeMap::new();
    let mut lowerings = BTreeMap::new();
    let mut reads = BTreeMap::new();
    let mut client = BTreeMap::new();
    let mut pending = Vec::new();
    // Whether the host admits a function in `read` mode [H3].
    let read_mode = |function: &str| {
        d.types
            .values()
            .flat_map(|k| k.members.values())
            .find(|m| m.function == function)
            .is_some_and(|m| m.call_modes.iter().any(|c| c == "read"))
    };
    for m in prelude.all_members() {
        // What code that computes only may call [H3]: a host member as the host
        // says, what the guest makes as what it calls; a draw from the world's
        // seed never (its answer depends on when it is asked), nor a member no
        // host builds.
        let r = match m.target.as_deref() {
            None => false,
            Some("guest:world.random_offset") => false,
            Some(t) if patina_ir::lower::Pure::of_target(t).is_some() => true,
            Some(t) if t.starts_with("guest:") => guest_reads(t, &read_mode),
            Some(t) => match t.split_once('.') {
                Some((kind, name)) => d
                    .member(kind, name)
                    .is_ok_and(|x| x.call_modes.iter().any(|c| c == "read")),
                None => false,
            },
        };
        reads.insert(m.id, r);
        // What client code may call [P6; rung 14]: the host's `sides` for a host
        // member; for what the guest makes, what computes alone and what the backend
        // makes for client code. Anything else the guest makes reaches the server's
        // world, and is the server's.
        let c = match m.target.as_deref() {
            None => false,
            Some(t) if ClientMember::of_target(t).is_some() => true,
            // A screen client code opens or closes on its own machine [P6], and whether
            // this machine has one open [decided under the owner's delegation, 2026-12-04].
            Some("guest:screen.open" | "guest:screen.close" | "guest:screen.is_open") => true,
            // A hit's parts: worked out from the hit itself, which in client code is
            // `camera.trace`'s [tier 1].
            Some("guest:hit.point" | "guest:hit.distance" | "guest:hit.entity") => true,
            // This machine's own input [P1, D5; client-team].
            Some(
                "guest:input" | "guest:player.input" | "guest:input.held" | "guest:input.value",
            ) => true,
            Some("guest:world.random_offset") => false,
            // Where an entity is drawn this frame [D2].
            Some("guest:position") => true,
            // What this machine's player may do, as the server last said [TIER-2 A2].
            Some("guest:player.may" | "guest:player.is_admin" | "guest:player.limit") => true,
            // Analytics events: the engine sends a client's to its server [TIER-2 A4].
            Some("guest:analytics" | "guest:analytics.emit") => true,
            // This machine's world, realm and experience, and their carriers [D3].
            Some(
                "guest:world"
                | "guest:realm"
                | "guest:experience"
                | "guest:world.carrier"
                | "guest:realm.carrier"
                | "guest:experience.carrier",
            ) => true,
            // Real time, where the host answers `world-time.now-ms` on a player's
            // machine too: that machine's clock [P6; the owner's decision,
            // 2026-12-05].
            Some("guest:now") => d
                .member("World", "now")
                .is_ok_and(|x| x.sides == "client" || x.sides == "both"),
            Some(t) if patina_ir::lower::Pure::of_target(t).is_some() => true,
            Some(t) if t.starts_with("guest:") => false,
            Some(t) => match t.split_once('.') {
                Some((kind, name)) => d
                    .member(kind, name)
                    .is_ok_and(|x| x.sides == "client" || x.sides == "both"),
                None => false,
            },
        };
        client.insert(m.id, c);
        // What predicted code may do with it [P3]: the host's word for a host
        // member (the engine keeps that word honest: a function only the server
        // answers is `server`); for what the guest makes, what it reaches.
        let p = match m.target.as_deref() {
            Some(
                "guest:world"
                | "guest:experience"
                | "guest:realm"
                | "guest:aim"
                | "guest:hit.point"
                | "guest:hit.entity"
                | "guest:hit.distance"
                // Both machines trace the same blocks [P5].
                | "guest:hit.normal"
                | "guest:hit.block"
                // Both machines name the region by its key [the owner's decision 6].
                | "guest:hit.region"
                | "guest:model"
                | "guest:motion"
                | "guest:part"
                | "guest:input"
                | "guest:player.input"
                | "guest:tags"
                // A body's movement settings are the body [P4].
                | "guest:movement"
                // The run's stack: the presser's machine has its record too
                // [items-1, I-E5].
                | "guest:item"
                | "guest:item.count"
                | "guest:item.kind"
                | "guest:item.slot"
                | "guest:item.id",
            ) => Predicted::Read,
            // The presser's own body's tags, as both machines have them, and changed
            // through the press's reaction [P3; tags-and-cues].
            Some("guest:tags.contains") => d
                .predicted_of("manifold:entity/predicted#has-tag")
                .map_or(Predicted::Server, class),
            Some("guest:tags.add" | "guest:tags.remove") => d
                .predicted_of("manifold:entity/predicted#set-tag")
                .map_or(Predicted::Server, class),
            // The presser's own body's input, as both machines played it.
            Some("guest:input.held") => d
                .predicted_of("manifold:entity/entity#input-held")
                .map_or(Predicted::Server, class),
            Some("guest:input.value") => d
                .predicted_of("manifold:entity/entity#input-value")
                .map_or(Predicted::Server, class),
            // The item's cooldown is its holder's, as the host says a body's is.
            Some("guest:item.cooldown_ready") => d
                .member("Reaction", "cooldown_ready_of")
                .map_or(Predicted::Server, |x| class(&x.predicted)),
            Some("guest:item.start_cooldown") => d
                .member("Reaction", "start_cooldown_of")
                .map_or(Predicted::Server, |x| class(&x.predicted)),
            Some(t)
                if patina_ir::lower::Pure::of_target(t).is_some()
                    && t != "guest:world.random_offset" =>
            {
                Predicted::Read
            }
            // What the compiler makes itself is as safe as the host function it
            // calls: listing the world's players asks the server.
            Some("guest:world.players") => d
                .predicted_of("manifold:entity/entity#players-in")
                .map_or(Predicted::Server, class),
            // Where an entity is, is the server's to say unless the host says its
            // rows are the same on the player's machine.
            Some("guest:position") => d
                .predicted_of("manifold:entity/entity#read-entities")
                .map_or(Predicted::Server, class),
            Some(t) => match t.split_once('.') {
                Some((kind, name)) if !t.starts_with("guest:") => d
                    .member(kind, name)
                    .map_or(Predicted::Server, |x| class(&x.predicted)),
                _ => Predicted::Server,
            },
            None => Predicted::Server,
        };
        predicted.insert(m.id, p);
        let lowering = match m.target.as_deref() {
            None => Lowering::Missing,
            // A creature's member [H6].
            Some(t) if crate::creature::Member::of_target(t).is_some() => {
                Lowering::Creature(crate::creature::Member::of_target(t).expect("a member"))
            }
            // A creature's brain and carry are the entity that has them.
            Some("guest:brain" | "guest:carrier") => Lowering::Model,
            Some(
                "guest:world" | "guest:data" | "guest:edit" | "guest:experience" | "guest:realm",
            ) => Lowering::Unit,
            Some(t) if crate::worlds::WorldsCall::of_target(t).is_some() => Lowering::Worlds(
                crate::worlds::WorldsCall::of_target(t).expect("one of the worlds' calls"),
            ),
            Some("guest:world.players") => Lowering::WorldPlayers,
            Some(t @ ("guest:world.tell" | "guest:team.tell" | "Player.tell")) => {
                let (iface, func) = member_fn("Player", "tell")?;
                let styles = prelude
                    .enums
                    .iter()
                    .find(|e| e.name == "Style")
                    .ok_or("the prelude has no `Style`")?
                    .cases
                    .clone();
                let to = match t {
                    "guest:world.tell" => crate::tasks::TellTo::World,
                    "guest:team.tell" => crate::tasks::TellTo::Team,
                    _ => crate::tasks::TellTo::Player,
                };
                Lowering::Tell {
                    iface,
                    func,
                    styles,
                    to,
                }
            }
            Some("guest:position") => Lowering::Position,
            Some("guest:entity.world_place") => Lowering::WorldPlace,
            Some("guest:task.cancel") => Lowering::TaskCancel,
            Some("guest:aim") => Lowering::Aim,
            Some("Player.aim") => Lowering::EntityWithin {
                func: member_fn("Player", "aim")?,
            },
            Some("World.trace") => Lowering::Trace {
                func: member_fn("World", "trace")?,
            },
            Some("guest:hit.point") => Lowering::HitPoint,
            Some("guest:hit.entity") => Lowering::HitEntity,
            Some("guest:hit.distance") => Lowering::HitDistance,
            Some("guest:hit.normal") => Lowering::HitNormal,
            Some("guest:hit.block") => Lowering::HitBlock,
            Some("guest:hit.region") => Lowering::HitRegion,
            Some("Client.play_sound") => Lowering::PlayCue {
                local: any_fn("Client", "play_sound")?,
                emit: member_fn("Entity", "play_sound")?,
            },
            Some("Reaction.cooldown_ready_of") => Lowering::CooldownReady {
                func: any_fn("Reaction", "cooldown_ready_of")?,
            },
            Some("Reaction.start_cooldown_of") => Lowering::StartCooldown {
                func: any_fn("Reaction", "start_cooldown_of")?,
                tick_rate: split_function("manifold:world/world-time#tick-rate", &version)?,
            },
            Some("Reaction.item_cooldown_ready_of") => Lowering::EntityItemCooldownReady {
                func: any_fn("Reaction", "item_cooldown_ready_of")?,
            },
            Some("Reaction.start_item_cooldown_of") => Lowering::EntityStartItemCooldown {
                func: any_fn("Reaction", "start_item_cooldown_of")?,
                tick_rate: split_function("manifold:world/world-time#tick-rate", &version)?,
            },
            Some("guest:motion") => Lowering::Model,
            Some("Entity.start_motion") => Lowering::StartMotion {
                start: member_fn("Entity", "start_motion")?,
                released: member_fn("Entity", "start_motion_until_released")?,
                tick_rate: split_function("manifold:world/world-time#tick-rate", &version)?,
            },
            Some("Entity.stop_motion") => Lowering::StopMotion {
                func: member_fn("Entity", "stop_motion")?,
            },
            Some("Entity.make_noise") => Lowering::MakeNoise {
                func: member_fn("Entity", "make_noise")?,
            },
            Some("guest:now") => Lowering::NowMs {
                func: split_function("manifold:world/world-time#now-ms", &version)?,
            },
            Some("guest:player.online") => Lowering::PlayerOnline,
            Some("guest:player.id") => Lowering::PlayerId,
            Some("guest:stack.kind") => Lowering::StackKind,
            Some("guest:stack.count") => Lowering::StackCount,
            Some("guest:item.name") => Lowering::ItemName,
            Some("guest:inventory.take") => Lowering::ItemTake,
            Some("guest:inventory.room_for") => Lowering::ItemRoom,
            Some("guest:inventory.give") => Lowering::ItemGive,
            Some("guest:block.inventory") => Lowering::BlockInventory,
            Some("guest:inventory.drop_all") => Lowering::InventoryDropAll,
            Some("guest:timer.runs") => Lowering::TimerRuns,
            Some("guest:timer.starts") => Lowering::TimerStarts,
            Some("guest:placed.position") => Lowering::PlacedPosition,
            Some("guest:spawn") => Lowering::Spawn,
            Some("guest:entity.pending") => Lowering::Pending,
            Some("guest:owner") => Lowering::Owner,
            Some("guest:world.carrier") => Lowering::WorldCarrier,
            Some("Player.team_of") => Lowering::TeamOf,
            Some("Player.teams_of_kind") => Lowering::TeamsOfKind,
            Some("Team.join") => Lowering::TeamJoin,
            Some("Team.leave") => Lowering::TeamLeave,
            Some("Team.disband") => Lowering::TeamDisband,
            Some("Team.create") => Lowering::TeamCreate,
            // An entity's input is the entity; a player's, their body [client-team].
            Some("guest:input") => Lowering::Model,
            Some("guest:player.input") => Lowering::Inventory,
            Some("guest:input.held") => Lowering::Input {
                value: false,
                func: member_fn("Entity", "input_held")?,
            },
            Some("guest:input.value") => Lowering::Input {
                value: true,
                func: member_fn("Entity", "input_value")?,
            },
            Some("Entity.area") => Lowering::ZoneArea {
                read: member_fn("Entity", "area")?,
            },
            Some("Entity.stat") => {
                let read = member_fn("Entity", "stat")?;
                Lowering::Stat {
                    id: (read.0.clone(), "stat-id".to_string()),
                    read,
                }
            }
            Some("guest:player.realm") => Lowering::PlayerRealm,
            Some("guest:entity.players") => Lowering::EntityPlayers,
            // A follower is the entity that has it.
            Some("guest:path.follower") => Lowering::Model,
            Some("guest:vitals") => Lowering::Model,
            Some("guest:path.follow") => Lowering::PathFollow,
            Some("guest:path.progress") => Lowering::PathProgress,
            Some("guest:path.pause") => Lowering::PathPause,
            Some("guest:player.teleport") => Lowering::PlayerTeleport,
            Some("guest:player.walk_speed") => Lowering::PlayerSpeeds(0),
            Some("guest:player.sprint_speed") => Lowering::PlayerSpeeds(1),
            Some("guest:player.sneak_speed") => Lowering::PlayerSpeeds(2),
            // A body's movement settings are the body; its gravity is the engine's
            // gravity scale [P4's second lever].
            Some("guest:movement") => Lowering::Model,
            Some("Entity.movement_gravity") => Lowering::MovementGravity,
            Some("Entity.set_movement_gravity") => Lowering::SetMovementGravity,
            Some("guest:entity.path") => Lowering::EntityPath,
            Some("guest:path.points") => Lowering::PathPoints,
            Some("guest:inventory") => Lowering::Inventory,
            Some(t) if patina_ir::lower::Pure::of_target(t).is_some() => Lowering::Lowered,
            Some("guest:block.position") => Lowering::BlockPosition,
            Some("guest:item.count") => Lowering::ItemCount,
            Some("guest:item.kind") => Lowering::ItemKindKey,
            Some("guest:item.slot") => Lowering::ItemSlot,
            Some("guest:item.id") => Lowering::ItemId,
            Some("guest:item.cooldown_ready") => Lowering::ItemCooldownReady {
                func: any_fn("Reaction", "cooldown_ready_of")?,
            },
            Some("guest:item.start_cooldown") => Lowering::ItemStartCooldown {
                func: any_fn("Reaction", "start_cooldown_of")?,
                tick_rate: split_function("manifold:world/world-time#tick-rate", &version)?,
            },
            Some("guest:block.near") => Lowering::BlockNear,
            Some("guest:world.block_at") => Lowering::BlockAt,
            Some(t) if crate::perms::PermCall::of_target(t).is_some() => {
                Lowering::Perm(crate::perms::PermCall::of_target(t).expect("a call"))
            }
            Some("guest:clock.day") => Lowering::ClockDay,
            Some("guest:clock.day_length") => Lowering::ClockDayLength,
            Some("guest:clock.set") => Lowering::ClockSet,
            Some("guest:world.protect") => Lowering::Protect(false),
            Some("guest:world.unprotect") => Lowering::Protect(true),
            Some("guest:analytics") => Lowering::Analytics(false),
            Some("guest:analytics.emit") => Lowering::Analytics(true),
            Some("guest:world.count") => Lowering::AreaScan(false),
            Some("guest:world.find") => Lowering::AreaScan(true),
            Some("guest:world.is_empty") => Lowering::IsEmpty,
            Some("guest:world.set_block") => Lowering::SetBlock,
            Some("guest:world.can_edit") => Lowering::CanEdit,
            Some("guest:world.break_block") => Lowering::BreakBlock,
            Some("guest:world.drop") => Lowering::WorldDrop,
            Some(t) if crate::screens::ScreenCall::of_target(t).is_some() => {
                Lowering::Screen(crate::screens::ScreenCall::of_target(t).expect("a call"))
            }
            Some("guest:world.trace") => Lowering::WorldTrace {
                func: member_fn("World", "trace")?,
            },
            Some("guest:world.block_as") => Lowering::BlockAs,
            Some("guest:clock.is_night") => Lowering::IsNight,
            Some("guest:clock.now") => Lowering::ClockNow,
            Some("guest:stack.mint") => Lowering::StackMint,
            Some("guest:player.receive") => Lowering::PlayerReceive,
            Some("guest:stack.burn") => Lowering::StackBurn,
            Some("guest:loot.roll") => Lowering::LootRoll,
            // Only waited (`wait world.fill(…)`): the wait's site calls it [world-fill].
            Some("guest:world.fill" | "guest:world.replace" | "guest:edit.revert") => {
                Lowering::Lowered
            }
            Some("guest:model") => Lowering::Model,
            Some("guest:part") => Lowering::Part,
            Some("Inventory.count") => Lowering::InventoryHas {
                containers_of: member_fn("Inventory", "of")?,
                count: member_fn("Inventory", "count")?,
                sum: false,
            },
            Some("guest:inventory.count") => Lowering::InventoryHas {
                containers_of: member_fn("Inventory", "of")?,
                count: member_fn("Inventory", "count")?,
                sum: true,
            },
            Some("Entity.play_sound") => Lowering::PlaySound {
                emit: member_fn("Entity", "play_sound")?,
            },
            Some("Entity.has_tag") => Lowering::HasTag {
                func: member_fn("Entity", "has_tag")?,
            },
            // An entity's tags are the entity [P3; tags-and-cues].
            Some("guest:tags") => Lowering::Model,
            Some("guest:tags.contains") => Lowering::TagsContains {
                has: member_fn("Entity", "has_tag")?,
                pred: any_fn("Reaction", "has_tag")?,
            },
            Some(t @ ("guest:tags.add" | "guest:tags.remove")) => Lowering::TagsSet {
                on: t == "guest:tags.add",
                func: any_fn("Reaction", "set_tag")?,
            },
            Some("Entity.despawn") => {
                let m = d.member("Entity", "despawn")?;
                if m.record != "EntityOp::Despawn" {
                    return Err(format!(
                        "`Entity.despawn` is `{}`, not a despawn op",
                        m.record
                    ));
                }
                // The checks before submitting: an engine without them cannot fail
                // a refused op at the call.
                d.member("Entity", "check_ops")?;
                Lowering::Despawn {
                    op: bundle.schemas.variant("EntityOp", "Despawn")?.index,
                    target_entity: bundle.schemas.variant("Target", "Entity")?.index,
                }
            }
            // The gameplay pipeline's ops [reach-1].
            Some(
                t @ ("Entity.damage"
                | "Entity.heal"
                | "Entity.apply_effect"
                | "Entity.remove_effect"),
            ) => Lowering::Gameplay(gameplay_op(bundle, t, &version)?),
            Some("guest:part.turn") => {
                let ease_enum = prelude
                    .enums
                    .iter()
                    .find(|e| e.name == "Ease")
                    .ok_or("the prelude has no `Ease`")?;
                let mut eases = Vec::new();
                for case in &ease_enum.cases {
                    eases.push(bundle.schemas.variant("PartEase", &camel(case))?.index);
                }
                Lowering::TurnPart {
                    submit: split_function("manifold:entity/entity#submit", &version)?,
                    tick_rate: split_function("manifold:world/world-time#tick-rate", &version)?,
                    op: bundle.schemas.variant("EntityOp", "TurnPart")?.index,
                    target_entity: bundle.schemas.variant("Target", "Entity")?.index,
                    rotate: bundle.schemas.variant("PartMove", "Rotate")?.index,
                    eases,
                }
            }
            Some(t) if ClientMember::of_target(t).is_some() => {
                Lowering::Client(ClientMember::of_target(t).expect("a member"))
            }
            Some(t) if EditorMember::of_target(t).is_some() => {
                Lowering::Editor(EditorMember::of_target(t).expect("a member"))
            }
            // Named, not built yet: a warning where it is used (a gizmo's).
            Some(t) if EDITOR_TARGETS.contains(&t) => {
                pending.push(m.id);
                Lowering::Missing
            }
            Some(other) => {
                return Err(format!(
                    "the prelude's `{}` names `{other}`, which this backend cannot lower",
                    m.name
                ));
            }
        };
        lowerings.insert(m.id, lowering);
    }
    let touch_event = match prelude.event("touch") {
        Some(t) => {
            let target = t.target.as_deref().unwrap_or_default();
            let (kind, name) = target
                .split_once('.')
                .ok_or_else(|| format!("the `touch` event names `{target}`, not a host event"))?;
            let ev = d.event(kind, name)?;
            let variant = ev
                .payload
                .rsplit("::")
                .next()
                .unwrap_or(&ev.payload)
                .to_string();
            Some((
                t.id,
                ev.bit,
                bundle.schemas.variant("EntityEvent", &variant)?.index,
                bundle.schemas.variant("TouchKind", "Started")?.index,
            ))
        }
        None => None,
    };
    // Someone gave an entity items, through its receiver [H6].
    let given_event = match prelude.event("given") {
        Some(g) => {
            let target = g.target.as_deref().unwrap_or_default();
            let (kind, name) = target
                .split_once('.')
                .ok_or_else(|| format!("the `given` event names `{target}`, not a host event"))?;
            let ev = d.event(kind, name)?;
            let variant = ev.payload.rsplit("::").next().unwrap_or(&ev.payload);
            Some((
                g.id,
                ev.bit,
                bundle.schemas.variant("EntityEvent", variant)?.index,
            ))
        }
        None => None,
    };
    // The damage pipeline's events of the entity itself, heard through `Vitals`
    // [base-lib-2].
    let mut vitals_events = Vec::new();
    for (vital, target) in [
        (crate::glue::Vital::Died, "Entity.died"),
        (crate::glue::Vital::Damaged, "Entity.damaged"),
        (crate::glue::Vital::Healed, "Entity.healed"),
        // Where an exact hit landed, by the region's key [the owner's decision 6].
        (crate::glue::Vital::Hit, "Entity.hit_region"),
    ] {
        let Some(g) = prelude
            .events
            .iter()
            .find(|e| e.target.as_deref() == Some(target))
        else {
            continue;
        };
        let name = target.trim_start_matches("Entity.");
        let ev = d.event("Entity", name)?;
        let variant = ev.payload.rsplit("::").next().unwrap_or(&ev.payload);
        vitals_events.push((
            vital,
            g.id,
            ev.bit,
            bundle.schemas.variant("EntityEvent", variant)?.index,
        ));
    }
    // A kill, heard on the killer's side (E3) [rung 13, spec 1.9].
    // An entity event the prelude names, bound to its bit and its `EntityEvent`
    // variant [base-lib-4, E16].
    let entity_event = |name: &str| -> Result<Option<(BindingId, u32, u32)>, String> {
        let Some(g) = prelude.event(name) else {
            return Ok(None);
        };
        let target = g.target.as_deref().unwrap_or_default();
        let (kind, ev_name) = target
            .split_once('.')
            .ok_or_else(|| format!("the `{name}` event names `{target}`, not a host event"))?;
        let ev = d.event(kind, ev_name)?;
        let variant = ev.payload.rsplit("::").next().unwrap_or(&ev.payload);
        Ok(Some((
            g.id,
            ev.bit,
            bundle.schemas.variant("EntityEvent", variant)?.index,
        )))
    };
    let crafted_event = entity_event("crafted")?;
    let block_placed_event = entity_event("block_placed")?;
    let block_broken_event = entity_event("block_broken")?;
    // A zone entered and left, on an engine that raises them (item 657).
    let zones = d.features.get("zone_happenings") == Some(&true);
    let zone_entered_event = if zones {
        entity_event("zone_entered")?
    } else {
        None
    };
    let zone_left_event = if zones {
        entity_event("zone_left")?
    } else {
        None
    };
    let killed_event = match prelude.event("killed") {
        Some(g) => {
            let target = g.target.as_deref().unwrap_or_default();
            let (kind, name) = target
                .split_once('.')
                .ok_or_else(|| format!("the `killed` event names `{target}`, not a host event"))?;
            let ev = d.event(kind, name)?;
            let variant = ev.payload.rsplit("::").next().unwrap_or(&ev.payload);
            Some((
                g.id,
                ev.bit,
                bundle.schemas.variant("EntityEvent", variant)?.index,
            ))
        }
        None => None,
    };
    // The entity's settings changed: tuned, reset, a new default or a cleared
    // reference [dec:71-76].
    let settings_changed_event = match prelude.event("settings_changed") {
        Some(g) => {
            let target = g.target.as_deref().unwrap_or_default();
            let (kind, name) = target.split_once('.').ok_or_else(|| {
                format!("the `settings_changed` event names `{target}`, not a host event")
            })?;
            let ev = d.event(kind, name)?;
            let variant = ev.payload.rsplit("::").next().unwrap_or(&ev.payload);
            Some((
                g.id,
                ev.bit,
                bundle.schemas.variant("EntityEvent", variant)?.index,
            ))
        }
        None => None,
    };
    // What a creature's brain runs, and what it is about, changed [H6;
    // creatures-1]: heard through `needs brain: Brain`.
    let brain_event = |name: &str| -> Result<Option<(BindingId, u32, u32)>, String> {
        let Some(g) = prelude.event(name) else {
            return Ok(None);
        };
        let target = g.target.as_deref().unwrap_or_default();
        let (kind, ev_name) = target
            .split_once('.')
            .ok_or_else(|| format!("the `{name}` event names `{target}`, not a host event"))?;
        let ev = d.event(kind, ev_name)?;
        let variant = ev.payload.rsplit("::").next().unwrap_or(&ev.payload);
        Ok(Some((
            g.id,
            ev.bit,
            bundle.schemas.variant("EntityEvent", variant)?.index,
        )))
    };
    let activity_changed_event = brain_event("Brain.activity_changed")?;
    let target_changed_event = brain_event("Brain.target_changed")?;
    // A `sync` event heard on a player's machine [C9].
    let synced_event = match d.event("Entity", "synced") {
        Ok(ev) => {
            let variant = ev.payload.rsplit("::").next().unwrap_or(&ev.payload);
            bundle
                .schemas
                .variant("HostEvent", variant)
                .ok()
                .map(|v| (ev.bit, v.index))
        }
        Err(_) => None,
    };
    // A drop was picked up, heard on the picker [rung 13, spec 1.9].
    let picked_up_event = match prelude.event("picked_up") {
        Some(g) => {
            let target = g.target.as_deref().unwrap_or_default();
            let (kind, name) = target.split_once('.').ok_or_else(|| {
                format!("the `picked_up` event names `{target}`, not a host event")
            })?;
            let ev = d.event(kind, name)?;
            let variant = ev.payload.rsplit("::").next().unwrap_or(&ev.payload);
            Some((
                g.id,
                ev.bit,
                bundle.schemas.variant("EntityEvent", variant)?.index,
            ))
        }
        None => None,
    };
    // World events: on the host channel, as `HostEvent` records.
    let mut world_events = BTreeMap::new();
    let mut team_events = std::collections::BTreeSet::new();
    for e in &prelude.events {
        let Some(target) = e.target.as_deref() else {
            continue;
        };
        let Some((kind @ ("World" | "Team"), name)) = target.split_once('.') else {
            continue;
        };
        let ev = d.event(kind, name)?;
        let variant = ev
            .payload
            .rsplit("::")
            .next()
            .unwrap_or(&ev.payload)
            .to_string();
        let index = bundle.schemas.variant("HostEvent", &variant)?.index;
        world_events.insert(e.id, (index, ev.bit));
        if kind == "Team" {
            team_events.insert(index);
        }
    }
    // A component's catch-up, when the engine has it [B5; catchup-countdown].
    let component_catch_up = prelude.event("catch_up").and_then(|g| {
        let (kind, name) = g.target.as_deref()?.split_once('.')?;
        let ev = d.event(kind, name).ok()?;
        let variant = ev.payload.rsplit("::").next().unwrap_or(&ev.payload);
        let index = bundle.schemas.variant("HostEvent", variant).ok()?.index;
        Some((g.id, ev.bit, index))
    });
    let block_bit = |name: &str| d.event("Block", name).map(|e| e.bit);
    let block_bits = match (
        block_bit("event"),
        block_bit("timer_runs"),
        block_bit("catch_ups"),
        block_bit("script_event"),
    ) {
        (Ok(event), Ok(timer_runs), Ok(catch_ups), Ok(script_event)) => Some(BlockBits {
            event,
            timer_runs,
            catch_ups,
            script_event,
        }),
        _ => None,
    };
    let block_timer_held = if d.features.get("block_timer_guards") == Some(&true) {
        match (
            d.event("Block", "timer_held"),
            bundle.schemas.variant("HostEvent", "BlockTimerHeld"),
        ) {
            (Ok(ev), Ok(v)) => Some((ev.bit, v.index)),
            _ => None,
        }
    } else {
        None
    };
    let script_event = bundle
        .schemas
        .variant("HostEvent", "ScriptEvent")
        .ok()
        .map(|v| v.index);
    let script_event_summed = bundle
        .schemas
        .variant("HostEvent", "ScriptEventSummed")
        .ok()
        .map(|v| v.index);
    let trait_event = match (
        bundle.schemas.variant("HostEvent", "TraitEvent"),
        d.event("Entity", "trait_event"),
    ) {
        (Ok(v), Ok(e)) => Some((v.index, e.bit)),
        _ => None,
    };
    let request_event = bundle
        .schemas
        .variant("HostEvent", "Request")
        .ok()
        .map(|v| v.index);
    let screen_closed = prelude
        .events
        .iter()
        .find(|e| e.target.as_deref() == Some("Entity.screen_closed"))
        .and_then(|e| {
            let v = bundle.schemas.variant("HostEvent", "ScreenClosed").ok()?;
            Some((e.id, v.index))
        });
    let entity_event = |name: &str, variant: &str| -> Option<(u32, u32)> {
        let ev = d.event("Entity", name).ok()?;
        Some((
            ev.bit,
            bundle.schemas.variant("EntityEvent", variant).ok()?.index,
        ))
    };
    let arrived = prelude
        .events
        .iter()
        .find(|e| e.target.as_deref() == Some("Entity.path_done"))
        .and_then(|e| {
            let (bit, variant) = entity_event("path_done", "PathDone")?;
            let kind = bundle
                .schemas
                .variant("PathDoneKind", "Arrived")
                .ok()?
                .index;
            Some((e.id, bit, variant, kind))
        });
    let data_kinds = if d.features.get("data_kinds") == Some(&true) {
        match (any_fn("Data", "entries"), any_fn("Data", "revision")) {
            (Ok(entries), Ok(revision)) => Some(DataFns { entries, revision }),
            _ => None,
        }
    } else {
        None
    };
    Ok(Resolved {
        data_kinds,
        player_lookup: d.features.get("player_lookup") == Some(&true),
        calls_in_read: d
            .member("Entity", "call_on")
            .is_ok_and(|x| x.call_modes.iter().any(|c| c == "read")),
        task_watch_same_tick: d.features.get("task_watch_same_tick") == Some(&true),
        task_event_waits: d.features.get("task_event_waits") == Some(&true),
        version,
        arrived,
        touch_event,
        given_event,
        picked_up_event,
        killed_event,
        crafted_event,
        block_placed_event,
        block_broken_event,
        zone_entered_event,
        zone_left_event,
        vitals_events,
        settings_changed_event,
        activity_changed_event,
        target_changed_event,
        synced_event,
        script_event,
        script_event_summed,
        trait_event,
        component_catch_up,
        request_event,
        block_bits,
        block_timer_held,
        screen_closed,
        asset_registries: d.assets.clone(),
        server_assets: d
            .assets
            .keys()
            .filter(|kind| !d.asset_predicted(kind))
            .cloned()
            .collect(),
        assets_told: d.assets_predicted.is_some(),
        world_events,
        team_events,
        load_event: prelude
            .events
            .iter()
            .find(|e| e.target.as_deref() == Some("guest:tasks.lost"))
            .map(|e| e.id),
        press_event: prelude
            .events
            .iter()
            .find(|e| e.target.as_deref() == Some("guest:press"))
            .map(|e| e.id),
        release_event: prelude
            .events
            .iter()
            .find(|e| e.target.as_deref() == Some("guest:release"))
            .map(|e| e.id),
        motion_ended_event: prelude
            .events
            .iter()
            .find(|e| e.target.as_deref() == Some("guest:motion.ended"))
            .map(|e| e.id),
        predicted,
        reads,
        pending,
        client,
        interacted_bit: interacted.bit,
        item_scopes: d.features.get("item_scopes") == Some(&true),
        item_tasks: d.features.get("item_tasks") == Some(&true),
        item_predicted: d.features.get("item_predicted") == Some(&true),
        item_predicted_writes: d.features.get("item_predicted_writes") == Some(&true),
        item_offers: d.features.get("item_offers") == Some(&true),
        script_calls: d.features.get("script_calls") == Some(&true),
        tick_limit_refused: d.features.get("tick_limit_refused") == Some(&true),
        equipped_bit: d.event("Entity", "equipped").map_or(0, |e| e.bit),
        unequipped_bit: d.event("Entity", "unequipped").map_or(0, |e| e.bit),
        interacted_variant: variant.index,
        entity_record_variant,
        use_kinds,
        text_type: "LocalizedText".into(),
        // The engine's verbatim-text key (`manifold-l10n-types::PLAIN_KEY`). Literals
        // become catalog keys of the mod once text is collected for translation [C11].
        plain_key: "engine.plain".into(),
        lowerings,
        use_event: use_event.id,
    })
}
