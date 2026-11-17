//! Rung 14, stage 0: what a compiled `client component GrappleRope` will be, written
//! by hand, so the engine's client path runs end to end before the compiler builds
//! client code (`specs/rung-14.md`, section 0). Test-only; never shipped.
//!
//! - `hook` (replicated, on the test's body): the grapple's synced anchor, as the
//!   compiled `Grapple`'s public part holds it.
//! - `draw_ropes` (`ClientFrame`): for every entity in view with a hook that is
//!   anchored, a rope from the entity's `hand_r` socket to the anchor, in one
//!   `draw-frame` call; it also asks `model-pose` for the same socket and root, reads
//!   `manifold:frame_clock`, and notes what it saw in `seen` (a client-only resource
//!   the test reads back). `burn` (a client-only resource the test sets) spins that
//!   many loop turns per rope, for the cost rows.
//! - `draw_marks` (`ClientFrame`, after `draw_ropes`): a second frame system of the
//!   same mod, drawing one line per anchor: whether a mod's second `draw-frame` in a
//!   frame adds to its first or replaces it.
//! - `read_grapple` (`ClientFrame`): reads the compiled grapple's public part (another
//!   mod's) through the client's entity bridge, and notes its anchor in `seen`.

use manifold_sdk::prelude::*;
use manifold_sdk::substrate::model_pose;
use manifold_sdk::substrate::overlay::{self, Color, DepthMode, FramePoint, FrameShape, Style};
use serde::{Deserialize, Serialize};

pub const MOD_ID: &str = "patina-rope-skeleton";

/// The grapple's synced anchor.
#[derive(Serialize, Deserialize, BridgedComponent, NovelComponentSchema, Default, Clone)]
#[resource(id = "patina-rope-skeleton:hook")]
pub struct Hook {
    pub anchored: bool,
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

/// The compiled grapple's public part (`sync var anchor: Vec3?`), as the compiler lays
/// it out: read by a frame system of another mod, through the client's entity bridge.
#[derive(Serialize, Deserialize, Default, Clone)]
pub struct GrapplePublic {
    pub anchor: Option<[f64; 3]>,
}

impl Component for GrapplePublic {
    const TYPE_ID: TypeId64 = type_id_hash("patina-grapple:grapple--public");
}

/// `manifold:frame_clock` (`FrameClockView`), as the host bridges it.
#[derive(Serialize, Deserialize, Default, Clone, Copy)]
pub struct FrameClock {
    pub dt_secs: f32,
    pub render_tick: f64,
    pub frame: u64,
}

impl Resource for FrameClock {
    const TYPE_ID: TypeId64 = type_id_hash("manifold:frame_clock");
}

/// What the frame systems saw, for the test.
#[derive(Serialize, Deserialize, Default, Clone, Debug)]
pub struct Seen {
    pub frames: u64,
    pub hooks: u32,
    pub ropes: u32,
    pub dt_secs: f32,
    pub clock_frame: u64,
    pub socket_found: u32,
    pub socket_errors: u32,
    pub root: [f64; 3],
    pub draws_ok: u32,
    pub draw_error: String,
    pub marks_ok: u32,
    pub mark_error: String,
    pub spun: u64,
    pub grapples: u32,
    pub grapple_anchored: u32,
    pub grapple_anchor: [f64; 3],
}

impl Resource for Seen {
    const TYPE_ID: TypeId64 = type_id_hash("patina-rope-skeleton:seen");
}

/// Loop turns per rope, set by the test.
#[derive(Serialize, Deserialize, Default, Clone, Copy)]
pub struct Burn(pub u32);

impl Resource for Burn {
    const TYPE_ID: TypeId64 = type_id_hash("patina-rope-skeleton:burn");
}

fn style() -> Style {
    Style::edges(
        Color::Srgba8([0xc8, 0x9b, 0x5a, 255]),
        2.0,
        DepthMode::Occluded,
    )
}

fn anchor(h: &Hook) -> [f64; 3] {
    [f64::from(h.x), f64::from(h.y), f64::from(h.z)]
}

#[system(ClientFrame)]
fn draw_ropes(hooks: Query<Hook>, clock: Res<FrameClock>, burn: Res<Burn>, mut seen: ResMut<Seen>) {
    seen.frames += 1;
    seen.dt_secs = clock.dt_secs;
    seen.clock_frame = clock.frame;
    let mut shapes = Vec::new();
    let mut acc: u64 = 0;
    for (entity, hook) in hooks.iter() {
        seen.hooks += 1;
        if !hook.anchored {
            continue;
        }
        match model_pose::socket(entity, "hand_r") {
            Ok(Some(_)) => seen.socket_found += 1,
            Ok(None) => {}
            Err(_) => seen.socket_errors += 1,
        }
        if let Ok(Some(root)) = model_pose::root(entity) {
            seen.root = root.position;
        }
        for i in 0..burn.0 {
            acc = acc.wrapping_mul(31).wrapping_add(u64::from(i) ^ entity);
        }
        shapes.push(FrameShape::Rope {
            from: FramePoint::Socket {
                entity,
                socket: "hand_r".into(),
                offset: [0.0; 3],
            },
            to: FramePoint::At(anchor(hook)),
            sag: 0.15,
            segments: 16,
            style: style(),
        });
    }
    seen.spun = seen.spun.wrapping_add(acc);
    seen.ropes = shapes.len() as u32;
    match overlay::draw_frame(&shapes) {
        Ok(()) => seen.draws_ok += 1,
        Err(e) => seen.draw_error = format!("{e:?}"),
    }
}

#[system(ClientFrame)]
fn draw_marks(hooks: Query<Hook>, mut seen: ResMut<Seen>) {
    let mut shapes = Vec::new();
    for (_entity, hook) in hooks.iter() {
        if hook.anchored {
            let at = anchor(hook);
            shapes.push(FrameShape::Line {
                from: FramePoint::At(at),
                to: FramePoint::At([at[0], at[1] + 1.0, at[2]]),
                style: style(),
            });
        }
    }
    match overlay::draw_frame(&shapes) {
        Ok(()) => seen.marks_ok += 1,
        Err(e) => seen.mark_error = format!("{e:?}"),
    }
}

#[system(ClientFrame)]
fn read_grapple(grapples: Query<GrapplePublic>, mut seen: ResMut<Seen>) {
    seen.grapples = 0;
    seen.grapple_anchored = 0;
    for (_entity, g) in grapples.iter() {
        seen.grapples += 1;
        if let Some(at) = g.anchor {
            seen.grapple_anchored += 1;
            seen.grapple_anchor = at;
        }
    }
}

/// Built with `--features reloaded` only: a fourth frame system, so a code reload that
/// adds one shows whether the host's frame walk runs it (the walk's `systems_run`).
#[cfg(feature = "reloaded")]
#[system(ClientFrame)]
fn added_after_reload(hooks: Query<Hook>) {
    let _ = hooks.iter().count();
}

#[derive(Default)]
#[mod_entry(exports(systems))]
pub struct RopeSkeleton;

impl Plugin for RopeSkeleton {
    const ID: &'static str = MOD_ID;

    fn build(&self, app: &mut ModApp) {
        app.add_component::<Hook>(
            "hook",
            ReplicationWire::Replicated {
                mode: ReplicationModeWire::OnChange,
            },
            &Hook {
                anchored: true,
                x: 4.0,
                y: 3.0,
                z: 6.0,
            },
        )
        .add_resource::<Seen>("seen", ReplicationWire::ClientOnly)
        .add_resource::<Burn>("burn", ReplicationWire::ClientOnly)
        .add_systems(systems![draw_ropes, draw_marks, read_grapple]);
        #[cfg(feature = "reloaded")]
        app.add_systems(systems![added_after_reload]);
    }
}
